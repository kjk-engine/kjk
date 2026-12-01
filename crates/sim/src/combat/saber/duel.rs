//! The duel rules a session plays its blades by (`docs/SABER-RULES.md`):
//! JA's own (the default), or the duel mode players know from the Movie
//! Duels mod, re-made here from a description of how it plays.
//!
//! - **JA** (`SaberRules::Ja`): the blades block by state, as JA's do.
//! - **Advanced** (`SaberRules::DuelAdvanced`): a block button, perfect
//!   blocks and one bar of block points, which a player reads as Stamina.
//!   The Force pool is left to the powers.
//! - **Advanced - Reactive Guard** (`SaberRules::DuelReactive`): the
//!   Advanced rules, with two changes for a player's character. Pressing
//!   block opens the perfect block window, as pressing attack while holding
//!   block also does. A player can cancel a swing into a block only while
//!   it winds up, before its blade can hit (`SaberRules::reactive`).
//!
//! Movie Duels' plain mode (MD, blocks paid from the Force pool) is not
//! offered: a snapshot, replay or setting that names it plays MDA.
//!
//! The rules are the session's (the host's), kept in the world and in its
//! snapshots (`Snapshot::saber_rules`), so every seat and every replay plays
//! the same ones; a save loaded into play takes the host's setting
//! (`game.saber_rules`) again, as the rules are the player's choice, not
//! the story's. Every number they play by is the rulebook's chapter
//! `duel` (`data/rules/duel.toml`).
//!
//! - `standing`: what a character's own sheet decides (the maximum block
//!   points, the refill's speed, the perfect window, what a blocked swing
//!   costs);
//! - `meter`: the bar, what moves cost, what gives back, the refill and
//!   wear;
//! - `exchange`: what a blow meeting a blade decides (the block states,
//!   the costs, the bounce the attacker's own points pick);
//! - `shots`: bolts against the blade.
//!
//! The world applies them (`world::sabers`, the weapon step, the Force's
//! upkeep, the minds), each path read only under a duel mode.

pub mod aim;
pub mod exchange;
pub mod meter;
pub mod shots;
pub mod standing;
#[cfg(feature = "probes")]
pub mod tap;

use super::{Move, Style};
use crate::math::{self, Vec3};
use crate::wire::{DecodeError, Reader, Writer};
use rules::duel::block;
use rules::duel::difficulty;
use rules::duel::disarm;
use rules::duel::perfect;
use rules::duel::speed;

/// Which rules the blades play by.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub enum SaberRules {
    /// JA's.
    #[default]
    Ja = 0,
    /// kjk's own Advanced rules (formerly "MDA"). Its number stays 2: 1 was
    /// the plain duel mode's (MD), read as this one.
    DuelAdvanced = 2,
    /// The Advanced rules with a reactive guard (`SaberRules::reactive`).
    DuelReactive = 3,
}

impl SaberRules {
    /// Every value a menu offers, in its order.
    pub const ALL: [SaberRules; 3] = [
        SaberRules::Ja,
        SaberRules::DuelAdvanced,
        SaberRules::DuelReactive,
    ];

