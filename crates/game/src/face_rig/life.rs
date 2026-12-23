//! What a living face does by itself: it blinks, its eyes dart from point to
//! point, and an expression it holds is never quite still. All of it are
//! functions of a seed and the time, so a picture taken twice at the same
//! time is the same, and nothing here reaches the simulation.

/// The seconds in which the eyes blink once, somewhere, at the usual rate.
const BLINK_SLOT_S: f64 = 3.9;
/// The seconds the lids take to close, stay closed and open again. Lids
/// close more than twice as fast as they open.
const CLOSE_S: f64 = 0.075;
const HOLD_S: f64 = 0.025;
const OPEN_S: f64 = 0.17;
const BLINK_S: f64 = CLOSE_S + HOLD_S + OPEN_S;
/// The share of the slots without a blink, so some pauses are long.
const SKIPPED: f32 = 0.1;
/// The share of the blinks that come twice.
const DOUBLE: f32 = 0.12;
/// The least and the most seconds between the two halves of a double blink.
const DOUBLE_GAP_S: (f64, f64) = (0.03, 0.12);

/// The seconds the eyes rest on a point, at least.
const LOOK_SLOT_S: f64 = 0.9;
/// The share of the slots in which the eyes stay on the point they are on.
const STAY: f32 = 0.35;
/// The share of the points that lie far off.
const FAR: f32 = 0.12;
/// How far (degrees: to the side, and up or down) the eyes usually dart.
const NEAR_DEG: (f32, f32) = (2.2, 1.1);
/// How far (degrees) they dart to a far point.
const FAR_DEG: (f32, f32) = (6.0, 2.5);

/// The seconds the eyes stay on one part of a face that they look at, at
/// least, and how far (degrees) they go to its eyes and down to its mouth.
const FACE_SLOT_S: f64 = 0.8;
const FACE_EYES_DEG: (f32, f32) = (1.3, 0.3);
const FACE_MOUTH_DEG: f32 = 2.2;
/// The share of the times that they go to the mouth.
const TO_MOUTH: f32 = 0.06;
/// The seconds between the tiny jumps that eyes make on one point, and how
/// far (degrees) those go.
const TINY_SLOT_S: f64 = 0.55;
const TINY_DEG: f32 = 0.22;
/// The seconds in which a head that is held up drifts from one place to the
/// next, and how far (degrees: to the side, up, tilted).
const HEAD_SLOT_S: f64 = 2.3;
const HEAD_DEG: [f32; 3] = [1.5, 0.9, 0.9];

/// The seconds in which a held expression drifts from one strength to the
/// next.
const SWAY_SLOT_S: f64 = 1.7;
/// How much weaker the weaker side of a face shows an expression, at most.
const LOPSIDED: f32 = 0.1;
/// The seconds from one bout of laughter to the next, how many bursts a
/// second it has, and the least and the most bursts in it.
const LAUGH_SLOT_S: f64 = 2.6;
const LAUGH_HZ: f64 = 4.6;
const LAUGH_BURSTS: (f64, f64) = (4.0, 8.0);

