//! Hosts the sim inside the Bevy app (`kjk sim view`, `kjk play`). The
//! authority world lives in a resource this module keeps private, with the
//! network session's server and the player's own client, joined over a
//! loopback (`solo`, D14). Each frame, the clock turns time into the ticks
//! now due; for each, the client makes the tick's command, the host steps
//! with what the server hands it, and the server keeps the snapshot (its
//! client rebuilds one every few ticks, checked against it). The stepped
//! snapshots go into `PresentedSnapshot`: the only sim state the rest of
//! the app can name. The views draw from it; they could not reach
//! the authority world if they tried.
//!
//! The clock is wall time, or, while an `anim <seconds>` command holds
//! animation time, that time: the sim is stepped up to it, so a scripted
//! run shows the same moment in every run.
//!
//! Module installs (I14): when a step asks for a transition (a player went
//! through a door or trigger that leads out), or a `module` command asks
//! for one, the host stops stepping, shows the loading screen (`Loading`)
//! and plans the module on a thread of its own (the sim's level and the
//! scene: `lifecycle::Installer`). Once it is ready the plan is committed
//! (the world swaps in one call, recorded as an install), the new scene
//! replaces the old (`ActiveScenes`, `SceneSwap`), and stepping goes on
//! from the tick it stopped at. A transition that fails to plan (its
//! module, arriving at its tag) is not asked for again; the world goes on
//! where it is. A replay installs the modules its recording did, after
//! the same ticks, each checked against the recording's announcement.
//!
//! A save loaded in place (`ReloadRequest`): the reload after the whole
//! party fell (I30 P13), and a load during a game played alone (the
//! screens' Load, quick load). The save's module planned as an install,
//! and at the commit the world made from the save (`play::from_save`) in
//! place of the plan's, numbered from the tick it stopped at. Every player follows it as any
//! install, taking the world whole (a keyframe), without leaving. The
//! recording starts again from the reloaded world (the one before goes to
//! `inputs-<tick>.kjkr`): a reload does not replay.

use std::borrow::Cow;
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use asset_odyssey::texture::TextureIr;
use bevy::ecs::change_detection::Tick;
use bevy::ecs::system::SystemParam;
use bevy::input::mouse::AccumulatedMouseMotion;
use bevy::prelude::*;
use bevy::window::{CursorGrabMode, CursorOptions, PrimaryWindow};
use console::{AnimationTime, DumpFacts, HeldTick, ModuleRequest, RunFolder, States, WorldTick};
use session::Request;
use sim::{
    Accumulator, Announcement, Command, Level, Presented, Recorder, Recording, Save, Seat,
    SimWorld, Snapshot, StepReason, TickInput, TickRate, buttons, step,
};

use crate::doorways::Step;
use crate::lifecycle::{HintAsk, Installer, Prepared};
use crate::pad::Actions;
use crate::play::BodyScene;
use crate::save_thread::{Asker, Slot, Stored, Task, Writing};
use crate::scene::{Headless, set_primary_scene_commands};
use crate::settings::{Action, MouseFeel};
use crate::sim_worker::{HostLink, Order, OrderInput, Prepare, Stepper, Wait, WorldSlot};
use crate::solo::Solo;
use crate::teardown::SessionResources;
#[cfg(feature = "probes")]
pub use crate::view_clock::probes as view_clock_unit_probes;
pub use crate::view_clock::view_ms;
use crate::view_clock::{FrameIn, ViewClock};
use net::session::LevelRequest;
use rules::duel::slow_motion;
use sim::combat::saber::SaberRules;
use sim::determinism::{Setup, pilot};
use sim::moves::{Script, view_angles};
use sim::script::dialogue::{self, Conversation, Pick};

/// Snapshots of a frame's ticks kept for the view, at least, when a frame
/// steps more than twice this.
const KEPT_IN_A_JUMP: usize = 256;

/// Ticks between the hashes a live session's recording keeps.
const RECORD_EVERY: u64 = 100;

/// The longest a frame waits for the ticks it has just queued. When they land
/// in time, the frame draws them as the frame would without the step thread.
const LANDING_WAIT: Duration = Duration::from_millis(2);

/// How much each landed tick's step time moves the running mean that
/// `Pacing` keeps, against what the mean held before.
const TICK_US_WEIGHT: f64 = 0.2;

/// How much each behind frame's landed ticks move the running mean of ticks
/// landed per frame that `Pacing` keeps, against what the mean held before.
const LANDED_WEIGHT: f64 = 0.2;

/// The behind frames in a row after which the step thread counts as
/// saturated (`Pacing::saturated`).
const SATURATED_AFTER: u32 = 3;

/// Degrees of view per unit of mouse motion (JA's `m_yaw` 0.022 at
/// `sensitivity` 5).
pub(crate) const MOUSE_DEGREES: f32 = 0.11;

/// Whether the mouse holds the cursor of one of `cursors` (the main
/// window's).
pub(crate) fn grabbed<'a>(cursors: impl IntoIterator<Item = &'a CursorOptions>) -> bool {
    cursors
        .into_iter()
        .any(|cursor| cursor.grab_mode != CursorGrabMode::None)
}

/// Degrees the mouse's `motion` turns the view by this frame, as the
/// player's `feel` has it (the defaults without one): x to the right, y
/// down, or up when the mouse is inverted. None while the mouse does not
/// hold the cursor (`grabbed`).
pub(crate) fn mouse_look(
    motion: Option<&AccumulatedMouseMotion>,
    feel: Option<&MouseFeel>,
    grabbed: bool,
) -> Vec2 {
    let feel = feel.map_or_else(MouseFeel::default, |feel| *feel);
    let up = if feel.invert { -1.0 } else { 1.0 };
    motion.filter(|_| grabbed).map_or(Vec2::ZERO, |motion| {
        Vec2::new(motion.delta.x, up * motion.delta.y) * MOUSE_DEGREES * feel.scale
    })
}

/// Who sends seat 0's commands.
#[derive(Clone)]
pub enum Driver {
    /// The pilot for every seat; in a window, WASD overrides seat 0.
    #[cfg_attr(not(feature = "probes"), allow(dead_code))]
    Pilot,
    /// Seat 0 from a `--moves` script, or else the keyboard and mouse in
    /// a window (`kjk play`).
    Player(Option<Script>),
}

/// What installs the modules a session goes to: the planner, the body to
/// draw in each new scene, and the first install, made before the run.
pub struct Lifecycle {
    pub installer: Arc<Installer>,
    pub body: Option<Arc<BodyScene>>,
    pub first: Option<Announcement>,
}

impl Lifecycle {
    /// The game's files for the place with `level`. A module has files of its own on top of them.
    pub(crate) fn files_of(&self, level: &Level) -> Option<Arc<vfs::resolver::Resolver>> {
        let found = match level.module() {
            Some(module) => self.installer.resolver(&module.name).ok(),
            None => self.installer.base_resolver().ok().cloned(),
        };
        found.map(Arc::new)
    }
}

#[derive(Clone, Copy, Debug)]
pub struct StepPolicy {
    pub batch: bool,
    pub async_queue: bool,
    pub landing: Landing,
}

/// How long a frame waits for the ticks it has just queued.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Landing {
    /// Up to `LANDING_WAIT`, and only when the ticks look able to land in it.
    #[default]
    Timed,
    /// Until every queued tick has landed, so a probe's frames do not depend
    /// on how the machine schedules the step thread.
    Always,
}

/// How the step thread keeps up with the frames. It counts the frames in a
/// row that began with ticks still in flight (behind frames), and keeps the
/// mean ticks landed per behind frame and the mean step time per tick. It
/// decides how many ticks a frame may queue and whether it waits for them.
struct Pacing {
    behind_frames: u32,
    landed_per_frame_ema: f64,
    tick_us_ema: f64,
}

impl Default for Pacing {
    fn default() -> Self {
        Self {
            behind_frames: 0,
            landed_per_frame_ema: 1.0,
            tick_us_ema: 0.0,
        }
    }
}

impl Pacing {
    fn stepped(&mut self, step_us: u64) {
        self.tick_us_ema += (step_us as f64 - self.tick_us_ema) * TICK_US_WEIGHT;
    }

    /// A frame began, with `landed` ticks landed since the last one. It is
    /// a behind frame when ticks were still in flight (`behind`).
    fn framed(&mut self, behind: bool, landed: usize) {
        if !behind {
            self.behind_frames = 0;
            return;
        }
        self.behind_frames = self.behind_frames.saturating_add(1);
        if self.behind_frames == 1 {
            self.landed_per_frame_ema = (landed as f64).max(1.0);
        } else {
            self.landed_per_frame_ema +=
                (landed as f64 - self.landed_per_frame_ema) * LANDED_WEIGHT;
        }
    }

    /// Whether the step thread has been behind for `SATURATED_AFTER` frames
    /// in a row.
    fn saturated(&self) -> bool {
        self.behind_frames >= SATURATED_AFTER
    }

    /// The most ticks that may be in flight. When the step thread was
    /// `saturated` as the frame began, that is one more than the frames land
    /// on average, and at least 2. Otherwise it is `sim::MAX_CATCH_UP`.
    fn queue_cap(&self, saturated: bool) -> u32 {
        if saturated {
            (self.landed_per_frame_ema.ceil() as u32 + 1).clamp(2, sim::MAX_CATCH_UP)
        } else {
            sim::MAX_CATCH_UP
        }
    }

    /// A new world: no frame is behind. The step time per tick is kept.
    fn reset(&mut self) {
        self.behind_frames = 0;
        self.landed_per_frame_ema = 1.0;
    }

    /// How long a frame that has just queued `queued` ticks waits for them.
    /// With `Landing::Timed`, it does not wait when this frame is behind,
    /// nor when the mean time per tick says the ticks would not all land
    /// within `LANDING_WAIT`.
    fn wait_for(&self, landing: Landing, queued: usize) -> Option<Wait> {
        match landing {
            Landing::Timed => {
                let expected_us = queued as f64 * self.tick_us_ema;
                (self.behind_frames == 0 && expected_us <= LANDING_WAIT.as_micros() as f64)
                    .then(|| Wait::Until(Instant::now() + LANDING_WAIT))
            }
            Landing::Always => Some(Wait::Unbounded),
        }
    }
}

fn env_switch(name: &str, default: bool) -> bool {
    match std::env::var(name) {
        Ok(value) => match value.trim().to_ascii_lowercase().as_str() {
            "1" | "true" | "on" => true,
            "0" | "false" | "off" => false,
            _ => default,
        },
        Err(_) => default,
    }
}

impl Default for StepPolicy {
    fn default() -> Self {
        Self {
            batch: true,
            async_queue: true,
            landing: Landing::default(),
        }
    }
}

impl StepPolicy {
    pub fn from_env() -> Self {
        let batch = env_switch("KJK_STEP_BATCH", true);
        let async_queue = batch && env_switch("KJK_STEP_ASYNC", true);
        Self {
            batch,
            async_queue,
            landing: Landing::default(),
        }
    }
}

/// What `kjk sim view` and `kjk play` run.
pub struct SimSetup {
    pub setup: Setup,
    pub level: Level,
    pub driver: Driver,
    /// Seat 0's script looks at the nearest creature with this tag, the
    /// living first (`kjk play --aim`).
    pub aim: Option<String>,
    /// Played back instead of live input when present.
    pub recording: Option<Recording>,
    /// A world already made (a module's first install) instead of a new one
    /// from `setup` in `level`.
    pub world: Option<SimWorld>,
    pub lifecycle: Option<Lifecycle>,
    /// Who runs the world: this process alone, this process for players
    /// on a socket too, or another process this one joined.
    pub net: Net,
    /// The camera's seat in a world run here (`OwnSeat`): seat 0, or
    /// another player's in a recording watched (`kjk play --seat`).
    pub seat: Seat,
    pub step_policy: StepPolicy,
    /// Runtime rulebook used when creating a fresh `SimWorld` or loopback client.
    pub rules: Arc<rules::RuleBook>,
    /// Resolved mod inputs of the active profile, if any.
    pub mod_inputs: session::mod_hooks::ModInputs,
    /// Loaded mod profile for mounting client-side `[view_wasm]` guests and UI overlays.
    pub view_profile: Option<Arc<crate::profile::LoadedProfile>>,
}

/// The network role of a run (`kjk play`, `kjk host`, `kjk join`).
pub enum Net {
    /// The world here, with the player's own client over a loopback.
    Solo,
    /// The same, and players joining over a socket (`kjk host`).
    Host(Box<crate::solo::Listen>),
    /// A player of another process's world (`kjk join`).
    Join(Box<crate::net_join::Joining>),
}

/// The save to load in place of the world after the party fell (I30 P13;
/// `save_view`): planned as an install, which every player follows.
#[derive(Resource, Default)]
pub struct ReloadRequest(pub Option<String>);

/// Whether the console asked for the vehicles of the mods to be read from their
/// files again (`reload_vehicles`).
#[derive(Resource, Default)]
pub struct VehicleReload(pub bool);

/// The console asked what the code of each mod costs (`tell_mod_costs`).
#[derive(Resource, Default)]
pub struct ModCostsAsked(pub bool);

/// The rule book the session plays by: the host's world's, or a joined
/// client's (`Client::rules`). The view reads it where it must agree with
/// the simulation (an injection's impact, `items::lands_at_with_rules`).
#[derive(Resource, Clone)]
pub struct LiveRules(pub Arc<rules::RuleBook>);

/// The player's own seat: its avatar is the camera's.
#[derive(Resource, Clone, Copy)]
pub struct OwnSeat(pub Seat);

/// The world runs in this process (alone, or hosting): it may be saved
/// here (`save_world`); played `alone`, a save may be loaded during play.
#[derive(Resource, Clone, Copy)]
pub struct WorldHere {
    pub alone: bool,
}

/// The power the player's action bar or script used last, as the HUD
/// shows it.
#[derive(Resource, Default)]
pub struct SelectedPower(pub u16);

/// A joined player's own predictions (only in `kjk join`): its avatar and
/// the camera are drawn from these, ahead of the host's snapshots in
/// `PresentedSnapshot` by the round trip and the remote delay; `fresh` has
/// every prediction made this frame (a rewind's from `followed` on), and
/// `correction` (units) is added to the avatar as drawn.
#[derive(Resource)]
pub struct OwnView {
    pub presented: Presented,
    pub fresh: Vec<Arc<Snapshot>>,
    pub correction: [f32; 3],
    /// The last predicted tick the view followed (`play_view`): it reads
    /// none before it, so a rewind makes whole snapshots from it on only
    /// (`Client::set_view_from`, issue 229).
    pub followed: Option<u64>,
    /// What the sensors of the craft in which this player's character sits have found. The host
    /// tells it, because no snapshot for a client contains it.
    pub contacts: Option<net::session::contacts::SeatContacts>,
    /// Where the cell that is shown is in the galaxy. Only the host knows it. For the room
    /// inside of a ship it is where the cell is in which the ship flies.
    pub place: Option<PlaceTold>,
    /// The crafts at the ports of a station that lead into the cell that is shown. The host tells
    /// them, because the snapshots of this cell do not have them.
    pub ports: Arc<[sim::CraftAtPort]>,
    /// The other cells that the client has, such as the one in which the ship around the
    /// player's character flies.
    pub others: Vec<net::session::client::CellPicture>,
    /// The way from the places of the last frame to those of this one. It is only there in the
    /// frame in which the origin of the shown cell has moved.
    pub moved: Option<sim::RigidXform>,
    /// The people in the room of the ship in which the player's character sits. They are only
    /// there while the camera is at its eyes.
    pub walkers: Option<crate::ship_inside::Walkers>,
}

/// A place in the galaxy that the host told, and the time of the game when it came.
#[derive(Clone, Copy, Debug)]
pub struct PlaceTold {
    pub told: sim::InGalaxy,
    pub since_ms: u64,
}

impl PlaceTold {
    /// The place at `time_ms` of the game. The time of the galaxy goes on with the game. The
    /// host tells the place again before a planet has moved far.
    pub fn now(&self, time_ms: u64) -> sim::InGalaxy {
        let passed_ms = time_ms.saturating_sub(self.since_ms);
        sim::InGalaxy {
            galaxy_ms: self.told.galaxy_ms.saturating_add(passed_ms),
            ..self.told
        }
    }
}

impl OwnView {
    /// Forgets the contacts of another epoch than `epoch`.
    pub fn forget_contacts(&mut self, epoch: u16) {
        self.contacts.take_if(|contacts| contacts.epoch != epoch);
    }

    /// Where the feet of the body of `seat` are drawn (metres). The client works this out ahead of
    /// the host. The place in the host's snapshots is a moment older.
    pub fn drawn_feet(&self, seat: Seat) -> Option<Vec3> {
        let feet = |snapshot: &Snapshot| {
            let at = crate::script_fx::feet(snapshot, snapshot.body(seat)?.id)?;
            Some(at + Vec3::from_array(self.correction) * collision::UNIT)
        };
        let now = feet(self.presented.current())?;
        let before = feet(self.presented.previous()).unwrap_or(now);
        Some(before.lerp(now, self.presented.alpha()))
    }
}

pub struct SimHostPlugin(Mutex<Option<SimSetup>>);

impl SimHostPlugin {
    pub fn new(setup: SimSetup) -> Self {
        SimHostPlugin(Mutex::new(Some(setup)))
    }

    /// Its systems, waiting for a session the menu starts (`install`).
    pub fn dormant() -> Self {
        SimHostPlugin(Mutex::new(None))
    }
}

/// The player at this machine drives a seat: the mouse is held for it.
#[derive(Resource)]
pub(crate) struct PlayerCursor;

/// The last two snapshots and the blend between them: everything render,
/// UI and audio may know of the sim. `fresh` holds every snapshot stepped
/// this frame, in order, for views that follow each tick. Shared, as
/// `Presented`'s are: a snapshot is too large to copy for each view.
#[derive(Resource)]
pub struct PresentedSnapshot(pub Presented, pub Vec<Arc<Snapshot>>);

/// Live `net.json` metrics from the active co-op client or host for bug reports (`report::make`).
pub(crate) fn live_net_json(world: &mut World) -> Option<serde_json::Value> {
    if let Some(mut joined) = world.get_resource_mut::<crate::net_join::Joined>() {
        return Some(joined.live_net_json());
    }
    world
        .get_resource_mut::<Authority>()
        .map(|mut authority| authority.solo.live_net_json())
}

fn publish_host_net_graph(
    authority: Res<Authority>,
    graph: Option<Res<crate::net_graph::NetGraph>>,
    mut feed: ResMut<crate::net_graph::HostGraph>,
) {
    if graph.is_some_and(|graph| graph.enabled) {
        feed.0 = authority.solo.graph_sample();
    }
}

/// The latest authority snapshot known to this process (`sim_host`: host's
/// stepped world; `net_join`: newest authority snapshot decoded from the
/// wire). Dialogue UI and reply gating read authority state without waiting for
/// the remote interpolation buffer (`PresentedSnapshot`).
#[derive(Resource, Clone)]
pub struct AuthoritySnapshot(pub Arc<Snapshot>);

#[derive(Resource, Default)]
pub struct PresentedDoors {
    snapshot: Option<Arc<Snapshot>>,
    swapped: Tick,
    states: Option<Vec<u8>>,
}

impl PresentedDoors {
    pub fn of<'a>(&'a self, presented: &Presented, swap: &Res<SceneSwap>) -> Option<Cow<'a, [u8]>> {
        if self.made_for(presented.current_shared(), swap) {
            self.states.as_deref().map(Cow::Borrowed)
        } else {
            swap.level.states_in(presented.current()).map(Cow::Owned)
        }
    }

    /// Any write to the swap, even one that keeps its generation, makes them
    /// stale.
    fn made_for(&self, snapshot: &Arc<Snapshot>, swap: &Res<SceneSwap>) -> bool {
        self.swapped == swap.last_changed() && is_snapshot(self.snapshot.as_ref(), snapshot)
    }
}

/// Whether `kept` is `snapshot` itself, not merely an equal one.
pub fn is_snapshot(kept: Option<&Arc<Snapshot>>, snapshot: &Arc<Snapshot>) -> bool {
    kept.is_some_and(|kept| Arc::ptr_eq(kept, snapshot))
}

fn note_doors(
    presented: Option<Res<PresentedSnapshot>>,
    swap: Option<Res<SceneSwap>>,
    mut doors: ResMut<PresentedDoors>,
) {
    let (Some(presented), Some(swap)) = (presented, swap) else {
        if doors.snapshot.is_some() {
            *doors = PresentedDoors::default();
        }
        return;
    };
    let current = presented.0.current_shared();
    if doors.made_for(current, &swap) {
        return;
    }
    let doors = &mut *doors;
    doors.states = swap.level.states_in(current);
    doors.snapshot = Some(current.clone());
    doors.swapped = swap.last_changed();
}

/// With no world, `tick` has no tick to wait for. The tick of a world that
/// is gone must not answer for the next one.
fn forget_world_tick(authority: Option<Res<Authority>>, mut world_tick: ResMut<WorldTick>) {
    if authority.is_none() && world_tick.0.is_some() {
        world_tick.0 = None;
    }
}

/// How long the host's world has waited for movies and breaks (ms): real
/// time in a window, the held animation time's (`anim`, `record`) while it
/// is held. What is heard and the movies run on the game's time plus this
/// (`shown_ms`), so they go on while the world waits, and a recording's
/// frames (held time) and its sound keep in step.
#[derive(Resource, Default)]
pub struct Waited {
    pub ms: f64,
    /// The held animation time last seen (ms).
    held: Option<f64>,
}

impl Waited {
    /// A frame passed: while the world waits (`waiting`: a movie, a break)
    /// what it waited grows by the frame's time, or the held animation
    /// time's under `anim` and `record`.
    pub fn frame(&mut self, waiting: bool, held_ms: Option<f64>, real_ms: f64) {
        if waiting {
            self.ms += match held_ms {
                Some(ms) => (ms - self.held.unwrap_or(ms)).max(0.0),
                None => real_ms,
            };
        }
        self.held = held_ms;
    }
}

/// The world waits this frame (a movie up, a break), or a menu that holds
/// the world is on screen: every sound but the beds is paused where it was
/// (`sound`). A menu pauses the sounds from the frame it opens, even while
/// the world still steps to take an action that was waiting.
#[derive(Resource, Default)]
pub struct Frozen(pub bool);

/// Where a menu that holds the world is in its opening (`advance`). The
/// step that its opening sends (`ScreenOpened`) is heard, as the world's
/// sounds of the same moment are: a container's lid opening as its screen
/// comes up. Once that step has landed, the menu keeps the world's sounds
/// paused through every step a later action of the menu takes (a page
/// turned to, an item equipped), which is not heard.
#[derive(Resource, Default)]
pub struct MenuHush {
    /// An action of the menu has waited for its step since it opened.
    waited: bool,
    /// That step has landed: the world's sounds stay paused from here.
    settled: bool,
}

impl MenuHush {
    /// Notes this frame's menu, `shown` (one that holds the world is
    /// open) with an action of it waiting for its step or not, and gives
    /// whether the menu keeps the world's sounds paused this frame.
    pub(crate) fn step(&mut self, shown: bool, action_waiting: bool) -> bool {
        if !shown {
            *self = MenuHush::default();
        } else if action_waiting {
            self.waited = true;
        } else if self.waited {
            self.settled = true;
        }
        shown && self.settled
    }

    /// The probe of `step`: a menu opened, its opening's step, two pages
    /// turned to and the menu closed, then opened again.
    #[cfg(feature = "probes")]
    pub(crate) fn probe() -> Result<String, String> {
        let mut hush = MenuHush::default();
        // (shown, an action waiting, the world's sounds paused by the menu)
        let frames = [
            (true, false, false),
            (true, true, false),
            (true, false, true),
            (true, true, true),
            (true, false, true),
            (true, true, true),
            (false, false, false),
            (true, false, false),
            (true, true, false),
            (true, false, true),
        ];
        let wrong: Vec<usize> = (frames.iter().enumerate())
            .filter(|(_, (shown, waiting, paused))| hush.step(*shown, *waiting) != *paused)
            .map(|(frame, _)| frame)
            .collect();
        sim::probe::check(
            wrong.is_empty(),
            format!("the opening's step heard, later steps paused; wrong frames {wrong:?}"),
        )
    }
}

/// The moment heard and shown (ms): the game's (`view_ms`) plus the time
/// the world waited for movies.
pub fn shown_ms(presented: &Presented, waited: Option<&Waited>) -> f64 {
    view_ms(presented) + waited.map_or(0.0, |waited| waited.ms)
}

/// A module installed and its scene swapped in: views that keep state
/// across frames start over (`generation` counts the swaps), with each
/// seat's body's index in the new scene and the new level. Without a new
/// scene (`scene` false: a joined player starting in the host's world, an
/// install with nothing to draw) what was spawned in the old one stays.
#[derive(Resource)]
pub struct SceneSwap {
    pub generation: u32,
    /// Monotonic session counter: increments ONLY on a true session reset
    /// (new game, save reload, menu return), NOT on ordinary module transitions.
    pub session_generation: u32,
    /// Seamless primary-cell promotion counter (`PR 4.3a` / `M4-9` / `M4-10`):
    /// increments when primary cell changes across an open portal seam WITHOUT
    /// incrementing `generation`, preserving camera rig, lock-on, FX, severing,
    /// and Classic RTwP HUD state.
    pub cell_rev: u64,
    pub body: Option<Vec<usize>>,
    pub level: Level,
    pub scene: bool,
    /// Module archive resolver already opened off-thread by `Installer::prepare`,
    /// handed straight to `dialogue_view` to avoid main-thread archive opens.
    pub resolver: Option<Arc<vfs::resolver::Resolver>>,
    /// The step through a doorway that led to this scene (`doorways`).
    pub step: Option<Step>,
}

impl SceneSwap {
    /// The step through a doorway that led from the scene with this `generation`
    /// to the shown one. A view that drew that scene goes on, and moves what it
    /// keeps along `Step::way`. Without a step it starts over.
    pub fn step_since(&self, generation: u32) -> Option<Step> {
        self.step.filter(|step| step.before == generation)
    }

    /// Seamlessly updates `level` and bumps `cell_rev` without incrementing `generation`.
    pub fn promote_primary_cell(&mut self, level: Level) {
        self.level = level;
        self.cell_rev = self.cell_rev.wrapping_add(1);
    }
}

/// The loading screen's state, for the view that draws it
/// (`lifecycle_view`).
#[derive(Resource, Default)]
pub struct Loading {
    /// A module is being installed.
    pub active: bool,
    pub module: String,
    pub title: Option<String>,
    /// The module's loading image, and how many images were set so far
    /// (the view rebuilds when it changes).
    pub image: Option<TextureIr>,
    pub images: u32,
    /// The image's resref (`ui_view` draws the game's own screen with it).
    pub image_name: Option<String>,
    /// The progress bar's fill (`bluefill`).
    pub bar: Option<TextureIr>,
    /// 0 to 1.
    pub progress: f32,
    /// When the install was committed; the screen fades out after.
    pub committed: Option<Instant>,
    /// When the install started, and whether its screen (image) came.
    pub started: Option<Instant>,
    pub screen: bool,
}

