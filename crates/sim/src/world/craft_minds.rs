//! What characters that nobody plays know of vehicles, and what a character in a seat does with
//! its own weapon.
//!
//! The mind of a character on foot (`minds::think`) asks [`Traffic`] three things. It asks which
//! way leads out of the path of a vehicle that is about to run into it. It asks which vehicle it
//! has to run away from, because its own weapon does nothing to that vehicle. And it asks which
//! vehicle it can shoot at. Nothing of this is kept between two ticks, so it is not in a snapshot.
//!
//! Before the minds think, [`man_the_seats`] sends people who have an enemy vehicle near them to a
//! free seat with guns. [`draws`] and [`at_ease`] let a character in an open seat fire a pistol.

use std::collections::BTreeSet;

use bevy_ecs::prelude::{Entity, Query, Without, World};
use script_ncs::vm::ObjectId;
use sim_core::math::{Vec3, add, dot, fmax, scale, sub};
use sim_core::{InternId, SimId};
use sim_world::Id;
use sim_world::craft::{
    AttachSlot, CraftBody, CraftMissile, CraftPilot, CraftSystems, RigidState, SeatState, Seats,
};
use vehicle_api::{SeatDef, VehicleCatalog, VehicleDef};

use super::craft_seats::{Person, Vehicle, is_open_to};
use super::scripts::Scripts;
use super::{Clock, RuleBookRes, Static, StepReason, held_with_rules, scene};
use crate::combat::fighter::Fighter;
use crate::combat::sheet::{Blaster, Delivery, Sheet};
use crate::combat::{Relation, Sheath};
use crate::input::{Command, buttons, holds};
use crate::module::{Side, relation};
use crate::script::actions::Action;

/// The record that says what the blaster bolt of a character does to a vehicle.
pub(super) const SMALL_ARMS: &str = "kjk.vehicles:shot/small_arms";

/// The crafts of a cell as the minds see them.
pub(super) type InSight<'w, 's> = Query<
    'w,
    's,
    (
        &'static Id,
        &'static CraftBody,
        Option<&'static Seats>,
        Option<&'static CraftSystems>,
        Option<&'static CraftPilot>,
    ),
    Without<CraftMissile>,
>;

/// Whom an AI pilot without a body fights for.
fn side_of(craft: SimId, pilot: &CraftPilot) -> Side {
    Side {
        id: craft.0,
        faction: pilot.faction,
        party: pilot.party,
    }
}

fn has_guns(catalog: &VehicleCatalog, systems: Option<&CraftSystems>) -> bool {
    let mut parts = systems.iter().flat_map(|systems| &systems.parts);
    parts.any(|part| catalog.gun(part.part).is_some())
}

/// A vehicle that is no creature.
struct Near<'c> {
    id: SimId,
    vehicle: &'c VehicleDef,
    body: RigidState,
    crew: Vec<SimId>,
    /// Whom an AI pilot without a body fights for.
    pilot: Option<Side>,
    is_disabled: bool,
    has_guns: bool,
    /// A blaster bolt of a character takes points from its hull.
    is_soft: bool,
}

impl Near<'_> {
    /// Its middle, in metres.
    fn middle(&self) -> Vec3 {
        let (low, high) = self.vehicle.bounds;
        let middle = std::array::from_fn(|axis| (low[axis] + high[axis]) * 0.5);
        self.body.point(middle).map(|part| part as f32)
    }

    /// How far its hull goes from its middle along `way`, which has the length 1.
    fn extent(&self, way: Vec3) -> f32 {
        let (low, high) = self.vehicle.bounds;
        let own = self.body.rot.inverse().turn_f32(way);
        (0..3)
            .map(|axis| own[axis].abs() * (high[axis] - low[axis]) * 0.5)
            .sum()
    }

    /// Whether somebody in it, or its AI pilot, is an enemy. `is_enemy` says it of a character,
    /// and `fights` of a side.
    fn is_enemy(&self, is_enemy: &dyn Fn(SimId) -> bool, fights: &dyn Fn(Side) -> bool) -> bool {
        self.crew.iter().any(|who| is_enemy(*who)) || self.pilot.is_some_and(fights)
    }
}

