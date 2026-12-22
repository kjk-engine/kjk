//! Heads with face bones of their own (docs/FACE.md). Their skin hangs on
//! bones named `fx_00` and so on, which no clip mentions. Once everything
//! else has posed the head, `pose` computes them from the bones that the
//! clips do move (the drivers), from the controls that speech and
//! expressions set, and from what a living face does by itself. A head
//! without a face file is left as it was.

pub mod cues;
pub mod file;
pub mod life;
pub mod solve;
pub mod wrinkles;

use std::time::Instant;

use asset_odyssey::face::{FaceFile, FaceIr, Life, MOUTH_DRIVERS, PARTS};
use asset_odyssey::model::ModelIr;
use bevy::camera::{Camera, Projection};
use bevy::prelude::*;
use fmt_odyssey::lip::Lip;

use crate::sim_host::PresentedSnapshot;
use crate::speech::{Envelope, Visemes};
use crate::transforms::Transforms;

pub use cues::{Cue, Emotion, Fade};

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

/// The furthest that `lips_toward` goes with a closed jaw, and how much further
/// each whole `jaw_drop` lets it go. Measured on the male and the female face.
const LIPS_SHUT: f32 = 0.5;
const LIPS_JAW: f32 = 0.8;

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
    driver: Option<usize>,
    /// The head's up and its right, in the space of the bone's parent.
    up: Vec3,
    right: Vec3,
    /// The turn this rig left on the bone, and the one it found there. A
    /// bone that still has the first was not posed since.
    wrote: Option<(Quat, Quat)>,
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
    drivers: Vec<Option<Bone>>,
    /// The drivers that the games' `talk` clip moves.
    mouth_drivers: Vec<bool>,
    bones: Vec<Option<Bone>>,
    /// The node the face bones hang on, for where the head is.
    head: Option<Entity>,
    eyes: [Eye; 2],
    /// Whether `follow` makes the skin follow the eyeballs.
    lids_follow: bool,
    mouth: Vec<Mouth>,
    /// The controls that press the lips together and that drop the jaw.
    lips: Option<(usize, usize)>,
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
    /// When the clip began and ended closing the lids, last.
    clip_blink: Option<(f64, f64)>,
    state: Vec<f32>,
    weights: Vec<f32>,
    /// How far each eye is closed, for `facts`.
    closed: [f32; 2],
    /// The wrinkles that the face's movement makes.
    pub wrinkles: wrinkles::Wrinkles,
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
            let parent = ir.nodes[bone.index]
                .parent
                .map_or(Quat::IDENTITY, |parent| {
                    let world = crate::scene::to_mat4(&ir.nodes[parent].world);
                    world.to_scale_rotation_translation().1
                });
            Some(Eyeball {
                bone,
                driver: file.driver_named(name),
                up: parent.inverse() * Vec3::Z,
                right: parent.inverse() * Vec3::X,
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
            drivers,
            mouth_drivers: (file.drivers.iter())
                .map(|name| MOUTH_DRIVERS.contains(&name.as_str()))
                .collect(),
            bones,
            head,
            eyes,
            lids_follow,
            mouth: (file.controls.iter()).map(|name| Mouth::of(name)).collect(),
            lips: (file.control_named("lips_toward")).zip(file.control_named("jaw_drop")),
            tongue: (file.control_named("tongue_out")).zip(file.control_named("jaw_drop")),
            visemes: Visemes::new(file),
            speech: vec![0.0; controls],
            said: false,
            presence: 0.0,
            seal: 0.0,
            set: vec![Cue::default(); controls],
            felt: vec![Cue::default(); controls],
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
    /// shown before fades out meanwhile.
    pub fn show(&mut self, emotion: Emotion, amount: f32, fade: Fade) {
        for (name, cue) in self.solver.file().controls.iter().zip(&mut self.felt) {
            let strength = emotion.strength(name) * amount;
            if strength > 0.0 {
                cue.set(strength, fade);
            } else {
                cue.release(fade.rise);
            }
        }
    }

    /// Lets go of all set controls and of the expression in `seconds`.
    pub fn clear(&mut self, seconds: f32) {
        for cue in self.set.iter_mut().chain(&mut self.felt) {
            cue.release(seconds);
        }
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
            "wrinkles": self.wrinkles.now,
            "speech": self.presence,
            "controls": shown,
        })
    }

    /// Lets `seconds` pass for speech, set controls and expressions. Called
    /// once a frame, after `say` and before `pose`, seen or not.
    pub fn advance(&mut self, seconds: f32) {
        for cue in self.set.iter_mut().chain(&mut self.felt) {
            cue.advance(seconds);
        }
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
        self.mix();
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

    /// The controls' strengths from speech, set controls and expressions.
    fn mix(&mut self) {
        for (at, weight) in self.weights.iter_mut().enumerate() {
            let cue = over(self.set[at].level(), self.felt[at].level());
            // An expression neither opens the lips that speech holds shut
            // nor keeps the mouth from speaking.
            let cue = match self.mouth[at] {
                Mouth::Other => cue,
                Mouth::Opens => cue * (1.0 - self.seal) * (1.0 - 0.5 * self.presence),
                Mouth::Shuts => cue * (1.0 - 0.75 * self.presence),
            };
            *weight = over(self.speech[at], cue).clamp(-1.5, 1.5);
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
                && let Some(now) = transforms.read(ball.bone.entity)
            {
                let found = match ball.wrote {
                    Some((wrote, found)) if wrote == now.rotation => found,
                    _ => now.rotation,
                };
                ball.wrote = Some((now.rotation, found));
                aimed = aimed.max(found.angle_between(ball.bone.rest.1).to_degrees());
            }
        }

        let blink = self.blink(seconds, shut, life.blink);
        let mut open = 1.0f32;
        for ((eye, &shut), closed) in self.eyes.iter().zip(&shut).zip(&mut self.closed) {
            *closed = shut;
            if let Some(close) = eye.close {
                // What the clip already closed is not closed again.
                let more = over(self.weights[close].clamp(0.0, 1.0), blink) * (1.0 - shut);
                self.weights[close] = more;
                *closed = shut + more;
            }
            for against in eye.against.into_iter().flatten() {
                self.weights[against] *= 1.0 - *closed;
            }
            open = open.min(1.0 - *closed);
        }

        let (from, to) = AIMED_DEG;
        let still = (shut[0].max(shut[1]) - CLIP_STILLS.0) / (CLIP_STILLS.1 - CLIP_STILLS.0);
        let free = (1.0 - smooth((aimed - from) / (to - from))) * (1.0 - smooth(still)) * open;
        let dart = life::saccade(self.seed, seconds, life.saccades * free);
        for (eye, closed) in self.eyes.iter_mut().zip(self.closed) {
            let mut asked = [0.0; 4];
            for ((asked, look), reach) in asked.iter_mut().zip(eye.look).zip(eye.reach) {
                if let Some(look) = look {
                    *asked = self.weights[look].clamp(0.0, 1.0) * reach;
                    self.weights[look] = 0.0;
                }
            }
            let Some(ball) = &mut eye.ball else { continue };
            let Some((_, found)) = ball.wrote else {
                continue;
            };
            let side = asked[0] - asked[1] + dart[0];
            let up = asked[2] - asked[3] + dart[1];
            let turned = if side == 0.0 && up == 0.0 {
                found
            } else {
                let turn = Quat::from_axis_angle(ball.up, side.to_radians())
                    * Quat::from_axis_angle(ball.right, up.to_radians());
                (turn * found).normalize()
            };
            transforms.set(ball.bone.entity, |now| Transform {
                rotation: turned,
                ..*now
            });
            ball.wrote = Some((turned, found));

            // Closed lids meet in one place, wherever the eye looks.
            let follow = life.lid_follow * (1.0 - closed);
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
                let side = turn.dot(ball.up).to_degrees();
                let up = turn.dot(ball.right).to_degrees();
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
        let Some(blink) = life::blink(self.seed, seconds, rate) else {
            return 0.0;
        };
        // One that began before the clip's own goes on, so the lids never
        // jump.
        let after_clip = self.clip_blink.is_some_and(|(since, until)| {
            blink.since >= since && blink.since < until + AFTER_CLIP_S
        });
        if after_clip { 0.0 } else { blink.closed }
    }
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
        );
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
    mut rigs: Query<(&mut FaceRig, Option<&InheritedVisibility>)>,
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
    let (mut heads, mut posed) = (0, 0);
    for (mut rig, visible) in &mut rigs {
        heads += 1;
        rig.advance(time.delta_secs());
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
            rig.pose(seconds, &mut transforms);
        }
    }
    *cost = FaceCost {
        heads,
        posed,
        micros: started.elapsed().as_secs_f32() * 1e6,
    };
}
