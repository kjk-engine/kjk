//! How somebody laughs. Laughter comes in bouts with a breath between them.
//! The head swings in slow and uneven arcs, each axis in its own time. The
//! mouth opens wide in a bout and closes again for the breath, and the eyes
//! squeeze shut now and then. The sizes come from 11 films of laughing
//! people. In half of them the head turned by more than 27 degrees, tilted by
//! more than 20 and nodded by more than 18. Ours moves about half as much,
//! because the character may stand in a conversation.

use crate::act::Dice;

/// The least and the most seconds of a bout, and of the breath after it.
const BOUT_S: [f32; 2] = [1.3, 2.3];
const BREATH_S: [f32; 2] = [0.5, 0.95];
/// The seconds from one "ha" to the next at the start of a bout, how much
/// longer that gets until its end, and how uneven it is.
const HA_S: [f32; 3] = [0.21, 0.1, 0.07];
/// How far (degrees) the head goes: to a side, up or down, and tilted.
const HEAD_DEG: [f32; 3] = [9.0, 8.0, 7.5];
/// How far (degrees) the loudest "ha" shakes the head, and what share of the
/// open mouth it closes. The weakest one does this share of it.
const HA_DEG: f32 = 0.9;
const HA_SHUTS: f32 = 0.42;
const HA_LEAST: f32 = 0.12;
/// How far the jaw is open in the breath and at the top of a bout. The
/// expression's own jaw is 1.
const MOUTH: [f32; 2] = [0.5, 2.0];
/// How often the eyes squeeze shut in a bout, and for how long (seconds).
const SQUEEZES: f32 = 0.65;
const SQUEEZE_S: [f32; 2] = [0.3, 0.7];
/// How far the lower lids narrow the eyes at the top of a bout, how far the
/// brows go up as it begins, and how far they are pressed down over eyes that
/// squeeze shut. These are strengths of controls.
const LIDS: f32 = 0.26;
const LIFTS: f32 = 0.24;
const PRESSES: f32 = 0.34;
/// How far a quick breath opens the mouth between two bouts, as a share of the
/// way from the breath to the top of a bout.
const GASPS: f32 = 0.22;

/// What a laugh adds to its expression at one moment.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Laugh {
    /// Degrees to the left, up, and tilted to the left.
    pub head: [f32; 3],
    /// How far the jaw is open, as a factor of the expression's own jaw.
    pub mouth: f32,
    /// How far the eyes are squeezed shut, from 0 to 1.
    pub eyes: f32,
    /// The strengths of the controls that narrow the eyes, raise the brows and
    /// lower them.
    pub lids: f32,
    pub lifts: f32,
    pub presses: f32,
}

