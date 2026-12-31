//! What mods read of the crafts and change about them (`sim_core::craft::{Crafts, CraftRequest}`).

use std::cell::OnceCell;
use std::sync::Arc;

use bevy_ecs::prelude::{Entity, Query, Res, Resource, World};
use bevy_ecs::system::SystemParam;
use rules::RuleBook;
use sim_core::campaign::{ModRequest, Request};
use sim_core::craft::{
    Camp, ContactFacts, CraftFacts, CraftRequest, Crafts, NewCraft, NewObject, PartFacts,
    PilotOrder, SeatFacts, ShipFacts, contact_level, craft_state, seat_state, under_way,
};
use sim_core::events::topics;
use sim_core::hooks::NO_ID;
use sim_core::math::{Vec3, sub};
use sim_core::{CellId, CraftPos, DetQuat, InternId, PartInstanceId, SimId};
use sim_world::combat::sheet::factions;
use sim_world::contacts::{ContactLevel, Contacts};
use sim_world::craft::{
    Attached, CellPhysics, Contact, CraftBody, CraftPilot, CraftStats, CraftSystems, Order,
    Presence, Route, Seats, SpaceObject, StatEffect, Wing,
};
use sim_world::object::Side;
use sim_world::travel::{Goal, Travel};
use sim_world::{CombatLevel, FactionReputation, Id};
use space_api::{SiteDef, Spot, UniverseCatalog};
use vehicle_api::scripts::DESTROYED;
use vehicle_api::{VehicleDef, heading_of};

use super::craft_hooks::CraftTallies;
use super::craft_seats::Insides;
use super::craft_sky::attacks;
use super::craft_systems::part_rules;
use super::mod_campaign::{Reader, cell_of};
use super::scripts::Scripts;
use super::{
    Clock, Level, RuleBookRes, Static, craft_docks, craft_fleets, craft_news, craft_seats,
    craft_spawn, mod_campaign,
};
use crate::events::Told;
use crate::hooks::Hooks;
use crate::kept::KeepsQueries as _;
use crate::notice::Notice;
use crate::script::mods::{Refusal, refusals};
use crate::script::vehicles::{Vehicles, WayIn};
use crate::script::{Character, Thing};

/// Where a cell is in the galaxy. Only the universe knows it, and it tells the cells before each
/// tick. A world without a universe never knows it.
#[derive(Resource, Clone, Copy, Default)]
pub(crate) struct CellPlace(pub Option<InGalaxy>);

/// Where a cell is in the galaxy, and when.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InGalaxy {
    /// Where the origin of the cell is. An area has none, and neither has the cell of a ship that
    /// is on its way.
    pub spot: Option<Spot>,
    /// How the axes of the cell are turned in the galaxy.
    pub rot: DetQuat,
    pub galaxy_ms: u64,
}

impl InGalaxy {
    /// The star system that the origin of the cell is in.
    pub(super) fn system(&self) -> Option<InternId> {
        match self.spot {
            Some(Spot::In { system, .. }) => Some(system),
            _ => None,
        }
    }

    /// The star system in which something at `at` in the cell is, and where it is there, in
    /// millimetres.
    fn find(&self, at: CraftPos) -> Option<(InternId, [i64; 3])> {
        let Some(Spot::In { system, at_mm }) = self.spot else {
            return None;
        };
        let away = self.rot.turn(at.metres());
        let at_mm = std::array::from_fn(|axis| at_mm[axis] + (away[axis] * 1_000.0).round() as i64);
        Some((system, at_mm))
    }
}

/// A ship, or a character on foot, and what is known of where it is. Mods in the simulation and
/// modules that draw read the same facts of it.
pub struct ShipAt<'a> {
    /// `None` for a character on foot.
    pub craft: Option<SimId>,
    /// Its place in the cell.
    pub at: CraftPos,
    pub travel: Option<&'a Travel>,
    pub level: &'a Level,
    pub is_in_space: bool,
    pub galaxy: Option<InGalaxy>,
    /// The time of the cell.
    pub now_ms: u64,
}

impl ShipAt<'_> {
    /// The star system in which it is, and where it is there, in millimetres.
    pub fn place(&self) -> Option<(InternId, [i64; 3])> {
        match self.travel {
            Some(Travel::Cruise(cruise)) => Some((cruise.system, cruise.at_mm)),
            Some(Travel::Jump(_)) => None,
            _ => self.galaxy.and_then(|galaxy| galaxy.find(self.at)),
        }
    }

    /// What a mod reads of it. `None` in a game without star systems.
    pub fn facts(&self) -> Option<ShipFacts> {
        let stars = self.level.universe();
        if stars.is_empty() {
            return None;
        }
        let left =
            |until_ms: u64| u32::try_from(until_ms.saturating_sub(self.now_ms)).unwrap_or(u32::MAX);
        let mut facts = ShipFacts {
            craft: self.craft.map_or(NO_ID, |craft| craft.0),
            ..ShipFacts::default()
        };
        let mut site = None;
        match self.travel {
            Some(Travel::Charging { goal, until_ms, .. }) => {
                facts.journey = under_way::CHARGES;
                facts.left_ms = left(*until_ms);
                facts.goal = match goal {
                    Goal::Cruise(to) => to.unwrap_or(InternId::NONE).0,
                    Goal::Jump(to) | Goal::Land(to) => to.0,
                    Goal::Launch => 0,
                };
            }
            Some(Travel::Cruise(cruise)) => {
                facts.journey = under_way::CRUISES;
                facts.goal = cruise.target.unwrap_or(InternId::NONE).0;
            }
            Some(Travel::Jump(jump)) => {
                facts.journey = under_way::JUMPS;
                (facts.goal, facts.left_ms) = (jump.to.0, left(jump.until_ms));
            }
            Some(Travel::Descent(descent)) => {
                facts.left_ms = left(descent.until_ms);
                site = stars.site(descent.site);
                if descent.is_up {
                    facts.journey = under_way::RISES;
                } else {
                    (facts.journey, facts.goal) = (under_way::LANDS, descent.site.0);
                }
            }
            Some(Travel::Moored(at)) => site = stars.site(*at),
            None => {}
        }
        // An area of a planet or a station has no place in space, but its record has one.
        let at = self.place();
        if at.is_none() && site.is_none() && self.travel.is_none() && !self.is_in_space {
            let area = self.level.name();
            let is_here = |site: &&SiteDef| site.area.eq_ignore_ascii_case(area);
            site = stars.sites().find(is_here);
            facts.site = site.map_or(0, |site| site.id.0);
        }
        if let Some((system, at_mm)) = at {
            facts.system = system.0;
            let galaxy_ms = self.galaxy.map_or(0, |galaxy| galaxy.galaxy_ms);
            if let Some(near) = stars.moves_with(system, at_mm, galaxy_ms) {
                facts.near = near.0;
                let middle = stars.place_mm(near, galaxy_ms).unwrap_or(at_mm);
                let away: [f64; 3] = std::array::from_fn(|axis| {
                    (i128::from(at_mm[axis]) - i128::from(middle[axis])) as f64 / 1.0e6
                });
                facts.near_km = away.iter().map(|part| part * part).sum::<f64>().sqrt() as f32;
            }
        } else if let Some(place) = site.and_then(|site| stars.place(site.of)) {
            (facts.near, facts.system) = (place.id.0, place.system.0);
        }
        Some(facts)
    }
}