    /// The short name a flag, a setting or a report uses.
    pub fn name(self) -> &'static str {
        match self {
            SaberRules::Ja => "ja",
            SaberRules::DuelAdvanced => "advanced",
            SaberRules::DuelReactive => "reactive-guard",
        }
    }

    /// The name a menu shows.
    pub fn title(self) -> &'static str {
        match self {
            SaberRules::Ja => "Jedi Academy",
            SaberRules::DuelAdvanced => "Advanced",
            SaberRules::DuelReactive => "Advanced - Reactive Guard",
        }
    }

    /// The names the Advanced rules had before they were kjk's own: Movie
    /// Duels' advanced mode ("mda") and its plain mode ("md").
    pub const RETIRED_NAMES: &'static [&'static str] = &["mda", "md"];

    /// The rules named `name`, in any case. The Advanced rules answer to
    /// their retired names too.
    pub fn named(name: &str) -> Option<SaberRules> {
        let is = |wanted: &str| name.eq_ignore_ascii_case(wanted);
        SaberRules::ALL
            .into_iter()
            .find(|rules| is(rules.name()))
            .or_else(|| {
                SaberRules::RETIRED_NAMES
                    .iter()
                    .any(|old| is(old))
                    .then_some(SaberRules::DuelAdvanced)
            })
    }

    /// The Advanced rules: the block button, perfect blocks, one bar.
    pub fn duel(self) -> bool {
        self != SaberRules::Ja
    }

    /// Whether these are the Advanced rules with a reactive guard. Under
    /// them, a player's press of block opens the perfect block window, and
    /// a player can cancel a swing into a block only while it winds up
    /// (`motion::saber`'s `duel_block`).
    pub fn reactive(self) -> bool {
        self == SaberRules::DuelReactive
    }

    /// Whether targeted blocks apply under these rules when the session's
    /// flag is `flag`: only under the Advanced rules, with the flag set.
    pub fn targeted(self, flag: bool) -> bool {
        self.duel() && flag
    }

    /// The next rules in a menu's cycle.
    pub fn next(self) -> SaberRules {
        let at = SaberRules::ALL
            .iter()
            .position(|&rules| rules == self)
            .unwrap_or(0);
        SaberRules::ALL[(at + 1) % SaberRules::ALL.len()]
    }

    pub(crate) fn encode(self, out: &mut Writer) {
        out.u8(self as u8);
    }

    pub(crate) fn decode(input: &mut Reader) -> Result<SaberRules, DecodeError> {
        let at = input.at();
        match input.u8()? {
            0 => Ok(SaberRules::Ja),
            // 1 was Movie Duels' plain mode (MD), no longer offered.
            1 | 2 => Ok(SaberRules::DuelAdvanced),
            3 => Ok(SaberRules::DuelReactive),
            _ => Err(input.invalid("saber rules", at)),
        }
    }
}

/// Why a reaction move plays, for the bounce paces
/// (`rules::duel::speed::BOUNCES`): none, or one of its entries.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Pace {
    #[default]
    Own = 0,
    Blocked,
    Parried,
    Staggered,
    Perfect,
}

impl Pace {
    const ALL: [Pace; 5] = [
        Pace::Own,
        Pace::Blocked,
        Pace::Parried,
        Pace::Staggered,
        Pace::Perfect,
    ];
}

/// A fighter's last hit point (hundredths): at it a saber user blocks no
/// more (`docs/SABER-RULES.md` 2.2, 10).
pub const LAST_HEALTH: i32 = 100;

/// How many flags a duel's encoding packs.
const FLAGS: usize = 10;

/// How many flags it packed before the reactive guard's two flags, the
/// block button (`Duel::block_down`) and the block that began by cancelling
/// a swing (`Duel::from_cancel`), the last two.
const ONE_BAR_FLAGS: usize = FLAGS - 2;

/// How many flags it packed before the one bar: the fatigued and drained
/// marks, and the retired sprint's bit, which was always 0.
const OLD_FLAGS: usize = ONE_BAR_FLAGS + 3;

/// Where each flag the one bar keeps stood in that older layout, in the
/// order `Duel::flags` lists them.
const OLD_BITS: [u16; ONE_BAR_FLAGS] = [1, 2, 3, 5, 6, 7, 8, 10];

/// How many times a duel's encoding holds.
const TIMES: usize = 13;

/// Which time the older layout held that the one bar does not: the time the
/// mishap count next fell, which stood right after the block points' refill.
const OLD_DECAY_AFTER: usize = 3;

/// What a duel's encoding writes for no late swing (`Duel::late_swing`).
const NO_SWING: u16 = u16::MAX;

/// The perfect parries a fighter may play (`skeleton::stance::PERFECTS`).
const PERFECTS: usize = crate::skeleton::stance::PERFECTS;

