//! The one pipeline every hit goes through (`docs/COMBAT.md`), in JA's
//! order where JA has one. JA decides whether a hit landed (the caller: a bolt
//! met a body, a blade swept through one) and whether it was blocked; this
//! decides how much, from KOTOR's numbers. Two steps:
//!
//! `assess` (no state changes):
//! 1. the size: a weapon's dice, bonus dice and item bonus (+STR melee,
//!    its specialization's bonus) × the margin `p`, KOTOR's chance to hit
//!    (`margin`, `rules::combat::margin`; C1), × the pace
//!    `PACE` × cadence / `ROUND_MS` (C2; a blade's cadence is the time since its
//!    holder's last attack began, `sweep::Swing::begin`), × `crithitmult` on
//!    a d20 in the threat range (C4), plus sneak attack d6s never
//!    multiplied, then the target's
//!    guards by damage type (immunity, vulnerability, resistance; the
//!    weapon's least guarded type; a bonus against the target's race as
//!    its own type: step 9) and its feats' damage reduction (Improved and
//!    Wookiee Toughness, `passive::toughness`), applied before the margin
//!    and pace; a
//!    power's JA points (a point is 1% of the target's maximum:
//!    KOTOR's impact stand-in until scripts run); a script's whole points;
//! 2. JA's hit-location multiplier, then the shot's share (a shard's fifth);
//! 3. the knockback, from that damage (`rules::combat::knockback`);
//!    sabers and scripts none; none from a hit step 4
//!    refuses (JA pushes with it all the same, QUIRKS.md Q-0031, fixed);
//! 4. may it harm (C17): a script always; a plot target never; one side
//!    (the party, or allies by faction) by the friendly-fire mode; a
//!    hostile yes; a neutral outsider never from the party's attacks, nor
//!    from anyone's area (KOTOR's blasts and area powers take the caster's
//!    enemies: Tatooine's banthas live through the Sand People's
//!    grenades [verify]), but a stray bolt from anyone else does hurt it;
//! 5. at least `rules::combat::damage::LEAST` when it harms (JA's minimum of 1).
//!
//! `apply`: the Min1HP floor, the hit points, death, the event.
//!
//! Integer arithmetic from the roll on (hundredths of an HP, C3; factors in
//! thousandths, saturating); the dice and the crit come from the `authority`
//! stream, so prediction never draws them.

pub use crate::combat::ROUND_MS;
pub use sim_world::combat::damage::{
    Assessed, Blow, DEATH_BLOW, Die, FriendlyFire, MIGHTY_TIMES, PACE, PreResolved, Relation,
    Resolved, Second, Source, Taken, WHOLE_CADENCE_MS, attack_bonus, attack_bonus_with_rules,
    chance, chance_with_rules, confirming, confirming_with_rules, critical, damage_range,
    damage_range_with_rules, in_hand, in_hand_with_rules, margin, margin_with_rules,
    min_weapon_centi, odds, odds_with_rules, pace, pace_with_rules, weapon_damage,
    weapon_damage_with_rules, weapon_roll, weapon_roll_with_rules, whole_cadence_ms,
};

use crate::combat::fighter::{Event, Fighter, FighterSimExt as _, Life, Outcome};
use crate::combat::grenades;
use crate::combat::passive::{self, Game};
use crate::combat::sheet::{Delivery, Sheet, Weapon, flags, races};
use crate::hooks::DamageSite;
use crate::rng::SimRng;

/// `die` on the `authority` stream.
fn stream_die(rng: &mut SimRng) -> impl FnMut(u8) -> i64 + '_ {
    |sides| i64::from(rng.below(u32::from(sides))) + 1
}

/// One weapon attack as it landed (`weapon_attack`).
#[derive(Debug, Clone, Copy)]
struct Attack {
    /// Its damage in hundredths, before the pace and the share.
    centi: i64,
    crit: bool,
    /// Its damage type row.
    row: Option<usize>,
    /// The target's guards took all of it.
    guarded: bool,
}

