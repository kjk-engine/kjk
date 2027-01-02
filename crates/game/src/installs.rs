//! The installs, each opened once a process and shared: its files' index,
//! its fingerprint (from the cache alone) and its base resolver (`chitin.key`
//! and the BIFs' tables, the global archives, `dialog.tlk` when first
//! asked for). The installers, the game's screens, the HUD, the dialogue
//! view and the play's bodies all stack on the same layers. `warm` opens
//! them on threads of their own at launch, so the window comes up while
//! they read.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, OnceLock, PoisonError, RwLock};
use std::time::Instant;

use fmt_odyssey::tlk::Tlk;
use session::mod_plugins::Plugins;
use vfs::fingerprint::Fingerprint;
use vfs::profile::{CleanManifest, InstallPurity, LayerKind, ProfileMount};
use vfs::resolver::{Resolver, TextureQuality};
use vfs::{DirIndex, Discovery, Game};

/// The owner of what the crates of the program put into an area, beside the ids of the mods.
const OF_PROGRAM: &str = "kjk";

/// One install, opened.
pub struct Install {
    pub game: Game,
    pub index: Arc<DirIndex>,
    /// Milliseconds: walking the install's files for the index.
    pub index_ms: f64,
    /// What the player is told about the install's Steam Workshop items and
    /// Jedi Academy's mod folder (`vfs::Install::workshop_note`), logged
    /// with the base resolver (`log_streams`): discovery runs before the
    /// log is set up, so a line logged there is lost.
    notes: Vec<String>,
    patch_errors: Vec<String>,
    patch_failures: Vec<PatchFailure>,
    asset_failures: Vec<AssetFailure>,
    /// Where the converted models and pictures of the profile's mods are.
    asset_store: Option<store::Store>,
    profile_mount: Option<ProfileMount>,
    /// Sim-only profile digest used for multiplayer join checks and replays.
    sim_profile_digest: Option<[u8; 32]>,
    /// Full content digest of every profile layer (including `ModFolder`,
    /// materialized `TslPatch`, `Override`/`Workshop` toggles, full `RecordDB`,
    /// rules, powers, styles, WASM, inputs, and components) for local caches.
    full_profile_digest: OnceLock<Option<[u8; 32]>>,
    /// Winning `.txi`/`.tpc` additive flags and stock diffs in active mod overlays.
    mod_txi_impact: vfs::profile::OverlayTxiImpact,
    /// Client-only mod IDs active in this profile (display metadata / duel policy).
    client_only_mods: Vec<String>,
    record_db: Option<Arc<record::RecordDB>>,
    /// The vehicles and the star systems of kjk with what the profile's mods
    /// change and add. `reload_vehicles` replaces them.
    content: RwLock<Content>,
    /// What `content` was made with. `reload_vehicles` makes it again.
    plugins: Plugins,
    /// The power shapes the profile's mods declare (`powers/*.toml`), in
    /// load order.
    power_shapes: Arc<[record::PowerShape]>,
    /// The lightsaber styles the profile's mods declare (`styles/*.toml`),
    /// in load order.
    saber_styles: Arc<[record::SaberStyle]>,
    /// The profile the install was opened with.
    loaded: Option<crate::profile::LoadedProfile>,
    /// The profile's WASM mods, in load order (`mod_hooks::wasm_mods`).
    wasm_mods: Vec<crate::mod_hooks::WasmMod>,
    /// The scripts, the events and the services of the profile's mods.
    interop: session::mod_scripts::Interop,
    /// Merged Studio level data (`areas/`, `lighting/`, `bakes/`) built once
    /// from the profile's layers through `ModSource` (plan section 5.6).
    level_data: Arc<crate::level_data::LevelData>,
    /// The same with the airlocks of the stations (`level_data_in_space`).
    level_data_in_space: OnceLock<Arc<crate::level_data::LevelData>>,
    /// The profile's mods as its levels carry them, loaded by the first plan
    /// that succeeds (`mods`). A load that fails is not kept, so the next
    /// plan tries again.
    mods: OnceLock<Option<Arc<dyn sim::hooks::ModHooks>>>,
    purity: InstallPurity,
    fingerprint: OnceLock<Fingerprint>,
    pre_base: Mutex<Option<Resolver>>,
    base: OnceLock<(Result<Resolver, String>, f64)>,
    /// The game that lends this install data, for KOTOR 1.
    lender: Option<Arc<Lender>>,
}

type Opening = Arc<Mutex<Option<Arc<Install>>>>;
/// An opened install's key: its data folder, and with a profile the
/// profile's digest (`Profile::digest`, its text), the stamp of what the
/// profile's folders hold (`content_stamp`) and the store's folder. The
/// last part is the key of the game that lends it data (`Lender::key`).
type OpenKey = (
    PathBuf,
    Option<([u8; 32], [u8; 32], PathBuf)>,
    Option<LenderKey>,
);
/// The lender's data folder, whether its Workshop items are read, and its
/// profile's digest.
type LenderKey = (PathBuf, bool, Option<[u8; 32]>);

/// KOTOR 2 as it lends its Force powers and feats to KOTOR 1
/// (`lend_kotor2_powers`): the installs that the KOTOR 1 install was opened
/// from, and the profile that decides which mods of KOTOR 2 count
/// ([`run_profile`]).
struct Lender {
    discovery: Discovery,
    profile: Option<Arc<crate::profile::LoadedProfile>>,
}

impl Lender {
    /// The game that lends data to `game`. Only KOTOR 1 borrows, and only
    /// KOTOR 2 lends.
    fn of(discovery: &Discovery, game: Game) -> Option<Lender> {
        (game == Game::Kotor1).then(|| Lender {
            discovery: discovery.clone(),
            profile: run_profile(Game::Kotor2),
        })
    }

    fn key(&self) -> Option<LenderKey> {
        let install = self.discovery.get(Game::Kotor2)?;
        let profile = self.profile.as_ref().map(|loaded| loaded.profile.digest());
        Some((install.data_root.clone(), install.workshop, profile))
    }

    fn open(&self) -> Result<Arc<Install>, String> {
        open_or_leave_out(&self.discovery, Game::Kotor2, self.profile.as_deref())
    }
}

/// How many conflicts between the records of mods the log names one by one.
const MOST_NAMED_CONFLICTS: usize = 20;

/// Every install opened (or being opened), by its key (`OpenKey`).
static OPENED: Mutex<BTreeMap<OpenKey, Opening>> = Mutex::new(BTreeMap::new());

fn find_install(discovery: &Discovery, game: Game) -> Result<&vfs::Install, String> {
    discovery
        .get(game)
        .ok_or_else(|| match discovery.refusal(game) {
            Some(refusal) => format!("{}: {}", refusal.path.display(), refusal.reason),
            None => format!("{}: not found (set {})", game.key(), game.env_var()),
        })
}

/// The store of the files that kjk makes from mods: patched game files, and
/// converted models and pictures.
pub fn mod_store() -> store::Store {
    crate::store_verbs::opened()
        .unwrap_or_else(|_| store::Store::at(std::env::temp_dir().join("kjk-vpatch-store")))
}

/// Whether a non-switchable mod of `loaded` forces `[presentation].anim_driver
/// = "odyssey_native"` regardless of the active locomotion mode. Switchable
/// combat modes (e.g. Classic KOTOR RTwP) follow the live `LocomotionMode`
/// instead so `F7` seamlessly cross-fades between `OdysseyNative` and
/// `JaHybrid` when Jedi Academy assets are installed.
pub fn presentation_odyssey_driver(loaded: Option<&crate::profile::LoadedProfile>) -> bool {
    presentation_odyssey_driver_with_modes(loaded, &sim::CombatModeRegistry::new())
}

/// Like [`presentation_odyssey_driver`], also checking built-in native combat
/// modes in `combat_modes`.
pub fn presentation_odyssey_driver_with_modes(
    loaded: Option<&crate::profile::LoadedProfile>,
    combat_modes: &sim::CombatModeRegistry,
) -> bool {
    let from_modes = combat_modes.entries().iter().any(|entry| {
        let desc = entry.description();
        !desc.switchable && desc.anim_driver == sim::hooks::ModeAnimDriver::OdysseyNative
    });
    from_modes
        || loaded.is_some_and(|loaded| {
            loaded.solved_mods.iter().any(|solved| {
                let switchable = solved.manifest.sim.as_ref().is_some_and(|s| s.switchable);
                !switchable
                    && solved.manifest.presentation.as_ref().map(|p| p.anim_driver)
                        == Some(record::AnimDriver::OdysseyNative)
            })
        })
}

/// Whether `loaded` requests Odyssey-native animation (either via
/// `[presentation].anim_driver = "odyssey_native"` or `[sim].locomotion_mode =
/// "ground_nav"`). Such a profile boots without Jedi Academy installed
/// (`play::load_for`, `session::odyssey_anim::JaAssets`).
pub fn odyssey_native_profile(loaded: Option<&crate::profile::LoadedProfile>) -> bool {
    odyssey_native_with_modes(loaded, &sim::CombatModeRegistry::new())
}

/// Like [`odyssey_native_profile`], also checking built-in native combat modes
/// in `combat_modes`.
pub fn odyssey_native_with_modes(
    loaded: Option<&crate::profile::LoadedProfile>,
    combat_modes: &sim::CombatModeRegistry,
) -> bool {
    let from_modes = combat_modes.entries().iter().any(|entry| {
        let desc = entry.description();
        desc.anim_driver == sim::hooks::ModeAnimDriver::OdysseyNative || desc.ground_nav
    });
    from_modes
        || loaded.is_some_and(|loaded| {
            loaded.solved_mods.iter().any(|solved| {
                solved.manifest.presentation.as_ref().map(|p| p.anim_driver)
                    == Some(record::AnimDriver::OdysseyNative)
                    || solved.manifest.sim.as_ref().map(|s| s.locomotion_mode)
                        == Some(record::LocomotionMode::GroundNav)
            })
        })
}

/// Whether Jedi Academy assets are required for `loaded`: `true` whenever an
/// active mod declares `ja_assets` (in every walking mode, decision D25), or
/// when the profile does not operate in Odyssey-native mode
/// ([`odyssey_native_profile`]).
pub fn ja_required_for_profile(loaded: Option<&crate::profile::LoadedProfile>) -> bool {
    ja_required_with_modes(loaded, &sim::CombatModeRegistry::new())
}

/// Like [`ja_required_for_profile`], also checking built-in native combat modes
/// in `combat_modes`.
pub fn ja_required_with_modes(
    loaded: Option<&crate::profile::LoadedProfile>,
    combat_modes: &sim::CombatModeRegistry,
) -> bool {
    let needs_ja_assets = loaded.is_some_and(|loaded| {
        loaded
            .solved_mods
            .iter()
            .any(|solved| solved.manifest.capabilities.ja_assets)
    });
    needs_ja_assets || !odyssey_native_with_modes(loaded, combat_modes)
}

