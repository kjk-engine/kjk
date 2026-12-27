//! The Immersive conversation style's camera (`crate::immersive`), over the
//! player's own shoulder. It shows this player's screen only: the sim and
//! its aim never see it.
//!
//! - It films the lines whose camera the engine picks itself
//!   (`play_view::ShotKind::Dialog`). The player's character stands at one
//!   side of the picture and the person it talks to a little left of the
//!   middle, so the replies at the right cover neither face.
//! - It never cuts between those lines. It moves a little nearer while the
//!   replies are up, and turns to whoever speaks next (`Spring`).
//! - At each line it takes the shoulder and the distance from which walls
//!   and other people do not stand in the way (`Shoulder::choose`). It does
//!   so again during a line when someone stays in its way.
//! - A line with a camera of the story's keeps that camera, and the change
//!   to it and from it is a cut.
//! - When a conversation starts, the camera eases from where it followed the
//!   player to the shoulder. When it ends, the camera eases back (`Ease`).
//!   Both go around the character's head, never through it.
//! - A player in first person looks through the own eyes instead, at whoever
//!   speaks (`ImmersiveCamera::gaze`).
//!
//! Lengths are metres in game space (Z up) and angles are degrees.

use bevy::math::{Vec2, Vec3};

use crate::fp_hands::smoothstep;
use crate::gait::wrap;
use crate::play_view::TalkShot;

/// How long the camera takes from the gameplay camera to the shoulder, and
/// back (seconds).
const IN_S: f32 = 0.8;
const OUT_S: f32 = 0.7;
/// How long the camera takes to settle after what it films changes.
const SETTLE_S: f32 = 0.55;
/// How long the own eyes take to turn to whoever speaks next, and how far
/// (degrees) below their eyes the middle of the picture is.
const TURN_S: f32 = 0.8;
const UNDER_EYES: f32 = 4.0;
/// How long someone stands in the way before the camera moves.
const CROWDED_S: f32 = 0.4;
/// How much of the person filmed the picture shows from top to bottom
/// (metres), and the narrowest and the widest vertical field of view for it.
/// A narrower one would leave the player's shoulder out of the picture.
const SEEN: f32 = 1.9;
const FOV: [f32; 2] = [27.0, 44.0];

/// A `shot` of the game's own cameras without the bars over and under it. The
/// games made these shots for a screen of 4:3 with bars, and past them the
/// edges of the set come into the picture. So a wider screen shows what was as
/// wide as the picture there, and less above and below it.
pub fn unbarred((eye, angles, fov): TalkShot, aspect: f32) -> TalkShot {
    const MADE_FOR: f32 = 4.0 / 3.0;
    /// How much of the height the bars leave free.
    const FREE: f32 = 0.578;
    let part = (MADE_FOR / aspect).clamp(FREE, 1.0);
    let half = (fov.to_radians() / 2.0).tan() * part;
    (eye, angles, 2.0 * half.atan().to_degrees())
}
/// The aspect ratio `Part::place` is for. In a narrower window the camera
/// stands less far to the side, down to `NARROWEST` of the usual distance,
/// so the picture's edge does not cut off the player's head.
const ASPECT: f32 = 16.0 / 9.0;
const NARROWEST: f32 = 0.6;
/// The farthest and the nearest someone the player talks to stands from the
/// player's head, across the ground, and the most one of them is above the
/// other. Anyone else is filmed with the engine's own shot.
const APART: [f32; 2] = [0.35, 7.0];
const ABOVE: f32 = 2.5;
/// The farthest a camera of the story's stands from the gameplay camera to
/// ease back to it. From farther away the camera cuts.
const STORY_REACH: f32 = 8.0;
/// The distances tried, as shares of the usual one, the first the liked one.
const NEARER: [f32; 3] = [1.0, 0.75, 0.5];
/// How near a person's middle may stand to the line from the camera to the
/// face it films, and how tall a person is.
const PERSON: f32 = 0.42;
const PERSON_TALL: f32 = 2.0;

/// Where the camera stands from the player's head, and how it is turned
/// from the other person's: how far behind, how far to the side, how far up,
/// how far the other person stands left of the middle, and how far above it.
type Place = [f32; 5];

