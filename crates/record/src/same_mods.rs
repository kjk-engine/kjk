//! Whether two computers have the same mods. In co-op the host compares the files of the game too.
//! `kjk-server` often has no files of a game, so it compares only the files of the mods.

use vfs::kjkm::MAX_ENTRY_UNCOMPRESSED;
use vfs::{Game, SimEntry};

use crate::{ModManifest, ModSource, ModSources, SolvedMod};

/// The folders of a mod with files that the readers of records, rules and scripts read.
const FOLDERS: [&str; 6] = [
    "collision",
    "powers",
    "records",
    "rules",
    "scripts",
    "styles",
];

/// The mods of a profile that change the simulation, in their load order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SameMods {
    /// The ID and the version of each mod, and the digest of its files.
    pub mods: Vec<(String, [u8; 32])>,
}

impl SameMods {
    /// The mods in `solved` whose places are in `sim_indices`. There is nothing to compare when
    /// no mod changes the simulation. Mods that only change pictures, sounds or screens do not
    /// count, and neither do the files that a mod changes in the game. The levels that need those
    /// are compared when a player goes there.
    pub fn of(
        solved: &[SolvedMod],
        sim_indices: &[(u32, usize)],
        sources: &ModSources,
    ) -> Result<Option<Self>, String> {
        let print = |&(_, pos): &(u32, usize)| {
            let SolvedMod { manifest, root, .. } = &solved[pos];
            let (id, version) = (&manifest.id, &manifest.version);
            let digest = digest_of(&sources.get(root)?, manifest);
            let digest = digest.map_err(|why| format!("the mod {id}: {why}"))?;
            Ok((format!("{id} {version}"), digest))
        };
        let mods: Vec<_> = (sim_indices.iter().map(print)).collect::<Result<_, String>>()?;
        Ok((!mods.is_empty()).then_some(Self { mods }))
    }

    /// One digest for all of the mods and their order.
    pub fn digest(&self) -> [u8; 32] {
        let mut hasher = blake3::Hasher::new();
        hasher.update(b"kjk-same-mods-v1\n");
        for (name, digest) in &self.mods {
            hasher.update(&(name.len() as u64).to_le_bytes());
            hasher.update(name.as_bytes());
            hasher.update(digest);
        }
        *hasher.finalize().as_bytes()
    }
}

/// The digest of the files of a mod that decide what happens in a session.
fn digest_of(source: &ModSource, manifest: &ModManifest) -> Result<[u8; 32], String> {
    let mut files = vec!["mod.toml".to_string()];
    files.extend(manifest.wasm.iter().map(|wasm| wasm.module.clone()));
    files.extend(manifest.scripts.iter().map(|script| script.entry.clone()));
    for folder in FOLDERS {
        let names = source.list_subdir(folder, "")?;
        // These folders mean the same in each game.
        let is_data = |rel: &String| {
            vfs::sim_entry(Game::Kotor1, &rel.to_ascii_lowercase()) == Some(SimEntry::ModData)
        };
        files.extend(names.into_iter().filter(is_data));
    }
    files.sort();
    files.dedup();
    let mut hasher = blake3::Hasher::new();
    for file in files {
        let mut bytes = source.read_file(&file, MAX_ENTRY_UNCOMPRESSED as u64)?;
        let name = file.to_ascii_lowercase();
        // Git writes other line ends on Windows, and the text means the same.
        if [".toml", ".rhai", ".nss"]
            .iter()
            .any(|end| name.ends_with(end))
        {
            bytes.retain(|byte| *byte != b'\r');
        }
        hasher.update(&(name.len() as u64).to_le_bytes());
        hasher.update(name.as_bytes());
        hasher.update(blake3::hash(&bytes).as_bytes());
    }
    Ok(*hasher.finalize().as_bytes())
}
