//! Heads with face bones of their own (docs/FACE.md). Their skin hangs on
//! bones named `fx_00` and so on, which no clip mentions. Once everything
//! else has posed the head, `pose` computes them from the bones that the
//! clips do move (the drivers), from the controls that speech and
//! expressions set, and from what a living face does by itself. A head
//! without a face file is left as it was.

pub mod file;
pub mod gaze;
pub mod life;
pub mod solve;
mod take;
mod trunk;
pub mod wrinkles;

use std::time::Instant;

use asset_odyssey::face::{FaceFile, FaceIr, Life, MOUTH_DRIVERS, Meet, PARTS, Tuck};
use asset_odyssey::model::ModelIr;
use bevy::camera::{Camera, Projection};
use bevy::prelude::*;
use fmt_odyssey::lip::Lip;

use crate::active_scenes::ActiveScenes;
use crate::scene::SceneModel;
use crate::sim_host::PresentedSnapshot;
use crate::speech::{Envelope, Visemes};
use crate::transforms::Transforms;

pub use face_act::cues::{self, Cue, Emotion, Fade};
use face_act::laugh::{Laugh, PARTS as LAUGH_PARTS, SHAKES as LAUGH_SHAKES, laugh};
pub use face_act::{Line, Take, perform};
use gaze::Axes;
pub use gaze::Look;

/// How far (degrees) the eyes turn at a look control's full strength: up,
/// down, toward the nose and away from it.
const LOOK_UP_DEG: f32 = 15.0;
const LOOK_DOWN_DEG: f32 = 30.0;
const LOOK_IN_DEG: f32 = 30.0;
const LOOK_OUT_DEG: f32 = 35.0;

/// A clip that turns an eye this far (degrees) from its rest begins to aim
/// it, and from the second number on the eyes no longer dart about.
const AIMED_DEG: (f32, f32) = (2.0, 8.0);
/// How far a clip has to close the lids to count as a blink of its own.
const CLIP_BLINK: f32 = 0.1;
/// A clip that keeps the lids this far closed stills the eyes too: they dart
/// less from the first number on, and not at all from the second. The games'
/// `dead` and `prone` keep them closed by about a third.
const CLIP_STILLS: (f32, f32) = (0.1, 0.3);
/// How long (seconds) after a clip's own blink the eyes do not blink by
/// themselves.
const AFTER_CLIP_S: f64 = 1.2;
/// How long (seconds) after a smile began the eyes do not blink, when they
/// blink after it began to fade, and how long they then do not blink again.
const SMILE_STARES_S: f64 = 1.0;
const SMILE_BLINK_S: f64 = 0.4;
const SMILE_ENDS_S: f64 = 1.8;
/// The turn (radians) of a lid that counts as closed on a head whose face
/// file has no control that closes the eye.
const LID_CLOSED: f32 = 0.45;

/// How long (seconds) speech takes to take the mouth over from a clip, and
/// to give it back.
const SPEECH_RISE_S: f32 = 0.06;
const SPEECH_FALL_S: f32 = 0.25;

/// The radius (metres) of the ball round a head that a camera has to see.
const HEAD_M: f32 = 0.2;
/// The least size (pixels) of that ball on the screen for the face to move.
const LEAST_PX: f32 = 13.0;

/// The controls that bring the lids closer to each other while they move
/// other parts of the face. The number times the size of the control's
/// movement, as a share of the movement that closes the eye, is how much of
/// the way it brings them. Measured on 11 heads. A face file with `meet` has
/// numbers of its own.
const NARROWS: [(&str, f32); 3] = [
    ("lip_corner_puller", 0.145),
    ("cheek_raiser", 0.56),
    ("nose_wrinkler", 0.455),
];

/// The furthest that `lips_toward` goes with a closed jaw, and how much further
/// each whole `jaw_drop` lets it go. Measured on the male and the female face.
const LIPS_SHUT: f32 = 0.5;
const LIPS_JAW: f32 = 0.8;
/// How much `lips_toward` brings the lips of a closed jaw together for a B, M
/// or P, and how much more each whole `jaw_drop` needs.
const LIPS_MEET: (f32, f32) = (0.14, 1.4);
/// The lids do not come down all the way with eyes that look down a little: the
/// share that they follow, and from where to where (degrees) it grows to the
/// whole. The lids of 8 filmed speakers cover half as much of a lowered eye as
/// lids that follow it fully, which look sleepy. In a deep look down the white
/// would show above the iris. Only a head whose file has `meet` does this,
/// because its lids are measured.
const LIDS_LAG: f32 = 0.6;
const LIDS_LAG_DEG: (f32, f32) = (10.0, 24.0);
/// How much of the way up the eyes give up while the lids are shut. They
/// would show nothing but white under lids that are half open.
const SHUT_LOWERS: f32 = 0.85;

/// How much weaker a held expression gets at most as it drifts, and how much
/// weaker the parting of the lips gets.
const SWAY: f32 = 0.06;
const SWAY_OPEN: f32 = 0.08;
/// How fast (each second) a face gets into laughing and out of it again.
const LAUGH_PACE: f32 = 5.0;

/// The node of a head that turns it (as in `head_look`).
const HEAD_TURN_BONE: &str = "hturn_g";

/// The least that the jaw drops for a tongue that is all the way out.
const TONGUE_JAW: f32 = 0.4;

/// A node and its rest in its parent's space.
#[derive(Debug, Clone, Copy)]
struct Bone {
    /// Its place in the model's list of nodes.
    index: usize,
    entity: Entity,
    rest: (Vec3, Quat),
}

/// What a control does to the mouth, which speech has to win over.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Mouth {
    /// It has nothing to do with the opening of the mouth.
    Other,
    Opens,
    Shuts,
}

impl Mouth {
    fn of(control: &str) -> Mouth {
        const OPENS: [&str; 4] = [
            "jaw_drop",
            "lower_lip_depressor",
            "upper_lip_raiser",
            "lip_funneler",
        ];
        const SHUTS: [&str; 5] = [
            "lips_toward",
            "lip_pressor",
            "lip_tightener",
            "lip_suck",
            "chin_raiser_t",
        ];
        if OPENS.iter().any(|name| control.starts_with(name)) {
            Mouth::Opens
        } else if SHUTS.iter().any(|name| control.starts_with(name)) {
            Mouth::Shuts
        } else {
            Mouth::Other
        }
    }
}

struct Eyeball {
    bone: Bone,
    /// The node it hangs on.
    parent: Option<Entity>,
    driver: Option<usize>,
    /// The head's up and its right, in the space of the bone's parent.
    axes: Axes,
    /// The turn this rig left on the bone, and the one it found there. A
    /// bone that still has the first was not posed since.
    wrote: Option<(Quat, Quat)>,
}

impl Eyeball {
    /// The turn that a clip gave the bone, whatever this rig wrote since.
    fn found(&mut self, transforms: &impl Transforms) -> Option<Quat> {
        let now = transforms.read(self.bone.entity)?.rotation;
        let found = match self.wrote {
            Some((wrote, found)) if wrote == now => found,
            _ => now,
        };
        self.wrote = Some((now, found));
        Some(found)
    }

    /// Turns the bone by `turn` from what the clip gave it.
    fn turn(&mut self, turn: Quat, transforms: &mut impl Transforms) -> Option<Quat> {
        let (_, found) = self.wrote?;
        let turned = if turn == Quat::IDENTITY {
            found
        } else {
            (turn * found).normalize()
        };
        transforms.set(self.bone.entity, |now| Transform {
            rotation: turned,
            ..*now
        });
        self.wrote = Some((turned, found));
        Some(turned)
    }
}

