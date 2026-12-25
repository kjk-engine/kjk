//! The levels of the player's game. A mod that adds to a level often has no
//! copy of the objects in it.

use std::cell::OnceCell;
use std::collections::BTreeMap;

use fmt_odyssey::ResType;
use fmt_odyssey::gff::Gff;
use vfs::Game;
use vfs::resolver::{Resolver, TextureQuality};

/// The level `course`, which kjk makes itself. It has no objects.
pub(crate) struct Course;

impl studio_core::Stock for Course {
    fn level(&self, module: &str) -> Result<(String, Gff), String> {
        Ok((module.to_string(), studio_core::git::empty()))
    }

    fn module_of(&self, area: &str) -> Option<String> {
        (area == self.first()).then(|| area.to_string())
    }

    fn first(&self) -> String {
        "course".to_string()
    }
}

pub(crate) struct GameLevels<'a> {
    discovery: &'a vfs::Discovery,
    game: Game,
    /// The module of each area, looked for when it is first asked for.
    modules: OnceCell<BTreeMap<String, String>>,
}

impl GameLevels<'_> {
    pub(crate) fn new(discovery: &vfs::Discovery, game: Game) -> GameLevels<'_> {
        GameLevels {
            discovery,
            game,
            modules: OnceCell::new(),
        }
    }

    fn modules(&self) -> Option<BTreeMap<String, String>> {
        let index = vfs::DirIndex::of_install(self.discovery.get(self.game)?).ok()?;
        let base = Resolver::base(self.game, &index, TextureQuality::High).ok()?;
        let mut modules = BTreeMap::new();
        for module in base.all_modules() {
            let Ok(resolver) = base.with_module(&index, &module) else {
                continue;
            };
            for area in resolver.module_names(ResType::ARE) {
                modules
                    .entry(area)
                    .or_insert_with(|| module.to_ascii_lowercase());
            }
        }
        Some(modules)
    }
}

impl studio_core::Stock for GameLevels<'_> {
    fn level(&self, module: &str) -> Result<(String, Gff), String> {
        crate::install_area(self.discovery, self.game, module)
    }

    fn module_of(&self, area: &str) -> Option<String> {
        let modules = (self.modules).get_or_init(|| self.modules().unwrap_or_else(BTreeMap::new));
        modules.get(area).cloned()
    }

    fn first(&self) -> String {
        match self.game {
            Game::Kotor2 => "001ebo",
            _ => "end_m01aa",
        }
        .to_string()
    }
}
