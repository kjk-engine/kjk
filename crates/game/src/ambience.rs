//! The world's own sound (I20, `docs/SOUND.md`, "What plays when"), from
//! the presented snapshots and the area's files, render side only:
//!
//! - **music**: the area's day track (its night track in an area that is
//!   night), first after the area's `MusicDelay` once the area is
//!   entered, played through, then again that long after it ends
//!   (`asset_odyssey::sound::Song`); the rule `world.area_music.wait_ms`
//!   caps the wait;
//! - **battle music** while the area's battle flag is up
//!   (`battle_music`: a script's, or a seat's body in a fight with a foe
//!   near, until 10 s after its last blow), faded in over the music; when
//!   it drops it fades and one of its stingers plays, then the music
//!   begins again;
//! - **ambience**: the area's loop, at its volume;
//! - **a conversation's music** (its DLG's `AmbientTrack`, `TalkMusic`):
//!   played through once from when the conversation begins, unless the
//!   next one begins, the area is left or a movie plays first;
//! - what scripts set (`snapshot::AreaSound`) wins over the area's: a
//!   track started or stopped, changed, its volume;
//! - **sound objects** (UTS): looping ones held where they stand, the
//!   rest one sound after another (at random or in order) with their
//!   interval, volume and pitch varied, each falling off from its near to
//!   its far distance; on or off as placed or as scripts switch them;
//! - **doors and containers**: their opened and closed sounds when the
//!   snapshot shows them open or close; one play made (remains, a script's)
//!   by its placeable appearance's (remains rummaged: `pl_corpse_open`);
//! - **footsteps**: a character's, each time its footstep cycle (`move_body`'s
//!   `footstep_cycle`, moving as it walks or runs) passes a quarter, as Quake's
//!   player steps: one of its appearance's three for the floor
//!   under it (traced: the walkmesh face's `surfacemat.2da` row), at its
//!   soles; a rolling or hovering droid's sound held while it moves. One
//!   standing still steps where its KOTOR clip's own `snd_Footstep` events
//!   fall (`ClipSteps`: a cutscene's stunt, a script's clip), as the
//!   executable's walk and run clips step.
//!   Players walk with row 0 (`Soft`, a human's).
//! - **scripts' sounds** (`PlaySound`, `sim::notice::Sound`): each once,
//!   at and with the object that played it (the module's and the area's
//!   everywhere alike), as soon as its file is read.
//!
//! Before a game, the menu's music of the game the menu is on, looped. K1's
//! main menu plays `mus_theme_cult` and its character creation
//! `mus_theme_rep` (as reone and xoreos). K2's main menu plays `mus_sion`
//! and its character creation the `classsel` row of `loadscreens.2da`. Under
//! the credits (`ui::screens::credits`), their `credits` alone, looped.
//!
//! Nothing plays while a movie does (`movie_view::Showing`). The area's
//! sound and every file it plays (its objects', its footsteps', its music,
//! battle music, stingers and ambience) are read with its scene as the
//! module loads (`Preread`, `lifecycle::Installer`), the clips decoded and
//! the beds kept coded (`Keep`), so the world's first frame plays them; a
//! swap whose scene does not carry them (an install with nothing to draw)
//! has them read on a thread of the view's own. A track a script switches to is read when first asked for.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};

use asset_ja::fx::Rng;
use asset_odyssey::sound::{AreaSound, Emitter, Group, Moves, Song, Tables, Voice};
use audio::{Bed, Bus, Clip, Falloff, Stream};
use bevy::prelude::*;
use sim::module::ObjectKind;
use sim::{Instances, Kind, Snapshot, Track, look, sound};
use vfs::Game;
use vfs::resolver::Resolver;

use crate::behind::People;
use crate::doorway_walls::WallsBehind;
use crate::installs::Install;
use crate::scene::PrimaryScene;
use crate::sim_host::{OwnSeat, PresentedSnapshot, SceneSwap, view_ms};
use crate::sound::{Added, Beds, Cue, Cues, Forget, Hold, Loops, Sounding};
use collision::{Contents, Extents};

const UNIT: f32 = asset_ja::UNIT;
/// The music's gain with no area's tables read (the menu's, the credits'):
/// `Streams_Music`'s volume over `Non_Player_Chat`'s in both games'
/// `prioritygroups.2da` (64 and 90), as `group_bed` gives it.
const MENU_MUSIC_GAIN: f32 = audio::spatial::EAR_SHARE * 64.0 / 90.0;
/// A footstep's gain; how far down the floor is looked for under a
/// character's box origin, and how far above its soles that is (units);
/// the speed (units a second) below which nothing steps or rolls.
const STEP: f32 = 0.6;
const FLOOR: f32 = 64.0;
const SOLES: f32 = 24.0;
const STILL: f32 = 5.0;
/// `footstepsounds.2da`'s humanoid rows, whose steps are JA's
/// (`ja_footsteps`).
const SOFT: u8 = 0;
const HARD: u8 = 1;
/// The ground speed a step is a running one from (units a second; JA runs
/// at 250 and walks at half that or less).
const RUNNING: f32 = 180.0;
/// Players' footstep row (`Soft`).
const PLAYER_STEPS: u8 = 0;
/// How long the music and the ambience take to fade in or out, and the
/// battle music (ms).
const FADE: f64 = 1000.0;
const BATTLE_FADE: f64 = 1500.0;
/// The music played through, the battle music looped, the stinger at once.
const SONG: Bed = Bed {
    bus: Bus::Music,
    gain: MENU_MUSIC_GAIN,
    looping: false,
    fade: FADE,
    way: None,
    at: None,
};
const BATTLE: Bed = Bed {
    bus: Bus::Music,
    gain: MENU_MUSIC_GAIN,
    looping: true,
    fade: BATTLE_FADE,
    way: None,
    at: None,
};
const STINGER: Bed = Bed {
    bus: Bus::Music,
    gain: MENU_MUSIC_GAIN,
    looping: false,
    fade: 0.0,
    way: None,
    at: None,
};
/// A conversation's music (`TalkMusic`), played through once.
const TALK_MUSIC: Bed = Bed {
    bus: Bus::Music,
    gain: 0.0,
    looping: false,
    fade: FADE,
    way: None,
    at: None,
};
/// The area's ambience, looped.
const AMBIENT: Bed = Bed {
    bus: Bus::Effects,
    gain: 0.0,
    looping: true,
    fade: FADE,
    way: None,
    at: None,
};

pub struct AmbiencePlugin;

impl Plugin for AmbiencePlugin {
    fn build(&self, app: &mut App) {
        let in_game = resource_exists::<PresentedSnapshot>.and_then(resource_exists::<SceneSwap>);
        app.init_resource::<Ambience>()
            .init_resource::<Heard>()
            .init_resource::<HeardAt>()
            .init_resource::<crate::made::Exploded>()
            .init_resource::<ClipSteps>()
            .init_resource::<ClipStepWalkers>()
            .init_resource::<PosedFeet>()
            .add_systems(
                PostUpdate,
                (
                    receive,
                    crate::grunts::grunts.run_if(resource_exists::<PresentedSnapshot>),
                    play.run_if(in_game),
                    menu.run_if(not(resource_exists::<PresentedSnapshot>)),
                )
                    .chain()
                    .after(crate::play_view::Drawn),
            );
    }
}

/// Resets all area/session ambience state when returning to the main menu,
/// keeping the background file-reader worker alive so `menu` resumes menu
/// music immediately.
pub(crate) fn uninstall(world: &mut World) {
    if let Some(mut ambience) = world.get_resource_mut::<Ambience>() {
        let worker = ambience.worker.take();
        *ambience = Ambience {
            worker,
            music_state: sound::AS_PLACED,
            ..Ambience::default()
        };
    }
    if let Some(mut heard) = world.get_resource_mut::<Heard>() {
        *heard = Heard::default();
    }
    if let Some(mut heard_at) = world.get_resource_mut::<HeardAt>() {
        *heard_at = HeardAt::default();
    }
    if let Some(mut exploded) = world.get_resource_mut::<crate::made::Exploded>() {
        *exploded = Default::default();
    }
    if let Some(mut steps) = world.get_resource_mut::<ClipSteps>() {
        *steps = ClipSteps::default();
    }
    if let Some(mut walkers) = world.get_resource_mut::<ClipStepWalkers>() {
        *walkers = ClipStepWalkers::default();
    }
    if let Some(mut feet) = world.get_resource_mut::<PosedFeet>() {
        *feet = PosedFeet::default();
    }
}

/// The music of each game's main menu and of its character creation.
/// KOTOR 2 plays `mus_sion` in its main menu. Its character creation plays
/// the music of the `classsel` row of `loadscreens.2da` (`mus_main` in
/// the game's own table).
fn menu_music(game: Game, chargen: bool) -> &'static str {
    match (game, chargen) {
        (Game::Kotor2, false) => "mus_sion",
        (Game::Kotor2, true) => "*load/classsel",
        (_, false) => "mus_theme_cult",
        (_, true) => "mus_theme_rep",
    }
}

/// The credits' music.
const CREDITS_MUSIC: &str = "credits";

/// `file` looped as the music, once it is read (asked for now).
fn looped(ambience: &mut Ambience, beds: &mut Beds, file: &str) {
    wanted(ambience, Keep::Bed, [file]);
    if let Some(stream) = ambience.beds.get(file) {
        beds.0.push((
            named(file),
            stream.clone(),
            Bed {
                looping: true,
                ..SONG
            },
        ));
    }
}

/// The menu's music while its screens are up and neither a movie nor the
/// startup splash is.
fn menu(
    ui: Option<Res<crate::ui_view::Ui>>,
    (showing, splash, headless): (
        Option<Res<crate::movie_view::Showing>>,
        Option<Res<crate::splash::SplashShowing>>,
        Res<crate::scene::Headless>,
    ),
    mut ambience: ResMut<Ambience>,
    mut beds: ResMut<Beds>,
) {
    // A headless menu is silent (`sound`).
    let Some(ui) = ui.filter(|ui| ui.stack.is_open() && !headless.0) else {
        return;
    };
    if showing.is_some_and(|showing| showing.0) || splash.is_some_and(|splash| splash.0) {
        return;
    }
    let ambience = &mut *ambience;
    let game = ui.vm.session.campaign.unwrap_or(Game::Kotor1);
    let chargen = ui.stack.screens().any(|screen| screen.0 == "chargen");
    let worker = ambience.worker.get_or_insert_with(Worker::start);
    // The menu's files come from the campaign's install, told to the
    // thread before any file of it is asked for.
    if ambience.menu_game != Some(game) {
        ambience.beds.clear();
        ambience.asked.clear();
        ambience.failed.clear();
        let _ = worker.ask.send(Ask::Menu(game));
        ambience.menu_game = Some(game);
    }
    looped(ambience, &mut beds, menu_music(game, chargen));
}

