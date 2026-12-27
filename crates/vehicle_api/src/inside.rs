//! The room inside of a ship, as its record describes it.

use record_types::FieldError;

use crate::records::{InsideRecord, RoomBox};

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
        if self.walls.is_empty() {
            return Err(FieldError::new(
                "inside.walls",
                "the inside needs at least a floor to stand on",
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
