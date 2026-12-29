//! What a player knows of the vehicles around and of the star systems.
//!
//! The usual display (`game_vehicles::hud`) and the drawing modules of mods with
//! `kjk.view_vehicle@1` (`mod_abi::view_vehicle`) follow the same rules, which are here: [`Known`]
//! says how much a player knows of each vehicle, and [`Look::view`] gathers what a module reads.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex, PoisonError};

use mod_abi::NO_ID;
use mod_abi::vehicle::{PartFacts, contact_level};
use mod_abi::view_vehicle::{
    SEEN_M, ViewCraft, ViewLane, ViewPlace, ViewSeat, ViewSpace, place_kind, place_state,
    view_craft, view_seat,
};
use sim::contacts::ContactLevel;
use sim::craft::{Cargo, Choice, Contact, CraftState, CraftSystems};
use sim::module::Side;
use sim::{InGalaxy, Level, ShipAt, SimId, Snapshot};
use sim_core::{CraftPos, InternId};
use space_api::{Place, PlaceKind, UniverseCatalog, records::BodyKind};
use vehicle_api::{PartRules, ShownText, VehicleCatalog, VehicleDef};

/// How much a player knows of each vehicle.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Known {
    /// The vehicle that the player's character sits in.
    own: Option<SimId>,
    /// The ships that belong to the same squad as the own one.
    wing: BTreeSet<SimId>,
    /// What the sensors of the own vehicle have found. `None` for a character on foot and in a
    /// vehicle without sensors, who know what is near.
    found: Option<BTreeMap<SimId, ContactLevel>>,
}

impl Known {
    /// What the player knows whose character sits in the vehicle `own`. `told` is what the host
    /// told a player who joined. It is `None` on the host itself, whose snapshots have the
    /// contacts of every craft.
    pub fn new(
        (snapshot, catalog): (&Snapshot, &VehicleCatalog),
        own: Option<SimId>,
        told: Option<&[(SimId, ContactLevel)]>,
    ) -> Known {
        let Some(own) = own else {
            return Known::default();
        };
        let vehicle = (craft(snapshot, own))
            .and_then(|craft| craft.body)
            .and_then(|body| catalog.vehicle(body.class));
        let has_sensors = vehicle.is_some_and(|vehicle| vehicle.record.sensors_m > 0.0);
        let found = has_sensors.then(|| match told {
            Some(told) => told.iter().copied().collect(),
            None => (snapshot.contacts.of(own).iter())
                .map(|contact| (contact.craft, contact.level))
                .collect(),
        });
        let leader = |craft: &CraftState| craft.pilot?.wing.map(|wing| wing.leader);
        let of_own = craft(snapshot, own).and_then(leader).unwrap_or(own);
        let wing = (snapshot.crafts.iter())
            .filter(|(id, craft)| *id == of_own || leader(craft) == Some(of_own))
            .map(|(id, _)| *id)
            .collect();
        Known {
            own: Some(own),
            wing,
            found,
        }
    }

    /// Whether the sensors of the player's vehicle decide what the player knows.
    pub fn has_sensors(&self) -> bool {
        self.found.is_some()
    }

    /// How much the player knows of a vehicle that is `far_m` away. `None` when the player does not
    /// know that it is there.
    pub fn level(&self, craft: SimId, far_m: f32) -> Option<ContactLevel> {
        if self.own == Some(craft) || self.wing.contains(&craft) {
            return Some(ContactLevel::Scanned);
        }
        match &self.found {
            Some(found) => found.get(&craft).copied(),
            None => (far_m <= SEEN_M).then_some(ContactLevel::Identified),
        }
    }
}

fn craft(snapshot: &Snapshot, id: SimId) -> Option<&CraftState> {
    let at = (snapshot.crafts).binary_search_by_key(&id, |(own, _)| *own);
    Some(&snapshot.crafts[at.ok()?].1)
}