/// A saber's duel meters and timers (`SaberState::duel`): kept under JA's
/// rules too, where nothing moves them. Sim ms throughout; 0 for a time
/// never set.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Duel {
    /// Block points left: the one bar, which a player reads as Stamina.
    pub points: u8,
    /// The block button held on the last command, and blocking by it.
    pub block_held: bool,
    /// Attack held with it: the aimed block (and its perfect window).
    pub aimed: bool,
    /// The block button was down on the last command, whether or not a
    /// block was allowed then. Only the Advanced - Reactive Guard rules keep
    /// it: a press of block opens the perfect window there, and this tells a
    /// press from a hold.
    pub block_down: bool,
    /// The block held began by cancelling a player's swing, under the
    /// Advanced - Reactive Guard rules. Until the block ends, its pose is
    /// the forward perfect block's (`world::sabers`' `wield`), whichever
    /// way the player moves.
    pub from_cancel: bool,
    /// The swing under way is an attack fake.
    pub fake: bool,
    /// The kick key was held on the last command (it kicks on a press).
    pub kick_held: bool,
    /// A creature's block stance (MDA): it holds its ground facing its foe.
    pub stance: bool,
    /// A scene held it on its last step (a scene's start refills it).
    pub scened: bool,
    /// The swing playing cannot be blocked: what the warning tints.
    pub warn: bool,
    /// The hilt wore through and broke: a staff fights with one blade.
    pub broken: bool,
    /// A press of attack with block held opened the perfect window until
    /// then. Letting go of attack does not close it. The end of the block
    /// closes it, and so does the first perfect block made in it.
    pub perfect_until: u64,
    /// When the last perfect block was made: what the view slows time for.
    pub perfect_at: u64,
    /// MDA's riposte: the next attack quickened until then.
    pub riposte_until: u64,
    /// The block points do not refill before then.
    pub refill_at: u64,
    /// No disarm takes the saber before then (the easy difficulties').
    pub guard_until: u64,
    /// When the aimed block began: the last press of attack with block
    /// held, or under the Advanced - Reactive Guard rules the last press of
    /// block, whichever opened the perfect window last.
    pub aimed_at: u64,
    /// The Force does not refill before then (block held, a busy creature).
    pub force_at: u64,
    /// The next of the duel's own refill ticks (fatigue, crouching).
    pub tick_at: u64,
    /// A creature does not meditate again before then.
    pub meditate_at: u64,
    /// When the hilt last wore.
    pub wear_at: u64,
    /// A fighter knocked down by a kick is not knocked down by another kick
    /// until then (`kicks::CREATURE_GUARD_MS`, `kicks::PLAYER_GUARD_MS`).
    pub kick_guard_until: u64,
    /// Why the next reaction move plays (the duel attack speed's pace).
    pub pace: Pace,
    /// How worn the blade's hilt is.
    pub wear: u16,
    /// The perfect parry the torso plays (`docs/SABER-RULES.md` 3.1): 0
    /// for none, else 1 and its index in `skeleton::stance::PERFECT`.
    pub parry: u8,
    /// When the perfect parry began.
    pub parry_at: u64,
    /// When the perfect parry ends: it plays until then.
    pub parry_until: u64,
    /// A creature winds up a charge until then (0: it does not), standing in
    /// its block stance.
    pub windup_until: u64,
    /// A creature's charge is under way, from the end of its wind-up until
    /// its ending attack is over: the attack counts as a lunge, which a
    /// tired fighter cannot block.
    pub charging: bool,
    /// When the swing under way began, its wind-up included (the start move
    /// or the transition before an attack, else the attack itself): a
    /// creature's guard delay counts from then.
    pub swing_began: u64,
    /// The move of the swing whose blow this fighter parried last, when a
    /// late press of attack may still make that block perfect
    /// (`perfect::LATE_GRACE_MS`). It is set only when the ordinary block
    /// stopped the blow and a perfect block at the time of the blow would
    /// have blocked it perfectly. Targeted blocks read the swing's side
    /// from it at the press.
    pub late_swing: Option<Move>,
    /// When the end lag of a player's transition ends, under the Advanced -
    /// Reactive Guard rules: the transition began after an attack, and lasts
    /// until then as long as that attack's own return would have lasted. A
    /// transition holds no block before then, and is cancelled into a block
    /// after it. Set as each transition begins (`motion::saber`), and 0
    /// under any other rules.
    pub end_lag_until: u64,
    /// When the player last pressed block, or attack with block held, under
    /// the Advanced - Reactive Guard rules (`Duel::press`). A press of block
    /// counts whether or not a block was allowed then. 0 before any press,
    /// and after a perfect block.
    pub block_pressed_at: u64,
    /// How many repeated presses in a row the player has made
    /// (`repeated_press`). Each one halves the perfect block window that a
    /// press opens (`repeated_window_ms`). A press after a longer gap, or a
    /// perfect block, sets it back to 0.
    pub repeats: u8,
}