/// A number from 0 up to 1 for `slot` of `seed`, another for each `salt`.
fn chance(seed: u64, slot: i64, salt: u64) -> f32 {
    // SplitMix64's mixing steps.
    let mut x = seed
        .wrapping_add((slot as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15))
        .wrapping_add(salt.wrapping_mul(0xD1B5_4A32_D192_ED03));
    x = (x ^ (x >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    x ^= x >> 31;
    (x >> 40) as f32 / (1u32 << 24) as f32
}

fn smooth(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// The seed of the head `name` that stands at place `index` of the scene.
pub fn seed(name: &str, index: usize) -> u64 {
    let start = 0xCBF2_9CE4_8422_2325u64;
    let hash = name.bytes().fold(start, |hash, byte| {
        (hash ^ u64::from(byte.to_ascii_lowercase())).wrapping_mul(0x0100_0000_01B3)
    });
    hash ^ (index as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15)
}

/// A blink under way.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Blink {
    /// When it began (seconds, the same clock).
    pub since: f64,
    /// How far the lids are closed, 0 to 1.
    pub closed: f32,
}

/// How far the lids are closed `at` seconds into a blink.
pub(super) fn closing(at: f64) -> f32 {
    if !(0.0..BLINK_S).contains(&at) {
        0.0
    } else if at < CLOSE_S {
        smooth((at / CLOSE_S) as f32)
    } else if at < CLOSE_S + HOLD_S {
        1.0
    } else {
        1.0 - smooth(((at - CLOSE_S - HOLD_S) / OPEN_S) as f32)
    }
}

/// The blink of `seed`'s eyes at `seconds`, `rate` times as often as usual
/// (0 for never), if one is under way.
pub fn blink(seed: u64, seconds: f64, rate: f32) -> Option<Blink> {
    if rate <= 0.0 || !rate.is_finite() || !seconds.is_finite() {
        return None;
    }
    // A double blink always ends within the slot it began in.
    let longest = 2.0 * BLINK_S + DOUBLE_GAP_S.1;
    let length = (BLINK_SLOT_S / f64::from(rate)).max(1.5 * longest);
    let slot = (seconds / length).floor();
    let at = seconds - slot * length;
    let slot = slot as i64;
    if chance(seed, slot, 1) < SKIPPED {
        return None;
    }
    let start = f64::from(chance(seed, slot, 2)) * (length - longest);
    let again = (chance(seed, slot, 3) < DOUBLE).then(|| {
        let gap = f64::from(chance(seed, slot, 4)) * (DOUBLE_GAP_S.1 - DOUBLE_GAP_S.0);
        start + BLINK_S + DOUBLE_GAP_S.0 + gap
    });
    let begun = again.filter(|&again| at >= again).unwrap_or(start);
    let closed = closing(at - begun);
    (closed > 0.0).then_some(Blink {
        since: seconds - at + begun,
        closed,
    })
}

/// The point the eyes rest on in `slot` (degrees: to the left, and up).
fn point(seed: u64, slot: i64) -> [f32; 2] {
    // The eyes stay on a point for at most five slots.
    let slot = (0..4)
        .map(|back| slot - back)
        .find(|&slot| chance(seed, slot, 11) >= STAY)
        .unwrap_or(slot - 4);
    let far = chance(seed, slot, 12) < FAR;
    let (side, up) = if far { FAR_DEG } else { NEAR_DEG };
    // The mean of two chances lies near the middle more often than not.
    let spread = |salt: u64| chance(seed, slot, salt) + chance(seed, slot, salt + 1) - 1.0;
    [side * 1.4 * spread(13), up * 1.4 * spread(15)]
}

/// Where `seed`'s eyes look at `seconds` (degrees: to the left, and up) when
/// nothing aims them, `size` times as far as usual.
pub fn saccade(seed: u64, seconds: f64, size: f32) -> [f32; 2] {
    if size <= 0.0 || !size.is_finite() || !seconds.is_finite() {
        return [0.0; 2];
    }
    let slot = (seconds / LOOK_SLOT_S).floor();
    let at = seconds - slot * LOOK_SLOT_S;
    let slot = slot as i64;
    let (from, to) = (point(seed, slot - 1), point(seed, slot));
    // A longer way takes longer, about 40 to 60 ms.
    let way = (to[0] - from[0]).hypot(to[1] - from[1]);
    let takes = 0.036 + 0.002 * f64::from(way);
    let start = f64::from(chance(seed, slot, 17)) * (LOOK_SLOT_S - 0.1);
    let along = smooth(((at - start) / takes) as f32);
    [0, 1].map(|axis| (from[axis] + (to[axis] - from[axis]) * along) * size)
}

/// Where on a face `seed`'s eyes rest at `seconds` (degrees: to the left, and
/// up), when they look at somebody a step or two away. They go from one eye
/// to the other and at times to the mouth, `size` times as far as usual.
pub fn attend(seed: u64, seconds: f64, size: f32) -> [f32; 2] {
    if size <= 0.0 || !size.is_finite() || !seconds.is_finite() {
        return [0.0; 2];
    }
    let part = |slot: i64| {
        let to_mouth = chance(seed, slot, 41) < TO_MOUTH;
        let other = if chance(seed, slot, 42) < 0.5 {
            1.0
        } else {
            -1.0
        };
        if to_mouth {
            [0.3 * other, -FACE_MOUTH_DEG]
        } else {
            [FACE_EYES_DEG.0 * other, FACE_EYES_DEG.1]
        }
    };
    let tiny = |slot: i64| [43, 44].map(|salt| TINY_DEG * (2.0 * chance(seed, slot, salt) - 1.0));
    let jump = |length: f64, salt: u64, takes: f64, at: &dyn Fn(i64) -> [f32; 2]| {
        let slot = (seconds / length).floor();
        let start = f64::from(chance(seed, slot as i64, salt)) * (length - 0.1);
        let along = smooth(((seconds - slot * length - start) / takes) as f32);
        let (from, to) = (at(slot as i64 - 1), at(slot as i64));
        [0, 1].map(|axis| from[axis] + (to[axis] - from[axis]) * along)
    };
    let (part, tiny) = (
        jump(FACE_SLOT_S, 45, 0.04, &part),
        jump(TINY_SLOT_S, 46, 0.02, &tiny),
    );
    [0, 1].map(|axis| (part[axis] + tiny[axis]) * size)
}

/// How far (degrees: to the left, up, and tilted to the left ear) `seed`'s
/// head has drifted at `seconds`.
pub fn head(seed: u64, seconds: f64) -> [f32; 3] {
    if !seconds.is_finite() {
        return [0.0; 3];
    }
    std::array::from_fn(|axis| {
        // The three ways never turn round at the same time.
        let at = seconds / HEAD_SLOT_S + 0.37 * axis as f64;
        let along = smooth((at - at.floor()) as f32);
        let [from, to] =
            [0, 1].map(|next| 2.0 * chance(seed, at.floor() as i64 + next, 51 + axis as u64) - 1.0);
        HEAD_DEG[axis] * (from + (to - from) * along)
    })
}

/// The side that `seed`'s head likes to turn and tilt to: 1 for the left.
pub fn tilts(seed: u64) -> f32 {
    if chance(seed, 0, 55) < 0.5 { 1.0 } else { -1.0 }
}

/// How strongly the left and the right side of `seed`'s face show an
/// expression. No face is the same on both sides.
pub fn sides(seed: u64) -> [f32; 2] {
    let weaker = 1.0 - LOPSIDED * chance(seed, 0, 21);
    if chance(seed, 0, 22) < 0.5 {
        [weaker, 1.0]
    } else {
        [1.0, weaker]
    }
}

/// Where between 0 and 1 a part of a held expression has drifted to at
/// `seconds`, another way for each `salt`.
pub fn sway(seed: u64, seconds: f64, salt: u64) -> f32 {
    if !seconds.is_finite() {
        return 1.0;
    }
    let slot = (seconds / SWAY_SLOT_S).floor();
    let along = smooth((seconds / SWAY_SLOT_S - slot) as f32);
    let [from, to] = [0, 1].map(|next| chance(seed, slot as i64 + next, salt));
    from + (to - from) * along
}

/// How far (0 to 1) a burst of `seed`'s laughter has shut the mouth at
/// `seconds`. Laughter comes in bouts of short bursts that grow weaker.
pub fn laugh(seed: u64, seconds: f64) -> f32 {
    if !seconds.is_finite() {
        return 0.0;
    }
    let slot = (seconds / LAUGH_SLOT_S).floor();
    let burst = (seconds - slot * LAUGH_SLOT_S) * LAUGH_HZ;
    let (least, most) = LAUGH_BURSTS;
    let bursts = (least + f64::from(chance(seed, slot as i64, 31)) * (most - least)).round();
    if burst >= bursts {
        return 0.0;
    }
    let wave = 0.5 - 0.5 * (burst * std::f64::consts::TAU).cos();
    (wave * (1.0 - 0.6 * burst / bursts)) as f32
}