/// The vehicle in which a character sits, and the number of the seat.
pub fn seat_of(snapshot: &Snapshot, who: SimId) -> Option<(SimId, u8)> {
    (snapshot.crafts.iter()).find_map(|(id, craft)| Some((*id, craft.seats.as_ref()?.of(who)?)))
}

/// Whether a craft is on the side of the players, and its faction. A craft with nobody in it is on
/// no side.
fn camp(snapshot: &Snapshot, craft: &CraftState) -> Option<(bool, u8)> {
    let crew = || {
        let seats = craft.seats.iter().flat_map(|seats| &seats.0);
        seats.filter_map(|seat| snapshot.get(seat.occupant?))
    };
    let of_player = sim::combat::sheet::factions::PLAYER;
    if craft.pilot.is_some_and(|pilot| pilot.party) || crew().any(|who| snapshot.in_party(who)) {
        return Some((true, of_player));
    }
    let of_crew = || {
        crew().find_map(|who| {
            let own = who.fighter.and_then(|fighter| fighter.faction);
            own.or(who.sheet.as_ref().map(|sheet| sheet.faction))
        })
    };
    let faction = (craft.pilot.map(|pilot| pilot.faction)).or_else(of_crew)?;
    Some((false, faction))
}

/// Whether the crew of the craft `id` attacks the player's character `who`, or the players when
/// there is none. A pilot who has surrendered does not.
pub fn is_enemy(
    (snapshot, level): (&Snapshot, &Level),
    (id, craft): (SimId, &CraftState),
    who: Option<SimId>,
) -> bool {
    let has_yielded = (craft.pilot).is_some_and(|pilot| pilot.choice == Choice::Surrender);
    let own = Side {
        id: who.map_or(u32::MAX, |who| who.0),
        faction: sim::combat::sheet::factions::PLAYER,
        party: true,
    };
    let attacks = |(party, faction)| {
        let side = Side {
            id: id.0,
            faction,
            party,
        };
        sim::side_attacks(level, &snapshot.standing, side, own)
    };
    !has_yielded && camp(snapshot, craft).is_some_and(attacks)
}

/// The craft that the missiles of a seat are aimed at, and how much of the lock is done, from 0
/// to 1.
pub fn lock_of(
    (catalog, rules): (&VehicleCatalog, &PartRules),
    craft: &CraftState,
    seat: u8,
) -> Option<(SimId, f32)> {
    let vehicle = catalog.vehicle(craft.body.as_ref()?.class)?;
    let (seats, systems) = (craft.seats.as_ref()?, craft.systems.as_ref()?);
    let supply = catalog.supply(systems, rules);
    let nth = usize::from(seat);
    let seat = seats.0.get(nth)?;
    let launcher = catalog.launcher(vehicle, (systems, &supply), (nth, seat.aim))?;
    let whole = sim_core::math::fmax(f32::from(launcher.guidance.lock_ms), 1.0);
    Some((
        seat.lock?,
        sim_core::math::fmin(f32::from(seat.lock_ms) / whole, 1.0),
    ))
}

/// Whether the jammer of an enemy reaches the craft `own`, so that no seat of it can lock a
/// missile. `who` is the player's character.
pub fn is_jammed((snapshot, level): (&Snapshot, &Level), own: SimId, who: Option<SimId>) -> bool {
    let place = |craft: &CraftState| Some(craft.body.as_ref()?.body.pos);
    let Some(own_at) = craft(snapshot, own).and_then(place) else {
        return false;
    };
    (snapshot.crafts.iter())
        .filter(|(id, _)| *id != own)
        .any(|(id, craft)| {
            let reaches = || {
                let vehicle = level.vehicles().vehicle(craft.body.as_ref()?.class)?;
                let systems = craft.systems.as_ref()?;
                let jam_m = level.vehicles().jams(systems).map(f32::from)?;
                let way = place(craft)?.minus(own_at);
                let is_near = sim_core::math::dot(way, way) <= jam_m * jam_m;
                (is_near && !vehicle.is_disabled(Some(systems))).then_some(())
            };
            reaches().is_some() && is_enemy((snapshot, level), (*id, craft), who)
        })
}