fn smooth(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// The curve through `knots` (a time and a value each) at `t`. It passes
/// through every knot without stopping there.
fn through(knots: &[(f32, f32)], t: f32) -> f32 {
    let after = knots.partition_point(|knot| knot.0 <= t);
    let (Some(&(t0, v0)), Some(&(t1, v1))) = (knots.get(after.wrapping_sub(1)), knots.get(after))
    else {
        return knots.last().map_or(0.0, |knot| knot.1);
    };
    let slope = |a: usize, b: usize| {
        let (a, b) = (knots[a], knots[b]);
        (b.1 - a.1) / (b.0 - a.0).max(1e-3)
    };
    let starts = if after >= 2 {
        slope(after - 2, after)
    } else {
        0.0
    };
    let ends = if after + 1 < knots.len() {
        slope(after - 1, after + 1)
    } else {
        0.0
    };
    let (long, x) = (t1 - t0, (t - t0) / (t1 - t0).max(1e-3));
    let (x2, x3) = (x * x, x * x * x);
    v0 * (2.0 * x3 - 3.0 * x2 + 1.0)
        + long * starts * (x3 - 2.0 * x2 + x)
        + v1 * (3.0 * x2 - 2.0 * x3)
        + long * ends * (x3 - x2)
}

/// The laugh number `seed` at `t` seconds after it began.
pub fn laugh(seed: u64, t: f32) -> Laugh {
    let mut dice = Dice(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) ^ 0x1a06);
    let between = |[least, most]: [f32; 2], roll: f32| least + (most - least) * roll;
    let mut now = Laugh {
        head: [0.0; 3],
        mouth: MOUTH[0],
        eyes: 0.0,
        lids: 0.0,
        lifts: 0.0,
        presses: 0.0,
    };
    if !t.is_finite() || t < 0.0 {
        return now;
    }
    let mut knots: [Vec<(f32, f32)>; 3] = std::array::from_fn(|_| vec![(0.0, 0.0)]);
    let mut side = if dice.roll() < 0.5 { -1.0 } else { 1.0 };
    let (mut begins, mut first) = (0.0f32, true);
    // Two bouts more than needed, because the curve looks ahead.
    while begins < t + 2.0 * (BOUT_S[1] + BREATH_S[1]) {
        let long = between(BOUT_S, dice.roll());
        let breath = between(BREATH_S, dice.roll());
        let strong = if first {
            1.0
        } else {
            between([0.6, 1.0], dice.roll())
        };
        let ends = begins + long;

        // The head goes back, falls forward and comes up for the breath. It
        // turns to one side and back to the other one.
        let back = between([0.75, 1.1], dice.roll());
        let forward = between([-0.75, 0.1], dice.roll());
        let lifts = between([-0.1, 0.35], dice.roll());
        let turns = side * between([0.5, 1.0], dice.roll());
        let turned = -side * between([0.2, 1.0], dice.roll());
        let tilts = -side * between([0.4, 1.0], dice.roll());
        let tilted = side * between([0.1, 1.0], dice.roll());
        let rests = [dice.side() * 0.45, dice.side() * 0.45];
        let ways = [
            [turns, turned, rests[0]],
            [back, forward, lifts],
            [tilts, tilted, rests[1]],
        ];
        for ((knots, way), most) in knots.iter_mut().zip(ways).zip(HEAD_DEG) {
            let times = [0.32 * long, 0.75 * long, long + 0.6 * breath];
            for (at, by) in times.into_iter().zip(way) {
                let at = begins + at + 0.12 * long * (2.0 * dice.roll() - 1.0);
                let last = knots.last().map_or(0.0, |knot| knot.0);
                knots.push((at.max(last + 0.3), most * strong * by));
            }
        }
        if dice.roll() < 0.6 {
            side = -side;
        }

        let squeezes = dice.roll() < SQUEEZES;
        let shuts = begins + between([0.25, 0.6], dice.roll());
        let shut = between(SQUEEZE_S, dice.roll());
        let tight = between([0.6, 1.0], dice.roll());
        if squeezes {
            let by = smooth((t - shuts) / 0.2) * (1.0 - smooth((t - shuts - shut) / 0.3));
            now.eyes = now.eyes.max(tight * by);
            now.presses = PRESSES * now.eyes;
        }
        // The brows go up with the breath before a bout.
        let lift = smooth((t - begins + 0.2) / 0.3) * (1.0 - smooth((t - begins - 0.2) / 0.5));
        now.lifts = now.lifts.max(LIFTS * strong * lift);

        if (begins..ends + breath).contains(&t) {
            let along = (t - begins) / long;
            let open = smooth((t - begins) / 0.35) * (1.0 - smooth((t - ends + 0.25) / 0.5));
            let open = open * strong * (1.0 - 0.45 * along.clamp(0.0, 1.0));
            // Each "ha" is as loud as it likes, and the last ones are weak.
            let (mut at, mut ha) = (begins + 0.12, 0.0);
            let mut uneven = Dice(seed ^ u64::from(begins.to_bits()));
            while at < ends {
                let lasts = HA_S[0] + HA_S[1] * (at - begins) / long;
                let lasts = lasts + HA_S[2] * (2.0 * uneven.roll() - 1.0);
                let loud =
                    between([HA_LEAST, 1.0], uneven.roll()) * (1.0 - 0.5 * (at - begins) / long);
                if (at..at + lasts).contains(&t) {
                    ha = loud * (0.5 - 0.5 * ((t - at) / lasts * std::f32::consts::TAU).cos());
                }
                at += lasts;
            }
            let gasp =
                0.5 - 0.5 * ((t - ends - 0.2) / (breath - 0.2) * std::f32::consts::TAU).cos();
            let gasp = if t > ends + 0.2 { GASPS * gasp } else { 0.0 };
            now.mouth = between(MOUTH, open + gasp) * (1.0 - HA_SHUTS * ha);
            now.lids = LIDS * open.sqrt();
            now.head[1] += HA_DEG * ha;
        }
        if ends + breath < t - 8.0 {
            // The curve only looks at the knots close to `t`.
            for knots in &mut knots {
                let last = knots.len() - 1;
                knots.drain(..last);
            }
        }
        begins = ends + breath;
        first = false;
    }
    for (head, knots) in now.head.iter_mut().zip(&knots) {
        *head += through(knots, t);
    }
    now
}

