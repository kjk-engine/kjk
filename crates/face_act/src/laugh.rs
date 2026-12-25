//! How somebody laughs. Laughter comes in bouts with a breath between them.
//! The head swings in slow and uneven arcs, each axis in its own time. The
//! mouth springs open and then stays open in nearly one shape until the bout
//! ends. In more than half of the breaths it closes to a smile. The "ha" of the
//! voice comes from the chest, so it jolts the head, and the cheeks and the
//! corners of the mouth shake a little later. The jaw itself hardly beats.
//!
//! The sizes come from films of laughing people. In half of them the head
//! turned by more than 27 degrees, tilted by more than 20 and nodded by more
//! than 18. Ours swings about half as much, because the character may stand in
//! a conversation. The opening of the mouth beat by 7% of its size, and the
//! largest jolts of a head were four to five times as large as the small ones.

use crate::act::Dice;

/// The least and the most seconds of a bout, of a breath through the open
/// mouth, and of a breath that closes the mouth to a smile.
const BOUT_S: [f32; 2] = [1.2, 2.3];
const BREATH_S: [f32; 2] = [0.3, 0.6];
const SMILE_S: [f32; 2] = [0.6, 1.0];
/// The seconds from one jolt to the next at the start of a bout, and how much
/// longer that gets until its end.
const JOLT_S: [f32; 2] = [0.2, 0.36];
const JOLT_SLOWS_S: f32 = 0.09;
/// How often a jolt stays away.
const JOLT_SKIPS: f32 = 0.12;
/// How long (seconds) a jolt grows and how long it fades. Shorter ones look
/// like twitches, because our neck stands still under the head.
const JOLT_SHAPE_S: [f32; 2] = [0.14, 0.3];
/// The weakest jolt as a share of the strongest.
const JOLT_LEAST: f32 = 0.12;
/// How far (degrees) the strongest jolt nods the head, and how far it turns
/// and tilts it at most.
const JOLT_DEG: [f32; 3] = [1.5, 3.8, 1.5];
/// How far the strongest jolt changes the opening of the jaw, as a share.
const JOLT_JAW: f32 = 0.24;
/// How long (seconds) after the head the corners of the mouth and the cheeks
/// shake.
const JOLT_LATE_S: [f32; 2] = [0.03, 0.065];
/// How far (degrees) the head goes: to a side, up or down, and tilted.
const HEAD_DEG: [f32; 3] = [9.0, 8.0, 7.5];
/// How far the jaw is open as the laugh begins, at the top of a bout, and in
/// the rest of it. The expression's own jaw is 1.
const MOUTH_BEGINS: f32 = 0.5;
const MOUTH_TOP: [f32; 2] = [1.65, 2.0];
const MOUTH_HOLDS: [f32; 2] = [1.2, 1.7];
/// How often a later bout opens the mouth wide again.
const MOUTH_TOPS: f32 = 0.55;
/// What share of the opening is left in a breath through the open mouth, and
/// how far the jaw is open in a breath that closes the mouth to a smile.
const MOUTH_BREATHES: [f32; 2] = [0.72, 0.92];
const MOUTH_CLOSED: [f32; 2] = [0.25, 0.6];
/// How often a breath closes the mouth, after one that did and after one that
/// did not. So the mouth stays open for two bouts at most, and it does not
/// close every time.
const MOUTH_CLOSES: [f32; 2] = [0.35, 1.0];
/// How often the eyes squeeze shut in a bout, and for how long (seconds).
const SQUEEZES: f32 = 0.8;
const SQUEEZE_S: [f32; 2] = [0.3, 0.7];
/// How far the lower lids narrow the eyes at the top of a bout, how far the
/// brows go up as it begins, and how far they are pressed down over eyes that
/// squeeze shut. These are strengths of controls. `LIDS_STAY` is the share of
/// `LIDS` that stays until the laugh is over. Without it the eyes would stare
/// between two bouts.
const LIDS: f32 = 0.3;
const LIDS_STAY: f32 = 0.6;
const LIFTS: f32 = 0.24;
const PRESSES: f32 = 0.34;

/// What a laugh adds to its expression at one moment.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Laugh {
    /// Degrees to the left, up, and tilted to the left.
    pub head: [f32; 3],
    /// How far the jaw is open, as a factor of the expression's own jaw.
    pub mouth: f32,
    /// How far the "ha" shakes the corners of the mouth and the cheeks, from 0
    /// to 1.
    pub shakes: [f32; 2],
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

