//! The AI pilots of crafts.
//!
//! A craft with a [`CraftPilot`] flies by itself for as long as no player steers
//! it. What the pilot wants to do is decided now and then ([`vehicle_pilots`]), and only on
//! the authority. In every tick the pilot then moves the same controls that a
//! player has ([`vehicle_steer`]). How a pilot decides and how it flies comes from the
//! crates that plug into the engine (`vehicle_api::PilotModel`).

use bevy_ecs::prelude::{Query, Res, ResMut};
use bevy_ecs::system::{ParamSet, SystemParam};
use sim_core::SimId;
use sim_core::math::fmin;
use sim_world::craft::{
    AttachSlot, Attached, CraftBody, CraftPilot, CraftStats, CraftSystems, Seats,
};
use sim_world::object::{Side, relation};
use sim_world::{Clock, CombatLevel, FactionReputation, Fighting, Id, in_party};
use vehicle_api::{GunReach, PilotDef, PilotView, SeenCraft, VehicleCatalog, VehicleDef};

use super::scripts::Scripts;
use super::{Avatar, Static, StepReason, Streams};
use crate::combat::damage::Relation;
use crate::combat::sheet::factions;

/// A pilot decides in every tenth tick. The ticks of the crafts of a cell are
/// spread, so that not all of them decide in the same one.
const PLAN_TICKS: u64 = 10;

/// Everything that a craft is for an AI pilot.
type Crafts<'w, 's> = Query<
    'w,
    's,
    (
        &'static Id,
        &'static CraftBody,
        Option<&'static Seats>,
        Option<&'static CraftSystems>,
        Option<&'static CraftStats>,
        Option<&'static CraftPilot>,
    ),
>;

/// What the pilots of a cell look at.
#[derive(SystemParam)]
pub(super) struct Sky<'w, 's> {
    clock: Res<'w, Clock>,
    level: Res<'w, Static>,
    combat: Res<'w, CombatLevel>,
    reputation: Res<'w, FactionReputation>,
    scripts: Res<'w, Scripts>,
    people: Query<'w, 's, (&'static Id, Option<&'static Avatar>, &'static Fighting)>,
}

/// A craft with the side that it is on.
struct Flown<'a> {
    seen: SeenCraft<'a>,
    side: Option<Side>,
    stats: Option<CraftStats>,
    guns: Option<GunReach>,
    pilot: Option<CraftPilot>,
}

