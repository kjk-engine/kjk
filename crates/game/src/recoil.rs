//! A character firing a blaster feels the shot in its gun, its arms and its
//! body.
//!
//! - **The gun:** each shot pushes the gun back along its barrel and lifts
//!   its muzzle at the wrist (`push`). A blaster pistol goes back 5 cm and
//!   lifts 3° (`PISTOL_PUSH`). Each gun of a pair seen from outside goes
//!   back 6 cm and flips 18°, as KOTOR's two-pistol shots flip them
//!   (`PAIR_PUSH`). A blaster rifle at the hip goes back 8 cm
//!   and lifts 1.2° (`HIP_RIFLE_PUSH`). A gun held like a rifle goes back
//!   less the further it is raised, down to 2.5 cm fully raised
//!   (`RAISED_RIFLE_BACK_M`), so it stays out of the face. The arm's solver
//!   then reaches the gun where the shot put it (`asset_ja::rig::Aim`). The
//!   elbow bends to take the push, and a rifle's support hand stays on the
//!   gun.
//! - **The shoulder and the chest:** before the arms reach the gun, the
//!   same push turns the gun-side collar bone back about the up axis
//!   (`Push::shoulder_deg`), so the shoulder gives way. At a scale of 1, a
//!   pistol's shoulder turns 2°. A rifle's shoulder turns 6° at the hip and
//!   11° fully raised, and a rifle shot also turns the chest the same way,
//!   2.5° at the hip and 4.5° fully raised (`Push::chest_deg`). A raised
//!   rifle's stock rests against the shoulder, so the shoulder then goes
//!   back with the gun, about 85% as far, and the body takes the kick. The
//!   arms reach the gun from where they stood before these turns, so the
//!   muzzle keeps its line.
//! - **The arms:** after the arms are posed, a pistol's forearm and upper
//!   arm follow the wrist's kick up by 2° and 1° (`turns`).
//! - **How much:** the gun's push and every turn are scaled by the gun's
//!   own kick rule against the wield's reference gun (`scale`). Every gun
//!   that is not a pistol moves like a rifle.
//! - **How fast:** the gun's push rises and settles as its handling says
//!   (`weapons::Handling::kick`), and is exactly nothing once it would fall
//!   below 1% of its peak. The shoulder's, the chest's and the arms' turns
//!   rise over `RISE_MS` and settle to exactly nothing over the wield's
//!   settle time (`share`). A new shot rises from what the last one left,
//!   so rapid fire never passes the motion of a single shot.
//! - **A pair** moves only the side whose gun fired.
//! - **Sustained fire:** from the third shot of a streak (`Streak`), the
//!   chest leans a few degrees toward the target (`lean_deg`). It holds
//!   the lean while the streak lasts and straightens once it ends.
//! - **First person:** the body looked through keeps only the gun's push,
//!   and the push follows the kicks made for a gun held before the eyes
//!   (`eye_kick`, `eye_push`). Each class of gun (a pistol, a rifle, a
//!   heavy repeater) kicks by the kind of shot: a plain shot, a Power Blast,
//!   a Rapid Shot or a Sniper Shot (`ShotKind`). The gun goes back along its
//!   barrel and tips about a point between the wrist and the muzzle
//!   (`Push::pivot`), then springs back and may swing a little past rest.
//!   Each shot also turns the gun a little to one side and rolls it
//!   (`Push::side_deg`, `Push::roll_deg`). No bone of that body turns, and
//!   its chest does not lean.
//!
//! The view alone: the sim's skeleton and its aim are not touched.

use bevy::math::{Quat, Vec3};
use sim::combat::sheet::Blaster;

use crate::aim_pose::Wield;

/// How long a shot's motion takes to reach its full size (ms).
pub(crate) const RISE_MS: f64 = 50.0;
/// How long a pistol's motion takes to settle after its full size (ms).
pub(crate) const PISTOL_SETTLE_MS: f64 = 250.0;
/// How long a rifle's motion takes to settle after its full size (ms).
pub(crate) const RIFLE_SETTLE_MS: f64 = 300.0;
/// The smallest scale of a wield's motion, for a gun that barely kicks.
pub(crate) const MIN_SCALE: f32 = 0.5;
/// The largest scale of a wield's motion, for a gun that kicks hard.
pub(crate) const MAX_SCALE: f32 = 2.0;
/// The forearm's outward turn (degrees) for each degree of the gun's
/// sideways kick.
pub(crate) const SIDE_PER_DEG: f32 = 4.0;
/// How far a pistol shot turns the collar bone back (degrees, at a scale
/// of 1).
pub(crate) const PISTOL_SHOULDER_DEG: f32 = 2.0;
/// How far a rifle shot turns the collar bone back (degrees, at a scale of
/// 1).
pub(crate) const RIFLE_SHOULDER_DEG: f32 = 6.0;
/// How far a rifle shot turns the chest so the gun side goes back
/// (degrees, at a scale of 1).
pub(crate) const RIFLE_CHEST_DEG: f32 = 2.5;
/// How far a fully raised rifle's shot turns the collar bone back (degrees,
/// at a scale of 1). The stock rests against the shoulder, so the shot
/// pushes the shoulder back about as far as the gun. A rifle partly raised
/// turns it in between (`body_of`).
pub(crate) const RAISED_RIFLE_SHOULDER_DEG: f32 = 11.0;
/// How far a fully raised rifle's shot turns the chest so the gun side goes
/// back (degrees, at a scale of 1).
pub(crate) const RAISED_RIFLE_CHEST_DEG: f32 = 4.5;

/// How far a blaster pistol's shot lifts its muzzle (degrees) and pushes
/// it back (metres), held alone. Every other pistol pushes by its
/// kick rule against the blaster pistol's (`scale`).
pub(crate) const PISTOL_PUSH: (f32, f32) = (3.0, 0.05);

/// How far each gun of a pair seen from outside flips its muzzle up on a
/// shot (degrees) and pushes it back (metres). KOTOR's two-pistol shots
/// flip each gun about 40° up from the wrist (`b6a1`, `b6a2` in
/// `s_male02`). This flip is under half of KOTOR's, so a pair fired quickly
/// still points near its aim between shots. Every other pair pushes by its
/// kick rule against the blaster pistol's (`scale`).
pub(crate) const PAIR_PUSH: (f32, f32) = (18.0, 0.06);
/// How far a blaster rifle's shot lifts its muzzle (degrees) and pushes it
/// back (metres) while it is held at the hip. Every other gun held like a
/// rifle pushes by its kick rule against the blaster rifle's (`scale`).
pub(crate) const HIP_RIFLE_PUSH: (f32, f32) = (1.2, 0.08);
/// How far any gun held like a rifle is pushed back (metres) when it is
/// fully raised. The aim pose holds the rifle's stock at the shoulder, so
/// the push moves the shoulder back with it rather than the gun into the
/// face (`posed`).
pub(crate) const RAISED_RIFLE_BACK_M: f32 = 0.025;

/// How far a shot turns a gun held before the eyes to one side and rolls
/// it (degrees, at a scale of 1), at the most: a pistol, or each gun of a
/// pair, and every other gun. Each shot picks its own side for each and a
/// share from half to all of it (`wobble_of`). It comes and goes with the
/// shot's push. A modern shooter's guns move so with every shot. These
/// guns shoot bolts rather than bullets, so they move less. At the sights
/// `WOBBLE_AT_SIGHTS` of it is left.
pub(crate) const PISTOL_WOBBLE: (f32, f32) = (0.9, 2.5);
pub(crate) const RIFLE_WOBBLE: (f32, f32) = (0.5, 1.5);
pub(crate) const WOBBLE_AT_SIGHTS: f32 = 0.6;

/// The chest bone.
const CHEST: &str = "torsoupr_g";

/// How hard a gun kicks the aim (degrees): up, and to one side.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Kick {
    pub up: f32,
    pub side: f32,
}

/// The kick of `blaster`, as its rule says (`sim::combat::bloom::tune`).
pub(crate) fn kick_of(blaster: Blaster) -> Kick {
    let tune = sim::combat::bloom::tune(blaster);
    Kick {
        up: tune.kick_up,
        side: tune.kick_side,
    }
}

/// Each hand's last shot and the one before it (sim ms), and what kind of
/// shot each was (`ShotKind`). The first of each pair is the right hand,
/// the second the left.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Shots {
    pub last: [Option<f64>; 2],
    pub before: [Option<f64>; 2],
    pub kind: [ShotKind; 2],
    pub kind_before: [ShotKind; 2],
}

impl Shots {
    /// No shot yet.
    pub(crate) const NONE: Shots = Shots {
        last: [None; 2],
        before: [None; 2],
        kind: [ShotKind::Plain; 2],
        kind_before: [ShotKind::Plain; 2],
    };

    /// The shots of the guns held, from each hand's shots (`all`). A pair
    /// keeps each hand's own. One gun is the gun out whichever hand the
    /// sim names, so it takes the shots of the hand that fired last, in the
    /// first slot.
    pub(crate) fn held(all: Shots, pair: bool) -> Shots {
        if pair {
            return all;
        }
        let last = all.last;
        let hand =
            usize::from(last[1].is_some_and(|left| last[0].is_none_or(|right| left > right)));
        Shots {
            last: [last[hand], None],
            before: [all.before[hand], None],
            kind: [all.kind[hand], ShotKind::Plain],
            kind_before: [all.kind_before[hand], ShotKind::Plain],
        }
    }

    /// Hand `hand`'s last shot and the time since the shot before it (ms).
    fn of(&self, hand: usize) -> Option<(f64, Option<f64>)> {
        let last = self.last[hand]?;
        Some((last, self.before[hand].map(|before| last - before)))
    }
}

/// What kind of shot a gun fired: a plain shot, or one of the blaster feat
/// attacks (`sim::combat::specials`). The gun before the eyes kicks by its
/// kind (`eye_push`).
#[derive(Debug, Default, Clone, Copy, PartialEq)]
pub(crate) enum ShotKind {
    #[default]
    Plain,
    /// A Power Blast, and how far its charge had come (0 to 1).
    PowerBlast(f32),
    RapidShot,
    SniperShot,
}

impl ShotKind {
    /// The kind of the shot a body fired at `at_ms` (sim ms), from how its
    /// feat attack stood just before the shot (`then`) and as it left
    /// (`now`). A steadying let go is a Sniper Shot. A charge let go is a
    /// Power Blast, charged as long as it was held, up to
    /// `specials::CHARGE_STEPS` steps. A burst under way is a Rapid Shot.
    /// Anything else is a plain shot.
    pub(crate) fn of(
        then: &sim::combat::specials::Shooting,
        now: &sim::combat::specials::Shooting,
        at_ms: f64,
    ) -> ShotKind {
        Self::of_with_rules(then, now, at_ms, &rules::DEFAULTS)
    }

    pub(crate) fn of_with_rules(
        then: &sim::combat::specials::Shooting,
        now: &sim::combat::specials::Shooting,
        at_ms: f64,
        book: &rules::RuleBook,
    ) -> ShotKind {
        use sim::combat::specials::{CHARGE_STEP_MS, CHARGE_STEPS};
        if then.sniper_ready_with_rules(at_ms.max(0.0) as u64, book) {
            ShotKind::SniperShot
        } else if then.steadying {
            ShotKind::Plain
        } else if let Some(from) = then.charging_from {
            let full = (CHARGE_STEP_MS * CHARGE_STEPS) as f64;
            ShotKind::PowerBlast(((at_ms - from as f64) / full).clamp(0.0, 1.0) as f32)
        } else if then.burst > 0 || now.burst > 0 {
            ShotKind::RapidShot
        } else {
            ShotKind::Plain
        }
    }
}

