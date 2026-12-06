//! How the combat AI chooses a Force power, an item or a grenade of its own
//! (`ai.choices`). Each option a character can use now is scored from 0 to
//! 1 against what the character sees. The best option that passes the
//! threshold is used. The AI also chooses its feat line, the saber style of
//! a single blade, by the reasons in `feat_line` (`ai.choices.feats`). This
//! module is pure. The caller gathers the facts and passes `pick` in. The
//! same inputs always lead to the same choice.

use std::collections::{BTreeMap, BTreeSet};

use crate::combat::bar::FeatLine;
use crate::combat::pace::Tier;
use crate::combat::saber::Style;
pub use crate::combat::spells::Kind;
use crate::combat::spells::kind_of_row;

/// One thing a character can use now, by its `spells.2da` row.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Choice {
    Power(u16),
    Item(u16),
    Grenade(u16),
}

/// A choice with the facts the scoring reads about it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Option_ {
    pub choice: Choice,
    pub kind: Kind,
    /// The choice works only on droids.
    pub droids_only: bool,
    /// The choice's effect is already running on the character it would
    /// strengthen.
    pub running: bool,
    /// The choice damages its target and heals the caster
    /// (`heals_caster`).
    pub heals_caster: bool,
}

/// Whether power `row` is used on enemies: it disables or damages
/// (`kind_of_with_rules`). A first-party row is known by its number. A
/// mod's own row (`rules::rows::spells::K2_ROWS` or past it) is read from
/// its `spells.2da` facts (`facts`). Other rows are not read from their
/// facts, as before mods had rows of their own.
pub fn used_on_foes(row: u16, facts: Option<SpellFacts>, book: &rules::RuleBook) -> bool {
    let facts = facts.filter(|_| row >= rules::rows::spells::K2_ROWS);
    let kind = kind_of_with_rules(row, facts, book).map(|(kind, _)| kind);
    matches!(kind, Some(Kind::Disable | Kind::Damage | Kind::AreaDamage))
}

/// Whether power `row` damages its target and heals the caster. Drain Life
/// and Death Field do so by their impact scripts. A mod's row of the drain
/// shape (`shapes`) with no impact script (`scripted` is false) does so by
/// the engine's own drain, which heals the caster by what it drains.
pub fn heals_caster(row: u16, shapes: &crate::combat::force::Shapes, scripted: bool) -> bool {
    use crate::combat::force::Power;
    use crate::combat::spells::{FORCE_POWER_DEATH_FIELD, FORCE_POWER_DRAIN_LIFE};
    let own_drain = matches!(shapes.of_mod_row(row), Some((Power::Drain, _))) && !scripted;
    matches!(row, FORCE_POWER_DRAIN_LIFE | FORCE_POWER_DEATH_FIELD) || own_drain
}

/// What the character sees of its target.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Target {
    /// The target stands inside the reach of the character's weapon.
    pub in_reach: bool,
    /// The target is stunned, knocked down or slowed.
    pub disabled: bool,
    pub staggered: bool,
    pub droid: bool,
    /// Other hostiles within the blast radius of the target.
    pub hostiles_near: u8,
    /// The character's allies within the blast radius of the target.
    pub allies_near: u8,
}

/// What the character sees of the fight.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Scene {
    pub now: u64,
    /// The time since the character became aware of a foe.
    pub fight_ms: u64,
    pub intense: bool,
    pub companion: bool,
    /// The character's hit points as a part of its maximum, from 0 to 1.
    pub own_health: f32,
    /// The lowest hit points among the character and its allies, as a part
    /// of each one's maximum, from 0 to 1.
    pub lowest_ally_health: f32,
    /// The character itself is a droid.
    pub own_droid: bool,
    /// The character itself fights in melee. It holds a lightsaber, a
    /// sword, a vibroblade or a stun baton, or it has empty hands.
    pub own_blade: bool,
    /// What the hostiles in the fight fight with.
    pub foes: Foes,
    /// A buff whose reason is an intense fight runs on the character. It
    /// may be the character's own or another character's.
    pub intense_buff: bool,
    pub target: Option<Target>,
}

/// What the living hostiles in the character's fight fight with. The
/// reasons of the buffs read these facts (`fits`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Foes {
    /// A hostile holds a weapon that deals a damage type Energy Resistance
    /// resists, such as a blaster or a lightsaber, or it knows a lightning
    /// power. Damage that a property of the weapon adds counts too.
    pub energy: bool,
    /// A hostile is a beast, or it holds a weapon that deals bludgeoning,
    /// piercing or slashing damage. A vibroblade and empty hands count.
    pub physical: bool,
    /// A hostile knows a Force power that it uses on its foes.
    pub force: bool,
}

/// Why a buff may be worth casting (`ai.choices.reasons`). A buff is used
/// only while its reason is true (`fits`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reason {
    /// A hostile deals energy damage (`Foes::energy`).
    Energy,
    /// A hostile deals physical damage (`Foes::physical`).
    Physical,
    /// A hostile uses Force powers on its foes (`Foes::force`).
    ForceUsers,
    /// The fight is intense for the party.
    Intense,
    /// The character itself fights in melee.
    Blade,
    /// Every other buff, a mod's too.
    Always,
}

/// The rulebook's rows of each reason (`ai.choices.reasons`). A buff in no
/// list has the reason `Always`.
pub const ROWS_BY_REASON: [(Reason, &[u16]); 5] = [
    (Reason::Energy, &rules::ai::choices::reasons::ENERGY),
    (Reason::Physical, &rules::ai::choices::reasons::PHYSICAL),
    (
        Reason::ForceUsers,
        &rules::ai::choices::reasons::FORCE_USERS,
    ),
    (Reason::Intense, &rules::ai::choices::reasons::INTENSE),
    (Reason::Blade, &rules::ai::choices::reasons::BLADE),
];

/// The reason of the buff `choice`. An item, a grenade and a power that no
/// list names have the reason `Always`.
pub fn reason_of(choice: Choice) -> Reason {
    reason_of_with_rules(choice, &rules::DEFAULTS)
}

