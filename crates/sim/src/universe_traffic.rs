//! Ships that fly on their own through a galaxy, and how they become real.
//!
//! [`space_api::Traffic`] knows where every group of ships is at each moment, without any
//! craft. When such a group comes close to the ship of a player, its ships are put into the
//! cell of that player as crafts with AI pilots. This happens at least as far away as the
//! sensors of the player reach ([`Watcher::range_m`]). The ships fly on along the same way from
//! there. When they are far from every player again, or when their way is over, the crafts are
//! taken away, and the group goes on as before. A ship that was lost stays lost, and a damaged
//! one stays damaged. When the group is in the middle of a fight, all ships of the fight become
//! real together, and those that are out of action drift there. A fight that the last player
//! leaves goes on without crafts.
//!
//! A group that is not real has no row in any cell, because its timetable says where it is.
//!
//! The stations of a star system become crafts too when a player comes near. A station stays
//! in its cell after that, and the cell is stored like every other one.
//!
//! All of it happens at the end of a tick, once a second, and it follows from the crafts and
//! from [`Skyways`] alone. So a replay does the same without being told.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use rules::RuleBook;
use sim_core::math::{fmax, fmax_f64, fmin};
use sim_core::quat::{DVec3, dot};
use sim_core::{CellId, CraftPos, DetQuat, InternId, SimId, SimRng, UniverseId};
use sim_world::craft::{Cargo, Choice, CraftPilot, Order, RigidState, Wing};
use sim_world::travel::Travel;
use space_api::records::TrafficWork;
use space_api::{
    FightRules, Skies, Stay, Traffic, TrafficDef, TrafficEvent, TrafficStep, Trip, Whereabouts,
};
use vehicle_api::skirmish::{Fate, SkirmishRules};
use vehicle_api::turned;

use crate::universe::Universe;
use crate::universe_space::{LOOKS_MS, Place, within};
use crate::universe_travel::Origin;
use crate::wire::{DecodeError, Reader, Writer};
use crate::world::craft_fleets::{self, Coming, Seen};
use crate::world::craft_travel;

/// A ship has come to the end of its way when it is this close to it, in metres.
const THERE_M: f64 = 150.0;

/// A ship that leaves aims at a point this far past the end of its way, in metres, so that it
/// does not slow down.
const PAST_M: f64 = 2_000.0;

/// The ships of a fight that becomes real are at most so far from the middle of it along
/// each axis, in metres.
const FIGHT_M: f32 = 700.0;

/// A ship that has fled from this fight already is so far away, in metres.
const FLED_M: f64 = 7_000.0;

const MM_PER_M: f64 = 1_000.0;

/// The rules for fights between groups that fly on their own.
pub fn fight_rules(book: &rules::RuleBook) -> FightRules {
    let fights = &book.space.fights;
    FightRules {
        longest_s: fights.longest_s,
        help_s: fights.help_s,
        fit: fights.fit,
        skirmish: SkirmishRules::of(book),
    }
}

/// A ship of a group, and the cell that it was in when the universe looked for the last time.
type Craft = (SimId, CellId);

/// What the universe remembers of the ships that fly on their own.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Skyways {
    /// Off in every game that no host turned it on for.
    on: bool,
    traffic: Traffic,
    /// The crafts of the groups that are close to a player, in the order of the ships of the
    /// group.
    crafts: BTreeMap<UniverseId, Vec<Craft>>,
    /// The craft that each station is.
    stations: BTreeMap<InternId, SimId>,
    /// Ships of the traffic that are out of action. They go when no player is near.
    wrecks: BTreeMap<SimId, CellId>,
}

impl Skyways {
    /// What a universe has to have in common with another one. The traffic is so large that
    /// only a number stands for it.
    pub(crate) fn encode_facts(&self, out: &mut Writer) {
        out.u8(u8::from(self.on));
        if !self.on {
            return;
        }
        out.u64(self.traffic.print());
        self.encode_crafts(out);
    }

    pub(crate) fn encode(&self, out: &mut Writer) {
        out.u8(u8::from(self.on));
        if !self.on {
            return;
        }
        self.traffic.encode(out);
        self.encode_crafts(out);
    }

    fn encode_crafts(&self, out: &mut Writer) {
        out.u32(self.crafts.len() as u32);
        for (fleet, crafts) in &self.crafts {
            out.u64(fleet.0);
            out.u8(crafts.len() as u8);
            for (id, cell) in crafts {
                out.u32(id.0);
                out.u32(cell.0);
            }
        }
        out.u32(self.stations.len() as u32);
        for (station, craft) in &self.stations {
            station.encode(out);
            out.u32(craft.0);
        }
        out.u32(self.wrecks.len() as u32);
        for (craft, cell) in &self.wrecks {
            out.u32(craft.0);
            out.u32(cell.0);
        }
    }

    pub(crate) fn decode(input: &mut Reader<'_>) -> Result<Self, DecodeError> {
        let mut own = Self {
            on: input.u8()? != 0,
            ..Self::default()
        };
        if !own.on {
            return Ok(own);
        }
        own.traffic = Traffic::decode(input)?;
        for _ in 0..input.u32()? {
            let fleet = UniverseId(input.u64()?);
            let crafts = (0..input.u8()?).map(|_| Ok((SimId(input.u32()?), CellId(input.u32()?))));
            let crafts = crafts.collect::<Result<_, DecodeError>>()?;
            own.crafts.insert(fleet, crafts);
        }
        for _ in 0..input.u32()? {
            (own.stations).insert(InternId::decode(input)?, SimId(input.u32()?));
        }
        for _ in 0..input.u32()? {
            (own.wrecks).insert(SimId(input.u32()?), CellId(input.u32()?));
        }
        Ok(own)
    }
}

