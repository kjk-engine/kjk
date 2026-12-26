//! Sessions the menu starts, inside the running app: a session intent
//! from the screens (`ui_view::UiIntents`) is prepared on a thread of its
//! own (the stage loaded; for a host, the port bound; for a joining
//! player, the host's answer first) while KOTOR's loading screen shows
//! what is happening. Once ready it is installed into the world the play
//! plugins wait in (they were added dormant): the scene and its camera,
//! the sim's host, the views, the HUD. A failure goes back to the main
//! menu with why.
//!
//! `kjk play`, `host` and `join` take the same way from their first frame
//! (`launch`), the only way a session comes in: its
//! session loads on a thread while the window already shows the loading
//! screen, its script waits until the session is in (`console::Hold`), and
//! a failure ends the run with why.

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, Sender, TryRecvError, channel};

use bevy::app::MainScheduleOrder;
use bevy::ecs::schedule::ScheduleLabel;
use bevy::prelude::*;
use ui::intent::{Intent, SessionIntent};
use ui::vm::SessionView;

use crate::play;
use crate::ui_view::{Ui, UiIntents};

/// A game left for the main menu: the program starts again, on it.
static TO_MENU: AtomicBool = AtomicBool::new(false);
/// The save this run loads at once (`kjk --load`).
static LOAD_AT_START: Mutex<Option<String>> = Mutex::new(None);
/// This run is a game left for the main menu (no logos before it).
static CAME_BACK: AtomicBool = AtomicBool::new(false);
/// What the main menu says on opening: why the game left for it
/// (`back_to_menu_saying`), carried across the restart (`--notice`).
static NOTICE: Mutex<Option<String>> = Mutex::new(None);

/// Active `--profile` and `--bake` options carried from `game_render::runtime::RunOptions`
/// into the app for sessions launched from the main menu, `--load`, or a co-op lobby.
#[derive(Resource, Clone, Default)]
pub struct RunContext {
    pub profile: Option<(
        std::path::PathBuf,
        std::sync::Arc<crate::profile::LoadedProfile>,
    )>,
    /// The mod manager's active profiles, at most one per game, that load
    /// more than the game alone. They are played when `profile` is `None`.
    pub active: Vec<(
        std::path::PathBuf,
        std::sync::Arc<crate::profile::LoadedProfile>,
    )>,
    pub bake: Option<std::path::PathBuf>,
    pub combat_modes: sim::CombatModeRegistry,
}

impl RunContext {
    /// The profile that a session of `game` plays, with its file: the
    /// `--profile` flag's, or else the game's active profile. When the game
    /// is not known, it is the one active profile, if only one game has one.
    fn profile_of(
        &self,
        game: Option<vfs::Game>,
    ) -> Option<&(
        std::path::PathBuf,
        std::sync::Arc<crate::profile::LoadedProfile>,
    )> {
        match (&self.profile, game, self.active.as_slice()) {
            (Some(explicit), ..) => Some(explicit),
            (None, Some(game), active) => {
                (active.iter()).find(|(_, loaded)| loaded.profile.game == game)
            }
            (None, None, [only]) => Some(only),
            (None, None, _) => None,
        }
    }

    /// The profile that a session of `game` plays, or that the one active
    /// profile is when the game is not known.
    pub fn loaded_profile(
        &self,
        game: Option<vfs::Game>,
    ) -> Option<std::sync::Arc<crate::profile::LoadedProfile>> {
        self.profile_of(game)
            .map(|(_, loaded)| std::sync::Arc::clone(loaded))
    }

    /// The combat mode that the profile of `game` chooses now. It is read
    /// from the profile's file, or from the loaded profile when kjk cannot
    /// read the file.
    pub fn profile_mode(
        &self,
        game: Option<vfs::Game>,
    ) -> Option<crate::profile_mode::ProfileMode> {
        let (file, loaded) = self.profile_of(game)?;
        crate::profile_mode::finish_saves();
        let now = vfs::profile::Profile::from_file(file).ok();
        let mode = crate::profile_mode::ProfileMode::of(now.as_ref().unwrap_or(&loaded.profile))?;
        Some(crate::profile_mode::ProfileMode {
            file: Some(file.clone()),
            ..mode
        })
    }

    /// The profile file that a session of `game` plays, with the profile's
    /// name: the `--profile` flag's file, or else the game's active profile.
    /// A game whose active profile loads only the game has none here.
    pub fn profile_file(&self, game: vfs::Game) -> Option<(&std::path::Path, String)> {
        let (path, loaded) = self.profile_of(Some(game))?;
        Some((path.as_path(), loaded.profile.name.clone()))
    }

    /// The game of a session in `module`: the `--profile` flag's game, or
    /// else the game whose install has the module. A module that only a
    /// mod adds belongs to the game of the one active profile, if only one
    /// game has one.
    pub fn game_of_module(&self, discovery: &vfs::Discovery, module: &str) -> Option<vfs::Game> {
        if let Some((_, loaded)) = &self.profile {
            return Some(loaded.profile.game);
        }
        crate::installs::base_game_of_module(discovery, module).or_else(|| {
            match self.active.as_slice() {
                [(_, only)] => Some(only.profile.game),
                _ => None,
            }
        })
    }

    /// The game of a save: the game that the save records, or else the
    /// game of its module.
    pub fn game_of_save(
        &self,
        discovery: &vfs::Discovery,
        game: Option<&str>,
        module: &str,
    ) -> Option<vfs::Game> {
        game.and_then(vfs::Game::from_key)
            .or_else(|| self.game_of_module(discovery, module))
    }

    /// The profiles that the run started with: the `--profile` flag's, or
    /// else each game's active profile. The main menu plays them. A join may
    /// play each of them, and the host's game decides which one plays.
    pub fn profiles(&self) -> Vec<std::sync::Arc<crate::profile::LoadedProfile>> {
        match &self.profile {
            Some((_, loaded)) => vec![std::sync::Arc::clone(loaded)],
            None => (self.active.iter())
                .map(|(_, loaded)| std::sync::Arc::clone(loaded))
                .collect(),
        }
    }
}

fn take(slot: &Mutex<Option<String>>) -> Option<String> {
    slot.lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .take()
}

fn put(slot: &Mutex<Option<String>>, id: String) {
    *slot
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(id);
}

/// Whether the run ended to go back to the main menu.
pub fn to_menu() -> bool {
    TO_MENU.load(Ordering::Acquire)
}

/// The run's menu loads the save `id` at once, as if it was picked there.
pub fn load_at_start(id: String) {
    put(&LOAD_AT_START, id);
}

/// The run is a game left for the main menu (`kjk --back-to-menu`).
pub fn came_back() {
    CAME_BACK.store(true, Ordering::Release);
}

/// The game leaves for the main menu, which says `notice` once there: a
/// session that ended under the player (the host quit, or refused this
/// machine's world) says why, rather than leaving the last frame up.
pub fn back_to_menu_saying(notice: String) {
    put(&NOTICE, notice);
    TO_MENU.store(true, Ordering::Release);
}

/// The run's main menu says `notice` on opening (`kjk --notice`).
pub fn notice_at_start(notice: String) {
    put(&NOTICE, notice);
}

/// What the main menu has to say on opening, once.
pub fn take_notice() -> Option<String> {
    take(&NOTICE)
}

/// The run opens on a save or comes back from a game: the logos only open
/// the program's first menu.
pub fn skips_logos() -> bool {
    CAME_BACK.load(Ordering::Acquire)
        || LOAD_AT_START
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .is_some()
}

/// The command-line arguments passed when restarting into the main menu.
pub fn restart_into_menu_args(
    notice: Option<&str>,
    profile: Option<&std::path::Path>,
    bake: Option<&std::path::Path>,
) -> Vec<std::ffi::OsString> {
    let mut args = vec![std::ffi::OsString::from("--back-to-menu")];
    if let Some(profile) = profile {
        args.push(std::ffi::OsString::from("--profile"));
        args.push(profile.as_os_str().to_os_string());
    }
    if let Some(bake) = bake {
        args.push(std::ffi::OsString::from("--bake"));
        args.push(bake.as_os_str().to_os_string());
    }
    if let Some(notice) = notice {
        args.push(std::ffi::OsString::from("--notice"));
        args.push(std::ffi::OsString::from(notice));
    }
    args
}

/// This program again, on its main menu, in place of this process (on
/// Windows, beside it as this one ends), keeping `profile` and `bake` when given.
pub fn restart_into_menu(
    profile: Option<&std::path::Path>,
    bake: Option<&std::path::Path>,
) -> std::io::Error {
    let program = match std::env::current_exe() {
        Ok(program) => program,
        Err(error) => return error,
    };
    let mut command = std::process::Command::new(program);
    let notice = take_notice();
    command.args(restart_into_menu_args(notice.as_deref(), profile, bake));
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt as _;
        command.exec()
    }
    #[cfg(not(unix))]
    {
        match command.spawn() {
            Ok(_) => std::process::exit(0),
            Err(error) => error,
        }
    }
}