impl Loading {
    /// The loading screen of `module`, which begins to load now. `screen` is
    /// what it shows, if that is here. `images` is how many images were set
    /// before.
    pub(crate) fn of_module(
        module: String,
        screen: Option<crate::lifecycle::LoadingScreen>,
        images: u32,
    ) -> Loading {
        let mut loading = Loading {
            active: true,
            module,
            images,
            started: Some(Instant::now()),
            ..Loading::default()
        };
        if let Some(screen) = screen {
            loading.show(screen);
        }
        loading
    }

    /// What the screen shows is here.
    fn show(&mut self, screen: crate::lifecycle::LoadingScreen) {
        self.image = screen.image;
        self.image_name = screen.name;
        self.bar = screen.bar;
        self.images += 1;
        self.title = screen.title;
        self.screen = true;
        self.progress = self.progress.max(0.1);
    }
}

enum Source {
    /// Live input, recorded.
    Live { recorder: Option<Box<Recorder>> },
    /// A recording's ticks, in order, with their own milliseconds, and
    /// its installs after their ticks.
    Replay {
        recording: Box<Recording>,
        next: usize,
        /// The next of `recording.installs` to make.
        install: usize,
        /// Whether the end hash matched, once the recording is used up (or
        /// `false` as soon as an install did not reach its announced state).
        matched: Option<bool>,
    },
}

/// Where the player at the keyboard looks (degrees), from the mouse.
#[derive(Clone, Copy)]
pub struct Look {
    pub pitch: f32,
    pub yaw: f32,
}

impl Look {
    /// Turned by `degrees` (x to the right, y down: the mouse's motion as
    /// the player set it, and a pad's stick, `Read::turn`). The sim adds
    /// its `view_offset` to the command's angles (a saber move holding the
    /// view, a script's facing or a new module's start move them), so the
    /// pitch is held where the view it gives, `held` (the player's pitch
    /// delta, degrees) added, stays within the sim's limit: the view
    /// reaches straight down and up whatever the delta, and turns back at
    /// once from either end.
    pub fn turn(&mut self, degrees: Vec2, held: f32) {
        self.yaw -= degrees.x;
        let most = pitch_limit();
        self.pitch = (self.pitch + degrees.y).clamp(-most - held, most - held);
    }

    /// The look that sends the angles the body of `seat` last took in
    /// `snapshot` (`command_angles`). The sim adds the body's `view_offset`
    /// to them, so the view after a load is the view the save holds. A save
    /// keeps the angles and the offset apart, and the offset is often large:
    /// a look started at a level pitch with that offset added turned the
    /// view up to its limit, with the camera on the ground. `yaw` is the
    /// look's yaw when the seat plays no body with a view.
    pub fn resumed(snapshot: &Snapshot, seat: Seat, yaw: f32) -> Look {
        let angles = snapshot
            .body(seat)
            .and_then(|body| body.player.as_ref())
            .map(|player| player.command_angles);
        match angles {
            Some([pitch, yaw, _]) => Look {
                pitch: sim::math::short_to_degrees(pitch),
                yaw: sim::math::short_to_degrees(yaw),
            },
            None => Look { pitch: 0.0, yaw },
        }
    }

    /// The first look of a player who joined a host, from the first `snapshot` of the host. There
    /// is none until the seat plays a body. A player who comes back looks where the character
    /// looked before. A pilot who comes back to a flying ship needs this, because the ship turns
    /// to where its pilot looks.
    pub fn joined(snapshot: &Snapshot, seat: Seat) -> Option<Look> {
        snapshot.body(seat)?.player.as_ref()?;
        Some(Look::resumed(snapshot, seat, 0.0))
    }

    /// The look after a module came into play as `snapshot`. A save that is loaded during play
    /// (`from_save`) brings its own view, as a load from the menu does. A vehicle steers to where
    /// its pilot looks, so with the view from before the load it would leave its course.
    fn installed(self, snapshot: &Snapshot, seat: Seat, from_save: bool) -> Look {
        match from_save {
            true => Look::resumed(snapshot, seat, self.yaw),
            false => self,
        }
    }
}

/// Says in the log which globals the module's scripts set that
/// `globalcat.2da` does not declare (`Level::undeclared_globals`). KOTOR
/// ignores those writes, as the sim does, so a mod installed without its
/// `globalcat.2da` changes stalls where its scripts check them: K1
/// Restoration's swoop race never starts and the screen stays black. Both
/// executables log each such write; this names them once a module. The
/// games' own scripts set a few such globals too (K1's Taris modules set
/// `BenBount`, `Tar_JanicInv` and `ZelkaTk`), so it is information, not a
/// warning.
pub(crate) fn log_undeclared_globals(level: &sim::Level) {
    let undeclared = level.undeclared_globals();
    if undeclared.is_empty() {
        return;
    }
    let globals: Vec<String> = undeclared
        .iter()
        .map(|(name, kind)| format!("{name} ({kind:?})"))
        .collect();
    info!(
        target: "scripts",
        module = level.name(),
        globals = %globals.join(", "),
        "the module's scripts set globals that globalcat.2da does not declare, and the game ignores those writes; a mod's globals here mean its globalcat.2da changes are missing"
    );
}

/// The pitch delta (degrees) the sim adds to `seat`'s commands in
/// `snapshot` (`Look::turn`), none without a body. It is the delta of the
/// body the seat's commands move (`Snapshot::body`). For a guest that body
/// is the companion it drives, and for the host it is the companion leading
/// the party while one leads. A guest has no player of its own, so the
/// delta of the seat's own player would always be none, and the guest's
/// view would stop short of the pitch limit by the companion's delta.
pub fn held_pitch(snapshot: &Snapshot, seat: Seat) -> f32 {
    snapshot
        .body(seat)
        .and_then(|entity| entity.player.as_ref())
        .map_or(0.0, |player| {
            sim::math::short_to_degrees(player.view_offset[0])
        })
}

/// The body's `[pitch, yaw]` view offset in degrees (added by the sim to
/// `Command::angles`).
pub fn view_offset_deg(snapshot: &Snapshot, seat: Seat) -> [f32; 2] {
    snapshot
        .body(seat)
        .and_then(|entity| entity.player.as_ref())
        .map_or([0.0; 2], |player| {
            [
                sim::math::short_to_degrees(player.view_offset[0]),
                sim::math::short_to_degrees(player.view_offset[1]),
            ]
        })
}

/// Shared protection check deciding when `[view_wasm]` look steering and
/// `SUPPRESS_LOOK` must yield immediately (photo mode, dialogue, open UI,
/// cutscene/fixed script camera, spectator mode, loading screen, or PvP
/// `FriendlyFire::Full`).
pub const fn steer_protected(
    photo: bool,
    talk: bool,
    ui_open: bool,
    camera_taken: bool,
    watching: bool,
    loading: bool,
    full_ff: bool,
) -> bool {
    photo || talk || ui_open || camera_taken || watching || loading || full_ff
}

/// Aligns `look` so `sim::motion::view_of(command_angles, view_offset)` has
/// horizontal heading `rig_yaw_deg` and level pitch, keeping `ground_nav`
/// movement (`W`/`A`/`S`/`D`, `Z`/`C`, `LMB+RMB`) aligned with the active
/// third-person camera rig and giving a seamless yaw handoff when toggling
/// back to Jedi Academy mode.
pub fn sync_look_to_rig(look: &mut Look, rig_yaw_deg: f32, view_offset_deg: [f32; 2]) {
    if !rig_yaw_deg.is_finite() {
        return;
    }
    look.yaw = rig_yaw_deg - view_offset_deg[1];
    look.pitch = (-view_offset_deg[0]).clamp(-pitch_limit(), pitch_limit());
}

/// Computes world view angles `[pitch, yaw, roll]` from `look` and the body's
/// `view_offset_deg`, matching `sim::motion::view_of`.
pub fn look_view_angles(look: Look, view_offset_deg: [f32; 2]) -> [f32; 3] {
    let pitch = (look.pitch + view_offset_deg[0]).clamp(-pitch_limit(), pitch_limit());
    let yaw = (look.yaw + view_offset_deg[1]).rem_euclid(360.0);
    [pitch, yaw, 0.0]
}

/// Applies a `[view_wasm]` look-steering request (`set_look_steer`) onto `look`
/// before `player_command` builds the tick's `Command`.
///
/// - Yields to `Autopilot`, dialogue, photo mode, cutscenes, spectator, loading,
///   PvP full friendly fire, or open UI.
/// - Subtracts `view_offset` (`[pitch, yaw]` in degrees) so the final world
///   view matches the target angles even when `view_offset != 0`.
/// - Uses framerate-independent exponential smoothing (`1 - exp(-rate * dt)`)
///   so lock-on convergence speed is consistent across 60 / 144 / 240 Hz,
///   clamped to 540°/s yaw and 360°/s pitch.
pub fn steer_look(
    look: &mut Look,
    steer: Option<crate::view_mods::ModLookSteerPose>,
    view_offset: [f32; 2],
    dt: f32,
    autopilot_active: bool,
    protected: bool,
) {
    if autopilot_active || protected {
        return;
    }
    let Some(steer) = steer else {
        return;
    };
    if dt <= 0.0 || !dt.is_finite() {
        return;
    }
    let blend = steer.blend.clamp(0.0, 1.0);
    if blend <= 0.0 {
        return;
    }
    // Framerate-independent smoothing: `blend == 1.0` snaps up to slew limit;
    // intermediate values map to an exponential time constant (`rate = blend * 24/s`).
    const STEER_EXP_RATE_HZ: f32 = 24.0;
    let alpha = if blend >= 1.0 {
        1.0
    } else {
        1.0 - (-(blend * STEER_EXP_RATE_HZ) * dt).exp()
    };
    const MAX_STEER_YAW_DEG_S: f32 = 540.0;
    const MAX_STEER_PITCH_DEG_S: f32 = 360.0;
    let target_yaw_cmd = steer.yaw_deg - view_offset[1];
    let yaw_delta = sim::combat::mind::turn(target_yaw_cmd, look.yaw) * alpha;
    let max_yaw = MAX_STEER_YAW_DEG_S * dt;
    look.yaw += yaw_delta.clamp(-max_yaw, max_yaw);

    if (steer.flags & mod_abi::view::look_steer_flags::STEER_PITCH) != 0 {
        let held = view_offset[0];
        let most = pitch_limit();
        let target_pitch_cmd = (steer.pitch_deg - held).clamp(-most - held, most - held);
        let pitch_delta = (target_pitch_cmd - look.pitch) * alpha;
        let max_pitch = MAX_STEER_PITCH_DEG_S * dt;
        look.pitch = (look.pitch + pitch_delta.clamp(-max_pitch, max_pitch))
            .clamp(-most - held, most - held);
    }
}

/// How far a view pitches up or down (degrees): the sim's limit
/// (`motion::view_of`, JA's own pitch limit, about 88°).
pub fn pitch_limit() -> f32 {
    sim::motion::view_of([i16::MAX, 0, 0], [0; 3])[0]
}

/// The look's probes (`kjk sim probes --only look`). A guest drives a
/// companion whose view carries a pitch delta of `DELTA` degrees, and the
/// host leads through a companion with the same delta. Each seat pushes its
/// mouse far down and then far up, its look turned as the screen turns it
/// (`Look::turn`). The view the sim makes of each command (`view_of`) must
/// reach the pitch limit both ways.
#[cfg(feature = "probes")]
pub fn look_probes() -> sim::probe::Checks {
    use sim::probe::check;
    const DELTA: f32 = -40.0;
    const PUSH: f32 = 360.0;
    let mut world = match sim::SimWorld::new(sim::WorldConfig::one_seat(), sim::Level::arena()) {
        Ok(world) => world,
        Err(error) => return vec![("look arena", Err(error.to_string()))],
    };
    let mut snapshot = world.snapshot();
    let Some(mut host) = snapshot.own(Seat(0)).copied() else {
        return vec![("look arena", Err("no host".into()))];
    };
    let delta = sim::math::degrees_to_short(DELTA);
    let mut companion = sim::EntityState {
        id: sim::SimId(u32::MAX - 1),
        kind: sim::Kind::Object(sim::module::ObjectKind::Creature, 0),
        ..host
    };
    if let Some(fighter) = companion.fighter.as_mut() {
        (fighter.mind.leader, fighter.mind.driver) = (Some(Seat(0)), Some(Seat(1)));
    }
    if let Some(player) = companion.player.as_mut() {
        player.view_offset[0] = delta;
    }
    let mut led = sim::EntityState {
        id: sim::SimId(u32::MAX - 2),
        ..companion
    };
    if let Some(fighter) = led.fighter.as_mut() {
        fighter.mind.driver = None;
    }
    if let Some(player) = host.player.as_mut() {
        player.view_offset[0] = 0;
    }
    snapshot.entities.retain(|entity| entity.id != host.id);
    snapshot.entities.extend([host, led, companion]);
    snapshot.leading = Some(led.id);
    let limit = pitch_limit();
    // The least and greatest pitch the view reaches as `seat` pushes down,
    // then up.
    let reach = |seat: Seat| {
        // What the screen thinks the delta is, and what the sim adds.
        let held = held_pitch(&snapshot, seat);
        let offset = [delta, 0, 0];
        let mut look = Look {
            pitch: 0.0,
            yaw: 0.0,
        };
        let view = |look: &Look| sim::motion::view_of(view_angles(look.pitch, look.yaw), offset)[0];
        look.turn(Vec2::new(0.0, PUSH), held);
        let down = view(&look);
        look.turn(Vec2::new(0.0, -PUSH), held);
        (view(&look), down)
    };
    let reaches = |(up, down): (f32, f32)| (up + limit).abs() < 0.5 && (down - limit).abs() < 0.5;
    let mut checks: sim::probe::Checks = [
        ("a guest's look reaches the view's limit both ways", Seat(1)),
        (
            "the host's look through the companion it leads reaches the limit both ways",
            Seat(0),
        ),
    ]
    .map(|(name, seat)| {
        let (up, down) = reach(seat);
        let told = format!("a {DELTA}° delta: up to {up:.1}°, down to {down:.1}° of ±{limit:.1}°");
        (name, check(reaches((up, down)), told))
    })
    .into();
    checks.push((
        "a look resumed from a save keeps the save's view",
        resumed_view(world.snapshot()),
    ));
    checks.push((
        "a save loaded during play brings its view",
        view_after_load(world.snapshot()),
    ));
    checks.push((
        "a player who comes back looks where the character looked",
        view_after_join(world.snapshot()),
    ));
    checks
}

/// A save from Hrakert Station on Manaan holds a level view as a command
/// pitch of about 95° and a delta of about -95°, and a yaw delta of about
/// -103°. The look resumed from it (`Look::resumed`) must give the sim the
/// save's own view back.
#[cfg(feature = "probes")]
fn resumed_view(mut snapshot: Snapshot) -> Result<String, String> {
    const ANGLES: [i16; 3] = [17317, 8509, 0];
    const OFFSET: [i16; 3] = [-17317, -18748, 0];
    let host = snapshot
        .entities
        .iter_mut()
        .find(|entity| entity.kind == sim::Kind::Avatar(Seat(0)))
        .and_then(|entity| entity.player.as_mut())
        .ok_or("no host")?;
    host.command_angles = ANGLES;
    host.view_offset = OFFSET;
    let saved = sim::motion::view_of(ANGLES, OFFSET);
    let look = Look::resumed(&snapshot, Seat(0), 0.0);
    let view = sim::motion::view_of(view_angles(look.pitch, look.yaw), OFFSET);
    let kept = (0..2).all(|axis| (view[axis] - saved[axis]).abs() < 0.1);
    sim::probe::check(
        kept,
        format!(
            "saved view {:.1}° pitch, {:.1}° yaw; resumed {:.1}° pitch, {:.1}° yaw",
            saved[0], saved[1], view[0], view[1]
        ),
    )
}

/// The player looked elsewhere before the load. The view is then the one of the save. On the way
/// into another module it stays as it was.
#[cfg(feature = "probes")]
fn view_after_load(mut snapshot: Snapshot) -> Result<String, String> {
    let host = (snapshot.entities.iter_mut())
        .find(|entity| entity.kind == sim::Kind::Avatar(Seat(0)))
        .and_then(|entity| entity.player.as_mut())
        .ok_or("no host")?;
    host.command_angles = view_angles(-10.0, 170.0);
    let before = Look {
        pitch: 5.0,
        yaw: 90.0,
    };
    let [loaded, walked] = [true, false].map(|from_save| {
        let look = before.installed(&snapshot, Seat(0), from_save);
        [look.pitch, look.yaw]
    });
    let is_near = |look: [f32; 2], wanted: [f32; 2]| {
        (0..2).all(|axis| sim::combat::mind::turn(look[axis], wanted[axis]).abs() < 0.1)
    };
    sim::probe::check(
        is_near(loaded, [-10.0, 170.0]) && walked == [5.0, 90.0],
        format!("pitch and yaw after a load {loaded:?}, and after a door {walked:?}"),
    )
}

/// A player who comes back to a host looks where the character looked before. A seat that plays no
/// body yet has no look, so the game asks again in the next frame.
#[cfg(feature = "probes")]
fn view_after_join(mut snapshot: Snapshot) -> Result<String, String> {
    let host = (snapshot.entities.iter_mut())
        .find(|entity| entity.kind == sim::Kind::Avatar(Seat(0)))
        .and_then(|entity| entity.player.as_mut())
        .ok_or("no host")?;
    host.command_angles = view_angles(12.0, -114.0);
    let [own, empty] = [Seat(0), Seat(7)].map(|seat| Look::joined(&snapshot, seat));
    let is_near = own.is_some_and(|look| {
        let turned = |from, to| sim::combat::mind::turn(from, to).abs();
        turned(look.pitch, 12.0) < 0.1 && turned(look.yaw, -114.0) < 0.1
    });
    sim::probe::check(
        is_near && empty.is_none(),
        format!(
            "pitch and yaw {:?}, and without a body {:?}",
            own.map(|look| [look.pitch, look.yaw]),
            empty.map(|look| [look.pitch, look.yaw])
        ),
    )
}

/// What a planning thread sends back.
enum JobMessage {
    /// The loading screen, and where the hints stand after it. The hints
    /// are given only when the job was asked for a hint, and they have not
    /// moved if no hint was found.
    Screen(
        Box<crate::lifecycle::LoadingScreen>,
        Option<sim::script::Hints>,
    ),
    Progress(f32),
    Prepared(Box<Result<Prepared, String>>),
}

/// A module being planned.
pub(crate) struct Job {
    pub request: Request,
    receiver: Mutex<Receiver<JobMessage>>,
    cancel: Arc<std::sync::atomic::AtomicBool>,
    pub started: Instant,
    /// A `module` command asked for it.
    commanded: bool,
    /// A replay's install: what the plan and the state after it must be.
    expect: Option<Announcement>,
    /// A save made the world at commit, in place of the install (I30 P13).
    reload: Option<Box<Save>>,
    /// Where the hints stand after the one the loading screen showed.
    hints: Mutex<Option<sim::script::Hints>>,
}

impl Drop for Job {
    fn drop(&mut self) {
        self.cancel
            .store(true, std::sync::atomic::Ordering::Release);
    }
}

impl Job {
    /// Starts planning `request` with `installer` through `StreamLoader` at
    /// `P0Critical` (with its scene when `scene`, `delay` late), and shows the
    /// loading screen for it, with a hint when `ask` is given.
    pub(crate) fn spawn(
        installer: Arc<Installer>,
        request: Request,
        ask: Option<HintAsk>,
        scene: bool,
        delay: Duration,
        loading: &mut Loading,
    ) -> Job {
        let (sender, receiver) = channel();
        let job_request = request.clone();
        let cancel = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let key = crate::stream_loader::CellKey::module(installer.game, &request.module);
        let loader = Arc::clone(crate::stream_loader::StreamLoader::global());
        let cancel_worker = Arc::clone(&cancel);
        let loader_for_work = Arc::clone(&loader);
        loader.spawn_foreground(
            key,
            Duration::ZERO,
            Arc::clone(&cancel),
            move |warm, _budget| {
                let mut ask = ask;
                // Always compute loading screen and hints fresh from live world
                // state at transition start (never from a speculative preload),
                // and send Screen BEFORE any non-zero delay (L1).
                let screen = installer.loading_screen(&job_request.module, ask.as_mut());
                let hints = ask.map(|ask| ask.hints);
                let _ = sender.send(JobMessage::Screen(Box::new(screen), hints));
                if !delay.is_zero() {
                    let deadline = Instant::now() + delay;
                    while Instant::now() < deadline {
                        if cancel_worker.load(std::sync::atomic::Ordering::Acquire) {
                            if let Some(w) = warm {
                                crate::stream_loader::drop_off_thread(w);
                            }
                            return;
                        }
                        let rem = deadline.saturating_duration_since(Instant::now());
                        std::thread::sleep(rem.min(Duration::from_millis(5)));
                    }
                }
                let progress = sender.clone();
                let prepared = crate::stream_loader::prepare_foreground(
                    &loader_for_work,
                    &installer,
                    &job_request,
                    scene,
                    warm,
                    &cancel_worker,
                    &move |done| {
                        let _ = progress.send(JobMessage::Progress(done));
                    },
                );
                let _ = sender.send(JobMessage::Prepared(Box::new(prepared)));
            },
        );
        info!(target: "lifecycle", module = %request.module, arrival = ?request.arrival, "installing");
        *loading = Loading::of_module(request.module.clone(), None, loading.images);
        Job {
            request,
            receiver: Mutex::new(receiver),
            cancel,
            started: Instant::now(),
            commanded: false,
            expect: None,
            reload: None,
            hints: Mutex::new(None),
        }
    }

    /// Takes what the planning thread sent (the loading screen's parts);
    /// the plan, once it is done.
    pub(crate) fn poll(&self, loading: &mut Loading) -> Option<Result<Prepared, String>> {
        loop {
            let message = self
                .receiver
                .lock()
                .expect("the job channel lock")
                .try_recv();
            match message {
                Ok(JobMessage::Screen(screen, hints)) => {
                    *self.hints.lock().expect("the job hints lock") = hints;
                    loading.show(*screen);
                }
                Ok(JobMessage::Progress(progress)) => {
                    loading.progress = loading.progress.max(progress);
                }
                Ok(JobMessage::Prepared(prepared)) => return Some(*prepared),
                Err(TryRecvError::Empty) => return None,
                Err(TryRecvError::Disconnected) => {
                    return Some(Err("the planning thread ended without a plan".into()));
                }
            }
        }
    }
}

/// An install done, for dumps.
struct Installed {
    tick: u64,
    module: String,
    arrival: String,
    prepare_ms: f64,
    /// Of `prepare_ms`: opening the archives, the plan, the scene.
    open_ms: f64,
    plan_ms: f64,
    scene_ms: f64,
    /// The area came from the installer's level cache.
    area_cached: bool,
    /// A save loaded in place, not a module entered: it owes no autosave.
    reload: bool,
    commit_ms: f64,
    live: usize,
    left_behind: usize,
    hash: String,
}

/// The authority. Private: nothing outside this module can read it.
#[derive(Resource)]
struct Authority {
    /// This machine's own seat (`OwnSeat`): the first, unless a co-op
    /// lobby seated a guest there, or until the host's player takes it back
    /// (`solo::Solo::seat`).
    seat: Seat,
    /// At home, or being stepped beside the frame (`sim_worker`).
    world: WorldSlot,
    stepper: Option<Stepper>,
    /// The ticks stepped beside the last frame, in order, kept until the
    /// view is shown them (`advance`).
    landed: Vec<Landed>,
    /// The step thread stopped before the last tick it was handed: a tick
    /// before it holds the world (`sim_worker`). `advance` takes the clock
    /// back to the last tick stepped.
    cut: bool,
    clock: Accumulator,
    /// The clock at the end of the frame before: its tick, and how far it
    /// was into the next one (`Accumulator::alpha`). A frame that hands
    /// all its ticks to the step thread shows the ticks of the frame
    /// before, so it blends them by that frame's clock.
    before: (u64, f32),
    source: Source,
    setup: Setup,
    driver: Driver,
    aim: Option<String>,
    look: Look,
    controls: Controls,
    last: Arc<Snapshot>,
    /// Frames seen, frames that stepped no tick, most ticks in one frame.
    frames: u64,
    idle_frames: u64,
    most: usize,
    /// Ticks stepped by `advance` itself, on the main thread, and ticks
    /// stepped on the step thread.
    stepped_here: u64,
    stepped_beside: u64,
    reset_checked: bool,
    step_policy: StepPolicy,
    pacing: Pacing,
    metrics: StepMetrics,
    /// What the code of the mods cost at the last looks.
    mod_costs: crate::mod_costs::Watch,
    lifecycle: Option<Lifecycle>,
    job: Option<Job>,
    preload: crate::preload::PreloadController,
    /// Transitions that failed to plan, as (module, arrival): not asked
    /// for again while the step still asks for one, so a player pressing
    /// into a door does not reload it every step. A step that asks for none
    /// (the player stepped off the exit) forgets them: the door is tried
    /// again when it is walked into again (`forget_declined`).
    declined: Vec<(String, Option<String>)>,
    installs: Vec<Installed>,
    generation: u32,
    session_generation: u32,
    /// The session: the server, the player's client, the loopback.
    solo: Solo,
    /// A live world's ticks streamed to the run's folder (a replay's are
    /// not).
    flight: Option<crate::flight_writer::Flight>,
    /// A script asked for an autosave (`DoSinglePlayerAutoSave`), not yet
    /// taken by `autosave`.
    autosave_asked: bool,
    /// The save that another thread writes now.
    writing: Option<Writing>,
    /// Where the saves go instead of the player's folder. Only a check sets it.
    saves: Option<std::path::PathBuf>,
    /// The next save waits for this before it is written. Only a check sets it.
    #[cfg(feature = "probes")]
    save_gate: Option<Arc<std::sync::Mutex<()>>>,
    /// The music's volume a script set (`SetMusicVolume`), not yet taken by
    /// `script_music`.
    music_asked: Option<f32>,
    /// The saber rules of a live session and whether it chose targeted
    /// blocks, taken from the settings when its world was made (`duel`). A
    /// world a save makes in play is set to them again, so they stay the same
    /// for the whole session.
    rules: Option<(SaberRules, bool)>,
    /// The damage multipliers of a live session played here, as the
    /// settings have them now (`duel`). A world a save makes in play is set
    /// to them, so a changed option counts from the next load.
    damage_taken: Option<sim::combat::damage::Taken>,
    /// Whether a live session played here shows chosen replies (the host's
    /// lobby setting), taken from the settings when its world was made. A
    /// world a save makes in play is set to it again, so it stays the same
    /// for the whole session.
    show_replies: Option<bool>,
    /// Declared `[settings.<key>]` defaults for mounted sim mods (PR 5.2/5.3).
    mod_setting_defaults: Vec<sim::hooks::ModSettingDefault>,
    /// Last `modset.*` UI/persisted settings synchronized into `SimWorld::mod_settings_mut()`.
    last_mod_settings: std::collections::BTreeMap<String, String>,
    slowed: Slowed,
    view_clock: ViewClock,
    /// The tick up to which the world goes on behind a screen that holds it, so that a mod can
    /// answer what the player did on its own screen (`SCREEN_ANSWER_TICKS`).
    answers_until: u64,
}

