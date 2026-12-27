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
//!
//! A laugh in a voice line has the bouts and the "ha" of its recording
//! (`Heard`). Everything else about it is the same.

use serde::{Deserialize, Serialize};

use crate::act::Dice;

/// How long (seconds) after the start of a bout its first "ha" comes.
const FIRST_S: f32 = 0.08;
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
/// How long (seconds) after the start of a bout the mouth is at its widest. A
/// laugh in a recording begins with an open mouth.
const OPENS_S: [f32; 2] = [0.24, 0.5];
const OPENS_HEARD_S: [f32; 2] = [0.12, 0.3];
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

/// How much less the lips part in a laugh than the jaw opens, as a share.
pub const PARTS: f32 = 0.8;
/// How much stronger the strongest "ha" makes the corners of the mouth than no
/// "ha", as a share, and the same for the cheeks with the nose.
pub const SHAKES: [f32; 2] = [0.22, 0.36];

/// A face opens the mouth this long (seconds) before the first "ha" of a
/// recording.
const LEADS_S: f32 = 0.22;
/// A silence longer than this (seconds) between two "ha" is a breath. A bout
/// longer than the second number is cut in two where it pauses longest.
const BREATH_FROM_S: f32 = 0.5;
const BOUT_MOST_S: f32 = 2.8;
/// How long (seconds) a bout goes on after its last "ha" began.
const LAST_S: f32 = 0.22;
/// How much less the head swings in a bout of one single "ha" than in one of
/// the second number (seconds).
const SHORT: f32 = 0.45;
const SHORT_S: f32 = 1.3;

/// A laugh that is heard in a recording.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Heard {
    /// When it begins and ends (seconds).
    pub from: f32,
    pub to: f32,
    /// How hard the character laughs. A quiet "heh" is 0.2 and a roaring laugh
    /// is 1.
    pub by: f32,
    /// When each "ha" begins (seconds), and how strong it is against the
    /// strongest one, from 0 to 1.
    #[serde(default)]
    pub beats: Vec<(f32, f32)>,
}

impl Heard {
    /// The bouts of the laugh. Their times count from `LEADS_S` before it.
    fn bouts(&self) -> Vec<Bout> {
        let start = self.from - LEADS_S;
        let mut beats: Vec<(f32, f32)> = (self.beats.iter())
            .filter(|(at, by)| at.is_finite() && by.is_finite())
            .map(|(at, by)| (at - start, by.clamp(0.0, 1.0)))
            .collect();
        if beats.is_empty() {
            beats.push((LEADS_S, 1.0));
        }
        beats.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut groups: Vec<Vec<(f32, f32)>> = Vec::new();
        for beat in beats {
            match groups.last_mut() {
                Some(group)
                    if (group.last()).is_some_and(|last| beat.0 - last.0 < BREATH_FROM_S) =>
                {
                    group.push(beat);
                }
                _ => groups.push(vec![beat]),
            }
        }
        let mut at = 0;
        while let Some(group) = groups.get_mut(at) {
            let long = group[group.len() - 1].0 - group[0].0;
            // Not at the edges, so that both halves are bouts.
            let cuts = 2..group.len().saturating_sub(1);
            let pause = |n: &usize| group[*n].0 - group[*n - 1].0;
            let cut = cuts.max_by(|a, b| pause(a).total_cmp(&pause(b)));
            match cut {
                Some(cut) if long > BOUT_MOST_S => {
                    let rest = group.split_off(cut);
                    groups.insert(at + 1, rest);
                }
                _ => at += 1,
            }
        }
        let begins: Vec<f32> = groups.iter().map(|group| group[0].0 - FIRST_S).collect();
        (groups.into_iter().enumerate())
            .map(|(n, beats)| {
                let next = begins.get(n + 1).copied();
                let ends = beats[beats.len() - 1].0 + LAST_S;
                let ends = next.map_or(ends, |next| ends.min(next - 0.1));
                let long = (ends - begins[n]).max(0.15);
                let most = beats.iter().map(|beat| beat.1).fold(0.0, f32::max);
                let short = SHORT + (1.0 - SHORT) * smooth(long / SHORT_S);
                Bout {
                    begins: begins[n],
                    long,
                    breath: next.map_or(BREATH_S[1], |next| (next - begins[n] - long).max(0.1)),
                    strong: (0.6 + 0.4 * most) * short,
                    beats: Some(beats),
                }
            })
            .collect()
    }
}

