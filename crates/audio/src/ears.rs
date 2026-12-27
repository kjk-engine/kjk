//! A sound as it comes to two ears, for headphones. Speakers stand in a
//! room, and that room gives each ear its share. Headphones give each ear
//! its side alone, so a sound to the left has to reach the right ear too:
//! later, and with its high sounds shaded by the head.
//!
//! The head is a ball. How late a sound comes round it (Woodworth) and how
//! the ball shades it (Brown and Duda) are published formulas. What tells
//! ahead from behind and above from below is the outer ear, which colours a
//! sound by where it comes from. Those colours are ours, and simple ones: a
//! sound ahead is brighter, one behind is duller, and a gap in the high
//! sounds rises with the sound. Everyone's ears differ, so for some players
//! a sound ahead can still seem behind.

use std::f32::consts::{FRAC_PI_2, TAU};

use glam::{Vec3, Vec4};
use kira::Frame;

use crate::room::Glide;

/// How far each ear is from the middle of the head (metres).
const HEAD_M: f32 = 0.0875;
/// How far sound travels in a second (metres).
const SPEED_M: f32 = 343.0;
/// How far round from straight ahead each ear sits (degrees).
const EAR_AT: f32 = 95.0;
/// How far round the head from an ear its shade is deepest (degrees).
const SHADE_AT: f32 = 150.0;
/// The high sounds that reach an ear from its own side, next to the low
/// ones, are the first of these and the second together. From the deepest
/// shade they are the first less the second.
const SHADE: [f32; 2] = [1.05, 0.95];

/// How much louder than a sound in both ears alike one is that comes from
/// somewhere: the head takes as much away again, over all directions.
const LEVEL: f32 = 1.24;

/// A sound ahead: louder round this (Hz), by up to this (dB).
const AHEAD: [f32; 2] = [4000.0, 4.0];
/// A sound behind: louder round this (Hz), by up to this (dB), and of what
/// lies above `BEHIND_FROM` this share is gone.
const BEHIND: [f32; 2] = [1000.0, 3.0];
const BEHIND_FROM: f32 = 1744.0;
const BEHIND_LOST: f32 = 0.75;
/// The gap in the high sounds: where it is (Hz) for a sound level with the
/// ears, how far it moves for each degree up, and its least and most.
const GAP_AT: f32 = 8000.0;
const GAP_RISES: f32 = 50.0;
const GAP_WITHIN: [f32; 2] = [5500.0, 11_000.0];
/// How deep it is (dB) for a sound ahead, and how much of that is left for
/// one at the side or behind.
const GAP: f32 = -12.0;
const GAP_LEFT: f32 = 0.25;
/// A sound above: louder round this (Hz), by up to this (dB). This takes the
/// place of the gap and of `AHEAD` and `BEHIND` from the first of these
/// heights on to the second (1 is straight up).
const ABOVE: [f32; 2] = [8000.0, 7.0];
const ABOVE_FROM: [f32; 2] = [0.35, 0.65];

/// How long a sound takes to be heard from a new direction (seconds): it
/// covers two thirds of the way in this. The game gives a new direction each
/// frame, and the steps of a slow frame would be heard in a steady tone.
const TURN: f32 = 0.012;
/// How long it takes to come in or out of being heard so (seconds).
const GLIDE: f32 = 0.01;

/// The samples kept for the later ear: enough for a device at 192 kHz.
const LINE: usize = 256;
/// The samples made with the same filters while a sound turns, after which the
/// filters take a step. Only the delay moves with each sample.
const STEP: usize = 16;
/// The least delay (samples): the curve between two samples needs one on
/// each side of them.
const LEAST: f32 = 2.0;

/// What one ear does to a sound now. The order is that of its use in
/// `Ears::run`; it is one row so that all of it can move together.
type Shape = [f32; 16];

/// A filter that makes what is round `hz` louder by `db` and leaves the
/// rest, as `[b0, b1, b2, a1, a2]`. The higher `narrow`, the less round it.
fn peak(hz: f32, narrow: f32, db: f32, dt: f32) -> [f32; 5] {
    let gain = 10.0f32.powf(db / 40.0);
    let turn = TAU * (hz * dt).min(0.45);
    let wide = turn.sin() / (2.0 * narrow);
    let whole = 1.0 + wide / gain;
    let middle = -2.0 * turn.cos() / whole;
    [
        (1.0 + wide * gain) / whole,
        middle,
        (1.0 - wide * gain) / whole,
        middle,
        (1.0 - wide / gain) / whole,
    ]
}