/// Refuses a profile whose active mods declare `ja_assets` when Jedi Academy
/// is not installed, naming the mod in the error message (decision D25).
pub fn check_ja_assets_requirement(
    solved_mods: &[record::SolvedMod],
    ja_installed: bool,
) -> Result<(), String> {
    if !ja_installed
        && let Some(solved) = solved_mods
            .iter()
            .find(|solved| solved.manifest.capabilities.ja_assets)
    {
        return Err(format!(
            "Mod {:?} requires Jedi Academy assets (capability `ja_assets`), but Jedi Academy is not installed (set {}).",
            solved.manifest.id,
            Game::JediAcademy.env_var()
        ));
    }
    Ok(())
}

/// Refuses to replay a recording that was made with Jedi Academy when
/// Jedi Academy is not installed and one of the recording's mods needs it.
/// Without that mod, the replay would differ from the recording. A mod that
/// requires such a mod is never there alone, so the message names the mod
/// that needs Jedi Academy itself.
pub fn check_replay_mods(
    solved_mods: &[record::SolvedMod],
    ja_installed: bool,
) -> Result<(), String> {
    let needs = (solved_mods.iter()).find(|solved| solved.manifest.needs_jedi_academy());
    match needs {
        Some(solved) if !ja_installed => Err(format!(
            "The recording was made with the mod {:?}, which needs Jedi Academy, and kjk cannot find Jedi Academy (set {}).",
            solved.manifest.id,
            Game::JediAcademy.env_var()
        )),
        _ => Ok(()),
    }
}

/// `game`'s install, opened once a process (a caller asking while another
/// thread opens it waits for that one; one that failed is tried again).
/// A game not found says why its folder was refused, when one was.
pub fn open(discovery: &Discovery, game: Game) -> Result<Arc<Install>, String> {
    let found = find_install(discovery, game)?;
    let lender = Lender::of(discovery, game);
    opened(found, None, discovery.get(Game::JediAcademy), lender)
}

/// Opens `game`'s install with a validated staging profile without mutating
/// the unprofiled cache entry or base install directory.
pub fn open_with_profile(
    discovery: &Discovery,
    game: Game,
    loaded: &crate::profile::LoadedProfile,
    manifest: Option<&CleanManifest>,
) -> Result<Arc<Install>, String> {
    let store = mod_store();
    open_with_profile_in_store(discovery, game, loaded, manifest, &store)
}

/// Opens `game`'s install with a validated staging profile, materializing any
/// enabled `LayerKind::TslPatch` layers into `store` without touching the base install.
pub fn open_with_profile_in_store(
    discovery: &Discovery,
    game: Game,
    loaded: &crate::profile::LoadedProfile,
    manifest: Option<&CleanManifest>,
    store: &store::Store,
) -> Result<Arc<Install>, String> {
    open_with_profile_in_store_with_ja(
        discovery,
        game,
        loaded,
        manifest,
        store,
        discovery.get(Game::JediAcademy),
    )
}

/// Like [`open_with_profile_in_store`], taking the Jedi Academy install as an
/// explicit argument instead of reading it from `discovery` (plan section 5.6).
pub fn open_with_profile_in_store_with_ja(
    discovery: &Discovery,
    game: Game,
    loaded: &crate::profile::LoadedProfile,
    manifest: Option<&CleanManifest>,
    store: &store::Store,
    ja: Option<&vfs::Install>,
) -> Result<Arc<Install>, String> {
    let found = find_install(discovery, game)?;
    let mount = ProfileMount::stage_opened(
        loaded.profile.clone(),
        Some(&loaded.base_dir),
        &found.data_root,
        manifest,
        &loaded.sources.archives(),
    )
    .map_err(|e| e.to_string())?;
    opened(
        found,
        Some((loaded.profile.digest(), mount, loaded, store)),
        ja,
        Lender::of(discovery, game),
    )
}

/// Which profile decides the mods of each game now. [`played`] and
/// [`run_profile`] are the only readers.
struct Playing {
    /// The profiles that the run started with, at most one for each game.
    run: Vec<Arc<crate::profile::LoadedProfile>>,
    /// The active profiles of the games that the `--profile` file is not
    /// for. They only decide which mods of a game count while the other
    /// game borrows from it.
    beside: Vec<Arc<crate::profile::LoadedProfile>>,
    /// The game of the session that runs, and the profile it plays. The game
    /// is `None` on a stage that belongs to no game.
    session: Option<(Option<Game>, Option<Arc<crate::profile::LoadedProfile>>)>,
}

static PLAYING: Mutex<Playing> = Mutex::new(Playing {
    run: Vec::new(),
    beside: Vec::new(),
    session: None,
});

fn playing() -> std::sync::MutexGuard<'static, Playing> {
    PLAYING
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

fn profile_for(
    profiles: &[Arc<crate::profile::LoadedProfile>],
    game: Game,
) -> Option<Arc<crate::profile::LoadedProfile>> {
    (profiles.iter())
        .find(|loaded| loaded.profile.game == game)
        .cloned()
}

/// Sets the profiles that the games play outside a session. A run starts
/// with the profile of `--profile`, or with the active profile of each game.
/// Back on the main menu, the games play the profiles of the start again
/// (`session_flow::play_menu_profiles`). This ends the session's own choice
/// ([`play_session`]).
pub fn play_profiles(profiles: Vec<Arc<crate::profile::LoadedProfile>>) {
    let mut playing = playing();
    playing.run = profiles;
    playing.session = None;
}

/// Sets the active profiles of the games that the `--profile` file is not
/// for ([`run_profile`]).
pub fn keep_beside(profiles: Vec<Arc<crate::profile::LoadedProfile>>) {
    playing().beside = profiles;
}

/// Tells the readers that no session hands a profile to that a session of
/// `game` runs with `profile`, or without one. The other game keeps the
/// profile that the run started with.
pub fn play_session(game: Option<Game>, profile: Option<Arc<crate::profile::LoadedProfile>>) {
    playing().session = Some((game, profile));
}

/// The profile that `game` plays now. It is the session's own profile when
/// the session plays `game`, and the profile of the run otherwise.
pub fn played(game: Game) -> Option<Arc<crate::profile::LoadedProfile>> {
    let playing = playing();
    if let Some((of, profile)) = &playing.session {
        let own = (profile.as_ref()).filter(|loaded| loaded.profile.game == game);
        if own.is_some() || *of == Some(game) {
            return own.cloned();
        }
    }
    profile_for(&playing.run, game)
}

/// The profile that decides which mods of `game` count while another game
/// borrows from it. It is the same in every session of the run. A co-op host
/// and its guests compare what KOTOR 2 lends, so it cannot depend on what
/// was played before.
fn run_profile(game: Game) -> Option<Arc<crate::profile::LoadedProfile>> {
    let playing = playing();
    profile_for(&playing.run, game).or_else(|| profile_for(&playing.beside, game))
}

/// `game`'s install with the profile that it plays now, for the readers that
/// no session hands a profile to: the main menu, the character creation, the
/// music, the movies, and a session of the other game. A profile that does
/// not open leaves the game alone, so that the main menu still opens.
pub fn open_played(discovery: &Discovery, game: Game) -> Result<Arc<Install>, String> {
    open_or_leave_out(discovery, game, played(game).as_deref())
}

/// `game`'s install with `profile`, or without it when it does not open.
fn open_or_leave_out(
    discovery: &Discovery,
    game: Game,
    profile: Option<&crate::profile::LoadedProfile>,
) -> Result<Arc<Install>, String> {
    let Some(loaded) = profile else {
        return open(discovery, game);
    };
    open_with_profile(discovery, game, loaded, None).or_else(|why| {
        bevy::log::warn!(target: "installs", game = game.key(), %why, "the profile does not open, so its mods are left out");
        open(discovery, game)
    })
}

/// Opens the profile of each game that plays one, each on a thread of its
/// own, so that the main menu changes between the games at once. KOTOR 1
/// also opens again when only KOTOR 2 plays one, because that profile
/// decides what KOTOR 2 lends (`Lender`).
pub fn warm_played() {
    for game in [Game::Kotor1, Game::Kotor2] {
        let borrows = game == Game::Kotor1 && run_profile(Game::Kotor2).is_some();
        if played(game).is_some() || borrows {
            std::thread::spawn(move || {
                if let Ok(install) = open_played(&crate::discover(), game) {
                    let _ = install.base();
                }
            });
        }
    }
}

/// Forgets every opened install, so that the next caller reads the files
/// again. A program that opens the profile of the mod manager many times
/// calls this after each time. Otherwise it would keep an install for every
/// profile that the player ever had, and it would not see a file that was
/// added to the game folder.
pub fn close_all() {
    OPENED
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .clear();
}

/// The campaigns this machine may begin a new game of: the KOTOR games
/// found, K1's first.
pub fn campaigns(discovery: &Discovery) -> Vec<Game> {
    [Game::Kotor1, Game::Kotor2]
        .into_iter()
        .filter(|game| discovery.get(*game).is_some())
        .collect()
}

/// The KOTOR game whose install has module `module` (`modules/` holds
/// its `.rim` or `.mod`): K1 if it has one, else TSL if it does, else K1
/// (whose installer then says the module is missing). No module name is
/// in both games.
pub fn game_of_module(discovery: &Discovery, module: &str) -> Game {
    base_game_of_module(discovery, module).unwrap_or(Game::Kotor1)
}

/// The KOTOR game whose install has module `module`, K1's first. It is
/// `None` when neither install has it, as for a module that a mod adds.
pub fn base_game_of_module(discovery: &Discovery, module: &str) -> Option<Game> {
    let has = |game| {
        open_played(discovery, game).is_ok_and(|install| {
            Resolver::modules_of_install(&install.index)
                .iter()
                .any(|name| name.eq_ignore_ascii_case(module))
        })
    };
    [Game::Kotor1, Game::Kotor2]
        .into_iter()
        .find(|game| has(*game))
}

/// The KOTOR game for `module`, preferring `profile`'s declared game when a
/// profile is loaded (so mod-added modules like M4-78's `801dro` open on the
/// profile's game instead of falling back to K1).
pub fn game_of_module_for(
    discovery: &Discovery,
    module: &str,
    profile: Option<&crate::profile::LoadedProfile>,
) -> Game {
    profile
        .map(|loaded| loaded.profile.game)
        .unwrap_or_else(|| game_of_module(discovery, module))
}

