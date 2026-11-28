//! The first-run setup: before the main menu, the three games kjk
//! plays from found or chosen (KOTOR for the campaign, Jedi Academy for
//! movement, sabers and the Force, KOTOR II for the screens' look), then
//! KOTOR's shared data imported into the store (`import_verbs::prepare`).
//! It draws with Bevy's UI and its own font: no game's may be found yet.
//!
//! A folder is chosen with the platform's dialog, or typed or pasted; a
//! choice that is the game's goes in the settings (`install.k1`, …), which
//! `discover` reads after the environment's variables, and one that is not
//! is shown and never saved (`Setup::choose_in`). Mouse, keys and gamepads
//! all drive it.
//! A game whose variable (`KJK_KOTOR1`, `KJK_JA` or `KJK_KOTOR2`) is set in
//! the environment takes its folder from that variable, which outranks a
//! folder chosen here. Its Locate and Type are therefore disabled, and its
//! row names the variable (`set_by_environment`).
//! When it is done (`setup.done`), the program starts again on its main
//! menu (`restart`).

use std::path::{Path, PathBuf, Prefix};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex, PoisonError};

use bevy::camera::CompositingSpace;
use bevy::ecs::system::NonSendMarker;
use bevy::input::gamepad::GamepadButton;
use bevy::input_focus::AutoFocus;
use bevy::prelude::*;
use bevy::text::{EditableText, TextCursorStyle};
use vfs::{Discovery, Game, Refusal, Source};

use crate::settings::{Settings, install_key};

/// The setting saying the setup was done.
const DONE: &str = "setup.done";

/// The games as the setup lists them: their names and what each brings.
const GAMES: [(Game, &str, &str); 3] = [
    (
        Game::Kotor1,
        "Star Wars: Knights of the Old Republic",
        "The campaign: its worlds, story and dialogue.",
    ),
    (
        Game::JediAcademy,
        "Star Wars Jedi Knight: Jedi Academy",
        "Movement, lightsabers and the Force.",
    ),
    (
        Game::Kotor2,
        "Star Wars: Knights of the Old Republic II",
        "The look of the menus.",
    ),
];

const BACKGROUND: Color = Color::srgb(0.035, 0.045, 0.06);
const PANEL: Color = Color::srgb(0.07, 0.085, 0.11);
const EDGE: Color = Color::srgb(0.16, 0.19, 0.24);
const ACCENT: Color = Color::srgb(0.36, 0.66, 0.92);
const TEXT: Color = Color::srgb(0.9, 0.92, 0.95);
const DIM: Color = Color::srgb(0.55, 0.6, 0.67);
const FOUND: Color = Color::srgb(0.45, 0.82, 0.52);
const MISSING: Color = Color::srgb(0.95, 0.68, 0.3);
const REFUSED: Color = Color::srgb(0.95, 0.45, 0.42);

/// How long "Ready" shows before the program starts again.
const READY_SECONDS: f32 = 1.0;

/// This run's setup finished: the program starts again (`restart`).
static FINISHED: AtomicBool = AtomicBool::new(false);

/// Whether the setup comes before the menu: a game is not found, or the
/// setup was never done.
pub fn needed(discovery: &Discovery) -> bool {
    Settings::load().value(DONE).is_none()
        || Game::ALL.iter().any(|game| discovery.get(*game).is_none())
}

/// The games whose variable (`KJK_KOTOR1`, `KJK_JA` or `KJK_KOTOR2`) is set
/// in the environment (`env`). `crate::discover` reads the environment
/// before the folders chosen here, so a folder picked for such a game would
/// be saved and never used. A blank variable names no folder, and
/// `crate::variable` reads the chosen folder in its place, so it does not
/// count here.
fn set_by_environment(env: impl Fn(&str) -> Option<String>) -> Vec<Game> {
    Game::ALL
        .into_iter()
        .filter(|game| env(game.env_var()).is_some_and(|value| !value.trim().is_empty()))
        .collect()
}

/// Whether this run's setup finished.
pub fn finished() -> bool {
    FINISHED.load(Ordering::Acquire)
}