impl Duel {
    /// Full, unhurried meters: a saber new to a fight, and every saber in
    /// a save made before the duel modes.
    pub const FRESH: Duel = Duel {
        points: rules::duel::meters::POINTS_MAX,
        block_held: false,
        aimed: false,
        block_down: false,
        from_cancel: false,
        fake: false,
        kick_held: false,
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
        force_at: 0,
        tick_at: 0,
        meditate_at: 0,
        wear_at: 0,
        kick_guard_until: 0,
        pace: Pace::Own,
        wear: 0,
        parry: 0,
        parry_at: 0,
        parry_until: 0,
        windup_until: 0,
        charging: false,
        swing_began: 0,
        late_swing: None,
        end_lag_until: 0,
        block_pressed_at: 0,
        repeats: 0,
    };

    /// The flags in bit order.
    fn flags(&self) -> [bool; FLAGS] {
        [
            self.block_held,
            self.warn,
            self.broken,
            self.aimed,
            self.fake,
            self.kick_held,
            self.stance,
            self.scened,
            self.block_down,
            self.from_cancel,
        ]
    }

    /// The times in order.
    fn times(&self) -> [u64; TIMES] {
        [
            self.perfect_until,
            self.perfect_at,
            self.riposte_until,
            self.refill_at,
            self.guard_until,
            self.aimed_at,
            self.force_at,
            self.tick_at,
            self.meditate_at,
            self.wear_at,
            self.kick_guard_until,
            self.parry_at,
            self.parry_until,
        ]
    }

    pub(crate) fn encode(&self, out: &mut Writer) {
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
        out.u64(self.end_lag_until);
        out.u64(self.block_pressed_at);
        out.u8(self.repeats);
    }

    pub(crate) fn decode(input: &mut Reader) -> Result<Duel, DecodeError> {
        let points = input.u8()?;
        // Before the one bar (the Advanced rules): a mishap count followed
        // the block points, two more flags held the fatigued and drained
        // marks, and one more time held when the count next fell. All four
        // are read and dropped.
        let one_bar = input.since(crate::since::snapshot::FEAT_ADVANCED_COMBAT);
        if !one_bar {
            input.u8()?;
        }
        let at = input.at();
        let bits = input.u16()?;
        // Before the reactive guard, the block button's flag was not kept.
        // An old save reads it as up: no save holds a press under way.
        let reactive = input.since(crate::since::snapshot::FEAT_REACTIVE_GUARD);
        let packed = match (one_bar, reactive) {
            (true, true) => FLAGS,
            (true, false) => ONE_BAR_FLAGS,
            (false, _) => OLD_FLAGS,
        };
        if bits >> packed != 0 {
            return Err(input.invalid("duel flags", at));
        }
        let flag = |nth: usize| {
            let bit = if one_bar {
                nth as u16
            } else if let Some(&bit) = OLD_BITS.get(nth) {
                bit
            } else {
                return false;
            };
            bits >> bit & 1 != 0
        };
        // Before the perfect parry (`v0.17.1-md-rc.1`'s saves): the last
        // time was the sprint's fuel timer, a fuel byte followed the times,
        // and no parry was kept. Both sprint fields are dropped, as the
        // sprint flag is.
        let parries = input.since(crate::since::snapshot::STANCE_PARRIES);
        let mut times = [0u64; TIMES];
        let kept = if parries { TIMES } else { TIMES - 2 };
        for (nth, time) in times.iter_mut().enumerate().take(kept) {
            *time = input.u64()?;
            if !one_bar && nth == OLD_DECAY_AFTER {
                input.u64()?;
            }
        }
        if !parries {
            input.u64()?;
            input.u8()?;
        }
        let [
            perfect_until,
            perfect_at,
            riposte_until,
            refill_at,
            guard_until,
            aimed_at,
            force_at,
            tick_at,
            meditate_at,
            wear_at,
            kick_guard_until,
            parry_at,
            parry_until,
        ] = times;
        let at = input.at();
        let pace = *Pace::ALL
            .get(usize::from(input.u8()?))
            .ok_or(input.invalid("duel pace", at))?;
        let wear = input.u16()?;
        let parry = {
            let at = input.at();
            match parries.then(|| input.u8()).transpose()? {
                None => 0,
                Some(parry) if usize::from(parry) <= PERFECTS => parry,
                Some(_) => return Err(input.invalid("duel parry", at)),
            }
        };
        let (mut windup_until, mut charging, mut swing_began) = (0, false, 0);
        // The pre-release `v0.18.1-6b2ea2a` wrote the wind-up and the charge,
        // but not when the swing began.
        let first = input.early(crate::wire::Early::FirstPacing);
        if input.since(crate::since::snapshot::FEAT_ADVANCED_PACING) || first {
            windup_until = input.u64()?;
            let at = input.at();
            charging = match input.u8()? {
                0 => false,
                1 => true,
                _ => return Err(input.invalid("duel charge", at)),
            };
            if !first {
                swing_began = input.u64()?;
            }
        }
        let mut late_swing = None;
        if input.since(crate::since::snapshot::FEAT_TARGETED_BLOCKS) {
            let at = input.at();
            late_swing = match input.u16()? {
                NO_SWING => None,
                index => Some(Move::from_index(index).ok_or(input.invalid("duel late swing", at))?),
            };
        }
        // Before the reactive guard, no transition's end lag and no press
        // of block was kept.
        let (end_lag_until, block_pressed_at, repeats) = if reactive {
            (input.u64()?, input.u64()?, input.u8()?)
        } else {
            (0, 0, 0)
        };
        Ok(Duel {
            points,
            block_held: flag(0),
            warn: flag(1),
            broken: flag(2),
            aimed: flag(3),
            fake: flag(4),
            kick_held: flag(5),
            stance: flag(6),
            scened: flag(7),
            block_down: flag(8),
            from_cancel: flag(9),
            perfect_until,
            perfect_at,
            riposte_until,
            refill_at,
            guard_until,
            aimed_at,
            force_at,
            tick_at,
            meditate_at,
            wear_at,
            kick_guard_until,
            pace,
            wear,
            parry,
            parry_at,
            parry_until,
            windup_until,
            charging,
            swing_began,
            late_swing,
            end_lag_until,
            block_pressed_at,
            repeats,
        })
    }