/// The module a new game of `campaign` starts in (none: K1's, as before
/// the menu asked).
fn new_game(campaign: Option<vfs::Game>) -> &'static str {
    ui::intent::new_game_module(campaign.unwrap_or(vfs::Game::Kotor1))
}

/// What a preparing thread sends.
pub(crate) enum Progress {
    Status(String),
    /// The character a save was made with.
    Made(ui::intent::CharacterDesc),
    /// The initial time played (in seconds) for the session being prepared:
    /// `Some(0)` for a new game, `meta.played` for a save, `None` when unknown.
    Played(Option<u64>),
    /// The save `id` cannot be loaded exactly (`why`) and has a story: the
    /// menu asks `prompt` (`saves::restore_prompt`) when the load fails.
    Offer {
        id: String,
        prompt: String,
        why: String,
    },
    Ready(Box<Result<play::Loaded, String>>),
    /// The host's co-op lobby is open: its screen shows, and the world
    /// loads when the host starts the game (`lobby_host`).
    Lobby(Box<crate::lobby_host::LobbyHost>),
}

/// Monotonic counter incremented every time a session returns to the main
/// menu in-process. Systems with session-scoped `Local<T>` state compare
/// against this counter to reset cleanly when a new session starts.
#[derive(Resource, Default, Clone, Copy, Debug, PartialEq, Eq)]
pub struct SessionGen(pub u64);

/// The schedule in which [`SessionFlowPlugin`] installs a prepared session
/// and tears a session down for an in-process return to the main menu. It
/// runs after `PostUpdate` and before `Last`.
///
/// Installing a session replaces the menu's camera with the scene camera,
/// and returning to the menu despawns the scene camera. Both happen in
/// exclusive systems. Many `Last` systems (temporal, ambient occlusion,
/// screen-space reflections, volumetrics, rain splashes, prepasses) queue
/// commands on the cameras, and a `Last` system set has no order against
/// them. When an exclusive system despawned a camera between such a queue
/// and its `ApplyDeferred`, the queued command met a despawned entity and
/// Bevy's default error handler panicked. In this schedule the commands of
/// `Update` and `PostUpdate` have already been applied, and no `Last`
/// system has queued any yet.
#[derive(ScheduleLabel, Debug, Clone, PartialEq, Eq, Hash)]
pub struct SessionTransition;

/// The system set in [`SessionTransition`] in which [`SessionFlowPlugin`]
/// finishes session installs and executes in-process return-to-menu
/// teardown. HUD plugins add their own teardown systems to
/// [`SessionTransition`] `.after(SessionLifecycle)`, so they run in the
/// same frame and before any `Last` system.
#[derive(SystemSet, Debug, Clone, PartialEq, Eq, Hash)]
pub struct SessionLifecycle;

/// The session being prepared, when one is; `launch` when it is the run's
/// own (`kjk play`'s), whose failure ends the run.
#[derive(Resource, Default)]
pub(crate) struct Flow {
    job: Option<Mutex<Receiver<Progress>>>,
    launch: bool,
    /// True when the process was started directly into a session via CLI
    /// (`kjk play`, `kjk host`, `kjk join`). Those runs have no menu to
    /// return to, so `ToMenu` exits the process as before.
    launched_session: bool,
    /// The session being prepared loads a save or restores a save's story
    /// (`sim_host::FromSave` once it is in).
    from_save: bool,
    /// Pending initial time played reported by the preparing thread, committed
    /// only when the session succeeds (`None` means keep current `Played`,
    /// e.g. across `Warp`).
    pending_played: Option<Option<u64>>,
    /// A save's story offered (`story_restore`), its question the
    /// session's error until the box closes.
    asking: bool,
    /// Pending in-process return to the main menu, with an optional message to
    /// display once back on the menu. Executed in `Last` after any commands
    /// queued during `Update` (such as `menu_figure::note_won`) have applied.
    return_to_menu: Option<Option<String>>,
    /// Number of sessions torn down in this process, used to archive per-session
    /// files under `RunFolder/session-NNN/`.
    session_count: u32,
}

impl Flow {
    /// Whether this process can tear down the active session and return to the
    /// main menu in-process rather than exiting.
    pub(crate) fn can_return_to_menu(&self) -> bool {
        !self.launched_session
    }

    /// Queues an in-process return to the main menu at the end of this frame.
    pub(crate) fn request_return_to_menu(&mut self, notice: Option<String>) {
        if self.return_to_menu.is_none() {
            self.return_to_menu = Some(notice);
        }
    }
}

/// A run's own session, loading while its window shows the loading screen
/// (`launch`), of its module when known.
pub struct Launch {
    receiver: Receiver<Progress>,
    module: Option<String>,
}

/// Where the launch's loading thread sends its session.
pub struct Launching(Sender<Progress>);

impl Launching {
    pub fn ready(self, result: Result<play::Loaded, String>) {
        let _ = self.0.send(Progress::Ready(Box::new(result)));
    }
}

/// A launch into `module`, when known: the loading thread's end, and the
/// flow's.
pub fn launch(module: Option<&str>) -> (Launching, Launch) {
    let (sender, receiver) = channel();
    let launch = Launch {
        receiver,
        module: module.map(str::to_string),
    };
    (Launching(sender), launch)
}

#[derive(Default)]
pub struct SessionFlowPlugin {
    launch: Mutex<Option<Launch>>,
}

impl SessionFlowPlugin {
    /// The flow, installing `launch` once it is loaded.
    pub fn launching(launch: Launch) -> SessionFlowPlugin {
        SessionFlowPlugin {
            launch: Mutex::new(Some(launch)),
        }
    }
}

impl Plugin for SessionFlowPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<Flow>()
            .init_resource::<SessionGen>()
            .init_resource::<RunContext>()
            .add_systems(
                Update,
                (
                    crate::profile_mode::follow_menu,
                    crate::lobby_host::frame,
                    crate::lobby_guest::frame,
                    start,
                )
                    .chain()
                    .after(crate::ui_view::Stepped)
                    .after(crate::save_view::Acted),
            )
            .add_systems(Startup, |mut ui: ResMut<Ui>| {
                let discovery = crate::discover();
                ui.vm.campaigns = crate::installs::campaigns(&discovery);
            });
        app.add_systems(Update, sandbox_modules.after(crate::ui_view::Stepped));
        add_session_transition(app);
        if let Some(id) = take(&LOAD_AT_START) {
            app.add_systems(Startup, move |mut intents: ResMut<UiIntents>| {
                intents.0.push(Intent::Session(SessionIntent::Solo {
                    save: Some(id.clone()),
                    character: None,
                    campaign: None,
                }));
            });
        }
        let launch = self
            .launch
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .take();
        if let Some(Launch { receiver, module }) = launch {
            app.insert_resource(crate::pipelines::WarmupModule(module.clone()))
                .insert_resource(Flow {
                    job: Some(Mutex::new(receiver)),
                    launch: true,
                    launched_session: true,
                    ..Flow::default()
                })
            .insert_resource(console::Hold(true))
            .add_systems(Startup, move |mut ui: ResMut<Ui>| {
                show_loading(&mut ui, module.as_ref().map(|module| format!("load_{module}")));
            })
            // The pre-warm runs after the screen's camera is made, which it
            // draws into.
            .insert_resource(crate::pipelines::PrewarmAtLaunch);
        } else {
            // Desktop launch into splash / main menu: wait until the main menu
            // has shown (so we never delay `hold_menu`), then silently prewarm
            // the last-played (or new-game) module's pipelines in the
            // background while the player is in the menu.
            app.insert_resource(crate::pipelines::WarmupModule(menu_prewarm_module()))
                .insert_resource(crate::pipelines::PrewarmInMenu)
                .configure_sets(
                    Update,
                    crate::pipelines::Prewarm
                        .run_if(|headless: Res<crate::scene::Headless>| !headless.0)
                        .run_if(|scenes: Option<Res<crate::gui_scene::GuiScenes>>| {
                            scenes.is_some_and(|scenes| scenes.menu_shown())
                        })
                        .run_if(
                            |flow: Res<Flow>,
                             warmup: Option<Res<crate::pipelines::WarmingUp>>,
                             switch: Option<Res<crate::ui_view::CampaignSwitch>>| {
                                flow.job.is_none()
                                    && warmup.is_none()
                                    && !switch.is_some_and(|switch| switch.busy())
                            },
                        ),
                );
        }
    }
}

