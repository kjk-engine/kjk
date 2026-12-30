//! The game's screens' assets (its GUI), opened on a thread while the
//! program starts, skinned for the campaign being played and switched when
//! the player changes campaign.

use bevy::prelude::*;
use std::sync::{Mutex, OnceLock, PoisonError};
use std::thread::JoinHandle;
use ui::assets::GuiAssets;

/// The game's screens' assets being opened on a thread (`open_screens`).
static SCREENS: Mutex<Option<JoinHandle<Result<GuiAssets, String>>>> = Mutex::new(None);

/// The game whose main menu the program opens (`kjk --game`).
static CHOSEN: OnceLock<vfs::Game> = OnceLock::new();

/// The program opens the main menu of `campaign`, and not that of the game
/// played last.
pub fn choose(campaign: vfs::Game) {
    let _ = CHOSEN.set(campaign);
}

/// The game that [`choose`] set.
pub fn chosen() -> Option<vfs::Game> {
    CHOSEN.get().copied()
}

/// The game whose main menu opens first: the chosen one, or else the game
/// played last. `None` when no game was chosen or played.
pub fn first_campaign() -> Option<vfs::Game> {
    chosen().or_else(crate::menu_figure::newest_campaign)
}

/// Starts opening the screens' assets of `campaign` (the game the run plays:
/// its tables, talk table and items; on the install the run shares,
/// `installs`) on a thread, so they open while a run loads.
pub fn open_screens(campaign: vfs::Game) {
    let opening = std::thread::spawn(move || campaign_screens(campaign));
    *SCREENS.lock().unwrap_or_else(PoisonError::into_inner) = Some(opening);
}

fn spawn_default_screens() -> JoinHandle<Result<GuiAssets, String>> {
    std::thread::spawn(move || {
        let first = first_campaign().unwrap_or(vfs::Game::Kotor1);
        let other = match first {
            vfs::Game::Kotor2 => vfs::Game::Kotor1,
            _ => vfs::Game::Kotor2,
        };
        campaign_screens(first).or_else(|_| campaign_screens(other))
    })
}

/// Starts opening the default campaign's screens' assets (the game of
/// [`first_campaign`], else KOTOR 1, falling back to KOTOR 2) on a background thread so
/// desktop launches warm them during startup.
pub fn open_screens_default() {
    let mut guard = SCREENS.lock().unwrap_or_else(PoisonError::into_inner);
    if guard.is_none() {
        *guard = Some(spawn_default_screens());
    }
}

/// Returns either an already-finished `GuiAssets` result (`Ok`) or the
/// in-flight background `JoinHandle` (`Err`) for non-blocking windowed startup.
pub fn take_or_start_screens()
-> Result<Result<GuiAssets, String>, JoinHandle<Result<GuiAssets, String>>> {
    let handle = SCREENS
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .take()
        .unwrap_or_else(spawn_default_screens);
    if handle.is_finished() {
        Ok(handle
            .join()
            .unwrap_or_else(|_| Err("the game's screens thread panicked".into())))
    } else {
        Err(handle)
    }
}

/// The screens' assets: those `open_screens` started, else opened now.
pub fn screen_assets() -> Result<GuiAssets, String> {
    let opening = SCREENS
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .take()
        .unwrap_or_else(spawn_default_screens);
    opening
        .join()
        .unwrap_or_else(|_| Err("the game's screens thread panicked".into()))
}

/// Finds the installs of this machine ([`crate::discover`]). The tests find
/// installs of their own.
pub type Discover<'a> = &'a dyn Fn() -> vfs::Discovery;

/// The screens moved to `campaign`'s data: the menu's New Game of it, a
/// session of it. What character creation chose from is read again. The
/// profile that `campaign` plays now goes with it (`installs::played`). When
/// that profile does not open, the screens read the game without a profile,
/// as they do at the start of the program (`campaign_screens`). An install
/// that does not open leaves the screens as they are.
pub fn set_campaign(ui: &mut crate::ui_view::Ui, campaign: vfs::Game) {
    set_campaign_of(ui, &crate::discover, campaign);
}

/// [`set_campaign`] with the installs that `discover` finds.
pub fn set_campaign_of(ui: &mut crate::ui_view::Ui, discover: Discover<'_>, campaign: vfs::Game) {
    let profile = crate::installs::played(campaign);
    let mut moved = move_screens(ui, discover, campaign, profile.as_deref());
    if let (Err(why), Some(_)) = (&moved, &profile) {
        warn!(target: "ui", campaign = campaign.key(), %why, "the screens leave the profile out");
        moved = move_screens(ui, discover, campaign, None);
    }
    log_stay(campaign, moved);
}