/// The longest gap between two shots of one streak (ms). It is longer than
/// the 1000 ms between two shots of the slowest gun.
pub(crate) const SUSTAIN_GAP_MS: f64 = 1100.0;
/// The shot of a streak that starts the chest's lean.
pub(crate) const LEAN_SHOTS: u16 = 3;
/// How far the chest leans toward the aim during sustained fire (degrees).
pub(crate) const LEAN_DEG: f32 = 4.0;
/// How long the chest takes to lean in fully (ms).
pub(crate) const LEAN_IN_MS: f64 = 300.0;
/// How long the chest takes to straighten once the streak ends (ms).
pub(crate) const LEAN_OUT_MS: f64 = 400.0;

/// A run of shots with no gap longer than `SUSTAIN_GAP_MS`. It keeps when
/// the run began, how many shots it has, when its third shot came (the
/// start of the lean), and its last shot (sim ms). It also keeps the run
/// before it while that run's lean still eases out (`ended`), so a new run
/// never cuts that lean short.
#[derive(Debug, Default, Clone, Copy, PartialEq)]
pub(crate) struct Streak {
    since_ms: f64,
    shots: u16,
    leaned_ms: Option<f64>,
    last_ms: f64,
    /// The run before: when it leaned and its last shot.
    ended: Option<(f64, f64)>,
}

impl Streak {
    /// Counts a shot fired at `at_ms`. A shot after a gap longer than
    /// `SUSTAIN_GAP_MS` starts a new run.
    pub(crate) fn shot(&mut self, at_ms: f64) {
        if self.shots == 0 || at_ms - self.last_ms > SUSTAIN_GAP_MS {
            *self = Streak {
                since_ms: at_ms,
                shots: 0,
                leaned_ms: None,
                last_ms: at_ms,
                ended: self.leaned_ms.map(|leaned| (leaned, self.last_ms)),
            };
        }
        self.shots = self.shots.saturating_add(1);
        if self.shots == LEAN_SHOTS {
            self.leaned_ms = Some(at_ms);
        }
        self.last_ms = at_ms;
    }
}

/// The chest's lean toward the aim at `now_ms` (degrees, 0 to `LEAN_DEG`).
/// It eases in over `LEAN_IN_MS` from the streak's third shot, holds until
/// `SUSTAIN_GAP_MS` after its last shot, and eases out over `LEAN_OUT_MS`.
/// While the run before still eases out, the larger of the two leans
/// shows.
pub(crate) fn lean_deg(streak: &Streak, now_ms: f64) -> f32 {
    let current = streak.leaned_ms.map(|leaned| (leaned, streak.last_ms));
    let lean = [current, streak.ended]
        .into_iter()
        .flatten()
        .map(|(leaned_ms, last_ms)| {
            let end = last_ms + SUSTAIN_GAP_MS;
            smoothstep((now_ms.min(end) - leaned_ms) / LEAN_IN_MS)
                * (1.0 - smoothstep((now_ms - end) / LEAN_OUT_MS))
        })
        .fold(0.0, f64::max);
    LEAN_DEG * lean as f32
}

/// What the motion needs of one body this frame.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Firing {
    /// How the body holds its guns, or `None` without a gun in hand.
    pub wield: Option<Wield>,
    /// The blaster in each hand, the right first. A pair has one in each
    /// hand, one gun has it first, and a hand without a gun has none.
    pub blasters: [Option<Blaster>; 2],
    pub shots: Shots,
    pub streak: Streak,
    /// How far the guns are raised to aim, from 0 at the hip to 1 before
    /// the eyes (`cast::Figure::raise_share`).
    pub raise: f32,
    /// The player looks through this body's eyes (first person).
    pub looked_through: bool,
    /// How the gun before the eyes kicks: as a pistol, a rifle or a heavy
    /// repeater (`EyeGun`). It counts only while `looked_through`.
    pub eye_gun: EyeGun,
    pub alive: bool,
}

/// A shot's push on one gun at one moment. `up_deg` lifts the muzzle about
/// a point `pivot` of the way from the wrist to the muzzle (0 for the
/// wrist), and `back_m` moves the gun back along its barrel (metres). A
/// negative `up_deg` takes the muzzle down.
/// Before the arms reach the gun, `chest_deg` turns the chest about the up
/// axis so the gun side goes back, and `shoulder_deg` turns the gun-side
/// collar bone back the same way. A gun held before the eyes is also
/// turned `side_deg` to the left and rolled `roll_deg` with its top to the
/// left (`PISTOL_WOBBLE`, `RIFLE_WOBBLE`).
#[derive(Debug, Default, Clone, Copy, PartialEq)]
pub(crate) struct Push {
    pub up_deg: f32,
    pub back_m: f32,
    pub shoulder_deg: f32,
    pub chest_deg: f32,
    pub side_deg: f32,
    pub roll_deg: f32,
    pub pivot: f32,
}

/// A turn over a posed bone. Its pitch turns the bone about the body's
/// right axis, and a positive pitch lifts the muzzle or rocks the bone
/// back. Its yaw turns the bone about the body's up axis. A positive yaw
/// turns an arm bone outward, and turns the chest so its right side goes
/// back. Both are in degrees.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Turn {
    pub node: &'static str,
    pub pitch_deg: f32,
    pub yaw_deg: f32,
}

/// A bone a shot turns. `nodes` holds the bone when the right hand fires
/// and when the left one does. `pitch_deg` and `yaw_deg` are its turn at a
/// scale of 1. The forearm also turns outward with the gun's sideways kick
/// (`sideways`).
struct Part {
    nodes: [&'static str; 2],
    pitch_deg: f32,
    yaw_deg: f32,
    sideways: bool,
}

/// A pistol, or each gun of a pair: the forearm and the upper arm follow
/// the wrist's kick up.
const PISTOL: &[Part] = &[
    Part {
        nodes: ["rforearm_g", "lforearm_g"],
        pitch_deg: 2.0,
        yaw_deg: 0.0,
        sideways: true,
    },
    Part {
        nodes: ["rbicep_g", "lbicep_g"],
        pitch_deg: 1.0,
        yaw_deg: 0.0,
        sideways: false,
    },
];
/// The bones a wield's shot turns after the arms are posed. A rifle's
/// chest turns before the arms reach the gun instead (`Push::chest_deg`).
fn parts(wield: Wield) -> &'static [Part] {
    match wield {
        Wield::Pistol | Wield::Pair => PISTOL,
        Wield::Rifle => &[],
    }
}

/// How far the wield's shot turns the collar bone back and the chest so the
/// gun side goes back (degrees, at a scale of 1), with its guns raised as
/// far as `raise` says (0 at the hip, 1 fully raised). A rifle's turns grow
/// from the hip's (`RIFLE_SHOULDER_DEG`, `RIFLE_CHEST_DEG`) to the fully
/// raised rifle's (`RAISED_RIFLE_SHOULDER_DEG`, `RAISED_RIFLE_CHEST_DEG`).
/// A pistol's shoulder turns `PISTOL_SHOULDER_DEG` and its chest does not
/// turn.
fn body_of(wield: Wield, raise: f32) -> (f32, f32) {
    let raise = raise.clamp(0.0, 1.0);
    match wield {
        Wield::Pistol | Wield::Pair => (PISTOL_SHOULDER_DEG, 0.0),
        Wield::Rifle => (
            RIFLE_SHOULDER_DEG + (RAISED_RIFLE_SHOULDER_DEG - RIFLE_SHOULDER_DEG) * raise,
            RIFLE_CHEST_DEG + (RAISED_RIFLE_CHEST_DEG - RIFLE_CHEST_DEG) * raise,
        ),
    }
}

/// How long the wield's motion takes to settle after its full size (ms).
fn settle_ms(wield: Wield) -> f64 {
    match wield {
        Wield::Pistol | Wield::Pair => PISTOL_SETTLE_MS,
        Wield::Rifle => RIFLE_SETTLE_MS,
    }
}

/// `x` eased in and out, from 0 at 0 to 1 at 1.
fn smoothstep(x: f64) -> f64 {
    let x = x.clamp(0.0, 1.0);
    x * x * (3.0 - 2.0 * x)
}

/// A lone shot's share of its motion `t_ms` after it.
fn pulse(wield: Wield, t_ms: f64) -> f64 {
    if t_ms < 0.0 {
        0.0
    } else if t_ms < RISE_MS {
        smoothstep(t_ms / RISE_MS)
    } else {
        1.0 - smoothstep((t_ms - RISE_MS) / settle_ms(wield))
    }
}

/// The share of a shot's motion (0 to 1) `since_ms` after it, `gap_ms`
/// after the shot before it. While it rises, it starts from what the shot
/// before left, and it never falls below what that shot still shows.
pub(crate) fn share(wield: Wield, since_ms: f64, gap_ms: Option<f64>) -> f32 {
    let share = if since_ms < 0.0 {
        0.0
    } else if since_ms < RISE_MS {
        let rise = smoothstep(since_ms / RISE_MS);
        gap_ms.map_or(rise, |gap| {
            let left = pulse(wield, gap);
            (left + (1.0 - left) * rise).max(pulse(wield, since_ms + gap))
        })
    } else {
        pulse(wield, since_ms)
    };
    share as f32
}

/// The scale of the wield's motion for a gun of `kick`: its upward kick
/// against the wield's reference gun, the blaster pistol for a pistol or a
/// pair and the blaster rifle for any other gun.
pub(crate) fn scale(wield: Wield, kick: Kick) -> f32 {
    let reference = match wield {
        Wield::Pistol | Wield::Pair => rules::weapons::pistol::KICK[0],
        Wield::Rifle => rules::weapons::rifle::KICK[0],
    };
    (kick.up / reference).clamp(MIN_SCALE, MAX_SCALE)
}

/// Adds a turn of `node`, to any it already has.
fn add(turns: &mut Vec<Turn>, node: &'static str, pitch_deg: f32, yaw_deg: f32) {
    if pitch_deg == 0.0 && yaw_deg == 0.0 {
        return;
    }
    match turns.iter_mut().find(|turn| turn.node == node) {
        Some(turn) => {
            turn.pitch_deg += pitch_deg;
            turn.yaw_deg += yaw_deg;
        }
        None => turns.push(Turn {
            node,
            pitch_deg,
            yaw_deg,
        }),
    }
}

/// The push of hand `hand`'s gun at `now_ms` (the first hand is the right,
/// or one gun). A body that is dead, or whose hand holds no gun, has none.
/// The gun is pushed as far as the wield's reference push (`PISTOL_PUSH`,
/// `HIP_RIFLE_PUSH`) times the gun's scale (`scale`). A gun held like a
/// rifle is pushed back less the further it is raised, down to
/// `RAISED_RIFLE_BACK_M` when fully raised. The push rises and settles as
/// the gun's handling says (`weapons::Handling::kick`). The shoulder's and
/// the chest's turns follow the wield's motion, and the body looked
/// through has neither.
pub(crate) fn push(firing: &Firing, hand: usize, now_ms: f64) -> Push {
    if firing.looked_through {
        return eye_push(firing, hand, now_ms);
    }
    let (Some(wield), Some(blaster), Some((last, gap))) = (
        firing.wield.filter(|_| firing.alive),
        firing.blasters[hand],
        firing.shots.of(hand),
    ) else {
        return Push::default();
    };
    let gun =
        crate::weapons::handling(blaster).kick((now_ms - last) as f32, gap.map(|gap| gap as f32));
    let scale = scale(wield, kick_of(blaster));
    let (up_deg, back_m) = match wield {
        Wield::Pistol => (PISTOL_PUSH.0 * scale, PISTOL_PUSH.1 * scale),
        Wield::Pair => (PAIR_PUSH.0 * scale, PAIR_PUSH.1 * scale),
        Wield::Rifle => {
            let raise = firing.raise.clamp(0.0, 1.0);
            let back = HIP_RIFLE_PUSH.1 * scale;
            (
                HIP_RIFLE_PUSH.0 * scale,
                back + (RAISED_RIFLE_BACK_M - back) * raise,
            )
        }
    };
    let body = scale * share(wield, now_ms - last, gap);
    let (shoulder, chest) = body_of(wield, firing.raise);
    let (shoulder_deg, chest_deg) = (shoulder * body, chest * body);
    let (side, roll) = wobble_of(last);
    let (side_most, roll_most) = match wield {
        Wield::Pistol | Wield::Pair => PISTOL_WOBBLE,
        Wield::Rifle => RIFLE_WOBBLE,
    };
    let steady = 1.0 - (1.0 - WOBBLE_AT_SIGHTS) * firing.raise.clamp(0.0, 1.0);
    let wobble = scale * gun * steady;
    Push {
        up_deg: up_deg * gun,
        back_m: back_m * gun,
        shoulder_deg,
        chest_deg,
        side_deg: side * side_most * wobble,
        roll_deg: roll * roll_most * wobble,
        pivot: 0.0,
    }
}

