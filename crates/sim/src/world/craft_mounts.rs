//! Creatures that characters ride.
//!
//! A creature whose template has a record of the kind `mount` gets the seats of
//! that record, and a [`CraftBody`] that is always where the creature is. So
//! everything that works with the seats of vehicles works with it too. It stays a
//! creature with its own sheet and mind, and the stage that moves the characters
//! moves it. While a player steers it, its mind does not decide anything, and it
//! gets its command from here.
//!
//! A creature that somebody rides goes along with its riders when they go to another area
//! ([`Ride`]). A creature that nobody rides stays where it is.

use std::collections::BTreeSet;
use std::sync::Arc;

use bevy_ecs::prelude::{Entity, Has, World};
use collision::UNIT;
use sim_core::math::scale;
use sim_core::{CraftPos, InternId, Medium, PartInstanceId, SimId};
use sim_world::craft::{
    Attached, Contact, ControlFrame, CraftBody, CraftState, CraftStats, CraftSystems, MODEL_BYTES,
    RigidState, SeatState, Seats,
};
use vehicle_api::{MountDef, Riding, VehicleCatalog, heading_of};

use super::{Avatar, Fighting, Id, Object, Player, Static, craft_seats, ship_fight};
use crate::combat::Fighter;
use crate::combat::mind::{looking, turn};
use crate::input::{Command, buttons};
use crate::kept::KeepsQueries as _;
use crate::motion::{self, MotionState};

/// How a player rides a creature in this tick.
#[derive(Clone, Copy)]
pub(super) struct Ridden {
    pub id: SimId,
    pub heading: f32,
    /// Metres per second. It is negative backwards.
    pub speed: f32,
    pub runs: bool,
}

/// The creatures that players steer now, by rising number.
pub(super) fn ridden<'a>(
    catalog: &VehicleCatalog,
    crafts: impl Iterator<Item = (&'a Id, &'a CraftBody)>,
) -> Vec<Ridden> {
    let mut all: Vec<Ridden> = crafts
        .filter_map(|(id, craft)| {
            let mount = catalog.mount(craft.class)?;
            let riding = Riding::read(&craft.model);
            riding.steered.then(|| Ridden {
                id: id.0,
                heading: riding.heading,
                speed: riding.speed,
                runs: mount.runs(&riding),
            })
        })
        .collect();
    all.sort_unstable_by_key(|ridden| ridden.id);
    all
}

/// How the creature `id` is ridden, if a player steers it.
pub(super) fn ridden_as(all: &[Ridden], id: SimId) -> Option<Ridden> {
    let at = all.binary_search_by_key(&id, |ridden| ridden.id).ok()?;
    Some(all[at])
}

impl Ridden {
    /// What the creature does with its body.
    pub fn command(&self, ps: &MotionState, book: &rules::RuleBook) -> Command {
        let mut command = looking(ps, 0.0, self.heading);
        if self.speed.abs() >= book.vehicles.mounts.stands_m_s {
            command.forward = if self.speed > 0.0 { 127 } else { -127 };
        }
        if !self.runs {
            command.buttons |= buttons::WALKING;
        }
        command
    }
}

/// A creature that goes to another area with those who ride it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Ride {
    pub mount: SimId,
    /// Who rides it, each with the number of the seat, by rising number.
    pub riders: Vec<(SimId, u8)>,
}

impl Ride {
    /// The ride of those in `who` on the creature `mount`, if the craft is a creature and one of
    /// them sits on it.
    fn of(
        catalog: &VehicleCatalog,
        (mount, craft, seats): (SimId, &CraftBody, &Seats),
        who: &BTreeSet<SimId>,
    ) -> Option<Self> {
        catalog.mount(craft.class)?;
        let riders: Vec<(SimId, u8)> = (seats.0.iter().zip(0..))
            .filter_map(|(seat, nth)| Some((seat.occupant?, nth)))
            .filter(|(rider, _)| who.contains(rider))
            .collect();
        (!riders.is_empty()).then_some(Self { mount, riders })
    }

    /// The same for the crafts of a snapshot.
    pub fn all_in(
        catalog: &VehicleCatalog,
        crafts: &[(SimId, CraftState)],
        who: &BTreeSet<SimId>,
    ) -> Vec<Self> {
        (crafts.iter())
            .filter_map(|(id, state)| {
                let craft = (*id, state.body.as_ref()?, state.seats.as_ref()?);
                Self::of(catalog, craft, who)
            })
            .collect()
    }

