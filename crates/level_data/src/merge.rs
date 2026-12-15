//! The merge of the level files of several mods, in the profile's load
//! order (decision D19).
//!
//! - An entry of an area file replaces the entry of the same kind and name
//!   from a mod earlier in the load order. The replacement takes the place
//!   of the entry it replaces. Every other entry is kept.
//! - `remove = ["box:door_block"]` takes away an earlier mod's entry, and
//!   `remove = ["sun"]` gives the level its own sun back.
//! - `own_lights` and `[sun]` are single values. The latest mod that sets
//!   one is used. A mod that leaves `own_lights` out keeps the value of the
//!   mod before it.
//! - Light kinds merge by their texture and their fixture in the same way.
//! - A map and a cut are each one unit. A later mod's file replaces an
//!   earlier one's.
//!
//! The merge lists every entry that a mod replaces or removes in another
//! mod, so that `kjk mod check` and the game's mod notices can show it.

use serde::{Deserialize, Serialize};

use crate::area::{AreaFile, Entry, EntryRef};
use crate::kinds::{KindsFile, LightKind};

/// An entry of one mod that a later mod replaced or removed.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Change {
    /// The file the entry is in, such as `areas/danm13.toml`.
    pub file: String,
    /// The entry, such as `box:ledge-1`, `sun` or `kind plc_bed1
    /// (placeable)`. It is empty when the whole file was replaced.
    pub entry: String,
    /// The mod whose entry was replaced or removed.
    pub from: String,
    /// The later mod that replaced or removed it.
    pub by: String,
    /// True when the entry was removed, false when it was replaced.
    pub removed: bool,
}

impl std::fmt::Display for Change {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let verb = if self.removed { "removes" } else { "replaces" };
        match self.entry.is_empty() {
            true => write!(
                f,
                "The mod {} {verb} {} of the mod {}.",
                self.by, self.file, self.from
            ),
            false => write!(
                f,
                "The mod {} {verb} {} of the mod {} in {}.",
                self.by, self.entry, self.from, self.file
            ),
        }
    }
}

/// A merged value and the changes the merge made across mods.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Merged<T> {
    pub value: T,
    pub changes: Vec<Change>,
}

/// One list of entries during a merge, with the mod that set each entry.
struct Owned<T>(Vec<(String, T)>);

impl<T> Owned<T> {
    /// Takes away the entry for which `is` holds, and notes who set it.
    fn remove(&mut self, is: impl Fn(&T) -> bool) -> Option<String> {
        let at = self.0.iter().position(|(_, item)| is(item))?;
        Some(self.0.remove(at).0)
    }

    /// Puts `item` in place of the entry for which `is` holds, or at the
    /// end. Returns the mod whose entry it replaced.
    fn put(&mut self, by: &str, item: T, is: impl Fn(&T) -> bool) -> Option<String> {
        match self.0.iter_mut().find(|(_, old)| is(old)) {
            Some(slot) => Some(std::mem::replace(slot, (by.to_string(), item)).0),
            None => {
                self.0.push((by.to_string(), item));
                None
            }
        }
    }

    fn items(self) -> Vec<T> {
        self.0.into_iter().map(|(_, item)| item).collect()
    }
}

/// Notes in `changes` that `by` replaced or removed `entry` of `from`.
fn note(
    changes: &mut Vec<Change>,
    file: &str,
    entry: String,
    (from, by): (Option<String>, &str),
    removed: bool,
) {
    if let Some(from) = from {
        changes.push(Change {
            file: file.to_string(),
            entry,
            from,
            by: by.to_string(),
            removed,
        });
    }
}

/// Merges one kind of entries of the next mod's file into `merged`.
fn merge_entries<T: Entry>(
    merged: &mut Owned<T>,
    (by, file): (&str, &AreaFile),
    entries: &[T],
    changes: &mut Vec<Change>,
) {
    let place = format!("areas/{}.toml", file.module);
    for gone in &file.remove {
        if let EntryRef::Entry(kind, name) = gone
            && *kind == T::KIND
        {
            let from = merged.remove(|old| old.name() == name);
            note(changes, &place, gone.to_string(), (from, by), true);
        }
    }
    for entry in entries {
        let named = EntryRef::Entry(T::KIND, entry.name().to_string());
        let from = merged.put(by, entry.clone(), |old| old.name() == entry.name());
        note(changes, &place, named.to_string(), (from, by), false);
    }
}

