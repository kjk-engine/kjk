//! Lightsaber and melee data types shared below `sim`.

pub mod moves;
pub mod rules;

pub use moves::{Block, Hold, Move, MoveData, Quad};
pub use rules::{DuelPace, Rules, SaberRules};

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