fn opened(
    found: &vfs::Install,
    profile: Option<(
        [u8; 32],
        ProfileMount,
        &crate::profile::LoadedProfile,
        &store::Store,
    )>,
    ja: Option<&vfs::Install>,
    lender: Option<Lender>,
) -> Result<Arc<Install>, String> {
    let lender_key = lender.as_ref().and_then(Lender::key);
    let key_part = profile.as_ref().map(|(digest, mount, loaded, store)| {
        (
            *digest,
            content_stamp(mount, loaded, store, ja),
            store.root().to_path_buf(),
        )
    });
    let opening = {
        let mut opened = OPENED
            .lock()
            .map_err(|_| "the installs' lock".to_string())?;
        // An install of the same profile whose folders held other files is
        // stale, and a later open never asks for it again.
        if let Some((digest, stamp, store)) = &key_part {
            opened.retain(|(root, key, _), _| {
                !(root == &found.data_root
                    && key
                        .as_ref()
                        .is_some_and(|(d, s, at)| d == digest && at == store && s != stamp))
            });
        }
        opened
            .entry((found.data_root.clone(), key_part, lender_key))
            .or_default()
            .clone()
    };
    let mut opening = opening
        .lock()
        .map_err(|_| "an install's lock".to_string())?;
    if let Some(install) = &*opening {
        return Ok(install.clone());
    }
    let started = Instant::now();
    let own_files = profile.as_ref().map(|(_, mount, ..)| mount.profile.clone());
    let index = match &own_files {
        Some(profile) => DirIndex::of_install_for(found, profile),
        None => DirIndex::of_install(found),
    };
    let index = Arc::new(index.map_err(|error| error.to_string())?);
    let index_ms = started.elapsed().as_secs_f64() * 1000.0;
    let (
        profile_mount,
        sim_profile_digest,
        mod_txi_impact,
        record_db,
        power_shapes,
        saber_styles,
        wasm_mods,
        interop,
        level_data,
        client_only_mods,
        loaded,
        purity,
        patch_failures,
        asset_failures,
        asset_store,
        pre_base,
    ) = match profile {
        Some((_, mut mount, loaded, store)) => {
            let asset_failures = convert_mod_assets(found.game, &mut mount, store)?;
            let mut level_data = crate::level_data::LevelData::from_profile(
                &loaded.solved_mods,
                &loaded.sources,
                ja,
            )?;
            let map_provider = if !level_data.maps.is_empty()
                && matches!(found.game, Game::Kotor1 | Game::Kotor2)
            {
                let ja_source = level_data
                    .ja_stack_if_loaded()
                    .map(map_build::JaInstall::Stack)
                    .or_else(|| ja.cloned().map(map_build::JaInstall::Install));
                let provider = Arc::new(map_build::MapProvider::new(
                    found.game,
                    &index,
                    TextureQuality::High,
                    level_data.maps.clone(),
                    level_data.cuts.clone(),
                    ja_source,
                    Some(store.clone()),
                ));
                level_data.set_map_provider(Arc::clone(&provider));
                Some(provider)
            } else {
                None
            };
            let level_data = Arc::new(level_data);
            let mut materialization =
                materialize_profile_patches(found.game, &index, &mut mount, store)?;
            // Prebuild each virtual mod folder's directory index once so stock
            // classification and sim overlay hashing reuse the same walk.
            for (_, dir) in mount.overlay_dirs() {
                if !materialization.built_indices.contains_key(dir) {
                    let built = mount.folder_index(dir).map_err(|error| error.to_string())?;
                    materialization
                        .built_indices
                        .insert(dir.to_path_buf(), Arc::new(built));
                }
            }
            for solved in &loaded.solved_mods {
                if !materialization.built_indices.contains_key(&solved.root) && solved.root.is_dir()
                {
                    let built =
                        DirIndex::of_mod_folder(&solved.root).map_err(|error| error.to_string())?;
                    materialization
                        .built_indices
                        .insert(solved.root.clone(), Arc::new(built));
                }
            }
            let stock = vfs::resolver::StockTxiLookup::from_index(found.game, &index);
            let refined =
                loaded.with_install_classification(&materialization.built_indices, &stock)?;
            let solved_mods = refined.solved_mods.as_slice();
            let (mut shapes, mut styles, mut sim_mod_order) = (Vec::new(), Vec::new(), Vec::new());
            for &(sim_index, pos) in &refined.sim_mod_indices {
                let solved = &solved_mods[pos];
                let (root, id) = (&solved.root, &solved.manifest.id);
                sim_mod_order.push((sim_index, id.clone()));
                let source = refined.sources.get(root)?;
                shapes.extend(record::mod_power_shapes_in(&source, id)?);
                styles.extend(
                    record::mod_saber_styles_in(&source, id)?
                        .into_iter()
                        .map(|style| record::SaberStyle {
                            load_index: sim_index,
                            ..style
                        }),
                );
            }
            let wasm_mods =
                crate::mod_hooks::wasm_mods_with_indices(solved_mods, &refined.sim_mod_indices)?;
            let interop = session::mod_scripts::Interop::of(
                solved_mods,
                &refined.sim_mod_indices,
                &refined.components,
            )?;
            let interop_digest = interop.digest(&with_modules(&wasm_mods));
            let (record_db, pre_base) = materialize_profile_records(
                found.game,
                &index,
                &mount,
                &refined,
                materialization.reusable_pre_base,
                map_provider.as_ref(),
            )?;
            let purity = mount.purity.clone();
            let (sim_overlay_digest, mod_txi_impact) = mount
                .sim_content_digest_with_stock(&materialization.built_indices, Some(&stock))
                .map_err(|error| error.to_string())?;
            let rec_sim_digest = record_db.as_deref().and_then(record::RecordDB::sim_digest);
            let has_sim_inputs = refined.inputs.has_sim_inputs();
            let has_components = !refined.components.is_empty();
            let has_powers = !shapes.is_empty();
            let has_styles = !styles.is_empty();
            let has_wasm = !wasm_mods.is_empty();
            let has_sim_mods = !sim_mod_order.is_empty();
            let settings_digest = crate::mod_hooks::settings_digest(&refined.mod_settings);
            // The rule values that the profile's mods set decide how the
            // simulation runs, so co-op peers must agree on them. A profile
            // whose mods set no rule leaves the section out and keeps the
            // digest it had before this section existed.
            let has_mod_rules = loaded.mod_rule_count > 0;
            let areas_sim_digest = level_data.areas_sim_digest();
            let maps_sim_digest = level_data.maps_sim_digest();

            let sim_profile_digest = if sim_overlay_digest.is_some()
                || rec_sim_digest.is_some()
                || has_sim_inputs
                || has_components
                || has_powers
                || has_styles
                || has_wasm
                || interop_digest.is_some()
                || has_sim_mods
                || settings_digest.is_some()
                || has_mod_rules
                || areas_sim_digest.is_some()
                || maps_sim_digest.is_some()
            {
                let mut hasher = blake3::Hasher::new();
                hasher.update(b"kjk-profile-sim-v2\n");
                if let Some(base_digest) = sim_overlay_digest {
                    hasher.update(b"overlay\n");
                    hasher.update(&base_digest);
                }
                if has_sim_mods {
                    hasher.update(b"sim_mods\n");
                    for (sim_idx, mod_id) in &sim_mod_order {
                        hasher.update(&sim_idx.to_le_bytes());
                        hasher.update(&(mod_id.len() as u64).to_le_bytes());
                        hasher.update(mod_id.as_bytes());
                    }
                }
                if has_powers {
                    hasher.update(b"powers\n");
                    hasher.update(&record::power_shapes_digest(&shapes));
                }
                if has_styles {
                    hasher.update(b"styles\n");
                    hasher.update(&record::saber_styles_digest(&styles));
                }
                if has_wasm {
                    hasher.update(b"wasm_meta\n");
                    hasher.update(&crate::mod_hooks::wasm_meta_digest(&wasm_mods));
                }
                if let Some(digest) = interop_digest {
                    hasher.update(b"interop\n");
                    hasher.update(&digest);
                }
                if let Some(rec_digest) = rec_sim_digest {
                    hasher.update(b"record_db\n");
                    hasher.update(&rec_digest);
                }
                // The records of vehicles name handling models, and those are
                // a part of this program. A profile without such records keeps
                // the digest that it had before.
                if record_db
                    .as_deref()
                    .is_some_and(record::RecordDB::has_content)
                {
                    hasher.update(b"vehicles\n");
                    for plugin in engine().plugins() {
                        for text in [plugin.id, plugin.version] {
                            hasher.update(&(text.len() as u64).to_le_bytes());
                            hasher.update(text.as_bytes());
                        }
                    }
                }
                if has_sim_inputs {
                    hasher.update(b"inputs\n");
                    hasher.update(&refined.inputs.digest());
                }
                if has_components {
                    hasher.update(b"components\n");
                    hasher.update(&crate::mod_hooks::components_digest(&refined.components));
                }
                if let Some(settings) = settings_digest {
                    hasher.update(b"settings\n");
                    hasher.update(&settings);
                }
                if has_mod_rules {
                    hasher.update(b"mod_rules\n");
                    hasher.update(&mod_rules_digest(&loaded.rules));
                }
                if let Some(areas_sim) = areas_sim_digest {
                    hasher.update(b"areas_sim\n");
                    hasher.update(&areas_sim);
                }
                if let Some(maps_sim) = maps_sim_digest {
                    hasher.update(b"maps_sim\n");
                    hasher.update(&maps_sim);
                }
                Some(*hasher.finalize().as_bytes())
            } else {
                None
            };
            let client_only_mods = refined.client_only_mods.clone();
            (
                Some(mount),
                sim_profile_digest,
                mod_txi_impact,
                record_db,
                shapes,
                styles,
                wasm_mods,
                interop,
                level_data,
                client_only_mods,
                Some(refined.without_failed_patches(&materialization.errors)),
                purity,
                materialization.errors,
                asset_failures,
                Some(store.clone()),
                pre_base,
            )
        }
        None => (
            None,
            None,
            vfs::profile::OverlayTxiImpact::default(),
            None,
            Vec::new(),
            Vec::new(),
            Vec::new(),
            session::mod_scripts::Interop::default(),
            Arc::new(crate::level_data::LevelData::default()),
            Vec::new(),
            None,
            InstallPurity::Unknown,
            Vec::new(),
            Vec::new(),
            None,
            None,
        ),
    };
    let own = Plugins::of(engine());
    let has_plugins = !interop.vehicles.is_empty() || !interop.space.is_empty();
    let plugins = match loaded.as_ref().filter(|_| has_plugins) {
        Some(loaded) => own.with(
            (&interop.vehicles, &interop.space),
            &wasm_mods,
            &loaded.rules,
        )?,
        None => own,
    };
    let content = content_of(found.game, record_db.as_deref(), (&plugins, has_plugins))?;
    let mut notes: Vec<String> = [found.workshop_note(own_files.as_ref()), found.ja_mod_note()]
        .into_iter()
        .flatten()
        .collect();
    notes.extend(patch_failures.iter().map(PatchFailure::message));
    notes.extend(asset_failures.iter().map(AssetFailure::message));
    notes.extend(level_data.changes.iter().map(ToString::to_string));
    notes.extend(level_data.notes.iter().cloned());
    let install = Arc::new(Install {
        game: found.game,
        index,
        index_ms,
        notes,
        patch_errors: patch_failures.iter().map(PatchFailure::message).collect(),
        patch_failures,
        asset_failures,
        asset_store,
        profile_mount,
        sim_profile_digest,
        full_profile_digest: OnceLock::new(),
        mod_txi_impact,
        client_only_mods,
        record_db,
        content: RwLock::new(content),
        plugins,
        power_shapes: power_shapes.into(),
        saber_styles: saber_styles.into(),
        loaded,
        wasm_mods,
        interop,
        level_data,
        level_data_in_space: OnceLock::new(),
        mods: OnceLock::new(),
        purity,
        fingerprint: OnceLock::new(),
        pre_base: Mutex::new(pre_base),
        base: OnceLock::new(),
        lender: lender.map(Arc::new),
    });
    *opening = Some(install.clone());
    Ok(install)
}

/// The `sim_mod_index` of each mod that has a WASM module.
fn with_modules(mods: &[crate::mod_hooks::WasmMod]) -> Vec<u32> {
    mods.iter().map(|wasm| wasm.load_index).collect()
}

