//! Lightsaber and melee data types shared below `sim`.

pub mod blades;
pub mod defence;
pub mod duel;
pub mod grace;
pub mod lock;
pub mod look;
pub mod moves;
pub mod rules;
pub mod styles;
pub mod sweep;
#[cfg(feature = "probes")]
pub mod tap;
pub mod throw;

use bevy_ecs::prelude::*;
use sim_core::SimId;

use crate::combat::damage;
use crate::combat::passive::{self, Game};
use crate::combat::picks::Melee;
use crate::combat::sheet::{Blaster, Delivery, SaberShape, Sheet, Weapon, feats};
use crate::math::Vec3;

pub use duel::{AimSide, Duel, DuelGuard, DuelTook, Turn, aim_side};
pub use lock::Lock;
pub use moves::{Block, Hold, Move, MoveData, Quad};
pub use rules::{DuelPace, Rules, SaberRules};
pub use styles::{Bound, MAX_STYLE_UNLOCKS, ModStyle, ModStyles, StyleUnlock, StyleUnlocks, Who};
pub use throw::{Flight, Thrown};

/// The tick's saber boxes (units), by holder: what bolts clip against for `fly`.
#[derive(Resource, Default, Clone)]
pub struct Blades(pub Vec<(SimId, Vec3, Vec3)>);

/// Per-style combat metadata so every subsystem reads one exhaustive table
/// rather than scattered match arms with silent defaults.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct StyleSpec {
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
    #[inline]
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
    #[inline]
    pub const fn spec(self) -> StyleSpec {
        match self {
            Style::Fast => StyleSpec {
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

    /// Whether this style is one of the single-blade styles.
    #[inline]
    pub const fn is_single(self) -> bool {
        self.spec().single
    }

    /// The share of the second blade's own attack a blow in the style
    /// carries (thousandths, `damage::Second`): the staff's and the pair's
    /// (`styles::SECOND_ATTACK`); none with one blade.
    #[inline]
    pub fn second_attack(self) -> Option<u16> {
        self.second_attack_with_rules(&::rules::DEFAULTS)
    }

    /// [`Style::second_attack`] reading a live [`rules::RuleBook`].
    #[inline]
    pub fn second_attack_with_rules(self, book: &::rules::RuleBook) -> Option<u16> {
        let second_attack = book.saber_moves.styles.second_attack;
        match self {
            Style::Staff => Some(second_attack[0]),
            Style::Dual => Some(second_attack[1]),
            Style::Fast | Style::Medium | Style::Strong | Style::Desann | Style::Tavion => None,
        }
    }

    /// Where the style's animations sit among the style groups (0..=6).
    /// Do not multiply this by 77 — use [`Style::anim_offset`] instead.
    #[inline]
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

    #[inline]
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

/// What the server told the saber happened to it this tick.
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
    pub const ALL: [Blocked; 14] = [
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

    #[inline]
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

impl Ord for Blocked {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        (*self as u8).cmp(&(*other as u8))
    }
}

/// Where a weapon change is (`weaponstate`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Change {
    #[default]
    None = 0,
    Dropping,
    Raising,
}

/// JA's hand-extend state as far as a knockdown needs it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Hand {
    #[default]
    None = 0,
    Knockdown,
    Risen,
}

/// How a knocked-down character gets up (`forceDodgeAnim`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Getup {
    #[default]
    Down = 0,
    Plain,
    Force,
    Quick,
}

/// What a character's saber (or melee weapon) is doing.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct SaberState {
    pub on: bool,
    pub second_off: bool,
    pub style: Option<Style>,
    pub queued: Option<Style>,
    pub current_move: Move,
    pub blocking: Block,
    pub blocked: Blocked,
    pub chain: u8,
    pub change: Change,
    pub hand: Hand,
    pub hand_until: u64,
    pub getup: Getup,
    pub quicker: bool,
    pub lock_until: u64,
    pub lock: Option<Lock>,
    pub cycle_held: bool,
    pub bolt_block_until: u64,
    pub thrown: Option<Thrown>,
    pub kicked: Option<(SimId, u64)>,
    pub out_until: u64,
    pub duel: Duel,
    pub turn: Turn,
}

