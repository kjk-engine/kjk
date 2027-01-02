//! The joining side of the session: the handshake, the level and the
//! keyframe, then the host's snapshots rebuilt exactly, the clocks, the
//! commands, prediction and the two presentations.
//!
//! **Joining.** After the handshake the host sends a welcome (seat, rate,
//! epoch), the level to build (`ClientEvent::NeedLevel`) and a keyframe.
//! The caller builds the level (a plan, on a worker) and hands it back
//! (`provide_level`); the client checks it is the host's, and plays from
//! the newest snapshot it rebuilt, telling the host it has loaded.
//!
//! **Prediction (D10).** On each new authority snapshot `A` the world is
//! restored from `A` and stepped again, with `StepReason::Predict`, to the
//! predicted tick `P`: this seat with its own commands, every other seat
//! with the command the host last used for it. Before that, this seat's
//! avatar as predicted for `A` is compared with the host's, byte for byte:
//! equal whenever the host used this client's commands and nothing only
//! the host runs touched it; a mismatch is counted with its tick and cause.
//! Each frame then steps the ticks the predicted clock passed, making one
//! command per tick, and sends every command the host has not acked (at
//! most `MAX_COMMANDS`). Prediction runs at most `HORIZON` ticks past `A`.
//!
//! **Presentation.** `predicted` holds the last two predicted snapshots
//! and the predicted clock's blend (this seat's avatar, the camera, the
//! module's objects); `remote` the two authority snapshots around remote
//! time (everyone else). A rewind that moves the avatar as drawn leaves a
//! correction the view adds to it and lets decay (half-life 50 ms); over
//! 64 units it snaps.
//!
//! **Installs (D13).** `Installing` brings the snapshot the host stopped
//! at and the request: the client stops, and the caller plans the module
//! (`ClientEvent::Installing`, then `provide_level`). With the host's
//! announcement, it checks the plan, installs over the stopped snapshot
//! and compares the result with the announced one: equal, the result is
//! the new epoch's first baseline, computed, not sent; different, it says
//! so and gets a keyframe. A client that cannot compute the result is told
//! so with the announcement (`Message::Installed`), and the host sends the
//! result's keyframe while the client builds the level. The client starts
//! from that keyframe. It plays again at `Resume`.
//!
//! **Rejoining.** A session that times out with a seat token, when
//! `ClientConfig::rejoin_us` allows, joins again (`ClientEvent::Rejoining`):
//! handshakes naming the token, a new one each time one gives up (or,
//! after a pause, when the host still hears the seat's old connection:
//! `Refusal::InUse`), until one is accepted or `rejoin_us` has passed. A
//! host that sends the player to another server (`Refusal::Moved`) starts
//! the same with that server (`ClientEvent::Moved`).
//! The host gives the token's seat back, the token with it (so an attempt
//! whose accept was lost leaves the next one the same token); from the
//! welcome it is a join like the first.
//!
//! **Several active cells.** The host can turn on the cell form, in which
//! the player is sent several cells at once (`cells`).

use std::borrow::Cow;
use std::collections::VecDeque;
use std::net::SocketAddr;
use std::sync::Arc;

use sim::{
    CellId, Command, EntityState, Level, Opening, Parts, Presented, RigidXform, Seat, SimId,
    SimWorld, Snapshot, SnapshotHash, TickInput, TickRate,
};

pub mod cells;
mod openings;
pub(super) mod pictures;

use self::cells::{CellAudit, CellSet, MAX_TICK};
pub use self::pictures::CellPicture;
use super::PRESS_US;
use super::cells_msg::CellPlace;
use super::clock::{Clocks, Margins, tick_at, time_us};
use super::msg::{
    ClockReport, CommandRun, CopyAssembly, Fragment, InstallRequest, LevelRequest, MAX_COMMANDS,
    Message, Payload, Welcome, read_cells_hold,
};
use super::parts::{Assembly, CellPart, Fragments};
pub use super::rebase::RebaseOn;
use super::rebase::{self, Beside, Bolts, Done, Job, Live, OwnTick, Rebaser, Steps};
use super::server::SUBSTITUTE_TICKS;
use super::spots::{Framed, Spot};
use crate::codec::{
    Begun, CLIENT_RING, Check, ClientRing, CodecError, Form, FrameHeader, Held, Rebuilt,
};
use crate::handshake::{self, Credentials, Refusal};
use crate::link::{self, Link};
use crate::wire::{self, Class, Header, WireError, frame};
use crate::worker::{PendingSignal, Queued, Worker};
use crate::{NetTime, Peer};

/// The most ticks prediction runs past the newest authority snapshot.
pub const HORIZON: u64 = 50;
/// The same for a player who steers a vehicle (`Margins::driver_loss_frames`).
/// With a round trip of 250 ms and 8% of all packets lost, `HORIZON` leaves no
/// room for the larger margin.
pub const DRIVER_HORIZON: u64 = 62;
/// The most ticks one frame steps.
pub const MAX_CATCH_UP: u64 = sim::MAX_CATCH_UP as u64;
/// Packets remembered for their newest command (acks come back within
/// far fewer).
const SENT: usize = 1024;
/// Seat commands kept, by tick.
pub(crate) const SEAT_COMMANDS: usize = 256;
/// Own commands and predictions kept, by tick.
const OWN: usize = 128;
/// Snapshots an in-process client keeps (`Client::in_process`): its
/// host's frames come at once and in order, each against what it
/// confirmed a frame or two before, so a few frames' worth do, not a
/// network's `CLIENT_RING` (each holds a decoded snapshot).
const IN_PROCESS_RING: usize = 16;
/// How often a rewind starts while this seat's predicted body agrees with
/// the host's, µs (`ClientConfig::rebase_every_us`, the game's): one that
/// differs, or a body taken or lost, starts one with the next frame. A
/// rewind re-steps the whole lead, and the host sends a snapshot every
/// other tick; rewinding from each kept a core busy in a crowded module
/// (issue 229). What the host changes that this seat's body has not met
/// yet (a door a script opened) reaches the predicted world this much
/// later at most; whatever reaches the body differs at once.
pub const REBASE_EVERY_US: u64 = 32_000;
/// Mismatches and corrections logged in full (all are counted).
const LOGGED: usize = 64;
/// The most actions a client holds while the host has not heard that it
/// loaded (`Client::act`). Later ones are dropped.
const HELD_ACTIONS: usize = 256;

/// How long a client at least tries to join the server that it was sent to.
const MOVE_US: u64 = 10_000_000;

/// A client that so many servers sent on without a welcome from any of them
/// gives up.
const MOST_MOVES: u8 = 4;
/// The correction's deadzone (below which sub-0.5-unit jitter is ignored),
/// half-lives for small vs large knockbacks (µs), and the snap threshold
/// (units).
const DEADZONE_UNITS: f32 = 0.5;
const FAST_HALF_LIFE_US: f32 = 30_000.0;
const SLOW_HALF_LIFE_US: f32 = 65_000.0;
const LARGE_CORRECTION_UNITS: f32 = 16.0;
const SNAP_UNITS: f32 = 64.0;
/// Positions in snapshots are metres; the correction is in units.
const UNITS_PER_METRE: f32 = 1.0 / sim::motion::UNIT;

/// How a client runs.
#[derive(Debug, Clone)]
pub struct ClientConfig {
    pub link: link::Config,
    /// Keeps each rebuilt snapshot's epoch, tick and hash for
    /// `take_audit` (evidence).
    pub audit: bool,
    /// Keeps every authority snapshot rebuilt and every predicted one
    /// stepped (re-steps too) for `take_snapshots`: views that follow each
    /// tick.
    pub keep: bool,
    pub margins: Margins,
    /// How long after a timeout the client tries to join again with its
    /// seat's token (0: a timeout ends the session).
    pub rejoin_us: u64,
    /// Where rewinds run (`rebase`): in the caller, or on a thread beside
    /// the frames (the game).
    pub rebase_on: RebaseOn,
    /// The least time between rewinds while the predicted body agrees
    /// with the host's (`REBASE_EVERY_US`); 0 rewinds from every new
    /// snapshot.
    pub rebase_every_us: u64,
    /// The host's join password, proved in each handshake.
    pub key: Option<handshake::JoinKey>,
    /// A random secret from the caller that each rejoin's nonce is made
    /// under (keyed BLAKE3 over the last), so the nonces that travel do
    /// not tell the next one. All zeros (the default) in the probes.
    pub nonce_key: [u8; 32],
    /// Rebuilds each of the host's unreliable snapshot frames on the net
    /// rebuild thread, rather than as it comes. A solo host's own client does
    /// this, since its rebuilds only check the codec. The rebuild lands at
    /// the next frame, or earlier when something reads the snapshots the
    /// client keeps. It is counted and checked as a rebuild made at once.
    pub rebuild_beside: bool,
    /// Runtime rulebook used when building prediction and rebase worlds.
    pub rules: Arc<sim::RuleBook>,
    /// Client-only mod display IDs sent over the reliable stream after join
    /// so the host's lobby can display them without inflating `Connect`.
    /// [`Client::set_client_mods`] changes them.
    pub client_mod_names: Vec<String>,
    /// How long each handshake waits for the host before it gives up
    /// (`handshake::GIVE_UP_US` by default). A join by code waits longer.
    pub give_up_us: u64,
    /// The caller draws the cells. The host hears that a cell is loaded only
    /// after `Client::scene_ready`.
    pub cell_scenes: bool,
}

impl Default for ClientConfig {
    fn default() -> Self {
        Self {
            link: link::Config::default(),
            audit: false,
            keep: false,
            margins: Margins::default(),
            rejoin_us: 0,
            rebase_on: RebaseOn::default(),
            rebase_every_us: 0,
            key: None,
            nonce_key: [0; 32],
            rebuild_beside: false,
            rules: Arc::new(sim::RuleBook::defaults()),
            client_mod_names: Vec::new(),
            give_up_us: handshake::GIVE_UP_US,
            cell_scenes: false,
        }
    }
}

/// Snapshots since the last `take_snapshots`: the host's, rebuilt, and
/// this side's predictions, each in the order made (a rewind's re-steps
/// repeat ticks: the later one replaces the earlier). The predictions are
/// the ones `Frame::predicted` presents, shared: a rewind re-steps a tick
/// for each tick of the lead, and copying each to hand it on cost as much
/// as making it (issue 229).
///
/// With several active cells, `rebuilt` has the pictures of the cell with the
/// player's body when they are drawn. One of a tick that an earlier call
/// returned replaces that one. When the body is in another cell than before,
/// or the origin of its cell moved, everything is in another frame, and
/// `drop_earlier` is set. The last two ticks of each kind then come again.
#[derive(Debug, Clone, Default)]
pub struct Kept {
    pub rebuilt: Vec<Arc<Snapshot>>,
    pub predicted: Vec<Arc<Snapshot>>,
    /// What earlier calls returned is in another frame and has to be dropped.
    pub drop_earlier: bool,
    /// The way from the frame of the last call to this one, for places that the
    /// caller keeps, such as the camera's.
    pub moved: RigidXform,
}

/// What happened, for the caller.
#[allow(clippy::large_enum_variant)]
#[derive(Debug, Clone, PartialEq)]
pub enum ClientEvent {
    /// The host accepted the connection.
    Accepted {
        session: u64,
    },
    Welcome(Welcome),
    /// Build this level, then `provide_level`.
    NeedLevel(LevelRequest),
    /// The host is installing a module: plan it, then `provide_level`.
    Installing(InstallRequest),
    /// The install is committed here; `agreed` if its result is the
    /// host's, computed here or taken from the host's keyframe (else a
    /// keyframe follows).
    Installed {
        epoch: u16,
        agreed: bool,
    },
    /// Playing in `epoch` from here on.
    Loaded {
        epoch: u16,
    },
    /// The world steps again after `tick`.
    Resumed {
        tick: u64,
    },
    /// The host holds its world after `tick` (a movie, a break): prediction
    /// stops until `Resumed`.
    Held {
        tick: Option<u64>,
    },
    /// Prediction (re)started: the clocks run from their targets, and
    /// the first command is for the tick after `tick`.
    Playing {
        tick: u64,
    },
    /// The session timed out: joining again with the seat's token, until
    /// `until` (`ClientConfig::rejoin_us`). A welcome follows, or `Ended`.
    Rejoining {
        until: NetTime,
    },
    /// The player's character is on the server at `to` now: joining there
    /// with the seat's token, until `until`. A welcome follows, or `Ended`.
    Moved {
        to: SocketAddr,
        until: NetTime,
    },
    /// The session ended (refused, timed out, left, or the host quit).
    Ended(Refusal),
    /// What became of this player's action, or what a script said to it.
    Notice(String),
    /// The same from a server without words for it, for the player's game to put into words.
    Told(sim::notice::Notice),
    /// A screen a script opened for this player.
    Screen(sim::notice::Screen),
    /// A sound a script played, for this player to hear.
    Sound(sim::notice::Sound),
    /// A mine that went off, for this player to see and hear.
    Explosion(sim::notice::Explosion),
    /// A save the host made, whole (I30 P17): the bytes it sent, opaque
    /// here; the game keeps them among this player's saves.
    SaveCopy(Vec<u8>),
    /// The host's co-op lobby as it stands now, sent on every change, and
    /// this player's slot in it.
    LobbyState {
        slot: u8,
        lobby: Box<::session::lobby::Lobby>,
    },
    /// The host started the game: the welcome follows once its world is
    /// loaded.
    Starting,
    /// The host closed the lobby, with the reason a player reads.
    Closed(String),
    /// Batched discrete events emitted by sim mod hooks for one tick in one epoch.
    ModNotices {
        tick: u64,
        epoch: u16,
        notices: Vec<sim::notice::ModNotice>,
    },
    /// What the sensors of the craft in which this player's character sits have
    /// found. It counts until the next one, or until another epoch begins.
    Contacts(super::contacts::SeatContacts),
    /// Where the cell is in the galaxy. It is only told in the cell form. It
    /// counts for this cell until the next one.
    Place(sim::InGalaxy),
    /// The crafts without an inside at the ports that lead into the cell. It is only told in the
    /// cell form, and it counts for this cell until the next one for any cell.
    Ports(Vec<sim::CraftAtPort>),
    /// Structured digest and voice breakdown captured right before ending the
    /// session for a level mismatch, written to `coop-mismatch-<module>.txt`.
    LevelMismatch {
        module: String,
        report: String,
    },
    /// The player may need this cell: load it, then `Client::provide_cell`. It
    /// can come again for the same cell when only the urgency changes. It is
    /// urgent when a character waits for the cell.
    NeedCell {
        cell: CellId,
        place: CellPlace,
        urgent: bool,
    },
    /// The cell is not in the player's set any more, and is not needed.
    CellLeft {
        cell: CellId,
    },
    /// A screen, a sound, an explosion, a mod's notice or contacts in a cell that is not
    /// the one with this player's body.
    InCell {
        cell: CellId,
        event: Box<ClientEvent>,
    },
}

/// Why this seat's predicted avatar differed from the host's.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Cause {
    /// The host stepped a tick without this seat's own command (late or
    /// lost; it substituted).
    OwnMissed,
    /// The host's command for this seat differs from the one made here.
    OwnDiffers,
    /// Another seat did something other than repeat its last command.
    OtherSeat,
    /// Something only the host runs (creature minds, damage, spawns,
    /// transitions).
    Authority,
    /// A predicted-written `AllPeers` mod component row for this seat diverged
    /// from the host's authoritative value.
    ModComponent,
}

impl Cause {
    pub const ALL: [Cause; 5] = [
        Cause::OwnMissed,
        Cause::OwnDiffers,
        Cause::OtherSeat,
        Cause::Authority,
        Cause::ModComponent,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Cause::OwnMissed => "own command missed",
            Cause::OwnDiffers => "own command differs",
            Cause::OtherSeat => "another seat",
            Cause::Authority => "authority only",
            Cause::ModComponent => "mod component",
        }
    }
}

/// A predicted-versus-authority difference of this seat's avatar.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Mismatch {
    pub tick: u64,
    pub cause: Cause,
}

/// A correction of this seat's body.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Corrected {
    /// The tick of the host's snapshot that brought it.
    pub tick: u64,
    /// How far the body went from where it was predicted before, in metres.
    pub metres: f32,
}