/// Module whose remembered pipeline pairs should be prewarmed during the
/// desktop splash / main menu: the last played module if recorded, else the
/// default new-game module.
fn menu_prewarm_module() -> Option<String> {
    if let Some(root) = crate::save_view::folder()
        && let Ok(Some(played)) = saves::read_played(&root)
        && !played.module.is_empty()
    {
        return Some(played.module);
    }
    Some(new_game(None).to_string())
}

/// The loading screen alone, with `image`.
fn show_loading(ui: &mut Ui, image: Option<String>) {
    ui.vm.session = SessionView {
        image,
        version: std::mem::take(&mut ui.vm.session.version),
        campaign: ui.vm.session.campaign,
        ..SessionView::default()
    };
    ui.stack.clear();
    ui.stack.open("loading", &ui.vm);
}

/// `kjk play`'s options on `stage`, the new game's module, alone. The
/// session plays `game`'s profile.
fn solo_options<'a>(
    stage: &'a str,
    game: Option<vfs::Game>,
    context: &RunContext,
) -> Result<play::Options<'a>, String> {
    Ok(play::Options {
        aim: None,
        stage,
        arrive: None,
        bodies: play::bodies("", "")?,
        moves: None,
        camera: None,
        quirks: false,
        trace: None,
        hostile: &[],
        allies: &[],
        seats: 1,
        sheet: sim::combat::Sheet::dev_soldier(),
        guests: sim::Guests::Avatars,
        sim_blades: false,
        replay: None,
        seat: 0,
        globals: &[],
        quests: &[],
        scripts: &[],
        followers: &[],
        gold: None,
        xp: None,
        items: &[],
        equip: &[],
        talk: None,
        at: None,
        party: &[],
        save: None,
        inexact: None,
        story: None,
        made: None,
        profile: context.loaded_profile(game),
        bake: context.bake.clone(),
        combat_modes: context.combat_modes.clone(),
        force_stand_in: false,
    })
}

/// Prepares `intent` on a thread of its own; what it does goes to
/// `sender`, then the session (or why not). A `player`'s game keeps the
/// seat tokens of the hosts it joins (`seat_tokens`).
fn prepare(intent: SessionIntent, player: bool, context: RunContext) -> Receiver<Progress> {
    let (sender, receiver) = channel();
    // The options may have changed on the menu since the program started.
    if !matches!(intent, SessionIntent::Join { .. }) {
        crate::settings::fix_session_collision();
    }
    std::thread::spawn(move || {
        let discovery = crate::discover();
        let status = |text: String| {
            let _ = sender.send(Progress::Status(text));
        };
        let conditions = crate::netem_conditions(None);
        // A save's world, read here, with the mods it was saved with and its
        // game; the character it was made with goes to the flow
        // (`character::Made`).
        type Read = Option<(sim::Save, Vec<saves::SavedModMeta>, Option<vfs::Game>)>;
        let read = |id: Option<String>| -> Result<Read, String> {
            let Some(id) = id else {
                return Ok(None);
            };
            let (save, meta) = crate::save_view::read(&id)?;
            let origin =
                crate::save_view::folder().and_then(|root| saves::copies::origin(&root, &id));
            status(match origin {
                Some(copy) => format!(
                    "Loading {}, a copy from {} (build {})",
                    meta.name, copy.from, copy.build
                ),
                None => format!("Loading {}", meta.name),
            });
            if let Some(made) = meta.character {
                let _ = sender.send(Progress::Made(made));
            }
            let _ = sender.send(Progress::Played(meta.played));
            let game = context.game_of_save(&discovery, meta.game.as_deref(), &meta.module);
            Ok(Some((save, meta.mods, game)))
        };
        // A save that does not decode, or whose world cannot be made
        // exactly (`sim::Save::world`), offered its story when it has one.
        let offer = |id: &str, why: &str| {
            let root = crate::save_view::folder();
            if let Some(prompt) = root.and_then(|root| saves::restore_prompt(&root, id)) {
                let _ = sender.send(Progress::Offer {
                    id: id.to_string(),
                    prompt,
                    why: why.to_string(),
                });
            }
        };
        let result = match intent {
            SessionIntent::Solo {
                save,
                character,
                campaign,
            } => {
                let id = save.clone().unwrap_or_else(String::new);
                let inexact = |why: &str| offer(&id, why);
                read(save)
                    .inspect_err(|why| inexact(why))
                    .and_then(|loaded_save| {
                        // A new game plays its campaign's profile, and a save
                        // plays the profile of its own game.
                        let (save, save_mods, game) = match loaded_save {
                            Some((save, mods, game)) => (Some(save), mods, game),
                            None => (
                                None,
                                Vec::new(),
                                Some(campaign.unwrap_or(vfs::Game::Kotor1)),
                            ),
                        };
                        let stage = new_game(campaign);
                        let globals = if save.is_none() {
                            let _ = sender.send(Progress::Played(Some(0)));
                            status(format!("Loading {stage}"));
                            crate::menu_figure::new_game_globals(campaign)
                        } else {
                            Vec::new()
                        };
                        let options = play::Options {
                            save: save.as_ref(),
                            inexact: Some(&inexact),
                            made: character.as_ref().map(crate::persona::Made::Desc),
                            globals: &globals,
                            ..solo_options(stage, game, &context)?
                        };
                        let saved = save.is_some();
                        play::load(&discovery, &options).map_err(|why| {
                            if saved {
                                mod_gone_for(why, true, &save_mods, options.profile.as_deref())
                            } else {
                                why
                            }
                        })
                    })
            }
            SessionIntent::Restore { save: id } => {
                restore(&id, &status, &sender).and_then(|story| {
                    let game = vfs::Game::from_key(&story.game);
                    let options = play::Options {
                        story: Some(&story),
                        ..solo_options(new_game(None), game, &context)?
                    };
                    play::load(&discovery, &options)
                })
            }
            // The menu's host opens the co-op lobby (`lobby_host`); the
            // world loads when the host starts the game.
            SessionIntent::Host {
                save,
                port,
                character,
                campaign,
                ..
            } => {
                if let Some(id) = &save {
                    status(format!("Loading {id}"));
                }
                let (save_mods, save_played) = match save.as_deref() {
                    Some(id) => match crate::save_view::read(id).ok() {
                        Some((_, meta)) => (meta.mods, meta.played),
                        None => (Vec::new(), None),
                    },
                    None => (Vec::new(), Some(0)),
                };
                let _ = sender.send(Progress::Played(save_played));
                let saved = save.is_some();
                let mut profile = None;
                let opened = crate::lobby_host::choose(&discovery, save, character, campaign)
                    .and_then(|chosen| {
                        profile = context.loaded_profile(Some(chosen.game));
                        if let Some(made) = &chosen.character {
                            let _ = sender.send(Progress::Made(made.clone()));
                        }
                        crate::lobby_host::open_with_profile(
                            &discovery,
                            chosen,
                            port,
                            profile.as_ref(),
                            &context.combat_modes,
                            true,
                            &status,
                        )
                    });
                match opened {
                    Ok(host) => {
                        let _ = sender.send(Progress::Lobby(Box::new(host)));
                        return;
                    }
                    Err(why) => Err(mod_gone_for(why, saved, &save_mods, profile.as_deref())),
                }
            }
            SessionIntent::Join { address, name } => {
                status(format!("Connecting to {address}"));
                conditions.and_then(|conditions| {
                    crate::join_session(
                        &discovery,
                        crate::JoinSpec {
                            host: &address,
                            name: &name,
                            password: None,
                            conditions,
                            moves: None,
                            sim_blades: false,
                            plan_delay: std::time::Duration::ZERO,
                            trace: None,
                            remember: player,
                            status: &status,
                            profiles: context.profiles(),
                            bake: context.bake.clone(),
                            combat_modes: context.combat_modes.clone(),
                        },
                    )
                })
            }
            SessionIntent::SandboxNew {
                game,
                destination,
                character,
            } => {
                let stage = format!(
                    "{}{}/{destination}",
                    crate::stage::SANDBOX_PREFIX,
                    game.key()
                );
                let label = ui::sandbox::destination_by_id(destination)
                    .map_or(destination, |entry| entry.label);
                status(format!("Loading {label} in Sandbox"));
                solo_options(&stage, Some(game), &context).and_then(|options| {
                    let options = play::Options {
                        made: Some(crate::persona::Made::Desc(&character)),
                        ..options
                    };
                    play::load(&discovery, &options)
                })
            }
            SessionIntent::SandboxSaved {
                resume,
                game,
                destination,
                id,
                from_sandbox,
            } => {
                let stage = format!(
                    "{}{}/{destination}",
                    crate::stage::SANDBOX_PREFIX,
                    game.key()
                );
                status("Loading the saved character".into());
                crate::save_view::sandbox_character(game, &id, from_sandbox, resume).and_then(
                    |(character, meta)| {
                        if let Some(desc) = meta.character {
                            let _ = sender.send(Progress::Made(desc));
                        }
                        if resume && from_sandbox {
                            let _ = sender.send(Progress::Played(meta.played));
                            let options = play::Options {
                                save: Some(&character),
                                ..solo_options(&stage, Some(game), &context)?
                            };
                            return play::load(&discovery, &options);
                        }
                        let options = play::Options {
                            made: Some(crate::persona::Made::Saved(&character)),
                            ..solo_options(&stage, Some(game), &context)?
                        };
                        play::load(&discovery, &options)
                    },
                )
            }
            SessionIntent::SandboxQuickStart(game) => {
                status("Loading Sandbox".into());
                let stage = format!(
                    "{}{}/{}",
                    crate::stage::SANDBOX_PREFIX,
                    game.key(),
                    crate::sandbox::quick_module(game)
                );
                solo_options(&stage, Some(game), &context).and_then(|options| {
                    let options = play::Options {
                        sheet: crate::arena::sheet(),
                        ..options
                    };
                    play::load(&discovery, &options)
                })
            }
            SessionIntent::Warp { module, arrival } => {
                status(format!("Loading {module}"));
                let game = context.game_of_module(&discovery, &module);
                solo_options(&module, game, &context).and_then(|options| {
                    let options = play::Options {
                        arrive: arrival.as_deref(),
                        ..options
                    };
                    play::load(&discovery, &options)
                })
            }
            SessionIntent::ToMenu => Err("not a session".into()),
        };
        let _ = sender.send(Progress::Ready(Box::new(result)));
    });
    receiver
}