/// Where a vehicle is drawn in this frame. The simulation has fewer steps than there are frames.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Pose {
    pub at: [f32; 3],
    pub turn: [f32; 4],
    pub vel: [f32; 3],
}

/// Finds the words of a name in a record, in the player's language.
pub type Words = Arc<dyn Fn(&ShownText) -> Option<String> + Send + Sync>;

/// What a module reads is gathered from this.
pub struct Look<'a> {
    pub snapshot: &'a Snapshot,
    pub level: &'a Level,
    /// The player's character.
    pub who: Option<SimId>,
    pub known: &'a Known,
    pub rules: &'a PartRules,
    /// Where the vehicles are drawn. One that is not in it is where the snapshot has it.
    pub poses: &'a BTreeMap<SimId, Pose>,
    /// Where the area is in the galaxy, if the game knows it.
    pub galaxy: Option<InGalaxy>,
    pub words: Words,
}

/// What a module with `kjk.view_vehicle@1` reads in one frame.
pub struct Shown {
    seat: Option<ViewSeat>,
    crafts: Vec<ViewCraft>,
    parts: Vec<PartFacts>,
    space: Option<ViewSpace>,
    galaxy_ms: u64,
    vehicles: Arc<VehicleCatalog>,
    stars: Arc<UniverseCatalog>,
    words: Words,
    /// The places of the star systems that a module asked for.
    places: Mutex<BTreeMap<u64, Arc<[ViewPlace]>>>,
}

fn bits(states: &[(bool, u32)]) -> u32 {
    (states.iter().filter(|(is, _)| *is)).fold(0, |bits, (_, bit)| bits | bit)
}

/// The share `left` of `whole`, from 0 to 1.
fn share(left: i32, whole: i32) -> f32 {
    (left as f32 / whole.max(1) as f32).clamp(0.0, 1.0)
}

fn far(a: [f32; 3], b: [f32; 3]) -> f32 {
    let away = std::array::from_fn::<f32, 3, _>(|axis| a[axis] - b[axis]);
    away.iter().map(|part| part * part).sum::<f32>().sqrt()
}

fn km(mm: [i64; 3]) -> [f64; 3] {
    mm.map(|mm| mm as f64 / 1.0e6)
}