/// A client's counts and measures.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ClientStats {
    /// Authority snapshots rebuilt and verified, and keyframes among them.
    pub rebuilt: u64,
    pub keyframes: u64,
    /// Frames rebuilt to another hash (a codec bug: must be 0).
    pub check_failures: u64,
    /// Frames whose baseline was not held, of another epoch, older than
    /// everything held, or malformed.
    pub no_baseline: u64,
    pub other_epoch: u64,
    pub stale: u64,
    pub malformed: u64,
    /// Ticks whose predicted bolts differ from the host's: creatures' (their
    /// minds and shots are the host's alone, so prediction lacks bolts they
    /// fired since the snapshot it started from), and players'.
    pub creature_bolt_ticks: u64,
    /// Creature bolts the host had and prediction did not, summed over
    /// those ticks.
    pub creature_bolts_unpredicted: u64,
    pub player_bolt_ticks: u64,
    /// Predicted avatars compared with the host's, and those that differed.
    pub compared: u64,
    pub mismatches: u64,
    pub by_cause: [u64; 5],
    pub mismatch_log: Vec<Mismatch>,
    /// Rewinds, ticks stepped again in them, the deepest.
    pub rewinds: u64,
    pub rewind_ticks: u64,
    pub rewind_max: u64,
    /// Rewinds made for a world since replaced (a hold, a resume, an
    /// install) and dropped, and rewinds whose snapshot did not restore.
    pub rewinds_dropped: u64,
    pub rewinds_failed: u64,
    /// Rewinds whose thread died with them (a panic in a step): the next
    /// are made in the caller.
    pub rewinds_lost: u64,
    /// Rewinds made while frames went on (landed by `land`), not waited
    /// for as the clocks started.
    pub rewinds_beside: u64,
    /// Rewinds that moved the drawn avatar, and those that snapped.
    pub corrections: u64,
    pub snapped: u64,
    pub correction_log: Vec<Corrected>,
    /// Remote time passed the newest snapshot (episodes), and the frames
    /// that showed the newest held instead of a blend.
    pub starvations: u64,
    pub starved_frames: u64,
    /// Commands made; ticks skipped by a clock jump; frames held at the
    /// horizon.
    pub commands: u64,
    pub skipped: u64,
    pub held: u64,
    /// Actions of this player's dropped because `CONTROL_QUEUE` messages
    /// waited for the link already.
    pub actions_dropped: u64,
    /// What the host reported of this seat's commands.
    pub host_late: u64,
    pub host_substituted: u64,
    /// Installs whose result was the host's, those of them that started
    /// from the host's keyframe, and those that differed.
    pub installs_agreed: u64,
    pub installs_sent: u64,
    pub installs_differed: u64,
    /// Mod component sections that failed their per-section BLAKE3 digest on
    /// a failed snapshot frame rebuild (Phase 2B.3).
    pub component_desyncs: Vec<ComponentDesync>,
    /// Mod notices dropped because their scene epoch did not match the current epoch.
    pub other_epoch_notices: u64,
}

/// One mod component section flagged during a client frame check failure.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ComponentDesync {
    pub mod_id: String,
    pub component_id: String,
    pub cell: Option<sim::CellId>,
    pub tick: u64,
}

/// Where the clocks stand, in ticks.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ClockView {
    /// The predicted tick ahead of the host's estimated tick.
    pub lead: f64,
    /// The predicted clock's distance from its target.
    pub lead_error: f64,
    /// Remote time behind the host's estimated tick: the view lag (a
    /// one-way trip and the remote delay `D`).
    pub delay: f64,
    pub delay_error: f64,
    /// p95 jitter, µs.
    pub jitter_us: i64,
    /// What the lead and the remote delay keep over the trip, µs: the
    /// target slack and `D`; the loss margin in frames, and the frame it
    /// counts (the longest recent).
    pub slack_us: i64,
    pub d_us: i64,
    pub loss_frames: i64,
    pub frame_us: i64,
}

/// What a client holds, to show memory stays bounded.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Memory {
    pub ring: usize,
    pub seat_commands: usize,
    pub reassembly: usize,
    pub own: usize,
    pub history: usize,
    /// The bytes of the host's messages that are not whole here, or not
    /// rebuilt.
    pub held_bytes: usize,
    /// The bytes of our messages that the host did not confirm.
    pub window_bytes: usize,
}

/// What a frame shows.
pub struct Frame<'a> {
    /// The last two predicted snapshots and the blend between them.
    pub predicted: &'a Presented,
    /// The two authority snapshots around remote time.
    pub remote: &'a Presented,
    /// The cell that `remote` is in, in a session with several active cells.
    pub cell: Option<CellId>,
    /// The other cells at remote time, in a session with several active cells.
    /// `remote` and these together have each entity once.
    pub cells: &'a [CellPicture],
    /// The open doorways out of `cell` at remote time, by rising number of their portals. The
    /// player looks through them into the other cells.
    pub doorways: &'a [Opening],
    /// The same for the doorways that are shut. The player does not look through them.
    pub shut_doorways: &'a [Opening],
    /// Added to this seat's avatar and the camera as drawn (units).
    pub correction: [f32; 3],
    /// Ticks this frame made commands for (stepped beside it).
    pub stepped: u64,
}

/// A snapshot that came over the reliable channel, not read yet.
struct Arrived<'a> {
    /// The epoch and tick of one that came in parts, in the cell form.
    cell: Option<(u16, u64)>,
    bytes: Cow<'a, [u8]>,
}

impl Arrived<'_> {
    fn read(&self) -> Result<Payload<'_>, WireError> {
        match self.cell {
            None => Payload::read(&self.bytes),
            Some((epoch, tick)) => Payload::read_cell(epoch, tick, &self.bytes),
        }
    }

    fn into_owned(self) -> Arrived<'static> {
        Arrived {
            cell: self.cell,
            bytes: Cow::Owned(self.bytes.into_owned()),
        }
    }
}

/// An install in progress here.
struct Install {
    /// The snapshot the host stopped at, rebuilt.
    before: Option<Snapshot>,
    announced: Option<(u16, sim::Announcement)>,
    level: Option<Level>,
    /// The host sends the result's keyframe, which this client starts from.
    sent: bool,
    /// The newest keyframe of the announced epoch, kept until the level is
    /// here.
    keyframe: Option<Arrived<'static>>,
    /// Whether the host had heard this client loaded the world the install
    /// leaves. That world goes on if the host abandons the install. A new
    /// level sent while the install runs (`Message::Level`) replaces that
    /// world, so it clears this too.
    told_loaded: bool,
}

/// Prediction and presentation, once loaded.
struct Play {
    /// The live world, home between frames' steps (`Beside`): away while
    /// it steps beside a frame, none once lost with a step thread.
    world: Option<Live>,
    /// The frame that everything is shown in: `predicted`, `remote`,
    /// `correction` and `Session::kept`. It is the one of the newest predicted
    /// snapshot shown (`Session::look_from`).
    view: Spot,
    /// The tick the live world stands at: `made` once its steps land.
    stepped: u64,
    /// Which world this is: a rewind or a step made for another (since
    /// replaced or held) is dropped (`rebase`).
    generation: u64,
    /// A rewind landed (`apply`), shown with the steps that bring its
    /// world to the tick made (`finish_rewind`).
    pending: Option<Pending>,
    /// The predicted clock (µs on the tick timeline) when the frame sent
    /// its steps beside, and when the frame whose steps landed did: what
    /// is shown is blended by the latter, so it trails the clock by a
    /// tick and a frame, evenly (`present`).
    sent_clock: i64,
    shown_clock: i64,
    /// The last tick commands were made for: the live world's once its
    /// steps land (`stepped`).
    made: u64,
    /// The authority tick the world was last restored from.
    authority: u64,
    /// The first tick this seat made a command for since it started: the
    /// host stepped those before without one, by design.
    first: u64,
    /// The clocks started since the last join or resume.
    started: bool,
    own_id: Option<SimId>,
    /// This seat's avatar steers a vehicle in the newest prediction.
    drives: bool,
    /// The tick at which the host last held its world. The host forgot every
    /// command up to it.
    held_at: Option<u64>,
    /// This seat's commands by tick, each with its view lag (ms).
    own: VecDeque<(u64, Command, u16)>,
    /// The predicted clock's offset when each command was made, by tick
    /// modulo 128 (for the host's slack reports).
    offsets: [(u64, i64); 128],
    /// This seat's avatar as predicted, by tick.
    history: VecDeque<OwnTick>,
    /// Mod IDs that export `kjk_move_tick` and declare `AllPeers` components.
    predicted_motion_mods: Arc<[String]>,
    /// Other seats' commands as last used by the host.
    others: TickInput,
    predicted: Presented,
    remote: Presented,
    /// The ticks of `remote`, and the version of its picture
    /// (`Session::draw`).
    remote_pair: (u64, u64, u64),
    starving: bool,
    correction: [f32; 3],
}

impl Play {
    /// `world` is the world of `snapshot`, whose places are in the frame
    /// `view`.
    fn new(world: SimWorld, snapshot: &Snapshot, view: Spot, seat: Seat) -> Play {
        let predicted_motion_mods: Arc<[String]> =
            Arc::from(world.hooks().predicted_motion_mod_ids());
        Play {
            world: Some(Live::alone(Box::new(world))),
            view,
            stepped: snapshot.tick,
            generation: next_generation(),
            pending: None,
            sent_clock: 0,
            shown_clock: 0,
            made: snapshot.tick,
            authority: snapshot.tick,
            first: u64::MAX,
            started: false,
            own_id: own_id(snapshot, seat),
            drives: false,
            held_at: None,
            own: VecDeque::new(),
            offsets: [(u64::MAX, 0); 128],
            history: VecDeque::new(),
            predicted_motion_mods,
            others: TickInput::default(),
            predicted: Presented::new(snapshot.clone()),
            remote: Presented::new(snapshot.clone()),
            remote_pair: (snapshot.tick, snapshot.tick, 0),
            starving: false,
            correction: [0.0; 3],
        }
    }

    fn own_entry(&self, tick: u64) -> Option<(Command, u16)> {
        let at = self.own.binary_search_by_key(&tick, |(at, ..)| *at).ok()?;
        let (_, command, lag) = self.own[at];
        Some((command, lag))
    }

    fn own_command(&self, tick: u64) -> Option<Command> {
        self.own_entry(tick).map(|(command, _)| command)
    }

    /// This seat's command as the host steps `tick`. A tick that the clock
    /// jumped over has no command. The host then repeats the last one for
    /// `SUBSTITUTE_TICKS`, and lets go of the keys after that. It never repeats
    /// a command from before a hold. Without the repeat, a vehicle at 60 m/s
    /// stood still here for the ticks of the jump, and was metres behind the
    /// host's.
    fn stepped_entry(&self, tick: u64) -> Option<(Command, u16)> {
        let next = self.own.partition_point(|(at, ..)| *at <= tick);
        let (made, command, lag) = self.own[next.checked_sub(1)?];
        let is_forgotten = self.held_at.is_some_and(|held| made <= held && held < tick);
        Some(
            if !is_forgotten && tick - made <= u64::from(SUBSTITUTE_TICKS) {
                (command, lag)
            } else {
                (command.idle(), 0)
            },
        )
    }

    /// A tick's input as predicted: this seat's command with the view lag
    /// it was made with (the host rewinds its shots by it), and the others'
    /// last.
    fn input(&self, seat: Seat, tick: u64) -> TickInput {
        rebase::tick_input(&self.others, seat, self.stepped_entry(tick))
    }

    /// The host holds its world at `held`: what this player sees until it
    /// goes on. What was predicted past it is forgotten, its commands too
    /// (the host dropped them, as for an install); prediction starts again
    /// from it at the resume.
    fn hold(&mut self, held: Snapshot) {
        let tick = held.tick;
        self.held_at = Some(tick);
        self.own.retain(|(at, ..)| *at <= tick);
        self.history.retain(|own| own.tick <= tick);
        self.made = self.made.min(tick);
        self.remote_pair = (tick, tick, 0);
        self.remote = Presented::new(held.clone());
        self.show(Arc::new(held));
    }

    /// Shows the host's snapshot until a new rewind lands. Everything that is
    /// predicted now is for another world and is dropped.
    fn show(&mut self, authority: Arc<Snapshot>) {
        self.generation = next_generation();
        self.pending = None;
        self.predicted = Presented::shared(authority);
    }
}

/// What came in of a cell's snapshots. A classic session has one cell, so it
/// has one of these.
struct Received {
    ring: ClientRing,
    /// Seat commands of rebuilt snapshots, by tick.
    seat_commands: VecDeque<(u64, TickInput)>,
    fragments: Fragments,
    /// The large snapshot coming in parts, by its epoch and tick.
    large: Assembly<(u16, u64)>,
    resync_asked: bool,
    /// Frames in a row that named a baseline not held.
    unbased: u32,
}

impl Received {
    fn new(ring: ClientRing) -> Received {
        Received {
            ring,
            seat_commands: VecDeque::new(),
            fragments: Fragments::default(),
            large: Assembly::default(),
            resync_asked: false,
            unbased: 0,
        }
    }
}

/// The connected session.
struct Session {
    link: Link,
    /// Reliable messages waiting for room in `link`'s window, the oldest
    /// first (`send_reliable`).
    control_queue: VecDeque<Vec<u8>>,
    rate: TickRate,
    rules: Arc<sim::RuleBook>,
    seat: Seat,
    epoch: u16,
    bases: Received,
    /// The cells of the player's set, once the host named one.
    cells: Option<Box<CellSet>>,
    /// The level this side's authority copy is in.
    level: Option<Level>,
    /// The level asked for, not yet provided.
    wanted: Option<LevelRequest>,
    install: Option<Install>,
    play: Option<Play>,
    /// The world steps (not stopped for an install).
    running: bool,
    /// True between `Message::Hold` and `Message::Resume` so clock resume preserves jitter spread.
    was_held: bool,
    clocks: Clocks,
    /// A snapshot newer than prediction's came.
    fresh: bool,
    /// Packet numbers and the newest command each carried.
    sent: Vec<(u16, u64)>,
    pending_newest: Option<u64>,
    last_commands_made: Option<u64>,
    last_idle_cmd: Option<Command>,
    idle_cmds: u32,
    /// What the player pressed in frames that made no command, and when they
    /// pressed the last key of these (`predict`). Only the bits of the buttons
    /// count. The next command has them.
    unmade: Option<(NetTime, Command)>,
    /// Every command up to this tick reached the host.
    acked_through: u64,
    /// Ticks the host reported missed.
    misses: VecDeque<u64>,
    /// What a sent commands frame confirmed (`Session::news`): the newest
    /// snapshot.
    confirmed_sent: Option<u64>,
    last_frame: Option<NetTime>,
    kept: Option<Kept>,
    /// The frame being rebuilt on a thread (`ClientConfig::rebuild_beside`).
    rebuilding: Option<Rebuilding>,
    /// The rewind under way (`rebase`), when the last one started, the
    /// newest authority tick compared with prediction, and whether it
    /// differed since.
    rebaser: Rebaser,
    /// The live world's new ticks, stepped beside the frames.
    beside: Beside,
    starting_rebase: bool,
    rebased_at: Option<NetTime>,
    observed: u64,
    differs: bool,
    /// The oldest predicted tick the caller still reads whole
    /// (`set_view_from`).
    view_from: u64,
    /// The probes asked the next rewind's and step's threads to die
    /// (`Client::kill_threads`).
    #[cfg(feature = "probes")]
    die: (bool, bool),
    stats: ClientStats,
    /// The host's save copy coming in (I30 P17). A reconnect makes a new
    /// session, so a copy cut by a drop is gone whole.
    copies: CopyAssembly,
    /// This client told the host it loaded the world of the current epoch
    /// (`Message::Loaded`), so the host takes its actions (`Client::act`).
    told_loaded: bool,
    /// Host operating system and processor architecture from `Welcome`.
    host_target: wire::PeerTarget,
}

enum State {
    Joining(Box<handshake::Client>),
    Connected(Box<Session>),
    /// What a session that ended had counted, if it got that far.
    Ended(Option<Box<Final>>),
}

/// An ended session's seat and counts.
struct Final {
    seat: Seat,
    stats: ClientStats,
    link: link::Stats,
}

/// The joining side (see the module docs).
pub struct Client {
    config: ClientConfig,
    server: Peer,
    /// What each handshake sends, and its nonce (the next attempt's is
    /// made from it).
    credentials: Credentials,
    nonce: u64,
    /// The seat's token: the last welcome's, or the one this client was
    /// made with.
    token: Option<u64>,
    /// While joining again: until when.
    rejoin: Option<NetTime>,
    /// How many servers sent this player on since the last welcome.
    moves: u8,
    state: State,
    events: VecDeque<ClientEvent>,
    audit: Vec<(u16, u64, SnapshotHash)>,
    cell_audit: Vec<CellAudit>,
    /// The last packets of a session this side left.
    goodbye: VecDeque<Vec<u8>>,
    /// The server runs in this process (`in_process`).
    in_process: bool,
    /// The host answered a handshake of this client at least once.
    heard: bool,
    /// Whether an install's `Loaded` is held back (`hold_loaded`), and the
    /// one held.
    hold_loaded: bool,
    withheld: Option<Vec<u8>>,
    /// This player's actions held until the host hears this client loaded
    /// the world they name (`act`), at most `HELD_ACTIONS`.
    unsent: Vec<sim::action::Action>,
}

impl Client {
    /// Starts joining `server` at `now`; `nonce` is random (from the
    /// caller). Fails if the credentials cannot be sent.
    pub fn connect(
        credentials: Credentials,
        server: Peer,
        nonce: u64,
        now: NetTime,
        config: ClientConfig,
    ) -> Result<Client, WireError> {
        let mut handshake =
            handshake::Client::new(now, server, nonce, credentials.clone(), config.key)?;
        handshake.give_up_after(config.give_up_us);
        Ok(Client {
            config,
            server,
            token: credentials.reconnect,
            state: State::Joining(Box::new(handshake)),
            credentials,
            nonce,
            rejoin: None,
            moves: 0,
            events: VecDeque::new(),
            audit: Vec::new(),
            cell_audit: Vec::new(),
            goodbye: VecDeque::new(),
            in_process: false,
            heard: false,
            hold_loaded: false,
            withheld: None,
            unsent: Vec::new(),
        })
    }