/// The ship of a player in open space.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Watcher {
    pub cell: CellId,
    /// Its place in the universe.
    pub at: Place,
    pub origin: Origin,
    /// Where the middle of its zone is in the universe.
    pub middle: Place,
    /// How far away its sensors find a ship with a signature of 1, in metres.
    sensors_m: f32,
}

impl Watcher {
    /// A ship with `signature` becomes real when it is closer to this one than the first
    /// distance, and it is taken away when it is farther away than the second one.
    ///
    /// The sensors have to find every ship that is there, so the distances grow with their
    /// reach. The second one is never longer than the distance at which two ships get cells
    /// of their own, because the sensors do not look into other cells.
    pub fn range_m(&self, signature: f32, rules: &RuleBook) -> [f32; 2] {
        let space = &rules.space;
        let more = space.traffic.far_m - space.traffic.near_m;
        let most = space.cells.split_m - more;
        let near = fmax(space.traffic.near_m, fmin(self.sensors_m * signature, most));
        [near, near + more]
    }
}

/// Whether a real ship with `signature` that is at `at` stays because of one of `watchers`.
pub(crate) fn stays(watchers: &[Watcher], (at, signature): (Place, f32), rules: &RuleBook) -> bool {
    (watchers.iter()).any(|one| within(one.at, at, one.range_m(signature, rules)[1]))
}

/// How easy the ships of the kind `ship` are to find.
pub(crate) fn signature_of(skies: Skies<'_>, ship: InternId) -> f32 {
    let vehicle = skies.vehicles.named(ship);
    vehicle.map_or(1.0, |(vehicle, _)| vehicle.record.signature)
}

/// A group of ships that comes close to a player.
struct Nearing {
    /// How far it is from the player, in metres, squared.
    far: f64,
    fleet: UniverseId,
    /// The number of the fight in which it takes part.
    fight: Option<UniverseId>,
    cell: CellId,
    at: Place,
    vel: DVec3,
}

/// What happens to a group of real ships.
enum Next {
    /// Its ships fly to this place, in metres from the middle of the zone.
    Go(DVec3),
    /// It has come to the end of its stay or of its way, and its ships stay real.
    GoOn,
    /// Its ships are taken away. So many milliseconds of its trip are over then. Without a
    /// number it waits at its place.
    Fold(Option<u64>),
    /// Something holds one of its ships.
    Nothing,
}

/// What the pilots of a group know of its cargo.
fn cargo_of(skies: Skies<'_>, traffic: &Traffic, fleet: UniverseId) -> Cargo {
    let Some(own) = traffic.fleet(fleet).filter(|own| own.cargo.is_some()) else {
        return Cargo::None;
    };
    let def = skies.catalog.traffic_of(own.of);
    match def.is_some_and(|def| def.record.does == TrafficWork::Raid) {
        true => Cargo::Loot,
        false => Cargo::Own,
    }
}

/// Whether ships that are `far_m` metres away from one end of their trip with reach
/// `[inner, outer]` have the part of it behind them that they fly at their usual speed.
fn is_over_reach([inner, outer]: [f64; 2], is_leaving: bool, far_m: f64) -> bool {
    match is_leaving {
        true => far_m >= outer - THERE_M,
        false => far_m <= inner + THERE_M,
    }
}

/// Whether ships that are `far_m` metres away from one end of their trip have the part of it
/// behind them that they fly at their usual speed.
fn is_over(trip: &Trip, is_leaving: bool, far_m: f64) -> bool {
    is_over_reach(trip.reach_m(is_leaving), is_leaving, far_m)
}

pub(crate) fn moved(from: Place, way: DVec3) -> Place {
    std::array::from_fn(|axis| from[axis] + (way[axis] * MM_PER_M).round() as i64)
}

fn long(way: DVec3) -> f64 {
    dot(way, way).sqrt()
}

/// How far it is from `from` to `to`, in metres.
pub(crate) fn between(from: Place, to: Place) -> f64 {
    long(std::array::from_fn(|axis| {
        (to[axis] - from[axis]) as f64 / MM_PER_M
    }))
}

impl Universe {
    /// Whether ships fly on their own and stations are where the records put them. A save
    /// keeps it.
    pub fn space_traffic(&self) -> bool {
        self.space.skyways.on
    }

    /// The host sets this before the first tick. It works only together with
    /// [`Self::set_space_lives`]. The host does not put the stations of the records into its
    /// cells then.
    pub fn set_space_traffic(&mut self, on: bool) {
        self.space.skyways.on = on;
    }

    /// The groups of ships that fly on their own, and what the markets have.
    pub fn traffic(&self) -> &Traffic {
        &self.space.skyways.traffic
    }

    /// What they did in the last tick.
    pub fn last_traffic(&self) -> &[TrafficEvent] {
        &self.traffic_told
    }

    /// The groups whose ships are crafts now, each with its crafts.
    pub fn real_fleets(&self) -> impl Iterator<Item = (UniverseId, impl Iterator<Item = SimId>)> {
        let all = self.space.skyways.crafts.iter();
        all.map(|(fleet, crafts)| (*fleet, crafts.iter().map(|(id, _)| *id)))
    }

    /// The craft that the station `id` is. There is none when no player was ever near.
    pub fn station_craft(&self, id: InternId) -> Option<SimId> {
        self.space.skyways.stations.get(&id).copied()
    }

