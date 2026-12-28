//! Falling, getting up and reviving (`docs/FALLING.md`). At 0 HP a party
//! member is downed, not dead (`combat::damage::apply`). Each step on
//! the authority, after the step's hits (`falls`), in order:
//!
//! 1. one down that left the party gets up at once;
//! 2. the whole party down since a step before is the loss
//!    (`Snapshot::lost`; a script's `EndGame` with its death screen is one
//!    too), final until the world is replaced: the step it falls, the
//!    module's `Mod_OnPlrDeath` may raise a player first;
//! 3. the revives chosen in the target block (`Action::Revive`) begin on
//!    their bodies;
//! 4. the revives under way go on, finish or break off;
//! 5. new revives start: a seat's acting body holding use with a downed
//!    party member ahead in reach, the nearest;
//! 6. out of combat (`super::InCombat`), the downed get up with `RISE_HP`.
//!
//! A project can want something else than the loss (`defeat`).

use bevy_ecs::prelude::*;

use super::{Avatar, Clock, Fighting, Id, Object, Player, PlayerSheet};
use super::{Inputs, Static, containers, in_party, party, sheet_of};
use crate::action::Action;
use crate::combat::fighter::{Fighter, FighterSimExt as _, Revive};
use crate::combat::sheet::{races, skills};
use crate::input::{Seat, TickInput, buttons};
use crate::math::{self, scale};
use crate::motion::{self, AnimTable, MotionState};
use crate::notice::{Notice, Notices};
use crate::snapshot::SimId;

/// When the whole party went down (sim ms): final until the world is
/// replaced (a reload, `Snapshot::lost`).
#[derive(Resource, Default)]
pub(crate) struct Lost(pub Option<u64>);

/// The seats whose use this step is a revive's (bit n for seat n):
/// `interact` uses nothing for them.
#[derive(Resource, Default, Clone)]
pub(crate) struct Reviving(pub u64);

/// How long an untrained player holds use to revive (ms).
pub const REVIVE_MS: u32 = rules::downed::revive::MS;
/// What each rank of Treat Injury (Repair, reviving a droid) takes off it.
pub const REVIVE_RANK_MS: u32 = rules::downed::revive::RANK_MS;
/// The shortest revive.
pub const REVIVE_MIN_MS: u32 = rules::downed::revive::LEAST_MS;
/// What the downed get up with, in hundredths.
pub const RISE_HP: i32 = rules::downed::rising::RISE_HP;
/// The least time down before the fight's end gets one up.
pub const DOWN_MIN_MS: u64 = rules::downed::rising::DOWN_MIN_MS;

/// A character's row as `falls` reads it.
type Row<'a> = (
    &'a Id,
    Option<&'a Avatar>,
    Option<&'a Object>,
    Option<&'a PlayerSheet>,
    Mut<'a, Player>,
    Mut<'a, Fighting>,
);

