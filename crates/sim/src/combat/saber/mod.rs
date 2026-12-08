//! Lightsabers and melee weapons: JA's move table (`moves`), and
//! what a character's saber is doing (`SaberState`), which the weapon step
//! inside move_body (`motion::Arms`) drives from its commands
//! (`docs/COMBAT.md`, C8, C9).
//! KOTOR's feats decide the styles a character has (`Kit`).
//!
//! What the server does with the blades each tick is in
//! the modules below and the step's `sabers` system (`world::sabers`):
//! - `blades`: where each blade is (the sim's skeleton), and its trail;
//! - `sweep`: a blade's sweep cut into traces, blade against blade;
//! - `power`: attack and animation power;
//! - `defence`: state blocks (C6), parries, bolts blocked;
//! - `clash`: the clash decision tree;
//! - `lock`: saber locks;
//! - `throw`: the thrown saber, and a saber knocked away;
//! - `kick`: the staff's kicks and the roll get-ups;
//! - `duel`: the rules the blades play by (JA's, or a duel mode);
//! - `styles`: the lightsaber styles that mods declare.

pub mod blades;
pub mod clash;
pub mod defence;
pub mod duel;
pub mod grace;
pub mod kick;
pub mod lock;
pub mod look;
pub mod moves;
pub mod power;
pub mod styles;
pub mod sweep;
pub mod throw;

pub use duel::SaberRules;
pub use lock::Lock;
pub use moves::{Block, Hold, Move, MoveData, Quad};
pub use throw::Thrown;

use crate::combat::damage;
use crate::combat::passive::{self, Game};
use crate::combat::picks::Melee;
use crate::combat::sheet::{Blaster, Delivery, SaberShape, Sheet, Weapon, feats};
use crate::snapshot::SimId;
use crate::wire::{DecodeError, Reader, Writer, read_fixed, write_fixed};

/// Per-style combat metadata so every subsystem reads one exhaustive table
/// rather than scattered match arms with silent defaults.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct StyleSpec {
    /// First animation of this style's 77-animation combat group (`BOTH_A#_T__B_`).
    pub anim_base: crate::motion::Anim,
    /// Ready stance animation when the blade is lit.
    pub ready_stance: crate::motion::Anim,
    /// Index into `rules.sabers.power.groups` (0 fast, 1 medium, 2 strong, 3 dual/staff).
    pub power_group: usize,
    /// Index into `rules.sabers.power.style_level` and `tolerance` (0 fast, 1 medium, 2 strong).
    pub power_tier: usize,
    /// Index into `rules.duel.speed.styles` (0 fast, 1 medium, 2 strong/desann, 3 dual/tavion, 4 staff).
    pub duel_speed_idx: usize,
    /// Whether blocks against this style cause fatigued parries (`docs/SABER-RULES.md` 4.3).
    pub heavy_parry: bool,
    /// Whether blocked blows from this style deal heavy hilt wear (`docs/SABER-RULES.md` 7.5).
    pub heavy_wear: bool,
    /// Whether single-blade transitions use the fast speedup (`1.5x`) or strong slowdown (`0.75x`).
    pub transition_pace: TransitionPace,
    /// Whether this style is a single-blade style (selectable by `SABER_STYLE` cycling).
    pub single: bool,
    /// Human-readable display name.
    pub display_name: &'static str,
    /// Default HUD badge RGB color (0..=1).
    pub hud_color: [f32; 3],
}

/// Stock single-blade transition speed bracket.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TransitionPace {
    Fast,
    Normal,
    Strong,
}

/// A saber style (JA's `saberAnimLevel`), numbered as JA numbers them.
/// Desann (4, purple) and Tavion (5, cyan) are unlocked only when a mod
/// declares feat-gated unlocks for them (`StyleUnlocks`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Style {
    Fast = 1,
    Medium = 2,
    Strong = 3,
    Desann = 4,
    Tavion = 5,
    Dual = 6,
    Staff = 7,
}

impl Style {
    pub fn from_index(index: u8) -> Option<Style> {
        Some(match index {
            1 => Style::Fast,
            2 => Style::Medium,
            3 => Style::Strong,
            4 => Style::Desann,
            5 => Style::Tavion,
            6 => Style::Dual,
            7 => Style::Staff,
            _ => return None,
        })
    }