#[derive(Default)]
struct Stat {
    sum: f64,
    max: f64,
    samples: u64,
}

impl Stat {
    fn record(&mut self, value: f64) {
        self.sum += value;
        self.max = self.max.max(value);
        self.samples += 1;
    }

    fn mean(&self) -> f64 {
        if self.samples > 0 {
            self.sum / self.samples as f64
        } else {
            0.0
        }
    }
}

/// Async queue metrics reported in `facts.json` and Perfetto traces.
#[derive(Default)]
struct StepMetrics {
    frame_wait_ms: f64,
    wait: Stat,
    frames_without_new_tick_while_due: u64,
    view_held_frames: u64,
    max_queue_depth: usize,
    cap_hits: u64,
    dropped_ms_total: u64,
    picture_age: Stat,
    step_busy_us_total: u64,
    first_step_at: Option<Instant>,
    last_step_at: Option<Instant>,
}

impl StepMetrics {
    fn record_wait(&mut self, elapsed: Duration) {
        let ms = elapsed.as_secs_f64() * 1000.0;
        self.frame_wait_ms += ms;
        self.wait.record(ms);
    }

    fn record_picture_age(&mut self, age_ms: f64) {
        self.picture_age.record(age_ms);
    }

    fn step_busy_share(&self) -> f64 {
        let (Some(start), Some(end)) = (self.first_step_at, self.last_step_at) else {
            return 0.0;
        };
        let wall_us = end.saturating_duration_since(start).as_micros() as f64;
        if wall_us > 0.0 {
            (self.step_busy_us_total as f64 / wall_us).min(1.0)
        } else {
            0.0
        }
    }
}

/// A view-side request for a brief dismemberment impact hit-stop (real
/// seconds, solo only, gated by `game.dismember_hitstop`).
#[derive(Resource, Default)]
pub struct DismemberSlowRequest {
    pub duration_s: Option<f64>,
}

/// Slow-motion time-dilation scale for dismemberment hit-stop.
const DISMEMBER_SLOW_SCALE: f32 = 0.18;
/// Minimum real-time gap (s) between dismemberment hit-stops so multi-kills
/// feel fluid instead of double-stuttering.
const DISMEMBER_SLOW_COOLDOWN_S: f64 = 0.30;

/// A perfect block's slow motion (`rules::duel::slow_motion`, the option
/// on, a game played alone), and selective dismemberment hit-stop: when the
/// player's last perfect block was seen (sim ms), and until when (real
/// seconds) the world's clock runs slow.
#[derive(Default)]
pub(crate) struct Slowed {
    seen: Option<(sim::SimId, u64)>,
    until: f64,
    scale: f32,
    dismember_cooldown: f64,
}

impl Slowed {
    /// Follows `seat`'s body in `snapshot` at `now` (real seconds): a
    /// perfect block of its own later than the last one seen slows the
    /// world from now, when `on`. A save loaded in place sets the block
    /// back to the save's, which is no new block.
    fn follow(&mut self, snapshot: &Snapshot, seat: Seat, on: bool, now: f64) {
        let seen = snapshot
            .body(seat)
            .and_then(|body| Some((body.id, body.fighter?.saber.duel.perfect_at)));
        let blocked = seen.is_some_and(|(id, at)| {
            at != 0
                && self
                    .seen
                    .is_some_and(|(was, before)| was == id && before < at)
        });
        if on && snapshot.saber_rules.perfect_blocks() && blocked {
            self.until = now + f64::from(slow_motion::MS) / 1000.0;
            self.scale = slow_motion::SCALE;
        }
        self.seen = seen;
    }

    /// Triggers a brief dismemberment hit-stop (`duration_s` real seconds)
    /// when enabled and off cooldown.
    fn trigger_dismember(&mut self, duration_s: f64, on: bool, now: f64) {
        if on && duration_s > 0.0 && now >= self.dismember_cooldown {
            let until = now + duration_s;
            if until > self.until {
                self.until = until;
                self.scale = DISMEMBER_SLOW_SCALE;
            }
            self.dismember_cooldown = now + DISMEMBER_SLOW_COOLDOWN_S;
        }
    }

    /// What the clock's time is scaled by at `now` (real seconds).
    fn scale(&self, now: f64) -> f32 {
        if now < self.until {
            if self.scale > 0.0 {
                self.scale
            } else {
                slow_motion::SCALE
            }
        } else {
            1.0
        }
    }
}

impl Authority {
    /// A notice for the game itself, not for its player: taken here.
    /// Whether it was one.
    fn took(&mut self, notice: &sim::notice::Notice) -> bool {
        match notice {
            sim::notice::Notice::AutoSave => self.autosave_asked = true,
            sim::notice::Notice::MusicVolume(bits) => {
                self.music_asked = Some(f32::from_bits(*bits))
            }
            _ => return false,
        }
        true
    }
}

/// The duel options followed on a live world played here (never a guest's:
/// it plays by the host's, from its snapshots). The saber rules are fixed
/// for a session. The world takes them from the settings when it is made
/// or loaded, and a module change keeps them. A change of the setting
/// waits for the next session, so this only notes the world's rules the
/// first time, for a save loaded later. It also notes the damage
/// multipliers as the settings have them now, for the next save loaded, and
/// runs a perfect block's slow motion.
fn duel(
    options: Option<Res<crate::settings::DuelOptions>>,
    (here, own): (Option<Res<WorldHere>>, Option<Res<OwnSeat>>),
    settings: Option<Res<crate::settings::Settings>>,
    dismember_slow: Option<ResMut<DismemberSlowRequest>>,
    time: Res<Time<Real>>,
    mut authority: ResMut<Authority>,
) {
    let (Some(options), Source::Live { .. }) = (options, &authority.source) else {
        return;
    };
    if let Some(settings) = settings.filter(|settings| settings.is_changed()) {
        authority.damage_taken = Some(settings.damage_taken());
    }
    if authority.rules.is_none() {
        authority.rules = Some((authority.last.saber_rules, authority.last.targeted_blocks));
    }
    let alone = here.is_some_and(|here| here.alone);
    let seat = own.map_or(Seat(0), |own| own.0);
    let now = time.elapsed_secs_f64();
    let authority = &mut *authority;
    authority
        .slowed
        .follow(&authority.last, seat, alone && options.slow_motion, now);
    if let Some(mut req) = dismember_slow
        && let Some(dur) = req.duration_s.take()
    {
        authority
            .slowed
            .trigger_dismember(dur, alone && options.dismember_hitstop, now);
    }
}

/// The music's volume a script set (`SetMusicVolume`): the music bus plays
/// at it until the settings set the volumes again, as the executables set
/// their sound system's.
fn script_music(mut authority: ResMut<Authority>, volumes: Option<ResMut<crate::sound::Volumes>>) {
    if let (Some(volume), Some(mut volumes)) = (authority.music_asked.take(), volumes) {
        volumes.0.insert(audio::Bus::Music, volume);
    }
}

impl Plugin for SimHostPlugin {
    fn build(&self, app: &mut App) {
        // The keys and the pads play reads (`pad::Actions`), with or
        // without the screens (`kjk sim view` drives seat 0 by them).
        app.add_plugins((crate::pad::PadPlugin, crate::camera_tune::CameraTunePlugin))
            .init_resource::<Waited>()
            .init_resource::<CameraAim>()
            .init_resource::<crate::preload::PreloadIntent>()
            .init_resource::<ReloadRequest>()
            .init_session_resource::<VehicleReload>()
            .init_session_resource::<ModCostsAsked>()
            .init_session_resource::<crate::doorways::SeenDoorways>()
            .init_session_resource::<crate::doorways::ShutDoorways>()
            .init_session_resource::<crate::hatches::Hatch>()
            .init_session_resource::<crate::ship_inside::Crew>()
            .init_resource::<crate::save_view::SaveRequest>()
            .init_resource::<crate::save_view::SaveOutcome>()
            .init_resource::<crate::save_view::Autosaved>()
            .init_resource::<Frozen>()
            .init_resource::<MenuHush>()
            .init_resource::<crate::swallow::Swallowed>()
            .init_resource::<PresentedDoors>()
            .init_resource::<DismemberSlowRequest>()
            .init_resource::<crate::net_graph::HostGraph>()
            .init_resource::<CursorState>()
            .init_resource::<AutosaveDue>()
            .init_session_resource::<crate::campaign_view::Writes>()
            .init_session_resource::<crate::campaign_view::Asked>()
            .init_resource::<TranscriptWritten>()
            .add_systems(
                Update,
                publish_host_net_graph.run_if(resource_exists::<Authority>),
            )
            .add_systems(Last, (finish_save, crate::campaign_view::finish_save))
            .add_systems(
                PreUpdate,
                (
                    crate::swallow::hold_up.after(bevy::input::InputSystems),
                    (
                        (
                            duel,
                            advance,
                            save_world,
                            reload_vehicles,
                            tell_mod_costs,
                            autosave,
                            script_music,
                        )
                            .chain()
                            .run_if(resource_exists::<Authority>),
                        (
                            crate::net_join::advance,
                            crate::net_cells::follow_origin,
                            crate::net_cells::follow,
                            crate::behind::bring
                                .run_if(resource_exists::<crate::behind::Expected>),
                            crate::campaign_view::systems(),
                            crate::own_character::choose,
                            crate::net_join::leave_ended,
                        )
                            .chain()
                            .run_if(crate::net_join::joined),
                    )
                        .after(crate::pad::Sampled)
                        .after(crate::hud_api::Picked)
                        // The camera's input (and the lock's, before it) is read first,
                        // so the command takes its run and its turn once a frame.
                        .after(crate::camera_tune::Steered)
                        .after(crate::hud_api::BarUsed)
                        .after(crate::holster_view::Holstered)
                        .after(crate::hud_api::WheelReleased),
                    note_doors,
                    forget_world_tick,
                )
                    .chain(),
            )
            .add_systems(
                First,
                crate::net_cells::begin_frame.run_if(crate::net_join::joined),
            )
            .add_systems(
                Last,
                (
                    (write_transcript, write_session)
                        .chain()
                        .run_if(resource_exists::<Authority>),
                    (crate::net_join::flush, crate::net_cells::end_frame)
                        .chain()
                        .run_if(crate::net_join::joined),
                ),
            )
            .add_systems(Update, grab_cursor.run_if(resource_exists::<PlayerCursor>));
        let setup = self.0.lock().expect("the host's setup lock").take();
        if let Some(setup) = setup
            && let Err(error) = install(app.world_mut(), setup)
        {
            panic!("{error}");
        }
    }
}

/// A session's world and its network role, put into `world`: from here
/// the plugin's systems step it.
pub fn install(app: &mut World, setup: SimSetup) -> Result<(), String> {
    {
        let SimSetup {
            setup,
            level,
            driver,
            aim,
            recording,
            world,
            lifecycle,
            net,
            seat,
            step_policy,
            rules: rulebook,
            mod_inputs,
            view_profile,
        } = setup;
        let tsl = level.module().is_some_and(|m| m.game == "tsl");
        let mut mod_inputs = mod_inputs;
        mod_inputs.merge_combat_modes(level.combat_modes(), tsl);
        app.insert_resource(crate::settings::ActiveModInputs(mod_inputs));
        app.insert_resource(LiveRules(Arc::clone(&rulebook)));
        app.insert_resource(crate::combat_modes::CombatModeIds::of(
            view_profile.as_deref(),
            level.combat_modes(),
        ));
        app.insert_resource(crate::hud_api::KotorHudLayouts::of(
            view_profile.as_deref(),
            level.combat_modes(),
        ));
        app.insert_resource(crate::profile::ActiveRules(Arc::clone(&rulebook)));
        app.insert_resource(crate::profile::SavedLayers(
            view_profile
                .as_ref()
                .map(|loaded| loaded.saved_layers.clone())
                .unwrap_or_else(Vec::new),
        ));
        if let Some(mut ui) = app.get_resource_mut::<crate::ui_view::Ui>() {
            ui.vm.bus.clear_all_mods();
        }
        if let Some(mut notices) = app.get_resource_mut::<crate::view_mods::IncomingModNotices>() {
            notices.clear();
        }
        if let Some(mut logs) = app.get_resource_mut::<crate::message_log::IncomingModCombatLogs>()
        {
            logs.0.clear();
        }
        if let Some(mut floaties) =
            app.get_resource_mut::<crate::floaty_view::IncomingModFloatingFeedback>()
        {
            floaties.0.clear();
        }
        if let Some(mut latch) = app.get_resource_mut::<crate::combat_modes::StealthToggleLatch>() {
            latch.reset();
        }
        if let Some(mut mod_cam) = app.get_resource_mut::<crate::view_mods::ModCameraCommand>() {
            mod_cam.0 = None;
        }
        if let Some(mut mod_cam_active) =
            app.get_resource_mut::<crate::view_mods::ModCameraActive>()
        {
            mod_cam_active.0 = false;
        }
        if let Some(mut mod_steer) = app.get_resource_mut::<crate::view_mods::ModLookSteer>() {
            mod_steer.0 = None;
        }
        if let Some(mut mod_markers) = app.get_resource_mut::<crate::view_mods::ModWorldMarkers>() {
            mod_markers.0.clear();
        }
        if let Some(mut mod_cursor) = app.get_resource_mut::<crate::view_mods::ModCursor>() {
            *mod_cursor = Default::default();
        }
        if let Some(mut mod_rig) = app.get_resource_mut::<crate::view_mods::ModRigCamera>() {
            mod_rig.0 = None;
        }
        let allow_client_mods = match &net {
            Net::Solo => true,
            Net::Host(listen) => listen.allow_client_mods,
            Net::Join(joining) => joining.allow_client_mods,
        };
        if let Some(mut view_rt) = app.get_resource_mut::<crate::view_mods::ViewModRuntime>()
            && let Err(err) = view_rt.apply_policy(view_profile.as_deref(), allow_client_mods)
        {
            warn!(target: "mods", "failed to mount view_wasm mods: {err}");
        }
        let campaign = level
            .module()
            .and_then(|module| vfs::Game::from_key(&module.game))
            .or_else(|| view_profile.as_deref().map(|loaded| loaded.profile.game));
        // The session's game plays the session's profile from now on, or
        // none. The other game keeps the profile of the run.
        crate::installs::play_session(campaign, view_profile.clone());
        if let (Some(campaign), Some(mut ui)) =
            (campaign, app.get_resource_mut::<crate::ui_view::Ui>())
        {
            ui.combat_modes = level.combat_modes().builtin_only();
            crate::screens::set_campaign_with_profile(&mut ui, campaign, view_profile.as_deref());
        }
        let player = matches!(driver, Driver::Player(_));
        if player {
            app.insert_resource(PlayerCursor);
        }
        let listen = match net {
            Net::Solo => None,
            Net::Host(listen) => Some(listen),
            Net::Join(joining) => {
                let start = match world {
                    Some(mut world) => world.snapshot(),
                    None => {
                        SimWorld::new_with_rules(setup.world, level.clone(), Arc::clone(&rulebook))
                            .map(|mut world| world.snapshot())
                            .map_err(|error| format!("the stage's world: {error}"))?
                    }
                };
                crate::net_join::install(app, *joining, level, start, driver, lifecycle);
                return Ok(());
            }
        };
        let rate = recording
            .as_ref()
            .and_then(|recording| TickRate::new(recording.hz))
            .unwrap_or(setup.rate);
        // A replay's world is made (and checked) by whoever read the
        // recording; a live world here, from a seat count the command line
        // bounded.
        let mut world = match world {
            Some(world) => world,
            None => SimWorld::new_with_rules(setup.world, level.clone(), Arc::clone(&rulebook))
                .map_err(|error| format!("a new world: {error}"))?,
        };
        // A live world plays by the saber rules the settings choose (a
        // save's own too); a replay by its recording's. A headless live
        // world has no settings, so it keeps a save's saber rules and takes
        // targeted blocks from the environment.
        let rules = app
            .get_resource::<crate::settings::DuelOptions>()
            .filter(|_| recording.is_none())
            .map(|options| (options.rules, options.targeted));
        if let Some((rules, targeted)) = rules {
            world.set_saber_rules(rules);
            world.set_targeted_blocks(targeted);
        } else if recording.is_none() {
            world.set_targeted_blocks(crate::settings::targeted_blocks_from_env());
        }
        // A live world takes the damage multipliers the settings choose, a
        // save's too; a replay keeps its recording's. A headless live world
        // has no settings and keeps what it has.
        let damage_taken = app
            .get_resource::<crate::settings::Settings>()
            .filter(|_| recording.is_none())
            .map(crate::settings::Settings::damage_taken);
        if let Some(taken) = damage_taken {
            world.set_damage_taken(taken);
        }
        // A live world shows chosen replies as the host's settings choose; a
        // replay keeps its recording's. A headless live world has no
        // settings and keeps what it has.
        let show_replies = app
            .get_resource::<crate::settings::Settings>()
            .filter(|_| recording.is_none())
            .map(|settings| settings.on(ui::screens::options::SHOW_REPLIES));
        if let Some(on) = show_replies {
            world.set_show_replies(on);
        }
        // Synchronize persisted `[settings.<key>]` options into `SimWorld::mod_settings_mut()`
        // so ABI v7 `read_mod_setting` sees configured Options values immediately.
        let mod_setting_defaults = world.hooks().mod_settings.clone();
        let last_mod_settings = if recording.is_none() && !mod_setting_defaults.is_empty() {
            let values = app
                .get_resource::<crate::settings::Settings>()
                .map(|s| session::combat_mode::filter_mod_settings(s.values()))
                .unwrap_or_else(std::collections::BTreeMap::new);
            session::combat_mode::apply_ui_mod_settings(
                &values,
                &mod_setting_defaults,
                world.mod_settings_mut(),
            );
            values
        } else {
            std::collections::BTreeMap::new()
        };
        let last = world.snapshot();
        let source = match recording {
            Some(recording) => Source::Replay {
                recording: Box::new(recording),
                next: 0,
                install: 0,
                matched: None,
            },
            None => Source::Live {
                recorder: Some(Box::new(
                    Recorder::new(
                        rate.hz(),
                        last.clone(),
                        world.level(),
                        RECORD_EVERY,
                        world.stance_ids(),
                    )
                    .with_script(world.script_state().clone()),
                )),
            },
        };
        let request = match lifecycle.as_ref().and_then(|l| l.first.clone()) {
            Some(announcement) => LevelRequest::Module(announcement),
            None => LevelRequest::Stage(world.level().id()),
        };
        let alone = listen.is_none();
        let folder = app.resource::<RunFolder>().0.clone();
        let flight = matches!(source, Source::Live { .. }).then(|| {
            crate::flight_writer::Flight::new(
                &folder,
                rate.hz(),
                &last,
                &world.level().id(),
                world.script_state(),
            )
        });
        let solo = Solo::new_with_rules(
            world.level(),
            request,
            rate,
            &last,
            listen,
            &folder,
            rulebook,
        )
        .map_err(|error| format!("the session: {error}"))?;
        let mut states = States::default();
        states.0.insert("world".into(), true);
        states.0.insert("loading".into(), false);
        let last = Arc::new(last);
        app.insert_resource(AuthoritySnapshot(last.clone()));
        app.insert_resource(PresentedSnapshot(
            Presented::shared(last.clone()),
            vec![last.clone()],
        ));
        // The first module's resolver, as a later area change hands in its
        // own. Without it, the video memory pressure system could not read a
        // texture of the first area again, and dialogue would open the
        // module's archives on the main thread at its first line.
        let resolver = (lifecycle.as_ref()).and_then(|own| own.files_of(world.level()));
        app.insert_resource(SceneSwap {
            generation: 0,
            session_generation: 1,
            cell_rev: 0,
            body: None,
            level: world.level().clone(),
            scene: false,
            resolver,
            step: None,
        });
        app.init_resource::<crate::presented_universe::PresentedUniverse>();
        app.init_resource::<crate::presented_universe::ActiveLevels>();
        app.init_resource::<crate::stream_policy::StreamPolicy>();
        app.get_resource_or_insert_with(States::default)
            .0
            .extend(states.0);
        app.insert_resource(OwnSeat(seat));
        app.insert_resource(WorldHere { alone });
        app.init_resource::<SelectedPower>();
        app.init_resource::<Loading>();
        crate::report::game_started(app);
        let view_clock = ViewClock::new(last.clone());
        app.insert_resource(Authority {
            seat,
            world: WorldSlot::new(world),
            stepper: None,
            landed: Vec::new(),
            cut: false,
            clock: Accumulator::new(rate, last.tick),
            before: (last.tick, 0.0),
            source,
            setup: Setup { rate, ..setup },
            driver,
            aim,
            look: Look::resumed(&last, seat, setup.world.yaw),
            controls: Controls::default(),
            last,
            frames: 0,
            idle_frames: 0,
            most: 0,
            stepped_here: 0,
            stepped_beside: 0,
            reset_checked: false,
            step_policy,
            pacing: Pacing::default(),
            metrics: StepMetrics::default(),
            mod_costs: crate::mod_costs::Watch::default(),
            lifecycle,
            job: None,
            preload: crate::preload::PreloadController::new(),
            declined: Vec::new(),
            installs: Vec::new(),
            generation: 0,
            session_generation: 1,
            solo,
            flight,
            autosave_asked: false,
            writing: None,
            saves: None,
            #[cfg(feature = "probes")]
            save_gate: None,
            music_asked: None,
            rules,
            damage_taken,
            show_replies,
            mod_setting_defaults,
            last_mod_settings,
            slowed: Slowed::default(),
            answers_until: 0,
            view_clock,
        });
    }
    Ok(())
}

/// This machine's player's input as play reads it, the host's (`advance`)
/// and a joined player's (`net_join::advance`) alike: the keys' and the
/// pads' actions, the mouse's buttons among them while it holds the cursor
/// (none without a window; none held, an idle command that keeps the view,
/// while a screen, a movie or photo mode is up), and how far the mouse
/// and the pad's stick turn the view (not while a movie is up: on the
/// host the world waits for it, `movie_view`). What a movie skip, a
/// conversation, a screen or the cursor took reads as up until let go
/// (`swallow`, `pad`, before both).
#[derive(SystemParam)]
pub(crate) struct PlayerInput<'w, 's> {
    actions: Option<Res<'w, Actions>>,
    motion: Option<Res<'w, AccumulatedMouseMotion>>,
    headless: Res<'w, Headless>,
    windows: Query<'w, 's, &'static CursorOptions, With<PrimaryWindow>>,
    screens: Option<Res<'w, crate::ui_view::UiOpen>>,
    showing: Option<Res<'w, crate::movie_view::Showing>>,
    feel: Option<Res<'w, MouseFeel>>,
    scripted: Option<Res<'w, crate::scripted_input::ScriptedPlayInput>>,
    orbit: Option<Res<'w, crate::camera_tune::Orbit>>,
    /// The guns camera's field of view, which the aimed turn follows
    /// (`camera_tune::aimed_zoom`).
    camera: Option<Res<'w, crate::camera_tune::CameraTune>>,
    summary: Option<Res<'w, crate::progress::SummaryHold>>,
    wheel: Option<Res<'w, crate::hud_api::ActionWheelState>>,
    photo: Option<Res<'w, crate::photo_mode::PhotoMode>>,
    pad_feel: Option<Res<'w, crate::pad::PadFeel>>,
    lock: Option<Res<'w, crate::hud_api::ActionLockState>>,
    time: Option<Res<'w, Time>>,
    /// Aim assist for a controller with a gun in hand (`aim_assist`).
    aim: AimAssistParams<'w>,
    /// The seat of the player's character in a vehicle.
    vehicle: Option<Res<'w, crate::vehicle_use::VehicleUse>>,
    /// The screen of a mod that is open.
    mod_screens: Option<Res<'w, crate::mod_screens::ModScreens>>,
}

type AimAssistParams<'w> = (
    Option<Res<'w, crate::hud_api::AimLock>>,
    Option<Res<'w, crate::hud_api::AimAssistTune>>,
    Option<Res<'w, crate::hud_api::AimAssistApply>>,
);

/// A frame's `PlayerInput`.
pub(crate) struct Read {
    pub actions: Option<Actions>,
    /// Degrees the view turns by (`Look::turn`), if it turns.
    pub turn: Option<Vec2>,
}

impl PlayerInput<'_, '_> {
    /// Whether a movie is up (`movie_view::Showing`).
    pub(crate) fn movie_up(&self) -> bool {
        self.showing.as_ref().is_some_and(|showing| showing.0)
    }

    /// Whether KOTOR 2's status summary waits for its OK in a window
    /// (`progress::SummaryHold`).
    pub(crate) fn summary_up(&self) -> bool {
        self.summary.as_ref().is_some_and(|summary| summary.0)
    }

    /// The seat of the player's character in a vehicle (`vehicle_use`).
    pub(crate) fn vehicle(&self) -> Option<&crate::vehicle_use::VehicleUse> {
        self.vehicle.as_deref()
    }

    /// Photo mode, while it is on (`photo_mode`).
    pub(crate) fn photo(&self) -> Option<&crate::photo_mode::PhotoMode> {
        self.photo.as_deref().filter(|photo| photo.is_on())
    }

    /// The right stick's turn `pad` with aim assist applied
    /// (`aim_assist::assist`). Aim assist helps a controller alone: never
    /// while the mouse turns the view, the keys and the mouse were played
    /// with last, or the run has no window. It moves the view only while
    /// the player pushes a stick.
    fn assisted(
        &self,
        pad: Vec2,
        actions: Option<&Actions>,
        (mouse, look): (Vec2, Look),
        headless: bool,
    ) -> Vec2 {
        let (Some(actions), (Some(aim), Some(tune), Some(apply)), Some(time)) =
            (actions, &self.aim, &self.time)
        else {
            return pad;
        };
        if headless
            || !tune.on
            || mouse != Vec2::ZERO
            || !matches!(actions.device, crate::pad::Device::Pad(_))
        {
            return pad;
        }
        (apply.0)(
            pad,
            actions.aim.length(),
            actions.stick.length(),
            &aim.seen_from(look.pitch, look.yaw),
            tune,
            time.delta_secs(),
        )
    }