/// What a cell has that is the same for all of its crafts.
#[derive(Clone, Copy)]
pub(crate) struct Around<'a> {
    pub level: &'a Level,
    pub book: &'a RuleBook,
    pub is_in_space: bool,
    pub cell: CellId,
    pub galaxy: Option<InGalaxy>,
    pub now_ms: u64,
    pub contacts: &'a Contacts,
    pub tables: (&'a CombatLevel, &'a FactionReputation),
}

impl<'a> Around<'a> {
    fn of(world: &'a World) -> Self {
        Self {
            level: &world.resource::<Static>().0,
            book: &world.resource::<RuleBookRes>().0,
            is_in_space: world.resource::<CellPhysics>().is_open_space(),
            cell: cell_of(world),
            galaxy: world.resource::<CellPlace>().0,
            now_ms: world.resource::<Clock>().time_ms,
            contacts: world.resource::<Contacts>(),
            tables: (
                world.resource::<CombatLevel>(),
                world.resource::<FactionReputation>(),
            ),
        }
    }

    /// The craft or the character on foot at `at`, for the question where it is.
    fn ship_at(
        &self,
        craft: Option<SimId>,
        at: CraftPos,
        travel: Option<&'a Travel>,
    ) -> ShipAt<'a> {
        ShipAt {
            craft,
            at,
            travel,
            level: self.level,
            is_in_space: self.is_in_space,
            galaxy: self.galaxy,
            now_ms: self.now_ms,
        }
    }
}

/// What a craft can have, as a query of the world gives it.
pub(crate) type Columns = (
    &'static Id,
    &'static CraftBody,
    Option<&'static Seats>,
    Option<&'static CraftSystems>,
    Option<&'static CraftPilot>,
    Option<&'static Travel>,
    Option<&'static CraftStats>,
);

type Column<'a> = (
    &'a Id,
    &'a CraftBody,
    Option<&'a Seats>,
    Option<&'a CraftSystems>,
    Option<&'a CraftPilot>,
    Option<&'a Travel>,
    Option<&'a CraftStats>,
);

/// A craft with everything that a mod or a script can read of it.
pub(crate) struct CraftRow<'a> {
    id: SimId,
    around: Around<'a>,
    body: &'a CraftBody,
    seats: Option<&'a Seats>,
    systems: Option<&'a CraftSystems>,
    pilot: Option<&'a CraftPilot>,
    travel: Option<&'a Travel>,
    /// The mass of its cargo, in kilograms.
    cargo_kg: u32,
    known: Known,
}

/// What the mods have read of a craft. All of them see the same moment, so each of it is worked
/// out only once.
#[derive(Default)]
struct Known {
    camp: OnceCell<Option<Side>>,
    strength: OnceCell<f32>,
    facts: OnceCell<Option<CraftFacts>>,
    parts: OnceCell<Vec<PartFacts>>,
    seats: OnceCell<Vec<SeatFacts>>,
    contacts: OnceCell<Vec<ContactFacts>>,
}

/// The vehicles among the `crafts` of a cell, by rising number. A missile has a body too, but it
/// is no vehicle.
pub(crate) fn gather<'a>(
    around: Around<'a>,
    crafts: impl Iterator<Item = Column<'a>>,
) -> Vec<CraftRow<'a>> {
    let mut rows: Vec<_> = crafts
        .filter(|(_, body, ..)| around.level.vehicles().vehicle(body.class).is_some())
        .map(
            |(id, body, seats, systems, pilot, travel, stats)| CraftRow {
                id: id.0,
                around,
                body,
                seats,
                systems,
                pilot,
                travel,
                cargo_kg: stats.map_or(0, |stats| stats.load.cargo_kg as u32),
                known: Known::default(),
            },
        )
        .collect();
    rows.sort_unstable_by_key(|row| row.id);
    rows
}

fn rows_of(world: &World) -> Vec<CraftRow<'_>> {
    // The components are known as soon as the world has done a tick.
    let Some(mut query) = world.try_query::<Columns>() else {
        return Vec::new();
    };
    gather(Around::of(world), query.iter(world))
}

/// Who the characters are that can sit in a craft.
pub(crate) trait People {
    /// Whether a character belongs to the players.
    fn is_party(&self, who: SimId) -> bool;
    fn faction(&self, who: SimId) -> Option<u8>;
}

impl People for Reader<'_> {
    fn is_party(&self, who: SimId) -> bool {
        Reader::is_party(self, who)
    }

    fn faction(&self, who: SimId) -> Option<u8> {
        self.row(who)?.faction
    }
}

impl<'a> Reader<'a> {
    /// The crafts that the hook sees.
    fn seen(&self) -> Seen<'_, 'a> {
        let rows = self.crafts.get_or_init(|| {
            let mut rows: Vec<CraftRow<'a>> = (self.worlds.iter())
                .flat_map(|world| rows_of(world))
                .collect();
            rows.sort_unstable_by_key(|row| row.id);
            rows
        });
        Seen { rows, people: self }
    }

    /// The side of a craft that is here.
    pub(super) fn craft_side(&self, craft: SimId) -> Option<Side> {
        let seen = self.seen();
        seen.camp(seen.row(craft)?)
    }

    /// How much of its hull a craft still has, in whole percent.
    pub(super) fn hull_percent(&self, craft: SimId) -> Option<i32> {
        self.seen().hull_percent(craft)
    }

    /// The price of a change of a part at a workshop ([`Seen::part_price`]).
    pub(super) fn part_price(
        &self,
        craft: SimId,
        change: (InternId, Option<InternId>),
    ) -> Result<i32, Notice> {
        self.seen().part_price(craft, change)
    }

    /// The characters in the seats of a craft.
    pub(super) fn crew(&self, craft: SimId) -> Vec<SimId> {
        let seen = self.seen();
        let seats = seen.row(craft).and_then(|row| row.seats);
        let seats = seats.into_iter().flat_map(|seats| &seats.0);
        seats.filter_map(|seat| seat.occupant).collect()
    }
}