/// Posed `[left, right]` foot lifts (normalized by leg length) per living
/// humanoid, updated each frame by `play_view` after `cast.draw`.
#[derive(Resource, Default)]
pub struct PosedFeet(pub BTreeMap<sim::SimId, [f32; 2]>);

/// Living walkers whose active locomotion clip drives footsteps via authored
/// `snd_Footstep` events (`ClipSteps`), suppressing `FootTracker` / `footstep_cycle`.
#[derive(Resource, Default)]
pub struct ClipStepWalkers(pub BTreeSet<sim::SimId>);

/// Leg-length-normalized lift/plant thresholds for fallback foot tracking:
/// lifts past ~5.5% of leg length (~4.7 cm on a human) arm a step, and trigger
/// at sole contact (~1.2% leg length, ~1.0 cm) or local minimum on landing (<=4.5%).
const FOOT_LIFT_RATIO: f32 = 0.055;
const FOOT_PLANT_RATIO: f32 = 0.012;
const FOOT_LOCAL_MIN_RATIO: f32 = 0.045;
const FOOT_COOLDOWN_MS: f64 = 160.0;

#[derive(Debug, Clone, Copy, Default)]
struct FootState {
    lifted: bool,
    prev_lift: f32,
    last_ms: f64,
}

/// Triggers footsteps when posed `lfoot_g` / `rfoot_g` lift past `FOOT_LIFT_RATIO`
/// and touch down (`<= FOOT_PLANT_RATIO` or local minimum below `FOOT_LOCAL_MIN_RATIO`),
/// with per-foot hysteresis and cooldown.
#[derive(Default)]
struct FootTracker {
    feet: BTreeMap<(u32, usize), FootState>,
}

impl FootTracker {
    fn clear(&mut self) {
        self.feet.clear();
    }

    fn reset(&mut self, id: u32) {
        for side in 0..2 {
            if let Some(state) = self.feet.get_mut(&(id, side)) {
                state.lifted = false;
                state.prev_lift = 0.0;
            }
        }
    }

    fn step(&mut self, id: u32, lifts: [f32; 2], now_ms: f64) -> bool {
        let mut planted = false;
        for (side, lift) in lifts.into_iter().enumerate() {
            let state = self.feet.entry((id, side)).or_default();
            if lift >= FOOT_LIFT_RATIO {
                state.lifted = true;
            } else if state.lifted
                && (lift <= FOOT_PLANT_RATIO
                    || (lift <= FOOT_LOCAL_MIN_RATIO && lift >= state.prev_lift))
            {
                state.lifted = false;
                if state.last_ms == 0.0 || now_ms - state.last_ms >= FOOT_COOLDOWN_MS {
                    state.last_ms = now_ms;
                    planted = true;
                }
            }
            state.prev_lift = lift;
        }
        planted
    }
}

/// The footsteps KOTOR clips' own events asked for (`snd_Footstep`,
/// `clip_events`): by whom, and where its body stands (units).
#[derive(Resource, Default)]
pub struct ClipSteps(pub Vec<(sim::SimId, Vec3)>);

/// The sounds scripts played for this player (`PlaySound`), to be heard.
#[derive(Resource, Default)]
pub struct Heard(pub Vec<sim::notice::Sound>);

/// The sounds the game itself plays at a place in the world for this
/// player, each by its resref and its place (game space, metres), to be
/// heard once there. A mine that went off is heard this way
/// (`made::exploded`): the mine is gone by then, so no object carries the
/// sound.
#[derive(Resource, Default)]
pub struct HeardAt(pub Vec<(String, [f32; 3])>);

/// How long a script's sound waits for its file before it is dropped (ms):
/// one heard late is out of place.
const HEARD_WAIT: f64 = 2000.0;

/// What the view's thread is asked to read.
enum Ask {
    /// An area's sound and every file it plays now.
    Area {
        generation: u32,
        game: String,
        module: String,
        area: String,
    },
    /// The module whose files later asks read, its area's sound already
    /// read by the scene.
    Module { game: String, module: String },
    /// The menu's game, whose install later asks read from.
    Menu(Game),
    /// More files, by resref, kept alike.
    Files(Keep, Vec<String>),
    /// Placeable templates' appearances (those play made).
    Appearances(Vec<String>),
}

/// What it read: the area's sound for a swap, files, and placeable
/// templates' appearances.
enum Read {
    Area { generation: u32, area: Box<Preread> },
    Files(Vec<Got>),
    Appearances(Vec<(String, Option<u16>)>),
}

/// How a file is kept: decoded whole, a cue's or a loop's (`Clip`), or as
/// its coded bytes, a bed's (music, ambience), decoded as it plays
/// (`Stream`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Keep {
    Clip,
    Bed,
}

/// A file read, as `Keep` has it.
#[derive(Clone)]
enum Kept {
    Clip(Box<Clip>),
    Bed(Stream),
}

/// A file by resref, how it is kept, and it read (or why not).
type Got = (String, Keep, Result<Kept, String>);

/// An area's sound and every file it plays, read.
#[derive(Clone)]
pub struct Preread {
    pub module: String,
    pub area: String,
    sound: AreaSound,
    tables: Tables,
    files: Vec<Got>,
}

/// Area `area` of `module` (`resolver` has the module) read as `Preread`;
/// `None` when its GIT does not read.
pub fn preread(resolver: &Resolver, module: &str, area: &str) -> Option<Preread> {
    let source = crate::modules::ResolverSource(resolver);
    let sound = asset_odyssey::sound::area(&source, area)?;
    let tables = Tables::read(&source);
    let files = area_files(&sound, &tables)
        .into_iter()
        .map(|(name, keep)| got(resolver, name, keep))
        .collect();
    Some(Preread {
        module: module.to_string(),
        area: area.to_string(),
        sound,
        tables,
        files,
    })
}

/// What the views ask for a line of a sound set by (`line_file`):
/// `*ssf/<row>/<slot>`, a creature's sound set by its `soundset.2da` row,
/// or `*ssf/pc<portrait>/<slot>`, a player's by its portrait
/// (`creature::player_sound_set`).
const LINE_FILE: &str = "*ssf/";

/// The sound a line of a sound set plays (`LINE_FILE`'s rest).
fn line_sound(resolver: &Resolver, line: &str) -> Option<String> {
    let (who, slot) = line.split_once('/')?;
    let source = crate::modules::ResolverSource(resolver);
    let tables = &mut asset_odyssey::tables::Tables::default();
    let row = match who.strip_prefix("pc") {
        Some(portrait) => {
            asset_odyssey::creature::player_sound_set(&source, portrait.parse().ok()?, tables)?
        }
        None => who.parse().ok()?,
    };
    asset_odyssey::creature::sound_set_line(&source, row, slot.parse().ok()?, tables)
}

/// What the views ask for the music of a row of `loadscreens.2da`:
/// `*load/<row label>` (`load_music`).
const LOAD_MUSIC: &str = "*load/";

/// The music (`MusicResRef`) of the row of `loadscreens.2da` labelled
/// `row`. A row that is missing or has no music falls back to the
/// `default` row, as KOTOR 2 does.
fn load_music(resolver: &Resolver, row: &str) -> Option<String> {
    let table = resolver.two_da("loadscreens")?;
    let music = |label: &str| {
        let at = table
            .row_labels
            .iter()
            .position(|named| named.trim_ascii().eq_ignore_ascii_case(label.as_bytes()))?;
        table.resref(at, "musicresref")
    };
    music(row).or_else(|| music("default"))
}

fn got(resolver: &Resolver, name: String, keep: Keep) -> Got {
    let read = (|| {
        let file = if let Some(line) = name.strip_prefix(LINE_FILE) {
            let sound = line_sound(resolver, line).ok_or("no such line")?;
            info!(target: "sound", line, %sound, "sound-set line");
            sound
        } else if let Some(row) = name.strip_prefix(LOAD_MUSIC) {
            let music = load_music(resolver, row).ok_or("no music in loadscreens.2da")?;
            info!(target: "sound", row, %music, "loadscreens.2da music");
            music
        } else {
            name.clone()
        };
        // A bed is music or ambience, streamed as the games stream it.
        let bytes = match keep {
            Keep::Clip => crate::sound::kotor_file(resolver, &file),
            Keep::Bed => crate::sound::kotor_music_file(resolver, &file),
        };
        let bytes = bytes.ok_or("not found")?;
        match keep {
            Keep::Clip => Clip::kotor(&bytes).map(|clip| Kept::Clip(Box::new(clip))),
            Keep::Bed => Stream::kotor(&bytes).map(Kept::Bed),
        }
    })();
    (name, keep, read)
}

/// Every file an area plays as its files set it: its objects', its
/// creatures' and the players' footsteps (clips), and its tracks (day and
/// night), the battle music's stingers among them (beds).
fn area_files(sound: &AreaSound, tables: &Tables) -> BTreeSet<(String, Keep)> {
    let tracks = &sound.tracks;
    let rows: BTreeSet<u8> = sound.step_rows().chain([PLAYER_STEPS]).collect();
    let music = [tracks.music_day, tracks.music_night, tracks.battle]
        .into_iter()
        .filter_map(|row| tables.music(row));
    let ambient = [tracks.ambient_day, tracks.ambient_night]
        .into_iter()
        .filter_map(|row| tables.ambient(row));
    let clips = sound
        .files()
        .chain(rows.iter().flat_map(|row| tables.step_files(*row)))
        .map(|file| (file, Keep::Clip));
    let beds = music
        .chain(tables.stingers(tracks.battle).iter().map(String::as_str))
        .chain(ambient)
        .map(|file| (file, Keep::Bed));
    clips
        .chain(beds)
        .map(|(file, keep)| (file.to_string(), keep))
        .collect()
}

/// The thread's channels (the receiver locked only to share the view).
struct Worker {
    ask: Sender<Ask>,
    read: Mutex<Receiver<Read>>,
}