static ENGINE: OnceLock<sim::Engine> = OnceLock::new();

/// Says what the program is built from. The program does this before it opens an
/// install. Calls after the first have no effect.
pub fn set_engine(engine: sim::Engine) {
    let _ = ENGINE.set(engine);
}

/// What the program is built from. A program that does not say it has only the factions of
/// the games, and no vehicles and no star systems of its own. The game works without them, and
/// a mod can still bring some.
pub(crate) fn engine() -> &'static sim::Engine {
    ENGINE.get_or_init(|| {
        let mut engine = sim::EngineBuilder::new();
        // An empty engine has nothing of the same name yet.
        let _ = faction_builtin::register(&mut engine);
        engine.build()
    })
}

/// The records of new content that the program itself brings.
fn own_records(game: Game) -> Result<record::ContentRecords, String> {
    content_catalog::records_of(engine(), game)
}

/// The checked records of new content.
#[derive(Clone)]
struct Content {
    vehicles: Arc<vehicle_api::VehicleCatalog>,
    universe: Arc<space_api::UniverseCatalog>,
    factions: Arc<faction_api::FactionCatalog>,
    animations: Arc<kjk_anim::AnimCatalog>,
}

fn catalogue(records: &record::ContentRecords, plugins: &Plugins) -> Result<Content, String> {
    let says = |problems: Vec<record::RecordProblem>| record::list_problems(&problems);
    let vehicles = content_catalog::vehicles(records, &plugins.vehicles).map_err(says)?;
    // A new game knows no sector of a generated galaxy. The catalogue grows when a ship flies
    // there (`charts`).
    let kept = space_api::GeneratedGalaxies::default();
    let universe = content_catalog::universe(records, &vehicles, &plugins.space, &kept);
    let universe = universe.map_err(says)?;
    let factions = faction_builtin::catalog(records).map_err(says)?;
    let animations = record::animations(records).map_err(says)?;
    Ok(Content {
        vehicles: Arc::new(vehicles),
        universe: Arc::new(universe),
        factions: Arc::new(factions),
        animations: Arc::new(animations),
    })
}

/// The ports of [`Install::stage_ports`] with the records of `engine` alone, for the checks.
#[cfg(feature = "probes")]
pub fn stage_ports_of(engine: &sim::Engine) -> Result<server_port::Ports, String> {
    let game = Game::Kotor1;
    stage_ports_with(engine, game, content_catalog::records_of(engine, game)?)
}

/// The same with other `records` for `game`, such as those of a project.
#[cfg(feature = "probes")]
pub fn stage_ports_with(
    engine: &sim::Engine,
    game: Game,
    records: record::ContentRecords,
) -> Result<server_port::Ports, String> {
    let plugins = Plugins::of(engine);
    let home = crate::space_arena::Home::in_stars(&catalogue(&records, &plugins)?.universe);
    let content = server_port::Content {
        game,
        records,
        vehicles: &plugins.vehicles,
        space: &plugins.space,
        area: Some(home.area()),
    };
    server_port::Ports::new(content, Arc::new(sim::motion::AnimTable::stand_in()))
}

/// The vehicles and the star systems of the program with what the mods of
/// `record_db` change and add. Every wrong record is named in the error, with its
/// mod and its file. `plugins` has what the modules of the mods work out too, and it comes with
/// whether there is anything of that kind.
fn content_of(
    game: Game,
    record_db: Option<&record::RecordDB>,
    (plugins, has_plugins): (&Plugins, bool),
) -> Result<Content, String> {
    static KOTOR: OnceLock<Result<Content, String>> = OnceLock::new();
    static TSL: OnceLock<Result<Content, String>> = OnceLock::new();
    static JA: OnceLock<Result<Content, String>> = OnceLock::new();
    let own = match game {
        Game::Kotor1 => &KOTOR,
        Game::Kotor2 => &TSL,
        Game::JediAcademy => &JA,
    };
    match record_db.filter(|db| db.has_content()) {
        Some(db) => {
            let records = db.content_over(own_records(game)?);
            catalogue(&records.map_err(|error| error.to_string())?, plugins)
        }
        None if has_plugins => catalogue(&own_records(game)?, plugins),
        None => {
            let own_plugins = || Plugins::of(engine());
            let made = || own_records(game).and_then(|own| catalogue(&own, &own_plugins()));
            own.get_or_init(made).clone()
        }
    }
}

/// The digest of a rule book for `sim_profile_digest`: the book's edition,
/// which covers every rule value, and each number that a mod defines for
/// itself (`mods.<id>.<key>`), by its mod's ID and its key.
fn mod_rules_digest(rules: &rules::RuleBook) -> [u8; 32] {
    let mut hasher = blake3::Hasher::new();
    hasher.update(b"kjk-mod-rules-v1\n");
    hasher.update(&rules.edition().to_le_bytes());
    for (id, key, number) in rules.mods.iter() {
        for text in [id, key] {
            hasher.update(&(text.len() as u64).to_le_bytes());
            hasher.update(text.as_bytes());
        }
        hasher.update(&number.to_bits().to_le_bytes());
    }
    *hasher.finalize().as_bytes()
}

/// What an install opened with a profile depends on besides the profile's
/// text: the profile's rule book, the install folder's file sizes and times
/// (`folders_stamp`), the content hashes of every mod folder layer
/// (`mod_folders_stamp`), the `mod_digest` of every packed archive layer, and
/// the explicit Jedi Academy install when any mod uses `ja_assets` (plan
/// section 0 item 4 and section 5.6).
fn content_stamp(
    mount: &ProfileMount,
    loaded: &crate::profile::LoadedProfile,
    store: &store::Store,
    ja: Option<&vfs::Install>,
) -> [u8; 32] {
    let mut hasher = blake3::Hasher::new();
    hasher.update(b"kjk-install-stamp-v2\n");
    hasher.update(&loaded.rules.edition().to_le_bytes());
    for (id, key, number) in loaded.rules.mods.iter() {
        hasher.update(format!("{id}.{key}={}\n", number.to_bits()).as_bytes());
    }
    // The install's own layers sit at the install's folder, stamped by sizes
    // and times. Mod folders use cached content hashes; packed archives use
    // their `mod_digest`.
    let mut install_dirs = Vec::new();
    let mut mod_dirs = Vec::new();
    for layer in &mount.active_layers {
        match layer.kind {
            LayerKind::Install
            | LayerKind::Override
            | LayerKind::Workshop
            | LayerKind::MovieDuels => install_dirs.push(layer.path.as_path()),
            LayerKind::ModFolder | LayerKind::TslPatch => mod_dirs.push(layer.path.as_path()),
            LayerKind::KjkMod => {
                hasher.update(b"kjkmod\n");
                hasher.update(layer.path.as_os_str().as_encoded_bytes());
                hasher.update(b"\n");
                if let Some(archive) = &layer.archive {
                    hasher.update(&archive.mod_digest());
                } else {
                    hasher.update(b"missing\n");
                }
            }
        }
    }
    for solved in &loaded.solved_mods {
        if solved.root.is_dir() {
            mod_dirs.push(solved.root.as_path());
        } else if let Ok(source) = loaded.sources.get(&solved.root)
            && let Some(digest) = source.archive_digest()
        {
            hasher.update(b"solved-kjkmod\n");
            hasher.update(solved.root.as_os_str().as_encoded_bytes());
            hasher.update(b"\n");
            hasher.update(&digest);
        }
    }
    hasher.update(&vfs::profile::folders_stamp(install_dirs));
    hasher.update(&vfs::profile::mod_folders_stamp_in(mod_dirs, Some(store)));
    if let Some(ja) = ja {
        hasher.update(b"ja\n");
        hasher.update(ja.data_root.as_os_str().as_encoded_bytes());
        hasher.update(b"\n");
        if loaded
            .solved_mods
            .iter()
            .any(|solved| solved.manifest.capabilities.ja_assets)
        {
            hasher.update(&vfs::profile::folders_stamp([ja.data_root.as_path()]));
        }
    }
    *hasher.finalize().as_bytes()
}

/// A `tsl_patch` layer that failed or panicked while kjk built it. The run
/// skips the layer (issue `M107`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PatchFailure {
    pub layer: String,
    pub panicked: bool,
    pub error: String,
}

impl PatchFailure {
    /// The note that the run logs for the failure.
    pub fn message(&self) -> String {
        let what = if self.panicked { "panicked" } else { "failed" };
        format!(
            "tsl_patch layer {:?} {what} and was skipped: {}",
            self.layer, self.error
        )
    }
}

#[derive(Default)]
struct PatchMaterialization {
    errors: Vec<PatchFailure>,
    built_indices: BTreeMap<PathBuf, Arc<DirIndex>>,
    reusable_pre_base: Option<Resolver>,
}

/// A model or a picture of a mod folder that kjk could not convert. The game
/// goes on without that file (issue `M209`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AssetFailure {
    pub layer: String,
    pub failure: mod_assets::Failure,
}

impl AssetFailure {
    /// The note that the run logs for the failure.
    pub fn message(&self) -> String {
        format!(
            "kjk leaves out a file of the mod {:?}. {}",
            self.layer, self.failure
        )
    }
}

/// Converts the models and pictures of each mod folder of `mount` and adds
/// them to the folder's files. It runs before the patchers do, because a
/// patcher works on the files of the mods before it.
fn convert_mod_assets(
    game: Game,
    mount: &mut ProfileMount,
    store: &store::Store,
) -> Result<Vec<AssetFailure>, String> {
    let mut failures = Vec::new();
    let folders = (mount.active_layers.iter_mut()).filter(|l| l.kind == LayerKind::ModFolder);
    for layer in folders {
        let done = mod_assets::convert_folder(&layer.path, game, store)
            .map_err(|error| format!("reading the mod {:?}: {error}", layer.name))?;
        if done.made > 0 {
            bevy::log::info!(
                target: "installs",
                layer = %layer.name,
                "converted {} model(s) and picture(s) of the mod",
                done.made
            );
        }
        layer.converted = done.files;
        failures.extend(done.failures.into_iter().map(|failure| AssetFailure {
            layer: layer.name.clone(),
            failure,
        }));
    }
    for failure in &failures {
        bevy::log::warn!(target: "installs", game = game.key(), "{}", failure.message());
    }
    Ok(failures)
}