/// `from` to `to`, `along` of the way.
fn between(from: f32, to: f32, along: f32) -> f32 {
    from + (to - from) * along
}

/// What the left and the right ear do to a sound that comes from `from`: to
/// the right, ahead and up, 1 long. Shorter, it is that much nearer to being
/// in the middle of the head, where both ears hear it as it is.
fn shapes(from: Vec3, dt: f32) -> [Shape; 2] {
    let near = from.length().min(1.0);
    let (ahead, up) = (from.y, from.z);
    let above = ((up - ABOVE_FROM[0]) / (ABOVE_FROM[1] - ABOVE_FROM[0])).clamp(0.0, 1.0);

    let behind = (-ahead).max(0.0);
    let [hz, db] = if ahead >= 0.0 { AHEAD } else { BEHIND };
    let colour = peak(hz, 1.0, db * ahead.abs() * (1.0 - above), dt);
    let height = up.clamp(-1.0, 1.0).asin().to_degrees();
    let gap = (GAP_AT + GAP_RISES * height).clamp(GAP_WITHIN[0], GAP_WITHIN[1]);
    let depth = GAP * ahead.max(GAP_LEFT * near);
    let outer = peak(
        between(gap, ABOVE[0], above),
        between(2.5, 1.0, above),
        between(depth, ABOVE[1] * up, above),
        dt,
    );

    [-1.0, 1.0].map(|side: f32| {
        let (across, along) = EAR_AT.to_radians().sin_cos();
        let towards = from.x * side * across + from.y * along;
        let round = towards.clamp(-1.0, 1.0).acos();
        // Straight to an ear on the sound's side, round the head to the other.
        let way = if towards > 0.0 {
            -towards
        } else {
            round - FRAC_PI_2
        };
        let late = (way + 1.0) * HEAD_M / SPEED_M / dt + LEAST;
        let shade = SHADE[0] + SHADE[1] * (round * 180.0 / SHADE_AT).cos();
        let high = between(1.0, shade, near);
        let (fast, slow) = (2.0 / dt, 2.0 * SPEED_M / HEAD_M);
        let whole = fast + slow;
        [
            late.min((LINE - 4) as f32),
            (high * fast + slow) / whole,
            (slow - high * fast) / whole,
            (slow - fast) / whole,
            BEHIND_LOST * behind,
            between(1.0, LEVEL, near),
            colour[0],
            colour[1],
            colour[2],
            colour[3],
            colour[4],
            outer[0],
            outer[1],
            outer[2],
            outer[3],
            outer[4],
        ]
    })
}

/// A number for the left ear and one for the right, in the first two places.
/// Both ears are worked out at once, which takes a third less time.
type Both = Vec4;

fn both(of: impl Fn(usize) -> f32) -> Both {
    Vec4::new(of(0), of(1), 0.0, 0.0)
}

/// What the ears remember of the sound so far.
#[derive(Clone, Copy, Default)]
struct Past {
    /// The last sample before the shade and after it.
    shade: [Both; 2],
    behind: Both,
    colour: [Both; 2],
    outer: [Both; 2],
}

impl Past {
    /// Silence: a filter that dies away for ever slows the processor down.
    fn settle(&mut self) {
        let [a, b, c] = [self.shade, self.colour, self.outer];
        let all = [a[0], a[1], b[0], b[1], c[0], c[1], self.behind];
        if all.iter().all(|part| part.abs().max_element() < 1e-12) {
            *self = Past::default();
        }
    }
}

/// `sound` through the filter `by` (`peak`).
fn filtered(sound: Both, by: &[Both], past: &mut [Both; 2]) -> Both {
    let out = by[0] * sound + past[0];
    past[0] = by[1] * sound - by[3] * out + past[1];
    past[1] = by[2] * sound - by[4] * out;
    out
}

/// One sound's way into two ears.
pub(crate) struct Ears {
    /// How much of it is heard so, and not as it came.
    on: Glide,
    from: Vec3,
    /// What the last sample was made with, once there was one.
    shapes: Option<[Shape; 2]>,
    past: Past,
    line: [f32; LINE],
    at: usize,
}