    /// Exhaustive per-style specification table.
    pub const fn spec(self) -> StyleSpec {
        use crate::motion::Anim;
        match self {
            Style::Fast => StyleSpec {
                anim_base: Anim::BOTH_A1_T__B_,
                ready_stance: Anim::BOTH_SABERFAST_STANCE,
                power_group: 0,
                power_tier: 0,
                duel_speed_idx: 0,
                heavy_parry: false,
                heavy_wear: false,
                transition_pace: TransitionPace::Fast,
                single: true,
                display_name: "Fast (Blue)",
                hud_color: [0.25, 0.62, 1.0],
            },
            Style::Medium => StyleSpec {
                anim_base: Anim::BOTH_A2_T__B_,
                ready_stance: Anim::BOTH_STAND2,
                power_group: 1,
                power_tier: 1,
                duel_speed_idx: 1,
                heavy_parry: false,
                heavy_wear: false,
                transition_pace: TransitionPace::Normal,
                single: true,
                display_name: "Medium (Yellow)",
                hud_color: [1.0, 0.85, 0.22],
            },
            Style::Strong => StyleSpec {
                anim_base: Anim::BOTH_A3_T__B_,
                ready_stance: Anim::BOTH_SABERSLOW_STANCE,
                power_group: 2,
                power_tier: 2,
                duel_speed_idx: 2,
                heavy_parry: true,
                heavy_wear: true,
                transition_pace: TransitionPace::Strong,
                single: true,
                display_name: "Strong (Red)",
                hud_color: [0.95, 0.24, 0.22],
            },
            Style::Desann => StyleSpec {
                anim_base: Anim::BOTH_A4_T__B_,
                ready_stance: Anim::BOTH_SABERDESANN_STANCE,
                power_group: 2,
                power_tier: 2,
                duel_speed_idx: 2,
                heavy_parry: true,
                heavy_wear: true,
                transition_pace: TransitionPace::Normal,
                single: true,
                display_name: "Desann (Purple)",
                hud_color: [0.72, 0.30, 0.98],
            },
            Style::Tavion => StyleSpec {
                anim_base: Anim::BOTH_A5_T__B_,
                ready_stance: Anim::BOTH_SABERTAVION_STANCE,
                power_group: 0,
                power_tier: 0,
                duel_speed_idx: 3,
                heavy_parry: false,
                heavy_wear: true,
                transition_pace: TransitionPace::Fast,
                single: true,
                display_name: "Tavion (Cyan)",
                hud_color: [0.20, 0.92, 0.95],
            },
            Style::Dual => StyleSpec {
                anim_base: Anim::BOTH_A6_T__B_,
                ready_stance: Anim::BOTH_SABERDUAL_STANCE,
                power_group: 3,
                power_tier: 1,
                duel_speed_idx: 3,
                heavy_parry: false,
                heavy_wear: false,
                transition_pace: TransitionPace::Normal,
                single: false,
                display_name: "Dual",
                hud_color: [0.35, 0.85, 0.55],
            },
            Style::Staff => StyleSpec {
                anim_base: Anim::BOTH_A7_T__B_,
                ready_stance: Anim::BOTH_SABERSTAFF_STANCE,
                power_group: 3,
                power_tier: 1,
                duel_speed_idx: 4,
                heavy_parry: false,
                heavy_wear: false,
                transition_pace: TransitionPace::Normal,
                single: false,
                display_name: "Staff",
                hud_color: [0.95, 0.58, 0.22],
            },
        }
    }

    /// Signed index offset from `Anim::BOTH_A1_T__B_` to this style's
    /// 77-animation combat block. Works for both the original contiguous
    /// groups and the appended Desann/Tavion groups.
    pub const fn anim_offset(self) -> i32 {
        self.spec().anim_base as i32 - crate::motion::Anim::BOTH_A1_T__B_ as i32
    }

    /// Whether this style is one of the single-blade styles.
    pub const fn is_single(self) -> bool {
        self.spec().single
    }

    /// The share of the second blade's own attack a blow in the style
    /// carries (thousandths, `damage::Second`): the staff's and the pair's
    /// (`styles::SECOND_ATTACK`); none with one blade.
    pub fn second_attack(self) -> Option<u16> {
        self.second_attack_with_rules(&rules::DEFAULTS)
    }

    /// [`Style::second_attack`] reading a live [`rules::RuleBook`].
    pub fn second_attack_with_rules(self, book: &rules::RuleBook) -> Option<u16> {
        let second_attack = book.saber_moves.styles.second_attack;
        match self {
            Style::Staff => Some(second_attack[0]),
            Style::Dual => Some(second_attack[1]),
            Style::Fast | Style::Medium | Style::Strong | Style::Desann | Style::Tavion => None,
        }
    }

    /// Where the style's animations sit among the style groups (0..=6).
    /// Do not multiply this by 77 — use [`Style::anim_offset`] instead.
    pub fn group(self) -> u16 {
        match self {
            Style::Fast => 0,
            Style::Medium => 1,
            Style::Strong => 2,
            Style::Dual => 3,
            Style::Staff => 4,
            Style::Desann => 5,
            Style::Tavion => 6,
        }
    }

    /// Every style, in the order of their JA numbers.
    pub const ALL: [Style; 7] = [
        Style::Fast,
        Style::Medium,
        Style::Strong,
        Style::Desann,
        Style::Tavion,
        Style::Dual,
        Style::Staff,
    ];

    /// The five styles that exist without mod feat unlocks.
    pub const VANILLA: [Style; 5] = [
        Style::Fast,
        Style::Medium,
        Style::Strong,
        Style::Dual,
        Style::Staff,
    ];

    /// The style `name` names (`Style::name`), in any case.
    pub fn named(name: &str) -> Option<Style> {
        Style::ALL
            .into_iter()
            .find(|style| style.name().eq_ignore_ascii_case(name))
    }

    pub fn name(self) -> &'static str {
        match self {
            Style::Fast => "fast",
            Style::Medium => "medium",
            Style::Strong => "strong",
            Style::Desann => "desann",
            Style::Tavion => "tavion",
            Style::Dual => "dual",
            Style::Staff => "staff",
        }
    }
}

/// What the server told the saber happened to it this tick: nothing; a
/// move already chosen for it to play; its parry broken; its swing
/// bouncing off something; or one of the five parries, against a blade
/// (melee) or against a shot.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Blocked {
    #[default]
    None = 0,
    BounceMove,
    ParryBroken,
    AttackBounce,
    UpperRight,
    UpperLeft,
    LowerRight,
    LowerLeft,
    Top,
    UpperRightShot,
    UpperLeftShot,
    LowerRightShot,
    LowerLeftShot,
    TopShot,
}

impl Blocked {
    /// Every value in number order (snapshots store the number).
    const ALL: [Blocked; 14] = [
        Blocked::None,
        Blocked::BounceMove,
        Blocked::ParryBroken,
        Blocked::AttackBounce,
        Blocked::UpperRight,
        Blocked::UpperLeft,
        Blocked::LowerRight,
        Blocked::LowerLeft,
        Blocked::Top,
        Blocked::UpperRightShot,
        Blocked::UpperLeftShot,
        Blocked::LowerRightShot,
        Blocked::LowerLeftShot,
        Blocked::TopShot,
    ];