    /// The creatures that those in `who` ride in `world`, by rising number.
    pub fn all(world: &mut World, who: &BTreeSet<SimId>) -> Vec<Self> {
        let catalog = Arc::clone(world.resource::<Static>().0.vehicles());
        let mut crafts = world.kept::<(&Id, &CraftBody, &Seats)>();
        let mut all: Vec<Self> = (crafts.iter(world))
            .filter_map(|(id, craft, seats)| Self::of(&catalog, (id.0, craft, seats), who))
            .collect();
        all.sort_unstable_by_key(|ride| ride.mount);
        all
    }

    /// Everybody sits on the creature again, which has been put where it arrives.
    pub fn mount_up(&self, world: &mut World) {
        let mut all = world.kept::<(&Id, &Player, &mut CraftBody)>();
        for (id, player, mut craft) in all.iter_mut(world) {
            if id.0 == self.mount {
                stand(&mut craft, &player.0);
            }
        }
        for (rider, nth) in &self.riders {
            craft_seats::sit(world, *rider, (self.mount, *nth), true);
        }
    }

    /// What the creature and its riders have of a craft in the snapshot of the area in which they
    /// arrive. The creature had `state`, and it stands where `ps` is. Each rider comes with the
    /// place of the seat in metres.
    pub fn arrived(
        &self,
        catalog: &VehicleCatalog,
        state: &CraftState,
        ps: &MotionState,
    ) -> Option<(CraftState, Vec<Rider>)> {
        let (mut body, mut seats) = (state.body?, state.seats.clone()?);
        let mount = catalog.mount(body.class)?;
        stand(&mut body, ps);
        for seat in &mut seats.0 {
            seat.seat(None, 0);
        }
        let mut riders = Vec::new();
        for (rider, nth) in &self.riders {
            let place = usize::from(*nth);
            let (seat, def) = (seats.0.get_mut(place)?, mount.seats.seats.get(place)?);
            seat.seat(Some(*rider), 0);
            let own = CraftState {
                attached: Some(ship_fight::seated(self.mount, *nth, def)?),
                ..CraftState::default()
            };
            let at = body.body.point(def.record.at).map(|part| part as f32);
            riders.push((*rider, own, at));
        }
        let state = CraftState {
            body: Some(body),
            seats: Some(seats),
            ..state.clone()
        };
        Some((state, riders))
    }
}

/// Puts the body of a creature where `ps` is. It stands still there, and it keeps its breath.
fn stand(craft: &mut CraftBody, ps: &MotionState) {
    follow(craft, ps, 0);
    craft.control = ControlFrame::default();
    let still = Riding {
        steered: false,
        heading: ps.view[1],
        speed: 0.0,
        ..Riding::read(&craft.model)
    };
    still.write(&mut craft.model);
}

/// Takes everything from the mind of a creature that would move it.
pub(super) fn reins(fighter: &mut Fighter) {
    let mind = &mut fighter.mind;
    (mind.walker, mind.yield_step) = (None, None);
    mind.moving = false;
}

/// Somebody who rides a creature: who it is, their state, and the place of their seat in metres.
type Rider = (SimId, CraftState, [f32; 3]);

/// What a creature gets or loses in [`saddle`].
#[allow(clippy::large_enum_variant)]
enum Tack {
    /// A new body for its seats, its seats, and new parts when it has places for some.
    New(
        Option<(CraftBody, Seats)>,
        Option<(CraftSystems, CraftStats)>,
    ),
    /// Nobody rides a dead creature, but its parts stay on it.
    Dead,
    Gone,
}