/// One side's eye with its lids.
#[derive(Default)]
struct Eye {
    ball: Option<Eyeball>,
    /// The controls that turn it to the character's left, right, up, down.
    look: [Option<usize>; 4],
    /// The degrees each of those turns it at full strength.
    reach: [f32; 4],
    /// The control that closes it.
    close: Option<usize>,
    /// The controls that open it wide and squint it. They let go as it
    /// closes, so the lids still meet.
    against: [Option<usize>; 2],
    /// The controls that put the lids of the closed eye back in their place
    /// while a muscle moves the skin around it.
    meet: Vec<Meet>,
    /// For a head without `meet`, the controls that bring the lids closer and
    /// how much of the way each brings them. The eye closes the rest of the
    /// way.
    narrows: Vec<(usize, f32)>,
    /// The lid's driver.
    lid: Option<usize>,
    /// How much each number of the lid's driver closes the eye, 1 being as
    /// far as `close` does at full strength. None without such a control.
    lid_closes: Option<[f32; PARTS]>,
}

/// The face of a head with a face file, on the root of its model.
#[derive(Component)]
pub struct FaceRig {
    solver: solve::Solver,
    life: Life,
    seed: u64,
    awake: bool,
    /// The face's own time (seconds) while `step` moves it on by hand.
    by_hand: Option<f64>,
    drivers: Vec<Option<Bone>>,
    /// The drivers that the games' `talk` clip moves.
    mouth_drivers: Vec<bool>,
    bones: Vec<Option<Bone>>,
    /// The node the face bones hang on, for where the head is.
    head: Option<Entity>,
    eyes: [Eye; 2],
    /// What the face looks at, and how much of the way the head turns there.
    look: Option<(Look, f32)>,
    /// That point in the space of the eyes' parent and in the space of the
    /// turning node's parent. `pose_faces` finds them in every frame.
    sight: Option<(Vec3, Vec3)>,
    gaze: gaze::Eyes,
    /// The node that turns the head, and the pose that this rig gives it.
    turner: Option<Eyeball>,
    pose: gaze::HeadPose,
    /// Whether `follow` makes the skin follow the eyeballs.
    lids_follow: bool,
    mouth: Vec<Mouth>,
    /// The side of the face (left is 0) that each control moves. None for
    /// one that moves both, and for the eyes, which stay in step.
    sides: Vec<Option<usize>>,
    /// The controls that press the lips together and that drop the jaw.
    lips: Option<(usize, usize)>,
    /// How the lower lip reaches the upper teeth.
    tuck: Tuck,
    /// The mouth of a held B, M or P and of a held F or V.
    holds: take::Holds,
    /// The controls that put out the tongue and that drop the jaw.
    tongue: Option<(usize, usize)>,
    visemes: Option<Visemes>,
    /// The controls that speech set last, whether it did so in this frame,
    /// how much of the mouth it has, and how far it holds the lips shut.
    speech: Vec<f32>,
    said: bool,
    presence: f32,
    seal: f32,
    /// The controls set one by one, and those of an expression.
    set: Vec<Cue>,
    felt: Vec<Cue>,
    /// The expression that `felt` shows.
    feels: Option<Emotion>,
    /// How strong it is, from 0 to 1.
    felt_by: f32,
    laughter: Laughter,
    laugh_moves: LaughMoves,
    /// The body below the head, once a laugh has looked for it.
    trunk: Option<trunk::Trunk>,
    /// The smile that began or ended last, whether it began, and when the
    /// face was first posed after that.
    smile: Option<(bool, Option<f64>)>,
    /// The performance that the face plays.
    playing: Option<take::Playing>,
    /// The take before it, while the face lets go of it.
    fading: Option<take::Playing>,
    /// When the clip began and ended closing the lids, last.
    clip_blink: Option<(f64, f64)>,
    state: Vec<f32>,
    weights: Vec<f32>,
    /// How far each eye is closed, for `facts`.
    closed: [f32; 2],
    /// The wrinkles that the face's movement makes.
    pub wrinkles: wrinkles::Wrinkles,
}

/// The controls that a laugh moves besides those of its expression: they
/// narrow the eyes, raise the brows and lower them. `shakes` holds those of
/// the expression that shake with each "ha": the corners of the mouth, and the
/// cheeks with the nose.
#[derive(Debug, Clone, Default)]
struct LaughMoves {
    lids: Vec<usize>,
    lifts: Vec<usize>,
    presses: Vec<usize>,
    shakes: [Vec<usize>; 2],
}

/// The laugh of a face. It fades in and out, so the head never jumps.
#[derive(Debug, Clone, Copy, Default)]
struct Laughter {
    /// How many laughs there were before this one, how long (seconds) it has
    /// lasted, and how much of it shows. The second number runs after the
    /// first, which runs after the strength of the expression.
    before: u64,
    age: f32,
    by: [f32; 2],
}

impl Laughter {
    fn advance(&mut self, to: f32, seconds: f32) {
        if !(seconds.is_finite() && seconds > 0.0) || (to == 0.0 && self.by == [0.0; 2]) {
            return;
        }
        self.age += seconds;
        let share = 1.0 - (-LAUGH_PACE * seconds).exp();
        self.by[0] += (to - self.by[0]) * share;
        self.by[1] += (self.by[0] - self.by[1]) * share;
        if to == 0.0 && self.by[1] < 1e-3 {
            *self = Laughter {
                before: self.before + 1,
                ..Laughter::default()
            };
        }
    }

    /// How much of the laugh shows, and what it does now.
    fn now(&self, seed: u64) -> Option<(f32, Laugh)> {
        let seed = seed.wrapping_add(self.before.wrapping_mul(5_340_353));
        (self.by[1] > 0.0).then(|| (self.by[1], laugh(seed, self.age)))
    }
}

