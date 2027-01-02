//! The autosaves of a campaign whose ships fly (`campaign_host`).
//!
//! In an area the game makes an autosave after the player came in from another one
//! (`sim_host::AutosaveDue`). A flight goes through no areas. So the player's own game asks its
//! host once a second where the ship of the player is ([`look`]), and [`Flight`] says after which
//! of these looks an autosave is owed:
//!
//! - The ship came into space from an area or from a place where the story had it.
//! - The ship arrived in another star system.
//! - The ship arrived at another planet or station after a fast flight.
//! - The ship was held at a port of a station or of another ship.
//! - The ship landed, and the player is still in it. A player who lands in another area gets the
//!   autosave of that area and no second one.
//!
//! An autosave waits while the ship is in a jump, on the way down to an area or up from one, or in
//! a fight ([`refusal`]). The player can still save by hand then.

use sim::craft::CraftState;
use sim::travel::Travel;
use sim::{CellId, FrameMotion, InGalaxy, InternId, Seat, SimId, Snapshot, Universe};
use sim_core::universe::CellKind;
use space_api::Spot;

/// Why an autosave waits. The game knows by the first three words that it can try again.
const JUMPS: &str = "You cannot save during a jump.";
const LANDS: &str = "You cannot save while the ship lands or takes off.";
const FIGHTS: &str = "You cannot save during a fight of ships.";

/// How many crafts can hold each other in a row, such as a pod at a ship at a station.
const MAX_HELD: usize = 8;

/// Where the ship of a player is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Whereabouts {
    /// In an area, or at a place where the story of the game has the ship.
    Ground {
        /// Whether the player is in a ship.
        is_aboard: bool,
    },
    /// In a fast flight, in a jump, or on the way between space and an area.
    OnWay,
    Space(Stay),
}

/// A ship in open space that nothing moves but its own engines.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Stay {
    /// There is none for a player who floats in space.
    pub ship: Option<SimId>,
    /// There is none between the stars.
    pub system: Option<InternId>,
    /// The planet, the station or the point of interest in whose space the ship is.
    pub near: Option<InternId>,
    /// Whether another craft holds the ship at a port or on its deck.
    pub is_held: bool,
}

/// What the host says about the ship of a player.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Seen {
    /// The module of the cell with the player's character. The player's own game can still be in
    /// the cell before, and then it does not use this answer.
    pub module: Option<String>,
    pub at: Whereabouts,
}

/// Why an autosave is owed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Moment {
    Launched,
    Arrived,
    Docked,
    Landed,
}

/// What the looks at the ship said until now. A new one belongs to each session and to each save
/// that is loaded, and owes nothing for the place where the player begins.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Flight {
    /// The last place that was not on a way.
    last: Option<Whereabouts>,
    /// Whether the ship was on a way since then.
    was_on_way: bool,
    /// How many areas the player had come into when the ship was last in the air.
    areas_in_air: Option<usize>,
}

impl Flight {
    /// Takes in where the ship is. `areas` says how many areas the player has come into in this
    /// session. The answer is why an autosave is owed now, if it is.
    pub fn observe(&mut self, at: Whereabouts, areas: usize) -> Option<Moment> {
        let moment = match at {
            Whereabouts::OnWay => {
                self.was_on_way = true;
                self.areas_in_air = Some(areas);
                return None;
            }
            Whereabouts::Ground { is_aboard } => {
                // The rule for areas makes the autosave for somebody who came into another area.
                let is_same_area = self.areas_in_air.take() == Some(areas);
                (is_aboard && is_same_area).then_some(Moment::Landed)
            }
            Whereabouts::Space(stay) => {
                self.areas_in_air = Some(areas);
                self.comes_into(&stay)
            }
        };
        let near_before = match self.last {
            Some(Whereabouts::Space(before)) => before.near,
            _ => None,
        };
        let system_before = self.system();
        self.last = Some(match at {
            // Far from everything the ship has not arrived anywhere else yet.
            Whereabouts::Space(stay) => Whereabouts::Space(Stay {
                system: stay.system.or(system_before),
                near: stay.near.or(near_before),
                ..stay
            }),
            on_ground => on_ground,
        });
        self.was_on_way = false;
        moment
    }

    fn system(&self) -> Option<InternId> {
        match self.last? {
            Whereabouts::Space(before) => before.system,
            _ => None,
        }
    }

    /// Why an autosave is owed for a ship that is in space now.
    fn comes_into(&self, stay: &Stay) -> Option<Moment> {
        let before = match self.last {
            None => return self.was_on_way.then_some(Moment::Arrived),
            Some(Whereabouts::Space(before)) => before,
            // Somebody who walks from a station into a ship at its port has not launched.
            Some(Whereabouts::Ground { is_aboard }) => {
                return (is_aboard || self.was_on_way).then_some(Moment::Launched);
            }
            Some(Whereabouts::OnWay) => return None,
        };
        let is_new = |now: Option<InternId>, before| now.is_some() && now != before;
        let is_in_other_system = is_new(stay.system, before.system);
        let is_at_other_place = self.was_on_way && is_new(stay.near, before.near);
        if is_in_other_system || is_at_other_place {
            return Some(Moment::Arrived);
        }
        // A player who gets into a ship that is held already has not docked.
        let docks = stay.is_held && !before.is_held && stay.ship == before.ship;
        docks.then_some(Moment::Docked)
    }
}

/// Looks where the ship of the player in `seat` is. There is no answer for a player without a
/// character.
pub fn look(universe: &mut Universe, seat: Seat) -> Option<Seen> {
    let home = universe.seat_cell(seat)?;
    let level = universe.cell(home)?.sim().level();
    let module = level.module().map(|module| module.name.clone());
    let ship = own_ship(universe, seat);
    let at = whereabouts(universe, home, ship)?;
    Some(Seen { module, at })
}

