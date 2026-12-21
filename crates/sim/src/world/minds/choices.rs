//! What a mind needs to choose a Force power, an item, a grenade or a feat
//! line of its own (`combat::choose`). This module lists the options the
//! mind has now. It reads what the mind sees of its target and of its
//! allies. It finds the members of each side of the party's fight. It also
//! writes the lines of the choice log.

use crate::math::{DetFloat as _, fmin};
use std::collections::BTreeMap;

use collision::UNIT;

use super::Seen;
use crate::combat::Fighter;
use crate::combat::ai::{self, Cast};
use crate::combat::bar::FeatLine;
use crate::combat::choose::{
    self, Choice, ChoiceWhy, FeatSight, FeatWhy, Foes, Kind, Member, Option_, Reason, Scene, Target,
};
use crate::combat::force::{self, Power, Shapes};
use crate::combat::gear;
use crate::combat::picks::{self, Picks};
use crate::combat::saber::{Kit, Style};
use crate::combat::sheet::Sheet;
use crate::combat::{grenades, items, pace};
use crate::math::{self, Vec3};
use crate::snapshot::SimId;

/// What a mind reads of itself to list its options.
pub(super) struct Chooser<'a> {
    pub book: &'a rules::RuleBook,
    pub sheet: &'a Sheet,
    pub fighter: &'a Fighter,
    /// A party member the AI controls.
    pub companion: bool,
    pub now: u64,
    /// The distance to its target (units), and what decides whether some
    /// powers would do anything to it, if it has a target.
    pub target: Option<(f32, choose::Mark)>,
    /// How many items of a row the other members of its party have used,
    /// queued or are charging that the party's inventory still counts
    /// (`Pack::not_yet_taken`).
    pub untaken: &'a dyn Fn(u16) -> u8,
    /// What a power costs it (hundredths of a Force point).
    pub cost: &'a dyn Fn(u16) -> Option<i32>,
    pub scripted: ai::Scripted<'a>,
    /// Which power each row casts as.
    pub shapes: &'a Shapes,
    /// The talent facts' `hostile` and `category` for a row, where the
    /// scripts' library has the row.
    pub spell_facts: &'a dyn Fn(u16) -> Option<choose::SpellFacts>,
    /// The powers each power needs (`spells.2da` `prerequisites`), where a
    /// script library is loaded.
    pub prerequisites: Option<&'a BTreeMap<u16, [Option<u16>; 2]>>,
    /// The distance to the nearest fallen member of its party (units), if
    /// one has fallen.
    pub fallen: Option<f32>,
}