/// How a gun held before the eyes kicks (`eye_push`): as a pistol (alone,
/// in both hands, or one of a pair), as a rifle, or as a heavy repeater.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub(crate) enum EyeGun {
    #[default]
    Pistol,
    Rifle,
    Heavy,
}

/// One kind of shot's kick on a gun held before the eyes, at the hip, for
/// the class's reference gun. The kick pushes the gun `back_m` back along
/// its barrel and tips it `tip_deg` up about a point `pivot` of the way
/// from the wrist to the muzzle. A negative tip takes the muzzle down. The
/// kick reaches its peak over `rise_ms`, stays there for `hold_ms`, and
/// then springs back (`spring`: how fast, in radians a second, and how
/// damped). A spring damped less than 1 swings past rest and back. While
/// the gun keeps firing, `sustain` holds a further share of the kick on:
/// the share, then how long it takes to come in, how long it stays after
/// each shot, and how long it takes to go (ms). `wobble` is how much of the
/// class's sideways turn and roll the shot shows (`PISTOL_WOBBLE`,
/// `RIFLE_WOBBLE`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct EyeKick {
    pub back_m: f32,
    pub tip_deg: f32,
    pub pivot: f32,
    pub rise_ms: f64,
    pub hold_ms: f64,
    pub spring: (f64, f64),
    pub sustain: (f32, f64, f64, f64),
    pub wobble: f32,
}

/// No sustained share.
const NO_SUSTAIN: (f32, f64, f64, f64) = (0.0, 1.0, 0.0, 1.0);

/// The kicks of a gun held before the eyes. Each kick below says how the
/// gun moves on the screen.
///
/// - **A pistol's plain shot:** the back of the pistol snaps down and
///   toward the eye in 33 ms while its muzzle stays on its line. The
///   pistol goes back 3.5 cm and tips 2.5° up about a point near the
///   muzzle. It springs back in about 0.1 s, swings about 13% of the way
///   past rest, and settles. A pistol in both hands kicks the same way.
/// - **A pistol's Rapid Shot:** the pistol is pushed 7 cm back and held
///   there through the burst. It comes back in about 0.1 s after the
///   burst's last shot, without swinging past rest.
/// - **A pistol's Power Blast:** the muzzle flips up 12° about the wrist,
///   and the pistol goes back 2.5 cm. A Power Blast let go at once kicks
///   60% as hard as one fully charged.
/// - **A pistol's Sniper Shot** has no clip. It kicks as a Power Blast
///   does, harder (a 15° flip) and slower to settle.
/// - **A rifle's plain shot:** the rifle goes back 4 cm and tips 3° up. It
///   springs back in about 85 ms and swings a third of the way past rest
///   before it settles.
/// - **A rifle's Rapid Shot:** each shot of the burst kicks the rifle back
///   1.5 cm and tips its muzzle 2.5° up. Half again of that stays on while
///   the burst goes on, so the rifle sits back and shakes.
/// - **A rifle's Power Blast:** the rifle goes back 7.5 cm and tips 7.5°
///   up, and comes back over about 0.15 s.
/// - **A rifle's Sniper Shot:** the rifle goes back 3 cm and its muzzle
///   flips 5.5° up. It settles over about 0.3 s.
/// - **A heavy repeater's plain shot:** each shot kicks it back only
///   0.8 cm, with its muzzle 0.4° down. While it keeps firing, twice that
///   stays on, so the gun sits back and shakes as the clip's gatling does.
/// - **A heavy repeater's Power Blast and Sniper Shot** have no clips. They
///   kick as a rifle's do, harder. The gun goes back 9 cm and 10 cm, and
///   its rear goes up behind the arms so the front tips 6° and 8° down.
///
/// At the sights every kick is `EYE_KICK_AT_SIGHTS` as large.
pub(crate) fn eye_kick(gun: EyeGun, kind: ShotKind) -> EyeKick {
    let kick = |back_m, tip_deg, pivot, rise_ms, hold_ms, spring, wobble| EyeKick {
        back_m,
        tip_deg,
        pivot,
        rise_ms,
        hold_ms,
        spring,
        sustain: NO_SUSTAIN,
        wobble,
    };
    match (gun, kind) {
        (EyeGun::Pistol, ShotKind::Plain) => kick(0.035, 2.5, 0.85, 33.0, 0.0, (26.0, 0.55), 1.0),
        (EyeGun::Pistol, ShotKind::RapidShot) => {
            kick(0.07, 0.5, 0.85, 33.0, 160.0, (32.0, 0.85), 1.3)
        }
        (EyeGun::Pistol, ShotKind::PowerBlast(_)) => {
            kick(0.025, 12.0, 0.1, 50.0, 30.0, (18.0, 0.5), 1.2)
        }
        (EyeGun::Pistol, ShotKind::SniperShot) => {
            kick(0.03, 15.0, 0.1, 55.0, 50.0, (13.0, 0.55), 1.2)
        }
        (EyeGun::Rifle, ShotKind::Plain) => kick(0.04, 3.0, 0.2, 50.0, 0.0, (24.0, 0.32), 1.0),
        (EyeGun::Rifle, ShotKind::RapidShot) => EyeKick {
            sustain: (0.5, 100.0, 150.0, 150.0),
            ..kick(0.015, 2.5, 0.0, 25.0, 0.0, (36.0, 0.45), 0.8)
        },
        (EyeGun::Rifle, ShotKind::PowerBlast(_)) => {
            kick(0.075, 7.5, 0.1, 65.0, 30.0, (20.0, 0.5), 1.2)
        }
        (EyeGun::Rifle, ShotKind::SniperShot) => kick(0.03, 5.5, 0.1, 35.0, 20.0, (16.0, 0.6), 1.2),
        (EyeGun::Heavy, ShotKind::Plain) => EyeKick {
            sustain: (2.0, 120.0, 60.0, 200.0),
            ..kick(0.008, -0.4, 0.2, 20.0, 0.0, (50.0, 0.4), 0.6)
        },
        (EyeGun::Heavy, ShotKind::RapidShot) => EyeKick {
            sustain: (1.5, 100.0, 150.0, 180.0),
            ..kick(0.015, -1.0, 0.2, 25.0, 0.0, (36.0, 0.45), 0.8)
        },
        (EyeGun::Heavy, ShotKind::PowerBlast(_)) => {
            kick(0.09, -6.0, 0.3, 60.0, 40.0, (17.0, 0.5), 1.2)
        }
        (EyeGun::Heavy, ShotKind::SniperShot) => {
            kick(0.10, -8.0, 0.3, 60.0, 60.0, (12.0, 0.55), 1.2)
        }
    }
}

/// A disruptor's Rapid Shot before the eyes. The disruptor sits back 1 cm
/// with its muzzle 1.25° up while the burst goes on. It comes in over
/// 50 ms and goes over 80 ms after the burst. Each shot of the burst adds a
/// small jolt of 4 mm back and 0.5° up, so the gun shakes a little where it
/// sits, as the rifle does in the clip of a rifle's rapid fire.
/// The disruptor's own kick rule does not scale it up, as it scales its
/// other kicks to twice the blaster rifle's (`eye_kick_for`).
const DISRUPTOR_RAPID_SHOT: EyeKick = EyeKick {
    back_m: 0.004,
    tip_deg: 0.5,
    pivot: 0.0,
    rise_ms: 25.0,
    hold_ms: 0.0,
    spring: (36.0, 0.6),
    sustain: (2.5, 50.0, 160.0, 80.0),
    wobble: 0.5,
};

/// The kick of a shot of `kind` from `blaster` held before the eyes as a
/// gun of the class `gun`, and how large it is against the class's
/// reference gun. Each kind's kick is the class's (`eye_kick`), scaled by
/// the gun's own kick rule (`eye_scale`). A disruptor's Rapid Shot kicks as
/// `DISRUPTOR_RAPID_SHOT` says, at that size.
fn eye_kick_for(gun: EyeGun, blaster: Blaster, kind: ShotKind) -> (EyeKick, f32) {
    if gun == EyeGun::Rifle && blaster == Blaster::Disruptor && kind == ShotKind::RapidShot {
        return (DISRUPTOR_RAPID_SHOT, 1.0);
    }
    (eye_kick(gun, kind), eye_scale(gun, blaster))
}

/// How large a kick is at the sights, against its size at the hip.
pub(crate) const EYE_KICK_AT_SIGHTS: f32 = 0.45;
/// How hard a Power Blast let go at once kicks, against one fully charged.
pub(crate) const UNCHARGED_KICK: f32 = 0.6;
/// The share of a kick's spring below which it has stopped: the spring is
/// faded out to exactly nothing by the time its swing is this small.
const SPRING_CUT: f64 = 0.01;

/// A kick's spring released from 1 at rest, `t_ms` after it was let go: a
/// damped swing back to 0. Its last part fades out, so it is exactly 0 once
/// its swing has fallen below `SPRING_CUT` (`spring_end_ms`).
fn spring_at((pace, damping): (f64, f64), t_ms: f64) -> f64 {
    if t_ms <= 0.0 {
        return 1.0;
    }
    let end = spring_end_ms((pace, damping));
    if t_ms >= end {
        return 0.0;
    }
    let t = t_ms / 1000.0;
    let swing = if damping < 1.0 {
        let free = (1.0 - damping * damping).sqrt();
        let turn = pace * free * t;
        (-damping * pace * t).exp() * (turn.cos() + damping / free * turn.sin())
    } else {
        (-pace * t).exp() * (1.0 + pace * t)
    };
    // The last 40% of its time fades the swing out smoothly.
    swing * (1.0 - smoothstep((t_ms - 0.6 * end) / (0.4 * end)))
}

/// When a kick's spring has stopped (ms after it was let go): when its swing
/// can no longer pass `SPRING_CUT` of the kick.
fn spring_end_ms((pace, damping): (f64, f64)) -> f64 {
    let rate = pace * damping.min(1.0);
    let height = if damping < 1.0 {
        1.0 / (1.0 - damping * damping).sqrt()
    } else {
        // A critically damped spring's (1 + pace t) factor, bounded.
        4.0
    };
    1000.0 * (height / SPRING_CUT).ln() / rate.max(1.0)
}

/// A lone shot's kick `t_ms` after it, as a share of its peak: up over the
/// rise, held, then sprung back.
fn eye_pulse(kick: &EyeKick, t_ms: f64) -> f64 {
    if t_ms < 0.0 {
        0.0
    } else if t_ms < kick.rise_ms {
        smoothstep(t_ms / kick.rise_ms)
    } else {
        spring_at(kick.spring, t_ms - kick.rise_ms - kick.hold_ms)
    }
}