impl Worker {
    fn start() -> Worker {
        let (ask, asked) = mpsc::channel::<Ask>();
        let (told, read) = mpsc::channel::<Read>();
        std::thread::Builder::new()
            .name("ambience".into())
            .spawn(move || {
                // The install, the process's (`installs`).
                let mut install = Reading::default();
                let mut module: Option<Resolver> = None;
                while let Ok(ask) = asked.recv() {
                    let _audio_io = rules::task_budget::enter_audio_io();
                    match ask {
                        Ask::Module { game, module: name } => {
                            module = open(&mut install, &game, &name);
                        }
                        Ask::Area {
                            generation,
                            game,
                            module: name,
                            area,
                        } => {
                            module = open(&mut install, &game, &name);
                            let Some(resolver) = &module else { continue };
                            match preread(resolver, &name, &area) {
                                Some(area) => {
                                    let _ = told.send(Read::Area {
                                        generation,
                                        area: Box::new(area),
                                    });
                                }
                                None => warn!(
                                    target: "sound",
                                    "{area}: no music or ambience, its GIT does not read"
                                ),
                            }
                        }
                        Ask::Menu(game) => {
                            module = None;
                            install.open(game);
                        }
                        Ask::Files(keep, names) => {
                            // The module's, else the install's (the menu's
                            // game, K1 until one is told).
                            if module.is_none() && install.opened.is_none() {
                                install.open(Game::Kotor1);
                            }
                            let base =
                                (install.opened.as_ref()).and_then(|install| install.base().ok());
                            let Some(resolver) = module.as_ref().or(base) else {
                                continue;
                            };
                            let files = names
                                .into_iter()
                                .map(|name| got(resolver, name, keep))
                                .collect();
                            let _ = told.send(Read::Files(files));
                        }
                        Ask::Appearances(templates) => {
                            let Some(resolver) = &module else { continue };
                            let source = crate::modules::ResolverSource(resolver);
                            let read = templates
                                .into_iter()
                                .map(|template| {
                                    let appearance = asset_odyssey::sound::placeable_appearance(
                                        &source, &template,
                                    );
                                    (template, appearance)
                                })
                                .collect();
                            let _ = told.send(Read::Appearances(read));
                        }
                    }
                }
            })
            .expect("the ambience thread starts");
        Worker {
            ask,
            read: Mutex::new(read),
        }
    }
}

/// The install that the thread reads, and the profile that it was opened
/// with.
#[derive(Default)]
struct Reading {
    opened: Option<Arc<Install>>,
    profile: Option<Arc<crate::profile::LoadedProfile>>,
}

impl Reading {
    /// `game`'s install with the profile that the game plays now, opened
    /// again when the game or its profile changed.
    fn open(&mut self, game: Game) -> Option<&Arc<Install>> {
        let profile = crate::installs::played(game);
        let same_profile = match (&self.profile, &profile) {
            (Some(had), Some(now)) => Arc::ptr_eq(had, now),
            (had, now) => had.is_none() && now.is_none(),
        };
        if !same_profile || (self.opened.as_ref()).is_none_or(|had| had.game != game) {
            self.opened = crate::installs::open_played(&crate::discover(), game).ok();
            self.profile = profile;
        }
        self.opened.as_ref()
    }
}

/// Module `name` of game `game` (a key), `install` made that game's first:
/// `None` when either is not found.
fn open(install: &mut Reading, game: &str, name: &str) -> Option<Resolver> {
    let install = install.open(Game::from_key(game)?)?;
    install.resolver(Some(name)).ok()
}

/// A sound object's turn: the next sound's moment (view ms), and which
/// sound comes next in order.
#[derive(Debug, Clone, Default)]
struct Turn {
    next: Option<f64>,
    index: usize,
    /// Every sound played once (one that is not continuous stops).
    done: bool,
    /// The scripts' starts it last began on (`ObjectState::plays`).
    plays: Option<u8>,
    /// When a script's fading stop began (`ObjectState::fade`).
    fading: Option<f64>,
}

/// A conversation's own music (its DLG's `AmbientTrack`), as TSL's
/// executable plays it. The music starts as the conversation begins and
/// plays through once. It is not looped: the executable never turns
/// looping on for it. It goes on after the conversation ends until it has
/// played to its end. The next conversation to begin replaces it with its
/// own music, and a conversation with no music stops it. Leaving the area
/// or a movie stops it too.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct TalkMusic {
    /// The newest conversation seen (`Conversation::id`).
    seen: Option<u32>,
    /// The file playing, if any.
    pub file: Option<String>,
    /// Whether the mixer has been heard playing the file yet.
    heard: bool,
}

impl TalkMusic {
    /// The conversations under way, each its id and its music, seen: the
    /// newest one begun since the last look sets the music.
    pub fn look<'a>(&mut self, talks: impl IntoIterator<Item = (u32, &'a str)>) {
        let newest = talks
            .into_iter()
            .filter(|(id, _)| self.seen.is_none_or(|seen| *id > seen))
            .max_by_key(|(id, _)| *id);
        if let Some((id, track)) = newest {
            self.seen = Some(id);
            self.file = Some(track.trim().to_ascii_lowercase()).filter(|file| !file.is_empty());
            self.heard = false;
        }
    }

    /// The file to hold this frame, if any. `sounding` says whether the
    /// mixer played the file last frame. Once the file has been heard and
    /// is no longer sounding, it has played to its end and the music is
    /// over. A file that could not be read (`failed`) is over at once.
    pub fn hold(&mut self, sounding: bool, failed: bool) -> Option<&str> {
        if failed || self.heard && !sounding {
            self.stop();
        }
        self.heard |= sounding;
        self.file.as_deref()
    }

    /// The music stopped (a movie plays); the conversations seen stay seen.
    pub fn stop(&mut self) {
        self.file = None;
        self.heard = false;
    }
}

/// The probes of the menu's music (`kjk sim probes`, group "menu music"):
/// each game's menu plays its own music. With a KOTOR 2 install, its
/// character creation's row of `loadscreens.2da` is read, and both of
/// KOTOR 2's tracks are found in its music.
#[cfg(feature = "probes")]
pub fn menu_music_probes() -> sim::probe::Checks {
    use sim::probe::check;
    let picks = [
        (Game::Kotor1, false, "mus_theme_cult"),
        (Game::Kotor1, true, "mus_theme_rep"),
        (Game::Kotor2, false, "mus_sion"),
        (Game::Kotor2, true, "*load/classsel"),
    ];
    let picked: Vec<_> = picks
        .iter()
        .map(|&(game, chargen, want)| (game, chargen, menu_music(game, chargen), want))
        .collect();
    let mut checks = vec![(
        "each game's menu plays its own music",
        check(
            picked.iter().all(|(_, _, got, want)| got == want),
            format!("{picked:?}"),
        ),
    )];
    let install = crate::installs::open(&crate::discover(), Game::Kotor2).ok();
    let base = install.as_ref().and_then(|install| install.base().ok());
    checks.push((
        "KOTOR 2's tracks are in its install",
        match base {
            None => Ok("no KOTOR 2 install".to_string()),
            Some(base) => {
                let chargen = load_music(base, "classsel");
                let found = [Some("mus_sion"), chargen.as_deref()].map(|file| {
                    file.is_some_and(|file| crate::sound::kotor_music_file(base, file).is_some())
                });
                check(
                    chargen.as_deref() == Some("mus_main") && found == [true, true],
                    format!("character creation {chargen:?}, found {found:?}"),
                )
            }
        },
    ));
    checks
}

/// The probes of a conversation's music (`kjk sim probes`, group
/// "conversation music").
#[cfg(feature = "probes")]
pub fn talk_music_probes() -> sim::probe::Checks {
    use sim::probe::check;
    let held =
        |music: &mut TalkMusic, sounding: bool| music.hold(sounding, false).map(String::from);
    let mut music = TalkMusic::default();
    music.look([(3, "mus_kreia")]);
    let begun = music.file.clone();
    // The file is not read yet, so the mixer has not played it: it waits.
    let waiting = held(&mut music, false);
    let playing = held(&mut music, true);
    music.look([]);
    let after = held(&mut music, true);
    music.look([(3, "mus_kreia")]);
    let same = held(&mut music, true);
    // The track has played to its end: it is over and is not played again.
    let ended = held(&mut music, false);
    let again = held(&mut music, true);
    // Atton's comlink calls in the Peragus tunnels, one after another: each
    // conversation plays its track through once.
    music.look([(4, "mus_s_misc")]);
    let call = [held(&mut music, true), held(&mut music, false)];
    music.look([(5, "mus_s_misc")]);
    let second_call = [held(&mut music, false), held(&mut music, true)];
    music.look([(6, "mus_s_misc")]);
    let unread = music.hold(false, true).map(String::from);
    music.look([(7, "")]);
    let silent = music.file.clone();
    music.look([(8, "MUS_Kreia")]);
    music.stop();
    let movie = music.file.clone();
    let kreia = Some("mus_kreia".to_string());
    let misc = Some("mus_s_misc".to_string());
    vec![
        (
            "a conversation starts its music",
            check(
                begun == kreia && waiting == kreia && playing == kreia,
                format!("{begun:?}, {waiting:?}, {playing:?}"),
            ),
        ),
        (
            "the music goes on after the conversation",
            check(
                after == kreia && same == kreia,
                format!("{after:?}, {same:?}"),
            ),
        ),
        (
            "the music plays through once and is not looped",
            check(
                ended.is_none() && again.is_none(),
                format!("{ended:?}, {again:?}"),
            ),
        ),
        (
            "each comlink call plays its track through once",
            check(
                call == [misc.clone(), None] && second_call == [misc.clone(), misc],
                format!("{call:?}, {second_call:?}"),
            ),
        ),
        (
            "a track that cannot be read is dropped",
            check(unread.is_none(), format!("{unread:?}")),
        ),
        (
            "a conversation with no music stops it",
            check(silent.is_none(), format!("{silent:?}")),
        ),
        (
            "a movie stops it",
            check(movie.is_none(), format!("{movie:?}")),
        ),
    ]
}

#[derive(Resource, Default)]
pub(crate) struct Ambience {
    worker: Option<Worker>,
    /// The swap asked for, and its area once read.
    generation: Option<u32>,
    area: Option<(AreaSound, Tables)>,
    /// Clips read, by resref (with their length, s), beds read, files
    /// asked for, failed.
    clips: BTreeMap<String, f64>,
    beds: BTreeMap<String, Stream>,
    asked: BTreeMap<Keep, BTreeSet<String>>,
    failed: BTreeSet<String>,
    /// Music rows asked for that `ambientmusic.2da` lacks, each warned of
    /// once an area.
    unlisted: BTreeSet<u16>,
    /// The game whose install the thread reads the menu's files from, as
    /// last told (`Ask::Menu`). A module's swap forgets it.
    menu_game: Option<Game>,
    /// The music's turn (its track by bed name), and the scripts' music
    /// state as last seen (`sound::*`), so a script's start is seen once.
    song: Option<Song>,
    music_state: u8,
    /// The fight's music while it lasts; then its stinger, and whether it
    /// was heard yet.
    fighting: bool,
    /// The area's battle flag (`battle_music`).
    fight: crate::battle_music::Fight,
    stinger: Option<(String, bool)>,
    /// The music of the conversation that began last (`TalkMusic`).
    talk_music: TalkMusic,
    turns: BTreeMap<u32, Turn>,
    /// Doors' states and containers' tenants as last seen, by object.
    moved: BTreeMap<u32, u64>,
    /// Placeable templates' appearances, by template (`None` until read,
    /// or with none).
    appearances: BTreeMap<String, Option<u16>>,
    /// Each character's footstep cycle as last seen, by id.
    cycles: BTreeMap<u32, u8>,
    /// Posed foot-plant detector for humanoid animations.
    foot_tracker: FootTracker,
    /// Sounds made, for `dump`: footsteps, doors' and containers' by file.
    steps: u64,
    moves: BTreeMap<String, u32>,
    /// The rolling droids' and hovers' sounds held, by file.
    rolled: BTreeSet<String>,
    rng: Option<Rng>,
    /// What plays, for `dump`, and what played last frame (each change is
    /// logged, so a run's log and trace show the tracks).
    playing: BTreeMap<&'static str, String>,
    played: BTreeMap<&'static str, String>,
    cued: u64,
    /// Scripts' sounds waiting for their files (with when they came, view
    /// ms), and how many played.
    heard: Vec<(sim::notice::Sound, Option<[f32; 3]>, f64)>,
    scripted: u64,
}