    /// One of the five parries against a blade (not a shot).
    pub fn melee_parry(self) -> bool {
        matches!(
            self,
            Blocked::UpperRight
                | Blocked::UpperLeft
                | Blocked::LowerRight
                | Blocked::LowerLeft
                | Blocked::Top
        )
    }
}

impl PartialOrd for Blocked {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

/// Ordered by number: the later values outrank the earlier.
impl Ord for Blocked {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        (*self as u8).cmp(&(*other as u8))
    }
}

/// Where a weapon change is (`weaponstate`): putting one away, raising the
/// next, or neither.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Change {
    #[default]
    None = 0,
    Dropping,
    Raising,
}

/// JA's hand-extend state as far as a knockdown needs it
/// (`forceHandExtend`): down until `hand_until`, then getting up; once up
/// the weapon is raised again. The Force's gestures (I26) join it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Hand {
    #[default]
    None = 0,
    Knockdown,
    /// Up again: the weapon rises (250 ms) on the next command.
    Risen,
}

/// How a knocked-down character gets up (`forceDodgeAnim`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Getup {
    /// Still lying.
    #[default]
    Down = 0,
    /// `BOTH_GETUP1`, 1 s.
    Plain,
    /// The force get-up (jump), 0.5 s.
    Force,
    /// A push's quick get-up, 0.5 s, 300 up.
    Quick,
}

/// What a character's saber (or melee weapon) is doing. Carried whole in
/// snapshots.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct SaberState {
    /// The blades are lit (a melee weapon is always ready).
    pub on: bool,
    /// Of two blades, the second is out (JA's `saberHolstered` 1): the
    /// style button toggles it; the dual sabers then fight in the fast
    /// style.
    pub second_off: bool,
    /// The style it fights in, or last fought in; `None` until it first
    /// takes up a saber or melee weapon.
    pub style: Option<Style>,
    /// A style asked for while the weapon timer ran, applied once it is out.
    pub queued: Option<Style>,
    /// The move playing.
    pub current_move: Move,
    /// What the move blocks.
    pub blocking: Block,
    /// A block or clash to react to.
    pub blocked: Blocked,
    /// Attacks since the last ready (`saberAttackChainCount`, at most
    /// `rules::saber_moves::timing::CHAIN_CAP`).
    pub chain: u8,
    /// A weapon change under way.
    pub change: Change,
    /// Knocked down and getting up.
    pub hand: Hand,
    /// When the hand state ends (sim ms).
    pub hand_until: u64,
    pub getup: Getup,
    /// The next knockdown's get-up is the quick one (`quickerGetup`, a
    /// push's).
    pub quicker: bool,
    /// In a saber lock until then (sim ms; `saberLockTime`), and the lock
    /// (rulebook 9).
    pub lock_until: u64,
    pub lock: Option<Lock>,
    /// The style button was held on the last command (it cycles on a
    /// press).
    pub cycle_held: bool,
    /// Bolts are not blocked by the body again before then (sim ms; JA's
    /// per-level cooldown, rulebook 7.5).
    pub bolt_block_until: u64,
    /// The first saber away from the hand: thrown, or knocked out of it
    /// (rulebook 10.5 to 10.7).
    pub thrown: Option<Thrown>,
    /// Who the kick playing last struck, and until when (the kick's legs
    /// timer): one hit per victim per kick (rulebook 10.2).
    pub kicked: Option<(SimId, u64)>,
    /// Out until then (sim ms) after its own last attack, at someone or
    /// not, as a fight holds it out (`move_body`'s sheathing): a swing at
    /// no one is no fight (`Fighter::combat_until`).
    pub out_until: u64,
    /// The duel modes' meters and timers (`duel`).
    pub duel: duel::Duel,
    /// The last camera turn of a body the player controls while it holds
    /// block, which targeted blocks read as its aim (`duel::aim::Turn`).
    /// Kept only while targeted blocks apply to the body.
    pub turn: duel::aim::Turn,
}

impl SaberState {
    /// Knocked down for `ms` from `now` (`G_Knockdown`: a kick's toss,
    /// `kick::DOWN_MS`, or a lost lock, `lock::LOSS_DOWN_MS`), unless down
    /// already.
    pub fn knock_down(&mut self, now: u64, ms: u64) {
        if self.hand == Hand::Knockdown {
            return;
        }
        self.hand = Hand::Knockdown;
        self.hand_until = now + ms;
        self.getup = Getup::Down;
    }

    /// Up from a knockdown at once, its weapon ready.
    pub fn stand_up(&mut self) {
        if self.hand == Hand::Knockdown {
            self.hand = Hand::None;
            self.getup = Getup::Down;
        }
    }

    /// Down or getting up (`HANDEXTEND_KNOCKDOWN`).
    pub fn floored(&self) -> bool {
        self.hand == Hand::Knockdown
    }

    /// A special plays: the Force pool does not refill (rulebook 2.12).
    pub fn in_special(&self) -> bool {
        self.current_move.special()
    }

    /// The saber flies (thrown or on its way back): the Force pool does not
    /// refill either (rulebook 10.5).
    pub fn flying(&self) -> bool {
        self.thrown.is_some_and(|thrown| thrown.flying())
    }

    /// In a saber lock at `now`.
    pub fn locked(&self, now: u64) -> bool {
        self.lock.is_some() && self.lock_until > now
    }

    pub(crate) fn encode(&self, out: &mut Writer) {
        out.u8(u8::from(self.on));
        out.u8(u8::from(self.second_off));
        out.u8(self.style.map_or(0, |style| style as u8));
        out.u8(self.queued.map_or(0, |style| style as u8));
        out.u8(self.current_move as u8);
        out.u8(self.blocking as u8);
        out.u8(self.blocked as u8);
        out.u8(self.chain);
        out.u8(self.change as u8);
        out.u8(self.hand as u8);
        out.u64(self.hand_until);
        out.u8(self.getup as u8);
        out.u8(u8::from(self.quicker));
        out.u64(self.lock_until);
        write_fixed(out, self.lock.as_ref(), &Lock::BLANK, Lock::encode);
        out.u8(u8::from(self.cycle_held));
        out.u64(self.bolt_block_until);
        write_fixed(out, self.thrown.as_ref(), &Thrown::BLANK, Thrown::encode);
        write_fixed(
            out,
            self.kicked.as_ref(),
            &(SimId(0), 0),
            |(victim, until), out| {
                out.u32(victim.0);
                out.u64(*until);
            },
        );
        out.u64(self.out_until);
        self.duel.encode(out);
        self.turn.encode(out);
    }