    /// Whether the host ever answered this client's handshake. A join that
    /// timed out without an answer never reached the host, or the host's
    /// answers never came back. One that timed out after an answer reached
    /// it.
    pub fn heard_host(&self) -> bool {
        self.heard
    }

    /// The next thing that happened.
    pub fn poll_event(&mut self) -> Option<ClientEvent> {
        self.land_rebuild(false);
        self.events.pop_front()
    }

    /// Rebuilt snapshots' epoch, tick and hash since the last call (with
    /// `ClientConfig::audit`).
    pub fn take_audit(&mut self) -> Vec<(u16, u64, SnapshotHash)> {
        self.land_rebuild(true);
        std::mem::take(&mut self.audit)
    }

    fn session(&self) -> Option<&Session> {
        match &self.state {
            State::Connected(session) => Some(session),
            _ => None,
        }
    }

    fn session_mut(&mut self) -> Option<&mut Session> {
        match &mut self.state {
            State::Connected(session) => Some(session),
            _ => None,
        }
    }

    fn finished(&self) -> Option<&Final> {
        match &self.state {
            State::Ended(last) => last.as_deref(),
            _ => None,
        }
    }

    /// The seat, once welcomed.
    pub fn seat(&self) -> Option<Seat> {
        match self.finished() {
            Some(last) => Some(last.seat),
            None => self.session().map(|session| session.seat),
        }
    }

    /// The host moved this player to `seat` (`ServerEvent::Moved`). Only
    /// the host's own player, in the host's process, is ever moved, and its
    /// game tells it directly: no message carries it.
    pub fn reseat(&mut self, seat: Seat) {
        if let State::Connected(session) = &mut self.state {
            session.seat = seat;
        }
    }

    /// Whether the session ended.
    pub fn ended(&self) -> bool {
        matches!(self.state, State::Ended(_))
    }

    /// The epoch of the world that this side has. Every install begins a new one,
    /// and so does a save that the host loads.
    pub fn epoch(&self) -> Option<u16> {
        self.session().map(|session| session.epoch)
    }

    /// The tick the next command will be for, while playing.
    pub fn next_tick(&self) -> Option<u64> {
        let play = self.session()?.play.as_ref()?;
        Some(play.made + 1)
    }

    /// The link's measures (at the end, once ended).
    pub fn link_stats(&self) -> Option<link::Stats> {
        match self.finished() {
            Some(last) => Some(last.link),
            None => self.session().map(|session| session.link.stats()),
        }
    }

    /// The counts so far (at the end, once ended).
    pub fn stats(&self) -> ClientStats {
        match (self.finished(), self.session()) {
            (Some(last), _) => last.stats.clone(),
            (None, Some(session)) => session.stats.clone(),
            (None, None) => ClientStats::default(),
        }
    }

    /// What is in `ClientStats::correction_log`, which is empty afterwards and
    /// logs again.
    pub fn take_corrections(&mut self) -> Vec<Corrected> {
        (self.session_mut()).map_or_else(Vec::new, |session| {
            std::mem::take(&mut session.stats.correction_log)
        })
    }

    /// Flips the last byte of the newest confirmed snapshot's `mod_components`
    /// blob in place (for desync attribution probes/tests). Returns `true` if
    /// the newest snapshot had non-empty mod component bytes to mutate.
    #[doc(hidden)]
    pub fn corrupt_newest_mod_components(&mut self) -> bool {
        let Some(session) = self.session_mut() else {
            return false;
        };
        let Some(rebuilt) = session.bases.ring.newest_mut() else {
            return false;
        };
        if rebuilt.parts.mod_components.len() <= 2 {
            return false;
        }
        let mut bytes = rebuilt.parts.mod_components.to_vec();
        if let Some(last) = bytes.last_mut() {
            *last ^= 0xFF;
        }
        let mut parts = (*rebuilt.parts).clone();
        parts.mod_components = Arc::from(bytes);
        rebuilt.parts = Arc::new(parts);
        true
    }

    /// Where the clocks stand, once they run.
    pub fn clock(&self) -> Option<ClockView> {
        let session = self.session()?;
        let play = session.play.as_ref()?;
        if !play.started || !session.running {
            return None;
        }
        let clocks = &session.clocks;
        let tick = clocks.tick_us() as f64;
        let host = clocks.host_offset()?;
        Some(ClockView {
            lead: (clocks.predicted - host) as f64 / tick,
            lead_error: clocks.predicted_error()? as f64 / tick,
            delay: (host - clocks.remote) as f64 / tick,
            delay_error: clocks.remote_error()? as f64 / tick,
            jitter_us: clocks.delays.jitter(),
            slack_us: clocks.target_slack(),
            d_us: clocks.target_delay(),
            loss_frames: clocks.margin,
            frame_us: clocks.frame_us,
        })
    }

    /// The ticks whose seat commands it keeps, in the order it keeps them.
    #[cfg(feature = "probes")]
    pub fn seat_command_ticks(&self) -> Vec<u64> {
        self.session().map_or_else(Vec::new, |session| {
            (session.bases.seat_commands.iter())
                .map(|(tick, _)| *tick)
                .collect()
        })
    }

    /// What it holds.
    pub fn memory(&self) -> Memory {
        let Some(session) = self.session() else {
            return Memory::default();
        };
        let play = session.play.as_ref();
        let cells = session.cells.as_ref().map(|set| set.memory());
        let cells = cells.unwrap_or(Memory::default());
        Memory {
            ring: session.bases.ring.len() + cells.ring,
            seat_commands: session.bases.seat_commands.len() + cells.seat_commands,
            reassembly: session.bases.fragments.len() + cells.reassembly,
            own: play.map_or(0, |play| play.own.len()),
            history: play.map_or(0, |play| play.history.len()),
            held_bytes: session.link.held_bytes() + cells.held_bytes,
            window_bytes: session.link.window_bytes(),
        }
    }

    /// The newest predicted snapshot, while playing.
    pub fn predicted(&self) -> Option<&Snapshot> {
        let play = self.session()?.play.as_ref()?;
        Some(play.predicted.current())
    }

    /// The newest authority snapshot rebuilt.
    pub fn authority(&self) -> Option<&Snapshot> {
        self.session()?.authority().map(|snapshot| &**snapshot)
    }

    /// The newest authority snapshot handle rebuilt.
    pub fn authority_arc(&self) -> Option<Arc<Snapshot>> {
        self.session()?.authority().cloned()
    }

    fn end(&mut self, why: Refusal) {
        self.land_rebuild(true);
        let last = match &self.state {
            State::Ended(_) => return,
            State::Joining(_) => None,
            State::Connected(session) => Some(Box::new(Final {
                seat: session.seat,
                stats: session.stats.clone(),
                link: session.link.stats(),
            })),
        };
        self.state = State::Ended(last);
        self.rejoin = None;
        self.unsent.clear();
        self.withheld = None;
        self.events.push_back(ClientEvent::Ended(why));
    }

    /// The session timed out, or a rejoin's handshake ended in a way worth
    /// trying again: the next handshake with the seat's token while
    /// `rejoin_us` allows (the first one raises `ClientEvent::Rejoining`),
    /// else the end. `pause` holds its first request `RETRY_US`.
    fn rejoin_attempt(&mut self, now: NetTime, pause: bool) {
        let until = match self.rejoin {
            Some(until) => until,
            None if self.config.rejoin_us > 0 && self.token.is_some() => {
                now.plus(self.config.rejoin_us)
            }
            None => return self.end(Refusal::Timeout),
        };
        if now >= until {
            return self.end(Refusal::Timeout);
        }
        // The actions and any withheld `Loaded` for the timed-out session go
        // with it so an old epoch never reaches the new session.
        self.unsent.clear();
        self.withheld = None;
        self.nonce = next_nonce(&self.config.nonce_key, self.nonce);
        let credentials = Credentials {
            reconnect: self.token,
            ..self.credentials.clone()
        };
        match handshake::Client::new(now, self.server, self.nonce, credentials, self.config.key) {
            Ok(mut handshake) => {
                // A rejoin attempt never waits past the end of the rejoin
                // time, even with the longer wait of a join by code.
                handshake.give_up_after(self.config.give_up_us.min(until.since(now)));
                if pause {
                    handshake.pause(now);
                }
                self.state = State::Joining(Box::new(handshake));
                if self.rejoin.is_none() {
                    self.events.push_back(ClientEvent::Rejoining { until });
                }
                self.rejoin = Some(until);
            }
            Err(_) => self.end(Refusal::Timeout),
        }
    }

    /// A handshake's refusal while joining again: one that gave up tries
    /// once more at once; one the host refused because the seat's old
    /// connection is still heard (`Refusal::InUse`: it may not have gone
    /// quiet yet) tries again after a pause. Any other ends the session.
    fn refused(&mut self, now: NetTime, refusal: Refusal) {
        match refusal {
            Refusal::Timeout if self.rejoin.is_some() => self.rejoin_attempt(now, false),
            Refusal::InUse if self.rejoin.is_some() => self.rejoin_attempt(now, true),
            Refusal::Moved { to } => self.go_to(now, to),
            refusal => self.end(refusal),
        }
    }

    /// The host sent this player to the server at `to`: joins there with the
    /// seat's token. Servers that send a player round in a circle, or a
    /// client without a token, end the session.
    fn go_to(&mut self, now: NetTime, to: SocketAddr) {
        self.land_rebuild(true);
        if self.token.is_none() || self.in_process || self.moves >= MOST_MOVES {
            return self.end(Refusal::Moved { to });
        }
        self.moves += 1;
        self.server = Peer::Addr(to);
        self.heard = false;
        // What the old server was still to hear means nothing to the new one.
        self.goodbye.clear();
        let until = now.plus(self.config.rejoin_us.max(MOVE_US));
        self.rejoin = Some(until);
        self.events.push_back(ClientEvent::Moved { to, until });
        self.rejoin_attempt(now, false);
    }

    /// The server that this client joins or plays on. It changes when the host
    /// sends the player to another one (`ClientEvent::Moved`).
    pub fn server(&self) -> Peer {
        self.server
    }

    // -----------------------------------------------------------------
    // Receiving.

    /// Takes a datagram from `from` that arrived at `now`.
    pub fn receive(&mut self, now: NetTime, from: Peer, bytes: &[u8]) {
        if from != self.server {
            return;
        }
        match &mut self.state {
            State::Ended(_) => {}
            State::Joining(handshake) => {
                if wire::classify(bytes) != Class::Handshake {
                    return;
                }
                handshake.receive(now, from, bytes);
                let rtt = handshake.rtt();
                self.heard |= rtt.is_some();
                match handshake.outcome().cloned() {
                    Some(Ok(session)) => self.accepted(now, session, rtt),
                    Some(Err(refusal)) => self.refused(now, refusal),
                    None => {}
                }
            }
            State::Connected(_) => self.take_packet(now, bytes),
        }
    }

    /// The server runs in this process (the host's own player): joining it
    /// never gives up (`handshake::Client::in_process`), the link to it
    /// never times out (`Link::set_in_process`), now or once joined, and a
    /// session joined after keeps fewer snapshots (`IN_PROCESS_RING`).
    pub fn in_process(&mut self) {
        self.in_process = true;
        match &mut self.state {
            State::Connected(session) => session.link.set_in_process(),
            State::Joining(handshake) => handshake.in_process(),
            State::Ended(_) => {}
        }
    }

    fn ring_size(&self) -> usize {
        if self.in_process {
            IN_PROCESS_RING
        } else {
            CLIENT_RING
        }
    }

    fn accepted(&mut self, now: NetTime, session: u64, rtt: Option<u64>) {
        let rate = TickRate::default();
        let mut clocks = Clocks::new(rate, 2, self.config.margins);
        let rtt = rtt.map_or(0, |rtt| rtt as i64);
        clocks.rtt_us = rtt;
        clocks.rtt_min_us = rtt;
        let mut link = Link::with_config(session, now, self.config.link);
        let mut control_queue = VecDeque::new();
        if self.in_process {
            link.set_in_process();
        }
        if !self.config.client_mod_names.is_empty() {
            let mods = Message::ClientMods(self.config.client_mod_names.clone());
            send_reliable(&mut link, &mut control_queue, mods.to_bytes());
        }
        self.rejoin = None;
        self.withheld = None;
        self.state = State::Connected(Box::new(Session {
            link,
            control_queue,
            rate,
            rules: Arc::clone(&self.config.rules),
            seat: Seat(0),
            epoch: 0,
            bases: Received::new(ClientRing::new(0, self.ring_size())),
            cells: None,
            level: None,
            wanted: None,
            install: None,
            play: None,
            running: true,
            was_held: false,
            clocks,
            fresh: false,
            sent: vec![(u16::MAX, 0); SENT],
            pending_newest: None,
            last_commands_made: None,
            last_idle_cmd: None,
            idle_cmds: 0,
            unmade: None,
            acked_through: 0,
            misses: VecDeque::new(),
            confirmed_sent: None,
            last_frame: None,
            kept: self.config.keep.then(Kept::default),
            rebuilding: None,
            rebaser: Rebaser::new(self.config.rebase_on),
            beside: Beside::new(self.config.rebase_on),
            starting_rebase: false,
            rebased_at: None,
            observed: 0,
            differs: false,
            view_from: 0,
            #[cfg(feature = "probes")]
            die: (false, false),
            stats: ClientStats::default(),
            copies: CopyAssembly::default(),
            told_loaded: false,
            host_target: wire::PeerTarget::default(),
        }));
        self.events.push_back(ClientEvent::Accepted { session });
    }

    fn take_packet(&mut self, now: NetTime, bytes: &[u8]) {
        let State::Connected(session) = &mut self.state else {
            return;
        };
        let Ok(received) = session.link.receive(now, bytes) else {
            return;
        };
        let frames: Vec<wire::Frame<'_>> = received.frames().collect();
        let messages: Vec<Vec<u8>> = session.link.take_messages().collect();
        for seq in session.link.take_acked() {
            let (sent, newest) = session.sent[usize::from(seq) % SENT];
            if sent == seq {
                session.acked_through = session.acked_through.max(newest);
            }
        }
        let mut disconnect = None;
        let mut cells = Vec::new();
        for frame in frames {
            match frame.kind {
                frame::SNAPSHOT => self.take_fragment(now, frame.payload),
                frame::CELLS => cells.push(frame.payload),
                frame::CLOCK => self.take_report(now, frame.payload),
                frame::DISCONNECT => {
                    disconnect = Some(
                        Refusal::decode(&mut wire::Reader::new(frame.payload))
                            .unwrap_or(Refusal::HostQuit),
                    );
                    break;
                }
                _ => {}
            }
        }
        // The reliable messages that came with a disconnect are read first:
        // the lobby's Closed message comes in the same packet.
        if let Some(why) = disconnect {
            for message in messages {
                if let Ok(Message::Closed(reason)) = Message::decode(&message) {
                    self.events.push_back(ClientEvent::Closed(reason));
                }
            }
            match why {
                Refusal::Moved { to } => self.go_to(now, to),
                why => self.end(why),
            }
            return;
        }
        for message in messages {
            match Message::decode(&message) {
                Ok(message) => self.take_message(now, message),
                Err(_) => {
                    self.end(Refusal::Kicked("the host sent a malformed message".into()));
                    return;
                }
            }
        }
        // A message can say what the datagram beside it is about.
        self.take_cell_datagrams(now, &cells);
        self.work_cells(now);
    }

    fn take_fragment(&mut self, now: NetTime, payload: &[u8]) {
        let State::Connected(session) = &mut self.state else {
            return;
        };
        let Ok(fragment) = Fragment::decode(payload) else {
            session.stats.malformed += 1;
            return;
        };
        if fragment.count == 1 {
            self.take_payload(now, Payload::read(fragment.bytes), false, true);
            return;
        }
        let rebuilding =
            (session.rebuilding.as_ref()).map(|rebuilding| rebuilding.after.header.tick);
        let newest = session.bases.ring.newest().map(|newest| newest.tick);
        if newest
            .max(rebuilding)
            .is_some_and(|newest| newest >= fragment.tick)
        {
            return;
        }
        let Fragment {
            tick,
            index,
            count,
            bytes,
        } = fragment;
        match session.bases.fragments.take(tick, index, count, bytes) {
            Ok(Some(whole)) => {
                self.take_payload(now, Payload::read(&whole), false, true);
            }
            Ok(None) => {}
            Err(_) => session.stats.malformed += 1,
        }
    }

    /// Takes a snapshot that came over the reliable channel. A keyframe of
    /// the epoch an install announced waits there for the level
    /// (`try_commit`).
    fn take_snapshot(&mut self, now: NetTime, arrived: Arrived<'_>) {
        let State::Connected(session) = &mut self.state else {
            return;
        };
        let payload = arrived.read();
        if let Some(install) = &mut session.install
            && let Some((epoch, _)) = &install.announced
            && let Ok(payload) = &payload
            && payload.header.epoch == *epoch
            && payload.header.baseline.is_none()
        {
            install.keyframe = Some(arrived.into_owned());
            self.land_rebuild(true);
            self.try_commit(now);
        } else if self.take_payload(now, payload, true, true).is_some() {
            self.try_start(now);
        }
    }

