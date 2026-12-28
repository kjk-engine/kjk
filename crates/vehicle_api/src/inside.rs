//! The inside of a ship, as its record describes it: a room or an area of the game.

use record_types::{FieldError, join};
use sim_core::CraftPos;
use sim_world::craft::RigidState;

use crate::catalog::turned;
use crate::records::{AreaDoor, InsideArea, InsideRecord, RoomBox};

/// The most boxes of an inside.
const MOST_BOXES: usize = 512;
/// No box is further from the middle of the ship than this, in metres.
const FAR_M: f32 = 500.0;

impl InsideRecord {
    /// The walls and the windows. Nobody gets through any of them.
    pub fn solids(&self) -> impl Iterator<Item = &RoomBox> {
        self.walls.iter().chain(&self.windows)
    }

    pub(crate) fn check(&self) -> Result<(), FieldError> {
        if let Some(area) = &self.area {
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