    pub(crate) fn decode(input: &mut Reader) -> Result<SaberState, DecodeError> {
        fn pick<T: Copy>(
            input: &mut Reader,
            what: &'static str,
            all: &[T],
        ) -> Result<T, DecodeError> {
            let at = input.at();
            let index = input.u8()?;
            all.get(usize::from(index))
                .copied()
                .ok_or(input.invalid(what, at))
        }
        fn style(input: &mut Reader, what: &'static str) -> Result<Option<Style>, DecodeError> {
            let at = input.at();
            match input.u8()? {
                0 => Ok(None),
                index => Style::from_index(index)
                    .map(Some)
                    .ok_or(input.invalid(what, at)),
            }
        }
        let flag = |input: &mut Reader, what| pick(input, what, &[false, true]);
        Ok(SaberState {
            on: flag(input, "saber on flag")?,
            second_off: flag(input, "second blade flag")?,
            style: style(input, "saber style")?,
            queued: style(input, "queued saber style")?,
            current_move: pick(input, "saber move", Move::ALL)?,
            blocking: pick(
                input,
                "saber blocking",
                &[Block::No, Block::Tight, Block::Wide],
            )?,
            blocked: pick(input, "saber blocked", &Blocked::ALL)?,
            chain: input.u8()?,
            change: pick(
                input,
                "weapon change",
                &[Change::None, Change::Dropping, Change::Raising],
            )?,
            hand: pick(
                input,
                "hand state",
                &[Hand::None, Hand::Knockdown, Hand::Risen],
            )?,
            hand_until: input.u64()?,
            getup: pick(
                input,
                "get-up",
                &[Getup::Down, Getup::Plain, Getup::Force, Getup::Quick],
            )?,
            quicker: flag(input, "quick get-up flag")?,
            lock_until: input.u64()?,
            lock: read_fixed(input, &Lock::BLANK, Lock::decode, "lock flag")?,
            cycle_held: flag(input, "style button flag")?,
            bolt_block_until: input.u64()?,
            thrown: read_fixed(input, &Thrown::BLANK, Thrown::decode, "thrown flag")?,
            kicked: read_fixed(
                input,
                &(SimId(0), 0),
                |input| Ok((SimId(input.u32()?), input.u64()?)),
                "kicked flag",
            )?,
            out_until: input.u64()?,
            duel: match input.since(crate::since::snapshot::SABER_MODES) {
                true => duel::Duel::decode(input)?,
                false => duel::Duel::FRESH,
            },
            turn: duel::aim::Turn::decode(input)?,
        })
    }
}

/// A weapon that swings with the saber move tables: a lightsaber, or a
/// sword, vibroblade or staff (C9).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Blade {
    /// A lightsaber (it lights; bolts are blocked by it in a later slice).
    pub saber: bool,
    /// Two-bladed: the staff style.
    pub double: bool,
    /// A short lightsaber, whose blade is shorter than a regular one's
    /// (`blades::Slot::length`).
    pub short: bool,
    /// Its wielder has the base item's proficiency feat (or it needs none).
    pub proficient: bool,
}

impl Blade {
    /// The blade `weapon` is, if it is one, in `sheet`'s hands: lightsabers
    /// and the melee base items; two-bladed are the double-bladed lightsaber
    /// and KOTOR's `weaponwield` 3 melee rows (quarterstaff, double-bladed
    /// sword, vibro double-blade).
    pub fn of(weapon: &Weapon, sheet: &Sheet) -> Option<Blade> {
        let (saber, double) = match weapon.delivery {
            Delivery::Saber(shape) => (true, shape == SaberShape::Staff),
            Delivery::Melee => (false, matches!(weapon.base_item, 0 | 6 | 7)),
            _ => return None,
        };
        let proficient = weapon
            .proficiency
            .is_none_or(|feat| sheet.feats.has(feat) || sheet.feats.has(feats::PROFICIENCY_ALL));
        Some(Blade {
            saber,
            double,
            short: weapon.delivery == Delivery::Saber(SaberShape::Short),
            proficient,
        })
    }
}

/// What a hand holds, as the weapon step sees it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Held {
    /// An empty left hand (an empty right hand has its fists).
    #[default]
    Nothing,
    Blade(Blade),
    /// A blaster: its cadence runs its weapon timer (`weapons::cadence`).
    Blaster(Gun),
    /// Fists or a stun baton.
    Other,
}

/// A gun in hand: the JA blaster it fires as, and whether it is held in one
/// hand (`Weapon::one_handed`). The ion, disruptor and sonic pistols fire
/// as their rifles do but are held like the blaster pistol.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Gun {
    pub blaster: Blaster,
    pub one_handed: bool,
}

/// Which of a sheet's three saves is the Reflex save (`Sheet::save`).
const REFLEX: usize = 1;