/// The vehicles of a cell in one tick.
#[derive(Default)]
pub(super) struct Traffic<'c> {
    /// By rising number.
    vehicles: Vec<Near<'c>>,
    /// Who sits in a closed seat, by rising number.
    shut_in: Vec<SimId>,
    /// Who sits in any seat, by rising number.
    seated: Vec<SimId>,
}

/// Where somebody who looks at the vehicles stands.
#[derive(Clone, Copy)]
pub(super) struct Onlooker {
    /// The middle of the body, in metres.
    pub at: Vec3,
    /// How far the body goes to the sides and up from there, in metres.
    pub half: [f32; 2],
}

/// The vehicle that somebody shoots at.
#[derive(Clone, Copy)]
pub(super) struct Mark {
    /// Its middle, in metres.
    pub at: Vec3,
    pub vel: Vec3,
    pub far_m: f32,
}

impl<'c> Traffic<'c> {
    pub fn of(catalog: &'c VehicleCatalog, crafts: &InSight<'_, '_>) -> Self {
        let mut all = Self::default();
        if crafts.is_empty() {
            return all;
        }
        let small_arms = catalog.shot(InternId::of(SMALL_ARMS));
        for (id, craft, seats, systems, pilot) in crafts {
            let Some(vehicle) = catalog.vehicle(craft.class) else {
                continue;
            };
            let states = seats.map_or(&[][..], |seats| &seats.0);
            for (seat, state) in vehicle.seats.iter().zip(states) {
                let Some(who) = state.occupant else { continue };
                all.seated.push(who);
                if !seat.record.open {
                    all.shut_in.push(who);
                }
            }
            // A creature that somebody rides has a mind of its own.
            if catalog.mount(craft.class).is_some() {
                continue;
            }
            all.vehicles.push(Near {
                id: id.0,
                vehicle,
                body: craft.body,
                crew: states.iter().filter_map(|seat| seat.occupant).collect(),
                pilot: pilot.map(|pilot| side_of(id.0, pilot)),
                is_disabled: vehicle.is_disabled(systems),
                has_guns: has_guns(catalog, systems),
                is_soft: small_arms.is_some_and(|shot| catalog.can_hurt(vehicle, shot)),
            });
        }
        all.vehicles.sort_unstable_by_key(|near| near.id);
        all.shut_in.sort_unstable();
        all.seated.sort_unstable();
        all
    }

    /// Whether there is no vehicle at all, and nobody in a seat.
    pub fn is_empty(&self) -> bool {
        self.vehicles.is_empty() && self.seated.is_empty()
    }

    /// Whether `who` sits in a closed seat. Nobody outside of the vehicle can fight that
    /// character, and it fights nobody with its own weapons.
    pub fn is_shut_in(&self, who: SimId) -> bool {
        self.shut_in.binary_search(&who).is_ok()
    }

    pub fn is_seated(&self, who: SimId) -> bool {
        self.seated.binary_search(&who).is_ok()
    }

    /// The two ways out of the path of the vehicle that runs into `who` first, in degrees to the
    /// left of the X axis. The shorter one comes first. `notices` says whether `who` pays
    /// attention to a vehicle.
    pub fn ways_out(
        &self,
        who: Onlooker,
        book: &rules::RuleBook,
        notices: impl Fn(SimId) -> bool,
    ) -> Option<[f32; 2]> {
        let rules = &book.vehicles.minds;
        let least = book.vehicles.run_over.least_m_s;
        let [wide, tall] = who.half;
        let mut first: Option<(f32, [f32; 2])> = None;
        for near in &self.vehicles {
            let [x, y, _] = near.body.vel;
            let speed = (x * x + y * y).sqrt();
            if speed < least || !near.vehicle.is_solid() {
                continue;
            }
            let ahead = [x / speed, y / speed, 0.0];
            let left = [-ahead[1], ahead[0], 0.0];
            let way = sub(who.at, near.middle());
            let gap_m = dot(way, ahead) - near.extent(ahead) - wide;
            let aside = dot(way, left);
            let is_beside = aside.abs() >= near.extent(left) + wide + rules.dodge_room_m;
            let is_over_or_under = way[2].abs() >= near.extent([0.0, 0.0, 1.0]) + tall;
            let is_past = dot(way, ahead) < 0.0;
            let in_s = gap_m / speed;
            if is_past || is_beside || is_over_or_under || in_s * 1_000.0 > rules.dodge_ms as f32 {
                continue;
            }
            if first.is_some_and(|(before, _)| before <= in_s) || !notices(near.id) {
                continue;
            }
            let to = |way: Vec3| crate::math::atan2_deg(way[1], way[0]);
            let both = [to(left), to(scale(left, -1.0))];
            let ways = if aside >= 0.0 {
                both
            } else {
                [both[1], both[0]]
            };
            first = Some((in_s, ways));
        }
        first.map(|(_, ways)| ways)
    }