impl Ears {
    /// For a sound that begins at `from` (`shapes`), or as it comes.
    pub(crate) fn new(from: Option<Vec3>) -> Ears {
        let on = if from.is_some() { 1.0 } else { 0.0 };
        Ears {
            on: Glide { now: on, to: on },
            from: from.unwrap_or(Vec3::ZERO),
            shapes: None,
            past: Past::default(),
            line: [0.0; LINE],
            at: 0,
        }
    }

    /// `sounds` as they come from `from`, a sample taking `dt` seconds. With
    /// `None` they stay the same to the bit, once what was heard before has
    /// glided out.
    pub(crate) fn run(&mut self, sounds: &mut [Frame], from: Option<Vec3>, dt: f32) {
        self.on.to = if from.is_some() { 1.0 } else { 0.0 };
        if self.on.now == 0.0 {
            if from.is_none() {
                return;
            }
            *self = Ears::new(from);
            self.on = Glide { now: 0.0, to: 1.0 };
        }
        let samples = sounds.len() as f32;
        let mut now = self.shapes.unwrap_or_else(|| shapes(self.from, dt));
        if let Some(from) = from
            && from != self.from
        {
            self.from += (from - self.from) * (1.0 - (-dt * samples / TURN).exp());
            // There, as near as makes no difference.
            if self.from.distance_squared(from) < 1e-8 {
                self.from = from;
            }
        }
        let to = shapes(self.from, dt);
        let steps: [Shape; 2] = std::array::from_fn(|ear| {
            std::array::from_fn(|part| (to[ear][part] - now[ear][part]) / samples)
        });
        let behind = 1.0 - (-TAU * BEHIND_FROM * dt).exp();
        for sounds in sounds.chunks_mut(STEP) {
            // The filters of the middle of this step.
            let half = sounds.len() as f32 * 0.5;
            let shape: [Both; 16] =
                std::array::from_fn(|part| both(|ear| now[ear][part] + steps[ear][part] * half));
            let mut by = [now[0][0], now[1][0]];
            let mut past = self.past;
            for sound in sounds {
                self.line[self.at] = (sound.left + sound.right) * 0.5;
                for (by, step) in by.iter_mut().zip(&steps) {
                    *by += step[0];
                }
                let came = both(|ear| late(&self.line, self.at, by[ear]));
                self.at = (self.at + 1) % LINE;
                let out = shape[1] * came + shape[2] * past.shade[0] - shape[3] * past.shade[1];
                past.shade = [came, out];
                past.behind += (out - past.behind) * behind;
                let out = out + (past.behind - out) * shape[4];
                let out = filtered(out, &shape[6..11], &mut past.colour);
                let heard = filtered(out, &shape[11..16], &mut past.outer) * shape[5];
                let on = self.on.step(dt / GLIDE);
                *sound = Frame::new(
                    between(sound.left, heard.x, on),
                    between(sound.right, heard.y, on),
                );
            }
            self.past = past;
            for (now, step) in now.iter_mut().zip(&steps) {
                for (now, step) in now.iter_mut().zip(step) {
                    *now += step * half * 2.0;
                }
            }
        }
        self.shapes = Some(to);
        self.past.settle();
    }
}

/// The sample `by` (2 or more) before the one at `at`, on a curve through the
/// four round it.
fn late(line: &[f32; LINE], at: usize, by: f32) -> f32 {
    let whole = by as usize;
    let along = by - whole as f32;
    let [a, b, c, d] = [0, 1, 2, 3].map(|further| line[(at + LINE + 1 - whole - further) % LINE]);
    let curve = 3.0 * (b - c) + d - a;
    let bend = 2.0 * a - 5.0 * b + 4.0 * c - d + along * curve;
    b + 0.5 * along * (c - a + along * bend)
}

/// How late each ear hears a sound from `from` (seconds, the least of them
/// taken off), left and right, for whoever checks it.
#[cfg(feature = "probes")]
pub fn late_by(from: Vec3) -> [f32; 2] {
    let dt = 1.0 / 48_000.0;
    let both = shapes(from, dt).map(|shape| (shape[0] - LEAST) * dt);
    let least = both[0].min(both[1]);
    both.map(|late| late - least)
}