    /// The stations that are crafts now, each with its craft.
    pub(crate) fn stations(&self) -> impl Iterator<Item = (InternId, SimId)> {
        let all = self.space.skyways.stations.iter();
        all.map(|(station, craft)| (*station, *craft))
    }

    /// The part of a tick in which ships fly on their own.
    pub(crate) fn fly_traffic(&mut self) {
        let clock = self.campaign().clock;
        if !self.space.on || !self.space.skyways.on || clock.msec == 0 {
            return;
        }
        // The inside of a ship knows no star systems.
        let known = (self.active_cell_ids().into_iter()).find_map(|cell| {
            let catalog = self.sky(cell)?.catalog;
            let has_systems = catalog.systems().next().is_some();
            has_systems.then_some((cell, catalog))
        });
        let Some((cell, catalog)) = known else {
            return;
        };
        let now_ms = self.galaxy_ms();
        let before = clock.time_ms.saturating_sub(u64::from(clock.msec));
        let looks = before / LOOKS_MS != clock.time_ms / LOOKS_MS;
        self.traffic_told.clear();
        if !looks && !self.space.skyways.traffic.is_due(now_ms) {
            self.space.skyways.traffic.wait_until(now_ms);
            return;
        }
        // These ships fly between the systems of the records and those generated ones that
        // somebody was near to. The charts of the ships do not matter, because the same ships
        // have to fly wherever the players are.
        let catalog = &catalog.visited(&self.campaign().scripts.galaxy.generated);
        // The catalogues and the time stay the same until the end of this.
        let Some(world) = self.cell(cell).map(|cell| cell.sim()) else {
            return;
        };
        let vehicles = Arc::clone(world.level().vehicles());
        let at_war = craft_fleets::wars(&world.world);
        let skies = Skies {
            catalog,
            vehicles: &vehicles,
            at_war: &at_war,
            seed: self.universe_seed(),
            fights: fight_rules(&self.rules()),
        };
        // The numbers of new groups come from the universe, so it lends its traffic out.
        let mut traffic = std::mem::take(&mut self.space.skyways.traffic);
        let mut told = traffic.catch_up_to(skies, now_ms);
        if looks {
            let watchers = self.watchers();
            traffic.begin(skies, now_ms, &mut || self.name_thing());
            let is_known = |system: &InternId| catalog.system(*system).is_some();
            for system in self.visited(&watchers).into_iter().filter(is_known) {
                traffic.touch(skies, system, now_ms, &mut || self.name_thing());
            }
            self.build_stations(&watchers);
            self.look_after((skies, now_ms), &mut traffic, &watchers, &mut told);
            self.bring_near((skies, now_ms), &mut traffic, &watchers, &mut told);
            self.play_scenes((skies, now_ms), &watchers);
            self.clear_wrecks(&watchers);
        }
        self.space.skyways.traffic = traffic;
        self.traffic_told = told;
    }

    /// The ships in open space that have a player on board.
    fn watchers(&mut self) -> Vec<Watcher> {
        let mut found = Vec::new();
        for bubble in self.bubbles() {
            let Some((origin, middle)) = self.zone_at(bubble.cell) else {
                continue;
            };
            let crews = self.crews(bubble.cell, &bubble.ships);
            for ((id, at), crew) in bubble.ships.iter().zip(crews) {
                if !crew.is_empty() {
                    found.push(Watcher {
                        cell: bubble.cell,
                        at: *at,
                        origin,
                        middle,
                        sensors_m: self.sensors_m(bubble.cell, *id),
                    });
                }
            }
        }
        found
    }

    /// How far away the sensors of the craft `id` in `cell` find a ship with a signature of 1
    /// now, in metres.
    fn sensors_m(&mut self, cell: CellId, id: SimId) -> f32 {
        let rules = crate::part_rules(&self.rules());
        let found = self.cell_mut(cell).and_then(|cell| {
            let catalog = Arc::clone(cell.sim().level().vehicles());
            let craft = cell.sim_mut().craft(id)?;
            let vehicle = catalog.vehicle(craft.body?.class)?;
            let systems = craft.systems.as_ref();
            let supply = systems.map(|systems| catalog.supply(systems, &rules));
            let senses = catalog.senses(vehicle, systems.zip(supply.as_ref()), &rules);
            Some(senses.sensors_m * catalog.sensor_changes().reach())
        });
        found.unwrap_or(0.0)
    }

    /// The star systems that have a player in them.
    fn visited(&mut self, watchers: &[Watcher]) -> BTreeSet<InternId> {
        let mut systems: BTreeSet<InternId> = (watchers.iter())
            .filter_map(|watcher| match watcher.origin {
                Origin::At(place) => self.sky(watcher.cell)?.system_of(place),
                Origin::In { system, .. } => Some(system),
                Origin::Between(_) => None,
            })
            .collect();
        for cell in self.open_cells() {
            if self.space.journeys.is_on_way(cell)
                && let Some(sky) = self.sky(cell)
                && let Some(cell) = self.cell_mut(cell)
            {
                let travelling = craft_travel::travelling(cell.peek());
                systems.extend(travelling.into_iter().filter_map(|(_, on)| match on {
                    Travel::Cruise(cruise) => Some(cruise.system),
                    Travel::Jump(jump) => sky.system_of(jump.to),
                    _ => None,
                }));
            }
        }
        systems
    }

