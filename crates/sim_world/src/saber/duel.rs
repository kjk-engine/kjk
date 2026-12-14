//! Advanced duel state (`Duel`, `DuelGuard`, `AimSide`, `Turn`).

use sim_core::wire::Writer;

use crate::combat::fighter::Fighter;
use crate::math;
use crate::saber::{DuelPace, Move};

/// A fighter's last hit point (hundredths): at it a saber user blocks no more.
pub const LAST_HEALTH: i32 = 100;

/// How many flags a duel's encoding packs.
pub const FLAGS: usize = 8;
/// How many times a duel's encoding holds.
pub const TIMES: usize = 11;
/// What a duel's encoding writes for no late swing (`Duel::late_swing`).
pub const NO_SWING: u16 = u16::MAX;

/// How a blocker blocks, in the order the decision tests them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DuelGuard {
    Perfect,
    Active,
    Held,
    Npc,
    None,
}

/// A saber's duel meters and timers (`SaberState::duel`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Duel {
    pub points: u8,
    pub block_held: bool,
    pub aimed: bool,
    pub fake: bool,
    pub stance: bool,
    pub scened: bool,
    pub warn: bool,
    pub broken: bool,
    pub perfect_until: u64,
    pub perfect_at: u64,
    pub riposte_until: u64,
    pub refill_at: u64,
    pub guard_until: u64,
    pub aimed_at: u64,
    pub meditate_at: u64,
    pub wear_at: u64,
    pub pace: DuelPace,
    pub wear: u16,
    pub parry: u8,
    pub parry_at: u64,
    pub parry_until: u64,
    pub windup_until: u64,
    pub charging: bool,
    pub swing_began: u64,
    pub late_swing: Option<Move>,
}

impl Duel {
    pub const FRESH: Duel = Duel {
        points: ::rules::duel::meters::POINTS_MAX,
        block_held: false,
        aimed: false,
        fake: false,
        stance: false,
        scened: false,
        warn: false,
        broken: false,
        perfect_until: 0,
        perfect_at: 0,
        riposte_until: 0,
        refill_at: 0,
        guard_until: 0,
        aimed_at: 0,
        meditate_at: 0,
        wear_at: 0,
        pace: DuelPace::Own,
        wear: 0,
        parry: 0,
        parry_at: 0,
        parry_until: 0,
        windup_until: 0,
        charging: false,
        swing_began: 0,
        late_swing: None,
    };

    pub fn flags(&self) -> [bool; FLAGS] {
        [
            self.block_held,
            self.warn,
            self.broken,
            self.aimed,
            self.fake,
            false,
            self.stance,
            self.scened,
        ]
    }

    pub fn times(&self) -> [u64; TIMES] {
        [
            self.perfect_until,
            self.perfect_at,
            self.riposte_until,
            self.refill_at,
            self.guard_until,
            self.aimed_at,
            self.meditate_at,
            self.wear_at,
            0,
            self.parry_at,
            self.parry_until,
        ]
    }

    pub fn encode(&self, out: &mut Writer) {
        out.u8(self.points);
        let bits = (self.flags().iter().enumerate())
            .fold(0u16, |bits, (i, &on)| bits | u16::from(on) << i);
        out.u16(bits);
        for time in self.times() {
            out.u64(time);
        }
        out.u8(self.pace as u8);
        out.u16(self.wear);
        out.u8(self.parry);
        out.u64(self.windup_until);
        out.u8(u8::from(self.charging));
        out.u64(self.swing_began);
        out.u16(self.late_swing.map_or(NO_SWING, Move::index));
    }

    #[inline]
    pub fn guard(&self, now: u64) -> DuelGuard {
        match (self.block_held, self.aimed) {
            (false, _) => DuelGuard::None,
            (true, _) if now < self.perfect_until => DuelGuard::Perfect,
            (true, true) => DuelGuard::Active,
            (true, false) => DuelGuard::Held,
        }
    }

    #[inline]
    pub fn tired(&self) -> bool {
        i32::from(self.points) <= ::rules::duel::meters::TIRED
    }
}

impl Default for Duel {
    fn default() -> Duel {
        Duel::FRESH
    }
}

/// The side a swing comes from, or the side a camera turn points toward.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AimSide {
    Left,
    Right,
    Above,
}

#[inline]
pub fn aim_side(deg: f32) -> Option<AimSide> {
    match deg {
        deg if (45.0..135.0).contains(&deg) => Some(AimSide::Right),
        deg if deg > 225.0 && deg <= 315.0 => Some(AimSide::Left),
        deg if (135.0..=225.0).contains(&deg) => None,
        _ => Some(AimSide::Above),
    }
}

/// How long one part of the camera turn lasts (ms).
pub const PART_MS: u64 = 1000 / ::rules::engine::tick::HZ as u64;
/// How many parts of the camera turn a body keeps.
pub const PARTS: usize = ::rules::duel::targeted::TURN_MS.div_ceil(PART_MS) as usize;
const _: () = assert!(PARTS > 0, "the camera turn's time holds at least one part");