impl Sky<'_, '_> {
    /// Every craft of the cell, by rising number. A craft with a pilot that a
    /// player steers now, that is held by another craft or that is out of action
    /// has none in this list.
    fn crafts<'c>(&self, catalog: &'c VehicleCatalog, crafts: &Crafts<'_, '_>) -> Vec<Flown<'c>> {
        let lent = super::lent(&self.scripts.state.party);
        let mut list: Vec<Flown<'c>> = (crafts.iter())
            .filter_map(|(id, craft, seats, systems, stats, pilot)| {
                let vehicle = catalog.vehicle(craft.class)?;
                let crew: Vec<(SimId, bool, Option<u8>, bool)> = (seats.iter())
                    .flat_map(|seats| &seats.0)
                    .filter_map(|seat| {
                        self.people
                            .iter()
                            .find(|who| Some(who.0.0) == seat.occupant)
                    })
                    .map(|(id, avatar, fighting)| {
                        let is_played =
                            super::keyed_by(avatar.map(|avatar| avatar.0), id.0, lent).is_some();
                        let party = in_party(avatar, &fighting.0);
                        (id.0, party, fighting.0.faction, is_played)
                    })
                    .collect();
                let party = crew.iter().any(|(_, party, ..)| *party);
                let faction = (pilot.map(|pilot| pilot.faction))
                    .or_else(|| crew.iter().find_map(|(.., faction, _)| *faction));
                let steers = (seats.and_then(|seats| seats.0[vehicle.steering(seats)?].occupant))
                    .is_some_and(|pilot| crew.iter().any(|who| who.0 == pilot && who.3));
                let is_disabled = vehicle.is_disabled(systems);
                let rests = steers || is_disabled || craft.contact.craft().is_some();
                Some(Flown {
                    seen: SeenCraft {
                        id: id.0,
                        body: craft.body,
                        vehicle,
                        is_foe: false,
                        is_disabled,
                    },
                    side: (party || faction.is_some()).then(|| Side {
                        id: id.0.0,
                        faction: faction.unwrap_or(factions::NEUTRAL),
                        party,
                    }),
                    stats: stats.copied(),
                    guns: systems.and_then(|systems| guns(catalog, vehicle, systems)),
                    pilot: pilot.copied().filter(|_| !rests),
                })
            })
            .collect();
        list.sort_unstable_by_key(|craft| craft.seen.id);
        list
    }

    /// Whether the side `a` attacks the side `b`. A level without the tables of a
    /// game knows only that the hostile factions attack the party.
    fn attacks(&self, a: Side, b: Side) -> bool {
        let repute = self.combat.repute.as_ref();
        let Some(repute) = repute.filter(|repute| !repute.rows.is_empty()) else {
            let hostile = |side: Side| {
                !side.party && [factions::HOSTILE_1, factions::HOSTILE_2].contains(&side.faction)
            };
            return hostile(a) && b.party || a.party && hostile(b);
        };
        let standing = repute.with(&self.reputation.0);
        relation(Some(standing), a, b) == Relation::Hostile
    }

    /// What the pilot at `at` sees: the other crafts, each with whether it is an
    /// enemy.
    fn others<'c>(&self, crafts: &[Flown<'c>], at: usize) -> Vec<SeenCraft<'c>> {
        let own = crafts[at].side;
        (crafts.iter().enumerate())
            .filter(|(nth, _)| *nth != at)
            .map(|(_, other)| SeenCraft {
                is_foe: (own.zip(other.side)).is_some_and(|(own, other)| self.attacks(own, other)),
                ..other.seen
            })
            .collect()
    }
}

/// What the guns can do that the pilot's attack button fires. The slowest and the
/// shortest of them counts.
fn guns(
    catalog: &VehicleCatalog,
    vehicle: &VehicleDef,
    systems: &CraftSystems,
) -> Option<GunReach> {
    let group = vehicle.seats[vehicle.pilot_seat()?].guns().next()?;
    (systems.parts.iter())
        .filter(|part| part.on && part.integrity > 0)
        .filter_map(|part| {
            let hardpoint = (vehicle.hardpoints.iter()).find(|h| h.id == part.hardpoint)?;
            let shot = &catalog.gun(part.part)?.shot.record;
            (hardpoint.record.group == group).then(|| GunReach {
                speed_m_s: shot.speed_m_s,
                reach_m: shot.speed_m_s * shot.life_ms as f32 / 1_000.0,
            })
        })
        .reduce(|a, b| GunReach {
            speed_m_s: fmin(a.speed_m_s, b.speed_m_s),
            reach_m: fmin(a.reach_m, b.reach_m),
        })
}

