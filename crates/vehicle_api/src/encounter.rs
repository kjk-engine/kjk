//! Fights between ships. A mod puts one in the place of a turret fight of the game, on a
//! lane between two star systems, or at a point of interest.
//!
//! The simulation takes the ships of the fight from here, and it tells the scripts of the
//! module how the fight goes.

use std::collections::BTreeMap;

use record_types::{FieldError, FromRecord, Value, join};
use sim_core::{CraftPos, InternId, Medium};
use sim_world::craft::RigidState;

use crate::catalog::{VehicleCatalog, VehicleDef, turned};
use crate::docking::DockPort;
use crate::inside::at_most;
use crate::records::{EncounterGroup, EncounterRecord, EncounterSide};

/// The most ships that one group can have.
const MOST_SHIPS: u8 = 32;

/// The most ships that all groups of a fight can have together.
const MOST_IN_FIGHT: usize = 512;

/// How long after the beginning of a fight its last group can come, in seconds.
const LATEST_S: f32 = 3_600.0;

/// A checked fight.
#[derive(Debug, Clone, PartialEq)]
pub struct EncounterDef {
    pub id: InternId,
    /// The id of the record as a text.
    pub name: String,
    pub record: EncounterRecord,
}

impl EncounterGroup {
    /// When the group comes, in milliseconds after the beginning of the fight.
    pub fn after_ms(&self) -> u64 {
        (f64::from(self.after_s) * 1_000.0) as u64
    }

    /// Where the first ship of the group is when it comes. The ship of the players is at
    /// `ship` then.
    pub fn place(&self, ship: &RigidState) -> Option<RigidState> {
        let way = ship.rot.turn_f32(self.at_m).map(f64::from);
        let rot = (ship.rot).after(turned([self.facing_deg, 0.0, 0.0]));
        Some(RigidState::at(ship.pos.past(way)?, rot))
    }

    fn is_enemy(&self) -> bool {
        self.side == EncounterSide::Enemy
    }

    /// How many ships of the group are not out of action when it comes.
    pub fn fighting(&self) -> u8 {
        self.count.saturating_sub(self.adrift)
    }

    /// How much of its hull the ship `nth` of the group has when it comes, in thousandths.
    /// A ship that is out of action has 0.
    pub fn hull_of(&self, nth: u8) -> u16 {
        if nth >= self.fighting() {
            return 0;
        }
        let last = f32::from(self.count.saturating_sub(1).max(1));
        let share = f32::from(nth) / last;
        let hull = self.hull[0] + (self.hull[1] - self.hull[0]) * share;
        ((hull * 1_000.0) as u16).clamp(1, 1_000)
    }

    /// Finds a mistake in the numbers of the group.
    fn check(&self) -> Result<(), FieldError> {
        let wrong = |field: &str, says: String| Err(FieldError::new(field, says));
        if !(1..=MOST_SHIPS).contains(&self.count) {
            let says = format!("it is {} and must be 1 to {MOST_SHIPS}", self.count);
            return wrong("count", says);
        }
        if !(0.0..=LATEST_S).contains(&self.after_s) {
            let says = format!("it is {} and must be 0 to {LATEST_S}", self.after_s);
            return wrong("after_s", says);
        }
        if self.hull.iter().any(|share| !(0.0..=1.0).contains(share)) {
            return wrong("hull", "a share of the hull goes from 0 to 1".into());
        }
        if self.adrift > self.count {
            let says = format!("the group has only {} ships", self.count);
            return wrong("adrift", says);
        }
        if self.faction.is_some() && !self.is_enemy() {
            return wrong("faction", "allies have the faction of the players".into());
        }
        Ok(())
    }
}