/// The bank's name for an area's sound (and the mixer's for its beds): its
/// own, so forgetting the area's never takes a sound the session's views
/// loaded (`sound::Bank`).
fn named(resref: &str) -> String {
    format!("area/{resref}")
}

fn receive(mut ambience: ResMut<Ambience>, mut added: ResMut<Added>) {
    let ambience = &mut *ambience;
    let Some(worker) = &ambience.worker else {
        return;
    };
    let read = worker.read.lock().expect("the ambience's channel");
    let came: Vec<Read> = std::iter::from_fn(|| read.try_recv().ok()).collect();
    drop(read);
    for read in came {
        match read {
            Read::Area { generation, area } => {
                if ambience.generation == Some(generation) {
                    take(ambience, *area, &mut added);
                }
            }
            Read::Files(files) => took(ambience, files, &mut added),
            Read::Appearances(read) => ambience.appearances.extend(read),
        }
    }
}

/// An area's sound read (`Preread`) made the one playing, its files
/// taken.
fn take(ambience: &mut Ambience, read: Preread, added: &mut Added) {
    for (name, keep, _) in &read.files {
        ambience
            .asked
            .entry(*keep)
            .or_default()
            .insert(name.clone());
    }
    took(ambience, read.files, added);
    ambience.area = Some((read.sound, read.tables));
    ambience.appearances.clear();
}

/// Files read: clips into the bank, beds kept here; those that did not
/// read noted.
fn took(ambience: &mut Ambience, files: Vec<Got>, added: &mut Added) {
    for (name, keep, read) in files {
        match read {
            Ok(Kept::Clip(clip)) => {
                ambience.clips.insert(name.clone(), clip.seconds());
                added.0.push((named(&name), *clip));
            }
            Ok(Kept::Bed(stream)) => {
                ambience.beds.insert(name, stream);
            }
            Err(why) => {
                let what = match keep {
                    Keep::Bed => "music or ambience",
                    Keep::Clip => "sound",
                };
                warn!(target: "sound", "{what} {name} not played: {why}");
                ambience.failed.insert(name);
            }
        }
    }
}

/// The files to read now, kept as `keep`: those wanted and not yet read
/// or asked for.
fn wanted<'a>(ambience: &mut Ambience, keep: Keep, files: impl IntoIterator<Item = &'a str>) {
    let asked = ambience.asked.entry(keep).or_default();
    let new: Vec<String> = files
        .into_iter()
        .filter(|file| !asked.contains(*file))
        .map(String::from)
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    if new.is_empty() {
        return;
    }
    asked.extend(new.iter().cloned());
    if let Some(worker) = &ambience.worker {
        let _ = worker.ask.send(Ask::Files(keep, new));
    }
}

/// `bed` at the executables' gain for a sound of `group` (its
/// `prioritygroups.2da` volume) times `volume` (0 to 127), straight, as
/// they set a streamed sound's, over a conversation's voice's group's: the
/// voice plays at full (an unplaced cue, `EAR_SHARE` in each ear), so the
/// music and the ambience keep the games' balance with it.
fn group_bed(bed: Bed, tables: &Tables, group: Group, volume: u8) -> Bed {
    let voice = tables.group_gain(Group::Conversation).max(f32::EPSILON);
    Bed {
        gain: audio::spatial::EAR_SHARE * tables.group_gain(group) / voice
            * f32::from(volume.min(127))
            / 127.0,
        ..bed
    }
}

/// The row a track plays: a script's day or night, else the area's.
fn row(track: &Track, night: bool, day_row: u16, night_row: u16) -> u16 {
    match (night, track.day, track.night) {
        (true, _, Some(row)) => row,
        (true, _, None) => night_row,
        (false, Some(row), _) => row,
        (false, None, _) => day_row,
    }
}

#[allow(clippy::too_many_arguments)]
fn play(
    (swap, primary): (Res<SceneSwap>, PrimaryScene),
    presented: Res<PresentedSnapshot>,
    seat: Option<Res<OwnSeat>>,
    showing: Option<Res<crate::movie_view::Showing>>,
    mut ambience: ResMut<Ambience>,
    (mut beds, mut loops, mut cues, mut forget): (
        ResMut<Beds>,
        ResMut<Loops>,
        ResMut<Cues>,
        ResMut<Forget>,
    ),
    (mut clip_steps, posed_feet, clip_step_walkers): (
        ResMut<ClipSteps>,
        Option<Res<PosedFeet>>,
        Option<Res<ClipStepWalkers>>,
    ),
    mut added: ResMut<Added>,
    sounding: Res<Sounding>,
    (people, walls_behind): (Option<Res<People>>, Option<Res<WallsBehind>>),
    (mut heard, mut heard_at): (ResMut<Heard>, ResMut<HeardAt>),
    mixing: Option<Res<crate::sound::Mixing>>,
    mut facts: ResMut<console::DumpFacts>,
    ui: Option<Res<crate::ui_view::Ui>>,
) {
    let ambience = &mut *ambience;
    ambience.worker.get_or_insert_with(Worker::start);
    // Heard this frame or not at all.
    let asked = std::mem::take(&mut clip_steps.0);
    // A soft landing is a footstep, as in JA.
    let landed: BTreeSet<sim::SimId> = presented
        .1
        .iter()
        .flat_map(|snapshot| &snapshot.entities)
        .filter(|entity| {
            entity
                .player
                .as_ref()
                .is_some_and(|player| player.events & sim::motion::events::LAND != 0)
        })
        .map(|entity| entity.id)
        .collect();
    let module = swap.level.module();
    if ambience.generation != Some(swap.generation) {
        // After a step through a doorway, the same people walk, fight and talk on. Only the area
        // around them is another one.
        let is_step = (ambience.generation).is_some_and(|was| swap.step_since(was).is_some());
        ambience.generation = Some(swap.generation);
        ambience.area = None;
        // The last area's music stops here, and the new area's waits the
        // music wait (a load's too).
        ambience.song = Some(Song::Entered);
        ambience.music_state = sound::AS_PLACED;
        ambience.fighting = false;
        ambience.stinger = None;
        ambience.turns.clear();
        ambience.moved.clear();
        if !is_step {
            ambience.fight = Default::default();
            ambience.talk_music = TalkMusic::default();
            ambience.cycles.clear();
            ambience.foot_tracker.clear();
            ambience.heard.clear();
        }
        ambience.rng = Some(Rng(0x5eed ^ swap.generation as i32));
        // The last area's sounds leave the bank.
        forget.0.extend(
            std::mem::take(&mut ambience.clips)
                .into_keys()
                .map(|name| named(&name)),
        );
        ambience.beds.clear();
        ambience.asked.clear();
        ambience.failed.clear();
        ambience.unlisted.clear();
        ambience.menu_game = None;
        // The scene's own read when it is this area's (a swap without a
        // new scene keeps the last one), else one asked of the thread;
        // either way the thread is told the module, as the files asked
        // later are its (a TSL creature's sound-set row read in K1's
        // table is another character's voice).
        let worker = ambience.worker.as_ref().expect("started above");
        let carried = primary
            .get()
            .and_then(|scene| scene.sound.as_ref())
            .filter(|read| {
                module
                    .as_ref()
                    .is_some_and(|module| read.module == module.name && read.area == module.area)
            });
        if let Some(module) = &module {
            let (game, name) = (module.game.clone(), module.name.clone());
            let _ = worker.ask.send(match carried {
                Some(_) => Ask::Module { game, module: name },
                None => Ask::Area {
                    generation: swap.generation,
                    game,
                    module: name,
                    area: module.area.clone(),
                },
            });
        }
        if let Some(read) = carried {
            take(ambience, read.clone(), &mut added);
        }
    }
    let (Some(module), Some(_)) = (module, &ambience.area) else {
        heard.0.clear();
        heard_at.0.clear();
        return;
    };
    let current = presented.0.current();
    let now = view_ms(&presented.0);
    ambience.playing.clear();
    let silent = showing.is_some_and(|showing| showing.0);
    // A placed sound waits for its file like a script's. It names no
    // object: its place is its own.
    let placed = heard_at.0.drain(..).map(|(file, at)| {
        let sound = sim::notice::Sound::new(script_ncs::vm::ObjectId::INVALID.0, &file);
        (sound, Some(at), now)
    });
    let came: Vec<_> = (heard.0.drain(..).map(|sound| (sound, None, now)))
        .chain(placed)
        .collect();
    let ending = ui.is_some_and(|ui| ui.stack.has("credits"));
    if silent || ending {
        // The music begins again after the movie; an area's first wait
        // begins after it.
        if ambience.song != Some(Song::Entered) {
            ambience.song = None;
        }
        ambience.heard.clear();
        ambience.talk_music.stop();
        if ending && !silent {
            looped(ambience, &mut beds, CREDITS_MUSIC);
        }
    } else {
        ambience.heard.extend(came);
        let scripts = swap.level.scripts();
        ambience.talk_music.look(current.talk.here().map(|talk| {
            let dlg = scripts.and_then(|scripts| scripts.dialogue(&talk.dialog));
            (talk.id, dlg.map_or("", |dlg| dlg.ambient_track.as_str()))
        }));
        let views = primary
            .get()
            .map_or(&[][..], |scene| &scene.creature_views[..]);
        let instances = Instances::in_snapshot(&swap.level, current);
        scripted(ambience, (current, views, &instances), now, &mut cues);
        let seat = seat.map_or(sim::Seat(0), |seat| seat.0);
        // A minigame's music (the ARE's `MiniGame` `Music`) over the area's.
        let minigame_music = swap
            .level
            .minigame()
            .map(|rules| rules.music.trim().to_string())
            .filter(|music| !music.is_empty());
        let (bodies, blows) = crate::battle_music::bodies_and_blows(current, &instances);
        let moment = crate::battle_music::Moment {
            tick: current.tick,
            now_ms: current.time_ms,
            bodies: &bodies,
            blows: &blows,
            scripted: current.area_sound.battle.state,
            talking: current.talk.here().next().is_some(),
        };
        let standing = current.standings_in(&swap.level);
        let hostile = crate::battle_music::hostility(standing);
        let battle = ambience.fight.step(&moment, hostile);
        // The floors stage plays no music or ambience over its footsteps.
        if swap.level.name() != crate::floor_arena::NAME {
            tracks(
                ambience,
                current,
                battle,
                now,
                &sounding,
                &mut beds,
                minigame_music,
            );
        }
        // A co-op race: this seat hears its own run's sound objects (M10).
        let run = current
            .minigame
            .as_ref()
            .map(|course| course.run_of(seat.0));
        objects(
            ambience,
            (&instances, swap.level.module().map(|module| &**module)),
            (current, run),
            now,
            (&mut loops, &mut cues),
        );
        footsteps(
            ambience,
            (&swap.level, &instances),
            primary.get().and_then(|s| s.ground.as_deref()),
            current,
            StepPoseContext {
                clip_steps: asked,
                landed: &landed,
                posed_feet: posed_feet.as_deref(),
                clip_step_walkers: clip_step_walkers.as_deref(),
                behind: people.as_deref().zip(walls_behind.as_deref()),
            },
            mixing.as_deref(),
            (&mut loops, &mut cues),
        );
    }
    if ambience.playing != ambience.played {
        for (track, file) in &ambience.played {
            if ambience.playing.get(track) != Some(file) {
                info!(target: "sound", %track, %file, "stops");
            }
        }
        for (track, file) in &ambience.playing {
            if ambience.played.get(track) != Some(file) {
                info!(target: "sound", %track, %file, area = %module.area, "plays");
            }
        }
        ambience.played = ambience.playing.clone();
    }
    if facts.wanted() {
        facts.0.insert(
            "ambience".into(),
            serde_json::json!({
                "area": module.area,
                "silent": silent,
                "playing": ambience.playing,
                "fighting": ambience.fighting,
                "battle": {
                    "on": ambience.fight.on,
                    "stirred": ambience.fight.stirred,
                },
                "clips": ambience.clips.len(),
                "streams": ambience
                    .beds
                    .iter()
                    .map(|(name, stream)| (name, stream.bytes()))
                    .collect::<BTreeMap<_, _>>(),
                "failed": ambience.failed,
                "objects": ambience.turns.len(),
                "cued": ambience.cued,
                "scripted": ambience.scripted,
                "steps": ambience.steps,
                "moves": ambience.moves,
                "rolled": ambience.rolled,
            }),
        );
    }
}

