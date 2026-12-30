//! The combat mode of a mod manager's profile (`combat_mode` in the profile
//! file). While the profile of a game has one, it takes the place of
//! `game.combat_mode` in `settings.json`, and the options that change the
//! combat mode write the profile file (`settings::Settings::follow`). A
//! profile without the key changes nothing: kjk reads and writes
//! `settings.json` as it does without a profile.

use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::thread::JoinHandle;

use bevy::prelude::*;
use mod_manager::{Caller, ModCommand, Request, Service, Target, access};
use sim::combat::saber::SaberRules;
use ui::screens::combat_options::CombatChoice;
use vfs::Game;
use vfs::profile::Profile;

use crate::session_flow::RunContext;
use crate::settings::{ActiveModInputs, DuelOptions, Settings};
use crate::ui_view::Ui;

/// The combat mode that a profile chooses.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProfileMode {
    /// The mode, as `game.combat_mode` stores it: `ja`, `advanced` or the ID
    /// of a mod.
    pub mode: String,
    /// The profile file that a new choice is saved in. Without one, a new
    /// choice lasts for this run.
    pub file: Option<PathBuf>,
}

impl ProfileMode {
    /// The mode of `profile`, when it has one.
    pub fn of(profile: &Profile) -> Option<ProfileMode> {
        let mode = profile.foundation.chosen_mode()?.to_string();
        Some(ProfileMode { mode, file: None })
    }

    /// The saber rules of the mode. A mod's mode has none, so its session
    /// plays by the saber rules of `settings.json`.
    pub fn rules(&self) -> Option<SaberRules> {
        CombatChoice::parse(&self.mode)?
            .saber_rules()
            .and_then(SaberRules::named)
    }
}

/// The thread that saves the last choice of a combat mode.
static SAVING: Mutex<Option<JoinHandle<()>>> = Mutex::new(None);

fn saving() -> MutexGuard<'static, Option<JoinHandle<()>>> {
    SAVING.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Saves `mode` as the combat mode of the profile file `file`. A thread
/// writes it, because the mod manager checks the whole profile for each
/// change, and the player can change the mode in a fight. The choices are
/// saved in the order that the player made them.
pub(crate) fn save(file: PathBuf, mode: String) {
    let mut saving = saving();
    let earlier = saving.take();
    *saving = Some(std::thread::spawn(move || {
        if let Some(earlier) = earlier {
            let _ = earlier.join();
        }
        if let Err(why) = write(&file, &mode) {
            warn!(target: "settings", file = %file.display(), %why, "the combat mode was not saved");
        }
    }));
}

/// Waits until every combat mode that the player chose is saved.
pub fn finish_saves() {
    let last = saving().take();
    if let Some(last) = last {
        let _ = last.join();
    }
}

/// Writes `mode` into the profile file `file`. A profile of the mod manager
/// changes through the mod service, so the change has an entry in the
/// history and the player can undo it. Any other file, such as one that
/// `--profile` names, is written here.
fn write(file: &Path, mode: &str) -> Result<(), String> {
    let managed = crate::profile::manager_paths()
        .and_then(|paths| Some((crate::profile::managed_slug(&paths, file)?, paths)));
    let Some((slug, paths)) = managed else {
        let mut profile = Profile::from_file(file)?;
        profile.foundation.combat_mode = Some(mode.to_string());
        return mod_manager::fsio::write_atomic(file, profile.to_toml().as_bytes())
            .map_err(|error| error.to_string());
    };
    // The player presses a key in the game, which needs no terminal.
    let here = !access::in_ai_tool(|name| std::env::var(name).ok());
    let request = Request {
        commands: vec![ModCommand::CombatMode {
            mode: Some(mode.to_string()),
        }],
        target: Target {
            profile: Some(slug),
            game: None,
        },
        actor: Some(access::PERSON.to_string()),
        caller: Caller::of_actor_in(access::PERSON, here),
        ..Request::default()
    };
    Service::new(paths)
        .apply(&request, &mut |_| {})
        .map(drop)
        .map_err(|error| error.to_string())
}

/// Makes the settings follow the profile that a session of `game` plays.
/// The profile's combat mode is read from its file again, because the
/// player can change it in the launcher while kjk runs. A game that is not
/// known plays the one active profile, if only one game has one.
pub(crate) fn follow_profile(
    In(game): In<Option<Game>>,
    context: Option<Res<RunContext>>,
    settings: Option<ResMut<Settings>>,
    duel: Option<ResMut<DuelOptions>>,
    ui: Option<ResMut<Ui>>,
    inputs: Option<Res<ActiveModInputs>>,
) {
    let (Some(context), Some(mut settings)) = (context, settings) else {
        return;
    };
    if !settings.follow(context.profile_mode(game)) {
        return;
    }
    if let Some(mut duel) = duel {
        duel.set_if_neq(settings.duel());
    }
    if let Some(mut ui) = ui {
        let none = session::mod_hooks::ModInputs::default();
        settings.shown_with_mods(&mut ui, inputs.as_deref().map_or(&none, |inputs| &inputs.0));
    }
}

/// At the menu, makes the settings and the Combat Mode page follow the
/// profile of the game that the menu shows. An open co-op lobby shows its
/// own game's profile instead. A session follows its profile when it starts
/// (`session_flow::install`).
pub(crate) fn follow_menu(
    (ui, context): (Option<ResMut<Ui>>, Res<RunContext>),
    lobby: Option<Res<crate::lobby_host::LobbyHost>>,
    playing: Option<Res<crate::sim_host::PresentedSnapshot>>,
    mut shown: Local<Option<Option<Game>>>,
    mut commands: Commands,
) {
    let Some(mut ui) = ui else {
        return;
    };
    if playing.is_some() {
        *shown = None;
        return;
    }
    let game = lobby.map(|lobby| lobby.game()).or(ui.vm.session.campaign);
    if *shown == Some(game) {
        return;
    }
    // The page has the options of the first game already (`ui_view`), and
    // after a session those of the session's game.
    if shown.replace(game).is_some() {
        let profile = context.loaded_profile(game);
        ui.vm.combat = crate::combat_modes::combat_options_here(
            profile.as_deref(),
            &ui.combat_modes,
            &crate::discover(),
        );
    }
    commands.run_system_cached_with(follow_profile, game);
}