/// Finds a mistake in the groups of ships that a record or a crate wants to have together.
pub fn check_groups(groups: &BTreeMap<String, EncounterGroup>) -> Result<(), FieldError> {
    for (name, ships) in groups {
        let field = |field: &str| join(&join("groups", name), field);
        ships
            .check()
            .map_err(|wrong| FieldError::new(field(&wrong.path), wrong.says))?;
        let others = [("attacks", &ships.attacks), ("docked_at", &ships.docked_at)];
        for (which, other) in others {
            let Some(other) = other else { continue };
            let wrong = |says: String| Err(FieldError::new(field(which), says));
            match groups.get(other).filter(|_| other != name) {
                None => return wrong(format!("there is no other group `{other}`")),
                Some(them) if them.after_ms() != ships.after_ms() => {
                    return wrong(format!("`{other}` comes at another time"));
                }
                Some(them) if them.fighting() == 0 => {
                    return wrong(format!("all ships of `{other}` are out of action"));
                }
                Some(them) if which == "docked_at" && them.side != ships.side => {
                    return wrong(format!("`{other}` is on another side"));
                }
                Some(_) => {}
            }
        }
    }
    let ships: usize = groups.values().map(|group| usize::from(group.count)).sum();
    at_most("groups", "ships", ships, MOST_IN_FIGHT)
}

impl EncounterDef {
    pub(crate) fn read(id: InternId, name: &str, value: &Value) -> Result<Self, FieldError> {
        let record = EncounterRecord::read(value, "")?;
        let wrong = |field: &str, says: String| Err(FieldError::new(field, says));
        if record
            .replaces
            .iter()
            .any(|module| module.trim().is_empty())
        {
            return wrong("replaces", "a module has a name".into());
        }
        match (&record.ship, record.replaces.is_empty()) {
            (None, false) => {
                return wrong("ship", "a fight in a module names the players' ship".into());
            }
            (Some(_), true) => {
                return wrong(
                    "replaces",
                    "it names no module, so nobody ever gets into the fight with this ship".into(),
                );
            }
            _ => {}
        }
        check_groups(&record.groups)?;
        if record.groups.is_empty() {
            return wrong("groups", "there is no group of ships".into());
        }
        if !record.replaces.is_empty() {
            let fights = |group: &EncounterGroup| group.is_enemy() && group.fighting() > 0;
            if !record.groups.values().any(fights) {
                return wrong(
                    "groups",
                    "there is no group of enemies, so the fight would never end".into(),
                );
            }
            let own = |(_, group): &(&String, &EncounterGroup)| group.faction.is_some();
            if let Some((group, _)) = record.groups.iter().find(own) {
                return wrong(
                    &join(&join("groups", group), "faction"),
                    "a fight in a module is over when all other ships are out of action, so they are all enemies".into(),
                );
            }
        }
        Ok(Self {
            id,
            name: name.to_string(),
            record,
        })
    }

    /// The groups that come when the fight has gone on for at least `from_ms` and less
    /// than `to_ms`.
    pub fn coming(
        &self,
        from_ms: u64,
        to_ms: u64,
    ) -> impl Iterator<Item = (&String, &EncounterGroup)> {
        (self.record.groups.iter())
            .filter(move |(_, group)| (from_ms..to_ms).contains(&group.after_ms()))
    }

    /// How many enemies there are in all. Those that were out of action from the beginning
    /// do not count.
    pub fn enemies(&self) -> usize {
        self.enemies_before(u64::MAX)
    }

    /// How many enemies came before the fight had gone on for `to_ms`.
    pub fn enemies_before(&self, to_ms: u64) -> usize {
        (self.coming(0, to_ms))
            .filter(|(_, group)| group.is_enemy())
            .map(|(_, group)| usize::from(group.fighting()))
            .sum()
    }

    /// Where the ship of the players is when the fight begins.
    pub fn start(&self) -> Option<RigidState> {
        let ship = self.record.ship.as_ref()?;
        let at = CraftPos::from_metres(ship.at_m.map(f64::from))?;
        Some(RigidState::at(at, turned([ship.facing_deg, 0.0, 0.0])))
    }