/// [`reason_of`] reading a live [`rules::RuleBook`].
pub fn reason_of_with_rules(choice: Choice, book: &rules::RuleBook) -> Reason {
    let Choice::Power(row) = choice else {
        return Reason::Always;
    };
    let reasons = &book.ai.choices.reasons;
    let table: [(Reason, &[u16]); 5] = [
        (Reason::Energy, &reasons.energy),
        (Reason::Physical, &reasons.physical),
        (Reason::ForceUsers, &reasons.force_users),
        (Reason::Intense, &reasons.intense),
        (Reason::Blade, &reasons.blade),
    ];
    table
        .iter()
        .find(|(_, rows)| rows.contains(&row))
        .map_or(Reason::Always, |(reason, _)| *reason)
}

/// Whether `reason` is true in `scene`.
pub fn fits(reason: Reason, scene: &Scene) -> bool {
    match reason {
        Reason::Energy => scene.foes.energy,
        Reason::Physical => scene.foes.physical,
        Reason::ForceUsers => scene.foes.force,
        Reason::Intense => scene.intense,
        Reason::Blade => scene.own_blade,
        Reason::Always => true,
    }
}

/// Whether a buff with `reason` may be used at `scene`'s moment of the
/// fight. Plain buffs (`Reason::Always`: Force Aura, stims, energy shields,
/// and unlisted friendly powers) are used in the first
/// `ai.choices.opening_ms` (15000 ms) of a fight. Tactical buffs that answer a
/// specific threat (`Energy`, `Physical`, `ForceUsers`, `Blade`) may be used
/// at any time while their reason holds. Intense-fight buffs (`Reason::Intense`)
/// are used only while no buff of that reason runs on the character, so the
/// character keeps one up at a time and does not spend Force points stacking
/// a second one.
fn in_time_with_rules(reason: Reason, scene: &Scene, book: &rules::RuleBook) -> bool {
    match reason {
        Reason::Energy | Reason::Physical | Reason::ForceUsers | Reason::Blade => true,
        Reason::Intense => !scene.intense_buff,
        Reason::Always => scene.fight_ms < book.ai.choices.opening_ms,
    }
}

/// What `spells.2da` says about a row (`Talent::hostile` and
/// `Talent::category`), used to classify unlisted mod powers (`kind_of`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SpellFacts {
    pub hostile: bool,
    pub category: u16,
}

/// `spells.2da` `category` bits used to classify unlisted mod powers.
const CAT_AREA: u16 = 0x2000;
const CAT_DAMAGE: u16 = 0x0100;
const CAT_DISABLE: u16 = 0x0200;
const CAT_HEAL: u16 = 0x0400;
const CAT_DEBUFF: u16 = 0x0010;

/// The kind of `row`, and whether the row works only on droids. The
/// rulebook's table decides when it lists the row. A row of the games' own
/// that the engine names (`spells::NAMED`) and the table does not list has
/// no kind, so it is never a choice. Affect Mind, Dominate Mind and Force
/// Sight are such rows. So is a row of the games' own that the engine does
/// not name and the rulebook lists as never chosen (`ai.choices.kinds.never`),
/// such as Force Camouflage and Breath Control. Any other row comes from a
/// mod and is classified from `facts` (`spells.2da` `hostilesetting` and
/// `category`): friendly heals become `Heal`, other friendly powers become
/// `Buff`, hostile area-damage rows become `AreaDamage`, pure hostile
/// disables/debuffs become `Disable`, and all other hostile rows become
/// `Damage`. `facts` is `None` when there are no talent facts for the row,
/// and then the row has no kind.
pub fn kind_of(row: u16, facts: Option<SpellFacts>) -> Option<(Kind, bool)> {
    kind_of_with_rules(row, facts, &rules::DEFAULTS)
}

/// [`kind_of`] reading a live [`rules::RuleBook`].
pub fn kind_of_with_rules(
    row: u16,
    facts: Option<SpellFacts>,
    book: &rules::RuleBook,
) -> Option<(Kind, bool)> {
    use crate::combat::spells::NAMED;
    kind_of_row(row).or_else(|| {
        let named = NAMED.iter().any(|&(_, named)| named == row);
        if named || book.ai.choices.kinds.never.contains(&row) {
            return None;
        }
        facts.map(|SpellFacts { hostile, category }| {
            let kind = if !hostile {
                if category & CAT_HEAL != 0 {
                    Kind::Heal
                } else {
                    Kind::Buff
                }
            } else if category & CAT_AREA != 0 && category & CAT_DAMAGE != 0 {
                Kind::AreaDamage
            } else if (category & CAT_DISABLE != 0 || category & CAT_DEBUFF != 0)
                && category & CAT_DAMAGE == 0
            {
                Kind::Disable
            } else {
                Kind::Damage
            };
            (kind, false)
        })
    })
}

/// Why a choice scored above zero (`score_with_why`), as the choice log
/// writes it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChoiceWhy {
    FallenAlly,
    OwnHealth,
    AllyHealth,
    Buff(Reason),
    Disable,
    Cluster,
    Staggered,
    OutOfReach,
    InReach,
}

/// How good `option` is now, from 0 to 1, and why. A score of 0 means the
/// character has no reason to use it.
pub fn score(option: &Option_, scene: &Scene) -> f32 {
    score_with_rules(option, scene, &rules::DEFAULTS)
}

/// [`score`] reading a live [`rules::RuleBook`].
pub fn score_with_rules(option: &Option_, scene: &Scene, book: &rules::RuleBook) -> f32 {
    score_with_why_with_rules(option, scene, book).map_or(0.0, |(score, _)| score)
}

/// How good `option` is now (above 0), and why. `None` when the character
/// has no reason to use it.
pub fn score_with_why(option: &Option_, scene: &Scene) -> Option<(f32, ChoiceWhy)> {
    score_with_why_with_rules(option, scene, &rules::DEFAULTS)
}