impl People for &[Thing] {
    fn is_party(&self, who: SimId) -> bool {
        character(self, who).is_some_and(|character| character.party)
    }

    fn faction(&self, who: SimId) -> Option<u8> {
        character(self, who).map(|character| character.faction)
    }
}

/// The character `who` among the `things` of the scripts, which are sorted by their numbers.
fn character(things: &[Thing], who: SimId) -> Option<&Character> {
    let at = things
        .binary_search_by_key(&who.0, |thing| thing.id.0)
        .ok()?;
    things[at].character.as_ref()
}

/// A ship and everything that a script in its inside can read of it.
#[derive(Clone)]
pub(crate) struct ShipSeen {
    id: SimId,
    facts: CraftFacts,
    cargo_kg: u32,
    parts: Vec<PartFacts>,
    seats: Vec<SeatFacts>,
    contacts: Vec<ContactFacts>,
    ship: Option<ShipFacts>,
    /// The star systems around the ship. The level of its inside has none.
    stars: Arc<UniverseCatalog>,
}

impl ShipSeen {
    /// The ship `craft` as `world`, the cell that it is in, knows it.
    pub fn of(world: &World, craft: SimId) -> Option<Self> {
        let reader = Reader::new(vec![world]);
        let seen = reader.seen();
        Some(Self {
            id: craft,
            facts: seen.craft(craft)?,
            cargo_kg: seen.cargo(craft)?,
            parts: seen.parts(craft).to_vec(),
            seats: seen.seats(craft).to_vec(),
            contacts: seen.contacts(craft).to_vec(),
            ship: seen.ship(craft),
            stars: Arc::clone(world.resource::<Static>().0.universe()),
        })
    }
}

/// The ship in whose inside a cell is, as it was at the end of the last tick. The universe tells
/// it to the cells whose scripts can ask.
#[derive(Resource, Clone, Default)]
pub(crate) struct OwnShip(pub Option<Arc<ShipSeen>>);

/// What the stage of the scripts reads of the crafts of its cell.
#[derive(SystemParam)]
pub(crate) struct CraftsOfCell<'w, 's> {
    crafts: Query<'w, 's, Columns>,
    physics: Res<'w, CellPhysics>,
    place: Res<'w, CellPlace>,
    contacts: Res<'w, Contacts>,
    fights: Res<'w, CombatLevel>,
    standing: Res<'w, FactionReputation>,
    insides: Res<'w, Insides>,
    own: Res<'w, OwnShip>,
}

impl CraftsOfCell<'_, '_> {
    /// The crafts as the scripts of a step see them, with the characters `things`.
    pub fn seen<'a>(
        &'a self,
        (level, book): (&'a Level, &'a RuleBook),
        (cell, now_ms): (CellId, u64),
        things: &'a [Thing],
    ) -> ForScripts<'a> {
        let around = Around {
            level,
            book,
            is_in_space: self.physics.is_open_space(),
            cell,
            galaxy: self.place.0,
            now_ms,
            contacts: &self.contacts,
            tables: (&self.fights, &self.standing),
        };
        let own = self.own.0.as_deref();
        ForScripts {
            cell: self,
            around,
            things,
            own,
            rows: OnceCell::new(),
        }
    }
}

/// The crafts of a cell as its scripts see them. Nothing is gathered before a script asks.
pub(crate) struct ForScripts<'a> {
    cell: &'a CraftsOfCell<'a, 'a>,
    around: Around<'a>,
    things: &'a [Thing],
    own: Option<&'a ShipSeen>,
    rows: OnceCell<Vec<CraftRow<'a>>>,
}

impl<'a> ForScripts<'a> {
    fn seen(&self) -> Seen<'_, 'a> {
        let gather = || gather(self.around, self.cell.crafts.iter());
        Seen {
            rows: self.rows.get_or_init(gather),
            people: &self.things,
        }
    }

    /// The ship in whose inside the cell is, if it is `craft`.
    fn own(&self, craft: SimId) -> Option<&'a ShipSeen> {
        self.own.filter(|own| own.id == craft)
    }
}

impl Crafts for ForScripts<'_> {
    fn list(&self, after: u32, most: usize) -> Vec<SimId> {
        self.seen().list(after, most)
    }

    fn craft(&self, craft: SimId) -> Option<CraftFacts> {
        let own = self.own(craft).map(|own| own.facts);
        own.or_else(|| self.seen().craft(craft))
    }

    fn cargo(&self, craft: SimId) -> Option<u32> {
        let own = self.own(craft).map(|own| own.cargo_kg);
        own.or_else(|| self.seen().cargo(craft))
    }

    fn parts(&self, craft: SimId) -> &[PartFacts] {
        match self.own(craft) {
            Some(own) => &own.parts,
            None => self.seen().parts(craft),
        }
    }

    fn seats(&self, craft: SimId) -> &[SeatFacts] {
        match self.own(craft) {
            Some(own) => &own.seats,
            None => self.seen().seats(craft),
        }
    }

    fn contacts(&self, craft: SimId) -> &[ContactFacts] {
        match self.own(craft) {
            Some(own) => &own.contacts,
            None => self.seen().contacts(craft),
        }
    }

    fn ship(&self, craft: SimId) -> Option<ShipFacts> {
        match self.own(craft) {
            Some(own) => own.ship,
            None => self.seen().ship(craft),
        }
    }

    fn name(&self, number: u64) -> Option<String> {
        let id = InternId(number);
        name_in(self.around.level, id)
            .or_else(|| self.own.and_then(|own| name_of_stars(&own.stars, id)))
    }
}

