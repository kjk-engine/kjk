//! The names a player knows the things of the report by. An area is named
//! as the game names it, such as "Endar Spire - Command Module", and a
//! companion, a puppet or an item by its name in the game. The translator
//! finds the names in the save and in kjk's install as it goes, and the
//! report's lines look them up. A thing whose name could not be found is
//! named by its file, as before.

use std::collections::BTreeMap;

use crate::mods::listed;

/// `name` as the name of module `module`'s area. Some modules name their
/// area "Untitled" or by a module's name, such as M4-78EP's "802DRO" for
/// its module `808dro`, and those tell a player nothing, so they count as
/// no name. A module's name is one word with a digit in it.
pub(crate) fn area_name(name: Option<String>, module: &str) -> Option<String> {
    let name = name?.trim().to_string();
    let code = !name.contains(' ') && name.chars().any(|letter| letter.is_ascii_digit());
    let useless = name.is_empty()
        || code
        || name.eq_ignore_ascii_case("untitled")
        || name.eq_ignore_ascii_case(module);
    (!useless).then_some(name)
}

/// The names of the areas, companions, puppets and items the report
/// speaks of.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Names {
    /// Each area's name, by its module's name in lowercase.
    pub areas: BTreeMap<String, String>,
    /// Each companion's name, by its number in the party table.
    pub companions: BTreeMap<u8, String>,
    /// Each puppet's name, by its number in the party table.
    pub puppets: BTreeMap<u8, String>,
    /// Each item's name, by its tag in lowercase.
    pub items: BTreeMap<String, String>,
}

impl Names {
    /// Module `module`'s area by its name, or by the module's own name
    /// where the area has none.
    pub fn area(&self, module: &str) -> String {
        self.areas
            .get(&module.to_ascii_lowercase())
            .cloned()
            .unwrap_or_else(|| module.to_string())
    }

    /// Whether the table has a name for module `module`'s area.
    pub fn knows_area(&self, module: &str) -> bool {
        self.areas.contains_key(&module.to_ascii_lowercase())
    }

    /// Module `module`'s area by its name with the module's own name after
    /// it in brackets, for a line that a player may need to report.
    pub fn area_and_module(&self, module: &str) -> String {
        match self.areas.get(&module.to_ascii_lowercase()) {
            Some(name) => format!("{name} ({module})"),
            None => module.to_string(),
        }
    }

    /// The areas of `modules` by their names, each name once, in words:
    /// "A", "A and B", or "A, B and C".
    pub fn areas(&self, modules: &[String]) -> String {
        let mut names: Vec<String> = Vec::new();
        for module in modules {
            let name = self.area(module);
            if !names.contains(&name) {
                names.push(name);
            }
        }
        listed(&names)
    }

    /// How many areas `modules` are, by their names: two modules with one
    /// name count once.
    pub fn area_count(&self, modules: &[String]) -> usize {
        let mut names: Vec<String> = modules.iter().map(|module| self.area(module)).collect();
        names.sort();
        names.dedup();
        names.len()
    }

    /// Companion `npc` by name, or by its number where it has none.
    pub fn companion(&self, npc: u8) -> String {
        self.companions
            .get(&npc)
            .cloned()
            .unwrap_or_else(|| format!("companion number {npc}"))
    }

    /// Puppet `number` by name, or by its number where it has none.
    pub fn puppet(&self, number: u8) -> String {
        self.puppets
            .get(&number)
            .cloned()
            .unwrap_or_else(|| format!("puppet number {number}"))
    }

    /// The item tagged `tag` by name, or by its tag where it has none.
    pub fn item(&self, tag: &str) -> String {
        self.items
            .get(&tag.to_ascii_lowercase())
            .cloned()
            .unwrap_or_else(|| tag.to_string())
    }

    /// Records the name of the item tagged `tag`, unless one is known.
    pub fn name_item(&mut self, tag: &str, name: Option<String>) {
        if let Some(name) = name {
            self.items.entry(tag.to_ascii_lowercase()).or_insert(name);
        }
    }
}