/// What a character's sheet gives its sabers (I22 C8): what its hands
/// hold, the tiers of its melee feat lines, its Force pool.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Kit {
    pub hands: [Held; 2],
    /// The right hand is empty, or holds a creature's own unarmed weapon:
    /// it fights with bare hands (`Held::Other` is a stun baton too). Only
    /// bare hands grab (`motion::Move::duel_grab`).
    pub bare: bool,
    /// Critical Strike (medium, `styles::MEDIUM_LEVELS`), Flurry (fast), Power Attack
    /// (strong), Two-Weapon Fighting (dual or staff) tiers, plus optional
    /// mod-unlocked Desann and Tavion melee feat tiers.
    pub critical: u8,
    pub flurry: u8,
    pub power: u8,
    pub two_weapon: u8,
    pub desann: u8,
    pub tavion: u8,
    /// The melee line the dual style, then the staff style, carries
    /// (`combat::picks`).
    pub picks: [Melee; 2],
    /// Jedi Defense tier: how long a parry holds.
    pub jedi_defense: u8,
    /// Force Jump tier: the staff's back-flip attack needs
    /// `rules::saber_moves::specials::BACK_FLIP_JUMP`.
    pub force_jump: u8,
    /// Dueling tier: more offence in clashes and locks with one saber and
    /// an empty off hand (C8, `styles::DUELING`).
    pub dueling: u8,
    /// The saber throw it knows (`throw::level`), if any.
    pub throw: Option<Throw>,
    pub max_fp: u16,
    /// The second bar specials are paid from (`Sheet::pool`).
    pub pool: u16,
    /// Its total character level: the most block points it can hold under
    /// the Advanced rules (`duel::standing::cap`), and who counts as a
    /// master of the blade (`rules::duel::master::LEVEL`).
    pub level: u8,
    /// Its Constitution modifier: how long it waits for block points to
    /// come back (`duel::standing::refill_wait`).
    pub constitution: i32,
    /// Its Reflex save: how long its perfect block window stays open
    /// (`duel::standing::window_ms`).
    pub reflex: i32,
}

/// A saber throw a character knows: its level, and what it costs
/// (hundredths; the `spells.2da` row's `forcepoints`, which the world
/// reads from the module, `rules::saber_throw::out::COST` without one).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Throw {
    pub level: u8,
    pub row: u16,
    pub cost: i32,
}

impl Kit {
    pub fn of(sheet: &Sheet) -> Kit {
        Self::of_with_rules(sheet, &rules::DEFAULTS)
    }

    /// [`Kit::of`] reading a live [`rules::RuleBook`].
    pub fn of_with_rules(sheet: &Sheet, book: &rules::RuleBook) -> Kit {
        let held = |hand: usize| match (hand, sheet.weapons[hand]) {
            (_, Some(weapon)) => match weapon.delivery {
                Delivery::Blaster(blaster) => Held::Blaster(Gun {
                    blaster,
                    one_handed: weapon.one_handed(),
                }),
                _ => Blade::of(&weapon, sheet).map_or(Held::Other, Held::Blade),
            },
            (0, None) => Held::Other,
            (_, None) => Held::Nothing,
        };
        Kit {
            hands: [held(0), held(1)],
            bare: sheet.weapons[0].is_none_or(|weapon| weapon.delivery == Delivery::Unarmed),
            critical: sheet.feats.count(&feats::CRITICAL_STRIKE),
            flurry: passive::best_tier(&sheet.feats, &feats::FLURRY_RANKS) as u8,
            power: sheet.feats.count(&feats::POWER_ATTACK),
            two_weapon: sheet.feats.count(&feats::TWO_WEAPON_FIGHTING),
            desann: 0,
            tavion: 0,
            picks: sheet.picks.blades(),
            jedi_defense: sheet.feats.count(&feats::JEDI_DEFENSE),
            force_jump: sheet.feats.count(&feats::FORCE_JUMP),
            dueling: sheet.feats.count(&feats::DUELING),
            throw: throw::level(&sheet.powers).map(|(level, row)| Throw {
                level,
                row,
                cost: book.saber_throw.out.cost,
            }),
            max_fp: sheet.force_points(),
            pool: sheet.pool(),
            level: sheet.level,
            constitution: sheet.modifier(crate::combat::sheet::Ability::Constitution),
            reflex: sheet.save(REFLEX),
        }
    }

    /// Applies mod-declared feat unlocks from `unlocks` onto this `Kit`,
    /// populating `desann` and `tavion` tiers from `sheet.feats`.
    pub fn with_style_unlocks(mut self, sheet: &Sheet, unlocks: &styles::StyleUnlocks) -> Kit {
        if !unlocks.is_empty() {
            self.desann = unlocks.tier_for(Style::Desann, &sheet.feats);
            self.tavion = unlocks.tier_for(Style::Tavion, &sheet.feats);
        }
        self
    }

    /// [`Kit::of_with_rules`] plus mod-declared feat unlocks.
    pub fn of_with_styles(
        sheet: &Sheet,
        book: &rules::RuleBook,
        unlocks: &styles::StyleUnlocks,
    ) -> Kit {
        Self::of_with_rules(sheet, book).with_style_unlocks(sheet, unlocks)
    }

    pub fn held(&self, hand: u8) -> Held {
        self.hands
            .get(usize::from(hand))
            .copied()
            .unwrap_or(Held::Nothing)
    }

    /// The blade in `hand`, if it holds one.
    pub fn blade(&self, hand: u8) -> Option<Blade> {
        match self.held(hand) {
            Held::Blade(blade) => Some(blade),
            _ => None,
        }
    }

    /// The lightsaber drawn with `hand`'s weapon, if any. It is that hand's
    /// own lightsaber. When that hand holds another blade, it is the other
    /// hand's lightsaber, because two blades always fight in the dual style
    /// and both are drawn and lit together (`blades::slots`). A lightsaber in
    /// the left hand beside a vibroblade in the right hums and sounds as a
    /// lightsaber (issue 1067).
    pub fn saber(&self, hand: u8) -> Option<Blade> {
        let blade = self.blade(hand)?;
        if blade.saber {
            return Some(blade);
        }
        self.blade(1 - hand.min(1)).filter(|other| other.saber)
    }

