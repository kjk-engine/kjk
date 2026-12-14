//! Doors and placeables hurt (KOTOR's Bash, `docs/COMBAT.md`): on the
//! authority, after `hurt`, each hit that found no character lands here if
//! it names a door or placeable with hit points
//! (`ObjectData::hit_points`, less `ObjectState::damage`).
//!
//! - Nothing hurts a `Plot` object, nor one already broken.
//! - A script's damage (`EffectDamage`, `EffectDeath`) hurts any other.
//! - A party member's weapon or grenade hurts only what may be bashed
//!   (`ObjectState::bashable`: locked); others' blows do not, so a fight in
//!   a corridor breaks none of its doors.
//! - A party member's weapon on a placeable the party attacks
//!   (`attackable`: its `placeables.2da` row is `hostile`) hurts it locked
//!   or not, unless it is `Plot`; either way it is an attack, and its
//!   `OnMeleeAttacked` runs (the Star Forge's stasis tanks, `Plot`).
//! - A creature bashes only when a
//!   script asks (`DoDoorAction(…, DOOR_ACTION_BASH)`: `k_ai_master` for a
//!   door in its way): a KOTOR attack of what it has in hand a round
//!   (`script::State::bashes`), with a swing.
//! - A script's attack of a door or placeable (`ActionAttack` on an
//!   object, a player's too: TSL's Peragus shift console) strikes the same
//!   way, a blow a round within reach, and hurts it locked or not.
//! - Any grenade's blast reaches what may be bashed (`world::fly`), KOTOR's
//!   grenade script asking for creatures alone.
//! - A blow is worth what it would be against a body that does not dodge
//!   (KOTOR's best chance, 95%) whose every damage type resists the
//!   object's `Hardness` (`combat::damage::assess`), so a fast weapon's
//!   share of a round loses its share of the hardness too.
//! - A weapon's or grenade's blow then counts `BASH_TIMES` over: the
//!   owner's pace (2026-10-06), a door broken in 10 to 15 s of swinging.
//! - `Min1HP` holds it at 1 hit point; at none it **breaks**: unlocked, and
//!   a door shut opens away from the blow's maker, for good (`opens`
//!   refuses to close it again); a placeable that holds things opens, any
//!   other dies (its look, `snapshot::look`), as KOTOR's executable has it.
//!
//! - A weapon with TSL's Door Cutting (the plasma torch) takes all its hit
//!   points at a blow, whatever its hardness.
//!
//! What it did is the scripts' (`Battered`, raised in `world::scripts`):
//! `OnMeleeAttacked` with `GetLastAttacker` on every weapon's blow, one
//! its hardness turned whole too; `OnDamaged` with `GetLastDamager` on one
//! that told, and on breaking `OnDeath` with `GetLastKiller`. A door that
//! damage breaks runs its `OnOpen` instead of its `OnDeath`, with
//! `GetLastOpenedBy` naming the attacker. Both games' damage handlers
//! unlock a door whose hit points are gone and open it through the same
//! routine as every other opening. Only a death effect raises a door's
//! `OnDeath`.

use bevy_ecs::prelude::*;

use collision::Body;

use super::{
    Avatar, Clock, Fighting, Id, Object, Player, PlayerSheet, Static, StepReason, Streams,
};
use crate::combat::damage::{self, Blow, Relation, Source};
use crate::combat::gear::weapon_traits;
use crate::combat::sheet::Delivery;
use crate::combat::sheet::{DAMAGE_TYPES, Guards};
use crate::combat::{Location, Sheet};
use crate::math;
use crate::module::{ObjectData, ObjectKind};
use crate::motion::Anim;
use crate::snapshot::{ObjectState, SimId, lock, look};

/// How many times over a weapon's or grenade's blow counts on an object:
/// the owner's pace for JA-style bashing, over KOTOR's own rule, which the
/// rest keeps: the object's `HP` and `Hardness` from its template, the
/// weapon's damage through the pipeline.
#[cfg(feature = "probes")]
pub(crate) const BASH_TIMES: i32 = rules::interaction::bashing::TIMES;