    /// The way away from the nearest enemy vehicle with guns that `who` cannot hurt, in degrees
    /// to the left of the X axis. `has_gun` says whether `who` can shoot at vehicles, and `sees`
    /// whether `who` sees a place, which is in metres.
    pub fn flight(
        &self,
        who: Onlooker,
        has_gun: bool,
        book: &rules::RuleBook,
        (is_enemy, fights): (&dyn Fn(SimId) -> bool, &dyn Fn(Side) -> bool),
        sees: &dyn Fn(Vec3) -> bool,
    ) -> Option<f32> {
        let most_m = book.vehicles.minds.flee_m;
        let feared = (self.vehicles.iter())
            .filter(|near| near.has_guns && !near.is_disabled && !(has_gun && near.is_soft))
            .filter_map(|near| {
                let way = sub(who.at, near.middle());
                let far_m = dot(way, way).sqrt();
                let is_close = far_m - near.vehicle.reach <= most_m;
                (is_close && near.is_enemy(is_enemy, fights) && sees(near.middle()))
                    .then_some((far_m, way))
            })
            .reduce(|a, b| if b.0 < a.0 { b } else { a })?;
        let (_, way) = feared;
        Some(crate::math::atan2_deg(way[1], way[0]))
    }

    /// The nearest enemy vehicle within `most_m` metres whose hull the weapon of `who` can hurt.
    pub fn mark(
        &self,
        who: Onlooker,
        most_m: f32,
        (is_enemy, fights): (&dyn Fn(SimId) -> bool, &dyn Fn(Side) -> bool),
        sees: &dyn Fn(Vec3) -> bool,
    ) -> Option<Mark> {
        (self.vehicles.iter())
            .filter(|near| near.is_soft && !near.is_disabled)
            .filter_map(|near| {
                let at = near.middle();
                let way = sub(at, who.at);
                let far_m = dot(way, way).sqrt();
                (far_m <= most_m && near.is_enemy(is_enemy, fights) && sees(at)).then_some(Mark {
                    at,
                    vel: near.body.vel,
                    far_m,
                })
            })
            .reduce(|a, b| if b.far_m < a.far_m { b } else { a })
    }
}

impl Mark {
    /// Where a bolt with `speed` metres per second meets the vehicle, in metres, when nothing
    /// changes its way.
    pub fn ahead(&self, speed: f32) -> Vec3 {
        add(self.at, scale(self.vel, self.far_m / fmax(speed, 1.0)))
    }
}

/// Who sits in a closed seat of a vehicle, by rising number. These characters take no part in the
/// rounds of the classic combat mode.
pub(super) fn shut_in(world: &mut World) -> Vec<u32> {
    let mut crafts = world.query::<(&CraftBody, &Seats)>();
    let level = &world.resource::<Static>().0;
    let mut found: Vec<u32> = (crafts.iter(world))
        .filter_map(|(craft, seats)| Some((level.vehicles().vehicle(craft.class)?, seats)))
        .flat_map(|(vehicle, seats)| vehicle.seats.iter().zip(&seats.0))
        .filter(|(seat, _)| !seat.record.open)
        .filter_map(|(_, state)| Some(state.occupant?.0))
        .collect();
    found.sort_unstable();
    found
}

/// Whether the attack key fires the own weapon of a character in the seat. The seat is open and
/// has no guns for that key.
pub(super) fn frees_the_hands(seat: &SeatDef, state: &SeatState) -> bool {
    seat.record.open && seat.guns().next().is_none() && !state.is_busy() && !seat.is_remote()
}

/// Whether the character holds one blaster pistol or two.
pub(super) fn has_pistol(sheet: &Sheet, fighter: &Fighter, book: &rules::RuleBook) -> bool {
    let weapon = held_with_rules(sheet, fighter, book);
    match weapon.delivery {
        Delivery::Blaster(Blaster::Pistol) => true,
        Delivery::Blaster(_) => weapon.one_handed(),
        _ => false,
    }
}