    /// The style `hand`'s blade forces: the staff for a two-bladed one, the
    /// dual style when the other hand holds a blade too; `None` for one
    /// single blade, which fights in any style it has.
    pub fn forced_style(&self, hand: u8) -> Option<Style> {
        let blade = self.blade(hand)?;
        if blade.double {
            Some(Style::Staff)
        } else if self.blade(1 - hand.min(1)).is_some() {
            Some(Style::Dual)
        } else {
            None
        }
    }

    /// The offence level of `style` with `blade` (C8; JA's saber offence
    /// for the style).
    pub fn level(&self, style: Style, blade: Blade) -> u8 {
        self.level_with_rules(style, blade, &rules::DEFAULTS)
    }

    /// [`Kit::level`] reading a live [`rules::RuleBook`].
    pub fn level_with_rules(&self, style: Style, blade: Blade, book: &rules::RuleBook) -> u8 {
        match style {
            Style::Fast => self.flurry,
            Style::Medium => match self.critical.min(3) {
                0 => u8::from(blade.proficient),
                tier => book.saber_moves.styles.medium_levels[usize::from(tier) - 1],
            },
            Style::Strong => self.power,
            Style::Desann => self.desann,
            Style::Tavion => self.tavion,
            Style::Dual | Style::Staff => self.two_weapon,
        }
    }

    /// The single-blade styles open to `blade`, in cycling order (fast,
    /// medium, strong, and any feat-unlocked desann or tavion styles); the
    /// medium style when none is (KOTOR's plain attack, at level 0).
    pub fn singles(&self, blade: Blade) -> Vec<Style> {
        let open: Vec<Style> = [
            Style::Fast,
            Style::Medium,
            Style::Strong,
            Style::Desann,
            Style::Tavion,
        ]
        .into_iter()
        .filter(|style| self.level(*style, blade) > 0)
        .collect();
        if open.is_empty() {
            vec![Style::Medium]
        } else {
            open
        }
    }

    /// The style a character takes up `hand`'s blade in: the forced one;
    /// else the one it last fought in, if the blade has it (JA keeps the
    /// style across weapon changes); else medium if it has it (KOTOR's
    /// plain attack), else its first.
    pub fn style_for(&self, hand: u8, last: Option<Style>) -> Option<Style> {
        self.forced_style(hand)
            .or_else(|| self.single_for(hand, last))
    }

    /// The single-blade style `hand`'s blade fights in alone (a staff with
    /// its second blade out too): the one it last fought in, if it has
    /// it; else medium if it has it, else its first.
    pub fn single_for(&self, hand: u8, last: Option<Style>) -> Option<Style> {
        let blade = self.blade(hand)?;
        let singles = self.singles(blade);
        Some(last.filter(|style| singles.contains(style)).unwrap_or(
            if singles.contains(&Style::Medium) {
                Style::Medium
            } else {
                singles[0]
            },
        ))
    }

    /// A single blade's style after `style` when cycling
    /// (`Cmd_SaberAttackCycle_f`): the next one up it has, wrapping to its
    /// first.
    pub fn next_single(&self, hand: u8, style: Style) -> Option<Style> {
        let blade = self.blade(hand)?;
        let singles = self.singles(blade);
        Some(
            singles
                .iter()
                .copied()
                .find(|next| *next > style)
                .unwrap_or(singles[0]),
        )
    }

    /// Two blades fighting as one in `style` (JA's secondary style): no
    /// specials but the fast lunge.
    pub fn secondary(&self, hand: u8, style: Style) -> bool {
        self.forced_style(hand)
            .is_some_and(|forced| forced != style)
    }

    /// The offence a clash or a lock counts for `style` with `blade`: the
    /// style's level, `styles::DUELING` more with Dueling and one blade
    /// alone (C8).
    pub fn offence(&self, style: Style, blade: Blade, hand: u8) -> u8 {
        self.offence_with_rules(style, blade, hand, &rules::DEFAULTS)
    }

    /// [`Kit::offence`] reading a live [`rules::RuleBook`].
    pub fn offence_with_rules(
        &self,
        style: Style,
        blade: Blade,
        hand: u8,
        book: &rules::RuleBook,
    ) -> u8 {
        let alone = self.held(1 - hand.min(1)) == Held::Nothing && !blade.double;
        let dueling = if self.dueling > 0 && alone {
            book.saber_moves.styles.dueling
        } else {
            0
        };
        self.level_with_rules(style, blade, book) + dueling
    }

    /// `weapon` as a blade swung in `style` carries it (I22 C8): the style's
    /// KOTOR melee feat attack, shaped as `specials::Special::shot` shapes a
    /// blaster's shot. Power Attack in the strong style: more damage at a
    /// cost to hit (`styles::POWER_ATTACK`); Critical Strike in the medium:
    /// a wider threat range (`styles::CRITICAL_THREAT`); Flurry in the fast:
    /// less to hit (`styles::FLURRY_PENALTY`; its extra attack is `paced`
    /// and `attack_speed`).
    /// The dual and staff styles take the line chosen for them
    /// (`combat::picks`); without the feat a style swings `weapon` as it is.
    pub fn swing(&self, style: Style, weapon: Weapon, game: Game) -> Weapon {
        self.swing_with_rules(style, weapon, game, &rules::DEFAULTS)
    }