type SandboxModuleLists = (
    [std::collections::BTreeSet<String>; 2],
    Option<(vfs::Game, vfs::resolver::Resolver)>,
);

/// Read the installed module names off-thread on the first picker visit.
fn sandbox_modules(
    mut ui: ResMut<Ui>,
    mut pending: Local<Option<Mutex<Receiver<SandboxModuleLists>>>>,
) {
    if let Some(receiving) = pending.as_mut() {
        match receiving
            .get_mut()
            .expect("Sandbox module receiver")
            .try_recv()
        {
            Ok(([k1, tsl], preview)) => {
                if let (Some(assets), Some((owner, resolver))) = (ui.assets.as_mut(), preview) {
                    assets.set_preview_source(owner, resolver);
                }
                ui.vm.sandbox.k1_modules = Some(k1);
                ui.vm.sandbox.tsl_modules = Some(tsl);
                *pending = None;
            }
            Err(TryRecvError::Empty) => {}
            Err(TryRecvError::Disconnected) => {
                warn!("Sandbox module scan ended without a result");
                ui.vm.sandbox.k1_modules = Some(Default::default());
                ui.vm.sandbox.tsl_modules = Some(Default::default());
                ui.vm.feedback.push("Could not load Sandbox areas.".into());
                *pending = None;
            }
        }
        return;
    }
    if !(ui.stack.has("sandbox_destination")
        || ui.stack.has("sandbox_character")
        || ui.stack.has("sandbox_travel")
        || ui.sandbox_scope.is_some())
        || ui.vm.sandbox.k1_modules.is_some()
    {
        return;
    }
    let Some(assets) = ui.assets.as_ref() else {
        return;
    };
    let owner = if assets.game == vfs::Game::Kotor1 {
        vfs::Game::Kotor2
    } else {
        vfs::Game::Kotor1
    };
    let (sender, receiver) = channel();
    *pending = Some(Mutex::new(receiver));
    std::thread::spawn(move || {
        let discovery = crate::discover();
        let names = [vfs::Game::Kotor1, vfs::Game::Kotor2].map(|game| {
            let Some(install) = discovery.get(game) else {
                return std::collections::BTreeSet::new();
            };
            match vfs::DirIndex::of_install(install) {
                Ok(index) => vfs::resolver::Resolver::modules_of_install(&index)
                    .into_iter()
                    .map(|module| module.to_ascii_lowercase())
                    .collect(),
                Err(error) => {
                    warn!(%error, ?game, "Sandbox module scan failed");
                    std::collections::BTreeSet::new()
                }
            }
        });
        let preview = (!names[usize::from(owner == vfs::Game::Kotor2)].is_empty())
            .then(|| {
                crate::installs::open(&discovery, owner)
                    .and_then(|install| install.base().cloned())
                    .map(|resolver| (owner, resolver))
                    .inspect_err(|error| warn!(%error, "Sandbox preview source unavailable"))
                    .ok()
            })
            .flatten();
        let _ = sender.send((names, preview));
    });
}

/// The host's lobby started: the world of `save` (none: a new game of
/// `game`, made as `character`) loads with the lobby's three seats on a
/// thread of its own, its players kept on `net`.
pub(crate) fn host_from_lobby(
    save: Option<sim::Save>,
    character: Option<ui::intent::CharacterDesc>,
    game: vfs::Game,
    port: u16,
    net: crate::solo::OpenNet,
    context: RunContext,
    ja_assets: bool,
) -> Receiver<Progress> {
    let (sender, receiver) = channel();
    std::thread::spawn(move || {
        let discovery = crate::discover();
        let status = |text: String| {
            let _ = sender.send(Progress::Status(text));
        };
        status(ui::strings::LOBBY_LOADING_HOST.to_string());
        let globals = if save.is_none() {
            crate::menu_figure::new_game_globals(Some(game))
        } else {
            Vec::new()
        };
        let result = crate::netem_conditions(None).and_then(|conditions| {
            crate::host_session(
                &discovery,
                crate::HostSpec {
                    stage: new_game(Some(game)),
                    arrive: None,
                    seats: session::lobby::SLOTS as u8,
                    guests: sim::Guests::Companions,
                    address: std::net::SocketAddr::new(
                        std::net::Ipv6Addr::UNSPECIFIED.into(),
                        port,
                    ),
                    sheet: sim::combat::Sheet::dev_soldier(),
                    conditions,
                    moves: None,
                    aim: None,
                    sim_blades: false,
                    save: save.as_ref(),
                    party: crate::ByHandParty {
                        globals: &globals,
                        ..crate::ByHandParty::default()
                    },
                    password: None,
                    made: character.as_ref(),
                    steam: true,
                    relay: false,
                    relay_url: None,
                    status: &status,
                    lobby: Some(net),
                    profile: context.loaded_profile(Some(game)),
                    bake: context.bake.clone(),
                    combat_modes: context.combat_modes.clone(),
                    allow_client_mods: None,
                    force_stand_in: !ja_assets,
                },
            )
        });
        let _ = sender.send(Progress::Ready(Box::new(result)));
    });
    receiver
}

/// Shows the loading screen with `image` while `job` prepares a session.
pub(crate) fn show_job(world: &mut World, job: Receiver<Progress>, image: Option<String>) {
    show_loading(&mut world.resource_mut::<Ui>(), image);
    world.resource_mut::<Flow>().job = Some(Mutex::new(job));
}

/// The story of save `id` to restore, told as loading, the character the
/// save was made with to the flow (`Progress::Made`).
fn restore(
    id: &str,
    status: &dyn Fn(String),
    sender: &Sender<Progress>,
) -> Result<saves::Story, String> {
    let root = crate::save_view::folder().ok_or("no folder for saves here")?;
    let story = saves::read_story(&root, id).ok_or(format!("save {id} has no story"))?;
    let meta = saves::list(&root)
        .saves
        .into_iter()
        .find_map(|(of, meta)| (of == id).then_some(meta));
    status(format!(
        "Restoring {}",
        meta.as_ref().map_or(id, |meta| meta.name.as_str())
    ));
    let played = meta.as_ref().and_then(|meta| meta.played);
    let _ = sender.send(Progress::Played(played));
    if let Some(made) = meta.and_then(|meta| meta.character) {
        let _ = sender.send(Progress::Made(made));
    }
    Ok(story)
}

/// A number for a character made in character creation
/// (`CharacterDesc::id`). Every save of the character's game records it, and
/// the save screens group the saves by it. It mixes the time with a count of
/// the numbers given out in this run, so two characters made in one run get
/// different numbers.
fn new_character_id() -> u64 {
    static GIVEN: AtomicU64 = AtomicU64::new(0);
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |since| since.as_nanos() as u64);
    let count = GIVEN.fetch_add(1, Ordering::Relaxed);
    // splitmix64's mixing, so that close times give far-apart numbers.
    let mut z = nanos ^ count.wrapping_mul(0x9e37_79b9_7f4a_7c15);
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    z ^ (z >> 31)
}