fn smooth(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Two strengths of one control laid over each other, never above 1.
fn over(a: f32, b: f32) -> f32 {
    a + b * (1.0 - a.clamp(0.0, 1.0))
}

impl FaceRig {
    /// The face of the model `ir`, spawned as `nodes`, which stands at place
    /// `index` of the scene. None for a model without a face file, and for
    /// one that has none of the file's bones.
    pub fn bind(ir: &ModelIr, nodes: &[Entity], index: usize) -> Option<FaceRig> {
        let FaceIr { file, life } = ir.face.as_ref()?;
        let bone = |name: &str| {
            let index = (ir.nodes.iter()).position(|node| node.name.eq_ignore_ascii_case(name))?;
            let node = &ir.nodes[index];
            Some(Bone {
                index,
                entity: *nodes.get(index)?,
                rest: (
                    Vec3::from_array(node.translation),
                    Quat::from_array(node.rotation),
                ),
            })
        };
        let bones: Vec<Option<Bone>> = file.bones.iter().map(|name| bone(name)).collect();
        let first = bones.iter().flatten().next()?;
        let head = (ir.nodes[first.index].parent).and_then(|parent| nodes.get(parent).copied());
        let drivers: Vec<Option<Bone>> = file.drivers.iter().map(|name| bone(name)).collect();
        for (what, names, found) in [
            ("driver", &file.drivers, &drivers),
            ("face bone", &file.bones, &bones),
        ] {
            for (name, _) in names.iter().zip(found).filter(|(_, bone)| bone.is_none()) {
                debug!("{}: the model has no {what} {name}", ir.name);
            }
        }
        let ball = |name: &str| {
            let bone = bone(name)?;
            let on = ir.nodes[bone.index].parent;
            let parent = on.map_or(Quat::IDENTITY, |parent| {
                let world = crate::scene::to_mat4(&ir.nodes[parent].world);
                world.to_scale_rotation_translation().1
            });
            Some(Eyeball {
                bone,
                parent: on.and_then(|on| nodes.get(on).copied()),
                driver: file.driver_named(name),
                axes: Axes {
                    up: parent.inverse() * Vec3::Z,
                    right: parent.inverse() * Vec3::X,
                },
                wrote: None,
            })
        };
        // The character's left is the first side.
        let mut sides = [("l", "eyela", "eyellid"), ("r", "eyera", "eyerlid")]
            .into_iter()
            .enumerate()
            .map(|(side, (letter, ball_name, lid))| {
                let control = |name: &str| file.control_named(&format!("{name}_{letter}"));
                let (left, right) = if side == 0 {
                    (LOOK_OUT_DEG, LOOK_IN_DEG)
                } else {
                    (LOOK_IN_DEG, LOOK_OUT_DEG)
                };
                let lid = file.driver_named(lid);
                Eye {
                    ball: ball(ball_name),
                    look: ["left", "right", "up", "down"]
                        .map(|way| control(&format!("eyes_look_{way}"))),
                    reach: [left, right, LOOK_UP_DEG, LOOK_DOWN_DEG],
                    close: file.blink[side],
                    against: [control("upper_lid_raiser"), control("lid_tightener")],
                    meet: file.meet[side].clone(),
                    narrows: (NARROWS.iter())
                        .filter(|_| file.meet[side].is_empty())
                        .filter_map(|(name, share)| {
                            let (at, close) = control(name).zip(file.blink[side])?;
                            let [by, whole] = [at, close].map(|at| size(file.control_column(at)));
                            (whole > 0.0).then_some((at, share * by / whole))
                        })
                        .collect(),
                    lid,
                    lid_closes: lid
                        .zip(file.blink[side])
                        .and_then(|(lid, close)| lid_closes(file, lid, close)),
                }
            });
        let eyes = [sides.next()?, sides.next()?];
        let lids_follow = (eyes.iter())
            .filter_map(|eye| eye.ball.as_ref()?.driver)
            .any(|driver| {
                (0..PARTS).any(|part| {
                    (file.follow_column(driver, part).iter()).any(|number| *number != 0.0)
                })
            });
        let controls = file.controls.len();
        Some(FaceRig {
            life: *life,
            seed: life::seed(&ir.name, index),
            awake: true,
            by_hand: None,
            drivers,
            mouth_drivers: (file.drivers.iter())
                .map(|name| MOUTH_DRIVERS.contains(&name.as_str()))
                .collect(),
            bones,
            head,
            eyes,
            look: None,
            sight: None,
            gaze: gaze::Eyes::default(),
            turner: ball(HEAD_TURN_BONE),
            pose: gaze::HeadPose::default(),
            lids_follow,
            mouth: (file.controls.iter()).map(|name| Mouth::of(name)).collect(),
            sides: (file.controls.iter())
                .map(|name| match name.rsplit_once('_')? {
                    _ if file::LOOKS.contains(&name.as_str()) => None,
                    (_, "l") => Some(0),
                    (_, "r") => Some(1),
                    _ => None,
                })
                .collect(),
            lips: (file.control_named("lips_toward")).zip(file.control_named("jaw_drop")),
            tuck: file.tuck,
            holds: take::Holds::new(
                file,
                |name| Mouth::of(name) != Mouth::Other,
                file.control_named("jaw_drop"),
            ),
            tongue: (file.control_named("tongue_out")).zip(file.control_named("jaw_drop")),
            visemes: Visemes::new(file),
            speech: vec![0.0; controls],
            said: false,
            presence: 0.0,
            seal: 0.0,
            set: vec![Cue::default(); controls],
            felt: vec![Cue::default(); controls],
            feels: None,
            felt_by: 0.0,
            laughter: Laughter::default(),
            trunk: None,
            laugh_moves: {
                let of = |names: &[&str]| {
                    (names.iter())
                        .filter_map(|name| file.control_named(name))
                        .collect()
                };
                LaughMoves {
                    lids: of(&["lid_tightener_l", "lid_tightener_r"]),
                    lifts: of(&[
                        "inner_brow_raiser_l",
                        "inner_brow_raiser_r",
                        "outer_brow_raiser_l",
                        "outer_brow_raiser_r",
                    ]),
                    presses: of(&["brow_lowerer_l", "brow_lowerer_r"]),
                    shakes: [
                        of(&["lip_corner_puller_l", "lip_corner_puller_r"]),
                        of(&[
                            "cheek_raiser_l",
                            "cheek_raiser_r",
                            "nose_wrinkler_l",
                            "nose_wrinkler_r",
                            "upper_lip_raiser_l",
                            "upper_lip_raiser_r",
                        ]),
                    ],
                }
            },
            smile: None,
            playing: None,
            fading: None,
            clip_blink: None,
            state: vec![0.0; file.drivers.len() * PARTS],
            weights: vec![0.0; controls],
            closed: [0.0; 2],
            wrinkles: wrinkles::Wrinkles::new(file),
            solver: solve::Solver::new(file.clone()),
        })
    }

    /// The face file it was made from.
    pub fn file(&self) -> &FaceFile {
        self.solver.file()
    }

    /// Takes over from `old`, the face that this one replaces on the same
    /// nodes: its set controls, its expression and where its eyes look.
    pub fn take_over(&mut self, old: &FaceRig) {
        self.awake = old.awake;
        self.by_hand = old.by_hand;
        self.feels = old.feels;
        self.felt_by = old.felt_by;
        self.laughter = old.laughter;
        self.smile = old.smile;
        self.playing = (old.playing.as_ref())
            .map(|was| take::Playing::new(was.take.clone(), self.solver.file(), was.at, false));
        self.look = old.look;
        self.gaze = old.gaze;
        self.pose = old.pose;
        if let (Some(turner), Some(was)) = (&mut self.turner, &old.turner) {
            turner.wrote = was.wrote;
        }
        for (eye, was) in self.eyes.iter_mut().zip(&old.eyes) {
            if let (Some(ball), Some(was)) = (&mut eye.ball, &was.ball) {
                ball.wrote = was.wrote;
            }
        }
        for (at, name) in self.solver.file().controls.iter().enumerate() {
            if let Some(was) = old.file().control_named(name) {
                self.set[at] = old.set[was];
                self.felt[at] = old.felt[was];
            }
        }
    }

    /// Whether the head has mouth shapes of its own for speech.
    pub fn has_visemes(&self) -> bool {
        self.visemes.is_some()
    }

    /// Shapes the mouth for `lip` at `seconds` into the line, as loud as
    /// `voice` is then. It has to be called in every frame of the line. The
    /// mouth goes back to the clip's when the calls stop.
    pub fn say(&mut self, lip: &Lip, seconds: f32, voice: Option<&Envelope>) {
        if let Some(visemes) = &self.visemes {
            self.seal = visemes.controls(lip, seconds, voice, &mut self.speech);
            self.said = true;
        }
    }

    /// Plays `take` from `seconds` on, or ends the one that plays for None. A
    /// take has the whole face: speech, set controls and expressions show
    /// again after it.
    pub fn perform(&mut self, take: Option<std::sync::Arc<Take>>, seconds: f32) {
        self.fading = self.playing.take().map(take::Playing::let_go);
        let soft = self.fading.is_some() || seconds > 0.0;
        self.playing = take.map(|take| take::Playing::new(take, self.solver.file(), seconds, soft));
    }

    /// Keeps `take` at `seconds`, for a line whose voice plays from another
    /// clock. It begins the take if another one or none plays. A take that has
    /// ended is not begun again.
    pub fn follow(&mut self, take: &std::sync::Arc<Take>, seconds: f32) {
        /// How far (seconds) the two clocks may drift apart.
        const DRIFT_S: f32 = 0.05;
        match &mut self.playing {
            Some(playing) if std::sync::Arc::ptr_eq(&playing.take, take) => {
                if (playing.at - seconds).abs() > DRIFT_S {
                    playing.at = seconds;
                }
            }
            _ if seconds < take.length() => self.perform(Some(take.clone()), seconds),
            _ => {}
        }
    }

    /// How far (seconds) the take that plays has come.
    pub fn performed(&self) -> Option<f32> {
        self.playing.as_ref().map(|playing| playing.at)
    }

    /// Sets control `name` (one of `file::CONTROLS`) to `amount` (0 to 1).
    /// False when the face has no such control.
    pub fn set_control(&mut self, name: &str, amount: f32, fade: Fade) -> bool {
        let at = self.file().control_named(&file::control_name(name));
        let Some(cue) = at.and_then(|at| self.set.get_mut(at)) else {
            return false;
        };
        cue.set(amount, fade);
        true
    }

    /// Shows `emotion` at `amount` (0 to 1) of its strength. The expression
    /// shown before fades out meanwhile. `Emotion::fade` has the time that a
    /// living face takes. An `amount` of 0 ends every expression in the
    /// fade's `fall`.
    pub fn show(&mut self, emotion: Emotion, amount: f32, fade: Fade) {
        if amount.is_nan() || amount <= 0.0 {
            self.forget(fade.fall);
            return;
        }
        // An expression that only gets stronger or weaker does so in all its
        // parts at once.
        let again = self.feels == Some(emotion) && self.felt.iter().any(Cue::active);
        let fade = if again {
            Fade {
                rise: fade.rise.min(Fade::default().rise),
                ..fade
            }
        } else {
            fade
        };
        if !again {
            self.smile = emotion.smiles().then_some((true, None));
        }
        self.feels = Some(emotion);
        self.felt_by = amount.min(1.0);
        for (name, cue) in self.solver.file().controls.iter().zip(&mut self.felt) {
            let strength = emotion.strength(name) * amount;
            if strength > 0.0 {
                let mut beat = emotion.beat(name);
                if again {
                    beat.rise = cues::Beat::WHOLE.rise;
                    beat.swell = 0.0;
                }
                cue.play(strength, fade, beat);
            } else {
                cue.release(fade.rise);
            }
        }
    }

    /// Ends the expression in `seconds`, each part in its own time.
    fn forget(&mut self, seconds: f32) {
        let feels = self.feels.take();
        if feels.is_some() {
            self.smile = feels.filter(|was| was.smiles()).map(|_| (false, None));
        }
        for (name, cue) in self.solver.file().controls.iter().zip(&mut self.felt) {
            cue.let_go(
                seconds,
                feels.map_or(cues::Beat::WHOLE, |emotion| emotion.beat(name)),
            );
        }
    }

    /// Lets go of all set controls and of the expression in `seconds`.
    pub fn clear(&mut self, seconds: f32) {
        for cue in &mut self.set {
            cue.release(seconds);
        }
        self.forget(seconds);
    }

    /// Lets go of all set controls in `seconds`, and of the expression as
    /// fast as a living face does.
    pub fn relax(&mut self, seconds: f32) {
        for cue in &mut self.set {
            cue.release(seconds);
        }
        let fall = self.feels.map_or(seconds, |emotion| emotion.fade().fall);
        self.forget(fall);
    }

    /// Makes the eyes rest on `what`, or look straight ahead for None. The
    /// head turns `share` (0 to 1) of the way after them. A clip that aims
    /// the eyes goes before it.
    pub fn look_at(&mut self, what: Option<Look>, share: f32) {
        let what = what.map(|what| (what, share.clamp(0.0, 1.0)));
        // A point that moves is followed, and another thing is jumped to.
        let moves = matches!(
            (self.look, what),
            (Some((Look::Point(a), _)), Some((Look::Point(b), _))) if a.distance(b) < 0.1
        );
        if what.map(|(what, _)| what) != self.look.map(|(look, _)| look) && !moves {
            self.gaze.change();
        }
        self.look = what;
    }

    /// How much the face moves by itself.
    pub fn life(&self) -> Life {
        self.life
    }

    /// Changes how much the face moves by itself.
    pub fn set_life(&mut self, life: Life) {
        self.life = life;
    }

    /// Whether the face blinks and its eyes dart at all.
    pub fn awake(&self) -> bool {
        self.awake
    }

    pub fn set_awake(&mut self, awake: bool) {
        self.awake = awake;
    }

    /// Moves the face's time on by `seconds` and then holds it there, for
    /// films that are taken picture by picture. `run` lets it go again.
    pub fn step(&mut self, seconds: f32) {
        self.by_hand = Some(self.by_hand.unwrap_or(0.0) + f64::from(seconds));
        self.advance(seconds);
    }

    /// Lets the face's time go by itself again.
    pub fn run(&mut self) {
        self.by_hand = None;
    }

    /// Gives node `index` of the model another rest position (metres, in its
    /// parent's space), for a head whose shape changes while it is shown.
    pub fn move_rest(&mut self, index: usize, position: Vec3) {
        let balls = self.eyes.iter_mut().filter_map(|eye| eye.ball.as_mut());
        for bone in (self.drivers.iter_mut().flatten())
            .chain(self.bones.iter_mut().flatten())
            .chain(balls.map(|ball| &mut ball.bone))
            .filter(|bone| bone.index == index)
        {
            bone.rest.0 = position;
        }
    }

    /// What the face does, for the dumps and Studio.
    pub fn facts(&self) -> serde_json::Value {
        // `live` uses the look controls up to turn the eyes, so for these the
        // strength that was asked for is shown.
        let shown: serde_json::Map<String, serde_json::Value> = (self.file().controls.iter())
            .enumerate()
            .map(|(at, name)| {
                let weight = if file::LOOKS.contains(&name.as_str()) {
                    over(self.set[at].level(), self.felt[at].level())
                } else {
                    self.weights[at]
                };
                (name, weight)
            })
            .filter(|(_, weight)| weight.abs() > 0.0005)
            .map(|(name, weight)| (name.clone(), serde_json::json!(weight)))
            .collect();
        serde_json::json!({
            "drivers": self.drivers.iter().flatten().count(),
            "bones": self.bones.iter().flatten().count(),
            "visemes": self.has_visemes(),
            "life": {
                "on": self.awake,
                "blink": self.life.blink,
                "saccades": self.life.saccades,
                "lid_follow": self.life.lid_follow,
            },
            "closed": self.closed,
            "look": self.sight.map(|_| self.gaze.now),
            "head": self.pose.now,
            "wrinkles": self.wrinkles.now,
            "speech": self.presence,
            "take": self.performed(),
            "controls": shown,
        })
    }

    /// Lets `seconds` pass for speech, set controls and expressions. Called
    /// once a frame, after `say` and before `pose`, seen or not.
    pub fn advance(&mut self, seconds: f32) {
        for cue in self.set.iter_mut().chain(&mut self.felt) {
            cue.advance(seconds);
        }
        self.gaze.advance(seconds);
        if (self.fading.as_mut()).is_some_and(|fading| !fading.advance(seconds)) {
            self.fading = None;
        }
        if let Some(playing) = &mut self.playing
            && !playing.advance(seconds)
        {
            self.playing = None;
        }
        self.hold_head(seconds);
        let laughs = self.awake && self.feels == Some(Emotion::Laughing);
        (self.laughter).advance(if laughs { self.felt_by } else { 0.0 }, seconds);
        if self.said {
            self.said = false;
            self.presence = (self.presence + seconds / SPEECH_RISE_S).min(1.0);
        } else if self.presence > 0.0 {
            let was = self.presence;
            self.presence = (was - seconds / SPEECH_FALL_S).max(0.0);
            for weight in self.speech.iter_mut().chain([&mut self.seal]) {
                *weight *= self.presence / was;
            }
        }
    }

    /// Moves the head towards the pose of its expression and what it looks at.
    fn hold_head(&mut self, seconds: f32) {
        let mut to = [0.0f32; 3];
        if self.awake {
            if let Some(feels) = self.feels {
                let side = life::tilts(self.seed);
                let [turn, up, tilt] = feels.head().map(|by| by * self.felt_by);
                to = [turn * side, up, tilt * side];
            }
            if let (Some((_, share)), Some((_, sight)), Some(turner)) =
                (self.look, self.sight, &self.turner)
            {
                let off = turner.axes.angles(sight - turner.bone.rest.0);
                let [turn, up] = gaze::head_follows(off, share);
                to = [to[0] + turn, to[1] + up, to[2]];
            }
        }
        self.pose.advance(to, seconds);
    }

    /// Turns the head for its expression, what it looks at, and the small
    /// movements of somebody who holds it up.
    fn turn_head(&mut self, seconds: f64, transforms: &mut impl Transforms) {
        let Some(turner) = &mut self.turner else {
            return;
        };
        let mut turn = self.pose.now;
        let lively = self.life.saccades.clamp(0.0, 1.0);
        if self.awake && (self.look.is_some() || self.feels.is_some()) {
            for (turn, by) in turn.iter_mut().zip(life::head(self.seed, seconds)) {
                *turn += by * lively;
            }
        }
        if let Some((by, laugh)) = self.laughter.now(self.seed) {
            for (turn, swings) in turn.iter_mut().zip(laugh.head) {
                *turn += swings * by * lively;
            }
        }
        for playing in [&self.fading, &self.playing].into_iter().flatten() {
            let Some(head) = playing.head() else {
                continue;
            };
            let share = playing.share();
            let drift = if playing.take.drifts {
                life::head(self.seed, seconds).map(|by| 0.5 * by * lively)
            } else {
                [0.0; 3]
            };
            // An actor's own movement stands alone. Otherwise the head goes on
            // turning to what the face looks at.
            let toward = if playing.take.free_eyes {
                [0.0; 3]
            } else {
                turn
            };
            for (axis, turn) in turn.iter_mut().enumerate() {
                *turn += (toward[axis] + head[axis] + drift[axis] - *turn) * share;
            }
        }
        if turn.iter().all(|turn| turn.abs() < 1e-3) && turner.wrote.is_none() {
            return;
        }
        if turner.found(transforms).is_some() {
            turner.turn(turner.axes.turn(turn), transforms);
        }
    }

    /// How the laugh moves the trunk (degrees to the left, up, and tilted) and
    /// lifts the left and the right shoulder (metres). It is the laugh of the
    /// expression or the one in a performance. None for a face that does not
    /// laugh.
    fn laughs_below(&self) -> Option<([f32; 3], [f32; 2])> {
        let own = self.laughter.now(self.seed);
        let mut below = own.map(|(by, laugh)| {
            (
                laugh.trunk.map(|turn| turn * by),
                laugh.shoulders.map(|up| up * by),
            )
        });
        for playing in [&self.fading, &self.playing].into_iter().flatten() {
            let share = playing.share();
            let told = playing.laughs();
            if told.is_none() && below.is_none() {
                continue;
            }
            let still = ([0.0; 3], [0.0; 2]);
            let (turn, up) = below.unwrap_or(still);
            let (to_turn, to_up) = told.unwrap_or(still);
            below = Some((
                std::array::from_fn(|n| turn[n] + (to_turn[n] - turn[n]) * share),
                std::array::from_fn(|n| up[n] + (to_up[n] - up[n]) * share),
            ));
        }
        let lively = self.life.saccades.clamp(0.0, 1.0);
        below.map(|(turn, up)| (turn.map(|by| by * lively), up.map(|by| by * lively)))
    }

    /// Poses the eyes and the face bones. `seconds` is the time that blinks
    /// and eye movements go by.
    pub fn pose(&mut self, seconds: f64, transforms: &mut impl Transforms) {
        let file = self.solver.file();
        for (at, (driver, state)) in (self.drivers.iter())
            .zip(self.state.as_chunks_mut::<PARTS>().0)
            .enumerate()
        {
            let now = driver.and_then(|bone| {
                let now = transforms.read(bone.entity)?;
                Some(solve::moved(bone.rest, (now.translation, now.rotation)))
            });
            *state = now.unwrap_or([0.0; PARTS]);
            for (part, number) in state.iter_mut().enumerate() {
                *number = file.held(at, part, *number);
            }
        }
        self.turn_head(seconds, transforms);
        self.mix(seconds);
        self.live(seconds, transforms);
        for (state, _) in (self.state.as_chunks_mut::<PARTS>().0.iter_mut())
            .zip(&self.mouth_drivers)
            .filter(|(_, mouth)| **mouth)
        {
            for number in state {
                *number *= 1.0 - self.presence;
            }
        }
        self.wrinkles.follow(&self.weights, &self.state);
        let out = self.solver.solve(&self.state, &self.weights);
        for (bone, by) in self.bones.iter().zip(out.as_chunks::<PARTS>().0) {
            let Some(bone) = bone else { continue };
            let (translation, rotation) = solve::placed(bone.rest, by);
            transforms.set(bone.entity, |now| Transform {
                translation,
                rotation,
                ..*now
            });
        }
    }

    /// The controls' strengths from speech, set controls and expressions at
    /// `seconds`.
    fn mix(&mut self, seconds: f64) {
        // A face whose eyes never move keeps its expressions still as well.
        let lively = self.life.saccades.clamp(0.0, 1.0);
        let awake = if self.awake { lively } else { 0.0 };
        let sides = life::sides(self.seed).map(|side| 1.0 - lively * (1.0 - side));
        let [held, open] = [(SWAY, 23), (SWAY_OPEN, 24)]
            .map(|(by, salt)| 1.0 - awake * by * life::sway(self.seed, seconds, salt));
        let jaw = self.tongue.or(self.lips).map(|(_, jaw)| jaw);
        let laugh = self.laughter.now(self.seed);
        let laughs = |least: f32| {
            laugh.map_or(1.0, |(by, laugh)| {
                1.0 + awake * by * (1.0 - least) * (laugh.mouth - 1.0)
            })
        };
        let (wide, parted) = (laughs(0.0), laughs(LAUGH_PARTS));
        for (at, weight) in self.weights.iter_mut().enumerate() {
            let mut felt = self.felt[at].level();
            if felt > 0.0 {
                felt *= self.sides[at].map_or(1.0, |side| sides[side]);
                felt *= if jaw == Some(at) {
                    open * wide
                } else if self.mouth[at] == Mouth::Opens {
                    open * parted
                } else {
                    held
                };
            }
            let cue = over(self.set[at].level(), felt);
            // An expression neither opens the lips that speech holds shut
            // nor keeps the mouth from speaking.
            let cue = match self.mouth[at] {
                Mouth::Other => cue,
                Mouth::Opens => cue * (1.0 - self.seal) * (1.0 - 0.5 * self.presence),
                Mouth::Shuts => cue * (1.0 - 0.75 * self.presence),
            };
            *weight = over(self.speech[at], cue).clamp(-1.5, 1.5);
        }
        if let Some((by, laugh)) = laugh {
            for close in self.eyes.iter().filter_map(|eye| eye.close) {
                let squeezed = awake * by * laugh.eyes;
                self.weights[close] = over(self.weights[close].clamp(0.0, 1.0), squeezed);
            }
            let moves = &self.laugh_moves;
            for ((controls, shakes), most) in
                (moves.shakes.iter().zip(laugh.shakes)).zip(LAUGH_SHAKES)
            {
                for &at in controls {
                    // Past its full strength a muscle folds the skin.
                    let shaken = 1.0 + awake * by * most * (shakes - 0.4);
                    let weight = self.weights[at];
                    self.weights[at] = (weight * shaken).min(weight.max(1.0));
                }
            }
            for (controls, strength) in [
                (&moves.lids, laugh.lids),
                (&moves.lifts, laugh.lifts),
                (&moves.presses, laugh.presses),
            ] {
                for &at in controls {
                    self.weights[at] = over(self.weights[at], awake * by * strength);
                }
            }
        }
        for playing in [&self.fading, &self.playing].into_iter().flatten() {
            playing.mix(&mut self.weights);
            let held = playing.held();
            self.holds.hold(held, &mut self.weights);
            // The lips meet however far the jaw is open, and no further than
            // that, or they would go through each other.
            if let Some((toward, jaw)) = self.lips {
                let meet = LIPS_MEET.0 + LIPS_MEET.1 * self.weights[jaw].max(0.0);
                self.weights[toward] += (meet - self.weights[toward]) * held.0;
                // The lower lip only touches the teeth. A jaw that is too
                // open for that closes a little.
                let tuck = self.tuck;
                self.weights[jaw] -= (self.weights[jaw] - tuck.jaw).max(0.0) * held.1;
                let touch = (tuck.toward.0 + tuck.toward.1 * self.weights[jaw]).max(0.0);
                self.weights[toward] += (touch - self.weights[toward]) * held.1;
            }
        }
        // A tongue cannot come out through closed lips.
        if let Some((tongue, jaw)) = self.tongue {
            let least = TONGUE_JAW * self.weights[tongue].clamp(0.0, 1.0);
            self.weights[jaw] = self.weights[jaw].max(least);
        }
        // Lips that press together behind closed teeth would go through them.
        // An open jaw leaves them room.
        if let Some((toward, jaw)) = self.lips {
            let room = LIPS_SHUT + LIPS_JAW * self.weights[jaw].max(0.0);
            self.weights[toward] = self.weights[toward].min(room);
        }
    }

    /// Blinks, turns the eyes and makes the lids follow them.
    fn live(&mut self, seconds: f64, transforms: &mut impl Transforms) {
        let life = if self.awake {
            self.life
        } else {
            Life {
                blink: 0.0,
                saccades: 0.0,
                ..self.life
            }
        };
        // How far the clip closes each eye, and how far it aims them.
        let mut shut = [0.0f32; 2];
        let mut aimed = 0.0f32;
        for (eye, shut) in self.eyes.iter_mut().zip(&mut shut) {
            if let Some(lid) = eye.lid {
                let state = &self.state[lid * PARTS..(lid + 1) * PARTS];
                let by = match &eye.lid_closes {
                    Some(closes) => closes.iter().zip(state).map(|(a, b)| a * b).sum::<f32>(),
                    None => Vec3::new(state[3], state[4], state[5]).length() / LID_CLOSED,
                };
                *shut = by.clamp(0.0, 1.0);
            }
            if let Some(ball) = &mut eye.ball
                && let Some(found) = ball.found(transforms)
            {
                aimed = aimed.max(found.angle_between(ball.bone.rest.1).to_degrees());
            }
        }

        let scripted = self.playing.as_ref().map(|playing| {
            (
                playing.share(),
                playing.gaze().unwrap_or([0.0; 2]),
                playing.take.blinks,
                playing.take.darts,
                playing.take.free_eyes,
            )
        });
        let blink = match scripted {
            Some((_, _, false, ..)) => self.playing.as_ref().map_or(0.0, take::Playing::lids),
            _ => self.blink(seconds, shut, life.blink),
        };
        let mut open = 1.0f32;
        for ((eye, &shut), closed) in self.eyes.iter().zip(&shut).zip(&mut self.closed) {
            *closed = shut;
            if let Some(close) = eye.close {
                // What the clip and a smile already closed is not closed again.
                let narrowed = (eye.narrows.iter())
                    .map(|&(at, share)| self.weights[at].clamp(0.0, 1.0) * share)
                    .sum::<f32>();
                let more = over(self.weights[close].clamp(0.0, 1.0), blink) * (1.0 - shut);
                self.weights[close] = more * (1.0 - narrowed.min(1.0));
                *closed = shut + more;
                for meet in &eye.meet {
                    let muscle = self.weights[meet.muscle].clamp(0.0, 1.0);
                    self.weights[meet.control] = *closed * muscle;
                }
            }
            for against in eye.against.into_iter().flatten() {
                self.weights[against] *= 1.0 - *closed;
            }
            open = open.min(1.0 - *closed);
        }

        let (from, to) = AIMED_DEG;
        let still = (shut[0].max(shut[1]) - CLIP_STILLS.0) / (CLIP_STILLS.1 - CLIP_STILLS.0);
        let own = (1.0 - smooth((aimed - from) / (to - from))) * (1.0 - smooth(still));
        let free = matches!(scripted, Some((.., true)));
        let to = (self.sight.filter(|_| self.awake && !free)).and_then(|(sight, _)| {
            let angles = |eye: &Eye| {
                let ball = eye.ball.as_ref()?;
                Some(ball.axes.angles(sight - ball.bone.rest.0))
            };
            Some([angles(&self.eyes[0])?, angles(&self.eyes[1])?])
        });
        // Eyes that a take aims by itself start from looking straight ahead.
        let ahead = free.then_some([[0.0; 2]; 2]);
        (self.gaze).aim(to.or(ahead), [self.eyes[0].reach, self.eyes[1].reach]);
        let mut dart = if matches!(scripted, Some((_, _, _, false, _))) {
            [0.0; 2]
        } else if to.is_some() {
            life::attend(self.seed, seconds, life.saccades * own)
        } else {
            life::saccade(self.seed, seconds, life.saccades * own * open)
        };
        if let Some((share, by, ..)) = scripted {
            // Without a place to look at, the eyes stay on whoever listens
            // while the take moves the head.
            let head = match &self.playing {
                Some(playing) if to.is_none() && !free => playing.head().unwrap_or([0.0; 3]),
                _ => [0.0; 3],
            };
            dart = [0, 1].map(|axis| dart[axis] + (by[axis] - head[axis]) * share);
        }
        for ((eye, closed), gaze) in (self.eyes.iter_mut().zip(self.closed)).zip(self.gaze.now) {
            let mut asked = [0.0; 4];
            for ((asked, look), reach) in asked.iter_mut().zip(eye.look).zip(eye.reach) {
                if let Some(look) = look {
                    *asked = self.weights[look].clamp(0.0, 1.0) * reach;
                    self.weights[look] = 0.0;
                }
            }
            let Some(ball) = &mut eye.ball else { continue };
            // Eyes that are told to look somewhere leave what they rest on.
            let told = asked.iter().sum::<f32>();
            let own = own * (1.0 - smooth(told / LOOK_UP_DEG));
            let side = asked[0] - asked[1] + dart[0] + gaze[0] * own;
            let up = asked[2] - asked[3] + dart[1] + gaze[1] * own;
            let up = up - up.max(0.0) * SHUT_LOWERS * closed;
            let turn = if side == 0.0 && up == 0.0 {
                Quat::IDENTITY
            } else {
                ball.axes.turn([side, up, 0.0])
            };
            let Some(turned) = ball.turn(turn, transforms) else {
                continue;
            };

            // Closed lids meet in one place, wherever the eye looks.
            let deep = smooth((-up - LIDS_LAG_DEG.0) / (LIDS_LAG_DEG.1 - LIDS_LAG_DEG.0));
            let lag = if up < 0.0 && !eye.meet.is_empty() {
                LIDS_LAG + (1.0 - LIDS_LAG) * deep
            } else {
                1.0
            };
            let follow = life.lid_follow * (1.0 - closed) * lag;
            if self.lids_follow {
                if let Some(driver) = ball.driver {
                    let rest = (Vec3::ZERO, ball.bone.rest.1);
                    let by = solve::moved(rest, (Vec3::ZERO, turned));
                    let file = self.solver.file();
                    let state = &mut self.state[driver * PARTS..][..PARTS];
                    for (part, (state, by)) in state.iter_mut().zip(by).enumerate().skip(3) {
                        *state = file.held(driver, part, by * follow);
                    }
                }
            } else {
                let turn = solve::turn_vector(turned * ball.bone.rest.1.inverse());
                let side = turn.dot(ball.axes.up).to_degrees();
                let up = turn.dot(ball.axes.right).to_degrees();
                for ((look, reach), by) in (eye.look.into_iter().zip(eye.reach))
                    .zip([side, -side, up, -up])
                    .filter(|(_, by)| *by > 0.0)
                {
                    if let Some(look) = look {
                        self.weights[look] = (by / reach).min(1.0) * follow;
                    }
                }
            }
        }
    }

    /// How far the face's own blink closes the eyes at `seconds`, while the
    /// clip closes them by `shut`.
    fn blink(&mut self, seconds: f64, shut: [f32; 2], rate: f32) -> f32 {
        // The time went back: a clip was wound back or another game loaded.
        if self.clip_blink.is_some_and(|(_, until)| until > seconds) {
            self.clip_blink = None;
        }
        if shut[0].max(shut[1]) > CLIP_BLINK {
            let since = match self.clip_blink {
                Some((since, until)) if seconds - until < AFTER_CLIP_S => since,
                _ => seconds,
            };
            self.clip_blink = Some((since, seconds));
        }
        let Some(blink) = self.own_blink(seconds, rate) else {
            return 0.0;
        };
        // One that began before the clip's own goes on, so the lids never
        // jump.
        let after_clip = self.clip_blink.is_some_and(|(since, until)| {
            blink.since >= since && blink.since < until + AFTER_CLIP_S
        });
        if after_clip { 0.0 } else { blink.closed }
    }

    /// The face's own blink at `seconds`. People keep their eyes open while a
    /// smile comes up, and blink as it fades. A laughing face does not blink,
    /// because its eyes are narrow and would seem to open again and again.
    fn own_blink(&mut self, seconds: f64, rate: f32) -> Option<life::Blink> {
        let blink = life::blink(self.seed, seconds, rate);
        if rate <= 0.0 {
            return blink;
        }
        let Some((begins, since)) = &mut self.smile else {
            return blink;
        };
        let since = *since.get_or_insert(seconds);
        // The time went back: a clip was wound back or another game loaded.
        if since > seconds {
            self.smile = None;
            return blink;
        }
        let quiet = if !*begins {
            SMILE_ENDS_S
        } else if self.feels == Some(Emotion::Laughing) {
            f64::INFINITY
        } else {
            SMILE_STARES_S
        };
        let own = blink.filter(|blink| blink.since < since || blink.since >= since + quiet);
        if *begins || own.is_some() {
            return own;
        }
        let since = since + SMILE_BLINK_S;
        let closed = life::closing(seconds - since);
        (closed > 0.0).then_some(life::Blink { since, closed })
    }
}

/// The size of a control's movement. A millimetre counts as much as a turn of
/// about one degree.
fn size(column: &[f32]) -> f32 {
    const TURN_PER_M: f32 = 20.0;
    let squares = (column.iter().enumerate()).map(|(row, number)| {
        let scale = if row % PARTS < 3 { TURN_PER_M } else { 1.0 };
        (number * scale).powi(2)
    });
    squares.sum::<f32>().sqrt()
}

/// How much each number of driver `lid` closes the eye that control `close`
/// closes, from how far both move the same face bones the same way.
fn lid_closes(file: &FaceFile, lid: usize, close: usize) -> Option<[f32; PARTS]> {
    // A millimetre counts as much as a turn of about one degree.
    const TURN_PER_M: f32 = 20.0;
    let weigh = |a: &[f32], b: &[f32]| -> f32 {
        (a.iter().zip(b).enumerate())
            .map(|(row, (a, b))| {
                let scale = if row % PARTS < 3 { TURN_PER_M } else { 1.0 };
                a * b * scale * scale
            })
            .sum()
    };
    let closed = file.control_column(close);
    let whole = weigh(closed, closed);
    (whole > 0.0)
        .then(|| std::array::from_fn(|part| weigh(file.follow_column(lid, part), closed) / whole))
}

/// The performance of the voice line `voice`, from the line file that a mod
/// brings for it (`lines/<voice>.kjkline`, docs/FACE.md).
pub fn line_take(resolver: &vfs::resolver::Resolver, voice: &str) -> Option<std::sync::Arc<Take>> {
    let name = format!("lines/{}.kjkline", voice.to_ascii_lowercase());
    let (_, bytes) = resolver.mod_file(&name)?;
    let line = bytes.and_then(|bytes| {
        let text = String::from_utf8(bytes).map_err(|error| error.to_string())?;
        Line::parse(&text)
    });
    match line {
        Ok(line) => Some(std::sync::Arc::new(face_act::perform(&line))),
        Err(why) => {
            bevy::log::warn!("{name} is not used: {why}");
            None
        }
    }
}

/// Reads the face file of `ir`, the model `name`, if it has face bones and a
/// mod brings one.
pub fn attach(resolver: &vfs::resolver::Resolver, name: &str, ir: &mut ModelIr) {
    let has_bones = (ir.nodes.iter()).any(|node| {
        (node.name.get(..asset_odyssey::face::BONE_PREFIX.len()))
            .is_some_and(|start| start.eq_ignore_ascii_case(asset_odyssey::face::BONE_PREFIX))
    });
    if !has_bones {
        return;
    }
    ir.face = file::load(resolver, name).map(|file| FaceIr {
        file,
        life: crate::model_file::load(resolver, name)
            .map_or(Life::default(), |settings| settings.life),
    });
}

/// How many heads have a face file, how many of them were posed in the last
/// frame, and how long (microseconds) that took.
#[derive(Resource, Debug, Default, Clone, Copy)]
pub struct FaceCost {
    pub heads: usize,
    pub posed: usize,
    pub micros: f32,
}

/// Where the face bones are posed: after everything that moves a driver,
/// before the transforms are propagated to the skin, the shadows and the ray
/// tracing.
#[derive(SystemSet, Debug, Clone, PartialEq, Eq, Hash)]
pub struct FacesPosed;

pub struct FaceRigPlugin;

impl Plugin for FaceRigPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<FaceCost>()
            .init_resource::<wrinkles::FaceWrinkles>()
            .add_systems(
                PostUpdate,
                (wrinkles::gather, wrinkles::upload)
                    .chain()
                    .after(FacesPosed),
            );
        app.add_systems(
            PostUpdate,
            pose_faces
                .in_set(FacesPosed)
                .after(crate::play_view::Drawn)
                .after(crate::scene::OwnFxPosed)
                .after(crate::scene::OwnFxDrawn)
                .after(crate::loose_parts::PosesBones)
                .before(bevy::transform::TransformSystems::Propagate),
        )
        .add_systems(Last, rest_trunks);
    }
}