/// The music, the battle music and its stinger, and the ambience.
fn tracks(
    ambience: &mut Ambience,
    current: &Snapshot,
    battle: bool,
    now: f64,
    sounding: &Sounding,
    beds: &mut Beds,
    minigame_music: Option<String>,
) {
    let Some((area, tables)) = &ambience.area else {
        return;
    };
    let scripted = &current.area_sound;
    let tracks = &area.tracks;
    let night = tracks.night;
    let music_row = row(&scripted.music, night, tracks.music_day, tracks.music_night);
    let music_file = minigame_music.or_else(|| tables.music(music_row).map(String::from));
    let battle_row = scripted.battle.day.unwrap_or(tracks.battle);
    for lost in [music_row, battle_row] {
        if !tables.music_listed(lost) && ambience.unlisted.insert(lost) {
            warn!(
                target: "sound",
                "no music: ambientmusic.2da has no row {lost} (a missing or short table)"
            );
        }
    }
    let battle_file = tables.music(battle_row).map(String::from);
    let stingers = tables.stingers(battle_row).to_vec();
    let ambient_file = tables
        .ambient(row(
            &scripted.ambient,
            night,
            tracks.ambient_day,
            tracks.ambient_night,
        ))
        .map(String::from);
    let ambient_volume = match scripted.ambient.volume {
        0 if night => tracks.ambient_night_volume,
        0 => tracks.ambient_day_volume,
        volume => volume - 1,
    };
    let [song, battle_bed, stinger_bed, ambient_bed] = [
        (SONG, Group::Music, 127),
        (BATTLE, Group::Music, 127),
        (STINGER, Group::Stingers, 127),
        (AMBIENT, Group::AreaAmbient, ambient_volume),
    ]
    .map(|(bed, group, volume)| group_bed(bed, tables, group, volume));
    // A conversation's music: the executables play it as an area-wide
    // ambient sound (`Looping_AreaWide_Ambients`), at full volume.
    let talk_bed = group_bed(TALK_MUSIC, tables, Group::AreaAmbient, 127);
    let talk_file = ambience.talk_music.file.clone().and_then(|file| {
        let sounding = sounding.0.contains(&named(&file));
        let failed = ambience.failed.contains(&file);
        ambience.talk_music.hold(sounding, failed).map(String::from)
    });
    // The area's own `MusicDelay`, as in K1's executable, but never longer
    // than a kjk rule allows (issues 291 and 363).
    let delay = u64::from(tracks.music_delay_ms).min(rules::world::area_music::WAIT_MS) as f64;
    let wants: Vec<String> = [&music_file, &battle_file, &ambient_file, &talk_file]
        .into_iter()
        .flatten()
        .chain(&stingers)
        .cloned()
        .collect();
    wanted(ambience, Keep::Bed, wants.iter().map(String::as_str));

    let fight = battle && battle_file.is_some();
    if ambience.fighting && !fight && ambience.stinger.is_none() && !stingers.is_empty() {
        let rng = ambience.rng.get_or_insert(Rng(1));
        let pick = rng.roll_between(0, stingers.len() as i32 - 1) as usize;
        ambience.stinger = Some((stingers[pick].clone(), false));
    }
    if fight {
        ambience.stinger = None;
    }
    ambience.fighting = fight;
    let mut hold = |ambience: &mut Ambience, what: &'static str, file: &str, bed: Bed| {
        if let Some(stream) = ambience.beds.get(file) {
            beds.0.push((named(file), stream.clone(), bed));
            ambience.playing.insert(what, file.to_string());
        }
    };
    if fight && let Some(file) = &battle_file {
        hold(ambience, "battle", file, battle_bed);
        ambience.song = None;
    } else if let Some((stinger, heard)) = ambience.stinger.clone() {
        // The stinger plays through, then the music begins again.
        let sounds = sounding.0.contains(&named(&stinger));
        if heard && !sounds || ambience.failed.contains(&stinger) {
            ambience.stinger = None;
        } else {
            ambience.stinger = Some((stinger.clone(), heard || sounds));
            hold(ambience, "stinger", &stinger, stinger_bed);
        }
    } else if scripted.music.state != sound::STOPPED
        && let Some(file) = &music_file
        && ambience.beds.contains_key(file)
    {
        let name = named(file);
        let heard = sounding.0.contains(&name);
        let started =
            scripted.music.state == sound::PLAYING && ambience.music_state != sound::PLAYING;
        let (turn, plays) = Song::turn(ambience.song.take(), &name, (heard, started), now, delay);
        ambience.song = Some(turn);
        ambience.music_state = scripted.music.state;
        if plays {
            hold(ambience, "music", file, song);
        }
    } else if scripted.music.state == sound::STOPPED {
        ambience.song = None;
        ambience.music_state = sound::STOPPED;
    } else if ambience.song != Some(Song::Entered) {
        // No track (or none read yet): an area's first wait begins once
        // its track is known.
        ambience.song = None;
    }
    if scripted.ambient.state != sound::STOPPED
        && let Some(file) = &ambient_file
    {
        hold(ambience, "ambient", file, ambient_bed);
    }
    if let Some(file) = &talk_file {
        hold(ambience, "conversation", file, talk_bed);
    }
}

/// Scripts' sounds whose files are read, each once at and with the object
/// that played it (none: heard alike everywhere), a placed sound (`HeardAt`)
/// once at its place, the engine's locked sound
/// as the object's own, a line of a character's sound set as its own (a
/// creature's, `views`, or a player's, its persona's) on its voice; those
/// not read yet asked for, and dropped after `HEARD_WAIT`, as are those
/// that failed.
fn scripted(
    ambience: &mut Ambience,
    (current, views, instances): (&Snapshot, &[crate::viewer::CreatureView], &Instances),
    now: f64,
    cues: &mut Cues,
) {
    let file_of = |ambience: &Ambience, sound: &sim::notice::Sound| {
        if let Some(slot) = sound.sound_set_line() {
            let who = match current.get(sim::SimId(sound.object))?.kind {
                Kind::Object(ObjectKind::Creature, index) => views
                    .iter()
                    .find(|view| view.object == index)?
                    .sound_set?
                    .to_string(),
                Kind::Avatar(seat) => {
                    let persona = current.personas.iter().find(|p| p.seat == seat)?;
                    format!("pc{}", persona.portrait)
                }
                _ => return None,
            };
            return Some(format!("{LINE_FILE}{who}/{slot}"));
        }
        let file = sound.resref();
        if file != sim::notice::LOCKED_SOUND {
            return Some(file);
        }
        let Some(Kind::Object(_, index)) = current.get(sim::SimId(sound.object)).map(|e| e.kind)
        else {
            return None;
        };
        match ambience.area.as_ref()?.0.objects.get(index as usize)? {
            Voice::Moves(moves) => moves.locked.clone(),
            _ => None,
        }
    };
    let files: Vec<String> = ambience
        .heard
        .iter()
        .filter_map(|(sound, ..)| file_of(ambience, sound))
        .collect();
    wanted(ambience, Keep::Clip, files.iter().map(String::as_str));
    let waiting = std::mem::take(&mut ambience.heard);
    for (sound, at, came) in waiting {
        let Some(file) = file_of(ambience, &sound) else {
            continue;
        };
        if !ambience.clips.contains_key(&file) {
            if !ambience.failed.contains(&file) && now < came + HEARD_WAIT {
                ambience.heard.push((sound, at, came));
            }
            continue;
        }
        // A sound set's line is streamed in its speaker's voice group; a
        // door's locked sound is a single positional shot; any other is a
        // script's sound.
        let id = sim::SimId(sound.object);
        let speaker = current.get(id);
        let (falloff, gain) =
            ambience
                .area
                .as_ref()
                .map_or((Falloff::Normal, 1.0), |(_, tables)| {
                    match sound.sound_set_line() {
                        Some(_) => {
                            let appearance = speaker
                                .and_then(|entity| appearance_of(entity, current, instances));
                            placed(tables, tables.voice_group(appearance), 127, true)
                        }
                        None if sound.resref() == sim::notice::LOCKED_SOUND => {
                            placed(tables, Group::PositionalShot, 127, false)
                        }
                        None => placed(tables, Group::Scripted, 127, false),
                    }
                });
        if let Some(at) = at {
            cues.0.push(Cue {
                falloff,
                gain,
                ..Cue::at(
                    named(&file),
                    Vec3::from_array(at) / UNIT,
                    current.time_ms as f32,
                )
            });
            ambience.scripted += 1;
            continue;
        }
        let channel = match sound.sound_set_line() {
            Some(_) => audio::Channel::Voice,
            None if sound.resref() != sim::notice::LOCKED_SOUND && is_one_shot_stream(&file) => {
                audio::Channel::OneShot
            }
            None => audio::Channel::Auto,
        };
        let cue = match current.get(id) {
            Some(entity) => Cue {
                entity: Some(id),
                follows: true,
                channel,
                falloff,
                gain,
                ..Cue::at(
                    named(&file),
                    Vec3::from_array(entity.position) / UNIT,
                    current.time_ms as f32,
                )
            },
            None => Cue {
                falloff: Falloff::Everywhere,
                ..Cue::at(named(&file), Vec3::ZERO, current.time_ms as f32)
            },
        };
        cues.0.push(cue);
        ambience.scripted += 1;
    }
}

