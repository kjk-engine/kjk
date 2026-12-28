//! The inside of a ship, as its record describes it: a room or an area of the game.

use record_types::{FieldError, join};
use sim_core::{CraftPos, GravityField};
use sim_world::craft::RigidState;

use crate::catalog::{HardpointDef, POD, VehicleCatalog, VehicleDef, turned};
use crate::docking::DOORWAY_M;
use crate::records::{AreaDoor, InsideArea, InsideRecord, RoomBox};

/// The most boxes of an inside.
const MOST_BOXES: usize = 512;
/// No box is further from the middle of the ship than this, in metres.
const FAR_M: f32 = 500.0;
/// A place is on the floor when it is at most so far over or under it, in metres.
const NEAR_FLOOR_M: f32 = 0.1;
/// Half the width of a character who stands in the room, in metres.
const WAIST_M: f32 = 0.25;
/// How high the room has to be for a character, in metres.
const HEAD_M: f32 = 1.7;
/// How weak and how strong the gravity inside can be. 1 is that of the KOTOR games. Who jumps
/// without any gravity would never come down again.
const GRAVITY: [f32; 2] = [0.1, 3.0];

impl InsideRecord {
    /// The walls and the windows. Nobody gets through any of them.
    pub fn solids(&self) -> impl Iterator<Item = &RoomBox> {
        self.walls.iter().chain(&self.windows)
    }

    /// How things fall inside.
    pub fn gravity_field(&self) -> GravityField {
        let thousandths = (self.gravity * 1_000.0).round() as u16;
        match self.wheel_m {
            Some(radius) => GravityField::Spin {
                thousandths,
                radius_m: radius.round() as u32,
            },
            None => GravityField::Uniform { thousandths },
        }
    }

    pub(crate) fn check(&self) -> Result<(), FieldError> {
        let [least, most] = GRAVITY;
        if !(least..=most).contains(&self.gravity) {
            return Err(FieldError::new(
                "inside.gravity",
                format!("the gravity is between {least} and {most}. 1 is that of the KOTOR games"),
            ));
        }
        if self
            .wheel_m
            .is_some_and(|radius| !(1.0..=FAR_M).contains(&radius))
        {
            return Err(FieldError::new(
                "inside.wheel_m",
                format!("the radius of the wheel is between 1 m and {FAR_M} m"),
            ));
        }
        if let Some(area) = &self.area {
            if self.wheel_m.is_some() {
                return Err(FieldError::new(
                    "inside.wheel_m",
                    "only a room with `walls` can be a wheel, because an area of the game does not lie around the axis of the ship",
                ));
            }
            if self.solids().next().is_some() {
                return Err(FieldError::new(
                    "inside.area",
                    "an area has its own walls, so the inside cannot have `walls` or `windows` too",
                ));
            }
            return area.check();
        }
        if self.walls.is_empty() {
            return Err(FieldError::new(
                "inside.walls",
                "the inside needs at least a floor to stand on, or the name of an `area`",
            ));
        }
        let count = self.solids().count();
        if count > MOST_BOXES {
            return Err(FieldError::new(
                "inside",
                format!("it has {count} boxes, and it can have {MOST_BOXES}"),
            ));
        }
        for (list, boxes) in [("walls", &self.walls), ("windows", &self.windows)] {
            for (nth, one) in boxes.iter().enumerate() {
                one.check(&format!("inside.{list}[{nth}]"))?;
            }
        }
        Ok(())
    }

    /// Why no character can stand at `at`. There is nothing to say when one can.
    fn no_place(&self, at: [f32; 3]) -> Option<&'static str> {
        let [x, y, z] = at;
        let is_under = |wall: &RoomBox| {
            (wall.to[2] - z).abs() <= NEAR_FLOOR_M
                && (wall.from[0]..=wall.to[0]).contains(&x)
                && (wall.from[1]..=wall.to[1]).contains(&y)
        };
        let is_in_way = |one: &RoomBox| {
            let least = [x - WAIST_M, y - WAIST_M, z + NEAR_FLOOR_M];
            let most = [x + WAIST_M, y + WAIST_M, z + HEAD_M];
            (0..3).all(|axis| one.from[axis] < most[axis] && least[axis] < one.to[axis])
        };
        if !self.walls.iter().any(is_under) {
            Some("the room has no floor there")
        } else if self.solids().any(is_in_way) {
            Some("a wall or another box of the room is in the way")
        } else {
            None
        }
    }
}

/// The places of `hardpoint` where a character has to stand, each with the name of its field.
fn places_of(hardpoint: &HardpointDef) -> Vec<(&'static str, [f32; 3])> {
    let record = &hardpoint.record;
    let mut found = Vec::new();
    // Nobody walks through a doorway in the floor or in the ceiling.
    if hardpoint.is_way() && record.turn_deg[1..] == [0.0; 2] {
        let (field, [x, y, z]) = match record.door_at {
            Some(door) => ("door_at", door),
            None => ("at", record.at),
        };
        let half = record.half.unwrap_or(DOORWAY_M);
        found.push((field, [x, y, z - half[2]]));
    }
    found.extend(record.repair_at.map(|at| ("repair_at", at)));
    let enter_at = record.enter_at.filter(|_| hardpoint.is_for(POD));
    found.extend(enter_at.map(|at| ("enter_at", at)));
    found
}

