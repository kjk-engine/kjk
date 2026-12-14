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

use bevy::prelude::*;
use ui::intent::{Intent, SessionIntent};
use ui::vm::SessionView;

use crate::play;
use crate::scene::SceneContent;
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

/// Active `--profile` and `--bake` options carried from [`crate::runtime::RunOptions`]
/// into the app for sessions launched from the main menu, `--load`, or a co-op lobby.
#[derive(Resource, Clone, Default)]
pub struct RunContext {
    pub profile: Option<(
        std::path::PathBuf,
        std::sync::Arc<crate::profile::LoadedProfile>,
    )>,
    pub bake: Option<std::path::PathBuf>,
    pub combat_modes: sim::CombatModeRegistry,
}

impl RunContext {
    fn loaded_profile(&self) -> Option<std::sync::Arc<crate::profile::LoadedProfile>> {
        self.profile
            .as_ref()
            .map(|(_, profile)| std::sync::Arc::clone(profile))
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

/// The session being prepared, when one is; `launch` when it is the run's
/// own (`kjk play`'s), whose failure ends the run.
#[derive(Resource, Default)]
struct Flow {
    job: Option<Mutex<Receiver<Progress>>>,
    launch: bool,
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
            .init_resource::<RunContext>()
            .add_systems(
                Update,
                (crate::lobby_host::frame, crate::lobby_guest::frame, start)
                    .chain()
                    .after(crate::ui_view::Stepped)
                    .after(crate::save_view::Acted),
            )
            .add_systems(Last, finish)
            .add_systems(Startup, |mut ui: ResMut<Ui>| {
                ui.vm.campaigns = crate::installs::campaigns(&crate::discover());
            });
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
            app.insert_resource(crate::warmup::WarmupModule(module.clone()))
                .insert_resource(Flow {
                    job: Some(Mutex::new(receiver)),
                    launch: true,
                    ..Flow::default()
                })
            .insert_resource(console::Hold(true))
            .add_systems(Startup, move |mut ui: ResMut<Ui>| {
                show_loading(&mut ui, module.as_ref().map(|module| format!("load_{module}")));
            })
            // After the screen's camera is made, which it draws into.
            .add_systems(PostStartup, crate::warmup::prewarm);
        } else {
            // Desktop launch into splash / main menu: wait until the main menu
            // has shown (so we never delay `hold_menu`), then silently prewarm
            // the last-played (or new-game) module's pipelines in the
            // background while the player is in the menu.
            app.insert_resource(crate::warmup::WarmupModule(menu_prewarm_module()))
                .insert_resource(MenuPrewarmPending)
                .add_systems(
                    Update,
                    (crate::warmup::prewarm, |mut commands: Commands| {
                        commands.remove_resource::<MenuPrewarmPending>();
                    })
                        .chain()
                        .run_if(resource_exists::<MenuPrewarmPending>)
                        .run_if(|headless: Res<crate::scene::Headless>| !headless.0)
                        .run_if(|scenes: Option<Res<crate::gui_scene::GuiScenes>>| {
                            scenes.is_some_and(|scenes| scenes.menu_shown())
                        })
                        .run_if(
                            |flow: Res<Flow>, warmup: Option<Res<crate::warmup::Warmup>>| {
                                flow.job.is_none() && warmup.is_none()
                            },
                        ),
                );
        }
    }
}

/// Marker cleared once desktop main-menu background pipeline prewarming has started.
#[derive(Resource)]
struct MenuPrewarmPending;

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
        ..SessionView::default()
    };
    ui.stack.clear();
    ui.stack.open("loading", &ui.vm);
}

