//! The mods that the settings name, for a server without a program of its own.
//!
//! The game pauses a mod with a mistake and plays without it. A server does not start then, because
//! its players would meet another world than the one that its owner wanted.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use net::wire::{GameFingerprint, MAX_GROUPS, SERVER_MODS};
use record::trust::{TofuStore, TrustRing, verify_kjkm};
use record::{
    ContentRecords, EngineInterfaces, ModEntry, ModManifest, ModSource, ModSources, SameMods,
};
use rules::RuleBook;
use server_port::files::{FileMods, GameFiles, stock_textures};
use session::mod_hooks;
use session::mod_plugins::Plugins;
use session::mod_scripts::Interop;
use sim_core::campaign::{DefeatRule, SessionRules};
use sim_world::engine::Engine;
use vfs::Game;
use vfs::profile::{JediAcademy, LayerKind, Profile, ProfileLayer};

use crate::ports::DEFEAT;
use crate::{Mods, Settings, engine};

/// The mods that a server plays with.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ModList {
    /// Those in this profile, which is a file.
    Profile(PathBuf),
    /// The mods in these folders and packed mods.
    Folders(Vec<PathBuf>),
}

/// What the mods of the settings bring beside their code.
pub struct Profiled {
    /// The game that the mods are for.
    pub(crate) game: Game,
    pub(crate) rules: Arc<RuleBook>,
    /// The records of the server's crates with the changes of the mods.
    pub(crate) records: ContentRecords,
    /// What the players need as well.
    pub(crate) same: Option<SameMods>,
    /// The files of the game with the changes of the mods.
    pub(crate) files: Option<GameFiles>,
}

impl Mods {
    /// The mods that the settings name. There are none when they name none. `parts` is what the
    /// server consists of when a project has crates of its own ([`engine`]). A mod cannot bring such
    /// a crate, because it is a part of the program.
    pub fn of(settings: &Settings, parts: Option<Engine>) -> Result<Self, String> {
        let Some(list) = &settings.mods else {
            return Ok(Self {
                engine: parts,
                ..Self::default()
            });
        };
        let parts = match parts {
            Some(parts) => parts,
            None => engine(&[]).map_err(|why| why.to_string())?,
        };
        let folders = settings.games.as_ref();
        let folders = folders.map(|[one, two]| [one.as_path(), two.as_path()]);
        let (mut own, rules) = read(list)?;
        let game = own.profile.game;
        for solved in &own.solved {
            suits(
                &solved.manifest,
                &own.sources.get(&solved.root)?,
                folders.is_some(),
            )?;
        }
        let stock = folders.map(|folders| stock_textures(game, folders, &own.profile));
        let stock = stock.transpose()?;
        own.sim_indices =
            record::sim_mod_indices_with_stock(&own.solved, None, stock.as_ref(), &own.sources);
        let (solved, indices) = (&own.solved, &own.sim_indices);
        let inputs = mod_hooks::resolve_inputs_with_indices(solved, indices)?;
        let components = mod_hooks::resolve_components_with_indices(solved, indices)?;
        let mirrors = mod_hooks::resolve_mirrors_with_indices(solved, indices);
        let kv = mod_hooks::resolve_kv_specs(solved, indices)?;
        let saved = mod_hooks::saved_mod_records(solved, indices, &BTreeMap::new());
        let values = mod_hooks::resolve_settings_with_indices(solved, indices);
        let wasm = mod_hooks::wasm_mods_with_indices(solved, indices)?;
        let mut interop = Interop::of(solved, indices, &components)?;
        let session = interop.campaign.session.take();
        let (id, mut session) =
            session.unwrap_or_else(|| ("kjk-server".to_string(), SessionRules::default()));
        if session.defeat == DefeatRule::LoadSave {
            session.defeat = DEFEAT;
        }
        interop.campaign.session = Some((id, session));
        let same = SameMods::of(solved, indices, &own.sources)?;

        own.creatures = interop.campaign.creatures();
        if folders.is_some() {
            own.areas = areas(&own)?;
        }
        let files = folders.map(|folders| GameFiles::open(game, folders, Some(&own)));
        let files = files.transpose()?;
        let base = content_catalog::records_of(&parts, game)?;
        let tables = files.as_ref().and_then(GameFiles::records);
        let records = record::content_again(&own.solved, &own.sources, tables, base);
        let records = records.map_err(|why| match files.is_some() {
            true => why,
            false => format!("{why}. {NEEDS_FILES}"),
        })?;

        let row = |table: &str, label: &str| files.as_ref()?.row(table, label);
        for wasm in &wasm {
            wasm.section.rules_checked(&wasm.id, &rules)?;
            if files.is_some() {
                let find = |table: &str, label: &str| row(table, label).map(usize::from);
                wasm.section.rows_checked(&wasm.id, &find)?;
            }
        }
        let plugins = Plugins::of(&parts);
        let plugins = plugins.with((&interop.vehicles, &interop.space), &wasm, &rules)?;
        let hooks = same.as_ref().map(|same| -> Result<_, String> {
            mod_hooks::hooks_of_full_with_mirrors(
                &rules,
                &wasm,
                &row,
                same.digest(),
                &inputs,
                &components,
                &mirrors,
            )?
            .with_state_metadata(kv, saved)
            .with_mod_settings(values)
            .with_interop(interop)
        });
        Ok(Self {
            hooks: hooks.transpose()?.map(|hooks| Arc::new(hooks) as Arc<_>),
            records: Vec::new(),
            engine: Some(parts),
            vehicles: Some(plugins.vehicles),
            space: Some(plugins.space),
            profile: Some(Profiled {
                game,
                rules: Arc::new(rules),
                records,
                same,
                files,
            }),
        })
    }
}

