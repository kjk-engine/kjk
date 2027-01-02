//! The inside of a ship, as its record describes it: rooms or an area of the game.
//!
//! A mod writes rooms, doorways, stairs, windows and furniture (`InsideRecord`). The catalogue
//! makes one list of boxes from them ([`Inside`]), and both the simulation and the view read
//! this list. Each room gets a floor, a ceiling and four walls around it. The insides of all
//! rooms, the doorways and the holes for the windows are then cut out of them.
//!
//! A ship whose inside is an area of the game (`InsideArea`) has no such list.

use std::collections::BTreeMap;

use record_types::{FieldError, join};
use sim_core::math::{fmax, fmin};
use sim_core::{CraftPos, GravityField, InternId};
use sim_world::craft::RigidState;

use crate::catalog::{HardpointDef, POD, VehicleCatalog, VehicleDef, turned};
use crate::docking::DOORWAY_M;
use crate::records::{
    AreaDoor, BoxRecord, FurnitureRecord, InsideArea, InsideRecord, PlacedRecord, RoomBox,
    RoomRecord, ShapeAxis, ShapeKind, StairsRecord,
};

/// The most boxes of an inside after the rooms, the stairs and the furniture became boxes.
const MOST_BOXES: usize = 2_048;
/// The most shapes of the furniture of an inside.
const MOST_SHAPES: usize = 8_192;
/// The most boxes and shapes of the insides of all ships together.
pub(crate) const MOST_IN_ALL: usize = 1_048_576;
/// The most shapes of one piece of furniture, and the most boxes that nobody gets through.
const MOST_IN_PIECE: usize = 256;
/// The most areas of the game that one ship can have.
const MOST_AREAS: usize = 64;
/// The most rooms of an inside.
const MOST_ROOMS: usize = 128;
/// The most doorways and windows of an inside together.
const MOST_HOLES: usize = 512;
/// No box is further from the middle of the ship than this, in metres.
const FAR_M: f32 = 500.0;
/// The thinnest and the thickest walls of a room, in metres.
const WALL_M: [f32; 2] = [0.05, 2.0];
/// The highest step of stairs, in metres. A character can step on something that is 0.45 m high.
const STEP_M: f32 = 0.25;
/// Two boxes that go less than this into each other only touch, in metres.
const TOUCH_M: f32 = 0.000_1;
/// The hole for a window goes this far to both sides of the window, so that it goes through the
/// wall.
const THROUGH_M: f32 = 0.5;
/// How wide the frame around a doorway is, in metres.
const FRAME_M: f32 = 0.1;
/// How far this frame stands out from the wall and into the doorway, in metres.
const FRAME_OUT_M: [f32; 2] = [0.03, 0.01];

/// How thick the walls of a cabin are ([`VehicleDef::cabin`]), in metres.
const CABIN_WALL_M: f32 = 0.1;
/// The colour of the lamp in a cabin, and how bright it is.
const CABIN_LAMP: ([f32; 3], f32) = ([1.0, 0.95, 0.86], 0.8);

/// A place is on the floor when it is at most so far over or under it, in metres.
const NEAR_FLOOR_M: f32 = 0.1;
/// Half the width of a character who stands in the room, in metres.
const WAIST_M: f32 = 0.25;
/// How high the room has to be for a character, in metres.
const HEAD_M: f32 = 1.7;
/// How weak and how strong the gravity inside can be. 1 is that of the KOTOR games. Who jumps
/// without any gravity would never come down again.
const GRAVITY: [f32; 2] = [0.1, 3.0];

/// The rooms of a ship as boxes. All places are in metres from the middle of the ship.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Inside {
    /// The floors, the ceilings, the walls and the stairs.
    pub walls: Vec<RoomBox>,
    pub windows: Vec<RoomBox>,
    pub furniture: Vec<Piece>,
    /// Where there is nothing: the insides of the rooms, the doorways and the holes for the
    /// windows. It is empty when the record has only single boxes.
    pub air: Vec<BoxRecord>,
    /// The frames around the doorways. They are only drawn.
    pub frames: Vec<BoxRecord>,
}