impl Look<'_> {
    pub fn view(self) -> Shown {
        let (snapshot, level) = (self.snapshot, self.level);
        let own = self.who.and_then(|who| seat_of(snapshot, who));
        let own = own.and_then(|(id, seat)| Some((id, seat, craft(snapshot, id)?)));
        let seat = own.and_then(|(id, seat, craft)| self.seat(id, seat, craft));
        let own_id = own.map(|(id, ..)| id);
        let on_foot = (self.who.and_then(|who| snapshot.get(who)))
            .and_then(|who| who.player.as_ref())
            .map(|body| body.origin.map(|units| units * collision::UNIT))
            .unwrap_or([0.0; 3]);
        let from = (own_id.and_then(|id| self.pose(id))).map_or(on_foot, |pose| pose.at);
        let target = seat.map_or(NO_ID, |seat| seat.target);
        let mut crafts: Vec<(f32, ViewCraft)> = (snapshot.crafts.iter())
            .filter_map(|(id, craft)| {
                let is_own = own_id == Some(*id);
                let row = self.craft((*id, craft), (from, is_own), target)?;
                Some((if is_own { -1.0 } else { far(row.at, from) }, row))
            })
            .collect();
        crafts.sort_by(|a, b| (a.0.total_cmp(&b.0)).then(a.1.craft.cmp(&b.1.craft)));
        let ship = ShipAt {
            craft: own_id,
            at: (own.and_then(|(.., craft)| craft.body))
                .map(|body| body.body.pos)
                .or_else(|| CraftPos::from_metres(on_foot.map(f64::from)))
                .unwrap_or_else(CraftPos::default),
            travel: own.and_then(|(.., craft)| craft.travel.as_ref()),
            level,
            is_in_space: level.is_open_space(),
            galaxy: self.galaxy,
            now_ms: snapshot.time_ms,
        };
        let galaxy_ms = self.galaxy.map_or(0, |galaxy| galaxy.galaxy_ms);
        let place = ship.place();
        let space = ship.facts().map(|facts| ViewSpace {
            ship: facts,
            at_km: place.map_or([0.0; 3], |(_, at_mm)| km(at_mm)),
            galaxy_ms,
            has_place: u32::from(place.is_some()),
            reserved: 0,
        });
        Shown {
            seat,
            crafts: crafts.into_iter().map(|(_, row)| row).collect(),
            parts: (own.and_then(|(.., craft)| craft.systems.as_ref()))
                .map(|systems| self.parts(systems))
                .unwrap_or_else(Vec::new),
            space,
            galaxy_ms,
            vehicles: Arc::clone(level.vehicles()),
            stars: Arc::clone(level.universe()),
            words: self.words,
            places: Mutex::default(),
        }
    }

    fn pose(&self, id: SimId) -> Option<Pose> {
        if let Some(pose) = self.poses.get(&id) {
            return Some(*pose);
        }
        let body = craft(self.snapshot, id)?.body?.body;
        Some(Pose {
            at: body.pos.metres_f32(),
            turn: body.rot.unit().map(|part| part as f32),
            vel: body.vel,
        })
    }

    fn seat(&self, id: SimId, nth: u8, craft: &CraftState) -> Option<ViewSeat> {
        let catalog = self.level.vehicles();
        let (body, seats) = (craft.body.as_ref()?, craft.seats.as_ref()?);
        let vehicle = catalog.vehicle(body.class)?;
        let seat = vehicle.seats.get(usize::from(nth))?;
        let systems = craft.systems.as_ref();
        let supply = systems.map(|systems| catalog.supply(systems, self.rules));
        let senses = catalog.senses(vehicle, systems.zip(supply.as_ref()), self.rules);
        let stats =
            (craft.stats).or_else(|| catalog.stats(body, systems, Default::default(), self.rules));
        let lock = lock_of((catalog, self.rules), craft, nth);
        let steers = vehicle.steering(seats) == Some(usize::from(nth));
        let vel = self.pose(id)?.vel;
        Some(ViewSeat {
            vehicle: vehicle.id.0,
            seat: InternId::of(&seat.name).0,
            craft: id.0,
            nth: u32::from(nth),
            state: bits(&[
                (steers, view_seat::STEERS),
                (seat.guns().next().is_some(), view_seat::GUNS),
                (seat.commands() && catalog.flies(body), view_seat::COMMANDS),
                (self.known.has_sensors(), view_seat::SENSORS),
            ]),
            target: lock.map_or(NO_ID, |(target, _)| target.0),
            lock: lock.map_or(0.0, |(_, done)| done),
            sensors_m: senses.sensors_m,
            speed: far(vel, [0.0; 3]),
            top_speed: stats.map_or(0.0, |stats| stats.top_speed),
            pips: systems.map_or([0; 4], |systems| systems.pips.map(u32::from)),
        })
    }

    /// What the player knows of a vehicle. `None` for a missile, for an animal that nobody needs
    /// a scanner for, and for a vehicle that the player does not know of.
    fn craft(
        &self,
        (id, craft): (SimId, &CraftState),
        (from, is_own): ([f32; 3], bool),
        target: u32,
    ) -> Option<ViewCraft> {
        let catalog = self.level.vehicles();
        let body = craft.body.as_ref()?;
        let vehicle = catalog.vehicle(body.class)?;
        if catalog.mount(body.class).is_some() && !is_own {
            return None;
        }
        let pose = self.pose(id)?;
        let level = self.known.level(id, far(pose.at, from))?;
        let camp = camp(self.snapshot, craft);
        let mut row = ViewCraft {
            craft: id.0,
            level: match level {
                ContactLevel::Detected => contact_level::DETECTED,
                ContactLevel::Identified => contact_level::IDENTIFIED,
                ContactLevel::Scanned => contact_level::SCANNED,
            },
            state: bits(&[
                (is_own, view_craft::OWN),
                (camp.is_some_and(|(party, _)| party), view_craft::PARTY),
                (self.known.wing.contains(&id) && !is_own, view_craft::WING),
                (id.0 == target, view_craft::TARGET),
            ]),
            at: pose.at,
            turn: [0.0, 0.0, 0.0, 1.0],
            vel: pose.vel,
            ..ViewCraft::default()
        };
        if level != ContactLevel::Detected {
            self.identify((craft, vehicle), pose, &mut row);
        }
        Some(row)
    }

    /// Adds what a player knows of a vehicle that is identified, and what only a scan shows.
    fn identify(
        &self,
        (craft, vehicle): (&CraftState, &VehicleDef),
        pose: Pose,
        row: &mut ViewCraft,
    ) {
        let catalog = self.level.vehicles();
        let systems = craft.systems.as_ref();
        let contact = craft.body.map(|body| body.contact);
        let is_scanned = row.level == contact_level::SCANNED;
        let has_cargo =
            (craft.pilot).is_some_and(|pilot| matches!(pilot.cargo, Cargo::Own | Cargo::Loot));
        row.state |= bits(&[
            (
                is_enemy(
                    (self.snapshot, self.level),
                    (SimId(row.craft), craft),
                    self.who,
                ),
                view_craft::ENEMY,
            ),
            (
                matches!(contact, Some(Contact::Ground | Contact::TouchedDown(_))),
                view_craft::GROUNDED,
            ),
            (
                matches!(contact, Some(Contact::Docked(..))),
                view_craft::DOCKED,
            ),
            (vehicle.is_disabled(systems), view_craft::OUT),
            (craft.travel.is_some(), view_craft::TRAVELS),
            (is_scanned && has_cargo, view_craft::CARGO),
            (vehicle.object.is_some(), view_craft::OBJECT),
        ]);
        (row.vehicle, row.turn, row.reach_m) = (vehicle.id.0, pose.turn, vehicle.reach);
        let whole = vehicle.record.hull_points;
        let damaged = systems.filter(|_| whole > 0);
        row.hull = damaged.map_or(1.0, |systems| share(systems.hull, whole));
        let shield = systems.map_or(0, |systems| catalog.shield(systems, self.rules).points);
        if let Some(systems) = systems.filter(|_| shield > 0) {
            row.sides = vehicle.sides() as u32;
            row.shield = systems.shields.map(|left| share(left, shield));
        }
    }

    fn parts(&self, systems: &CraftSystems) -> Vec<PartFacts> {
        let catalog = self.level.vehicles();
        let supply = catalog.supply(systems, self.rules);
        (systems.parts.iter().enumerate())
            .map(|(nth, part)| PartFacts {
                instance: part.instance.0,
                part: part.part.0,
                hardpoint: part.hardpoint.0,
                integrity: u32::from(part.integrity),
                heat: u32::from(part.heat),
                wait_ms: u32::from(part.wait_ms),
                state: catalog.part_state(part, (&supply, nth)),
            })
            .collect()
    }
}