/// A lone shot's sustained share `t_ms` after it (0 to 1): in, held, out.
fn eye_sustain(kick: &EyeKick, t_ms: f64) -> f64 {
    let (_, in_ms, hold_ms, out_ms) = kick.sustain;
    if t_ms < 0.0 {
        0.0
    } else if t_ms < in_ms {
        smoothstep(t_ms / in_ms)
    } else {
        1.0 - smoothstep((t_ms - in_ms - hold_ms) / out_ms)
    }
}

/// How hard a shot of `kind` kicks against its kind's full kick: a Power
/// Blast by its charge, from `UNCHARGED_KICK` to all of it.
fn kind_share(kind: ShotKind) -> f32 {
    match kind {
        ShotKind::PowerBlast(charge) => {
            UNCHARGED_KICK + (1.0 - UNCHARGED_KICK) * charge.clamp(0.0, 1.0)
        }
        _ => 1.0,
    }
}

/// The scale of a gun's kick before the eyes against its class's
/// reference gun (the blaster pistol, the blaster rifle, the heavy
/// repeater): the ratio of their upward kicks, from `MIN_SCALE` to
/// `MAX_SCALE`.
fn eye_scale(gun: EyeGun, blaster: Blaster) -> f32 {
    let reference = match gun {
        EyeGun::Pistol => rules::weapons::pistol::KICK[0],
        EyeGun::Rifle => rules::weapons::rifle::KICK[0],
        EyeGun::Heavy => rules::weapons::repeater::KICK[0],
    };
    (kick_of(blaster).up / reference).clamp(MIN_SCALE, MAX_SCALE)
}

/// One part of a shot's kick at `t_ms` after it (metres back and degrees
/// up), with `left` of the shot before still showing as it fired. A new
/// shot rises from what the last one left to its own peak, or keeps the
/// last one's when that is larger, and springs back from there.
fn risen(left: [f64; 2], peak: [f64; 2], rise_ms: f64, shape: f64, t_ms: f64) -> [f64; 2] {
    std::array::from_fn(|axis| {
        let (left, peak) = (left[axis], peak[axis]);
        let top = if left.abs() > peak.abs() && left * peak > 0.0 {
            left
        } else {
            peak
        };
        if t_ms < rise_ms {
            left + (top - left) * smoothstep(t_ms / rise_ms)
        } else {
            top * shape
        }
    })
}

/// The push on the gun in hand `hand` of a body looked through, at `now_ms`
/// (`EyeKick`). The kick is that of the gun's class (`Firing::eye_gun`)
/// and of the kind of shot (`ShotKind`), scaled by the gun's own kick rule
/// (`eye_scale`), by a Power Blast's charge, and down to
/// `EYE_KICK_AT_SIGHTS` as the gun comes up to the sights. The shoulder
/// and the chest do not turn.
pub(crate) fn eye_push(firing: &Firing, hand: usize, now_ms: f64) -> Push {
    let (Some(_), Some(blaster), Some((last, gap))) = (
        firing.wield.filter(|_| firing.alive),
        firing.blasters[hand],
        firing.shots.of(hand),
    ) else {
        return Push::default();
    };
    let gun = firing.eye_gun;
    let raise = firing.raise.clamp(0.0, 1.0);
    let sights = 1.0 - (1.0 - EYE_KICK_AT_SIGHTS) * raise;
    let (kind, before) = (firing.shots.kind[hand], firing.shots.kind_before[hand]);
    let full = |kind: ShotKind| {
        let (kick, scale) = eye_kick_for(gun, blaster, kind);
        let size = f64::from(scale * sights * kind_share(kind));
        (
            kick,
            scale,
            [
                f64::from(kick.back_m) * size,
                f64::from(kick.tip_deg) * size,
            ],
        )
    };
    let since = now_ms - last;
    // Render time can trail the newest snapshot slightly; evaluate the
    // previous shot instead of prematurely applying the upcoming shot's
    // wobble or freezing on `gap`.
    if since < 0.0 {
        let Some(gap) = gap else {
            return Push::default();
        };
        let prev_at = last - gap;
        if now_ms < prev_at {
            return Push::default();
        }
        let mut prior = *firing;
        prior.shots.last[hand] = Some(prev_at);
        prior.shots.before[hand] = None;
        prior.shots.kind[hand] = before;
        return eye_push(&prior, hand, now_ms);
    }
    let (kick, scale, peak) = full(kind);
    // Carry prior pulse and sustain in physical units (metres, degrees) so
    // switching shot kinds never snaps and continuous rapid fire stays smooth.
    let (pulse_left, sustain_left, was_out_ms) = gap.map_or(([0.0; 2], [0.0; 2], 0.0), |gap| {
        let (was, _, was_peak) = full(before);
        let pulse = eye_pulse(&was, gap);
        let sustain_shape = if was.sustain.0 > 0.0 && gap < was.sustain.1 {
            // Continuous fire faster than `in_ms`: stay at full sustain
            // instead of dropping back on shot 3+.
            eye_sustain(&was, gap).max(1.0)
        } else {
            eye_sustain(&was, gap)
        };
        let sustain = f64::from(was.sustain.0) * sustain_shape;
        (
            was_peak.map(|axis| axis * pulse),
            was_peak.map(|axis| axis * sustain),
            was.sustain.3,
        )
    });
    let pulse = risen(
        pulse_left,
        peak,
        kick.rise_ms,
        eye_pulse(&kick, since),
        since,
    );
    let (share, in_ms, ..) = kick.sustain;
    let sustained: [f64; 2] = if share > 0.0 {
        let target = peak.map(|axis| axis * f64::from(share));
        let shape = eye_sustain(&kick, since);
        std::array::from_fn(|axis| {
            if since < in_ms {
                sustain_left[axis] + (target[axis] - sustain_left[axis]) * smoothstep(since / in_ms)
            } else {
                target[axis] * shape
            }
        })
    } else if was_out_ms > 0.0 && (sustain_left[0] != 0.0 || sustain_left[1] != 0.0) {
        let fade = 1.0 - smoothstep((since / was_out_ms).clamp(0.0, 1.0));
        sustain_left.map(|axis| axis * fade)
    } else {
        [0.0; 2]
    };
    let back = pulse[0] + sustained[0];
    let tip = pulse[1] + sustained[1];
    let (side, roll) = wobble_of(last);
    let (side_most, roll_most) = match gun {
        EyeGun::Pistol => PISTOL_WOBBLE,
        EyeGun::Rifle | EyeGun::Heavy => RIFLE_WOBBLE,
    };
    let steady = 1.0 - (1.0 - WOBBLE_AT_SIGHTS) * raise;
    let shown = if peak[0] > 0.0 {
        pulse[0] / peak[0]
    } else {
        0.0
    } as f32;
    let wobble = scale * kind_share(kind) * kick.wobble * steady * shown;
    Push {
        up_deg: tip as f32,
        back_m: back as f32,
        shoulder_deg: 0.0,
        chest_deg: 0.0,
        side_deg: side * side_most * wobble,
        roll_deg: roll * roll_most * wobble,
        pivot: kick.pivot,
    }
}

/// Which way and how far the shot fired at `at_ms` (sim ms) turns its gun
/// to one side and rolls it: each from -1 to 1, and never less than half
/// way. Each shot picks them from its own time, so a shot always moves the
/// same way however often it is drawn.
pub(crate) fn wobble_of(at_ms: f64) -> (f32, f32) {
    let bits = at_ms.to_bits();
    let mixed = crate::view_rng::mix32_salted(bits as u32 ^ (bits >> 32) as u32, 0x9e1d);
    let share = |b: u32| {
        let sign = if b & 1 == 0 { 1.0 } else { -1.0 };
        sign * (0.5 + 0.5 * ((b >> 1) & 0xff) as f32 / 255.0)
    };
    (share(mixed), share(mixed >> 9))
}

/// Every turn of the body's bones at `now_ms`, added after the arms are
/// posed. A body that is dead, has no gun in hand, or is looked through in
/// first person has none. A pair moves each side by its own hand's shots,
/// and one gun moves by the shots in the first slot (`Shots::held`).
/// During sustained fire the chest also leans forward (`lean_deg`).
pub(crate) fn turns(firing: &Firing, now_ms: f64) -> Vec<Turn> {
    let mut turns = Vec::new();
    let Some(wield) = firing
        .wield
        .filter(|_| firing.alive && !firing.looked_through)
    else {
        return turns;
    };
    for hand in 0..2 {
        let (Some((last, gap)), Some(blaster)) = (firing.shots.of(hand), firing.blasters[hand])
        else {
            continue;
        };
        let kick = kick_of(blaster);
        let (scale, share) = (scale(wield, kick), share(wield, now_ms - last, gap));
        for part in parts(wield) {
            let sideways = if part.sideways {
                kick.side * SIDE_PER_DEG
            } else {
                0.0
            };
            add(
                &mut turns,
                part.nodes[hand],
                part.pitch_deg * scale * share,
                (part.yaw_deg * scale + sideways) * share,
            );
        }
    }
    add(&mut turns, CHEST, -lean_deg(&firing.streak, now_ms), 0.0);
    turns
}

/// `turn` as a turn in the model's space, about the body's `right` and `up`
/// axes there. An arm bone of the right side and the chest turn the other
/// way about the up axis, so a positive yaw turns a right arm outward and
/// takes the chest's right side back.
pub(crate) fn rotation(turn: &Turn, right: Vec3, up: Vec3) -> Quat {
    let outward = if turn.node.starts_with('l') {
        1.0
    } else {
        -1.0
    };
    Quat::from_axis_angle(up, outward * turn.yaw_deg.to_radians())
        * Quat::from_axis_angle(right, turn.pitch_deg.to_radians())
}

/// The probes (`kjk sim probes --only "firing motion"`). The checks on a
/// posed KOTOR body (`posed`) need JA and KOTOR installed.
#[cfg(feature = "probes")]
pub fn probes() -> sim::probe::Checks {
    let mut checks = checks::all();
    checks.extend(posed::checks());
    checks
}

#[cfg(feature = "probes")]
pub(crate) mod posed;
/// The look's split between a hung head's neck and its turning node keeps
/// the neck's ring on the collar (`head_look`'s probes).
#[cfg(feature = "probes")]
pub(crate) use posed::look_seams;

#[cfg(feature = "probes")]
mod checks {
    use std::collections::BTreeMap;

    use sim::probe::check;

    use super::*;

    /// How often the probes sample the motion (ms), about one frame.
    const STEP_MS: f64 = 8.0;
    const WIELDS: [Wield; 3] = [Wield::Pistol, Wield::Pair, Wield::Rifle];
    const BLASTERS: [Blaster; 7] = [
        Blaster::Pistol,
        Blaster::Rifle,
        Blaster::Repeater,
        Blaster::Bowcaster,
        Blaster::Disruptor,
        Blaster::Ion,
        Blaster::Sonic,
    ];
    /// The collar bones, the right first. The probes show each hand's
    /// shoulder push (`Push::shoulder_deg`) as a yaw of its collar bone.
    const COLLARS: [&str; 2] = ["rcollar_g", "lcollar_g"];
    /// How long after a lone shot its gun's push is exactly nothing (ms).
    const PUSH_GONE_MS: f64 = 1500.0;

    /// A body firing. Each shot is its time (sim ms) and its hand (0 the
    /// right, 1 the left), in the order fired. A body knows only the shots
    /// fired by the time it is drawn, unless `ahead` lets it see them all.
    /// Its shots count toward a streak only when it `leans`, so the probes
    /// of the arms' motion see that motion alone. Its guns are held as far
    /// up as `raise` says, at the hip unless a probe raises them.
    struct Run {
        wield: Wield,
        blaster: Blaster,
        shots: Vec<(f64, usize)>,
        ahead: bool,
        looked_through: bool,
        leans: bool,
        raise: f32,
    }

