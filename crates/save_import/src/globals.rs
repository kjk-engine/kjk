//! `GLOBALVARS.res` into the story's globals. Values are taken by name,
//! never by position, because the positions differ between installs and
//! mods. A global the install does not declare is left out and reported
//! with the mod that probably added it. A global the save lacks counts as
//! unset.

use std::collections::{BTreeMap, BTreeSet};

use fmt_odyssey::save::Globals;
use saves::story::StoryGlobals;
use sim::module::Global;

use crate::install::Install;
use crate::mods;
use crate::report::{Fact, Report};

/// The story's globals of `saved`, as `install` declares them.
pub(crate) fn globals(saved: &Globals, install: &Install, report: &mut Report) -> StoryGlobals {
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
    // The save's globals the install lacks, by the mod that adds them.
    let mut by_mod: BTreeMap<&'static str, Vec<String>> = BTreeMap::new();
    let mut unknown = Vec::new();
    for name in undeclared {
        match mods::of_global(&name) {
            Some(by) => by_mod.entry(by).or_default().push(name),
            None => unknown.push(name),
        }
    }
    if !unknown.is_empty() {
        report.push(Fact::UndeclaredGlobals { names: unknown });
    }
    for (by, names) in &by_mod {
        report.push(Fact::SaveMod {
            by,
            names: names.clone(),
        });
    }
    // The install's globals the save lacks, by the mod that adds them. A
    // save that has some of a mod's globals was made with an older version
    // of it.
    let mut lacking: BTreeMap<Option<&'static str>, Vec<String>> = BTreeMap::new();
    for name in install.globals.keys().filter(|name| !seen.contains(*name)) {
        lacking
            .entry(mods::of_global(name))
            .or_default()
            .push(name.clone());
    }
    for (by, names) in lacking {
        let older = by.is_some_and(|by| seen.iter().any(|name| mods::of_global(name) == Some(by)));
        report.push(Fact::InstallMod {
            by,
            globals: names.len(),
            older,
        });
    }
    out
}