/// The camera turns of a body the player controls while holding the block button.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Turn {
    pub aim: Option<f32>,
    pub parts: [[i32; 2]; PARTS],
    pub part: u64,
    pub keyed: bool,
    pub held: bool,
}

impl Default for Turn {
    fn default() -> Self {
        Turn::NONE
    }
}

impl Turn {
    pub const NONE: Turn = Turn {
        aim: None,
        parts: [[0; 2]; PARTS],
        part: 0,
        keyed: false,
        held: false,
    };

    pub const KEYED: Turn = Turn {
        keyed: true,
        ..Turn::NONE
    };

    pub const HELD: Turn = Turn {
        held: true,
        ..Turn::KEYED
    };

    pub fn step(&mut self, now: u64, from: [i16; 3], to: [i16; 3]) {
        self.step_with_rules(now, from, to, &::rules::DEFAULTS);
    }

    pub fn step_with_rules(
        &mut self,
        now: u64,
        from: [i16; 3],
        to: [i16; 3],
        book: &::rules::RuleBook,
    ) {
        let part = now / PART_MS;
        let gone = part
            .checked_sub(self.part)
            .map_or(PARTS as u64, |gone| gone.min(PARTS as u64));
        for each in 1..=gone {
            self.parts[((self.part + each) % PARTS as u64) as usize] = [0; 2];
        }
        self.part = part;
        let changed = |axis: usize| i32::from(to[axis].wrapping_sub(from[axis]));
        let slot = &mut self.parts[(part % PARTS as u64) as usize];
        *slot = [slot[0] - changed(1), slot[1] - changed(0)];
        let [right, up] = (self.parts.iter()).fold([0i64; 2], |[right, up], [r, u]| {
            [right + i64::from(*r), up + i64::from(*u)]
        });
        let least = f64::from(book.duel.targeted.turn_deg) * 65_536.0 / 360.0;
        if (right * right + up * up) as f64 > least * least {
            let deg = math::atan2_deg(right as f32, up as f32);
            self.aim = Some(if deg < 0.0 {
                (deg + 360.0) % 360.0
            } else {
                deg
            });
        }
    }

    #[inline]
    pub fn side(&self) -> Option<AimSide> {
        self.aim.and_then(aim_side)
    }

    pub fn encode(&self, out: &mut Writer) {
        for (tag, blank) in [(0, Turn::NONE), (2, Turn::KEYED)] {
            if *self == blank {
                out.u8(tag);
                return;
            }
        }
        out.u8(1);
        out.u8(u8::from(self.aim.is_some()));
        out.f32(self.aim.unwrap_or(0.0));
        out.u64(self.part);
        for [right, up] in self.parts {
            out.u32(right as u32);
            out.u32(up as u32);
        }
    }
}

/// The maximum block points for a character of `level` levels.
#[inline]
pub fn cap(level: u8) -> u8 {
    cap_with_rules(level, &::rules::DEFAULTS)
}

/// [`cap`] reading a live [`rules::RuleBook`].
#[inline]
pub fn cap_with_rules(level: u8, book: &::rules::RuleBook) -> u8 {
    let most =
        u32::from(book.duel.sheet.base) + u32::from(book.duel.sheet.per_level) * u32::from(level);
    most.min(u32::from(book.duel.meters.points_max)) as u8
}

/// Whether `points` block points are at or below the tired threshold.
#[inline]
pub fn tired(points: i32) -> bool {
    tired_with_rules(points, &::rules::DEFAULTS)
}

/// [`tired`] reading a live [`rules::RuleBook`].
#[inline]
pub fn tired_with_rules(points: i32, book: &::rules::RuleBook) -> bool {
    points <= book.duel.meters.tired
}

/// Shifts `duel.points` by `points` within `0..=cap`.
#[inline]
pub fn shift_points(duel: &mut Duel, points: i32, cap: u8) {
    duel.points = (i32::from(duel.points) + points).clamp(0, i32::from(cap)) as u8;
}

/// Subtracts positive `points` from `f.saber.duel.points` within `0..=cap`.
#[inline]
pub fn spend(f: &mut Fighter, points: i32, cap: u8) {
    if points <= 0 {
        return;
    }
    shift_points(&mut f.saber.duel, -points, cap);
}

/// Subtracts the Advanced-rules Stamina for a bare-handed punch in `style`.
#[inline]
pub fn punched_with_rules(f: &mut Fighter, style: usize, cap: u8, book: &::rules::RuleBook) {
    let cost = book.duel.costs.punch[style.min(2)];
    spend(f, cost, cap);
}

/// Subtracts the Advanced-rules Stamina when a bare-handed grab connects.
#[inline]
pub fn grab_held_with_rules(f: &mut Fighter, cap: u8, book: &::rules::RuleBook) {
    spend(f, book.duel.grab.hold_uses, cap);
}