/// `weapon`'s attack on `target` under the margin model (C1): the hit
/// landed (its blade or bolt met the body), its size the chance KOTOR's
/// roll would have hit, `aim` added to the attacker's side of it
/// (`Blow::aim`), or whole when it is `sure`; a mighty attacker's roll
/// `MIGHTY_TIMES` over.
#[allow(clippy::too_many_arguments)]
fn weapon_attack(
    weapon: &Weapon,
    attacker: Option<&Sheet>,
    target: &Sheet,
    mighty: bool,
    (sneak, aim, sure): (u8, i32, bool),
    game: Game,
    rng: &mut SimRng,
    book: &rules::RuleBook,
) -> Attack {
    let odds = attacker.map(|sheet| {
        let (attack, defence) = odds_with_rules(sheet, weapon, target, game, book);
        (attack + aim, defence)
    });
    let p = match odds {
        Some((attack, defence)) if !sure => margin_with_rules(attack, defence, book),
        _ => 1000,
    };
    let p = if mighty && game == Game::Tsl {
        p.max(book.combat.margin.most)
    } else {
        p
    };
    let roll = weapon_roll_with_rules(weapon, attacker, &mut stream_die(rng), book);
    let roll = if mighty {
        roll.saturating_mul(book.combat.damage.mighty_times)
    } else {
        roll
    };
    let die_sides = book.interaction.checks.die;
    let d20 = i64::from(rng.below(die_sides)) + 1;
    let confirm = attacker
        .zip(odds)
        .map(|(sheet, odds)| confirming_with_rules(sheet, odds, book));
    let crit = critical(d20, weapon, target, confirm, &mut || {
        i64::from(rng.below(die_sides)) + 1
    });
    let (hurt, row) = weapon_damage_with_rules(
        weapon,
        attacker,
        target,
        roll,
        crit,
        sneak,
        game,
        &mut stream_die(rng),
        book,
    );
    Attack {
        centi: hurt * 100 * p / 1000,
        crit,
        row,
        guarded: hurt == 0,
    }
}

/// How `attacker` (`attacker_target` if any) stands toward `target` for a
/// single attack or grab: `module::relation`, except a creature outside the
/// party attacking or grabbing its own target counts as aimed
/// (`Relation::Outsider { aimed: true }`), whatever their faction standing
/// (a script's `ActionAttack` on an ally).
pub fn strike_relation(
    standing: Option<crate::module::Standing<'_>>,
    attacker: crate::module::Side,
    attacker_target: Option<crate::snapshot::SimId>,
    target: crate::module::Side,
) -> Relation {
    let aimed = !attacker.party && attacker_target == Some(crate::snapshot::SimId(target.id));
    match crate::module::relation(standing, attacker, target) {
        Relation::Outsider { .. } => Relation::Outsider { aimed },
        Relation::Party if aimed => Relation::Outsider { aimed },
        relation => relation,
    }
}

/// Whether the attacker may harm the target, at what share (thousandths)
/// (C17).
pub fn share(relation: Relation, source: &Source, target: &Sheet, mode: FriendlyFire) -> i64 {
    share_with_rules(relation, source, target, mode, &rules::DEFAULTS)
}

/// [`share`] reading a live [`rules::RuleBook`].
pub fn share_with_rules(
    relation: Relation,
    source: &Source,
    target: &Sheet,
    mode: FriendlyFire,
    book: &rules::RuleBook,
) -> i64 {
    let ff = &book.combat.friendly_fire;
    if matches!(source, Source::Death) {
        return 1000;
    }
    if target.flags & flags::PLOT != 0 {
        return 0;
    }
    // A script's damage hurts whoever it names, friend or foe, but not a
    // plot creature (as Aurora's `EffectDamage`).
    if let Source::Script { cast, .. } = source {
        let friends = matches!(relation, Relation::Party | Relation::Itself);
        if !(*cast && friends) {
            return 1000;
        }
        return match mode {
            FriendlyFire::Off => 0,
            _ if relation == Relation::Itself => ff.own,
            FriendlyFire::Area => ff.ally_area,
            FriendlyFire::Full => 1000,
        };
    }
    let area = matches!(
        source,
        Source::Weapon { area: true, .. } | Source::Power { area: true, .. } | Source::Blast { .. }
    );
    match (relation, mode) {
        (Relation::Hostile, _) => 1000,
        (Relation::Outsider { aimed: false }, _) => 0,
        (Relation::Outsider { aimed: true }, _) if area => 0,
        (Relation::Outsider { aimed: true }, _) => 1000,
        (Relation::Party | Relation::Itself, FriendlyFire::Off) => 0,
        (Relation::Party, FriendlyFire::Area) if !area => 0,
        (Relation::Party, FriendlyFire::Area) => ff.ally_area,
        (Relation::Party, FriendlyFire::Full) => 1000,
        (Relation::Itself, _) => ff.own,
    }
}