/// Runs `with` for every pilot of `crafts` that flies now.
fn each(
    sky: &Sky<'_, '_>,
    catalog: &VehicleCatalog,
    crafts: &[Flown<'_>],
    is_due: impl Fn(SimId) -> bool,
    mut with: impl FnMut(&PilotDef, CraftPilot, &PilotView<'_>),
) {
    for (at, craft) in crafts.iter().enumerate() {
        let (Some(pilot), Some(stats)) = (craft.pilot, &craft.stats) else {
            continue;
        };
        let Some(skill) = catalog.pilot(pilot.skill) else {
            continue;
        };
        if !is_due(craft.seen.id) {
            continue;
        }
        let others = sky.others(crafts, at);
        with(
            skill,
            pilot,
            &PilotView {
                now_ms: sky.clock.time_ms,
                numbers: &skill.numbers,
                own: craft.seen,
                stats,
                guns: craft.guns,
                others: &others,
            },
        );
    }
}

/// `Stage::DecideVehiclePilots`: the AI pilots decide what to do.
pub(super) fn vehicle_pilots(
    sky: Sky<'_, '_>,
    mut streams: ResMut<Streams>,
    mut crafts: ParamSet<(Crafts<'_, '_>, Query<(&Id, &mut CraftPilot)>)>,
) {
    if crafts.p1().is_empty() {
        return;
    }
    let level = sky.level.0.clone();
    let catalog = &**level.vehicles();
    let flown = sky.crafts(catalog, &crafts.p0());
    let mut decided = Vec::new();
    let is_due = |id: SimId| (sky.clock.tick + u64::from(id.0)) % PLAN_TICKS == 0;
    each(&sky, catalog, &flown, is_due, |skill, mut pilot, view| {
        skill.model.plan(&mut pilot, view, &mut streams.authority);
        decided.push((view.own.id, pilot));
    });
    for (id, mut pilot) in &mut crafts.p1() {
        if let Ok(at) = decided.binary_search_by_key(&id.0, |(id, _)| *id) {
            *pilot = decided[at].1;
        }
    }
}

/// `Stage::MoveVehicleSteer`: what a companion in a seat decided about its own
/// body is dropped (`minds::think`), and the AI pilots move the controls of their
/// crafts.
pub(super) fn vehicle_steer(
    mut both: ParamSet<(
        (Res<Scripts>, Query<Riders>),
        (Sky<'_, '_>, ParamSet<(Crafts<'_, '_>, Query<Steered>)>),
    )>,
) {
    let (scripts, people) = both.p0();
    rest(&scripts, people);
    let (sky, crafts) = both.p1();
    steer(&sky, crafts);
}

type Riders = (
    &'static Id,
    Option<&'static Avatar>,
    &'static mut Fighting,
    &'static Attached,
);

type Steered = (
    &'static Id,
    &'static mut CraftBody,
    Option<&'static mut Seats>,
    &'static CraftPilot,
);

/// Who sits in a seat and is not played by anybody does nothing with its body.
fn rest(scripts: &Scripts, mut people: Query<'_, '_, Riders>) {
    let lent = super::lent(&scripts.state.party);
    for (id, avatar, mut fighting, on) in &mut people {
        let played = super::keyed_by(avatar.map(|avatar| avatar.0), id.0, lent).is_some();
        if matches!(on.slot, AttachSlot::Seat(_)) && !played {
            let rest = fighting.0.last_command.idle();
            fighting.0.last_command = rest;
        }
    }
}

/// The AI pilots steer. A client that runs ahead of the host leaves this out,
/// because it moves only the crafts of its own player.
fn steer(
    sky: &Sky<'_, '_>,
    mut crafts: ParamSet<'_, '_, (Crafts<'_, '_>, Query<'_, '_, Steered>)>,
) {
    if sky.clock.reason == StepReason::Predict || crafts.p1().is_empty() {
        return;
    }
    let level = sky.level.0.clone();
    let catalog = &**level.vehicles();
    let flown = sky.crafts(catalog, &crafts.p0());
    let mut steered = Vec::new();
    each(
        sky,
        catalog,
        &flown,
        |_| true,
        |skill, pilot, view| {
            let seat = view.own.vehicle.pilot_seat();
            steered.push((view.own.id, seat, skill.model.steer(&pilot, view)));
        },
    );
    for (id, mut craft, seats, _) in &mut crafts.p1() {
        let Ok(at) = steered.binary_search_by_key(&id.0, |(id, ..)| *id) else {
            continue;
        };
        let (_, seat, steering) = steered[at];
        craft.control = steering.control;
        if let (Some(seat), Some(mut seats)) = (seat, seats)
            && let Some(state) = seats.0.get_mut(seat)
        {
            state.fires = steering.fires;
        }
    }
}