/// What is left of `command` for the own body of a character in a seat that fires its pistol.
pub(super) fn with_pistol(rest: Command, command: &Command) -> Command {
    Command {
        buttons: rest.buttons | command.buttons & (buttons::ATTACK | buttons::ALT_ATTACK),
        holds: rest.holds | command.holds & (holds::AIM | holds::FEAT),
        ..rest
    }
}

/// The character takes its pistol out when it wants to fire. `is_key` says that its player pressed
/// the key that takes a weapon out and puts it away. In a seat nothing else does this.
pub(super) fn draws(fighter: &mut Fighter, is_key: bool) {
    let fires = fighter.last_command.buttons & (buttons::ATTACK | buttons::ALT_ATTACK) != 0;
    let is_out = fighter.sheath == Sheath::Drawn;
    if fires || is_key && !is_out {
        fighter.sheath = Sheath::Drawn;
    } else if is_key {
        fighter.sheath = Sheath::Holstered;
    }
}

/// A character in a seat that nobody plays puts its weapon away when its fight is over.
pub(super) fn at_ease(fighter: &mut Fighter, now_ms: u64) {
    if fighter.sheath == Sheath::Drawn && fighter.combat_until <= now_ms {
        fighter.sheath = Sheath::Holstered;
    }
}

/// A craft for [`man_the_seats`], with everybody in it and its AI pilot as sides of a fight.
struct Manned {
    entity: Entity,
    id: SimId,
    body: RigidState,
    vehicle_class: InternId,
    works: bool,
    has_guns: bool,
    has_pilot: bool,
    aboard: Vec<Side>,
}

fn manned(world: &mut World, catalog: &VehicleCatalog, people: &[Person]) -> Vec<Manned> {
    let side = |who: SimId| {
        let at = people.binary_search_by_key(&who, |person| person.id).ok()?;
        Some(people[at].side)
    };
    let mut rows = world.query_filtered::<(
        Entity,
        &Id,
        &CraftBody,
        Option<&Seats>,
        Option<&CraftSystems>,
        Option<&CraftPilot>,
    ), Without<CraftMissile>>();
    let mut all: Vec<Manned> = (rows.iter(world))
        .filter_map(|(entity, id, craft, seats, systems, pilot)| {
            let vehicle = catalog.vehicle(craft.class)?;
            if catalog.mount(craft.class).is_some() {
                return None;
            }
            let crew = seats.map_or(&[][..], |seats| &seats.0);
            let crew = crew.iter().filter_map(|seat| side(seat.occupant?));
            Some(Manned {
                entity,
                id: id.0,
                body: craft.body,
                vehicle_class: craft.class,
                works: !vehicle.is_disabled(systems),
                has_guns: has_guns(catalog, systems),
                has_pilot: pilot.is_some(),
                aboard: crew
                    .chain(pilot.map(|pilot| side_of(id.0, pilot)))
                    .collect(),
            })
        })
        .collect();
    all.sort_unstable_by_key(|craft| craft.id);
    all
}