    /// [`Kit::swing`] reading a live [`rules::RuleBook`].
    pub fn swing_with_rules(
        &self,
        style: Style,
        mut weapon: Weapon,
        game: Game,
        book: &rules::RuleBook,
    ) -> Weapon {
        let styles = &book.saber_moves.styles;
        match style {
            Style::Desann => {
                if let Some(tier) = usize::from(self.desann.min(3)).checked_sub(1) {
                    let bonus = styles.power_attack[tier];
                    weapon.damage_bonus = weapon.damage_bonus.saturating_add(bonus);
                    weapon.attack_bonus = weapon
                        .attack_bonus
                        .saturating_sub(styles.power_attack_penalty);
                }
                weapon
            }
            Style::Tavion => {
                if let Some(rank) = usize::from(self.tavion.min(3)).checked_sub(1) {
                    let penalties = match game {
                        Game::K1 => styles.flurry_penalty,
                        Game::Tsl => styles.flurry_penalty_tsl,
                    };
                    weapon.attack_bonus = weapon.attack_bonus.saturating_sub(penalties[rank]);
                }
                weapon
            }
            Style::Fast | Style::Medium | Style::Strong | Style::Dual | Style::Staff => {
                self.carry_with_rules(self.line(style), weapon, game, book)
            }
        }
    }

    /// `weapon` as a blow carrying melee feat line `line` carries it, as
    /// `swing` shapes a blade's (fists and a stun baton carry the line
    /// chosen for them, `Picks::hands`): `weapon` as it is without the feat.
    pub fn carry(&self, line: Melee, weapon: Weapon, game: Game) -> Weapon {
        self.carry_with_rules(line, weapon, game, &rules::DEFAULTS)
    }

    /// [`Kit::carry`] reading a live [`rules::RuleBook`].
    pub fn carry_with_rules(
        &self,
        line: Melee,
        mut weapon: Weapon,
        game: Game,
        book: &rules::RuleBook,
    ) -> Weapon {
        let styles = &book.saber_moves.styles;
        let tier = |held: u8| usize::from(held.min(3)).checked_sub(1);
        match line {
            Melee::Power => {
                if let Some(tier) = tier(self.power) {
                    let bonus = styles.power_attack[tier];
                    weapon.damage_bonus = weapon.damage_bonus.saturating_add(bonus);
                    weapon.attack_bonus = weapon
                        .attack_bonus
                        .saturating_sub(styles.power_attack_penalty);
                }
            }
            Melee::Critical => {
                if let Some(tier) = tier(self.critical) {
                    weapon.crit_threat = weapon
                        .crit_threat
                        .max(1)
                        .saturating_mul(tier as u8 + styles.critical_threat);
                }
            }
            Melee::Flurry => {
                if let Some(rank) = self.flurry_rank() {
                    let penalties = match game {
                        Game::K1 => styles.flurry_penalty,
                        Game::Tsl => styles.flurry_penalty_tsl,
                    };
                    let penalty = penalties[rank];
                    weapon.attack_bonus = weapon.attack_bonus.saturating_sub(penalty);
                }
            }
            Melee::None => {}
        }
        weapon
    }

    /// Flurry's rank for its penalties (0 Flurry, 1 Improved, 2 Master),
    /// or none without the feat.
    fn flurry_rank(&self) -> Option<usize> {
        usize::from(self.flurry.min(3)).checked_sub(1)
    }

    /// How much an attack in `style` lowers the attacker's Defense for the
    /// round after it (`styles::FLURRY_DEFENCE` / `FLURRY_DEFENCE_TSL`):
    /// only an attack that uses Flurry does.
    pub fn flurry_defence(&self, style: Style, game: Game) -> i8 {
        self.flurry_defence_with_rules(style, game, &rules::DEFAULTS)
    }

    /// [`Kit::flurry_defence`] reading a live [`rules::RuleBook`].
    pub fn flurry_defence_with_rules(
        &self,
        style: Style,
        game: Game,
        book: &rules::RuleBook,
    ) -> i8 {
        if style == Style::Tavion {
            let styles = &book.saber_moves.styles;
            return match usize::from(self.tavion.min(3)).checked_sub(1) {
                Some(rank) => match game {
                    Game::K1 => styles.flurry_defence[rank],
                    Game::Tsl => styles.flurry_defence_tsl[rank],
                },
                None => 0,
            };
        }
        self.line_defence_with_rules(self.line(style), game, book)
    }

    /// `flurry_defence` for a blow carrying `line`.
    pub fn line_defence(&self, line: Melee, game: Game) -> i8 {
        self.line_defence_with_rules(line, game, &rules::DEFAULTS)
    }

    /// [`Kit::line_defence`] reading a live [`rules::RuleBook`].
    pub fn line_defence_with_rules(&self, line: Melee, game: Game, book: &rules::RuleBook) -> i8 {
        let styles = &book.saber_moves.styles;
        match self.flurry_rank() {
            Some(rank) if line == Melee::Flurry => match game {
                Game::K1 => styles.flurry_defence[rank],
                Game::Tsl => styles.flurry_defence_tsl[rank],
            },
            _ => 0,
        }
    }

    /// The melee line `style`'s blows carry: a single blade's style has its
    /// own, the dual and staff styles the chosen one.
    fn line(&self, style: Style) -> Melee {
        match style {
            Style::Strong | Style::Desann => Melee::Power,
            Style::Medium => Melee::Critical,
            Style::Fast | Style::Tavion => Melee::Flurry,
            Style::Dual => self.picks[0],
            Style::Staff => self.picks[1],
        }
    }

    /// The cadence (C2) a blade's blow in `style` counts for, from the time
    /// it truly took (`sweep::Swing::begin`). Flurry never multiplies a
    /// blow (issue 481). A single blade in the fast style with Flurry deals
    /// `styles::FAST_DAMAGE` of each blow instead, a plain bonus that a
    /// critical hit multiplies like the rest. A blow that attacks faster
    /// with Flurry (`attack_speed`) counts its time that many times over, so
    /// each quicker blow still carries one attack's damage, but never more
    /// than a whole roll's (`damage::WHOLE_CADENCE_MS`), or its own cadence
    /// when that is longer (the strong style's, `whole_ms`).
    pub fn paced(&self, style: Style, cadence_ms: u32) -> u32 {
        self.paced_with_rules(style, cadence_ms, &rules::DEFAULTS)
    }