    /// The frame's actions and the view's turn for the body `seat` plays
    /// in `snapshot`, whose look is `look` (the angles its next command
    /// sends): where the player looks now, before this frame's turn.
    pub(crate) fn read(&self, snapshot: &Snapshot, seat: Seat, look: Look) -> Read {
        // In walk mode the keys and the mouse move the camera, never the
        // player.
        if crate::walk::on() {
            return Read {
                actions: None,
                turn: None,
            };
        }
        let headless = self.headless.0;
        // Photo mode gives the player's character no orders.
        let held = self.movie_up()
            || self.screens.as_ref().is_some_and(|open| open.0)
            || self.photo().is_some();
        // A screen of a mod can hide the cursor without letting it turn the camera.
        let keeps_still = |screens: &crate::mod_screens::ModScreens| {
            let (is_held, turns) = screens.holds_mouse(true);
            is_held && !turns
        };
        let grabbed = !self.movie_up()
            && !self.mod_screens.as_deref().is_some_and(keeps_still)
            && grabbed(self.windows.iter());
        let actions = self
            .actions
            .as_deref()
            .filter(|_| {
                // A vehicle follows the view of its pilot, so somebody who sits in one gives
                // orders without keys too.
                !headless
                    || crate::vehicle_use::sits(self.vehicle())
                    || self
                        .scripted
                        .as_ref()
                        .is_some_and(|scripted| scripted.keys_scripted())
            })
            .map(|actions| if held { Actions::default() } else { *actions });
        // Running with Always Face Forward off, the character faces the way
        // the keys point (`camera_tune::Orbit::running`), so it runs that
        // way forward: never backward or aside. Minigames own their own
        // camera and steering, so they always receive raw directional input.
        let minigame = snapshot.minigame.is_some();
        let running = !held && !minigame && self.orbit.as_ref().is_some_and(|orbit| orbit.running);
        let actions = actions.map(|actions| {
            if running {
                forward_only(actions)
            } else {
                actions
            }
        });
        let mouse = mouse_look(self.motion.as_deref(), self.feel.as_deref(), grabbed);
        let pad = actions.map_or(Vec2::ZERO, |actions| actions.turn);
        let pad = if headless || pad == Vec2::ZERO {
            pad
        } else {
            let raised = snapshot
                .body(seat)
                .and_then(|entity| entity.fighter.as_ref())
                .filter(|fighter| fighter.alive())
                .map_or(0.0, |fighter| fighter.shooting.aim_share());
            let ads = self.pad_feel.as_deref().map_or(1.0, |feel| feel.ads);
            let zoom = crate::camera_tune::aimed_zoom(self.camera.as_deref());
            crate::pad::aimed_turn(pad, raised, ads, zoom)
        };
        let pad = self.assisted(pad, actions.as_ref(), (mouse, look), headless);
        let direct = actions.map_or(Vec2::ZERO, |actions| actions.look);
        let stick = pad + direct;
        // The orbit held, or the player standing with Always Face Forward
        // off, turns the camera, not the player (`camera_tune`). As the
        // player moves, it turns to face where the camera looks (`hand`).
        let orbit = self.orbit.as_deref();
        let standing = !minigame && orbit.is_some_and(|orbit| orbit.standing);
        let orbiting = !minigame && (orbit.is_some_and(|orbit| orbit.held) || standing);
        let hand = if minigame {
            Vec2::ZERO
        } else {
            orbit.map_or(Vec2::ZERO, |orbit| orbit.hand)
        };
        // The power wheel open takes the mouse and the right stick for its
        // pointer (`wheel_view`).
        let wheeling = self.wheel.as_ref().is_some_and(|wheel| wheel.open);
        let turning =
            !headless && !self.movie_up() && !orbiting && !wheeling && self.photo().is_none();
        // A headless run's commands turn the view (`ui look`) through the
        // stick's turn.
        let scripted = headless && stick != Vec2::ZERO && !standing;
        // The mouse while it holds the cursor, the stick while it turns.
        let turn =
            (turning && (grabbed || stick != Vec2::ZERO) || scripted).then_some(mouse + stick);
        // Locked on, the view follows the enemy (`lock_on::follow`), and
        // neither the mouse nor the stick turns it. A headless run locks on
        // only by its commands (`ui key hold lock_on`), and follows too.
        let locked = (self.lock.as_deref())
            .and_then(|lock| lock.aim)
            .filter(|_| !self.movie_up() && self.photo().is_none())
            .and_then(|aim| {
                let view = locked_view(snapshot, seat, look)?;
                Some(crate::hud_api::lock_follow(
                    view,
                    aim,
                    self.time.as_deref().map_or(0.0, Time::delta_secs),
                ))
            });
        let turn = match locked {
            Some(follow) if !held => Some(follow),
            Some(_) => None,
            None => turn,
        };
        // The view of somebody who sits down turns to the front of the vehicle, also while the
        // mouse only turns the camera. It turns from the look that goes to the host, because the
        // view in the snapshot is older. On the way from a room into space the game can see the
        // character sit down twice, and the second time there is nothing left to turn.
        let vehicle = self.vehicle();
        let front = vehicle.and_then(|used| {
            let view = locked_view(snapshot, seat, look)?;
            Some(crate::vehicle_use::turn_from(view, used.front?))
        });
        let own =
            hand + vehicle.map_or(Vec2::ZERO, |used| used.turned) + front.unwrap_or(Vec2::ZERO);
        Read {
            turn: match (turn, own != Vec2::ZERO) {
                (Some(turn), _) => Some(turn + own),
                (None, true) => Some(own),
                (None, false) => None,
            },
            actions,
        }
    }
}

/// The view (degrees: pitch down, yaw) that `look` gives the body `seat`
/// plays in `snapshot`: the look's angles with the offset the sim adds to
/// them (a saber move holding the view, a script's facing), as the body's
/// view and command angles in `snapshot` differ. Lock-on turns the view from
/// here, not from the presented view, which lags the look by the frames the
/// sim has not shown yet.
fn locked_view(snapshot: &Snapshot, seat: Seat, look: Look) -> Option<Vec2> {
    let player = snapshot.body(seat)?.player?;
    let [pitch, yaw, _] = player.command_angles.map(sim::math::short_to_degrees);
    let offset_pitch = sim::combat::mind::turn(player.view[0], pitch);
    let offset_yaw = sim::combat::mind::turn(player.view[1], yaw);
    Some(Vec2::new(look.pitch + offset_pitch, look.yaw + offset_yaw))
}

/// `actions` with their movement turned straight ahead: the movement keys
/// as [Forward] alone, the left stick pushed as far forward as it was
/// pushed any way.
fn forward_only(mut actions: Actions) -> Actions {
    let keyed = [
        Action::Forward,
        Action::Backward,
        Action::Left,
        Action::Right,
    ]
    .into_iter()
    .any(|key| actions.held(key));
    for key in [Action::Backward, Action::Left, Action::Right] {
        actions.set_held(key, false);
    }
    actions.set_held(Action::Forward, keyed && actions.stick == Vec2::ZERO);
    actions.stick = Vec2::new(0.0, actions.stick.length().min(1.0));
    actions
}

/// What photo mode does to the cursor this frame: holds and hides it while
/// photo mode is on (`Some(true)`), lets it go as photo mode ends in a
/// conversation (`Some(false)`), and leaves it alone otherwise (`None`).
/// `was_photo` is whether photo mode was on the frame before, and is set to
/// `photo` for the next frame.
pub(crate) fn photo_cursor(photo: bool, was_photo: &mut bool, talking: bool) -> Option<bool> {
    let was = std::mem::replace(was_photo, photo);
    (photo || was && talking).then_some(photo)
}

/// Tracks cursor-grab transitions across frames, reset when returning to menu.
#[derive(Resource, Default)]
pub(crate) struct CursorState {
    was_open: Option<bool>,
    was_photo: bool,
    was_overlay: bool,
}

/// In a window, the mouse turns the player: the cursor is held and hidden;
/// a screen opening lets it go, the last one closing (or a click) takes it
/// again; a conversation's screen frees it meanwhile (`dialogue_view`).
#[allow(clippy::too_many_arguments, clippy::type_complexity)]
pub(crate) fn grab_cursor(
    headless: Res<Headless>,
    screens: Option<Res<crate::ui_view::UiOpen>>,
    buttons: Option<Res<ButtonInput<MouseButton>>>,
    replies: Option<Res<crate::dialogue_view::ReplyInput>>,
    mut swallowed: ResMut<crate::swallow::Swallowed>,
    mut cursor_state: ResMut<CursorState>,
    mut windows: Query<&mut CursorOptions, With<PrimaryWindow>>,
    (photo, overlay, mod_cursor, presented, mod_screens): (
        Option<Res<crate::photo_mode::PhotoMode>>,
        Option<Res<crate::reshade::Overlay>>,
        Option<Res<crate::view_mods::ModCursor>>,
        Option<Res<PresentedSnapshot>>,
        Option<Res<crate::mod_screens::ModScreens>>,
    ),
) {
    if headless.0 {
        return;
    }
    // ReShade's overlay takes the mouse while it is open: the cursor is free
    // and shown. As it closes, play decides the cursor again from scratch,
    // so a screen or a conversation that opened meanwhile keeps it free.
    let overlay = overlay.is_some_and(|overlay| overlay.0);
    match crate::reshade::overlay_cursor(overlay, &mut cursor_state.was_overlay) {
        crate::reshade::OverlayCursor::Free => {
            for mut cursor in &mut windows {
                if cursor.grab_mode != CursorGrabMode::None || !cursor.visible {
                    cursor.grab_mode = CursorGrabMode::None;
                    cursor.visible = true;
                }
            }
            return;
        }
        crate::reshade::OverlayCursor::Decide => cursor_state.was_open = None,
        crate::reshade::OverlayCursor::Leave => {}
    }
    // Photo mode holds the cursor, so the mouse looks with no button held,
    // in a conversation too; one left in a conversation frees it again.
    let photo = photo.is_some_and(|photo| photo.is_on());
    let talking = replies.is_some_and(|input| input.active);
    if let Some(held) = photo_cursor(photo, &mut cursor_state.was_photo, talking) {
        for mut cursor in &mut windows {
            cursor.grab_mode = if held {
                CursorGrabMode::Locked
            } else {
                CursorGrabMode::None
            };
            cursor.visible = !held;
        }
        return;
    }
    if talking {
        return;
    }
    let open = screens.is_some_and(|screens| screens.0);
    // A view mod's free cursor while its combat mode is on (View ABI v3).
    // An open screen, a conversation and photo mode come before it in the
    // cursor stack (`session::view_rig::cursor_owner`). While the mod holds
    // the cursor, `was_open` forgets, so the stock cursor is taken again
    // once the mod lets it go.
    let context = session::view_rig::CursorContext {
        ui_open: open,
        talking,
        photo,
        minigame: presented.is_some_and(|presented| presented.0.current().minigame.is_some()),
        mod_mode: mod_cursor.as_deref().and_then(|cursor| cursor.mode),
        rmb_held: buttons
            .as_deref()
            .is_some_and(|buttons| buttons.pressed(MouseButton::Right)),
        ..Default::default()
    };
    if session::view_rig::cursor_owner(context) == session::view_rig::CursorOwner::ViewMod {
        let shown = session::view_rig::mod_cursor_free(context);
        let grab = if shown {
            CursorGrabMode::None
        } else {
            CursorGrabMode::Locked
        };
        for mut cursor in &mut windows {
            if cursor.grab_mode != grab || cursor.visible != shown {
                cursor.grab_mode = grab;
                cursor.visible = shown;
            }
        }
        cursor_state.was_open = None;
        return;
    }
    // The screen of a mod that hides the cursor (`ui::screen_files::Cursor`). Once it shows the
    // cursor again, or closes, the cursor is decided from scratch.
    let right_held = context.rmb_held;
    let hides = |screens: &crate::mod_screens::ModScreens| screens.holds_mouse(right_held).0;
    if open && mod_screens.as_deref().is_some_and(hides) {
        for mut cursor in &mut windows {
            if cursor.grab_mode != CursorGrabMode::Locked || cursor.visible {
                cursor.grab_mode = CursorGrabMode::Locked;
                cursor.visible = false;
            }
        }
        cursor_state.was_open = None;
        return;
    }
    let release = open && cursor_state.was_open != Some(true);
    let clicked = buttons
        .as_ref()
        .is_some_and(|b| b.just_pressed(MouseButton::Left));
    let free = windows
        .iter()
        .any(|cursor| cursor.grab_mode == CursorGrabMode::None);
    let take = !open && (cursor_state.was_open != Some(false) || clicked);
    if let Some(buttons) = buttons.as_deref().filter(|_| take && clicked && free) {
        swallowed.button(MouseButton::Left, buttons);
    }
    // The last screen closing under a held button (Take All, whose screen
    // closes once the host has emptied the container, frames after the
    // click): the press was the screen's, not play's (`swallow`).
    if let Some(buttons) = buttons
        .as_deref()
        .filter(|_| !open && cursor_state.was_open == Some(true))
    {
        for button in [MouseButton::Left, MouseButton::Right] {
            swallowed.button(button, buttons);
        }
    }
    cursor_state.was_open = Some(open);
    for mut cursor in &mut windows {
        if release {
            cursor.grab_mode = CursorGrabMode::None;
            cursor.visible = true;
        } else if take {
            cursor.grab_mode = CursorGrabMode::Locked;
            cursor.visible = false;
        }
    }
}

/// Seat 0's command in `kjk sim view`: the movement keys (or the stick),
/// jump and crouch, looking along +Y.
pub(crate) fn keyboard(actions: &Actions) -> Command {
    let (forward, right) = crate::pad::step(actions, false, || false);
    let axis =
        |plus, minus| 127 * i8::from(actions.held(plus)) - 127 * i8::from(actions.held(minus));
    Command {
        angles: view_angles(0.0, 90.0),
        forward,
        right,
        up: axis(Action::Jump, Action::Crouch),
        ..Command::default()
    }
}

/// What the player chose that outlives a key press (JA's `weapon`): the
/// hand out, and its last answer to a conversation (held,
/// `sim::script::dialogue::answer`). The power the force button casts
/// comes from the action bar each frame (`bar_view::BarUse`).
#[derive(Debug, Clone, Default)]
pub struct Controls {
    pub weapon: u8,
    pub reply: u8,
    /// The `--moves` script's last answer byte, and the byte last sent
    /// (`scripted`).
    script_reply: u8,
    sent: u8,
}

impl Controls {
    /// A scripted run's answer byte for a tick: the held one, which the
    /// screens answer into at once (`ui nav`, `ui press`), and the
    /// script's own answers (`reply N`). A tick carries one new answer: a
    /// script's that comes with a screen's not yet sent waits a tick.
    pub(crate) fn scripted(&mut self, script: u8) -> u8 {
        if self.reply == self.sent && script != self.script_reply {
            self.script_reply = script;
            if let Some(pick) = dialogue::pick_of(script) {
                self.reply = dialogue::answer(self.reply, pick);
            }
        }
        self.sent = self.reply;
        self.reply
    }

    /// This frame's choices: in a conversation (`talk`) the answer the
    /// conversation screen took (`picked`, `dialogue_view::ReplyInput`);
    /// else the right or the left hand's weapon out (their keys, ] and [
    /// unless rebound).
    pub(crate) fn update(
        &mut self,
        actions: &Actions,
        talk: Option<&Conversation>,
        picked: Option<Pick>,
    ) {
        if talk.is_some() {
            if let Some(pick) = picked {
                self.reply = dialogue::answer(self.reply, pick);
            }
        } else {
            if actions.pressed(Action::RightHand) {
                self.weapon = 0;
            }
            if actions.pressed(Action::LeftHand) {
                self.weapon = 1;
            }
        }
    }
}

/// The line through the middle of the own screen as the last frame drew it
/// (`Command::aim`, set by `play_view` from its camera's ray; none while no
/// camera of the player's looks): every own command carries it, so its
/// shots go where the screen's middle looks.
///
/// The second number is the hold bits the view adds to every own command
/// (`sim::holds`, `play_view::own_holds`). `KEEP_OUT` is always held, so
/// the weapon in hand is not put away after a fight. `LOWERED` is held in
/// the low ready (`holster_view`). `EYES` is held while the player looks
/// through the character's own eyes, so a gun raised to the eye fires along
/// its sights.
#[derive(Resource, Default)]
pub struct CameraAim(pub [i8; 3], pub u16);

/// The player's command in `kjk play`: the mouse looks, WASD moves (or the
/// pad's stick, as far as it is pushed: `pad::step`), space
/// jumps, C crouches, Shift walks (JA's client sends 64 for a
/// walk); E is the target's (`target_view`: its chosen action, a revive
/// among them), not the use bit; the left mouse button attacks, the right
/// one (each rebinds as a key does) is the weapon's other mode (a throw or
/// kata with a saber) and also aims a blaster (`Action::Aim`); G kicks; ]
/// and [ pick the hand, L cycles the saber style (T too, with a single blade
/// in hand), X turns stealth mode on or off (H holsters: `holster_view`).
/// The action bar's slot in use (`bar`) adds its buttons and picks the
/// power the force button casts.
/// The right mouse button also blocks by default (`share_button`), by what
/// the player's character holds (`hand`). R (`Action::DuelAltAttack`) is a
/// blaster's feat attack with a blaster in hand. With anything else in hand
/// it is the alternate attack, whatever the right button does. A pad's
/// chord that is also the attack under the block
/// (`Actions::feat_under_block`) makes only a blaster's feat attack. What is
/// in hand is read at most once, and only when the shared button, the stick,
/// R or the next-feat key needs it.
pub fn player_command(
    actions: &Actions,
    look: Look,
    (controls, bar): (&Controls, &crate::hud_api::BarUse),
    hand: impl FnOnce() -> InHand,
) -> Command {
    let hand = std::cell::LazyCell::new(hand);
    let held = |action| actions.held(action);
    // A mine being laid keeps the character still (`BarUse::still`).
    let (forward, right) = if bar.still {
        (0, 0)
    } else {
        crate::pad::step(actions, held(Action::Walk), || hand.blaster)
    };
    let walk = held(Action::Walk) || crate::pad::walks(forward, right);
    let crouch = held(Action::Crouch);
    let pressed = [
        (walk, buttons::WALKING),
        (held(Action::Attack), buttons::ATTACK),
        (held(Action::AltAttack), buttons::ALT_ATTACK),
        // With a single blade, the next-feat key is the saber style key.
        // While Orbit is held on a gamepad chord (`LB + DPadLeft`), defer
        // `SABER_STYLE` until `pressed` fires on release so free-look doesn't
        // cycle saber styles on frame 1.
        (
            actions.pressed(Action::SaberStyle)
                || (held(Action::SaberStyle) && !held(Action::Orbit))
                || held(Action::NextFeat) && hand.single_blade,
            buttons::SABER_STYLE,
        ),
        (held(Action::Stealth), buttons::STEALTH),
    ];
    let command = Command {
        angles: view_angles(look.pitch, look.yaw),
        forward,
        right,
        up: if held(Action::Jump) {
            127
        } else if crouch {
            -127
        } else {
            0
        },
        buttons: pressed
            .iter()
            .filter(|(on, _)| *on)
            .fold(bar.buttons, |bits, (_, button)| bits | button),
        weapon: controls.weapon,
        force: bar.force.unwrap_or(0),
        reply: controls.reply,
        // Set by `vehicle_use::steer` while the character sits in a vehicle.
        vehicle_axes: sim::VehicleAxes::default(),
        // The camera's, put in as the command is sent (`CameraAim`).
        aim: [0; 3],
        holds: [
            (held(Action::Block), sim::holds::BLOCK),
            (held(Action::Kick), sim::holds::KICK),
            (held(Action::Aim), sim::holds::AIM),
        ]
        .iter()
        .filter(|(on, _)| *on)
        .fold(bar.holds, |bits, (_, bit)| bits | bit),
        extra: actions.mod_extra,
    };
    let mut command = share_button(command, actions.block_shared, || *hand);
    let own_key = held(Action::DuelAltAttack);
    if (own_key || actions.feat_under_block) && (hand.blaster || hand.off_blaster) {
        command.holds |= sim::holds::FEAT;
    } else if (own_key || actions.feat_under_block) && hand.bare {
        command.holds |= sim::holds::GRAB;
        // On the pad, LB with RT also sets ATTACK (`UNDER_BLOCK`); drop it so
        // grabbing does not throw a punch at the same time.
        if actions.feat_under_block {
            command.buttons &= !buttons::ATTACK;
        }
    } else if own_key {
        // The alternate attack's own key is never the shared button's press.
        command.buttons |= buttons::ALT_ATTACK;
    }
    command
}

/// What the button Block shares decides by: the session's saber rules and
/// what the body the seat moves holds.
#[derive(Debug, Clone, Copy)]
pub struct InHand {
    pub rules: sim::combat::saber::SaberRules,
    /// What it holds is a blade the sim lets a block be held with
    /// (`sim::combat::saber::duel::can_hold`): a lightsaber, lit or put
    /// away (the block lights it), or a melee blade such as a sword, a
    /// vibroblade or a staff.
    pub blade: bool,
    /// What it holds is a blaster, which aims with the alternate attack's
    /// button (`pad::step`).
    pub blaster: bool,
    /// Hybrid stance: single lightsaber in right hand with an off-hand blaster
    /// pistol in the left. R (`DuelAltAttack`) emits `holds::FEAT` to fire the
    /// off-hand pistol while RMB keeps blocking.
    pub off_blaster: bool,
    /// Bare hands (`Delivery::Unarmed`). Under the Advanced rules, the shared
    /// right mouse button stays reserved for Block (`share_button`) so players
    /// kick with `G` on keyboard/mouse and `LT` on pad, and grab with `R` or
    /// `LB + RT` (`holds::GRAB`).
    pub bare: bool,
    /// What it holds is a single blade with no blade in the other hand
    /// (`sim::combat::picks::single_blade`). The next-feat key then cycles
    /// the saber style, as the saber style key does.
    pub single_blade: bool,
}

impl InHand {
    /// Under the duel rules, with a lightsaber, a melee blade, or bare hands.
    fn blocks(self) -> bool {
        self.rules.block_button() && (self.blade || self.bare)
    }

    /// What the body `seat` moves holds in `last` (`Snapshot::body`: its own
    /// character, or the companion it drives or leads with). A seat with no
    /// living body holds nothing.
    pub fn of(last: &Snapshot, level: &Level, seat: Seat) -> InHand {
        use sim::combat::Delivery;
        let body = last
            .body(seat)
            .filter(|entity| entity.fighter.is_some_and(|f| f.alive()));
        let delivery = body.map(|entity| {
            crate::cast::weapon(entity, &sim::Instances::in_snapshot(level, last)).delivery
        });
        let (single_blade, off_blaster) = body.map_or((false, false), |entity| {
            let sheet = crate::cast::worn_sheet(last, entity, level);
            let single =
                (entity.fighter).is_some_and(|f| sim::combat::picks::single_blade(&sheet, f.hand));
            let off = sheet.hybrid_offhand_blaster().is_some();
            (single, off)
        });
        InHand {
            rules: last.saber_rules,
            blade: matches!(delivery, Some(Delivery::Saber(_) | Delivery::Melee)),
            blaster: matches!(delivery, Some(Delivery::Blaster(_))),
            off_blaster,
            bare: matches!(delivery, Some(Delivery::Unarmed)),
            single_blade,
        }
    }
}

/// Who gets a press of the one input that Block and the alternate attack
/// are both bound to (`shared`), as they are by default on the right mouse
/// button. Under the duel rules, while the body the player moves, their own
/// character or a companion, holds a lightsaber or a melee blade (`hand`),
/// lit or put away, the press blocks and sends no alternate attack.
/// Otherwise it is the alternate attack and sends no block. When Block is
/// bound to an input of its own, both actions work independently and the
/// command is left as it is.
pub(crate) fn share_button(
    mut command: Command,
    shared: bool,
    hand: impl FnOnce() -> InHand,
) -> Command {
    let both = command.buttons & buttons::ALT_ATTACK != 0 && command.holds & sim::holds::BLOCK != 0;
    if !shared || !both {
        return command;
    }
    if hand().blocks() {
        command.buttons &= !buttons::ALT_ATTACK;
    } else {
        command.holds &= !sim::holds::BLOCK;
    }
    command
}

/// `command` turned to look at the chest (`mind::chest_of`: a hovering
/// droid's middle) of the creature tagged `tag`
/// nearest seat 0 in `last`, the living first (unchanged with none):
/// scripted fights that hit, and stay on the body when it falls, for
/// filming them.
fn aimed(command: Command, last: &Snapshot, level: &Level, tag: &str) -> Command {
    use sim::combat::mind;
    let Some(me) = last.own(Seat(0)).and_then(|e| e.player) else {
        return command;
    };
    let objects = sim::Instances::in_snapshot(level, last);
    let tagged = |entity: &sim::EntityState| crate::cast::is_tagged(entity, &objects, tag);
    let distance = |them: &sim::motion::MotionState| {
        let d = sim::math::sub(them.origin, me.origin);
        sim::math::dot(d, d)
    };
    let nearest = last
        .entities
        .iter()
        .filter(|e| tagged(e))
        .filter_map(|e| Some((!e.fighter?.alive(), e.player?, e)))
        .min_by(|(a_dead, a, _), (b_dead, b, _)| {
            a_dead.cmp(b_dead).then(distance(a).total_cmp(&distance(b)))
        });
    let Some((_, them, entity)) = nearest else {
        return command;
    };
    let chest = mind::chest_of(&them, sim::bulk_of(objects.of_entity(entity)));
    let (pitch, yaw) = mind::aim(mind::crosshair(&me), chest);
    Command {
        angles: mind::looking(&me, pitch, yaw).angles,
        ..command
    }
}

/// A tick the world was stepped to beside a frame: what the frame after
/// it gives the session and shows.
struct Landed {
    input: TickInput,
    snapshot: Arc<Snapshot>,
    notices: Vec<(Seat, sim::notice::Notice)>,
    mod_combat_logs: Vec<sim::hooks::ModCombatLogEntry>,
    mod_floating_feedback: Vec<sim::hooks::ModFloatingFeedbackEntry>,
    for_net: Option<crate::sim_worker::ForNet>,
    stepped_at: net::NetTime,
    step_us: u64,
    published_epoch: Option<u16>,
}

impl Authority {
    /// A save of the world, which is home and in the state `snapshot`.
    fn save_of(&self, snapshot: Snapshot) -> sim::Save {
        sim::Save {
            hz: self.setup.rate.hz(),
            level: self.world.level().id(),
            script: self.world.script_state().clone(),
            snapshot,
            stances: self.world.stance_ids(),
            power_labels: self.world.power_labels(),
            feat_labels: self.world.feat_labels(),
            mods: self.world.saved_mods(),
        }
    }