pub(crate) use sim_world::attackable;
pub(super) use sim_world::{
    Bash, Battering, PLACEABLE_BODY, Struck, object_middle as middle, placeable_bodies,
};

/// How the party regards the area's objects now, wrapping `sim_world::Regard`
/// so existing `sim` callers can construct it from `(&Level, &script::State)`.
#[derive(Clone, Copy)]
pub(super) struct Regard<'a>(sim_world::Regard<'a>);

impl<'a> Regard<'a> {
    pub(super) fn of(level: &'a super::Level, state: &'a crate::script::State) -> Regard<'a> {
        Regard(sim_world::Regard::of(
            level.module.as_deref().map(|module| &module.repute),
            &state.reputation,
            &state.factions,
        ))
    }

    pub(super) fn attacks(
        &self,
        id: SimId,
        facts: &ObjectData,
        state: &crate::snapshot::ObjectState,
    ) -> bool {
        self.0.attacks(id, facts, state)
    }
}

pub(super) fn bashable<'a>(
    objects: impl Iterator<Item = (&'a Id, &'a Object)>,
    regard: Regard,
) -> Vec<(u32, SimId)> {
    sim_world::bashable_objects(objects, regard.0)
}

pub(super) fn bodies<'a>(
    objects: impl Iterator<Item = (&'a Id, &'a Object)>,
    regard: Regard,
) -> Vec<Body> {
    sim_world::object_bodies(objects, regard.0)
}

/// Whether `ps` aims at `facts`: the line from its eyes along its view, as
/// far as a target is picked (`target::RANGE`), passes through its pick
/// volume. A blow is an attack on a placeable the party attacks only when
/// its maker aims at it, not when a sweep or a shot at another crosses it.
fn aims_at(ps: &crate::motion::MotionState, facts: &ObjectData) -> bool {
    let eyes = math::scale(
        math::add(ps.origin, [0.0, 0.0, ps.eye_height]),
        collision::UNIT,
    );
    let forward = math::angle_vectors(ps.view).0;
    let (half, height) = PLACEABLE_BODY;
    let [x, y, z] = facts.position;
    let (min, max) = ([x - half, y - half, z], [x + half, y + half, z + height]);
    // The line's entry into and exit from the box, axis by axis.
    let (mut enter, mut leave) = (0.0_f32, crate::target::RANGE);
    for axis in 0..3 {
        let (from, way) = (eyes[axis], forward[axis]);
        if way.abs() < f32::EPSILON {
            if from < min[axis] || from > max[axis] {
                return false;
            }
            continue;
        }
        let (a, b) = ((min[axis] - from) / way, (max[axis] - from) / way);
        enter = enter.max(a.min(b));
        leave = leave.min(a.max(b));
    }
    enter <= leave
}

/// What blows did to doors and placeables this step, for the scripts.
#[derive(Resource, Default)]
pub(crate) struct Battered(pub Vec<BlowTaken>);

/// A blow a door or placeable took.
#[derive(Debug, Clone, Copy)]
pub(crate) struct BlowTaken {
    pub object: SimId,
    pub by: SimId,
    /// A weapon's attack (`OnMeleeAttacked`): a script's or a blast's
    /// damage only damages, as the executables raise the attacked event
    /// from an attack's resolution and never from a damage effect (TSL's
    /// 103per airlock blows only when attacked, not when a floating mine
    /// goes off beside it).
    pub attacked: bool,
    /// Whole hit points lost (none for a weapon's blow its hardness turned).
    pub lost: u16,
    pub broke: bool,
    /// The blow's damage broke a door. Both games' damage handlers open a
    /// door whose hit points are gone through the routine every opening
    /// goes through, with the attacker as the opener. The door's `OnOpen`
    /// runs and `GetLastOpenedBy` names the attacker. Its `OnDeath` does
    /// not run, because only a death effect raises it for a door.
    pub opened: bool,
    /// A death effect killed a placeable. Both games take a placeable that
    /// a death effect kills out of its area once its death animation has
    /// played (TSL's executable posts the destroy event 2 s on), so nothing
    /// blocks the way where it stood: the Therangen obelisk in Ajunta
    /// Pall's tomb (`k_pkor_ther_dest`, issue 618).
    pub removed: bool,
}