/// Merges the area files of one module, each with the id of its mod, in
/// load order. `None` when there are none.
pub fn merge_areas<'a>(
    layers: impl IntoIterator<Item = (&'a str, &'a AreaFile)>,
) -> Option<Merged<AreaFile>> {
    let layers: Vec<(&str, &AreaFile)> = layers.into_iter().collect();
    let module = layers.first()?.1.module.clone();
    let mut changes = Vec::new();
    let mut props = Owned(Vec::new());
    let mut panels = Owned(Vec::new());
    let mut boxes = Owned(Vec::new());
    let mut links = Owned(Vec::new());
    let mut effects = Owned(Vec::new());
    let mut lights = Owned(Vec::new());
    let mut lamps = Owned(Vec::new());
    let mut sun: Option<(String, crate::area::Sun)> = None;
    let mut own_lights = None;
    let place = format!("areas/{module}.toml");
    for (by, file) in layers {
        let layer = (by, file);
        merge_entries(&mut props, layer, &file.props, &mut changes);
        merge_entries(&mut panels, layer, &file.panels, &mut changes);
        merge_entries(&mut boxes, layer, &file.boxes, &mut changes);
        merge_entries(&mut links, layer, &file.links, &mut changes);
        merge_entries(&mut effects, layer, &file.effects, &mut changes);
        merge_entries(&mut lights, layer, &file.lights, &mut changes);
        merge_entries(&mut lamps, layer, &file.lamps, &mut changes);
        if file.remove.contains(&EntryRef::Sun) {
            let from = sun.take().map(|(from, _)| from);
            note(&mut changes, &place, "sun".into(), (from, by), true);
        }
        if let Some(new) = &file.sun {
            let from = sun
                .replace((by.to_string(), new.clone()))
                .map(|(from, _)| from);
            note(&mut changes, &place, "sun".into(), (from, by), false);
        }
        own_lights = file.own_lights.or(own_lights);
    }
    Some(Merged {
        value: AreaFile {
            module,
            own_lights,
            remove: Vec::new(),
            props: props.items(),
            panels: panels.items(),
            boxes: boxes.items(),
            links: links.items(),
            effects: effects.items(),
            lights: lights.items(),
            lamps: lamps.items(),
            sun: sun.map(|(_, sun)| sun),
        },
        changes,
    })
}

/// Merges the light kinds of several mods, each with the id of its mod, in
/// load order. A later mod's kind replaces an earlier mod's kind with the
/// same texture and fixture.
pub fn merge_kinds<'a>(
    layers: impl IntoIterator<Item = (&'a str, &'a KindsFile)>,
) -> Merged<Vec<LightKind>> {
    let mut merged = Owned(Vec::new());
    let mut changes = Vec::new();
    for (by, file) in layers {
        for kind in &file.kinds {
            let from = merged.put(by, kind.clone(), |old: &LightKind| old.key() == kind.key());
            let entry = format!("kind {}", kind.label());
            note(
                &mut changes,
                "lighting/kinds.toml",
                entry,
                (from, by),
                false,
            );
        }
    }
    Merged {
        value: merged.items(),
        changes,
    }
}

/// The file of the latest mod among `layers`, each a mod's id and its file
/// at the path `file`, for a file that is one unit: a map or a cut. Every
/// earlier mod's file is reported as replaced.
pub fn merge_unit<'a, T: Clone + 'a>(
    file: &str,
    layers: impl IntoIterator<Item = (&'a str, &'a T)>,
) -> Option<Merged<T>> {
    let mut latest: Option<(&str, &T)> = None;
    let mut changes = Vec::new();
    for (by, value) in layers {
        let from = latest
            .replace((by, value))
            .map(|(from, _)| from.to_string());
        note(&mut changes, file, String::new(), (from, by), false);
    }
    latest.map(|(_, value)| Merged {
        value: value.clone(),
        changes,
    })
}