    /// [`Kit::paced`] reading a live [`rules::RuleBook`].
    pub fn paced_with_rules(&self, style: Style, cadence_ms: u32, book: &rules::RuleBook) -> u32 {
        match style {
            Style::Fast => match self.flurry_rank() {
                Some(rank) => {
                    (u64::from(cadence_ms) * u64::from(book.saber_moves.styles.fast_damage[rank])
                        / 1000) as u32
                }
                None => cadence_ms,
            },
            Style::Tavion => match usize::from(self.tavion.min(3)).checked_sub(1) {
                Some(rank) => {
                    (u64::from(cadence_ms) * u64::from(book.saber_moves.styles.fast_damage[rank])
                        / 1000) as u32
                }
                None => cadence_ms,
            },
            Style::Medium | Style::Strong | Style::Desann | Style::Dual | Style::Staff => {
                Self::sped_with_rules(cadence_ms, self.attack_speed_with_rules(style, book), book)
            }
        }
    }

    /// Whether `style`'s blows use Flurry.
    pub fn style_flurries(&self, style: Style) -> bool {
        self.flurries(self.line(style))
    }

    /// Whether a blow carrying `line` uses Flurry.
    fn flurries(&self, line: Melee) -> bool {
        line == Melee::Flurry && self.flurry > 0
    }

    /// How much faster `style`'s attacks play (thousandths): Flurry's
    /// `styles::FLURRY_SPEED` for two blades or a double-bladed one carrying
    /// it, else as they are. A single blade's fast style is quick already
    /// and deals more with each blow instead (`paced`).
    pub fn attack_speed(&self, style: Style) -> u16 {
        self.attack_speed_with_rules(style, &rules::DEFAULTS)
    }

    /// [`Kit::attack_speed`] reading a live [`rules::RuleBook`].
    pub fn attack_speed_with_rules(&self, style: Style, book: &rules::RuleBook) -> u16 {
        match style {
            Style::Dual | Style::Staff => self.line_speed_with_rules(self.line(style), book),
            Style::Fast | Style::Medium | Style::Strong | Style::Desann | Style::Tavion => 1000,
        }
    }

    /// `attack_speed` for a blow carrying `line`: fists' and a stun baton's
    /// rounds come that much sooner (`world::strikes`).
    pub fn line_speed(&self, line: Melee) -> u16 {
        self.line_speed_with_rules(line, &rules::DEFAULTS)
    }

    /// [`Kit::line_speed`] reading a live [`rules::RuleBook`].
    pub fn line_speed_with_rules(&self, line: Melee, book: &rules::RuleBook) -> u16 {
        match self.flurry_rank() {
            Some(rank) if self.flurries(line) => book.saber_moves.styles.flurry_speed[rank],
            _ => 1000,
        }
    }

    /// The longest time a blow in `style` counts for (`sweep::Swing::begin`):
    /// a whole roll's (`damage::WHOLE_CADENCE_MS`), the strong style's
    /// `styles::STRONG_TIME_MS`, as it swings about half as often.
    pub fn whole_ms(style: Option<Style>) -> u32 {
        Self::whole_ms_with_rules(style, &rules::DEFAULTS)
    }

    /// [`Kit::whole_ms`] reading a live [`rules::RuleBook`].
    pub fn whole_ms_with_rules(style: Option<Style>, book: &rules::RuleBook) -> u32 {
        let whole = damage::whole_cadence_ms(book);
        match style {
            Some(Style::Strong | Style::Desann) => {
                book.saber_moves.styles.strong_time_ms.max(whole)
            }
            Some(Style::Fast | Style::Medium | Style::Tavion | Style::Dual | Style::Staff)
            | None => whole,
        }
    }

    /// `cadence_ms` counted `speed` thousandths over, for a blow that
    /// attacks that much faster (`paced`): no more than a whole roll's
    /// cadence, or the blow's own when that is longer.
    fn sped_with_rules(cadence_ms: u32, speed: u16, book: &rules::RuleBook) -> u32 {
        if speed == 1000 {
            return cadence_ms;
        }
        let counted = u64::from(cadence_ms) * u64::from(speed) / 1000;
        (counted as u32).min(damage::whole_cadence_ms(book).max(cadence_ms))
    }

    /// The parry's defence level (JA's saber defence): Jedi Defense with a
    /// lightsaber, level 1 for a proficient melee wielder (C9).
    pub fn defence(&self, blade: Blade) -> u8 {
        if blade.saber {
            self.jedi_defense
        } else {
            u8::from(blade.proficient)
        }
    }

    /// The bar a special's cost is a percentage of (`cost`): the whole
    /// stamina bar of a character without the Force, and for a character
    /// with Force points the pool counted as at most
    /// `saber_moves.costs.force_pool_cap` points.
    pub fn charged_pool(&self) -> u16 {
        self.charged_pool_with_rules(&rules::DEFAULTS)
    }

    /// [`Kit::charged_pool`] reading a live [`rules::RuleBook`].
    pub fn charged_pool_with_rules(&self, book: &rules::RuleBook) -> u16 {
        if self.max_fp > 0 {
            self.pool.min(book.saber_moves.costs.force_pool_cap)
        } else {
            self.pool
        }
    }

    /// What a special costing `percent` of the bar costs, in hundredths
    /// (I22 C7: JA's cost as a fraction of the pool, FP or stamina, the
    /// Force pool capped by `charged_pool`); `None` without a bar, which
    /// cannot pay for any.
    pub fn cost(&self, percent: u16) -> Option<i32> {
        self.cost_with_rules(percent, &rules::DEFAULTS)
    }

    /// [`Kit::cost`] reading a live [`rules::RuleBook`].
    pub fn cost_with_rules(&self, percent: u16, book: &rules::RuleBook) -> Option<i32> {
        let pool = self.charged_pool_with_rules(book);
        (pool > 0).then(|| i32::from(pool) * i32::from(percent))
    }
}