    impl Run {
        fn new(wield: Wield, blaster: Blaster, shots: Vec<(f64, usize)>) -> Self {
            Run {
                wield,
                blaster,
                shots,
                ahead: false,
                looked_through: false,
                leans: false,
                raise: 0.0,
            }
        }

        /// A rifle fired at each of `times`, its shots counted in a streak.
        fn streak(times: impl IntoIterator<Item = f64>) -> Self {
            let shots = times.into_iter().map(|at| (at, 0)).collect();
            Run {
                leans: true,
                ..Run::new(Wield::Rifle, Blaster::Rifle, shots)
            }
        }

        /// The chest's lean at `now_ms`.
        fn lean(&self, now_ms: f64) -> f32 {
            lean_deg(&self.firing(now_ms).streak, now_ms)
        }

        /// Every hand of the wield fires once at `at`, a shot the body
        /// knows of even before it comes.
        fn single(wield: Wield, blaster: Blaster, at: f64) -> Self {
            let shots = hands(wield).iter().map(|&hand| (at, hand)).collect();
            Run {
                ahead: true,
                ..Run::new(wield, blaster, shots)
            }
        }

        /// One shot every `every_ms` from 0 until `until_ms`, the hands of a
        /// pair taking turns.
        fn steady(wield: Wield, blaster: Blaster, every_ms: f64, until_ms: f64) -> Self {
            let fired = hands(wield);
            let shots = (0..)
                .map(|n| (n as f64 * every_ms, fired[n % fired.len()]))
                .take_while(|(at, _)| *at < until_ms)
                .collect();
            Run::new(wield, blaster, shots)
        }

        fn firing(&self, now_ms: f64) -> Firing {
            let mut shots = Shots::NONE;
            let mut streak = Streak::default();
            for &(at, hand) in self
                .shots
                .iter()
                .filter(|(at, _)| self.ahead || *at <= now_ms)
            {
                shots.before[hand] = shots.last[hand];
                shots.last[hand] = Some(at);
                if self.leans {
                    streak.shot(at);
                }
            }
            let blasters = match self.wield {
                Wield::Pair => [Some(self.blaster); 2],
                _ => [Some(self.blaster), None],
            };
            Firing {
                wield: Some(self.wield),
                blasters,
                shots,
                streak,
                raise: self.raise,
                looked_through: self.looked_through,
                eye_gun: match self.wield {
                    Wield::Rifle if self.blaster == Blaster::Repeater => EyeGun::Heavy,
                    Wield::Rifle => EyeGun::Rifle,
                    Wield::Pistol | Wield::Pair => EyeGun::Pistol,
                },
                alive: true,
            }
        }

        /// The turns at `now_ms`, with each hand's shoulder push as a yaw
        /// of its collar bone and its chest push as a yaw of the chest.
        fn at(&self, now_ms: f64) -> Vec<Turn> {
            let firing = self.firing(now_ms);
            let mut turns = turns(&firing, now_ms);
            for (hand, collar) in COLLARS.into_iter().enumerate() {
                let push = push(&firing, hand, now_ms);
                add(&mut turns, collar, 0.0, push.shoulder_deg);
                add(&mut turns, CHEST, 0.0, push.chest_deg);
            }
            turns
        }

        /// Each hand's gun push at `now_ms`.
        fn pushes(&self, now_ms: f64) -> [Push; 2] {
            let firing = self.firing(now_ms);
            [0, 1].map(|hand| push(&firing, hand, now_ms))
        }

        /// The turns every `STEP_MS` from `from_ms` to `to_ms`.
        fn samples(&self, from_ms: f64, to_ms: f64) -> Vec<(f64, Vec<Turn>)> {
            times(from_ms, to_ms)
                .map(|now| (now, self.at(now)))
                .collect()
        }

        /// The span from 200 ms before its first shot until every motion
        /// has settled.
        fn span(&self) -> (f64, f64) {
            let first = self.shots.first().map_or(0.0, |shot| shot.0);
            let last = self.shots.last().map_or(0.0, |shot| shot.0);
            (
                first - 200.0,
                last + RISE_MS + settle_ms(self.wield) + 200.0,
            )
        }

        /// The samples over its whole span.
        fn whole(&self) -> Vec<(f64, Vec<Turn>)> {
            let (from, to) = self.span();
            self.samples(from, to)
        }

        fn label(&self) -> String {
            format!("{:?} with {:?}", self.wield, self.blaster)
        }
    }