/// Whether a camera at `at` looking along `ahead` sees a ball round `center`
/// large enough. `half` is half the angle (radians) between the corners of
/// its picture, and `focal` the pixels of a metre seen from a metre away.
pub fn seen(
    (at, ahead): (Vec3, Vec3),
    (half, focal): (f32, f32),
    center: Vec3,
    radius: f32,
) -> bool {
    let to = center - at;
    let distance = to.length();
    if distance <= radius * 3.0 {
        return true;
    }
    if focal * 2.0 * radius / distance < LEAST_PX {
        return false;
    }
    // A tenth of a radian more, for a camera that turns fast.
    ahead.angle_between(to) <= half + (radius / distance).asin() + 0.1
}

type Cameras<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static Camera,
        &'static Projection,
        &'static GlobalTransform,
        Has<ChildOf>,
    ),
>;

/// Gives the bodies of laughing people the pose of their clips again. What is
/// drawn was worked out from the pose before that.
fn rest_trunks(mut rigs: Query<&mut FaceRig>, mut transforms: Query<&mut Transform>) {
    for mut rig in &mut rigs {
        if rig.trunk.is_some()
            && let Some(trunk) = &mut rig.bypass_change_detection().trunk
        {
            trunk.rest(&mut transforms);
        }
    }
}