impl Chooser<'_> {
    /// Every option it has now, each with the cast that uses it.
    pub fn options(&self) -> Vec<(Option_, Cast)> {
        let mut options = self.powers();
        options.extend(self.items());
        options
    }

    /// The Force powers it can use now. Each power must pass these tests.
    /// The power is the highest rank it knows of its line
    /// (`choose::highest_known`). It has the Force points for the power,
    /// and the power's own wait is over. A power used
    /// on an enemy reaches its target and would do something to it
    /// (`choose::does_something`). A hostile power that only its script
    /// casts is not listed while a lasting effect of its row runs on the
    /// target (`choose::repeats`). Revitalize is listed only when a fallen
    /// member of its party is within the power's reach.
    fn powers(&self) -> Vec<(Option_, Cast)> {
        let powers = force::known_powers(self.sheet);
        let throw_clear = self.book.saber_throw.out.clear_ahead
            + self.book.saber_throw.hits.half_size
            + crate::motion::HALF_WIDTH;
        let mut listed: Vec<(Option_, Cast)> = powers
            .rows()
            .filter(|&row| choose::highest_known(row, &powers, self.prerequisites, self.shapes))
            .filter(|&row| {
                self.shapes
                    .of_row(row)
                    .is_none_or(|(power, _)| self.power_ready(power))
            })
            .filter(|&row| {
                let health = health(self.fighter, self.sheet);
                choose::wise_for_with_rules(row, health, self.shapes, self.book)
            })
            .filter_map(|row| {
                let (kind, droids_only) =
                    choose::kind_of_with_rules(row, (self.spell_facts)(row), self.book)?;
                let at_enemy = matches!(kind, Kind::Disable | Kind::Damage | Kind::AreaDamage);
                let reach = ai::power_reach_with_rules(row, self.scripted, self.shapes, self.book);
                let reach = match self.shapes.of_row(row) {
                    Some((Power::Push | Power::Pull, _)) if (self.scripted)(row).is_none() => {
                        0.5 * reach
                    }
                    _ => reach,
                };
                let is_throw = crate::combat::saber::throw::is_throw(row);
                let scripted = (self.scripted)(row).is_some();
                let works = |(distance, mark): &(f32, choose::Mark)| {
                    *distance <= reach
                        && (!is_throw || *distance > throw_clear)
                        && choose::does_something(row, *mark)
                        && !(scripted && choose::repeats(row, mark))
                };
                if at_enemy && !self.target.as_ref().is_some_and(works) {
                    return None;
                }
                let raises = choose::raises_the_fallen(Choice::Power(row));
                if raises && !self.fallen.is_some_and(|distance| distance <= reach) {
                    return None;
                }
                let cast = ai::power_cast_with_rules(
                    row,
                    self.sheet,
                    self.fighter,
                    self.cost,
                    (self.scripted, self.shapes),
                    self.book,
                )?;
                let option = Option_ {
                    choice: Choice::Power(row),
                    kind,
                    droids_only,
                    running: self.row_running(row),
                    heals_caster: choose::heals_caster(
                        row,
                        self.shapes,
                        (self.scripted)(row).is_some(),
                    ),
                };
                Some((option, cast))
            })
            .collect();
        if let Some((_, level)) = force::best(&powers, Power::Pull, self.shapes)
            && self.power_ready(Power::Pull)
        {
            let reach = ai::pull_reach_with_rules(level, self.book);
            let within = self
                .target
                .as_ref()
                .is_some_and(|&(distance, _)| distance <= reach);
            if within
                && let Some(cast) = ai::power_cast_with_rules(
                    force::PULL,
                    self.sheet,
                    self.fighter,
                    self.cost,
                    (self.scripted, self.shapes),
                    self.book,
                )
            {
                listed.push((
                    Option_ {
                        choice: Choice::Power(force::PULL),
                        kind: Kind::Damage,
                        droids_only: false,
                        running: false,
                        heals_caster: false,
                    },
                    cast,
                ));
            }
        }
        listed
    }

    /// Whether the effect of power `row` already runs on it. The engine's
    /// own effect of the power's line counts (`running`). So does a lasting
    /// effect that the impact script of `row`, or of a higher rank of its
    /// line, applied to it (`choose::covers`). Such an effect may come from
    /// another character, as a party member's Battle Meditation does. This
    /// is the test of the script routine `GetHasSpellEffect`.
    ///
    /// Like that routine, it counts any running effect from the row, of
    /// whatever kind and from whichever caster.
    fn row_running(&self, row: u16) -> bool {
        let own = self
            .shapes
            .of_row(row)
            .is_some_and(|(power, _)| self.running(power));
        own || (self.fighter.effects.running(self.now))
            .any(|effect| choose::covers(effect.spell, row, self.prerequisites))
    }

    /// Whether a buff whose reason is an intense fight runs on it
    /// (`choose::Reason::Intense`). The engine's own Valor counts, and so
    /// does a running effect from any row of that reason.
    pub fn intense_buff(&self) -> bool {
        let intense = |row: u16| choose::reason_of(Choice::Power(row)) == Reason::Intense;
        self.running(Power::Valor)
            || (self.fighter.effects.running(self.now)).any(|effect| intense(effect.spell))
    }

    /// Whether the wait after its last use of `power` is over.
    fn power_ready(&self, power: Power) -> bool {
        let force = &self.fighter.force;
        let ready = match power {
            Power::Grip => force.grip_ready,
            Power::Lightning => force.lightning_ready,
            Power::Drain => force.drain_ready,
            Power::Push | Power::Pull => force.push_pull_ready,
            _ => 0,
        };
        ready <= self.now
    }

    /// Whether the buff `power` already runs on it.
    fn running(&self, power: Power) -> bool {
        let (force, effects, now) = (&self.fighter.force, &self.fighter.effects, self.now);
        match power {
            Power::Speed => force.speed_until > now,
            Power::Protect => force.protect_until > now,
            Power::Absorb => force.absorb_until > now,
            Power::Valor => effects.valor(now) > 0,
            Power::Resist => effects.resisting(now) > 0,
            // A rage that ended leaves the character tired for a while, and
            // a new one cannot start until then; TSL's Fury also runs on
            // `Modifies::Fury`.
            Power::Rage => {
                force.rage_until > now
                    || force.recover_until > now
                    || effects.has(crate::combat::effects::Modifies::Fury, now)
            }
            _ => false,
        }
    }

    /// The items and grenades it can use now. A companion has only the
    /// grenades the party may spend (`choose::may_spend`). The grenades
    /// that the other members of the party have thrown or are about to
    /// throw already count as spent, even before the party's inventory
    /// loses them. Any other character has every item it carries that a
    /// button uses. A rocket or a dart is listed only while it wears a
    /// wrist launcher (`grenades::usable`). A grenade needs a target within
    /// the farthest throw. Another item waits for an item use under way.
    /// Of its healing items, only the one that best fits the hit points it
    /// is missing is listed (`fitting_heal`).
    fn items(&self) -> Vec<(Option_, Cast)> {
        let pack = &self.fighter.pack;
        let busy = pack.using.is_some() || pack.queued.is_some();
        let launcher = self.sheet.gear.has(gear::traits::WRIST_LAUNCHER);
        let mut listed = grenades::usable(&self.sheet.items, launcher)
            .iter()
            .filter_map(|carried| {
                let carried = (*carried)?;
                // Its own uses and its own coming throw of the row are not
                // left, though the party's inventory still counts them.
                let own = pack.not_yet_taken(self.sheet, carried.row, self.now);
                let left = carried.count.saturating_sub(own);
                let used = items::use_of_with_rules(carried.row, self.book)?;
                let grenade = used.thrown();
                let unthrown = left.saturating_sub((self.untaken)(carried.row));
                let spendable = choose::may_spend_with_rules(u32::from(unthrown), self.book);
                let allowed = if self.companion {
                    grenade && spendable
                } else {
                    left > 0
                };
                if !allowed {
                    return None;
                }
                let farthest = self.book.minds.items.grenade_farthest_m / UNIT;
                let cast = if grenade {
                    let (distance, _) = self.target.filter(|(far, _)| *far <= farthest)?;
                    ai::throw_with_rules(distance, self.book)
                } else if busy {
                    return None;
                } else {
                    Cast::Hold(used.button(), 1)
                };
                let (kind, droids_only) = choose::kind_of_with_rules(
                    carried.row,
                    (self.spell_facts)(carried.row),
                    self.book,
                )?;
                let option = Option_ {
                    choice: if grenade {
                        Choice::Grenade(carried.row)
                    } else {
                        Choice::Item(carried.row)
                    },
                    kind,
                    droids_only,
                    running: match used {
                        items::Use::Stim(_) => pack.stim.is_some(),
                        items::Use::Shield { .. } => pack.shield.is_some(),
                        _ => false,
                    },
                    heals_caster: false,
                };
                Some((option, cast))
            })
            .collect::<Vec<_>>();
        // Of the healing items that work on its body, it keeps only the one
        // it would use (`fitting_heal`).
        let fitting = self.fitting_heal(listed.iter().map(|(option, _)| option.choice));
        listed.retain(|(option, _)| match option.choice {
            Choice::Item(row) => self.heals_body(row).is_none() || fitting == Some(row),
            _ => true,
        });
        listed
    }

    /// What a healing item of `row` restores it (whole points), when the
    /// item heals its kind of body: a medpac a living character, a repair
    /// kit a droid. `None` for any other item.
    fn heals_body(&self, row: u16) -> Option<i32> {
        let droid = self.sheet.flags & crate::combat::sheet::flags::DROID != 0;
        match items::use_of(row)? {
            items::Use::Heal {
                points,
                per_rank,
                droid: kit,
            } if kit == droid => Some(items::healing(self.sheet, points, per_rank, kit)),
            _ => None,
        }
    }

    /// The healing item it would use of the `choices` it has. It is the
    /// weakest one that restores all the hit points it is missing. When
    /// none restores them all, it is the strongest. A medpac that ties
    /// keeps the order given.
    fn fitting_heal(&self, choices: impl Iterator<Item = Choice>) -> Option<u16> {
        let missing = i32::from(self.sheet.max_hp) - self.fighter.hp / 100;
        let heals: Vec<(u16, i32)> = choices
            .filter_map(|choice| match choice {
                Choice::Item(row) => Some((row, self.heals_body(row)?)),
                _ => None,
            })
            .collect();
        let enough = heals.iter().filter(|(_, restores)| *restores >= missing);
        enough
            .min_by_key(|(_, restores)| *restores)
            .or_else(|| heals.iter().max_by_key(|(_, restores)| *restores))
            .map(|(row, _)| *row)
    }
}