/// One jolt, `t` seconds after it began. It comes fast and goes more slowly.
fn jolt(t: f32) -> f32 {
    let [grows, fades] = JOLT_SHAPE_S;
    smooth(t / grows) * (1.0 - smooth((t - grows) / fades))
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
        mouth: MOUTH_BEGINS,
        shakes: [0.0; 2],
        eyes: 0.0,
        lids: 0.0,
        lifts: 0.0,
        presses: 0.0,
    };
    if !t.is_finite() || t < 0.0 {
        return now;
    }
    now.lids = LIDS * LIDS_STAY * smooth(t / 0.5);
    let mut knots: [Vec<(f32, f32)>; 3] = std::array::from_fn(|_| vec![(0.0, 0.0)]);
    let mut opens = vec![(0.0, MOUTH_BEGINS)];
    let mut jaw = 0.0;
    let mut side = if dice.roll() < 0.5 { -1.0 } else { 1.0 };
    let (mut begins, mut first, mut closes) = (0.0f32, true, dice.roll() < 0.5);
    // Two bouts more than needed, because the curve looks ahead.
    while begins < t + 2.0 * (BOUT_S[1] + SMILE_S[1]) {
        let long = between(BOUT_S, dice.roll());
        closes = dice.roll() < MOUTH_CLOSES[usize::from(!closes)];
        let breath = between(if closes { SMILE_S } else { BREATH_S }, dice.roll());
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

        // The mouth springs open, sinks to where it stays, and wanders there.
        let holds = between(MOUTH_HOLDS, dice.roll()) * (0.85 + 0.15 * strong);
        let top = between(MOUTH_TOP, dice.roll());
        let top = if first || dice.roll() < MOUTH_TOPS {
            top
        } else {
            holds * between([0.98, 1.1], dice.roll())
        };
        let breathes = if closes {
            between(MOUTH_CLOSED, dice.roll())
        } else {
            holds * between(MOUTH_BREATHES, dice.roll())
        };
        let opened = begins + between([0.24, 0.5], dice.roll());
        opens.extend([
            (opened, top),
            (opened + between([0.3, 0.6], dice.roll()), holds),
            (
                (ends - 0.1).max(opened + 0.75),
                holds * between([0.86, 1.1], dice.roll()),
            ),
            (ends + 0.15 + 0.45 * breath, breathes),
        ]);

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

        if (begins..ends + breath + 0.3).contains(&t) {
            let open = smooth((t - begins) / 0.35) * (1.0 - smooth((t - ends + 0.25) / 0.5));
            let along = ((t - begins) / long).clamp(0.0, 1.0);
            now.lids = (now.lids).max(LIDS * (open * strong * (1.0 - 0.45 * along)).sqrt());
            // Most jolts are weak and a few are strong. The first ones of a
            // bout are the strongest, and some stay away.
            let mut uneven = Dice(seed ^ u64::from(begins.to_bits()));
            let mut at = begins + 0.08;
            let mut leads = true;
            while at < ends {
                let along = (at - begins) / long;
                let rolls: [f32; 6] = std::array::from_fn(|_| uneven.roll());
                let size = if leads { 0.8 } else { rolls[0].powi(2) };
                let size = strong * between([JOLT_LEAST, 1.0], size) * (1.0 - 0.6 * along);
                if leads || rolls[1] > JOLT_SKIPS {
                    let by = size * jolt(t - at);
                    now.head[1] -= JOLT_DEG[1] * by;
                    now.head[0] += JOLT_DEG[0] * (2.0 * rolls[2] - 1.0) * by;
                    now.head[2] += JOLT_DEG[2] * (2.0 * rolls[3] - 1.0) * by;
                    // The jaw goes its own way, up or down.
                    jaw += JOLT_JAW * (1.6 * rolls[4] - 1.0) * jolt(t - at - 0.02);
                    for (shakes, late) in now.shakes.iter_mut().zip(JOLT_LATE_S) {
                        *shakes += size * jolt(t - at - late);
                    }
                }
                at += between(JOLT_S, rolls[5]) + JOLT_SLOWS_S * along;
                leads = false;
            }
        }
        if ends + breath < t - 8.0 {
            // The curve only looks at the knots close to `t`.
            for knots in knots.iter_mut().chain([&mut opens]) {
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
    now.mouth = (through(&opens, t) * (1.0 + jaw)).clamp(0.2, MOUTH_TOP[1]);
    now.shakes = now.shakes.map(|by| by.min(1.0));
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
                        speed < 140.0,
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
    fn the_mouth_springs_open_and_closes_for_many_breaths() {
        let mut closes = 0;
        // Two bouts, the breath between them, and the ways to a smile and back.
        let longest = 2.0 * BOUT_S[1] + BREATH_S[1] + 1.0;
        for seed in 0..60 {
            let film = film(seed, 12);
            let stays = (film.split(|now| now.mouth < 0.7)).map(<[Laugh]>::len);
            let stays = stays.max().unwrap_or(0) as f32 / RATE as f32;
            assert!(stays < longest, "{seed}: open for {stays} seconds");
            let opens = film[..RATE].iter().map(|now| now.mouth).fold(0.0, f32::max);
            assert!(
                opens > 1.4 && opens <= MOUTH_TOP[1],
                "{seed}: opens {opens}"
            );
            let later = film[RATE..].windows(2);
            closes += later
                .filter(|pair| pair[0].mouth >= 0.7 && pair[1].mouth < 0.7)
                .count();
        }
        // In 12 seconds there are 4 to 5 breaths.
        assert!((110..200).contains(&closes), "{closes} times in 60 laughs");
    }

    #[test]
    fn the_jolts_shake_the_head_more_than_the_jaw_and_are_uneven() {
        let mut sizes = Vec::new();
        for seed in 0..60 {
            let film = film(seed, 12);
            for three in film.windows(3) {
                let [a, b, c] = [0, 1, 2].map(|n| three[n].shakes[0]);
                if a < b && b >= c && b > 0.02 {
                    sizes.push(b);
                }
            }
        }
        sizes.sort_by(f32::total_cmp);
        let at = |share: f32| sizes[(share * sizes.len() as f32) as usize];
        assert!(at(0.9) > 3.0 * at(0.25), "{} and {}", at(0.25), at(0.9));
    }

    #[test]
    fn a_long_laugh_costs_no_jump_when_old_bouts_are_dropped() {
        for n in 0..4000 {
            let (a, b) = (laugh(3, n as f32 * 0.05), laugh(3, n as f32 * 0.05 + 0.005));
            for axis in 0..3 {
                assert!((a.head[axis] - b.head[axis]).abs() < 0.8);
            }
            assert!((a.mouth - b.mouth).abs() < 0.12 && (a.eyes - b.eyes).abs() < 0.1);
        }
    }
}