    /// The hands that fire: both for a pair, else the right.
    fn hands(wield: Wield) -> &'static [usize] {
        match wield {
            Wield::Pair => &[0, 1],
            _ => &[0],
        }
    }

    /// The pitch and yaw of `node` (0 when it is not turned).
    fn angle(turns: &[Turn], node: &str) -> (f32, f32) {
        turns
            .iter()
            .find(|turn| turn.node == node)
            .map_or((0.0, 0.0), |turn| (turn.pitch_deg, turn.yaw_deg))
    }

    /// How far `node` is turned: its pitch and its yaw added.
    fn size(turns: &[Turn], node: &str) -> f32 {
        let (pitch, yaw) = angle(turns, node);
        pitch.abs() + yaw.abs()
    }

    /// Each bone's turn at the peak of a single shot from every hand.
    fn peaks(wield: Wield, blaster: Blaster) -> Vec<Turn> {
        Run::single(wield, blaster, 0.0).at(RISE_MS)
    }

    /// The largest pitch and yaw each bone reaches over `samples`.
    fn highest<'a>(
        samples: impl IntoIterator<Item = &'a (f64, Vec<Turn>)>,
    ) -> BTreeMap<&'static str, (f32, f32)> {
        let mut most = BTreeMap::new();
        for turn in samples.into_iter().flat_map(|(_, turns)| turns) {
            let (pitch, yaw) = most.entry(turn.node).or_insert((0.0f32, 0.0f32));
            *pitch = pitch.max(turn.pitch_deg);
            *yaw = yaw.max(turn.yaw_deg);
        }
        most
    }

    /// A single shot at 1000 ms of every wield with every gun.
    fn singles() -> Vec<Run> {
        WIELDS
            .iter()
            .flat_map(|&wield| BLASTERS.map(|blaster| Run::single(wield, blaster, 1000.0)))
            .collect()
    }

    /// A right-hand shot of a pair, at 0.
    fn pair_right() -> Run {
        Run::new(Wield::Pair, Blaster::Pistol, vec![(0.0, 0)])
    }

    /// A repeating blaster held as a rifle, firing every 100 ms for 5 s.
    fn rapid() -> Run {
        Run::steady(Wield::Rifle, Blaster::Repeater, 100.0, 5000.0)
    }

    /// Each wield firing every 40 ms for 5 s, as a fast creature can.
    fn fast() -> [Run; 3] {
        WIELDS.map(|wield| Run::steady(wield, own_gun(wield), 40.0, 5000.0))
    }

    /// Every run the hand-motion probes play.
    fn runs() -> Vec<Run> {
        let mut runs = singles();
        runs.extend([pair_right(), rapid()]);
        runs.extend(fast());
        runs
    }

    /// The gun a wield is usually seen with.
    fn own_gun(wield: Wield) -> Blaster {
        match wield {
            Wield::Pistol | Wield::Pair => Blaster::Pistol,
            Wield::Rifle => Blaster::Repeater,
        }
    }

    /// The first failure of `ok` over `cases`, or how many passed and what
    /// each one saw.
    fn every<T>(
        cases: impl IntoIterator<Item = T>,
        ok: impl Fn(&T) -> Result<String, String>,
    ) -> Result<String, String> {
        let mut seen = Vec::new();
        for case in cases {
            seen.push(ok(&case)?);
        }
        let count = seen.len();
        seen.retain(|what| !what.is_empty());
        if seen.is_empty() {
            Ok(format!("{count} cases"))
        } else {
            Ok(format!("{count} cases; {}", seen.join("; ")))
        }
    }

    /// A single shot's turns are 0 before it, rise to their peak over
    /// `RISE_MS`, and are exactly 0 from the end of the wield's settle time.
    fn settles(run: &Run) -> Result<String, String> {
        let shot = run.shots[0].0;
        let end = shot + RISE_MS + settle_ms(run.wield);
        let peak = run.at(shot + RISE_MS);
        if peak.is_empty() {
            return Err(format!("{}: no turn at the peak", run.label()));
        }
        for (now, turns) in run.samples(shot - 200.0, end + 200.0) {
            if (now < shot || now >= end) && !turns.is_empty() {
                return Err(format!(
                    "{}: turned at {now} ms (shot {shot}, settled {end})",
                    run.label()
                ));
            }
        }
        let rising = run.samples(shot, shot + RISE_MS);
        for turn in &peak {
            let sizes: Vec<f32> = rising
                .iter()
                .map(|(_, turns)| size(turns, turn.node))
                .collect();
            if !sizes.windows(2).all(|pair| pair[1] > pair[0]) {
                return Err(format!(
                    "{}: {} does not rise, {sizes:?}",
                    run.label(),
                    turn.node
                ));
            }
        }
        Ok(String::new())
    }

    /// No step of `run` moves a bone by more than a quarter of its
    /// single-shot peak, or by more than 3°.
    fn smooth(run: &Run) -> Result<String, String> {
        let peak = peaks(run.wield, run.blaster);
        let samples = run.whole();
        let mut largest = 0.0f32;
        for pair in samples.windows(2) {
            let ((_, was), (now, turns)) = (&pair[0], &pair[1]);
            for node in was.iter().chain(turns).map(|turn| turn.node) {
                let (top_pitch, top_yaw) = angle(&peak, node);
                let (pitch_was, yaw_was) = angle(was, node);
                let (pitch, yaw) = angle(turns, node);
                for (step, top, what) in [
                    ((pitch - pitch_was).abs(), top_pitch, "pitch"),
                    ((yaw - yaw_was).abs(), top_yaw, "yaw"),
                ] {
                    if step > 0.25 * top + 1e-5 || step > 3.0 {
                        return Err(format!(
                            "{}: {node}'s {what} moved {step:.3}° at {now} ms, peak {top:.3}°",
                            run.label()
                        ));
                    }
                    if top > 0.0 {
                        largest = largest.max(step / top);
                    }
                }
            }
        }
        Ok(format!(
            "{}: largest step {largest:.3} of the peak",
            run.label()
        ))
    }

    /// Sustained fire never passes the single-shot peak, and its peaks in
    /// the last second are within 5% of those in the first.
    fn steady_peaks(run: &Run) -> Result<String, String> {
        let peak = peaks(run.wield, run.blaster);
        let samples = run.whole();
        let most = highest(&samples);
        let second = |from: f64| {
            highest(
                samples
                    .iter()
                    .filter(|(now, _)| (from..from + 1000.0).contains(now)),
            )
        };
        let (first, last) = (second(0.0), second(4000.0));
        for (node, (pitch, yaw)) in &most {
            let (top_pitch, top_yaw) = angle(&peak, node);
            if *pitch > top_pitch + 1e-4 || *yaw > top_yaw + 1e-4 {
                return Err(format!(
                    "{}: {node} reached {pitch:.4}°/{yaw:.4}°, a single shot {top_pitch:.4}°/{top_yaw:.4}°",
                    run.label()
                ));
            }
            let size = |seen: &BTreeMap<&str, (f32, f32)>| {
                seen.get(node).map_or(0.0, |(pitch, yaw)| pitch + yaw)
            };
            let (early, late) = (size(&first), size(&last));
            if (late - early).abs() > 0.05 * early {
                return Err(format!(
                    "{}: {node} peaks at {early:.4}° in the first second, {late:.4}° in the last",
                    run.label()
                ));
            }
        }
        let shoulder =
            |seen: &BTreeMap<&str, (f32, f32)>| seen.get(COLLARS[0]).map_or(0.0, |p| p.1);
        Ok(format!(
            "{}: the shoulder peaks at {:.3}° in the first second and {:.3}° in the last, a single shot {:.3}°",
            run.label(),
            shoulder(&first),
            shoulder(&last),
            angle(&peak, COLLARS[0]).1
        ))
    }

    /// The push of the wield's reference gun at the hip: lift (degrees) and
    /// back (metres).
    fn reference_push(wield: Wield) -> (f32, f32) {
        match wield {
            Wield::Pistol => PISTOL_PUSH,
            Wield::Pair => PAIR_PUSH,
            Wield::Rifle => HIP_RIFLE_PUSH,
        }
    }

    /// A lone shot's gun push at the hip: none before the shot; at its
    /// handling's peak, exactly the wield's reference push times the gun's
    /// scale (`scale`); never growing after that; and exactly nothing from
    /// `PUSH_GONE_MS` after the shot.
    fn push_settles(run: &Run) -> Result<String, String> {
        let shot = run.shots[0].0;
        let handling = crate::weapons::handling(run.blaster);
        let top = run.pushes(shot + f64::from(handling.rise_ms))[0];
        let early = run.pushes(shot - STEP_MS);
        let near = |got: f32, want: f32| (got - want).abs() <= 1e-4 * want.max(1.0);
        let scale = scale(run.wield, kick_of(run.blaster));
        let (up, back) = reference_push(run.wield);
        let (up, back) = (up * scale, back * scale);
        if !near(top.up_deg, up) || !near(top.back_m, back) {
            return Err(format!(
                "{}: the peak is {top:?}, the reference push times {scale:.3} is {up:.3}° and {back:.4} m",
                run.label()
            ));
        }
        if early.iter().any(|push| *push != Push::default()) {
            return Err(format!(
                "{}: pushed before the shot: {early:?}",
                run.label()
            ));
        }
        let after: Vec<f32> = times(shot + f64::from(handling.rise_ms), shot + 1500.0)
            .map(|now| run.pushes(now)[0].back_m)
            .collect();
        let falls = after.windows(2).all(|pair| pair[1] <= pair[0]);
        let left = times(shot + PUSH_GONE_MS, shot + PUSH_GONE_MS + 500.0)
            .map(|now| run.pushes(now)[0])
            .find(|push| *push != Push::default());
        if !falls || left.is_some() {
            return Err(format!(
                "{}: falls after its peak {falls}; left {PUSH_GONE_MS} ms after the shot: {left:?}",
                run.label()
            ));
        }
        Ok(String::new())
    }

    /// Each gun's push at the hip against the wield's reference gun (the
    /// blaster pistol, or the blaster rifle) follows the guns' kick rules:
    /// the ratio of their upward kicks, from `MIN_SCALE` to `MAX_SCALE`.
    /// Both the lift and the push back follow it, and neither ever falls as
    /// the kick rises.
    fn push_scales(wield: &Wield) -> Result<String, String> {
        let wield = *wield;
        let reference = match wield {
            Wield::Pistol | Wield::Pair => Blaster::Pistol,
            Wield::Rifle => Blaster::Rifle,
        };
        let peak = |blaster| push_peak(&Run::single(wield, blaster, 0.0));
        let top = peak(reference);
        let kick = |blaster| kick_of(blaster).up;
        let mut seen = Vec::new();
        for blaster in BLASTERS {
            let want = (kick(blaster) / kick(reference)).clamp(MIN_SCALE, MAX_SCALE);
            let push = peak(blaster);
            let (up, back) = (push.up_deg / top.up_deg, push.back_m / top.back_m);
            if (up / want - 1.0).abs() > 0.01 || (back / want - 1.0).abs() > 0.01 {
                return Err(format!(
                    "{wield:?}: {blaster:?} lifts {up:.3} and pushes back {back:.3} of the {reference:?}'s, its kick rule {want:.3}"
                ));
            }
            seen.push(format!("{blaster:?} {back:.2}"));
        }
        let mut by_kick = BLASTERS;
        by_kick.sort_by(|a, b| kick(*a).total_cmp(&kick(*b)));
        let rises = by_kick
            .windows(2)
            .all(|pair| peak(pair[1]).back_m >= peak(pair[0]).back_m);
        if !rises {
            return Err(format!("{wield:?}: the push falls as the kick rises"));
        }
        Ok(format!(
            "{wield:?}: the {reference:?} {:.2}° and {:.3} m, the others {}",
            top.up_deg,
            top.back_m,
            seen.join(", ")
        ))
    }

    /// A gun held like a rifle is pushed back less the further it is
    /// raised: from its push at the hip down to `RAISED_RIFLE_BACK_M` when
    /// fully raised, falling at every tenth of the raise. Its lift does not
    /// change with the raise.
    fn push_raised(blaster: &Blaster) -> Result<String, String> {
        let raised = |raise: f32| {
            push_peak(&Run {
                raise,
                ..Run::single(Wield::Rifle, *blaster, 0.0)
            })
        };
        let pushes: Vec<Push> = (0..=10).map(|tenth| raised(tenth as f32 / 10.0)).collect();
        let (hip, full) = (pushes[0], pushes[10]);
        let falls = pushes
            .windows(2)
            .all(|pair| pair[1].back_m < pair[0].back_m);
        let lifts = pushes.iter().all(|push| push.up_deg == hip.up_deg);
        let what = format!(
            "{blaster:?}: {:.4} m at the hip, {:.4} m raised",
            hip.back_m, full.back_m
        );
        if falls && lifts && (full.back_m - RAISED_RIFLE_BACK_M).abs() < 1e-5 {
            Ok(what)
        } else {
            Err(format!(
                "{what}; falls at every tenth {falls}; the lift unchanged {lifts}"
            ))
        }
    }

    /// A shot of `wield`'s reference gun turns it to one side and rolls it
    /// at its peak by half to all of the wield's wobble
    /// (`PISTOL_WOBBLE`, `RIFLE_WOBBLE`), and the same shot always the same
    /// way. Fully raised, 60% of it is left. Of 40 shots, some go each way.
    /// The wobble is gone once the push has settled.
    fn push_wobbles(wield: &Wield) -> Result<String, String> {
        let blaster = match wield {
            Wield::Pistol | Wield::Pair => Blaster::Pistol,
            Wield::Rifle => Blaster::Rifle,
        };
        let (side_most, roll_most) = match wield {
            Wield::Pistol | Wield::Pair => PISTOL_WOBBLE,
            Wield::Rifle => RIFLE_WOBBLE,
        };
        let peak = |shot: f64, raise: f32| {
            let run = Run {
                raise,
                ..Run::single(*wield, blaster, shot)
            };
            let rise = f64::from(crate::weapons::handling(blaster).rise_ms);
            run.pushes(shot + rise)[0]
        };
        let shots: Vec<f64> = (0..40).map(|n| 1000.0 + 137.0 * f64::from(n)).collect();
        let within = |push: Push, most: f32| {
            let (side, roll) = (push.side_deg.abs(), push.roll_deg.abs());
            side >= side_most * most * 0.5 - 1e-4
                && side <= side_most * most + 1e-4
                && roll >= roll_most * most * 0.5 - 1e-4
                && roll <= roll_most * most + 1e-4
        };
        let hip = shots.iter().all(|&shot| within(peak(shot, 0.0), 1.0));
        let raised = shots
            .iter()
            .all(|&shot| within(peak(shot, 1.0), WOBBLE_AT_SIGHTS));
        let same = shots.iter().all(|&shot| peak(shot, 0.0) == peak(shot, 0.0));
        let lefts = shots
            .iter()
            .filter(|&&shot| peak(shot, 0.0).side_deg > 0.0)
            .count();
        let tops = shots
            .iter()
            .filter(|&&shot| peak(shot, 0.0).roll_deg > 0.0)
            .count();
        let settled = Run::single(*wield, blaster, 1000.0).pushes(3000.0)[0];
        let what = format!(
            "{wield:?}: within the wobble at the hip {hip} and raised {raised}; the same each \
             time {same}; {lefts} of 40 to the left and {tops} of 40 rolled left; settled \
             {:.4}° and {:.4}°",
            settled.side_deg, settled.roll_deg
        );
        if hip
            && raised
            && same
            && (5..=35).contains(&lefts)
            && (5..=35).contains(&tops)
            && settled.side_deg == 0.0
            && settled.roll_deg == 0.0
        {
            Ok(what)
        } else {
            Err(what)
        }
    }

    /// The push of a single shot of `run`'s gun at its peak.
    fn push_peak(run: &Run) -> Push {
        let rise = f64::from(crate::weapons::handling(run.blaster).rise_ms);
        Run {
            raise: run.raise,
            ..Run::single(run.wield, run.blaster, 0.0)
        }
        .pushes(rise)[0]
    }

    /// No step of `run` moves a gun back, or lifts its muzzle, by more than
    /// the share of its own single-shot push that one step of its rise
    /// covers (`STEP_MS` of the handling's `rise_ms`). The push never
    /// passes a single shot's.
    fn push_bounded(run: &Run) -> Result<String, String> {
        let rise = crate::weapons::handling(run.blaster).rise_ms;
        let peak = push_peak(run);
        let most = (STEP_MS as f32 / rise).min(1.0) + 1e-4;
        let (from, to) = run.span();
        let pushes: Vec<(f64, [Push; 2])> = times(from, to + PUSH_GONE_MS)
            .map(|now| (now, run.pushes(now)))
            .collect();
        let mut largest = (0.0f32, 0.0f32);
        for pair in pushes.windows(2) {
            let ((_, was), (now, pushed)) = (&pair[0], &pair[1]);
            for (was, push) in was.iter().zip(pushed) {
                let back = (push.back_m - was.back_m).abs() / peak.back_m;
                let up = (push.up_deg - was.up_deg).abs() / peak.up_deg;
                largest = (largest.0.max(back), largest.1.max(up));
                if back > most || up > most {
                    return Err(format!(
                        "{}: the gun moved {back:.3} of its push back and {up:.3} of its lift up at {now} ms, at most {most:.3}",
                        run.label()
                    ));
                }
                if push.back_m > peak.back_m + 1e-5 || push.up_deg > peak.up_deg + 1e-4 {
                    return Err(format!(
                        "{}: pushed {push:?} at {now} ms, a single shot {peak:?}",
                        run.label()
                    ));
                }
            }
        }
        Ok(format!(
            "{}: largest step {:.3} of its push back and {:.3} of its lift, at most {most:.3}",
            run.label(),
            largest.0,
            largest.1
        ))
    }

    pub(super) fn all() -> sim::probe::Checks {
        let singles = singles();
        vec![
            ("recoil_settles", every(&singles, |run| settles(run))),
            ("recoil_before_shot", {
                let early = singles.iter().find(|run| !run.at(990.0).is_empty());
                let below = singles.iter().find_map(|run| {
                    let samples = run.whole().into_iter();
                    let mut turns = samples
                        .flat_map(|(now, turns)| turns.into_iter().map(move |turn| (now, turn)));
                    let below = turns.find(|(_, turn)| turn.pitch_deg < 0.0 || turn.yaw_deg < 0.0);
                    below.map(|found| (run.label(), found))
                });
                check(
                    early.is_none() && below.is_none(),
                    format!(
                        "turned 10 ms before the shot: {:?}; below 0: {below:?}",
                        early.map(Run::label)
                    ),
                )
            }),
            ("recoil_kick_scales", {
                let shoulder = |blaster| angle(&peaks(Wield::Rifle, blaster), COLLARS[0]).1;
                let rifle = shoulder(Blaster::Rifle);
                let kick = |blaster| kick_of(blaster).up;
                let ion = shoulder(Blaster::Ion) / rifle;
                let disruptor = shoulder(Blaster::Disruptor) / rifle;
                let repeater = shoulder(Blaster::Repeater) / rifle;
                let near = |got: f32, want: f32| (got / want - 1.0).abs() <= 0.01;
                let mut by_kick = BLASTERS;
                by_kick.sort_by(|a, b| kick(*a).total_cmp(&kick(*b)));
                let rises = by_kick
                    .windows(2)
                    .all(|pair| shoulder(pair[1]) >= shoulder(pair[0]));
                check(
                    near(ion, kick(Blaster::Ion) / kick(Blaster::Rifle))
                        && near(disruptor, MAX_SCALE)
                        && near(repeater, kick(Blaster::Repeater) / kick(Blaster::Rifle))
                        && rises,
                    format!(
                        "the shoulder against the rifle's: ion {ion:.3}, disruptor {disruptor:.3}, repeater {repeater:.3}; never falls as the kick rises: {rises}"
                    ),
                )
            }),
            ("gun_push_scales", every(WIELDS, push_scales)),
            ("shot_wobbles_gun", every(WIELDS, push_wobbles)),
            ("shot_kind_sniper_states", {
                use sim::combat::specials::Shooting;
                let steady = rules::feats::specials::sniper_shot::STEADY_MS[0];
                let idle = Shooting::default();
                let holding = Shooting {
                    charging_from: Some(1000),
                    steadying: true,
                    ..idle
                };
                let queued = Shooting {
                    steadying: true,
                    sniper_queued: true,
                    ..idle
                };
                let early = ShotKind::of(&holding, &idle, (1000 + steady - 1) as f64);
                let ready = ShotKind::of(&holding, &idle, (1000 + steady) as f64);
                let later = ShotKind::of(&queued, &idle, 1050.0);
                let mut custom = rules::DEFAULTS.clone();
                custom.feats.specials.sniper_shot.steady_ms[0] = 900;
                let custom_early = ShotKind::of_with_rules(&holding, &idle, 1700.0, &custom);
                let custom_ready = ShotKind::of_with_rules(&holding, &idle, 1900.0, &custom);
                check(
                    early == ShotKind::Plain
                        && ready == ShotKind::SniperShot
                        && later == ShotKind::SniperShot
                        && custom_early == ShotKind::Plain
                        && custom_ready == ShotKind::SniperShot,
                    format!(
                        "early {early:?}, steady {ready:?}, queued {later:?}, custom early {custom_early:?}, custom steady {custom_ready:?}"
                    ),
                )
            }),
            ("rifle_push_raised", every(BLASTERS, push_raised)),
            ("gun_push_settles", every(&singles, |run| push_settles(run))),
            ("gun_push_bounded", every(runs(), push_bounded)),
            ("pair_one_hand", {
                let run = pair_right();
                let moved: Vec<&str> = highest(&run.whole())
                    .into_iter()
                    .filter(|(node, _)| node.starts_with('l') || *node == CHEST)
                    .map(|(node, _)| node)
                    .collect();
                let (from, to) = run.span();
                let left = times(from, to).find(|&now| run.pushes(now)[1] != Push::default());
                check(
                    moved.is_empty() && left.is_none(),
                    format!("left side or chest turned: {moved:?}; left gun pushed at {left:?} ms"),
                )
            }),
            ("pair_both_hands", {
                let one = pair_right().at(RISE_MS);
                let both = peaks(Wield::Pair, Blaster::Pistol);
                let mirrored = one.iter().all(|turn| {
                    let left = format!("l{}", &turn.node[1..]);
                    angle(&both, turn.node) == (turn.pitch_deg, turn.yaw_deg)
                        && angle(&both, &left) == (turn.pitch_deg, turn.yaw_deg)
                });
                let chest = angle(&both, CHEST);
                check(
                    !one.is_empty() && mirrored && chest == (0.0, 0.0),
                    format!("one hand {one:?}; both {both:?}"),
                )
            }),
            ("hand_shots_one_gun", {
                let (last, before) = ([Some(100.0), Some(400.0)], [None, Some(50.0)]);
                let all = Shots {
                    last,
                    before,
                    kind: [ShotKind::Plain, ShotKind::SniperShot],
                    kind_before: [ShotKind::Plain, ShotKind::RapidShot],
                };
                let one = Shots::held(all, false);
                let pair = Shots::held(all, true);
                check(
                    one.last == [Some(400.0), None]
                        && one.before == [Some(50.0), None]
                        && one.kind[0] == ShotKind::SniperShot
                        && one.kind_before[0] == ShotKind::RapidShot
                        && pair == all,
                    format!("the left hand fired last: one gun {one:?}; a pair {pair:?}"),
                )
            }),
            ("recoil_rapid_fire", every([rapid()], steady_peaks)),
            ("recoil_fast_creature", every(fast(), steady_peaks)),
            ("recoil_no_jolt", every(runs(), smooth)),
            ("recoil_needs_gun", {
                let shot = Run::single(Wield::Rifle, Blaster::Rifle, 0.0).firing(20.0);
                let dead = Firing {
                    alive: false,
                    ..shot
                };
                let unarmed = Firing {
                    wield: None,
                    ..shot
                };
                let moved = |firing: &Firing| {
                    !turns(firing, 20.0).is_empty() || push(firing, 0, 20.0) != Push::default()
                };
                check(
                    !moved(&dead) && !moved(&unarmed),
                    format!(
                        "dead moves: {}; without a gun moves: {}",
                        moved(&dead),
                        moved(&unarmed)
                    ),
                )
            }),
            ("first_person_gun_only", {
                let firsts: Vec<Run> = WIELDS
                    .iter()
                    .map(|&wield| Run {
                        looked_through: true,
                        ..Run::single(wield, own_gun(wield), 0.0)
                    })
                    .chain([Run {
                        looked_through: true,
                        ..sustained()
                    }])
                    .collect();
                let turned = firsts.iter().find_map(|run| {
                    let (from, to) = run.span();
                    times(from, to)
                        .find(|&now| !run.at(now).is_empty())
                        .map(|now| (run.label(), now))
                });
                let unlike = firsts.iter().find_map(|first| {
                    let (from, to) = first.span();
                    times(from, to)
                        .find(|&now| {
                            let firing = first.firing(now);
                            (0..2).any(|hand| {
                                let (got, want) =
                                    (push(&firing, hand, now), eye_push(&firing, hand, now));
                                got != want || got.shoulder_deg != 0.0 || got.chest_deg != 0.0
                            })
                        })
                        .map(|now| (first.label(), now))
                });
                let pushed = firsts.iter().any(|run| run.pushes(RISE_MS)[0].back_m > 0.0);
                check(
                    turned.is_none() && unlike.is_none() && pushed,
                    format!(
                        "a bone turned in first person: {turned:?}; the gun pushed other than its kick before the eyes, or turned the shoulder or the chest: {unlike:?}; the gun pushed back: {pushed}"
                    ),
                )
            }),
            ("eye_kick_peaks", every(EYE_CASES, eye_peaks)),
            ("eye_kick_feats", eye_feats()),
            ("eye_kick_burst", eye_burst()),
            ("eye_kick_gatling", eye_gatling()),
            ("eye_kick_sights", every(EYE_CASES, eye_sights)),
            ("lean_needs_streak", {
                let leaned = [Run::streak([0.0]), Run::streak([0.0, 350.0])]
                    .iter()
                    .flat_map(|run| times(0.0, 3000.0).map(|now| run.lean(now)))
                    .fold(0.0f32, f32::max);
                check(
                    leaned == 0.0,
                    format!("one shot, then two 350 ms apart: the largest lean is {leaned}°"),
                )
            }),
            ("lean_sustained", {
                let run = sustained();
                let leans = |from, to| times(from, to).map(|now| run.lean(now));
                let before = leans(0.0, THIRD_MS - STEP_MS).fold(0.0f32, f32::max);
                let held =
                    leans(THIRD_MS + LEAN_IN_MS, LAST_MS + SUSTAIN_GAP_MS).fold(f32::MAX, f32::min);
                let easing: Vec<f32> = leans(
                    LAST_MS + SUSTAIN_GAP_MS,
                    LAST_MS + SUSTAIN_GAP_MS + LEAN_OUT_MS,
                )
                .collect();
                let falls = easing.windows(2).all(|pair| pair[1] <= pair[0]);
                let after = leans(LAST_MS + SUSTAIN_GAP_MS + LEAN_OUT_MS, LAST_MS + 3000.0)
                    .fold(0.0f32, f32::max);
                check(
                    before == 0.0 && (held - LEAN_DEG).abs() < 1e-5 && falls && after == 0.0,
                    format!(
                        "before the third shot {before}°; held at least {held}° from 300 ms after it until 1100 ms after the last; never rising while it eases out: {falls}; afterwards {after}°"
                    ),
                )
            }),
            ("lean_new_streak", {
                let start = LAST_MS + 1200.0;
                let run = Run::streak(sustained_times().chain([start, start + 350.0]));
                let streak = run.firing(start + 50.0).streak;
                let fresh =
                    streak.since_ms == start && streak.shots == 1 && streak.leaned_ms.is_none();
                let leaned = times(LAST_MS + SUSTAIN_GAP_MS + LEAN_OUT_MS, start + 2000.0)
                    .map(|now| run.lean(now))
                    .fold(0.0f32, f32::max);
                check(
                    fresh && leaned == 0.0,
                    format!(
                        "a new streak from the shot 1200 ms after the last: {fresh} ({streak:?}); its lean once the old one has eased out {leaned}°"
                    ),
                )
            }),
            ("lean_no_jolt", {
                let runs = [
                    sustained(),
                    Run::streak(sustained_times().chain([LAST_MS + 1200.0, LAST_MS + 1550.0])),
                ];
                let step = runs
                    .iter()
                    .flat_map(|run| {
                        let leans: Vec<f32> = times(0.0, 5000.0).map(|now| run.lean(now)).collect();
                        leans
                            .windows(2)
                            .map(|pair| (pair[1] - pair[0]).abs())
                            .collect::<Vec<_>>()
                    })
                    .fold(0.0f32, f32::max);
                check(step <= 0.2, format!("the largest step is {step:.3}°"))
            }),
            ("first_person_no_lean", {
                let run = Run {
                    looked_through: true,
                    ..sustained()
                };
                let chest = run
                    .whole()
                    .into_iter()
                    .find(|(_, turns)| angle(turns, CHEST) != (0.0, 0.0));
                let leans = angle(&sustained().at(LAST_MS), CHEST).0;
                check(
                    chest.is_none() && leans < -LEAN_DEG / 2.0,
                    format!(
                        "first person turns the chest: {chest:?}; third person leans it to {leans:.3}° at the last shot"
                    ),
                )
            }),
        ]
    }

    /// Every class of gun before the eyes with every kind of shot, a Power
    /// Blast fully charged.
    const EYE_CASES: [(EyeGun, ShotKind); 12] = {
        const KINDS: [ShotKind; 4] = [
            ShotKind::Plain,
            ShotKind::RapidShot,
            ShotKind::PowerBlast(1.0),
            ShotKind::SniperShot,
        ];
        let mut cases = [(EyeGun::Pistol, ShotKind::Plain); 12];
        let mut n = 0;
        while n < 12 {
            let gun = match n / 4 {
                0 => EyeGun::Pistol,
                1 => EyeGun::Rifle,
                _ => EyeGun::Heavy,
            };
            cases[n] = (gun, KINDS[n % 4]);
            n += 1;
        }
        cases
    };

    /// The reference gun of a class before the eyes, held as it is held.
    fn eye_gun_of(gun: EyeGun) -> (Wield, Blaster) {
        match gun {
            EyeGun::Pistol => (Wield::Pistol, Blaster::Pistol),
            EyeGun::Rifle => (Wield::Rifle, Blaster::Rifle),
            EyeGun::Heavy => (Wield::Rifle, Blaster::Repeater),
        }
    }

    /// A body looked through whose `gun` fired shots of `kind` at each of
    /// `times`, raised as far as `raise` says, at `now_ms`.
    fn eye_firing(gun: EyeGun, kind: ShotKind, times: &[f64], raise: f32, now_ms: f64) -> Firing {
        let (wield, blaster) = eye_gun_of(gun);
        let mut shots = Shots::NONE;
        for &at in times.iter().filter(|at| **at <= now_ms) {
            shots.before[0] = shots.last[0];
            shots.kind_before[0] = shots.kind[0];
            shots.last[0] = Some(at);
            shots.kind[0] = kind;
        }
        Firing {
            wield: Some(wield),
            blasters: [Some(blaster), None],
            shots,
            streak: Streak::default(),
            raise,
            looked_through: true,
            eye_gun: gun,
            alive: true,
        }
    }

    /// The push before the eyes at `now_ms` of `kind`'s shots at `times`.
    fn eye_at(gun: EyeGun, kind: ShotKind, times: &[f64], raise: f32, now_ms: f64) -> Push {
        push(&eye_firing(gun, kind, times, raise, now_ms), 0, now_ms)
    }

    /// A lone shot's kick before the eyes: nothing before the shot; at the
    /// end of its rise exactly its kick (`eye_kick`), tipped about the
    /// kick's pivot; nothing at all once its spring has stopped and any
    /// sustained share has gone. A kick with a sustained share peaks
    /// between its own kick and that kick with the share added. A kick
    /// damped less than 0.7 swings back past rest by about as much as its
    /// spring says, and no step of a frame jumps.
    fn eye_peaks(case: &(EyeGun, ShotKind)) -> Result<String, String> {
        let (gun, kind) = *case;
        let kick = eye_kick(gun, kind);
        let at = |now: f64| eye_at(gun, kind, &[1000.0], 0.0, now);
        let (share, in_ms, held_ms, out_ms) = kick.sustain;
        let near = |got: f32, want: f32| (got - want).abs() <= 1e-4 * want.abs().max(1.0);
        let top = at(1000.0 + kick.rise_ms);
        let highest = times(1000.0, 1600.0)
            .map(|now| at(now).back_m)
            .fold(0.0f32, f32::max);
        let peaked = if share == 0.0 {
            near(top.back_m, kick.back_m) && near(top.up_deg, kick.tip_deg)
        } else {
            highest >= kick.back_m - 1e-5 && highest <= kick.back_m * (1.0 + share) + 1e-5
        };
        if !peaked || top.pivot != kick.pivot {
            return Err(format!(
                "{gun:?} {kind:?}: the peak {top:?}, the highest push {highest:.4} m, its kick {kick:?}"
            ));
        }
        if at(1000.0 - STEP_MS) != Push::default() {
            return Err(format!("{gun:?} {kind:?}: pushed before the shot"));
        }
        let pulse_end = kick.rise_ms + kick.hold_ms + spring_end_ms(kick.spring);
        let sustain_end = if share > 0.0 {
            in_ms + held_ms + out_ms
        } else {
            0.0
        };
        let end = 1000.0 + pulse_end.max(sustain_end);
        let left = times(end, end + 500.0)
            .map(at)
            .find(|push| push.back_m != 0.0 || push.up_deg != 0.0);
        if let Some(left) = left {
            return Err(format!(
                "{gun:?} {kind:?}: still pushed after {end} ms: {left:?}"
            ));
        }
        let pushes: Vec<Push> = times(1000.0, end).map(at).collect();
        let lowest = pushes.iter().map(|push| push.back_m).fold(0.0f32, f32::min);
        let (pace, damping) = kick.spring;
        if share == 0.0 && damping < 0.7 {
            let swing =
                (-damping * std::f64::consts::PI / (1.0 - damping * damping).sqrt()).exp() as f32;
            let past = -lowest / kick.back_m;
            if !(swing * 0.5..=swing * 1.3).contains(&past) {
                return Err(format!(
                    "{gun:?} {kind:?}: swings {past:.3} of its push past rest, its spring \
                     ({pace}, {damping}) {swing:.3}"
                ));
            }
        }
        // A step may cover as much of the kick as one frame of its rise
        // does, with its sustained share added.
        let rise = (STEP_MS / kick.rise_ms * 1.6) as f32 * (1.0 + share);
        let jump = pushes.windows(2).find(|pair| {
            (pair[1].back_m - pair[0].back_m).abs() > kick.back_m * rise.max(0.45) + 1e-5
                || (pair[1].up_deg - pair[0].up_deg).abs()
                    > kick.tip_deg.abs() * rise.max(0.45) + 1e-4
        });
        if let Some(jump) = jump {
            return Err(format!(
                "{gun:?} {kind:?}: jumped from {:?} to {:?}",
                jump[0], jump[1]
            ));
        }
        Ok(String::new())
    }

    /// A Power Blast and a Sniper Shot tip each class of gun further than a
    /// plain shot. A pistol's Sniper Shot tips it further than its Power
    /// Blast and settles later. A heavy repeater's Power Blast and Sniper
    /// Shot take its muzzle down, and push it back further than a rifle's.
    /// A Power Blast let go at once kicks `UNCHARGED_KICK` as hard as one
    /// fully charged.
    fn eye_feats() -> Result<String, String> {
        let tip = |gun, kind| eye_kick(gun, kind).tip_deg.abs();
        let feats = [ShotKind::PowerBlast(1.0), ShotKind::SniperShot];
        let harder = [EyeGun::Pistol, EyeGun::Rifle, EyeGun::Heavy]
            .iter()
            .all(|&gun| {
                feats
                    .iter()
                    .all(|&feat| tip(gun, feat) > tip(gun, ShotKind::Plain))
            });
        let (power, sniper) = (
            eye_kick(EyeGun::Pistol, ShotKind::PowerBlast(1.0)),
            eye_kick(EyeGun::Pistol, ShotKind::SniperShot),
        );
        let settles = |kick: &EyeKick| kick.rise_ms + kick.hold_ms + spring_end_ms(kick.spring);
        let pistol = sniper.tip_deg > power.tip_deg && settles(&sniper) > settles(&power);
        let heavy = feats.iter().all(|&feat| {
            let (heavy, rifle) = (eye_kick(EyeGun::Heavy, feat), eye_kick(EyeGun::Rifle, feat));
            heavy.tip_deg < 0.0 && heavy.back_m > rifle.back_m
        });
        let charge = |share| {
            eye_at(
                EyeGun::Pistol,
                ShotKind::PowerBlast(share),
                &[0.0],
                0.0,
                power.rise_ms,
            )
            .back_m
        };
        let uncharged = (charge(0.0) / charge(1.0) - UNCHARGED_KICK).abs() < 1e-4;
        check(
            harder && pistol && heavy && uncharged,
            format!(
                "feats tip further than plain shots {harder}; a pistol's Sniper Shot harder and \
                 slower than its Power Blast {pistol}; a heavy repeater's feats tip down and push \
                 further {heavy}; an uncharged Power Blast {:.3} of a charged one",
                charge(0.0) / charge(1.0)
            ),
        )
    }

    /// A pistol's Rapid Shot burst (three shots 150 ms apart) keeps the
    /// pistol pushed back at least 95% of its kick from the first shot's
    /// peak until the last shot's hold ends, and it comes back after.
    fn eye_burst() -> Result<String, String> {
        let kind = ShotKind::RapidShot;
        let kick = eye_kick(EyeGun::Pistol, kind);
        let burst = [0.0, 150.0, 300.0];
        let held = times(kick.rise_ms, 300.0 + kick.rise_ms + kick.hold_ms)
            .map(|now| eye_at(EyeGun::Pistol, kind, &burst, 0.0, now).back_m)
            .fold(f32::MAX, f32::min);
        let end = 300.0 + kick.rise_ms + kick.hold_ms + spring_end_ms(kick.spring);
        let after = eye_at(EyeGun::Pistol, kind, &burst, 0.0, end + STEP_MS);
        check(
            held >= 0.95 * kick.back_m && after.back_m == 0.0,
            format!(
                "held at least {held:.4} m of {:.4} m through the burst; after it {after:?}",
                kick.back_m
            ),
        )
    }

    /// A heavy repeater firing plain shots every 100 ms keeps back, from
    /// half a second in, between 1.5 and 3.1 times a lone shot's push, and
    /// it shakes there: it moves by at least a third of a lone shot's push
    /// within every 300 ms.
    fn eye_gatling() -> Result<String, String> {
        let kind = ShotKind::Plain;
        let kick = eye_kick(EyeGun::Heavy, kind);
        let shots: Vec<f64> = (0..30).map(|n| f64::from(n) * 100.0).collect();
        let backs: Vec<(f64, f32)> = times(500.0, 2900.0)
            .map(|now| {
                (
                    now,
                    eye_at(EyeGun::Heavy, kind, &shots, 0.0, now).back_m / kick.back_m,
                )
            })
            .collect();
        let (low, high) = backs
            .iter()
            .fold((f32::MAX, f32::MIN), |(low, high), (_, back)| {
                (low.min(*back), high.max(*back))
            });
        let shakes = backs.chunks(38).all(|chunk| {
            let (low, high) = chunk
                .iter()
                .fold((f32::MAX, f32::MIN), |(low, high), (_, back)| {
                    (low.min(*back), high.max(*back))
                });
            high - low >= 1.0 / 3.0
        });
        check(
            low >= 1.5 && high <= 3.1 && shakes,
            format!("held back {low:.2} to {high:.2} times a lone shot's push; shakes {shakes}"),
        )
    }

    /// Fully raised to the sights, every kick's peak is
    /// `EYE_KICK_AT_SIGHTS` of its peak at the hip.
    fn eye_sights(case: &(EyeGun, ShotKind)) -> Result<String, String> {
        let (gun, kind) = *case;
        let rise = eye_kick(gun, kind).rise_ms;
        let [hip, sights] = [0.0, 1.0].map(|raise| eye_at(gun, kind, &[0.0], raise, rise));
        let near = |got: f32, want: f32| (got - want).abs() <= 1e-4 * want.abs().max(1.0);
        if near(sights.back_m, hip.back_m * EYE_KICK_AT_SIGHTS)
            && near(sights.up_deg, hip.up_deg * EYE_KICK_AT_SIGHTS)
        {
            Ok(String::new())
        } else {
            Err(format!(
                "{gun:?} {kind:?}: at the hip {hip:?}, at the sights {sights:?}"
            ))
        }
    }

    /// The third shot of `sustained`, and its last (ms).
    const THIRD_MS: f64 = 700.0;
    const LAST_MS: f64 = 1750.0;

    /// A rifle's shots every 350 ms for 2 s.
    fn sustained_times() -> impl Iterator<Item = f64> {
        (0..)
            .map(|n| n as f64 * 350.0)
            .take_while(|at| *at < 2000.0)
    }

    fn sustained() -> Run {
        Run::streak(sustained_times())
    }

    /// Every `STEP_MS` from `from_ms` to `to_ms`.
    fn times(from_ms: f64, to_ms: f64) -> impl Iterator<Item = f64> {
        (0..)
            .map(move |n| from_ms + n as f64 * STEP_MS)
            .take_while(move |now| *now <= to_ms)
    }
}