/// The hit points `fighter` has left as a part of `sheet`'s maximum, from
/// 0 to 1. Hit points are kept in hundredths.
pub(super) fn health(fighter: &Fighter, sheet: &Sheet) -> f32 {
    fighter.hp as f32 / (f32::from(sheet.max_hp) * 100.0).fmax(1.0)
}

/// How far apart two places are (units).
fn apart(a: Vec3, b: Vec3) -> f32 {
    math::length(math::sub(a, b))
}

/// What a mind with id `me` sees of its target `entry`. `in_reach` says
/// whether the target is within the reach of the mind's weapon. The mind
/// counts the hostiles and its own allies within a grenade's blast of the
/// target. The mind itself counts among its allies there.
pub(super) fn target(
    entry: &Seen,
    in_reach: bool,
    seen: &[Seen],
    me: SimId,
    hostile: &dyn Fn(&Seen) -> bool,
    ally: &dyn Fn(&Seen) -> bool,
) -> Target {
    let near = |other: &&Seen| apart(other.ps.origin, entry.ps.origin) <= grenades::RADIUS;
    let count = |of: &dyn Fn(&Seen) -> bool| {
        let counted = seen.iter().filter(near).filter(|other| of(other)).count();
        u8::try_from(counted).unwrap_or(u8::MAX)
    };
    Target {
        in_reach,
        disabled: entry.stunned || entry.slowed || entry.floored,
        staggered: entry.reeling,
        droid: entry.droid,
        hostiles_near: count(&|other| other.id != entry.id && hostile(other)),
        allies_near: count(&|other| other.id == me || ally(other)),
    }
}