/// [`score_with_why`] reading a live [`rules::RuleBook`].
pub fn score_with_why_with_rules(
    option: &Option_,
    scene: &Scene,
    book: &rules::RuleBook,
) -> Option<(f32, ChoiceWhy)> {
    let choices = &book.ai.choices;
    let scores = &book.ai.choices.scores;
    let item = matches!(option.choice, Choice::Item(_));
    // A companion uses no medpac, stim or shield of its own choice. It uses
    // a medpac only when its own combat script picks one.
    if item && scene.companion {
        return None;
    }
    // An option that cannot work now (`refusal`) scores nothing.
    if refusal(option, scene).is_some() {
        return None;
    }
    match option.kind {
        // Revitalize is offered only when a party member has fallen. A
        // fallen character has no hit points left.
        Kind::Heal if raises_the_fallen(option.choice) => {
            let score = heal_score_with_rules(0.0, book);
            (score > 0.0).then_some((score, ChoiceWhy::FallenAlly))
        }
        Kind::Heal => {
            // An item heals its user, and a power heals the most hurt ally.
            let (health, why) = if item {
                (scene.own_health, ChoiceWhy::OwnHealth)
            } else {
                (scene.lowest_ally_health, ChoiceWhy::AllyHealth)
            };
            let score = heal_score_with_rules(health, book);
            (score > 0.0).then_some((score, why))
        }
        Kind::Buff => {
            let reason = reason_of_with_rules(option.choice, book);
            if in_time_with_rules(reason, scene, book) && fits(reason, scene) {
                let score = if reason == Reason::Always {
                    scores.plain_buff
                } else {
                    scores.counter_buff
                };
                Some((score, ChoiceWhy::Buff(reason)))
            } else {
                None
            }
        }
        Kind::Disable | Kind::Damage | Kind::AreaDamage => {
            let target = scene.target.as_ref()?;
            // Force Pull is a melee gap-closer: used only by a melee fighter
            // on a standing target outside weapon reach.
            if option.choice == Choice::Power(crate::combat::force::PULL) {
                return (scene.own_blade && !target.in_reach && !target.disabled)
                    .then_some((scores.far_damage, ChoiceWhy::OutOfReach));
            }
            let enemies = u32::from(target.hostiles_near) + 1;
            let cluster_score = if enemies > choices.cluster_targets {
                scores.cluster_large
            } else {
                scores.cluster
            };
            let single_damage = || {
                if target.staggered {
                    Some((scores.stagger_damage, ChoiceWhy::Staggered))
                } else if !target.in_reach {
                    Some((scores.far_damage, ChoiceWhy::OutOfReach))
                } else {
                    Some((scores.melee_damage, ChoiceWhy::InReach))
                }
            };
            if matches!(option.choice, Choice::Grenade(_)) {
                return worth_a_grenade_with_rules(scene, target, book)
                    .then_some((cluster_score, ChoiceWhy::Cluster));
            }
            let base = match option.kind {
                Kind::Disable => Some((scores.disable, ChoiceWhy::Disable)),
                Kind::Damage => single_damage(),
                // Area Force powers (Force Storm, Death Field, Force Scream,
                // Destroy Droid) have no friendly fire, so they do not avoid
                // allies and also hit a single out-of-reach or staggered target.
                Kind::AreaDamage => {
                    if enemies >= choices.cluster_targets {
                        Some((cluster_score, ChoiceWhy::Cluster))
                    } else {
                        single_damage()
                    }
                }
                Kind::Heal | Kind::Buff => None,
            };
            // A power that also heals the caster (`heals_caster`) scores at
            // least as high as a self-heal for a hurt caster.
            if option.heals_caster && scene.own_health < choices.heal_below {
                let drain_heal = heal_score_with_rules(scene.own_health, book);
                return match base {
                    Some((score, why)) if score >= drain_heal => Some((score, why)),
                    Some(_) => Some((drain_heal, ChoiceWhy::OwnHealth)),
                    None => None,
                };
            }
            base
        }
    }
}

/// Whether `choice` is a rank of Revitalize, which raises the fallen
/// members of the caster's party (`spells::RAISES_THE_FALLEN`).
pub fn raises_the_fallen(choice: Choice) -> bool {
    use crate::combat::spells::RAISES_THE_FALLEN;
    matches!(choice, Choice::Power(row) if RAISES_THE_FALLEN.contains(&row))
}

/// Whether the character knows a higher rank of the line of power `row`.
/// A rank is higher when it lists `row` as a prerequisite in `spells.2da`
/// (`prerequisites`). `knows` says whether the character knows a row, and
/// `shapes` which power each row casts as.
///
/// When `shapes` puts both rows on the same line, `force::best` already
/// orders them, and the higher row does not count here. So the chooser
/// leaves out a lower rank of a line that has no shape, such as Force
/// Barrier, Battle Meditation, Force Body and Revitalize. It also leaves out
/// a rank that a row outside its line needs. Master Energy Resistance is
/// such a row. It needs Resist Energy 1 and 2, and it has no shape.
pub fn outranked(
    row: u16,
    knows: impl Fn(u16) -> bool,
    prerequisites: &BTreeMap<u16, [Option<u16>; 2]>,
    shapes: &crate::combat::force::Shapes,
) -> bool {
    let line = |row: u16| shapes.of_row(row).map(|(power, _)| power);
    let same_line = |higher: u16| line(higher).is_some() && line(higher) == line(row);
    prerequisites
        .iter()
        .any(|(higher, needs)| knows(*higher) && needs.contains(&Some(row)) && !same_line(*higher))
}

/// Whether `row` is the highest rank of its line among the `powers` a
/// character knows. For a row that has a shape (`shapes`), its level must
/// be the best of its line (`force::best`). For every row, the character
/// must know no higher rank that needs it (`outranked`), where the
/// prerequisites of `spells.2da` are loaded.
pub fn highest_known(
    row: u16,
    powers: &crate::combat::sheet::Powers,
    prerequisites: Option<&BTreeMap<u16, [Option<u16>; 2]>>,
    shapes: &crate::combat::force::Shapes,
) -> bool {
    use crate::combat::force;
    let best_of_line = shapes.of_row(row).is_none_or(|(power, level)| {
        force::best(powers, power, shapes).is_some_and(|(_, best)| best == level)
    });
    let knows = |row: u16| powers.has(row);
    best_of_line && !prerequisites.is_some_and(|needs| outranked(row, knows, needs, shapes))
}