    /// Puts the stations that a player is near to into the cells.
    fn build_stations(&mut self, watchers: &[Watcher]) {
        let near_m = self.rules().space.cells.big_merge_m;
        for watcher in watchers {
            let Origin::At(place) = watcher.origin else {
                continue;
            };
            let Some(catalog) = self.sky(watcher.cell).map(|sky| sky.catalog) else {
                continue;
            };
            let station = catalog.station(place);
            let vehicle = station.and_then(|station| station.record.vehicle.as_deref());
            let (Some(station), Some(vehicle)) = (station, vehicle) else {
                continue;
            };
            if self.space.skyways.stations.contains_key(&place)
                || !within(watcher.at, watcher.middle, near_m)
            {
                continue;
            }
            let turn = turned(station.record.turn_deg);
            let Some((at, rot)) = self.place_in_cell(watcher.cell, watcher.middle) else {
                continue;
            };
            let new = Coming {
                ship: InternId::of(vehicle),
                body: RigidState::at(at, rot.after(turn)),
                hull: 1_000,
                pilot: (station.record.faction)
                    .map(|faction| CraftPilot::new(InternId::NONE, faction)),
            };
            if let Some(id) = self.put_ship(watcher.cell, &new) {
                self.space.skyways.stations.insert(place, id);
            }
        }
    }

    /// The place `at` of the universe in `cell`, and the turn from the axes of the universe to
    /// those of the cell.
    pub(crate) fn place_in_cell(&self, cell: CellId, at: Place) -> Option<(CraftPos, DetQuat)> {
        let frame = self.frames().get(&cell)?;
        let away = std::array::from_fn(|axis| (at[axis] - frame.origin_mm[axis]) as f64 / MM_PER_M);
        let rot = frame.rot.inverse();
        Some((CraftPos::from_metres(rot.turn(away))?, rot))
    }

    pub(crate) fn put_ship(&mut self, cell: CellId, new: &Coming) -> Option<SimId> {
        let level = self.cell(cell)?.sim().level().clone();
        let world = &mut self.cell_mut(cell)?.sim_mut().world;
        craft_fleets::put(world, &level, new)
    }

    pub(crate) fn take_ship(&mut self, cell: CellId, id: SimId) {
        if let Some(cell) = self.cell_mut(cell) {
            craft_fleets::take(&mut cell.sim_mut().world, id);
        }
    }

    /// The crafts of the traffic in every active cell that has one.
    fn seen(&mut self) -> BTreeMap<SimId, (CellId, Seen)> {
        let ways = &self.space.skyways;
        let ids: BTreeSet<SimId> = (ways.crafts.values().flatten().map(|(id, _)| *id))
            .chain(ways.wrecks.keys().copied())
            .collect();
        self.look_at(&ids)
    }

    /// How many ships that nobody but the galaxy sent are in `cell`.
    pub(crate) fn guests_in(&self, cell: CellId) -> usize {
        let fleets = self.space.skyways.crafts.values().flatten();
        let cells = fleets
            .map(|(_, cell)| *cell)
            .chain(self.space.scenes.cells());
        cells.filter(|own| *own == cell).count()
    }

    /// The crafts of `ids` in the active cells.
    pub(crate) fn look_at(&mut self, ids: &BTreeSet<SimId>) -> BTreeMap<SimId, (CellId, Seen)> {
        let mut all = BTreeMap::new();
        if ids.is_empty() {
            return all;
        }
        for cell in self.active_cell_ids() {
            let seen = (self.cell_mut(cell)).map(|cell| craft_fleets::look(cell.peek(), ids));
            all.extend((seen.into_iter().flatten()).map(|(id, seen)| (id, (cell, seen))));
        }
        all
    }

    /// Whether `cell` is stored and can come back.
    pub(crate) fn is_stored(&self, cell: CellId) -> bool {
        self.cell(cell).is_none() && self.frames().contains_key(&cell)
    }

