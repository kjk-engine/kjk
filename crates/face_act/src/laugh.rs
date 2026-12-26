//! How somebody laughs. Laughter comes in bouts with a breath between them.
//! The mouth springs open and then keeps one shape until the laugh is over. The
//! eyes stay in one squint, which gets a little tighter in each bout. What
//! shows the laughter is the movement of the body. The head and the trunk swing
//! in slow and uneven arcs. The "ha" of the voice comes from the chest, so it
//! shakes the shoulders and the trunk, jolts the head, and a little later
//! shakes the cheeks and the corners of the mouth. The jaw itself hardly beats.
//!
//! The sizes come from films of laughing people. In half of them the head
//! turned by more than 27 degrees, tilted by more than 20 and nodded by more
//! than 18. Ours swings about half as much, because the character may stand in
//! a conversation. The opening of the mouth beat by 7% of its size, and the
//! largest jolts of a head were four to five times as large as the small ones.

use crate::act::Dice;

/// The least and the most seconds of a bout and of the breath after it.
const BOUT_S: [f32; 2] = [1.2, 2.3];
const BREATH_S: [f32; 2] = [0.35, 0.75];
/// The seconds from one jolt to the next at the start of a bout, and how much
/// longer that gets until its end.
const JOLT_S: [f32; 2] = [0.18, 0.34];
const JOLT_SLOWS_S: f32 = 0.09;
/// How often a jolt stays away.
const JOLT_SKIPS: f32 = 0.12;
/// How long (seconds) a jolt of the head grows and how long it fades. Shorter
/// ones look like twitches. The trunk and the shoulders shake faster.
const JOLT_SHAPE_S: [f32; 2] = [0.14, 0.3];
const SHAKE_SHAPE_S: [f32; 2] = [0.1, 0.22];
/// The weakest jolt as a share of the strongest.
const JOLT_LEAST: f32 = 0.12;
/// How far (degrees) the strongest jolt nods the head, and how far it turns
/// and tilts it at most.
const JOLT_DEG: [f32; 3] = [1.5, 3.2, 1.5];
/// How far (degrees) the strongest jolt bends the trunk forward, and how far
/// (metres) it lifts the shoulders. The weakest one does `SHAKE_LEAST` of that.
/// The shoulders of filmed people shake by 3 millimetres, and by 7 at most.
const SHAKE_DEG: f32 = 2.2;
const SHAKE_M: f32 = 0.016;
const SHAKE_LEAST: f32 = 0.3;
/// How much higher the shoulder goes on the side that the head tilts to, as a
/// share. The other one goes less high by the same.
const SHAKE_SIDE: f32 = 0.25;
/// How far the strongest jolt changes the opening of the jaw, as a share.
const JOLT_JAW: f32 = 0.18;
/// How long (seconds) after the head the corners of the mouth and the cheeks
/// shake.
const JOLT_LATE_S: [f32; 2] = [0.03, 0.065];
/// How far (degrees) the head goes: to a side, up or down, and tilted.
const HEAD_DEG: [f32; 3] = [9.0, 8.0, 7.5];
/// What share of these ways the trunk goes, and how long (seconds) before the
/// head it goes there. The slow sway of the whole body is the largest movement
/// of a laugh. The shoulders of filmed people go 90 millimetres to the side and
/// 40 up and down within 4 seconds.
const TRUNK: [f32; 3] = [0.9, 0.6, 1.0];
const TRUNK_LEADS_S: f32 = 0.12;
/// How far (degrees) the trunk leans back and (metres) the shoulders rise as
/// the chest fills in a breath. Both sink through the next bout, and at its end
/// the trunk leans forward and the shoulders hang. The head takes back
/// `LOOKS_UP` of this lean, so that the face stays with the listener.
const FILLS_DEG: f32 = 3.0;
const FILLS_M: f32 = 0.014;
const SLUMPS_DEG: f32 = 5.0;
const SLUMPS_M: f32 = 0.008;
const LOOKS_UP: f32 = 0.6;
/// How far the jaw is open as the laugh begins and while it lasts. The
/// expression's own jaw is 1. Every laugh has one opening of its own.
const MOUTH_BEGINS: f32 = 0.5;
const MOUTH_HOLDS: [f32; 2] = [1.05, 1.45];
/// What share of this opening the mouth has at the top of the first bout and
/// of a later one, at the end of a bout, and in a breath.
const MOUTH_FIRST: [f32; 2] = [1.12, 1.25];
const MOUTH_TOP: [f32; 2] = [0.98, 1.14];
const MOUTH_ENDS: [f32; 2] = [0.92, 1.04];
const MOUTH_BREATHES: [f32; 2] = [0.8, 0.94];
/// How far the lower lids narrow the eyes all through the laugh, and how far
/// the upper ones come down at the top of a bout and at the end of it. These
/// are strengths of controls. The eyes never shut and never open before the
/// laugh is over. An eye that opens looks as if it had stopped laughing.
const LIDS: f32 = 0.2;
const SQUINT_TOP: [f32; 2] = [0.07, 0.17];
const SQUINT_ENDS: [f32; 2] = [0.0, 0.08];
/// A head that leans back so far (degrees) keeps the upper lids up, and the
/// lower ones keep only `LIDS_BACK` of their strength. Its eyes look down at the
/// listener, and that already lowers the upper lids.
const SQUINT_BACK_DEG: f32 = 9.0;
const LIDS_BACK: f32 = 0.1;
/// How far the brows go up as a bout begins, and how far they are pressed down
/// over the tightest squint.
const LIFTS: f32 = 0.24;
const PRESSES: f32 = 0.26;