/// A part of a laugh between two breaths.
struct Bout {
    begins: f32,
    long: f32,
    /// How long the breath after it is.
    breath: f32,
    strong: f32,
    /// The "ha" of a recording. Without one, dice throw them.
    beats: Option<Vec<(f32, f32)>>,
}

/// One "ha": when it begins, how strong it is, and what is different about it.
struct Jolt {
    at: f32,
    size: f32,
    rolls: [f32; 6],
}

impl Bout {
    /// Every "ha" of the bout. Most of them are weak and a few are strong. The
    /// first ones of a bout are the strongest, and some stay away.
    fn jolts(&self, seed: u64) -> Vec<Jolt> {
        let mut uneven = Dice(seed ^ u64::from(self.begins.to_bits()));
        let mut roll = || std::array::from_fn(|_| uneven.roll());
        if let Some(beats) = &self.beats {
            return (beats.iter())
                .map(|&(at, by)| Jolt {
                    at,
                    size: JOLT_LEAST + (1.0 - JOLT_LEAST) * by * by,
                    rolls: roll(),
                })
                .collect();
        }
        let ends = self.begins + self.long;
        let mut jolts = Vec::new();
        let mut at = self.begins + FIRST_S;
        let mut leads = true;
        while at < ends {
            let along = (at - self.begins) / self.long;
            let rolls: [f32; 6] = roll();
            let size = if leads { 0.8 } else { rolls[0].powi(2) };
            if leads || rolls[1] > JOLT_SKIPS {
                let size = between([JOLT_LEAST, 1.0], size);
                jolts.push(Jolt {
                    at,
                    size: self.strong * size * (1.0 - 0.6 * along),
                    rolls,
                });
            }
            at += between(JOLT_S, rolls[5]) + JOLT_SLOWS_S * along;
            leads = false;
        }
        jolts
    }
}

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

impl Laugh {
    /// How much stronger or weaker than in the expression `control` is now.
    pub fn factor(&self, control: &str) -> f32 {
        let is = |names: &[&str]| names.iter().any(|name| control.starts_with(name));
        let opens = |least: f32| 1.0 + (1.0 - least) * (self.mouth - 1.0);
        let shakes = |n: usize| 1.0 + SHAKES[n] * (self.shakes[n] - 0.4);
        if is(&["jaw_drop"]) {
            opens(0.0)
        } else if is(&["lower_lip_depressor"]) {
            opens(PARTS)
        } else if is(&["upper_lip_raiser"]) {
            opens(PARTS) * shakes(1)
        } else if is(&["lip_corner_puller"]) {
            shakes(0)
        } else if is(&["cheek_raiser", "nose_wrinkler"]) {
            shakes(1)
        } else {
            1.0
        }
    }