/// See the module documentation. On the authority, after `hurt`.
#[allow(clippy::type_complexity, clippy::too_many_arguments)]
pub(super) fn falls(
    clock: Res<Clock>,
    inputs: Res<Inputs>,
    level: Res<Static>,
    (in_combat, rulebook, hooks, party_view): (
        Res<super::InCombat>,
        Res<super::RuleBookRes>,
        Res<crate::hooks::Hooks>,
        Option<Res<sim_world::UniversePartyView>>,
    ),
    scripts: Res<super::scripts::Scripts>,
    mut notices: ResMut<Notices>,
    (mut lost, mut reviving, mut helped): (
        ResMut<Lost>,
        ResMut<Reviving>,
        ResMut<sim_world::Helped>,
    ),
    mut actors: Query<(
        &Id,
        Option<&Avatar>,
        Option<&Object>,
        Option<&PlayerSheet>,
        &mut Player,
        &mut Fighting,
    )>,
    riders: Query<&Id, With<sim_world::craft::Attached>>,
) {
    let book = &rulebook.0;
    let can_lose = hooks.session.defeat == sim_core::campaign::DefeatRule::LoadSave;
    reviving.0 = 0;
    let now = clock.time_ms;
    let mut rows: Vec<Row> = actors.iter_mut().collect();
    rows.sort_by_key(|(id, ..)| id.0);
    let party: Vec<usize> = (0..rows.len())
        .filter(|&at| in_party(rows[at].1, &rows[at].5.0))
        .collect();
    let anims = &level.0.anims;
    // One down that left the party gets up at once: only the party is
    // revived and gets up.
    for at in (0..rows.len()).filter(|at| !party.contains(at)) {
        let (.., player, fighting) = &mut rows[at];
        if fighting.0.downed() {
            stand_with_rules(&mut player.0, &mut fighting.0, anims, now, book);
        }
    }
    if let Some(arena) = level.0.arena_rules() {
        let seats = acting(&rows, super::lent(&scripts.state.party));
        arena_downs(&mut rows, &seats, &inputs.0, anims, now);
        let aboard: Vec<SimId> = riders.iter().map(|id| id.0).collect();
        arena_falls(arena, &mut rows, (&party, &aboard), anims, now, book);
        return;
    }
    // The step after the last fell: the module's `Mod_OnPlrDeath`, raised
    // the step a player falls, may raise them first (`scripts`).
    // A death has no fall's time: its blow's event, this tick, says so.
    // One who wakes by itself after a while is not lost.
    let down = |at: usize| {
        let fighter = &rows[at].5.0;
        if fighter.faint.is_some_and(|faint| faint.until_ms.is_some()) {
            return false;
        }
        let now_fell = match &fighter.fallen {
            Some(fallen) => fallen.since_ms >= now,
            None => fighter
                .newest()
                .next()
                .is_some_and(|event| event.tick >= clock.tick),
        };
        !fighter.alive() && !now_fell
    };
    if can_lose && lost.0.is_none() && !party.is_empty() && party.iter().all(|&at| down(at)) {
        lost.0 = Some(now);
    }
    if lost.0.is_some() {
        // Nobody revives the lost, and nobody gets up.
        for &at in &party {
            if let Some(fallen) = &mut rows[at].5.0.fallen {
                fallen.revive = None;
            }
        }
        return;
    }
    let seats = acting(&rows, super::lent(&scripts.state.party));
    let changed = &*scripts.state.reputation;
    chosen(
        &mut rows,
        (&seats, changed),
        &inputs.0,
        now,
        &mut notices.0,
        book,
    );
    let done = revive(
        &mut rows,
        (&seats, changed),
        anims,
        now,
        &mut reviving.0,
        book,
    );
    if changed.allegiances.is_some() {
        helped.0.extend(done);
    }
    let any_in_combat = in_combat.0 || party_view.as_deref().is_some_and(|v| v.any_in_combat);
    if !any_in_combat {
        let down_min_ms = book.downed.rising.down_min_ms;
        for &at in &party {
            let (id, .., player, fighting) = &mut rows[at];
            let due = fighting
                .0
                .fallen
                .is_some_and(|fallen| now >= fallen.since_ms + down_min_ms);
            if due && !defeat::is_held(id.0, &fighting.0) {
                stand_with_rules(&mut player.0, &mut fighting.0, anims, now, book);
            }
        }
    }
}

/// How long after an arena's `down` order the body is revived where it
/// lies (ms): its death played out and held a moment.
pub const ARENA_REVIVE_MS: u32 = 7_000;

/// The arena's `down N` orders (`ArenaOrder::Down`): each seat's standing
/// body falls in JA's death N, a revive by itself under way that gets it up
/// where it lies (`arena_falls`), past the respawn.
fn arena_downs(
    rows: &mut [Row],
    seats: &[(Seat, usize)],
    inputs: &TickInput,
    anims: &AnimTable,
    now: u64,
) {
    for (seat, action) in inputs.actions() {
        let Action::Arena(crate::action::ArenaOrder::Down(n)) = action else {
            continue;
        };
        let Some(&(_, at)) = seats.iter().find(|(own, _)| own == seat) else {
            continue;
        };
        let first = motion::Anim::BOTH_DEATH1.index();
        let death = (1..=19)
            .contains(n)
            .then(|| motion::Anim::from_index(first + u16::from(*n) - 1))
            .flatten();
        let (id, .., player, fighting) = &mut rows[at];
        let Some(death) = death.filter(|_| fighting.0.alive()) else {
            continue;
        };
        fighting.0.fall(now);
        if let Some(fallen) = &mut fighting.0.fallen {
            fallen.revive = Some(Revive {
                by: id.0,
                from_ms: now,
                needs_ms: ARENA_REVIVE_MS,
            });
        }
        player.0.flags |= motion::motion_flags::DEAD;
        motion::react(&mut player.0, anims, death, false);
    }
}