    /// A live world's recording so far kept beside (`inputs-<tick>.kjkr`)
    /// and one started from `after`, the world now: what a replay of it
    /// would not do happened (a save loaded).
    fn record_anew(&mut self, after: &Snapshot, folder: &std::path::Path) {
        let Source::Live {
            recorder: Some(recorder),
        } = &mut self.source
        else {
            return;
        };
        let before = std::mem::replace(
            recorder,
            Box::new(
                Recorder::new(
                    self.setup.rate.hz(),
                    after.clone(),
                    self.world.level(),
                    RECORD_EVERY,
                    self.world.stance_ids(),
                )
                .with_script(self.world.script_state().clone()),
            ),
        );
        let path = folder.join(format!("inputs-{}.kjkr", after.tick));
        let ended = before.finish_encoded(&self.last);
        if let Err(error) = std::fs::write(&path, ended) {
            error!(target: "sim", "{}: {error}", path.display());
        }
    }

    /// What the code of the mods has used up to now.
    fn look_at_mods(&mut self) -> crate::mod_costs::Look {
        self.settle();
        let traffic = self.solo.mod_traffic();
        crate::mod_costs::Look::new(self.last.tick, self.world.mod_costs(), &traffic)
    }

    fn script_runs(&mut self) -> std::collections::BTreeMap<String, usize> {
        self.settle();
        self.world.script_report().runs.clone()
    }

    /// Each script error of the run so far, and each script stopped for
    /// running too long, as `script name: error`.
    fn script_faults(&mut self) -> Vec<String> {
        self.settle();
        let report = self.world.script_report();
        report
            .faults
            .iter()
            .chain(&report.runaways)
            .cloned()
            .collect()
    }

    fn is_checked_in(&self) -> bool {
        self.stepper.as_ref().is_some_and(Stepper::is_checked_in)
    }

    fn in_flight(&self) -> usize {
        self.stepper.as_ref().map_or(0, Stepper::in_flight)
    }

    fn reset_clock(&mut self, tick: u64) {
        self.metrics.dropped_ms_total += self.clock.dropped().as_millis() as u64;
        self.clock = Accumulator::new(self.setup.rate, tick);
    }

    fn record_stepped(&mut self, stepped: Vec<crate::sim_worker::Stepped>) {
        self.stepped_beside += stepped.len() as u64;
        if !stepped.is_empty() {
            self.metrics.last_step_at = Some(Instant::now());
        }
        for stepped in stepped {
            self.metrics.step_busy_us_total += stepped.step_us;
            self.pacing.stepped(stepped.step_us);
            if let Source::Live {
                recorder: Some(recorder),
            } = &mut self.source
            {
                recorder.record(stepped.msec, &stepped.input, &stepped.snapshot);
            }
            if let Some(flight) = &mut self.flight {
                flight.tick(stepped.msec, &stepped.input, &stepped.snapshot);
            }
            self.solo.ask_about_trades(&stepped.held_trades);
            let snapshot = stepped.snapshot;
            self.last = snapshot.clone();
            self.landed.push(Landed {
                input: stepped.input,
                snapshot,
                notices: stepped.notices,
                mod_combat_logs: stepped.mod_combat_logs,
                mod_floating_feedback: stepped.mod_floating_feedback,
                for_net: stepped.for_net,
                stepped_at: stepped.stepped_at,
                step_us: stepped.step_us,
                published_epoch: stepped.published_epoch,
            });
        }
    }

    fn finish_drained(&mut self, drained: crate::sim_worker::Drained) {
        self.record_stepped(drained.stepped);
        if drained.ended {
            self.cut = true;
            self.reset_clock(self.last.tick);
        }
        if !drained.unstepped.is_empty() {
            self.cut = true;
            self.solo.unstepped(drained.unstepped);
        }
    }

    fn poll_stepped(&mut self) {
        let drained = Stepper::poll(&mut self.world, &mut self.stepper);
        self.finish_drained(drained);
    }

    /// Waits for the `queued_now` ticks this frame has just queued, as long
    /// as `Pacing::wait_for` says.
    fn wait_landed(&mut self, queued_now: usize) {
        if self.in_flight() == 0 {
            return;
        }
        let Some(wait) = self.pacing.wait_for(self.step_policy.landing, queued_now) else {
            return;
        };
        let _span = bevy::log::info_span!("sim.wait").entered();
        let started = Instant::now();
        let drained = Stepper::wait_landed(&mut self.world, &mut self.stepper, wait);
        self.metrics.record_wait(started.elapsed());
        self.finish_drained(drained);
    }

    /// Whether a player has called a break and no resume is waiting to
    /// step past it (`Solo::resume_waiting`).
    fn on_break(&self) -> bool {
        self.last.paused_by.is_some() && !self.solo.resume_waiting()
    }

    fn wait_for_room(&mut self) {
        if self.in_flight() == 0 {
            return;
        }
        let _span = bevy::log::info_span!("sim.wait").entered();
        let started = Instant::now();
        let drained = Stepper::wait_one(&mut self.world, &mut self.stepper);
        self.metrics.record_wait(started.elapsed());
        self.metrics.cap_hits += 1;
        self.finish_drained(drained);
    }

    fn settle(&mut self) {
        if self.world.home() {
            return;
        }
        let _span = bevy::log::info_span!("sim.wait").entered();
        let started = Instant::now();
        let drained = Stepper::home(&mut self.world, &mut self.stepper);
        self.metrics.record_wait(started.elapsed());
        self.finish_drained(drained);
    }

    #[allow(clippy::too_many_arguments)]
    fn come_home(
        &mut self,
        presented: &mut PresentedSnapshot,
        authority_snapshot: &mut AuthoritySnapshot,
        world_tick: &mut WorldTick,
        ui: &mut Option<ResMut<crate::ui_view::Ui>>,
        loading: &mut Loading,
        states: &mut States,
        mod_logs: &mut Option<ResMut<crate::message_log::IncomingModCombatLogs>>,
        mod_floaties: &mut Option<ResMut<crate::floaty_view::IncomingModFloatingFeedback>>,
        stepped: &mut usize,
        frame_step_us: &mut u64,
        held_up: &mut bool,
    ) {
        self.settle();
        let settled = ingest_landed(
            self,
            presented,
            authority_snapshot,
            world_tick,
            ui,
            loading,
            states,
            mod_logs,
            mod_floaties,
        );
        *stepped += settled.stepped;
        *frame_step_us += settled.step_us;
        *held_up |= settled.held_up;
    }

    fn submit_orders(&mut self, orders: Vec<Order>, queued: bool) {
        if orders.is_empty() {
            return;
        }
        self.metrics.first_step_at.get_or_insert_with(Instant::now);
        let installs = self.lifecycle.is_some();
        let reset_checked = std::mem::take(&mut self.reset_checked);
        let paused_by = crate::solo::Break::of(&self.last);
        let host = self.solo.hosting().then(|| HostLink {
            hosted: self.solo.shared_hosted(),
            waker: queued.then(|| self.solo.net_waker()).flatten(),
        });
        if queued {
            Stepper::submit_queued(
                &mut self.world,
                &mut self.stepper,
                orders,
                installs,
                reset_checked,
                paused_by,
                host,
            );
        } else {
            Stepper::submit_batched(
                &mut self.world,
                &mut self.stepper,
                orders,
                installs,
                reset_checked,
                paused_by,
                host,
            );
        }
    }

    /// A step stepped that asks for no transition: the ones that failed
    /// before may be asked for again.
    fn forget_declined(&mut self, transition: Option<&sim::Transition>) {
        if transition.is_none() {
            self.declined.clear();
        }
    }

    /// Starts planning `request` on a thread of its own, if the session
    /// installs modules and this transition did not fail before (a command
    /// or a replay asks regardless). Its loading screen's hint comes from
    /// where the hints stand in `ask`, else in the world now.
    fn start(
        &mut self,
        request: Request,
        commanded: bool,
        expect: Option<Announcement>,
        ask: Option<HintAsk>,
        loading: &mut Loading,
    ) -> bool {
        if self.lifecycle.is_none() || self.job.is_some() {
            return false;
        }
        let key = (request.module.clone(), request.arrival.clone());
        if !commanded && expect.is_none() && self.declined.contains(&key) {
            return false;
        }
        self.settle();
        let ask = ask.unwrap_or_else(|| HintAsk {
            hints: self.world.hints(),
            visited: self.last.visited(&request.module),
        });
        let Some(lifecycle) = &self.lifecycle else {
            return false;
        };
        let key = (request.module.clone(), request.arrival.clone());
        if !commanded && expect.is_none() && self.declined.contains(&key) {
            return false;
        }
        self.preload.on_transition(&request.module);
        let installer = lifecycle.installer.clone();
        let scene = lifecycle.body.is_some();
        info!(
            target: "lifecycle",
            module = %request.module,
            seats = request.seats,
            players = request.players,
            "planning"
        );
        self.solo.installing(&request);
        let mut job = Job::spawn(
            installer,
            request,
            Some(ask),
            scene,
            Duration::ZERO,
            loading,
        );
        job.commanded = commanded;
        job.expect = expect;
        self.job = Some(job);
        true
    }

    /// A replay's next install, if it is made after `tick`: planning it
    /// starts (the replay waits for it, as a live session waits for its
    /// installs). A replay with no installer to plan it stops, unmatched.
    fn replay_install(&mut self, tick: u64, loading: &mut Loading) -> bool {
        let Source::Replay {
            recording,
            install,
            next,
            matched,
        } = &mut self.source
        else {
            return false;
        };
        let Some(announcement) = recording.installs.get(*install).filter(|a| a.tick == tick) else {
            return false;
        };
        let announcement = announcement.clone();
        *install += 1;
        if self.lifecycle.is_none() {
            error!(target: "sim", module = %announcement.module, "the replay installs a module, and nothing here plans one");
            *next = recording.ticks.len();
            *matched = Some(false);
            return false;
        }
        self.start(
            Request::of(&announcement),
            false,
            Some(announcement),
            None,
            loading,
        )
    }
}

/// What a save records beside the world. That is the time played and the
/// layers of the profile that the session loaded (`saves::Meta::profile_layers`).
#[derive(bevy::ecs::system::SystemParam)]
pub(crate) struct SaveRecord<'w> {
    played: Option<Res<'w, crate::save_view::Played>>,
    layers: Option<Res<'w, crate::profile::SavedLayers>>,
}

impl SaveRecord<'_> {
    /// The time played now, in whole seconds. None when it is unknown.
    pub(crate) fn played(&self) -> Option<u64> {
        self.played.as_ref().and_then(|played| played.now())
    }

    /// The profile's layers. A session without a profile records none.
    pub(crate) fn layers(&self) -> Vec<saves::ProfileLayerMeta> {
        self.layers
            .as_ref()
            .map(|layers| layers.0.clone())
            .unwrap_or_else(Vec::new)
    }
}

/// A save asked for (`save_view`), made between ticks: the world as it
/// stands and the script VM's state, written with what the screens show of
/// it, unless KOTOR would refuse it now (`saves::refusal`, a module
/// loading, a movie holding the world).
fn save_world(
    mut authority: ResMut<Authority>,
    mut request: ResMut<crate::save_view::SaveRequest>,
    mut told: SaveTold,
    (made, record): (Option<Res<crate::character::Made>>, SaveRecord),
    showing: Option<Res<crate::movie_view::Showing>>,
    own: Option<Res<OwnSeat>>,
) {
    let authority = &mut *authority;
    told.tell_written(authority);
    // One save is written at a time. The next one waits for it.
    if authority.writing.is_some() {
        return;
    }
    let Some(asked) = request.0.take() else {
        return;
    };
    let on_screen = asked.on_screen;
    let movie = showing.is_some_and(|showing| showing.0);
    let seat = own.map_or(Seat(0), |own| own.0);
    let character = made.and_then(|made| made.0.clone());
    let begun = store(
        authority,
        (Slot::Named(asked.slot), Asker::Player { on_screen }),
        asked.name,
        asked.area,
        Recorded {
            character,
            party: asked.party,
            played: record.played(),
            shot: asked.shot,
            layers: record.layers(),
        },
        movie,
        seat,
    );
    match begun {
        Ok(()) => told.tell_written(authority),
        Err(why) => told.tell_player(Err(why), on_screen),
    }
}

/// Who hears of a save that is written.
#[derive(bevy::ecs::system::SystemParam)]
struct SaveTold<'w> {
    outcome: ResMut<'w, crate::save_view::SaveOutcome>,
    autosaved: ResMut<'w, crate::save_view::Autosaved>,
    settings: Option<Res<'w, crate::settings::Settings>>,
    headless: Option<Res<'w, Headless>>,
}

impl SaveTold<'_> {
    /// Tells of the save that another thread wrote, when it is done. A run without a window does
    /// not measure its frames, so it waits for the save. A script finds the file in the same frame.
    fn tell_written(&mut self, authority: &mut Authority) {
        let waits = self.headless.as_ref().is_some_and(|headless| headless.0);
        let is_done = |writing: &mut Writing| waits || writing.is_done();
        let Some(writing) = authority.writing.take_if(is_done) else {
            return;
        };
        let (asker, stored) = writing.finish();
        match (asker, stored) {
            (Asker::Player { on_screen }, stored) => {
                let result = stored.map(|stored| {
                    let host = self.settings.as_ref().map_or_else(
                        || crate::settings::Settings::load().host_id().to_string(),
                        |settings| settings.host_id().to_string(),
                    );
                    let Stored { id, meta, copy, .. } = stored;
                    send_copies(&mut authority.solo, host, &id, &meta, &copy);
                    id
                });
                self.tell_player(result, on_screen);
            }
            (Asker::Game, Ok(_)) => self.autosaved.0 = true,
            (Asker::Game, Err(why)) => warn!(target: "saves", "no autosave: {why}"),
        }
    }

    fn tell_player(&mut self, result: Result<String, String>, on_screen: bool) {
        if let Err(why) = &result {
            warn!(target: "saves", "not saved: {why}");
        }
        self.outcome.0 = Some(crate::save_view::Saved { result, on_screen });
    }
}

/// The program ends. The save that another thread writes is finished first.
fn finish_save(mut exits: MessageReader<AppExit>, authority: Option<ResMut<Authority>>) {
    if exits.read().next().is_some()
        && let Some(mut authority) = authority
        && let Some(writing) = &mut authority.writing
    {
        writing.wait();
    }
}

/// The host's world now as a save's bytes (for a bug report), none
/// without one.
pub(crate) fn current_save(world: &mut World) -> Option<Vec<u8>> {
    let mut authority = world.get_resource_mut::<Authority>()?;
    authority.settle();
    let snapshot = authority.world.snapshot();
    let save = sim::Save {
        hz: authority.setup.rate.hz(),
        level: authority.world.level().id(),
        script: authority.world.script_state().clone(),
        snapshot,
        stances: authority.world.stance_ids(),
        power_labels: authority.world.power_labels(),
        feat_labels: authority.world.feat_labels(),
        mods: authority.world.saved_mods(),
    };
    Some(save.encode())
}

/// What a save records of the player's game beside the world: the
/// character made in character creation, and the portraits of the party
/// members, the leader's first (`saves::Meta::party`).
pub(crate) struct Recorded {
    pub character: Option<ui::intent::CharacterDesc>,
    pub party: Vec<String>,
    /// The time played, in seconds (`saves::Meta::played`).
    pub played: Option<u64>,
    /// The screenshot written beside the save (`save_shot`).
    pub shot: Option<std::sync::Arc<crate::save_shot::Picture>>,
    /// The profile's layers that were on (`saves::Meta::profile_layers`).
    pub layers: Vec<saves::ProfileLayerMeta>,
}

/// Saves the world into `slot` for `asker`, named `name`, in the area called
/// `area`, stamped with this build. Another thread encodes and writes the save
/// (`Authority::writing`). Refused as KOTOR refuses (`saves::refusal` for
/// `seat`), while a module loads and during a `movie`.
fn store(
    authority: &mut Authority,
    (slot, asker): (Slot, Asker),
    name: String,
    area: String,
    made: Recorded,
    movie: bool,
    seat: Seat,
) -> Result<(), String> {
    authority.settle();
    let snapshot = authority.world.snapshot();
    let refused = if authority.job.is_some() {
        Some("You cannot save while an area loads.".to_string())
    } else if movie {
        Some("You cannot save during a movie.".to_string())
    } else {
        saves::refusal(&snapshot, seat, authority.world.level())
    };
    if let Some(why) = refused {
        return Err(why);
    }
    let level = authority.world.level().clone();
    let save = authority.save_of(snapshot);
    let root = authority.saves.clone();
    #[cfg_attr(not(feature = "probes"), expect(unused_mut))]
    let mut task = task_of((save, level), (root, slot), (name, area), made)?;
    #[cfg(feature = "probes")]
    {
        task.gate = authority.save_gate.take();
    }
    authority.writing = Some(Writing::start(task, asker)?);
    Ok(())
}

/// What the thread for saves needs to write `save`, whose level is `level`, into `slot` of the
/// folder `root`, with its name and the area it shows. Without a `root` it is the player's folder.
pub(crate) fn task_of(
    (save, level): (Save, Level),
    (root, slot): (Option<std::path::PathBuf>, Slot),
    (name, area): (String, String),
    made: Recorded,
) -> Result<Task, String> {
    let snapshot = &save.snapshot;
    let place = snapshot.place.as_ref();
    let meta = saves::Meta {
        name,
        module: place.map_or_else(|| level.id().name, |place| place.module.clone()),
        area,
        saved: saves::now(),
        seats: snapshot.seats(),
        character: made.character,
        party: made.party,
        played: made.played,
        build: Some(crate::build_stamp().git_sha.into()),
        version: Some(crate::build_stamp().version.into()),
        game: place
            .map(|place| place.game.clone())
            .filter(|game| !game.is_empty()),
        formats: Some(saves::Formats {
            save: sim::SAVE_FORMAT,
            snapshot: sim::SNAPSHOT_FORMAT,
            story: saves::STORY_SCHEMA,
        }),
        cheats: snapshot.cheats.used,
        mods: (save.mods.iter())
            .map(saves::SavedModMeta::from_record)
            .collect(),
        profile_layers: made.layers,
        ..saves::Meta::default()
    };
    Ok(Task {
        save,
        level,
        root: (root.or_else(crate::save_view::folder)).ok_or("no folder for saves here")?,
        slot,
        meta,
        shot: made.shot,
        beside: None,
        #[cfg(feature = "probes")]
        gate: None,
    })
}

/// A session started from a save, or from a save's story
/// (`SessionIntent::Restore`). Its first module owes no autosave, as
/// KOTOR writes none when a game is loaded. One would rotate the autosaves
/// and so move or remove the slot loaded from when it is one of them.
/// Taken by the autosave once seen.
#[derive(Resource)]
pub struct FromSave;

/// An autosave owed since a module was installed (`installs` counts them;
/// none counted yet: the first module the game starts in is owed one too).
/// A module that came from a save owes none: a game loaded from the menu,
/// or a save loaded in place (issue 643). The autosave is tried each second
/// until nothing refuses it.
#[derive(Resource, Default)]
pub(crate) struct AutosaveDue {
    installs: Option<usize>,
    pub owed: bool,
    pub tried: Option<Instant>,
    /// The game's time in milliseconds when the session began or when the last autosave was
    /// made, whichever is later.
    since_ms: Option<u64>,
}

impl AutosaveDue {
    /// The authority's `installs` seen (`fresh` when it was just made: a
    /// game started or loaded; `loaded` when the newest module came from a
    /// save); whether an autosave became owed, which only a player's game
    /// with `eligible` (live, Autosave on) owes.
    pub(crate) fn observe(
        &mut self,
        installs: usize,
        fresh: bool,
        eligible: bool,
        loaded: bool,
    ) -> bool {
        if fresh {
            *self = AutosaveDue::default();
        }
        if Some(installs) == self.installs {
            return false;
        }
        self.installs = Some(installs);
        self.owed = eligible && !loaded;
        self.owed
    }

    /// Whether an autosave became owed because the project wants one every `every_ms`
    /// milliseconds of play (`save_every_min` in `[session]`). `time_ms` is the game's time, so
    /// a paused game is not saved again and again. The player's own setting decides too
    /// (`eligible`).
    pub(crate) fn wait(&mut self, every_ms: Option<u32>, time_ms: u64, eligible: bool) -> bool {
        // A save from an earlier time was loaded.
        let since = self.since_ms.filter(|since| *since <= time_ms);
        let since = *self.since_ms.insert(since.unwrap_or(time_ms));
        let is_over = every_ms.is_some_and(|every| time_ms - since >= u64::from(every));
        if self.owed || !eligible || !is_over {
            return false;
        }
        self.owed = true;
        true
    }

    /// An autosave was made at `time_ms`.
    pub(crate) fn made(&mut self, time_ms: u64) {
        self.owed = false;
        self.since_ms = Some(time_ms);
    }
}

/// A perfect block's slow motion (`Slowed`): the player's own new perfect
/// block slows the clock for the rule's time when on; an
/// old one seen again, the option off or JA's rules do not.
#[cfg(feature = "probes")]
pub fn slow_motion_probes() -> sim::probe::Checks {
    let mut world = SimWorld::new(sim::WorldConfig::one_seat(), Level::arena()).expect("one seat");
    let mut before = world.snapshot();
    before.saber_rules = SaberRules::DuelAdvanced;
    let blocked = |snapshot: &Snapshot, at: u64| {
        let mut after = snapshot.clone();
        if let Some(fighter) = after
            .entities
            .iter_mut()
            .find(|entity| Some(entity.id) == crate::cast::me(snapshot, Seat(0)))
            .and_then(|entity| entity.fighter.as_mut())
        {
            fighter.saber.duel.perfect_at = at;
        }
        after
    };
    let after = blocked(&before, 500);
    let held = f64::from(slow_motion::MS) / 1000.0;
    let run = |on: bool, rules: SaberRules, again: bool| {
        let mut slowed = Slowed::default();
        let mut first = before.clone();
        first.saber_rules = rules;
        let mut next = after.clone();
        next.saber_rules = rules;
        slowed.follow(&first, Seat(0), on, 0.0);
        slowed.follow(&next, Seat(0), on, 10.0);
        if again {
            slowed.until = 0.0;
            slowed.follow(&next, Seat(0), on, 20.0);
        }
        let at = if again { 20.0 } else { 10.0 };
        (slowed.scale(at + held / 2.0), slowed.scale(at + held * 2.0))
    };
    let slow = run(true, SaberRules::DuelAdvanced, false);
    let off = run(false, SaberRules::DuelAdvanced, false);
    let ja = run(true, SaberRules::Ja, false);
    let seen = run(true, SaberRules::DuelAdvanced, true);
    vec![(
        "perfect_block_slows",
        sim::probe::check(
            slow == (slow_motion::SCALE, 1.0)
                && off == (1.0, 1.0)
                && ja == (1.0, 1.0)
                && seen == (1.0, 1.0),
            format!("new {slow:?}, option off {off:?}, JA {ja:?}, seen again {seen:?}"),
        ),
    )]
}

/// A host that plays `world` alone, without a window and without a system, for the checks. Its run
/// folder is `dir`.
#[cfg(feature = "probes")]
fn app_of(dir: &std::path::Path, world: SimWorld) -> Result<App, String> {
    let mut app = App::new();
    app.insert_resource(Headless(true))
        .init_resource::<Time<Real>>()
        .init_resource::<AnimationTime>()
        .init_resource::<HeldTick>()
        .init_resource::<WorldTick>()
        .init_resource::<DumpFacts>()
        .init_resource::<ModuleRequest>()
        .init_resource::<Waited>()
        .init_resource::<Frozen>()
        .init_resource::<MenuHush>()
        .init_resource::<ReloadRequest>()
        .init_resource::<VehicleReload>()
        .init_resource::<ModCostsAsked>()
        .init_resource::<CameraAim>()
        .init_resource::<crate::preload::PreloadIntent>()
        .init_resource::<States>()
        .insert_resource(RunFolder(dir.to_path_buf()));

    let setup = SimSetup {
        setup: Setup {
            world: sim::WorldConfig::one_seat(),
            rate: TickRate::default(),
            pilot: 1,
        },
        level: Level::arena(),
        driver: Driver::Player(None),
        aim: None,
        recording: None,
        world: Some(world),
        lifecycle: None,
        net: Net::Solo,
        seat: Seat(0),
        step_policy: StepPolicy {
            batch: true,
            async_queue: true,
            landing: Landing::Always,
        },
        rules: Arc::new(rules::RuleBook::defaults()),
        mod_inputs: session::mod_hooks::ModInputs::default(),
        view_profile: None,
    };
    install(app.world_mut(), setup)?;
    Ok(app)
}

/// The saves that another thread writes (`save_thread`), with the system that the game has. One is
/// asked for while the last one is still being written, one cannot be written, and one has a file
/// beside it that names it.
#[cfg(feature = "probes")]
pub fn save_thread_probes() -> sim::probe::Checks {
    vec![
        (
            "a save waits for the one before it",
            in_a_folder("waits", saves_in_turn),
        ),
        (
            "a save that fails is told to the player",
            in_a_folder("fails", failed_save),
        ),
        (
            "the file beside a save is made when the save is on the disk",
            in_a_folder("beside", beside_comes_last),
        ),
    ]
}