/// What a laugh adds to its expression at one moment.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Laugh {
    /// Degrees to the left, up, and tilted to the left.
    pub head: [f32; 3],
    /// The same for the trunk, and how far (metres) the left and the right
    /// shoulder go up.
    pub trunk: [f32; 3],
    pub shoulders: [f32; 2],
    /// How far the jaw is open, as a factor of the expression's own jaw.
    pub mouth: f32,
    /// How far the "ha" shakes the corners of the mouth and the cheeks, from 0
    /// to 1.
    pub shakes: [f32; 2],
    /// The strengths of the controls that bring the upper lids down, narrow the
    /// eyes from below, raise the brows and lower them.
    pub eyes: f32,
    pub lids: f32,
    pub lifts: f32,
    pub presses: f32,
}

fn smooth(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// One jolt of `shape`, `t` seconds after it began. It comes fast and goes more
/// slowly.
fn jolt([grows, fades]: [f32; 2], t: f32) -> f32 {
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
        trunk: [0.0; 3],
        shoulders: [0.0; 2],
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
    now.lids = LIDS * smooth(t / 0.5);
    let mut knots: [Vec<(f32, f32)>; 3] = std::array::from_fn(|_| vec![(0.0, 0.0)]);
    let mut opens = vec![(0.0, MOUTH_BEGINS)];
    let mut squints = vec![(0.0, 0.0)];
    let (mut jaw, mut raised) = (0.0, 0.0);
    let mut side = if dice.roll() < 0.5 { -1.0 } else { 1.0 };
    let holds = between(MOUTH_HOLDS, dice.roll());
    let (mut begins, mut first, mut filled) = (0.0f32, true, 0.0);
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

        // The mouth springs open and then only wanders a little.
        let top = between(if first { MOUTH_FIRST } else { MOUTH_TOP }, dice.roll());
        let opened = begins + between([0.24, 0.5], dice.roll());
        opens.extend([
            (opened, holds * top),
            (
                (ends - 0.1).max(opened + 0.6),
                holds * between(MOUTH_ENDS, dice.roll()),
            ),
            (
                ends + 0.15 + 0.45 * breath,
                holds * between(MOUTH_BREATHES, dice.roll()),
            ),
        ]);
        let tight = begins + between([0.35, 0.6], dice.roll()) * long;
        squints.extend([
            (tight, between(SQUINT_TOP, dice.roll())),
            (ends + 0.5 * breath, between(SQUINT_ENDS, dice.roll())),
        ]);

        // The brows go up with the breath before a bout.
        let lift = smooth((t - begins + 0.2) / 0.3) * (1.0 - smooth((t - begins - 0.2) / 0.5));
        now.lifts = now.lifts.max(LIFTS * strong * lift);

        // The chest filled in the breath before the bout and sinks through it.
        let fills = if first {
            0.0
        } else {
            smooth((t - begins + filled) / filled) * (1.0 - smooth((t - begins) / long))
        };
        let slumps = smooth((t - begins) / long) * (1.0 - smooth((t - ends) / breath));
        let leans = FILLS_DEG * fills - SLUMPS_DEG * slumps;
        now.trunk[1] += leans;
        now.head[1] -= LOOKS_UP * leans;
        raised += FILLS_M * fills - SLUMPS_M * slumps;

        if (begins..ends + breath + 0.3).contains(&t) {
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
                    let by = size * jolt(JOLT_SHAPE_S, t - at);
                    now.head[1] -= JOLT_DEG[1] * by;
                    now.head[0] += JOLT_DEG[0] * (2.0 * rolls[2] - 1.0) * by;
                    now.head[2] += JOLT_DEG[2] * (2.0 * rolls[3] - 1.0) * by;
                    // The jaw goes its own way, up or down.
                    jaw += JOLT_JAW * (1.6 * rolls[4] - 1.0) * jolt(JOLT_SHAPE_S, t - at - 0.02);
                    for (shakes, late) in now.shakes.iter_mut().zip(JOLT_LATE_S) {
                        *shakes += size * jolt(JOLT_SHAPE_S, t - at - late);
                    }
                    let shake = (SHAKE_LEAST + (1.0 - SHAKE_LEAST) * size.min(0.7))
                        * jolt(SHAKE_SHAPE_S, t - at + 0.03);
                    now.trunk[1] -= SHAKE_DEG * shake;
                    raised += SHAKE_M * shake;
                }
                at += between(JOLT_S, rolls[5]) + JOLT_SLOWS_S * along;
                leads = false;
            }
        }
        if ends + breath < t - 8.0 {
            // The curve only looks at the knots close to `t`.
            for knots in knots.iter_mut().chain([&mut opens, &mut squints]) {
                let last = knots.len() - 1;
                knots.drain(..last);
            }
        }
        begins = ends + breath;
        filled = breath;
        first = false;
    }
    let moves = now.head.iter_mut().zip(&mut now.trunk);
    for ((head, trunk), (knots, share)) in moves.zip(knots.iter().zip(TRUNK)) {
        *head += through(knots, t);
        *trunk += share * through(knots, t + TRUNK_LEADS_S) * smooth(t / 0.5);
    }
    let side = SHAKE_SIDE * (now.head[2] / HEAD_DEG[2]).clamp(-1.0, 1.0);
    now.shoulders = [1.0 + side, 1.0 - side].map(|share| raised * share);
    let back = smooth((now.head[1] + now.trunk[1]) / SQUINT_BACK_DEG);
    now.eyes = through(&squints, t).clamp(0.0, 1.0) * (1.0 - back);
    now.lids *= 1.0 - (1.0 - LIDS_BACK) * back;
    now.presses = PRESSES * (now.eyes / SQUINT_TOP[1]).min(1.0);
    now.mouth = (through(&opens, t) * (1.0 + jaw)).clamp(MOUTH_BEGINS, 2.1);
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
            assert_eq!((now.head, now.eyes, now.lids), ([0.0; 3], 0.0, 0.0));
            assert_eq!((now.trunk, now.shoulders), ([0.0; 3], [0.0; 2]));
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
    fn the_mouth_springs_open_and_keeps_its_shape() {
        for seed in 0..60 {
            let film = film(seed, 12);
            let opens = film[..RATE].iter().map(|now| now.mouth).fold(0.0, f32::max);
            assert!(opens > 1.1, "{seed}: opens {opens}");
            let mut stays: Vec<f32> = film[RATE..].iter().map(|now| now.mouth).collect();
            stays.sort_by(f32::total_cmp);
            let at = |share: f32| stays[(share * (stays.len() - 1) as f32) as usize];
            assert!(at(0.0) > 0.68 * at(0.5), "{seed}: closes to {}", at(0.0));
            assert!(at(1.0) < 1.35 * at(0.5), "{seed}: opens to {}", at(1.0));
        }
    }

    #[test]
    fn the_eyes_stay_in_their_squint() {
        for seed in 0..60 {
            for now in &film(seed, 12)[RATE..] {
                assert!((LIDS * LIDS_BACK..=LIDS).contains(&now.lids));
                assert!((0.0..0.3).contains(&now.eyes), "{seed}: {}", now.eyes);
            }
        }
    }

    #[test]
    fn the_trunk_swings_and_the_shoulders_shake() {
        for seed in 0..60 {
            let film = film(seed, 12);
            let leans = range(film.iter().map(|now| now.trunk[1]));
            assert!((7.0..22.0).contains(&leans), "{seed}: leans by {leans}");
            let sways = range(film.iter().map(|now| now.trunk[2]));
            assert!((8.0..18.0).contains(&sways), "{seed}: sways by {sways}");
            let shoulders: Vec<f32> = film.iter().map(|now| now.shoulders[0]).collect();
            assert!(shoulders.iter().all(|up| (-0.012..0.04).contains(up)));
            let shakes = (shoulders.windows(3))
                .filter(|three| three[0] < three[1] && three[1] >= three[2])
                .count();
            assert!((18..45).contains(&shakes), "{seed}: {shakes} in 12 seconds");
        }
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