/// An arena's falls (`super::arena`): a body under the pit's floor dies
/// there (the party's goes down), except for those `aboard` of a vehicle. The
/// party's down come back whole at
/// the respawn point once they have lain `respawn_ms`; one an order downed
/// (`arena_downs`) gets up where it lies once its revive is done.
fn arena_falls(
    arena: &super::arena::Rules,
    rows: &mut [Row],
    (party, aboard): (&[usize], &[SimId]),
    anims: &AnimTable,
    now: u64,
    book: &rules::RuleBook,
) {
    let pit = arena.pit / collision::UNIT;
    for (at, (id, .., player, fighting)) in rows.iter_mut().enumerate() {
        let fighter = &mut fighting.0;
        if player.0.origin[2] >= pit || !fighter.alive() || aboard.contains(&id.0) {
            continue;
        }
        if party.contains(&at) {
            fighter.fall(now);
        } else {
            fighter.hp = 0;
            fighter.life = crate::combat::Life::Dead;
            (fighter.fallen, fighter.faint, fighter.lock) = (None, None, None);
        }
        player.0.flags |= motion::motion_flags::DEAD;
    }
    for (seat_idx, &at) in party.iter().enumerate() {
        let (_, _, object, sheet, player, fighting) = &mut rows[at];
        let revived = fighting
            .0
            .fallen
            .and_then(|fallen| fallen.revive)
            .is_some_and(|revive| now >= revive.from_ms + u64::from(revive.needs_ms));
        if revived {
            stand_with_rules(&mut player.0, &mut fighting.0, anims, now, book);
            continue;
        }
        let due = fighting.0.fallen.is_some_and(|fallen| {
            fallen.revive.is_none() && now >= fallen.since_ms + arena.respawn_ms
        });
        if !due {
            continue;
        }
        let sheet = sheet_of(*sheet, *object);
        let fighter = &mut fighting.0;
        fighter.rise(i32::from(sheet.max_hp) * 100, now);
        fighter.fp = i32::from(sheet.pool()) * 100;
        // Standing on the point: its box's origin over the soles.
        let mut origin = scale(arena.respawn, 1.0 / collision::UNIT);
        if party.len() > 4 {
            let [dx, dy] = super::state::spawn_offset_m(seat_idx as u8, party.len() as u8);
            origin[0] += dx / collision::UNIT;
            origin[1] += dy / collision::UNIT;
        }
        origin[2] += 0.125 - motion::SOLE_Z;
        player.0 = MotionState::standing(origin, arena.yaw);
    }
}

/// Up again (I30 P11): `rise_hp`, the fall's pose given up for the get-up
/// from the side it lies on (`death::getup`), reading a live [`rules::RuleBook`].
pub(super) fn stand_with_rules(
    player: &mut MotionState,
    fighter: &mut Fighter,
    anims: &AnimTable,
    now: u64,
    book: &rules::RuleBook,
) {
    get_up(player, fighter, anims, book.downed.rising.rise_hp, now);
}

/// `stand` with `hp` hundredths: a droid's stim dart's revive too.
pub(super) fn get_up(
    player: &mut MotionState,
    fighter: &mut Fighter,
    anims: &AnimTable,
    hp: i32,
    now: u64,
) {
    fighter.rise(hp, now);
    player.flags &= !motion::motion_flags::DEAD;
    let getup = crate::combat::death::getup(player.legs.anim);
    motion::react(player, anims, getup.anim, false);
}

/// The buttons that break a revive off: any action. A blaster's [Feat
/// attack] breaks it too (`Command::attacks`).
pub const ACTING: u16 = buttons::ATTACK
    | buttons::ALT_ATTACK
    | buttons::FORCE_GRIP
    | buttons::FORCE_POWER
    | buttons::FORCE_LIGHTNING
    | buttons::FORCE_DRAIN
    | buttons::GRENADE
    | buttons::MEDPAC
    | buttons::SHIELD
    | buttons::STIM;