    /// Rebuilds a snapshot payload, and returns its tick when rebuilt
    /// immediately (`None` while building asynchronously on a thread).
    fn take_payload(
        &mut self,
        now: NetTime,
        payload: Result<Payload<'_>, WireError>,
        reliable: bool,
        allow_beside: bool,
    ) -> Option<u64> {
        self.land_rebuild(false);
        let State::Connected(session) = &mut self.state else {
            return None;
        };
        if session.rebuilding.is_some() {
            if !reliable && self.config.rebuild_beside {
                return None;
            }
            self.land_rebuild(true);
        }
        let State::Connected(session) = &mut self.state else {
            return None;
        };
        let past_classic = session.is_past_classic();
        let stats = &mut session.stats;
        let Some(payload) = (payload.ok()).filter(|payload| payload.header.tick <= MAX_TICK) else {
            stats.malformed += 1;
            return None;
        };
        let header = payload.header;
        if header.epoch != session.bases.ring.epoch() || past_classic {
            stats.other_epoch += 1;
            return None;
        }
        if session.bases.ring.holds(&header) {
            return Some(header.tick);
        }
        let empty = TickInput::default();
        let base = match header.baseline {
            None => &empty,
            Some(tick) => match seat_commands_at(&session.bases.seat_commands, tick) {
                Some(base) => base,
                None => {
                    stats.no_baseline += 1;
                    lost_baseline(session, tick);
                    return None;
                }
            },
        };
        let Ok(commands) = payload.read_seats(base) else {
            stats.malformed += 1;
            return None;
        };
        let after = AfterRebuild {
            now,
            header,
            commands,
            since_us: payload.since_us,
            every: payload.every,
            reliable,
            newest: session.bases.ring.newest().map(|newest| newest.tick),
        };
        if allow_beside && self.config.rebuild_beside {
            match session.bases.ring.begin(header, payload.packed) {
                Ok(Begun::New { base, .. }) => {
                    let frame = Packed {
                        header,
                        form: payload.form,
                        delta: payload.packed.into(),
                        base,
                    };
                    let given = frame.clone();
                    if let Some(thread) = REBUILDS.run(move || given.rebuild()) {
                        session.rebuilding = Some(Rebuilding {
                            thread,
                            frame,
                            after,
                        });
                        return None;
                    }
                }
                Ok(Begun::Held(_)) => {}
                Err(error) => {
                    rebuild_failed(session, error);
                    return None;
                }
            }
        }
        match (session.bases.ring).receive_read(header, payload.form, payload.packed) {
            Ok(rebuilt) => counted(
                &mut session.stats,
                &mut session.kept,
                self.config.audit.then_some(&mut self.audit),
                &header,
                rebuilt,
            ),
            Err(error) => {
                rebuild_failed(session, error);
                return None;
            }
        }
        Some(take_rebuilt(session, after))
    }

    /// Lands the frame being rebuilt on a thread
    /// (`ClientConfig::rebuild_beside`), if there is one. With `wait`, it
    /// waits for the thread. Without it, it lands the frame only if the
    /// thread has finished. The frame is kept, counted and checked as
    /// `take_payload` would have done at once. If the thread died, the
    /// caller rebuilds the frame itself.
    fn land_rebuild(&mut self, wait: bool) {
        let State::Connected(session) = &mut self.state else {
            return;
        };
        let Some(rebuilding) = session
            .rebuilding
            .take_if(|rebuilding| wait || rebuilding.thread.is_finished())
        else {
            return;
        };
        let Rebuilding {
            thread,
            frame,
            after,
        } = rebuilding;
        let result = thread.wait().unwrap_or_else(|| frame.rebuild());
        match result.and_then(|rebuilt| session.bases.ring.keep(rebuilt)) {
            Ok(rebuilt) => counted(
                &mut session.stats,
                &mut session.kept,
                self.config.audit.then_some(&mut self.audit),
                &after.header,
                rebuilt,
            ),
            Err(error) => {
                rebuild_failed(session, error);
                return;
            }
        }
        let now = after.now;
        let reliable = after.reliable;
        take_rebuilt(session, after);
        if reliable && session.play.is_none() {
            self.try_start(now);
        }
    }

    /// Waits for a frame still being rebuilt on a thread
    /// (`ClientConfig::rebuild_beside`), so that the counts (`stats`)
    /// include it.
    pub fn settle(&mut self) {
        self.land_rebuild(true);
    }

    fn take_report(&mut self, now: NetTime, payload: &[u8]) {
        let State::Connected(session) = &mut self.state else {
            return;
        };
        let Ok(report) = ClockReport::decode(payload) else {
            session.stats.malformed += 1;
            return;
        };
        session.stats.host_late += u64::from(report.late);
        session.stats.host_substituted += u64::from(report.substituted);
        if let Some(miss) = report.miss {
            // Only a command this side made: a tick it skipped after a long
            // frame (or a clock jump) had none to lose.
            if session.play.as_ref().is_some_and(|play| {
                play.started && miss >= play.first && play.offsets[(miss % 128) as usize].0 == miss
            }) {
                session.clocks.missed(now);
            }
            session.misses.push_back(miss);
            while session.misses.len() > 64 {
                session.misses.pop_front();
            }
        }
        // Only commands made since the clocks last started: an older one's
        // offset is on the timeline before an install.
        if let (Some((tick, slack)), Some(play)) = (report.least, &session.play)
            && play.started
            && tick >= play.first
        {
            let (made, offset) = play.offsets[(tick % 128) as usize];
            if made == tick {
                session.clocks.report(offset, slack);
            }
        }
    }

    fn take_message(&mut self, now: NetTime, message: Message<'_>) {
        // These messages only tell the player something, or rebuild on
        // their own thread. Every other message may read or replace the
        // snapshots the client keeps.
        let needs_settled_ring = !matches!(
            message,
            Message::Snapshot(_)
                | Message::CellSnapshot(_)
                | Message::Notice(_)
                | Message::Told(_)
                | Message::Screen(_)
                | Message::Sound(_)
                | Message::Explosion(_)
                | Message::ModNotices { .. }
                | Message::SeatContacts(_)
                | Message::SeatPlace(_)
                | Message::SeatPorts(_)
                | Message::CellNotice(_)
                | Message::CellPrepare(_)
                | Message::CellDeactivate(_)
                | Message::SaveCopy(_)
                | Message::Lobby { .. }
                | Message::Start
                | Message::Closed(_)
        );
        if needs_settled_ring {
            self.land_rebuild(true);
        }
        let State::Connected(session) = &mut self.state else {
            return;
        };
        match message {
            Message::Welcome(welcome) => {
                session.seat = welcome.seat;
                session.host_target = welcome.host_target;
                self.token = Some(welcome.token);
                self.moves = 0;
                session.rate = TickRate::new(welcome.hz).unwrap_or(TickRate::default());
                session.epoch = welcome.epoch;
                session.bases.ring = ClientRing::new(welcome.epoch, session.bases.ring.capacity());
                let (rtt, rtt_min) = (session.clocks.rtt_us, session.clocks.rtt_min_us);
                session.clocks = Clocks::new(session.rate, welcome.every, self.config.margins);
                session.clocks.rtt_us = rtt;
                session.clocks.rtt_min_us = rtt_min;
                drop_stale_mod_notices(&mut self.events, &mut session.stats, welcome.epoch);
                self.events.push_back(ClientEvent::Welcome(welcome));
            }
            Message::Level(request) => {
                session.end_cell_form();
                session.wanted = Some(request.clone());
                session.play = None;
                session.told_loaded = false;
                if let Some(install) = &mut session.install {
                    install.told_loaded = false;
                }
                session.last_idle_cmd = None;
                session.idle_cmds = 0;
                self.events.push_back(ClientEvent::NeedLevel(request));
            }
            Message::Snapshot(payload) => {
                let bytes = payload.into();
                self.take_snapshot(now, Arrived { cell: None, bytes });
            }
            Message::CellSnapshot(part) if session.take_cell_part(&part) => {}
            Message::CellSnapshot(CellPart {
                cell,
                epoch,
                tick,
                part,
            }) => {
                if cell != 0 {
                    session.stats.malformed += 1;
                } else if let Some(bytes) = session.bases.large.take((epoch, tick), &part) {
                    let cell = Some((epoch, tick));
                    let bytes = bytes.into();
                    self.take_snapshot(now, Arrived { cell, bytes });
                }
            }
            Message::Installing { request, payload } => {
                // An empty payload: the host has nothing this client could
                // build the snapshot on, and sends the result's keyframe.
                let tick = (!payload.is_empty())
                    .then(|| self.take_payload(now, Payload::read(payload), true, false))
                    .flatten();
                let State::Connected(session) = &mut self.state else {
                    return;
                };
                let before = tick
                    .and_then(|tick| session.bases.ring.get(tick))
                    .map(|rebuilt| (*rebuilt.snapshot).clone());
                session.running = false;
                session.was_held = false;
                session.starting_rebase = false;
                // An install that starts before the last one ended finds
                // `told_loaded` already cleared, so it keeps the last one's.
                let told_loaded = session.told_loaded
                    || session
                        .install
                        .as_ref()
                        .is_some_and(|prev| prev.told_loaded);
                session.install = Some(Install {
                    before,
                    announced: None,
                    level: None,
                    sent: false,
                    keyframe: None,
                    told_loaded,
                });
                // The actions held name the world this install leaves.
                session.told_loaded = false;
                session.last_idle_cmd = None;
                session.idle_cmds = 0;
                self.unsent.clear();
                self.events.push_back(ClientEvent::Installing(request));
            }
            Message::Hold { payload }
                if read_cells_hold(payload).is_ok_and(|tick| !session.believes(tick)) =>
            {
                self.end(Refusal::Kicked("the host sent a malformed message".into()));
            }
            Message::Hold { payload } => {
                // A classic hold can come after the switch to the cell form.
                let in_cells = (session.cells().and(read_cells_hold(payload).ok()))
                    .filter(|tick| session.hold_cells(*tick));
                let tick = in_cells
                    .or_else(|| self.take_payload(now, Payload::read(payload), true, false));
                let State::Connected(session) = &mut self.state else {
                    return;
                };
                session.running = false;
                session.was_held = true;
                session.starting_rebase = false;
                session.last_idle_cmd = None;
                session.idle_cmds = 0;
                let held = tick
                    .and_then(|tick| session.bases.ring.get(tick))
                    .map(|rebuilt| (*rebuilt.snapshot).clone());
                let needs_start = session.play.is_none();
                if let (Some(held), Some(play)) = (held, session.play.as_mut()) {
                    play.hold(held);
                }
                if needs_start && tick.is_some() {
                    self.try_start(now);
                }
                if matches!(self.state, State::Connected(_)) {
                    self.events.push_back(ClientEvent::Held { tick });
                }
            }
            Message::Installed {
                epoch,
                keyframe,
                announcement,
            } => {
                session.end_cell_form();
                match &mut session.install {
                    Some(install) => {
                        install.announced = Some((epoch, announcement));
                        install.sent = keyframe;
                        drop_stale_mod_notices(&mut self.events, &mut session.stats, epoch);
                    }
                    // Joined while the host was installing: nothing to
                    // commit; the level and a keyframe follow the resume.
                    None => {
                        session.epoch = epoch;
                        session.bases.ring.begin_epoch(epoch, None);
                        session.bases.seat_commands.clear();
                        session.play = None;
                        session.told_loaded = false;
                        self.unsent.clear();
                        drop_stale_mod_notices(&mut self.events, &mut session.stats, epoch);
                    }
                }
                self.try_commit(now);
            }
            Message::Resume { tick } if !session.believes(tick) => {
                self.end(Refusal::Kicked("the host sent a malformed message".into()));
            }
            Message::Resume { tick } => {
                session.resume_cells(tick);
                // Resumed with no announcement: the host abandoned it.
                if let Some(install) = session
                    .install
                    .take_if(|install| install.announced.is_none())
                {
                    session.told_loaded |= install.told_loaded;
                }
                session.running = true;
                session.starting_rebase = false;
                if std::mem::take(&mut session.was_held) {
                    session.clocks.resume(now, tick);
                } else {
                    session.clocks.restart();
                }
                if let Some(play) = &mut session.play {
                    play.started = false;
                    play.generation = next_generation();
                    play.pending = None;
                }
                self.events.push_back(ClientEvent::Resumed { tick });
            }

            Message::Notice(text) => self.events.push_back(ClientEvent::Notice(text)),
            Message::Told(notice) => self.events.push_back(ClientEvent::Told(notice)),
            Message::Screen(screen) => self.events.push_back(ClientEvent::Screen(screen)),
            Message::Sound(sound) => self.events.push_back(ClientEvent::Sound(sound)),
            Message::Explosion(explosion) => {
                self.events.push_back(ClientEvent::Explosion(explosion))
            }
            Message::ModNotices {
                tick,
                epoch,
                notices,
            } => {
                if epoch != session.told_epoch() {
                    session.stats.other_epoch_notices += notices.len() as u64;
                } else if !notices.is_empty() {
                    self.events.push_back(ClientEvent::ModNotices {
                        tick,
                        epoch,
                        notices,
                    });
                }
            }
            Message::SeatContacts(contacts) => {
                if contacts.epoch == session.told_epoch() {
                    self.events.push_back(ClientEvent::Contacts(contacts));
                }
            }
            // Only the cell form has places and ports, and there they come in message 32.
            Message::SeatPlace(_) | Message::SeatPorts(_) => {}
            Message::SaveCopy(part) => {
                if let Some(copy) = session.copies.take(&part) {
                    self.events.push_back(ClientEvent::SaveCopy(copy));
                }
            }
            Message::Lobby { slot, lobby } => self
                .events
                .push_back(ClientEvent::LobbyState { slot, lobby }),
            Message::Start => self.events.push_back(ClientEvent::Starting),
            Message::Closed(reason) => self.events.push_back(ClientEvent::Closed(reason)),
            Message::CellPrepare(_)
            | Message::CellActivate(_)
            | Message::CellDeactivate(_)
            | Message::CellNotice(_) => self.take_cell_message(now, message),
            Message::Loaded { .. }
            | Message::Resync
            | Message::Action(_)
            | Message::CellLoaded(_)
            | Message::CellAction(_)
            | Message::Choose { .. }
            | Message::Ready(_)
            | Message::ClientMods(_) => {}
        }
    }

    /// Asks the host's lobby for `pick`, the story's character or a
    /// companion. `swap` says the player asked to swap characters with the
    /// player who has it.
    pub fn choose(&mut self, pick: ::session::lobby::Pick, swap: bool) {
        self.send_lobby(&Message::Choose { pick, swap });
    }

    /// Sets this player's Ready mark in the host's lobby.
    pub fn ready(&mut self, on: bool) {
        self.send_lobby(&Message::Ready(on));
    }

    /// Tells the host's lobby which client-only mods this player has in the
    /// session that the lobby is set to. It sends nothing when the lobby
    /// already knows them.
    pub fn set_client_mods(&mut self, mods: &[String]) {
        if self.config.client_mod_names == mods {
            return;
        }
        self.config.client_mod_names = mods.to_vec();
        self.send_lobby(&Message::ClientMods(mods.to_vec()));
    }

    fn send_lobby(&mut self, message: &Message<'_>) {
        if let State::Connected(session) = &mut self.state {
            session.send(message);
        }
    }

    // -----------------------------------------------------------------
    // Levels, joining and installing.

    /// Hands over the level asked for (`NeedLevel`, `Installing`), or why
    /// it could not be built (the session then ends: `Refusal::Plan`).
    /// Levels are answered in the order they were asked for. A player
    /// still building the level it joined in when the host starts an
    /// install hands that level over first, then the install's. The host
    /// waits for it as for any player still loading.
    pub fn provide_level(&mut self, now: NetTime, level: Result<Level, String>) {
        self.land_rebuild(true);
        let State::Connected(session) = &mut self.state else {
            return;
        };
        let level = match level {
            Ok(level) => level,
            Err(why) => {
                self.leave(now, Refusal::Plan(why));
                return;
            }
        };
        let joining = session.wanted.is_some();
        if let Some(install) = session
            .install
            .as_mut()
            .filter(|install| install.level.is_none() && !joining)
        {
            install.level = Some(level);
            self.try_commit(now);
            return;
        }
        let Some(request) = session.wanted.take() else {
            return;
        };
        let checked = match &request {
            LevelRequest::Stage(id) => match id.check(&level) {
                Ok(()) => Ok(level),
                Err(error) => Err(Box::new(Differs {
                    wire: error.to_string(),
                    local: error.to_string(),
                    report: None,
                })),
            },
            LevelRequest::Module(announcement) => {
                same_level(announcement, level, session.host_target)
            }
        };
        match checked {
            Ok(level) => {
                session.level = Some(level);
                self.try_start(now);
            }
            Err(differs) => self.leave_differing(now, *differs),
        }
    }

    /// Ends the session because this side's level is not the host's.
    fn leave_differing(&mut self, now: NetTime, differs: Differs) {
        if let Some((module, report)) = differs.report {
            self.events
                .push_back(ClientEvent::LevelMismatch { module, report });
        }
        let (wire, local) = (differs.wire, differs.local);
        self.leave_with_local(now, Refusal::Level(wire), Refusal::Level(local));
    }

    /// Ends the session from this side, telling the host why (in
    /// `DISCONNECTS` packets `poll_transmit` gives next).
    pub fn leave(&mut self, now: NetTime, why: Refusal) {
        self.leave_with_local(now, why.clone(), why);
    }