fn materialize_profile_patches(
    game: Game,
    index: &DirIndex,
    mount: &mut ProfileMount,
    store: &store::Store,
) -> Result<PatchMaterialization, String> {
    if mount.tsl_patches().next().is_none() {
        return Ok(PatchMaterialization::default());
    }
    if !matches!(game, Game::Kotor1 | Game::Kotor2) {
        bevy::log::warn!(
            target: "installs",
            game = game.key(),
            "ignoring virtual tsl_patch layer(s) for non-KOTOR game {}",
            game.key()
        );
        return Ok(PatchMaterialization::default());
    }

    let profile_indices: Vec<usize> = mount
        .profile
        .layers
        .iter()
        .enumerate()
        .filter_map(|(idx, layer)| layer.enabled.then_some(idx))
        .collect();

    let patch_layers: Vec<(usize, usize, String, PathBuf, Option<String>)> = mount
        .active_layers
        .iter()
        .zip(profile_indices)
        .enumerate()
        .filter(|(_, (layer, _))| layer.kind == LayerKind::TslPatch)
        .map(|(active_idx, (layer, profile_idx))| {
            (
                active_idx,
                profile_idx,
                layer.name.clone(),
                layer.path.clone(),
                layer.namespace.clone(),
            )
        })
        .collect();

    let mut out = PatchMaterialization::default();
    let mut last_resolver: Option<Resolver> = None;

    for (active_idx, profile_idx, layer_name, mod_path, namespace) in patch_layers {
        let prefix_mount = mount.prefix_mount(active_idx);
        // A resolver fits the prefix when it mounts as many mod layers, mod
        // folders and packed mods alike. A failed patch leaves the mount
        // unchanged, so its resolver stays good for the next prefix only
        // while no mod layer comes in between.
        let prefix_layer_count = prefix_mount.mod_layers().count();
        let need_rebuild = last_resolver
            .as_ref()
            .is_none_or(|resolver| resolver.mod_layers.len() != prefix_layer_count);
        if need_rebuild {
            let pre_patch =
                Resolver::base_with_profile(game, index, TextureQuality::High, &prefix_mount)
                    .map_err(|error| error.to_string())?;
            for ((_, dir), (_, dir_idx)) in prefix_mount
                .overlay_dirs()
                .zip(pre_patch.overlay_dirs.iter())
            {
                out.built_indices
                    .entry(dir.to_path_buf())
                    .or_insert_with(|| dir_idx.clone());
            }
            last_resolver = Some(pre_patch);
        }

        let pre_patch = last_resolver.as_ref().expect("pre_patch initialized");
        let step = patcher::ModStep {
            mod_root: mod_path.as_path(),
            selector: namespace.as_deref().map(patcher::NamespaceSelector::ByName),
        };
        let base = patcher::BaseWorld {
            index,
            resolver: pre_patch,
            mount: Some(&prefix_mount),
        };
        let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            patcher::materialize_cached(store, &base, &[step])
        }));

        let (panicked, error) = match outcome {
            Ok(Ok(cached)) => {
                bevy::log::info!(
                    target: "installs",
                    game = game.key(),
                    layer = %layer_name,
                    "virtual tsl_patch layer {:?} materialized ({} file(s), cache_hit={}) at {}",
                    layer_name,
                    cached.report.files_written.len(),
                    cached.cache_hit,
                    cached.dir.display()
                );
                mount.attach_tsl_patch_overlay(active_idx, cached.dir);
                last_resolver = None;
                continue;
            }
            Ok(Err(error)) => (false, error.to_string()),
            Err(panic_payload) => (true, mod_assets::panic_message(&*panic_payload)),
        };
        let failure = PatchFailure {
            layer: layer_name,
            panicked,
            error,
        };
        bevy::log::warn!(target: "installs", game = game.key(), "{}", failure.message());
        out.errors.push(failure);
        mount.profile.layers[profile_idx].enabled = false;
    }

    mount
        .active_layers
        .retain(|layer| layer.kind != LayerKind::TslPatch || layer.materialized_path.is_some());

    if let Some(resolver) = last_resolver
        && resolver.mod_layers.len() == mount.mod_layers().count()
    {
        out.reusable_pre_base = Some(resolver);
    }

    Ok(out)
}

/// The merged records, text lines and compiled scripts of the profile's
/// Tier-1 mods `solved_mods`, if they have any, and the resolver of the
/// profile without them. That resolver is `reusable_pre_base` when it is
/// given, else the one built here to merge the records, else none. The
/// install keeps it for its base resolver, which therefore is not built a
/// second time.
fn materialize_profile_records(
    game: Game,
    index: &DirIndex,
    mount: &ProfileMount,
    loaded: &crate::profile::LoadedProfile,
    reusable_pre_base: Option<Resolver>,
    map_provider: Option<&Arc<map_build::MapProvider>>,
) -> Result<(Option<Arc<record::RecordDB>>, Option<Resolver>), String> {
    let solved_mods = loaded.solved_mods.as_slice();
    if !matches!(game, Game::Kotor1 | Game::Kotor2) || solved_mods.is_empty() {
        return Ok((None, reusable_pre_base));
    }
    let mut has_content = false;
    for solved in solved_mods {
        let source = loaded.sources.get(&solved.root)?;
        has_content |= !source.list_subdir("records", "")?.is_empty()
            || !source.list_subdir("collision", "")?.is_empty()
            || !source.list_subdir("text", "")?.is_empty()
            || !record::mod_scripts_in(&source, game)?.is_empty();
    }
    if !has_content {
        return Ok((None, reusable_pre_base));
    }
    let mut pre_rec = match reusable_pre_base {
        Some(pre) => pre,
        None => Resolver::base_with_profile(game, index, TextureQuality::High, mount)
            .map_err(|error| error.to_string())?,
    };
    if let Some(provider) = map_provider {
        pre_rec = pre_rec.with_provider(Arc::clone(provider) as Arc<dyn vfs::ResourceProvider>);
    }
    let db = record::RecordDB::build_with_sim_indices(
        game,
        index,
        &pre_rec,
        solved_mods,
        &loaded.sim_mod_indices,
        &loaded.sources,
    )
    .map_err(|error| error.to_string())?;
    if db.is_empty() {
        return Ok((None, Some(pre_rec)));
    }
    let conflicts = db.conflicts();
    for conflict in conflicts.iter().take(MOST_NAMED_CONFLICTS) {
        bevy::log::warn!(target: "installs", game = game.key(), "{conflict}");
    }
    if conflicts.len() > MOST_NAMED_CONFLICTS {
        bevy::log::warn!(
            target: "installs",
            game = game.key(),
            "{} more fields of records are changed by two mods. `kjk mod check` names all of them.",
            conflicts.len() - MOST_NAMED_CONFLICTS
        );
    }
    Ok((Some(Arc::new(db)), Some(pre_rec)))
}

/// Opens every found install on a thread of its own: its index and its
/// fingerprint (the run's manifest lists them), and both KOTOR games' base
/// resolvers so switching campaigns in the main menu is instant.
pub fn warm(discovery: &Discovery) {
    for found in &discovery.installs {
        let found = found.clone();
        let ja = discovery.get(Game::JediAcademy).cloned();
        let lender = Lender::of(discovery, found.game);
        std::thread::spawn(move || {
            if let Ok(install) = opened(&found, None, ja.as_ref(), lender) {
                if matches!(install.game, Game::Kotor1 | Game::Kotor2) {
                    let _ = install.base();
                }
                install.fingerprint();
            }
        });
    }
}

/// Logs the install's notes (its Workshop items in load order, those past
/// the limit, a mod folder) and how many files each stream folder of a
/// KOTOR install holds (music, sounds, voices and movies). It warns when
/// the install has no music files, since every area's music and ambience
/// is then silent.
fn log_streams(game: Game, notes: &[String], base: &Resolver) {
    for note in notes {
        bevy::log::warn!(target: "installs", game = game.key(), "{note}");
    }
    log_texture_packs(game, base);
    log_story_files(game, base);
    for layer in &base.streams {
        bevy::log::info!(
            target: "installs",
            game = game.key(),
            "stream folder {}/ holds {} files",
            layer.name,
            layer.resources.len()
        );
    }
    let music = base
        .streams
        .iter()
        .find(|layer| layer.name == "streammusic")
        .map_or(0, |layer| layer.resources.len());
    if music == 0 {
        bevy::log::warn!(
            target: "installs",
            game = game.key(),
            "no music: the install's streammusic folder is missing or holds no sound files"
        );
    }
}

/// Logs how many files each texture pack the base resolver reads holds, and
/// warns when one is missing. The game's own textures for the menus, the
/// areas and the characters are in these two archives, so without them the
/// game draws untextured meshes and particles as plain squares. It also
/// warns of every archive of the install that was there but did not open.
fn log_texture_packs(game: Game, base: &Resolver) {
    for pack in ["swpc_tex_gui.erf", TextureQuality::High.pack()] {
        let name = format!("texturepacks/{pack}");
        match base.layers.iter().find(|layer| layer.name == name) {
            Some(layer) => bevy::log::info!(
                target: "installs",
                game = game.key(),
                "texture pack {name} holds {} files",
                layer.resources.len()
            ),
            None => bevy::log::warn!(
                target: "installs",
                game = game.key(),
                "texture pack {name} is missing or does not open, so the textures in it are drawn as missing"
            ),
        }
    }
    let archive = |source: &str| {
        [".erf", ".rim", ".mod", ".key"]
            .iter()
            .any(|ext| source.to_ascii_lowercase().ends_with(ext))
    };
    for problem in base.problems.iter().filter(|p| archive(&p.source)) {
        bevy::log::warn!(
            target: "installs",
            game = game.key(),
            "{} was not read: {}",
            problem.source,
            problem.problem
        );
    }
}

/// Formats the leading bytes of a file for parse-failure logs (at most 16
/// bytes, ASCII-escaped so control characters and non-ASCII bytes stay readable).
fn bytes_head(bytes: &[u8]) -> String {
    if bytes.is_empty() {
        return "<empty>".into();
    }
    let prefix = &bytes[..bytes.len().min(16)];
    let mut out = String::with_capacity(prefix.len() + 4);
    out.push('"');
    for &b in prefix {
        for ch in std::ascii::escape_default(b) {
            out.push(ch as char);
        }
    }
    out.push('"');
    if bytes.len() > prefix.len() {
        out.push_str("...");
    }
    out
}

/// Validates a story file's bytes read from `source`: a `2DA` must parse with
/// `TwoDa::parse`, and a `JRL` must parse with `Gff::parse`. Returns the parsed
/// `TwoDa` when `restype` is `TWO_DA`, `Ok(None)` for other valid types, or a
/// human-readable diagnostic describing the read or parse failure.
pub fn check_story_file(
    file: &str,
    restype: fmt_odyssey::ResType,
    source: &str,
    read: std::io::Result<Vec<u8>>,
) -> Result<Option<fmt_odyssey::twoda::TwoDa>, String> {
    use fmt_odyssey::ResType;
    let bytes = read.map_err(|error| format!("{file} from {source} could not be read: {error}"))?;
    match restype {
        ResType::TWO_DA => fmt_odyssey::twoda::TwoDa::parse(&bytes)
            .map(Some)
            .map_err(|error| {
                format!(
                    "{file} from {source} ({} bytes, starts with {}) did not parse: {error}",
                    bytes.len(),
                    bytes_head(&bytes)
                )
            }),
        ResType::JRL => fmt_odyssey::gff::Gff::parse(&bytes)
            .map(|_| None)
            .map_err(|error| {
                format!(
                    "{file} from {source} ({} bytes, starts with {}) did not parse: {error}",
                    bytes.len(),
                    bytes_head(&bytes)
                )
            }),
        _ => Ok(None),
    }
}