/// Whether an effect that power `spell` applied shows that power `row`
/// already runs. It does when `spell` is `row`, or a higher rank of the
/// same line. A rank is higher when it needs `row`, directly or through
/// other ranks, as a prerequisite in `spells.2da` (`prerequisites`).
/// Without prerequisites only `row` itself counts.
pub fn covers(
    spell: u16,
    row: u16,
    prerequisites: Option<&BTreeMap<u16, [Option<u16>; 2]>>,
) -> bool {
    let mut next = vec![spell];
    let mut looked = BTreeSet::new();
    while let Some(at) = next.pop() {
        if at == row {
            return true;
        }
        if looked.insert(at) {
            let needs = prerequisites.and_then(|needs| needs.get(&at));
            next.extend(needs.into_iter().flatten().flatten());
        }
    }
    false
}

/// Whether a heal or a buff, used on the character itself, works on its
/// body. A choice that works only on droids, such as a repair kit, works
/// only for a droid. A medpac does nothing for a droid.
fn fits_own_body(option: &Option_, scene: &Scene) -> bool {
    let heal_item = option.kind == Kind::Heal && matches!(option.choice, Choice::Item(_));
    if option.droids_only {
        scene.own_droid
    } else {
        !(heal_item && scene.own_droid)
    }
}

/// Why an option cannot work now (`refusal` and `bid_refusal`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refusal {
    /// The option is used on an enemy, and the character has no target.
    NoTarget,
    /// The option works only on droids, and the target is not a droid.
    OnlyDroids,
    /// The option is a disable that is not made for droids, and the target
    /// is a droid.
    NotOnDroids,
    /// The option is a disable, and the target is already stunned, knocked
    /// down or slowed.
    Disabled,
    /// The option throws the character's lightsaber, and the target stands
    /// within the reach of its weapon.
    ThrowInReach,
    /// The option is a buff whose effect already runs on the character.
    Running,
    /// The option is a heal or a buff that does nothing for the
    /// character's body (`fits_own_body`).
    WrongBody,
    /// The option is a heal, and no character it would heal is hurt.
    NobodyHurt,
    /// The bid's score is below the threshold (`ai.choices.threshold`).
    BelowThreshold,
}

/// Why `option` cannot work in `scene`, if it cannot. The engine's own
/// scoring gives such an option no score (`score_with_why_with_rules`).
pub fn refusal(option: &Option_, scene: &Scene) -> Option<Refusal> {
    let throw = matches!(
        option.choice,
        Choice::Power(row) if crate::combat::saber::throw::is_throw(row)
    );
    match option.kind {
        Kind::Heal | Kind::Buff if !fits_own_body(option, scene) => Some(Refusal::WrongBody),
        Kind::Buff if option.running => Some(Refusal::Running),
        Kind::Heal | Kind::Buff => None,
        Kind::Disable | Kind::Damage | Kind::AreaDamage => {
            let Some(target) = scene.target.as_ref() else {
                return Some(Refusal::NoTarget);
            };
            let disable = option.kind == Kind::Disable;
            [
                (throw && target.in_reach, Refusal::ThrowInReach),
                (option.droids_only && !target.droid, Refusal::OnlyDroids),
                (disable && target.disabled, Refusal::Disabled),
                (
                    disable && !option.droids_only && target.droid,
                    Refusal::NotOnDroids,
                ),
            ]
            .into_iter()
            .find_map(|(refused, why)| refused.then_some(why))
        }
    }
}

/// Why an enemy tactic hook's bid of `bid_permille` for `option` is
/// refused in `scene`, if it is. A bid is refused for every reason the
/// engine's own choice is (`refusal`). It is also refused when its score is
/// below the threshold, and when it is a heal and no character it would
/// heal is hurt. The caller passes a scene whose `lowest_ally_health` counts
/// only the characters a healing power works on, so a heal is refused when
/// only droids are hurt. Revitalize is never refused as a heal that finds
/// nobody hurt, because the chooser lists it only when a member of its
/// party has fallen.
pub fn bid_refusal(
    option: &Option_,
    scene: &Scene,
    bid_permille: u32,
    book: &rules::RuleBook,
) -> Option<Refusal> {
    if bid_permille < permille(book.ai.choices.threshold) {
        return Some(Refusal::BelowThreshold);
    }
    let health = match option.choice {
        Choice::Item(_) => scene.own_health,
        _ => scene.lowest_ally_health,
    };
    let unhurt = option.kind == Kind::Heal && !raises_the_fallen(option.choice) && health >= 1.0;
    refusal(option, scene).or(unhurt.then_some(Refusal::NobodyHurt))
}

/// A score from 0 to 1 in thousandths, rounded to the nearest.
pub fn permille(score: f32) -> u32 {
    (score.clamp(0.0, 1.0) * 1000.0).round() as u32
}

/// Whether a bid replaces the engine's own choice. Each side is whether it
/// heals and its score in thousandths. A heal comes before every option of
/// another kind, as in `ranked_with_rules`. So a bid that does not heal
/// never replaces a heal the engine chose, and a heal bid replaces any
/// other choice. Between two heals, or two options that are not heals, the
/// bid must score higher than the engine's choice. A bid always replaces
/// no choice.
pub fn bid_wins(bid: (bool, u32), own: Option<(bool, u32)>) -> bool {
    own.is_none_or(|own| bid > own)
}

/// A heal's score for a character at `health`. It is 0 at or above the
/// heal's cut-off. Just below the cut-off it is just above the threshold,
/// and it rises in a straight line to 1 at a health of 0.
fn heal_score_with_rules(health: f32, book: &rules::RuleBook) -> f32 {
    let choices = &book.ai.choices;
    if health >= choices.heal_below {
        return 0.0;
    }
    let hurt = ((choices.heal_below - health) / choices.heal_below).clamp(0.0, 1.0);
    choices.threshold + (1.0 - choices.threshold) * hurt
}