impl Vehicles for ForScripts<'_> {
    fn is_last_script(&self, script: &str) -> bool {
        let mut vehicles = self.around.level.vehicles().vehicles();
        vehicles.any(|vehicle| vehicle.script(DESTROYED) == Some(script))
    }

    fn place(&self, craft: SimId) -> Option<(Vec3, f32)> {
        let body = self.seen().row(craft)?.body.body;
        Some((body.pos.metres_f32(), heading_of(body.rot)))
    }

    fn seat_of(&self, who: SimId) -> Option<(SimId, String)> {
        // The ship around the cell is in another one, and so are those who sit in it.
        let mut rows = self.seen().rows.iter();
        rows.find_map(|row| {
            let nth = usize::from(row.seats?.of(who)?);
            let seat = row.vehicle()?.seats.get(nth)?;
            Some((row.id, seat.name.clone()))
        })
    }

    fn own_ship(&self) -> Option<SimId> {
        self.own.map(|own| own.id)
    }

    fn around(&self, at: Vec3) -> Option<ShipFacts> {
        let at = CraftPos::from_metres(at.map(f64::from))?;
        self.around.ship_at(None, at, None).facts()
    }

    fn way_in(&self, craft: SimId, seat: InternId, from: Vec3) -> Option<WayIn<'_>> {
        // Nobody gets into a ship with an inside of its own from here.
        if self.cell.insides.has(craft) {
            return None;
        }
        let row = self.seen().row(craft)?;
        let (vehicle, seats, body) = (row.vehicle()?, row.seats?, &row.body.body);
        let mut wanted = (vehicle.seats.iter().zip(&seats.0)).enumerate();
        let (nth, (own, _)) = wanted.find(|(_, (own, state))| match seat {
            // A seat with a check is only for those who name it.
            InternId::NONE => {
                state.occupant.is_none() && !own.is_locked(state) && own.entry_check().is_none()
            }
            seat => InternId::of(&own.name) == seat,
        })?;
        let reach = self.around.book.vehicles.seats.reach_m;
        let far = |place: &Vec3| flat_distance(*place, from);
        let places = vehicle.exits(nth).into_iter();
        let places = places.map(|place| body.point(place).map(|part| part as f32));
        Some(WayIn {
            is_near: vehicle.in_reach(nth, body, from, reach),
            at: places.min_by(|a, b| far(a).total_cmp(&far(b)))?,
            check: own.entry_check(),
        })
    }
}

/// How far `a` is from `b` along the ground.
fn flat_distance(a: Vec3, b: Vec3) -> f32 {
    crate::math::flat_length(sub(a, b))
}

/// The crafts that a hook or a script sees, by rising number, and the characters in them.
#[derive(Clone, Copy)]
struct Seen<'r, 'a> {
    rows: &'r [CraftRow<'a>],
    people: &'r dyn People,
}

impl<'r, 'a> Seen<'r, 'a> {
    fn row(self, craft: SimId) -> Option<&'r CraftRow<'a>> {
        let at = self.rows.binary_search_by_key(&craft, |row| row.id).ok()?;
        Some(&self.rows[at])
    }

    /// What the workshop at which `craft` is asks for this change of the part in a hardpoint, in
    /// credits (`vehicle_api::VehicleCatalog::price`). Without a part the hardpoint is empty after
    /// that. It is an error when there is no workshop or when the part does not fit.
    fn part_price(
        self,
        craft: SimId,
        (hardpoint, part): (InternId, Option<InternId>),
    ) -> Result<i32, Notice> {
        let row = self.row(craft).ok_or(Notice::NoWorkshop)?;
        let catalog = row.around.level.vehicles();
        let rules = &row.around.book.vehicles.workshop;
        let others = self.rows.iter().map(|row| (row.id, row.body, row.systems));
        let stands = (!row.around.level.is_open_space()).then_some(rules.stands_m_s);
        (catalog.workshop((craft, row.body), others, stands)).ok_or(Notice::NoWorkshop)?;
        let own = row.vehicle().zip(row.systems);
        let (vehicle, systems) = own.ok_or(Notice::CannotUpgrade)?;
        let place = vehicle.place_in(systems, hardpoint);
        let hardpoint = place.map_or(hardpoint, |place| place.id);
        let is_there = |fitted: &sim_world::craft::FittedPart| {
            fitted.hardpoint == hardpoint && Some(fitted.part) == part
        };
        let fits = catalog.with_part(vehicle, systems, (hardpoint, part));
        if fits.is_err() || systems.parts.iter().any(is_there) {
            return Err(Notice::CannotUpgrade);
        }
        Ok(catalog.price(systems, (hardpoint, part), rules.trade_in))
    }

    fn list(self, after: u32, most: usize) -> Vec<SimId> {
        let from = match after {
            0 => 0,
            after => self.rows.partition_point(|row| row.id.0 <= after),
        };
        let rows = self.rows[from..].iter().take(most);
        rows.map(|row| row.id).collect()
    }

    fn craft(self, craft: SimId) -> Option<CraftFacts> {
        let row = self.row(craft)?;
        *row.known.facts.get_or_init(|| self.facts_of(row))
    }

    fn cargo(self, craft: SimId) -> Option<u32> {
        self.row(craft).map(|row| row.cargo_kg)
    }