impl Shown {
    /// The pilot of a ship who knows of `others` ships in a ring around it, for measurements. There
    /// are no star systems and no names.
    pub fn sample(others: u32) -> Shown {
        let craft = |id: u32, state: u32, at: [f32; 3]| ViewCraft {
            vehicle: 1,
            craft: id,
            level: contact_level::IDENTIFIED,
            state,
            at,
            turn: [0.0, 0.0, 0.0, 1.0],
            reach_m: 10.0,
            hull: 1.0,
            shield: [1.0; 4],
            sides: 2,
            ..ViewCraft::default()
        };
        let ring = |id: u32| {
            let (sin, cos) = collision::trig::sin_cos_deg(id as f32 * 360.0 / others as f32);
            craft(
                1 + id,
                view_craft::ENEMY,
                [cos * 2_000.0, sin * 2_000.0, 0.0],
            )
        };
        Shown {
            seat: Some(ViewSeat {
                vehicle: 1,
                craft: 1,
                state: view_seat::STEERS | view_seat::SENSORS,
                target: NO_ID,
                sensors_m: 8_000.0,
                ..ViewSeat::default()
            }),
            crafts: std::iter::once(craft(1, view_craft::OWN | view_craft::PARTY, [0.0; 3]))
                .chain((1..=others).map(ring))
                .collect(),
            parts: Vec::new(),
            space: None,
            galaxy_ms: 0,
            vehicles: Arc::default(),
            stars: Arc::default(),
            words: Arc::new(|_| None),
            places: Mutex::default(),
        }
    }