/// This program again with no arguments (its main menu), in place of this
/// process (on Windows, beside it as this one ends).
pub fn restart() -> std::io::Error {
    let program = match std::env::current_exe() {
        Ok(program) => program,
        Err(error) => return error,
    };
    let mut command = std::process::Command::new(program);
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

/// The setup's screen. `start`: its import starts at once when every game
/// is found (`kjk setup --start`, for scripted runs).
#[derive(Default)]
pub struct SetupPlugin {
    pub start: bool,
}

impl Plugin for SetupPlugin {
    fn build(&self, app: &mut App) {
        let mut setup = Setup::new(
            crate::discover(),
            set_by_environment(|name| std::env::var(name).ok()),
        );
        for game in Game::ALL {
            log_refusal(&setup.discovery, game);
        }
        if self.start {
            setup.pending.push(Act::Start);
        }
        app.add_plugins(crate::pad::SticksPlugin)
            .insert_resource(ClearColor(BACKGROUND))
            .insert_resource(setup)
            .add_systems(
                Update,
                (pointer, navigate, act, follow, build, paint).chain(),
            );
    }
}

/// What a button does.
#[derive(Component, Clone, Copy, PartialEq, Eq, Debug)]
enum Act {
    /// The platform's folder dialog, for the game.
    Locate(Game),
    /// The folder typed or pasted.
    Type(Game),
    /// The typed folder taken, or left.
    Accept,
    Cancel,
    /// The import, then the menu.
    Start,
    Quit,
}

enum Phase {
    Choosing,
    Importing,
    Failed(String),
    /// Imported: seconds left before the program starts again.
    Ready(f32),
}

/// What the import's thread sends: a step begun, a step's detail, the end.
enum Step {
    Begin(String),
    Detail(String),
    Done(Result<(), String>),
}

#[derive(Resource)]
struct Setup {
    discovery: Discovery,
    /// The games whose variable is set in the environment
    /// (`set_by_environment`). The setup cannot pick a folder for them.
    set_by_env: Vec<Game>,
    /// The last folder picked for each game that is not an install of it:
    /// shown, never saved (`choose_in`).
    refused: Vec<Refusal>,
    phase: Phase,
    /// The game whose folder is being typed.
    editing: Option<Game>,
    /// The import's steps so far, and whether each is a detail.
    lines: Vec<(String, bool)>,
    job: Option<Mutex<Receiver<Step>>>,
    /// The focused button's place in `acts`.
    focus: usize,
    /// The screen is built again this frame.
    dirty: bool,
    /// Buttons pressed, to act on this frame.
    pending: Vec<Act>,
}

impl Setup {
    fn new(discovery: Discovery, set_by_env: Vec<Game>) -> Setup {
        Setup {
            discovery,
            set_by_env,
            refused: Vec::new(),
            phase: Phase::Choosing,
            editing: None,
            lines: Vec::new(),
            job: None,
            focus: 0,
            dirty: true,
            pending: Vec::new(),
        }
    }

    fn all_found(&self) -> bool {
        Game::ALL
            .iter()
            .all(|game| self.discovery.get(*game).is_some())
    }

    /// Whether a folder can be picked for `game`. It cannot when the game's
    /// variable is set in the environment, as the variable outranks a pick.
    fn pickable(&self, game: Game) -> bool {
        !self.set_by_env.contains(&game)
    }

    /// The buttons on the screen, in the order focus moves through them. The
    /// disabled Locate and Type of a game set by its variable are left out.
    fn acts(&self) -> Vec<Act> {
        if self.editing.is_some() {
            return vec![Act::Accept, Act::Cancel];
        }
        match self.phase {
            Phase::Choosing | Phase::Failed(_) => {
                let mut acts: Vec<Act> = GAMES
                    .iter()
                    .filter(|(game, _, _)| self.pickable(*game))
                    .flat_map(|(game, _, _)| [Act::Locate(*game), Act::Type(*game)])
                    .collect();
                if self.all_found() {
                    acts.push(Act::Start);
                }
                acts.push(Act::Quit);
                acts
            }
            Phase::Importing | Phase::Ready(_) => Vec::new(),
        }
    }

    /// `path` taken as the player's folder for `game` (`choose_in`), in the
    /// settings file and with the games found as a start finds them.
    fn choose(&mut self, game: Game, path: &Path) {
        self.choose_in(game, path, &mut Settings::load(), crate::discover);
    }

    /// `path` saved in `settings` as the player's folder for `game`, and the
    /// games found again (`discover`), when it is an install of the game. A
    /// folder that is not is shown with its reason and never saved, so the
    /// install in use before (chosen, or found in Steam or GOG) stays. A
    /// saved folder that stops being an install is still refused, never
    /// replaced (`vfs::discover`).
    fn choose_in(
        &mut self,
        game: Game,
        path: &Path,
        settings: &mut Settings,
        discover: impl FnOnce() -> Discovery,
    ) {
        self.dirty = true;
        self.refused.retain(|refused| refused.game != game);
        // The folder is checked as it is saved and read back (`discover`
        // trims it, and a name that is not UTF-8 is saved lossily), so a
        // pick that passes here is the folder found next start. A bare
        // drive is made its root first (`drive_root`).
        let saved = path.to_string_lossy();
        let path = &drive_root(Path::new(saved.trim()));
        if let Err(reason) = vfs::install_at(game, path) {
            warn!(target: "setup", game = game.key(), path = %path.display(), "not saved: {reason}");
            self.refused.push(Refusal {
                game,
                path: path.to_path_buf(),
                source: Source::Env(game.env_var()),
                reason,
            });
            return;
        }
        settings.apply(&install_key(game), &path.to_string_lossy());
        self.discovery = discover();
        info!(target: "setup", game = game.key(), path = %path.display(), found = self.discovery.get(game).is_some(), "chosen");
        log_refusal(&self.discovery, game);
    }

    /// The last folder picked for `game` that is not an install of it.
    fn refused(&self, game: Game) -> Option<&Refusal> {
        self.refused.iter().find(|refused| refused.game == game)
    }

    fn chosen(game: Game) -> Option<String> {
        Settings::load()
            .value(&install_key(game))
            .map(str::to_string)
    }
}

/// `path`, or the drive's root (`D:\`) when `path` is a bare drive (`D:`).
/// On Windows `D:` alone is the current folder of drive D, which a player
/// typing it does not mean, and which a start from another folder finds
/// elsewhere. Paths have no drive outside Windows, so nothing changes there.
// ponytail: a drive with a folder after it (`D:Games`) is left as typed,
// relative to the drive's current folder, as a folder typed with no drive
// (`Games`) is relative to the current folder; both are saved as typed. If
// that bites, `std::path::absolute` before the check fixes the two at once.
fn drive_root(path: &Path) -> PathBuf {
    let mut parts = path.components();
    match (parts.next(), parts.next()) {
        (Some(std::path::Component::Prefix(prefix)), None)
            if matches!(prefix.kind(), Prefix::Disk(_)) =>
        {
            let mut root = path.as_os_str().to_owned();
            root.push("\\");
            PathBuf::from(root)
        }
        _ => path.to_path_buf(),
    }
}

/// The screen's root.
#[derive(Component)]
struct Root;

/// The folder being typed.
#[derive(Component)]
struct PathField;

fn text(value: impl Into<String>, size: f32, color: Color) -> impl Bundle {
    (
        Text::new(value),
        TextFont::from_font_size(size),
        TextColor(color),
    )
}

fn button_node() -> Node {
    Node {
        padding: UiRect::axes(px(18), px(9)),
        border: UiRect::all(px(2)),
        border_radius: BorderRadius::all(px(6)),
        justify_content: JustifyContent::Center,
        align_items: AlignItems::Center,
        ..default()
    }
}

fn button(act: Act, label: &str) -> impl Bundle {
    (
        Button,
        act,
        button_node(),
        BackgroundColor(PANEL),
        BorderColor::all(EDGE),
        children![text(label, 17.0, TEXT)],
    )
}

/// A button drawn dim that cannot be pressed. It has no `Button` and no
/// `Act`, so the mouse, the keys and the gamepads all pass it by.
fn disabled_button(label: &str) -> impl Bundle {
    (
        button_node(),
        BackgroundColor(BACKGROUND),
        BorderColor::all(PANEL),
        children![text(label, 17.0, DIM)],
    )
}

/// Why `game`'s folder was refused, in the log, when it was and nothing
/// else was found for it.
fn log_refusal(discovery: &Discovery, game: Game) {
    if discovery.get(game).is_some() {
        return;
    }
    if let Some(refusal) = discovery.refusal(game) {
        warn!(target: "setup", game = game.key(), path = %refusal.path.display(), "{}", refusal.reason);
    }
}

/// What the screen says of `game`'s install: where it is and how it was
/// found, or why not. `chosen` is the folder saved for the game in the
/// settings (`Setup::chosen`).
fn status(setup: &Setup, game: Game, chosen: Option<&str>) -> (String, Color) {
    let discovery = &setup.discovery;
    let set_by_env = !setup.pickable(game);
    if let Some(install) = discovery.get(game) {
        let how = match &install.source {
            Source::SteamLibrary(_) => "found in Steam".to_string(),
            Source::GogDefault => "found in GOG".to_string(),
            Source::Env(var) => {
                // A variable set in the environment outranks the saved
                // folder. The row names the variable even when the two
                // name the same folder.
                let chosen = chosen.is_some_and(|chosen| Path::new(chosen) == install.root);
                if chosen && !set_by_env {
                    "chosen".to_string()
                } else {
                    format!("set by {var}")
                }
            }
        };
        let workshop = install
            .workshop_note()
            .map_or_else(String::new, |note| format!("\n{note}"));
        return (
            format!("{}  ({how}){workshop}", install.root.display()),
            FOUND,
        );
    }
    match discovery.refusal(game) {
        // Locate and Type are disabled for this game, so the player can
        // fix its folder only by changing the variable.
        Some(refusal) if set_by_env => {
            let var = game.env_var();
            (
                format!(
                    "{}  (set by {var}): {}\nA folder cannot be picked here while {var} is set. \
                     Change {var} or remove it to use another folder.",
                    refusal.path.display(),
                    refusal.reason
                ),
                REFUSED,
            )
        }
        Some(refusal) => (
            format!("{}: {}", refusal.path.display(), refusal.reason),
            REFUSED,
        ),
        None => (
            "Not found. Locate the folder it is installed in.".to_string(),
            MISSING,
        ),
    }
}

/// The screen built again from the state, when it changed.
fn build(
    mut commands: Commands,
    mut setup: ResMut<Setup>,
    roots: Query<Entity, With<Root>>,
    cameras: Query<(Entity, Has<CompositingSpace>), With<Camera2d>>,
) {
    // The scene's camera (`scene::spawn_camera`), named: headless it draws
    // into an image, which no camera is the UI's by default. It blends in
    // gamma space for KOTOR's screens; Bevy's UI wants its colours linear.
    let Some((camera, gamma)) = cameras.iter().next() else {
        return;
    };
    if gamma {
        commands.entity(camera).remove::<CompositingSpace>();
    }
    if !setup.dirty {
        return;
    }
    setup.dirty = false;
    let count = setup.acts().len();
    setup.focus = setup.focus.min(count.saturating_sub(1));
    for root in &roots {
        commands.entity(root).despawn();
    }
    let setup = &*setup;
    commands
        .spawn((
            Root,
            UiTargetCamera(camera),
            Node {
                width: percent(100),
                height: percent(100),
                justify_content: JustifyContent::Center,
                align_items: AlignItems::Center,
                ..default()
            },
        ))
        .with_children(|screen| {
            screen
                .spawn(Node {
                    width: percent(100),
                    max_width: px(960),
                    flex_direction: FlexDirection::Column,
                    padding: UiRect::all(px(32)),
                    row_gap: px(14),
                    ..default()
                })
                .with_children(|page| {
                    page.spawn(text("kjk", 40.0, TEXT));
                    page.spawn(text(
                        "kjk needs your own copies of three games. It never changes their files.",
                        17.0,
                        DIM,
                    ));
                    for (game, name, role) in GAMES {
                        game_row(page, setup, game, name, role);
                    }
                    footer(page, setup);
                });
        });
}

fn game_row(page: &mut ChildSpawnerCommands, setup: &Setup, game: Game, name: &str, role: &str) {
    let (status, colour) = status(setup, game, Setup::chosen(game).as_deref());
    let choosing = matches!(setup.phase, Phase::Choosing | Phase::Failed(_));
    page.spawn((
        Node {
            flex_direction: FlexDirection::Column,
            padding: UiRect::all(px(16)),
            row_gap: px(6),
            border: UiRect::all(px(1)),
            border_radius: BorderRadius::all(px(8)),
            ..default()
        },
        BackgroundColor(PANEL),
        BorderColor::all(EDGE),
    ))
    .with_children(|card| {
        card.spawn(Node {
            justify_content: JustifyContent::SpaceBetween,
            align_items: AlignItems::Center,
            column_gap: px(12),
            ..default()
        })
        .with_children(|top| {
            top.spawn(Node {
                flex_direction: FlexDirection::Column,
                row_gap: px(3),
                flex_shrink: 1.0,
                ..default()
            })
            .with_children(|words| {
                words.spawn(text(name, 21.0, TEXT));
                words.spawn(text(role, 15.0, DIM));
            });
            if choosing && setup.editing.is_none() {
                top.spawn(Node {
                    column_gap: px(8),
                    flex_shrink: 0.0,
                    ..default()
                })
                .with_children(|buttons| {
                    if setup.pickable(game) {
                        buttons.spawn(button(Act::Locate(game), "Locate..."));
                        buttons.spawn(button(Act::Type(game), "Type path"));
                    } else {
                        buttons.spawn(disabled_button("Locate..."));
                        buttons.spawn(disabled_button("Type path"));
                    }
                });
            }
        });
        card.spawn(text(status, 15.0, colour));
        if let Some(refused) = setup.refused(game) {
            card.spawn(text(
                format!(
                    "{} was not taken: {}",
                    refused.path.display(),
                    refused.reason
                ),
                15.0,
                REFUSED,
            ));
        }
        if setup.editing == Some(game) {
            // A folder typed and refused comes back to be put right.
            let current = setup
                .refused(game)
                .map(|refused| refused.path.display().to_string())
                .or_else(|| {
                    setup
                        .discovery
                        .get(game)
                        .map(|install| install.root.display().to_string())
                })
                .or_else(|| Setup::chosen(game))
                .unwrap_or_else(String::new);
            card.spawn((
                PathField,
                Node {
                    width: percent(100),
                    padding: UiRect::all(px(8)),
                    border: UiRect::all(px(2)),
                    border_radius: BorderRadius::all(px(4)),
                    ..default()
                },
                EditableText::new(current),
                TextLayout::no_wrap(),
                TextFont::from_font_size(17.0),
                TextColor(TEXT),
                TextCursorStyle::default(),
                BackgroundColor(BACKGROUND),
                BorderColor::all(ACCENT),
                AutoFocus,
            ));
            card.spawn(Node {
                column_gap: px(8),
                align_items: AlignItems::Center,
                ..default()
            })
            .with_children(|buttons| {
                buttons.spawn(button(Act::Accept, "Use this folder"));
                buttons.spawn(button(Act::Cancel, "Cancel"));
                buttons.spawn(text("Enter to use it, Escape to cancel", 14.0, DIM));
            });
        }
    });
}

fn footer(page: &mut ChildSpawnerCommands, setup: &Setup) {
    let store = store::Store::open()
        .map(|store| store.root().display().to_string())
        .unwrap_or_else(|| "no store folder (set KJK_STORE)".to_string());
    match &setup.phase {
        Phase::Choosing | Phase::Failed(_) => {
            if let Phase::Failed(why) = &setup.phase {
                page.spawn(text(format!("The import stopped: {why}"), 16.0, REFUSED));
            }
            let note = if setup.all_found() {
                format!(
                    "Every game is found. Next, KOTOR's shared data is read once into {store} \
                     (a few seconds; later starts skip it)."
                )
            } else {
                "Locate each game that was not found. Steam and GOG installs are found by \
                 themselves."
                    .to_string()
            };
            page.spawn(text(note, 15.0, DIM));
            page.spawn(Node {
                column_gap: px(10),
                margin: UiRect::top(px(6)),
                ..default()
            })
            .with_children(|buttons| {
                if setup.editing.is_none() {
                    if setup.all_found() {
                        let label = if matches!(setup.phase, Phase::Failed(_)) {
                            "Try again"
                        } else {
                            "Import and play"
                        };
                        buttons.spawn(button(Act::Start, label));
                    }
                    buttons.spawn(button(Act::Quit, "Quit"));
                }
            });
            page.spawn(text(
                "Mouse, keyboard (arrows, Tab, Enter) or gamepad (D-pad, A).",
                13.0,
                DIM,
            ));
        }
        Phase::Importing | Phase::Ready(_) => {
            page.spawn(Node {
                flex_direction: FlexDirection::Column,
                row_gap: px(4),
                margin: UiRect::top(px(6)),
                ..default()
            })
            .with_children(|log| {
                for (line, detail) in &setup.lines {
                    if *detail {
                        log.spawn(text(format!("    {line}"), 13.0, DIM));
                    } else {
                        log.spawn(text(line.clone(), 16.0, TEXT));
                    }
                }
            });
            let (line, colour) = match setup.phase {
                Phase::Ready(_) => ("Ready. Starting the game...", FOUND),
                _ => ("Importing...", ACCENT),
            };
            page.spawn(text(line, 18.0, colour));
        }
    }
}

/// Mouse: a button hovered takes the focus; pressed, it acts.
fn pointer(mut setup: ResMut<Setup>, buttons: Query<(&Interaction, &Act), Changed<Interaction>>) {
    for (interaction, act) in &buttons {
        match interaction {
            Interaction::Pressed => setup.pending.push(*act),
            Interaction::Hovered => {
                if let Some(at) = setup.acts().iter().position(|known| known == act) {
                    setup.focus = at;
                }
            }
            Interaction::None => {}
        }
    }
}

/// Keys and gamepads: focus moves through the buttons and the focused one
/// acts; while a folder is typed, Enter takes it and Escape leaves it.
fn navigate(
    mut setup: ResMut<Setup>,
    keys: Res<ButtonInput<KeyCode>>,
    gamepads: crate::pad::Pads,
    mut stick_was: Local<f32>,
) {
    if setup.editing.is_some() {
        let pad = |button| gamepads.iter().any(|(pad, _)| pad.just_pressed(button));
        if keys.just_pressed(KeyCode::Enter) || keys.just_pressed(KeyCode::NumpadEnter) {
            setup.pending.push(Act::Accept);
        } else if keys.just_pressed(KeyCode::Escape) || pad(GamepadButton::East) {
            setup.pending.push(Act::Cancel);
        } else if pad(GamepadButton::South) {
            setup.pending.push(Act::Accept);
        }
        return;
    }
    let acts = setup.acts();
    if acts.is_empty() {
        return;
    }
    let shift = keys.pressed(KeyCode::ShiftLeft) || keys.pressed(KeyCode::ShiftRight);
    let mut step: i32 = 0;
    let mut press = false;
    if keys.just_pressed(KeyCode::ArrowUp)
        || keys.just_pressed(KeyCode::ArrowLeft)
        || (shift && keys.just_pressed(KeyCode::Tab))
    {
        step = -1;
    } else if keys.just_pressed(KeyCode::ArrowDown)
        || keys.just_pressed(KeyCode::ArrowRight)
        || keys.just_pressed(KeyCode::Tab)
    {
        step = 1;
    }
    if keys.just_pressed(KeyCode::Enter)
        || keys.just_pressed(KeyCode::NumpadEnter)
        || keys.just_pressed(KeyCode::Space)
    {
        press = true;
    }
    let mut stick = 0.0f32;
    for (pad, sticks) in &gamepads {
        if pad.just_pressed(GamepadButton::DPadUp) || pad.just_pressed(GamepadButton::DPadLeft) {
            step = -1;
        }
        if pad.just_pressed(GamepadButton::DPadDown) || pad.just_pressed(GamepadButton::DPadRight) {
            step = 1;
        }
        if pad.just_pressed(GamepadButton::South) {
            press = true;
        }
        if stick.abs() < sticks.left.y.abs() {
            stick = sticks.left.y;
        }
    }
    // The stick moves the focus once each time it is pushed past half.
    let was = *stick_was;
    *stick_was = stick;
    if stick > 0.5 && was <= 0.5 {
        step = -1;
    } else if stick < -0.5 && was >= -0.5 {
        step = 1;
    }
    let count = acts.len() as i32;
    setup.focus = (setup.focus as i32 + step).rem_euclid(count) as usize;
    if press {
        let focused = acts[setup.focus];
        setup.pending.push(focused);
    }
}

/// The buttons pressed this frame acted on. On the main thread: the
/// platform's folder dialog wants it (macOS).
fn act(
    mut setup: ResMut<Setup>,
    fields: Query<&EditableText, With<PathField>>,
    headless: Res<crate::scene::Headless>,
    mut exit: MessageWriter<AppExit>,
    _main_thread: NonSendMarker,
) {
    let pending = std::mem::take(&mut setup.pending);
    for act in pending {
        info!(target: "setup", ?act, "pressed");
        match act {
            // A game set by its variable has no Locate or Type on the
            // screen. A press that comes anyway does nothing.
            Act::Locate(game) | Act::Type(game) if !setup.pickable(game) => {}
            Act::Locate(game) => {
                if headless.0 {
                    continue;
                }
                let name = GAMES
                    .iter()
                    .find(|(known, _, _)| *known == game)
                    .map_or("the game", |(_, name, _)| *name);
                let mut dialog =
                    rfd::FileDialog::new().set_title(format!("The folder {name} is installed in"));
                if let Some(start) = start_folder(&setup.discovery, game) {
                    dialog = dialog.set_directory(start);
                }
                if let Some(folder) = dialog.pick_folder() {
                    setup.choose(game, &folder);
                }
            }
            Act::Type(game) => {
                setup.editing = Some(game);
                setup.focus = 0;
                setup.dirty = true;
            }
            Act::Accept => {
                let typed = fields.iter().next().map(|field| field.value().to_string());
                if let (Some(game), Some(typed)) = (setup.editing, typed) {
                    let typed = typed.trim().trim_matches('"');
                    if !typed.is_empty() {
                        setup.choose(game, Path::new(typed));
                    }
                }
                setup.editing = None;
                setup.dirty = true;
            }
            Act::Cancel => {
                setup.editing = None;
                setup.dirty = true;
            }
            Act::Start => {
                if !setup.all_found() || setup.job.is_some() {
                    continue;
                }
                let (sender, receiver) = channel();
                std::thread::spawn(move || {
                    let result = import(&sender);
                    let _ = sender.send(Step::Done(result));
                });
                setup.job = Some(Mutex::new(receiver));
                setup.lines.clear();
                setup.phase = Phase::Importing;
                setup.dirty = true;
            }
            Act::Quit => {
                exit.write(AppExit::Success);
            }
        }
    }
}

/// Where the folder dialog opens for `game`: its folder, else the folder of
/// another game found (the same store's library, likely), else none.
fn start_folder(discovery: &Discovery, game: Game) -> Option<PathBuf> {
    if let Some(install) = discovery.get(game) {
        return Some(install.root.clone());
    }
    discovery
        .installs
        .first()
        .and_then(|install| install.root.parent().map(Path::to_path_buf))
}

/// The import's steps as they come; at its end, Ready (the setup done) or
/// why not; Ready's time up, the program starts again.
fn follow(mut setup: ResMut<Setup>, time: Res<Time>, mut exit: MessageWriter<AppExit>) {
    if let Phase::Ready(left) = &mut setup.phase {
        *left -= time.delta_secs();
        if *left <= 0.0 {
            FINISHED.store(true, Ordering::Release);
            exit.write(AppExit::Success);
        }
        return;
    }
    let Some(job) = &setup.job else {
        return;
    };
    let steps: Vec<Step> = job
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .try_iter()
        .collect();
    for step in steps {
        setup.dirty = true;
        match step {
            Step::Begin(line) => setup.lines.push((line, false)),
            Step::Detail(line) => setup.lines.push((line, true)),
            Step::Done(Ok(())) => {
                setup.job = None;
                Settings::load().apply(DONE, "1");
                info!(target: "setup", "done");
                setup.phase = Phase::Ready(READY_SECONDS);
            }
            Step::Done(Err(why)) => {
                setup.job = None;
                warn!(target: "setup", %why, "the import stopped");
                setup.discovery = crate::discover();
                setup.phase = Phase::Failed(why);
            }
        }
    }
}

/// The import, on its thread: the other two games opened (a broken install
/// is told now, not in the menu), then KOTOR's shared data made into the
/// store.
fn import(sender: &Sender<Step>) -> Result<(), String> {
    let begin = |line: &str| {
        let _ = sender.send(Step::Begin(line.to_string()));
    };
    let detail = |line: String| {
        let _ = sender.send(Step::Detail(line));
    };
    let discovery = crate::discover();
    begin("Reading Jedi Academy's files");
    let ja = crate::installs::open(&discovery, Game::JediAcademy)?;
    detail(format!("{} files", ja.index.len()));
    begin("Reading KOTOR II's files");
    let k2 = crate::installs::open(&discovery, Game::Kotor2)?;
    k2.base()?;
    detail(format!("{} files", k2.index.len()));
    begin("Reading KOTOR's files and its templates and voices (the first time takes longest)");
    let anims = Arc::new(sim::motion::AnimTable::stand_in());
    let installer = crate::lifecycle::Installer::without_import(&discovery, Game::Kotor1, anims)?;
    crate::import_verbs::prepare(&installer, false, &mut |line| detail(line))?;
    Ok(())
}

/// The buttons painted for the focus and the pointer.
fn paint(
    setup: Res<Setup>,
    mut buttons: Query<(&Act, &Interaction, &mut BackgroundColor, &mut BorderColor)>,
) {
    let acts = setup.acts();
    let focused = acts.get(setup.focus).copied();
    for (act, interaction, mut background, mut border) in &mut buttons {
        let focus = Some(*act) == focused;
        *border = BorderColor::all(if focus { ACCENT } else { EDGE });
        background.0 = match interaction {
            Interaction::Pressed => ACCENT.darker(0.35),
            _ if focus => PANEL.lighter(0.06),
            _ => PANEL,
        };
    }
}

/// The probes' names (`probes`).
#[cfg(feature = "probes")]
const PICKS: [&str; 6] = [
    "a_refused_pick_is_shown_not_saved",
    "a_pick_of_the_game_is_saved",
    "a_saved_folder_that_breaks_is_refused",
    "a_refused_pick_keeps_the_saved_folder",
    "a_pick_is_checked_as_it_is_saved",
    "a_bare_drive_is_its_root",
];

/// The names of the probes of a game set by its variable (`probes`).
#[cfg(feature = "probes")]
const VARIABLES: [&str; 4] = [
    "a_variable_disables_its_pick",
    "a_refused_variable_is_named",
    "a_variable_that_is_the_pick_is_shown_as_the_variable",
    "a_blank_variable_leaves_the_pick",
];

/// Folders picked in the setup (`Setup::choose_in`), on a KOTOR install
/// made up in a temporary folder, with a settings file of its own. A pick
/// that is not KOTOR is shown and not saved, and the install found in
/// Steam stays in use. A pick that is KOTOR is saved and used, and the
/// refusal before it goes. A saved folder that stops being an install is
/// refused and not replaced, and a refused pick after it leaves it saved.
/// An install whose folder name ends in a space is checked as the setup
/// saves it, trimmed: refused where the space is kept (Linux), saved and
/// used where the folder system drops it (Windows, from the last name of a
/// path only, so the install is made in the folder it makes). A bare drive
/// typed (`C:`, the drive of that install, while it is the current folder)
/// is checked and saved as the drive's root (`C:\`), not as the current
/// folder of the drive (Windows); on Linux `C:` is a folder name, checked
/// as it is. A drive with a folder after it (`C:Games`) is shown as typed
/// and never saved.
///
/// Then KOTOR's variable is set (`Setup::set_by_env`, never this
/// process's environment). KOTOR's Locate and Type are drawn without a
/// button, the focus passes them by, and a press of them does nothing,
/// while Jedi Academy's and KOTOR II's still work. A folder the variable
/// names that is not KOTOR is shown with the variable's name. A variable
/// that names the saved folder is shown as set by the variable. A blank
/// variable does not lock the pick, and the folder chosen in the setup, or
/// else the one `.env` names, is found in its place (`crate::variable`).
/// Blank `KJK_WORKSHOP` and `KJK_JA_MOD` are read as they are. No
/// installs.
#[cfg(feature = "probes")]
pub fn probes() -> sim::probe::Checks {
    let folder = std::env::temp_dir().join(format!("kjk-setup-picks-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    let mut checks = picks(&folder).unwrap_or_else(|why| sim::probe::failed(PICKS, why));
    checks.extend(variables(&folder).unwrap_or_else(|why| sim::probe::failed(VARIABLES, why)));
    let _ = std::fs::remove_dir_all(&folder);
    checks
}

/// KOTOR set by its variable, beside Jedi Academy and KOTOR II with none
/// (`probes`).
#[cfg(feature = "probes")]
fn variables(folder: &Path) -> Result<sim::probe::Checks, String> {
    use bevy::ecs::system::RunSystemOnce as _;
    use sim::probe::check;
    let game = Game::Kotor1;
    let var = game.env_var();
    let (set, wrong) = (folder.join("variable"), folder.join("variable-wrong"));
    for dir in [set.join("modules"), wrong.clone()] {
        std::fs::create_dir_all(dir).map_err(|error| error.to_string())?;
    }
    for name in ["chitin.key", "dialog.tlk"] {
        std::fs::write(set.join(name), b"").map_err(|error| error.to_string())?;
    }
    // KOTOR found where its variable names, with the variable set or not.
    let found = |set_by_env: Vec<Game>| -> Result<Setup, String> {
        let installs = vec![vfs::install_at(game, &set)?];
        let discovery = Discovery {
            installs,
            refusals: Vec::new(),
        };
        Ok(Setup::new(discovery, set_by_env))
    };

    // The screen built, and Type pressed for KOTOR and for Jedi Academy,
    // through the setup's own systems.
    let mut app = App::new();
    app.insert_resource(crate::scene::Headless(true))
        .insert_resource(found(vec![game])?);
    let world = app.world_mut();
    world.spawn(Camera2d);
    world
        .run_system_once(build)
        .map_err(|error| error.to_string())?;
    let focus_order = world.resource::<Setup>().acts();
    let pressable: Vec<Act> = world
        .query_filtered::<&Act, With<Button>>()
        .iter(world)
        .copied()
        .collect();
    let locates: Vec<Entity> = world
        .query::<(&Text, &ChildOf)>()
        .iter(world)
        .filter(|(label, _)| label.0 == "Locate...")
        .map(|(_, parent)| parent.parent())
        .collect();
    let locates_pressable = locates
        .iter()
        .filter(|locate| world.get::<Button>(**locate).is_some())
        .count();
    let mut typing = Vec::new();
    for pressed in [game, Game::JediAcademy] {
        world
            .resource_mut::<Setup>()
            .pending
            .push(Act::Type(pressed));
        world
            .run_system_once(act)
            .map_err(|error| error.to_string())?;
        typing.push(world.resource_mut::<Setup>().editing.take());
    }
    let kotor = [Act::Locate(game), Act::Type(game)];
    let others: Vec<Act> = [Game::JediAcademy, Game::Kotor2]
        .into_iter()
        .flat_map(|other| [Act::Locate(other), Act::Type(other)])
        .collect();
    let disabled = check(
        kotor
            .iter()
            .all(|act| !focus_order.contains(act) && !pressable.contains(act))
            && others
                .iter()
                .all(|act| focus_order.contains(act) && pressable.contains(act))
            && locates.len() == 3
            && locates_pressable == 2
            && typing == [None, Some(Game::JediAcademy)],
        format!(
            "focus order {focus_order:?}, buttons {pressable:?}, {} Locate shown and \
             {locates_pressable} pressable, typing after each press {typing:?}",
            locates.len()
        ),
    );

    // KOTOR's variable names a folder that is not KOTOR. The same refusal
    // of a saved folder, with no variable set, keeps its plain line.
    let refused = |set_by_env: Vec<Game>| {
        let discovery = vfs::discover(|name| (name == var).then(|| wrong.display().to_string()));
        Setup::new(discovery, set_by_env)
    };
    let (line, colour) = status(&refused(vec![game]), game, None);
    let (saved_line, _) = status(&refused(Vec::new()), game, None);
    let named = check(
        colour == REFUSED
            && line.starts_with(&format!(
                "{}  (set by {var}): not a KOTOR install",
                wrong.display()
            ))
            && line.contains(&format!("Change {var} or remove it"))
            && !saved_line.contains(var),
        format!("shown {line:?}, and {saved_line:?} with no variable set"),
    );

    // The variable and the saved folder name the same folder.
    let chosen = set.display().to_string();
    let (by_variable, _) = status(&found(vec![game])?, game, Some(&chosen));
    let (by_pick, _) = status(&found(Vec::new())?, game, Some(&chosen));
    let shown_as_variable = check(
        by_variable.lines().next() == Some(format!("{chosen}  (set by {var})").as_str())
            && by_pick.lines().next() == Some(format!("{chosen}  (chosen)").as_str()),
        format!("shown {by_variable:?} with the variable set, and {by_pick:?} with none"),
    );

    // KOTOR's variable is blank in the environment, as are `KJK_WORKSHOP`
    // and `KJK_JA_MOD`. KOTOR's folder is chosen in the setup, or named in
    // `.env` alone.
    use std::collections::HashMap;
    let blank = |name: &str| {
        [var, vfs::WORKSHOP_VAR, vfs::JA_MOD_VAR]
            .contains(&name)
            .then(|| " ".to_string())
    };
    let none = HashMap::new();
    let saved = HashMap::from([
        (var.to_string(), chosen.clone()),
        (vfs::JA_MOD_VAR.to_string(), "mod".to_string()),
    ]);
    let env_file = HashMap::from([
        (var.to_string(), chosen.clone()),
        (vfs::WORKSHOP_VAR.to_string(), "off".to_string()),
    ]);
    let in_use = |saved: &HashMap<String, String>, env_file: &HashMap<String, String>| {
        vfs::discover(|name| crate::variable(name, blank, saved, env_file))
            .get(game)
            .map(|install| install.root.clone())
    };
    let (from_pick, from_env_file) = (in_use(&saved, &none), in_use(&none, &env_file));
    let workshop = crate::variable(vfs::WORKSHOP_VAR, blank, &none, &env_file);
    let ja_mod = crate::variable(vfs::JA_MOD_VAR, blank, &saved, &none);
    let locked = set_by_environment(blank);
    let blank_leaves_pick = check(
        from_pick.as_ref() == Some(&set)
            && from_env_file.as_ref() == Some(&set)
            && workshop.as_deref() == Some(" ")
            && ja_mod.as_deref() == Some(" ")
            && locked.is_empty(),
        format!(
            "in use {from_pick:?} with a chosen folder and {from_env_file:?} with .env, \
             KJK_WORKSHOP {workshop:?}, KJK_JA_MOD {ja_mod:?}, locked {locked:?}"
        ),
    );
    Ok(VARIABLES
        .into_iter()
        .zip([disabled, named, shown_as_variable, blank_leaves_pick])
        .collect())
}

#[cfg(feature = "probes")]
fn picks(folder: &Path) -> Result<sim::probe::Checks, String> {
    use sim::probe::check;
    let game = Game::Kotor1;
    let (found, wrong) = (folder.join("found"), folder.join("wrong"));
    let file = folder.join("settings.json");
    for dir in [found.join("modules"), wrong.clone()] {
        std::fs::create_dir_all(dir).map_err(|error| error.to_string())?;
    }
    for name in ["chitin.key", "dialog.tlk"] {
        std::fs::write(found.join(name), b"").map_err(|error| error.to_string())?;
    }
    // The folder the settings file keeps, and the games found from it alone.
    let saved = || {
        Settings::load_from(Some(file.clone()))
            .value(&install_key(game))
            .map(PathBuf::from)
    };
    let discover = || {
        let saved = saved().map(|path| path.display().to_string());
        vfs::discover(|name| saved.clone().filter(|_| name == game.env_var()))
    };
    // What the game's row shows: the install in use and how it was found,
    // and the folder picked that was not taken.
    let shown = |setup: &Setup| {
        let install = setup.discovery.get(game);
        let refused = setup.refused(game);
        (
            install.map(|install| (install.root.clone(), install.source.clone())),
            refused.map(|refused| (refused.path.clone(), refused.reason.clone())),
        )
    };
    let steam = Source::SteamLibrary(folder.to_path_buf());
    let chosen = Source::Env(game.env_var());
    let mut install = vfs::install_at(game, &found)?;
    install.source = steam.clone();
    let mut setup = Setup::new(
        Discovery {
            installs: vec![install],
            refusals: Vec::new(),
        },
        Vec::new(),
    );
    let mut settings = Settings::load_from(Some(file.clone()));

    setup.choose_in(game, &wrong, &mut settings, discover);
    let (in_use, refused) = shown(&setup);
    let refused_pick = check(
        saved().is_none()
            && in_use == Some((found.clone(), steam))
            && refused.as_ref().is_some_and(|(path, reason)| {
                *path == wrong && reason.starts_with("not a KOTOR install")
            }),
        format!("saved {:?}, in use {in_use:?}, shown {refused:?}", saved()),
    );

    setup.choose_in(game, &found, &mut settings, discover);
    let (in_use, refused) = shown(&setup);
    let good_pick = check(
        saved().as_ref() == Some(&found)
            && in_use == Some((found.clone(), chosen.clone()))
            && refused.is_none(),
        format!("saved {:?}, in use {in_use:?}, shown {refused:?}", saved()),
    );

    std::fs::remove_file(found.join("chitin.key")).map_err(|error| error.to_string())?;
    setup.discovery = discover();
    let (line, colour) = status(&setup, game, None);
    let broken = setup
        .discovery
        .refusal(game)
        .map(|refusal| (refusal.path.clone(), refusal.source.clone()));
    let broken_refused = check(
        setup.discovery.get(game).is_none()
            && broken == Some((found.clone(), chosen))
            && colour == REFUSED
            && line.ends_with("missing chitin.key"),
        format!("found again {broken:?}, shown {line:?}"),
    );

    setup.choose_in(game, &wrong, &mut settings, discover);
    let (in_use, refused) = shown(&setup);
    let (line, colour) = status(&setup, game, None);
    let broken_kept = check(
        saved().as_ref() == Some(&found)
            && in_use.is_none()
            && colour == REFUSED
            && line.starts_with(&found.display().to_string())
            && refused.as_ref().is_some_and(|(path, _)| *path == wrong),
        format!("saved {:?}, shown {line:?} and {refused:?}", saved()),
    );

    // The setup saves the folder trimmed, as `discover` reads it back. The
    // install goes in the folder made for `spaced `: Windows drops the space
    // from the last name of a path only, so it makes `spaced`, and
    // `spaced \modules` names a folder that is not there.
    let (spaced, trimmed) = (folder.join("spaced "), folder.join("spaced"));
    std::fs::create_dir(&spaced).map_err(|error| error.to_string())?;
    let space_kept = !trimmed.exists();
    let made = if space_kept { &spaced } else { &trimmed };
    std::fs::create_dir(made.join("modules")).map_err(|error| error.to_string())?;
    for name in ["chitin.key", "dialog.tlk"] {
        std::fs::write(made.join(name), b"").map_err(|error| error.to_string())?;
    }
    setup.choose_in(game, &spaced, &mut settings, discover);
    let (in_use, refused) = shown(&setup);
    let checked_as_saved = check(
        if space_kept {
            saved().as_ref() == Some(&found)
                && in_use.is_none()
                && refused.as_ref().is_some_and(|(path, _)| *path == trimmed)
        } else {
            saved().as_ref() == Some(&trimmed)
                && in_use == Some((trimmed.clone(), Source::Env(game.env_var())))
                && refused.is_none()
        },
        format!(
            "space kept {space_kept}, saved {:?}, in use {in_use:?}, shown {refused:?}",
            saved()
        ),
    );

    // A bare drive is the drive's root, not its current folder: typed while
    // the install just made (`found` is broken by now) is the current
    // folder, the install must not be what is checked and saved. The root
    // is refused, or saved where it is an install itself. A drive with a
    // folder after it (`C:Games`) is checked and shown as typed. A temporary
    // folder on no drive (a share, or a `\\?\` path) types `C:`, whose root
    // is `C:\` on Windows and which is a folder name elsewhere.
    let (typed, root) = match made.components().next() {
        Some(std::path::Component::Prefix(prefix)) if matches!(prefix.kind(), Prefix::Disk(_)) => {
            let drive = prefix.as_os_str().to_string_lossy().into_owned();
            (drive.clone(), PathBuf::from(drive + "\\"))
        }
        _ => {
            let root = if cfg!(windows) { "C:\\" } else { "C:" };
            ("C:".to_string(), PathBuf::from(root))
        }
    };
    let with_folder = PathBuf::from(format!("{typed}Games"));
    let before = saved();
    let here = std::env::current_dir().map_err(|error| error.to_string())?;
    std::env::set_current_dir(made).map_err(|error| error.to_string())?;
    setup.choose_in(game, Path::new(&typed), &mut settings, discover);
    let root_installed = vfs::install_at(game, &root).is_ok();
    let (_, refused) = shown(&setup);
    let after_drive = saved();
    setup.choose_in(game, &with_folder, &mut settings, discover);
    std::env::set_current_dir(here).map_err(|error| error.to_string())?;
    let (_, folder_refused) = shown(&setup);
    let drive_as_root = if root_installed {
        after_drive.as_ref() == Some(&root) && refused.is_none()
    } else {
        after_drive == before && refused.as_ref().is_some_and(|(path, _)| *path == root)
    };
    let folder_as_typed = saved() == after_drive
        && folder_refused
            .as_ref()
            .is_some_and(|(path, _)| *path == with_folder);
    let bare_drive = check(
        drive_as_root && folder_as_typed,
        format!(
            "typed {typed:?}, root {root:?} an install {root_installed}, saved {after_drive:?}, shown {refused:?}; typed {with_folder:?}, saved {:?}, shown {folder_refused:?}",
            saved()
        ),
    );
    Ok(PICKS
        .into_iter()
        .zip([
            refused_pick,
            good_pick,
            broken_refused,
            broken_kept,
            checked_as_saved,
            bare_drive,
        ])
        .collect())
}