/// How a blow on an object is resolved: a body of defence
/// `bashing::OBJECT_DEFENCE` over the base, `hardness` resisted of every
/// damage type, `most` hit points (what a push is weighed against).
fn stand_in(hardness: u8, most: i32, book: &rules::RuleBook) -> Sheet {
    Sheet {
        defence: book.interaction.bashing.object_defence,
        max_hp: most.clamp(1, i32::from(u16::MAX)) as u16,
        guards: Guards {
            immunity: [0; DAMAGE_TYPES],
            resist: [hardness; DAMAGE_TYPES],
        },
        ..Sheet::commoner()
    }
}

/// What `source` may do to `facts` as `state` leaves it, by a party member
/// (`party`) or not, a script's blow (`ordered`: a bash, an attack of the
/// object) or not, on what the party attacks (`attacked`, `attackable`) or
/// not: whether it is hurt at all.
pub(crate) fn hurts(
    source: &Source,
    facts: &ObjectData,
    state: &ObjectState,
    party: bool,
    (ordered, attacked): (bool, bool),
) -> bool {
    // A static door never breaks: its collision has no way open.
    let scenery = facts.is_static_door();
    if facts.toughness.plot || scenery || state.broken(facts) || state.hit_points(facts).is_none() {
        return false;
    }
    if source.is_scripted() {
        true
    } else if source.is_weapon_like() {
        // A script's blow lands locked or not: a bash is asked only of
        // what is locked, an attack of an object of anything that breaks
        // (`script::Thing::breakable`).
        ordered || party && (state.bashable(facts) || attacked)
    } else if source.is_blast() {
        // A blast attacks nothing: it breaks only what may be bashed.
        ordered || party && state.bashable(facts)
    } else {
        false
    }
}

/// Hundredths of a hit point `lost` (whole points at most `now`) as
/// `facts` lets them land: held at 1 for `Min1HP`. Returns the whole
/// points lost and whether it broke.
pub(crate) fn land(facts: &ObjectData, state: &mut ObjectState, lost: i32) -> (u16, bool) {
    let Some((now, _)) = state.hit_points(facts) else {
        return (0, false);
    };
    let floor = if facts.toughness.min_one_hp { 1 } else { 0 };
    // A death effect's blow is `i32::MAX` hundredths: rounded without
    // overflowing, it takes every hit point left.
    let whole = (lost.saturating_add(50) / 100).clamp(0, (now - floor).max(0));
    let whole = u16::try_from(whole).unwrap_or(u16::MAX);
    state.damage = state.damage.saturating_add(whole);
    (whole, state.broken(facts))
}

/// Breaks `state`'s object open: unlocked, a shut door opened away from
/// `from` (metres), a container open, any other placeable dead. A placeable
/// that a death effect killed (`death`) is dead even when it holds items,
/// as the executables play its death animation and then remove it. Returns
/// whether it was a door.
fn break_open(
    facts: &ObjectData,
    state: &mut ObjectState,
    from: Option<[f32; 3]>,
    death: bool,
) -> bool {
    state.lock = lock::UNLOCKED;
    match facts.kind {
        ObjectKind::Door if state.state == 0 => {
            state.open_by_other(facts.opening(from), facts.open_ms)
        }
        ObjectKind::Placeable if facts.container && !death => state.state = look::OPEN,
        ObjectKind::Placeable => state.state = look::DEAD,
        _ => {}
    }
    facts.kind == ObjectKind::Door
}