/// What `blow` is worth against `target`, drawing its dice from `rng` (the
/// `authority` stream); nothing changes yet.
pub fn assess(
    blow: &Blow,
    attacker: Option<&Sheet>,
    target: &Sheet,
    mode: FriendlyFire,
    game: Game,
    rng: &mut SimRng,
) -> Assessed {
    assess_with_rules(
        blow,
        attacker,
        target,
        mode,
        game,
        rng,
        &rules::DEFAULTS,
        DamageSite::none(),
    )
}

/// [`assess`] reading a live [`rules::RuleBook`], with the damage hooks of
/// `hooked` run on the final damage of a hit that is not refused. The hooks
/// never run on the story's death (`Source::Death`).
#[allow(clippy::too_many_arguments)]
pub fn assess_with_rules(
    blow: &Blow,
    attacker: Option<&Sheet>,
    target: &Sheet,
    mode: FriendlyFire,
    game: Game,
    rng: &mut SimRng,
    book: &rules::RuleBook,
    mut hooked: DamageSite<'_>,
) -> Assessed {
    let mut outcome = Outcome::Hit;
    // Its types took all of it: no minimum hundredth.
    let mut guarded = false;
    let mut saved = false;
    let mut damage_type = None;
    // A test's mighty player (`kjk playthrough --mighty`): its blows count
    // `MIGHTY_TIMES` over, scripts' as they are; a weapon's before its
    // target's guards, as a stronger blow (a door's hardness of 125, the
    // Sky Ramp's damaged force shield, meets ten times the blade's roll).
    let mighty = attacker.is_some_and(|sheet| sheet.flags & flags::MIGHTY != 0)
        && !matches!(blow.source, Source::Script { .. });
    let (sized, pushes) = match blow.source {
        Source::Script {
            damage,
            damage_type: kind,
            ..
        } => {
            // Through the target's guards of its type, as a weapon's or a
            // grenade's: Force lightning (`k_sp1_generic`'s EffectDamage)
            // meets energy resistance and the Force shields.
            damage_type = kind;
            let hurt = kind.map_or(i64::from(damage), |kind| {
                target.guards.take(usize::from(kind), i64::from(damage))
            });
            let hurt = hurt
                - hurt.max(0) * passive::damage_reduction_percent_with_rules(&target.feats, book)
                    / 100;
            // Zero-damage scripts (such as Evasion calling EffectDamage(0))
            // deal 0 instead of clamping to LEAST.
            guarded = hurt == 0;
            (hurt * 100, false)
        }
        Source::Death => (i64::from(DEATH_BLOW), false),
        // A `[sim]` mod rolled the attack and sized the blow. Only the
        // target's guards of its type stand between it and the target, and
        // not even those when the mod applied them itself.
        Source::PreResolved(resolved) => {
            outcome = resolved.outcome;
            damage_type = resolved.damage_type;
            let damage = i64::from(resolved.damage);
            let hurt = match resolved.damage_type {
                _ if !resolved.outcome.lands() => 0,
                Some(kind) if !resolved.mitigated => target.guards.take(usize::from(kind), damage),
                _ => damage,
            };
            guarded = hurt <= 0;
            (hurt.max(0) * 100, false)
        }
        Source::Blast { row } => match grenades::effect_with_rules(row, book) {
            Some(effect) => {
                damage_type = Some(effect.damage_type);
                let d20 = rng.below(book.interaction.checks.die) as i32 + 1;
                saved = grenades::save_with_rules(target, &effect, d20, book);
                let points = if target.race == races::DROID {
                    effect.droid_points
                } else {
                    effect.points
                };
                // In KOTOR 2, Evasion leaves nothing of what a successful
                // Reflex save would halve. KOTOR 1 has no grenade Evasion.
                let points = match saved && effect.save_halves {
                    true if game == Game::Tsl
                        && effect.save_index == 1
                        && passive::evades(&target.feats) =>
                    {
                        0
                    }
                    true => points / book.grenades.blast.save_divides,
                    false => points,
                };
                let row = usize::from(effect.damage_type);
                let hurt = target.guards.take(row, i64::from(points));
                let hurt = hurt
                    - passive::toughness_with_rules(&target.feats, game, Some(row), hurt, book);
                guarded = hurt == 0;
                (hurt * 100, true)
            }
            None => (0, false),
        },
        Source::Power {
            points,
            extra,
            pushes,
            damage_type: typed,
            ..
        } => {
            damage_type = typed;
            let roll = if extra > 0 {
                rng.below(u32::from(extra) + 1)
            } else {
                0
            };
            let points = i64::from(points) + i64::from(roll);
            let sized = points.saturating_mul(i64::from(target.max_hp));
            let sized = sized
                - sized.max(0) * passive::damage_reduction_percent_with_rules(&target.feats, book)
                    / 100;
            (sized, pushes)
        }
        Source::Weapon {
            weapon,
            cadence_ms,
            share: part,
            second,
            sure,
            ..
        } => {
            let attack = |weapon: &Weapon, rng: &mut SimRng| {
                weapon_attack(
                    weapon,
                    attacker,
                    target,
                    mighty,
                    (blow.sneak, blow.aim, sure),
                    game,
                    rng,
                    book,
                )
            };
            let main = attack(&weapon, rng);
            let more = second.map(|second| {
                let more = attack(&second.weapon, rng);
                Attack {
                    centi: more.centi * i64::from(second.share) / 1000,
                    ..more
                }
            });
            if main.crit || more.is_some_and(|more| more.crit) {
                outcome = Outcome::Critical;
            }
            damage_type = main.row.map(|row| row as u8);
            guarded = main.guarded && more.is_none_or(|more| more.guarded);
            let centi = (main.centi + more.map_or(0, |more| more.centi))
                .saturating_mul(pace_with_rules(cadence_ms, book))
                / 1000;
            (
                centi.saturating_mul(i64::from(part)) / 1000,
                !matches!(weapon.delivery, Delivery::Saber(_)),
            )
        }
    };
    // Where the blow struck scales it, but for a `[sim]` mod's blow, which
    // the mod sized whole.
    let located = if matches!(blow.source, Source::PreResolved(_)) {
        sized
    } else {
        sized.saturating_mul(blow.location.per_mille_with_rules(book)) / 1000
    };
    let share = share_with_rules(blow.relation, &blow.source, target, mode, book);
    // Knockback by JA-equivalent points (damage × 100 / max HP), from the
    // damage before the share, capped (`rules::combat::knockback`); a hit
    // that may not harm pushes nothing either (QUIRKS.md Q-0031, fixed).
    let kb = &book.combat.knockback;
    let equivalent = (located / i64::from(target.max_hp.max(1))).min(kb.most_points) as i32;
    let push = blow
        .direction
        .filter(|_| pushes && equivalent > 0 && share > 0)
        .map(|dir| {
            let speed = kb.per_point * equivalent as f32;
            (
                dir.map(|axis| axis * speed),
                (equivalent * kb.ms_per_point).clamp(kb.least_ms, kb.most_ms),
            )
        });
    let damage = if share == 0 {
        outcome = Outcome::Refused;
        0
    } else if guarded {
        0
    } else {
        (located.saturating_mul(share) / 1000).max(book.combat.damage.least)
    };
    let damage = if mighty && !matches!(blow.source, Source::Weapon { .. }) {
        damage.saturating_mul(book.combat.damage.mighty_times)
    } else {
        damage
    };
    let damage = i32::try_from(damage).unwrap_or(i32::MAX);
    let (damage, status) = if hooked.runs_on(blow) && outcome.lands() {
        hooked.run(blow, damage, damage_type)
    } else {
        (damage, None)
    };
    Assessed {
        outcome,
        damage,
        push,
        saved,
        damage_type,
        status,
    }
}