    fn parts(self, craft: SimId) -> &'r [PartFacts] {
        (self.row(craft)).map_or(&[], |row| row.known.parts.get_or_init(|| row.parts()))
    }

    fn seats(self, craft: SimId) -> &'r [SeatFacts] {
        (self.row(craft)).map_or(&[], |row| row.known.seats.get_or_init(|| row.seats()))
    }

    fn contacts(self, craft: SimId) -> &'r [ContactFacts] {
        let find = |row| self.contacts_of(row);
        (self.row(craft)).map_or(&[], |row| row.known.contacts.get_or_init(|| find(row)))
    }

    fn ship(self, craft: SimId) -> Option<ShipFacts> {
        let row = self.row(craft)?;
        let ship = row
            .around
            .ship_at(Some(craft), row.body.body.pos, row.travel);
        ship.facts()
    }

    /// Whether a craft is on the side of the players, and its faction. A craft with nobody in it
    /// is on no side.
    /// How much of its hull a craft still has, in whole percent.
    fn hull_percent(self, craft: SimId) -> Option<i32> {
        let row = self.row(craft)?;
        let most = i64::from(row.vehicle()?.record.hull_points);
        let hull = i64::from(row.systems.filter(|_| most > 0)?.hull);
        i32::try_from(hull.max(0) * 100 / most).ok()
    }

    fn camp(self, row: &CraftRow<'_>) -> Option<Side> {
        *row.known.camp.get_or_init(|| self.find_camp(row))
    }

    fn find_camp(self, row: &CraftRow<'_>) -> Option<Side> {
        let side = |party, faction| Side {
            id: row.id.0,
            faction,
            party,
        };
        let crew = || {
            let seats = row.seats.into_iter().flat_map(|seats| &seats.0);
            seats.filter_map(|seat| seat.occupant)
        };
        let people = self.people;
        if row.pilot.is_some_and(|pilot| pilot.party) || crew().any(|who| people.is_party(who)) {
            return Some(side(true, factions::PLAYER));
        }
        let faction = (row.pilot.map(|pilot| pilot.faction))
            .or_else(|| crew().find_map(|who| people.faction(who)))?;
        Some(side(false, faction))
    }

    fn facts_of(self, row: &CraftRow<'_>) -> Option<CraftFacts> {
        let (vehicle, around) = (row.vehicle()?, row.around);
        let (catalog, rules) = (around.level.vehicles(), part_rules(around.book));
        let supply = row.systems.map(|systems| catalog.supply(systems, &rules));
        let senses = catalog.senses(vehicle, row.systems.zip(supply.as_ref()), &rules);
        let shield = row.systems.map(|systems| catalog.shield(systems, &rules));
        let shield_most = shield.map_or(0, |shield| shield.points);
        let steering = row.seats.and_then(|seats| {
            let nth = vehicle.steering(seats)?;
            seats.0.get(nth)?.occupant
        });
        let camp = self.camp(row);
        let states = [
            (vehicle.is_disabled(row.systems), craft_state::OUT),
            (camp.is_some_and(|camp| camp.party), craft_state::PARTY),
            (
                steering.is_some() || row.pilot.is_some(),
                craft_state::STEERED,
            ),
            (
                matches!(row.body.contact, Contact::Ground | Contact::TouchedDown(_)),
                craft_state::GROUNDED,
            ),
            (
                matches!(row.body.contact, Contact::Docked(..)),
                craft_state::DOCKED,
            ),
            (row.travel.is_some(), craft_state::TRAVELS),
            (around.is_in_space, craft_state::IN_SPACE),
            (vehicle.object.is_some(), craft_state::OBJECT),
        ];
        Some(CraftFacts {
            vehicle: vehicle.id.0,
            craft: row.id.0,
            cell: around.cell.0,
            state: states
                .iter()
                .filter(|(is, _)| *is)
                .fold(0, |bits, (_, bit)| bits | bit),
            pilot: steering.map_or(NO_ID, |who| who.0),
            faction: camp.map_or(NO_ID, |camp| u32::from(camp.faction)),
            target: (row.pilot.and_then(|pilot| pilot.target)).map_or(NO_ID, |id| id.0),
            at: row.body.body.pos.metres_f32(),
            turn: row.body.body.rot.unit().map(|part| part as f32),
            vel: row.body.body.vel,
            hull: row.systems.map_or(0, |systems| systems.hull),
            hull_most: vehicle.record.hull_points,
            shield: row.systems.map_or([0; 4], |systems| systems.shields),
            shield_most,
            sides: match shield_most {
                0 => 0,
                _ => vehicle.sides() as u32,
            },
            sensors_m: senses.sensors_m,
            signature: senses.signature,
            parts: row.systems.map_or(0, |systems| systems.parts.len() as u32),
            seats: row.seats.map_or(0, |seats| seats.0.len() as u32),
        })
    }

    fn contacts_of(self, own: &CraftRow<'_>) -> Vec<ContactFacts> {
        let (around, camp) = (own.around, self.camp(own));
        let known = around.contacts.of(own.id).iter();
        known
            .filter_map(|contact| {
                let other = self.row(contact.craft)?;
                let sides = camp.zip(self.camp(other));
                let is_known = contact.level != ContactLevel::Detected;
                let whole = other.vehicle().map_or(0, |known| known.record.hull_points);
                Some(ContactFacts {
                    vehicle: if is_known { other.body.class.0 } else { 0 },
                    craft: contact.craft.0,
                    level: match contact.level {
                        ContactLevel::Detected => contact_level::DETECTED,
                        ContactLevel::Identified => contact_level::IDENTIFIED,
                        ContactLevel::Scanned => contact_level::SCANNED,
                    },
                    age_ms: u32::try_from(around.now_ms.saturating_sub(contact.seen_ms))
                        .unwrap_or(u32::MAX),
                    is_enemy: u32::from(
                        sides.is_some_and(|(own, other)| attacks(around.tables, own, other)),
                    ),
                    at: other.body.body.pos.metres_f32(),
                    vel: other.body.body.vel,
                    strength: if is_known { other.strength() } else { 0.0 },
                    hull: match other.systems {
                        _ if !is_known => 0.0,
                        Some(systems) if whole > 0 => systems.hull as f32 / whole as f32,
                        _ => 1.0,
                    },
                })
            })
            .collect()
    }
}

impl<'a> CraftRow<'a> {
    fn vehicle(&self) -> Option<&'a VehicleDef> {
        self.around.level.vehicles().vehicle(self.body.class)
    }

    /// How strong the craft is. One without parts has no strength.
    fn strength(&self) -> f32 {
        let catalog = self.around.level.vehicles();
        *(self.known.strength)
            .get_or_init(|| (self.systems).map_or(0.0, |systems| catalog.strength(systems)))
    }

    fn parts(&self) -> Vec<PartFacts> {
        let Some(systems) = self.systems else {
            return Vec::new();
        };
        let catalog = self.around.level.vehicles();
        let rules = part_rules(self.around.book);
        let supply = catalog.supply(systems, &rules);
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

    fn seats(&self) -> Vec<SeatFacts> {
        let Some((vehicle, seats)) = self.vehicle().zip(self.seats) else {
            return Vec::new();
        };
        (vehicle.seats.iter().zip(&seats.0).enumerate())
            .map(|(nth, (seat, state))| {
                let crew = (seat.crew(state)).filter(|_| vehicle.has_gunner(nth) || seat.repairs());
                let states = [
                    (seat.steers(), seat_state::STEERS),
                    (state.player != Presence::Never, seat_state::PLAYER),
                    (crew.is_some(), seat_state::CREW),
                    (seat.is_locked(state), seat_state::LOCKED),
                ];
                SeatFacts {
                    seat: InternId::of(&seat.name).0,
                    occupant: state.occupant.map_or(NO_ID, |who| who.0),
                    state: states
                        .iter()
                        .filter(|(is, _)| *is)
                        .fold(0, |bits, (_, bit)| bits | bit),
                    crew_skill: crew.map_or(0, u32::from),
                    unused: 0,
                }
            })
            .collect()
    }
}

impl Crafts for Reader<'_> {
    fn list(&self, after: u32, most: usize) -> Vec<SimId> {
        self.seen().list(after, most)
    }

    fn craft(&self, craft: SimId) -> Option<CraftFacts> {
        self.seen().craft(craft)
    }

    fn cargo(&self, craft: SimId) -> Option<u32> {
        self.seen().cargo(craft)
    }

    fn parts(&self, craft: SimId) -> &[PartFacts] {
        self.seen().parts(craft)
    }

    fn seats(&self, craft: SimId) -> &[SeatFacts] {
        self.seen().seats(craft)
    }

    fn contacts(&self, craft: SimId) -> &[ContactFacts] {
        self.seen().contacts(craft)
    }

    fn ship(&self, craft: SimId) -> Option<ShipFacts> {
        self.seen().ship(craft)
    }

    fn name(&self, number: u64) -> Option<String> {
        name_in(&self.worlds[0].resource::<Static>().0, InternId(number))
    }
}