/// Gives the creatures that can be ridden their seats and their first parts, and takes the seats
/// from those that are dead or have no record any more.
pub(super) fn saddle(world: &mut World) {
    let catalog = Arc::clone(world.resource::<Static>().0.vehicles());
    let mut creatures = world.kept_filtered::<(
        Entity,
        &Object,
        &Player,
        &Fighting,
        Option<&CraftBody>,
        Option<&Seats>,
        (Option<&CraftSystems>, Has<CraftStats>),
        Option<&Attached>,
    ), bevy_ecs::prelude::Without<Avatar>>();
    let mut changes: Vec<(Entity, Tack)> = Vec::new();
    for (entity, object, player, fighting, craft, seats, (systems, has_stats), on) in
        creatures.iter(world)
    {
        let known = (object.facts.as_ref()).and_then(|facts| catalog.mount_of(&facts.template));
        let is_mount = fighting.0.alive() && on.is_none();
        let Some(mount) = known.filter(|_| is_mount) else {
            if known.is_some() && (craft.is_some() || seats.is_some()) {
                changes.push((entity, Tack::Dead));
            } else if known.is_none() && (craft.is_some() || seats.is_some() || systems.is_some()) {
                changes.push((entity, Tack::Gone));
            }
            continue;
        };
        let has = craft.is_some_and(|craft| craft.class == mount.seats.id)
            && seats.is_some_and(|seats| seats.0.len() == mount.seats.seats.len());
        // A creature that lives again still has what it carried. It also keeps a part whose place
        // a mod took out of the record, as every other vehicle does.
        let is_equipped = !mount.has_places() || systems.is_some() && has_stats;
        if has && is_equipped {
            continue;
        }
        let body = (!has).then(|| {
            let mut craft = CraftBody::new(mount.seats.id, InternId::NONE, RigidState::default());
            follow(&mut craft, &player.0, 0);
            Riding::default().write(&mut craft.model);
            let seats = Seats(vec![SeatState::default(); mount.seats.seats.len()]);
            (craft, seats)
        });
        let parts = (!is_equipped).then(|| {
            let stands = RigidState::default();
            // The universe gives each part its number.
            let number = PartInstanceId::default;
            let new = catalog.new_craft(&mount.seats, stands, Medium::Air, number);
            let stats = new.stats.unwrap_or_else(|| mount.stats());
            let own = systems.cloned().or(new.systems);
            (own.unwrap_or_else(CraftSystems::default), stats)
        });
        changes.push((entity, Tack::New(body, parts)));
    }
    for (entity, change) in changes {
        let mut em = world.entity_mut(entity);
        match change {
            Tack::New(body, parts) => {
                if let Some(body) = body {
                    em.insert(body);
                }
                if let Some(parts) = parts {
                    em.insert(parts);
                }
            }
            Tack::Dead => {
                em.remove::<(CraftBody, Seats)>();
            }
            Tack::Gone => {
                em.remove::<(CraftBody, Seats, CraftSystems, CraftStats)>();
            }
        }
    }
}

/// What Force powers and other effects do to the pace of a creature now.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Pace {
    /// How many times as fast as usual it goes.
    times: f32,
    /// It cannot move at all.
    is_held: bool,
}

impl Pace {
    /// The pace of the creature `fighter` that stands as `ps`. A stun, a grip, a knockdown and a
    /// move with another character hold it.
    pub fn of(ps: &MotionState, fighter: &Fighter, now_ms: u64, book: &rules::RuleBook) -> Self {
        let is_held = fighter.force.stunned(now_ms)
            || fighter.force.gripped_by.is_some()
            || fighter.is_held()
            || super::slide::helpless(ps, fighter);
        Self {
            times: super::ground_nav::kotor_speed_multiplier(fighter, ps, now_ms, book),
            is_held,
        }
    }
}

/// The next `msec` milliseconds of the creature with the body `craft`. A player
/// steers it when `steered`. `stats` are its numbers with its parts, when it can have some, and
/// `pace` is what Force powers do to it.
pub(super) fn ride(
    craft: &mut CraftBody,
    (mount, stats): (&MountDef, Option<&CraftStats>),
    (steered, pace): (bool, Pace),
    book: &rules::RuleBook,
    msec: u32,
) {
    let before = Riding::read(&craft.model);
    let ahead = craft.body.rot.turn_f32([1.0, 0.0, 0.0]);
    let [x, y, _] = craft.body.vel;
    let speed = x * ahead[0] + y * ahead[1];
    let idle = ControlFrame::default();
    let control = steered.then_some(if pace.is_held { &idle } else { &craft.control });
    let recovered = book.vehicles.mounts.recovered;
    let going = (heading_of(craft.body.rot), speed);
    let mut gear = mount.gear(stats);
    gear.speed *= pace.times;
    gear.charge *= pace.times;
    let mut now = mount.ride(before, going, control, (&gear, recovered), msec);
    if steered && pace.is_held {
        // It stops at once, and it does not turn around while it stands.
        (now.heading, now.speed) = (going.0, 0.0);
    }
    if !steered {
        craft.control = ControlFrame::default();
    }
    now.write(&mut craft.model);
}

/// Whether the client's own state says that a player steers the creature.
pub(super) fn is_steered(model: &[u8; MODEL_BYTES]) -> bool {
    Riding::read(model).steered
}

/// Puts the body `craft` where the creature `ps` is after `msec` milliseconds.
pub(super) fn follow(craft: &mut CraftBody, ps: &MotionState, msec: u32) {
    let mut at = scale(ps.origin, UNIT);
    at[2] += motion::SOLE_Z * UNIT;
    let Some(pos) = CraftPos::from_metres(at.map(f64::from)) else {
        return;
    };
    let yaw = ps.view[1];
    let turned = if msec == 0 {
        0.0
    } else {
        turn(yaw, heading_of(craft.body.rot)) * 1_000.0 / msec as f32
    };
    craft.body = RigidState {
        pos,
        rot: MountDef::facing(yaw),
        vel: scale(ps.velocity, UNIT),
        spin: [0.0, 0.0, turned.to_radians()],
    };
    craft.contact = if ps.ground.is_some() {
        Contact::Ground
    } else {
        Contact::Free
    };
}