    /// Sends a compact refusal over the wire to the host while surfacing a
    /// fuller local explanation (such as a cross-processor bug hint) to this
    /// player.
    fn leave_with_local(&mut self, now: NetTime, wire_why: Refusal, local_why: Refusal) {
        if let State::Connected(session) = &mut self.state {
            self.goodbye
                .extend(super::goodbye(&mut session.link, now, &wire_why));
        }
        self.end(local_why);
    }

    /// The rule book this client's worlds play by (`ClientConfig::rules`).
    pub fn rules(&self) -> Arc<sim::RuleBook> {
        Arc::clone(&self.config.rules)
    }

    /// Plays this client's worlds by `rules`. A guest does not know which of
    /// its mods the host's session has until the host starts it, and the mods
    /// decide the rules. Call it before the first level is provided.
    pub fn set_rules(&mut self, rules: Arc<sim::RuleBook>) {
        if let State::Connected(session) = &mut self.state {
            session.rules = Arc::clone(&rules);
        }
        self.config.rules = rules;
    }

    /// The token that takes this seat back after a timeout
    /// (`Credentials::reconnect` of a new connection): the last welcome's,
    /// or the one this client was made with; kept when a rejoin fails.
    pub fn token(&self) -> Option<u64> {
        self.token
    }

    /// Plays from the newest snapshot once the level and one are here.
    fn try_start(&mut self, now: NetTime) {
        let State::Connected(session) = &mut self.state else {
            return;
        };
        if !session.can_start() {
            return;
        }
        let epoch = session.epoch;
        let Some(loaded) = self.play_newest(now) else {
            return;
        };
        if self.hold_loaded {
            self.withheld = Some(loaded);
        } else if let State::Connected(session) = &mut self.state {
            tell_loaded(session, &loaded, &mut self.unsent);
        }
        self.events.push_back(ClientEvent::Loaded { epoch });
    }

    /// Plays from the newest snapshot, if the level and one are here.
    /// Returns what tells the host so (an encoded `Message::Loaded`). The
    /// session ends if no world can be made of the snapshot.
    fn play_newest(&mut self, now: NetTime) -> Option<Vec<u8>> {
        let State::Connected(session) = &mut self.state else {
            return None;
        };
        let (Some(level), Some(snapshot)) = (session.level_here(), session.authority()) else {
            return None;
        };
        let snapshot = snapshot.clone();
        let view = session.authority_spot();
        let world = match SimWorld::from_snapshot_with_rules(
            &snapshot,
            level.clone(),
            Arc::clone(&self.config.rules),
        ) {
            Ok(world) => world,
            Err(error) => {
                self.leave(now, Refusal::Level(other_world(&error)));
                return None;
            }
        };
        let loaded = Message::Loaded {
            epoch: session.epoch,
            tick: snapshot.tick,
            check: Check::of(&snapshot.hash()),
        };
        session.play = Some(Play::new(world, &snapshot, view, session.seat));
        session.fresh = false;
        Some(loaded.to_bytes())
    }

    /// Commits an install here once the plan and the announcement are both
    /// in, and the result's keyframe too when the host sends it: see the
    /// module docs.
    fn try_commit(&mut self, now: NetTime) {
        let State::Connected(session) = &mut self.state else {
            return;
        };
        let Some(install) = &mut session.install else {
            return;
        };
        let (Some((epoch, announcement)), Some(level)) = (&install.announced, &install.level)
        else {
            return;
        };
        if install.sent && install.keyframe.is_none() {
            return;
        }
        let (epoch, announcement) = (*epoch, announcement.clone());
        let level = match same_level(&announcement, level.clone(), session.host_target) {
            Ok(level) => level,
            Err(differs) => {
                self.leave_differing(now, *differs);
                return;
            }
        };
        let tick = announcement.tick;
        let keyframe = install.keyframe.take();
        let digest_only_stash = install
            .before
            .as_ref()
            .is_some_and(|before| before.stash.is_digest_only());
        let committed = (keyframe.is_none() && !digest_only_stash)
            .then(|| {
                install
                    .before
                    .as_ref()
                    .zip(session.level.clone())
                    .and_then(|(before, old)| {
                        SimWorld::from_snapshot_with_rules(
                            before,
                            old,
                            Arc::clone(&self.config.rules),
                        )
                        .ok()
                    })
                    .and_then(|mut world| {
                        let after = world.install(level.clone(), announcement.arrival()).ok()?;
                        Some((world, after))
                    })
                    .filter(|(_, after)| announcement.check_after(after).is_ok())
                    // The announcement tells of the state before the party
                    // enters. The host goes on from the one after that.
                    .map(|(mut world, _)| {
                        let entered = world.snapshot();
                        (world, entered)
                    })
            })
            .flatten();
        session.install = None;
        session.epoch = epoch;
        // A keyframe asked for in the last epoch never comes in this one.
        session.bases.resync_asked = false;
        // The next epoch starts at the install's tick. The commands kept
        // for later ticks are the last epoch's.
        session
            .bases
            .seat_commands
            .retain(|(kept, _)| *kept == tick);
        session.level = Some(level);
        session.bases.fragments.clear();
        let old = session.play.take();
        let loaded = |check| Message::Loaded { epoch, tick, check }.to_bytes();
        let started = match (committed, keyframe) {
            (Some((world, after)), _) => {
                let check = Check::of(&after.hash());
                session
                    .bases
                    .ring
                    .begin_epoch(epoch, Some(Rebuilt::of(after.clone())));
                session.play = Some(Play::new(world, &after, Spot::default(), session.seat));
                session.fresh = false;
                Some(loaded(check))
            }
            (None, Some(keyframe)) => {
                session.stats.installs_sent += 1;
                session.bases.ring.begin_epoch(epoch, None);
                self.take_payload(now, keyframe.read(), true, false);
                self.play_newest(now)
            }
            (None, None) => {
                session.bases.ring.begin_epoch(epoch, None);
                None
            }
        };
        let State::Connected(session) = &mut self.state else {
            return;
        };
        let agreed = started.is_some();
        session.stats.installs_agreed += u64::from(agreed);
        session.stats.installs_differed += u64::from(!agreed && !digest_only_stash);
        if let (Some(play), Some(old)) = (&mut session.play, old) {
            play.correction = old.correction;
        }
        let loaded = started.unwrap_or_else(|| loaded(Check([0; 8])));
        if self.hold_loaded {
            self.withheld = Some(loaded);
        } else {
            tell_loaded(session, &loaded, &mut self.unsent);
        }
        drop_stale_mod_notices(&mut self.events, &mut session.stats, epoch);
        self.events
            .push_back(ClientEvent::Installed { epoch, agreed });
        if agreed {
            self.events.push_back(ClientEvent::Loaded { epoch });
        }
    }

    /// Holds back telling the host an install is loaded while `held` (the
    /// game holds it until the new area can be drawn); the host's world
    /// waits for it as for any player still loading, at most its
    /// `load_wait_us`. Released, a `Loaded` held back goes at once.
    pub fn hold_loaded(&mut self, held: bool) {
        self.hold_loaded = held;
        if held {
            return;
        }
        if let State::Connected(session) = &mut self.state
            && let Some(loaded) = self.withheld.take()
        {
            tell_loaded(session, &loaded, &mut self.unsent);
        }
    }

    /// Whether an install the host announced waits for its level here
    /// (`provide_level`): the client heard of it, and was given no level
    /// for it yet.
    pub fn awaits_level(&self) -> bool {
        matches!(&self.state, State::Connected(session)
            if session.install.as_ref().is_some_and(|install| install.level.is_none()))
    }

    /// Sends an action of this player's to the host (reliably, in order).
    /// An action names objects by their index in the module, so the host
    /// takes a player's actions only once it has heard that the player
    /// loaded the world they name (`Message::Loaded`). An action made before
    /// that, in the world this client goes on in, is held and sent right
    /// after the `Loaded`. That is an action made while this client holds an
    /// install's `Loaded` back (`hold_loaded`). For the host's own player
    /// (`in_process`), whose game draws the host's world from its first
    /// frame, it is also an action made before its client joined and
    /// loaded. An action made while an install comes in names the world
    /// being left, and is dropped, as the host would drop it. So is one a
    /// guest made before its first `Loaded`, while its game drew no world of
    /// the host's.
    pub fn act(&mut self, action: sim::action::Action) {
        let held = match &mut self.state {
            State::Connected(session) if session.told_loaded => {
                send_action(session, action);
                return;
            }
            State::Connected(session) => {
                session.install.is_none() && (self.in_process || self.withheld.is_some())
            }
            State::Joining(_) => self.in_process,
            State::Ended(_) => false,
        };
        if held && self.unsent.len() < HELD_ACTIONS {
            self.unsent.push(action);
        }
    }

    // -----------------------------------------------------------------
    // Frames.

    /// Prepares for `frame(now, input)` without holding a lock across any
    /// background rebuild, prediction step, or initial rewind. Callers
    /// sharing `Client` behind a mutex call this in a loop, dropping the
    /// lock to call `signal.wait()` whenever `Some(signal)` is returned.
    pub fn prepare_frame(&mut self, now: NetTime) -> Option<PendingSignal> {
        self.land_rebuild(false);
        self.work_cells(now);
        let State::Connected(session) = &mut self.state else {
            return None;
        };
        if let Some(rebuilding) = &mut session.rebuilding {
            return Some(rebuilding.thread.pending());
        }
        let session = &mut **session;
        let link = session.link.stats();
        if link.rtt_samples > 0 {
            session.clocks.rtt_us = link.rtt_us as i64;
            session.clocks.rtt_min_us = link.rtt_min_us as i64;
        }
        if let Some(signal) = session.beside.pending() {
            return Some(signal);
        }
        if !session.running {
            return None;
        }
        if session.starting_rebase {
            if let Some(signal) = session.rebaser.pending() {
                return Some(signal);
            }
            return None;
        }
        let started = session.play.as_ref().is_some_and(|p| p.started);
        if !started && session.clocks.host_offset().is_some() && session.play.is_some() {
            self.events.extend(start_clocks(session, now));
            session.fresh = false;
            session.starting_rebase = true;
            if session.rebaser.wait().is_some() {
                session.stats.rewinds_dropped += 1;
            }
            start_rebase(session, now);
            return session.rebaser.pending();
        }
        None
    }

    /// One frame at `now` with the input sampled for it: the last frame's
    /// steps land, the clocks move on, a rewind lands or starts (`rebase`),
    /// the ticks the predicted clock passed get their commands (each
    /// `input`), queued, and go to be stepped beside the frame. When it
    /// passed no tick, the next frame's commands also have the buttons of
    /// this `input`. `None` until playing.
    pub fn frame(&mut self, now: NetTime, input: Command) -> Option<Frame<'_>> {
        self.land_rebuild(true);
        self.work_cells(now);
        let State::Connected(session) = &mut self.state else {
            return None;
        };
        let session = &mut **session;
        let elapsed = session.last_frame.map_or(0, |last| now.since(last) as i64);
        session.last_frame = Some(now);
        // Hitch outliers (> 50 ms) are ignored by `Clocks::frame`'s rolling p90.
        session.clocks.frame(elapsed);
        let link = session.link.stats();
        if link.rtt_samples > 0 {
            session.clocks.rtt_us = link.rtt_us as i64;
            session.clocks.rtt_min_us = link.rtt_min_us as i64;
        }
        land_beside(session, now);
        let started = session.play.as_ref()?.started;
        let mut stepped = 0;
        if session.running {
            if session.starting_rebase {
                session.starting_rebase = false;
                finish_starting_rebase(session, now);
            } else if !started && session.clocks.host_offset().is_some() {
                self.events.extend(start_clocks(session, now));
                rebase_now(session, now);
            } else if started {
                session.clocks.advance(now, elapsed);
                land(session);
                if session.fresh {
                    observe(session);
                }
                rebase_if_due(session, now, self.config.rebase_every_us);
            }
            stepped = predict(session, now, input);
            send_beside(session, now);
            present(session, now, elapsed);
        } else {
            session.unmade = None;
        }
        session.shown(stepped)
    }

    /// One frame in lockstep with a host in this process (solo over
    /// `Loopback`): no clocks of its own; the caller steps the host to
    /// `tick` right after, so this makes `command` this seat's command for
    /// `tick` and queues it. Nothing is predicted: the host steps that tick
    /// within the same frame and its snapshot is what is drawn, so a
    /// prediction would be thrown away unseen (and restoring the world from
    /// every rebuilt snapshot to predict from it cost more than the host's
    /// step). The frame's `predicted` stays where it was. `None`
    /// until playing (and while an install stops the world).
    pub fn frame_to(&mut self, now: NetTime, tick: u64, command: Command) -> Option<Frame<'_>> {
        self.land_rebuild(false);
        self.work_cells(now);
        let State::Connected(session) = &mut self.state else {
            return None;
        };
        let session = &mut **session;
        session.last_frame = Some(now);
        if !session.running {
            return None;
        }
        let play = session.play.as_mut()?;
        if !play.started {
            play.started = true;
            play.first = play.made + 1;
            self.events
                .push_back(ClientEvent::Playing { tick: play.made });
        }
        session.fresh = false;
        // In lockstep the host's world is shown as it is: no view lag.
        let stepped = queue_lockstep(session, tick, command);
        session.draw_newest();
        session.shown(stepped)
    }

    /// The oldest predicted tick the caller still reads whole: a rewind
    /// makes whole snapshots (`Kept::predicted`) from it on, and keeps only
    /// this seat's body for the ticks before (0, the default: every tick).
    /// The last two ticks made are always whole: `Frame::predicted`
    /// presents them.
    pub fn set_view_from(&mut self, tick: u64) {
        if let State::Connected(session) = &mut self.state {
            session.view_from = tick;
        }
    }

    /// The probes' way to make the threads the next rewind and the next
    /// steps run on die, as a panic in a step would: the client must go on,
    /// rewinding and stepping in the caller, its world made again.
    #[cfg(feature = "probes")]
    pub fn kill_threads(&mut self) {
        if self.config.rebase_on == RebaseOn::Thread
            && let State::Connected(session) = &mut self.state
        {
            session.die = (true, true);
        }
    }

    /// The probes' way to have the work of the threads done before the next
    /// frame, on a computer of any speed. A rewind under way counts too.
    #[cfg(feature = "probes")]
    pub fn wait_for_threads(&mut self, now: NetTime) {
        while let Some(signal) = self.prepare_frame(now) {
            signal.wait();
        }
        let State::Connected(session) = &mut self.state else {
            return;
        };
        let rewind = session.rebaser.pending();
        let cells = session.cells().into_iter().flat_map(CellSet::pending);
        for signal in rewind.into_iter().chain(cells) {
            signal.wait();
        }
    }

    /// The probes' way to see the cells that the character was in, in the ticks
    /// that were predicted last. A frame shows only the last tick.
    #[cfg(feature = "probes")]
    pub fn predicted_cells(&self) -> impl Iterator<Item = CellId> {
        let play = self.session().and_then(|session| session.play.as_ref());
        let history = play.into_iter().flat_map(|play| &play.history);
        history.filter_map(|own| own.spot.cell)
    }

    /// Whether a rewind's or a step's thread died (`kill_threads`, or a
    /// panic in a step): those run in the caller from then on.
    pub fn threads_lost(&self) -> bool {
        self.session()
            .is_some_and(|session| session.rebaser.lost || session.beside.lost)
    }

    /// The snapshots kept since the last call (`ClientConfig::keep`).
    pub fn take_snapshots(&mut self) -> Kept {
        self.land_rebuild(true);
        match &mut self.state {
            State::Connected(session) => session
                .kept
                .as_mut()
                .map_or_else(Kept::default, std::mem::take),
            _ => Kept::default(),
        }
    }

    /// Whether the world steps (no install is stopping it).
    pub fn running(&self) -> bool {
        self.session().is_some_and(|session| session.running)
    }

    // -----------------------------------------------------------------
    // Sending.

    /// The next datagram to send at `now`. Call until `None`.
    pub fn poll_transmit(&mut self, now: NetTime) -> Option<(Peer, Vec<u8>)> {
        if let Some(goodbye) = self.goodbye.pop_front() {
            return Some((self.server, goodbye));
        }
        match &mut self.state {
            State::Ended(_) => None,
            State::Joining(handshake) => {
                let bytes = handshake.poll_transmit(now);
                if let Some(Err(refusal)) = handshake.outcome().cloned() {
                    self.refused(now, refusal);
                    return self.poll_transmit(now);
                }
                bytes.map(|bytes| (self.server, bytes))
            }
            State::Connected(session) => {
                if session.link.broken().is_some() {
                    self.end(Refusal::Timeout);
                    return None;
                }
                if session.link.timed_out(now) {
                    self.rejoin_attempt(now, false);
                    return self.poll_transmit(now);
                }
                self.land_rebuild(false);
                self.work_cells(now);
                let State::Connected(session) = &mut self.state else {
                    return self.poll_transmit(now);
                };
                confirm_idle(session, now);
                flush_control(&mut session.link, &mut session.control_queue);
                let bytes = session.link.poll_transmit(now)?;
                if let Some(newest) = session.pending_newest.take()
                    && let Ok((header, _)) = Header::decode(&bytes)
                {
                    session.sent[usize::from(header.seq) % SENT] = (header.seq, newest);
                }
                Some((self.server, bytes))
            }
        }
    }

    /// When `poll_transmit` next has something to do.
    pub fn next_deadline(&self) -> Option<NetTime> {
        if !self.goodbye.is_empty() {
            return Some(NetTime(0));
        }
        match &self.state {
            State::Ended(_) => None,
            State::Joining(handshake) => handshake.next_deadline(),
            State::Connected(session) => {
                if session
                    .rebuilding
                    .as_ref()
                    .is_some_and(|rebuilding| rebuilding.thread.is_ready())
                {
                    return Some(NetTime(0));
                }
                let queued = session.control_queue.front();
                if queued.is_some_and(|message| session.link.has_room(message.len())) {
                    return Some(NetTime(0));
                }
                let cells = session.cells_deadline(session.playing());
                session.link.next_deadline().into_iter().chain(cells).min()
            }
        }
    }
}