/// Takes the screens' session intents: one is prepared at a time.
fn start(
    mut ui: ResMut<Ui>,
    mut intents: ResMut<UiIntents>,
    (mut flow, context, headless): (ResMut<Flow>, Res<RunContext>, Res<crate::scene::Headless>),
    (mut made, player): (
        ResMut<crate::character::Made>,
        Option<Res<crate::crash::PlayerRun>>,
    ),
    mut exit: MessageWriter<AppExit>,
    (playing, here): (
        Option<Res<crate::sim_host::OwnSeat>>,
        Option<Res<crate::sim_host::WorldHere>>,
    ),
    (mut reload, mut warp_mark, mut travel): (
        ResMut<crate::sim_host::ReloadRequest>,
        Option<ResMut<crate::console_view::WarpMark>>,
        Option<ResMut<console::ModuleRequest>>,
    ),
) {
    // The story's question goes with its box: Cancel or Back leaves no
    // stale error behind.
    if flow.asking && !ui.stack.has("story_restore") {
        flow.asking = false;
        ui.vm.session.error = None;
    }
    let mut rest = Vec::new();
    for intent in std::mem::take(&mut intents.0) {
        match intent {
            Intent::SandboxTravel(id) => {
                if let (Some(request), Some(destination)) =
                    (travel.as_deref_mut(), ui::sandbox::destination_by_id(id))
                    && ui.sandbox_scope.is_some()
                    && here.as_ref().is_some_and(|here| here.alone)
                    && ui.stack.has("sandbox_travel")
                {
                    request.pending = Some((
                        destination.module.into(),
                        destination.arrival.map(str::to_string),
                    ));
                    ui.stack.pop();
                    ui.stack.pop();
                }
            }
            Intent::Session(SessionIntent::ToMenu) => {
                if !headless.0 && flow.can_return_to_menu() {
                    info!(target: "session", "back to the main menu (in-process)");
                    flow.request_return_to_menu(None);
                } else {
                    info!(target: "session", "back to the main menu");
                    TO_MENU.store(true, Ordering::Release);
                    exit.write(AppExit::Success);
                }
                break;
            }
            // During play a save is loaded in place, as the reload after
            // the party fell is (`sim_host::ReloadRequest`): its module
            // planned behind the loading screen, the world made from the
            // save at the commit; the program and its window go on. A host
            // loads for everyone, as that reload does: the server keeps
            // its guests and their seats. A host loads only its own saves,
            // never a copy of another host's game. The screens' Load,
            // quick load and the console's `ui load` all come here.
            Intent::Session(SessionIntent::Solo { save: Some(id), .. }) if playing.is_some() => {
                let copy = || {
                    ui.vm
                        .saves
                        .iter()
                        .any(|save| save.id == id && save.from.is_some())
                };
                let refused = match here.as_deref() {
                    Some(here) if here.alone => None,
                    Some(_) if copy() => Some("A hosted game loads only the host's own saves."),
                    Some(_) => None,
                    None => Some("Only the host loads a save."),
                };
                if let Some(why) = refused {
                    warn!(target: "session", id, "only a game played alone loads during play");
                    ui.vm.feedback.push(why.into());
                } else {
                    info!(target: "session", id, "into a save, in place");
                    // The character the save was made with, as a load from
                    // the menu takes it (`Progress::Made`).
                    let meta = crate::save_view::folder_for(ui.sandbox_scope).and_then(|root| {
                        saves::list(&root)
                            .saves
                            .into_iter()
                            .find(|(of, _)| *of == id)
                    });
                    if let Some((_, meta)) = meta {
                        made.0 = meta.character;
                    }
                    ui.stack.clear();
                    reload.0 = Some(id);
                }
            }
            Intent::Session(mut session) if flow.job.is_none() => {
                // A new game's character gets the number that groups its
                // saves on the save screens (`CharacterDesc::id`).
                if let SessionIntent::Solo {
                    save: None,
                    character: Some(made),
                    ..
                }
                | SessionIntent::Host {
                    save: None,
                    character: Some(made),
                    ..
                }
                | SessionIntent::SandboxNew {
                    character: made, ..
                } = &mut session
                    && made.id.is_none()
                {
                    made.id = Some(new_character_id());
                }
                if playing.is_some()
                    && (ui.sandbox_scope.is_some()
                        || matches!(
                            session,
                            SessionIntent::SandboxQuickStart(_)
                                | SessionIntent::SandboxNew { .. }
                                | SessionIntent::SandboxSaved { .. }
                        ))
                {
                    ui.vm
                        .feedback
                        .push("Return to the main menu before starting another session.".into());
                    continue;
                }
                info!(target: "session", ?session, "starting");
                flow.pending_played = match &session {
                    SessionIntent::Join { .. } => Some(None),
                    SessionIntent::SandboxNew { .. }
                    | SessionIntent::SandboxSaved { resume: false, .. }
                    | SessionIntent::SandboxQuickStart(_) => Some(Some(0)),
                    _ => None,
                };
                if !matches!(session, SessionIntent::Warp { .. })
                    && let Some(mark) = warp_mark.as_mut()
                {
                    mark.0 = false;
                }
                flow.from_save = matches!(
                    session,
                    SessionIntent::Restore { .. }
                        | SessionIntent::SandboxSaved { resume: true, .. }
                        | SessionIntent::Solo { save: Some(_), .. }
                        | SessionIntent::Host { save: Some(_), .. }
                );
                // A guest keeps what the host gives: nothing made here.
                made.0 = match &session {
                    SessionIntent::SandboxNew { character, .. } => Some(character.clone()),
                    SessionIntent::Solo { character, .. }
                    | SessionIntent::Host { character, .. } => character.clone(),
                    _ => None,
                };
                let image = match &session {
                    SessionIntent::Restore { save: id } => {
                        let module = ui.vm.saves.iter().find(|save| save.id == *id);
                        module.map(|save| format!("load_{}", save.module))
                    }
                    SessionIntent::SandboxQuickStart(game) => {
                        Some(format!("load_{}", crate::sandbox::quick_module(*game)))
                    }
                    SessionIntent::SandboxNew { destination, .. }
                    | SessionIntent::SandboxSaved { destination, .. } => {
                        ui::sandbox::destination_by_id(destination)
                            .map(|entry| format!("load_{}", entry.module))
                    }
                    SessionIntent::Warp { module, .. } => Some(format!("load_{module}")),
                    SessionIntent::Solo { save, campaign, .. }
                    | SessionIntent::Host { save, campaign, .. } => {
                        let module = save.as_ref().and_then(|id| {
                            let save = ui.vm.saves.iter().find(|save| save.id == *id)?;
                            Some(save.module.as_str())
                        });
                        Some(format!("load_{}", module.unwrap_or(new_game(*campaign))))
                    }
                    _ => None,
                };
                show_loading(&mut ui, image);
                let player = player.as_ref().is_some_and(|player| player.0);
                flow.job = Some(Mutex::new(prepare(session, player, context.clone())));
            }
            Intent::Session(session) => {
                warn!(target: "session", ?session, "a session is already starting");
            }
            other => rest.push(other),
        }
    }
    intents.0 = rest;
}

/// The session prepared, installed; or the main menu again, with why not.
fn finish(world: &mut World) {
    let Some(job) = world.resource::<Flow>().job.as_ref() else {
        return;
    };
    let mut ready = None;
    let mut statuses = Vec::new();
    let mut character = None;
    let mut played_update = None;
    let mut offered = None;
    let mut lobby = None;
    loop {
        let message = job.lock().expect("the session job's lock").try_recv();
        match message {
            Ok(Progress::Lobby(host)) => {
                lobby = Some(host);
                break;
            }
            Ok(Progress::Status(text)) => statuses.push(text),
            Ok(Progress::Made(made)) => character = Some(made),
            Ok(Progress::Played(then)) => played_update = Some(then),
            Ok(Progress::Offer { id, prompt, why }) => offered = Some((id, prompt, why)),
            Ok(Progress::Ready(result)) => {
                ready = Some(*result);
                break;
            }
            Err(TryRecvError::Empty) => break,
            Err(TryRecvError::Disconnected) => {
                ready = Some(Err("the session's thread ended without a session".into()));
                break;
            }
        }
    }
    if let Some(status) = statuses.pop() {
        world.resource_mut::<Ui>().vm.session.status = status;
    }
    if character.is_some() {
        world.resource_mut::<crate::character::Made>().0 = character;
    }
    if let Some(then) = played_update {
        world.resource_mut::<Flow>().pending_played = Some(then);
    }
    if let Some(host) = lobby {
        let pending_played = world.resource_mut::<Flow>().pending_played.take();
        if let Some(then) = pending_played
            && let Some(mut played) = world.get_resource_mut::<crate::save_view::Played>()
        {
            *played = crate::save_view::Played::from(then);
        }
        world.resource_mut::<Flow>().job = None;
        let view = host.view();
        world.insert_resource(*host);
        let mut ui = world.resource_mut::<Ui>();
        let ui = &mut *ui;
        ui.vm.lobby = Some(view);
        ui.stack.clear();
        ui.stack.open("lobby", &ui.vm);
        return;
    }
    let Some(result) = ready else {
        return;
    };
    let launch = std::mem::take(&mut world.resource_mut::<Flow>().launch);
    let from_save = std::mem::take(&mut world.resource_mut::<Flow>().from_save);
    let pending_played = world.resource_mut::<Flow>().pending_played.take();
    world.resource_mut::<Flow>().job = None;
    let result = result.and_then(|loaded| install(world, loaded));
    match result {
        Ok(()) => {
            if let Some(then) = pending_played
                && let Some(mut played) = world.get_resource_mut::<crate::save_view::Played>()
            {
                *played = crate::save_view::Played::from(then);
            }
            world.resource_mut::<console::Hold>().0 = false;
            if from_save {
                world.insert_resource(crate::sim_host::FromSave);
            }
        }
        Err(why) if launch => {
            // The run was for this session: it ends, saying why, as when it
            // loaded before its window.
            eprintln!("{why}");
            world.write_message(AppExit::error());
        }
        // The guest left the co-op lobby: the main menu, without a message.
        Err(why) if why.ends_with(crate::lobby_guest::LEFT) => {
            info!(target: "session", "left the co-op lobby");
            reopen_main_menu(world);
        }
        Err(why) => {
            warn!(target: "session", %why, "the session did not start");
            reopen_main_menu(world);
            let mut ui = world.resource_mut::<Ui>();
            let ui = &mut *ui;
            let asking = match offered {
                // The last rung (spec 4b): the save's story, offered.
                Some((id, prompt, why)) => {
                    warn!(target: "save-migrate", id, %why, "the save cannot be loaded exactly; its story offered");
                    ui.vm.session.error = Some(prompt);
                    ui.stack.open(&format!("story_restore:{id}"), &ui.vm);
                    true
                }
                None => {
                    ui.vm.session.error = Some(why);
                    ui.stack.open("message", &ui.vm);
                    false
                }
            };
            world.resource_mut::<Flow>().asking = asking;
        }
    }
}