/// Logs where the story's shared files come from and whether they read and
/// parse: the journal (`global.jrl`), the global catalogue (`globalcat.2da`),
/// `appearance.2da`, `heads.2da`, `baseitems.2da` and the talk table
/// (`dialog.tlk`). A mod's copy of one of them decides what the journal shows,
/// which globals the scripts may set and how creatures are drawn, so a report
/// names the copy that won (the game's own, the override folder's or a
/// Workshop item's), the copies it hides, and any read or parse error.
fn log_story_files(game: Game, base: &Resolver) {
    use fmt_odyssey::ResType;
    let mut parsed_appearance: Option<(&str, fmt_odyssey::twoda::TwoDa)> = None;
    for (file, name, restype) in [
        ("global.jrl", "global", ResType::JRL),
        ("globalcat.2da", "globalcat", ResType::TWO_DA),
        ("appearance.2da", "appearance", ResType::TWO_DA),
        ("heads.2da", "heads", ResType::TWO_DA),
        ("baseitems.2da", "baseitems", ResType::TWO_DA),
    ] {
        let Some(found) = base.find(name, restype) else {
            bevy::log::warn!(target: "installs", game = game.key(), "{file}: the install has none");
            continue;
        };
        let hidden: Vec<&str> = found
            .shadowed
            .iter()
            .map(|(layer, _)| layer.name.as_str())
            .collect();
        let source = &found.layer.name;
        bevy::log::info!(
            target: "installs",
            game = game.key(),
            "{file} is read from {source}; it hides {hidden:?}"
        );
        match check_story_file(file, restype, source, found.location.read()) {
            Ok(Some(table)) if name == "appearance" => {
                parsed_appearance = Some((source.as_str(), table));
            }
            Ok(_) => {}
            Err(problem) => {
                bevy::log::warn!(target: "installs", game = game.key(), "{problem}");
            }
        }
    }
    if let Some((source, table)) = parsed_appearance.as_ref() {
        warn_wrong_game_appearance(game, base, source, table);
    }
    match base.talk.path() {
        Some(path) if path.is_file() => {
            bevy::log::info!(
                target: "installs",
                game = game.key(),
                "dialog.tlk is read from {}",
                path.display()
            );
        }
        Some(path) => {
            bevy::log::warn!(
                target: "installs",
                game = game.key(),
                "dialog.tlk from {} is missing",
                path.display()
            );
        }
        None => {
            bevy::log::warn!(target: "installs", game = game.key(), "dialog.tlk: the install has none");
        }
    }
}

/// Checks whether a KOTOR 1 install has a KOTOR 2 (`TSL`) `appearance.2da`
/// sitting in an override/mod layer (e.g. a TSL companion mod installed into
/// K1's `Override/`), which replaces K1 NPC rows such as 455 (Kebla Yurt) with
/// missing TSL models like `p_kreiabb`.
pub(crate) fn appearance_2da_mismatch(
    game: Game,
    source: &str,
    table: &fmt_odyssey::twoda::TwoDa,
    has_p_kreiabb: bool,
) -> Option<String> {
    if game != Game::Kotor1 || source == "chitin.key" {
        return None;
    }
    let has_tsl_cols = ["modelk", "modelm", "modeln"]
        .iter()
        .any(|col| table.column(col).is_some());
    let row455_kreia = table
        .text(455, "label")
        .is_some_and(|l| l.eq_ignore_ascii_case("Party_NPC_Kreia"))
        || table
            .resref(455, "race")
            .is_some_and(|r| r.eq_ignore_ascii_case("p_kreiabb"));
    if (has_tsl_cols || row455_kreia) && !has_p_kreiabb {
        return Some(format!(
            "appearance.2da from {source} looks like a KOTOR 2 (TSL) table installed into KOTOR 1 \
             (row 455 references missing TSL model p_kreiabb / TSL columns); vanilla K1 NPCs such \
             as Kebla Yurt (row 455) will be invisible until the TSL mod is removed from K1 Override"
        ));
    }
    None
}

fn warn_wrong_game_appearance(
    game: Game,
    base: &Resolver,
    source: &str,
    table: &fmt_odyssey::twoda::TwoDa,
) {
    use fmt_odyssey::ResType;
    if game != Game::Kotor1 {
        return;
    }
    let has_p_kreiabb = base.find("p_kreiabb", ResType::MDL).is_some();
    if let Some(msg) = appearance_2da_mismatch(game, source, table, has_p_kreiabb) {
        bevy::log::warn!(target: "installs", game = game.key(), "{msg}");
    }
}

/// KOTOR 2's Force powers and feats lent to KOTOR 1's `base`
/// (`Resolver::lend`), from KOTOR 2's install, which kjk requires. The
/// profile of KOTOR 2 decides which of its mods count (`Lender`). It logs
/// which rows were added, and why a table got none.
fn lend_kotor2_powers(base: &mut Resolver, lender: &Lender) {
    let tsl = lender.open().and_then(|install| install.resolver(None));
    let lent = tsl.and_then(|tsl| base.lend(&tsl));
    match lent {
        Ok(lent) => {
            bevy::log::info!(
                target: "installs",
                game = "k1",
                "KOTOR 2's Force powers and feats added to KOTOR 1: spells.2da rows {:?}, feat.2da rows {:?}",
                lent.rows(),
                lent.feat_rows()
            );
            for why in &lent.refused {
                bevy::log::warn!(target: "installs", game = "k1", "{why}");
            }
        }
        Err(why) => bevy::log::warn!(
            target: "installs",
            game = "k1",
            "KOTOR 2's Force powers and feats are not added to KOTOR 1: {why}"
        ),
    }
}

impl Install {
    /// Its fingerprint from the cache alone (no file is hashed): `None`
    /// when a file changed since it was last hashed, asked again next time
    /// (a host or a joining player hashes it before it plans).
    pub fn fingerprint(&self) -> Option<&Fingerprint> {
        if let Some(print) = self.fingerprint.get() {
            return Some(print);
        }
        let cache = crate::fingerprint_cache(self.game);
        let print = vfs::fingerprint::fingerprint_cached(self.game, &self.index, &cache).ok()??;
        Some(self.fingerprint.get_or_init(|| print))
    }

    /// The world data for local collision/template/patcher caches
    /// (`Fingerprint::world`), with what KOTOR 2 lends KOTOR 1's data
    /// (`WorldData::with_lent`) and any active virtual profile mod layers.
    pub fn world(&self, print: &Fingerprint) -> vfs::fingerprint::WorldData {
        let lent = self.base().ok().and_then(Resolver::lent_digest);
        let wasm: Vec<(String, [u8; 32])> = self
            .wasm_mods
            .iter()
            .map(|wasm| (wasm.id.clone(), wasm.digest))
            .collect();
        print
            .world()
            .with_lent(lent)
            .with_profile(self.full_profile_digest())
            .with_wasm_mods(&wasm)
    }

    /// Simulation-only world data for multiplayer join handshakes
    /// (`Fingerprint::sim_world`), excluding presentation-only override files
    /// and client-only mods while still catching additive-TXI overrides and
    /// all sim-affecting profile layers.
    pub fn sim_world(&self, print: &Fingerprint) -> vfs::fingerprint::WorldData {
        let lent = self.base().ok().and_then(Resolver::lent_digest);
        let wasm: Vec<(String, [u8; 32])> = self
            .wasm_mods
            .iter()
            .map(|wasm| (wasm.id.clone(), wasm.digest))
            .collect();
        let combined_diffs = if self.mod_txi_impact.txi_flags.is_empty()
            && self.mod_txi_impact.tpc_flags.is_empty()
        {
            print.additive_txi_diffs.clone()
        } else {
            let mut merged_txi = print.override_txi_flags.clone();
            merged_txi.extend(
                self.mod_txi_impact
                    .txi_flags
                    .iter()
                    .map(|(k, &v)| (k.clone(), v)),
            );
            let mut merged_tpc = print.override_tpc_flags.clone();
            merged_tpc.extend(
                self.mod_txi_impact
                    .tpc_flags
                    .iter()
                    .map(|(k, &v)| (k.clone(), v)),
            );
            let stock = match self.base.get().and_then(|(res, _)| res.as_ref().ok()) {
                Some(resolver) => vfs::resolver::StockTxiLookup::from_resolver(resolver),
                None => vfs::resolver::StockTxiLookup::from_index(self.game, &self.index),
            };
            vfs::resolver::diff_additive_txi(&merged_txi, &merged_tpc, Some(&stock))
        };
        print
            .sim_world_with_additive_diffs(&combined_diffs)
            .with_lent(lent)
            .with_profile(self.sim_profile_digest)
            .with_wasm_mods(&wasm)
    }

    /// Active client-only mod IDs in this profile (lobby metadata / duel policy).
    pub fn client_only_mods(&self) -> &[String] {
        &self.client_only_mods
    }

    /// The active `ProfileMount`, if opened with a profile.
    pub fn profile_mount(&self) -> Option<&ProfileMount> {
        self.profile_mount.as_ref()
    }

    /// The loaded profile this install was opened with, if any.
    pub fn loaded_profile(&self) -> Option<&crate::profile::LoadedProfile> {
        self.loaded.as_ref()
    }

    /// The sim-only profile digest computed for this install, used by
    /// multiplayer join checks and replay headers.
    pub fn sim_profile_digest(&self) -> Option<[u8; 32]> {
        self.sim_profile_digest
    }

    /// Alias for [`Self::sim_profile_digest`].
    pub fn profile_digest(&self) -> Option<[u8; 32]> {
        self.sim_profile_digest
    }

    /// Full content digest of every active profile layer (`ModFolder`,
    /// materialized `TslPatch`, `Override`/`Workshop` toggles, full `RecordDB`,
    /// rules, powers, styles, WASM, inputs, and components), computed lazily
    /// for local caches (`Install::world` and `Install::fast_world_digest`).
    pub fn full_profile_digest(&self) -> Option<[u8; 32]> {
        *self.full_profile_digest.get_or_init(|| {
            let edition = (self.loaded.as_ref()).map_or(0, |loaded| loaded.rules.edition());
            self.full_profile_digest_at_edition(edition)
        })
    }

