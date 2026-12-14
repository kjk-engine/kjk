//! Blade-wielder AI pacing state carried on [`crate::combat::ai::Mind`].

use crate::math::Vec3;
use crate::saber::Style;

/// What a creature with a melee weapon can start, by who it is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Tier {
    #[default]
    Ordinary,
    Skilled,
    Boss,
}

impl Tier {
    pub const ALL: [Tier; 3] = [Tier::Ordinary, Tier::Skilled, Tier::Boss];

    /// The tier a lower case name says.
    pub fn named(name: &str) -> Option<Tier> {
        Tier::ALL
            .into_iter()
            .find(|tier| format!("{tier:?}").eq_ignore_ascii_case(name))
    }
}

/// Why a fighter starts a special move, as the choice log writes it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SpecialWhy {
    Disabled,
    Staggered,
    Tired,
    Swinging,
    BlocksStill,
    Coming,
    BreaksBlock,
}

impl SpecialWhy {
    pub fn text(self) -> &'static str {
        match self {
            SpecialWhy::Disabled => "the target is stunned or knocked down",
            SpecialWhy::Staggered => "the target is staggered",
            SpecialWhy::Tired => "the target is tired",
            SpecialWhy::Swinging => "the target is in the middle of its own swing",
            SpecialWhy::BlocksStill => "the target holds its block and stands still",
            SpecialWhy::Coming => "the target stands still or comes at the fighter",
            SpecialWhy::BreaksBlock => "the target has held its block for long",
        }
    }
}

/// Why a fighter starts no special move at its target.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Skip {
    Leaving,
    Circling,
    NoReason,
}

impl Skip {
    pub fn text(self) -> &'static str {
        match self {
            Skip::Leaving => "the target moves away",
            Skip::Circling => "the target circles the fighter",
            Skip::NoReason => "no reason holds",
        }
    }
}

/// What a fighter gets out of the way of.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Danger {
    Grenade,
    Kata,
    Tired,
}

impl Danger {
    pub fn text(self) -> &'static str {
        match self {
            Danger::Grenade => "a grenade landed near",
            Danger::Kata => "the target winds up a kata or a spin",
            Danger::Tired => "the fighter is tired and backs off",
        }
    }
}

/// How a fighter gets out of danger.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Escape {
    Roll,
    Cartwheel,
}

/// An escape a pace is currently pressing the keys for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ActiveEscape {
    pub kind: Escape,
    pub side: i8,
    pub since: u64,
}

/// A special move a boss starts by the keys a player presses for it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Special {
    Lunge,
    Kata,
    FlipSlash,
    Leap,
    JumpAttack,
    Spin,
}

impl Special {
    pub const ALL: [Special; 6] = [
        Special::Lunge,
        Special::Kata,
        Special::FlipSlash,
        Special::Leap,
        Special::JumpAttack,
        Special::Spin,
    ];

    pub fn named(name: &str) -> Option<Special> {
        let names = ["lunge", "kata", "flip_slash", "leap", "jump_attack", "spin"];
        let at = names.iter().position(|&known| known == name)?;
        Some(Special::ALL[at])
    }

    pub fn mark(self) -> u8 {
        Special::ALL
            .iter()
            .position(|&s| s == self)
            .map_or(0, |at| at as u8 + 1)
    }

    pub fn of_mark(mark: u8) -> Option<Special> {
        usize::from(mark)
            .checked_sub(1)
            .and_then(|at| Special::ALL.get(at))
            .copied()
    }

    pub fn long_for(self, style: Option<Style>) -> bool {
        self.long_for_with_rules(style, &rules::DEFAULTS)
    }

    pub fn long_for_with_rules(self, style: Option<Style>, book: &rules::RuleBook) -> bool {
        let specials = &book.ai.choices.specials;
        let ms = match self {
            Special::Lunge => specials.length_ms[0],
            Special::Kata => specials.length_ms[1],
            Special::FlipSlash => specials.length_ms[2],
            Special::Leap => specials.length_ms[3],
            Special::JumpAttack if style == Some(Style::Dual) => specials.dual_jump_attack_ms,
            Special::JumpAttack => specials.length_ms[4],
            Special::Spin => specials.length_ms[5],
        };
        ms >= specials.long_from_ms
    }

    pub fn long(self) -> bool {
        self.long_for_with_rules(None, &rules::DEFAULTS)
    }
}

/// What a think started, for the choice log.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Told {
    Special(Special, SpecialWhy),
    Skipped(Skip),
    Escape(Escape, i8, Danger),
}

/// How far a charge has come.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Default)]
pub enum Charge {
    #[default]
    None,
    Windup,
    Run,
    Strike,
    Swing,
}

impl Charge {
    pub const ALL: [Charge; 5] = [
        Charge::None,
        Charge::Windup,
        Charge::Run,
        Charge::Strike,
        Charge::Swing,
    ];
}

/// The keys a think leaves held.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Keys {
    pub forward: i8,
    pub right: i8,
    pub walk: bool,
    pub attack: bool,
    pub up: i8,
    pub alt: bool,
    pub kick: bool,
}

/// Rank number of a fencer in Jedi Academy blade pacing.
pub const FENCER: u8 = 3;