/// The nonce of the next handshake after one with `nonce`, under `key`.
fn next_nonce(key: &[u8; 32], nonce: u64) -> u64 {
    let hash = blake3::Hasher::new_keyed(key)
        .update(b"kjk-net rejoin nonce")
        .update(&nonce.to_le_bytes())
        .finalize();
    let bytes: [u8; 8] = hash.as_bytes()[..8].try_into().unwrap_or([1; 8]);
    u64::from_le_bytes(bytes)
}

/// Why the host's state does not go into the level built here, in words a
/// player can act on. The level already passed the host's checks
/// (`sim::Announcement::check`: the module's facts, collision, animations,
/// navigation and scripts, with the game text and the voice files its
/// scripts read). A module of the same name that still differs was built
/// from the same game data under other session rules, which no player can
/// mend, so the player is asked for a report.
pub fn other_world(error: &sim::InstallError) -> String {
    match error {
        sim::InstallError::WrongLevel { snapshot, level }
            if snapshot == level && !level.is_empty() =>
        {
            format!(
                "{level} is not the same level here as on the host, although both machines \
                 read the same game data for it. This is a fault in kjk. Please send a \
                 report from both machines (the report key is F12 by default)"
            )
        }
        other => other.to_string(),
    }
}

/// How this side's level differs from the host's.
struct Differs {
    /// What the host is told, and what this side's player reads.
    wire: String,
    local: String,
    /// The module and a report on its parts (`ClientEvent::LevelMismatch`).
    report: Option<(String, String)>,
}

/// `level` with the host's voices, if it is the level that the host announced.
fn same_level(
    announcement: &sim::Announcement,
    level: Level,
    host_target: wire::PeerTarget,
) -> Result<Level, Box<Differs>> {
    let level = announcement.adopt_voices(level);
    let mismatches = announcement.check_all(&level);
    if mismatches.is_empty() {
        return Ok(level);
    }
    let (wire, local, report) =
        level_mismatch_diagnostics(announcement, &level, &mismatches, host_target);
    let report = Some((announcement.module.clone(), report));
    Err(Box::new(Differs {
        wire,
        local,
        report,
    }))
}

/// Builds a compact refusal for the host wire packet, a fuller player-facing
/// explanation for the local screen, and a structured per-component dump for a
/// module mismatch.
fn level_mismatch_diagnostics(
    announcement: &sim::Announcement,
    level: &Level,
    mismatches: &[sim::Mismatch],
    host_target: wire::PeerTarget,
) -> (String, String, String) {
    use std::fmt::Write as _;

    let local_target = wire::PeerTarget::current();
    let computed_mismatch = mismatches.iter().any(|mismatch| {
        matches!(
            mismatch,
            sim::Mismatch::Animations(
                sim::AnimMismatch::Soles | sim::AnimMismatch::Skeleton | sim::AnimMismatch::Unknown
            ) | sim::Mismatch::Collision { .. }
                | sim::Mismatch::Nav
                | sim::Mismatch::ModuleData
        )
    });
    let wire_reason = sim::format_mismatches(mismatches);
    let mut local_reason = wire_reason.clone();
    if host_target.differs_arch(local_target) && computed_mismatch {
        let _ = write!(
            local_reason,
            ". Both machines matched game files when joining, while the host runs {} and this machine runs {}. This is a fault in kjk rather than your game files. Please send a report with F12 from both machines",
            host_target.plain_name(),
            local_target.plain_name(),
        );
    }

    let hex = |bytes: &[u8; 32]| -> String {
        let mut s = String::with_capacity(64);
        for b in bytes {
            let _ = write!(s, "{b:02x}");
        }
        s
    };
    let cmp_line = |out: &mut String, label: &str, host: Option<&str>, local: Option<&str>| {
        let status = if host == local { "MATCH" } else { "DIFF" };
        let h = host.unwrap_or("none");
        let l = local.unwrap_or("none");
        let _ = writeln!(out, "{label}: {status} host={h} local={l}");
    };

    let mut report = String::new();
    let _ = writeln!(report, "module: {}", announcement.module);
    let _ = writeln!(report, "game: {}", announcement.game);
    let _ = writeln!(report, "host_target: {host_target}");
    let _ = writeln!(report, "local_target: {local_target}");
    let _ = writeln!(report, "mismatches:");
    for mismatch in mismatches {
        let _ = writeln!(report, "  - {mismatch}");
    }
    let host_d = &announcement.digests;
    let local_d = level.digests();
    let cmp_hash = |out: &mut String, label: &str, host: &[u8; 32], local: &[u8; 32]| {
        cmp_line(out, label, Some(&hex(host)), Some(&hex(local)));
    };
    let cmp_opt_hash =
        |out: &mut String, label: &str, host: Option<&[u8; 32]>, local: Option<&[u8; 32]>| {
            let h = host.map(hex);
            let l = local.map(hex);
            cmp_line(out, label, h.as_deref(), l.as_deref());
        };
    cmp_hash(&mut report, "module_data", &host_d.module, &local_d.module);
    cmp_line(
        &mut report,
        "collision",
        Some(host_d.collision.as_str()),
        Some(local_d.collision.as_str()),
    );
    cmp_hash(&mut report, "anims.whole", &host_d.anims, &local_d.anims);
    let local_anim = level.anims().digests();
    if let Some(host_anim) = announcement.anim_parts.as_deref() {
        let _ = writeln!(
            report,
            "anims.stand_in: {} host={} local={}",
            if host_anim.stand_in == local_anim.stand_in {
                "MATCH"
            } else {
                "DIFF"
            },
            host_anim.stand_in,
            local_anim.stand_in
        );
        cmp_hash(
            &mut report,
            "anims.lengths",
            &host_anim.lengths,
            &local_anim.lengths,
        );
        cmp_hash(
            &mut report,
            "anims.soles",
            &host_anim.soles,
            &local_anim.soles,
        );
        cmp_opt_hash(
            &mut report,
            "anims.skeleton",
            host_anim.skeleton.as_ref(),
            local_anim.skeleton.as_ref(),
        );
    }
    cmp_opt_hash(
        &mut report,
        "nav",
        host_d.nav.as_ref(),
        local_d.nav.as_ref(),
    );
    cmp_opt_hash(
        &mut report,
        "scripts.whole",
        host_d.scripts.as_deref().map(|s| &s.whole),
        local_d.scripts.as_deref().map(|s| &s.whole),
    );
    cmp_opt_hash(
        &mut report,
        "scripts.code",
        host_d.scripts.as_deref().map(|s| &s.code),
        local_d.scripts.as_deref().map(|s| &s.code),
    );
    cmp_opt_hash(
        &mut report,
        "scripts.text",
        host_d.scripts.as_deref().map(|s| &s.text),
        local_d.scripts.as_deref().map(|s| &s.text),
    );
    cmp_opt_hash(
        &mut report,
        "scripts.voices",
        host_d.scripts.as_deref().map(|s| &s.voices),
        local_d.scripts.as_deref().map(|s| &s.voices),
    );
    if let (Some(host_voices), Some(scripts)) =
        (announcement.voice_durations.as_deref(), level.scripts())
    {
        let names = scripts.referenced_voice_names();
        let local_voices = scripts.voices_map();
        if host_voices.len() != names.len() {
            let _ = writeln!(
                report,
                "voices.count: host={} local={}",
                host_voices.len(),
                names.len()
            );
        } else {
            let mut diffs = Vec::new();
            for (name, &host_ms) in names.iter().zip(host_voices.iter()) {
                let local_ms = local_voices.get(name.as_str()).copied();
                if host_ms != local_ms {
                    diffs.push((name.as_str(), host_ms, local_ms));
                }
            }
            if !diffs.is_empty() {
                let _ = writeln!(
                    report,
                    "voices.diffs ({} total, showing up to 20):",
                    diffs.len()
                );
                for (name, host_ms, local_ms) in diffs.into_iter().take(20) {
                    let _ = writeln!(report, "  {name}: host={host_ms:?} local={local_ms:?}");
                }
            }
        }
    }
    (wire_reason, local_reason, report)
}

/// Counts a frame that was rebuilt and kept. The snapshot is also kept
/// for the caller (`ClientConfig::keep`) and the audit when they ask.
fn counted(
    stats: &mut ClientStats,
    kept: &mut Option<Kept>,
    audit: Option<&mut Vec<(u16, u64, SnapshotHash)>>,
    header: &FrameHeader,
    rebuilt: &Rebuilt,
) {
    stats.rebuilt += 1;
    stats.keyframes += u64::from(header.baseline.is_none());
    if let Some(kept) = kept {
        kept.rebuilt.push(rebuilt.snapshot.clone());
    }
    if let Some(audit) = audit {
        audit.push((header.epoch, rebuilt.tick, rebuilt.snapshot.hash()));
    }
}

/// The most messages a client keeps while its link's window is full. An
/// action beyond it is dropped (`send_action`).
const CONTROL_QUEUE: usize = 512;

/// Sends `message` over `link` after those in `queue`, or queues it while
/// the window has no room for it.
fn send_reliable(link: &mut Link, queue: &mut VecDeque<Vec<u8>>, message: Vec<u8>) {
    if !queue.is_empty() || link.send_reliable(&message) == Err(link::LinkError::WindowFull) {
        queue.push_back(message);
    }
}

/// Sends the messages in `queue`, the oldest first, while the window has
/// room for them.
fn flush_control(link: &mut Link, queue: &mut VecDeque<Vec<u8>>) {
    while let Some(message) = queue.front()
        && link.has_room(message.len())
    {
        let _ = link.send_reliable(message);
        queue.pop_front();
    }
}

impl Session {
    /// The epoch that the host's messages are of now. After the announcement of an install it is
    /// already the next one.
    fn told_epoch(&self) -> u16 {
        let announced = |install: &Install| install.announced.as_ref().map(|(epoch, _)| *epoch);
        (self.install.as_ref())
            .and_then(announced)
            .unwrap_or(self.epoch)
    }

    /// What a frame shows that made commands for `stepped` ticks.
    fn shown(&self, stepped: u64) -> Option<Frame<'_>> {
        let play = self.play.as_ref()?;
        let [doorways, shut_doorways] = self.openings();
        Some(Frame {
            predicted: &play.predicted,
            remote: &play.remote,
            cell: self.view().cell,
            cells: self.other_pictures(),
            doorways,
            shut_doorways,
            correction: play.correction,
            stepped,
        })
    }

    /// Sends `message` to the host reliably, and in order with the others,
    /// although the window may be full now.
    fn send(&mut self, message: &Message<'_>) {
        send_reliable(&mut self.link, &mut self.control_queue, message.to_bytes());
    }

    /// Asks the host for a keyframe, once until one arrives.
    fn ask_keyframe(&mut self) {
        if !self.bases.resync_asked {
            self.bases.resync_asked = true;
            self.send(&Message::Resync);
        }
    }

    /// Whether the client makes commands: the world steps, and the clocks
    /// started.
    fn playing(&self) -> bool {
        self.running && self.play.as_ref().is_some_and(|play| play.started)
    }
}

/// Sends `action` to the host. An action is dropped and counted while
/// `CONTROL_QUEUE` messages wait already.
fn send_action(session: &mut Session, action: sim::action::Action) {
    let has_room = session.control_queue.len() < CONTROL_QUEUE;
    match session.asks(action).filter(|_| has_room) {
        Some(message) => session.send(&message),
        None => session.stats.actions_dropped += 1,
    }
}

/// Tells the host this client loaded the current epoch's world (`loaded`,
/// an encoded `Message::Loaded`), then sends the actions held for it
/// (`Client::act`). The link keeps their order, so the host takes them. In the
/// cell form `Message::CellLoaded` told the host already.
fn tell_loaded(session: &mut Session, loaded: &[u8], unsent: &mut Vec<sim::action::Action>) {
    if session.cells().is_none() {
        send_reliable(
            &mut session.link,
            &mut session.control_queue,
            loaded.to_vec(),
        );
    }
    session.told_loaded = true;
    for action in unsent.drain(..) {
        send_action(session, action);
    }
}

/// What a frame that did not rebuild says of the snapshots kept here.
enum Failure {
    /// The frame was rebuilt to another hash, or to no snapshot. That is a
    /// codec bug, and only a keyframe helps.
    Wrong,
    /// The frame's baseline, which is not kept here.
    Unbased(u64),
    Other,
}

impl Failure {
    /// Counts a frame of `cell` that did not rebuild, by its cause.
    fn count(stats: &mut ClientStats, error: CodecError, cell: Option<CellId>) -> Failure {
        match error {
            CodecError::Check {
                tick,
                corrupt_components,
            } => {
                stats.check_failures += 1;
                for bad in corrupt_components {
                    if stats.component_desyncs.len() < 16 {
                        stats.component_desyncs.push(ComponentDesync {
                            mod_id: bad.mod_id,
                            component_id: bad.component_id,
                            cell,
                            tick,
                        });
                    }
                }
                return Failure::Wrong;
            }
            CodecError::Snapshot(_) => {
                stats.check_failures += 1;
                return Failure::Wrong;
            }
            CodecError::NoBaseline { tick } => {
                stats.no_baseline += 1;
                return Failure::Unbased(tick);
            }
            CodecError::Epoch { .. } => stats.other_epoch += 1,
            CodecError::Stale { .. } => stats.stale += 1,
            _ => stats.malformed += 1,
        }
        Failure::Other
    }
}

/// Counts a frame that did not rebuild, and asks the host for a keyframe if
/// one is needed.
fn rebuild_failed(session: &mut Session, error: CodecError) {
    let cell = session
        .bases
        .ring
        .newest()
        .and_then(|rebuilt| rebuilt.snapshot.place.as_ref())
        .map(|place| place.cell);
    match Failure::count(&mut session.stats, error, cell) {
        Failure::Wrong => session.ask_keyframe(),
        Failure::Unbased(tick) => lost_baseline(session, tick),
        Failure::Other => {}
    }
}

/// What a payload brought with its frame. The client takes it once the
/// frame is rebuilt and kept (`take_rebuilt`).
#[derive(Debug)]
struct AfterRebuild {
    now: NetTime,
    header: FrameHeader,
    commands: TickInput,
    since_us: u64,
    every: u8,
    reliable: bool,
    /// The newest snapshot held before it.
    newest: Option<u64>,
}

/// A payload's frame being rebuilt on the net rebuild thread
/// (`ClientConfig::rebuild_beside`). It keeps the frame, which the caller
/// rebuilds if the job fails, and what the payload brought with it.
#[derive(Debug)]
struct Rebuilding {
    thread: Queued<Result<Rebuilt, CodecError>>,
    frame: Packed,
    after: AfterRebuild,
}

static REBUILDS: Worker = Worker::new("net rebuild");

/// A payload's packed delta and the parts of its baseline.
#[derive(Debug, Clone)]
struct Packed {
    header: FrameHeader,
    form: Form,
    delta: Arc<[u8]>,
    base: Option<Arc<Parts>>,
}

impl Packed {
    fn rebuild(&self) -> Result<Rebuilt, CodecError> {
        (self.form).rebuild(&self.header, &self.delta, self.base.as_deref())
    }
}

/// Takes what a payload brought once its frame is rebuilt and kept, and
/// returns its tick. The client keeps the payload's seat commands. An
/// unreliable payload samples the clocks. The snapshot is fresh if it is
/// newer than every snapshot held before.
fn take_rebuilt(session: &mut Session, after: AfterRebuild) -> u64 {
    let AfterRebuild {
        now,
        header,
        commands,
        since_us,
        every,
        reliable,
        newest,
    } = after;
    session.bases.unbased = 0;
    if header.baseline.is_none() {
        session.bases.resync_asked = false;
    }
    let tick = header.tick;
    keep_commands(&mut session.bases.seat_commands, tick, commands);
    // The first snapshots in the cell form are made against these.
    session.adopt(0);
    if !reliable {
        session.clocks.sample(now, tick, since_us);
        session.clocks.every = every.max(1);
    }
    if newest.is_none_or(|newest| tick > newest) {
        session.fresh = true;
    }
    tick
}

/// Keeps the seat commands of the snapshot of `tick`.
fn keep_commands(held: &mut VecDeque<(u64, TickInput)>, tick: u64, commands: TickInput) {
    match held.binary_search_by_key(&tick, |(held, _)| *held) {
        Ok(at) => held[at].1 = commands,
        Err(at) => held.insert(at, (tick, commands)),
    }
    while held.len() > SEAT_COMMANDS {
        held.pop_front();
    }
}

