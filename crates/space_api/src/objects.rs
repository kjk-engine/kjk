//! Where the things are that nobody flies at a point of interest.

use record_types::{FieldError, join};
use sim_core::rng::{SimRng, mix64};
use sim_core::{CraftPos, DetQuat, InternId};
use vehicle_api::turned;

use crate::records::{ObjectsRecord, PoiRecord};

/// The most objects at one point of interest.
pub const MOST_OBJECTS_AT_POI: usize = 128;

/// The farthest that an object can be from the middle of its point of interest along each axis,
/// in metres.
const MOST_AWAY_M: f32 = 100_000.0;

/// An object when the first player comes to its point of interest.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PlacedObject {
    /// The record of the object.
    pub object: InternId,
    /// Where it is, seen from the middle of the point of interest.
    pub at: CraftPos,
    pub rot: DetQuat,
}

impl ObjectsRecord {
    /// Finds a mistake in the numbers.
    fn check(&self) -> Result<(), FieldError> {
        let wrong = |field: &str, says: String| Err(FieldError::new(field, says));
        if !(1..=MOST_OBJECTS_AT_POI).contains(&usize::from(self.count)) {
            let says = format!(
                "it is {} and must be 1 to {MOST_OBJECTS_AT_POI}",
                self.count
            );
            return wrong("count", says);
        }
        if !(0.0..=MOST_AWAY_M).contains(&self.spread_m) {
            let says = format!("it is {} and must be 0 to {MOST_AWAY_M}", self.spread_m);
            return wrong("spread_m", says);
        }
        if self.count > 1 && self.spread_m == 0.0 {
            let says = "it is 0, so all of the objects would be at one place".to_string();
            return wrong("spread_m", says);
        }
        let is_far = |metres: &f32| !(-MOST_AWAY_M..=MOST_AWAY_M).contains(metres);
        if self.at_m.iter().any(is_far) {
            let says = format!("each number must be -{MOST_AWAY_M} to {MOST_AWAY_M}");
            return wrong("at_m", says);
        }
        Ok(())
    }
}

impl PoiRecord {
    /// Finds a mistake in the objects of the place.
    pub(crate) fn check_objects(&self) -> Result<(), FieldError> {
        for (name, objects) in &self.objects {
            let path = |found: FieldError| {
                FieldError::new(join(&join("objects", name), &found.path), found.says)
            };
            objects.check().map_err(path)?;
        }
        let count: usize = (self.objects.values())
            .map(|objects| usize::from(objects.count))
            .sum();
        if count > MOST_OBJECTS_AT_POI {
            let says = format!(
                "there are {count} objects, and a point of interest can have {MOST_OBJECTS_AT_POI}"
            );
            return Err(FieldError::new("objects", says));
        }
        Ok(())
    }

    /// The objects of the place. The same `seed` gives the same places.
    pub fn placed_objects(&self, seed: u64) -> Vec<PlacedObject> {
        let mut placed = Vec::new();
        for (name, objects) in &self.objects {
            let object = InternId::of(&objects.object);
            let mut rng = SimRng::new(mix64(seed ^ InternId::of(name).0), 0);
            for _ in 0..objects.count {
                let spread = objects.spread_m;
                let away: [f32; 3] = std::array::from_fn(|_| match spread > 0.0 {
                    true => rng.range(-spread, spread),
                    false => 0.0,
                });
                let mut rot = turned(objects.turn_deg);
                if spread > 0.0 {
                    let random = std::array::from_fn(|_| rng.range(-180.0, 180.0));
                    rot = turned(random).after(rot);
                }
                let at = std::array::from_fn(|axis| {
                    f64::from(objects.at_m[axis]) + f64::from(away[axis])
                });
                placed.extend(CraftPos::from_metres(at).map(|at| PlacedObject { object, at, rot }));
            }
        }
        placed
    }
}