/// Poses every face that a camera sees. A head that is hidden, out of sight
/// or far off keeps the pose it has.
fn pose_faces(
    (time, held, presented): (
        Res<Time>,
        Option<Res<console::AnimationTime>>,
        Option<Res<PresentedSnapshot>>,
    ),
    cameras: Cameras,
    places: Query<&GlobalTransform>,
    (parents, models, scenes): (
        Query<&ChildOf>,
        Query<&SceneModel>,
        Option<Res<ActiveScenes>>,
    ),
    mut rigs: Query<(Entity, &mut FaceRig, Option<&InheritedVisibility>)>,
    mut transforms: Query<&mut Transform>,
    mut cost: ResMut<FaceCost>,
) {
    if rigs.is_empty() {
        if cost.heads > 0 {
            *cost = FaceCost::default();
        }
        return;
    }
    let started = Instant::now();
    let seconds = (held.and_then(|held| held.0.map(f64::from)))
        .or_else(|| presented.map(|presented| crate::sim_host::view_ms(&presented.0) / 1000.0))
        .unwrap_or_else(|| time.elapsed_secs_f64());
    // The camera that shows the scene, for faces that look at the viewer.
    let viewer = (cameras.iter())
        .filter(|(_, camera, projection, ..)| {
            camera.is_active && matches!(projection, Projection::Perspective(_))
        })
        .min_by_key(|(_, camera, ..)| camera.order)
        .map(|(entity, _, _, global, child)| {
            let own = (transforms.get(entity).ok()).filter(|_| !child);
            own.map_or_else(|| global.translation(), |own| own.translation)
        });
    let (mut heads, mut posed) = (0, 0);
    for (root, mut rig, visible) in &mut rigs {
        heads += 1;
        if rig.by_hand.is_none() {
            rig.advance(time.delta_secs());
        }
        if visible.is_some_and(|visible| !visible.get()) {
            continue;
        }
        let place = rig.head.and_then(|head| places.get(head).ok());
        let in_view = place.is_none_or(|place| {
            let radius = HEAD_M * place.scale().max_element();
            let mut any = false;
            for (entity, camera, projection, global, child) in &cameras {
                if !camera.is_active {
                    continue;
                }
                any = true;
                let Projection::Perspective(lens) = projection else {
                    return true;
                };
                let up = (lens.fov / 2.0).tan();
                let half = (up * (1.0 + lens.aspect_ratio * lens.aspect_ratio).sqrt()).atan();
                let height = camera.physical_viewport_size().map_or(1080, |size| size.y);
                // The camera's own transform is this frame's already. The
                // global one is the last frame's, before a cut perhaps.
                let own = (transforms.get(entity).ok()).filter(|_| !child);
                let (at, ahead) = own.map_or_else(
                    || (global.translation(), Vec3::from(global.forward())),
                    |own| (own.translation, Vec3::from(own.forward())),
                );
                let lens = (half, height as f32 / 2.0 / up);
                if seen((at, ahead), lens, place.translation(), radius) {
                    return true;
                }
            }
            // Without a camera there is nothing to go by.
            !any
        });
        if in_view {
            posed += 1;
            let seconds = rig.by_hand.unwrap_or(seconds);
            rig.sight = rig.look.and_then(|(look, _)| {
                let at = match look {
                    Look::Viewer => viewer?,
                    Look::Point(at) => at,
                };
                let within = |bone: Option<Entity>| {
                    let place = places.get(bone?).ok()?.affine();
                    Some(place.inverse().transform_point3(at)).filter(|at| at.is_finite())
                };
                let eyes = within(rig.eyes[0].ball.as_ref()?.parent)?;
                let turner = rig.turner.as_ref().and_then(|turner| within(turner.parent));
                Some((eyes, turner.unwrap_or(eyes)))
            });
            rig.pose(seconds, &mut transforms);
            if let Some((turn, up)) = rig.laughs_below() {
                if !(rig.trunk.as_ref()).is_some_and(|trunk| trunk.stands(&transforms)) {
                    rig.trunk = (scenes.as_ref())
                        .and_then(|scenes| trunk::Trunk::under(root, &parents, &models, scenes));
                }
                if let Some(trunk) = &mut rig.trunk {
                    trunk.shake(turn, up, &mut transforms);
                }
            }
        }
    }
    *cost = FaceCost {
        heads,
        posed,
        micros: started.elapsed().as_secs_f32() * 1e6,
    };
}