/// Opens the main menu again after a session that did not start. Mods of that
/// session may already run, so this stops them.
fn reopen_main_menu(world: &mut World) {
    if let Some(mut mark) = world.get_resource_mut::<crate::console_view::WarpMark>() {
        mark.0 = false;
    }
    if let Some(mut view_rt) = world.get_resource_mut::<crate::view_mods::ViewModRuntime>() {
        view_rt.unmount();
    }
    if let Some(mut notices) = world.get_resource_mut::<crate::view_mods::IncomingModNotices>() {
        notices.clear();
    }
    play_menu_profiles(world, &crate::discover);
    if let Some(mut ui) = world.get_resource_mut::<Ui>() {
        let ui = &mut *ui;
        ui.vm.bus.clear_all_mods();
        ui.vm.lobby = None;
        ui.stack.clear();
        ui.stack.open("main_menu", &ui.vm);
    }
}

/// Lets the main menu play the profiles that the run started with
/// (`RunContext::profiles`). A session plays its own profile alone
/// (`installs::play_profiles`), so every way back to the main menu calls
/// this. The menu's screens then read the files of the game that they show
/// with that game's profile. `discover` finds the installs.
pub fn play_menu_profiles(world: &mut World, discover: crate::screens::Discover<'_>) {
    let Some(context) = world.get_resource::<RunContext>() else {
        return;
    };
    crate::installs::play_profiles(context.profiles());
    if let Some(mut ui) = world.get_resource_mut::<Ui>()
        && let Some(game) = ui.assets.as_ref().map(|assets| assets.game)
    {
        crate::screens::set_campaign_of(&mut ui, discover, game);
    }
}

/// Why a game did not start, said for the player when its level is not in
/// the game's folder (`vfs::resolver::ResolveError::missing_module`). Most
/// often a mod added the level and is not installed now. A game's own
/// level can be missing too, from a damaged install, so the message names
/// both. `saved` is whether the game loads a save. A hosted new game loads
/// none, and its message speaks of starting the game. Any other reason is
/// left as it is.
pub fn mod_gone(why: String, saved: bool) -> String {
    mod_gone_for(why, saved, &[], None)
}

/// Like [`mod_gone`], also checking the save's recorded `meta.mods` against
/// `active` so that when a save's level is missing, the message names the
/// missing mod(s) from the save.
pub fn mod_gone_for(
    why: String,
    saved: bool,
    save_mods: &[saves::SavedModMeta],
    active: Option<&crate::profile::LoadedProfile>,
) -> String {
    match vfs::resolver::ResolveError::missing_module(&why) {
        Some(level) if saved => {
            let active_ids: std::collections::BTreeSet<String> = active
                .into_iter()
                .flat_map(|loaded| loaded.solved_mods.iter())
                .map(|m| m.manifest.id.to_ascii_lowercase())
                .collect();
            let mut missing: Vec<&str> = Vec::new();
            for m in save_mods {
                let key = m.id.to_ascii_lowercase();
                if !active_ids.contains(&key)
                    && !missing.iter().any(|seen| seen.eq_ignore_ascii_case(&m.id))
                {
                    missing.push(&m.id);
                }
            }
            match missing.as_slice() {
                [] => format!(
                    "Can't load save: level \"{level}\" is missing. If it came from a mod, \
                     reinstall that mod; otherwise, verify your game files."
                ),
                [only] => format!(
                    "Can't load save: level \"{level}\" is missing. Mod \"{only}\" from this \
                     save is not active; reinstall or enable it, or verify your game files."
                ),
                many => format!(
                    "Can't load save: level \"{level}\" is missing. Mods from this save are not \
                     active ({}); reinstall or enable them, or verify your game files.",
                    many.join(", ")
                ),
            }
        }
        Some(level) => format!(
            "Can't start the new game. The level \"{level}\" is missing. If a mod added it, \
             reinstall that mod. Otherwise, verify your game files."
        ),
        None => why,
    }
}

/// A prepared session put into the world the play plugins wait in.
fn install(world: &mut World, loaded: play::Loaded) -> Result<(), String> {
    let play::Loaded {
        scene,
        sim,
        view,
        effects,
        sounds,
        blades,
        weapons,
        powers,
        hud,
        forecast,
    } = loaded;
    info!(target: "session", "installed");
    // `play::load` says why the session has no Jedi Academy. A run that
    // starts with a stage loads it before the log is open, so that line is
    // lost there, and this one is not.
    if sim.level.odyssey_only() {
        info!(target: "session", "the session runs on stand-ins, without Jedi Academy");
    }
    crate::sim_host::log_undeclared_globals(&sim.level);
    // What is played here, for the main menu, whoever's game it is.
    let module = sim.level.module();
    if let Some(module) = module
        && !sim
            .world
            .as_ref()
            .is_some_and(|world| world.script_state().sandbox.is_some())
    {
        crate::menu_figure::note_played(&module.game, &module.name);
    }
    let campaign = module.and_then(|module| vfs::Game::from_key(&module.game));
    if let Some(campaign) = campaign {
        // The launcher shows which game kjk plays, and with which profile.
        if let Some(context) = world.get_resource::<RunContext>() {
            let (file, name) = context.profile_file(campaign).unzip();
            crate::profile::note_playing(campaign, file, name);
        }
        // The session plays the combat mode of its profile.
        let follow = crate::profile_mode::follow_profile;
        if let Err(error) = world.run_system_cached_with(follow, Some(campaign)) {
            warn!(target: "session", %error, "the settings do not follow the profile");
        }
        let mut ui = world.resource_mut::<Ui>();
        if ui
            .assets
            .as_ref()
            .is_some_and(|assets| assets.has_active_profile())
        {
            ui.vm.session.campaign = Some(campaign);
        } else {
            crate::screens::set_campaign(&mut ui, campaign);
        }
    }
    // The camera is made before the scene is set, and takes its features
    // from how the area is expected to be lit.
    crate::light_mode::expect_baked(scene.baked);
    crate::scene_camera::replace_camera(world, &scene);
    crate::scene::set_primary_scene_world(world, Box::new(scene));
    // An area change sets the forecast at its commit (`sim_host`). The
    // first area of a session sets it here, and a session without one
    // drops the last session's.
    if let Some(forecast) = forecast {
        world.insert_resource(forecast);
    } else {
        world.remove_resource::<crate::made::Forecast>();
    }
    crate::sim_host::install(world, sim)?;
    crate::play_view::install(world, view);
    crate::fight_effects::install(world, effects);
    crate::sound::install(world, sounds);
    crate::blade_fx::install(world, blades);
    world.insert_resource(weapons);
    crate::force_fx::install(world, powers);
    crate::hud::install(world, hud);
    world.resource_mut::<Ui>().stack.clear();
    crate::lifecycle_view::hand_over(world);
    Ok(())
}