/// The entry of the handshake for a server with the mods `same`, or without any mod.
pub(crate) fn entry(same: Option<&SameMods>) -> GameFingerprint {
    let mut groups = same.map_or_else(Vec::new, |same| same.mods.clone());
    if groups.len() > MAX_GROUPS {
        let more = groups.split_off(MAX_GROUPS - 1).len();
        groups.push((format!("{more} more"), [0; 32]));
    }
    GameFingerprint {
        game: SERVER_MODS.to_string(),
        digest: same.map_or([0; 32], SameMods::digest),
        groups,
    }
}

const NEEDS_FILES: &str =
    "A server with this mod needs the folders of KOTOR 1 and KOTOR 2 (`kotor1` and `kotor2`)";

/// Whether a server can run a mod. `has_files` says whether it has the files of a game.
fn suits(manifest: &ModManifest, source: &ModSource, has_files: bool) -> Result<(), String> {
    let id = &manifest.id;
    record::check_level_files(manifest, source)?;
    if manifest.needs_one_area() {
        return Err(format!(
            "The mod {id} does not say that its code works when players are in several areas at once, and on a server they are. Its author writes `multi_cell = true` under `[streaming]` in its mod.toml when it does"
        ));
    }
    if has_files {
        return match source.names("maps", ".toml", false)?.first() {
            Some(map) => Err(format!(
                "The mod {id} has the map {map}, and a server with the areas of KOTOR cannot build maps"
            )),
            None => Ok(()),
        };
    }
    let needs = manifest
        .wasm
        .as_ref()
        .is_some_and(|wasm| !wasm.rows.is_empty() || wasm.motion_require_feat.is_some());
    match needs {
        true => Err(format!(
            "The mod {id} reads rows of the game's tables. {NEEDS_FILES}"
        )),
        false => Ok(()),
    }
}

/// What the mods put into the areas of the game.
fn areas(mods: &FileMods) -> Result<BTreeMap<String, level_data::AreaFile>, String> {
    let mut all = BTreeMap::new();
    for (module, layers) in record::area_layers(&mods.solved, &mods.sources)? {
        let solid =
            |(_, area): &&(String, level_data::AreaFile)| area.solid_ja_props().next().is_some();
        if let Some((id, _)) = layers.iter().find(solid) {
            return Err(format!(
                "The mod {id} puts a solid object of Jedi Academy into the area {module}, and a server has no files of Jedi Academy"
            ));
        }
        let layers = layers.iter().map(|(id, area)| (id.as_str(), area));
        all.extend(level_data::merge_areas(layers).map(|merged| (module, merged.value)));
    }
    Ok(all)
}

