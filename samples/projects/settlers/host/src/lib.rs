//! The server of the sample project Settlers (`samples/projects/settlers`).
//!
//! It shows how a project makes a program of its own out of the parts of kjk. [`world`] gives the
//! server of kjk the mod of the project. [`Ledger`] approves the trades of the players, and
//! [`Journal`] writes down everything that happens.

mod journal;
mod ledger;

use std::path::Path;
use std::sync::Arc;

use kjk_server::{Mods, Ports, Settings};
use record::{ModManifest, ModSource, mod_record_files_in, parse_record_toml};
use rules::RuleBook;

pub use journal::Journal;
pub use ledger::{Ledger, purses};

/// The world of the server with the mod in the folder `mod_folder`.
pub fn world(settings: &Settings, mod_folder: &Path) -> Result<Ports, String> {
    let hooks = session::mod_hooks::opened(&[mod_folder.to_path_buf()], &RuleBook::defaults())?;
    let source = ModSource::open(mod_folder)?;
    let manifest: ModManifest = source.manifest()?;
    let mut records = Vec::new();
    for (name, text) in mod_record_files_in(&source)? {
        records.extend(parse_record_toml(&text, &name)?);
    }
    let mods = Mods {
        hooks: Some(Arc::new(hooks)),
        records: vec![(manifest.id, records)],
        ..Mods::default()
    };
    Ports::with_mods(settings, mods)
}