/// Whether a grenade blast around `target` hits enough enemies and none of
/// the character's allies. A companion throws a grenade only in an intense
/// fight.
fn worth_a_grenade_with_rules(scene: &Scene, target: &Target, book: &rules::RuleBook) -> bool {
    let enemies = u32::from(target.hostiles_near) + 1;
    enemies >= book.ai.choices.cluster_targets
        && target.allies_near == 0
        && !(scene.companion && !scene.intense)
}

/// The best option whose score passes the threshold. A heal that passes is
/// chosen ahead of every option of another kind. Options whose scores are
/// within the tie of the best count as equally good, and `pick` (0 to 1)
/// selects one of them in the order given.
pub fn choose(options: &[Option_], scene: &Scene, pick: f32) -> Option<Choice> {
    choose_with_rules(options, scene, pick, &rules::DEFAULTS)
}

/// [`choose`] reading a live [`rules::RuleBook`].
pub fn choose_with_rules(
    options: &[Option_],
    scene: &Scene,
    pick: f32,
    book: &rules::RuleBook,
) -> Option<Choice> {
    ranked_with_rules(options, scene, pick, book)
        .first()
        .copied()
}

/// Every option whose score passes the threshold, in the order the
/// character prefers them. A character tries the next one when it cannot
/// use the one before this look.
///
/// A passing heal comes before every option of another kind. After that
/// the options go from the highest score to the lowest, and options with
/// the same score keep the order given. The first entry is one of the
/// equally good leaders, moved to the front. The leaders are the options
/// of the leading kind (heals, when one passes) whose scores are within
/// the tie of the best. `pick` (0 to 1) selects one of them in the order
/// given.
pub fn ranked(options: &[Option_], scene: &Scene, pick: f32) -> Vec<Choice> {
    ranked_with_rules(options, scene, pick, &rules::DEFAULTS)
}

/// [`ranked`] reading a live [`rules::RuleBook`].
pub fn ranked_with_rules(
    options: &[Option_],
    scene: &Scene,
    pick: f32,
    book: &rules::RuleBook,
) -> Vec<Choice> {
    let choices = &book.ai.choices;
    let mut passing: Vec<(usize, &Option_, f32)> = options
        .iter()
        .enumerate()
        .map(|(at, option)| (at, option, score_with_rules(option, scene, book)))
        .filter(|&(_, _, score)| score >= choices.threshold)
        .collect();
    let not_heal = |option: &Option_| option.kind != Kind::Heal;
    // A stable sort, so that equal options keep the order given.
    passing.sort_by(|(_, a, a_score), (_, b, b_score)| {
        not_heal(a)
            .cmp(&not_heal(b))
            .then(b_score.total_cmp(a_score))
    });
    let Some(&(_, lead, best)) = passing.first() else {
        return Vec::new();
    };
    let mut tied: Vec<usize> = (0..passing.len())
        .filter(|&place| {
            let (_, option, score) = passing[place];
            not_heal(option) == not_heal(lead) && best - score <= choices.tie
        })
        .collect();
    tied.sort_by_key(|&place| passing[place].0);
    let at = (pick.clamp(0.0, 1.0) * tied.len() as f32) as usize;
    let first = tied[at.min(tied.len() - 1)];
    let chosen = passing.remove(first);
    std::iter::once(chosen)
        .chain(passing)
        .map(|(_, option, _)| option.choice)
        .collect()
}

/// What a character sees of its target that decides whether some powers
/// would do anything to it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Mark {
    /// A Force Scream cannot make the target cover its ears now.
    pub deaf: bool,
    /// The lowest level of the powers running on the target that a dispel
    /// could end, if any run.
    pub buff: Option<u8>,
    /// The target's body is a creature model's, such as a kath hound's or
    /// a rancor's.
    pub beast: bool,
    /// The power rows of the lasting effects running on the target.
    pub running: RunningSpells,
}

/// The power rows (`Lasting::spell`) of the lasting effects running on a
/// character, in the order of their first slots. Each row is listed once,
/// however many lasting effects it applied, with the moment the last of
/// them ends. An effect that no power applied is left out.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RunningSpells {
    rows: [u16; crate::combat::effects::LASTING_SLOTS],
    until: [u64; crate::combat::effects::LASTING_SLOTS],
    len: u8,
}

impl Default for RunningSpells {
    fn default() -> Self {
        RunningSpells {
            rows: [0; crate::combat::effects::LASTING_SLOTS],
            until: [0; crate::combat::effects::LASTING_SLOTS],
            len: 0,
        }
    }
}

impl RunningSpells {
    /// The rows of the lasting effects running on `effects` at `now`.
    pub fn of(effects: &crate::combat::effects::Effects, now: u64) -> RunningSpells {
        let mut spells = RunningSpells::default();
        let running = effects
            .running(now)
            .filter(|lasting| lasting.spell != u16::MAX);
        for lasting in running {
            spells.add(lasting.spell, lasting.until);
        }
        spells
    }

    /// Lists `row` until `until`, or moves the end of a listed `row` to
    /// `until` when that is later.
    fn add(&mut self, row: u16, until: u64) {
        let len = usize::from(self.len);
        match self.rows[..len].iter().position(|&listed| listed == row) {
            Some(at) => self.until[at] = self.until[at].max(until),
            None if len < self.rows.len() => {
                (self.rows[len], self.until[len]) = (row, until);
                self.len += 1;
            }
            None => {}
        }
    }

    /// The rows, in the order of their first slots.
    pub fn rows(&self) -> &[u16] {
        &self.rows[..usize::from(self.len)]
    }

    /// When the last effect of each row ends, in the order of `rows`.
    pub fn ends(&self) -> &[u64] {
        &self.until[..usize::from(self.len)]
    }

    /// The rows with an effect that still runs after `at`.
    pub fn running_after(&self, at: u64) -> RunningSpells {
        let mut after = RunningSpells::default();
        for (&row, &until) in self.rows().iter().zip(self.ends()) {
            if until > at {
                after.add(row, until);
            }
        }
        after
    }

    /// Whether no row is listed.
    pub fn is_empty(&self) -> bool {
        self.len == 0
    }
}