/// People who see an enemy vehicle get into a free seat with guns, and an AI pilot flies for
/// whoever sits at the controls.
///
/// This is for characters that nobody plays and that are not in the party. A companion waits for
/// an order. The seat has to be within `vehicles.minds.board_m`, and the enemy within
/// `vehicles.minds.alarm_m`. The way to the seat is the action `EnterSeat` of the scripts, in front
/// of everything else that the character has to do.
pub(super) fn man_the_seats(world: &mut World, people: &[Person], vehicles: &[Vehicle]) {
    let clock = *world.resource::<Clock>();
    let book = world.resource::<RuleBookRes>().0.clone();
    let rules = &book.vehicles.minds;
    if clock.reason == StepReason::Predict || rules.board_m <= 0.0 || vehicles.is_empty() {
        return;
    }
    let every = rules.look_ticks.max(1);
    let is_due = |who: SimId| (clock.tick + u64::from(who.0)).is_multiple_of(every);
    let idle: Vec<Person> = (people.iter())
        .filter(|person| {
            person.seat.is_none() && !person.side.party && person.is_free() && is_due(person.id)
        })
        .copied()
        .collect();
    if idle.is_empty() {
        return;
    }
    let level = world.resource::<Static>().0.clone();
    let catalog = level.vehicles();
    let crafts = manned(world, catalog, people);
    let state = &world.resource::<Scripts>().state;
    let standing = (level.module()).map(|module| module.repute.with(&state.reputation));
    // The seats that somebody is on the way to already.
    let mut wanted: BTreeSet<(SimId, InternId)> = (state.actions.values().flatten())
        .filter_map(|queued| match queued.action {
            Action::EnterSeat { vehicle, seat, .. } => Some((SimId(vehicle.0), seat)),
            _ => None,
        })
        .collect();
    let mut going: Vec<(SimId, SimId, InternId)> = Vec::new();
    let mut flying: Vec<(Entity, CraftPilot)> = Vec::new();
    for person in idle {
        let far = |at: Vec3| {
            let way = sub(at, person.at());
            dot(way, way).sqrt()
        };
        let has_enemy = |craft: &Manned| {
            let hostile = Relation::Hostile;
            (craft.aboard.iter()).any(|other| relation(standing, person.side, *other) == hostile)
        };
        let is_alarmed = (crafts.iter()).any(|craft| {
            craft.works && far(craft.body.pos.metres_f32()) <= rules.alarm_m && has_enemy(craft)
        });
        if !is_alarmed || in_scene(world, person.id) {
            continue;
        }
        if let Some(on) = person.on {
            let own = crafts.iter().find(|craft| craft.id == on.parent);
            let own = own.filter(|craft| craft.works && !craft.has_pilot);
            let flies = own.and_then(|craft| {
                let vehicle = catalog.vehicle(craft.vehicle_class)?;
                let AttachSlot::Seat(nth) = on.slot else {
                    return None;
                };
                let steers = vehicle.pilot_seat() == Some(usize::from(nth));
                let skill = vehicle.record.autopilot.as_deref().filter(|_| steers)?;
                let pilot = CraftPilot {
                    stands_in: true,
                    ..CraftPilot::new(InternId::of(skill), person.side.faction)
                };
                Some((craft.entity, pilot))
            });
            flying.extend(flies);
            continue;
        }
        let goes_already = state.actions.get(&person.id.0).is_some_and(|queue| {
            (queue.iter()).any(|queued| matches!(queued.action, Action::EnterSeat { .. }))
        });
        if goes_already {
            continue;
        }
        let mut best: Option<(f32, SimId, InternId)> = None;
        for craft in crafts.iter().filter(|craft| craft.works && craft.has_guns) {
            let Some(vehicle) = catalog.vehicle(craft.vehicle_class) else {
                continue;
            };
            if has_enemy(craft) {
                continue;
            }
            for (nth, seat) in (0u8..).zip(&vehicle.seats) {
                let is_of_use = match seat.steers() {
                    true => vehicle.record.autopilot.is_some(),
                    false => seat.guns().next().is_some(),
                };
                let name = InternId::of(&seat.name);
                let far_m = far(craft.body.point(seat.record.at).map(|part| part as f32));
                if is_of_use
                    && far_m <= rules.board_m
                    && best.is_none_or(|(before, ..)| far_m < before)
                    && !wanted.contains(&(craft.id, name))
                    && is_open_to(world, &person, vehicles, (craft.id, nth))
                {
                    best = Some((far_m, craft.id, name));
                }
            }
        }
        if let Some((_, craft, seat)) = best {
            wanted.insert((craft, seat));
            going.push((person.id, craft, seat));
        }
    }
    let state = &mut world.resource_mut::<Scripts>().state;
    for (who, craft, seat) in going {
        let (vehicle, run) = (ObjectId(craft.0), true);
        state.queue_first(ObjectId(who.0), Action::EnterSeat { vehicle, seat, run });
    }
    for (entity, pilot) in flying {
        world.entity_mut(entity).insert(pilot);
    }
}

/// Whether a scene plays on `who`, or a conversation holds the world.
fn in_scene(world: &World, who: SimId) -> bool {
    use super::scene::HeldExt as _;
    let held = world.resource::<scene::Held>();
    held.world || held.scene(&world.resource::<super::Talking>().0, who)
}