/// What the player does while a line is filmed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Part {
    Listens,
    /// The replies are up.
    Answers,
    /// The reply the player's character took is shown before it runs.
    Speaks,
}

impl Part {
    fn place(self) -> Place {
        match self {
            Part::Listens => [1.55, 0.52, 0.1, 3.2, 5.5],
            Part::Answers => [1.4, 0.52, 0.08, 3.8, 5.0],
            Part::Speaks => [1.35, 0.8, 0.06, -4.0, 3.5],
        }
    }
}

/// A line to film over the player's shoulder.
pub struct Scene<'a> {
    /// The player's own head and the other person's.
    pub heads: [Vec3; 2],
    pub part: Part,
    /// The line, so its start is known.
    pub line: (u32, u64, bool),
    /// Where the other people near stand (their soles).
    pub people: &'a [Vec3],
    /// Where the camera's box stops on its way from one point to another.
    pub stop: &'a dyn Fn(Vec3, Vec3) -> Vec3,
    /// How far the player looks to the side and down (`Immersive::look`).
    pub look: [f32; 2],
    /// The picture's width beside its height.
    pub aspect: f32,
    pub seconds: f32,
}

/// The view angles along `to`.
fn along(to: Vec3) -> [f32; 3] {
    let pitch = -to.z.atan2(to.truncate().length());
    [pitch.to_degrees(), to.y.atan2(to.x).to_degrees(), 0.0]
}

/// Values that follow others smoothly, with no jump in how fast they move
/// (a critically damped spring).
struct Spring<const N: usize> {
    at: [f32; N],
    speed: [f32; N],
}

impl<const N: usize> Spring<N> {
    fn new(at: [f32; N]) -> Self {
        let speed = [0.0; N];
        Spring { at, speed }
    }

    fn follow(&mut self, to: [f32; N], settle_s: f32, seconds: f32) {
        let stiff = 4.0 / settle_s;
        let kept = (-stiff * seconds).exp();
        for ((at, speed), to) in self.at.iter_mut().zip(&mut self.speed).zip(to) {
            let off = *at - to;
            let push = (*speed + stiff * off) * seconds;
            *at = to + (off + push) * kept;
            *speed = (*speed - stiff * push) * kept;
        }
    }
}

/// The camera over the player's shoulder, line after line.
struct Shoulder {
    /// The two heads and the camera's place, as eased.
    spring: Spring<11>,
    /// The shoulder it stands behind (1 the right, -1 the left) and its
    /// distance, one of `NEARER`.
    chosen: (f32, f32),
    line: (u32, u64, bool),
    crowded_s: f32,
    /// How much of the way from the head to its place is free of walls. It
    /// shortens at once and lengthens smoothly.
    free: f32,
}

/// The heads and the place `scene` asks for, from the shoulder `chosen`.
fn wanted(scene: &Scene, (side, nearer): (f32, f32)) -> [f32; 11] {
    let [own, other] = scene.heads;
    let [back, out, up, aside, down] = scene.part.place();
    // Nearer, the camera stands less far to the side too, but still past
    // the character's shoulder.
    let fits = (scene.aspect / ASPECT).clamp(NARROWEST, 1.0);
    let out = side * out * nearer.max(0.8) * fits;
    [
        own.x,
        own.y,
        own.z,
        other.x,
        other.y,
        other.z,
        back * nearer,
        out,
        up,
        aside,
        down,
    ]
}

/// The two heads and the camera's eye for the values of `Shoulder::spring`.
fn standing(at: &[f32; 11]) -> (Vec3, Vec3, Vec3) {
    let (own, other) = (Vec3::from_slice(at), Vec3::from_slice(&at[3..]));
    let ahead = (other - own).truncate().normalize_or(Vec2::X);
    let right = Vec2::new(ahead.y, -ahead.x);
    let eye = own + (right * at[7] - ahead * at[6]).extend(at[8]);
    (own, other, eye)
}

impl Shoulder {
    fn new(scene: &Scene) -> Shoulder {
        let chosen = Self::choose(scene, (1.0, 1.0));
        Shoulder {
            spring: Spring::new(wanted(scene, chosen)),
            chosen,
            line: scene.line,
            crowded_s: 0.0,
            free: 1.0,
        }
    }