/// Adds the install and teardown systems to [`SessionTransition`], and puts
/// that schedule into the frame after `PostUpdate`. The plugin calls this in
/// `build`, so that `ExecutorsPlugin::finish` finds the schedule in the order
/// and runs it on one thread like the frame's other schedules.
fn add_session_transition(app: &mut App) {
    app.add_systems(
        SessionTransition,
        (finish, return_to_menu).chain().in_set(SessionLifecycle),
    );
    if let Some(mut order) = app.world_mut().get_resource_mut::<MainScheduleOrder>() {
        order.insert_after(PostUpdate, SessionTransition);
    }
}

/// Exclusive [`SessionTransition`] system: handles a queued in-process
/// return to the main menu after `Update`/`PostUpdate` commands (such as
/// `menu_figure::note_won`) have been applied, and before any `Last`
/// system queues commands on the scene camera it despawns.
fn return_to_menu(world: &mut World) {
    let request = world
        .get_resource_mut::<Flow>()
        .and_then(|mut flow| flow.return_to_menu.take());
    let Some(notice) = request else {
        return;
    };
    uninstall(world, notice);
}

/// Archives finished per-session files from `RunFolder` into
/// `RunFolder/session-NNN/` so subsequent sessions in the same process never
/// overwrite earlier recordings, flight logs, or transcripts, while `kjk.log`
/// and `manifest.json` remain at the root for `report.rs`.
fn archive_session_artifacts(world: &mut World) {
    let Some(folder) = world
        .get_resource::<console::RunFolder>()
        .map(|folder| folder.0.clone())
    else {
        return;
    };
    let Ok(entries) = std::fs::read_dir(&folder) else {
        return;
    };
    let mut files = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        let is_session_file = matches!(
            name,
            "inputs.kjkr"
                | "end.kjkv"
                | "net.json"
                | "transcript.txt"
                | "hashes.txt"
                | "rebuilt.txt"
        ) || (name.starts_with("flight-") && name.ends_with(".kjkf"));
        if is_session_file {
            let name = name.to_string();
            files.push((path, name));
        }
    }
    if files.is_empty() {
        return;
    }
    let index = if let Some(mut flow) = world.get_resource_mut::<Flow>() {
        flow.session_count = flow.session_count.saturating_add(1);
        flow.session_count
    } else {
        1
    };
    let dest = folder.join(format!("session-{index:03}"));
    if let Err(error) = std::fs::create_dir_all(&dest) {
        warn!(target: "session", %error, "could not create session archive folder");
        return;
    }
    for (src, name) in files {
        let dst = dest.join(&name);
        if let Err(error) = std::fs::rename(&src, &dst) {
            debug!(target: "session", %error, file = %name, "could not archive session file");
        }
    }
}

/// Symmetric teardown mirror of `install`: flushes and stops the active
/// session, despawns all play/scene/overlay entities, resets audio and view
/// state, restores the menu `Camera2d`, and re-opens the main menu in-process.
pub(crate) fn uninstall(world: &mut World, notice: Option<String>) {
    info!(target: "session", "uninstalling session back to main menu");
    // 1. Revert any unsettled graphics trial before tearing down the session.
    crate::graphics_guard::undo_pending(world);

    // 2. Abort any in-flight session preparation job & close lobbies / Steam presence.
    if let Some(mut flow) = world.get_resource_mut::<Flow>() {
        flow.job = None;
        flow.from_save = false;
        flow.pending_played = None;
        flow.asking = false;
        flow.return_to_menu = None;
    }
    crate::lobby_host::uninstall(world);
    crate::lobby_guest::ended();
    crate::profile::note_playing_ended();
    #[cfg(feature = "steam")]
    crate::steam_join::clear_presence();

    // 3. Flush and stop sim host / joined net client, then archive session files.
    crate::sim_host::uninstall(world);
    crate::net_join::uninstall(world);
    archive_session_artifacts(world);

    // 4. Abort active pipeline warm-up/pre-warm (keeping `WarmedSet`), movies,
    //    screen fades, and loading overlays.
    crate::teardown::run(world, crate::teardown::Step::Warmup);
    crate::movie_view::uninstall(world);
    crate::fade_view::uninstall(world);
    crate::lifecycle_view::uninstall(world);

    // 5. Reset audio (keeping device open on windowed runs) and ambience.
    crate::sound::uninstall(world);
    crate::ambience::uninstall(world);

    // 6. Tear down HUD, dialogue, FX, play views, view mods, and gameplay UI plugins.
    crate::hud::uninstall(world);
    crate::teardown::run(world, crate::teardown::Step::Fights);
    crate::blade_fx::uninstall(world);
    crate::play_view::uninstall(world);
    uninstall_ui_plugins(world);

    // 7. Tear down the 3D scene and restore the menu `Camera2d`.
    crate::scene::uninstall(world);
    crate::teardown::run(world, crate::teardown::Step::Scene);

    // 8. Reset per-process session statics, menu hold, DLSS retry, and UI back to MainMenu.
    crate::stream_loader::StreamLoader::global().cancel_all();
    crate::lighting_bakes::return_to_menu();
    crate::crash::clear_session();
    crate::temporal::retry_dlss(world);
    if let Some(mut scenes) = world.get_resource_mut::<crate::gui_scene::GuiScenes>() {
        scenes.reset_menu_hold();
    }
    play_menu_profiles(world, &crate::discover);
    crate::ui_view::return_to_menu(world, notice);
    if let Some(mut hold) = world.get_resource_mut::<console::Hold>() {
        hold.0 = false;
    }
    if let Some(mut session_gen) = world.get_resource_mut::<SessionGen>() {
        session_gen.0 = session_gen.0.wrapping_add(1);
    }
}

/// Resets session-scoped resources across gameplay UI plugins.
fn uninstall_ui_plugins(world: &mut World) {
    crate::loot::uninstall(world);
    if let Some(mut view_rt) = world.get_resource_mut::<crate::view_mods::ViewModRuntime>() {
        view_rt.unmount();
    }
    if let Some(mut notices) = world.get_resource_mut::<crate::view_mods::IncomingModNotices>() {
        notices.clear();
    }
    if let Some(mut cursor) = world.get_resource_mut::<crate::view_mods::ModCursor>() {
        *cursor = Default::default();
    }
    if let Some(mut r) = world.get_resource_mut::<crate::hud_api::ActionDuelBar>() {
        *r = Default::default();
    }
    if let Some(mut r) = world.get_resource_mut::<crate::hud_api::BarUse>() {
        *r = Default::default();
    }
    if let Some(mut r) = world.get_resource_mut::<crate::hud_api::ActionWheelState>() {
        *r = Default::default();
    }
    if let Some(mut r) = world.get_resource_mut::<crate::hud_api::ActionPickState>() {
        *r = Default::default();
    }
    if let Some(mut r) = world.get_resource_mut::<crate::hud_api::ActionLockState>() {
        *r = Default::default();
    }
    if let Some(mut r) = world.get_resource_mut::<crate::lock_view::Asked>() {
        r.0.clear();
    }
    if let Some(mut r) = world.get_resource_mut::<crate::use_view::Asked>() {
        r.0.clear();
    }
    if let Some(mut r) = world.get_resource_mut::<crate::use_view::Dressing>() {
        r.0.clear();
    }
    if let Some(mut r) = world.get_resource_mut::<crate::target_view::Targeted>() {
        *r = Default::default();
    }
    if let Some(mut r) = world.get_resource_mut::<crate::target_view::Autopilot>() {
        *r = Default::default();
    }
    if let Some(mut r) = world.get_resource_mut::<crate::target_view::Acted>() {
        *r = Default::default();
    }
    if let Some(mut r) = world.get_resource_mut::<crate::target_view::Pinned>() {
        *r = Default::default();
    }
    crate::arena::uninstall(world);
    crate::console_view::uninstall(world);
    if let Some(mut r) = world.get_resource_mut::<crate::party_calls::Asked>() {
        r.0.clear();
    }
    if let Some(mut r) = world.get_resource_mut::<crate::leader_view::Picked>() {
        r.0 = None;
    }
    if let Some(mut r) = world.get_resource_mut::<crate::leader_view::SoloAsked>() {
        r.0 = false;
    }
    crate::merchant::uninstall(world);
    crate::pazaak_view::uninstall(world);
    if let Some(mut r) = world.get_resource_mut::<crate::character::Made>() {
        r.0 = None;
    }
    if let Some(mut r) = world.get_resource_mut::<crate::workbench_view::OpenBench>() {
        r.0 = None;
    }
    if let Some(mut r) = world.get_resource_mut::<crate::script_screens::Shown>() {
        r.0.clear();
    }
    crate::save_view::uninstall(world);
    crate::report::uninstall(world);
    crate::photo_mode::uninstall(world);
}