    /// The block it holds by the button (`exchange::Guard`): in the perfect
    /// window, aimed, held, or none. The window counts whether or not attack
    /// is still held, because letting go of attack does not close it.
    pub fn guard(&self, now: u64) -> exchange::Guard {
        use exchange::Guard;
        match (self.block_held, self.aimed) {
            (false, _) => Guard::None,
            (true, _) if now < self.perfect_until => Guard::Perfect,
            (true, true) => Guard::Active,
            (true, false) => Guard::Held,
        }
    }

    /// Counts a press at `now` that may open the perfect block window, under
    /// the Advanced - Reactive Guard rules: a press of block, or a press of
    /// attack with block held. A repeated press (`repeated_press`) adds one
    /// to `repeats`, and any other press sets it back to 0.
    pub fn press(&mut self, now: u64) {
        self.repeats = if repeated_press(self.block_pressed_at, now) {
            self.repeats.saturating_add(1)
        } else {
            0
        };
        self.block_pressed_at = now;
    }

    /// Sets the repeated presses back to none, so that the next press opens
    /// a perfect block window of normal length. A perfect block does this
    /// under the Advanced - Reactive Guard rules.
    pub fn forget_presses(&mut self) {
        self.repeats = 0;
        self.block_pressed_at = 0;
    }

    /// Tired (`exchange::tired`): it has `meters::TIRED` block points or
    /// fewer. A tired fighter cannot parry a blow, cannot block a lunge or
    /// a spin, and gets up from a fall without the Force.
    pub fn tired(&self) -> bool {
        exchange::tired(i32::from(self.points))
    }
}

impl Default for Duel {
    fn default() -> Duel {
        Duel::FRESH
    }
}

impl std::fmt::Display for SaberRules {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.name())
    }
}

impl std::str::FromStr for SaberRules {
    type Err = String;

    fn from_str(name: &str) -> Result<SaberRules, String> {
        SaberRules::named(name).ok_or_else(|| format!("{name}: not ja, advanced or reactive-guard"))
    }
}

/// The attacks only a perfect block stops (`docs/SABER-RULES.md` 6.1, the
/// spec's animations as this move table names them): the back attacks,
/// the butterflies, the jump and flip attacks, the spins, the long leap,
/// the stabs down, the katas, the pull's attacks and the pair's.
pub fn unblockable(mv: Move) -> bool {
    use Move::*;
    mv.kata()
        || matches!(
            mv,
            A_BACK
                | A_BACKSTAB
                | A_BACK_CR
                | A_BACKFLIP_ATK
                | BUTTERFLY_LEFT
                | BUTTERFLY_RIGHT
                | JUMPATTACK_STAFF_LEFT
                | JUMPATTACK_STAFF_RIGHT
                | JUMPATTACK_DUAL
                | A_JUMP_T__B_
                | A_FLIP_STAB
                | A_FLIP_SLASH
                | SPINATTACK
                | SPINATTACK_DUAL
                | SPINATTACK_ALORA
                | LEAP_ATTACK
                | STABDOWN
                | STABDOWN_STAFF
                | STABDOWN_DUAL
                | PULL_ATTACK_STAB
                | PULL_ATTACK_SWING
                | DUAL_FB
                | DUAL_LR
        )
}