    /// How much stands in the way of the camera at `chosen`: walls behind
    /// the player, and walls or people before the face it films. Under 1,
    /// nothing worth a move does.
    fn trouble(scene: &Scene, chosen: (f32, f32)) -> f32 {
        let (own, other, eye) = standing(&wanted(scene, chosen));
        let short = (scene.stop)(own, eye).distance(eye) / own.distance(eye).max(0.01);
        let hidden = (scene.stop)(eye, other).distance(other) > PERSON;
        let sight = (other - eye).truncate();
        // Nobody stands inside the person filmed.
        let long = (sight.length() - PERSON).max(0.0);
        let sight = sight.normalize_or(Vec2::X);
        let crowd = scene.people.iter().any(|soles| {
            let from = (*soles - eye).truncate();
            let near = sight * from.dot(sight).clamp(0.0, long);
            (0.0..PERSON_TALL).contains(&(eye.z - soles.z)) && from.distance(near) < PERSON
        });
        4.0 * short + if hidden { 3.0 } else { 0.0 } + if crowd { 2.0 } else { 0.0 }
    }

    /// The shoulder and the distance with the least in the way. The camera
    /// changes from `now` only for a better view.
    fn choose(scene: &Scene, now: (f32, f32)) -> (f32, f32) {
        let cost = |(side, nearer): (f32, f32)| {
            let moved = if side == now.0 { 0.0 } else { 0.4 };
            Self::trouble(scene, (side, nearer)) + (1.0 - nearer) + moved
        };
        [now.0, -now.0]
            .into_iter()
            .flat_map(|side| NEARER.map(|nearer| (side, nearer)))
            .min_by(|a, b| cost(*a).total_cmp(&cost(*b)))
            .unwrap_or(now)
    }

    fn film(&mut self, scene: &Scene) -> TalkShot {
        let crowded = Self::trouble(scene, self.chosen) >= 1.0;
        self.crowded_s = if crowded {
            self.crowded_s + scene.seconds
        } else {
            0.0
        };
        if self.line != scene.line || self.crowded_s > CROWDED_S {
            self.line = scene.line;
            self.crowded_s = 0.0;
            self.chosen = Self::choose(scene, self.chosen);
        }
        let to = wanted(scene, self.chosen);
        self.spring.follow(to, SETTLE_S, scene.seconds);
        let (own, other, eye) = standing(&self.spring.at);
        let free = (scene.stop)(own, eye).distance(own) / eye.distance(own).max(0.01);
        let longer = self.free + scene.seconds / SETTLE_S;
        self.free = free.min(longer).clamp(0.0, 1.0);
        let eye = own.lerp(eye, self.free);
        let [pitch, yaw, _] = along(other - eye);
        let [.., aside, down] = self.spring.at;
        let [side, low] = scene.look;
        let angles = [pitch + down + low, yaw - aside + side, 0.0];
        let fov = 2.0 * (SEEN / 2.0).atan2(other.distance(eye)).to_degrees();
        (eye.to_array(), angles, fov.clamp(FOV[0], FOV[1]))
    }
}

/// A shot as seen from a head: how far across and which way the eye stands
/// from it, how far above, and how the view is turned from that way.
#[derive(Clone, Copy)]
struct Around {
    out: f32,
    turn: f32,
    up: f32,
    look: [f32; 3],
    fov: f32,
}

impl Around {
    /// `shot` around `head`, and what is left of its eye: the way from an
    /// eye in the head itself is behind the view.
    fn of(head: Vec3, (eye, angles, fov): TalkShot) -> (Around, Vec3) {
        let eye = Vec3::from_array(eye);
        let from = eye - head;
        let out = from.truncate().length();
        let turn = if out < 0.25 {
            angles[1] + 180.0
        } else {
            from.y.atan2(from.x).to_degrees()
        };
        let around = Around {
            out,
            turn,
            up: from.z,
            look: [angles[0], angles[1] - turn, angles[2]],
            fov,
        };
        (around, eye - around.eye(head))
    }