/// Who a blow lands on, as `apply` decides whether it downs or kills.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Member {
    /// A character outside the party. It dies at 0 HP.
    Outsider,
    /// A companion, driven by a seat or not. It goes down at 0 HP, and a
    /// script's `EffectDeath` kills it, standing or down. That death is the
    /// story's (I30 P13): Trask dies so in his scene on the Endar Spire.
    Companion,
    /// A seat's own character, the player's. It goes down at 0 HP, and a
    /// script's `EffectDeath` downs it too. The player's character then gets
    /// up after the fight like any party member, and the whole party down is
    /// the loss. Killed for good while its companions stood, it lay dead
    /// with the game going on and nothing to end it: the pillars that guard
    /// the Rakata's settlement on South Beach kill whoever is near them, and
    /// left the player's character so (`blow1`…`blowd6`).
    Player,
}

impl Member {
    /// Whether a script's `EffectDeath` kills this character rather than
    /// downing it.
    pub fn dies_of_death(self) -> bool {
        self != Member::Player
    }
}

/// Lands an assessed hit on `state` (the target's, with its sheet, `member`
/// who it is): Min1HP holds it at 1 HP, the hit points fall, a fall or a
/// death is marked, the attacker remembered and the event recorded. At 0 HP
/// a party member is downed (I30 P11) and anyone else dies; a
/// `Source::Death` kills a companion too, downed or standing, and downs the
/// player's character (`Member`).
pub fn apply(
    blow: &Blow,
    assessed: Assessed,
    target: &Sheet,
    state: &mut Fighter,
    now: u64,
    tick: u64,
    member: Member,
) -> Resolved {
    let mut damage = assessed.damage;
    if target.flags & (flags::MIN_ONE_HP | flags::IMMORTAL) != 0 {
        damage = damage.min(state.hp.saturating_sub(100).max(0));
    }
    let death = matches!(blow.source, Source::Death);
    let kills = death && member.dies_of_death();
    // A victim held in a grapple finisher falls only when the finisher lets
    // it go (`world::grapples`): a blow that would take its last hit point
    // leaves it at 1 and marks it to die then.
    if let Some(held) = state
        .grapple
        .as_mut()
        .filter(|held| !held.grabber && !death)
    {
        held.dead |= damage > 0 && damage >= state.hp;
        damage = damage.min(state.hp.saturating_sub(100).max(0));
    }
    state.hp = state.hp.saturating_sub(damage);
    let falls = state.hp <= 0 && (state.alive() || (kills && state.downed()));
    let downed = falls && member != Member::Outsider && !kills;
    let died = falls && !downed;
    if downed {
        state.fall(now);
    } else if died {
        state.life = Life::Dead;
        state.fallen = None;
    }
    // Attacked: a hit that harms, or a foe's that does not (a plot
    // character struck still hears of it and answers, as KOTOR's
    // OnPhysicalAttacked fires: Jolee and the katarns on Kashyyyk). The
    // story's death is no attack: TSL's OnApplyDeath signals its death event
    // alone, so those about it stay at what their scene has them do.
    let attacked =
        blow.attacker.is_some() && !death && (damage > 0 || blow.relation == Relation::Hostile);
    if let Some(by) = blow.attacker.filter(|_| attacked) {
        state.last_attacker = Some((by, now));
    }
    state.record(Event {
        sequence: 0,
        tick,
        by: blow.attacker,
        result: assessed.outcome,
        location: blow.location,
        damage,
        weapon: blow.source.delivery(),
        at: None,
        visual: None,
        wild: false,
    });
    Resolved {
        outcome: assessed.outcome,
        damage,
        push: assessed.push,
        died,
        downed,
        attacked,
    }
}