/// The lowest health, as a part of the maximum, among the mind and those of
/// its allies its best healing power reaches from `at`. A heal is cast on
/// the caster's side. It heals every hurt ally within its reach, and the
/// caster too (`world::powers`). Without a healing power it is the mind's
/// own health. The healing powers are Cure, Heal and Master Heal
/// (`Power::Heal`), and the mod rows of that shape (`shapes`). Revitalize is
/// not one of them, because it only raises the fallen.
pub(super) fn lowest_ally_health(
    sheet: &Sheet,
    (at, own): (Vec3, f32),
    seen: &[Seen],
    ally: &dyn Fn(&Seen) -> bool,
    (shapes, book): (&Shapes, &rules::RuleBook),
) -> f32 {
    let Some((_, level)) = force::best(&sheet.powers, Power::Heal, shapes) else {
        return own;
    };
    let reach = book.force.heal.reach[usize::from(level.clamp(1, 3) - 1)];
    seen.iter()
        .filter(|entry| ally(entry) && apart(entry.ps.origin, at) <= reach)
        .map(|entry| entry.health)
        .fold(own, fmin)
}

/// What the hostiles in its fight fight with (`choose::Foes`). `in_fight`
/// says whether a creature it sees is a living hostile in its fight,
/// `shapes` which power each row casts as, and `spell_facts` the
/// `spells.2da` facts of a row. A hostile fights with the Force when it
/// knows a first-party power used on enemies, or a mod's own row
/// (`rules::rows::spells::K2_ROWS` or past it) whose facts make it one.
pub(super) fn foes(
    seen: &[Seen],
    in_fight: &dyn Fn(&Seen) -> bool,
    (shapes, spell_facts): (&Shapes, &dyn Fn(u16) -> Option<choose::SpellFacts>),
    book: &rules::RuleBook,
) -> Foes {
    use crate::combat::effects::RESIST_TYPES;
    use crate::combat::sheet::damage_types::{BLUDGEONING, PIERCING, SLASHING};
    use crate::combat::sheet::type_rows;
    // The damage types Energy Resistance resists: the engine's own effect
    // (`effects::RESIST_TYPES`), and energy, which both games' impact
    // script for the power resists too.
    let resisted = (RESIST_TYPES.iter().chain([&type_rows::ENERGY]))
        .fold(0u16, |types, row| types | type_bit(*row));
    let knows = |entry: &Seen, power: &dyn Fn(u16) -> bool| entry.sheet.powers.rows().any(power);
    let lightning = |row: u16| matches!(shapes.of_row(row), Some((Power::Lightning, _)));
    let at_foes = |row: u16| choose::used_on_foes(row, spell_facts(row), book);
    (seen.iter().filter(|entry| in_fight(entry))).fold(Foes::default(), |foes, entry| Foes {
        energy: foes.energy || entry.damage & resisted != 0 || knows(entry, &lightning),
        physical: foes.physical
            || entry.beast
            || entry.damage & (BLUDGEONING | PIERCING | SLASHING) != 0,
        force: foes.force || knows(entry, &at_foes),
    })
}

