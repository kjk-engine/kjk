//! `GuiAssets::item_stamp`: the number by which the game knows that the
//! item lists it keeps still read as the assets do. The assets here are
//! empty game folders made for the check.

use std::path::Path;
use std::sync::Arc;

use vfs::resolver::{Resolver, TextureQuality};
use vfs::{DirIndex, Game};

use super::{Check, check, expect};
use crate::assets::GuiAssets;

const MODULE: &str = "own_m01aa";

pub(super) fn all() -> Vec<Check> {
    vec![check("item_stamp_changes_with_items", changes())]
}

/// An empty install of `game` in `root`, with one module.
fn install(root: &Path, game: Game) -> Result<(Arc<DirIndex>, Resolver), String> {
    let modules = root.join("modules");
    std::fs::create_dir_all(&modules).map_err(|e| e.to_string())?;
    let mut key = vec![0u8; 64];
    key[..8].copy_from_slice(b"KEY V1  ");
    key[16..20].copy_from_slice(&64u32.to_le_bytes());
    key[20..24].copy_from_slice(&64u32.to_le_bytes());
    std::fs::write(root.join("chitin.key"), &key).map_err(|e| e.to_string())?;
    let rim = fmt_odyssey::rim::write(&[])?;
    std::fs::write(modules.join(format!("{MODULE}.rim")), rim).map_err(|e| e.to_string())?;
    let install = vfs::Install {
        game,
        root: root.to_path_buf(),
        data_root: root.to_path_buf(),
        source: vfs::Source::GogDefault,
        store: vfs::Store::Unknown,
        markers: Vec::new(),
        workshop: false,
        ja_mod: None,
    };
    let index = Arc::new(DirIndex::of_install(&install).map_err(|e| e.to_string())?);
    let base = Resolver::base(game, &index, TextureQuality::High).map_err(|e| e.to_string())?;
    Ok((index, base))
}

/// The stamp changes when the player's tokens are filled in with other
/// words, a module is entered or left, or the campaign or the profile
/// changes, and other assets have another stamp. It stays when items are
/// read and when a call finds everything as it was.
fn changes() -> Result<String, String> {
    let root = std::env::temp_dir().join(format!("kjk-item-stamp-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let result = stamps(&root);
    let _ = std::fs::remove_dir_all(&root);
    result
}

fn stamps(root: &Path) -> Result<String, String> {
    let (one_index, one) = install(&root.join("one"), Game::Kotor1)?;
    let (two_index, two) = install(&root.join("two"), Game::Kotor2)?;
    let mut assets = GuiAssets::with(Game::Kotor1, one_index.clone(), one.clone());
    let other = GuiAssets::with(Game::Kotor1, one_index, one);
    let mut last = assets.item_stamp();
    expect(
        "other assets have another stamp",
        other.item_stamp() != last,
    )?;
    let mut step = |what: &str, changes: bool, act: &mut dyn FnMut(&mut GuiAssets)| {
        act(&mut assets);
        let now = assets.item_stamp();
        let changed = std::mem::replace(&mut last, now) != now;
        expect(&format!("{what}: changed {changed}"), changed == changes)
    };
    let fill = |assets: &mut GuiAssets, key: &str| {
        assets.fill_items(key.into(), Arc::new(<[u8]>::to_vec));
    };
    let profile = |assets: &mut GuiAssets, digest| {
        let (index, base) = (two_index.clone(), two.clone());
        assets.set_profile(Game::Kotor2, index, base, None, Some(digest));
    };
    let campaign = |assets: &mut GuiAssets| {
        assets.set_campaign(Game::Kotor2, two_index.clone(), two.clone());
    };
    step("an item read", false, &mut |a| {
        a.item("nothing");
    })?;
    step("a name filled in", true, &mut |a| fill(a, "Revan"))?;
    step("the same name", false, &mut |a| fill(a, "Revan"))?;
    step("another name", true, &mut |a| fill(a, "Meetra"))?;
    step("a module entered", true, &mut |a| a.enter_module(MODULE))?;
    step("the same module", false, &mut |a| a.enter_module(MODULE))?;
    step("the module left", true, &mut GuiAssets::leave_module)?;
    step("the other campaign", true, &mut |a| campaign(a))?;
    step("the same campaign", false, &mut |a| campaign(a))?;
    step("a profile", true, &mut |a| profile(a, [1; 32]))?;
    step("the same profile", false, &mut |a| profile(a, [1; 32]))?;
    step("another profile", true, &mut |a| profile(a, [2; 32]))?;
    Ok("new with every change to what items read, the same otherwise".into())
}