/// A lunge or a spin: what a tired blocker cannot stop.
pub fn lunge_or_spin(mv: Move) -> bool {
    matches!(
        mv,
        Move::A_LUNGE | Move::SPINATTACK | Move::SPINATTACK_DUAL | Move::SPINATTACK_ALORA
    )
}

/// A heavy style's blow (JA's strong; the spec's Desann's too, which KOTOR
/// has not).
pub fn heavy(style: Style) -> bool {
    style == Style::Strong
}

/// How long the perfect window stays open at the duel's difficulty, before
/// the blocker's own Reflex save is counted (`standing::window_ms`).
pub fn window() -> u64 {
    perfect::WINDOW_MS[difficulty::LEVEL.min(perfect::WINDOW_MS.len() - 1)]
}

/// Whether a press at `now` is a repeated press, under the Advanced -
/// Reactive Guard rules: it comes no more than `reactive::REPEAT_MS` after
/// the previous press, made at `last` (0 for none). A press is a press of
/// block, or of attack with block held (`Duel::press`).
pub fn repeated_press(last: u64, now: u64) -> bool {
    last != 0 && now.saturating_sub(last) <= rules::duel::reactive::REPEAT_MS
}

/// The perfect block window (ms) that a press opens after
/// `repeats` repeated presses in a row, from the window `normal_ms` it
/// would open otherwise. Each repeated press keeps `reactive::REPEAT_PERCENT`
/// of the window before it.
pub fn repeated_window_ms(normal_ms: u64, repeats: u8) -> u64 {
    (0..repeats).fold(normal_ms, |window, _| {
        window * rules::duel::reactive::REPEAT_PERCENT / 100
    })
}

/// Whether the disarm guard refuses a disarm at `now` (`docs/SABER-RULES.md`
/// 4.6): the first starts the guard and is refused, as is any during it;
/// one after it (within as long again) takes the saber, and a later one
/// starts a guard anew. None at the hard difficulty.
pub fn guarded(duel: &mut Duel, now: u64) -> bool {
    let guard = disarm::GUARD_MS[difficulty::LEVEL.min(disarm::GUARD_MS.len() - 1)];
    if guard == 0 {
        return false;
    }
    if duel.guard_until == 0 || now >= duel.guard_until + guard {
        duel.guard_until = now + guard;
        return true;
    }
    if now < duel.guard_until {
        return true;
    }
    duel.guard_until = 0;
    false
}

/// Whether `from` lies in front of one at `origin` facing `yaw`
/// (`block::CONE`, the flat way's dot with the facing).
pub fn in_front(origin: Vec3, yaw: f32, from: Vec3) -> bool {
    let (forward, _, _) = math::angle_vectors([0.0, yaw, 0.0]);
    let mut way = math::sub(from, origin);
    way[2] = 0.0;
    math::normalize(&mut way);
    math::dot(way, forward) > block::CONE
}

/// Where a blow met at `point` (units) meets a blocker standing at
/// `origin` with its eyes `eye_height` above it and facing `yaw`
/// (`docs/SABER-RULES.md` 3.1). Behind is tested first, and only for a
/// blocker that `guards_behind` (one with Jedi Defense). Then the point's
/// height against the eyes gives the band, and its side against the
/// blocker's right gives the side.
pub fn parry_met(
    origin: Vec3,
    eye_height: f32,
    yaw: f32,
    point: Vec3,
    guards_behind: bool,
) -> crate::skeleton::Met {
    use crate::skeleton::Met;
    let (forward, right, _) = math::angle_vectors([0.0, yaw, 0.0]);
    let flat = |from: Vec3| {
        let mut way = math::sub(point, from);
        way[2] = 0.0;
        math::normalize(&mut way);
        way
    };
    if guards_behind && math::dot(flat(origin), forward) <= perfect::BEHIND {
        return Met::Behind;
    }
    let eyes = [origin[0], origin[1], origin[2] + eye_height];
    let height = point[2] - eyes[2];
    let side = math::dot(flat(eyes), right);
    let [upper, middle] = perfect::BANDS;
    let edge = if height > upper {
        perfect::SIDES[0]
    } else if height >= middle {
        perfect::SIDES[1]
    } else {
        return if side >= 0.0 {
            Met::LowRight
        } else {
            Met::LowLeft
        };
    };
    if side > edge {
        Met::Right
    } else if side < -edge {
        Met::Left
    } else {
        Met::Centre
    }
}