/// Whether `reviver` holds a revive this step, by the command it acted on
/// (`Fighter::last_command`: none while stunned): use held (`USE_HELD`:
/// the target block's hold, or `--moves`' `use`), standing still, no
/// action, not knocked down. `USE` alone holds nothing.
pub(super) fn holding(reviver: &Fighter) -> bool {
    let command = &reviver.last_command;
    reviver.alive()
        && !reviver.saber.floored()
        && command.buttons & buttons::USE_HELD != 0
        && command.buttons & ACTING == 0
        && !command.attacks()
        && (command.forward, command.right, command.up) == (0, 0, 0)
}

/// How far across the floor (metres) `downed` lies ahead of `reviver`,
/// when within reach (`containers::ahead`).
fn ahead(reviver: &MotionState, downed: &MotionState, book: &rules::RuleBook) -> Option<f32> {
    let (forward, _, _) = math::angle_vectors(reviver.view);
    let me = scale(reviver.origin, collision::UNIT);
    let lies = scale(downed.origin, collision::UNIT);
    containers::ahead_with_rules(me, [forward[0], forward[1]], lies, book)
}

/// Each seat's acting body (`super::acting_body`: its avatar, the
/// companion it drives, or the companion leading) by its row, in seat
/// order.
fn acting(rows: &[Row], lent: Option<SimId>) -> Vec<(Seat, usize)> {
    let mut seats: Vec<(Seat, usize)> = rows
        .iter()
        .filter_map(|(id, avatar, ..)| {
            let seat = (*avatar)?.0;
            let body = super::acting_body(seat, id.0, lent);
            let at = rows.binary_search_by_key(&body, |(id, ..)| id.0).ok()?;
            Some((seat, at))
        })
        .collect();
    seats.sort();
    seats.dedup_by_key(|(seat, _)| *seat);
    seats
}

/// The revive by the body at row `by` of the downed at row `at`, begun
/// now unless one is under way: as long as the reviver's Treat Injury
/// (Repair, for a droid) has it.
fn begin(rows: &mut [Row], by: usize, at: usize, now: u64, book: &rules::RuleBook) {
    let droid = sheet_of(rows[at].3, rows[at].2).race == races::DROID;
    let skill = if droid {
        skills::REPAIR
    } else {
        skills::TREAT_INJURY
    };
    let rank = sheet_of(rows[by].3, rows[by].2).skill(skill).clamp(0, 255) as u8;
    let needs_ms = revive_ms_with_rules(rank, book);
    let reviver = rows[by].0.0;
    if let Some(fallen) = &mut rows[at].5.0.fallen
        && fallen.revive.is_none()
    {
        fallen.revive = Some(Revive {
            by: reviver,
            from_ms: now,
            needs_ms,
        });
    }
}

/// The revives chosen in the target block (`Action::Revive`), in the
/// order sent: each begins on its body, the seat's body letting go of any
/// other it revives, when the body is a downed party member ahead in reach
/// that no other revives and that the rules of a duel or a war let it help;
/// else the seat is told why not.
fn chosen(
    rows: &mut [Row],
    (seats, changed): (&[(Seat, usize)], &crate::module::Adjustments),
    inputs: &TickInput,
    now: u64,
    notices: &mut Vec<(Seat, Notice)>,
    book: &rules::RuleBook,
) {
    for (seat, action) in inputs.actions() {
        let Action::Revive(body) = action else {
            continue;
        };
        let Some(&(_, by)) = seats.iter().find(|(own, _)| own == seat) else {
            continue;
        };
        let reviver = rows[by].0.0;
        let at = rows.binary_search_by_key(body, |(id, ..)| id.0).ok();
        let refused = match at {
            Some(at) if rows[at].5.0.downed() => {
                let other = rows[at]
                    .5
                    .0
                    .fallen
                    .and_then(|fallen| fallen.revive)
                    .is_some_and(|revive| revive.by != reviver);
                if other || !changed.lets_help(reviver.0, body.0) {
                    Some(Notice::CannotRevive)
                } else if !rows[by].5.0.alive()
                    || ahead(&rows[by].4.0, &rows[at].4.0, book).is_none()
                {
                    Some(Notice::OutOfReach)
                } else {
                    None
                }
            }
            _ => Some(Notice::CannotRevive),
        };
        match (refused, at) {
            (Some(notice), _) => notices.push((*seat, notice)),
            (None, Some(at)) => {
                for (id, .., fighting) in rows.iter_mut() {
                    if let Some(fallen) = &mut fighting.0.fallen
                        && id.0 != *body
                        && fallen.revive.is_some_and(|revive| revive.by == reviver)
                    {
                        fallen.revive = None;
                    }
                }
                begin(rows, by, at, now, book);
            }
            (None, None) => {}
        }
    }
}