/// Blade pacing rank configured in the rulebook.
pub const RANK: u8 = ::rules::ai::blades::RANK;

/// A blade wielder's pacing timers and aggression.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Pace {
    pub keys: Keys,
    pub hunting: bool,
    pub aggression: i8,
    pub weighed: u32,
    pub rise_due: u64,
    pub circle_left_until: u64,
    pub circle_right_until: u64,
    pub circle_pause_until: u64,
    pub walk_until: u64,
    pub holds: [u64; 6],
    pub again: [u64; 4],
    pub guard_until: u64,
    pub guard_review_until: u64,
    pub seen_move: u8,
    pub seen_pain: u64,
    pub receding_since: u64,
    pub receding_last: u64,
    pub last_look: u64,
    pub sidestep_until: u64,
    pub sidestep_side: i8,
    pub decided_until: u64,
    pub decided_way: i8,
    pub block_since: u64,
    pub kick_tries: u8,
    pub kick_last: u64,
    pub kick_wait: u64,
    pub lock_won_at: u64,
    pub locked: bool,
    pub backing_off: bool,
    pub rested: bool,
    pub charge: Charge,
    pub charge_until: u64,
    pub charge_foe: u32,
    pub charge_lunge: bool,
    pub again_at: u64,
    pub forced: Option<Tier>,
    pub tier: Tier,
    pub chain_limit: u8,
    pub rest_until: u64,
    pub swung: bool,
    pub special: u8,
    pub special_since: u64,
    pub last_special: u8,
    pub special_after: u64,
    pub power_at: u64,
    pub push_then_charge: bool,
    pub push_now: bool,
    pub push_waits: bool,
    pub off_floor_since: u64,
    pub floor_since: u64,
    pub jump_tries: u8,
    pub jump_at: u64,
    pub run_up: bool,
    pub hide_at: Option<Vec3>,
    pub look_at: u64,
    pub swapped: bool,
    pub escape: Option<ActiveEscape>,
    pub escape_after: u64,
    pub told: Option<Told>,
    pub swing_began: bool,
    pub drift: [f32; 2],
    pub special_began: u64,
}

/// Returns how long a creature of `tier` waits to raise its guard against a
/// swing that began, in milliseconds.
#[inline]
pub fn guard_delay_ms(tier: Tier, rng: &mut sim_core::SimRng) -> u64 {
    guard_delay_ms_with_rules(tier, rng, &::rules::DEFAULTS)
}

/// [`guard_delay_ms`] reading a live [`rules::RuleBook`].
#[inline]
pub fn guard_delay_ms_with_rules(
    tier: Tier,
    rng: &mut sim_core::SimRng,
    book: &::rules::RuleBook,
) -> u64 {
    let guard_delay = &book.ai.duelling.tiers.guard_delay_ms;
    let [low, high] = match tier {
        Tier::Ordinary => guard_delay.ordinary,
        Tier::Skilled => guard_delay.skilled,
        Tier::Boss => {
            let usual = guard_delay.boss;
            let quick = rng.below(book.ai.duelling.tiers.boss_quick_one_in as u32) == 0;
            return if quick { usual / 2 } else { usual };
        }
    };
    low + u64::from(rng.below((high - low + 1) as u32))
}

/// Returns how long a creature of `tier` cannot block after taking a hit (ms).
#[inline]
pub fn hit_lock_ms(tier: Tier) -> u64 {
    hit_lock_ms_with_rules(tier, &::rules::DEFAULTS)
}

/// [`hit_lock_ms`] reading a live [`rules::RuleBook`].
#[inline]
pub fn hit_lock_ms_with_rules(tier: Tier, book: &::rules::RuleBook) -> u64 {
    book.ai.duelling.tiers.hit_lock_ms[tier as usize]
}

/// Returns extra guard delay in milliseconds when a creature of `tier` faces a
/// follow-up swing from a different side within `switch_window_ms`.
#[inline]
pub fn side_switch_ms(tier: Tier) -> u64 {
    side_switch_ms_with_rules(tier, &::rules::DEFAULTS)
}

/// [`side_switch_ms`] reading a live [`rules::RuleBook`].
#[inline]
pub fn side_switch_ms_with_rules(tier: Tier, book: &::rules::RuleBook) -> u64 {
    book.ai.duelling.tiers.side_switch_ms[tier as usize]
}

/// Returns true when a creature's guard is down due to hit lockout or swing reaction delay.
#[inline]
pub fn guard_is_down(tier: Tier, hit_ms: Option<u64>, swing: Option<(u64, u64)>) -> bool {
    guard_is_down_with_rules(tier, hit_ms, swing, &::rules::DEFAULTS)
}

/// [`guard_is_down`] reading a live [`rules::RuleBook`].
#[inline]
pub fn guard_is_down_with_rules(
    tier: Tier,
    hit_ms: Option<u64>,
    swing: Option<(u64, u64)>,
    book: &::rules::RuleBook,
) -> bool {
    hit_ms.is_some_and(|ms| ms < hit_lock_ms_with_rules(tier, book))
        || swing.is_some_and(|(ms, delay)| ms < delay)
}