fn whereabouts(universe: &mut Universe, home: CellId, ship: Option<SimId>) -> Option<Whereabouts> {
    let on_ground = Whereabouts::Ground {
        is_aboard: ship.is_some(),
    };
    match ship.and_then(|ship| journey(universe, ship)) {
        Some(Travel::Moored(_)) => return Some(on_ground),
        Some(_) => return Some(Whereabouts::OnWay),
        None => {}
    }
    let cell = match ship {
        Some(ship) => universe.entity_cell(ship)?,
        None => home,
    };
    if universe.frames().get(&cell)?.kind != CellKind::Space {
        return Some(on_ground);
    }
    let at = universe.in_galaxy(cell)?;
    let (system, near) = match at.spot {
        Some(Spot::In { system, at_mm }) => {
            let stars = universe.cell(cell)?.sim().level().universe();
            let near = stars.moves_with(system, at_mm, at.galaxy_ms);
            (Some(system), near)
        }
        _ => (None, None),
    };
    let craft = ship.and_then(|ship| universe.craft(ship));
    Some(Whereabouts::Space(Stay {
        ship,
        system,
        near,
        is_held: craft.is_some_and(|craft| held_by(&craft).is_some()),
    }))
}

/// The ship of the player in `seat`. The character sits in it or stands in one of its rooms.
fn own_ship(universe: &mut Universe, seat: Seat) -> Option<SimId> {
    let home = universe.seat_cell(seat)?;
    let snapshot = universe.cell_mut(home)?.snapshot();
    let own = snapshot.body(seat)?.id;
    let sits = |craft: &CraftState| (craft.seats.as_ref()).is_some_and(|all| all.of(own).is_some());
    let mut crafts = snapshot.crafts.iter();
    let sits_in = crafts.find(|(_, craft)| sits(craft)).map(|(id, _)| *id);
    sits_in.or_else(|| {
        sim::frame_and_parents(universe.frames(), home)
            .take_while(|frame| frame.kind == CellKind::Interior)
            .find_map(|frame| match frame.motion {
                FrameMotion::Anchored { entity, .. } => Some(entity),
                FrameMotion::Fixed => None,
            })
    })
}

/// The craft that holds `craft` at a port or on its deck.
fn held_by(craft: &CraftState) -> Option<SimId> {
    craft.body?.contact.craft()
}

/// The way on which `ship` is, or the craft that holds it. A ship whose engines only charge flies
/// as always.
fn journey(universe: &mut Universe, ship: SimId) -> Option<Travel> {
    let mut craft = universe.craft(ship)?;
    for _ in 0..MAX_HELD {
        if let Some(travel) = craft.travel.filter(Travel::is_on_way) {
            return Some(travel);
        }
        craft = universe.craft(held_by(&craft)?)?;
    }
    None
}

/// Where the player in `seat` is in the galaxy, for the name of a save. A ship in a fast flight
/// has no place of its own among the cells, but its journey says where it is.
pub fn place(universe: &mut Universe, seat: Seat) -> Option<InGalaxy> {
    let home = universe.seat_cell(seat)?;
    let ship = own_ship(universe, seat);
    let cell = ship.and_then(|ship| universe.entity_cell(ship));
    let at = universe.in_galaxy(cell.unwrap_or(home))?;
    let journey = ship.and_then(|ship| journey(universe, ship));
    let Some(Travel::Cruise(cruise)) = journey else {
        return Some(at);
    };
    let (system, at_mm) = (cruise.system, cruise.at_mm);
    Some(InGalaxy {
        spot: Some(Spot::In { system, at_mm }),
        ..at
    })
}

/// Why no autosave is made now because of what the ship of the player in `seat` does. A save that
/// the player asks for does not follow this.
pub fn refusal(universe: &mut Universe, seat: Seat) -> Option<&'static str> {
    let ship = own_ship(universe, seat)?;
    match journey(universe, ship) {
        Some(Travel::Jump(_)) => return Some(JUMPS),
        Some(Travel::Descent(_)) => return Some(LANDS),
        _ => {}
    }
    let cell = universe.entity_cell(ship)?;
    let around = universe.cell_mut(cell)?.snapshot();
    is_in_fight(&around, ship).then_some(FIGHTS)
}

/// Whether somebody in `around` attacks `ship` or a ship that fights for the party, or one of
/// these attacks somebody. A player who aims at a ship alone is not in a fight.
fn is_in_fight(around: &Snapshot, ship: SimId) -> bool {
    let is_ours =
        |id: SimId, craft: &CraftState| id == ship || craft.pilot.is_some_and(|pilot| pilot.party);
    let ours = |id: SimId| {
        let mut crafts = around.crafts.iter();
        crafts.any(|(other, craft)| *other == id && is_ours(id, craft))
    };
    around.crafts.iter().any(|(id, craft)| {
        let missile = craft.missile.as_ref();
        // A missile belongs to the ship that fired it.
        let own = missile.map_or_else(|| is_ours(*id, craft), |missile| ours(missile.shooter));
        let gunners = craft.seats.iter().flat_map(|seats| &seats.0);
        let mut attacked = (craft.pilot.and_then(|pilot| pilot.target).into_iter())
            .chain(gunners.filter_map(|seat| seat.prey))
            .chain(missile.and_then(|missile| missile.target));
        attacked.any(|target| own != ours(target))
    })
}

#[cfg(feature = "probes")]
#[path = "flight_autosave_probes.rs"]
pub mod probes;
