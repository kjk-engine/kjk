//! Blade-wielder AI pacing state carried on [`crate::combat::ai::Mind`].

use sim_core::SimId;
use sim_core::rng::SimRng;

use super::ai;
use crate::math::Vec3;
use crate::motion::HALF_WIDTH;
use crate::saber::Style;

/// How often a fencer thinks (ms).
pub const THINK_MS: u64 = ::rules::ai::tempo::THINK_MS;
/// How fast a fencer turns to face its foe.
pub const TURN_RATE: f32 = ::rules::ai::tempo::TURN_RATE;
/// Rank number of a lieutenant, one above a fencer: up to it, a parrying
/// creature does not close in.
pub const LIEUTENANT: u8 = 4;
/// How far out a blade's tip is, centre to centre (units), summed left to
/// right.
pub const TIP: f32 = ::rules::ai::blades::BLADE_LENGTH
    + ::rules::ai::blades::TIP_WIDTHS * HALF_WIDTH
    + ::rules::ai::blades::TIP_MARGIN;
/// How far ahead a fencer judges where its foe will be (ms).
pub const LEAD_MS: f32 = ::rules::ai::blades::LEAD_MS;
/// The Stamina a creature keeps after a special move it starts.
pub const SPECIAL_KEEP: i32 = ::rules::ai::duelling::SPECIAL_KEEP;
/// How close (units) to a target a creature walks instead of running.
pub const WALK_WITHIN: f32 = ::rules::ai::duelling::WALK_WITHIN;
/// How long (ms) a target moves away before a creature runs after it.
pub const BACKING_MS: u64 = ::rules::ai::duelling::BACKING_MS;

/// [`TIP`] reading a live [`::rules::RuleBook`].
#[inline]
pub fn tip_with_rules(book: &::rules::RuleBook) -> f32 {
    let blades = &book.ai.blades;
    blades.blade_length + blades.tip_widths * HALF_WIDTH + blades.tip_margin
}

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

impl Pace {
    /// What the last think started, once.
    #[inline]
    pub fn take_told(&mut self) -> Option<Told> {
        self.told.take()
    }

    /// Whether the last think asked for a Force Push, once.
    #[inline]
    pub fn take_push(&mut self) -> bool {
        std::mem::take(&mut self.push_now)
    }

    /// Whether the push taken is one against a perch, which starts its wait
    /// only once the power has started, once.
    #[inline]
    pub fn take_push_waits(&mut self) -> bool {
        std::mem::take(&mut self.push_waits)
    }

    /// Forgets what it did about a target's perch when its fight ends. A
    /// fighter that switched to its ranged weapon still switches back.
    #[inline]
    pub fn forget_perch(&mut self, now: u64) {
        if self.off_floor_since != 0 {
            self.off_floor_since = 0;
            self.floor_since = if self.swapped { now.max(1) } else { 0 };
            self.jump_tries = 0;
            self.run_up = false;
            self.hide_at = None;
        }
    }

    /// When the ready pose ends, while it is held (else 0).
    #[inline]
    pub fn windup_until(&self) -> u64 {
        if self.charge == Charge::Windup {
            self.charge_until
        } else {
            0
        }
    }

    /// The run or its ending attack is under way.
    #[inline]
    pub fn charging(&self) -> bool {
        matches!(self.charge, Charge::Run | Charge::Strike | Charge::Swing)
    }

    /// Whom the charge, or its wind-up, is at.
    #[inline]
    pub fn charging_at(&self) -> Option<SimId> {
        (self.charge != Charge::None).then(|| SimId(self.charge_foe.wrapping_sub(1)))
    }

    /// The run or its ending has gone on past its time.
    #[inline]
    pub fn charge_late(&self, now: u64) -> bool {
        self.charge > Charge::Windup && now >= self.charge_until
    }
}

/// Where a think means to go relative to its foe.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Way {
    Hold,
    Advance,
    Retreat,
}

/// What a fighter's enemy holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Arms {
    Saber { lit: bool },
    Gun { firing: bool },
    Other,
}

/// What a creature does about a fact it reads of its target or of itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Reaction {
    #[default]
    None,
    Press,
    SwingNow,
    BreakBlock,
    BackOff,
    StepAway,
    /// A boss stays where it is with its guard up while its target winds up
    /// a kata or a spin.
    Guard,
}

/// What breaks a block that has been held for long.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Breaker {
    Kick,
    Push,
    Special,
}