/// The name of a record, a hardpoint or a seat that `level` knows.
fn name_in(level: &Level, id: InternId) -> Option<String> {
    let catalog = level.vehicles();
    let of_vehicles = || {
        let name = (catalog.vehicle(id).map(|vehicle| &*vehicle.name))
            .or_else(|| catalog.part(id).map(|part| &*part.name))
            .or_else(|| catalog.word(id))?;
        Some(name.to_owned())
    };
    name_of_stars(level.universe(), id).or_else(of_vehicles)
}

/// The name of a star system, a place or a landing site.
fn name_of_stars(stars: &UniverseCatalog, id: InternId) -> Option<String> {
    let name = (stars.system(id).map(|system| &system.name))
        .or_else(|| stars.place(id).map(|place| &place.name))
        .or_else(|| stars.site(id).map(|site| &site.name))?;
    Some(name.clone())
}

/// Whether this world can carry out a request alone, because it is about a craft or a character
/// that is here. Something new with an exact place belongs to the cell that asked. Journeys belong
/// to the universe.
pub(super) fn is_here(world: &mut World, asked: &ModRequest) -> bool {
    let Request::Craft(request) = &asked.request else {
        return false;
    };
    if request.exact().is_some() {
        return true;
    }
    let about = request.about();
    !matches!(request, CraftRequest::Travel { .. })
        && world.kept::<&Id>().iter(world).any(|id| id.0 == about)
}

/// Whether `id` is a vehicle of this world.
pub(super) fn is_craft(world: &mut World, id: SimId) -> bool {
    let level = world.resource::<Static>().0.clone();
    let mut crafts = world.kept::<(&Id, &CraftBody)>();
    let class = (crafts.iter(world)).find_map(|(own, craft)| (own.0 == id).then_some(craft.class));
    class.is_some_and(|class| level.vehicles().vehicle(class).is_some())
}

/// Whether `id` is an object in space that nobody flies.
fn is_object(world: &mut World, id: SimId) -> bool {
    let mut objects = world.kept::<(&Id, &SpaceObject)>();
    objects.iter(world).any(|(own, _)| own.0 == id)
}

/// Carries out what the mod with the number `mod_index` and the id `mod_id` asked about a craft,
/// and tells the mods what is different then.
pub(super) fn change(
    world: &mut World,
    (mod_index, mod_id): (u32, &str),
    request: CraftRequest,
) -> Result<(), Refusal> {
    let about = match request {
        CraftRequest::Create(new) => return create(world, (mod_index, mod_id), &new),
        CraftRequest::CreateObject(new) => {
            return create_object(world, (mod_index, mod_id), &new);
        }
        CraftRequest::Remove { craft } => return remove(world, (mod_index, mod_id), craft),
        // The universe does it. A world alone has no other places.
        CraftRequest::Travel { .. } => return Err(refusals::NOT_NOW),
        CraftRequest::Unseat { who } => craft_of(world, who).ok_or(refusals::SEAT)?,
        _ => request.about(),
    };
    if !is_craft(world, about) {
        return Err(refusals::VEHICLE);
    }
    // Nobody can fly an object.
    let is_flown = matches!(
        request,
        CraftRequest::Pilot { .. } | CraftRequest::Order { .. }
    );
    if is_flown && is_object(world, about) {
        return Err(refusals::SEAT);
    }
    craft_news::after_change(world, about, |world| match request {
        CraftRequest::Pilot { craft, pilot, camp } => hire(world, craft, pilot, camp),
        CraftRequest::Order { craft, order } => command(world, craft, order),
        CraftRequest::Seat { craft, who, seat } => craft_seats::board(world, who, craft, seat),
        CraftRequest::Unseat { who } => craft_seats::alight(world, who),
        CraftRequest::Dock { craft } => craft_docks::dock(world, craft),
        CraftRequest::Undock { craft } => craft_docks::undock(world, craft),
        CraftRequest::CrewSkill { craft, seat, skill } => train(world, craft, seat, skill),
        CraftRequest::Gunner {
            craft,
            seat,
            gunner,
        } => arm(world, craft, seat, gunner),
        CraftRequest::SeatLock { craft, seat, shut } => lock(world, craft, seat, shut),
        CraftRequest::Cargo { craft, kg } => load(world, craft, kg),
        _ => change_systems(world, mod_id, about, request),
    })
}

/// The craft in whose seat the character `who` sits.
fn craft_of(world: &mut World, who: SimId) -> Option<SimId> {
    let mut people = world.kept::<(&Id, &Attached)>();
    let on = (people.iter(world)).find_map(|(id, on)| (id.0 == who).then_some(*on))?;
    on.slot.seat().map(|_| on.parent)
}

/// Creates a craft and remembers which mod made it.
fn create(
    world: &mut World,
    (mod_index, mod_id): (u32, &str),
    new: &NewCraft,
) -> Result<(), Refusal> {
    let made = craft_spawn::create(world, new);
    let id = kept(world, (mod_index, mod_id), made, "vehicles")?;
    let level = world.resource::<Static>().0.clone();
    let vehicle = level.vehicles().named(new.vehicle);
    let key = new.key.to_string();
    let facts = [
        ("mod", mod_id),
        ("key", key.as_str()),
        ("vehicle", vehicle.map_or("", |(vehicle, _)| &vehicle.name)),
    ];
    let actors = [Some(id.0), body_of(new.near)];
    mod_campaign::tell(world, Told::new(topics::VEHICLE_CREATED, actors, &facts));
    Ok(())
}

/// Creates an object in space and remembers which mod made it.
fn create_object(
    world: &mut World,
    (mod_index, mod_id): (u32, &str),
    new: &NewObject,
) -> Result<(), Refusal> {
    let made = craft_spawn::create_object(world, new);
    let id = kept(world, (mod_index, mod_id), made, "objects")?;
    let level = world.resource::<Static>().0.clone();
    let object = level.vehicles().vehicle(new.object);
    let key = new.key.to_string();
    let facts = [
        ("mod", mod_id),
        ("key", key.as_str()),
        ("object", object.map_or("", |object| &object.name)),
    ];
    let actors = [Some(id.0), body_of(new.near)];
    let told = Told::new(topics::SPACE_OBJECT_CREATED, actors, &facts);
    mod_campaign::tell(world, told);
    Ok(())
}

/// `near` when it is a craft or a character. The area and the module can create something too.
fn body_of(near: SimId) -> Option<u32> {
    (near.0 < sim_core::id_space::ENTITY_ID_LIMIT).then_some(near.0)
}