/// The seat commands kept for `tick`.
fn seat_commands_at(held: &VecDeque<(u64, TickInput)>, tick: u64) -> Option<&TickInput> {
    let at = held.binary_search_by_key(&tick, |(held, _)| *held).ok()?;
    held.get(at).map(|(_, commands)| commands)
}

/// This seat's body's id in a snapshot (`Snapshot::body`): its own
/// character, or the party member it drives; none while it watches.
fn own_id(snapshot: &Snapshot, seat: Seat) -> Option<SimId> {
    snapshot.body(seat).map(|entity| entity.id)
}

/// A number no other world of this process has (`Play::generation`).
fn next_generation() -> u64 {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
}

/// The other seats' commands the host used at `tick` (what prediction
/// repeats for them), and this seat's.
fn others_at(session: &Session, tick: u64) -> (TickInput, Option<Command>) {
    let none = TickInput::default();
    let all = session.commands_of(tick).unwrap_or(&none);
    let mut others = TickInput::default();
    for (seat, command) in all.iter() {
        if seat != session.seat {
            others.insert(seat, *command);
        }
    }
    (others, all.get(session.seat).copied())
}

/// Compares this seat's avatar as predicted for the newest authority
/// snapshot's tick with the host's, once a tick: the counts, and whether
/// a rewind is wanted with the next frame (`Session::differs`): the body
/// differs, or the seat took or lost one.
fn observe(session: &mut Session) {
    session.fresh = false;
    let Some(newest) = session.authority().cloned() else {
        return;
    };
    let Some(play) = session.play.as_ref() else {
        return;
    };
    let tick = newest.tick;
    if tick <= session.observed || tick <= play.authority {
        return;
    }
    // Its tick not stepped yet (steps land a frame late): compared once
    // it is.
    if tick > play.stepped {
        session.fresh = true;
        return;
    }
    session.observed = tick;
    if own_id(&newest, session.seat) != play.own_id {
        session.differs = true;
        return;
    }
    let (others, used_here) = others_at(session, tick);
    let predicted = play
        .history
        .binary_search_by_key(&tick, |own| own.tick)
        .ok()
        .map(|at| play.history[at]);
    // With several active cells, prediction has only the bolts near the body.
    if let Some(OwnTick { bolts, .. }) = predicted.filter(|_| session.cells().is_none()) {
        let host = Bolts::of(&newest);
        let stats = &mut session.stats;
        if host.creatures != bolts.creatures {
            stats.creature_bolt_ticks += 1;
            stats.creature_bolts_unpredicted +=
                u64::from(host.creatures.saturating_sub(bolts.creatures));
        }
        stats.player_bolt_ticks += u64::from(host.players != bolts.players);
    }
    if let (Some(predicted), Some(id)) = (predicted, play.own_id) {
        let host = newest.get(id);
        let elsewhere = !session.is_same_spot(predicted.spot, session.authority_spot());
        let entity_differs =
            elsewhere || host.is_none_or(|host| !predict_key_eq(host, &predicted.state));
        let comp_differs = !play.predicted_motion_mods.is_empty()
            && sim::components::hash_entity_sections(
                &newest.mod_components,
                id,
                &play.predicted_motion_mods,
            ) != predicted.components;
        session.stats.compared += 1;
        if entity_differs || comp_differs {
            session.differs = true;
            let missed = session
                .misses
                .iter()
                .any(|&miss| miss > play.authority && miss <= tick);
            let cause = if missed {
                Cause::OwnMissed
            } else if used_here != play.own_command(tick) {
                Cause::OwnDiffers
            } else if others != play.others {
                Cause::OtherSeat
            } else if !entity_differs && comp_differs {
                Cause::ModComponent
            } else {
                Cause::Authority
            };
            let stats = &mut session.stats;
            stats.mismatches += 1;
            stats.by_cause[cause as usize] += 1;
            if stats.mismatch_log.len() < LOGGED {
                stats.mismatch_log.push(Mismatch { tick, cause });
            }
        }
    }
}

/// Prediction equivalence for the local player's avatar: matches movement,
/// combat state, saber, active force casts, statuses (stun/stasis/knockdown/
/// slow/fear), death/revival, and shooting while ignoring authority-only HP/FP/
/// timers/sheet fields.
fn predict_key_eq(a: &EntityState, b: &EntityState) -> bool {
    if a.kind != b.kind
        || a.position != b.position
        || a.velocity != b.velocity
        || a.player != b.player
        || a.retarget_ms != b.retarget_ms
        || a.life_ms != b.life_ms
        || a.going != b.going
        || a.object != b.object
        || a.missile != b.missile
    {
        return false;
    }
    match (&a.fighter, &b.fighter) {
        (None, None) => true,
        (Some(a), Some(b)) => fighter_predict_eq(a, b),
        _ => false,
    }
}

fn fighter_predict_eq(a: &sim::combat::Fighter, b: &sim::combat::Fighter) -> bool {
    a.life == b.life
        && a.weapon_wait_ms == b.weapon_wait_ms
        && a.hand == b.hand
        && a.pain_until == b.pain_until
        && a.punched_at == b.punched_at
        && a.fists == b.fists
        && a.grab_pick == b.grab_pick
        && a.swung_at == b.swung_at
        && a.grapple == b.grapple
        && a.blasted_ms == b.blasted_ms
        && a.stance_set == b.stance_set
        && a.stance_queued == b.stance_queued
        && a.faction == b.faction
        && a.saber == b.saber
        && force_predict_eq(&a.force, &b.force)
        && a.shooting == b.shooting
        && a.pack == b.pack
        && a.pose == b.pose
        && a.trails == b.trails
        && a.swing == b.swing
        && effects_predict_eq(&a.effects, &b.effects)
        && a.acting == b.acting
        && a.fallen == b.fallen
        && a.faint == b.faint
        && a.lock == b.lock
        && a.covert == b.covert
        && a.sheath == b.sheath
        && a.mind.driver == b.mind.driver
}

fn force_predict_eq(
    a: &sim::combat::force::ForceState,
    b: &sim::combat::force::ForceState,
) -> bool {
    a.held == b.held
        && a.speed_until == b.speed_until
        && a.protect_until == b.protect_until
        && a.absorb_until == b.absorb_until
        && a.trick_until == b.trick_until
        && a.speed_level == b.speed_level
        && a.protect_level == b.protect_level
        && a.absorb_level == b.absorb_level
        && a.trick_level == b.trick_level
        && a.channel == b.channel
        && a.hand == b.hand
        && a.push_pull_ready == b.push_pull_ready
        && a.grip_ready == b.grip_ready
        && a.lightning_ready == b.lightning_ready
        && a.drain_ready == b.drain_ready
        && a.gripped_by == b.gripped_by
        && a.stunned_until == b.stunned_until
        && a.immune_until == b.immune_until
        && a.hold == b.hold
        && a.confused_until == b.confused_until
        && a.tricked == b.tricked
        && a.jumping == b.jumping
        && a.jump_paid_at == b.jump_paid_at
        && a.rage_until == b.rage_until
        && a.rage_level == b.rage_level
        && a.rage_paid_at == b.rage_paid_at
        && a.recover_until == b.recover_until
        && a.sight_until == b.sight_until
        && a.state == b.state
        && a.state_until == b.state_until
        && a.ears_until == b.ears_until
        && a.cast_loop == b.cast_loop
        && a.save == b.save
        && a.save_due == b.save_due
        && a.rolls == b.rolls
        && a.recent == b.recent
        && a.recent_until == b.recent_until
}

fn effects_predict_eq(
    a: &sim::combat::effects::Effects,
    b: &sim::combat::effects::Effects,
) -> bool {
    a.valor == b.valor
        && a.resist == b.resist
        && a.slowed == b.slowed
        && a.lasting == b.lasting
        && a.worn_immune == b.worn_immune
        && a.worn_traits == b.worn_traits
        && a.fury == b.fury
}

/// Starts a rewind from the newest authority snapshot when one is due:
/// none under way, the snapshot newer than the world's base, and the body
/// differing (`observe`) or `every_us` passed since the last began.
fn rebase_if_due(session: &mut Session, now: NetTime, every_us: u64) {
    if session.rebaser.busy() {
        return;
    }
    let (Some(play), Some(newest)) = (session.play.as_ref(), session.authority()) else {
        return;
    };
    if newest.tick <= play.authority {
        return;
    }
    let due = session.differs
        || every_us == 0
        || session
            .rebased_at
            .is_none_or(|at| now.since(at) >= every_us);
    if due {
        start_rebase(session, now);
    }
}

/// Gives the rewinder its job: the world from the newest authority
/// snapshot, stepped again to the tick made.
fn start_rebase(session: &mut Session, now: NetTime) {
    let (Some(play), Some(newest), Some(level)) = (
        session.play.as_ref(),
        session.authority(),
        session.level_here().cloned(),
    ) else {
        return;
    };
    let base = Framed {
        spot: session.authority_spot(),
        snapshot: newest.clone(),
    };
    let doorways = session.doorways();
    if doorways.is_none() && session.cells().is_some() {
        return;
    }
    let tick = base.snapshot.tick;
    let (others, _) = others_at(session, tick);
    let spares = session.rebaser.take_spares();
    let job = Job {
        generation: play.generation,
        own_id: own_id(&base.snapshot, session.seat),
        doorways,
        own: (tick + 1..=play.made)
            .filter_map(|tick| {
                let (command, lag) = play.stepped_entry(tick)?;
                Some((tick, command, lag))
            })
            .collect(),
        to: play.made,
        predicted_motion_mods: Arc::clone(&play.predicted_motion_mods),
        full_from: session.view_from.min(play.made.saturating_sub(1)),
        worked: play.world.as_ref().map(|live| live.world.worked_out()),
        spares,
        base,
        level,
        rules: Arc::clone(&session.rules),
        seat: session.seat,
        others,
        rate: session.rate,
        #[cfg(feature = "probes")]
        die: std::mem::take(&mut session.die.0),
    };
    session.rebaser.start(job);
    session.rebased_at = Some(now);
    session.differs = false;
}

/// Finishes a starting rebase started by `Client::prepare_frame`.
fn finish_starting_rebase(session: &mut Session, now: NetTime) {
    let lost = session.rebaser.lost;
    match session.rebaser.wait() {
        Some(Some(done)) => apply(session, done, true),
        Some(None) => {
            if !failed(session, lost) {
                rebase_now(session, now);
            }
        }
        None => rebase_now(session, now),
    }
}

/// Starts the clocks at their targets. The first command is for the tick after
/// the one the predicted clock stands in: the host steps those before it. In
/// the cell form the clocks can know a much newer tick than the snapshots, and
/// prediction then starts at its horizon.
fn start_clocks(session: &mut Session, now: NetTime) -> Option<ClientEvent> {
    session.clocks.start();
    let mut standing = tick_at(session.rate, session.clocks.predicted_at(now));
    if session.cells().is_some() {
        let newest = session.authority().map_or(0, |newest| newest.tick);
        standing = standing.min(newest + HORIZON);
    }
    let play = session.play.as_mut()?;
    play.started = true;
    play.made = play.made.max(standing);
    play.first = play.made + 1;
    Some(ClientEvent::Playing { tick: play.made })
}

/// The clocks (re)started: prediction starts from the newest authority
/// snapshot now, whatever was under way.
fn rebase_now(session: &mut Session, now: NetTime) {
    session.fresh = false;
    if session.rebaser.wait().is_some() {
        session.stats.rewinds_dropped += 1;
    }
    // A thread that dies with the rewind: once more, in the caller.
    for _ in 0..2 {
        start_rebase(session, now);
        let lost = session.rebaser.lost;
        match session.rebaser.wait() {
            Some(Some(done)) => return apply(session, done, true),
            Some(None) => {
                if failed(session, lost) {
                    return;
                }
            }
            None => return,
        }
    }
}

/// Lands the rewind that finished, if any (`apply`).
fn land(session: &mut Session) {
    let lost = session.rebaser.lost;
    match session.rebaser.take() {
        Some(Some(done)) => {
            session.stats.rewinds_beside += 1;
            apply(session, done, false);
        }
        Some(None) => {
            failed(session, lost);
        }
        None => {}
    }
}

/// Counts a rewind that came to nothing: its thread died with it (the
/// rewinder was not `lost` before), or its snapshot did not restore.
/// Whether it was the snapshot.
fn failed(session: &mut Session, lost_before: bool) -> bool {
    if session.rebaser.lost && !lost_before {
        session.stats.rewinds_lost += 1;
        false
    } else {
        session.stats.rewinds_failed += 1;
        true
    }
}

/// A rewind landed and not shown yet (`Play::pending`).
struct Pending {
    base: Framed,
    /// Its whole snapshots, from the view's tick on.
    snapshots: Vec<Framed>,
    /// How far this seat's body moved in it, at the tick it reached
    /// (units), when it did not start prediction or switch the body.
    moved: Option<[f32; 3]>,
}

/// A rewind made from `done.base` replaces the live world, at the tick it
/// reached; the next steps beside the frame bring it to the tick made.
/// This seat's predictions from the base to that tick are its at once;
/// what it shows (its snapshots, the correction) waits for those steps,
/// so the view never meets a world behind the one it drew
/// (`finish_rewind`). One made for another world is dropped.
fn apply(session: &mut Session, done: Done, starting: bool) {
    let Some(play) = session.play.as_ref() else {
        return;
    };
    if done.generation != play.generation {
        session.stats.rewinds_dropped += 1;
        return;
    }
    let tick = done.base.snapshot.tick;
    let reached = done.made;
    // The seat took a body, or lost it (I30 P2–P5): what was predicted of
    // the old one compares with nothing, and the new one is drawn where it
    // is, uncorrected.
    let switched = done.own_id != play.own_id;
    // Where the body was predicted at the tick reached, before and now. Both
    // places are in the frame of the second.
    let at_reached = |own: &&OwnTick| own.tick == reached;
    let before = play.history.iter().find(at_reached);
    let after = (done.history.iter().find(at_reached))
        .map(|own| (own.spot, own.state.position))
        .or_else(|| {
            let Framed { spot, snapshot } = &done.base;
            let body = done.own_id.filter(|_| reached == tick)?;
            Some((*spot, snapshot.get(body)?.position))
        });
    let moved = match (before, after) {
        (Some(before), Some((spot, after))) if !starting && !switched => {
            let way = session.way(before.spot, spot, reached);
            way.map(|way| {
                let before = way.apply_metres(before.state.position);
                std::array::from_fn(|axis| (before[axis] - after[axis]) * UNITS_PER_METRE)
            })
        }
        _ => None,
    };
    let Some(play) = session.play.as_mut() else {
        return;
    };
    let mut live = done.live;
    if let Some(mut old) = play.world.take() {
        live.world.keep_worked_out(&mut old.world);
        session.rebaser.give_spares(old);
    }
    play.world = Some(live);
    play.stepped = reached;
    if switched {
        play.history.clear();
        play.own_id = done.own_id;
        play.correction = [0.0; 3];
    }
    play.others = done.others;
    play.authority = tick;
    play.made = play.made.max(reached);
    // This seat's body from the base to the tick reached is the rewind's;
    // past it, what was predicted until the steps replace it.
    let mut history: VecDeque<_> = play
        .history
        .iter()
        .filter(|own| own.tick == tick)
        .copied()
        .collect();
    history.extend(done.history);
    history.extend(play.history.iter().filter(|own| own.tick > reached));
    while history.len() > OWN {
        history.pop_front();
    }
    play.history = history;
    play.pending = Some(Pending {
        base: done.base,
        snapshots: done.snapshots,
        moved,
    });
    let keep_from = tick.min(session.acked_through);
    // The newest of the old commands stays, for ticks that have none
    // (`Play::stepped_entry`).
    while play.own.get(1).is_some_and(|(at, ..)| *at <= keep_from) {
        play.own.pop_front();
    }
    let depth = play.made - tick;
    let stats = &mut session.stats;
    stats.rewinds += 1;
    stats.rewind_ticks += depth;
    stats.rewind_max = stats.rewind_max.max(depth);
}

/// Hands the live world its ticks not stepped yet (to the tick made), to
/// step beside the frame; with none, a rewind waiting to be shown is shown.
/// Nothing steps before the clocks start (after a resume: from the held
/// snapshot, `rebase_now`).
fn send_beside(session: &mut Session, now: NetTime) {
    let clock = session.clocks.predicted_at(now);
    let Some(play) = session.play.as_mut() else {
        return;
    };
    if !play.started {
        return;
    }
    play.sent_clock = clock;
    if session.beside.away() || play.stepped >= play.made {
        if !session.beside.away() {
            finish_rewind(session, Vec::new());
        }
        return;
    }
    let Some(live) = play.world.take() else {
        return;
    };
    let ticks = (play.stepped + 1..=play.made)
        .map(|tick| {
            (
                tick,
                play.input(session.seat, tick),
                session.rate.msec(tick),
            )
        })
        .collect();
    session.beside.send(Steps {
        generation: play.generation,
        live,
        ticks,
        #[cfg(feature = "probes")]
        die: std::mem::take(&mut session.die.1),
    });
}