    /// Looks after the groups whose ships are real.
    fn look_after(
        &mut self,
        (skies, now_ms): (Skies<'_>, u64),
        traffic: &mut Traffic,
        watchers: &[Watcher],
        told: &mut Vec<TrafficEvent>,
    ) {
        let seen = self.seen();
        let fights = self.real_fights(&seen);
        let near = self.near_fleets(&seen, &fights, watchers);
        // The groups that are no longer real, and where they were.
        let mut folded: BTreeMap<UniverseId, (InternId, [i64; 3])> = BTreeMap::new();
        for (fleet, mut crafts) in self.space.skyways.crafts.clone() {
            let is_away = |(id, cell): &Craft| !seen.contains_key(id) && self.is_stored(*cell);
            if crafts.iter().any(is_away) {
                continue;
            }
            let dropped = self.see_to_cargo(skies, traffic, (fleet, &crafts), &seen, told);
            // Who is gone, out of action or in the hands of somebody else flies no more.
            let mut nth = 0;
            while let Some((id, _)) = crafts.get(nth).copied() {
                let craft = seen.get(&id);
                let flies = |craft: &Seen| !craft.is_out && !craft.is_taken && !craft.has_given_up;
                if craft.is_some_and(|(_, craft)| flies(craft)) {
                    nth += 1;
                    continue;
                }
                crafts.remove(nth);
                if craft.is_some_and(|(_, craft)| craft.has_given_up) {
                    told.push(TrafficEvent {
                        fleet,
                        at_ms: now_ms,
                        what: TrafficStep::Surrendered,
                    });
                }
                told.extend(traffic.lose(skies, fleet, (nth, dropped.contains(&id))));
                if let Some((cell, craft)) = craft {
                    if let Some(cell) = self.cell_mut(*cell) {
                        craft_fleets::release(&mut cell.sim_mut().world, id);
                    }
                    if craft.is_out || craft.has_given_up {
                        self.space.skyways.wrecks.insert(id, *cell);
                    }
                }
            }
            let there: Vec<(SimId, CellId, Seen)> = (crafts.iter())
                .filter_map(|(id, _)| seen.get(id).map(|(cell, craft)| (*id, *cell, *craft)))
                .collect();
            let Some(lead) = there
                .first()
                .copied()
                .filter(|_| traffic.fleet(fleet).is_some())
            else {
                self.space.skyways.crafts.remove(&fleet);
                continue;
            };
            let is_seen = near.contains(&fleet);
            match self.next((skies, now_ms), traffic, fleet, (&there, is_seen)) {
                Next::Go(way) => self.steer((lead.0, lead.1), way),
                Next::GoOn => {
                    told.extend(traffic.go_on(skies, fleet));
                    if let Next::Go(way) =
                        self.next((skies, now_ms), traffic, fleet, (&there, is_seen))
                    {
                        self.steer((lead.0, lead.1), way);
                    }
                }
                Next::Fold(gone) => {
                    let at = (self.frames().get(&lead.1))
                        .map(|frame| crate::universe_space::place(frame, lead.2.at));
                    if let (Some(at), Some((Origin::At(place), middle))) =
                        (at, self.zone_at(lead.1))
                    {
                        let away = std::array::from_fn(|axis| at[axis] - middle[axis]);
                        folded.insert(fleet, (place, away));
                    }
                    for (id, cell, _) in &there {
                        self.take_ship(*cell, *id);
                    }
                    let whole = gone.and_then(|gone| Some((traffic.trip(skies, fleet)?, gone)));
                    traffic.change(fleet, |own| {
                        own.is_real = false;
                        for (ship, (.., seen)) in own.ships.iter_mut().zip(&there) {
                            ship.hull = seen.hull;
                        }
                        if let (Stay::Way { until_ms, .. }, Some((trip, gone))) =
                            (&mut own.stay, whole)
                        {
                            *until_ms = now_ms + trip.whole_ms().saturating_sub(gone);
                        }
                    });
                    self.space.skyways.crafts.remove(&fleet);
                    continue;
                }
                Next::Nothing => {}
            }
            let crafts = there.into_iter().map(|(id, cell, _)| (id, cell)).collect();
            self.space.skyways.crafts.insert(fleet, crafts);
        }
        // Who fought until now goes on with it.
        for (own, enemy) in fights {
            if let (Some(at), true) = (folded.get(&own), folded.contains_key(&enemy)) {
                traffic.attack(skies, [own, enemy], *at, now_ms, told);
            }
        }
    }

    /// Which groups attack each other: who attacks, and who is attacked.
    fn real_fights(
        &self,
        seen: &BTreeMap<SimId, (CellId, Seen)>,
    ) -> BTreeSet<(UniverseId, UniverseId)> {
        let crafts = &self.space.skyways.crafts;
        let groups: BTreeMap<SimId, UniverseId> = (crafts.iter())
            .flat_map(|(fleet, crafts)| crafts.iter().map(|(id, _)| (*id, *fleet)))
            .collect();
        (seen.iter())
            .filter_map(|(id, (_, craft))| {
                let (own, enemy) = (groups.get(id)?, groups.get(&craft.target?)?);
                (own != enemy).then_some((*own, *enemy))
            })
            .collect()
    }

    /// The groups that a player is near to. Two groups that fight count as one.
    fn near_fleets(
        &self,
        seen: &BTreeMap<SimId, (CellId, Seen)>,
        fights: &BTreeSet<(UniverseId, UniverseId)>,
        watchers: &[Watcher],
    ) -> BTreeSet<UniverseId> {
        let rules = self.rules();
        let is_near = |(id, _): &Craft| {
            let place = seen.get(id).and_then(|(cell, craft)| {
                let frame = self.frames().get(cell)?;
                let at = crate::universe_space::place(frame, craft.at);
                Some((at, craft.signature))
            });
            place.is_some_and(|ship| stays(watchers, ship, &rules))
        };
        let crafts = self.space.skyways.crafts.iter();
        let mut near: BTreeSet<UniverseId> = crafts
            .filter(|(_, crafts)| crafts.iter().any(is_near))
            .map(|(fleet, _)| *fleet)
            .collect();
        let more: Vec<UniverseId> = (fights.iter())
            .filter(|(a, b)| near.contains(a) || near.contains(b))
            .flat_map(|(a, b)| [*a, *b])
            .collect();
        near.extend(more);
        near
    }

    /// The goods that a ship of the group `fleet` threw away or had on board when it
    /// surrendered go to the closest group of raiders. Without one they are lost. The pilots
    /// hear whether there is anything left. The answer is the ships that have lost their goods in
    /// this way now.
    fn see_to_cargo(
        &mut self,
        skies: Skies<'_>,
        traffic: &mut Traffic,
        (fleet, crafts): (UniverseId, &[Craft]),
        seen: &BTreeMap<SimId, (CellId, Seen)>,
        told: &mut Vec<TrafficEvent>,
    ) -> BTreeSet<SimId> {
        let mut dropped = BTreeSet::new();
        for (nth, (id, _)) in crafts.iter().enumerate() {
            let Some((cell, craft)) = seen.get(id) else {
                continue;
            };
            let at_ms = traffic.now_ms();
            if craft.cargo == Cargo::Dropped || craft.has_given_up && craft.cargo == Cargo::Own {
                if let Some((good, units)) = traffic.drop_cargo(fleet, nth) {
                    let what = TrafficStep::Dropped { good, units };
                    told.push(TrafficEvent { fleet, at_ms, what });
                    let raiders = self.raiders_near(skies, traffic, (*cell, craft.at), seen);
                    let took = raiders.into_iter().find_map(|raider| {
                        let units = traffic.take_cargo(skies, raider, (good, units));
                        (units > 0).then_some((raider, units))
                    });
                    if let Some((raider, units)) = took {
                        told.push(TrafficEvent {
                            fleet: raider,
                            at_ms,
                            what: TrafficStep::Took {
                                from: fleet,
                                good,
                                units,
                            },
                        });
                    }
                }
                self.load(*cell, *id, Cargo::None);
                dropped.insert(*id);
                continue;
            }
            let has = cargo_of(skies, traffic, fleet);
            if craft.cargo != has {
                self.load(*cell, *id, has);
            }
        }
        dropped
    }

    fn load(&mut self, cell: CellId, id: SimId, cargo: Cargo) {
        if let Some(cell) = self.cell_mut(cell) {
            craft_fleets::load(&mut cell.sim_mut().world, id, cargo);
        }
    }

    /// The groups of raiders whose ships are in `cell`, the closest one to `at` first.
    fn raiders_near(
        &self,
        skies: Skies<'_>,
        traffic: &Traffic,
        (cell, at): (CellId, CraftPos),
        seen: &BTreeMap<SimId, (CellId, Seen)>,
    ) -> Vec<UniverseId> {
        let mut found: Vec<(f64, UniverseId)> = Vec::new();
        for (fleet, crafts) in &self.space.skyways.crafts {
            let raids = (traffic.fleet(*fleet))
                .and_then(|own| skies.catalog.traffic_of(own.of))
                .is_some_and(|def| def.record.does == TrafficWork::Raid);
            if !raids {
                continue;
            }
            let nearest = (crafts.iter())
                .filter_map(|(id, _)| seen.get(id))
                .filter(|(home, craft)| *home == cell && !craft.is_out && !craft.has_given_up)
                .map(|(_, craft)| long(craft.at.minus(at).map(f64::from)))
                .reduce(|a, b| if b < a { b } else { a });
            found.extend(nearest.map(|far| (far, *fleet)));
        }
        found.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
        found.into_iter().map(|(_, fleet)| fleet).collect()
    }

    /// Lets the ship `id` fly to the place that is `way` metres away from the middle of its
    /// zone.
    fn steer(&mut self, (id, cell): Craft, way: DVec3) {
        let Some((_, middle)) = self.zone_at(cell) else {
            return;
        };
        let Some((at, _)) = self.place_in_cell(cell, moved(middle, way)) else {
            return;
        };
        if let Some(cell) = self.cell_mut(cell) {
            craft_fleets::send(&mut cell.sim_mut().world, id, at);
        }
    }

    /// What the group `fleet` does whose ships are `there`.
    fn next(
        &self,
        (skies, now_ms): (Skies<'_>, u64),
        traffic: &mut Traffic,
        fleet: UniverseId,
        (there, is_seen): (&[(SimId, CellId, Seen)], bool),
    ) -> Next {
        let place = |cell: CellId, at: CraftPos| {
            (self.frames().get(&cell)).map(|frame| crate::universe_space::place(frame, at))
        };
        let is_bound = there.iter().any(|(.., craft)| craft.is_bound);
        let is_busy = is_seen && there.iter().any(|(.., craft)| craft.is_busy);
        let (_, cell, lead) = there[0];
        let (Some(own), Some((origin, middle))) = (place(cell, lead.at), self.zone_at(cell)) else {
            return Next::Nothing;
        };
        let far = between(middle, own);
        let Some((seed, until)) = traffic
            .fleet(fleet)
            .map(|fleet| (fleet.seed, fleet.stay.until_ms()))
        else {
            return Next::Nothing;
        };
        if let Some(at) = traffic.waits_at(skies, fleet) {
            let place = traffic.place(skies, fleet, now_ms);
            return match place {
                _ if is_bound => Next::Nothing,
                _ if !is_seen || origin != Origin::At(at) => Next::Fold(None),
                _ if now_ms >= until && !is_busy => Next::GoOn,
                Some(Whereabouts::Near { from_m, .. }) => Next::Go(from_m),
                _ => Next::Nothing,
            };
        }
        let Some(trip) = traffic.trip(skies, fleet) else {
            return if is_bound {
                Next::Nothing
            } else {
                Next::Fold(None)
            };
        };
        let [from, to] = trip.places();
        let is_leaving = origin == Origin::At(from);
        if !is_leaving && origin != Origin::At(to) {
            // The ship is somewhere else, because another one took it along.
            let is_free = !is_bound && !is_seen;
            let gone = trip.gone_ms(true, f64::MAX);
            return if is_free {
                Next::Fold(Some(gone))
            } else {
                Next::Nothing
            };
        }
        let outer = trip.reach_m(is_leaving)[1];
        let is_there = is_over(&trip, is_leaving, far);
        let waits = |skies: Skies<'_>| {
            let def = (traffic.fleet(fleet)).and_then(|own| skies.catalog.traffic_of(own.of));
            def.is_some_and(TrafficDef::waits_outside)
        };
        if is_bound {
            return Next::Nothing;
        }
        if !is_seen || is_there && !is_busy {
            if is_seen && !is_leaving && waits(skies) {
                return Next::GoOn;
            }
            return Next::Fold(Some(trip.gone_ms(is_leaving, far)));
        }
        match (
            trip.ways(skies.catalog, is_leaving, now_ms, seed),
            is_leaving,
        ) {
            (Some([_, end]), true) => {
                let share = (outer + PAST_M) / outer;
                Next::Go(end.map(|part| part * share))
            }
            (Some([end, _]), false) => Next::Go(end),
            (None, _) => Next::Nothing,
        }
    }

    /// Makes the ships real that have come close to a player.
    fn bring_near(
        &mut self,
        (skies, now_ms): (Skies<'_>, u64),
        traffic: &mut Traffic,
        watchers: &[Watcher],
        told: &mut Vec<TrafficEvent>,
    ) {
        let places: BTreeSet<InternId> = (watchers.iter())
            .filter_map(|watcher| match watcher.origin {
                Origin::At(place) => Some(place),
                _ => None,
            })
            .collect();
        if places.is_empty() {
            return;
        }
        let ids: Vec<UniverseId> = (traffic.fleets())
            .filter(|(_, fleet)| fleet.may_be_near(&places))
            .map(|(id, _)| id)
            .collect();
        let rules = self.rules();
        let most = rules.space.traffic.most;
        let mut found: Vec<Nearing> = Vec::new();
        for id in ids {
            let Some((
                Whereabouts::Near {
                    place,
                    from_m,
                    vel,
                    is_leaving,
                },
                fight,
                reach,
            )) = traffic.near_at(skies, id, now_ms, &places)
            else {
                continue;
            };
            if fight.is_some() && found.iter().any(|other| other.fight == fight) {
                continue;
            }
            // A group that was just taken away at the end of its way would come back.
            if reach.is_some_and(|reach| is_over_reach(reach, is_leaving, long(from_m))) {
                continue;
            }
            let def = (traffic.fleet(id)).and_then(|own| skies.catalog.traffic_of(own.of));
            let signature = def.map_or(1.0, |def| signature_of(skies, def.ship));
            let nearest = (watchers.iter())
                .filter(|watcher| watcher.origin == Origin::At(place))
                .filter_map(|watcher| {
                    let at = moved(watcher.middle, from_m);
                    let far = between(watcher.at, at);
                    let is_near = far <= f64::from(watcher.range_m(signature, &rules)[0]);
                    is_near.then_some((far, watcher.cell, at))
                })
                .reduce(|a, b| if b.0 < a.0 { b } else { a });
            let Some((far, cell, at)) = nearest else {
                continue;
            };
            found.push(Nearing {
                far,
                fleet: id,
                fight,
                cell,
                at,
                vel,
            });
        }
        found.sort_by(|a, b| a.far.total_cmp(&b.far).then(a.fleet.cmp(&b.fleet)));
        let mut there: BTreeMap<CellId, usize> = BTreeMap::new();
        for near in &found {
            let count = self.guests_in(near.cell);
            there.entry(near.cell).or_insert(count);
        }
        for near in found {
            let groups = near.fight.and_then(|_| traffic.fight_of(near.fleet));
            let groups = groups.map_or_else(
                || vec![near.fleet],
                |(_, fight)| fight.groups().map(|(id, _)| id).collect(),
            );
            let ships = groups.iter().filter_map(|id| traffic.fleet(*id));
            let count: usize = ships.map(|fleet| fleet.ships.len()).sum();
            let own = there.entry(near.cell).or_default();
            if *own + count > most as usize {
                continue;
            }
            if let Some(key) = near.fight {
                *own += self.make_fight_real((skies, now_ms), traffic, (&near, key), told);
                continue;
            }
            let crafts = self.make_real(skies, traffic, &near);
            if !crafts.is_empty() {
                *own += crafts.len();
                traffic.change(near.fleet, |fleet| fleet.is_real = true);
                self.space.skyways.crafts.insert(near.fleet, crafts);
            }
        }
    }

    /// Puts the ships of a group into a cell, the first one in front and the others in their
    /// formation. There are none when one of them has no place there.
    fn make_real(&mut self, skies: Skies<'_>, traffic: &Traffic, near: &Nearing) -> Vec<Craft> {
        let def = (traffic.fleet(near.fleet))
            .and_then(|fleet| Some((fleet.clone(), skies.catalog.traffic_of(fleet.of)?)));
        let (Some((fleet, def)), Some((at, turn))) = (def, self.place_in_cell(near.cell, near.at))
        else {
            return Vec::new();
        };
        let vel = turn.turn(near.vel).map(|part| part as f32);
        // Who waits looks at the place.
        let ahead = match long(near.vel) > 0.0 {
            true => vel,
            false => at.metres_f32().map(|part| -part),
        };
        let front = RigidState {
            vel,
            ..RigidState::at(at, craft_travel::along(ahead))
        };
        let level = self.cell(near.cell).map(|cell| cell.sim().level().clone());
        let level = level.map(|level| Arc::clone(level.vehicles()));
        let formation = level.as_ref().and_then(|all| all.formation(def.formation));
        let mut crafts: Vec<Craft> = Vec::new();
        for (nth, ship) in fleet.ships.iter().enumerate() {
            let slot = u8::try_from(nth).unwrap_or(u8::MAX);
            let place = formation.and_then(|formation| formation.place(slot, &front));
            let body = place.map_or(front, |place| RigidState {
                vel: place.vel,
                ..RigidState::at(place.at, place.rot)
            });
            let new = Coming {
                ship: def.ship,
                body,
                hull: ship.hull,
                pilot: Some(CraftPilot {
                    wing: crafts.first().map(|(leader, _)| Wing {
                        leader: *leader,
                        slot,
                        formation: def.formation,
                    }),
                    order: match crafts.is_empty() {
                        true => Order::Go(at),
                        false => Order::Free,
                    },
                    cargo: cargo_of(skies, traffic, near.fleet),
                    ..CraftPilot::new(def.pilot, def.record.faction)
                }),
            };
            let Some(id) = self.put_ship(near.cell, &new) else {
                for (id, cell) in crafts {
                    self.take_ship(cell, id);
                }
                return Vec::new();
            };
            crafts.push((id, near.cell));
        }
        crafts
    }

    /// Puts all ships of a fight into a cell as they are now. The answer is how many there
    /// are, and it is 0 when one of them has no place there.
    fn make_fight_real(
        &mut self,
        (skies, now_ms): (Skies<'_>, u64),
        traffic: &mut Traffic,
        (near, key): (&Nearing, UniverseId),
        told: &mut Vec<TrafficEvent>,
    ) -> usize {
        let fighters = traffic.fighters(skies, key, now_ms);
        let top_share = self.rules().space.fights.speed;
        let mut dice = SimRng::new(key.0, now_ms);
        let places: Vec<DVec3> = (fighters.iter())
            .map(|ship| {
                let way = [(); 3].map(|()| f64::from(dice.range(-FIGHT_M, FIGHT_M)));
                let share = FLED_M / fmax_f64(long(way), 1.0);
                match ship.end.fate {
                    Fate::Fled => way.map(|part| part * share),
                    _ => way,
                }
            })
            .collect();
        let mut crafts: Vec<Option<SimId>> = Vec::new();
        for (nth, ship) in fighters.iter().enumerate() {
            let def =
                (traffic.fleet(ship.fleet)).and_then(|fleet| skies.catalog.traffic_of(fleet.of));
            // Who attacks flies towards the target, and everybody else away from the fight.
            let ahead: DVec3 = match ship.target {
                Some(target) => {
                    std::array::from_fn(|axis| places[target][axis] - places[nth][axis])
                }
                None => places[nth],
            };
            let is_out = ship.end.fate == Fate::Down;
            let speed = match def {
                Some(def) if !is_out => f64::from(def.speed_m_s) * top_share,
                _ => 0.0,
            };
            let fast = (speed / fmax_f64(long(ahead), 1.0)) as f32;
            let first = (fighters.iter().zip(&crafts))
                .find(|(other, _)| other.fleet == ship.fleet && other.end.fate != Fate::Down)
                .and_then(|(_, id)| *id);
            let id = def.and_then(|def| {
                let (at, turn) = self.place_in_cell(near.cell, moved(near.at, places[nth]))?;
                let ahead = turn.turn(ahead).map(|part| part as f32);
                let pilot = CraftPilot {
                    wing: first.map(|leader| Wing {
                        leader,
                        slot: u8::try_from(ship.nth).unwrap_or(u8::MAX),
                        formation: def.formation,
                    }),
                    choice: match ship.end.fate {
                        Fate::Surrendered => Choice::Surrender,
                        _ => ship.choice,
                    },
                    has_called: ship.end.has_called,
                    // What was thrown away is on board of the raiders already.
                    cargo: match ship.cargo {
                        Cargo::Dropped => Cargo::None,
                        cargo => cargo,
                    },
                    ..CraftPilot::new(def.pilot, def.record.faction)
                };
                let new = Coming {
                    ship: def.ship,
                    body: RigidState {
                        vel: ahead.map(|part| part * fast),
                        ..RigidState::at(at, craft_travel::along(ahead))
                    },
                    hull: match is_out {
                        true => 0,
                        false => ((ship.end.hull * 1_000.0) as u16).clamp(1, 1_000),
                    },
                    pilot: (!is_out).then_some(pilot),
                };
                self.put_ship(near.cell, &new)
            });
            crafts.push(id);
        }
        if crafts.contains(&None) {
            for id in crafts.into_iter().flatten() {
                self.take_ship(near.cell, id);
            }
            return 0;
        }
        let crafts: Vec<SimId> = crafts.into_iter().flatten().collect();
        if let Some(cell) = self.cell_mut(near.cell) {
            for (ship, id) in fighters.iter().zip(&crafts) {
                if let Some(target) = ship.target {
                    craft_fleets::aim(&mut cell.sim_mut().world, *id, crafts[target]);
                }
            }
        }
        traffic.end_fight(skies, key, now_ms, told);
        for (ship, id) in fighters.iter().zip(&crafts) {
            let ways = &mut self.space.skyways;
            if matches!(ship.end.fate, Fate::Down | Fate::Surrendered) {
                ways.wrecks.insert(*id, near.cell);
            } else {
                let group = ways.crafts.entry(ship.fleet).or_default();
                group.push((*id, near.cell));
                traffic.change(ship.fleet, |fleet| fleet.is_real = true);
            }
        }
        crafts.len()
    }

    /// Takes the wrecks away that no player is near to.
    fn clear_wrecks(&mut self, watchers: &[Watcher]) {
        if self.space.skyways.wrecks.is_empty() {
            return;
        }
        let rules = self.rules();
        let seen = self.seen();
        for (id, cell) in self.space.skyways.wrecks.clone() {
            let Some((home, craft)) = seen.get(&id) else {
                if !self.is_stored(cell) {
                    self.space.skyways.wrecks.remove(&id);
                }
                continue;
            };
            self.space.skyways.wrecks.insert(id, *home);
            let at = (self.frames().get(home))
                .map(|frame| crate::universe_space::place(frame, craft.at));
            let is_near = at.is_some_and(|at| stays(watchers, (at, craft.signature), &rules));
            if !is_near && !craft.is_bound && !craft.is_taken {
                self.take_ship(*home, id);
                self.space.skyways.wrecks.remove(&id);
            }
        }
    }
}