/// Remembers which mod made the new craft `made`. The log names a mod for which the cell had too
/// many `things`.
fn kept(
    world: &mut World,
    (mod_index, mod_id): (u32, &str),
    made: Result<SimId, Refusal>,
    things: &str,
) -> Result<SimId, Refusal> {
    if made == Err(refusals::FULL) && mod_index != mod_campaign::SCRIPTS {
        let cell = cell_of(world).0;
        let tally = &mut world.resource_mut::<CraftTallies>().0;
        let tally = tally.entry(mod_index).or_default();
        tally.faults += 1;
        tally.last_fault = Some(format!(
            "the cell {cell} has too many {things}, so no new one could be created"
        ));
    }
    let id = made?;
    let made = &mut world.resource_mut::<Scripts>().state.mods.made;
    made.insert(id.0, mod_id.to_string());
    Ok(id)
}

/// Takes a craft away. A mod can do this to a craft that it created. With the permission for it
/// (`Hooks::vehicle_removers`) it can do this to every craft. Nobody may be in the craft or at one
/// of its ports, and the craft may not have an inside.
fn remove(
    world: &mut World,
    (mod_index, mod_id): (u32, &str),
    craft: SimId,
) -> Result<(), Refusal> {
    let made = &world.resource::<Scripts>().state.mods.made;
    let is_own = made.get(&craft.0).is_some_and(|of| of == mod_id);
    let may = is_own || (world.resource::<Hooks>().vehicle_removers).contains(&mod_index);
    if !may || !is_craft(world, craft) {
        return Err(refusals::VEHICLE);
    }
    let mut others = world.kept::<&Attached>();
    let is_used =
        others.iter(world).any(|on| on.parent == craft) || world.resource::<Insides>().has(craft);
    if is_used {
        return Err(refusals::NOT_NOW);
    }
    craft_fleets::take(world, craft);
    forget(world, craft);
    Ok(())
}

/// A craft is gone for good. No mod can take it away any more.
pub(super) fn forget(world: &mut World, craft: SimId) {
    if (world.resource::<Scripts>().state.mods.made).contains_key(&craft.0) {
        let made = &mut world.resource_mut::<Scripts>().state.mods.made;
        made.remove(&craft.0);
    }
}

/// Gives the craft another AI pilot, or takes it away. The new one goes on with the order and
/// with the goods of the old one. It stays in the squad when it fights for the same side.
fn hire(world: &mut World, craft: SimId, pilot: InternId, camp: Camp) -> Result<(), Refusal> {
    let level = world.resource::<Static>().0.clone();
    if pilot != InternId::NONE && level.vehicles().pilot(pilot).is_none() {
        return Err(refusals::NAME);
    }
    let mut crafts = world.kept::<(Entity, &Id, Option<&CraftPilot>)>();
    let (entity, _, old) = (crafts.iter(world))
        .find(|(_, id, _)| id.0 == craft)
        .ok_or(refusals::VEHICLE)?;
    let old = old.copied();
    if pilot == InternId::NONE {
        world.entity_mut(entity).remove::<CraftPilot>();
        return Ok(());
    }
    let new = craft_spawn::hired(pilot, camp);
    let is_same =
        |old: &CraftPilot| old.party == new.party && (old.party || old.faction == new.faction);
    let new = match old {
        Some(old) => CraftPilot {
            order: old.order,
            cargo: old.cargo,
            wing: old.wing.filter(|_| is_same(&old)),
            ..new
        },
        None => new,
    };
    world.entity_mut(entity).insert(new);
    Ok(())
}

/// Says how good the crew member without a body in the seat is. A seat without one gets one when
/// there is work for them.
fn train(
    world: &mut World,
    craft: SimId,
    seat: InternId,
    skill: Option<u8>,
) -> Result<(), Refusal> {
    let level = world.resource::<Static>().0.clone();
    let mut crafts = world.kept::<(&Id, &CraftBody, &mut Seats)>();
    let (_, body, mut seats) = (crafts.iter_mut(world))
        .find(|(id, ..)| id.0 == craft)
        .ok_or(refusals::SEAT)?;
    let vehicle = level.vehicles().vehicle(body.class);
    let vehicle = vehicle.ok_or(refusals::VEHICLE)?;
    let nth = (vehicle.seats.iter())
        .position(|own| InternId::of(&own.name) == seat)
        .filter(|nth| vehicle.seats[*nth].repairs() || vehicle.has_gunner(*nth))
        .ok_or(refusals::SEAT)?;
    seats.0.get_mut(nth).ok_or(refusals::SEAT)?.crew_skill = skill;
    Ok(())
}

/// Says who fires the guns of the seat while no player does. The new gunner picks an enemy of its
/// own. A seat without a crew member gets one with it.
fn arm(world: &mut World, craft: SimId, seat: InternId, gunner: InternId) -> Result<(), Refusal> {
    let level = world.resource::<Static>().0.clone();
    let chosen = (gunner != InternId::NONE).then_some(gunner);
    if chosen.is_some_and(|own| level.vehicles().gunner(own).is_none()) {
        return Err(refusals::NAME);
    }
    let mut crafts = world.kept::<(&Id, &CraftBody, &mut Seats)>();
    let (_, body, mut seats) = (crafts.iter_mut(world))
        .find(|(id, ..)| id.0 == craft)
        .ok_or(refusals::SEAT)?;
    let vehicle = level.vehicles().vehicle(body.class);
    let vehicle = vehicle.ok_or(refusals::VEHICLE)?;
    let nth = (vehicle.seats.iter())
        .position(|own| InternId::of(&own.name) == seat)
        .filter(|nth| vehicle.has_gunner(*nth))
        .ok_or(refusals::SEAT)?;
    let state = seats.0.get_mut(nth).ok_or(refusals::SEAT)?;
    if state.gunner != chosen {
        state.gunner = chosen;
        state.prey = None;
        state.error = [0; 2];
    }
    Ok(())
}

/// Locks a seat, or unlocks it. Whoever sits there stays.
fn lock(world: &mut World, craft: SimId, seat: InternId, shut: bool) -> Result<(), Refusal> {
    let level = world.resource::<Static>().0.clone();
    let mut crafts = world.kept::<(&Id, &CraftBody, &mut Seats)>();
    let (_, body, mut seats) = (crafts.iter_mut(world))
        .find(|(id, ..)| id.0 == craft)
        .ok_or(refusals::SEAT)?;
    let vehicle = level.vehicles().vehicle(body.class);
    let mut own = vehicle.ok_or(refusals::VEHICLE)?.seats.iter();
    let nth = own.position(|own| InternId::of(&own.name) == seat);
    let state = nth.and_then(|nth| seats.0.get_mut(nth));
    state.ok_or(refusals::SEAT)?.shut = Some(shut);
    Ok(())
}