impl VehicleDef {
    /// The exits, the doorways and the places for repairs that are not on the floor of the room
    /// inside of the vehicle. There are none when the record describes no room.
    fn outside_the_room(&self) -> Vec<String> {
        // An area of the game has floors of its own.
        let room = self.record.inside.as_ref();
        let Some(inside) = room.filter(|inside| inside.area.is_none()) else {
            return Vec::new();
        };
        let mut found = Vec::new();
        for seat in &self.seats {
            // One good exit is enough, because the game takes the first one with room.
            let mut whys = seat.record.exits.iter().map(|at| inside.no_place(*at));
            if !whys.any(|why| why.is_none()) {
                found.push(format!(
                    "nobody can stand up from the seat `{}`, because none of its `exits` is a free place on the floor of the room inside",
                    seat.name
                ));
            }
        }
        for hardpoint in &self.hardpoints {
            for (field, at) in places_of(hardpoint) {
                if let Some(why) = inside.no_place(at) {
                    found.push(format!(
                        "nobody can stand at `hardpoints.{}.{field}`, because {why}",
                        hardpoint.name
                    ));
                }
            }
        }
        found
    }
}

impl VehicleCatalog {
    /// What is allowed but probably not meant in the vehicles and the sets of parts whose id is
    /// one of `own`: too little power, and places that the room inside of a ship does not have.
    pub fn warnings(&self, own: impl Fn(&str) -> bool) -> Vec<String> {
        let mut found = self.power_warnings(&own);
        for vehicle in self.vehicles().filter(|vehicle| own(&vehicle.name)) {
            let wrong = vehicle.outside_the_room().into_iter();
            found.extend(wrong.map(|says| format!("{}: {says}", vehicle.name)));
        }
        found
    }
}

impl InsideArea {
    /// Every module of the ship. The first one is where people come aboard.
    pub fn modules(&self) -> impl Iterator<Item = &str> {
        std::iter::once(&self.module)
            .chain(&self.more)
            .map(String::as_str)
    }

    /// The ship as somebody in the area sees it. There is none when its middle is out of the
    /// reach of a cell.
    pub fn ship(&self) -> Option<RigidState> {
        let at = CraftPos::from_metres(self.at.map(f64::from))?;
        Some(RigidState::at(at, turned([self.facing_deg, 0.0, 0.0])))
    }

    fn check(&self) -> Result<(), FieldError> {
        let mut known: Vec<String> = Vec::new();
        for (nth, module) in self.modules().enumerate() {
            let path = match nth {
                0 => "inside.area.module".to_string(),
                _ => format!("inside.area.more[{}]", nth - 1),
            };
            let is_letter = |letter: char| letter.is_ascii_alphanumeric() || letter == '_';
            if module.is_empty() || !module.chars().all(is_letter) {
                return Err(FieldError::new(
                    path,
                    format!("`{module}` is not the name of a module, such as `ebo_m12aa`"),
                ));
            }
            let name = module.to_ascii_lowercase();
            if known.contains(&name) {
                return Err(FieldError::new(
                    path,
                    format!("the module `{module}` is in the list twice"),
                ));
            }
            known.push(name);
        }
        let is_near = |at: &f32| (-FAR_M..=FAR_M).contains(at);
        if !self.at.iter().all(is_near) || self.ship().is_none() {
            return Err(FieldError::new(
                "inside.area.at",
                format!("the ship is more than {FAR_M} m away from the origin of the area"),
            ));
        }
        let turn = |path: &str, degrees: f32| match (-360.0..=360.0).contains(&degrees) {
            true => Ok(()),
            false => Err(FieldError::new(
                path,
                "the direction is between -360 and 360 degrees",
            )),
        };
        turn("inside.area.facing_deg", self.facing_deg)?;
        for (name, door) in &self.doors {
            let path = join("inside.area.doors", name);
            turn(&join(&path, "facing_deg"), door.facing_deg)?;
            if door.tag.is_some() == door.at.is_some() {
                return Err(FieldError::new(path, "the door needs either `tag` or `at`"));
            }
            let place = (door.at).map(|at| CraftPos::from_metres(at.map(f64::from)));
            if place.is_some_and(|place| place.is_none()) {
                return Err(FieldError::new(
                    join(&path, "at"),
                    "the place is out of the reach of an area",
                ));
            }
            let is_known = |module: &String| known.contains(&module.to_ascii_lowercase());
            if let Some(module) = door.module.as_ref().filter(|module| !is_known(module)) {
                return Err(FieldError::new(
                    join(&path, "module"),
                    format!("`{module}` is no area of the ship. Add it to `more`"),
                ));
            }
        }
        Ok(())
    }
}

impl AreaDoor {
    /// The door as it looks out of the area, on the floor. There is none for a door with a tag,
    /// because only the area knows where that is.
    pub fn place(&self) -> Option<RigidState> {
        let at = CraftPos::from_metres(self.at?.map(f64::from))?;
        Some(RigidState::at(
            at,
            turned([self.facing_deg + 180.0, 0.0, 0.0]),
        ))
    }
}

impl RoomBox {
    fn check(&self, path: &str) -> Result<(), FieldError> {
        let is_near = |at: &f32| (-FAR_M..=FAR_M).contains(at);
        if !self.from.iter().chain(&self.to).all(is_near) {
            return Err(FieldError::new(
                path,
                format!("the box is more than {FAR_M} m away from the middle of the ship"),
            ));
        }
        if !self.from.iter().zip(&self.to).all(|(from, to)| from < to) {
            return Err(FieldError::new(
                path,
                "each number in `from` has to be smaller than the one in `to`",
            ));
        }
        let is_share = |part: &f32| (0.0..=1.0).contains(part);
        if !self.color.iter().flatten().all(is_share) {
            return Err(FieldError::new(
                format!("{path}.color"),
                "each number of a colour is between 0 and 1",
            ));
        }
        Ok(())
    }
}