/// Whether casting the power `row` at a target with `mark` would only repeat
/// it: a lasting effect of `row` already runs on the target, from any
/// caster. The chooser asks it of a hostile power that only its script
/// casts (`world::minds::choices`).
///
/// An enemy tactic hook may renew such a power shortly before it ends. The
/// chooser then lists the power with a mark whose running rows leave out
/// the rows that end within `hooks::RENEW_WITHIN_MS` (`renewable`). Only a
/// bid may choose a power listed that way, and the engine's own choice
/// still asks `repeats` of the true mark.
pub fn repeats(row: u16, mark: &Mark) -> bool {
    mark.running.rows().contains(&row)
}

/// `mark` as an enemy tactic hook's bid sees it at `now`: the rows whose
/// last effect ends within `hooks::RENEW_WITHIN_MS` no longer count as
/// running (`repeats`).
pub fn renewable(mark: Mark, now: u64) -> Mark {
    let renew_from = now.saturating_add(crate::hooks::RENEW_WITHIN_MS);
    Mark {
        running: mark.running.running_after(renew_from),
        ..mark
    }
}

/// Whether power `row` would do anything to a target with `mark`. Force
/// Scream does nothing to a target that cannot be made to cover its ears.
/// Force Suppression and Force Breach do nothing to a target with no
/// running power that the effect ends (`effects::dispel_ends`, the same
/// test the effect uses). Beast Trick and Beast Confusion work only on a
/// beast. Every other row may do something.
pub fn does_something(row: u16, mark: Mark) -> bool {
    use crate::combat::effects::dispel_ends;
    use crate::combat::force;
    use crate::combat::spells::{
        FORCE_POWER_BEAST_CONFUSION, FORCE_POWER_BEAST_TRICK, FORCE_POWER_FORCE_BREACH,
        FORCE_POWER_SUPRESS_FORCE,
    };
    if force::crowd::scream(row) {
        return !mark.deaf;
    }
    let ends = |all: bool| mark.buff.is_some_and(|weakest| dispel_ends(all, weakest));
    match row {
        FORCE_POWER_SUPRESS_FORCE => ends(false),
        FORCE_POWER_FORCE_BREACH => ends(true),
        FORCE_POWER_BEAST_TRICK | FORCE_POWER_BEAST_CONFUSION => mark.beast,
        _ => true,
    }
}

/// Whether a character at `own_health` (a part of its maximum hit points,
/// from 0 to 1) is wise to use power `row` on itself. A character uses a
/// row of the Rage shape (`shapes`) only while it has at least
/// `ai.choices.rage_above` of its hit points left. Every other row is wise.
pub fn wise_for(row: u16, own_health: f32, shapes: &crate::combat::force::Shapes) -> bool {
    wise_for_with_rules(row, own_health, shapes, &rules::DEFAULTS)
}

/// [`wise_for`] reading a live [`rules::RuleBook`].
pub fn wise_for_with_rules(
    row: u16,
    own_health: f32,
    shapes: &crate::combat::force::Shapes,
    book: &rules::RuleBook,
) -> bool {
    use crate::combat::force::Power;
    !matches!(shapes.of_row(row), Some((Power::Rage, _)))
        || own_health >= book.ai.choices.rage_above
}

/// What a character sees of its target that decides its feat line
/// (`ai.choices.feats`).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct FeatSight {
    /// The target holds its block now, or holds a lit lightsaber.
    pub blocks: bool,
    /// The target is tired. Only the Advanced rules make a fighter tired.
    pub tired: bool,
    pub staggered: bool,
    /// The target charges at the character, or winds up a charge at it.
    pub charging: bool,
    /// The target stands still.
    pub still: bool,
    /// How far away the target stands (metres).
    pub distance_m: f32,
}

/// Why a character takes a feat line.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FeatWhy {
    Blocks,
    Tired,
    Staggered,
    /// No other reason holds. The medium style and Critical Strike need none.
    Plain,
    Close,
    Charging,
    FarAndStill,
    NotBlocking,
}

impl FeatWhy {
    /// The reason as the choice log writes it.
    pub fn text(self) -> &'static str {
        match self {
            FeatWhy::Blocks => "the target blocks often",
            FeatWhy::Tired => "the target is tired",
            FeatWhy::Staggered => "the target is staggered",
            FeatWhy::Plain => "no other line has a reason",
            FeatWhy::Close => "the target is close",
            FeatWhy::Charging => "the target charges at the character",
            FeatWhy::FarAndStill => "the target is far away and stands still",
            FeatWhy::NotBlocking => "the target does not block",
        }
    }
}

/// The melee lines in the order the character prefers them when their
/// reasons hold. Critical Strike always has a reason, so it comes last.
const MELEE_ORDER: [FeatLine; 3] = [
    FeatLine::Flurry,
    FeatLine::PowerAttack,
    FeatLine::CriticalStrike,
];
/// The gun lines in the order the character prefers them when their
/// reasons hold.
const GUN_ORDER: [FeatLine; 3] = [
    FeatLine::RapidShot,
    FeatLine::SniperShot,
    FeatLine::PowerBlast,
];
/// The gun lines in the order a gunner falls back on them when no gun
/// line's reason holds. Power Blast comes first, as Critical Strike is the
/// melee line that needs no reason.
const GUN_FALLBACK: [FeatLine; 3] = [
    FeatLine::PowerBlast,
    FeatLine::RapidShot,
    FeatLine::SniperShot,
];

/// Why `line` suits a target the character sees as `sight`, if it does.
/// Flurry suits a staggered or tired target. Power Attack suits a target
/// that blocks often. Critical Strike suits any target. Rapid Shot suits a
/// target that charges at the character or stands within
/// `ai.choices.feats.close_m` (5 meters). Sniper Shot suits a target that
/// stands still at least `ai.choices.feats.far_m` (15 meters) away. Power
/// Blast suits a target that does not block.
pub fn feat_reason(line: FeatLine, sight: &FeatSight) -> Option<FeatWhy> {
    feat_reason_with_rules(line, sight, &rules::DEFAULTS)
}