/// Whether `resref` is a `c_`/`p_`/`n_` one-shot stream (`PlayOneShotSoundAt`
/// in K1 and `Play3DOneShotSound` in TSL): both games route these 3D scripted
/// one-shots through a single shared stream slot (`m_pOneShotStream`).
pub(crate) fn is_one_shot_stream(resref: &str) -> bool {
    let bytes = resref.as_bytes();
    bytes.len() >= 2
        && matches!(bytes[0].to_ascii_uppercase(), b'C' | b'P' | b'N')
        && bytes[1] == b'_'
}

/// The placeable appearances of the placeables play made (`current`'s,
/// `instances`: its table), by object: remains as their `bodybag.2da` row
/// has them, another as its template's (asked for until read); the
/// sounds of each asked for.
fn made_placeables(
    ambience: &mut Ambience,
    (instances, module): (&Instances, Option<&sim::module::ModuleData>),
    current: &Snapshot,
) -> BTreeMap<u32, u16> {
    let mut made = BTreeMap::new();
    let mut ask = Vec::new();
    for entity in &current.entities {
        let Kind::Object(ObjectKind::Placeable, index) = entity.kind else {
            continue;
        };
        let Some(template) = instances.made_from(index).map(|made| &made.template) else {
            continue;
        };
        let appearance = match module.and_then(|module| sim::remains::bag_of(module, template)) {
            Some(bag) => Some(bag.placeable()),
            None => *ambience
                .appearances
                .entry(template.clone())
                .or_insert_with(|| {
                    ask.push(template.clone());
                    None
                }),
        };
        made.extend(appearance.map(|appearance| (index, appearance)));
    }
    if !ask.is_empty()
        && let Some(worker) = &ambience.worker
    {
        let _ = worker.ask.send(Ask::Appearances(ask));
    }
    let files: Vec<String> = ambience.area.as_ref().map_or_else(Vec::new, |(area, _)| {
        made.values()
            .filter_map(
                |appearance| match area.placeables.get(usize::from(*appearance)) {
                    Some(Voice::Moves(moves)) => Some(moves.files().map(String::from)),
                    _ => None,
                },
            )
            .flatten()
            .collect()
    });
    wanted(ambience, Keep::Clip, files.iter().map(String::as_str));
    made
}

/// Sound objects, doors and containers (`instances`: `current`'s table,
/// made in `module`), a sound object as `run` (the viewer's run of a
/// minigame) has it. A placeable play made sounds as its appearance does
/// (`made_placeables`).
fn objects(
    ambience: &mut Ambience,
    (instances, module): (&Instances, Option<&sim::module::ModuleData>),
    (current, run): (&Snapshot, Option<&sim::minigame::Course>),
    now: f64,
    (loops, cues): (&mut Loops, &mut Cues),
) {
    let made = made_placeables(ambience, (instances, module), current);
    let Some((area, tables)) = &ambience.area else {
        return;
    };
    let rng = ambience.rng.get_or_insert(Rng(1));
    for entity in &current.entities {
        let Kind::Object(kind, index) = entity.kind else {
            continue;
        };
        let voice = area.objects.get(index as usize).or_else(|| {
            made.get(&index)
                .and_then(|appearance| area.placeables.get(usize::from(*appearance)))
        });
        let (Some(voice), Some(_)) = (voice, instances.kind(index)) else {
            continue;
        };
        let state = entity.object.unwrap_or(sim::ObjectState::default());
        let state = run.map_or(state, |run| run.voiced(entity.id.0, state));
        let at = Vec3::from_array(entity.position);
        match (kind, voice) {
            (ObjectKind::Sound, Voice::Emitter(emitter)) => {
                let on = match state.state {
                    sound::PLAYING => true,
                    sound::STOPPED => false,
                    _ => emitter.active,
                };
                // A script's fading stop (`SoundObjectFadeAndStop`): its loop
                // goes on, quieter, for the fade, and nothing new sounds.
                let left = if on {
                    if let Some(turn) = ambience.turns.get_mut(&index) {
                        turn.fading = None;
                    }
                    1.0
                } else {
                    let fade = f64::from(state.fade);
                    let left = match ambience.turns.get_mut(&index) {
                        Some(turn) if fade > 0.0 => {
                            turn.done = true;
                            1.0 - (now - *turn.fading.get_or_insert(now)) / fade
                        }
                        _ => 0.0,
                    };
                    if left <= 0.0 {
                        ambience.turns.remove(&index);
                        continue;
                    }
                    left
                };
                let volume = match state.volume {
                    0 => emitter.volume,
                    volume => volume - 1,
                };
                let volume = (f64::from(volume) * left).round() as u8;
                // A speed a script fixed, else the template's variation.
                let fixed = (state.pitch > 0).then(|| f64::from(state.pitch - 1) / 100.0);
                let at = stands(at, emitter) / UNIT;
                let turn = ambience.turns.entry(index).or_default();
                // A script's start plays it from its first sound at once (a
                // swoop's gear shift, its countdown), not within its first
                // interval as an object sounding as placed does.
                if state.state == sound::PLAYING && turn.plays != Some(state.plays) {
                    *turn = Turn {
                        next: Some(now),
                        plays: Some(state.plays),
                        ..Turn::default()
                    };
                }
                if emit(
                    (emitter, tables),
                    (volume, !emitter.positional, fixed),
                    at,
                    now,
                    turn,
                    rng,
                    &|file| ambience.clips.get(file).copied(),
                    loops,
                    cues,
                ) {
                    ambience.cued += 1;
                }
            }
            (ObjectKind::Door | ObjectKind::Placeable, Voice::Moves(moves)) => {
                // A door by its state, open or not; a placeable by its look,
                // as the executable sounds its changes: opened, closed (from
                // open), used (on or off), destroyed.
                let shown = u64::from(state.state);
                let was = ambience.moved.insert(index, shown);
                let file = match (kind, was) {
                    (ObjectKind::Door, Some(0)) if shown != 0 => &moves.opened,
                    (ObjectKind::Door, Some(was)) if was != 0 && shown == 0 => &moves.closed,
                    (ObjectKind::Placeable, Some(was)) if was != shown => {
                        placeable_sound(moves, was as u8, state.state)
                    }
                    _ => &None,
                };
                if let Some(file) = file
                    && ambience.clips.contains_key(file)
                {
                    let (falloff, gain) = placed(tables, Group::PositionalShot, 127, false);
                    cues.0.push(Cue {
                        falloff,
                        gain,
                        ..Cue::at(named(file), at / UNIT, current.time_ms as f32)
                    });
                    *ambience.moves.entry(file.clone()).or_insert(0) += 1;
                }
            }
            _ => {}
        }
    }
}

/// The sound a placeable's look makes changing from `from` to `to`
/// (`sim::look`), as the executable sounds it.
fn placeable_sound(moves: &Moves, from: u8, to: u8) -> &Option<String> {
    match (from, to) {
        (_, look::OPEN) => &moves.opened,
        (look::OPEN, look::CLOSED | look::DEFAULT) => &moves.closed,
        (_, look::ON | look::OFF) | (look::ON | look::OFF, look::DEFAULT) => &moves.used,
        (_, look::DEAD) => &moves.destroyed,
        _ => &None,
    }
}

/// How a sound object's sounds fall off: over its own near and far distance,
/// or not at all when it is not positional.
pub fn reach(emitter: &Emitter) -> Falloff {
    if !emitter.positional {
        return Falloff::Everywhere;
    }
    Falloff::Range {
        near: emitter.near / UNIT,
        far: emitter.far.max(emitter.near) / UNIT,
        placed: true,
    }
}

/// Where a sound object at `at` (metres) sounds from.
pub fn stands(at: Vec3, emitter: &Emitter) -> Vec3 {
    at + Vec3::Z * emitter.elevation
}

/// A sound object's sounds this frame: a looping one held, the others cued
/// in turn; whether one was cued. `clips` says how long a file is (s), once it
/// is read. Each plays at its volume in the group the
/// executables give it: a looping sound is streamed in the positional or
/// the area-wide ambients' group, a single sound plays in the positional or
/// the global single shots' group. Non-positional sound objects (`!positional`)
/// use `Falloff::Everywhere`, matching `CSWCSoundObject::SetPositional(0)` in
/// both executables (`GetWithinRangeOfListener` ignores distance and plays 2D);
/// positional objects use their own near/far range.
#[allow(clippy::too_many_arguments)]
fn emit(
    (emitter, tables): (&Emitter, &Tables),
    (volume, anywhere, fixed): (u8, bool, Option<f64>),
    at: Vec3,
    now: f64,
    turn: &mut Turn,
    rng: &mut Rng,
    clips: &dyn Fn(&str) -> Option<f64>,
    loops: &mut Loops,
    cues: &mut Cues,
) -> bool {
    if emitter.sounds.is_empty() {
        return false;
    }
    let falloff = if anywhere {
        Falloff::Everywhere
    } else {
        reach(emitter)
    };
    let group = emitter.group();
    let gain = |volume: u8| placed_gain(tables, group, volume, emitter.looping);
    // One looping sound loops seamlessly; several play in turn.
    if emitter.looping && emitter.sounds.len() == 1 {
        let file = &emitter.sounds[0];
        if clips(file).is_some() {
            loops.0.push(Hold {
                falloff,
                gain: gain(volume),
                rate: fixed.unwrap_or(1.0).max(0.1),
                object: true,
                ..Hold::at(named(file), at)
            });
        }
        return false;
    }
    if turn.done {
        return false;
    }
    let interval = f64::from(emitter.interval_ms);
    let vary = f64::from(emitter.interval_variation_ms);
    // The first sound comes within its first interval, so objects placed
    // together do not all sound at once.
    let next = *turn
        .next
        .get_or_insert_with(|| now + f64::from(rng.random()) * (interval + vary));
    if next > now {
        return false;
    }
    let pick = if emitter.random {
        rng.roll_between(0, emitter.sounds.len() as i32 - 1) as usize
    } else {
        turn.index % emitter.sounds.len()
    };
    let file = &emitter.sounds[pick];
    // Not read yet: its turn waits.
    let Some(seconds) = clips(file) else {
        return false;
    };
    turn.index += 1;
    if !emitter.continuous && !emitter.looping && turn.index >= emitter.sounds.len() {
        turn.done = true;
    }
    let varied = |base: f32, by: f32, rng: &mut Rng| base + by * rng.signed_unit();
    let at = if emitter.random_position {
        at + Vec3::new(
            emitter.range[0] * rng.signed_unit(),
            emitter.range[1] * rng.signed_unit(),
            0.0,
        ) / UNIT
    } else {
        at
    };
    cues.0.push(Cue {
        falloff,
        gain: gain(
            varied(f32::from(volume), f32::from(emitter.volume_variation), rng).clamp(0.0, 127.0)
                as u8,
        ),
        rate: fixed
            .unwrap_or_else(|| f64::from(varied(1.0, emitter.pitch_variation, rng).max(0.1))),
        object: true,
        ..Cue::at(named(file), at, now as f32)
    });
    turn.next =
        Some(now + seconds * 1000.0 + (interval + vary * f64::from(rng.signed_unit())).max(0.0));
    true
}