/// How a fighter can get at a target that stands off the walkable floor.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reach {
    /// The target stands on the floor.
    Floor,
    /// Its weapon reaches the target from the floor.
    Blade,
    /// A plain jump puts it on the target's perch.
    Jump,
    /// A Force jump puts it there.
    ForceJump,
    /// It cannot get at the target.
    Not,
}

/// What a fighter that cannot get at its target does instead.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Fallback {
    Push,
    Ranged,
    Hide,
}

/// What ends a charge.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ending {
    Lunge,
    RunningSwing,
}

/// How a creature with a melee weapon closes on a target with a blaster.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Approach {
    /// A walk with its guard up, standing while bolts come.
    WalkGuarded,
    Run,
    Charge,
}

/// What a mind knows on a think.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Sight {
    pub foe: SimId,
    /// From its blade's tip to where its enemy will be (`LEAD_MS`; units).
    pub gap: f32,
    /// Within its view (`ai.blades.view`).
    pub in_view: bool,
    /// How fast the two close (units a second), none when neither moves.
    pub closing: Option<f32>,
    pub arms: Arms,
    /// Its enemy swings, stands on the ground, moves.
    pub swinging: bool,
    pub grounded: bool,
    pub moving: bool,
    /// How squarely its enemy comes at it or faces it (a dot).
    pub coming: f32,
    /// How squarely it faces its enemy (a dot).
    pub facing: f32,
    /// Its own swing is under way.
    pub busy: bool,
    pub ally: bool,
    /// The Advanced rules' pacing applies (`SaberRules::duel`).
    pub duel: bool,
    /// Its enemy holds a ranged weapon, and moves directly away from it.
    pub ranged: bool,
    /// It turns bolts, when its enemy last fired, and whether a bolt is coming.
    pub deflects: bool,
    pub shot_at: u64,
    pub bolt_incoming: bool,
    pub receding: bool,
    /// Enemy guard and stagger state.
    pub blocking: bool,
    pub tired: bool,
    pub reeling: bool,
    pub facing_away: bool,
    pub special: bool,
    pub foe_bounced: bool,
    /// Own Stamina, tier, and lock state.
    pub own_points: i32,
    pub tier: Tier,
    pub own_lock: bool,
    pub own_ducked: bool,
    pub own_ready: bool,
    pub own_free: bool,
    pub own_kicking: bool,
    pub style: Option<Style>,
    pub kata_cost: Option<i32>,
    pub lunge_cost: i32,
    pub knows_push: bool,
    pub push_reach: f32,
    pub aware: bool,
    pub own_swinging: bool,
    pub other_charging: bool,
    pub health: f32,
    pub saber_move: u8,
    pub bounced: bool,
    pub broken: bool,
    pub parried: bool,
    pub pain_until: u64,
    pub veteran: bool,
    pub restrained: bool,
    pub older: i32,
    pub pool: u16,
    pub side_cost: i32,
    pub can_jump: bool,
    pub grenade: Option<f32>,
    pub own_running: bool,
    pub own_rolling: bool,
    pub own_drawn: bool,
    pub foe_away: f32,
    pub foe_around: f32,
    pub foe_disabled: bool,
    pub foe_hit_at: u64,
}

/// A think's dice, from a hash.
pub struct Dice {
    now: u64,
    id: SimId,
    salt: u64,
}

impl Dice {
    #[inline]
    pub fn new(now: u64, id: SimId) -> Dice {
        Dice { now, id, salt: 40 }
    }

    /// A number in [0, 1).
    #[inline]
    pub fn unit(&mut self) -> f32 {
        self.salt += 1;
        ai::dice(self.now, self.id, self.salt)
    }

    /// `low` to `high`, both in.
    #[inline]
    pub fn roll_between(&mut self, low: i64, high: i64) -> i64 {
        let span = (high - low).max(0) + 1;
        low + ((self.unit() * span as f32) as i64).min(span - 1)
    }

    /// `low` to `high` ms.
    #[inline]
    pub fn ms(&mut self, low: u64, high: u64) -> u64 {
        self.roll_between(low as i64, high as i64) as u64
    }

    #[inline]
    pub fn real_between(&mut self, low: f32, high: f32) -> f32 {
        low + self.unit() * (high - low)
    }

    /// One time in `n + 1`.
    #[inline]
    pub fn one_in(&mut self, n: i64) -> bool {
        self.roll_between(0, n) == 0
    }
}