/// Reads the mods in `list` and brings them into their load order. Nobody has said yet which of
/// them change the simulation.
fn read(list: &ModList) -> Result<(FileMods, RuleBook), String> {
    let (profile, folder) = match list {
        ModList::Profile(file) => {
            let folder = file.parent().unwrap_or(Path::new("")).to_path_buf();
            let named = |why: String| format!("the profile {}: {why}", file.display());
            (Profile::from_file(file).map_err(named)?, folder)
        }
        ModList::Folders(folders) => (profile_of(folders)?, PathBuf::new()),
    };
    let (mut entries, mut plain) = (Vec::new(), Vec::new());
    let mut sources = ModSources::default();
    for (nth, layer) in profile.layers.iter().enumerate() {
        let Some(path) = layer.path.as_ref().filter(|_| layer.enabled) else {
            continue;
        };
        let root = folder.join(path);
        let named = |why: String| format!("the mod {:?} ({}): {why}", layer.name, root.display());
        let is_there = match layer.kind {
            LayerKind::ModFolder => root.is_dir(),
            LayerKind::KjkMod => root.is_file(),
            LayerKind::TslPatch => {
                return Err(named(
                    "it changes files of the game with the TSLPatcher, and a server cannot do that. Take it out of the server's profile"
                        .to_string(),
                ));
            }
            _ => continue,
        };
        if !is_there {
            return Err(named("it is not there".to_string()));
        }
        let source = ModSource::open(&root).map_err(named)?;
        if layer.kind == LayerKind::ModFolder && !root.join("mod.toml").is_file() {
            sources.insert(root.clone(), source);
            plain.push((nth, root));
            continue;
        }
        let manifest = source.manifest().map_err(named)?;
        if let ModSource::Archive(archive) = &source {
            let ring = TrustRing::bundled();
            let verdict = verify_kjkm(archive, &manifest.id, &ring, &TofuStore::default());
            if verdict.is_hard_error() {
                return Err(named(format!("its signature is wrong: {verdict}")));
            }
        }
        sources.insert(root.clone(), source);
        entries.push(ModEntry {
            manifest,
            root,
            profile_index: Some(nth),
        });
    }
    let interfaces = EngineInterfaces::new(profile.game, JediAcademy::Missing);
    let solved = record::solve_order(&entries, Some(profile.game), &interfaces);
    let solved = solved.map_err(|why| why.to_string())?.mods;
    let mut rules = record::rules_of(&solved, plain, &sources)?.book;
    if let Some(file) = &profile.rules_override {
        let file = folder.join(file);
        let named = |why: String| format!("{}: {why}", file.display());
        let text = std::fs::read_to_string(&file).map_err(|why| named(why.to_string()))?;
        rules
            .apply_toml(&text)
            .map_err(|why| named(why.to_string()))?;
    }
    let mods = FileMods {
        profile,
        folder,
        solved,
        sim_indices: Vec::new(),
        sources,
        creatures: Vec::new(),
        areas: BTreeMap::new(),
    };
    Ok((mods, rules))
}

/// A profile with nothing but the mods in `folders`. They say which game they are for.
fn profile_of(folders: &[PathBuf]) -> Result<Profile, String> {
    let mut layers = Vec::new();
    let mut game = None;
    for path in folders {
        let name = path.display().to_string();
        let source = ModSource::open(path).map_err(|why| format!("the mod {name}: {why}"))?;
        let manifest = source.manifest();
        let manifest = manifest.map_err(|why| format!("the mod {name}: {why}"))?;
        game.get_or_insert(manifest.game);
        layers.push(ProfileLayer {
            name: manifest.id,
            kind: match source {
                ModSource::Archive(_) => LayerKind::KjkMod,
                ModSource::Dir(_) => LayerKind::ModFolder,
            },
            path: Some(path.clone()),
            namespace: None,
            enabled: true,
            hidden_files: Vec::new(),
        });
    }
    let mut profile = Profile::stock("the settings", game.unwrap_or(Game::Kotor1));
    profile.layers.extend(layers);
    Ok(profile)
}