/// [`feat_reason`] reading a live [`rules::RuleBook`].
pub fn feat_reason_with_rules(
    line: FeatLine,
    sight: &FeatSight,
    book: &rules::RuleBook,
) -> Option<FeatWhy> {
    let feats = &book.ai.choices.feats;
    let when = |holds: bool, why: FeatWhy| holds.then_some(why);
    match line {
        FeatLine::Flurry => {
            when(sight.staggered, FeatWhy::Staggered).or_else(|| when(sight.tired, FeatWhy::Tired))
        }
        FeatLine::PowerAttack => when(sight.blocks, FeatWhy::Blocks),
        FeatLine::CriticalStrike => Some(FeatWhy::Plain),
        FeatLine::RapidShot => when(sight.charging, FeatWhy::Charging)
            .or_else(|| when(sight.distance_m <= feats.close_m, FeatWhy::Close)),
        FeatLine::SniperShot => when(
            sight.still && sight.distance_m >= feats.far_m,
            FeatWhy::FarAndStill,
        ),
        FeatLine::PowerBlast => when(!sight.blocks, FeatWhy::NotBlocking),
        FeatLine::ShieldBreaker => None,
    }
}

/// The feat line a character takes against a target it sees as `sight`,
/// and why. A gunner (`gun`) takes a gun line, any other fighter a melee
/// line. It is the first line in the order of preference that the
/// character `knows` and whose reason holds. When no gun line's reason
/// holds, a gunner takes the first line it knows in the order Power Blast,
/// Rapid Shot, Sniper Shot, for the reason `FeatWhy::Plain`. A target with
/// a lit lightsaber blocks, so without this a gunner that knows only Power
/// Blast would never use it against a Jedi. None when the character knows
/// no line of the kind.
pub fn feat_line(
    sight: &FeatSight,
    gun: bool,
    knows: impl Fn(FeatLine) -> bool,
) -> Option<(FeatLine, FeatWhy)> {
    feat_line_with_rules(sight, gun, knows, &rules::DEFAULTS)
}

/// [`feat_line`] reading a live [`rules::RuleBook`].
pub fn feat_line_with_rules(
    sight: &FeatSight,
    gun: bool,
    knows: impl Fn(FeatLine) -> bool,
    book: &rules::RuleBook,
) -> Option<(FeatLine, FeatWhy)> {
    let order = if gun { GUN_ORDER } else { MELEE_ORDER };
    let reasoned = order
        .into_iter()
        .filter(|line| knows(*line))
        .find_map(|line| Some((line, feat_reason_with_rules(line, sight, book)?)));
    let fallback = || {
        (GUN_FALLBACK.into_iter())
            .find(|line| gun && knows(*line))
            .map(|line| (line, FeatWhy::Plain))
    };
    reasoned.or_else(fallback)
}

/// Why a gunner that `knows` some gun lines fires the special of `line`,
/// the line in use, at a target it sees as `sight`. It fires when the
/// line's own reason holds (`feat_reason`), or when the line is the one it
/// falls back on (`feat_line`). None when it does not fire.
pub fn fire_reason(
    line: FeatLine,
    sight: &FeatSight,
    knows: impl Fn(FeatLine) -> bool,
) -> Option<FeatWhy> {
    fire_reason_with_rules(line, sight, knows, &rules::DEFAULTS)
}

/// [`fire_reason`] reading a live [`rules::RuleBook`].
pub fn fire_reason_with_rules(
    line: FeatLine,
    sight: &FeatSight,
    knows: impl Fn(FeatLine) -> bool,
    book: &rules::RuleBook,
) -> Option<FeatWhy> {
    feat_reason_with_rules(line, sight, book).or_else(|| {
        let fallback =
            feat_line_with_rules(sight, true, knows, book) == Some((line, FeatWhy::Plain));
        fallback.then_some(FeatWhy::Plain)
    })
}

/// The saber style a single blade fights in for the melee line `line`.
/// Power Attack is the strong style, Critical Strike the medium style and
/// Flurry the fast style. A gun line has none.
pub fn style_of(line: FeatLine) -> Option<Style> {
    crate::combat::picks::style_of(line)
}

/// Whether a style or line that the chooser changed at `changed_at` (sim
/// ms, 0 for never) is still kept at `now`. It is kept for
/// `ai.choices.feats.hold_ms` (6 seconds) after the change.
pub fn feat_kept(now: u64, changed_at: u64) -> bool {
    feat_kept_with_rules(now, changed_at, &rules::DEFAULTS)
}

/// [`feat_kept`] reading a live [`rules::RuleBook`].
pub fn feat_kept_with_rules(now: u64, changed_at: u64, book: &rules::RuleBook) -> bool {
    changed_at != 0 && now < changed_at.saturating_add(book.ai.choices.feats.hold_ms)
}

/// A living character on one side of a fight, as the test for an intense
/// fight sees it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Member {
    pub level: u8,
    /// Its hit points as a part of its maximum, from 0 to 1.
    pub health: f32,
    pub boss: bool,
}

/// Whether the fight is intense for the party right now. It is intense when
/// the hostiles are at least as strong as the party, when enough hostiles
/// are alive, or when a member of the party is badly hurt. A fight with no
/// living hostiles is never intense.
pub fn intense_now(party: &[Member], hostiles: &[Member]) -> bool {
    intense_now_with_rules(party, hostiles, &rules::DEFAULTS)
}

/// [`intense_now`] reading a live [`rules::RuleBook`].
pub fn intense_now_with_rules(
    party: &[Member],
    hostiles: &[Member],
    book: &rules::RuleBook,
) -> bool {
    if hostiles.is_empty() {
        return false;
    }
    let choices = &book.ai.choices;
    let outnumbered = hostiles.len() >= choices.intense_hostiles as usize;
    let stronger = strength_with_rules(hostiles, book)
        >= choices.intense_strength_share * strength_with_rules(party, book);
    let hurt = party
        .iter()
        .any(|member| member.health < choices.intense_hurt_below);
    outnumbered || stronger || hurt
}

/// The strength of one side. Each character's level is multiplied by the
/// part of its hit points it has left, and the results are added up. A Boss counts
/// `ai.choices.intense_boss_factor` times (2 times) as much.
fn strength_with_rules(side: &[Member], book: &rules::RuleBook) -> f32 {
    let boss_factor = book.ai.choices.intense_boss_factor;
    side.iter()
        .map(|member| {
            let plain = f32::from(member.level) * member.health;
            if member.boss {
                plain * boss_factor
            } else {
                plain
            }
        })
        .sum()
}

