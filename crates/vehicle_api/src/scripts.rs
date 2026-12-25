//! The scripts of the games (NWScript) that the records of vehicles and objects name for what
//! happens to them.

use std::collections::BTreeMap;

use record_types::{FieldError, join};

use crate::VehicleDef;

/// The most letters in the name of a script, as in the games' own files.
const MOST_LETTERS: usize = 16;

/// Somebody took a seat.
pub const ENTERED: &str = "entered";
/// Somebody left a seat.
pub const LEFT: &str = "left";
/// Another craft hit it.
pub const DAMAGED: &str = "damaged";
/// It went out of action.
pub const DISABLED: &str = "disabled";
/// It is not there any more.
pub const DESTROYED: &str = "destroyed";
/// It docked, or another craft docked at it.
pub const DOCKED: &str = "docked";
/// It parted from another craft.
pub const UNDOCKED: &str = "undocked";
/// A ship used the object.
pub const USED: &str = "used";

/// The events of a vehicle that can have a script.
pub(crate) const OF_VEHICLES: [&str; 7] = [
    ENTERED, LEFT, DAMAGED, DISABLED, DESTROYED, DOCKED, UNDOCKED,
];

/// The events of an object in space that can have a script.
pub(crate) const OF_OBJECTS: [&str; 5] = [USED, DAMAGED, DESTROYED, DOCKED, UNDOCKED];

/// Checks the field `scripts` of a record, where only `events` can have a script. The names of
/// the scripts then have small letters, as those of the games' own files.
pub(crate) fn check(
    scripts: &mut BTreeMap<String, String>,
    events: &[&str],
) -> Result<(), FieldError> {
    for (event, script) in scripts {
        if !events.contains(&event.as_str()) {
            return Err(FieldError::new(
                join("scripts", event),
                format!(
                    "there is no such event. The events are {}",
                    events.join(", ")
                ),
            ));
        }
        let is_letter = |letter: char| letter.is_ascii_alphanumeric() || letter == '_';
        if !(1..=MOST_LETTERS).contains(&script.len()) || !script.chars().all(is_letter) {
            return Err(FieldError::new(
                join("scripts", event),
                format!(
                    "`{script}` is not the name of a script. It has 1 to {MOST_LETTERS} letters, digits and underscores, and no `.ncs` at its end"
                ),
            ));
        }
        script.make_ascii_lowercase();
    }
    Ok(())
}

impl VehicleDef {
    /// The script that runs for `event`, which is one of the names above.
    pub fn script(&self, event: &str) -> Option<&str> {
        self.record.scripts.get(event).map(String::as_str)
    }
}