/// The revives (see the module documentation, 4 and 5). It gives who got
/// whom up in this step.
fn revive(
    rows: &mut [Row],
    (seats, changed): (&[(Seat, usize)], &crate::module::Adjustments),
    anims: &AnimTable,
    now: u64,
    reviving: &mut u64,
    book: &rules::RuleBook,
) -> Vec<(SimId, SimId)> {
    let mut done = Vec::new();
    let seat_of = |by: usize| {
        seats
            .iter()
            .find(|(_, at)| *at == by)
            .map(|(seat, _)| *seat)
    };
    // Under way: on, done or broken off.
    for at in 0..rows.len() {
        let Some(revive) = rows[at].5.0.fallen.and_then(|fallen| fallen.revive) else {
            continue;
        };
        if revive.by == rows[at].0.0 {
            continue;
        }
        let by = rows.binary_search_by_key(&revive.by, |(id, ..)| id.0).ok();
        let keeps = by.and_then(|by| {
            let reviver = &rows[by];
            // A hit landed since it began (one in the step it began came
            // before it: `hurt` runs first).
            let hurt = reviver
                .5
                .0
                .last_attacker
                .is_some_and(|(_, when)| when > revive.from_ms);
            let seat = seat_of(by)?;
            let on = !hurt
                && holding(&reviver.5.0)
                && ahead(&reviver.4.0, &rows[at].4.0, book).is_some();
            on.then_some(seat)
        });
        let (id, .., player, fighting) = &mut rows[at];
        match keeps {
            None => {
                if let Some(fallen) = &mut fighting.0.fallen {
                    fallen.revive = None;
                }
            }
            Some(seat) => {
                *reviving |= party::bit(seat);
                if now >= revive.from_ms + u64::from(revive.needs_ms) {
                    stand_with_rules(&mut player.0, &mut fighting.0, anims, now, book);
                    done.push((revive.by, id.0));
                }
            }
        }
    }
    // New ones, in seat order: the nearest downed party member ahead.
    for &(seat, by) in seats {
        let bit = party::bit(seat);
        if *reviving & bit != 0 || !holding(&rows[by].5.0) {
            continue;
        }
        let nearest = (0..rows.len())
            .filter(|&at| rows[at].5.0.downed())
            .filter(|&at| changed.lets_help(rows[by].0.0.0, rows[at].0.0.0))
            .filter_map(|at| ahead(&rows[by].4.0, &rows[at].4.0, book).map(|far| (far, at)))
            .min_by(|a, b| a.0.total_cmp(&b.0));
        let Some((_, at)) = nearest else { continue };
        // Its use is spent here, revive or wait: it opens nothing behind.
        *reviving |= bit;
        begin(rows, by, at, now, book);
    }
    done
}

/// How long a reviver of rank `rank` holds use (ms).
pub fn revive_ms(rank: u8) -> u32 {
    revive_ms_with_rules(rank, &rules::DEFAULTS)
}

/// [`revive_ms`] reading a live [`rules::RuleBook`].
pub fn revive_ms_with_rules(rank: u8, book: &rules::RuleBook) -> u32 {
    let rev = &book.downed.revive;
    rev.ms
        .saturating_sub(rev.rank_ms * u32::from(rank))
        .max(rev.least_ms)
}

pub(super) mod defeat;
#[cfg(feature = "probes")]
mod probes;
#[cfg(feature = "probes")]
pub use probes::probes;