/// A piece of furniture at its place.
#[derive(Debug, Clone, PartialEq)]
pub struct Piece {
    /// The boxes that nobody gets through.
    pub solids: Vec<BoxRecord>,
    pub shapes: Vec<PlacedShape>,
    /// How bright the shapes that glow light the room.
    pub light: f32,
}

/// One shape of a piece of furniture at its place.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PlacedShape {
    pub kind: ShapeKind,
    /// The middle of the shape.
    pub at: [f32; 3],
    /// Half of its length, its width and its height along the axes of the piece.
    pub half: [f32; 3],
    /// The direction from one end of a cylinder to the other, along the axes of the piece.
    pub along: ShapeAxis,
    /// How far the front of the shape leans down, in degrees.
    pub pitch_deg: f32,
    /// How the piece is turned, in degrees.
    pub facing_deg: f32,
    pub color: [f32; 3],
    pub glows: bool,
}

impl Inside {
    /// How many boxes and shapes there are.
    pub(crate) fn size(&self) -> usize {
        let pieces = self.furniture.iter();
        let furniture: usize = pieces
            .map(|piece| piece.solids.len() + piece.shapes.len())
            .sum();
        self.walls.len()
            + self.windows.len()
            + self.air.len()
            + self.frames.len()
            + self.furniture.len()
            + furniture
    }

    /// Everything that nobody gets through, each as its corners with the smallest and with the
    /// largest numbers.
    pub fn solids(&self) -> impl Iterator<Item = ([f32; 3], [f32; 3])> + '_ {
        let boxes = self.walls.iter().chain(&self.windows);
        let pieces = self.furniture.iter().flat_map(|piece| &piece.solids);
        boxes
            .map(|one| (one.from, one.to))
            .chain(pieces.map(|one| (one.from, one.to)))
    }

    /// Why no character can stand at `at`. There is nothing to say when one can.
    fn no_place(&self, at: [f32; 3]) -> Option<&'static str> {
        let [x, y, z] = at;
        let is_under = |wall: &RoomBox| {
            (wall.to[2] - z).abs() <= NEAR_FLOOR_M
                && (wall.from[0]..=wall.to[0]).contains(&x)
                && (wall.from[1]..=wall.to[1]).contains(&y)
        };
        let is_in_way = |(from, to): ([f32; 3], [f32; 3])| {
            let least = [x - WAIST_M, y - WAIST_M, z + NEAR_FLOOR_M];
            let most = [x + WAIST_M, y + WAIST_M, z + HEAD_M];
            (0..3).all(|axis| from[axis] < most[axis] && least[axis] < to[axis])
        };
        if !self.walls.iter().any(is_under) {
            Some("the rooms have no floor there")
        } else if self.solids().any(is_in_way) {
            Some("a wall, a window or a piece of furniture is in the way")
        } else {
            None
        }
    }
}