/// The `damageflags` bit of the damage type row `row`
/// (`sheet::DAMAGE_TYPES`). A row past the last type has no bit.
pub(super) fn type_bit(row: u8) -> u16 {
    1u16.checked_shl(u32::from(row)).unwrap_or(0)
}

/// `entry` as the test for an intense fight sees it.
pub(super) fn member(entry: &Seen) -> Member {
    Member {
        level: entry.sheet.level,
        health: entry.health,
        boss: entry.boss,
    }
}

/// What a mind with id `me` sees of its target `entry`, `distance_m` meters
/// away, that decides its feat line (`choose::feat_line`). A target blocks
/// often when it holds its block now or holds a lit lightsaber.
pub(super) fn feat_sight(entry: &Seen, me: SimId, distance_m: f32) -> FeatSight {
    FeatSight {
        blocks: entry.blocking || matches!(entry.arms, pace::Arms::Saber { lit: true }),
        tired: entry.tired,
        staggered: entry.reeling,
        charging: entry.charging_at == Some(me),
        still: entry.still,
        distance_m,
    }
}

/// How a mind changes its feat line.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum FeatChange {
    /// A single blade fights in this style.
    Style(Style),
    /// The weapon in hand uses the line of this `feat.2da` row
    /// (`Picks::steer`).
    Line(u16),
}

/// The feat line a mind with `sheet` and `fighter` takes against a target
/// it sees as `sight`, why, and how it changes to it. None when the line in
/// use is already that line, when the player picked the weapon's line, or
/// when the weapon in hand has no line.
pub(super) fn feat_change(
    sheet: &Sheet,
    fighter: &Fighter,
    sight: &FeatSight,
    book: &rules::RuleBook,
) -> Option<(FeatLine, FeatWhy, FeatChange)> {
    let hand = fighter.hand;
    if Picks::player_picked(sheet, hand) {
        return None;
    }
    let kit = Kit::of_with_rules(sheet, book);
    if let Some(blade) = kit.blade(hand).filter(|_| kit.forced_style(hand).is_none()) {
        let singles = kit.singles(blade);
        let has = |line| choose::style_of(line).is_some_and(|style| singles.contains(&style));
        let (line, why) = choose::feat_line_with_rules(sight, false, has, book)?;
        let style = choose::style_of(line)?;
        let saber = &fighter.saber;
        let in_use = saber.queued.or(saber.style);
        return (in_use != Some(style)).then_some((line, why, FeatChange::Style(style)));
    }
    let melee = picks::chooses_melee(sheet, hand)?;
    let (line, why) =
        choose::feat_line_with_rules(sight, !melee, |line| line.known(sheet).is_some(), book)?;
    let row = line.known(sheet)?;
    (Picks::in_use(sheet, hand) != Some(line)).then_some((line, why, FeatChange::Line(row)))
}