/// Like [`set_campaign`], with `profile` instead of the profile that
/// `campaign` plays now. Without a profile the screens read the game alone.
/// They stay as they are when `profile` does not open.
pub fn set_campaign_with_profile(
    ui: &mut crate::ui_view::Ui,
    campaign: vfs::Game,
    profile: Option<&crate::profile::LoadedProfile>,
) {
    let moved = move_screens(ui, &crate::discover, campaign, profile);
    log_stay(campaign, moved);
}

/// Writes in the log why the screens did not move to `campaign`.
fn log_stay(campaign: vfs::Game, moved: Result<(), String>) {
    if let Err(why) = moved {
        warn!(target: "ui", campaign = campaign.key(), %why, "the screens stay");
    }
}

/// Moves the screens to `campaign`'s data with `profile`, and KOTOR 2's skin
/// with it. When a file of either does not open, the screens stay as they
/// are. Without a profile before and after the move, the screens keep their
/// cached textures and fonts (`GuiAssets::set_campaign`).
fn move_screens(
    ui: &mut crate::ui_view::Ui,
    discover: Discover<'_>,
    campaign: vfs::Game,
    profile: Option<&crate::profile::LoadedProfile>,
) -> Result<(), String> {
    let Some(assets) = ui.assets.as_mut() else {
        return Ok(());
    };
    let without_profile = profile.is_none() && !assets.has_active_profile();
    if without_profile && assets.game == campaign {
        ui.vm.session.campaign = Some(campaign);
        return Ok(());
    }
    let discovery = discover();
    if without_profile {
        let install = crate::installs::open(&discovery, campaign)?;
        let base = install.base()?.clone();
        assets.set_campaign(campaign, install.index.clone(), base);
    } else {
        mount_profile(assets, &discovery, campaign, profile)?;
    }
    info!(target: "ui", campaign = campaign.key(), "the screens read its data");
    ui.stack.palette = ui::paint::Palette::of_tokens(assets.tokens(), campaign);
    ui.vm.chargen = None;
    ui.vm.session.campaign = Some(campaign);
    ui.vm.combat = crate::combat_modes::combat_options_here(profile, &ui.combat_modes, &discovery);
    Ok(())
}

/// Moves `assets` to `campaign`'s data with `profile`, and KOTOR 2's skin
/// with it. When a file of either does not open, `assets` stays as it is.
fn mount_profile(
    assets: &mut GuiAssets,
    discovery: &vfs::Discovery,
    campaign: vfs::Game,
    profile: Option<&crate::profile::LoadedProfile>,
) -> Result<(), String> {
    let install = match profile.filter(|loaded| loaded.profile.game == campaign) {
        Some(loaded) => crate::installs::open_with_profile(discovery, campaign, loaded, None),
        None => crate::installs::open(discovery, campaign),
    }?;
    let base = install.base()?.clone();
    let skin = skin_resolver_with_profile(discovery, profile, &base.overlay_dirs)?;
    let (index, digest) = (install.index.clone(), install.profile_digest());
    assets.set_profile(campaign, index, base, Some(skin), digest);
    set_replacers(assets, profile);
    Ok(())
}

/// Tells `assets` which mods of `profile` replace each of the game's screens.
fn set_replacers(assets: &mut GuiAssets, profile: Option<&crate::profile::LoadedProfile>) {
    for surface in ui::assets::Surface::ALL {
        let replacers: Vec<String> = profile
            .into_iter()
            .flat_map(|loaded| loaded.solved_mods.iter())
            .filter(|m| m.manifest.replaces.iter().any(|r| r == surface.as_str()))
            .map(|m| m.manifest.id.clone())
            .collect();
        assets.set_surface_replacers(surface, &replacers);
    }
}

/// Explicit profile reload entry point for the currently active campaign.
pub fn reload_profile(
    ui: &mut crate::ui_view::Ui,
    profile: Option<&crate::profile::LoadedProfile>,
) {
    let Some(campaign) = ui.assets.as_ref().map(|a| a.game) else {
        return;
    };
    set_campaign_with_profile(ui, campaign, profile);
}