    fn eye(self, head: Vec3) -> Vec3 {
        let across = Vec2::from_angle(self.turn.to_radians()) * self.out;
        head + across.extend(self.up)
    }

    /// `by` of the way from here to `to`, each angle the short way round.
    fn toward(self, to: Around, by: f32) -> Around {
        let mix = |a: f32, b: f32| a + (b - a) * by;
        let turned = |a: f32, b: f32| a + wrap(b - a) * by;
        Around {
            out: mix(self.out, to.out),
            turn: turned(self.turn, to.turn),
            up: mix(self.up, to.up),
            look: std::array::from_fn(|i| turned(self.look[i], to.look[i])),
            fov: mix(self.fov, to.fov),
        }
    }
}

/// The camera on its way from a shot to one that may move meanwhile.
struct Ease {
    from: (Around, Vec3),
    gone_s: f32,
    length_s: f32,
}

impl Ease {
    fn shot(&self, head: Vec3, to: TalkShot, stop: &dyn Fn(Vec3, Vec3) -> Vec3) -> TalkShot {
        let by = smoothstep(0.0, self.length_s, self.gone_s);
        let (from, from_rest) = self.from;
        let (to, to_rest) = Around::of(head, to);
        let around = from.toward(to, by);
        let eye = around.eye(head) + from_rest.lerp(to_rest, by);
        // Both ends stand free of the walls, each in its own way. Between
        // them the eye keeps clear of the walls as seen from the head.
        let between = (6.0 * by * (1.0 - by)).min(1.0);
        let eye = eye.lerp(stop(head, eye), between);
        let [pitch, yaw, roll] = around.look;
        let angles = [pitch, yaw + around.turn, roll];
        (eye.to_array(), angles, around.fov)
    }
}

/// Where the player looks to through the own eyes in a conversation.
enum Gaze {
    /// At whoever speaks: pitch and yaw.
    At(Spring<2>),
    /// Back to where the player looks in play: how far it still was from there
    /// when the conversation ended, and how long ago that is (seconds).
    Back([f32; 2], f32),
}

/// Whose camera shows.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Whose {
    /// The one that follows the player.
    Play,
    /// The one over the player's shoulder.
    Shoulder,
    /// The story's, or the engine's for people far from the player.
    Story,
}

/// The conversation camera and its way from and to the gameplay camera, from
/// frame to frame. Its default is a camera that has not yet shown anything.
#[derive(Default)]
pub struct ImmersiveCamera {
    shoulder: Option<Shoulder>,
    ease: Option<Ease>,
    last: Option<(TalkShot, Whose)>,
    gaze: Option<Gaze>,
}

impl ImmersiveCamera {
    /// This frame's shot of `scene` over the player's shoulder. `None` when
    /// the two stand too far apart for it, or in one place.
    pub fn film(&mut self, scene: &Scene) -> Option<TalkShot> {
        let kept = self.shoulder.take();
        let apart = scene.heads[1] - scene.heads[0];
        let across = apart.truncate().length();
        if !(APART[0]..APART[1]).contains(&across) || apart.z.abs() > ABOVE {
            return None;
        }
        let shoulder = kept.unwrap_or_else(|| Shoulder::new(scene));
        Some(self.shoulder.insert(shoulder).film(scene))
    }

    /// Forgets the shoulder, for a frame that shows another camera.
    pub fn rest(&mut self) {
        self.shoulder = None;
    }

