//! Which files of a mod can change the simulation ([`sim_entry`]). A mod
//! folder and a packed mod follow the same rule, so a folder and its
//! archive count the same files.

use fmt_odyssey::ResType;

use crate::Game;

/// How a file of a mod can change the simulation. The kind depends on where
/// the file sits in the mod and on its type.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SimEntry {
    /// A resource the game reads from the mod's `override/` folder. Its type
    /// is a simulation type, or it is a texture file (`.txi` or `.tpc`). A
    /// texture file counts only when its additive blending differs from the
    /// stock install's.
    Override(ResType),
    /// A resource directly in the mod's top folder, of the same types as
    /// [`SimEntry::Override`].
    Root(ResType),
    /// A `.rim` directly in `modules/`. The game reads one copy of it, the
    /// copy of the last layer in load order.
    SingleModule,
    /// Any other module file directly in `modules/`, such as a `.mod` or a
    /// `_dlg.erf`. The copy of every layer counts, in load order.
    StackedModule,
    /// A `.mod` directly in `lips/`. It counts when its resource table holds
    /// a resource of a simulation type.
    Lips,
    /// Data that the record readers read and hash on their own. These are
    /// the `.toml` files under `rules/`, `records/`, `powers/` and `styles/`,
    /// and the `.nss` and `.rhai` files under `scripts/`.
    ModData,
}

/// How the file at `rel`, a lower-case path inside a mod of `game`, can
/// change the simulation, or `None` when it cannot. A file of a simulation
/// type outside `override/`, `modules/`, `lips/` and the mod's top folder
/// does not count, because the game never reads it.
pub fn sim_entry(game: Game, rel: &str) -> Option<SimEntry> {
    if crate::not_part_of_mod(rel) {
        return None;
    }
    let name = rel.rsplit('/').next().unwrap_or(rel);
    let restype = name
        .rsplit_once('.')
        .and_then(|(_, ext)| ResType::from_extension(ext));
    let world = restype.filter(|restype| {
        fmt_odyssey::is_sim_restype(*restype) || matches!(*restype, ResType::TXI | ResType::TPC)
    });
    if let Some(rest) = rel.strip_prefix("override/") {
        return world
            .filter(|_| crate::resolver::read_from_override(game, rest))
            .map(SimEntry::Override);
    }
    if let Some(rest) = rel.strip_prefix("modules/") {
        // A module file of a type the engine does not know counts, to be safe.
        if rest.contains('/') || !restype.is_none_or(fmt_odyssey::is_sim_restype) {
            return None;
        }
        return Some(if rest.ends_with(".rim") {
            SimEntry::SingleModule
        } else {
            SimEntry::StackedModule
        });
    }
    if let Some(rest) = rel.strip_prefix("lips/") {
        return (!rest.contains('/') && rest.ends_with(".mod")).then_some(SimEntry::Lips);
    }
    if is_mod_data(rel) {
        return Some(SimEntry::ModData);
    }
    if !rel.contains('/') && rel != "dialog.tlk" && crate::resolver::resource_file(rel) {
        return world.map(SimEntry::Root);
    }
    None
}

/// The ending of a file with the shape of a large ship (`collision::BoxTree`).
pub const BAKED_COLLISION: &str = ".kjkcol";

/// Whether `rel` is a file that the record readers read (`SimEntry::ModData`).
fn is_mod_data(rel: &str) -> bool {
    let data_toml = ["rules/", "records/", "powers/", "styles/"]
        .iter()
        .any(|folder| rel.starts_with(folder))
        && rel.ends_with(".toml");
    let script = rel.starts_with("scripts/") && (rel.ends_with(".nss") || rel.ends_with(".rhai"));
    let shape = rel.starts_with("collision/") && rel.ends_with(BAKED_COLLISION);
    data_toml || script || shape
}
