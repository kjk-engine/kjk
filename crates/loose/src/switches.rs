//! Run-time switches, a tuning aid: `KJK_LOOSE_SWITCH="name=value,name"`.
//!
//! A change to the solvers can be put behind a switch, so that one build
//! runs both the old and the new way. `loose-replay counts --variant` then
//! compares them on every record in one run. A switch named without a
//! value is 1. A switch is read from the environment once per run, but each
//! look-up compares names, so a solver reads its switches once per step,
//! not once per point.

use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering};

/// The switches given, each with whether anything asked for it.
fn given() -> &'static [(String, f32, AtomicBool)] {
    static GIVEN: OnceLock<Vec<(String, f32, AtomicBool)>> = OnceLock::new();
    GIVEN.get_or_init(|| {
        let spec = std::env::var("KJK_LOOSE_SWITCH").unwrap_or(String::new());
        (spec.split(','))
            .map(str::trim)
            .filter(|word| !word.is_empty())
            .filter_map(|word| {
                let (name, value) = match word.split_once('=') {
                    Some((name, value)) => (name.trim(), value.trim().parse().ok()),
                    None => (word, Some(1.0)),
                };
                if value.is_none() {
                    eprintln!("KJK_LOOSE_SWITCH: {word} is left out, its value is not a number");
                }
                Some((name.to_string(), value?, AtomicBool::new(false)))
            })
            .collect()
    })
}

/// The value of switch `name`, or `None` when it is not given.
pub fn switch(name: &str) -> Option<f32> {
    let (_, value, asked) = given().iter().find(|(given, ..)| given == name)?;
    asked.store(true, Ordering::Relaxed);
    Some(*value)
}

/// Whether switch `name` is given with a value other than 0.
pub fn on(name: &str) -> bool {
    switch(name).is_some_and(|value| value != 0.0)
}

/// The value of switch `name`, or `default` when it is not given.
pub fn value_or(name: &str, default: f32) -> f32 {
    switch(name).unwrap_or(default)
}

/// The switches given that nothing has asked for so far. Most often a
/// name is misspelt.
pub fn unread() -> Vec<String> {
    (given().iter())
        .filter(|(_, _, asked)| !asked.load(Ordering::Relaxed))
        .map(|(name, ..)| name.clone())
        .collect()
}