/// Writes a feat choice to the standard error when the choice log is on.
/// The line has the time, the chooser's tag, what it did with the line
/// (`what`), the line and the reason.
pub(super) fn log_feat(tag: &str, now: u64, what: &str, line: FeatLine, why: FeatWhy) {
    if choose::logging() {
        eprintln!("choice {now} ms {tag} Feat {what} {line:?}: {}", why.text());
    }
}

/// Writes a special saber move or an escape that a fighter's pace started
/// (`pace::Told`) to the standard error when the choice log is on. The line
/// has the time, the fighter's tag, the move and the reason.
pub(super) fn log_told(tag: &str, now: u64, told: Option<pace::Told>) {
    let Some(told) = told.filter(|_| choose::logging()) else {
        return;
    };
    match told {
        pace::Told::Special(special, why) => {
            eprintln!("choice {now} ms {tag} Special {special:?}: {}", why.text());
        }
        pace::Told::Skipped(skip) => {
            eprintln!("choice {now} ms {tag} Special skipped: {}", skip.text());
        }
        pace::Told::Escape(escape, side, danger) => {
            let side = if side > 0 { "Right" } else { "Left" };
            eprintln!(
                "choice {now} ms {tag} Escape {escape:?} {side}: {}",
                danger.text()
            );
        }
    }
}

/// Writes `choice` to the standard error when the choice log is on. The
/// line has the time, the chooser's tag, the choice, its score and the
/// reason for the score.
pub(super) fn log(tag: &str, option: &Option_, scene: &Scene) {
    let Some((score, why)) = choose::score_with_why(option, scene).filter(|_| choose::logging())
    else {
        return;
    };
    let reason = match why {
        ChoiceWhy::FallenAlly => "a member of the party has fallen".to_string(),
        ChoiceWhy::OwnHealth => {
            format!("it has {:.0}% of its hit points", scene.own_health * 100.0)
        }
        ChoiceWhy::AllyHealth => format!(
            "the most hurt ally has {:.0}% of its hit points",
            scene.lowest_ally_health * 100.0
        ),
        ChoiceWhy::Buff(reason) => match reason {
            Reason::Energy => "an enemy holds an energy weapon or knows lightning",
            Reason::Physical => "an enemy is a beast or fights with a physical weapon",
            Reason::ForceUsers => "an enemy knows Force powers it uses on its foes",
            Reason::Intense => "the fight is intense",
            Reason::Blade => "the character fights in melee",
            Reason::Always => "the fight has just begun",
        }
        .to_string(),
        ChoiceWhy::Disable => "the target is not disabled".to_string(),
        ChoiceWhy::Cluster => format!(
            "{} enemies stand in the blast",
            scene.target.map_or(0, |target| target.hostiles_near + 1)
        ),
        ChoiceWhy::Staggered => "the target is staggered".to_string(),
        ChoiceWhy::OutOfReach => "the target is out of reach".to_string(),
        ChoiceWhy::InReach => "the target is within reach".to_string(),
    };
    eprintln!(
        "choice {} ms {tag} {:?} {:?} score {score:.2}: {reason}",
        scene.now, option.kind, option.choice
    );
}

#[cfg(feature = "probes")]
pub(in crate::world) fn probe_choice(sheet: &Sheet, fighter: &Fighter, now: u64) -> Option<Choice> {
    let book = &rules::DEFAULTS;
    let chooser = Chooser {
        book,
        sheet,
        fighter,
        companion: true,
        now,
        target: Some((2.0, choose::Mark::default())),
        untaken: &|_| 0,
        cost: &|_| Some(0),
        scripted: &ai::no_scripted,
        shapes: Shapes::none(),
        spell_facts: &|_| None,
        prerequisites: None,
        fallen: None,
    };
    let options: Vec<Option_> = chooser
        .options()
        .into_iter()
        .map(|(option, _)| option)
        .collect();
    let own_health = health(fighter, sheet);
    let scene = Scene {
        now,
        fight_ms: 0,
        intense: false,
        companion: true,
        own_health,
        lowest_ally_health: own_health,
        own_droid: false,
        own_blade: true,
        foes: Foes::default(),
        intense_buff: chooser.intense_buff(),
        target: Some(Target {
            in_reach: true,
            disabled: false,
            staggered: false,
            droid: false,
            hostiles_near: 0,
            allies_near: 0,
        }),
    };
    choose::choose(&options, &scene, 0.0)
}