/// A creature's tier: a boss by its tag, else Skilled with a lightsaber or at
/// least one Force power, else Ordinary. `forced` overrides all three.
#[inline]
pub fn tier(lightsaber: bool, force_powers: usize, boss_tag: bool, forced: Option<Tier>) -> Tier {
    forced.unwrap_or(if boss_tag {
        Tier::Boss
    } else if lightsaber || force_powers > 0 {
        Tier::Skilled
    } else {
        Tier::Ordinary
    })
}

/// The creature tags that are a Boss, one a line (`data/duel_bosses.txt`).
const BOSS_TAGS: &str = include_str!("../../../../data/duel_bosses.txt");

/// The creature tags that are Skilled with a melee weapon, one a line
/// (`data/duel_skilled.txt`).
const SKILLED_TAGS: &str = include_str!("../../../../data/duel_skilled.txt");

/// Whether `tag` is a line of `list`, in any case. Empty lines and lines
/// that start with `#` are not tags.
#[inline]
fn listed(list: &str, tag: &str) -> bool {
    list.lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .any(|line| line.eq_ignore_ascii_case(tag))
}

/// Whether `tag` is one of the Boss tags, in any case.
#[inline]
pub fn is_boss_tag(tag: &str) -> bool {
    listed(BOSS_TAGS, tag)
}

/// Whether `tag` is one of the tags of elite blade fighters, in any case.
#[inline]
pub fn is_skilled_tag(tag: &str) -> bool {
    listed(SKILLED_TAGS, tag)
}

/// Whether a fighter is an elite (`ai.choices.specials`): it holds a melee
/// weapon that is not a lightsaber (`melee`), and it knows the second or
/// third rank of a melee feat attack (`second_rank`) or its tag is in
/// `data/duel_skilled.txt`.
#[inline]
pub fn elite(melee: bool, second_rank: bool, tag: &str) -> bool {
    melee && (second_rank || is_skilled_tag(tag))
}

/// A fighter's tier once the elite rule and the companion rule are applied
/// to `found`. An Ordinary elite and an Ordinary companion are Skilled. A
/// tier the bench forced stays.
#[inline]
pub fn lifted_tier(found: Tier, forced: Option<Tier>, elite: bool, companion: bool) -> Tier {
    match found {
        Tier::Ordinary if forced.is_none() && (elite || companion) => Tier::Skilled,
        tier => tier,
    }
}

/// Whether a companion of `level` takes the Boss chance for special moves
/// and the Boss wait after a choice.
#[inline]
pub fn veteran(companion: bool, level: u8) -> bool {
    veteran_with_rules(companion, level, &::rules::DEFAULTS)
}

/// [`veteran`] reading a live [`::rules::RuleBook`].
#[inline]
pub fn veteran_with_rules(companion: bool, level: u8, book: &::rules::RuleBook) -> bool {
    companion && level >= book.ai.choices.specials.companion_boss_level
}

/// A creature's tier as the mind finds it.
#[inline]
pub fn found_tier(
    lightsaber: bool,
    force_powers: usize,
    (tag, in_party): (&str, bool),
    forced: Option<Tier>,
) -> Tier {
    tier(
        lightsaber,
        force_powers,
        !in_party && is_boss_tag(tag),
        forced,
    )
}

/// Returns how long a creature of `tier` waits to raise its guard against a
/// swing that began, in milliseconds.
#[inline]
pub fn guard_delay_ms(tier: Tier, rng: &mut SimRng) -> u64 {
    guard_delay_ms_with_rules(tier, rng, &::rules::DEFAULTS)
}

/// [`guard_delay_ms`] reading a live [`::rules::RuleBook`].
#[inline]
pub fn guard_delay_ms_with_rules(tier: Tier, rng: &mut SimRng, book: &::rules::RuleBook) -> u64 {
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

/// [`hit_lock_ms`] reading a live [`::rules::RuleBook`].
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

/// [`side_switch_ms`] reading a live [`::rules::RuleBook`].
#[inline]
pub fn side_switch_ms_with_rules(tier: Tier, book: &::rules::RuleBook) -> u64 {
    book.ai.duelling.tiers.side_switch_ms[tier as usize]
}

/// Returns true when a creature's guard is down due to hit lockout or swing reaction delay.
#[inline]
pub fn guard_is_down(tier: Tier, hit_ms: Option<u64>, swing: Option<(u64, u64)>) -> bool {
    guard_is_down_with_rules(tier, hit_ms, swing, &::rules::DEFAULTS)
}

/// [`guard_is_down`] reading a live [`::rules::RuleBook`].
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
