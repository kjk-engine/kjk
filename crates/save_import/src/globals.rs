//! `GLOBALVARS.res` into the story's globals. Values are taken by name,
//! never by position, because the positions differ between installs and
//! mods. A global the install does not declare is left out. A global the
//! save lacks counts as unset. Both kinds of difference go to the
//! comparison of mods (`mods::compare`), which names the mod that
//! probably caused each.

use std::collections::BTreeSet;

use fmt_odyssey::save::Globals;
use saves::story::StoryGlobals;
use sim::module::Global;

use crate::install::Install;
use crate::report::{Fact, Report};

/// The story's globals, and where the save's globals and the install's
/// differ.
pub(crate) struct Taken {
    pub globals: StoryGlobals,
    /// The save's globals the install does not declare as globals of their
    /// kind, as the save names them.
    pub undeclared: Vec<String>,
    /// The install's globals the save lacks, lowercase.
    pub lacking: Vec<String>,
}

/// The story's globals of `saved`, as `install` declares them.
pub(crate) fn globals(saved: &Globals, install: &Install, report: &mut Report) -> Taken {
    let mut out = StoryGlobals::default();
    let mut undeclared: Vec<String> = Vec::new();
    let mut seen: BTreeSet<String> = BTreeSet::new();
    {
        // Each value goes in when the install declares its name as a global
        // of its kind.
        let mut take = |name: &str, kind: Global| -> Option<String> {
            let key = name.to_ascii_lowercase();
            seen.insert(key.clone());
            if install.globals.get(&key) == Some(&kind) {
                Some(key)
            } else {
                undeclared.push(name.to_string());
                None
            }
        };
        for (name, value) in &saved.booleans {
            if let Some(key) = take(name, Global::Boolean) {
                out.booleans.insert(key, *value);
            }
        }
        for (name, value) in &saved.numbers {
            if let Some(key) = take(name, Global::Number) {
                out.numbers.insert(key, i32::from(*value));
            }
        }
        for (name, value) in &saved.strings {
            if let Some(key) = take(name, Global::String) {
                out.strings.insert(key, value.clone());
            }
        }
        for (name, place) in &saved.locations {
            if let Some(key) = take(name, Global::Location) {
                let [x, y, _] = place.facing;
                out.places
                    .insert(key, (place.position, sim::math::atan2_deg(y, x)));
            }
        }
    }
    report.push(Fact::Globals {
        booleans: out.booleans.len(),
        numbers: out.numbers.len(),
        strings: out.strings.len(),
        places: out.places.len(),
    });
    let lacking = install
        .globals
        .keys()
        .filter(|name| !seen.contains(*name))
        .cloned()
        .collect();
    Taken {
        globals: out,
        undeclared,
        lacking,
    }
}