/// The cargo of the craft has the mass `kg` from now on. A craft that cannot move has no use
/// for it.
fn load(world: &mut World, craft: SimId, kg: u32) -> Result<(), Refusal> {
    let mut crafts = world.kept::<(&Id, &mut CraftStats)>();
    let (_, mut stats) = (crafts.iter_mut(world))
        .find(|(id, _)| id.0 == craft)
        .ok_or(refusals::NOT_NOW)?;
    stats.load.cargo_kg = kg as f32;
    Ok(())
}

/// Tells the AI pilot of the craft what to do.
fn command(world: &mut World, craft: SimId, order: PilotOrder) -> Result<(), Refusal> {
    let here = |world: &mut World, other: SimId| {
        let is_other = other != craft && is_craft(world, other);
        is_other.then_some(()).ok_or(refusals::VEHICLE)
    };
    let leader = match order {
        PilotOrder::Follow(Some(leader)) => {
            here(world, leader)?;
            // Who follows itself in the end follows nobody.
            let mut pilots = world.kept::<(&Id, &CraftPilot)>();
            let mut wing_of = |id: SimId| {
                let pilot = pilots.iter(world).find(|(own, _)| own.0 == id);
                pilot.and_then(|(_, pilot)| pilot.wing.map(|wing| wing.leader))
            };
            let mut seen = vec![leader];
            while let Some(next) = seen.last().and_then(|last| wing_of(*last)) {
                if next == craft {
                    return Err(refusals::NOT_NOW);
                }
                if seen.contains(&next) {
                    break;
                }
                seen.push(next);
            }
            Some((leader, craft_spawn::free_slot(world, leader)))
        }
        PilotOrder::Attack(target) => {
            here(world, target)?;
            None
        }
        _ => None,
    };
    let most = (world.resource::<RuleBookRes>().0.vehicles.orders).route_places;
    let mut crafts = world.kept::<(Entity, &Id, &CraftBody, &mut CraftPilot, Option<&Route>)>();
    let (entity, _, body, mut pilot, route) = (crafts.iter_mut(world))
        .find(|(_, id, ..)| id.0 == craft)
        .ok_or(refusals::NOT_NOW)?;
    if let PilotOrder::Then(place) = order
        && pilot.order.place().is_some()
    {
        let route = route.filter(|route| route.order == pilot.order);
        let mut places = route.map_or_else(Vec::new, |route| route.places.clone());
        if !usize::try_from(most).is_ok_and(|most| places.len() < most) {
            return Err(refusals::FULL);
        }
        places.push(place);
        let order = pilot.order;
        world.entity_mut(entity).insert(Route { order, places });
        return Ok(());
    }
    if let Some((leader, slot)) = leader
        && pilot.wing.is_none_or(|wing| wing.leader != leader)
    {
        pilot.wing = Some(Wing {
            leader,
            slot,
            formation: InternId::of(craft_spawn::FORMATION),
        });
    }
    pilot.order = match order {
        PilotOrder::Free => Order::Free,
        PilotOrder::Follow(_) if pilot.wing.is_none() => return Err(refusals::NOT_NOW),
        PilotOrder::Follow(_) => Order::Follow,
        PilotOrder::Attack(target) => Order::Attack(target),
        PilotOrder::Hold(place) => Order::Hold(place.unwrap_or(body.body.pos)),
        PilotOrder::Go(place) | PilotOrder::Then(place) => Order::Go(place),
    };
    // The pilot thinks again at once.
    pilot.until_ms = 0;
    world.entity_mut(entity).remove::<Route>();
    Ok(())
}

/// Carries out a request about the systems of the craft: its numbers, its hull or its parts.
fn change_systems(
    world: &mut World,
    mod_id: &str,
    craft: SimId,
    request: CraftRequest,
) -> Result<(), Refusal> {
    let now = world.resource::<Clock>().time_ms;
    let level = world.resource::<Static>().0.clone();
    let catalog = level.vehicles();
    let mut crafts = world.kept::<(&Id, &CraftBody, &mut CraftSystems)>();
    let (_, body, mut systems) = (crafts.iter_mut(world))
        .find(|(id, ..)| id.0 == craft)
        .ok_or(refusals::VEHICLE)?;
    let vehicle = catalog.vehicle(body.class).ok_or(refusals::VEHICLE)?;
    let part_at = |systems: &CraftSystems, hardpoint: InternId| {
        let place = vehicle.place_in(systems, hardpoint);
        let mut parts = systems.parts.iter();
        parts
            .position(|part| place.is_some_and(|place| place.id == part.hardpoint))
            .ok_or(refusals::PART)
    };
    match request {
        CraftRequest::Tune {
            key,
            stat,
            by,
            for_ms,
            ..
        } => {
            let effect = StatEffect {
                of: InternId::of(mod_id),
                key,
                stat,
                by: if for_ms == 0 { 0 } else { by as i16 },
                until_ms: now + u64::from(for_ms),
            };
            if systems.tune(effect) {
                Ok(())
            } else {
                Err(refusals::FULL)
            }
        }
        CraftRequest::Hull { points, .. } => {
            let most = vehicle.record.hull_points;
            if most == 0 {
                return Err(refusals::VEHICLE);
            }
            let least = vehicle.record.least_hull_points;
            systems.hull = systems.hull.saturating_add(points).clamp(least, most);
            Ok(())
        }
        CraftRequest::Part {
            hardpoint,
            integrity,
            ..
        } => {
            let at = part_at(&systems, hardpoint)?;
            systems.parts[at].integrity = u16::try_from(integrity).unwrap_or(1_000).min(1_000);
            Ok(())
        }
        CraftRequest::Switch {
            hardpoint, is_on, ..
        } => {
            let at = part_at(&systems, hardpoint)?;
            systems.parts[at].on = is_on;
            Ok(())
        }
        CraftRequest::Refit {
            hardpoint, part, ..
        } => {
            let part = (part != InternId::NONE).then_some(part);
            if part.is_some_and(|part| catalog.part(part).is_none()) {
                return Err(refusals::NAME);
            }
            let parts = catalog.with_part(vehicle, &systems, (hardpoint, part));
            let parts = parts.map_err(|_| refusals::PART)?;
            // The universe gives the new part its number after the tick.
            let fitted = catalog.refit(vehicle, &mut systems, &parts, PartInstanceId::default);
            fitted.map_err(|_| refusals::PART)
        }
        _ => Err(refusals::VEHICLE),
    }
}