/// The steps sent beside the last frame, home: the world, this seat's body
/// at each tick, and what is shown. Steps made for another world bring
/// nothing but the world, which a rewind replaces. A step thread that died
/// took the world with it: prediction starts again from the newest
/// authority snapshot.
fn land_beside(session: &mut Session, now: NetTime) {
    if let Some(play) = session.play.as_mut() {
        play.shown_clock = play.sent_clock;
    }
    let away = session.beside.away();
    let Some(stepped) = session.beside.land() else {
        if away && let Some(play) = session.play.as_mut() {
            play.world = None;
            if play.started && session.running {
                rebase_now(session, now);
            }
        }
        return;
    };
    let shown_here = session.is_same_spot(stepped.live.spot(), session.view());
    let Some(play) = session.play.as_mut() else {
        return;
    };
    if stepped.generation != play.generation {
        // Kept only while this world has none (a hold's): a rewind
        // replaces it before anything steps it again. The world of a cell
        // that is not shown any more is not kept.
        if play.world.is_none() && shown_here {
            if let Some(last) = stepped.snapshots.last() {
                play.stepped = last.snapshot.tick;
            }
            play.world = Some(stepped.live);
        }
        return;
    }
    if let (Some(last), Some(own)) = (stepped.snapshots.last(), play.own_id) {
        let level = stepped.live.world.level();
        play.drives = level.steers(&last.snapshot, own);
    }
    play.world = Some(stepped.live);
    for made in &stepped.snapshots {
        play.stepped = made.snapshot.tick;
        remember(play, made);
    }
    // The clock keeps a larger margin for a player who steers a vehicle.
    session.clocks.set_drives(play.drives);
    finish_rewind(session, stepped.snapshots);
}

/// Shows the new predictions: a rewind's waiting (`Play::pending`) and the
/// steps that followed it, together, its correction with them; or the
/// steps alone.
fn finish_rewind(session: &mut Session, landed: Vec<Framed>) {
    let Some(play) = session.play.as_mut() else {
        return;
    };
    let Some(pending) = play.pending.take() else {
        let mut fits = landed
            .last()
            .is_none_or(|last| session.look_from(last.spot));
        let landed = session.in_view(landed);
        let Some(play) = session.play.as_mut() else {
            return;
        };
        for snapshot in landed {
            if let Some(kept) = &mut session.kept {
                kept.predicted.push(snapshot.clone());
            }
            match std::mem::replace(&mut fits, true) {
                true => play.predicted.push_shared(snapshot),
                false => play.predicted = Presented::shared(snapshot),
            }
        }
        return;
    };
    let tick = pending.base.snapshot.tick;
    let base_spot = pending.base.spot;
    let mut shown = pending.snapshots;
    shown.extend(landed);
    session.look_from(shown.last().map_or(base_spot, |last| last.spot));
    let shown = session.in_view(shown);
    let base = session.in_view(vec![pending.base]).pop();
    let Some(play) = session.play.as_mut() else {
        return;
    };
    // The same two ticks as before, blended the same: only a real
    // difference moves what is drawn.
    let alpha = play.predicted.alpha();
    let pair = |a: &Arc<Snapshot>, b: &Arc<Snapshot>| {
        let mut presented = Presented::shared(a.clone());
        presented.push_shared(b.clone());
        presented
    };
    // Without an earlier tick in the same frame there is one snapshot to show.
    play.predicted = match (shown.as_slice(), &base) {
        ([], Some(base)) if play.predicted.previous().tick + 1 == tick => {
            pair(play.predicted.previous_shared(), base)
        }
        ([], Some(base)) => Presented::shared(base.clone()),
        ([], None) => return,
        ([only], Some(base)) if only.tick == tick + 1 => pair(base, only),
        ([only], _) => Presented::shared(only.clone()),
        ([.., previous, current], _) => pair(previous, current),
    };
    play.predicted.set_alpha(alpha);
    if let Some(kept) = &mut session.kept {
        kept.predicted.extend(shown);
    }
    if let Some(moved) = pending.moved.filter(|moved| *moved != [0.0; 3]) {
        let error: [f32; 3] = std::array::from_fn(|axis| play.correction[axis] + moved[axis]);
        let length = error.iter().map(|e| e * e).sum::<f32>().sqrt();
        if length < DEADZONE_UNITS {
            play.correction = [0.0; 3];
        } else {
            let stats = &mut session.stats;
            stats.corrections += 1;
            if stats.correction_log.len() < LOGGED {
                let units = moved.iter().map(|axis| axis * axis).sum::<f32>().sqrt();
                let metres = units / UNITS_PER_METRE;
                stats.correction_log.push(Corrected { tick, metres });
            }
            if length > SNAP_UNITS {
                stats.snapped += 1;
                play.correction = [0.0; 3];
            } else {
                play.correction = error;
            }
        }
    }
}

/// Keeps this seat's avatar as predicted at the snapshot's tick.
fn remember(play: &mut Play, made: &Framed) {
    let Some(own) = OwnTick::of(made, play.own_id, &play.predicted_motion_mods) else {
        return;
    };
    while (play.history.back()).is_some_and(|last| last.tick >= own.tick) {
        play.history.pop_back();
    }
    play.history.push_back(own);
    while play.history.len() > OWN {
        play.history.pop_front();
    }
}

/// Makes the commands of the ticks the predicted clock passed, one each,
/// and queues the ones the host has not acked. The ticks made.
fn predict(session: &mut Session, now: NetTime, input: Command) -> u64 {
    let Some(play) = session.play.as_mut() else {
        return 0;
    };
    if !play.started {
        return 0;
    }
    let rate = session.rate;
    // Never past the horizon: the clock holds there.
    let horizon = match play.drives {
        true => DRIVER_HORIZON,
        false => HORIZON,
    };
    let limit = time_us(rate, play.authority + horizon);
    if session.clocks.predicted_at(now) > limit {
        session.clocks.predicted = limit - now.0 as i64;
        session.stats.held += 1;
    }
    let target = tick_at(rate, session.clocks.predicted_at(now));
    // After a jump ahead, the ticks passed get no command (the host steps
    // them before one could arrive) but are still predicted; the horizon
    // bounds them.
    let skip_to = target.saturating_sub(MAX_CATCH_UP);
    let offset = session.clocks.predicted;
    let remote = session.clocks.remote_at(now);
    // A frame can be shorter than a tick, and the clock can stand still for a
    // moment. A key that was down only in such a frame still counts. On a slow
    // PC the clock can stand still for longer. Then the press waits, unless the
    // host says nothing.
    let is_held_up = session.link.is_silent(now, PRESS_US);
    let unmade =
        (session.unmade.take()).filter(|(since, _)| !is_held_up || now.since(*since) <= PRESS_US);
    let (since, input) = unmade.map_or((now, input), |(since, unmade)| {
        let is_more = input.buttons & !unmade.buttons != 0
            || input.holds & !unmade.holds != 0
            || input.extra & !unmade.extra != 0;
        let since = if is_more { now } else { since };
        let input = Command {
            buttons: input.buttons | unmade.buttons,
            holds: input.holds | unmade.holds,
            extra: input.extra | unmade.extra,
            ..input
        };
        (since, input)
    });
    let commands = session.stats.commands;
    let made = make(session, target, skip_to, input, offset, Some(remote));
    if session.stats.commands == commands {
        session.unmade = Some((since, input));
    }
    // A frame that made no command (the clock held at the horizon) still
    // confirms a newer snapshot, with the commands not acked yet. The host
    // deltas against the snapshot confirmed last, and one confirmed long
    // ago leaves this side's ring.
    if made == 0 && session.news() > session.confirmed_sent {
        send_commands(session);
    }
    made
}

/// Makes prediction's commands to `target`, `input` as this seat's for each
/// tick after `skip_to` (made with the predicted clock `offset` ahead of
/// local time, while remote time stood at `remote`: its view lag), and
/// queues every command the host has not acked; the ticks are stepped
/// beside the frame (`send_beside`). The ticks made.
fn make(
    session: &mut Session,
    target: u64,
    skip_to: u64,
    input: Command,
    offset: i64,
    remote: Option<i64>,
) -> u64 {
    let Some(play) = session.play.as_mut() else {
        return 0;
    };
    let rate = session.rate;
    let mut stepped = 0;
    while play.made < target {
        let tick = play.made + 1;
        if tick <= skip_to {
            session.stats.skipped += 1;
        } else {
            let lag = remote.map_or(0, |remote| {
                ((time_us(rate, tick) - remote) / 1000).clamp(0, i64::from(u16::MAX)) as u16
            });
            play.own.push_back((tick, input, lag));
            while play.own.len() > OWN {
                play.own.pop_front();
            }
            play.offsets[(tick % 128) as usize] = (tick, offset);
            session.stats.commands += 1;
        }
        play.made = tick;
        stepped += 1;
    }
    if stepped > 0 {
        send_commands(session);
    }
    stepped
}

/// Lockstep's `make`: `command` this seat's for every tick to `target`,
/// with no view lag, queued as `make` queues them, and nothing stepped
/// (`Client::frame_to`). The ticks made.
fn queue_lockstep(session: &mut Session, target: u64, command: Command) -> u64 {
    let Some(play) = session.play.as_mut() else {
        return 0;
    };
    let mut made = 0;
    while play.made < target {
        let tick = play.made + 1;
        play.own.push_back((tick, command, 0));
        while play.own.len() > OWN {
            play.own.pop_front();
        }
        play.offsets[(tick % 128) as usize] = (tick, 0);
        session.stats.commands += 1;
        play.made = tick;
        made += 1;
    }
    if made > 0 {
        send_commands(session);
    }
    made
}

/// Which of the 8 snapshots before the confirmed one the client has too.
pub(super) fn confirmed_mask<R: Held>(ring: &ClientRing<R>, confirmed: Option<u64>) -> u8 {
    let Some(top) = confirmed else {
        return 0;
    };
    let mut mask = 0u8;
    for bit in 0..8u64 {
        if let Some(tick) = top.checked_sub(bit + 1)
            && ring.get(tick).is_some()
        {
            mask |= 1 << bit;
        }
    }
    mask
}

/// Queues every command the host has not acked, as many as fit,
/// contiguous, up to the last made.
fn send_commands(session: &mut Session) {
    let confirmed = session.news();
    let Some(play) = session.play.as_ref() else {
        return;
    };
    if session.last_commands_made == Some(play.made) && confirmed <= session.confirmed_sent {
        return;
    }
    let mut run = CommandRun::default();
    let first =
        (session.acked_through + 1).max((play.made + 1).saturating_sub(MAX_COMMANDS as u64));
    let mut from = play.made + 1;
    while from > first && play.own_command(from - 1).is_some() {
        from -= 1;
    }
    let mut is_idle_cmd = true;
    let mut newest_cmd = None;
    for tick in from..=play.made {
        if let Some((command, lag)) = play.own_entry(tick) {
            if command != command.idle() || session.last_idle_cmd != Some(command) {
                is_idle_cmd = false;
            }
            newest_cmd = Some(command);
            run.push(tick, command, lag);
        }
    }
    if run.is_empty() && confirmed <= session.confirmed_sent {
        return;
    }
    let made = play.made;
    if is_idle_cmd && !run.is_empty() {
        let tick_us = session.clocks.tick_us();
        let clocks_settled = session
            .clocks
            .predicted_error()
            .is_some_and(|e| e.abs() * 2 < tick_us)
            && session
                .clocks
                .remote_error()
                .is_some_and(|e| e.abs() * 2 < tick_us);
        if clocks_settled
            && confirmed <= session.confirmed_sent
            && let Some(last) = session.last_commands_made
            && made >= last
            && session.idle_cmds >= 16
            && made - last < 2
        {
            return;
        }
        session.idle_cmds = session.idle_cmds.saturating_add(1);
    } else if !is_idle_cmd {
        session.idle_cmds = 0;
    }
    let (kind, payload) = session.commands_frame(run);
    if session.link.queue_unreliable(kind, &payload).is_ok() {
        session.pending_newest = Some(made);
        session.last_commands_made = Some(made);
        session.last_idle_cmd = newest_cmd;
        session.confirmed_sent = confirmed;
    }
}

/// Frames in a row naming a baseline this side does not hold before it
/// asks the host for a keyframe (a baseline lost for good: the host kept
/// deltas against one that left the ring).
const UNBASED_RESYNC: u32 = 16;

/// A frame named `baseline`, a snapshot not held: after `UNBASED_RESYNC`
/// in a row, a keyframe is asked for. A baseline newer than every snapshot
/// held is a keyframe the host pinned and is still sending (reliably, so
/// it comes). Such a frame is not counted. Asking again would make the
/// host pin a newer keyframe, and a keyframe that takes longer to arrive
/// than `UNBASED_RESYNC` frames would never be the one the frames name.
fn lost_baseline(session: &mut Session, baseline: u64) {
    let Received { ring, unbased, .. } = &mut session.bases;
    if lost_for_good(ring, unbased, baseline) {
        session.ask_keyframe();
    }
}

/// Counts a frame whose baseline `ring` does not have in `unbased`, and
/// returns whether it is lost for good (`lost_baseline`).
fn lost_for_good<R: Held>(ring: &ClientRing<R>, unbased: &mut u32, baseline: u64) -> bool {
    if (ring.newest()).is_none_or(|newest| baseline > newest.tick()) {
        return false;
    }
    *unbased += 1;
    *unbased >= UNBASED_RESYNC
}

/// Confirms the newest snapshot rebuilt when no commands frame will (not
/// playing yet, or stopped for an install): the host deltas against what
/// a client confirmed, and a baseline never confirmed ages out of the
/// client's ring.
fn confirm_idle(session: &mut Session, now: NetTime) {
    if session.playing() || !session.has_idle_news(now) {
        return;
    }
    let (kind, payload) = session.commands_frame(CommandRun::default());
    if session.link.queue_unreliable(kind, &payload).is_ok() {
        session.told_idle_news(now);
    }
}

/// Sets both presentations' blends for `now`, and moves the remote one to
/// the snapshots around remote time.
fn present(session: &mut Session, now: NetTime, elapsed: i64) {
    let rate = session.rate;
    let remote = session.clocks.remote_at(now);
    let (before, after, version) = session.draw(remote);
    let Some(play) = session.play.as_mut() else {
        return;
    };
    if !play.started {
        return;
    }
    // The ticks shown were stepped beside the last frame, from commands it
    // made: blended by its clock against the newest tick shown, as the
    // clock then stood against the tick it made. Against this frame's
    // clock and tick the blend would move by the ticks made since, a
    // tick back and forth from frame to frame; against the world's tick,
    // by a landed rewind's until its steps show.
    let shown = play.predicted.current().tick;
    let (from, to) = (time_us(rate, shown), time_us(rate, shown + 1));
    play.predicted.set_alpha(
        ((play.shown_clock - from) as f64 / (to - from).max(1) as f64).clamp(0.0, 1.0) as f32,
    );

    match (before, after) {
        (Some(a), Some(b)) => {
            play.starving = false;
            let (from, to) = (time_us(rate, a.tick), time_us(rate, b.tick));
            if play.remote_pair != (a.tick, b.tick, version) {
                play.remote_pair = (a.tick, b.tick, version);
                let mut shown = Presented::shared(a);
                shown.push_shared(b);
                play.remote = shown;
            }
            play.remote
                .set_alpha(((remote - from) as f64 / (to - from).max(1) as f64) as f32);
        }
        (Some(newest), None) => {
            session.stats.starved_frames += 1;
            if !play.starving {
                play.starving = true;
                session.stats.starvations += 1;
                session.clocks.starve(now);
            }
            if play.remote_pair != (newest.tick, newest.tick, version) {
                play.remote_pair = (newest.tick, newest.tick, version);
                play.remote = Presented::shared(newest);
            }
            play.remote.set_alpha(1.0);
        }
        (None, Some(oldest)) => {
            if play.remote_pair != (oldest.tick, oldest.tick, version) {
                play.remote_pair = (oldest.tick, oldest.tick, version);
                play.remote = Presented::shared(oldest);
            }
            play.remote.set_alpha(1.0);
        }
        (None, None) => {}
    }

    // The correction decays (drawing only).
    if play.correction != [0.0; 3] && elapsed > 0 {
        let length = play.correction.iter().map(|e| e * e).sum::<f32>().sqrt();
        if length < DEADZONE_UNITS {
            play.correction = [0.0; 3];
        } else {
            let half_life = if length < LARGE_CORRECTION_UNITS {
                FAST_HALF_LIFE_US
            } else {
                SLOW_HALF_LIFE_US
            };
            let keep = 0.5f32.powf(elapsed as f32 / half_life);
            play.correction = play.correction.map(|axis| axis * keep);
            let after = play.correction.iter().map(|e| e * e).sum::<f32>().sqrt();
            if after < DEADZONE_UNITS {
                play.correction = [0.0; 3];
            }
        }
    }
}

/// Removes queued `ClientEvent::ModNotices` events whose scene epoch does not
/// match `epoch`, counting every dropped notice in `stats.other_epoch_notices`.
fn drop_stale_mod_notices(events: &mut VecDeque<ClientEvent>, stats: &mut ClientStats, epoch: u16) {
    events.retain(|event| match event {
        ClientEvent::ModNotices {
            epoch: notice_epoch,
            notices,
            ..
        } if *notice_epoch != epoch => {
            stats.other_epoch_notices += notices.len() as u64;
            false
        }
        _ => true,
    });
}