    /// The view angles through the player's own eyes, which look along `play`
    /// outside conversations. In one (`talking`), `to` is the way from the
    /// eyes to whoever speaks, none for somebody who is not here, and `look`
    /// how far the player looks to the side and down (`Immersive::look`).
    pub fn gaze(
        &mut self,
        play: [f32; 3],
        (talking, to): (bool, Option<Vec3>),
        look: [f32; 2],
        seconds: f32,
    ) -> [f32; 3] {
        let from = |[pitch, yaw]: [f32; 2]| [pitch - play[0], wrap(yaw - play[1])];
        let gaze = self.gaze.take();
        if !talking {
            let (off, gone_s) = match gaze {
                None => return play,
                Some(Gaze::At(spring)) => (from(spring.at), 0.0),
                Some(Gaze::Back(off, gone_s)) => (off, gone_s),
            };
            let gone_s = gone_s + seconds;
            let left = 1.0 - smoothstep(0.0, OUT_S, gone_s);
            self.gaze = (gone_s < OUT_S).then_some(Gaze::Back(off, gone_s));
            return [play[0] + off[0] * left, play[1] + off[1] * left, play[2]];
        }
        let to = to.map(|to| {
            let [pitch, yaw, _] = along(to);
            [pitch + UNDER_EYES, yaw]
        });
        // After another camera the eyes are on the speaker at once.
        let cut = self.last.is_some_and(|(_, whose)| whose != Whose::Play);
        let mut spring = match gaze {
            Some(Gaze::At(spring)) => spring,
            _ => Spring::new(to.filter(|_| cut).unwrap_or([play[0], play[1]])),
        };
        let [pitch, yaw] = to.unwrap_or(spring.at);
        let near = [pitch, spring.at[1] + wrap(yaw - spring.at[1])];
        spring.follow(near, TURN_S, seconds);
        let [pitch, yaw] = spring.at;
        self.gaze = Some(Gaze::At(spring));
        [pitch + look[1], yaw + look[0], 0.0]
    }

    /// Forgets where the own eyes look, for a frame that shows another camera.
    pub fn closes_eyes(&mut self) {
        self.gaze = None;
    }

    /// The camera's eye while it is not the gameplay camera's, so the own
    /// body near it can be faded.
    pub fn eye(&self) -> Option<[f32; 3]> {
        let ((eye, ..), whose) = self.last?;
        let own = whose == Whose::Shoulder || self.ease.is_some();
        own.then_some(eye)
    }

    /// The shot to draw for `shot`, which is a conversation's while
    /// `talking` and the gameplay camera's otherwise. `head` is the player's
    /// own.
    pub fn eased(
        &mut self,
        (shot, talking): (TalkShot, bool),
        head: Vec3,
        stop: &dyn Fn(Vec3, Vec3) -> Vec3,
        seconds: f32,
    ) -> TalkShot {
        let whose = match (talking, &self.shoulder) {
            (false, _) => Whose::Play,
            (true, Some(_)) => Whose::Shoulder,
            (true, None) => Whose::Story,
        };
        if let Some((shown, was)) = self.last.filter(|(_, was)| *was != whose) {
            let length_s = match (was, whose) {
                (Whose::Play, Whose::Shoulder) => Some(IN_S),
                (Whose::Shoulder, Whose::Play) => Some(OUT_S),
                (Whose::Story, Whose::Play) => {
                    let [from, to] = [shown.0, shot.0].map(Vec3::from_array);
                    let near = from.distance(to) < STORY_REACH && stop(from, to) == to;
                    near.then_some(OUT_S)
                }
                _ => None,
            };
            self.ease = length_s.map(|length_s| Ease {
                from: Around::of(head, shown),
                gone_s: 0.0,
                length_s,
            });
        }
        let shown = match &mut self.ease {
            Some(ease) => {
                ease.gone_s += seconds;
                ease.shot(head, shot, stop)
            }
            None => shot,
        };
        self.ease.take_if(|ease| ease.gone_s >= ease.length_s);
        self.last = Some((shown, whose));
        shown
    }
}