    /// [`Self::full_profile_digest`] as it would be if the rule book's
    /// edition were `edition`. Every rule edit changes the edition, so the
    /// golden tests compare their full digests at the fixed edition they
    /// were recorded at, and check this at the real edition against
    /// [`Self::full_profile_digest`].
    #[doc(hidden)]
    pub fn full_profile_digest_at_edition(&self, edition: u64) -> Option<[u8; 32]> {
        // A profile that loads only the game, such as the mod manager's
        // Default profile, has no digest, as no profile has none.
        let mount = self
            .profile_mount
            .as_ref()
            .filter(|mount| !mount.is_stock_equivalent())?;
        let overlay_digest = mount.content_digest().ok().flatten();
        let rec_digest = self.record_db.as_deref().map(record::RecordDB::digest);
        let has_powers = !self.power_shapes.is_empty();
        let has_styles = !self.saber_styles.is_empty();
        let has_wasm = !self.wasm_mods.is_empty();
        let interop_digest = self.interop.digest(&with_modules(&self.wasm_mods));
        let has_inputs = self
            .loaded
            .as_ref()
            .is_some_and(|loaded| !loaded.inputs.entries.is_empty());
        let has_components = self
            .loaded
            .as_ref()
            .is_some_and(|loaded| !loaded.components.is_empty());
        let has_rules = self
            .loaded
            .as_ref()
            .is_some_and(|loaded| loaded.applied_rule_count > 0);
        let maps_sim = self.level_data.maps_sim_digest();
        let maps_visual = self.level_data.maps_visual_digest();
        if overlay_digest.is_none()
            && rec_digest.is_none()
            && !has_powers
            && !has_styles
            && !has_wasm
            && interop_digest.is_none()
            && !has_inputs
            && !has_components
            && !has_rules
            && self.level_data.areas_sim_digest().is_none()
            && maps_sim.is_none()
            && maps_visual.is_none()
        {
            return None;
        }
        let mut hasher = blake3::Hasher::new();
        hasher.update(b"kjk-profile-full-v1\n");
        hasher.update(&mount.profile.digest());
        if let Some(base_digest) = overlay_digest {
            hasher.update(b"overlay\n");
            hasher.update(&base_digest);
        }
        if let Some(loaded) = &self.loaded {
            hasher.update(b"rules\n");
            hasher.update(&edition.to_le_bytes());
            for (id, key, number) in loaded.rules.mods.iter() {
                hasher.update(format!("{id}.{key}={}\n", number.to_bits()).as_bytes());
            }
            if has_inputs {
                hasher.update(b"inputs\n");
                hasher.update(&loaded.inputs.digest());
            }
            if has_components {
                hasher.update(b"components\n");
                hasher.update(&crate::mod_hooks::components_digest(&loaded.components));
            }
            if let Some(settings) = crate::mod_hooks::settings_digest(&loaded.mod_settings) {
                hasher.update(b"settings\n");
                hasher.update(&settings);
            }
        }
        if has_powers {
            hasher.update(b"powers\n");
            hasher.update(&record::power_shapes_digest(&self.power_shapes));
        }
        if has_styles {
            hasher.update(b"styles\n");
            hasher.update(&record::saber_styles_digest(&self.saber_styles));
        }
        if has_wasm {
            hasher.update(b"wasm_meta\n");
            hasher.update(&crate::mod_hooks::wasm_meta_digest(&self.wasm_mods));
        }
        if let Some(digest) = interop_digest {
            hasher.update(b"interop\n");
            hasher.update(&digest);
        }
        if let Some(rec_digest) = rec_digest {
            hasher.update(b"record_db\n");
            hasher.update(&rec_digest);
        }
        if let Some(areas_sim) = self.level_data.areas_sim_digest() {
            hasher.update(b"areas_sim\n");
            hasher.update(&areas_sim);
        }
        if let Some(maps_sim) = maps_sim {
            hasher.update(b"maps_sim\n");
            hasher.update(&maps_sim);
        }
        if let Some(maps_visual) = maps_visual {
            hasher.update(b"maps_visual\n");
            hasher.update(&maps_visual);
        }
        Some(*hasher.finalize().as_bytes())
    }

    /// The mods of the profile the install was opened with, as its levels
    /// carry them (`sim::Level::with_mods`): `None` without a profile, or
    /// with one that changes nothing (`ProfileMount::content_digest`). The
    /// first call that succeeds loads the profile's WASM mods
    /// (`mod_hooks::hooks_of`), with the rows their `[wasm].rows` name read
    /// from the install's merged tables, and later calls return the same
    /// mods. A call that fails keeps nothing, so the next call loads again.
    pub fn mods(&self) -> Result<Option<Arc<dyn sim::hooks::ModHooks>>, String> {
        if let Some(mods) = self.mods.get() {
            return Ok(mods.clone());
        }
        let loaded_mods = match (&self.loaded, self.sim_profile_digest) {
            (Some(loaded), Some(digest)) => {
                let base = match self.wasm_mods.is_empty() {
                    true => None,
                    false => Some(self.base()?),
                };
                let rows = |table: &str, label: &str| {
                    let table = base?.two_da(table)?;
                    u16::try_from(table.find("label", label)?).ok()
                };
                let mods = crate::mod_hooks::hooks_of_full_with_mirrors(
                    &loaded.rules,
                    &self.wasm_mods,
                    &rows,
                    digest,
                    &loaded.inputs,
                    &loaded.components,
                    &loaded.mirrors,
                )?
                .with_state_metadata(loaded.kv_specs.clone(), loaded.mod_records.clone())
                .with_mod_settings(loaded.mod_settings.clone())
                .with_interop(self.interop.clone())?;
                Some(Arc::new(mods) as Arc<dyn sim::hooks::ModHooks>)
            }
            _ => None,
        };
        // Two threads that load at once both succeed, and both keep the
        // first one's mods.
        Ok(self.mods.get_or_init(|| loaded_mods).clone())
    }

    /// The mods of the profile that change the simulation, as `kjk-server` compares them. `None`
    /// without such mods.
    pub fn same_mods(&self) -> Result<Option<record::SameMods>, String> {
        let Some(loaded) = &self.loaded else {
            return Ok(None);
        };
        let (solved, indices) = (&loaded.solved_mods, &loaded.sim_mod_indices);
        record::SameMods::of(solved, indices, &loaded.sources)
    }

    /// The profile's WASM mods, in load order.
    pub fn wasm_mods(&self) -> &[crate::mod_hooks::WasmMod] {
        &self.wasm_mods
    }

    /// Merged Studio level data (`areas/`, `maps/`, `lighting/`, `bakes/`,
    /// `ja/cuts/`) loaded for this install.
    pub fn level_data(&self) -> &Arc<crate::level_data::LevelData> {
        &self.level_data
    }

    /// The same for a world with flights. The crates of the program put more into the areas there,
    /// such as the airlocks at the ports of the stations (`record::SpaceAreas`).
    pub fn level_data_in_space(&self) -> &Arc<crate::level_data::LevelData> {
        self.level_data_in_space.get_or_init(|| {
            let areas = engine().registry::<record::SpaceAreas>();
            let mut own = areas.into_iter().flat_map(|areas| areas.of(self.game));
            match own.next() {
                Some(first) => {
                    let own = std::iter::once(first).chain(own);
                    Arc::new(self.level_data.with_first(OF_PROGRAM, own))
                }
                None => Arc::clone(&self.level_data),
            }
        })
    }

    /// Lazy [`map_build::MapProvider`] serving this install's recipe maps, if
    /// the profile defines any `maps/<module>.toml`.
    pub fn map_provider(&self) -> Option<&Arc<map_build::MapProvider>> {
        self.level_data.map_provider()
    }

    /// Whether this install was opened with a virtual profile mount.
    pub fn is_profiled(&self) -> bool {
        self.profile_mount.is_some()
    }

    /// World digest for local disk caching (`area_cache`, collision bakes,
    /// templates) when `fingerprint()` is unavailable or a profile is active.
    /// Covers base install and `override/` metadata plus the full content
    /// digest of every active profile layer (including `ModFolder`,
    /// materialized `TslPatch`, and `Override`/`Workshop` toggles).
    pub fn fast_world_digest(&self) -> Option<[u8; 32]> {
        let mut world = vfs::fingerprint::fast_world_digest(self.game, &self.index).ok()?;
        let lent = self.base().ok().and_then(Resolver::lent_digest);
        // A profile that loads what no profile loads (such as the `Default`
        // profile) keeps the digest of an unprofiled install, so its caches
        // are shared with runs without a profile.
        let profiled = (self.profile_mount.as_ref()).filter(|mount| !mount.is_stock_equivalent());
        if lent.is_some() || profiled.is_some() {
            let mut hasher = blake3::Hasher::new();
            hasher.update(&world);
            if let Some(lent) = lent {
                hasher.update(&lent);
            }
            if let Some(mount) = profiled {
                hasher.update(b"kjk-profile-v2");
                hasher.update(&mount.profile.digest());
                hasher.update(&[
                    u8::from(mount.profile.uses_override()),
                    u8::from(mount.profile.uses_workshop()),
                ]);
                for (layer_name, dir) in mount.overlay_dirs() {
                    let index = mount.folder_index(dir).ok()?;
                    hasher.update(&(layer_name.len() as u64).to_le_bytes());
                    hasher.update(layer_name.as_bytes());
                    for (rel, path, size, modified) in index.iter_with_meta() {
                        let (size, modified) = match modified {
                            Some(modified) => (size, modified),
                            None => {
                                let meta = std::fs::metadata(path).ok()?;
                                let modified = meta
                                    .modified()
                                    .ok()?
                                    .duration_since(std::time::UNIX_EPOCH)
                                    .map_or(0, |since| since.as_nanos());
                                (meta.len(), modified)
                            }
                        };
                        hasher.update(&(rel.len() as u64).to_le_bytes());
                        hasher.update(rel.as_bytes());
                        hasher.update(&size.to_le_bytes());
                        hasher.update(&modified.to_le_bytes());
                    }
                }
            }
            world = *hasher.finalize().as_bytes();
        }
        if let Some(profile) = self.full_profile_digest() {
            let mut hasher = blake3::Hasher::new();
            hasher.update(&world);
            hasher.update(vfs::fingerprint::PROFILE_GROUP.as_bytes());
            hasher.update(&profile);
            world = *hasher.finalize().as_bytes();
        }
        Some(world)
    }

    /// The resolver without a module, opened once.
    pub fn base(&self) -> Result<&Resolver, String> {
        self.opened_base().0.as_ref().map_err(Clone::clone)
    }

    /// Returns the enabled loose `ModFolder` directories mounted in this
    /// install's profile, in load order, for Studio's live asset watcher.
    pub fn mod_folder_paths(&self) -> Vec<(String, PathBuf)> {
        let Some(mount) = &self.profile_mount else {
            return Vec::new();
        };
        mount
            .overlay_dirs()
            .map(|(name, path)| (name.to_string(), path.to_path_buf()))
            .collect()
    }

    /// Fast incremental hot-reload of this install's active `ModFolder` layers
    /// onto an existing [`Resolver`]: reuses all stock archive `Arc<Layer>`s
    /// (zero `chitin.key`/BIF/ERF re-parsing) and re-indexes only the enabled
    /// loose mod folders.
    pub fn remount_resolver(
        &self,
        current: &Resolver,
        restack_tables: bool,
    ) -> Result<Resolver, String> {
        let Some((mount, _)) = self.fresh_mount()? else {
            return Ok(current.clone());
        };
        current
            .remount_mod_folders(&mount, restack_tables)
            .map_err(|error| error.to_string())
    }

    /// This install's mount with the models and pictures of its mod folders
    /// converted again, and those that failed. A file that did not change
    /// comes from the store.
    fn fresh_mount(&self) -> Result<Option<(ProfileMount, Vec<AssetFailure>)>, String> {
        let Some(mut mount) = self.profile_mount.clone() else {
            return Ok(None);
        };
        let failures = match &self.asset_store {
            Some(store) => convert_mod_assets(self.game, &mut mount, store)?,
            None => Vec::new(),
        };
        Ok(Some((mount, failures)))
    }

