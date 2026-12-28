//! The trees of an area that have a crown of their own (`game_crowns`): the
//! area's file `crowns/<module>.toml` in a mod.
//!
//! ```toml
//! [[crown]]
//! file = "old-oak.crown"          # beside this file, made by `grow-crown`
//! kind = "oak"                    # crowns/kinds/oak.toml
//! room = "m01aa_01a"              # the room whose space the crown is in
//! replaces = ["leaves01", "leaves02", "trunk01 thin_twigs"]
//! bark = ["trunk01 oak_bark"]
//! ```
//!
//! `replaces` names the room's meshes that the crown takes the place of, each
//! by its node, and by its texture too where a node has several meshes. They
//! are not drawn while the crown is, and no ray meets them. Under Classic
//! lighting KOTOR's own tree is drawn.
//!
//! `bark` names the meshes of the tree's own wood in the same way. Their arms
//! sway with the crown (`limb_sway`).
//!
//! `KJK_CROWNS=off` leaves the area as it is without the file,
//! `KJK_CROWNS=bare` draws neither the crowns nor what they take the place of,
//! and `KJK_CROWNS=unshaded` leaves the crowns out of the rays.

use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use serde::Deserialize;

/// The mods' folder of crowns.
pub const FOLDER: &str = "crowns";

#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Entry {
    pub file: String,
    pub kind: String,
    pub room: String,
    #[serde(default)]
    pub replaces: Vec<String>,
    #[serde(default)]
    pub bark: Vec<String>,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
struct File {
    #[serde(default)]
    crown: Vec<Entry>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    On,
    Off,
    Bare,
    Unshaded,
}

/// `KJK_CROWNS`.
pub fn mode() -> Mode {
    static MODE: OnceLock<Mode> = OnceLock::new();
    *MODE.get_or_init(|| match std::env::var("KJK_CROWNS").as_deref() {
        Ok("off") => Mode::Off,
        Ok("bare") => Mode::Bare,
        Ok("unshaded") => Mode::Unshaded,
        _ => Mode::On,
    })
}

/// The crowns of the area `area`, from the last of `mods` that has a file,
/// with the file's folder.
pub fn find<'a>(
    mods: impl DoubleEndedIterator<Item = &'a Path>,
    area: &str,
) -> Option<Result<(PathBuf, Vec<Entry>), String>> {
    for root in mods.rev() {
        let folder = root.join(FOLDER);
        let path = folder.join(format!("{area}.toml"));
        let Ok(text) = std::fs::read_to_string(&path) else {
            continue;
        };
        return Some(match toml::from_str::<File>(&text) {
            Ok(file) => Ok((folder, file.crown)),
            Err(why) => Err(format!("{}: {why}", path.display())),
        });
    }
    None
}

/// A mesh of a room, named by its node, and by its texture where a node has
/// several meshes.
#[derive(Clone, Debug, PartialEq)]
pub struct Named {
    room: String,
    node: String,
    texture: Option<String>,
}

impl Named {
    pub fn read(room: &str, name: &str) -> Named {
        let (node, texture) = match name.split_once(' ') {
            Some((node, texture)) => (node, Some(texture.trim().to_string())),
            None => (name, None),
        };
        Named {
            room: room.to_string(),
            node: node.to_string(),
            texture,
        }
    }

    pub fn is(&self, room: &str, node: &str, texture: Option<&str>) -> bool {
        self.room.eq_ignore_ascii_case(room)
            && self.node.eq_ignore_ascii_case(node)
            && (self.texture.as_deref())
                .is_none_or(|own| texture.is_some_and(|texture| own.eq_ignore_ascii_case(texture)))
    }
}

/// The meshes that the area's crowns take the place of. None when its file
/// does not read, which the crowns report.
pub fn replaced(area_data: &crate::area_data::AreaData) -> Vec<Named> {
    if mode() == Mode::Off {
        return Vec::new();
    }
    let mods: Vec<&Path> = area_data.mod_dirs().collect();
    let Some(Ok((_, entries))) = find(mods.into_iter(), area_data.area()) else {
        return Vec::new();
    };
    let named = |entry: &Entry| -> Vec<Named> {
        entry
            .replaces
            .iter()
            .map(|mesh| Named::read(&entry.room, mesh))
            .collect()
    };
    entries.iter().flat_map(named).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_mesh_is_named_by_its_node_and_texture() {
        let whole = Named {
            room: "a".into(),
            node: "leaf1".into(),
            texture: None,
        };
        assert!(whole.is("A", "Leaf1", None));
        assert!(!whole.is("b", "leaf1", None));
        let thin = Named {
            texture: Some("twig".into()),
            ..whole
        };
        assert!(thin.is("a", "leaf1", Some("TWIG")));
        assert!(!thin.is("a", "leaf1", Some("bark")));
        assert!(!thin.is("a", "leaf1", None));
    }
}