#[allow(clippy::type_complexity, clippy::too_many_arguments)]
pub(super) fn objects(
    clock: Res<Clock>,
    (level, rulebook, hooks, mod_components): (
        Res<Static>,
        Res<super::RuleBookRes>,
        Res<crate::hooks::Hooks>,
        Res<crate::components::ModComponentTables>,
    ),
    mut streams: ResMut<Streams>,
    mut battering: ResMut<Battering>,
    mut battered: ResMut<Battered>,
    mut scripts: ResMut<super::scripts::Scripts>,
    mut actors: Query<(
        &Id,
        Option<&Avatar>,
        Option<&Object>,
        Option<&PlayerSheet>,
        &mut Player,
        &Fighting,
    )>,
    mut objects: Query<(&Id, &mut Object), Without<Player>>,
) {
    battered.0.clear();
    let mut blows = std::mem::take(&mut battering.0);
    // Prediction shows no damage (I22 C20).
    if clock.reason == StepReason::Predict {
        return;
    }
    // The scripts' bashes of the last step (kept in their state, so a
    // snapshot between carries them).
    blows.extend(
        std::mem::take(&mut scripts.state.bashes)
            .into_iter()
            .map(|(door, by)| Bash {
                struck: Struck::Id(SimId(door)),
                attacker: SimId(by),
                source: None,
            }),
    );
    if blows.is_empty() {
        return;
    }
    let lent = super::lent(&scripts.state.party);
    // Who struck a script's bash, with what: they swing.
    let mut swings = Vec::new();
    for Bash {
        struck,
        attacker: by,
        source,
    } in blows
    {
        let found = objects.iter_mut().find(|(id, object)| match struck {
            Struck::Id(struck) => id.0 == struck,
            Struck::Entity(index) => object.index == index,
        });
        let Some((id, mut object)) = found else {
            continue;
        };
        let target = id.0;
        let Some(facts) = object.facts.clone() else {
            continue;
        };
        let attacker = actors.iter().find(|(id, ..)| id.0 == by);
        let party = attacker
            .is_some_and(|(_, avatar, _, _, _, fighting)| super::in_party(avatar, &fighting.0));
        let book = &rulebook.0;
        let sheet = attacker.map(|(_, _, object, sheet, _, fighting)| {
            crate::combat::effects::sheet_now_with_rules(
                super::sheet_of(sheet, object),
                &fighting.0,
                clock.time_ms,
                book,
            )
        });
        // A script's bash: one KOTOR attack of what is in hand (a round's,
        // its pace 1).
        let ordered = source.is_none();
        let weapon = (attacker.zip(sheet.as_ref()))
            .map_or(crate::combat::Weapon::UNARMED, |((.., fighting), sheet)| {
                super::held_with_rules(sheet, &fighting.0, book)
            });
        let source = source.unwrap_or(Source::Weapon {
            weapon,
            cadence_ms: damage::whole_cadence_ms(book),
            share: 1000,
            area: false,
            second: None,
            sure: false,
        });
        // An attack on a placeable the party attacks is a blow of a body a
        // seat plays (`world::played`) that aims at it, or an explicit
        // Classic RTwP targeted attack (`Source::PreResolved`): a companion's
        // sweep or a stray shot at Malak that crosses a stasis tank does not
        // kill its Jedi.
        let aimed = matches!(source, Source::PreResolved(_))
            || attacker.is_some_and(|(id, avatar, _, _, player, _)| {
                super::played(id.0, avatar, lent) && aims_at(&player.0, &facts)
            });
        let attacked =
            aimed && Regard::of(&level.0, &scripts.state).attacks(target, &facts, &object.state);
        if !hurts(&source, &facts, &object.state, party, (ordered, attacked)) {
            // A party member's weapon on a `Plot` placeable it attacks is an
            // attack still: its script runs though it is not hurt.
            if party && attacked && source.is_weapon_like() {
                battered.0.push(BlowTaken {
                    object: target,
                    by,
                    attacked: true,
                    lost: 0,
                    broke: false,
                    opened: false,
                    removed: false,
                });
            }
            continue;
        }
        if ordered {
            swings.push((by, weapon.delivery));
        }
        let most = facts.hit_points.map_or(1, |(_, most)| most);
        let blow = Blow {
            attacker: Some(by),
            relation: Relation::Hostile,
            source,
            location: Location::None,
            direction: None,
            sneak: 0,
            aim: 0,
        };
        // Lightsabers (and weapons with TSL's Door Sabering) bypass non-plot
        // hardness (TSL's Onderon Sky Ramp force fields have Hardness 125).
        let held_weapon = source.weapon().or_else(|| {
            matches!(source, Source::PreResolved(pre) if pre.weapon_like).then_some(weapon)
        });
        let saber = held_weapon.is_some_and(|weapon| {
            matches!(weapon.delivery, Delivery::Saber(_))
                || weapon.traits & weapon_traits::DOOR_SABERING != 0
        });
        let hardness = if saber { 0 } else { facts.toughness.hardness };
        let assessed = damage::assess_with_rules(
            &blow,
            sheet.as_ref(),
            &stand_in(hardness, most, book),
            level.0.friendly_fire,
            level.0.game(),
            &mut streams.authority,
            book,
            crate::hooks::DamageSite {
                hooks: &hooks.damage,
                target,
                effects: None,
                now: clock.time_ms,
                spell: 0,
                components: Some(&mod_components),
                writes: None,
            },
        );
        let worth = match held_weapon {
            // TSL's Door Cutting (the plasma torch): a hit takes all its
            // hit points, whatever its hardness.
            Some(weapon) if weapon.traits & weapon_traits::DOOR_CUTTING != 0 => {
                object
                    .state
                    .hit_points(&facts)
                    .map_or(0, |(now, _)| now.max(0))
                    * 100
            }
            _ if matches!(source, Source::PreResolved(_)) => assessed.damage,
            _ if source.is_attack() => assessed
                .damage
                .saturating_mul(book.interaction.bashing.times),
            _ => assessed.damage,
        };
        let (lost, broke) = land(&facts, &mut object.state, worth);
        // A weapon's blow that its hardness turned is an attack still: its
        // `OnMeleeAttacked` runs (TSL's Peragus med bay door barks for a
        // plasma torch), its `OnDamaged` not.
        if lost == 0 && !source.is_weapon_like() {
            continue;
        }
        // A death effect breaks a door without opening it through the
        // opening routine: KOTOR raises the door's `OnDeath` for it instead.
        let death = source.is_death();
        let opened = broke && {
            let from =
                attacker.map(|(.., player, _)| math::scale(player.0.origin, collision::UNIT));
            let door = break_open(&facts, &mut object.state, from, death);
            door && !death
        };
        battered.0.push(BlowTaken {
            object: target,
            by,
            attacked: source.is_weapon_like(),
            lost,
            broke,
            opened,
            removed: broke && death && facts.kind == ObjectKind::Placeable,
        });
    }
    for (by, delivery) in swings {
        if let Some((.., mut player, _)) = actors.iter_mut().find(|(id, ..)| id.0 == by) {
            crate::motion::react(&mut player.0, &level.0.anims, swing(delivery), true);
        }
    }
}

/// The move a script's bash plays with `delivery` in hand: a punch, a
/// blade's stroke from above, a gun's fire.
fn swing(delivery: Delivery) -> Anim {
    match delivery {
        Delivery::Unarmed => Anim::BOTH_MELEE1,
        Delivery::Blaster(_) => Anim::BOTH_ATTACK3,
        Delivery::Baton | Delivery::Melee | Delivery::Saber(_) => Anim::BOTH_A1_T__B_,
    }
}

#[cfg(feature = "probes")]
mod probes;
#[cfg(feature = "probes")]
pub use probes::probes;