    /// The seats of `vehicle` for the people on board, in the order in which they are
    /// filled. The first player gets the first one. Then come the seats with turrets, and
    /// last those that steer the ship.
    pub fn berths(&self, vehicle: &VehicleDef) -> Vec<usize> {
        let first = self.first_seat(vehicle);
        let rank = |nth: usize| {
            let seat = &vehicle.seats[nth];
            match first == Some(nth) {
                true => 0,
                false if seat.steers() => 3,
                false if vehicle.turret_of(nth).is_some() => 1,
                false => 2,
            }
        };
        let mut berths: Vec<usize> = (0..vehicle.seats.len())
            .filter(|nth| !vehicle.seats[*nth].is_guarded())
            .collect();
        berths.sort_by_key(|nth| (rank(*nth), *nth));
        berths
    }

    fn first_seat(&self, vehicle: &VehicleDef) -> Option<usize> {
        match self
            .record
            .ship
            .as_ref()
            .and_then(|ship| ship.seat.as_ref())
        {
            Some(name) => (vehicle.seats.iter()).position(|seat| seat.name == *name),
            None => vehicle.pilot_seat(),
        }
    }

    /// The names that lead to no record, and the ships that cannot take part. A record in
    /// `is_faulty` has a message of its own already.
    pub(crate) fn loose_ends(
        &self,
        catalog: &VehicleCatalog,
        is_faulty: impl Fn(InternId) -> bool,
    ) -> Vec<FieldError> {
        let mut errors = Vec::new();
        let mut wrong = |field: String, says: String| errors.push(FieldError::new(field, says));
        let ship_of = |name: &str| -> Result<Option<&VehicleDef>, String> {
            let id = InternId::of(name);
            let Some((vehicle, _)) = catalog.named(id) else {
                return match is_faulty(id) {
                    true => Ok(None),
                    false => Err(format!("there is no vehicle or loadout record `{name}`")),
                };
            };
            match vehicle.tuning(Medium::Vacuum) == InternId::NONE {
                true => Err(format!("`{name}` cannot fly in space")),
                false => Ok(Some(vehicle)),
            }
        };
        if let Some(own) = &self.record.ship {
            match ship_of(&own.ship) {
                Err(says) => wrong("ship.ship".into(), says),
                Ok(None) => {}
                Ok(Some(vehicle)) => match self.first_seat(vehicle) {
                    None => wrong(
                        "ship.seat".into(),
                        match &own.seat {
                            Some(seat) => format!("`{}` has no seat `{seat}`", own.ship),
                            None => format!("nobody can steer `{}` from a seat", own.ship),
                        },
                    ),
                    Some(nth) if vehicle.seats[nth].is_guarded() => wrong(
                        "ship.seat".into(),
                        format!("nobody can sit in `{}`", vehicle.seats[nth].name),
                    ),
                    Some(_) => {}
                },
            }
            if self.start().is_none() {
                wrong("ship.at_m".into(), "it is too far away".into());
            }
        }
        for (name, group) in &self.record.groups {
            let field = |field: &str| join(&join("groups", name), field);
            let own = ship_of(&group.ship);
            let carrier = (group.docked_at.as_ref())
                .and_then(|other| Some((other, self.record.groups.get(other)?)))
                .and_then(|(other, them)| Some((other, ship_of(&them.ship).ok()??)));
            if let (Ok(Some(own)), Some((other, carrier))) = (&own, carrier) {
                let fits =
                    |port: DockPort| !port.is_breach && own.docks().any(|mine| port.takes(&mine));
                if !carrier.docks().any(fits) {
                    let says = format!("no dock port of the ships in `{other}` takes these ships");
                    wrong(field("docked_at"), says);
                }
            }
            if let Err(says) = own {
                wrong(field("ship"), says);
            }
            let pilot = InternId::of(&group.pilot);
            if catalog.pilot(pilot).is_none() && !is_faulty(pilot) {
                wrong(
                    field("pilot"),
                    format!("there is no pilot record `{}`", group.pilot),
                );
            }
            let formation = InternId::of(&group.formation);
            if catalog.formation(formation).is_none() && !is_faulty(formation) {
                wrong(
                    field("formation"),
                    format!("there is no formation record `{}`", group.formation),
                );
            }
        }
        errors
    }
}