    /// Adds the public rows of mod components that belong to the vehicles that the player knows of.
    /// The rows of each component are in the order of their numbers.
    pub fn add_rows(
        &self,
        components: &mut BTreeMap<String, Vec<(u32, Vec<u8>)>>,
        snapshot: &Snapshot,
    ) {
        let known: BTreeSet<u32> = self.crafts.iter().map(|craft| craft.craft).collect();
        for section in &snapshot.mod_components {
            let of_crafts = (section.rows.iter()).filter(|(id, _)| known.contains(&id.0));
            let mut added: Vec<(u32, Vec<u8>)> =
                of_crafts.map(|(id, bytes)| (id.0, bytes.clone())).collect();
            if !added.is_empty() {
                let name = format!("{}:{}", section.mod_id, section.component_id);
                let rows = components.entry(name).or_default();
                rows.append(&mut added);
                rows.sort_unstable_by_key(|(id, _)| *id);
            }
        }
    }

    pub fn seat(&self) -> Option<ViewSeat> {
        self.seat
    }

    pub fn crafts(&self) -> &[ViewCraft] {
        &self.crafts
    }

    pub fn parts(&self) -> &[PartFacts] {
        &self.parts
    }

    pub fn space(&self) -> Option<ViewSpace> {
        self.space
    }

    /// The places in a star system, or the star systems of the galaxy for 0.
    pub fn places(&self, system: u64) -> Arc<[ViewPlace]> {
        let mut places = self.places.lock().unwrap_or_else(PoisonError::into_inner);
        let list = (places.entry(system)).or_insert_with(|| match InternId(system) {
            InternId::NONE => self.systems(),
            system => self.places_in(system),
        });
        Arc::clone(list)
    }

    /// The place that the player's ship goes to, and its star system.
    fn goal(&self) -> (InternId, InternId) {
        let goal = InternId(self.space.map_or(0, |space| space.ship.goal));
        let place = self.stars.site(goal).map_or(goal, |site| site.of);
        let system = self.stars.place(place).map_or(place, |place| place.system);
        (place, system)
    }

    fn has_sites(&self, place: InternId) -> bool {
        (self.stars.sites_of(place)).any(|site| !site.record.landings.is_empty())
    }

    fn systems(&self) -> Arc<[ViewPlace]> {
        let here = self.space.map_or(0, |space| space.ship.system);
        let (_, goal) = self.goal();
        (self.stars.systems())
            .map(|system| ViewPlace {
                place: system.id.0,
                system: system.id.0,
                parent: 0,
                at_km: system.record.galaxy_km.map(|km| km as f64),
                radius_km: 0.0,
                kind: place_kind::SYSTEM,
                state: bits(&[
                    (system.id.0 == here, place_state::HERE),
                    (system.id == goal, place_state::GOAL),
                    (
                        system.places.iter().any(|place| self.has_sites(*place)),
                        place_state::SITES,
                    ),
                ]),
            })
            .collect()
    }