struct StepPoseContext<'a> {
    clip_steps: Vec<(sim::SimId, Vec3)>,
    landed: &'a BTreeSet<sim::SimId>,
    posed_feet: Option<&'a PosedFeet>,
    clip_step_walkers: Option<&'a ClipStepWalkers>,
    /// Who walks on the floor of a cell behind a doorway, and these floors.
    behind: Option<(&'a People, &'a WallsBehind)>,
}

/// Every character's footsteps this frame (and a rolling droid's sound):
/// the sim's walk's, and those its KOTOR clips' own events ask for
/// (`clip_steps`, by whom and where, units) where the walk steps nothing,
/// standing still (a cutscene's stunt, a script's clip), as the
/// executable's footsteps come from its walk and run clips' events alone;
/// and one for each soft landing in `landed`.
fn footsteps(
    ambience: &mut Ambience,
    (level, instances): (&sim::Level, &Instances),
    ground: Option<&crate::ground::AreaGround>,
    current: &Snapshot,
    step_context: StepPoseContext<'_>,
    mixing: Option<&crate::sound::Mixing>,
    (loops, cues): (&mut Loops, &mut Cues),
) {
    let StepPoseContext {
        clip_steps,
        landed,
        posed_feet,
        clip_step_walkers,
        behind,
    } = step_context;
    let Some((area, tables)) = &ambience.area else {
        return;
    };
    // Each walker's footstep row, and the group its steps play in.
    let walkers: BTreeMap<u32, (u8, Group)> = current
        .entities
        .iter()
        .filter_map(|entity| {
            let appearance = appearance_of(entity, current, instances);
            let row = step_row(entity, appearance, area, tables)?;
            let player = matches!(entity.kind, Kind::Avatar(_));
            Some((entity.id.0, (row, tables.step_group(appearance, player))))
        })
        .collect();
    let rows: BTreeMap<u32, u8> = walkers.iter().map(|(id, (row, _))| (*id, *row)).collect();
    // A body the area's GIT does not hold (a companion, a script's
    // creature) may walk with a row it did not read.
    let files: Vec<String> = rows
        .values()
        .collect::<BTreeSet<_>>()
        .into_iter()
        .flat_map(|row| tables.step_files(*row).map(String::from))
        .collect();
    wanted(ambience, Keep::Clip, files.iter().map(String::as_str));
    let Some((_, tables)) = &ambience.area else {
        return;
    };
    let rng = ambience.rng.get_or_insert(Rng(1));
    let steps_of = |entity: &sim::EntityState| tables.steps(*rows.get(&entity.id.0)?);
    // A footstep or a rolling droid's sound plays in its walker's group, at
    // full volume (the executables give it none of its own).
    let step_sound = |entity: &sim::EntityState| {
        let group = walkers
            .get(&entity.id.0)
            .map_or(Group::SmallSteps, |(_, group)| *group);
        placed(tables, group, 127, false)
    };
    let moving = |player: &sim::motion::MotionState| {
        let [vx, vy, _] = player.velocity;
        (vx * vx + vy * vy).sqrt() >= STILL
    };
    let mut stepped = Vec::new();
    for entity in &current.entities {
        let Some(player) = &entity.player else {
            continue;
        };
        let Some(steps) = steps_of(entity) else {
            continue;
        };
        let cycle = player.footstep_cycle;
        let was = ambience.cycles.insert(entity.id.0, cycle).unwrap_or(cycle);
        let moving = moving(player);
        let origin = Vec3::from_array(entity.position) / UNIT;
        if let Some(rolling) = &steps.rolling {
            if moving && ambience.clips.contains_key(rolling) {
                let (falloff, gain) = step_sound(entity);
                loops.0.push(Hold {
                    who: Some(u64::from(entity.id.0)),
                    falloff,
                    gain,
                    ..Hold::at(named(rolling), origin)
                });
                ambience.rolled.insert(rolling.clone());
            }
            continue;
        }
        if landed.contains(&entity.id) {
            stepped.push((entity, steps, origin));
            continue;
        }
        // Quake's rule: a step each time the cycle passes 64 or 192, and
        // none while ducked (crouching or rolling). For humanoids with posed
        // foot lifts (`PosedFeet`), trigger directly on left/right foot plant
        // so audio stays synchronized with animation (e.g. Advanced Rules).
        let ducked = player.ducked() || player.flags & sim::motion::motion_flags::ROLLING != 0;
        let uses_clip_events =
            clip_step_walkers.is_some_and(|walkers| walkers.0.contains(&entity.id));
        if !moving || ducked || uses_clip_events {
            ambience.foot_tracker.reset(entity.id.0);
            continue;
        }
        let planted = if let Some(lifts) = posed_feet.and_then(|pf| pf.0.get(&entity.id).copied()) {
            ambience
                .foot_tracker
                .step(entity.id.0, lifts, current.time_ms as f64)
        } else {
            cycle != 0 && (u16::from(was) + 64) & 128 != (u16::from(cycle) + 64) & 128
        };
        if !planted {
            continue;
        }
        stepped.push((entity, steps, origin));
    }
    for (id, origin) in clip_steps {
        let Some(entity) = current.get(id) else {
            continue;
        };
        let ducked = entity.player.as_ref().is_some_and(|player| {
            player.ducked() || player.flags & sim::motion::motion_flags::ROLLING != 0
        });
        if let Some(steps) = steps_of(entity).filter(|steps| !ducked && steps.rolling.is_none()) {
            stepped.push((entity, steps, origin));
        }
    }
    for (entity, steps, origin) in stepped {
        // The level's collision is in metres.
        let at = origin * UNIT;
        let under = at - Vec3::Z * FLOOR * UNIT;
        let elsewhere =
            behind.and_then(|(people, walls)| Some((people.behind.get(&entity.id)?, walls)));
        let (level, [at, under]) = match elsewhere {
            None => (level, [at, under].map(|at| at.to_array())),
            Some((portal, walls)) => match walls.get(*portal) {
                Some(behind) => (
                    behind.walls().0,
                    [at, under].map(|at| behind.there_metres(at)),
                ),
                // The door is shut. Somebody behind it is heard only as loud as through a wall.
                None => continue,
            },
        };
        let floor = (level.collision()).trace(at, under, &Extents::POINT, Contents::SOLID);
        if floor.fraction >= 1.0 {
            continue;
        }
        // A humanoid's step is JA's for the ground it looks like: the
        // sound the area's ground names there (`ground_query`), else the
        // walkmesh's.
        let humanoid = matches!(rows.get(&entity.id.0), Some(&(SOFT | HARD)));
        // The area's ground is that of the shown cell.
        let looks_like = ground
            .filter(|_| elsewhere.is_none())
            .and_then(|g| crate::ground_query::ground_at(g, Vec2::new(at[0], at[1]), 0.0))
            .and_then(|here| here.sound)
            .unwrap_or(floor.surface.ground);
        let running = entity.player.as_ref().is_some_and(|player| {
            let [vx, vy, _] = player.velocity;
            vx * vx + vy * vy >= RUNNING * RUNNING
        });
        let (falloff, gain) = step_sound(entity);
        // JA's step files keep JA's mix (`STEP`) and are heard as far as
        // KOTOR's steps are; when JA footsteps are not loaded in the sound
        // bank, fall through to KOTOR's `footstepsounds.2da` below.
        if humanoid
            && let Some(name) =
                crate::ja_footsteps::step(looks_like, running, rng.roll_between(1, 4))
            && mixing.as_ref().is_none_or(|m| m.has_clip(&name))
        {
            cues.0.push(Cue {
                entity: Some(entity.id),
                falloff,
                gain: STEP,
                ..Cue::at(name, origin - Vec3::Z * SOLES, current.time_ms as f32)
            });
            ambience.steps += 1;
            continue;
        }
        let choices: Vec<&String> = tables
            .step_sounds(steps, floor.surface.material)
            .iter()
            .flatten()
            .filter(|file| ambience.clips.contains_key(*file))
            .collect();
        if choices.is_empty() {
            continue;
        }
        let file = choices[rng.roll_between(0, choices.len() as i32 - 1) as usize];
        cues.0.push(Cue {
            entity: Some(entity.id),
            falloff,
            gain,
            rate: f64::from(1.0 + steps.pitch),
            ..Cue::at(
                named(file),
                origin - Vec3::Z * SOLES,
                current.time_ms as f32,
            )
        });
        ambience.steps += 1;
    }
}

/// The `appearance.2da` row of `entity`'s body: the one a script or a
/// disguise changed it to, else a player's dressed body's, else a
/// creature's template's.
fn appearance_of(
    entity: &sim::EntityState,
    current: &Snapshot,
    instances: &Instances,
) -> Option<u16> {
    let changed = entity
        .fighter
        .as_ref()
        .and_then(|fighter| fighter.look.appearance);
    changed.or_else(|| match entity.kind {
        Kind::Avatar(seat) => sim::persona::dressed(current, seat).map(|(row, _)| row),
        Kind::Object(ObjectKind::Creature, _) => {
            Some(instances.of_entity(entity)?.body?.appearance)
        }
        _ => None,
    })
}

impl Ambience {
    /// How a placed sound of `group` at full volume falls off and how loud
    /// it is (`placed`), by the area's tables; a normal sound's before an
    /// area's tables are read.
    pub(crate) fn placed(&self, group: Group) -> (Falloff, f32) {
        self.area
            .as_ref()
            .map_or((Falloff::Normal, 1.0), |(_, tables)| {
                placed(tables, group, 127, false)
            })
    }
}

/// How a placed sound of `group` at `volume` (0 to 127) falls off and how
/// loud it is, as the executables play it: full within the group's near
/// distance, silent past its far one, or heard alike everywhere for a
/// group without distances. `streamed` is a sound the executables stream
/// (a sound object's loop, a sound set's line).
fn placed(tables: &Tables, group: Group, volume: u8, streamed: bool) -> (Falloff, f32) {
    let falloff = match tables.group_range(group) {
        Some((near, far)) => Falloff::Range {
            near: near / UNIT,
            far: far.max(near) / UNIT,
            placed: true,
        },
        None => Falloff::Everywhere,
    };
    (falloff, placed_gain(tables, group, volume, streamed))
}