/// Headless probes verifying in-process return-to-menu gating, camera
/// restoration, `SessionGen` increments, and `RunFolder/session-NNN/`
/// archiving (`approved_tests::rig::return_to_menu`).
#[cfg(feature = "probes")]
pub fn return_to_menu_probes() -> sim::probe::Checks {
    let mut checks = Vec::new();

    // 1. CLI-launched sessions cannot return to menu in-process; menu sessions
    //    queue a single return notice and keep the first notice if repeated.
    let mut menu_flow = Flow::default();
    let menu_can = menu_flow.can_return_to_menu();
    menu_flow.request_return_to_menu(Some("host left".into()));
    let first = menu_flow.return_to_menu.clone();
    menu_flow.request_return_to_menu(None);
    let kept = menu_flow.return_to_menu.clone();
    let launch_flow = Flow {
        launched_session: true,
        ..Flow::default()
    };
    let launch_can = launch_flow.can_return_to_menu();
    checks.push((
        "flow return-to-menu respects launched_session and keeps first notice",
        sim::probe::check(
            menu_can
                && !launch_can
                && first == Some(Some("host left".into()))
                && kept == Some(Some("host left".into())),
            format!("menu_can={menu_can} launch_can={launch_can} first={first:?} kept={kept:?}"),
        ),
    ));

    // 2. `uninstall` clears ActiveScenes, despawns SceneEntity / FlyCamera /
    //    MenuPrewarmCamera, restores one Camera2d, bumps SessionGen, clears
    //    Hold, and archives per-session files into session-NNN without
    //    skipping numbers on empty teardowns.
    let dir = std::env::temp_dir().join(format!("kjk-uninstall-probe-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let result = (|| -> Result<String, String> {
        std::fs::create_dir_all(&dir).map_err(|e| format!("create_dir_all: {e}"))?;
        for (name, body) in [
            ("kjk.log", &b"log"[..]),
            ("manifest.json", b"{}"),
            ("inputs.kjkr", b"rec1"),
            ("end.kjkv", b"save1"),
            ("net.json", b"{}"),
            ("transcript.txt", b"hello\n"),
            ("flight-001.kjkf", b"flight"),
        ] {
            std::fs::write(dir.join(name), body).map_err(|e| format!("write {name}: {e}"))?;
        }

        let mut world = probe_world();
        world.insert_resource(console::RunFolder(dir.clone()));

        world.spawn(crate::scene::SceneEntity);
        world.spawn((
            Camera3d::default(),
            crate::scene::FlyCamera {
                yaw: 0.0,
                pitch: 0.0,
            },
        ));
        world.spawn((Camera3d::default(), crate::pipelines::MenuPrewarmCamera));

        uninstall(&mut world, Some("disconnected".into()));

        if world
            .get_resource::<crate::scene::ActiveScenes>()
            .is_some_and(|scenes| !scenes.is_empty())
        {
            return Err("ActiveScenes not cleared".into());
        }
        let scene_entities = world
            .query_filtered::<Entity, With<crate::scene::SceneEntity>>()
            .iter(&world)
            .count();
        let fly_cams = world
            .query_filtered::<Entity, With<crate::scene::FlyCamera>>()
            .iter(&world)
            .count();
        let prewarm_cams = world
            .query_filtered::<Entity, With<crate::pipelines::MenuPrewarmCamera>>()
            .iter(&world)
            .count();
        let menu_cams = world
            .query_filtered::<Entity, With<Camera2d>>()
            .iter(&world)
            .count();
        if (scene_entities, fly_cams, prewarm_cams, menu_cams) != (0, 0, 0, 1) {
            return Err(format!(
                "unexpected entities: scene={scene_entities} fly={fly_cams} prewarm={prewarm_cams} menu={menu_cams}"
            ));
        }
        if world.resource::<SessionGen>().0 != 1 || world.resource::<console::Hold>().0 {
            return Err("SessionGen or Hold mismatch after first uninstall".into());
        }
        for name in ["kjk.log", "manifest.json"] {
            if !dir.join(name).is_file() {
                return Err(format!("process file {name} missing from root"));
            }
        }
        if dir.join("inputs.kjkr").exists() {
            return Err("inputs.kjkr was not moved out of root".into());
        }
        for name in [
            "inputs.kjkr",
            "end.kjkv",
            "net.json",
            "transcript.txt",
            "flight-001.kjkf",
        ] {
            if !dir.join("session-001").join(name).is_file() {
                return Err(format!("session-001/{name} missing"));
            }
        }

        // An empty teardown does not consume a session archive index.
        uninstall(&mut world, None);
        if dir.join("session-002").exists() {
            return Err("empty teardown created session-002".into());
        }

        // Next session with artifacts lands in session-002 without clobbering 001.
        std::fs::write(dir.join("inputs.kjkr"), b"rec2").map_err(|e| format!("write rec2: {e}"))?;
        uninstall(&mut world, None);
        if world.resource::<SessionGen>().0 != 3 {
            return Err(format!("SessionGen={}", world.resource::<SessionGen>().0));
        }
        let rec1 = std::fs::read(dir.join("session-001").join("inputs.kjkr"))
            .map_err(|e| format!("read rec1: {e}"))?;
        let rec2 = std::fs::read(dir.join("session-002").join("inputs.kjkr"))
            .map_err(|e| format!("read rec2: {e}"))?;
        if rec1 != b"rec1" || rec2 != b"rec2" {
            return Err("archived session files mismatched".into());
        }
        Ok("cameras restored, SessionGen bumped, session-001/002 archived cleanly".into())
    })();
    let _ = std::fs::remove_dir_all(&dir);
    checks.push((
        "uninstall restores menu camera, archives sessions, and bumps SessionGen",
        result,
    ));

    // 3. Both ways back to the main menu play the profiles that the run
    //    started with. A session played its own profile alone, or none.
    checks.push((
        "every way back to the main menu plays the run's profiles",
        menu_profiles_probe(),
    ));

    // 4. Installs and teardowns run in `SessionTransition`, after `PostUpdate`
    //    and before `Last`. A `Last` system's queued camera commands then
    //    never meet a camera despawned before their `ApplyDeferred` (the
    //    return-to-menu crash on the Steam Deck).
    let mut app = App::new();
    add_session_transition(&mut app);
    let order = &app.world().resource::<MainScheduleOrder>().labels;
    let at = |label: bevy::ecs::schedule::InternedScheduleLabel| {
        order.iter().position(|named| *named == label)
    };
    let post_update = at(PostUpdate.intern());
    let transition = at(SessionTransition.intern());
    let last = at(Last.intern());
    let systems = app
        .get_schedule(SessionTransition)
        .map_or(0, |schedule| schedule.systems_len());
    let ordered = matches!(
        (post_update, transition, last),
        (Some(post_update), Some(transition), Some(last))
            if post_update < transition && transition < last
    );
    checks.push((
        "installs and teardowns run between PostUpdate and Last",
        sim::probe::check(
            ordered && systems == 2,
            format!(
                "PostUpdate at {post_update:?}, SessionTransition at {transition:?}, Last at {last:?}, {systems} systems"
            ),
        ),
    ));

    checks
}

/// A world with a session that [`uninstall`] can take down.
#[cfg(feature = "probes")]
fn probe_world() -> World {
    let mut world = World::new();
    world.insert_resource(Flow::default());
    world.insert_resource(SessionGen(0));
    world.insert_resource(console::Hold(true));
    world.insert_resource(console::States::default());
    world.insert_resource(crate::scene::Headless(true));
    crate::scene::set_primary_scene_world(&mut world, Box::default());
    world
}

/// The profiles that each game plays after a session without a profile, once
/// the main menu is back.
#[cfg(feature = "probes")]
fn menu_profiles_probe() -> Result<String, String> {
    use crate::profile::LoadedProfile;
    let games = [vfs::Game::Kotor1, vfs::Game::Kotor2];
    let active = games
        .into_iter()
        .map(|game| {
            let profile = vfs::profile::Profile::stock("Menu", game);
            let ja = vfs::profile::JediAcademy::On;
            let loaded = LoadedProfile::from_profile_here(profile, None, ja)?;
            Ok((game.key().into(), std::sync::Arc::new(loaded)))
        })
        .collect::<Result<Vec<_>, String>>()?;
    let mut world = probe_world();
    world.insert_resource(RunContext {
        active,
        ..RunContext::default()
    });
    for (way, ended) in [
        ("a session that ended", true),
        ("a session that did not start", false),
    ] {
        crate::installs::play_profiles(Vec::new());
        if ended {
            uninstall(&mut world, None);
        } else {
            reopen_main_menu(&mut world);
        }
        let played = games.map(|game| crate::installs::played(game).is_some());
        crate::installs::play_profiles(Vec::new());
        if played != [true, true] {
            return Err(format!("after {way}, KOTOR and KOTOR II play {played:?}"));
        }
    }
    Ok("both games play their profiles again".into())
}