/// Opens KOTOR 2's skin resolver with any active profile overlays mounted so
/// `Source::Skin` layouts and textures resolve mod assets in both K1 and TSL.
/// In a KOTOR 1 campaign, only the mods' UI files, UI art, and fonts are
/// layered onto KOTOR 2's base resolver so a K1 mod's `dialog.tlk` or other
/// non-UI files never replace KOTOR 2 skin data.
fn skin_resolver_with_profile(
    discovery: &vfs::Discovery,
    profile: Option<&crate::profile::LoadedProfile>,
    campaign_overlays: &[(String, std::sync::Arc<vfs::DirIndex>)],
) -> Result<vfs::resolver::Resolver, String> {
    let base = match profile {
        Some(loaded) if loaded.profile.game == vfs::Game::Kotor2 => {
            crate::installs::open_with_profile(discovery, vfs::Game::Kotor2, loaded, None)
                .and_then(|install| install.base().cloned())
        }
        Some(loaded) => {
            let tsl = crate::installs::open(discovery, vfs::Game::Kotor2)?;
            let tsl_base = tsl.base()?;
            if !campaign_overlays.is_empty() {
                Ok(tsl_base.with_ui_overlays(campaign_overlays))
            } else {
                let campaign = crate::installs::open_with_profile(
                    discovery,
                    loaded.profile.game,
                    loaded,
                    None,
                )?;
                let campaign_base = campaign.base()?;
                Ok(tsl_base.with_ui_overlays(&campaign_base.overlay_dirs))
            }
        }
        None => crate::installs::open(discovery, vfs::Game::Kotor2)
            .and_then(|install| install.base().cloned()),
    }
    .map_err(|error| format!("the screens are KOTOR 2's, which is required: {error}"))?;
    Ok(base)
}

/// The screens' assets on `campaign`'s shared install (its index, base
/// resolver and talk table: the menu's is KOTOR 1's), skinned (`skinned`),
/// with the profile that `campaign` plays now. A profile that does not open
/// leaves the game's own screens.
fn campaign_screens(campaign: vfs::Game) -> Result<GuiAssets, String> {
    let discovery = crate::discover();
    let install = crate::installs::open(&discovery, campaign)?;
    let base = install.base()?.clone();
    let mut assets = skinned(
        GuiAssets::with(install.game, install.index.clone(), base),
        &discovery,
    )?;
    if let Some(profile) = crate::installs::played(campaign)
        && let Err(why) = mount_profile(&mut assets, &discovery, campaign, Some(&profile))
    {
        warn!(target: "ui", campaign = campaign.key(), %why, "the screens leave the profile out");
    }
    Ok(assets)
}

/// The campaign's screens in KOTOR 2's layouts and art: KOTOR 2 is
/// required.
pub fn skinned(assets: GuiAssets, discovery: &vfs::Discovery) -> Result<GuiAssets, String> {
    skinned_with_profile(assets, discovery, None)
}

/// Like [`skinned`], mounting any active profile onto KOTOR 2's skin resolver.
pub fn skinned_with_profile(
    mut assets: GuiAssets,
    discovery: &vfs::Discovery,
    profile: Option<&crate::profile::LoadedProfile>,
) -> Result<GuiAssets, String> {
    let overlays = assets.resolver().overlay_dirs.clone();
    let base = skin_resolver_with_profile(discovery, profile, &overlays)?;
    set_replacers(&mut assets, profile);
    Ok(assets.with_skin(vfs::Game::Kotor2, base))
}

/// Before a player's game first touches the saves with a new release, the
/// whole saves' folder kept in `save-backups` beside it
/// (`saves::backup_on_new_version`); not for saves elsewhere (`KJK_SAVES`).
pub fn back_saves_up() -> Result<(), String> {
    if std::env::var_os("KJK_SAVES").is_some() {
        return Ok(());
    }
    let (Some(root), Some(folder)) = (crate::save_view::folder(), crate::settings::folder()) else {
        return Ok(());
    };
    let backups = folder.join(saves::safety::BACKUPS);
    let stamp = crate::build_stamp();
    let made = saves::backup_on_new_version(&root, &backups, stamp.version, stamp.git_sha)?;
    if let Some(made) = made {
        eprintln!("the saves were kept in {}", made.display());
    }
    Ok(())
}

/// The games' facts into the manifest the run wrote.
pub fn add_games(path: &std::path::Path, games: serde_json::Value) {
    add_to_manifest(path, "games", games);
}

/// How long the run lasted, in seconds, into the manifest the run wrote
/// (`elapsed`). The mod manager reads it to tell a run that ended soon after
/// a change to the mods (plan section 8.6).
pub fn add_elapsed(path: &std::path::Path, seconds: u64) {
    add_to_manifest(path, "elapsed", seconds.into());
}

/// Sets `key` to `value` in the manifest the run wrote.
fn add_to_manifest(path: &std::path::Path, key: &str, value: serde_json::Value) {
    let Some(mut manifest) = std::fs::read(path)
        .ok()
        .and_then(|bytes| serde_json::from_slice::<serde_json::Value>(&bytes).ok())
    else {
        return;
    };
    manifest[key] = value;
    let text = serde_json::to_string_pretty(&manifest).expect("json values serialize");
    if let Err(error) = mod_manager::fsio::write_atomic(path, text.as_bytes()) {
        eprintln!("cannot write {}: {error}", path.display());
    }
}