/// Runs a check in a new folder, which is gone afterwards.
#[cfg(feature = "probes")]
fn in_a_folder(
    tag: &str,
    run: impl FnOnce(&std::path::Path) -> Result<String, String>,
) -> Result<String, String> {
    let dir = std::env::temp_dir().join(format!("kjk-save-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).map_err(|error| error.to_string())?;
    let done = run(&dir);
    let _ = std::fs::remove_dir_all(&dir);
    done
}

/// A host with the system that saves, as in a game with a window. The saves go to `saves`.
#[cfg(feature = "probes")]
fn saving_app(dir: &std::path::Path, saves: std::path::PathBuf) -> Result<App, String> {
    let world = SimWorld::new(sim::WorldConfig::one_seat(), Level::arena())
        .map_err(|error| error.to_string())?;
    let mut app = app_of(dir, world)?;
    app.insert_resource(Headless(false))
        .init_resource::<crate::save_view::SaveRequest>()
        .init_resource::<crate::save_view::SaveOutcome>()
        .init_resource::<crate::save_view::Autosaved>()
        .add_systems(Update, save_world);
    app.world_mut().resource_mut::<Authority>().saves = Some(saves);
    Ok(app)
}

/// Asks for a save with this name, as the Save screen does.
#[cfg(feature = "probes")]
fn ask_for_save(app: &mut App, name: &str) {
    let asked = crate::save_view::Asked {
        shot: None,
        slot: None,
        name: name.to_string(),
        area: "Probe".to_string(),
        on_screen: true,
        party: Vec::new(),
    };
    app.world_mut()
        .resource_mut::<crate::save_view::SaveRequest>()
        .0 = Some(asked);
}

/// Runs frames until the player hears of a save, for at most 20 seconds.
#[cfg(feature = "probes")]
fn hear_of_save(app: &mut App) -> Result<crate::save_view::Saved, String> {
    let begun = Instant::now();
    while begun.elapsed() < Duration::from_secs(20) {
        app.update();
        let mut outcome = app
            .world_mut()
            .resource_mut::<crate::save_view::SaveOutcome>();
        if let Some(saved) = outcome.0.take() {
            return Ok(saved);
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    Err("the player heard nothing of the save for 20 seconds".to_string())
}

#[cfg(feature = "probes")]
fn saves_in_turn(dir: &std::path::Path) -> Result<String, String> {
    let root = dir.join("saves");
    let mut app = saving_app(dir, root.clone())?;
    // The first save cannot go on until the check lets it.
    let gate = Arc::new(std::sync::Mutex::new(()));
    app.world_mut().resource_mut::<Authority>().save_gate = Some(Arc::clone(&gate));
    let closed = gate.lock().map_err(|error| error.to_string())?;
    ask_for_save(&mut app, "first");
    app.update();
    ask_for_save(&mut app, "second");
    for _ in 0..20 {
        app.update();
    }
    let world = app.world();
    let waits = world
        .resource::<crate::save_view::SaveRequest>()
        .0
        .is_some();
    let is_quiet = world
        .resource::<crate::save_view::SaveOutcome>()
        .0
        .is_none();
    drop(closed);
    let mut names = Vec::new();
    for _ in 0..2 {
        let id = hear_of_save(&mut app)?.result?;
        let (save, meta) = saves::read(&root, &id)?;
        names.push((meta.name, save.snapshot.entities.len()));
    }
    let kept: Vec<&str> = names.iter().map(|(name, _)| name.as_str()).collect();
    sim::probe::check(
        waits && is_quiet && kept == ["first", "second"],
        format!(
            "While the first save was being written the second one waited: {waits}, and the player heard nothing: {is_quiet}. The saves on the disk, each with its number of entities, are {names:?}."
        ),
    )
}

#[cfg(feature = "probes")]
fn beside_comes_last(dir: &std::path::Path) -> Result<String, String> {
    const FILE: &str = "beside.bin";
    let root = dir.join("saves");
    let mut app = saving_app(dir, root.clone())?;
    let mut authority = app.world_mut().resource_mut::<Authority>();
    authority.settle();
    let snapshot = authority.world.snapshot();
    let saved = (authority.save_of(snapshot), authority.world.level().clone());
    let made = Recorded {
        character: None,
        party: Vec::new(),
        played: None,
        shot: None,
        layers: Vec::new(),
    };
    let names = ("beside".to_string(), "Probe".to_string());
    let mut task = task_of(saved, (Some(root.clone()), Slot::Named(None)), names, made)?;
    let folder = root.clone();
    // What the disk has when the file beside the save is made.
    let look = move |world: blake3::Hash| {
        let saves = std::fs::read_dir(&folder).into_iter().flatten().flatten();
        let worlds = saves.filter_map(|save| std::fs::read(save.path().join(saves::WORLD)).ok());
        let named = worlds.filter(|bytes| blake3::hash(bytes) == world).count();
        vec![named as u8]
    };
    task.beside = Some(crate::save_thread::Beside {
        file: FILE,
        bytes: Box::new(look),
    });
    let (_, stored) = Writing::start(task, Asker::Game)?.finish();
    let file = std::fs::read(root.join(stored?.id).join(FILE)).map_err(|why| why.to_string())?;
    sim::probe::check(
        file == [1],
        format!(
            "When the file beside the save was made, {} save on the disk had the world that the file names.",
            file.first().copied().unwrap_or(0)
        ),
    )
}

#[cfg(feature = "probes")]
fn failed_save(dir: &std::path::Path) -> Result<String, String> {
    // No folder can be made where a file is.
    let file = dir.join("a-file");
    std::fs::write(&file, b"no folder").map_err(|error| error.to_string())?;
    let mut app = saving_app(dir, file)?;
    ask_for_save(&mut app, "lost");
    let lost = hear_of_save(&mut app)?;
    let why = lost.result.err().unwrap_or_else(String::new);
    app.world_mut().resource_mut::<Authority>().saves = Some(dir.join("saves"));
    ask_for_save(&mut app, "next");
    let next = hear_of_save(&mut app)?.result;
    sim::probe::check(
        !why.is_empty() && lost.on_screen && next.is_ok(),
        format!(
            "The player heard on the Save screen: {why:?}. The next save, in a folder that exists, gave {next:?}."
        ),
    )
}

/// `ViewClock` unit probes plus host-level `sim_host::advance` probes verifying
/// async presentation when `Snapshot::time_ms` diverges from `rate.time_ms(tick)`
/// (reloaded saves, repeated pauses).
#[cfg(feature = "probes")]
pub fn view_clock_probes() -> sim::probe::Checks {
    let mut checks = view_clock_unit_probes();
    checks.push((
        "host_offset_ahead_save_stays_low_latency",
        probe_host_clock_offset("ahead", 2_763_970, 24_601_536),
    ));
    checks.push((
        "host_offset_behind_pause_or_reload_interpolates_without_holding",
        probe_host_clock_offset("behind", 2_763_970, 22_000_000),
    ));
    checks
}

#[cfg(feature = "probes")]
fn probe_host_clock_offset(
    tag: &str,
    start_tick: u64,
    start_time_ms: u64,
) -> Result<String, String> {
    let mut world = SimWorld::new(sim::WorldConfig::one_seat(), Level::arena())
        .map_err(|error| error.to_string())?;
    let mut snap = world.snapshot();
    snap.tick = start_tick;
    snap.time_ms = start_time_ms;
    let world =
        SimWorld::from_snapshot(&snap, Level::arena()).map_err(|error| error.to_string())?;

    let dir = std::env::temp_dir().join(format!("kjk-host-clock-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).map_err(|error| error.to_string())?;

    let mut app = app_of(&dir, world)?;
    app.add_systems(Update, advance);

    let mut playing_frames = 0usize;
    let mut fractional_frames = 0usize;
    let mut max_lag_behind_newest = 0.0f64;
    let mut held_before_warmup = 0u64;

    for _ in 0..200 {
        app.world_mut()
            .resource_mut::<Time<Real>>()
            .advance_by(Duration::from_micros(16_667));
        app.update();

        let authority = app.world().resource::<Authority>();
        if !authority.solo.playing() {
            continue;
        }
        playing_frames += 1;
        let presented = app.world().resource::<PresentedSnapshot>();
        if playing_frames <= 25 {
            held_before_warmup = authority.metrics.view_held_frames;
        } else {
            let lag = authority.last.time_ms as f64 - view_ms(&presented.0);
            max_lag_behind_newest = max_lag_behind_newest.max(lag);
            let alpha = presented.0.alpha();
            if alpha > 0.0 && alpha < 1.0 {
                fractional_frames += 1;
            }
        }
        if playing_frames == 100 {
            break;
        }
    }

    let (held_after_warmup, picture_age_mean) = {
        let authority = app.world().resource::<Authority>();
        (
            authority
                .metrics
                .view_held_frames
                .saturating_sub(held_before_warmup),
            authority.metrics.picture_age.mean(),
        )
    };
    {
        let mut authority = app.world_mut().resource_mut::<Authority>();
        authority.settle();
        authority.solo.shutdown(&dir);
    }
    drop(app);
    let _ = std::fs::remove_dir_all(&dir);

    let pass = playing_frames == 100
        && max_lag_behind_newest <= 40.0
        && fractional_frames >= 20
        && held_after_warmup == 0
        && picture_age_mean > 5.0
        && picture_age_mean <= 50.0;
    sim::probe::check(
        pass,
        format!(
            "playing_frames {playing_frames}, max_lag_behind_newest {max_lag_behind_newest:.2}ms, fractional_frames {fractional_frames}, held_after_warmup {held_after_warmup}, picture_age_mean {picture_age_mean:.2}ms"
        ),
    )
}

/// The world held after an install until its area can be drawn
/// (`lifecycle_view::Picture`, issue 410).
#[cfg(feature = "probes")]
pub fn loading_hold_probes() -> sim::probe::Checks {
    crate::lifecycle_view::picture_probes()
}

/// The autosave owed at a game's first module and after each module
/// entered, a new game's opening included after another game was played.
#[cfg(feature = "probes")]
pub fn autosave_probes() -> sim::probe::Checks {
    let mut due = AutosaveDue::default();
    let first = due.observe(0, true, true, false);
    due.owed = false;
    let same = due.observe(0, false, true, false);
    let again = due.observe(0, true, true, false);
    due.owed = false;
    let entered = due.observe(1, false, true, false);
    let off = AutosaveDue::default().observe(0, true, false, false);
    let mut restored = AutosaveDue::default();
    let restored_first = restored.observe(0, true, true, true);
    let restored_entered = restored.observe(1, false, true, false);
    let reloaded = restored.observe(2, false, true, true);
    let entered_after = restored.observe(3, false, true, false);
    // The project wants an autosave each minute.
    let minute = Some(60_000);
    let mut timed = AutosaveDue::default();
    let waits = [(5_000, true), (64_999, true), (65_000, true)];
    let waits = waits.map(|(at, on)| timed.wait(minute, at, on));
    timed.made(66_000);
    let next = [
        timed.wait(minute, 125_999, true),
        timed.wait(minute, 126_000, false),
        timed.wait(None, 126_000, true),
        timed.wait(minute, 126_000, true),
    ];
    timed.made(126_000);
    let earlier = [
        timed.wait(minute, 9_000, true),
        timed.wait(minute, 69_000, true),
    ];
    vec![
        (
            "autosave_owed_as_often_as_the_project_wants",
            sim::probe::check(
                waits == [false, false, true]
                    && next == [false, false, false, true]
                    && earlier == [false, true],
                format!(
                    "after the start {waits:?}, after an autosave {next:?}, after an older save was loaded {earlier:?}"
                ),
            ),
        ),
        (
            "autosave_owed_each_game",
            sim::probe::check(
                first && !same && entered && again && !off,
                format!(
                    "first {first}, same {same}, entered {entered}, a new game {again}, off {off}"
                ),
            ),
        ),
        (
            "autosave_not_owed_on_load",
            sim::probe::check(
                !restored_first && restored_entered,
                format!("first module {restored_first}, the next entered {restored_entered}"),
            ),
        ),
        (
            "autosave_not_owed_on_reload",
            sim::probe::check(
                !reloaded && entered_after,
                format!(
                    "a save loaded in place {reloaded}, the next module entered {entered_after}"
                ),
            ),
        ),
    ]
}

/// The autosave owed after each module entered (KOTOR's rule, not after a
/// save loaded) and when a script asks for one, once a second until
/// nothing refuses it: a player's game, solo or hosting (the host's world
/// is the authority), live, not an arena, with Autosave on.
fn autosave(
    mut authority: ResMut<Authority>,
    mut due: ResMut<AutosaveDue>,
    (player, settings): (
        Option<Res<crate::crash::PlayerRun>>,
        Option<Res<crate::settings::Settings>>,
    ),
    (showing, swap): (
        Option<Res<crate::movie_view::Showing>>,
        Option<Res<SceneSwap>>,
    ),
    (own, mut told): (Option<Res<OwnSeat>>, SaveTold),
    (made, from_save, mut commands): (
        Option<Res<crate::character::Made>>,
        Option<Res<FromSave>>,
        Commands,
    ),
    (ui, record): (Option<Res<crate::ui_view::Ui>>, SaveRecord),
) {
    // The newest module came from a save: the game's first, loaded from
    // the menu, or a save loaded in place.
    let from_save = from_save.is_some();
    if from_save {
        commands.remove_resource::<FromSave>();
    }
    let loaded = from_save || authority.installs.last().is_some_and(|last| last.reload);
    let rules = swap.as_ref().map(|swap| swap.level.session_rules());
    let every_ms = rules.and_then(|rules| rules.save_every_ms);
    // An arena's level is never saved (`saves::refusal`): none owed there.
    // Read from the scene's level: the world itself may be away, being
    // stepped (`sim_worker`), until `settle` below brings it home.
    let eligible = player.is_some_and(|player| player.0)
        && matches!(authority.source, Source::Live { .. })
        && swap.is_none_or(|swap| swap.level.arena_rules().is_none())
        && settings
            .is_some_and(|settings| settings.value(crate::settings::AUTOSAVE) == Some("true"));
    if due.observe(
        authority.installs.len(),
        authority.is_added(),
        eligible,
        loaded,
    ) {
        info!(target: "saves", installs = authority.installs.len(), "autosave owed");
    }
    let time_ms = authority.last.time_ms;
    if due.wait(every_ms, time_ms, eligible) {
        info!(target: "saves", ?every_ms, "autosave owed, as the project wants");
    }
    // A script's (`DoSinglePlayerAutoSave`), on the same terms.
    if std::mem::take(&mut authority.autosave_asked) && eligible {
        info!(target: "saves", "a script asks for an autosave");
        due.owed = true;
    }
    let now = Instant::now();
    if !due.owed
        || authority.writing.is_some()
        || due
            .tried
            .is_some_and(|tried| now - tried < Duration::from_secs(1))
    {
        return;
    }
    due.tried = Some(now);
    authority.settle();
    let area = authority
        .world
        .level()
        .module()
        .map_or_else(String::new, |module| module.area_title.clone());
    let movie = showing.is_some_and(|showing| showing.0);
    let seat = own.map_or(Seat(0), |own| own.0);
    let character = made.and_then(|made| made.0.clone());
    let party = ui
        .as_deref()
        .map_or_else(Vec::new, |ui| crate::save_view::party_now(&ui.vm));
    // An autosave is named after the planet alone, as a save made on the
    // screens is.
    let name = ui::screens::save_groups::planet_and_area(&area)
        .0
        .to_string();
    match store(
        &mut authority,
        (Slot::Auto, Asker::Game),
        name,
        area,
        Recorded {
            character,
            party,
            played: record.played(),
            shot: None,
            layers: record.layers(),
        },
        movie,
        seat,
    ) {
        Ok(()) => {
            due.made(time_ms);
            told.tell_written(&mut authority);
        }
        // KOTOR's refusals pass: the autosave waits for them.
        Err(why) if why.starts_with("You cannot save") => {
            debug!(target: "saves", "autosave waits: {why}")
        }
        Err(why) => {
            warn!(target: "saves", "no autosave: {why}");
            due.owed = false;
        }
    }
}

/// The reload of the save `id` starts: its module planned as an install
/// for the session's seats and the players it was planned for; or why not,
/// for the host (the save does not read or decode, a module is loading,
/// this run plans none). It gives the save's time played
/// (`saves::Meta::played`), which the game counts on from.
fn reload_start(
    authority: &mut Authority,
    id: &str,
    loading: &mut Loading,
) -> Result<Option<u64>, String> {
    // It can be the save that is written now.
    if let Some(writing) = &mut authority.writing {
        writing.wait();
    }
    crate::campaign_host::check_space(id, false)?;
    let (save, meta) =
        crate::save_view::read(id).map_err(|why| format!("The save does not load: {why}"))?;
    info!(target: "saves", id, "reloading");
    load_in_place(authority, save, loading)?;
    Ok(meta.played)
}

/// The world is made again from `save`: its module is planned as an install, and
/// the world starts from the save when it is ready. The error says why this
/// cannot happen now.
fn load_in_place(
    authority: &mut Authority,
    save: Save,
    loading: &mut Loading,
) -> Result<(), String> {
    let request = authority
        .lifecycle
        .as_ref()
        .filter(|_| authority.job.is_none())
        .zip(save.snapshot.place.as_ref())
        .map(|(lifecycle, place)| {
            lifecycle
                .installer
                .request(&place.module, None, authority.last.seats())
                .with_players(place.players)
        });
    let request = request.ok_or(
        "The save does not load now: a module is loading, this run plans none, \
         or the save is not in one.",
    )?;
    info!(target: "saves", module = %request.module, "the module is loaded again");
    authority.preload.clear();
    crate::stream_loader::StreamLoader::global().cancel_all();
    let ask = HintAsk {
        hints: save.script.hints,
        visited: save.snapshot.visited(&request.module),
    };
    if authority.start(request, true, None, Some(ask), loading)
        && let Some(job) = authority.job.as_mut()
    {
        job.reload = Some(Box::new(save));
    }
    Ok(())
}

/// Reads the vehicles of the mods from their files again when the console asks
/// for it, and loads the module again as it is now. Characters, vehicles and
/// scripts go on from the same moment. The console's log says how it went.
fn reload_vehicles(
    mut authority: ResMut<Authority>,
    mut wanted: ResMut<VehicleReload>,
    mut loading: ResMut<Loading>,
    log: Option<ResMut<crate::console_view::ConsoleLog>>,
) {
    if !std::mem::take(&mut wanted.0) {
        return;
    }
    let mut again = || {
        let live = matches!(authority.source, Source::Live { .. });
        if !live || authority.solo.hosting() {
            return Err("Vehicles can only be read again in a game that you play alone.".into());
        }
        if authority.job.is_some() {
            return Err("An area is loading. Try again when it is there.".into());
        }
        authority.settle();
        let install = (authority.lifecycle.as_ref())
            .map(|lifecycle| Arc::clone(lifecycle.installer.install()))
            .ok_or("This run loads no modules.")?;
        let count = install.reload_vehicles()?;
        let snapshot = authority.world.snapshot();
        let save = authority.save_of(snapshot);
        load_in_place(&mut authority, save, &mut loading)?;
        Ok::<_, String>(format!("{count} vehicles were read again."))
    };
    let (text, wrong) = match again() {
        Ok(text) => (text, false),
        Err(text) => (text, true),
    };
    if wrong {
        warn!(target: "console", "{text}");
    } else {
        info!(target: "console", "{text}");
    }
    if let Some(mut log) = log {
        for line in text.lines() {
            log.push(line.to_string(), wrong);
        }
    }
}

/// Shows what the code of each mod costs when the console asked for it. Now and then it looks
/// by itself, so that the log names a mod that lost events or whose code failed.
fn tell_mod_costs(
    mut authority: ResMut<Authority>,
    mut asked: ResMut<ModCostsAsked>,
    log: Option<ResMut<crate::console_view::ConsoleLog>>,
    time: Res<Time<Real>>,
    mut next: Local<f64>,
) {
    if std::mem::take(&mut asked.0) {
        let now = authority.look_at_mods();
        let costs = authority.mod_costs.costs(&now, authority.setup.rate.hz());
        let mut log = log;
        for text in crate::mod_costs::told(&costs) {
            info!(target: "console", "{text}");
            if let Some(log) = &mut log {
                log.push(text, false);
            }
        }
    }
    let now_s = time.elapsed_secs_f64();
    if now_s < *next || authority.world.level().mods().is_none() {
        return;
    }
    *next = now_s + crate::mod_costs::LOOKS_S;
    let now = authority.look_at_mods();
    for text in authority.mod_costs.look(now) {
        warn!(target: "mods", "{text}");
    }
}

/// A save just written goes to every player as a copy (I30 P17), saying
/// this install's `host` id and whose game it is (the character's name,
/// else the host's); a game played alone has none to send it to. A player
/// with too many copies still waiting is left out, and logged.
fn send_copies(solo: &mut Solo, host: String, id: &str, meta: &saves::Meta, world: &[u8]) {
    let copy = copy_of((meta, world), id, host, || solo.name());
    match solo.save_copy(&copy) {
        Ok(sent) => {
            if !sent.to.is_empty() {
                info!(target: "saves", id, bytes = copy.len(), seats = ?sent.to, "copy sent");
            }
            if !sent.left_out.is_empty() {
                warn!(target: "saves", id, seats = ?sent.left_out, "no copy for these players: too many of theirs still on the way");
            }
        }
        Err(why) => warn!(target: "saves", id, "no copy for the players: {why}"),
    }
}

/// The copy of a save for the other players. `host` is the id of this install, and `name` is the
/// host's name, for a game whose character has none.
pub(crate) fn copy_of(
    (meta, world): (&saves::Meta, &[u8]),
    id: &str,
    host: String,
    name: impl FnOnce() -> String,
) -> Vec<u8> {
    let character = meta.character.as_ref().map(|made| made.name.trim_ascii());
    let received = saves::copies::Received {
        host,
        from: character
            .filter(|name| !name.is_empty())
            .map_or_else(name, str::to_string),
        slot: id.to_string(),
        build: crate::build_stamp().git_sha.to_string(),
    };
    saves::copies::pack(meta, world, &received)
}

/// Screens that allow stepping to continue while open (`loading` is not a menu).
const LIVE_SCREENS: [&str; 5] = [
    "pazaak_game",
    "pazaak_setup",
    "pazaak_wager",
    "computer",
    "loading",
];

/// How many ticks the world goes on after the player did something on a screen of a mod that holds
/// the world, or gave an order on the screen for a vehicle. The mod answers a question for rows in
/// the same tick. What it asks for itself, such as a purchase, happens at the end of that tick,
/// and it hears of the result one tick later. Four ticks are 32 ms.
const SCREEN_ANSWER_TICKS: u64 = 4;

/// Whether the screens open in `stack` hold the world. They do in a game
/// played alone while any screen is open that is not in `LIVE_SCREENS` and
/// is no screen of a mod that lets the world go on (`Screen::is_live`),
/// and never in a game others can join (`hosting`).
pub(crate) fn menu_holds_world(hosting: bool, stack: &ui::screen::Stack) -> bool {
    !hosting && stack.holds_world(&LIVE_SCREENS)
}

struct Ingested {
    stepped: usize,
    step_us: u64,
    held_up: bool,
}

#[derive(Clone, Copy)]
enum StepMode {
    Main,
    Batched,
    Queued,
}

#[allow(clippy::too_many_arguments)]
fn ingest_landed(
    authority: &mut Authority,
    presented: &mut PresentedSnapshot,
    authority_snapshot: &mut AuthoritySnapshot,
    world_tick: &mut WorldTick,
    ui: &mut Option<ResMut<crate::ui_view::Ui>>,
    loading: &mut Loading,
    states: &mut States,
    mod_logs: &mut Option<ResMut<crate::message_log::IncomingModCombatLogs>>,
    mod_floaties: &mut Option<ResMut<crate::floaty_view::IncomingModFloatingFeedback>>,
) -> Ingested {
    let landed = std::mem::take(&mut authority.landed);
    let cut = std::mem::take(&mut authority.cut);
    let mut held_up = cut;
    let mut stepped = 0usize;
    let mut step_us = 0u64;
    let any_landed = !landed.is_empty();
    for landed in landed {
        step_us += landed.step_us;
        if let Some(logs) = mod_logs.as_deref_mut() {
            logs.0.extend(landed.mod_combat_logs);
        }
        if let Some(floaties) = mod_floaties.as_deref_mut() {
            floaties.0.extend(landed.mod_floating_feedback);
        }
        for (seat, notice) in landed.notices {
            if authority.took(&notice) {
                continue;
            }
            match notice {
                sim::notice::Notice::Show(screen) => authority.solo.record_screen(seat, screen),
                sim::notice::Notice::Sound(sound) => authority.solo.record_sound(seat, sound),
                sim::notice::Notice::Explosion(explosion) => {
                    authority.solo.record_explosion(seat, explosion)
                }
                sim::notice::Notice::Mod(mod_notice) => {
                    authority.solo.record_mod_notice(seat, mod_notice)
                }
                notice => {
                    let text = crate::loot::words(&notice, ui.as_deref_mut());
                    authority.solo.record_notice(seat, &text);
                }
            }
        }
        if authority.job.is_none() {
            match landed.published_epoch {
                Some(epoch) => authority.solo.record_published_stepped(
                    &landed.snapshot,
                    landed.for_net.as_ref().and_then(|for_net| for_net.hash),
                    epoch,
                ),
                None => match landed.for_net.as_ref() {
                    Some(for_net) => authority.solo.record_stepped_hashed_at(
                        &landed.input,
                        &landed.snapshot,
                        for_net.hash,
                        for_net.split.clone(),
                        landed.stepped_at,
                    ),
                    None => authority.solo.record_stepped_at(
                        &landed.input,
                        &landed.snapshot,
                        landed.stepped_at,
                    ),
                },
            }
        }
        stepped += 1;
        let transition = landed.snapshot.transition.clone();
        authority.forget_declined(transition.as_ref());
        authority.view_clock.push(landed.snapshot.clone());
        presented.1.push(landed.snapshot);
        if authority.job.is_none()
            && let Some(transition) = transition
            && let Some(lifecycle) = &authority.lifecycle
        {
            let request = lifecycle.installer.request_from(
                &authority.last,
                &transition.module,
                Some(&transition.tag),
            );
            if authority.start(request, false, None, None, loading) {
                states.0.insert("loading".into(), true);
                states.0.insert("world".into(), false);
                held_up = true;
            }
        }
    }
    if any_landed {
        authority.solo.flush();
        world_tick.0 = (!authority.solo.hosting()).then_some(authority.last.tick);
        authority_snapshot.0 = authority.last.clone();
        held_up |= authority.last.paused_by.is_some();
    }
    if held_up {
        authority.reset_clock(authority.last.tick);
    }
    Ingested {
        stepped,
        step_us,
        held_up,
    }
}

#[allow(clippy::too_many_arguments, clippy::type_complexity)]
fn advance(
    time: Res<Time<Real>>,
    (held, held_tick, mut world_tick): (Res<AnimationTime>, Res<HeldTick>, ResMut<WorldTick>),
    input: PlayerInput,
    mut authority: ResMut<Authority>,
    (mut presented, mut authority_snapshot): (ResMut<PresentedSnapshot>, ResMut<AuthoritySnapshot>),
    mut facts: ResMut<DumpFacts>,
    (mut loading, mut states, mut request, mut swap, mut commands, mut selected, mut replies): (
        ResMut<Loading>,
        ResMut<States>,
        ResMut<ModuleRequest>,
        ResMut<SceneSwap>,
        Commands,
        Option<ResMut<SelectedPower>>,
        Option<ResMut<crate::dialogue_view::ReplyInput>>,
    ),
    (mut waited, mut autopilot, (mut frozen, mut menu_hush), mut reload, folder, mut played): (
        ResMut<Waited>,
        Option<ResMut<crate::target_view::Autopilot>>,
        (ResMut<Frozen>, ResMut<MenuHush>),
        ResMut<ReloadRequest>,
        Res<RunFolder>,
        Option<ResMut<crate::save_view::Played>>,
    ),
    (
        mut outgoing,
        mut told,
        mut shown,
        (
            mut heard,
            mut exploded,
            mut mod_notices,
            mut mod_look_steer,
            camera_taken,
            watching,
            mut host_rig,
        ),
        mut ui,
        camera_aim,
        picture,
    ): (
        Option<ResMut<crate::loot::Outgoing>>,
        Option<ResMut<crate::loot::Told>>,
        Option<ResMut<crate::script_screens::Shown>>,
        (
            Option<ResMut<crate::ambience::Heard>>,
            Option<ResMut<crate::made::Exploded>>,
            Option<ResMut<crate::view_mods::IncomingModNotices>>,
            Option<ResMut<crate::view_mods::ModLookSteer>>,
            Option<Res<crate::play_view::CameraTaken>>,
            Option<Res<crate::dialogue_view::Watching>>,
            Option<ResMut<crate::combat_modes::HostCameraRig>>,
        ),
        Option<ResMut<crate::ui_view::Ui>>,
        Res<CameraAim>,
        Option<Res<crate::lifecycle_view::Picture>>,
    ),
    (
        bar_use,
        wheel,
        mut replay,
        mut mod_logs,
        mut mod_floaties,
        mut stealth_latch,
        last_cam,
        mod_cursor,
        preload_intent,
    ): (
        Option<Res<crate::hud_api::BarUse>>,
        Option<Res<crate::hud_api::ActionWheelState>>,
        Option<ResMut<crate::photo_mode::Replay>>,
        Option<ResMut<crate::message_log::IncomingModCombatLogs>>,
        Option<ResMut<crate::floaty_view::IncomingModFloatingFeedback>>,
        Option<ResMut<crate::combat_modes::StealthToggleLatch>>,
        Option<Res<crate::view_mods::LastSceneCamera>>,
        Option<Res<crate::view_mods::ModCursor>>,
        Option<Res<crate::preload::PreloadIntent>>,
    ),
) {
    let authority = &mut *authority;
    authority.metrics.frame_wait_ms = 0.0;
    let rate = authority.setup.rate;
    if authority.is_checked_in() {
        authority.poll_stepped();
    } else {
        authority.settle();
    }
    // A host publishes no tick, so `tick` holds only a game without co-op.
    world_tick.0 = (!authority.solo.hosting()).then_some(authority.last.tick);
    // This machine's seat as the session has it: a lobby's guest may play
    // the main character, and the host's player takes the first seat when
    // that guest is gone. What the screens and the controls read follows.
    if let (Source::Live { .. }, Some(seat)) = (&authority.source, authority.solo.seat())
        && seat != authority.seat
    {
        authority.seat = seat;
        commands.insert_resource(OwnSeat(seat));
    }
    let own_seat = authority.seat;
    // The first frame keeps the starting snapshot for the views.
    if authority.frames > 0 {
        presented.1.clear();
    }
    let fresh = presented.1.len();
    let initial_ingest = ingest_landed(
        authority,
        &mut presented,
        &mut authority_snapshot,
        &mut world_tick,
        &mut ui,
        &mut loading,
        &mut states,
        &mut mod_logs,
        &mut mod_floaties,
    );
    let any_landed_initial = initial_ingest.stepped > 0;
    let mut stepped = initial_ingest.stepped;
    let mut frame_step_us = initial_ingest.step_us;
    let mut held_up = initial_ingest.held_up;
    let behind = authority.is_checked_in() && authority.in_flight() > 0;
    authority.pacing.framed(behind, initial_ingest.stepped);
    let saturated = authority.pacing.saturated();
    if (request.pending.is_some() || reload.0.is_some()) && !authority.world.home() {
        authority.come_home(
            &mut presented,
            &mut authority_snapshot,
            &mut world_tick,
            &mut ui,
            &mut loading,
            &mut states,
            &mut mod_logs,
            &mut mod_floaties,
            &mut stepped,
            &mut frame_step_us,
            &mut held_up,
        );
    }
    // A `module` command's install.
    if let Some((module, arrival)) = request.pending.take() {
        match &authority.lifecycle {
            Some(lifecycle) if authority.job.is_none() => {
                let request =
                    lifecycle
                        .installer
                        .request_from(&authority.last, &module, arrival.as_deref());
                authority.start(request, true, None, None, &mut loading);
            }
            Some(_) => request.failed = Some("a module is being installed already".into()),
            None => request.failed = Some("this run installs no modules".into()),
        }
    }
    // A save loaded in place (the party fell, or a load during play): its
    // module planned as an install, the world made from the save at its
    // commit; or why not, in a message.
    if let Some(id) = reload.0.take() {
        match reload_start(authority, &id, &mut loading) {
            // The time played counts on from the save's.
            Ok(then) => {
                if let Some(played) = played.as_deref_mut() {
                    *played = crate::save_view::Played::from(then);
                }
            }
            Err(why) => {
                warn!(target: "saves", id, "not reloaded: {why}");
                if let Some(ui) = ui.as_deref_mut() {
                    crate::save_view::refuse_on_screen(ui, why);
                }
            }
        }
    }
    // A module being planned: its loading screen, then its commit.
    if let Some(job) = &authority.job
        && let Some(result) = job.poll(&mut loading)
    {
        let mut job = authority.job.take().expect("checked above");
        let prepare_ms = job.started.elapsed().as_secs_f64() * 1000.0;
        let reloaded = job.reload.take();
        let was_reload = reloaded.is_some();
        let shown = job.hints.lock().expect("the job hints lock").take();
        let committed = result.and_then(|mut prepared| {
            // Walk mode takes each module's scripts and fights away, as it
            // does for the first one (`walk::stage`).
            if crate::walk::on() {
                prepared.plan.level = crate::walk::level(prepared.plan.level.clone());
            }
            // A replay's install must be the recorded one, before and
            // after.
            if let Some(expect) = &job.expect {
                prepared
                    .plan
                    .check(expect)
                    .map_err(|mismatch| format!("not the recorded install: {mismatch}"))?;
            }
            let started = Instant::now();
            let announcement = match reloaded {
                Some(save) => {
                    let seats = authority.last.seats();
                    let tick = authority.last.tick;
                    let (mut world, mut first) = crate::play::from_save(
                        &save,
                        &prepared.plan.level,
                        seats,
                        Some(tick),
                        authority.world.rule_book(),
                    )?;
                    // A headless session has no settings, so a save it
                    // loads takes targeted blocks from the environment.
                    let live = matches!(authority.source, Source::Live { .. });
                    if authority.rules.is_none() && live {
                        world.set_targeted_blocks(crate::settings::targeted_blocks_from_env());
                    }
                    // A live session's save takes the damage multipliers the
                    // settings have now.
                    let taken = authority
                        .damage_taken
                        .filter(|taken| live && *taken != world.damage_taken());
                    if let Some(taken) = taken {
                        world.set_damage_taken(taken);
                    }
                    if let Some(on) = authority.show_replies.filter(|_| live) {
                        world.set_show_replies(on);
                    }
                    if let Some((rules, targeted)) = authority.rules {
                        world.set_saber_rules(rules);
                        world.set_targeted_blocks(targeted);
                    }
                    if live && !authority.mod_setting_defaults.is_empty() {
                        session::combat_mode::apply_ui_mod_settings(
                            &authority.last_mod_settings,
                            &authority.mod_setting_defaults,
                            world.mod_settings_mut(),
                        );
                    }
                    // The rules may change the fighters' stance sets, so the
                    // module is announced as the world stands after them and
                    // after the damage multipliers.
                    if taken.is_some() || authority.rules.is_some() {
                        first =
                            sim::Announcement::new(&prepared.plan.level, None, &world.snapshot())
                                .ok_or("the save was not made in a module")?;
                    }
                    if let Some(hints) = shown {
                        world.set_hints(hints);
                    }
                    authority.world = WorldSlot::new(world);
                    info!(target: "saves", tick, "reloaded");
                    first
                }
                None => {
                    if let Some(restamp) = authority.world.stale_stamp(&prepared.plan.level) {
                        warn!(target: "save-migrate", "{restamp}");
                    }
                    let announcement = prepared
                        .plan
                        .commit(&mut authority.world)
                        .map_err(|error| error.to_string())?;
                    if let Some(hints) = shown {
                        authority.world.set_hints(hints);
                    }
                    if let Some(report) = authority.world.reconciled() {
                        warn!(target: "save-migrate", "{report}");
                        for snap in &report.snaps {
                            warn!(target: "save-migrate", "{snap}");
                        }
                    }
                    for line in authority.world.dropped_code() {
                        warn!(target: "save-migrate", "{line}");
                    }
                    if let Some(line) = authority.world.arrival_fallback() {
                        warn!(target: "lifecycle", "{line}");
                    }
                    announcement
                }
            };
            // The announcement's hash, not the world's now: entering a
            // module clears what its objects were doing when it was left.
            if let Some(expect) = &job.expect
                && expect.after != announcement.after
            {
                return Err(format!(
                    "replayed install: state after the install: recorded {}, here {}",
                    expect.after.short(),
                    announcement.after.short()
                ));
            }
            Ok((
                prepared,
                announcement,
                started.elapsed().as_secs_f64() * 1000.0,
            ))
        });
        match committed {
            Ok((prepared, announcement, commit_ms)) => {
                let after = authority.world.snapshot();
                let level = authority.world.level();
                (authority.solo).installed(announcement.clone(), &after, level, was_reload);
                if was_reload {
                    // A reload does not replay.
                    authority.record_anew(&after, &folder.0);
                } else if let Source::Live {
                    recorder: Some(recorder),
                } = &mut authority.source
                {
                    recorder.install(announcement.clone());
                }
                // The flight recorder's segment for the module entered
                // (a reload's too): it installs nothing.
                if let Some(flight) = &mut authority.flight {
                    flight.start(
                        &after,
                        &authority.world.level().id(),
                        authority.world.script_state(),
                    );
                }
                log_undeclared_globals(authority.world.level());
                let census = after.census();
                info!(
                    target: "lifecycle",
                    module = %announcement.module,
                    arrival = %announcement.arrival,
                    tick = after.tick,
                    prepare_ms,
                    commit_ms,
                    live = census.live_total(),
                    left_behind = census.stashed_total(),
                    hash = %announcement.after.short(),
                    data = %authority.world.level().digest_parts(),
                    "installed"
                );
                authority.installs.push(Installed {
                    tick: after.tick,
                    module: announcement.module.clone(),
                    arrival: announcement.arrival.clone(),
                    prepare_ms,
                    open_ms: prepared.open_ms,
                    plan_ms: prepared.plan_ms,
                    scene_ms: prepared.scene_ms,
                    area_cached: prepared.plan.facts.cached,
                    reload: was_reload,
                    commit_ms,
                    live: census.live_total(),
                    left_behind: census.stashed_total(),
                    hash: announcement.after.to_string(),
                });
                let after = Arc::new(after);
                authority.reset_checked = true;
                authority_snapshot.0 = after.clone();
                authority.view_clock.reset(after.clone());
                authority.pacing.reset();
                presented.0 = Presented::shared(after.clone());
                presented.1 = vec![after.clone()];
                authority.reset_clock(after.tick);
                authority.look = authority.look.installed(&after, authority.seat, was_reload);
                authority.last = after;
                authority.generation += 1;
                if was_reload {
                    authority.session_generation += 1;
                }
                let mut body = None;
                let scene = prepared.scene.is_some();
                if let Some(scene) = prepared.scene {
                    let scene = match authority.lifecycle.as_ref().and_then(|l| l.body.clone()) {
                        Some(parts) => {
                            let (scene, bodies) = crate::play::compose(Some(scene), &parts, None);
                            body = Some(bodies);
                            scene
                        }
                        None => scene,
                    };
                    set_primary_scene_commands(&mut commands, Box::new(scene));
                }
                commands.insert_resource(crate::made::Forecast::new(
                    authority.world.level().name(),
                    prepared.plan.facts.made,
                ));
                *swap = SceneSwap {
                    generation: authority.generation,
                    session_generation: authority.session_generation,
                    cell_rev: swap.cell_rev,
                    body,
                    level: authority.world.level().clone(),
                    scene,
                    resolver: prepared.resolver,
                    step: None,
                };
                loading.progress = 1.0;
                loading.committed = Some(Instant::now());
            }
            Err(error) => {
                error!(target: "lifecycle", module = %job.request.module, "not installed: {error}");
                authority.solo.abandon();
                if was_reload {
                    // The world goes on lost; the box stays for another Load.
                } else if job.commanded {
                    request.failed = Some(error);
                } else if job.expect.is_some() {
                    // The replay cannot go on as recorded.
                    if let Source::Replay {
                        recording,
                        next,
                        matched,
                        ..
                    } = &mut authority.source
                    {
                        *next = recording.ticks.len();
                        *matched = Some(false);
                    }
                } else {
                    authority
                        .declined
                        .push((job.request.module.clone(), job.request.arrival.clone()));
                }
                loading.active = false;
            }
        }
    }
    // A replay's install made before its next tick (its start's, or one
    // that was waiting for this frame).
    if authority.job.is_none() {
        let tick = authority.last.tick;
        authority.replay_install(tick, &mut loading);
    }
    let installing = authority.job.is_some();
    states.0.insert("loading".into(), loading.active);
    states.0.insert("world".into(), !loading.active);
    // This player's actions go to the host before the ticks, so a resume
    // reaches it while a break holds.
    if let Some(outgoing) = outgoing.as_deref_mut() {
        for action in outgoing.0.drain(..) {
            use sim::action::Action;
            if matches!(action, Action::UseScreen(_) | Action::OrderCraft(_)) {
                authority.answers_until = authority.last.tick + SCREEN_ANSWER_TICKS;
            }
            authority.solo.act(action);
        }
    }
    // The world waits while a movie is up, as KOTOR's does, or while a
    // break holds until a resume waits to be stepped (its caller's or the
    // host's ends it, another's is told no: `sim::party`); the players wait
    // with it (`Solo::hold`). It waits too while the status summary waits
    // for its OK, as KOTOR 2's does, when no other player can join (a
    // pause is a player's own). A replay steps its recorded ticks.
    let movie_up = input.movie_up();
    let live = matches!(authority.source, Source::Live { .. });
    let mut on_break = live && authority.on_break();
    let summary_up = live && input.summary_up() && !authority.solo.hosting();
    // A menu that holds the world lets it run while an action the menu
    // sent waits (a page turned to, an item equipped), so that the action
    // lands. After the step its opening sends, its sounds stay paused all
    // the same (`Frozen`, `MenuHush`): the one step a later action takes is
    // not heard. In a game others can join, no menu holds the world, and
    // none hushes it.
    let menu_shown = live
        && matches!(authority.driver, Driver::Player(None))
        && ui
            .as_deref()
            .is_some_and(|ui| menu_holds_world(authority.solo.hosting(), &ui.stack));
    let action_waiting = authority.solo.action_waiting()
        || menu_shown && authority.last.tick < authority.answers_until;
    let menu_up = menu_shown && !action_waiting;
    let menu_hushed = menu_hush.step(menu_shown, action_waiting);
    let unseen = picture
        .as_deref()
        .is_some_and(|picture| picture.holds(loading.committed));
    let replaying = matches!(authority.source, Source::Replay { .. });
    let photo = input.photo().filter(|_| !authority.solo.hosting());
    let one_tick = replay.as_deref_mut().is_some_and(|replay| {
        replay.playing = replaying;
        std::mem::take(&mut replay.step) && replaying
    });
    let photo_up = photo.is_some_and(crate::photo_mode::PhotoMode::holds_world) && !one_tick;
    let held_ms = held.0.map(|seconds| f64::from(seconds) * 1000.0);
    let policy = authority.step_policy;
    let beside = matches!(authority.source, Source::Live { .. }) && held_ms.is_none();
    let can_batch = beside
        && policy.batch
        && match &authority.driver {
            Driver::Player(None) => true,
            Driver::Player(Some(_)) => authority.aim.is_none(),
            Driver::Pilot => false,
        }
        && authority.last.paused_by.is_none()
        && authority.declined.is_empty();
    let held_at = held_tick.0.filter(|_| !authority.solo.hosting());
    let mut waiting = movie_up || on_break || summary_up || menu_up || unseen || photo_up;
    let installing_or_held_up = installing || held_up || authority.job.is_some();
    let eligible_for_async = policy.async_queue
        && can_batch
        && held_at.is_none()
        && !waiting
        && !installing_or_held_up
        && !one_tick;
    if !eligible_for_async && authority.is_checked_in() {
        authority.come_home(
            &mut presented,
            &mut authority_snapshot,
            &mut world_tick,
            &mut ui,
            &mut loading,
            &mut states,
            &mut mod_logs,
            &mut mod_floaties,
            &mut stepped,
            &mut frame_step_us,
            &mut held_up,
        );
        on_break = live && authority.on_break();
        waiting = movie_up || on_break || summary_up || menu_up || unseen || photo_up;
    }
    let installing = authority.job.is_some();
    authority.solo.hold(waiting);
    frozen.0 = waiting || menu_hushed;
    authority.solo.pump();
    let playing = authority.solo.playing();
    if !playing && authority.is_checked_in() {
        authority.come_home(
            &mut presented,
            &mut authority_snapshot,
            &mut world_tick,
            &mut ui,
            &mut loading,
            &mut states,
            &mut mod_logs,
            &mut mod_floaties,
            &mut stepped,
            &mut frame_step_us,
            &mut held_up,
        );
    }
    // Live Options edits to `modset.*` keys propagate into `SimWorld::mod_settings_mut()`
    // so ABI v7 `read_mod_setting` sees them on the very next tick.
    if live
        && !authority.mod_setting_defaults.is_empty()
        && let Some(ui_ref) = ui.as_deref()
    {
        let dirty = authority.mod_setting_defaults.iter().any(|spec| {
            let key = session::combat_mode::mod_setting_key(&spec.mod_id, &spec.key);
            ui_ref.vm.settings.get(&key) != authority.last_mod_settings.get(&key)
        });
        if dirty {
            let next = session::combat_mode::filter_mod_settings(&ui_ref.vm.settings);
            if !authority.world.home() {
                authority.come_home(
                    &mut presented,
                    &mut authority_snapshot,
                    &mut world_tick,
                    &mut ui,
                    &mut loading,
                    &mut states,
                    &mut mod_logs,
                    &mut mod_floaties,
                    &mut stepped,
                    &mut frame_step_us,
                    &mut held_up,
                );
            }
            if authority.world.home() {
                session::combat_mode::apply_ui_mod_settings(
                    &next,
                    &authority.mod_setting_defaults,
                    authority.world.mod_settings_mut(),
                );
                authority.last_mod_settings = next;
            }
        }
    }
    let mut step_mode = if policy.async_queue
        && can_batch
        && held_at.is_none()
        && !waiting
        && !installing
        && playing
        && !one_tick
        && !held_up
    {
        StepMode::Queued
    } else if beside {
        StepMode::Batched
    } else {
        StepMode::Main
    };

    waited.frame(waiting, held_ms, time.delta_secs_f64() * 1000.0);
    let held_target = held_ms.map(|ms| (ms - waited.ms).max(0.0) as u64);
    let arrived = !installing
        && (held_target.is_none_or(|target| rate.time_ms(authority.last.tick) >= target)
            || matches!(&authority.source, Source::Replay { recording, next, .. } if *next == recording.ticks.len()));
    states.0.insert("arrived".into(), arrived);
    let scale = {
        let open = wheel.as_ref().is_some_and(|wheel| wheel.open);
        let wheel = crate::hud_api::wheel_time_scale(open, authority.last.seats());
        let photo = photo.map_or(1.0, crate::photo_mode::PhotoMode::scale);
        (authority.slowed.scale(time.elapsed_secs_f64()))
            .min(wheel)
            .min(photo)
    };
    if matches!(step_mode, StepMode::Queued) && authority.in_flight() >= sim::MAX_CATCH_UP as usize
    {
        authority.wait_for_room();
        let roomed = ingest_landed(
            authority,
            &mut presented,
            &mut authority_snapshot,
            &mut world_tick,
            &mut ui,
            &mut loading,
            &mut states,
            &mut mod_logs,
            &mut mod_floaties,
        );
        stepped += roomed.stepped;
        frame_step_us += roomed.step_us;
        held_up |= roomed.held_up;
        if held_up || authority.job.is_some() || authority.last.paused_by.is_some() {
            authority.come_home(
                &mut presented,
                &mut authority_snapshot,
                &mut world_tick,
                &mut ui,
                &mut loading,
                &mut states,
                &mut mod_logs,
                &mut mod_floaties,
                &mut stepped,
                &mut frame_step_us,
                &mut held_up,
            );
            step_mode = if beside {
                StepMode::Batched
            } else {
                StepMode::Main
            };
        }
    }
    let due: Vec<(u64, u32)> = if installing || !playing || waiting || held_up {
        if !playing || waiting || held_up {
            authority.reset_clock(authority.last.tick);
        }
        Vec::new()
    } else if matches!(step_mode, StepMode::Queued) {
        let queue_cap = authority.pacing.queue_cap(saturated);
        let room = queue_cap.saturating_sub(authority.in_flight() as u32);
        // Under saturation, drop unsteppable catch-up time instead of banking
        // multi-frame debt in `residual_ns` (which keeps `in_flight` stuffed
        // and adds tens of milliseconds of input lag). When unsaturated, carry
        // at most one tick across brief frame jitter.
        let max_carry = if saturated { 0 } else { 1 };
        authority
            .clock
            .advance_budget(time.delta().mul_f32(scale), room, max_carry)
    } else {
        let due = match held_target {
            Some(target) => {
                let mut due = Vec::new();
                let mut tick = authority.last.tick;
                while rate.time_ms(tick) < target {
                    tick += 1;
                    due.push((tick, rate.msec(tick)));
                }
                authority.reset_clock(tick);
                due
            }
            None if one_tick => {
                let tick = authority.last.tick + 1;
                authority.reset_clock(tick);
                vec![(tick, rate.msec(tick))]
            }
            None => authority.clock.advance(time.delta().mul_f32(scale)),
        };
        match held_at {
            Some(at) if due.last().is_some_and(|(tick, _)| *tick > at) => {
                authority.reset_clock(at.max(authority.last.tick));
                due.into_iter().filter(|(tick, _)| *tick <= at).collect()
            }
            _ => due,
        }
    };
    let Read { actions, turn } = input.read(&authority.last, own_seat, authority.look);
    let autopilot_active = autopilot.as_ref().is_some_and(|p| p.command.is_some());
    let is_steer_protected = steer_protected(
        input.photo().is_some(),
        authority.last.talk_for(own_seat).is_some(),
        ui.as_deref().is_some_and(|u| u.stack.is_open()),
        camera_taken.as_deref().is_some_and(|c| c.0),
        watching.as_deref().is_some_and(|w| w.0.is_some()),
        loading.active,
        authority.world.level().friendly_fire() == sim::combat::FriendlyFire::Full,
    );
    if is_steer_protected && let Some(steer) = mod_look_steer.as_deref_mut() {
        steer.0 = None;
    }
    // The camera of a combat mode still has its place on the frame in which the player sits down.
    // The view belongs to the vehicle from then on.
    let rig_yaw = (!autopilot_active
        && !is_steer_protected
        && !crate::vehicle_use::sits(input.vehicle())
        && matches!(authority.driver, Driver::Player(None)))
    .then(|| host_rig.as_deref().and_then(|rig| rig.yaw_deg()))
    .flatten();
    let mod_steer = mod_look_steer.as_deref().and_then(|s| s.0);
    let suppress_look = rig_yaw.is_some()
        || (matches!(authority.driver, Driver::Player(None))
            && !autopilot_active
            && !is_steer_protected
            && mod_steer
                .is_some_and(|s| (s.flags & mod_abi::view::look_steer_flags::SUPPRESS_LOOK) != 0));
    if let (Some(degrees), Driver::Player(_)) = (turn, &authority.driver)
        && !suppress_look
    {
        let held = held_pitch(&authority.last, own_seat);
        authority.look.turn(degrees, held);
    }
    if let Some(rig_yaw) = rig_yaw {
        sync_look_to_rig(
            &mut authority.look,
            rig_yaw,
            view_offset_deg(&authority.last, own_seat),
        );
    }
    if matches!(authority.driver, Driver::Player(None)) {
        steer_look(
            &mut authority.look,
            mod_steer,
            view_offset_deg(&authority.last, own_seat),
            time.delta_secs(),
            autopilot_active,
            is_steer_protected,
        );
    }
    if let Some(rig) = host_rig.as_deref_mut() {
        let paused_fp = rig.is_first_person()
            && authority.last.paused_by.is_some()
            && !is_steer_protected
            && matches!(authority.driver, Driver::Player(None));
        rig.set_paused_first_person_view(
            paused_fp.then(|| {
                look_view_angles(authority.look, view_offset_deg(&authority.last, own_seat))
            }),
        );
    }
    let picked = replies.as_deref_mut().and_then(|input| input.pick.take());
    let scripted = matches!(authority.driver, Driver::Player(Some(_))) || actions.is_none();
    if let Some(pick) = picked
        && authority.last.talk_for(own_seat).is_some()
    {
        if scripted {
            authority.controls.reply = dialogue::answer(authority.controls.reply, pick);
        } else {
            authority.solo.act(sim::action::Action::DialogPick(pick));
        }
    }
    if let Some(actions) = &actions {
        let talk = authority.last.talk_for(own_seat);
        authority.controls.update(actions, talk, None);
    }
    let bar = bar_use
        .as_deref()
        .cloned()
        .unwrap_or(crate::hud_api::BarUse::default());
    if let (Some(selected), Some(power)) = (selected.as_deref_mut(), bar.force) {
        selected.0 = power;
    }

    if let Some(told) = told.as_deref_mut() {
        told.0.extend(authority.solo.take_notices());
    }
    if let Some(shown) = shown.as_deref_mut() {
        shown.0.extend(authority.solo.take_screens());
    }
    if let Some(heard) = heard.as_deref_mut() {
        heard.0.extend(authority.solo.take_sounds());
    }
    if let Some(exploded) = exploded.as_deref_mut() {
        exploded.0.extend(authority.solo.take_explosions());
    }
    if let Some(mod_notices) = mod_notices.as_deref_mut() {
        mod_notices.set_epoch(authority.solo.epoch());
        for batch in authority.solo.take_mod_notices() {
            mod_notices.push_batch(batch);
        }
    }
    let mut orders = Vec::new();
    let due_len = due.len();
    let last_due = due.last().map(|(tick, _)| *tick);
    let queued = matches!(step_mode, StepMode::Queued);
    for (tick, msec) in due {
        let start_ms = rate.time_ms(tick - 1);
        // The player's command for the tick, made on its client: the
        // script's, the keyboard's, the pilot's, or the recording's.
        let pilot_input = matches!(authority.driver, Driver::Pilot)
            .then(|| pilot(authority.setup.pilot, tick, authority.setup.world.seats));
        let own = match (&authority.source, &authority.driver, &actions) {
            (
                Source::Replay {
                    recording, next, ..
                },
                ..,
            ) => recording
                .ticks
                .get(*next)
                .and_then(|recorded| recorded.input.get(Seat(0)).copied()),
            (Source::Live { .. }, Driver::Pilot, Some(actions)) => Some(keyboard(actions)),
            (Source::Live { .. }, Driver::Pilot, None) => pilot_input
                .as_ref()
                .and_then(|input| input.get(Seat(0)).copied()),
            (Source::Live { .. }, Driver::Player(Some(script)), _) => {
                let command = script.command(start_ms);
                // The HUD shows the power the script picks, as the keys'.
                if let Some(selected) = selected.as_deref_mut()
                    && command.force != 0
                {
                    selected.0 = command.force;
                }
                Some(match &authority.aim {
                    Some(tag) => {
                        // A minigame's bot (`race`, `turrets`; the probes'),
                        // else a creature.
                        let level = authority.world.level();
                        #[cfg(feature = "checks")]
                        let steered = crate::minigame_bot::drive(
                            tag,
                            command,
                            (
                                level.minigame().map(|rules| &**rules),
                                authority.last.minigame.as_ref(),
                            ),
                            sim::script::global(
                                &authority.world.script_state().numbers,
                                crate::minigame_bot::GEAR,
                            )
                            .copied(),
                            start_ms,
                            &crate::minigame_bot::area_foes(&authority.last),
                        )
                        .unwrap_or_else(|| aimed(command, &authority.last, level, tag));
                        #[cfg(not(feature = "checks"))]
                        let steered = aimed(command, &authority.last, level, tag);
                        steered
                    }
                    None => command,
                })
            }
            (Source::Live { .. }, Driver::Player(None), Some(actions)) => {
                let (last, level) = (&authority.last, authority.world.level());
                let mut cmd =
                    player_command(actions, authority.look, (&authority.controls, &bar), || {
                        InHand::of(last, level, own_seat)
                    });
                if let Some(latch) = stealth_latch.as_deref_mut() {
                    latch.apply_to_command(&mut cmd.buttons, last.paused_by.is_some());
                }
                let look = (authority.look, view_offset_deg(last, own_seat));
                Some(crate::vehicle_use::steer(
                    input.vehicle(),
                    actions,
                    look,
                    cmd,
                ))
            }
            // Headless with no keys: no command, but for an answer the
            // console gave (`ui reply`), carried by an idle one.
            (Source::Live { .. }, Driver::Player(None), None) => {
                (authority.controls.reply != authority.controls.sent).then(sim::Command::default)
            }
        };
        // A walk to a target steers in the player's place (`target_view`),
        // with no keys too (headless: the console's `ui act`).
        let walking = autopilot
            .as_ref()
            .is_some_and(|pilot| pilot.command.is_some())
            && input.photo().is_none();
        let own = match (&authority.source, &authority.driver, own) {
            (Source::Live { .. }, Driver::Player(_), own) if own.is_some() || walking => {
                Some(crate::target_view::steer(
                    autopilot.as_deref_mut(),
                    own.unwrap_or(sim::Command::default()),
                    &mut authority.look,
                ))
            }
            (_, _, own) => own,
        };
        let own = match (&authority.source, own) {
            (Source::Live { .. }, Some(mut command)) if scripted => {
                command.reply = authority.controls.scripted(command.reply);
                Some(command)
            }
            (_, own) => own,
        };
        // The player's shots go where the middle of its screen looks.
        let own = match (&authority.source, &authority.driver, own) {
            (Source::Live { .. }, Driver::Player(_), Some(command)) => Some(Command {
                aim: camera_aim.0,
                holds: command.holds | camera_aim.1,
                ..command
            }),
            (_, _, own) => own,
        };
        authority.solo.command(tick, own);
        let hosting = authority.solo.hosting();
        let snapshot = match &mut authority.source {
            Source::Live { recorder } => {
                if hosting && can_batch {
                    orders.push(Order {
                        tick,
                        input: OrderInput::Live,
                        msec,
                        prepare: Prepare {
                            hash: crate::solo::net_audit_enabled(),
                            split: false,
                            check: false,
                        },
                    });
                    if last_due != Some(tick) {
                        continue;
                    }
                    authority.submit_orders(std::mem::take(&mut orders), queued);
                    break;
                }
                // What the server has (the player's), and the pilot for the
                // seats no client drives.
                let mut input = authority
                    .solo
                    .commands_for(tick, &crate::solo::Break::of(&authority.last));
                // Never the first seat: while its player is away, the main
                // character waits for them, or for the host to take it.
                for (seat, command) in pilot_input.iter().flat_map(TickInput::iter) {
                    if !authority.solo.occupied(seat) && seat != Seat(0) {
                        input.insert(seat, *command);
                    }
                }
                if queued || (beside && (can_batch || last_due == Some(tick))) {
                    let prepare = Prepare {
                        hash: !queued && hosting && crate::solo::net_audit_enabled(),
                        split: !queued && hosting && authority.solo.sends_on(tick),
                        check: (queued || !hosting) && authority.solo.checks_on(tick),
                    };
                    orders.push(Order {
                        tick,
                        input: OrderInput::Fixed(input),
                        msec,
                        prepare,
                    });
                    if last_due != Some(tick) {
                        continue;
                    }
                    authority.submit_orders(std::mem::take(&mut orders), queued);
                    break;
                }
                let snapshot = step(
                    &mut authority.world,
                    tick,
                    &input,
                    msec,
                    StepReason::Authority,
                );
                authority.stepped_here += 1;
                let held = authority.world.held_trades().clone();
                authority.solo.ask_about_trades(&held);
                if let Some(recorder) = recorder {
                    recorder.record(msec, &input, &snapshot);
                }
                if let Some(flight) = &mut authority.flight {
                    flight.tick(msec, &input, &snapshot);
                }
                if let Some(logs) = mod_logs.as_deref_mut() {
                    logs.0.extend(authority.world.take_mod_combat_logs());
                }
                if let Some(floaties) = mod_floaties.as_deref_mut() {
                    floaties
                        .0
                        .extend(authority.world.take_mod_floating_feedback());
                }
                for (seat, notice) in authority.world.take_notices() {
                    if authority.took(&notice) {
                        continue;
                    }
                    match notice {
                        sim::notice::Notice::Show(screen) => authority.solo.screen(seat, screen),
                        sim::notice::Notice::Sound(sound) => authority.solo.sound(seat, sound),
                        sim::notice::Notice::Explosion(explosion) => {
                            authority.solo.explosion(seat, explosion)
                        }
                        sim::notice::Notice::Mod(mod_notice) => {
                            authority.solo.record_mod_notice(seat, mod_notice)
                        }
                        notice => {
                            let text = crate::loot::words(&notice, ui.as_deref_mut());
                            authority.solo.notice(seat, &text);
                        }
                    }
                }
                (input, snapshot)
            }
            Source::Replay {
                recording, next, ..
            } => {
                let Some(recorded) = recording.ticks.get(*next) else {
                    break;
                };
                let snapshot = step(
                    &mut authority.world,
                    tick,
                    &recorded.input,
                    recorded.msec,
                    StepReason::Replay,
                );
                authority.stepped_here += 1;
                *next += 1;
                let recorded_hash = recording
                    .checkpoints
                    .binary_search_by_key(&snapshot.tick, |(at, _)| *at)
                    .ok()
                    .map(|at| recording.checkpoints[at].1);
                if recorded_hash.is_some_and(|hash| hash != snapshot.hash()) {
                    error!(target: "sim", tick = snapshot.tick, "the replay left its recording");
                }
                // What the replayed ticks make seen and heard: the sounds
                // scripts play and the mines that go off. Without this a
                // replay showed no mine's blast and left its notices piling
                // up in the world. Nothing else is acted on again (no
                // screens, no autosave, no text).
                if let Some(logs) = mod_logs.as_deref_mut() {
                    logs.0.extend(authority.world.take_mod_combat_logs());
                }
                if let Some(floaties) = mod_floaties.as_deref_mut() {
                    floaties
                        .0
                        .extend(authority.world.take_mod_floating_feedback());
                }
                for (seat, notice) in authority.world.take_notices() {
                    match notice {
                        sim::notice::Notice::Sound(sound) => authority.solo.sound(seat, sound),
                        sim::notice::Notice::Explosion(explosion) => {
                            authority.solo.explosion(seat, explosion)
                        }
                        sim::notice::Notice::Mod(mod_notice) => {
                            authority.solo.record_mod_notice(seat, mod_notice)
                        }
                        _ => {}
                    }
                }
                (recorded.input.clone(), snapshot)
            }
        };
        let (input, snapshot) = snapshot;
        stepped += 1;
        let transition = snapshot.transition.clone();
        authority.forget_declined(transition.as_ref());
        let snapshot = Arc::new(snapshot);
        authority.solo.stepped(&input, &snapshot);
        authority.view_clock.push(snapshot.clone());
        presented.1.push(snapshot.clone());
        // A replay's jump (`anim` far ahead) steps its ticks in one frame:
        // the view reads the last of them, and each holds about 100 KB.
        if presented.1.len() >= 2 * KEPT_IN_A_JUMP {
            presented.1.drain(..KEPT_IN_A_JUMP);
        }
        authority_snapshot.0 = snapshot.clone();
        authority.last = snapshot;
        // A replay's install after this tick: the world waits for it.
        if authority.replay_install(tick, &mut loading) {
            authority.reset_clock(tick);
            states.0.insert("loading".into(), true);
            states.0.insert("world".into(), false);
            break;
        }
        // A transition asked for: the world waits while the module loads.
        if let Some(transition) = transition
            && matches!(authority.source, Source::Live { .. })
            && let Some(lifecycle) = &authority.lifecycle
        {
            let request = lifecycle.installer.request_from(
                &authority.last,
                &transition.module,
                Some(&transition.tag),
            );
            if authority.start(request, false, None, None, &mut loading) {
                authority.reset_clock(tick);
                states.0.insert("loading".into(), true);
                states.0.insert("world".into(), false);
                break;
            }
        }
        // A break called this tick: the world waits from here.
        if authority.last.paused_by.is_some() && matches!(authority.source, Source::Live { .. }) {
            authority.reset_clock(tick);
            break;
        }
    }
    let queue_depth = authority.in_flight();
    let mut any_landed = any_landed_initial;
    let mut held_while_waiting = false;
    if queued && due_len > 0 && authority.job.is_none() {
        authority.wait_landed(due_len);
        let caught = ingest_landed(
            authority,
            &mut presented,
            &mut authority_snapshot,
            &mut world_tick,
            &mut ui,
            &mut loading,
            &mut states,
            &mut mod_logs,
            &mut mod_floaties,
        );
        stepped += caught.stepped;
        frame_step_us += caught.step_us;
        any_landed |= caught.stepped > 0;
        // This says whether a tick that landed during the wait started a
        // transition or a break, which the frame's earlier checks did not
        // see.
        held_while_waiting =
            caught.held_up && (authority.job.is_some() || (live && authority.on_break()));
    }
    // Opportunistic KOTOR transition preloading (PR 1.3 + Guardrail): disabled
    // during replays, paused in combat on Potato, respects low-memory floor,
    // zero Snapshot::clone per frame (`M6`), frame-time dwell (`H8`), live
    // `LastSceneCamera` yaw/pitch in radians (`High #4`), and explicit RTwP
    // cursor hover (`ModCursor::pick`, `High #5`, `Medium #6`, `Low #15`).
    if authority.job.is_none()
        && let Some(lifecycle) = &authority.lifecycle
    {
        let is_replay = matches!(authority.source, Source::Replay { .. });
        // Under video memory pressure, the next area's scene is not built
        // ahead: its textures would only be freed again (`video_memory`).
        let want_scene = lifecycle.body.is_some()
            && crate::video_memory::pressure() == crate::video_memory::Pressure::Normal;
        let installer = lifecycle.installer.clone();
        let seat = authority.seat;
        let cam_angles = last_cam
            .as_deref()
            .filter(|c| c.viewport_w > 0.0)
            .map(|c| (c.yaw.to_radians(), c.pitch.to_radians()));
        // When `ModCursor` is present (live play), cursor pick is authoritative
        // (`None` when not hovering anything, avoiding stale fallback hover, `Low #15`).
        // Automatic crosshair targeting (`Targeted::object`) is intentionally NOT
        // treated as an explicit hover so walk-past `DWELL_SECS` stays intact (`Medium #6`).
        let hovered_entity = match mod_cursor.as_deref() {
            Some(cursor) => cursor
                .pick
                .filter(|p| p.entity_id != mod_abi::NO_ID)
                .map(|p| sim::SimId(p.entity_id)),
            None => preload_intent.as_deref().and_then(|i| i.hovered_entity),
        };
        let intent = crate::preload::PreloadIntent {
            camera_yaw: cam_angles
                .map(|(yaw, _)| yaw)
                .or_else(|| preload_intent.as_deref().and_then(|i| i.camera_yaw)),
            camera_pitch: cam_angles
                .map(|(_, pitch)| pitch)
                .or_else(|| preload_intent.as_deref().and_then(|i| i.camera_pitch)),
            hovered_entity,
        };
        authority.preload.tick_with_intent(
            &installer,
            &authority.last,
            &swap.level,
            seat,
            is_replay,
            want_scene,
            time.delta_secs(),
            &intent,
        );
    }
    // Where the play is, for a crash's report.
    crate::crash::note_play(
        &authority.last,
        authority.world.level(),
        Some(authority.seat),
    );
    let tick_ms = 1000.0 / f64::from(rate.hz());
    let dt_ms = time.delta_secs_f64() * 1000.0;
    let issued_tick = authority
        .stepper
        .as_ref()
        .and_then(Stepper::issued_tick)
        .unwrap_or(authority.last.tick)
        .max(authority.last.tick);
    let paused_view = waiting || installing || held_while_waiting || !playing;
    let unlanded = crate::view_clock::in_flight(
        rate,
        &authority.last,
        issued_tick,
        authority.clock.alpha(),
        paused_view,
    );
    let in_flight_ms = unlanded.ms();
    let (previous, newest) = match &presented.1[fresh..] {
        [] => (None, None),
        [only] => (None, Some(only.clone())),
        [.., previous, newest] => (Some(previous.clone()), Some(newest.clone())),
    };
    let apply_sync_presentation = |presented: &mut Presented| {
        if let Some(newest) = &newest {
            if let Some(previous) = &previous {
                presented.push_shared(previous.clone());
            }
            presented.push_shared(newest.clone());
        }
        let alpha = match held_ms {
            Some(ms) => {
                let (from, to) = (
                    presented.previous().time_ms as f32,
                    presented.current().time_ms as f32,
                );
                if to > from {
                    ((ms - waited.ms) as f32 - from) / (to - from)
                } else {
                    1.0
                }
            }
            None if authority.job.is_some() => 1.0,
            // Match the previous frame's clock when the newest tick is from that frame.
            None if can_batch && presented.current().tick == authority.before.0 => {
                authority.before.1
            }
            None => authority.clock.alpha(),
        };
        presented.set_alpha(alpha);
    };
    let frame_view = authority.view_clock.present(&FrameIn {
        dt_ms,
        scale,
        tick_ms,
        in_flight: unlanded,
        newest_landed: &authority.last,
        queued,
        saturated,
        paused: paused_view,
        snap_to_sync: held_ms.is_some() || authority.job.is_some(),
        current_view_ms: view_ms(&presented.0),
    });
    if frame_view.held {
        authority.metrics.view_held_frames += 1;
    }
    match frame_view.presented {
        Some(bracketed) => presented.0 = bracketed,
        None => apply_sync_presentation(&mut presented.0),
    }
    authority.before = (authority.clock.tick(), authority.clock.alpha());

    authority.metrics.max_queue_depth = authority.metrics.max_queue_depth.max(queue_depth);
    if queued && (queue_depth > 0 || due_len > 0) && !any_landed {
        authority.metrics.frames_without_new_tick_while_due += 1;
    }
    let shown_ms = view_ms(&presented.0);
    let issued_world_ms = authority.last.time_ms as f64 + in_flight_ms;
    let newest_age_ms = in_flight_ms;
    let picture_age_ms = (issued_world_ms - shown_ms).max(0.0);
    if queued {
        authority.metrics.record_picture_age(picture_age_ms);
    }
    if crate::perf::enabled() {
        let frame_us = (time.delta_secs_f64() * 1_000_000.0).max(1.0);
        let step_busy_pct = (frame_step_us as f64 / frame_us * 100.0).min(100.0);
        crate::perf::counter(
            "sim.step",
            &[
                ("wait_ms", authority.metrics.frame_wait_ms),
                ("ticks_sent", due_len as f64),
                ("ticks_landed", stepped as f64),
                ("queue_depth", queue_depth as f64),
                ("cap_hits", authority.metrics.cap_hits as f64),
                (
                    "view_held_frames",
                    authority.metrics.view_held_frames as f64,
                ),
                ("picture_age_ms", picture_age_ms),
                ("newest_age_ms", newest_age_ms),
                ("step_busy_pct", step_busy_pct),
            ],
        );
    }

    // A replay is over once its ticks and its installs are: its end must be
    // the recording's.
    if authority.job.is_none()
        && let Source::Replay {
            recording,
            next,
            install,
            matched: matched @ None,
        } = &mut authority.source
        && *next == recording.ticks.len()
        && *install == recording.installs.len()
    {
        let same = authority.last.hash() == recording.end;
        info!(target: "sim", tick = authority.last.tick, same, "replay finished");
        *matched = Some(same);
    }
    authority.frames += 1;
    authority.idle_frames += u64::from(stepped == 0);
    authority.most = authority.most.max(stepped);
    authority.solo.sample();
    if !facts.wanted() {
        authority.solo.note_players();
        return;
    }
    let (source, replay) = match &authority.source {
        Source::Live { .. } => ("live", None),
        Source::Replay { matched, .. } => ("replay", *matched),
    };
    let last = &authority.last;
    let census = last.census();
    let step_busy_share = authority.metrics.step_busy_share();
    let dropped_ms =
        authority.metrics.dropped_ms_total + authority.clock.dropped().as_millis() as u64;
    facts.0.insert(
        "sim".into(),
        serde_json::json!({
            "source": source,
            "step_async": authority.step_policy.async_queue,
            "hz": authority.setup.rate.hz(),
            "tick": last.tick,
            "time_ms": last.time_ms,
            "hash": last.hash().to_string(),
            "entities": last.entities.len(),
            "module": last.place.as_ref().map(|place| place.module.clone()),
            "census": { "live": census.live, "left_behind": census.stashed },
            "script_runs": authority.script_runs(),
            "script_faults": authority.script_faults(),
            "frames": authority.frames,
            "frames_without_tick": authority.idle_frames,
            "frames_without_new_tick_while_due": authority.metrics.frames_without_new_tick_while_due,
            "view_held_frames": authority.metrics.view_held_frames,
            "most_ticks_in_a_frame": authority.most,
            "ticks_on_main_thread": authority.stepped_here,
            "ticks_on_step_thread": authority.stepped_beside,
            "dropped_ms": dropped_ms,
            "wait_ms_total": authority.metrics.wait.sum,
            "wait_ms_max": authority.metrics.wait.max,
            "wait_frames": authority.metrics.wait.samples,
            "max_queue_depth": authority.metrics.max_queue_depth,
            "cap_hits": authority.metrics.cap_hits,
            "picture_age_ms_mean": authority.metrics.picture_age.mean(),
            "picture_age_ms_max": authority.metrics.picture_age.max,
            "step_busy_share": step_busy_share,
            "replay_matched": replay,
        }),
    );
    facts.0.insert("net".into(), authority.solo.facts());
    let mods = authority.look_at_mods();
    let costs = authority.mod_costs.costs(&mods, authority.setup.rate.hz());
    if !costs.is_empty() {
        facts
            .0
            .insert("mods".into(), crate::mod_costs::facts(&costs));
    }

    let first = authority
        .lifecycle
        .as_ref()
        .and_then(|lifecycle| lifecycle.first.as_ref());
    facts.0.insert(
        "lifecycle".into(),
        serde_json::json!({
            "installing": authority.job.as_ref().map(|job| job.request.module.clone()),
            "loading_screen": loading.active,
            "first": first.map(|a| serde_json::json!({
                "module": a.module, "arrival": a.arrival, "hash": a.after.to_string(),
            })),
            "installs": authority.installs.iter().map(|i| serde_json::json!({
                "tick": i.tick,
                "module": i.module,
                "arrival": i.arrival,
                "prepare_ms": i.prepare_ms,
                "open_ms": i.open_ms,
                "plan_ms": i.plan_ms,
                "scene_ms": i.scene_ms,
                "area_cached": i.area_cached,
                "commit_ms": i.commit_ms,
                "live": i.live,
                "left_behind": i.left_behind,
                "hash": i.hash,
            })).collect::<Vec<_>>(),
            "declined": authority.declined.iter().map(|(module, arrival)| serde_json::json!({
                "module": module, "arrival": arrival,
            })).collect::<Vec<_>>(),
            "scene_generation": authority.generation,
        }),
    );
}

#[derive(Resource, Default)]
struct TranscriptWritten(usize);

fn write_transcript_for(authority: &Authority, folder: &std::path::Path, written: &mut usize) {
    let talk = authority.world.talk();
    if talk.len() < *written {
        *written = 0;
    }
    if talk.len() <= *written {
        return;
    }
    let level = authority.world.level();
    let (Some(library), Some(lifecycle)) = (level.scripts(), &authority.lifecycle) else {
        *written = talk.len();
        return;
    };
    let installer = &lifecycle.installer;
    let names = crate::transcript::speakers(&authority.last, level);
    let mut text = String::new();
    let mut tokens = crate::transcript::tokens(&talk[..*written]);
    for line in &talk[*written..] {
        let player = sim::persona::of(&authority.last.personas, sim::Seat(0));
        for written in
            crate::transcript::transcript(installer, library, &names, (&mut tokens, player), line)
        {
            text.push_str(&written);
            text.push('\n');
        }
    }
    *written = talk.len();
    let path = folder.join("transcript.txt");
    let appended = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&path)
        .and_then(|mut file| std::io::Write::write_all(&mut file, text.as_bytes()));
    if let Err(error) = appended {
        error!(target: "sim", "{}: {error}", path.display());
    }
}

/// The conversations' lines as they happen, to `transcript.txt` in the run
/// folder (the authority's own, resolved against the level they were said
/// in).
fn write_transcript(
    authority: Option<Res<Authority>>,
    folder: Res<RunFolder>,
    mut written: ResMut<TranscriptWritten>,
) {
    let Some(authority) = authority else {
        return;
    };
    write_transcript_for(&authority, &folder.0, &mut written.0);
}

/// Settles the sim worker, shuts down solo/flight writers, and writes
/// `inputs.kjkr` / `end.kjkv` into `folder`. Shared between `AppExit` and
/// in-process return to the main menu (`uninstall`).
fn flush_authority(authority: &mut Authority, folder: &std::path::Path) {
    authority.settle();
    authority.solo.shutdown(folder);
    // The flight recorder's last ticks, waited for on the disk.
    if let Some(mut flight) = authority.flight.take() {
        flight.flush(&authority.last);
    }
    let Source::Live { recorder } = &mut authority.source else {
        return;
    };
    let Some(recorder) = recorder.take() else {
        return;
    };
    let recording = (*recorder).finish_encoded(&authority.last);
    let save = Save {
        hz: authority.setup.rate.hz(),
        level: authority.world.level().id(),
        snapshot: (*authority.last).clone(),
        script: authority.world.script_state().clone(),
        stances: authority.world.stance_ids(),
        power_labels: authority.world.power_labels(),
        feat_labels: authority.world.feat_labels(),
        mods: authority.world.saved_mods(),
    };
    for (name, bytes) in [("inputs.kjkr", recording), ("end.kjkv", save.encode())] {
        let path = folder.join(name);
        match std::fs::write(&path, bytes) {
            Ok(()) => info!(target: "sim", "wrote {}", path.display()),
            Err(error) => error!(target: "sim", "{}: {error}", path.display()),
        }
    }
}

/// When the run ends: a live session's recording (`inputs.kjkr`) and a save
/// of where it stopped (`end.kjkv`) go into the run folder.
fn write_session(
    mut exits: MessageReader<AppExit>,
    mut authority: ResMut<Authority>,
    folder: Res<RunFolder>,
) {
    if exits.read().next().is_none() {
        return;
    }
    flush_authority(&mut authority, &folder.0);
}

/// Flushes and removes the active sim authority, snapshots, and session-scoped
/// host resources on in-process return to the main menu.
pub(crate) fn uninstall(world: &mut World) {
    let folder = world
        .get_resource::<RunFolder>()
        .map(|folder| folder.0.clone());
    if let Some(mut authority) = world.remove_resource::<Authority>() {
        if let Some(folder) = folder.as_deref() {
            let mut written = world.get_resource::<TranscriptWritten>().map_or(0, |w| w.0);
            write_transcript_for(&authority, folder, &mut written);
            flush_authority(&mut authority, folder);
        } else {
            authority.settle();
        }
    }
    world.remove_resource::<AuthoritySnapshot>();
    world.remove_resource::<PresentedSnapshot>();
    world.remove_resource::<SceneSwap>();
    world.remove_resource::<OwnSeat>();
    world.remove_resource::<WorldHere>();
    world.remove_resource::<PlayerCursor>();
    world.remove_resource::<SelectedPower>();
    world.remove_resource::<Loading>();
    world.remove_resource::<FromSave>();
    world.remove_resource::<crate::settings::ActiveModInputs>();
    if let Some(mut r) = world.get_resource_mut::<Waited>() {
        *r = Waited::default();
    }
    if let Some(mut r) = world.get_resource_mut::<CameraAim>() {
        *r = CameraAim::default();
    }
    if let Some(mut r) = world.get_resource_mut::<ReloadRequest>() {
        *r = ReloadRequest::default();
    }
    if let Some(mut r) = world.get_resource_mut::<Frozen>() {
        *r = Frozen::default();
    }
    if let Some(mut r) = world.get_resource_mut::<MenuHush>() {
        *r = MenuHush::default();
    }
    if let Some(mut r) = world.get_resource_mut::<crate::swallow::Swallowed>() {
        *r = Default::default();
    }
    if let Some(mut r) = world.get_resource_mut::<PresentedDoors>() {
        *r = PresentedDoors::default();
    }
    if let Some(mut r) = world.get_resource_mut::<DismemberSlowRequest>() {
        *r = DismemberSlowRequest::default();
    }
    if let Some(mut r) = world.get_resource_mut::<CursorState>() {
        *r = CursorState::default();
    }
    if let Some(mut r) = world.get_resource_mut::<AutosaveDue>() {
        *r = AutosaveDue::default();
    }
    if let Some(mut r) = world.get_resource_mut::<TranscriptWritten>() {
        *r = TranscriptWritten::default();
    }
    if let Some(mut states) = world.get_resource_mut::<console::States>() {
        states.0.clear();
    }
    if let Some(mut tick) = world.get_resource_mut::<console::WorldTick>() {
        tick.0 = None;
    }
    if let Some(mut held) = world.get_resource_mut::<console::HeldTick>() {
        held.0 = None;
    }
    if let Some(mut req) = world.get_resource_mut::<console::ModuleRequest>() {
        *req = console::ModuleRequest::default();
    }
    if let Some(mut clock) = world.get_resource_mut::<console::GameClock>() {
        clock.0 = None;
    }
    let headless = world
        .get_resource::<Headless>()
        .is_some_and(|headless| headless.0);
    if !headless {
        let mut windows = world.query_filtered::<&mut CursorOptions, With<PrimaryWindow>>();
        for mut cursor in windows.iter_mut(world) {
            cursor.grab_mode = CursorGrabMode::None;
            cursor.visible = true;
        }
    }
    crate::pad::reset_session(world);
}