    fn places_in(&self, system: InternId) -> Arc<[ViewPlace]> {
        let near = self.space.map_or(0, |space| space.ship.near);
        let (goal, _) = self.goal();
        let row = |place: &Place| ViewPlace {
            place: place.id.0,
            system: place.system.0,
            parent: place.parent.map_or(0, |parent| parent.0),
            at_km: km((self.stars.place_mm(place.id, self.galaxy_ms)).unwrap_or([0; 3])),
            radius_km: self.stars.radius_mm(place.id) as f64 / 1.0e6,
            kind: match place.kind {
                PlaceKind::Body(BodyKind::Star) => place_kind::STAR,
                PlaceKind::Body(BodyKind::Planet) => place_kind::PLANET,
                PlaceKind::Body(BodyKind::Moon) => place_kind::MOON,
                PlaceKind::Body(BodyKind::Belt) => place_kind::BELT,
                PlaceKind::Body(BodyKind::Ring) => place_kind::RING,
                PlaceKind::Station => place_kind::STATION,
                PlaceKind::Poi => place_kind::POI,
            },
            state: bits(&[
                (place.id.0 == near, place_state::HERE),
                (place.id == goal, place_state::GOAL),
                (self.has_sites(place.id), place_state::SITES),
            ]),
        };
        let places = (self.stars.system(system)).map_or(&[][..], |system| &system.places);
        (places.iter())
            .filter_map(|place| self.stars.place(*place).map(row))
            .collect()
    }

    /// The ways from a star system to others, or all of the galaxy for 0.
    pub fn lanes(&self, system: u64) -> Arc<[ViewLane]> {
        let row = |lane: &space_api::LaneDef, [from, to]: [InternId; 2]| ViewLane {
            lane: lane.id.0,
            from: from.0,
            to: to.0,
            danger: u32::from(lane.record.danger_thousandths),
            is_one_way: u32::from(lane.record.one_way),
        };
        match InternId(system) {
            InternId::NONE => (self.stars.lanes())
                .map(|lane| row(lane, lane.systems))
                .collect(),
            from => (self.stars.lanes_from(from))
                .map(|(lane, to)| row(lane, [from, to]))
                .collect(),
        }
    }

    /// The name of a record as the player reads it. A record whose name says nothing has the id
    /// that the mod gave it.
    pub fn name(&self, number: u64) -> Option<String> {
        let id = InternId(number);
        let (vehicles, stars) = (&self.vehicles, &self.stars);
        let of_vehicle = || {
            let vehicle = vehicles.vehicle(id)?;
            Some((Some(&vehicle.record.name), &vehicle.name))
        };
        let of_part = || {
            let part = vehicles.part(id)?;
            Some((Some(&part.record.name), &part.name))
        };
        let of_place = || {
            let own = stars.place(id).map(|place| &place.name);
            let own = own.or_else(|| Some(&stars.system(id)?.name))?;
            Some((stars.shown_name(id), own))
        };
        let of_site = || {
            let site = stars.site(id)?;
            Some((stars.site_name(site), &site.name))
        };
        let of_lane = || {
            let lane = stars.lane(id)?;
            Some((Some(&lane.record.name), &lane.name))
        };
        let (shown, own) = (of_vehicle().or_else(of_part))
            .or_else(of_place)
            .or_else(of_site)
            .or_else(of_lane)?;
        let words = shown.and_then(|shown| (self.words)(shown));
        Some(
            words
                .filter(|words| !words.is_empty())
                .unwrap_or_else(|| own.clone()),
        )
    }
}

#[cfg(feature = "wasm-mods")]
impl wasm_host::VehicleView for Shown {
    fn seat(&self) -> Option<ViewSeat> {
        self.seat()
    }

    fn crafts(&self) -> &[ViewCraft] {
        self.crafts()
    }

    fn parts(&self) -> &[PartFacts] {
        self.parts()
    }

    fn space(&self) -> Option<ViewSpace> {
        self.space()
    }

    fn places(&self, system: u64) -> Arc<[ViewPlace]> {
        self.places(system)
    }

    fn lanes(&self, system: u64) -> Arc<[ViewLane]> {
        self.lanes(system)
    }

    fn name(&self, number: u64) -> Option<String> {
        self.name(number)
    }
}