/// The time until which a fight stays intense after a look at `now` found
/// it intense.
pub fn held_until(now: u64) -> u64 {
    held_until_with_rules(now, &rules::DEFAULTS)
}

/// [`held_until`] reading a live [`rules::RuleBook`].
pub fn held_until_with_rules(now: u64, book: &rules::RuleBook) -> u64 {
    now + book.ai.choices.intense_hold_ms
}

/// Whether the fight is intense at `now` for a mind whose last intense look
/// set `intense_until`.
pub fn intense(now: u64, intense_until: u64) -> bool {
    now < intense_until
}

/// Whether a companion may use an item of a kind the party has `left` of.
/// A companion never uses the last `ai.choices.keep_items` items (2 items)
/// of each kind.
pub fn may_spend(left: u32) -> bool {
    may_spend_with_rules(left, &rules::DEFAULTS)
}

/// [`may_spend`] reading a live [`rules::RuleBook`].
pub fn may_spend_with_rules(left: u32, book: &rules::RuleBook) -> bool {
    left > book.ai.choices.keep_items
}

/// Whether each choice is written to the standard error (`log_choices`).
static LOG: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Turns the choice log on or off. The launcher turns it on once at its
/// start when the environment has `KJK_CHOICE_LOG=1`. The log only writes
/// lines. It never changes a choice.
pub fn log_choices(on: bool) {
    LOG.store(on, std::sync::atomic::Ordering::Relaxed);
}

/// Whether the choice log is on.
pub fn logging() -> bool {
    LOG.load(std::sync::atomic::Ordering::Relaxed)
}

/// The kinds of use that the characters of one side wait for each other
/// to use (`ai.choices.side_wait_ms`). `Mind::used_at` is indexed by them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SideKind {
    Grenade,
    /// A Force power that hits an area.
    Area,
    Disable,
    /// A healing power or a medpac.
    Heal,
    /// A buff, a stim or a shield.
    Buff,
}

impl SideKind {
    pub const ALL: &[SideKind] = &[
        SideKind::Grenade,
        SideKind::Area,
        SideKind::Disable,
        SideKind::Heal,
        SideKind::Buff,
    ];
}

/// The kind of `choice` that a side waits for. A grenade is a grenade
/// whatever its row. A power or an item has the kind the rulebook gives its
/// row (`ai.choices.kinds`). Only shared intense-fight buffs (`Reason::Intense`)
/// wait on allies; personal buffs, stims and energy shields do not. A power
/// that damages a single target, and a row the rulebook does not list, such
/// as a mod's, have none.
pub fn side_kind(choice: Choice) -> Option<SideKind> {
    side_kind_with_rules(choice, &rules::DEFAULTS)
}

/// [`side_kind`] reading a live [`rules::RuleBook`].
pub fn side_kind_with_rules(choice: Choice, book: &rules::RuleBook) -> Option<SideKind> {
    let row = match choice {
        Choice::Grenade(_) => return Some(SideKind::Grenade),
        Choice::Power(crate::combat::force::PULL) => return None,
        Choice::Power(row) | Choice::Item(row) => row,
    };
    match kind_of_row(row)?.0 {
        Kind::AreaDamage => Some(SideKind::Area),
        Kind::Disable => Some(SideKind::Disable),
        Kind::Heal => Some(SideKind::Heal),
        Kind::Buff
            if matches!(choice, Choice::Power(_))
                && reason_of_with_rules(choice, book) == Reason::Intense =>
        {
            Some(SideKind::Buff)
        }
        Kind::Buff | Kind::Damage => None,
    }
}

/// How long a character waits after an ally it can see used `kind`
/// (`ai.choices.side_wait_ms`).
pub fn side_wait_ms(kind: SideKind) -> u64 {
    side_wait_ms_with_rules(kind, &rules::DEFAULTS)
}

/// [`side_wait_ms`] reading a live [`rules::RuleBook`].
pub fn side_wait_ms_with_rules(kind: SideKind, book: &rules::RuleBook) -> u64 {
    let wait = &book.ai.choices.side_wait_ms;
    match kind {
        SideKind::Grenade => wait.grenade,
        SideKind::Area => wait.area,
        SideKind::Disable => wait.disable,
        SideKind::Heal => wait.heal,
        SideKind::Buff => wait.buff,
    }
}

/// Whether a character may use `kind` at `now`, when the latest use of that
/// kind by an ally it can see was at `last_by_an_ally` (sim ms). It may when
/// no ally used it, or when the kind's wait has passed since.
pub fn side_allows(kind: SideKind, now: u64, last_by_an_ally: Option<u64>) -> bool {
    side_allows_with_rules(kind, now, last_by_an_ally, &rules::DEFAULTS)
}

/// [`side_allows`] reading a live [`rules::RuleBook`].
pub fn side_allows_with_rules(
    kind: SideKind,
    now: u64,
    last_by_an_ally: Option<u64>,
    book: &rules::RuleBook,
) -> bool {
    last_by_an_ally.is_none_or(|at| now >= at.saturating_add(side_wait_ms_with_rules(kind, book)))
}

/// The wait after a choice for a character of `tier`. `pick` (0 to 1)
/// places it between the tier's least and most wait.
pub fn wait_ms(tier: Tier, pick: f32) -> u64 {
    wait_ms_with_rules(tier, pick, &rules::DEFAULTS)
}

/// [`wait_ms`] reading a live [`rules::RuleBook`].
pub fn wait_ms_with_rules(tier: Tier, pick: f32, book: &rules::RuleBook) -> u64 {
    let wait = &book.ai.choices.wait_ms;
    let [least, most] = match tier {
        Tier::Ordinary => wait.ordinary,
        Tier::Skilled => wait.skilled,
        Tier::Boss => wait.boss,
    };
    least + (most.saturating_sub(least) as f32 * pick.clamp(0.0, 1.0)) as u64
}