/// `kjk play`'s options on `stage`, the new game's module, alone.
fn solo_options<'a>(stage: &'a str, context: &RunContext) -> Result<play::Options<'a>, String> {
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
        scripts: &[],
        followers: &[],
        gold: None,
        xp: None,
        items: &[],
        talk: None,
        at: None,
        party: &[],
        save: None,
        inexact: None,
        story: None,
        made: None,
        profile: context.loaded_profile(),
        bake: context.bake.clone(),
        combat_modes: context.combat_modes.clone(),
        pcs: None,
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
        // A save's world, read here; the character it was made with goes
        // to the flow (`character::Made`).
        let read =
            |id: Option<String>| -> Result<Option<(sim::Save, Vec<saves::SavedModMeta>)>, String> {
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
                Ok(Some((save, meta.mods)))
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
                        let (save, save_mods) = match loaded_save {
                            Some((save, mods)) => (Some(save), mods),
                            None => (None, Vec::new()),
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
                            ..solo_options(stage, &context)?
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
                    let options = play::Options {
                        story: Some(&story),
                        ..solo_options(new_game(None), &context)?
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
                let profile = context.loaded_profile();
                let opened = crate::lobby_host::choose(&discovery, save, character, campaign)
                    .and_then(|chosen| {
                        if let Some(made) = &chosen.character {
                            let _ = sender.send(Progress::Made(made.clone()));
                        }
                        crate::lobby_host::open_with_profile(
                            &discovery,
                            chosen,
                            port,
                            profile.as_deref(),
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
                            profile: context.loaded_profile(),
                            bake: context.bake.clone(),
                            combat_modes: context.combat_modes.clone(),
                        },
                    )
                })
            }
            SessionIntent::Sandbox => {
                status("Loading the combat sandbox".into());
                solo_options(crate::arena::SANDBOX, &context).and_then(|options| {
                    let options = play::Options {
                        sheet: crate::arena::sheet(),
                        ..options
                    };
                    play::load(&discovery, &options)
                })
            }
            SessionIntent::Warp { module, arrival } => {
                status(format!("Loading {module}"));
                solo_options(&module, &context).and_then(|options| {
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

/// The host's lobby started: the world of `save` (none: a new game of
/// `game`, made as `character`) loads with the lobby's four seats on a
/// thread of its own, its players kept on `net`, and the players' own
/// characters as the lobby chose them (`pcs`).
pub(crate) fn host_from_lobby(
    save: Option<sim::Save>,
    character: Option<ui::intent::CharacterDesc>,
    pcs: crate::co_pcs::Plan,
    game: vfs::Game,
    port: u16,
    net: crate::solo::OpenNet,
    context: RunContext,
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
                    seats: session::lobby::PARTY_PC_SEATS,
                    guests: sim::Guests::PartyPcs,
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
                    pcs: Some(&pcs),
                    steam: true,
                    relay: false,
                    relay_url: None,
                    status: &status,
                    lobby: Some(net),
                    profile: context.loaded_profile(),
                    bake: context.bake.clone(),
                    combat_modes: context.combat_modes.clone(),
                    allow_client_mods: None,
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
    (mut flow, context): (ResMut<Flow>, Res<RunContext>),
    (mut made, player): (
        ResMut<crate::character::Made>,
        Option<Res<crate::crash::PlayerRun>>,
    ),
    mut exit: MessageWriter<AppExit>,
    (playing, here): (
        Option<Res<crate::sim_host::OwnSeat>>,
        Option<Res<crate::sim_host::WorldHere>>,
    ),
    (mut reload, mut warp_mark): (
        ResMut<crate::sim_host::ReloadRequest>,
        Option<ResMut<crate::console_view::WarpMark>>,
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
            Intent::Session(SessionIntent::ToMenu) => {
                info!(target: "session", "back to the main menu");
                TO_MENU.store(true, Ordering::Release);
                exit.write(AppExit::Success);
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
                    let meta = crate::save_view::folder().and_then(|root| {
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
                } = &mut session
                    && made.id.is_none()
                {
                    made.id = Some(new_character_id());
                }
                info!(target: "session", ?session, "starting");
                flow.pending_played = match &session {
                    SessionIntent::Join { .. } | SessionIntent::Sandbox => Some(None),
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
                        | SessionIntent::Solo { save: Some(_), .. }
                        | SessionIntent::Host { save: Some(_), .. }
                );
                // A guest keeps what the host gives: nothing made here.
                made.0 = match &session {
                    SessionIntent::Solo { character, .. }
                    | SessionIntent::Host { character, .. } => character.clone(),
                    _ => None,
                };
                let image = match &session {
                    SessionIntent::Restore { save: id } => {
                        let module = ui.vm.saves.iter().find(|save| save.id == *id);
                        module.map(|save| format!("load_{}", save.module))
                    }
                    SessionIntent::Sandbox => {
                        Some(format!("load_{}", crate::arena::SANDBOX_MODULE))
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
    match result.and_then(|loaded| install(world, loaded)) {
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
            if let Some(mut mark) = world.get_resource_mut::<crate::console_view::WarpMark>() {
                mark.0 = false;
            }
            if let Some(mut view_rt) = world.get_resource_mut::<crate::view_mods::ViewModRuntime>()
            {
                view_rt.unmount();
            }
            if let Some(mut notices) =
                world.get_resource_mut::<crate::view_mods::IncomingModNotices>()
            {
                notices.clear();
            }
            info!(target: "session", "left the co-op lobby");
            let mut ui = world.resource_mut::<Ui>();
            let ui = &mut *ui;
            ui.vm.bus.clear_all_mods();
            ui.vm.lobby = None;
            ui.stack.clear();
            ui.stack.open("main_menu", &ui.vm);
        }
        Err(why) => {
            if let Some(mut mark) = world.get_resource_mut::<crate::console_view::WarpMark>() {
                mark.0 = false;
            }
            if let Some(mut view_rt) = world.get_resource_mut::<crate::view_mods::ViewModRuntime>()
            {
                view_rt.unmount();
            }
            if let Some(mut notices) =
                world.get_resource_mut::<crate::view_mods::IncomingModNotices>()
            {
                notices.clear();
            }
            warn!(target: "session", %why, "the session did not start");
            let mut ui = world.resource_mut::<Ui>();
            let ui = &mut *ui;
            ui.vm.bus.clear_all_mods();
            ui.vm.lobby = None;
            ui.stack.clear();
            ui.stack.open("main_menu", &ui.vm);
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
    } = loaded;
    info!(target: "session", "installed");
    crate::sim_host::log_undeclared_globals(&sim.level);
    // What is played here, for the main menu, whoever's game it is.
    if let Some(module) = sim.level.module() {
        crate::menu_figure::note_played(&module.game, &module.name);
    }
    crate::scene::replace_camera(world, &scene);
    world.insert_resource(SceneContent(Box::new(scene)));
    crate::sim_host::install(world, sim)?;
    crate::play_view::install(world, view);
    crate::combat_fx::install(world, effects);
    crate::sound::install(world, sounds);
    crate::blade_fx::install(world, blades);
    world.insert_resource(weapons);
    crate::force_view::install(world, powers);
    crate::hud::install(world, hud);
    world.resource_mut::<Ui>().stack.clear();
    crate::lifecycle_view::hand_over(world);
    Ok(())
}