/// How loud a placed sound of `group` at `volume` is next to it, as a share
/// of a conversation's voice (`Tables::placed_level`). A streamed sound
/// plays at its level. Any other placed sound plays at its level raised to
/// the power 0.6, which makes a quiet sound louder than its volume says.
fn placed_gain(tables: &Tables, group: Group, volume: u8, streamed: bool) -> f32 {
    let level = tables.placed_level(group, volume);
    let heard = if streamed { level } else { level.powf(0.6) };
    heard / tables.voice_level().max(f32::EPSILON)
}

/// The `footstepsounds.2da` row `entity` walks with: its body's appearance's
/// (`footsteptype`), as the executable reads it for every creature, players
/// and companions too; else, a creature of the GIT's, its placement's, and
/// the players' soft steps.
fn step_row(
    entity: &sim::EntityState,
    appearance: Option<u16>,
    area: &AreaSound,
    tables: &Tables,
) -> Option<u8> {
    if let Some(row) = appearance.and_then(|appearance| tables.walk(appearance)) {
        return Some(row);
    }
    match entity.kind {
        Kind::Avatar(_) => Some(PLAYER_STEPS),
        Kind::Object(ObjectKind::Creature, index) => match area.objects.get(index as usize) {
            Some(Voice::Steps(row)) => Some(*row),
            _ => Some(PLAYER_STEPS),
        },
        _ => None,
    }
}

/// The sound objects of a level that stands still, all heard at once as they
/// are in play (`emit`), for the level editor.
pub struct ObjectSounds {
    tables: Tables,
    /// The files read, by name (with their length, s; `None` for one that
    /// does not read).
    clips: BTreeMap<String, Option<f64>>,
    turns: BTreeMap<usize, Turn>,
    rng: Rng,
}

impl ObjectSounds {
    pub fn new(resolver: &Resolver) -> ObjectSounds {
        ObjectSounds {
            tables: Tables::read(&crate::modules::ResolverSource(resolver)),
            clips: BTreeMap::new(),
            turns: BTreeMap::new(),
            rng: Rng(1),
        }
    }

    /// Reads the files of `emitters` that were not read yet, into the bank by
    /// way of `added`. Returns those that do not read.
    pub fn read<'a>(
        &mut self,
        resolver: &Resolver,
        emitters: impl Iterator<Item = &'a Emitter>,
        added: &mut Added,
    ) -> Vec<String> {
        let new: BTreeSet<&String> = emitters
            .flat_map(|emitter| &emitter.sounds)
            .filter(|file| !self.clips.contains_key(*file))
            .collect();
        let new: Vec<String> = new.into_iter().cloned().collect();
        let read = session::load_map(&new, |file| {
            let bytes = crate::sound::kotor_file(resolver, file)?;
            Clip::kotor(&bytes).ok()
        });
        let mut not_read = Vec::new();
        for (file, clip) in new.into_iter().zip(read) {
            self.clips
                .insert(file.clone(), clip.as_ref().map(Clip::seconds));
            match clip {
                Some(clip) => added.0.push((named(&file), clip)),
                None => not_read.push(file),
            }
        }
        not_read
    }

    /// The sounds this frame, at `now` (the mix's clock, ms), of `objects`:
    /// each by a number of its own, with where it stands (metres). One that a
    /// script would have to start is silent.
    pub fn step<'a>(
        &mut self,
        objects: impl Iterator<Item = (usize, Vec3, &'a Emitter)>,
        now: f64,
        loops: &mut Loops,
        cues: &mut Cues,
    ) {
        for (number, at, emitter) in objects.filter(|(_, _, emitter)| emitter.active) {
            emit(
                (emitter, &self.tables),
                (emitter.volume, !emitter.positional, None),
                stands(at, emitter) / UNIT,
                now,
                self.turns.entry(number).or_default(),
                &mut self.rng,
                &|file| self.clips.get(file).copied().flatten(),
                loops,
                cues,
            );
        }
    }

    /// Lets the files read go again.
    pub fn forget(self, forget: &mut Forget) {
        (forget.0).extend(self.clips.into_keys().map(|file| named(&file)));
    }
}

/// What the level editor plays for its user to hear: a row of
/// `ambientmusic.2da`, a row of `ambientsound.2da` at a volume (0 to 127),
/// or a sound object as its template makes it.
pub enum Hear {
    Music(u16),
    Ambient(u16, u8),
    Object(Emitter),
}

/// How the level editor plays what it was asked to (`Hear`): its files,
/// each played to its end as a bed, one after another; the pause between
/// two (ms); whether it goes round again after the last; and the files
/// that did not read.
pub struct Preview {
    pub files: Vec<(String, Stream)>,
    pub bed: Bed,
    pub pause_ms: u32,
    pub again: bool,
    pub not_read: Vec<String>,
}

/// The files of `heard`, read from `resolver`, and how loud the game plays
/// them. Music plays through once, as the area's music does, at the
/// music's level. The ambient sound loops at its volume. A sound object
/// plays as it would next to the player. A looping one with one sound
/// loops that sound. Any other plays its sounds in turn with its interval
/// between two, and starts again after the last when it is continuous or
/// looping.
pub fn preview(resolver: &Resolver, heard: &Hear) -> Preview {
    let tables = Tables::read(&crate::modules::ResolverSource(resolver));
    let (names, bed, pause_ms, again): (Vec<String>, Bed, u32, bool) = match heard {
        Hear::Music(row) => (
            tables.music(*row).map(String::from).into_iter().collect(),
            group_bed(SONG, &tables, Group::Music, 127),
            0,
            false,
        ),
        Hear::Ambient(row, volume) => (
            tables.ambient(*row).map(String::from).into_iter().collect(),
            group_bed(AMBIENT, &tables, Group::AreaAmbient, *volume),
            0,
            false,
        ),
        Hear::Object(emitter) => {
            let group = emitter.group();
            let seamless = emitter.looping && emitter.sounds.len() == 1;
            let bed = Bed {
                bus: Bus::Effects,
                gain: audio::spatial::EAR_SHARE
                    * placed_gain(&tables, group, emitter.volume, emitter.looping),
                looping: seamless,
                fade: 0.0,
                way: Some(audio::Way::OPEN),
                at: None,
            };
            let pause_ms = if emitter.looping {
                0
            } else {
                emitter.interval_ms
            };
            (
                emitter.sounds.clone(),
                bed,
                pause_ms,
                emitter.continuous || emitter.looping,
            )
        }
    };
    let mut preview = Preview {
        files: Vec::new(),
        bed,
        pause_ms,
        again,
        not_read: Vec::new(),
    };
    for name in names {
        match crate::sound::kotor_file(resolver, &name).map(|bytes| Stream::kotor(&bytes)) {
            Some(Ok(stream)) => preview.files.push((name, stream)),
            Some(Err(error)) => preview.not_read.push(format!("{name} ({error})")),
            None => preview.not_read.push(name),
        }
    }
    preview
}

/// Non-positional sound objects (`!emitter.positional`, e.g. `302nar`
/// `blaster.uts`) use `Falloff::Everywhere` regardless of `MaxDistance`, while
/// positional objects use `Falloff::Range`.
#[cfg(feature = "probes")]
pub(crate) fn non_positional_everywhere_probe() -> Result<String, String> {
    let base = Emitter {
        active: true,
        continuous: false,
        looping: false,
        positional: false,
        random_position: false,
        range: [0.0; 2],
        random: false,
        elevation: 0.0,
        near: 30.0,
        far: 30.0,
        interval_ms: 0,
        interval_variation_ms: 0,
        pitch_variation: 0.0,
        sounds: vec!["blaster".into()],
        volume: 127,
        volume_variation: 0,
    };
    let tables = Tables::default();
    let clips = BTreeMap::from([("blaster".to_string(), 1.0)]);
    let mut cues = Cues::default();
    let mut loops = Loops::default();
    let mut rng = Rng(1);

    let mut turn_non_pos = Turn {
        next: Some(0.0),
        ..Turn::default()
    };
    let emitted_non_pos = emit(
        (&base, &tables),
        (127, !base.positional, None),
        Vec3::new(100.0, 0.0, 0.0),
        0.0,
        &mut turn_non_pos,
        &mut rng,
        &|file: &str| clips.get(file).copied(),
        &mut loops,
        &mut cues,
    );
    let pos = Emitter {
        positional: true,
        ..base
    };
    let mut turn_pos = Turn {
        next: Some(0.0),
        ..Turn::default()
    };
    let emitted_pos = emit(
        (&pos, &tables),
        (127, !pos.positional, None),
        Vec3::new(100.0, 0.0, 0.0),
        0.0,
        &mut turn_pos,
        &mut rng,
        &|file: &str| clips.get(file).copied(),
        &mut loops,
        &mut cues,
    );
    let non_pos_everywhere = cues
        .0
        .first()
        .is_some_and(|cue| matches!(cue.falloff, Falloff::Everywhere));
    let pos_ranged = cues
        .0
        .get(1)
        .is_some_and(|cue| matches!(cue.falloff, Falloff::Range { placed: true, .. }));
    sim::probe::check(
        emitted_non_pos && emitted_pos && non_pos_everywhere && pos_ranged,
        format!("non_pos_everywhere={non_pos_everywhere}, pos_ranged={pos_ranged}"),
    )
}

#[cfg(feature = "probes")]
pub(crate) fn foot_tracker_probe() -> Result<String, String> {
    let mut tracker = FootTracker::default();
    let rest = !tracker.step(1, [0.0, 0.0], 100.0);
    let lift_without_plant =
        !tracker.step(1, [0.10, 0.0], 150.0) && !tracker.step(1, [0.05, 0.0], 200.0);
    let left_plant = tracker.step(1, [0.01, 0.0], 250.0);
    let no_double = !tracker.step(1, [0.05, 0.0], 300.0) && !tracker.step(1, [0.005, 0.0], 320.0);
    let right_local_min = !tracker.step(1, [0.005, 0.12], 350.0)
        && !tracker.step(1, [0.005, 0.04], 380.0)
        && tracker.step(1, [0.005, 0.042], 400.0);
    let cooldown =
        !tracker.step(1, [0.005, 0.10], 450.0) && !tracker.step(1, [0.005, 0.005], 500.0);
    let reset_clears = !tracker.step(1, [0.11, 0.0], 550.0) && {
        tracker.reset(1);
        !tracker.step(1, [0.005, 0.0], 800.0)
    };
    sim::probe::check(
        rest && lift_without_plant
            && left_plant
            && no_double
            && right_local_min
            && cooldown
            && reset_clears,
        format!(
            "rest={rest}, lift={lift_without_plant}, left={left_plant}, no_double={no_double}, right={right_local_min}, cooldown={cooldown}, reset={reset_clears}"
        ),
    )
}