#[cfg(test)]
mod tests {
    use super::*;

    const RATE: usize = 120;

    fn film(seed: u64, seconds: usize) -> Vec<Laugh> {
        (0..seconds * RATE)
            .map(|n| laugh(seed, n as f32 / RATE as f32))
            .collect()
    }

    fn range(of: impl Iterator<Item = f32>) -> f32 {
        let (least, most) = of.fold((f32::MAX, f32::MIN), |(a, b), x| (a.min(x), b.max(x)));
        most - least
    }

    #[test]
    fn a_laughing_head_swings_wide_and_never_jumps() {
        for seed in 0..60 {
            let film = film(seed, 12);
            for (axis, (least, most)) in [(9.0, 24.0), (7.0, 20.0), (7.0, 20.0)].iter().enumerate()
            {
                let range = range(film.iter().map(|now| now.head[axis]));
                assert!(
                    range > *least && range < *most,
                    "{seed}: axis {axis} moves by {range}"
                );
                for pair in film.windows(2) {
                    let speed = (pair[1].head[axis] - pair[0].head[axis]).abs() * RATE as f32;
                    assert!(
                        speed < 70.0,
                        "{seed}: axis {axis} turns at {speed} degrees a second"
                    );
                }
            }
        }
    }

    #[test]
    fn it_starts_from_a_still_head() {
        for seed in 0..60 {
            let now = laugh(seed, 0.0);
            assert_eq!((now.head, now.eyes), ([0.0; 3], 0.0));
        }
    }

    #[test]
    fn no_two_bouts_are_alike() {
        // The head of a clockwork would come back to the same place after the
        // same time. This compares each second with those that follow.
        for seed in 0..20 {
            let film = film(seed, 12);
            for shift in (RATE / 2..5 * RATE).step_by(RATE / 20) {
                let off: f32 = (film.iter().zip(&film[shift..]))
                    .map(|(a, b)| (0..3).map(|n| (a.head[n] - b.head[n]).powi(2)).sum::<f32>())
                    .sum::<f32>()
                    / (film.len() - shift) as f32;
                assert!(off.sqrt() > 1.5, "{seed}: repeats after {shift} pictures");
            }
        }
    }

    #[test]
    fn the_mouth_opens_wide_and_closes_for_a_breath() {
        for seed in 0..60 {
            let film = film(seed, 12);
            let most = film.iter().map(|now| now.mouth).fold(0.0, f32::max);
            let least = film.iter().map(|now| now.mouth).fold(9.0, f32::min);
            assert!(most > 1.4 && most <= MOUTH[1], "{seed}: opens {most}");
            assert!(least < 0.7, "{seed}: closes to {least}");
        }
    }

    #[test]
    fn a_long_laugh_costs_no_jump_when_old_bouts_are_dropped() {
        for n in 0..4000 {
            let (a, b) = (laugh(3, n as f32 * 0.05), laugh(3, n as f32 * 0.05 + 0.005));
            for axis in 0..3 {
                assert!((a.head[axis] - b.head[axis]).abs() < 0.6);
            }
            assert!((a.mouth - b.mouth).abs() < 0.12 && (a.eyes - b.eyes).abs() < 0.1);
        }
    }
}
