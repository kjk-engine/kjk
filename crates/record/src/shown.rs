//! What kjk Studio can show of a mod.
//!
//! Studio shows levels, conversations, items and quests. A mod can have them
//! as files (`areas/`, `maps/`, `override/`) and as records (`records/`).

use std::collections::BTreeSet;

use fmt_odyssey::ResType;

use crate::db::mod_record_files_in;
use crate::id::RecordId;
use crate::patch::parse_record_toml;
use crate::pkg::ModSource;

/// The kinds of resource that Studio opens in a window of their own.
const THINGS: [ResType; 3] = [ResType::DLG, ResType::UTI, ResType::JRL];

/// A conversation, an item or the journal of a mod.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Thing {
    pub kind: ResType,
    pub name: String,
    /// The file that has it, as a path inside the mod.
    pub file: String,
}

/// What Studio can show of a mod.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Shown {
    /// The modules that the mod makes or adds to, maps first.
    pub levels: Vec<String>,
    /// The areas whose objects the mod has whole (`override/<area>.git`).
    pub areas: Vec<String>,
    /// The module whose objects a record changes.
    pub changed: Option<String>,
    /// The module of any other record. A record can put an item into a
    /// container there.
    pub near: Option<String>,
    pub things: Vec<Thing>,
    /// Whether a record adds or changes a Force power. Studio has no window
    /// for powers, so this does not count for [`Shown::is_empty`].
    pub powers: bool,
}

impl Shown {
    /// Looks through the files of a mod. A file that cannot be read shows
    /// nothing, and `kjk mod check` names it.
    pub fn of(source: &ModSource) -> Shown {
        let mut shown = Shown::default();
        let stems = |folder: &str, suffix: &str| -> Vec<String> {
            let names = source
                .names(folder, suffix, false)
                .unwrap_or_else(|_| Vec::new());
            (names.iter())
                .filter_map(|name| {
                    let name = name.rsplit('/').next()?.to_ascii_lowercase();
                    Some(name.strip_suffix(suffix)?.to_string())
                })
                .collect()
        };
        for folder in ["maps", "areas"] {
            for module in stems(folder, ".toml") {
                if !shown.levels.contains(&module) {
                    shown.levels.push(module);
                }
            }
        }
        shown.areas = stems("override", ".git");
        for kind in THINGS {
            let suffix = format!(".{kind}");
            shown
                .things
                .extend(stems("override", &suffix).into_iter().map(|name| Thing {
                    kind,
                    file: format!("override/{name}{suffix}"),
                    name,
                }));
        }
        let mut seen = BTreeSet::new();
        for (file, text) in mod_record_files_in(source).unwrap_or_else(|_| Vec::new()) {
            for patch in parse_record_toml(&text, &file).unwrap_or_else(|_| Vec::new()) {
                match patch.record {
                    RecordId::OverrideGff { kind, resref, .. }
                        if THINGS.contains(&kind) && !patch.deleted =>
                    {
                        if seen.insert((kind, resref.clone())) {
                            shown.things.push(Thing {
                                kind,
                                name: resref,
                                file: file.clone(),
                            });
                        }
                    }
                    RecordId::TwoDa { table, .. } if table == "spells" && !patch.deleted => {
                        shown.powers = true;
                    }
                    RecordId::ModuleGff { kind, module, .. } => {
                        let place = match kind {
                            ResType::GIT => &mut shown.changed,
                            _ => &mut shown.near,
                        };
                        place.get_or_insert(module);
                    }
                    _ => {}
                }
            }
        }
        shown
    }

    /// Whether the mod has an item, or adds or changes a Force power.
    pub fn has_item_or_power(&self) -> bool {
        self.powers || self.things.iter().any(|thing| thing.kind == ResType::UTI)
    }

    /// Whether the mod has nothing that Studio can show.
    pub fn is_empty(&self) -> bool {
        self.levels.is_empty()
            && self.areas.is_empty()
            && self.changed.is_none()
            && self.things.is_empty()
    }
}
