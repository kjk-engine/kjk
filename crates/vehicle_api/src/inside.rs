//! The rooms inside of a ship, as its record describes them.
//!
//! A mod writes rooms, doorways, stairs, windows and furniture (`InsideRecord`). The catalogue
//! makes one list of boxes from them ([`Inside`]), and both the simulation and the view read
//! this list. Each room gets a floor, a ceiling and four walls around it. The insides of all
//! rooms, the doorways and the holes for the windows are then cut out of them.

use std::collections::BTreeMap;

use record_types::FieldError;
use sim_core::InternId;

use crate::records::{
    BoxRecord, FurnitureRecord, InsideRecord, PlacedRecord, RoomBox, RoomRecord, ShapeAxis,
    ShapeKind, StairsRecord,
};

/// The most boxes of an inside after the rooms, the stairs and the furniture became boxes.
const MOST_BOXES: usize = 2_048;
/// The most shapes of the furniture of an inside.
const MOST_SHAPES: usize = 8_192;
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
    /// Everything that nobody gets through, each as its corners with the smallest and with the
    /// largest numbers.
    pub fn solids(&self) -> impl Iterator<Item = ([f32; 3], [f32; 3])> + '_ {
        let boxes = self.walls.iter().chain(&self.windows);
        let pieces = self.furniture.iter().flat_map(|piece| &piece.solids);
        boxes
            .map(|one| (one.from, one.to))
            .chain(pieces.map(|one| (one.from, one.to)))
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
        let mut built: Vec<BoxRecord> = Vec::new();
        for room in self.rooms.values() {
            let mut shell = room.shell();
            for hole in inside.air.iter().chain(&built) {
                cut(&mut shell, hole);
            }
            built.push(room.outer());
            inside.walls.extend(shell);
        }
        inside.walls.extend(self.walls.iter().cloned());
        for stairs in &self.stairs {
            stairs.steps(&mut inside.walls);
        }
        inside.frames = self.doorways.iter().flat_map(frame).collect();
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
            inside.furniture.push(placed.piece(record));
        }
        for (what, count, most) in [
            ("boxes", inside.solids().count(), MOST_BOXES),
            ("shapes", shapes, MOST_SHAPES),
        ] {
            if count > most {
                return Err(FieldError::new(
                    "inside",
                    format!("it has {count} {what}, and it can have {most}"),
                ));
            }
        }
        Ok(inside)
    }

    pub(crate) fn check(&self) -> Result<(), FieldError> {
        if self.walls.is_empty() && self.rooms.is_empty() {
            return Err(FieldError::new(
                "inside.rooms",
                "the inside needs at least one room, or a floor in `walls` to stand on",
            ));
        }
        let holes = self.doorways.len() + self.windows.len();
        for (what, count, most) in [
            ("rooms", self.rooms.len(), MOST_ROOMS),
            ("doorways and windows", holes, MOST_HOLES),
            ("walls", self.walls.len(), MOST_BOXES),
            ("pieces of furniture", self.furniture.len(), MOST_BOXES),
        ] {
            if count > most {
                return Err(FieldError::new(
                    "inside",
                    format!("it has {count} {what}, and it can have {most}"),
                ));
            }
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
    /// Adds the steps. Each goes down to the lower floor.
    fn steps(&self, boxes: &mut Vec<RoomBox>) {
        const GREY: [f32; 3] = [0.36, 0.38, 0.41];
        let (axis, rises) = match quarter("", self.up_deg).unwrap_or(0) {
            0 => (0, true),
            1 => (1, true),
            2 => (0, false),
            _ => (1, false),
        };
        let height = self.to[2] - self.from[2];
        let mut count = 1.0_f32;
        while height > count * STEP_M + TOUCH_M {
            count += 1.0;
        }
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

fn is_color(path: &str, color: Option<[f32; 3]>) -> Result<(), FieldError> {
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