impl SaberState {
    #[inline]
    pub fn knock_down(&mut self, now: u64, ms: u64) {
        if self.hand == Hand::Knockdown {
            return;
        }
        self.hand = Hand::Knockdown;
        self.hand_until = now.saturating_add(ms);
        self.getup = Getup::Down;
    }

    #[inline]
    pub fn stand_up(&mut self) {
        if self.hand == Hand::Knockdown {
            self.hand = Hand::None;
            self.getup = Getup::Down;
        }
    }

    #[inline]
    pub fn floored(&self) -> bool {
        self.hand == Hand::Knockdown
    }

    #[inline]
    pub fn in_special(&self) -> bool {
        self.current_move.special()
    }

    #[inline]
    pub fn flying(&self) -> bool {
        self.thrown.is_some_and(|thrown| thrown.flying())
    }

    #[inline]
    pub fn locked(&self, now: u64) -> bool {
        self.lock.is_some() && self.lock_until > now
    }
}

/// A weapon that swings with the saber move tables: a lightsaber, or a sword,
/// vibroblade or staff.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Blade {
    pub saber: bool,
    pub double: bool,
    pub short: bool,
    pub proficient: bool,
}

impl Blade {
    #[inline]
    pub fn of(weapon: &Weapon, sheet: &Sheet) -> Option<Blade> {
        let (saber, double) = match weapon.delivery {
            Delivery::Saber(shape) => (true, shape == SaberShape::Staff),
            Delivery::Melee => (
                false,
                weapon.build & crate::combat::sheet::build::DOUBLE != 0
                    || (weapon.build == 0
                        && crate::combat::sheet::TWO_HANDED_MELEE.contains(&weapon.base_item)),
            ),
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
    #[default]
    Nothing,
    Blade(Blade),
    Blaster(Gun),
    Other,
}

/// A gun in hand: the JA blaster it fires as, and whether it is held in one hand.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Gun {
    pub blaster: Blaster,
    pub one_handed: bool,
}

/// Which of a sheet's three saves is the Reflex save (`Sheet::save`).
const REFLEX: usize = 1;

/// What a character's sheet gives its sabers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Kit {
    pub hands: [Held; 2],
    pub bare: bool,
    pub critical: u8,
    pub flurry: u8,
    pub power: u8,
    pub two_weapon: u8,
    pub desann: u8,
    pub tavion: u8,
    pub unlock_mask: u64,
    pub picks: [Melee; 2],
    pub jedi_defense: u8,
    pub force_jump: u8,
    pub dueling: u8,
    pub throw: Option<Throw>,
    pub max_fp: u16,
    pub pool: u16,
    pub level: u8,
    pub constitution: i32,
    pub reflex: i32,
}

/// A saber throw a character knows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Throw {
    pub level: u8,
    pub row: u16,
    pub cost: i32,
}

impl Kit {
    #[inline]
    pub fn of(sheet: &Sheet) -> Kit {
        Self::of_with_rules(sheet, &::rules::DEFAULTS)
    }