/// The weapon a perfect parry's table column names (`skeleton::stance::
/// PERFECT`): two blades for the dual style, a staff for the staff style,
/// and one blade for every other.
pub fn parry_blades(style: Option<Style>) -> usize {
    match style {
        Some(Style::Dual) => 1,
        Some(Style::Staff) => 2,
        _ => 0,
    }
}

/// A perfect parry's weapon timer (`docs/SABER-RULES.md` 3.1): a roll of
/// `roll` between the shortest and longest of `perfect::BLOCK_WAIT_MS`
/// after a `perfect` block, else of `perfect::PARRY_WAIT_MS` (a creature's
/// good parry).
pub fn parry_wait(perfect: bool, roll: impl FnOnce(i32, i32) -> i32) -> i32 {
    let [shortest, longest] = if perfect {
        perfect::BLOCK_WAIT_MS
    } else {
        perfect::PARRY_WAIT_MS
    };
    roll(shortest, longest)
}

/// What holding the block button needs of the one holding it
/// (`docs/SABER-RULES.md` 2.2), as the weapon step sees it.
#[derive(Debug, Clone, Copy)]
pub struct Hold {
    /// A blade in hand (a lightsaber lit or to be lit, a sword, a
    /// vibroblade or a staff), not thrown. Every blade blocks under the
    /// Advanced rules: neither the Jedi Defense feat nor the weapon's
    /// proficiency feat decides whether the block button works. A character
    /// without the proficiency feat blocks at a penalty to their Defense
    /// instead (`standing::block_chance`). A stun baton and bare fists hold
    /// no block, because the weapon step reaches this rule only with a
    /// blade in hand.
    pub blade: bool,
    /// Its block points (`meter::meter`).
    pub meter: i32,
    pub on_ground: bool,
    /// Down, rolling, locked, in a special, a bounce, a knockaway or a
    /// broken move, swinging, or pressing another attack or a power.
    pub busy: bool,
}

/// Whether the block button blocks (`docs/SABER-RULES.md` 2.2).
pub fn can_hold(hold: &Hold) -> bool {
    use rules::duel::meters;
    hold.blade && hold.meter >= meters::LEAST && hold.on_ground && !hold.busy
}

/// Whether a block held while running blocks (`meters::RUN_LEAST`).
pub fn runs_blocking(meter: i32) -> bool {
    meter >= rules::duel::meters::RUN_LEAST
}

/// How fast `style` swings under the Advanced rules (`speed::STYLES`); a
/// melee weapon that is not a lightsaber (`None`) swings at the medium speed.
pub fn swing_speed(style: Option<Style>) -> f32 {
    match style {
        Some(Style::Fast) => speed::STYLES[0],
        Some(Style::Medium) | None => speed::STYLES[1],
        Some(Style::Strong) => speed::STYLES[2],
        Some(Style::Dual) => speed::STYLES[3],
        Some(Style::Staff) => speed::STYLES[4],
    }
}

/// The pace a saber move plays at beyond its own under the Advanced rules.
/// A swing is the start that winds it up and the attack itself. It plays at
/// its style's speed, and slower again while the fighter is tired. An
/// attack that follows a perfect block is quicker (a riposte). A reaction
/// plays at the speed of why it plays (`pace`). A return, which always plays
/// its full length, and a transition keep their own pace.
pub fn play_speed(duel: &Duel, style: Option<Style>, next: Move, now: u64) -> f32 {
    let mut factor = 1.0;
    if next.attack() && duel.riposte_until > now {
        factor /= perfect::RIPOSTE_TIME;
    }
    let reaction = next.bounce() || next.broken() || next.ret();
    if reaction && duel.pace != Pace::Own {
        return factor * speed::BOUNCES[duel.pace as usize - 1];
    }
    if !(next.attack() || next.start()) {
        return factor;
    }
    let tired = if duel.tired() { speed::TIRED } else { 1.0 };
    factor * swing_speed(style) * tired
}