    /// The controls that it moves besides those of its expression.
    pub fn more(&self) -> [(&'static str, f32); 5] {
        [
            ("eyes_closed", self.eyes),
            ("lid_tightener", self.lids),
            ("inner_brow_raiser", self.lifts),
            ("outer_brow_raiser", self.lifts),
            ("brow_lowerer", self.presses),
        ]
    }
}

fn between([least, most]: [f32; 2], roll: f32) -> f32 {
    least + (most - least) * roll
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
    play(seed, t, None)
}

/// The movement for `heard` at the moment `t` of its recording. `seed` decides
/// what the recording does not tell.
pub fn follow(seed: u64, heard: &Heard, t: f32) -> Laugh {
    play(seed, t - heard.from + LEADS_S, Some(heard.bouts()))
}

fn play(seed: u64, t: f32, heard: Option<Vec<Bout>>) -> Laugh {
    let mut dice = Dice(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) ^ 0x1a06);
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
    let opens_s = if heard.is_some() {
        OPENS_HEARD_S
    } else {
        OPENS_S
    };
    let (mut after, mut first, mut filled) = (0.0f32, true, 0.0);
    let mut told = heard.map(Vec::into_iter);
    loop {
        let bout = match &mut told {
            Some(bouts) => bouts.next(),
            // Two bouts more than needed, because the curve looks ahead.
            None => (after < t + 2.0 * (BOUT_S[1] + BREATH_S[1])).then(|| Bout {
                begins: after,
                long: between(BOUT_S, dice.roll()),
                breath: between(BREATH_S, dice.roll()),
                strong: if first {
                    1.0
                } else {
                    between([0.6, 1.0], dice.roll())
                },
                beats: None,
            }),
        };
        let Some(bout) = bout else { break };
        let &Bout {
            begins,
            long,
            breath,
            strong,
            ..
        } = &bout;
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
        let opened = begins + between(opens_s, dice.roll());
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
            for Jolt { at, size, rolls } in bout.jolts(seed) {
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
        }
        if ends + breath < t - 8.0 {
            // The curve only looks at the knots close to `t`.
            for knots in knots.iter_mut().chain([&mut opens, &mut squints]) {
                let last = knots.len() - 1;
                knots.drain(..last);
            }
        }
        after = ends + breath;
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

    /// Seven "ha", a breath, and four more.
    fn heard() -> Heard {
        let first = (0..7).map(|n| (1.0 + 0.2 * n as f32, 1.0 - 0.1 * n as f32));
        let second = (0..4).map(|n| (3.1 + 0.22 * n as f32, 0.6 - 0.1 * n as f32));
        Heard {
            from: 1.0,
            to: 4.0,
            by: 0.8,
            beats: first.chain(second).collect(),
        }
    }

    #[test]
    fn a_heard_laugh_has_the_bouts_of_its_recording() {
        let bouts = heard().bouts();
        assert_eq!(bouts.len(), 2);
        let counts: Vec<usize> = (bouts.iter()).map(|bout| bout.jolts(1).len()).collect();
        assert_eq!(counts, [7, 4]);
        // A roaring laugh without a breath still has more than one bout.
        let long = Heard {
            to: 7.0,
            beats: (0..30).map(|n| (1.0 + 0.2 * n as f32, 1.0)).collect(),
            ..heard()
        };
        assert!(long.bouts().iter().all(|bout| bout.long < 3.2));
        // A single "heh", and a laugh in which no "ha" was found.
        for beats in [vec![(1.0, 1.0)], Vec::new()] {
            assert_eq!(Heard { beats, ..heard() }.bouts().len(), 1);
        }
    }

    #[test]
    fn every_strong_ha_of_a_recording_shakes_the_face() {
        let heard = heard();
        for seed in 0..60 {
            for &(at, by) in heard.beats.iter().filter(|beat| beat.1 > 0.5) {
                let shakes = |t: f32| follow(seed, &heard, t).shakes[0];
                let peak = (0..30).map(|n| shakes(at + 0.01 * n as f32));
                let peak = peak.fold(0.0, f32::max);
                assert!(peak > 0.6 * by * by, "{seed}: {peak} at {at}");
            }
        }
    }

    #[test]
    fn a_heard_laugh_never_jumps() {
        let heard = heard();
        for seed in 0..60 {
            let film: Vec<Laugh> = (0..6 * RATE)
                .map(|n| follow(seed, &heard, n as f32 / RATE as f32))
                .collect();
            for pair in film.windows(2) {
                for axis in 0..3 {
                    let speed = (pair[1].head[axis] - pair[0].head[axis]).abs() * RATE as f32;
                    assert!(speed < 140.0, "{seed}: {speed} degrees a second");
                }
                let opens = (pair[1].mouth - pair[0].mouth).abs() * RATE as f32;
                assert!(opens < 14.0, "{seed}: the mouth opens by {opens} a second");
            }
        }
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