    pub fn of_with_rules(sheet: &Sheet, book: &::rules::RuleBook) -> Kit {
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
            unlock_mask: 0,
            picks: sheet.picks.blades(),
            jedi_defense: combat_rules::deflect::jedi_defense_tier_realtime(&sheet.feats),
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

    #[inline]
    pub fn with_style_unlocks(mut self, sheet: &Sheet, unlocks: &StyleUnlocks) -> Kit {
        if !unlocks.is_empty() {
            self.desann = unlocks.tier_for(Style::Desann, &sheet.feats);
            self.tavion = unlocks.tier_for(Style::Tavion, &sheet.feats);
            self.unlock_mask = unlocks.unlock_mask_for(&sheet.feats);
        }
        self
    }

    #[inline]
    pub fn of_with_styles(sheet: &Sheet, book: &::rules::RuleBook, unlocks: &StyleUnlocks) -> Kit {
        Self::of_with_rules(sheet, book).with_style_unlocks(sheet, unlocks)
    }

    /// The throw as the wearer can use it where it stands: none when its
    /// items bar it (`barred`), else at `cost` whole Force points, where the
    /// module lists one.
    pub fn resolve_throw(&mut self, barred: bool, cost: Option<i32>) {
        if barred {
            self.throw = None;
            return;
        }
        if let Some(throw) = self.throw.as_mut()
            && let Some(cost) = cost
        {
            throw.cost = cost * 100;
        }
    }

    #[inline]
    pub fn held(&self, hand: u8) -> Held {
        self.hands
            .get(usize::from(hand))
            .copied()
            .unwrap_or(Held::Nothing)
    }

    #[inline]
    pub fn blade(&self, hand: u8) -> Option<Blade> {
        match self.held(hand) {
            Held::Blade(blade) => Some(blade),
            _ => None,
        }
    }

    #[inline]
    pub fn saber(&self, hand: u8) -> Option<Blade> {
        let blade = self.blade(hand)?;
        if blade.saber {
            return Some(blade);
        }
        self.blade(1 - hand.min(1)).filter(|other| other.saber)
    }

    #[inline]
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

    #[inline]
    pub fn level(&self, style: Style, blade: Blade) -> u8 {
        self.level_with_rules(style, blade, &::rules::DEFAULTS)
    }

    #[inline]
    pub fn level_with_rules(&self, style: Style, blade: Blade, book: &::rules::RuleBook) -> u8 {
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

    #[inline]
    pub fn style_for(&self, hand: u8, last: Option<Style>) -> Option<Style> {
        self.lit_style(hand, false, last)
    }

    /// The style the blades lit in `hand` fight in. This is the one place
    /// that decides it. A staff or a pair with both blades lit fights in
    /// its own style. A staff with its second blade off fights in a single
    /// style, the medium style when the character knows it. A pair with its
    /// second saber off fights in the fast style when the character knows
    /// it, as Jedi Academy's pair does. A single blade keeps `last` when the
    /// character knows that style.
    #[inline]
    pub fn lit_style(&self, hand: u8, second_off: bool, last: Option<Style>) -> Option<Style> {
        match self.forced_style(hand) {
            Some(Style::Dual) if second_off => self.single_for(hand, Some(Style::Fast)),
            Some(Style::Staff) if second_off => self.single_for(hand, None),
            Some(both) => Some(both),
            None => self.single_for(hand, last),
        }
    }

    #[inline]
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

    #[inline]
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

    /// Whether the blades lit in `hand` fight in Jedi Academy's secondary
    /// style. Only a pair with its second saber off does. Such a fighter
    /// makes no special attack except the fast style's lunge, but a plain
    /// swing in every direction. It still makes the kata of the style it
    /// fights in. Jedi Academy refuses the secondary style a kata, and kjk
    /// allows it by the owner's decision for issue 1286.
    ///
    /// A staff with its second blade off fights as a single lightsaber,
    /// with every move of its single style. Jedi Academy's single player
    /// takes those moves from a staff only when the staff's saber file
    /// forces a one-blade style that the staff allows nowhere else.
    /// KOTOR's double-bladed lightsabers have no saber file and allow every
    /// style.
    #[inline]
    pub fn secondary(&self, hand: u8, saber: &SaberState) -> bool {
        saber.second_off && self.forced_style(hand) == Some(Style::Dual)
    }

    #[inline]
    pub fn offence(&self, style: Style, blade: Blade, hand: u8) -> u8 {
        self.offence_with_rules(style, blade, hand, &::rules::DEFAULTS)
    }

    #[inline]
    pub fn offence_with_rules(
        &self,
        style: Style,
        blade: Blade,
        hand: u8,
        book: &::rules::RuleBook,
    ) -> u8 {
        let alone = self.held(1 - hand.min(1)) == Held::Nothing && !blade.double;
        let dueling = if self.dueling > 0 && alone {
            book.saber_moves.styles.dueling
        } else {
            0
        };
        self.level_with_rules(style, blade, book) + dueling
    }

    #[inline]
    pub fn swing(&self, style: Style, weapon: Weapon, game: Game) -> Weapon {
        self.swing_with_rules(style, weapon, game, &::rules::DEFAULTS)
    }

    #[inline]
    pub fn swing_with_rules(
        &self,
        style: Style,
        mut weapon: Weapon,
        game: Game,
        book: &::rules::RuleBook,
    ) -> Weapon {
        match style {
            Style::Desann => {
                if let Some((bonus, penalty)) =
                    combat_rules::combat_feats::power_attack_realtime_with_rules(self.desann, book)
                {
                    weapon.damage_bonus = weapon.damage_bonus.saturating_add(bonus);
                    weapon.attack_bonus = weapon.attack_bonus.saturating_sub(penalty);
                }
                weapon
            }
            Style::Tavion => {
                let penalty = combat_rules::combat_feats::flurry_attack_penalty_with_rules(
                    self.tavion,
                    game,
                    book,
                );
                weapon.attack_bonus = weapon.attack_bonus.saturating_sub(penalty);
                weapon
            }
            Style::Fast | Style::Medium | Style::Strong | Style::Dual | Style::Staff => {
                self.carry_with_rules(self.line(style), weapon, game, book)
            }
        }
    }

    #[inline]
    pub fn carry(&self, line: Melee, weapon: Weapon, game: Game) -> Weapon {
        self.carry_with_rules(line, weapon, game, &::rules::DEFAULTS)
    }

    #[inline]
    pub fn carry_with_rules(
        &self,
        line: Melee,
        mut weapon: Weapon,
        game: Game,
        book: &::rules::RuleBook,
    ) -> Weapon {
        match line {
            Melee::Power => {
                if let Some((bonus, penalty)) =
                    combat_rules::combat_feats::power_attack_realtime_with_rules(self.power, book)
                {
                    weapon.damage_bonus = weapon.damage_bonus.saturating_add(bonus);
                    weapon.attack_bonus = weapon.attack_bonus.saturating_sub(penalty);
                }
            }
            Melee::Critical => {
                weapon.crit_threat =
                    combat_rules::combat_feats::critical_strike_threat_realtime_with_rules(
                        weapon.crit_threat,
                        self.critical,
                        book,
                    );
            }
            Melee::Flurry => {
                let penalty = combat_rules::combat_feats::flurry_attack_penalty_with_rules(
                    self.flurry,
                    game,
                    book,
                );
                weapon.attack_bonus = weapon.attack_bonus.saturating_sub(penalty);
            }
            Melee::None => {}
        }
        weapon
    }

    #[inline]
    fn flurry_rank(&self) -> Option<usize> {
        usize::from(self.flurry.min(3)).checked_sub(1)
    }

    #[inline]
    pub fn flurry_defence(&self, style: Style, game: Game) -> i8 {
        self.flurry_defence_with_rules(style, game, &::rules::DEFAULTS)
    }

    #[inline]
    pub fn flurry_defence_with_rules(
        &self,
        style: Style,
        game: Game,
        book: &::rules::RuleBook,
    ) -> i8 {
        if style == Style::Tavion {
            return combat_rules::combat_feats::flurry_defence_penalty_with_rules(
                self.tavion,
                game,
                book,
            );
        }
        self.line_defence_with_rules(self.line(style), game, book)
    }

    #[inline]
    pub fn line_defence(&self, line: Melee, game: Game) -> i8 {
        self.line_defence_with_rules(line, game, &::rules::DEFAULTS)
    }

    #[inline]
    pub fn line_defence_with_rules(&self, line: Melee, game: Game, book: &::rules::RuleBook) -> i8 {
        if line == Melee::Flurry {
            combat_rules::combat_feats::flurry_defence_penalty_with_rules(self.flurry, game, book)
        } else {
            0
        }
    }

    #[inline]
    fn line(&self, style: Style) -> Melee {
        match style {
            Style::Strong | Style::Desann => Melee::Power,
            Style::Medium => Melee::Critical,
            Style::Fast | Style::Tavion => Melee::Flurry,
            Style::Dual => self.picks[0],
            Style::Staff => self.picks[1],
        }
    }

    #[inline]
    pub fn paced(&self, style: Style, cadence_ms: u32) -> u32 {
        self.paced_with_rules(style, cadence_ms, &::rules::DEFAULTS)
    }

    #[inline]
    pub fn paced_with_rules(&self, style: Style, cadence_ms: u32, book: &::rules::RuleBook) -> u32 {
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
            Style::Strong | Style::Desann => {
                (u64::from(cadence_ms) * u64::from(book.saber_moves.styles.strong_damage) / 1000)
                    as u32
            }
            Style::Medium | Style::Dual | Style::Staff => {
                Self::sped_with_rules(cadence_ms, self.attack_speed_with_rules(style, book), book)
            }
        }
    }

    #[inline]
    pub fn style_flurries(&self, style: Style) -> bool {
        self.flurries(self.line(style))
    }

    #[inline]
    fn flurries(&self, line: Melee) -> bool {
        line == Melee::Flurry && self.flurry > 0
    }

    #[inline]
    pub fn attack_speed(&self, style: Style) -> u16 {
        self.attack_speed_with_rules(style, &::rules::DEFAULTS)
    }

    #[inline]
    pub fn attack_speed_with_rules(&self, style: Style, book: &::rules::RuleBook) -> u16 {
        match style {
            Style::Dual | Style::Staff => self.line_speed_with_rules(self.line(style), book),
            Style::Fast | Style::Medium | Style::Strong | Style::Desann | Style::Tavion => 1000,
        }
    }

    #[inline]
    pub fn line_speed(&self, line: Melee) -> u16 {
        self.line_speed_with_rules(line, &::rules::DEFAULTS)
    }

    #[inline]
    pub fn line_speed_with_rules(&self, line: Melee, book: &::rules::RuleBook) -> u16 {
        match self.flurry_rank() {
            Some(rank) if self.flurries(line) => book.saber_moves.styles.flurry_speed[rank],
            _ => 1000,
        }
    }

    #[inline]
    pub fn whole_ms(style: Option<Style>) -> u32 {
        Self::whole_ms_with_rules(style, &::rules::DEFAULTS)
    }

    #[inline]
    pub fn whole_ms_with_rules(style: Option<Style>, book: &::rules::RuleBook) -> u32 {
        let whole = damage::whole_cadence_ms(book);
        match style {
            Some(Style::Strong | Style::Desann) => {
                book.saber_moves.styles.strong_time_ms.max(whole)
            }
            Some(Style::Fast | Style::Medium | Style::Tavion | Style::Dual | Style::Staff)
            | None => whole,
        }
    }

    #[inline]
    fn sped_with_rules(cadence_ms: u32, speed: u16, book: &::rules::RuleBook) -> u32 {
        if speed == 1000 {
            return cadence_ms;
        }
        let counted = u64::from(cadence_ms) * u64::from(speed) / 1000;
        (counted as u32).min(damage::whole_cadence_ms(book).max(cadence_ms))
    }

    #[inline]
    pub fn defence(&self, blade: Blade) -> u8 {
        if blade.saber {
            self.jedi_defense
        } else {
            u8::from(blade.proficient)
        }
    }

    #[inline]
    pub fn charged_pool(&self) -> u16 {
        self.charged_pool_with_rules(&::rules::DEFAULTS)
    }

    #[inline]
    pub fn charged_pool_with_rules(&self, book: &::rules::RuleBook) -> u16 {
        if self.max_fp > 0 {
            self.pool.min(book.saber_moves.costs.force_pool_cap)
        } else {
            self.pool
        }
    }

    #[inline]
    pub fn cost(&self, percent: u16) -> Option<i32> {
        self.cost_with_rules(percent, &::rules::DEFAULTS)
    }

    #[inline]
    pub fn cost_with_rules(&self, percent: u16, book: &::rules::RuleBook) -> Option<i32> {
        let pool = self.charged_pool_with_rules(book);
        (pool > 0).then(|| i32::from(pool) * i32::from(percent))
    }
}

/// Details of a creature melee strike checked against a blade guard.
#[derive(Debug, Clone, Copy)]
pub struct StrikeBlow {
    pub from: Vec3,
    pub at: Vec3,
    pub stronger: i32,
    pub critical: bool,
    pub chance: i64,
}

/// Returns whether a fighter's held block is parrying an ordinary blow.
#[inline]
pub fn parries_held(f: &crate::combat::Fighter) -> bool {
    f.saber.duel.block_held && f.saber.current_move.parry()
}

/// Returns whether `torso` is `base` or its counterpart in another style group.
#[inline]
pub fn attack_anim(torso: crate::motion::Anim, base: crate::motion::Anim) -> bool {
    let delta = i32::from(base.index()) - i32::from(crate::motion::Anim::BOTH_A1_T__B_.index());
    Style::ALL
        .into_iter()
        .any(|style| torso == style.anim_base().offset(delta))
}