    /// Re-mounts the profile's loose `ModFolder` layers into a fresh [`Install`]
    /// reusing this install's base [`DirIndex`] (zero game-install rescan) and
    /// clearing the cached `base` resolver so `Rows`, `Rulebook`, and
    /// `mod_txi_impact` rebuild cleanly when requested.
    pub fn remount_mods(&self) -> Result<Install, String> {
        let (profile_mount, asset_failures) = match self.fresh_mount()? {
            Some((mount, failures)) => (Some(mount), failures),
            None => (None, Vec::new()),
        };
        let pre_base = match self.base.get() {
            Some((Ok(existing), _)) => match &profile_mount {
                Some(mount) => Some(
                    existing
                        .remount_mod_folders(mount, true)
                        .map_err(|error| error.to_string())?,
                ),
                None => Some(existing.clone()),
            },
            _ => None,
        };
        let mod_txi_impact = match &profile_mount {
            Some(mount) => {
                let stock = match pre_base.as_ref() {
                    Some(resolver) => vfs::resolver::StockTxiLookup::from_resolver(resolver),
                    None => vfs::resolver::StockTxiLookup::from_index(self.game, &self.index),
                };
                mount
                    .sim_content_digest_with_stock(&BTreeMap::new(), Some(&stock))
                    .map_err(|error| error.to_string())?
                    .1
            }
            None => vfs::profile::OverlayTxiImpact::default(),
        };
        Ok(Install {
            game: self.game,
            index: Arc::clone(&self.index),
            index_ms: self.index_ms,
            notes: self.notes.clone(),
            patch_errors: self.patch_errors.clone(),
            patch_failures: self.patch_failures.clone(),
            asset_failures,
            asset_store: self.asset_store.clone(),
            profile_mount,
            sim_profile_digest: self.sim_profile_digest,
            full_profile_digest: OnceLock::new(),
            mod_txi_impact,
            client_only_mods: self.client_only_mods.clone(),
            record_db: self.record_db.clone(),
            content: RwLock::new(self.content()),
            plugins: self.plugins.clone(),
            power_shapes: self.power_shapes.clone(),
            saber_styles: self.saber_styles.clone(),
            loaded: self.loaded.clone(),
            wasm_mods: self.wasm_mods.clone(),
            interop: self.interop.clone(),
            level_data: Arc::clone(&self.level_data),
            level_data_in_space: self.level_data_in_space.clone(),
            mods: OnceLock::new(),
            purity: self.purity.clone(),
            fingerprint: OnceLock::new(),
            pre_base: Mutex::new(pre_base),
            base: OnceLock::new(),
            lender: self.lender.clone(),
        })
    }

    /// Milliseconds the base resolver took to open, once it has.
    pub fn base_ms(&self) -> Option<f64> {
        self.base.get().map(|(_, ms)| *ms)
    }

    fn opened_base(&self) -> &(Result<Resolver, String>, f64) {
        self.base.get_or_init(|| {
            let started = Instant::now();
            self.log_purity_warning();
            let mut base = match self.pre_base.lock().ok().and_then(|mut guard| guard.take()) {
                Some(resolver) => Ok(resolver),
                None => match &self.profile_mount {
                    Some(mount) => Resolver::base_with_profile(
                        self.game,
                        &self.index,
                        TextureQuality::High,
                        mount,
                    ),
                    None => Resolver::base(self.game, &self.index, TextureQuality::High),
                }
                .map_err(|error| error.to_string()),
            };
            if let Ok(base) = &mut base {
                if let Some(provider) = self.level_data.map_provider() {
                    *base =
                        base.with_provider(Arc::clone(provider) as Arc<dyn vfs::ResourceProvider>);
                }
                if let Some(layer) = self
                    .record_db
                    .as_deref()
                    .and_then(record::RecordDB::global_layer)
                {
                    *base = base.with_layer(layer);
                }
                let lines: Vec<_> = self
                    .record_db
                    .iter()
                    .flat_map(|db| db.talk_lines())
                    .map(record::TalkLine::entry)
                    .collect();
                if !lines.is_empty() {
                    base.talk = base.talk.adding(lines.into());
                }
                base.power_shapes = self.power_shapes.clone();
                base.saber_styles = self.saber_styles.clone();
                base.mod_names = Arc::new(vfs::resolver::ModNames {
                    creatures: (self.interop.campaign.creatures().into_iter())
                        .chain(self.vehicles().ridden())
                        .collect(),
                    scripts: self.vehicles().scripts(),
                    animations: self.animations(),
                });
                log_streams(self.game, &self.notes, base);
                if let Some(lender) = &self.lender {
                    lend_kotor2_powers(base, lender);
                }
            }
            (base, started.elapsed().as_secs_f64() * 1000.0)
        })
    }

    /// The base resolver with `module`'s archives on top (the base itself
    /// without one).
    pub fn resolver(&self, module: Option<&str>) -> Result<Resolver, String> {
        let base = self.base()?;
        match module {
            Some(module) => {
                let mut res = base
                    .with_module(&self.index, module)
                    .map_err(|error| error.to_string())?;
                if let Some(layer) = self
                    .record_db
                    .as_deref()
                    .and_then(|db| db.module_layer(module))
                {
                    res = res.with_layer(layer);
                }
                Ok(self.with_animations(res))
            }
            None => Ok(self.with_animations(base.clone())),
        }
    }

    /// The files that the place `name` is drawn with. A module has its own files. Open space, the
    /// room of a ship and a port that a mod made are no modules, so they have the files that all
    /// modules share.
    pub fn resolver_of_place(&self, name: &str) -> Result<Resolver, String> {
        let is_module = self.base()?.has_module(&self.index, name);
        self.resolver(is_module.then_some(name))
    }

    /// `resolver` with the animations as they are now (`reload_vehicles`).
    fn with_animations(&self, mut resolver: Resolver) -> Resolver {
        let animations = self.animations();
        if !Arc::ptr_eq(&resolver.mod_names.animations, &animations) {
            resolver.mod_names = Arc::new(vfs::resolver::ModNames {
                animations,
                ..(*resolver.mod_names).clone()
            });
        }
        resolver
    }

    /// Purity status captured when staging this install (`Unknown` without a manifest).
    pub fn purity(&self) -> InstallPurity {
        self.purity.clone()
    }

    /// Diagnostics for any `tsl_patch` layers that failed or panicked while
    /// opening this profile and were skipped so the game can still start.
    pub fn patch_failures(&self) -> &[PatchFailure] {
        &self.patch_failures
    }

    pub fn patch_errors(&self) -> &[String] {
        &self.patch_errors
    }

    /// The models and pictures of the profile's mods that kjk could not
    /// convert when it opened this profile.
    pub fn asset_failures(&self) -> &[AssetFailure] {
        &self.asset_failures
    }

    /// The vehicles of kjk with what the active profile's mods change and add.
    pub fn vehicles(&self) -> Arc<vehicle_api::VehicleCatalog> {
        self.content().vehicles
    }

    /// The star systems of kjk with what the active profile's mods change and add.
    pub fn universe(&self) -> Arc<space_api::UniverseCatalog> {
        self.content().universe
    }

    /// The factions of the games with what the active profile's mods change and add.
    pub fn factions(&self) -> Arc<faction_api::FactionCatalog> {
        self.content().factions
    }

    /// The animations that the active profile's mods add to characters.
    pub fn animations(&self) -> Arc<kjk_anim::AnimCatalog> {
        self.content().animations
    }

    fn content(&self) -> Content {
        let content = self.content.read();
        content.unwrap_or_else(PoisonError::into_inner).clone()
    }

    /// Reads the records of vehicles, their parts, star systems, factions and animations from the
    /// files of the profile's mods again. The levels that are made from now on have the new
    /// ones. It gives the number of vehicles, or every wrong record with its mod
    /// and its file. In that case the old ones stay.
    ///
    /// The digests of the profile stay as they were when the game started. Two
    /// players could thus have the same digest and different vehicles, so only a
    /// game played alone may call this.
    pub fn reload_vehicles(&self) -> Result<usize, String> {
        let records = self.content_records()?;
        let fresh = catalogue(&records, &self.plugins)?;
        let count = fresh.vehicles.vehicles().count();
        *(self.content.write()).unwrap_or_else(PoisonError::into_inner) = fresh;
        Ok(count)
    }

    /// The vehicles of kjk and of the active profile's mods with the changes in `patch`, which is
    /// the text of a file of records. A stage that shows something special needs it.
    pub fn vehicles_with(&self, patch: &str) -> Result<Arc<vehicle_api::VehicleCatalog>, String> {
        let owner = crate::space_arena::OWNER;
        let patches = record::parse_record_toml(patch, owner)?;
        let records = self
            .content_records()?
            .with(&[(owner.to_string(), patches)])?;
        let vehicles = content_catalog::vehicles(&records, &self.plugins.vehicles);
        (vehicles.map(Arc::new)).map_err(|problems| record::list_problems(&problems))
    }

    /// The records of vehicles, their parts and star systems, with those of the profile's mods.
    fn content_records(&self) -> Result<record::ContentRecords, String> {
        let own = own_records(self.game)?;
        match &self.loaded {
            Some(loaded) => {
                let (mods, sources) = (&loaded.solved_mods, &loaded.sources);
                record::content_again(mods, sources, self.record_db.as_deref(), own)
            }
            None => Ok(own),
        }
    }

    /// The port `name` of a server without game files, from the records of the game and of the
    /// profile's mods (`server_port`).
    pub fn port(
        &self,
        name: &str,
        anims: Arc<sim::motion::AnimTable>,
    ) -> Result<sim::Level, String> {
        let home = crate::space_arena::Home::in_stars(&self.universe());
        let content = self.port_content(&home)?;
        server_port::port_of(content, name, anims).map_err(|why| why.to_string())
    }

    /// The ports of the planets in the world of the space stage. Their star systems have the
    /// stage as an area of its station.
    pub fn stage_ports(
        &self,
        anims: Arc<sim::motion::AnimTable>,
    ) -> Result<server_port::Ports, String> {
        let home = crate::space_arena::Home::in_stars(&self.universe());
        server_port::Ports::new(self.port_content(&home)?, anims)
    }

    fn port_content<'a>(
        &'a self,
        home: &'a crate::space_arena::Home,
    ) -> Result<server_port::Content<'a>, String> {
        Ok(server_port::Content {
            game: self.game,
            records: self.content_records()?,
            vehicles: &self.plugins.vehicles,
            space: &self.plugins.space,
            area: Some(home.area()),
        })
    }

    /// Merged Tier-1 [`record::RecordDB`] attached via the active profile, if any.
    pub fn record_db(&self) -> Option<&record::RecordDB> {
        self.record_db.as_deref()
    }

    /// Materialized virtual overlay directories attached via the active profile
    /// (such as cached `LayerKind::TslPatch` outputs).
    pub fn materialized_overlays(&self) -> &[(String, PathBuf)] {
        self.profile_mount
            .as_ref()
            .map_or(&[], |mount| mount.materialized_overlays.as_slice())
    }

    /// `dialog.tlk`, read once for every resolver of the install.
    pub fn talk(&self) -> Option<Arc<Tlk>> {
        self.base().ok()?.talk.get()
    }
}

impl Install {
    fn log_purity_warning(&self) {
        if let InstallPurity::Dirty { modified, extra } = &self.purity {
            bevy::log::warn!(
                target: "installs",
                game = self.game.key(),
                "base install has {} modified and {} extra file(s) on disk; virtual staging leaves those untouched",
                modified.len(),
                extra.len()
            );
        }
    }
}