/// The camera's probes (`kjk sim probes --only "immersive camera"`): it moves
/// from the gameplay camera to the shoulder, from line to line and back with
/// no jump and never through the player's head, and it takes the other
/// shoulder when a wall or a person stands behind the right one. The own eyes
/// turn from play to whoever speaks, and back.
#[cfg(feature = "probes")]
pub fn probes() -> sim::probe::Checks {
    use sim::probe::check;
    const SECONDS: f32 = 1.0 / 60.0;
    const OWN: Vec3 = Vec3::new(0.0, 0.0, 1.7);
    const OTHERS: [Vec3; 2] = [Vec3::new(2.0, 0.0, 1.7), Vec3::new(1.2, 1.4, 1.8)];
    fn scene<'a>(line: u32, people: &'a [Vec3], stop: &'a dyn Fn(Vec3, Vec3) -> Vec3) -> Scene<'a> {
        Scene {
            heads: [OWN, OTHERS[line as usize % 2]],
            part: [Part::Listens, Part::Answers][line as usize / 2 % 2],
            line: (1, u64::from(line), false),
            people,
            stop,
            look: [0.0; 2],
            aspect: ASPECT,
            seconds: SECONDS,
        }
    }
    let open = |_: Vec3, to: Vec3| to;
    // The gameplay camera behind a player who looks away from the others.
    let play = |yaw: f32| {
        let behind = Vec2::from_angle(yaw.to_radians()) * -2.4;
        let eye = OWN + behind.extend(0.4);
        (eye.to_array(), [8.0, yaw, 0.0], 65.0)
    };
    let mut camera = ImmersiveCamera::default();
    let (mut step, mut turn, mut nearest) = (0.0f32, 0.0f32, f32::MAX);
    let mut last: Option<TalkShot> = None;
    let mut ends = Vec::new();
    for frame in 0..600u32 {
        // A second of play, five lines of a second each, then play again.
        let line = (60..360).contains(&frame).then(|| (frame - 60) / 60);
        let shot = line.map_or(Some(play(110.0)), |line| {
            camera.film(&scene(line, &[], &open))
        });
        let shot = shot.unwrap_or(play(110.0));
        let shown = camera.eased((shot, line.is_some()), OWN, &open, SECONDS);
        let eye = Vec3::from_array(shown.0);
        nearest = nearest.min(eye.distance(OWN));
        if let Some((before, angles, _)) = last {
            step = step.max(eye.distance(Vec3::from_array(before)));
            turn = turn.max(wrap(shown.1[1] - angles[1]).abs());
        }
        if line.is_none() {
            camera.rest();
            ends.push(eye.distance(Vec3::from_array(play(110.0).0)));
        }
        last = Some(shown);
    }
    let home = ends[0].max(*ends.last().unwrap_or(&f32::MAX));
    let side = |people: &[Vec3], stop: &dyn Fn(Vec3, Vec3) -> Vec3| {
        let shot = ImmersiveCamera::default().film(&scene(0, people, stop));
        shot.map_or(0.0, |(eye, ..)| -eye[1].signum())
    };
    // Through the own eyes: a second of play, two lines of two seconds, play.
    let mut eyes = ImmersiveCamera::default();
    let ahead = [8.0, 110.0, 0.0];
    let (mut before, mut swing, mut off) = (ahead, 0.0f32, 0.0f32);
    for frame in 0..420u32 {
        let line = (60..300).contains(&frame).then(|| (frame - 60) / 120);
        let to = line.map(|line| OTHERS[line as usize] - OWN);
        let angles = eyes.gaze(ahead, (line.is_some(), to), [0.0; 2], SECONDS);
        swing = swing.max(wrap(angles[1] - before[1]).abs());
        if frame % 120 == 59 {
            let yaw = to.map_or(ahead[1], |to| along(to)[1]);
            off = off.max(wrap(angles[1] - yaw).abs());
        }
        before = angles;
    }
    let walled = |_: Vec3, to: Vec3| Vec3::new(to.x, to.y.max(-0.2), to.z);
    let sides = [
        side(&[], &open),
        side(&[], &walled),
        side(&[Vec3::new(-1.4, -0.7, 0.0)], &open),
    ];
    vec![
        (
            "the Immersive camera never jumps",
            check(
                step < 0.13 && turn < 5.0 && nearest > 0.8 && home < 0.001,
                format!(
                    "the longest step {step:.3} m, the widest turn {turn:.2} degrees, the nearest to the head {nearest:.2} m, {home:.4} m from the gameplay camera at both ends"
                ),
            ),
        ),
        (
            "the own eyes turn to whoever speaks and back with no jump",
            check(
                swing < 5.0 && off < 1.0 && before == ahead,
                format!(
                    "the widest turn in a frame {swing:.2} degrees, at most {off:.2} degrees off at a line's end, {before:?} after the conversation"
                ),
            ),
        ),
        (
            "the Immersive camera keeps clear of walls and people",
            check(
                sides == [1.0, -1.0, -1.0],
                format!("the right shoulder, then the left for a wall and for a person: {sides:?}"),
            ),
        ),
    ]
}