impl InsideRecord {
    /// The rooms as boxes. `furniture` has the records of the pieces. A piece whose record is in
    /// `faulty` is left out, because that record has a message of its own.
    pub(crate) fn build(
        &self,
        furniture: &BTreeMap<InternId, FurnitureRecord>,
        faulty: impl Fn(InternId) -> bool,
    ) -> Result<Inside, FieldError> {
        self.check()?;
        let mut inside = Inside {
            windows: self.windows.clone(),
            ..Inside::default()
        };
        if !self.rooms.is_empty() {
            let rooms = self.rooms.values().map(RoomRecord::inner);
            inside.air.extend(rooms);
            inside.air.extend(self.doorways.iter().cloned());
            inside.air.extend(self.windows.iter().map(hole));
        }
        // Each hole can cut one box into several. A few hundred holes would make so many boxes
        // that they do not fit into the memory, so the boxes are counted after each step.
        let few = |path: &str, boxes: usize, why: &str| match boxes <= MOST_BOXES {
            true => Ok(()),
            false => Err(FieldError::new(
                path,
                format!(
                    "up to here the inside has {boxes} boxes, and it can have {MOST_BOXES}{why}"
                ),
            )),
        };
        let mut built: Vec<BoxRecord> = Vec::new();
        for (name, room) in &self.rooms {
            let path = join("inside.rooms", name);
            let mut shell = room.shell();
            for hole in inside.air.iter().chain(&built) {
                cut(&mut shell, hole);
                let boxes = inside.walls.len() + shell.len();
                let why = ". Each doorway, each window and each room that goes into this one cuts \
                           its walls into more boxes";
                few(&path, boxes, why)?;
            }
            built.push(room.outer());
            inside.walls.extend(shell);
        }
        inside.walls.extend(self.walls.iter().cloned());
        for (nth, stairs) in self.stairs.iter().enumerate() {
            let boxes = inside.walls.len() + stairs.count() as usize;
            few(&format!("inside.stairs[{nth}]"), boxes, "")?;
            stairs.steps(&mut inside.walls);
        }
        inside.frames = self.doorways.iter().flat_map(frame).collect();
        let mut boxes = inside.solids().count();
        few("inside", boxes, "")?;
        let mut shapes = 0;
        for (nth, placed) in self.furniture.iter().enumerate() {
            let id = InternId::of(&placed.kind);
            let Some(record) = furniture.get(&id) else {
                if faulty(id) {
                    continue;
                }
                return Err(FieldError::new(
                    format!("inside.furniture[{nth}].kind"),
                    format!("there is no furniture record `{}`", placed.kind),
                ));
            };
            shapes += record.shapes.len();
            boxes += record.solids.len();
            let path = format!("inside.furniture[{nth}]");
            few(&path, boxes, "")?;
            if shapes > MOST_SHAPES {
                return Err(FieldError::new(
                    path,
                    format!(
                        "up to here the furniture has {shapes} shapes, and it can have {MOST_SHAPES}"
                    ),
                ));
            }
            inside.furniture.push(placed.piece(record));
        }
        Ok(inside)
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
        let is_wheel = |radius: f32| (1.0..=FAR_M).contains(&radius);
        if self.wheel_m.is_some_and(|radius| !is_wheel(radius)) {
            return Err(FieldError::new(
                "inside.wheel_m",
                format!("the radius of the wheel is between 1 m and {FAR_M} m"),
            ));
        }
        if let Some(area) = &self.area {
            if self.wheel_m.is_some() {
                return Err(FieldError::new(
                    "inside.wheel_m",
                    "only a room of its own can be a wheel, because an area of the game does not lie around the axis of the ship",
                ));
            }
            let is_bare = self.rooms.is_empty()
                && self.doorways.is_empty()
                && self.stairs.is_empty()
                && self.walls.is_empty()
                && self.windows.is_empty()
                && self.furniture.is_empty();
            if !is_bare {
                return Err(FieldError::new(
                    "inside.area",
                    "an area has its own walls, so the inside can have none of the fields `rooms`, `doorways`, `stairs`, `walls`, `windows` and `furniture`",
                ));
            }
            return area.check();
        }
        if self.walls.is_empty() && self.rooms.is_empty() {
            return Err(FieldError::new(
                "inside.rooms",
                "the inside needs at least one room, a floor in `walls` to stand on, or the name of an `area`",
            ));
        }
        let holes = self.doorways.len() + self.windows.len();
        for (what, count, most) in [
            ("rooms", self.rooms.len(), MOST_ROOMS),
            ("doorways and windows", holes, MOST_HOLES),
            ("stairs", self.stairs.len(), MOST_BOXES),
            ("walls", self.walls.len(), MOST_BOXES),
            ("pieces of furniture", self.furniture.len(), MOST_BOXES),
        ] {
            at_most("inside", what, count, most)?;
        }
        for (name, room) in &self.rooms {
            room.check(&format!("inside.rooms.{name}"))?;
        }
        for (nth, one) in self.doorways.iter().enumerate() {
            let path = format!("inside.doorways[{nth}]");
            ordered(&path, one.from, one.to)?;
            let is_in_wall = |room: &RoomRecord| meets(&room.outer(), one);
            if !self.rooms.values().any(is_in_wall) {
                return Err(FieldError::new(path, "it is in the wall of no room"));
            }
        }
        for (list, boxes) in [("walls", &self.walls), ("windows", &self.windows)] {
            for (nth, one) in boxes.iter().enumerate() {
                let path = format!("inside.{list}[{nth}]");
                ordered(&path, one.from, one.to)?;
                is_color(&format!("{path}.color"), one.color)?;
            }
        }
        for (nth, one) in self.stairs.iter().enumerate() {
            let path = format!("inside.stairs[{nth}]");
            ordered(&path, one.from, one.to)?;
            is_color(&format!("{path}.color"), one.color)?;
            quarter(&format!("{path}.up_deg"), one.up_deg)?;
        }
        for (nth, one) in self.furniture.iter().enumerate() {
            one.check(&format!("inside.furniture[{nth}]"))?;
        }
        Ok(())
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
    /// What somebody in a seat sees around them while they look out of the first dock port of a
    /// vehicle without rooms, such as an escape pod. It is one room as large as the first box of the
    /// hull, with a lamp and with a hole at the port. It is only drawn, and nobody can stand in it.
    /// There is none when the port is not in a wall of this box.
    pub fn cabin(&self) -> Option<Inside> {
        let hull = self.record.hull.first()?;
        let port = self.docks().next()?;
        if hull.turn_deg != [0.0; 3] {
            return None;
        }
        let corner = |side: f32| -> [f32; 3] {
            let inner = hull.half.map(|half| side * (half - CABIN_WALL_M));
            std::array::from_fn(|axis| hull.at[axis] + inner[axis])
        };
        let room = RoomRecord {
            from: corner(-1.0),
            to: corner(1.0),
            wall_m: CABIN_WALL_M,
            walls: None,
            floor: None,
            ceiling: None,
        };
        let [_, side, up] = port.half;
        let ends = [[-CABIN_WALL_M, -side, -up], [0.0, side, up]];
        let [rear, front] = ends.map(|end| port.at.point(end).map(|part| part as f32));
        let mut hole = BoxRecord {
            from: std::array::from_fn(|axis| fmin(rear[axis], front[axis])),
            to: std::array::from_fn(|axis| fmax(rear[axis], front[axis])),
        };
        // A port can be as large as the vehicle. The hole then leaves room for its frame.
        let through = thinnest(hole.from, hole.to);
        for axis in (0..3).filter(|axis| *axis != through) {
            hole.from[axis] = fmax(hole.from[axis], room.from[axis] + FRAME_M);
            hole.to[axis] = fmin(hole.to[axis], room.to[axis] - FRAME_M);
        }
        ordered("", hole.from, hole.to).ok()?;
        let mut walls = room.shell();
        let whole = walls.len();
        cut(&mut walls, &hole);
        if walls.len() == whole {
            return None;
        }
        let [x, y, _] = hull.at;
        let (color, light) = CABIN_LAMP;
        let lamp = PlacedShape {
            kind: ShapeKind::Box,
            at: [x, y, room.to[2] - 0.02],
            half: [0.3, 0.05, 0.02],
            along: ShapeAxis::X,
            pitch_deg: 0.0,
            facing_deg: 0.0,
            color,
            glows: true,
        };
        Some(Inside {
            walls,
            air: vec![room.inner(), hole.clone()],
            frames: frame(&hole),
            furniture: vec![Piece {
                solids: Vec::new(),
                shapes: vec![lamp],
                light,
            }],
            ..Inside::default()
        })
    }

    /// The exits, the doorways and the places for repairs that are not on the floor of the rooms
    /// inside of the vehicle. There are none when the record describes no rooms. An area of the
    /// game has floors of its own.
    fn outside_the_rooms(&self) -> Vec<String> {
        let Some(inside) = &self.inside else {
            return Vec::new();
        };
        let mut found = Vec::new();
        for seat in &self.seats {
            // One good exit is enough, because the game takes the first one with room.
            let mut whys = seat.record.exits.iter().map(|at| inside.no_place(*at));
            if !whys.any(|why| why.is_none()) {
                found.push(format!(
                    "nobody can stand up from the seat `{}`, because none of its `exits` is a free place on the floor of the rooms inside",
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
    /// one of `own`: too little power, and places that the rooms inside of a ship do not have.
    pub fn warnings(&self, own: impl Fn(&str) -> bool) -> Vec<String> {
        let mut found = self.power_warnings(&own);
        for vehicle in self.vehicles().filter(|vehicle| own(&vehicle.name)) {
            let wrong = vehicle.outside_the_rooms().into_iter();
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
        at_most(
            "inside.area.more",
            "areas",
            self.modules().count(),
            MOST_AREAS,
        )?;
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

impl RoomRecord {
    fn check(&self, path: &str) -> Result<(), FieldError> {
        ordered(path, self.from, self.to)?;
        let [least, most] = WALL_M;
        if !(least..=most).contains(&self.wall_m) {
            return Err(FieldError::new(
                format!("{path}.wall_m"),
                format!(
                    "it is {}, and it has to be between {least} and {most}",
                    self.wall_m
                ),
            ));
        }
        is_color(&format!("{path}.walls"), self.walls)?;
        is_color(&format!("{path}.floor"), self.floor)?;
        is_color(&format!("{path}.ceiling"), self.ceiling)
    }

    fn inner(&self) -> BoxRecord {
        BoxRecord {
            from: self.from,
            to: self.to,
        }
    }

    /// The room with its walls.
    fn outer(&self) -> BoxRecord {
        BoxRecord {
            from: self.from.map(|at| at - self.wall_m),
            to: self.to.map(|at| at + self.wall_m),
        }
    }

    /// The floor, the ceiling and the four walls.
    fn shell(&self) -> Vec<RoomBox> {
        let (from, to) = (self.from, self.to);
        let BoxRecord {
            from: low,
            to: high,
        } = self.outer();
        let part =
            |from: [f32; 3], to: [f32; 3], color: Option<[f32; 3]>| RoomBox { from, to, color };
        let floor = self.floor.or(self.walls);
        let ceiling = self.ceiling.or(self.walls);
        vec![
            part(low, [high[0], high[1], from[2]], floor),
            part([low[0], low[1], to[2]], high, ceiling),
            part(
                [low[0], low[1], from[2]],
                [from[0], high[1], to[2]],
                self.walls,
            ),
            part(
                [to[0], low[1], from[2]],
                [high[0], high[1], to[2]],
                self.walls,
            ),
            part(
                [from[0], low[1], from[2]],
                [to[0], from[1], to[2]],
                self.walls,
            ),
            part(
                [from[0], to[1], from[2]],
                [to[0], high[1], to[2]],
                self.walls,
            ),
        ]
    }
}

impl StairsRecord {
    /// How many steps there are.
    fn count(&self) -> f32 {
        let height = self.to[2] - self.from[2];
        let mut count = 1.0_f32;
        while height > count * STEP_M + TOUCH_M {
            count += 1.0;
        }
        count
    }

    /// Adds the steps. Each goes down to the lower floor.
    fn steps(&self, boxes: &mut Vec<RoomBox>) {
        const GREY: [f32; 3] = [0.36, 0.38, 0.41];
        let (axis, rises) = match quarter("", self.up_deg).unwrap_or(0) {
            0 => (0, true),
            1 => (1, true),
            2 => (0, false),
            _ => (1, false),
        };
        let (height, count) = (self.to[2] - self.from[2], self.count());
        let depth = (self.to[axis] - self.from[axis]) / count;
        let mut nth = 0.0_f32;
        while nth < count {
            let mut step = RoomBox {
                from: self.from,
                to: self.to,
                color: Some(self.color.unwrap_or(GREY)),
            };
            step.to[2] = self.from[2] + height * (nth + 1.0) / count;
            if rises {
                step.from[axis] = self.from[axis] + depth * nth;
                step.to[axis] = self.from[axis] + depth * (nth + 1.0);
            } else {
                step.from[axis] = self.to[axis] - depth * (nth + 1.0);
                step.to[axis] = self.to[axis] - depth * nth;
            }
            boxes.push(step);
            nth += 1.0;
        }
    }
}

impl PlacedRecord {
    fn check(&self, path: &str) -> Result<(), FieldError> {
        is_near(&format!("{path}.at"), self.at)?;
        quarter(&format!("{path}.facing_deg"), self.facing_deg)?;
        is_color(&format!("{path}.color"), self.color)?;
        self.size
            .map_or(Ok(()), |size| is_size(&format!("{path}.size"), size))
    }

    /// The piece at its place, with the size and the colour that it has there.
    fn piece(&self, record: &FurnitureRecord) -> Piece {
        let turns = quarter("", self.facing_deg).unwrap_or(0);
        let wanted = self.size.unwrap_or(record.size);
        let scale: [f32; 3] = std::array::from_fn(|axis| wanted[axis] / record.size[axis]);
        let scaled =
            |at: [f32; 3]| -> [f32; 3] { std::array::from_fn(|axis| at[axis] * scale[axis]) };
        let turned = |[x, y, z]: [f32; 3]| match turns {
            0 => [x, y, z],
            1 => [-y, x, z],
            2 => [-x, -y, z],
            _ => [y, -x, z],
        };
        let placed = |at: [f32; 3]| -> [f32; 3] {
            let at = turned(scaled(at));
            std::array::from_fn(|axis| at[axis] + self.at[axis])
        };
        let solids = record.solids.iter().map(|one| {
            let (one, other) = (placed(one.from), placed(one.to));
            let least = |axis: usize| {
                if one[axis] < other[axis] {
                    one[axis]
                } else {
                    other[axis]
                }
            };
            let most = |axis: usize| {
                if one[axis] < other[axis] {
                    other[axis]
                } else {
                    one[axis]
                }
            };
            BoxRecord {
                from: std::array::from_fn(least),
                to: std::array::from_fn(most),
            }
        });
        let shapes = record.shapes.iter().map(|shape| {
            let middle = std::array::from_fn(|axis| (shape.from[axis] + shape.to[axis]) / 2.0);
            let half = std::array::from_fn(|axis| (shape.to[axis] - shape.from[axis]) / 2.0);
            PlacedShape {
                kind: shape.kind,
                at: placed(middle),
                half: scaled(half),
                along: shape.along,
                pitch_deg: shape.pitch_deg,
                facing_deg: self.facing_deg,
                color: shape.color.or(self.color).unwrap_or(record.color),
                glows: shape.glows,
            }
        });
        Piece {
            solids: solids.collect(),
            shapes: shapes.collect(),
            light: record.light,
        }
    }
}

impl FurnitureRecord {
    pub(crate) fn check(&self) -> Result<(), FieldError> {
        is_size("size", self.size)?;
        is_color("color", Some(self.color))?;
        if !(0.0..=100.0).contains(&self.light) {
            return Err(FieldError::new(
                "light",
                format!("it is {}, and it has to be between 0 and 100", self.light),
            ));
        }
        at_most("solids", "boxes", self.solids.len(), MOST_IN_PIECE)?;
        at_most("shapes", "shapes", self.shapes.len(), MOST_IN_PIECE)?;
        for (nth, one) in self.solids.iter().enumerate() {
            ordered(&format!("solids[{nth}]"), one.from, one.to)?;
        }
        for (nth, shape) in self.shapes.iter().enumerate() {
            let path = format!("shapes[{nth}]");
            ordered(&path, shape.from, shape.to)?;
            is_color(&format!("{path}.color"), shape.color)?;
            if !(-90.0..=90.0).contains(&shape.pitch_deg) {
                return Err(FieldError::new(
                    format!("{path}.pitch_deg"),
                    format!(
                        "it is {}, and it has to be between -90 and 90",
                        shape.pitch_deg
                    ),
                ));
            }
        }
        Ok(())
    }
}

/// Refuses `count` things of the kind `what` when only `most` are allowed.
pub(crate) fn at_most(path: &str, what: &str, count: usize, most: usize) -> Result<(), FieldError> {
    if count <= most {
        return Ok(());
    }
    Err(FieldError::new(
        path,
        format!("it has {count} {what}, and it can have {most}"),
    ))
}

/// How many quarter turns to the left `degrees` is.
fn quarter(path: &str, degrees: f32) -> Result<u8, FieldError> {
    const QUARTERS: [(f32, u8); 7] = [
        (0.0, 0),
        (90.0, 1),
        (180.0, 2),
        (270.0, 3),
        (-90.0, 3),
        (-180.0, 2),
        (-270.0, 1),
    ];
    let found = QUARTERS.iter().find(|(own, _)| *own == degrees);
    found.map(|(_, turns)| *turns).ok_or_else(|| {
        FieldError::new(
            path,
            format!("it is {degrees}, and it has to be 0, 90, 180 or 270"),
        )
    })
}

fn is_near(path: &str, at: [f32; 3]) -> Result<(), FieldError> {
    if at.iter().all(|at| (-FAR_M..=FAR_M).contains(at)) {
        return Ok(());
    }
    Err(FieldError::new(
        path,
        format!("it is more than {FAR_M} m away from the middle of the ship"),
    ))
}

fn ordered(path: &str, from: [f32; 3], to: [f32; 3]) -> Result<(), FieldError> {
    is_near(path, from)?;
    is_near(path, to)?;
    if from.iter().zip(&to).all(|(from, to)| from < to) {
        return Ok(());
    }
    Err(FieldError::new(
        path,
        "each number in `from` has to be smaller than the one in `to`",
    ))
}

fn is_size(path: &str, size: [f32; 3]) -> Result<(), FieldError> {
    if size.iter().all(|part| (0.01..=FAR_M).contains(part)) {
        return Ok(());
    }
    Err(FieldError::new(
        path,
        format!("each number has to be between 0.01 and {FAR_M}"),
    ))
}

pub(crate) fn is_color(path: &str, color: Option<[f32; 3]>) -> Result<(), FieldError> {
    let is_share = |part: &f32| (0.0..=1.0).contains(part);
    if color.iter().flatten().all(is_share) {
        return Ok(());
    }
    Err(FieldError::new(
        path,
        "each number of a colour is between 0 and 1",
    ))
}

/// Whether `one` and `other` go into each other.
fn meets(one: &BoxRecord, other: &BoxRecord) -> bool {
    (0..3).all(|axis| {
        one.from[axis] < other.to[axis] - TOUCH_M && other.from[axis] < one.to[axis] - TOUCH_M
    })
}

/// Cuts `hole` out of `boxes`. A box that it goes into becomes up to six smaller ones.
fn cut(boxes: &mut Vec<RoomBox>, hole: &BoxRecord) {
    let mut left = Vec::with_capacity(boxes.len());
    for one in boxes.drain(..) {
        let whole = BoxRecord {
            from: one.from,
            to: one.to,
        };
        if !meets(&whole, hole) {
            left.push(one);
            continue;
        }
        let mut rest = one;
        for axis in 0..3 {
            if rest.from[axis] < hole.from[axis] - TOUCH_M {
                let mut part = rest.clone();
                part.to[axis] = hole.from[axis];
                rest.from[axis] = hole.from[axis];
                left.push(part);
            }
            if rest.to[axis] > hole.to[axis] + TOUCH_M {
                let mut part = rest.clone();
                part.from[axis] = hole.to[axis];
                rest.to[axis] = hole.to[axis];
                left.push(part);
            }
        }
    }
    *boxes = left;
}

/// The axis along which the box is thinnest.
fn thinnest(from: [f32; 3], to: [f32; 3]) -> usize {
    let size = |axis: usize| to[axis] - from[axis];
    let of_two = if size(1) < size(0) { 1 } else { 0 };
    if size(2) < size(of_two) { 2 } else { of_two }
}

/// The hole in a wall for a window.
fn hole(window: &RoomBox) -> BoxRecord {
    let (mut from, mut to) = (window.from, window.to);
    let axis = thinnest(from, to);
    from[axis] -= THROUGH_M;
    to[axis] += THROUGH_M;
    BoxRecord { from, to }
}

/// The frame around a doorway: a post on each side, and a bar over it. An opening in a floor has
/// no frame.
fn frame(doorway: &BoxRecord) -> Vec<BoxRecord> {
    let axis = thinnest(doorway.from, doorway.to);
    if axis == 2 {
        return Vec::new();
    }
    let side = 1 - axis;
    let [out, over] = FRAME_OUT_M;
    let (mut from, mut to) = (doorway.from, doorway.to);
    from[axis] -= out;
    to[axis] += out;
    let mut right = BoxRecord { from, to };
    (right.from[side], right.to[side]) = (from[side] - FRAME_M, from[side] + over);
    let mut left = BoxRecord { from, to };
    (left.from[side], left.to[side]) = (to[side] - over, to[side] + FRAME_M);
    let mut top = BoxRecord { from, to };
    (top.from[2], top.to[2]) = (to[2] - over, to[2] + FRAME_M);
    vec![right, left, top]
}
