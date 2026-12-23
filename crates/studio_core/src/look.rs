//! What kjk Studio knows of a mod before it opens it.

use std::path::Path;

use record::shown::Shown;
use record::{ModManifest, ModSource};

use crate::project::{MOD_MANIFEST_FILE, StudioMeta};

/// A mod as Studio's lists name it.
#[derive(Debug, Clone)]
pub struct Look {
    pub id: String,
    pub name: String,
    /// `k1`, `tsl` or `ja`.
    pub game: String,
    /// The level that Studio shows first, when the mod's files name one.
    pub module: Option<String>,
    /// Whether Studio saved the mod before.
    pub saved: bool,
    pub shown: Shown,
}

impl Look {
    /// Looks at the mod in `folder` without opening it. A mod that is over
    /// one of the limits of kjk is refused before anything reads its files.
    pub fn of(folder: &Path) -> Result<Look, String> {
        let path = folder.join(MOD_MANIFEST_FILE);
        if path.is_file() {
            record::limits::check_files(folder)?;
        }
        let named = |error: String| format!("{}: {error}", path.display());
        let text = std::fs::read_to_string(&path).map_err(|error| named(error.to_string()))?;
        let manifest = ModManifest::from_toml(&text).map_err(|error| named(error.to_string()))?;
        let meta = StudioMeta::of(folder)?;
        let shown = Shown::of(&ModSource::open(folder)?);
        let saved = meta.is_some();
        let module = (meta.and_then(StudioMeta::first))
            .or_else(|| shown.levels.first().cloned())
            .or_else(|| shown.changed.clone())
            .or_else(|| shown.near.clone());
        Ok(Look {
            id: manifest.id,
            name: manifest.name,
            game: manifest.game.key().to_string(),
            module,
            saved,
            shown,
        })
    }

    /// Whether the mod has a level of its own, which Studio then shows.
    pub fn has_level(&self) -> bool {
        self.saved || !(self.shown.levels.is_empty() && self.shown.areas.is_empty())
    }

    /// Why Studio does not open the mod, when it has nothing to show of it.
    pub fn nothing(&self) -> Option<String> {
        (!self.saved && self.shown.is_empty()).then(|| {
            format!(
                "Studio has nothing to show of the mod \"{}\". Studio shows levels, conversations, \
                 items and quests. Change the files of this mod in its folder.",
                self.name
            )
        })
    }
}
