//! The host's half of the session. It owns no world: the authority loop
//! asks it for each tick's commands (`commands_for`), steps the world,
//! and hands it the snapshot (`stepped`); it answers every connection.
//!
//! **Seats and commands (D8, D19).** A connection occupies a seat. Its
//! commands wait by tick; the step of tick `t` takes the seat's command
//! for `t`, or repeats the seat's last command for up to
//! `SUBSTITUTE_TICKS`, or else gives it its idle command: the view and
//! selections of the last command it sent, nothing moved or pressed. The
//! idle command outlives an install and a hold (which drop the commands
//! made before them) and goes with the occupant, so a seat has a command
//! every tick from its first until its connection ends: in the world, a
//! seat with none has left (`sim::drivers`), not merely gone quiet, been
//! held or still be loading. A command that comes after the step of its
//! tick began is late. It is counted, and the seat's next commands make up
//! for it (`SeatState::take_late`): a button that was pressed in it is
//! pressed in the next one, and it is the one that is repeated. So a press
//! counts once, also when the button stays down over several late commands.
//! Packets can change their order, so each late command is compared with the
//! commands before and after it. What comes more than `PRESS_US` late is
//! dropped, but only when it was on its way for so long too (`Link::age_us`).
//! The clock of a slow PC can be seconds behind the host, and then every
//! command is that late although the player made it just now. What
//! `commands_for` returns is what the authority applied,
//! substitutes and these presses included: the recorder records exactly it.
//!
//! **Slack and the clock (D9).** Each command's slack is how long before
//! its tick was stepped it came, measured at the step (`stepped`); a late
//! one's is negative, how long after. `Clock` frames report the least
//! since the last one.
//!
//! **Snapshots (D6, D7).** Every stepped snapshot goes into one ring
//! shared by every connection; each connection gets a frame every
//! `every` ticks, a delta against the snapshot it last confirmed, or
//! against a pinned one it will surely have (the keyframe sent to it, or
//! an install's result, which it computes itself). A connection with
//! neither gets a keyframe over the reliable channel. Frames too large
//! for one datagram go in up to `MAX_FRAGMENTS`; larger still, reliably,
//! and a keyframe or such a frame of more than one part goes in parts
//! (`parts`). A connection gets no delta before it has the snapshot the
//! delta is made against.
//! A connection whose loss passes 10% for 2 s, or whose round trip
//! doubles its least, gets snapshots half as often (to every fourth
//! tick); after 5 s clean, twice as often again. Frames against one
//! baseline are encoded once per tick and shared.
//!
//! **Installs (D13).** `installing` stops the world after a tick and
//! sends every client that tick's snapshot with the request; `installed`
//! starts the new epoch with the install's result and sends the
//! announcement; `can_step` holds the world until every client has
//! loaded or `load_wait_us` has passed, then resumes it. A client that
//! cannot compute the result gets its keyframe right after the
//! announcement, while it builds the level. The others wait for that
//! keyframe at most `KEYFRAME_WAIT_US`. A client still
//! loading is a late loader; a client joining meanwhile waits for the
//! resume, then joins as any other. Players' actions name objects by their
//! index in the module, so those waiting are dropped when an install
//! starts and when it commits, none is taken while it loads, and none from
//! a player not loaded in the current epoch.
//!
//! **Save copies (I30 P17).** `save_copy` queues a blob (a save the host's
//! game packed; opaque here) for every joined player but one. Each
//! connection sends it as `SaveCopy` parts of `SAVE_PART`, the next only
//! when its reliable window is empty, so an install or a notice queued
//! after waits one part at most. A copy over `MAX_SAVE_PARTS` parts is
//! refused; a player with `MAX_QUEUED_COPIES` waiting is left out.

mod cells;
mod cells_job;
mod contacts;
mod jobs;
mod places;
mod ports;
mod throttle;
mod view;

use std::collections::{BTreeMap, BTreeSet, HashMap, VecDeque};
use std::fmt;
use std::net::SocketAddr;
use std::sync::Arc;

use sim::action::Action;
use sim::{Announcement, CellId, Command, Parts, PauseRule, Seat, Snapshot, TickInput, TickRate};

pub use cells::{CellAbout, CellView, CellsStep, GroupMove, Kept, LEAVE_US};
#[cfg(feature = "probes")]
pub use contacts::probes as contacts_probes;
pub use jobs::{EncodeJob, EncodedJob};
pub use throttle::LEAST_RATE;

use self::cells::{HostCells, SeatCells};
use self::jobs::{Finished, Work};
use self::throttle::Throttle;
use self::view::SeatView;
use super::PRESS_US;
use super::cells_msg::CellCommands;
use super::cells_rows::TooLarge;
use super::clock::time_us;
use super::contacts::SeatContacts;
use super::msg::{
    ClockReport, CommandRun, Commands, FRAGMENT, Fragment, InstallRequest, LevelRequest,
    MAX_FRAGMENTS, MAX_MOD_NOTICES_PER_BATCH, MAX_SAVE_PARTS, Message, SAVE_PART, SavePart,
    Welcome, put_cell_seats, put_payload_body_for, put_payload_head,
};
use super::parts::{Kind, Large, MAX_PARTS, PART, Sender, whole_limit};
use crate::codec::{
    Check, Confirmed, FrameHeader, MAX_DELTA, SERVER_RING, ServerRing, Stepped, encode_cell,
    encode_frame, encode_parts_frame, parts_with,
};
use crate::handshake::{self, Credentials, Refusal};
use crate::link::{self, Link};
use crate::wire::{self, Class, frame};
use crate::{NetTime, Peer};

/// Ticks a missing command is replaced by the seat's last one (128 ms).
pub const SUBSTITUTE_TICKS: u32 = 16;
/// The same for a seat whose commands come late (256 ms). The commands of one
/// long frame come together, and the next ones only after the next frame. A
/// button that stays down is down until then.
const LATE_SUBSTITUTE_TICKS: u32 = 32;
/// How long the seat of a player who timed out waits for its token.
pub const RECONNECT_US: u64 = 60_000_000;
/// How long a connection must have been quiet (nothing taken from it)
/// before its seat's token, from another connection, takes it over:
/// ten of the link's keepalives (`link::KEEPALIVE_US`, which a live peer
/// sends at the least), a fifth of its timeout. A player who is heard
/// keeps its seat against anyone who saw the token (tokens travel in
/// clear); one coming back from a new address finds its old connection
/// quiet, since it stopped sending when it lost the host.
pub const TAKEOVER_QUIET_US: u64 = 1_000_000;
/// The most save copies waiting for one player; a save past that does not
/// go to them (`CopySent::left_out`, which the caller logs).
pub const MAX_QUEUED_COPIES: usize = 4;
/// The addresses whose join requests were told (`ServerEvent::Asked`)
/// kept, so a player's Hello sent again is not told again.
const ASKED_KEPT: usize = 64;

/// A save copy on its way to one player, a part at a time.
#[derive(Debug, Clone)]
struct Outbound {
    copy: u32,
    blob: Arc<[u8]>,
    next: usize,
}

/// Where a save copy goes: the seats it is queued for, and those left out
/// with `MAX_QUEUED_COPIES` already waiting.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CopySent {
    pub to: Vec<Seat>,
    pub left_out: Vec<Seat>,
}

/// Why a save copy goes to no one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CopyRefusal {
    Empty,
    TooLarge { len: usize, max: usize },
}

impl fmt::Display for CopyRefusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            CopyRefusal::Empty => f.write_str("an empty save"),
            CopyRefusal::TooLarge { len, max } => {
                write!(f, "{len} bytes: a copy holds at most {max}")
            }
        }
    }
}

/// A seat kept for a player who timed out: taken back by a connection
/// naming `token` before `until`.
#[derive(Debug, Clone, Copy)]
struct Reserved {
    key: SeatKey,
    seat: Seat,
    until: NetTime,
    /// The player never had this seat, and has no character yet.
    is_new: bool,
    /// When the player left. It is 0 for a player who has not been here since the server started.
    since: NetTime,
}

/// What a server keeps of a seat's token when the player has no connection. It is a hash,
/// so whoever reads a database or a ship on its way cannot take the seat with it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct SeatKey(pub [u8; 16]);

impl SeatKey {
    /// The key of `token`. There is none for 0, which stands for no token on the wire.
    pub fn of(token: u64) -> Option<SeatKey> {
        let hash = blake3::derive_key("kjk-net seat key", &token.to_le_bytes());
        let mut key = [0; 16];
        key.copy_from_slice(&hash[..16]);
        (token != 0).then_some(SeatKey(key))
    }
}

/// A seat that is kept until this moment is kept for good.
pub const FOR_GOOD: NetTime = NetTime(u64::MAX);

/// A player who was sent to another server.
struct SentAway {
    key: SeatKey,
    to: SocketAddr,
    until: NetTime,
}

/// How long a server remembers where it sent a player. A player who did not hear it joins
/// again within this time and is told once more. `Server::send_player_away_until` can remember
/// it for longer.
pub const SENT_AWAY_US: u64 = 60_000_000;
/// Commands kept per seat, by tick.
pub const SEAT_BUFFER: usize = 96;
/// The longest snapshot interval the adaptive rate goes to.
pub const MAX_EVERY: u8 = 8;
/// Snapshot interval when all seats are idle and world state hasn't changed (~31 Hz).
const IDLE_EVERY: u8 = 8;
/// Consecutive unchanged idle ticks before throttling snapshot cadence.
const IDLE_TICKS: u32 = 64;
/// Rungs of the adaptive snapshot interval ladder (125 / n Hz).
const EVERY_LADDER: [u8; 6] = [1, 2, 3, 4, 6, 8];
/// Spacing between queued multi-fragment snapshot datagrams on a connection.
const FRAGMENT_PACE_US: u64 = 2_000;
/// Loss over which a connection's snapshots slow down (parts per million).
const SLOW_LOSS_PPM: u64 = 100_000;
/// The window loss and round trips are judged over.
const WINDOW_US: u64 = 2_000_000;
/// How long a clean link lasts before the interval halves.
const FAST_AFTER_US: u64 = 5_000_000;

/// How the host runs its session.
#[derive(Debug, Clone)]
pub struct ServerConfig {
    /// The world's seats (connections occupy them).
    pub seats: u8,
    pub rate: TickRate,
    /// Snapshots every this many ticks over a network (1 to `MAX_EVERY`;
    /// 2 is the default); in-process peers get every tick.
    pub every: u8,

    pub link: link::Config,
    /// How long after an install the world waits for loaders.
    pub load_wait_us: u64,
    /// Keys the handshake's cookies (from the OS's randomness).
    pub secret: [u8; 32],
    /// The join password's key: none lets in any client of the same build
    /// and data.
    pub join_key: Option<handshake::JoinKey>,
    /// The host's build and data, which clients must match.
    pub credentials: Credentials,
    /// The stance sets the host plays, each by name and digest. A client
    /// refused for the stance entry of `credentials` is told these
    /// (`Refusal::stances`).
    pub stances: Vec<(String, [u8; 32])>,
    /// The host's collision, which every client builds its levels with
    /// (`Welcome::collision`).
    pub collision: u8,
    /// Minimum percent (1..=100) of joined clients loaded before stepping after an
    /// install when `seats > 4`; ignored (`100%`) when `seats <= 4`.
    pub quorum_percent: u8,
}

/// Per-mod `mod_components` byte threshold above which the server emits a
/// rate-limited `ServerEvent::ModComponentBudget` warning (Phase 2B.4).
pub const MOD_COMPONENT_FRAME_WARN_BYTES: usize = 1024;
/// Maximum number of reliable control messages held in a connection's retry
/// queue when the link's reliable window is full.
pub const MAX_CONTROL_QUEUE: usize = 64;
/// Maximum time (µs) a connection's control queue may stay blocked before the
/// host drops the guest.
pub const CONTROL_STALL_US: u64 = 4_000_000;
/// The shortest time between two keyframes a player asks for.
const KEYFRAME_EVERY_US: u64 = 2_000_000;
/// How long after an install the players who loaded wait for one who still
/// downloads the install's keyframe.
const KEYFRAME_WAIT_US: u64 = 6_000_000;
/// The most actions of one player that wait for the next tick.
pub const MAX_WAITING_ACTIONS: usize = 320;

/// What a player reads whose pause the project does not allow.
const NO_PAUSES: &str = "This game cannot be paused.";
/// What a player reads who wants to rest or wait where nobody can.
const NO_WAITS: &str = "Nobody can move the clock of this world forward.";
/// What a player reads who wants to do what only the host can, on a server without a host.
const NO_HOST: &str = "Only a host can do this, and nobody hosts this server.";
/// What a guest reads when only the host can pause the game.
const NOT_THE_HOST: &str = "Only the host can pause this game or end the pause.";

/// Whether one more `action` of `seat` may wait. One `Resume` always may, because
/// in a break the others wait until it comes.
fn has_room(waiting: &[(Seat, Action)], seat: Seat, action: &Action) -> bool {
    let own = || waiting.iter().filter(|(of, _)| *of == seat);
    own().count() < MAX_WAITING_ACTIONS
        || (*action == Action::Resume && own().all(|(_, other)| *other != Action::Resume))
}

/// Drops the actions of each player over [`MAX_WAITING_ACTIONS`], the newest
/// first. A host calls this for the actions that wait for the end of a break.
/// It takes them out of the server in every tick that the break lets through,
/// so the server's own limit does not count them. The host's own reports that
/// a cell is ready always stay.
pub fn limit_waiting(actions: &mut Vec<(Seat, Action)>) {
    let mut waiting: BTreeMap<Seat, usize> = BTreeMap::new();
    actions.retain(|(seat, action)| {
        if matches!(action, Action::CellReady { .. }) {
            return true;
        }
        let count = waiting.entry(*seat).or_default();
        *count += 1;
        *count <= MAX_WAITING_ACTIONS
    });
}

/// Maximum in-flight reliable messages on a connection below which mod notices
/// may still be queued (half of `link::MAX_IN_FLIGHT`).
pub const MOD_NOTICE_MAX_IN_FLIGHT: usize = link::MAX_IN_FLIGHT / 2;
/// Maximum in-flight reliable window bytes on a connection below which mod
/// notices may still be queued (half of `link::MAX_WINDOW_BYTES`).
pub const MOD_NOTICE_MAX_WINDOW_BYTES: usize = link::MAX_WINDOW_BYTES / 2;
/// Minimum interval (µs) between `ServerEvent::ModNoticesDropped` reports per seat.
const MOD_NOTICE_DROP_LOG_US: u64 = 1_000_000;

fn is_power_of_ten(mut count: u64) -> bool {
    while count >= 10 && count.is_multiple_of(10) {
        count /= 10;
    }
    count == 1
}

/// What happened, for the host's log.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ServerEvent {
    /// A client occupies a seat.
    Joined {
        peer: Peer,
        seat: Seat,
        name: String,
    },
    /// A client is loaded in an epoch (joined, or installed).
    Loaded { peer: Peer, epoch: u16 },
    /// A client's install result differs from the host's: a determinism
    /// bug (it gets a keyframe).
    InstallDiffers { peer: Peer, epoch: u16 },
    /// A player's join request reached the host (its first Hello the host
    /// answered, once per address among the last `ASKED_KEPT`): the host's
    /// log then shows that the player's packets arrive.
    Asked { peer: Peer },
    /// A handshake was refused.
    Refused { peer: Peer, refusal: Refusal },
    /// A connection ended.
    Left {
        peer: Peer,
        seat: Seat,
        why: Refusal,
    },
    /// The world resumed after an install; the peers not loaded yet.
    Resumed { tick: u64, late: Vec<Peer> },
    /// A player came into the co-op lobby, in slot `slot` (its seat).
    LobbyJoined { slot: usize, name: String },
    /// The player in lobby slot `slot` left before the game started.
    LobbyLeft { slot: usize },
    /// The player in lobby slot `slot` asks for `pick` (the story's
    /// character or a companion), and whether they asked to swap with the
    /// player who has it.
    LobbyChoose {
        slot: usize,
        pick: ::session::lobby::Pick,
        swap: bool,
    },
    /// The player in lobby slot `slot` set their Ready mark.
    LobbyReady { slot: usize, on: bool },
    /// The player in lobby slot `slot` reported its client-only mod IDs after join.
    LobbyClientMods { slot: usize, mods: Vec<String> },
    /// A connection in this process moved from seat `from` to seat `to`:
    /// the host's own player took the first seat, which its player left
    /// (`Server::begin` gave the host another seat, and nobody keeps the
    /// first one any more).
    Moved { peer: Peer, from: Seat, to: Seat },
    /// One mod's `all_peers` component sections exceeded
    /// `MOD_COMPONENT_FRAME_WARN_BYTES` on a snapshot frame (rate-limited at
    /// powers of ten: 1, 10, 100, ...).
    ModComponentBudget {
        mod_id: String,
        bytes: usize,
        limit: usize,
        count: u64,
    },
    /// Discrete mod notices were dropped for `seat` because its reliable window
    /// reached the half-full notice limit (reported at most once per second per
    /// seat).
    ModNoticesDropped {
        peer: Peer,
        seat: Seat,
        dropped: u64,
    },
    /// An active cell has more portals or creatures than a session can have, so
    /// no player is sent it (`cells_rows::fits`).
    CellRefused { cell: CellId, why: TooLarge },
}

/// The co-op lobby before the world exists: players gather, and no one is
/// welcomed until `Server::begin`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Lobby {
    Gathering,
    /// The host pressed Start: each player has been told, and the world is
    /// loading.
    Starting,
}

/// One seat's input buffer.
#[derive(Debug, Clone)]
struct SeatState {
    occupant: Option<Peer>,
    /// Commands waiting, by tick modulo `SEAT_BUFFER`.
    waiting: Vec<Option<Waiting>>,
    /// The ticks that began, by tick modulo `SEAT_BUFFER`, and whether the
    /// seat's own command was missing in them (a late one then counts).
    applied: Vec<Option<Applied>>,
    /// The newest command of the seat's own, with its view lag.
    last: Option<(Command, u16)>,
    /// What the seat applies with no command of its own nor one to repeat
    /// (`Command::idle` of its last own one); kept across `clear`, gone
    /// with the occupant (`vacate`). A save that is loaded brings its own
    /// (`resume`).
    idle: Option<Command>,
    /// Ticks in a row without the seat's own command.
    missing: u32,
    /// The newest command of the seat came late.
    is_late: bool,
    /// Presses of late commands, for the next command applied.
    pressed: Buttons,
    /// What was down in each command that came, with its tick, by tick modulo
    /// `SEAT_BUFFER`.
    heard: Vec<Option<(u64, Buttons)>>,
}

/// What a late command changes (`SeatState::hear`).
#[derive(Debug, Clone, Copy)]
struct Late {
    pressed: Buttons,
    /// No command for a later tick came before it.
    is_newest: bool,
}

/// The buttons that are down in a command.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
struct Buttons {
    buttons: u16,
    holds: u16,
    extra: u64,
}

impl Buttons {
    /// How the player holds the weapon (`Command::idle`) is no button.
    fn of(command: &Command) -> Buttons {
        Buttons {
            buttons: command.buttons,
            holds: command.holds & !command.idle().holds,
            extra: command.extra,
        }
    }

    /// Those that are not down in `before`.
    fn since(self, before: Buttons) -> Buttons {
        Buttons {
            buttons: self.buttons & !before.buttons,
            holds: self.holds & !before.holds,
            extra: self.extra & !before.extra,
        }
    }

    fn press(&mut self, more: Buttons) {
        self.buttons |= more.buttons;
        self.holds |= more.holds;
        self.extra |= more.extra;
    }
}

/// A command waiting for its tick, with its view lag and when it came.
#[derive(Debug, Clone, Copy)]
struct Waiting {
    tick: u64,
    command: Command,
    lag: u16,
    arrived: NetTime,
}

#[derive(Debug, Clone, Copy)]
struct Applied {
    tick: u64,
    missed: bool,
    /// When the seat's own command came, and when its tick was stepped.
    arrived: Option<NetTime>,
    stepped_at: Option<NetTime>,
}

impl SeatState {
    fn new() -> SeatState {
        SeatState {
            occupant: None,
            waiting: vec![None; SEAT_BUFFER],
            applied: vec![None; SEAT_BUFFER],
            last: None,
            idle: None,
            missing: 0,
            is_late: false,
            pressed: Buttons::default(),
            heard: vec![None; SEAT_BUFFER],
        }
    }

    /// Forgets every command (an install, a hold) but the idle one.
    fn clear(&mut self) {
        self.waiting.fill(None);
        self.applied.fill(None);
        self.last = None;
        self.missing = 0;
        self.is_late = false;
        self.pressed = Buttons::default();
        self.heard.fill(None);
    }

    /// The world of a save comes into play, with `body` as the seat's character.
    /// Until the first command of its own, the seat looks where the save has it
    /// look, and not where the player looked before the load.
    fn resume(&mut self, body: Option<&sim::EntityState>) {
        self.idle = body.and_then(|body| {
            let (player, fighter) = (body.player.as_ref()?, body.fighter.as_ref()?);
            Some(Command {
                angles: player.command_angles,
                aim: player.command_aim,
                ..fighter.last_command.idle()
            })
        });
    }

    /// Notes that the seat's command for `tick` came. No when it came before.
    fn note(&mut self, tick: u64, command: &Command) -> bool {
        let heard = &mut self.heard[(tick % SEAT_BUFFER as u64) as usize];
        if heard.is_some_and(|(heard, _)| tick <= heard) {
            return false;
        }
        *heard = Some((tick, Buttons::of(command)));
        true
    }

    /// Notes a command that came after the step of its tick began. `None` when
    /// it came before.
    ///
    /// What was pressed in it is down in it and not in the command before it.
    /// Packets can change their order, so the command after it can be here
    /// already. What is down there too was pressed when that one came.
    fn hear(&mut self, tick: u64, command: &Command) -> Option<Late> {
        if !self.note(tick, command) {
            return None;
        }
        let down_in = |tick: u64| {
            let heard = self.heard[(tick % SEAT_BUFFER as u64) as usize];
            heard
                .filter(|(heard, _)| *heard == tick)
                .map(|(_, down)| down)
        };
        let span = SEAT_BUFFER as u64;
        let before = (tick.saturating_sub(span - 1)..tick)
            .rev()
            .find_map(down_in);
        let after = (tick + 1..tick + span).find_map(down_in);
        let known = [before, after].map(|down| down.unwrap_or_else(Buttons::default));
        Some(Late {
            pressed: Buttons::of(command).since(known[0]).since(known[1]),
            is_newest: after.is_none(),
        })
    }

    /// Takes a command that came after the step of its tick began. The next
    /// command applied has its presses too, also when a later one in the same
    /// packet let the button go. Until a command comes in time, the newest late
    /// one is repeated. So a button that stays down is down without a gap and is
    /// not pressed a second time.
    fn take_late(&mut self, command: &Command, lag: u16, late: Late) {
        self.pressed.press(late.pressed);
        if late.is_newest {
            self.last = Some((*command, lag));
            self.idle = Some(command.idle());
            self.missing = 0;
            self.is_late = true;
        }
    }

    /// Forgets every command, the idle one too, for `occupant` (a new one,
    /// or none).
    fn vacate(&mut self, occupant: Option<Peer>) {
        self.clear();
        self.idle = None;
        self.occupant = occupant;
    }
}

/// A baseline a connection surely holds: a snapshot and the seat commands
/// its payload carried.
#[derive(Debug, Clone)]
struct Base {
    stepped: Stepped,
    commands: Arc<TickInput>,
    /// `true` when seeded by `installed()` before the client confirmed or
    /// rebuilt it; `false` when sent on the reliable channel as a keyframe.
    from_install: bool,
}

/// The bytes that the server sent to players on other computers for each mod, all of them
/// together, before the compression.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ModTraffic {
    /// Changed components and shared values, by the mod's id.
    pub state: BTreeMap<String, u64>,
    /// Notices, by the mod's index.
    pub notices: BTreeMap<u16, u64>,
}

/// The encoding of one player's snapshot in the classic form.
#[derive(Debug)]
struct ClassicJob {
    peer: Peer,
    conn_id: u64,
    job_id: u64,
    seat: Seat,
    only_seat: Option<Seat>,
    filter_view: bool,
    base_view: Option<(u64, Arc<Parts>)>,
    entity_skips: BTreeMap<u32, u8>,
    epoch: u16,
    encode_gen: u64,
    newest: Stepped,
    base: Option<Base>,
    applied_now: Arc<TickInput>,
    since_us: u64,
    every: u8,
    /// The player runs in the host's process.
    own: bool,
    /// What the host added for the player.
    view: Option<Arc<SeatView>>,
    /// `newest` before it was split, if the host still has it.
    whole: Option<Arc<Snapshot>>,
}

impl ClassicJob {
    fn is_keyframe(&self) -> bool {
        self.base.is_none()
    }

    /// `parts` of the newest snapshot without what the player may not know of.
    /// None when nothing is hidden from the player.
    fn told(&self, parts: &Parts) -> Option<Parts> {
        let view = self.view.as_ref()?;
        view.told(&self.newest, self.whole.as_deref(), parts)
    }

    /// Encodes and compresses the snapshot frame without holding any lock.
    fn run(self) -> ClassicDone {
        let mut frame = Vec::new();
        let (filtered_view, selected_entities, skipped_entities) =
            if let Some((base_tick, base_parts)) = &self.base_view {
                let (filtered, selected_entities, skipped_entities) = filter_parts_for_seat(
                    self.seat,
                    self.newest.tick,
                    self.every,
                    &self.newest,
                    base_parts,
                    &self.entity_skips,
                    self.view.as_deref(),
                );
                let filtered = Arc::new(self.told(&filtered).unwrap_or(filtered));
                encode_parts_frame(
                    self.epoch,
                    self.newest.tick,
                    &filtered,
                    Some((*base_tick, base_parts.as_ref())),
                    &mut frame,
                );
                (Some(filtered), selected_entities, skipped_entities)
            } else if let Some(told) = self.told(self.newest.parts()) {
                encode_parts_frame(self.epoch, self.newest.tick, &told, None, &mut frame);
                (Some(Arc::new(told)), Vec::new(), Vec::new())
            } else {
                encode_frame(
                    self.epoch,
                    &self.newest,
                    self.base.as_ref().map(|base| &base.stepped),
                    &mut frame,
                );
                let view = self
                    .filter_view
                    .then(|| Arc::clone(self.newest.shared_parts()));
                (view, Vec::new(), Vec::new())
            };
        let payload = self.payload(&frame);
        let payload = if payload.len() > whole_limit(self.own, self.is_keyframe()) && !self.own {
            self.cell(filtered_view.as_deref())
        } else {
            Encoded::Whole(payload)
        };
        ClassicDone {
            peer: self.peer,
            conn_id: self.conn_id,
            job_id: self.job_id,
            epoch: self.epoch,
            encode_gen: self.encode_gen,
            newest: self.newest,
            base_tick: self.base.map(|base| base.stepped.tick),
            filtered_view,
            selected_entities,
            skipped_entities,
            applied_now: self.applied_now,
            frame_bytes: frame,
            payload,
        }
    }

    /// The seats' commands that the player has with the baseline.
    fn base_commands(&self) -> TickInput {
        (self.base.as_ref()).map_or_else(TickInput::default, |base| (*base.commands).clone())
    }

    /// The classic payload of `frame`.
    fn payload(&self, frame: &[u8]) -> Vec<u8> {
        let mut out = Vec::new();
        put_payload_head(&mut out, self.since_us, self.every);
        let base = self.base_commands();
        put_payload_body_for(&mut out, frame, &self.applied_now, &base, self.only_seat);
        out
    }

    /// The snapshot in the cell form, which goes in parts. `view` is what
    /// the player is sent of it, when that is not the whole.
    fn cell(&self, view: Option<&Parts>) -> Encoded {
        let base = match (&self.base_view, &self.base) {
            (Some((tick, view)), _) => Some((*tick, view.as_ref())),
            (None, Some(base)) => Some((base.stepped.tick, base.stepped.parts())),
            (None, None) => None,
        };
        let now = view.unwrap_or_else(|| self.newest.parts());
        let mut out = Vec::new();
        let unpacked = encode_cell(self.newest.tick, now, base, &mut out);
        let base = self.base_commands();
        // A classic client is not told which rows wait, and it gets every craft exactly.
        let waiting = std::iter::empty();
        put_cell_seats(
            &mut out,
            &self.applied_now,
            &base,
            self.only_seat,
            waiting,
            &[],
        );
        if out.len() > MAX_PARTS * PART || unpacked > MAX_DELTA {
            return Encoded::TooLarge(out.len().max(unpacked));
        }
        Encoded::Parts(out)
    }
}

/// How an encoded snapshot goes to its player.
#[derive(Debug)]
enum Encoded {
    /// A classic payload, in one message or in fragments.
    Whole(Vec<u8>),
    /// The cell form with the seats' commands, in parts.
    Parts(Vec<u8>),
    /// Not at all: its bytes are over the limit a client takes.
    TooLarge(usize),
}

/// The finished bytes of a `ClassicJob`.
#[derive(Debug)]
struct ClassicDone {
    peer: Peer,
    conn_id: u64,
    job_id: u64,
    epoch: u16,
    encode_gen: u64,
    newest: Stepped,
    base_tick: Option<u64>,
    filtered_view: Option<Arc<Parts>>,
    selected_entities: Vec<u32>,
    skipped_entities: Vec<u32>,
    applied_now: Arc<TickInput>,
    frame_bytes: Vec<u8>,
    payload: Encoded,
}

/// A connection's counts and measures.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ConnectionStats {
    /// Snapshot frames sent unreliably (a fragmented one counts once).
    pub snapshots: u64,
    /// Fragments beyond the first.
    pub fragments: u64,
    /// Snapshots sent reliably: keyframes, and deltas too large.
    pub keyframes: u64,
    pub reliable_deltas: u64,
    /// Parts of large snapshots sent (`parts`).
    pub snapshot_parts: u64,
    /// Commands taken, and the sum of their slack (µs).
    pub commands: u64,
    pub slack_sum_us: i64,
    /// Commands after their tick.
    pub late: u64,
    /// Ticks stepped with the seat's last command in place of its own.
    pub substituted: u64,
    /// Ticks stepped with no command, the seat's own being missing.
    pub none: u64,
    /// Command frames dropped whole (another epoch, the world not
    /// running, the client not loaded) and commands too far ahead.
    pub dropped: u64,
    /// Snapshot interval changes.
    pub interval_changes: u64,
    /// Save copy parts sent (I30 P17).
    pub copy_parts: u64,
    /// Mod notices dropped because the reliable window reached its notice limit.
    pub mod_notices_dropped: u64,
    /// Sounds and explosions dropped because control messages waited for
    /// room in the reliable window.
    pub effects_dropped: u64,
    /// Actions of this player's dropped because `MAX_WAITING_ACTIONS` waited
    /// for the next tick already, or because they named a cell
    /// (`admit_without_cell`).
    pub actions_dropped: u64,
}

/// An encode job that runs for a connection.
#[derive(Debug, Clone, Copy)]
struct Encoding {
    job_id: u64,
    keyframe: bool,
}

/// What one player has of a cell's snapshots, and what is on its way. A
/// classic session has one cell, so a connection has one of these.
#[derive(Debug, Default)]
struct BaseState {
    confirmed: Confirmed,
    confirmed_mask: u8,
    pinned: Option<Base>,
    /// A snapshot waits to go.
    due: bool,
    /// The off-lock encode job that runs for this player.
    encoding: Option<Encoding>,
    /// Recent per-seat filtered `Parts` sent for `seats > 4` interest culling.
    sent_views: VecDeque<(u64, Arc<Parts>)>,
    pinned_view: Option<(u64, Arc<Parts>)>,
    /// Consecutive budget-skips per entity id in `seats > 4` interest culling.
    entity_skips: BTreeMap<u32, u8>,
    /// The player asked for a keyframe, or holds a world the host cannot
    /// check: its next frame is a keyframe, whatever it confirms meanwhile
    /// (`owe_keyframe`).
    keyframe_owed: bool,
    /// When the last keyframe of this epoch started (`keyframe_waits`).
    keyframe_at: Option<NetTime>,
    /// The large snapshots on their way to the player, and what waits for
    /// them.
    large: Large,
}

impl BaseState {
    /// The player's next frame is a keyframe, and nothing it was sent before
    /// is a baseline until that keyframe starts (`owe_keyframe`).
    fn owe_keyframe(&mut self) {
        self.keyframe_owed = true;
        self.encoding.take_if(|running| !running.keyframe);
        self.forget();
    }

    /// Forgets every baseline and every view that was sent.
    fn forget(&mut self) {
        self.confirmed = Confirmed::default();
        self.confirmed_mask = 0;
        self.pinned = None;
        self.sent_views.clear();
        self.pinned_view = None;
        self.entity_skips.clear();
    }
}

/// One client.
struct Connection {
    id: u64,
    link: Link,
    seat: Seat,
    /// What takes this seat back after a timeout.
    token: u64,
    /// The seat was not kept for this player.
    is_new: bool,
    name: String,
    /// Welcome sent; level and keyframe sent (`joined`).
    joined: bool,
    loaded: Option<u16>,
    bases: BaseState,
    every: u8,
    /// Subsequent fragments of a multi-fragment snapshot delta queued to go
    /// one every `FRAGMENT_PACE_US` so datagrams do not microburst.
    paced_fragments: VecDeque<Vec<u8>>,
    paced_at: NetTime,
    /// The current window: when it began, and the link's sent and lost
    /// counts then.
    window: (NetTime, u64, u64),
    clean_since: NetTime,
    report: ClockReport,
    report_due: bool,
    /// The report of the snapshot that is due went ahead of it, because the
    /// snapshot waits for the player.
    reported_ahead: bool,
    stats: ConnectionStats,
    /// Save copies waiting for this player, the oldest first.
    copies: VecDeque<Outbound>,
    /// What the player came with, kept while the lobby lasts: `begin`
    /// checks it again against the credentials of the world started.
    theirs: Option<Credentials>,
    /// Reliable control messages waiting for room in `link`'s send window.
    /// Flushed in FIFO order before keyframes, save copies, and mod notices.
    control_queue: VecDeque<Vec<u8>>,
    /// Since when nothing moves while `control_queue` waits: no message of
    /// the queue was sent, and the player acked nothing new.
    control_stalled_since: Option<NetTime>,
    /// `Link::acked_bytes` when `control_stalled_since` was set.
    control_acked: u64,
    /// Fatal control-channel error (queue overflow or message over `MAX_MESSAGE`).
    control_failed: Option<String>,
    /// Dropped mod notices accumulated since the last `ModNoticesDropped` event.
    dropped_mod_notices: u64,
    /// Time of the last `ModNoticesDropped` event for this connection.
    last_notice_drop_log: Option<NetTime>,
    /// Client-only mod display IDs reported over the reliable stream after join.
    client_mods: Vec<String>,
    /// The player knows only the digest of the modules left before (their
    /// `Stash`), because it was sent a keyframe: it cannot compute an
    /// install's result.
    stash_unknown: bool,
    /// The player's cells, while the session has several active ones.
    cells: Option<Box<SeatCells>>,
    /// What the host added for the player in the classic form.
    view: Option<Arc<SeatView>>,
    /// The cell (if in cell form) and contacts last told to the player.
    contacts: Option<(Option<CellId>, SeatContacts)>,
    /// The cell, its epoch, and where in the galaxy the player was told that it is.
    place: Option<(CellId, u16, sim::InGalaxy)>,
    /// The cell, its epoch, and the crafts at its ports that the player was told last.
    ports: Option<(CellId, u16, Vec<sim::CraftAtPort>)>,
    throttle: Throttle,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Phase {
    Running,
    /// Stopped after `tick` to install; not committed yet.
    Installing {
        tick: u64,
    },
    /// Committed at `since`; waiting for loaders.
    Waiting {
        tick: u64,
        since: NetTime,
    },
    /// Held after `tick` for a movie or a break: no ticks until `release`.
    Held {
        tick: u64,
    },
}

/// One connection's view for `stats`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConnectionView {
    pub peer: Peer,
    pub seat: Seat,
    pub name: String,
    pub loaded: Option<u16>,
    /// The current snapshot interval, ticks.
    pub every: u8,
    pub link: link::Stats,
    pub stats: ConnectionStats,
    /// Bytes of reliable messages waiting or in flight, and of the
    /// client's being reassembled.
    pub window_bytes: usize,
    pub held_bytes: usize,
    /// Reliable control messages queued behind a full reliable window.
    pub control_queued: usize,
    /// The player's cells, the one of its character first. Empty while the
    /// session has one cell.
    pub cells: Vec<CellView>,
    pub kept: Kept,
}

/// The host's counts.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ServerStats {
    pub connections: Vec<ConnectionView>,
    /// Snapshots held for deltas, and the commands applied kept with them.
    pub ring: usize,
    pub applied: usize,
    pub epoch: u16,
    /// Datagrams that were not a handshake or a known connection's.
    pub strays: u64,
}

/// A peer-connection entry stored in the `MAX_SEATS` slab.
struct Slot {
    peer: Peer,
    conn: Connection,
}

fn empty_slab() -> Box<[Option<Slot>]> {
    std::iter::repeat_with(|| None)
        .take(usize::from(sim::MAX_SEATS))
        .collect::<Vec<_>>()
        .into_boxed_slice()
}

/// The host's half of the session (see the module docs).
pub struct Server {
    config: ServerConfig,
    /// Peers in this process (`in_process`): their links never time out.
    in_process: Vec<Peer>,
    /// The snapshot interval of the peers in this process
    /// (`set_in_process_every`; 1 unless set).
    in_process_every: u8,
    handshake: handshake::Server,
    outbox: VecDeque<(Peer, Vec<u8>)>,
    /// Connections indexed by seat (`0..MAX_SEATS`). Never iterate `peer_to_slot`.
    connections: Box<[Option<Slot>]>,
    /// Fast `Peer -> slot` index; lookups only (deterministic iteration uses `connections`).
    peer_to_slot: HashMap<Peer, usize>,
    poll_cursor: usize,
    encode_gen: u64,
    next_conn_id: u64,
    next_encode_id: u64,
    seats: Vec<SeatState>,
    ring: ServerRing,
    epoch: u16,
    /// What the authority applied, by tick, as far back as the ring.
    applied: VecDeque<(u64, Arc<TickInput>)>,
    level: LevelRequest,
    phase: Phase,
    /// The last step: its tick and when.
    last: Option<(u64, NetTime)>,
    /// Since when only players who still download the install's keyframe
    /// hold the world back (`can_step`).
    downloads_since: Option<NetTime>,
    /// This tick's encoded snapshot frames by baseline tick.
    cache: Vec<(Option<u64>, Vec<u8>)>,
    events: VecDeque<ServerEvent>,
    strays: u64,
    /// The last addresses told as asking to join (`ServerEvent::Asked`).
    asked: VecDeque<Peer>,
    scratch: Vec<u8>,
    reserved: Vec<Reserved>,
    /// `keep_for_good`.
    kept_for_good: BTreeSet<Seat>,
    sent_away: Vec<SentAway>,
    /// Players' actions not yet stepped, by seat in arrival order.
    actions: Vec<(Seat, sim::action::Action)>,
    /// The next save copy's number.
    next_copy: u32,
    /// The co-op lobby, while there is one (`Server::lobby`).
    lobby: Option<Lobby>,
    /// The seat the host's own player (`in_process`) takes when it
    /// connects: the first, unless a co-op lobby seated a guest there
    /// (`begin`).
    host_seat: u8,
    /// Who can pause the game for everybody (`set_pause_rule`).
    pause: PauseRule,
    /// No player can move the campaign's clock forward (`refuse_waits`).
    no_waits: bool,
    /// No player is the host (`without_host`).
    no_host: bool,
    /// Consecutive unchanged ticks with default commands and no actions.
    idle_ticks: u32,
    /// Last tick checked for per-mod component frame byte warnings.
    last_comp_warn_tick: u64,
    /// Per-mod count of ticks exceeding `MOD_COMPONENT_FRAME_WARN_BYTES`.
    comp_warn_counts: std::collections::BTreeMap<String, u64>,
    /// What went to the other players for each mod.
    mod_traffic: ModTraffic,
    /// Discrete mod notices buffered per seat for the current tick until
    /// `keep_stepped` (or `flush_mod_notices`) packs one `Message::ModNotices`
    /// per seat.
    pending_mod_notices: std::collections::BTreeMap<Seat, Vec<sim::notice::ModNotice>>,
    /// Whether peers may use different client-only mods (`true` in co-op,
    /// `false` in PvP duels).
    allow_client_mods: bool,
    /// Whether this session uses Jedi Academy assets (`true`) or runs strictly
    /// JA-free on `AnimTable::stand_in()` (`false`).
    ja_assets: bool,
    /// The host's credentials for the other value of `ja_assets`, while the
    /// host can still switch its co-op lobby (`switch_lobby`). It is `None`
    /// when the host has no Jedi Academy and so cannot switch.
    other_side: Option<Credentials>,
    /// What the host stepped last, while the session has several active cells.
    cells: Option<Box<HostCells>>,
    /// What the host said of its cells (`describe_cell`).
    abouts: BTreeMap<CellId, CellAbout>,
    /// The players are not in the area of the last install (`reloaded_outside`).
    is_outside: bool,
    /// The newest snapshot of the ring before it was split, while something is
    /// hidden from a player.
    newest_whole: Option<Arc<Snapshot>>,
    /// `set_highest_rate`.
    highest_rates: BTreeMap<Seat, u64>,
    /// Players are sent only what their sensors know (`Server::set_by_sensors`).
    by_sensors: bool,
    /// What each player may not know of (`Server::set_hidden`).
    hidden: BTreeMap<Seat, view::Hidden>,
}

impl Server {
    /// A session for a world in `level` (what joiners build).
    pub fn new(config: ServerConfig, level: LevelRequest) -> Server {
        let seats = (0..config.seats).map(|_| SeatState::new()).collect();
        Server {
            handshake: handshake::Server::new(config.secret, config.join_key),
            config,
            outbox: VecDeque::new(),
            connections: empty_slab(),
            peer_to_slot: HashMap::new(),
            poll_cursor: 0,
            encode_gen: 0,
            next_conn_id: 0,
            next_encode_id: 0,
            in_process: Vec::new(),
            in_process_every: 1,
            idle_ticks: 0,
            seats,
            ring: ServerRing::new(0),
            epoch: 0,
            applied: VecDeque::new(),
            level,
            phase: Phase::Running,
            last: None,
            downloads_since: None,
            cache: Vec::new(),
            events: VecDeque::new(),
            strays: 0,
            asked: VecDeque::new(),
            scratch: Vec::new(),
            reserved: Vec::new(),
            kept_for_good: BTreeSet::new(),
            sent_away: Vec::new(),
            actions: Vec::new(),
            next_copy: 0,
            lobby: None,
            host_seat: 0,
            pause: PauseRule::Anyone,
            no_waits: false,
            no_host: false,
            last_comp_warn_tick: 0,
            comp_warn_counts: std::collections::BTreeMap::new(),
            mod_traffic: ModTraffic::default(),
            pending_mod_notices: std::collections::BTreeMap::new(),
            allow_client_mods: true,
            ja_assets: true,
            other_side: None,
            cells: None,
            abouts: BTreeMap::new(),
            is_outside: false,
            newest_whole: None,
            highest_rates: BTreeMap::new(),
            by_sensors: false,
            hidden: BTreeMap::new(),
        }
    }

    /// Sets whether peers may use different client-only mods (`true` in co-op,
    /// `false` in PvP duels).
    pub fn with_allow_client_mods(mut self, allow: bool) -> Self {
        self.allow_client_mods = allow;
        self
    }

    /// Updates whether peers may use different client-only mods.
    pub fn set_allow_client_mods(&mut self, allow: bool) {
        self.allow_client_mods = allow;
    }

    /// Whether peers may use client-only mods in this session.
    pub fn allow_client_mods(&self) -> bool {
        self.allow_client_mods
    }

    /// Sets whether this session uses Jedi Academy assets (`true`) or runs
    /// strictly JA-free on `AnimTable::stand_in()` (`false`).
    pub fn with_ja_assets(mut self, ja_assets: bool) -> Self {
        self.ja_assets = ja_assets;
        self
    }

    /// Updates whether this session uses Jedi Academy assets.
    pub fn set_ja_assets(&mut self, ja_assets: bool) {
        self.ja_assets = ja_assets;
    }

    /// Who can pause the game and end a pause, as the project decides. The pause of a player who
    /// cannot do it never reaches the simulation, and the player is told so. `PauseRule::Host`
    /// means the player whose program runs this server. A program without such a player gives
    /// `PauseRule::Nobody` instead.
    pub fn set_pause_rule(&mut self, rule: PauseRule) {
        self.pause = rule;
    }

    /// From now on no player can move the campaign's clock forward by resting or waiting. The
    /// world of a server goes on for everybody, so its clock never jumps.
    pub fn refuse_waits(&mut self) {
        self.no_waits = true;
    }

    /// From now on no player can do what only the host can: cheat, say who can cheat, turn
    /// mods on or off while the game runs, and make others leave an area who are not ready. The
    /// simulation takes the player in the first seat for the host. On a server without a host that
    /// is only the player who joined first.
    pub fn without_host(&mut self) {
        self.no_host = true;
    }

    /// Why the player in `seat` cannot do `action`. It begins or ends a pause, moves the clock,
    /// or needs the host. There is no answer for every other action, and for a player who can do
    /// it.
    fn refused_action(&self, seat: Seat, action: &Action) -> Option<&'static str> {
        if self.no_waits && matches!(action, Action::SkipTime { .. }) {
            return Some(NO_WAITS);
        }
        let needs_host = matches!(
            action,
            Action::Cheat(_) | Action::SetModMode { .. } | Action::Force
        );
        if self.no_host && needs_host {
            return Some(NO_HOST);
        }
        let begins = *action == Action::Break;
        if !begins && *action != Action::Resume {
            return None;
        }
        match self.pause {
            PauseRule::Anyone => None,
            PauseRule::Host => (seat.0 != self.host_seat).then_some(NOT_THE_HOST),
            // A save can hold a pause from a time when the project had another rule.
            PauseRule::Nobody => begins.then_some(NO_PAUSES),
        }
    }

    /// Gives the co-op lobby the host's credentials for the other value of
    /// `ja_assets`. A player whose mods fit one of the two can join, as a
    /// player without Jedi Academy can join a lobby with it. The host can
    /// start only when every player fits (`slot_refusal`).
    pub fn set_other_side(&mut self, other: Option<Credentials>) {
        self.other_side = other;
    }

    /// Switches the co-op lobby to a session with Jedi Academy (`ja_assets`)
    /// or without it, with the host's mods for that session.
    pub fn switch_lobby(&mut self, ja_assets: bool) {
        if self.ja_assets == ja_assets {
            return;
        }
        self.ja_assets = ja_assets;
        if let Some(other) = &mut self.other_side {
            std::mem::swap(other, &mut self.config.credentials);
        }
    }

    /// Why the game cannot start with the lobby player in `slot`, when that
    /// player's build, files or mods do not fit the session that the lobby
    /// is set to now.
    pub fn slot_refusal(&self, slot: usize) -> Option<Refusal> {
        let theirs = self.connections.get(slot)?.as_ref()?.conn.theirs.as_ref()?;
        self.refusal(theirs)
    }

    /// Returns the client-only mod list reported by the connection in `slot`
    /// over the reliable stream after join, if present.
    pub fn slot_client_mods(&self, slot: usize) -> Vec<String> {
        self.connections
            .get(slot)
            .and_then(Option::as_ref)
            .map_or_else(Vec::new, |s| s.conn.client_mods.clone())
    }

    /// Whether the lobby peer in `slot` advertised Jedi Academy in its join
    /// credentials.
    pub fn slot_has_ja(&self, slot: usize) -> bool {
        self.connections
            .get(slot)
            .and_then(Option::as_ref)
            .and_then(|s| s.conn.theirs.as_ref())
            .is_some_and(|creds| creds.games.iter().any(|g| g.game == "ja"))
    }

    fn connection(&self, peer: Peer) -> Option<&Connection> {
        let slot = *self.peer_to_slot.get(&peer)?;
        self.connections
            .get(slot)?
            .as_ref()
            .map(|entry| &entry.conn)
    }

    fn connection_mut(&mut self, peer: Peer) -> Option<&mut Connection> {
        let slot = *self.peer_to_slot.get(&peer)?;
        self.connections
            .get_mut(slot)?
            .as_mut()
            .map(|entry| &mut entry.conn)
    }

    /// A co-op lobby with no world yet. Players handshake as usual and take
    /// seats, but get the lobby's messages instead of a welcome until
    /// `begin`.
    pub fn lobby(config: ServerConfig) -> Server {
        let level = LevelRequest::Stage(sim::LevelId {
            name: String::new(),
            digest: [0; 32],
        });
        Server {
            lobby: Some(Lobby::Gathering),
            ..Server::new(config, level)
        }
    }

    /// Whether the co-op lobby is open (gathering or starting).
    pub fn in_lobby(&self) -> bool {
        self.lobby.is_some()
    }

    /// Sends `lobby` to each player in the lobby, with that player's slot.
    pub fn send_lobby(&mut self, lobby: &::session::lobby::Lobby) {
        if self.lobby.is_none() {
            return;
        }
        let lobby = Box::new(lobby.clone());
        for slot in self.connections.iter_mut().flatten() {
            let message = Message::Lobby {
                slot: slot.conn.seat.0,
                lobby: lobby.clone(),
            };
            send_control(&mut slot.conn, None, message.to_bytes());
        }
    }

    /// Each lobby player's round trip time in milliseconds, by slot.
    pub fn lobby_delays(&self) -> Vec<(usize, u16)> {
        (self.connections.iter().flatten())
            .filter(|slot| !self.in_process.contains(&slot.peer))
            .map(|slot| {
                let ms = slot.conn.link.stats().rtt_us / 1000;
                (
                    usize::from(slot.conn.seat.0),
                    u16::try_from(ms).unwrap_or(u16::MAX),
                )
            })
            .collect()
    }

    /// The host pressed Start: every player in the lobby is told, and one
    /// who joins from now on is told at once. The welcome waits for `begin`.
    pub fn start(&mut self) {
        if self.lobby != Some(Lobby::Gathering) {
            return;
        }
        self.lobby = Some(Lobby::Starting);
        let start = Message::Start.to_bytes();
        for slot in self.connections.iter_mut().flatten() {
            send_control(&mut slot.conn, None, start.clone());
        }
    }

    /// The lobby ended without a game: each player is told `reason` and
    /// disconnected.
    pub fn close_lobby(&mut self, now: NetTime, reason: &str) {
        let closed = Message::Closed(reason.to_string()).to_bytes();
        for idx in 0..self.connections.len() {
            let Some(slot) = self.connections[idx].as_mut() else {
                continue;
            };
            let peer = slot.peer;
            send_control(&mut slot.conn, Some(now), closed.clone());
            flush_control(&mut slot.conn, now);
            self.end(now, peer, Refusal::Kicked(reason.to_string()), true);
        }
    }

    /// The host's world is loaded: the lobby ends and the session begins in
    /// `level` with `config` (the host's secret stays). `seats` gives each
    /// lobby slot its simulation seat (`session::lobby::Lobby::seats`): the
    /// slot that plays the story's character sits in the first seat, and
    /// the host's own player, slot 0, takes its seat when it connects. A
    /// slot `seats` does not name keeps its own number. Each lobby player
    /// whose build and data still match the world's credentials (the world
    /// may name stance sets the lobby did not) is welcomed in its seat, as
    /// a player who joins a running world is. Any other is refused. A player
    /// in a seat the world does not have is refused as the seats are full.
    pub fn begin(
        &mut self,
        now: NetTime,
        config: ServerConfig,
        level: LevelRequest,
        seats: &[(usize, Seat)],
    ) {
        let secret = self.config.secret;
        self.config = ServerConfig { secret, ..config };
        self.level = level;
        self.lobby = None;
        self.other_side = None;
        let seat_of = |slot: usize| {
            (seats.iter())
                .find(|(of, _)| *of == slot)
                .map_or(Seat(slot as u8), |(_, seat)| *seat)
        };
        self.host_seat = seat_of(0).0;
        let count = usize::from(self.config.seats);
        self.seats.resize_with(count, SeatState::new);
        for seat in &mut self.seats {
            seat.vacate(None);
        }
        let old = std::mem::replace(&mut self.connections, empty_slab());
        self.peer_to_slot.clear();
        let mut overflow = Vec::new();
        for mut slot in old.into_vec().into_iter().flatten() {
            slot.conn.seat = seat_of(usize::from(slot.conn.seat.0));
            let idx = usize::from(slot.conn.seat.0);
            if idx < self.connections.len() && self.connections[idx].is_none() {
                if idx < count {
                    self.seats[idx].vacate(Some(slot.peer));
                }
                self.peer_to_slot.insert(slot.peer, idx);
                self.connections[idx] = Some(slot);
            } else {
                overflow.push(slot);
            }
        }
        for mut slot in overflow {
            let peer = slot.peer;
            let why = Refusal::Full {
                seats: self.config.seats,
            };
            for bytes in super::goodbye(&mut slot.conn.link, now, &why) {
                self.outbox.push_back((peer, bytes));
            }
            self.events.push_back(ServerEvent::Left {
                peer,
                seat: slot.conn.seat,
                why,
            });
        }
        for idx in 0..self.connections.len() {
            let (peer, seat, theirs) = {
                let Some(slot) = self.connections[idx].as_mut() else {
                    continue;
                };
                (slot.peer, slot.conn.seat, slot.conn.theirs.take())
            };
            let refused = if usize::from(seat.0) >= count {
                Some(Refusal::Full {
                    seats: self.config.seats,
                })
            } else {
                theirs.and_then(|theirs| self.refusal(&theirs))
            };
            if let Some(why) = refused {
                self.end(now, peer, why, true);
                continue;
            }
            let Some(slot) = self.connections[idx].as_ref() else {
                continue;
            };
            let (seat, token, name) = (slot.conn.seat, slot.conn.token, slot.conn.name.clone());
            let welcome = self.welcome(seat, token);
            let throttle = self.throttle_of(peer, seat);
            if let Some(slot) = self.connections[idx].as_mut() {
                slot.conn.throttle = throttle;
                send_control(&mut slot.conn, Some(now), welcome);
            }
            self.events
                .push_back(ServerEvent::Joined { peer, seat, name });
        }
        self.join_waiting();
    }

    /// The host's configured seat count.
    pub fn seats(&self) -> u8 {
        self.config.seats
    }

    /// Why the host's credentials refuse `theirs`, if they do.
    fn refusal(&self, theirs: &Credentials) -> Option<Refusal> {
        check(
            &self.config.credentials,
            &self.config.stances,
            theirs,
            self.allow_client_mods,
            self.ja_assets,
        )
        .err()
    }

    /// The welcome of a connection in `seat` with reconnect token `token`.
    fn welcome(&self, seat: Seat, token: u64) -> Vec<u8> {
        Message::Welcome(Welcome {
            seat,
            seats: self.seats.len() as u8,
            hz: self.config.rate.hz(),
            every: self.config.every,
            tick: self.last.map_or(0, |(tick, _)| tick),
            epoch: self.epoch,
            token,
            stances: !self.config.stances.is_empty(),
            collision: self.config.collision,
            allow_client_mods: self.allow_client_mods,
            ja_assets: self.ja_assets,
            host_target: self.config.credentials.target,
        })
        .to_bytes()
    }

    /// The players' actions that came since the last call, for the next
    /// tick stepped (`TickInput::act` orders them by seat).
    pub fn actions(&mut self) -> Vec<(Seat, sim::action::Action)> {
        std::mem::take(&mut self.actions)
    }

    /// Puts `actions` back before those that came since: `actions` took
    /// them for a tick that was then not stepped, so they wait for the
    /// next tick again.
    pub fn put_back(&mut self, actions: Vec<(Seat, sim::action::Action)>) {
        self.actions.splice(0..0, actions);
    }

    /// Tells `seat`'s player what became of its action, or what a script
    /// said to it; nothing when no one plays that seat.
    pub fn notice(&mut self, seat: Seat, text: &str) {
        self.tell(seat, &Message::Notice(text.to_string()));
    }

    /// The same for a host that has no words for it. The player's game puts `notice` into words.
    /// A notice that only the player who hosts is told is not sent.
    pub fn tell_notice(&mut self, seat: Seat, notice: sim::notice::Notice) {
        if notice.to_bytes().is_some() {
            self.tell(seat, &Message::Told(notice));
        }
    }

    /// Opens a screen a script asked for on `seat`'s player's side.
    pub fn screen(&mut self, seat: Seat, screen: sim::notice::Screen) {
        self.tell(seat, &Message::Screen(screen));
    }

    /// Shows a mine that went off on `seat`'s player's side.
    pub fn explosion(&mut self, seat: Seat, explosion: sim::notice::Explosion) {
        self.tell_effect(seat, &Message::Explosion(explosion));
    }

    /// Plays a sound a script played on `seat`'s player's side.
    pub fn sound(&mut self, seat: Seat, sound: sim::notice::Sound) {
        self.tell_effect(seat, &Message::Sound(sound));
    }

    /// Buffers a discrete mod notice for `seat` on the current tick.
    /// `stepped` (or `flush_mod_notices`) packs all buffered notices for each
    /// seat into one `Message::ModNotices` with the tick and scene epoch.
    pub fn mod_notice(&mut self, seat: Seat, notice: sim::notice::ModNotice) {
        self.pending_mod_notices
            .entry(seat)
            .or_default()
            .push(notice);
    }

    /// Flushes all buffered mod notices as at most one `Message::ModNotices`
    /// per seat for `tick` and the current scene epoch. Notices are dropped
    /// (and counted) for any seat whose link has queued control messages or
    /// has reached half of `MAX_IN_FLIGHT` messages or half of
    /// `MAX_WINDOW_BYTES` in flight.
    pub fn flush_mod_notices(&mut self, now: NetTime, tick: u64) {
        let pending = std::mem::take(&mut self.pending_mod_notices);
        if pending.is_empty() {
            return;
        }
        // Compute per-mod payload bytes per seat for this tick (the largest
        // single-seat total across seats) so broadcast notices to multiple
        // seats are not summed together and bytes never carry across ticks.
        let mut max_per_mod: BTreeMap<u16, usize> = BTreeMap::new();
        for batch in pending.values() {
            let mut seat_per_mod: BTreeMap<u16, usize> = BTreeMap::new();
            for notice in batch {
                *seat_per_mod.entry(notice.mod_index).or_insert(0) += notice.payload.len();
            }
            for (mod_index, bytes) in seat_per_mod {
                let entry = max_per_mod.entry(mod_index).or_insert(0);
                *entry = (*entry).max(bytes);
            }
        }
        for (mod_index, bytes) in max_per_mod {
            if bytes > MOD_COMPONENT_FRAME_WARN_BYTES {
                let mod_id = format!("mod#{mod_index}");
                let count = self.comp_warn_counts.entry(mod_id.clone()).or_insert(0);
                *count += 1;
                let c = *count;
                if is_power_of_ten(c) {
                    self.events.push_back(ServerEvent::ModComponentBudget {
                        mod_id,
                        bytes,
                        limit: MOD_COMPONENT_FRAME_WARN_BYTES,
                        count: c,
                    });
                }
            }
        }
        let epoch = self.epoch;
        for (seat, mut batch) in pending {
            let Some(slot) = self
                .connections
                .get_mut(usize::from(seat.0))
                .and_then(Option::as_mut)
            else {
                continue;
            };
            flush_control(&mut slot.conn, now);
            let mut dropped = 0u64;
            if batch.len() > MAX_MOD_NOTICES_PER_BATCH {
                dropped += (batch.len() - MAX_MOD_NOTICES_PER_BATCH) as u64;
                batch.truncate(MAX_MOD_NOTICES_PER_BATCH);
            }
            let batch_len = batch.len();
            let mut sizes: BTreeMap<u16, u64> = BTreeMap::new();
            if !self.in_process.contains(&slot.peer) {
                for notice in &batch {
                    *sizes.entry(notice.mod_index).or_insert(0) += notice.payload.len() as u64;
                }
            }
            let over_limit = !slot.conn.control_queue.is_empty()
                || slot.conn.link.reliable_in_flight() >= MOD_NOTICE_MAX_IN_FLIGHT
                || slot.conn.link.window_bytes() >= MOD_NOTICE_MAX_WINDOW_BYTES;
            if over_limit {
                dropped += batch_len as u64;
            } else {
                let encoded = slot.conn.bytes_of(&Message::ModNotices {
                    tick,
                    epoch,
                    notices: batch,
                });
                let room =
                    MOD_NOTICE_MAX_WINDOW_BYTES.saturating_sub(slot.conn.link.window_bytes());
                let sent = (encoded.filter(|encoded| encoded.len() <= room))
                    .is_some_and(|encoded| slot.conn.link.send_reliable(&encoded).is_ok());
                if sent {
                    for (mod_index, bytes) in sizes {
                        *(self.mod_traffic.notices.entry(mod_index)).or_insert(0) += bytes;
                    }
                } else {
                    dropped += batch_len as u64;
                }
            }
            if dropped > 0 {
                record_notice_drop(&mut self.events, slot, now, dropped);
            }
        }
    }

    /// Tells `seat`'s player of a sound or an explosion, which is worth
    /// nothing later: it is dropped and counted while control messages wait
    /// for the link, so effects never fill the queue the others need.
    fn tell_effect(&mut self, seat: Seat, message: &Message) {
        let slot = self.connections.get_mut(usize::from(seat.0));
        if let Some(slot) = slot.and_then(Option::as_mut) {
            if slot.conn.hides(message) {
                return;
            }
            if !slot.conn.control_queue.is_empty() {
                slot.conn.stats.effects_dropped += 1;
                return;
            }
        }
        self.tell(seat, message);
    }

    fn tell(&mut self, seat: Seat, message: &Message) {
        if let Some(slot) = self
            .connections
            .get_mut(usize::from(seat.0))
            .and_then(Option::as_mut)
            && let Some(message) = slot.conn.bytes_of(message)
        {
            send_control(&mut slot.conn, None, message);
        }
    }

    /// Sends `blob` (a save as the host's game packs it) to every player
    /// that has joined, except `except` (the host's own client): over each
    /// one's reliable channel, a part at a time when nothing else is in
    /// flight (`feed_copy`). The seats it goes to, and those left out with
    /// `MAX_QUEUED_COPIES` waiting.
    pub fn save_copy(
        &mut self,
        blob: &[u8],
        except: Option<Peer>,
    ) -> Result<CopySent, CopyRefusal> {
        if self.config.seats > 4 {
            return Ok(CopySent::default());
        }
        let max = SAVE_PART * MAX_SAVE_PARTS;
        if blob.is_empty() {
            return Err(CopyRefusal::Empty);
        }
        if blob.len() > max {
            return Err(CopyRefusal::TooLarge {
                len: blob.len(),
                max,
            });
        }
        let copy = self.next_copy;
        self.next_copy = self.next_copy.wrapping_add(1);
        let blob: Arc<[u8]> = Arc::from(blob);
        let mut sent = CopySent::default();
        for slot in self.connections.iter_mut().flatten() {
            if Some(slot.peer) == except || !slot.conn.joined {
                continue;
            }
            if slot.conn.copies.len() >= MAX_QUEUED_COPIES {
                sent.left_out.push(slot.conn.seat);
                continue;
            }
            slot.conn.copies.push_back(Outbound {
                copy,
                blob: blob.clone(),
                next: 0,
            });
            sent.to.push(slot.conn.seat);
        }
        sent.to.sort();
        sent.left_out.sort();
        Ok(sent)
    }

    /// The name the host plays under (its credentials'): what its players'
    /// save copies say they came from.
    pub fn name(&self) -> &str {
        &self.config.credentials.name
    }

    /// The current install epoch.
    pub fn epoch(&self) -> u16 {
        self.epoch
    }

    /// The next thing that happened.
    pub fn poll_event(&mut self) -> Option<ServerEvent> {
        self.events.pop_front()
    }

    // -----------------------------------------------------------------
    // Receiving.

    /// Takes a datagram from `from` that arrived at `now`.
    pub fn receive(&mut self, now: NetTime, from: Peer, bytes: &[u8]) {
        match wire::classify(bytes) {
            Class::Handshake => self.handshake(now, from, bytes),
            Class::Session => self.session(now, from, bytes),
            Class::Other => self.strays += 1,
        }
    }

    fn handshake(&mut self, now: NetTime, from: Peer, bytes: &[u8]) {
        self.reserved.retain(|reserved| reserved.until > now);
        self.sent_away.retain(|sent| sent.until > now);
        let host = &self.config.credentials;
        let stances = &self.config.stances;
        let connections = &self.connections;
        let peer_to_slot = &self.peer_to_slot;
        let in_process = &self.in_process;
        let free = self.free_seat(from).is_some();
        let reserved = &self.reserved;
        let sent_away = &self.sent_away;
        let seats = self.config.seats;
        let allow_client_mods = self.allow_client_mods;
        let ja_assets = self.ja_assets;
        let other_side = &self.other_side;
        let outcome = self
            .handshake
            .receive(now, from, bytes, |peer, session, theirs| {
                if peer_to_slot
                    .get(&peer)
                    .and_then(|&slot| connections[slot].as_ref())
                    .is_some_and(|slot| slot.conn.link.session() == session)
                {
                    return Ok(());
                }
                let token = theirs.reconnect;
                let key = token.and_then(SeatKey::of);
                // The other server checks the player's build and mods itself.
                if let Some(sent) = sent_away.iter().find(|sent| Some(sent.key) == key) {
                    return Err(Refusal::Moved { to: sent.to });
                }
                let fits = |host, ja_assets| {
                    let allow = allow_client_mods || in_process.contains(&peer);
                    check(host, stances, theirs, allow, ja_assets)
                };
                fits(host, ja_assets).or_else(|refusal| match other_side {
                    Some(other) if fits(other, !ja_assets).is_ok() => Ok(()),
                    _ => Err(refusal),
                })?;
                let live = token.and_then(|token| holder(connections, in_process, token));
                if let Some((_, connection)) = live
                    && connection.link.quiet_us(now) < TAKEOVER_QUIET_US
                {
                    return Err(Refusal::InUse);
                }
                let back = live.is_some()
                    || key.is_some_and(|key| reserved.iter().any(|seat| seat.key == key));
                if free || back {
                    Ok(())
                } else {
                    Err(Refusal::Full { seats })
                }
            });
        if let Some(reply) = outcome.reply {
            self.outbox.push_back((from, reply));
        }
        match outcome.event {
            handshake::Event::Accepted {
                session,
                credentials,
            } => self.open(now, from, session, &credentials),
            handshake::Event::Refused(refusal) => self.events.push_back(ServerEvent::Refused {
                peer: from,
                refusal,
            }),
            handshake::Event::Challenged
                if !self.in_process.contains(&from) && !self.asked.contains(&from) =>
            {
                if self.asked.len() == ASKED_KEPT {
                    self.asked.pop_front();
                }
                self.asked.push_back(from);
                self.events.push_back(ServerEvent::Asked { peer: from });
            }
            _ => {}
        }
    }

    /// The first seat for `peer` that no one occupies and no one's token
    /// keeps.
    ///
    /// The host's own player (`in_process`) takes the first seat when it is
    /// free, and else the seat a co-op lobby gave it (`host_seat`). So a
    /// lobby whose main character's player left before the host's own
    /// player connected still starts with the host on the first seat.
    ///
    /// Until the players in this process have connected, their seats are
    /// kept from others: the first seats, one for each of them, and the
    /// host's own. A guest whose request came before the host's own player
    /// first connected took the host's seat, and the host was left with no
    /// body.
    fn free_seat(&self, peer: Peer) -> Option<usize> {
        let free = |index: usize| {
            self.seats
                .get(index)
                .is_some_and(|seat| seat.occupant.is_none())
                && !(self.reserved.iter()).any(|reserved| usize::from(reserved.seat.0) == index)
        };
        let all = 0..self.seats.len();
        if self.in_process.contains(&peer) {
            let own = [0, usize::from(self.host_seat)];
            return own.into_iter().chain(all).find(|&index| free(index));
        }
        let waiting = (self.in_process.iter()).any(|own| !self.peer_to_slot.contains_key(own));
        let kept = |index: usize| {
            waiting && (index < self.in_process.len() || index == usize::from(self.host_seat))
        };
        all.into_iter().find(|&index| free(index) && !kept(index))
    }

    /// The host's own player takes the first seat when its player has gone
    /// and no token keeps it any more (a player who left on purpose at
    /// once, one who timed out `RECONNECT_US` later): the story always has a
    /// player. The seat the host's player leaves is free, and the creature
    /// it drove goes to the game's mind (`sim::world::drivers`). Every
    /// player follows the change on the same step, because the first seat's
    /// commands come from the host's player from then on. Nothing happens
    /// while the lobby lasts, while the first seat has a player or is
    /// kept, or when the host's player already sits in it.
    fn host_takes_first_seat(&mut self) {
        let first = self.seats.first();
        if self.lobby.is_some()
            || first.is_none_or(|seat| seat.occupant.is_some())
            || self.connections[0].is_some()
            || (self.reserved.iter()).any(|reserved| reserved.seat == Seat(0))
        {
            return;
        }
        let Some((peer, from)) = (self.in_process.iter())
            .find_map(|own| Some((*own, self.connection(*own)?.seat)))
            .filter(|(_, seat)| *seat != Seat(0))
        else {
            return;
        };
        let from_idx = usize::from(from.0);
        if let Some(seat) = self.seats.get_mut(from_idx) {
            seat.vacate(None);
        }
        self.seats[0].vacate(Some(peer));
        if let Some(mut slot) = self.connections.get_mut(from_idx).and_then(Option::take) {
            slot.conn.seat = Seat(0);
            self.connections[0] = Some(slot);
            self.peer_to_slot.insert(peer, 0);
        }
        self.host_seat = 0;
        self.events.push_back(ServerEvent::Moved {
            peer,
            from,
            to: Seat(0),
        });
    }

    /// A new seat's reconnect token, made from the `session` it was first
    /// given to: keyed by the host's secret, so only that player knows it.
    /// It stays the seat's while the player rejoins with it.
    fn token(&self, session: u64) -> u64 {
        let mut hasher = blake3::Hasher::new_keyed(&self.config.secret);
        hasher.update(b"kjk-net reconnect");
        hasher.update(&session.to_le_bytes());
        let bytes: [u8; 8] = hasher.finalize().as_bytes()[..8]
            .try_into()
            .unwrap_or([1; 8]);
        u64::from_le_bytes(bytes).max(1)
    }

    /// Keeps `seat` until `until` for the player whose token has the key `key`, who had it
    /// before this server started again or who comes from another server. The answer is false
    /// when the player has an open connection, when somebody has the seat, or when it is kept
    /// for somebody else. A player who was sent away and comes back is not sent away again.
    pub fn reserve(&mut self, seat: Seat, key: SeatKey, until: NetTime) -> bool {
        self.keep(Reserved {
            key,
            seat,
            until,
            is_new: false,
            since: NetTime(0),
        })
    }

    fn keep(&mut self, new: Reserved) -> bool {
        let Reserved { key, seat, .. } = new;
        let mut open = self.connections.iter().flatten();
        if open.any(|slot| SeatKey::of(slot.conn.token) == Some(key)) {
            return false;
        }
        let is_open = (self.seats.get(usize::from(seat.0)))
            .is_some_and(|there| there.occupant.is_none())
            && (self.reserved.iter()).all(|other| other.seat != seat || other.key == key);
        if is_open {
            self.reserved.retain(|other| other.key != key);
            self.reserved.push(new);
            self.sent_away.retain(|sent| sent.key != key);
        }
        is_open
    }

    /// When a player of one of these `seats` leaves, also on purpose, the seat is kept for this
    /// player as long as the server runs. This is for players whose own characters stay in the
    /// world without them. Only the player's token gets such a seat back.
    pub fn keep_for_good(&mut self, seats: BTreeSet<Seat>) {
        self.kept_for_good = seats;
    }

    /// Makes room for `wanted` players on a server whose seats all have a player or are kept for
    /// good. The seats of the players who have been away the longest are open from now on. A player
    /// who left less than `RECONNECT_US` ago keeps the seat. The answer is these seats. There are
    /// none when `wanted` seats are open already, and also when too few can be opened.
    pub fn open_longest_kept(&mut self, now: NetTime, wanted: usize) -> Vec<Seat> {
        let missing = wanted.saturating_sub(self.open_seats().len());
        let away = self
            .reserved
            .iter()
            .filter(|kept| kept.until == FOR_GOOD && now.since(kept.since) > RECONNECT_US);
        let mut away: Vec<_> = away.map(|kept| (kept.since, kept.seat)).collect();
        if away.len() < missing {
            return Vec::new();
        }
        away.sort();
        let seats: Vec<Seat> = away[..missing].iter().map(|(_, seat)| *seat).collect();
        self.reserved.retain(|kept| !seats.contains(&kept.seat));
        seats
    }

    /// Whether no player is the host ([`Self::without_host`]).
    pub fn has_no_host(&self) -> bool {
        self.no_host
    }

    /// The seats of the players who are here, or their slots in the co-op lobby. Each has the
    /// key of its player's token.
    pub fn keys_here(&self) -> Vec<(Seat, SeatKey)> {
        let here = self.connections.iter().flatten();
        here.filter_map(|slot| Some((slot.conn.seat, SeatKey::of(slot.conn.token)?)))
            .collect()
    }

    /// The seats of `keep_for_good` whose players are here, and those that are kept for good
    /// already. Each has the key of its player's token.
    pub fn keys_for_good(&self) -> Vec<(Seat, SeatKey)> {
        let mut here = self.keys_here();
        here.retain(|(seat, _)| self.kept_for_good.contains(seat));
        let away = self.reserved.iter().filter(|kept| kept.until == FOR_GOOD);
        let mut keys: Vec<(Seat, SeatKey)> = here
            .into_iter()
            .chain(away.map(|kept| (kept.seat, kept.key)))
            .collect();
        keys.sort_unstable();
        keys
    }

    /// The player who hosts will not play in this process, but joins like the others. Keeps a
    /// seat until `until` for that player, whose token has the key `key`. It is the first
    /// seat when nobody has it, and else the one that a co-op lobby gave to the host. The player
    /// needs a character when `is_new` ([`Self::is_new_in`]). The answer is the seat, or none when
    /// both have a player.
    pub fn reserve_for_host(&mut self, key: SeatKey, until: NetTime, is_new: bool) -> Option<Seat> {
        self.in_process.clear();
        let own = [Seat(0), Seat(self.host_seat)];
        own.into_iter().find(|seat| {
            self.keep(Reserved {
                key,
                seat: *seat,
                until,
                is_new,
                since: NetTime(0),
            })
        })
    }

    /// Where the player who hosts is connected, whose token has the key `key`
    /// ([`Self::reserve_for_host`]). The first seat plays the character of the story. So when its
    /// player has left for good, the player who hosts takes that seat. For that this player joins
    /// this server at `here` once more, and is not connected until then.
    pub fn host_goes_first(
        &mut self,
        now: NetTime,
        key: SeatKey,
        here: SocketAddr,
    ) -> Option<Peer> {
        let (peer, seat) = self.player_of(key)?;
        let first = Seat(0);
        if seat == first || !self.open_seats().contains(&first) {
            return Some(peer);
        }
        self.send_player_away(now, key, here);
        self.reserve(first, key, now.plus(SENT_AWAY_US));
        None
    }

    /// Where the player whose token has the key `key` is connected, and in which seat.
    pub fn player_of(&self, key: SeatKey) -> Option<(Peer, Seat)> {
        let mut open = self.connections.iter().flatten();
        open.find(|slot| SeatKey::of(slot.conn.token) == Some(key))
            .map(|slot| (slot.peer, slot.conn.seat))
    }

    /// Keeps no seat any longer for the player whose token has the key `key`.
    pub fn end_reserve(&mut self, key: SeatKey) {
        self.reserved.retain(|reserved| reserved.key != key);
    }

    /// The seats that nobody has and that are kept for nobody, by rising number.
    pub fn open_seats(&self) -> Vec<Seat> {
        let is_open = |(index, seat): &(usize, &SeatState)| {
            seat.occupant.is_none()
                && (self.reserved.iter()).all(|kept| usize::from(kept.seat.0) != *index)
        };
        let open = self.seats.iter().enumerate().filter(is_open);
        open.map(|(index, _)| Seat(index as u8)).collect()
    }

    /// The players who have a seat, also those who lost the connection and can come back.
    pub fn seat_keys(&self) -> Vec<(Seat, SeatKey)> {
        let open = self.connections.iter().flatten();
        let mut keys: Vec<(Seat, SeatKey)> = open
            .filter_map(|slot| Some((slot.conn.seat, SeatKey::of(slot.conn.token)?)))
            .chain((self.reserved.iter()).map(|reserved| (reserved.seat, reserved.key)))
            .collect();
        keys.sort_unstable();
        keys
    }

    /// Sends the player of `seat` to the server at `to`, because the player's character is
    /// there now. The seat is free at once. A player who lost the connection, or who does not
    /// hear this, is told when they join again within `SENT_AWAY_US`. The answer is false when
    /// the seat has no player, or when the player runs in this process.
    ///
    /// The other server has to keep a seat for the player before (`reserve`).
    pub fn send_away(&mut self, now: NetTime, seat: Seat, to: SocketAddr) -> bool {
        let of_seat = self.seat_keys().into_iter().find(|(own, _)| *own == seat);
        of_seat.is_some_and(|(_, key)| self.send_player_away(now, key, to))
    }

    /// The same for the player whose token has the key `key`. It is remembered also for a
    /// player who is not here now, so the answer is only false for a player of this process.
    pub fn send_player_away(&mut self, now: NetTime, key: SeatKey, to: SocketAddr) -> bool {
        self.send_player_away_until(now, key, to, now.plus(SENT_AWAY_US))
    }

    /// The same, and the server remembers until `until` where the player went.
    pub fn send_player_away_until(
        &mut self,
        now: NetTime,
        key: SeatKey,
        to: SocketAddr,
        until: NetTime,
    ) -> bool {
        let mut open = self.connections.iter().flatten();
        let open = open
            .find(|slot| SeatKey::of(slot.conn.token) == Some(key))
            .map(|slot| slot.peer);
        if open.is_some_and(|peer| self.in_process.contains(&peer)) {
            return false;
        }
        self.reserved.retain(|reserved| reserved.key != key);
        self.sent_away.retain(|sent| sent.key != key);
        self.sent_away.push(SentAway { key, to, until });
        if let Some(peer) = open {
            self.close(now, peer, Refusal::Moved { to });
        }
        true
    }

    /// A verified Connect: a connection in the seat its token keeps (the
    /// token stays the seat's), else the first free seat with a new token
    /// (a retry of one already open changes nothing).
    fn open(&mut self, now: NetTime, peer: Peer, session: u64, credentials: &Credentials) {
        if let Some(open) = self.connection(peer) {
            if open.link.session() == session {
                return;
            }
            // The same address again, without the old one's token: a new
            // player.
            if credentials.reconnect != Some(open.token) {
                self.end(now, peer, Refusal::Kicked("connected again".into()), false);
            }
        }
        // The token of a connection still open that has gone quiet, from
        // this address or another (a new port, before the host timed the
        // old one out, or an attempt whose accept was lost): that player
        // coming back, into the seat the old one leaves.
        let live = credentials.reconnect.and_then(|token| {
            holder(&self.connections, &self.in_process, token)
                .filter(|(_, c)| c.link.quiet_us(now) >= TAKEOVER_QUIET_US)
                .map(|(at, c)| (at, c.seat, c.token))
        });
        let back = credentials.reconnect.and_then(|token| {
            let key = SeatKey::of(token)?;
            let at = (self.reserved.iter()).position(|reserved| reserved.key == key)?;
            Some((at, token))
        });
        let is_new = live.is_none() && back.is_none_or(|(at, _)| self.reserved[at].is_new);
        let (index, token) = match (live, back) {
            (Some((old, seat, token)), _) => {
                self.end(now, old, Refusal::Kicked("joined again".into()), false);
                if let Some(key) = SeatKey::of(token) {
                    self.end_reserve(key);
                }
                (usize::from(seat.0), token)
            }
            (None, Some((at, token))) => {
                let reserved = self.reserved.swap_remove(at);
                (usize::from(reserved.seat.0), token)
            }
            (None, None) => match self.free_seat(peer) {
                Some(index) => (index, self.token(session)),
                None => return,
            },
        };
        if let Some(prev) = self.peer_to_slot.get(&peer).copied()
            && prev != index
        {
            self.end(now, peer, Refusal::Kicked("connected again".into()), false);
        }
        if let Some(old_slot) = self.connections[index].take() {
            self.peer_to_slot.remove(&old_slot.peer);
            self.leave_cells(&old_slot.conn);
        }
        let name = credentials.name.clone();
        let seat = Seat(index as u8);
        self.seats[index].vacate(Some(peer));
        let in_process = self.in_process.contains(&peer);
        let link_config = if in_process {
            link::Config::loopback()
        } else {
            self.config.link
        };
        let mut link = Link::with_config(session, now, link_config);
        if in_process {
            link.set_in_process();
        }
        self.next_conn_id += 1;
        let conn_id = self.next_conn_id;
        let mut conn = Connection {
            id: conn_id,
            link,
            seat,
            token,
            is_new,
            name: name.clone(),
            joined: false,
            loaded: None,
            bases: BaseState::default(),
            every: base_every(&self.config, self.in_process_every(peer), peer),
            paced_fragments: VecDeque::new(),
            paced_at: now,
            window: (now, 0, 0),
            clean_since: now,
            report: ClockReport::default(),
            report_due: false,
            reported_ahead: false,

            stats: ConnectionStats::default(),
            copies: VecDeque::new(),
            theirs: self.lobby.is_some().then(|| credentials.clone()),
            control_queue: VecDeque::new(),
            control_stalled_since: None,
            control_acked: 0,
            control_failed: None,
            dropped_mod_notices: 0,
            last_notice_drop_log: None,
            client_mods: Vec::new(),
            stash_unknown: false,
            cells: None,
            view: self.first_view(seat).map(Arc::new),
            contacts: None,
            place: None,
            ports: None,
            throttle: self.throttle_of(peer, seat),
        };
        // In the lobby the welcome waits for `begin`. A player who joins
        // after Start is told at once that the game is starting.
        match self.lobby {
            None => send_control(&mut conn, Some(now), self.welcome(seat, token)),
            Some(Lobby::Starting) => {
                send_control(&mut conn, Some(now), Message::Start.to_bytes());
            }
            Some(Lobby::Gathering) => {}
        }
        self.connections[index] = Some(Slot { peer, conn });
        self.peer_to_slot.insert(peer, index);
        self.events.push_back(match self.lobby {
            Some(_) => ServerEvent::LobbyJoined { slot: index, name },
            None => ServerEvent::Joined { peer, seat, name },
        });
        self.join_waiting();
    }

    /// Sends the level and a keyframe to connections that have neither,
    /// while the world runs and has a snapshot.
    fn join_waiting(&mut self) {
        if self.phase == Phase::Running && (self.cells.is_some() || self.is_outside) {
            self.join_cells();
            return;
        }
        if self.phase != Phase::Running
            || self.ring.newest().is_none()
            || self
                .connections
                .iter()
                .flatten()
                .all(|slot| slot.conn.joined)
        {
            return;
        }
        self.idle_ticks = 0;
        let level = Message::Level(self.level.clone()).to_bytes();
        for slot in self
            .connections
            .iter_mut()
            .flatten()
            .filter(|slot| !slot.conn.joined)
        {
            slot.conn.joined = true;
            slot.conn.bases.forget();
            slot.conn.paced_fragments.clear();
            slot.conn.bases.due = true;
            send_control(&mut slot.conn, None, level.clone());
        }
    }

    fn session(&mut self, now: NetTime, from: Peer, bytes: &[u8]) {
        let Some(connection) = self.connection_mut(from) else {
            self.strays += 1;
            return;
        };
        let Ok(received) = connection.link.receive(now, bytes) else {
            return;
        };
        let mut commands = None;
        let cell_commands = (received.frames())
            .filter(|frame| frame.kind == frame::CELL_COMMANDS)
            .filter_map(|frame| CellCommands::read(frame.payload).ok())
            .max_by_key(|commands| commands.run.newest);
        for frame in received.frames() {
            if frame.kind == frame::COMMANDS
                && let Ok(frame) = Commands::decode(frame.payload)
            {
                // Latest wins: a packet carries one; keep the newest.
                if commands.is_none_or(|kept: Commands| frame.newest >= kept.newest) {
                    commands = Some(frame);
                }
            }
        }
        let disconnect = received
            .frames()
            .find(|frame| frame.kind == frame::DISCONNECT)
            .map(|frame| {
                Refusal::decode(&mut wire::Reader::new(frame.payload)).unwrap_or(Refusal::Left)
            });
        let messages: Vec<Vec<u8>> = connection.link.take_messages().collect();
        if let Some(why) = disconnect {
            self.end(now, from, why, false);
            return;
        }
        if let Some(connection) = self.connection_mut(from) {
            connection.bases.large.heard(&connection.link);
            if let Some(cells) = connection.cells.as_deref_mut() {
                cells.heard(&connection.link, now);
            }
            flush_control(connection, now);
        }
        if let Some(commands) = cell_commands {
            self.take_cell_commands(now, from, &commands);
        } else if let Some(commands) = commands {
            self.take_commands(now, from, &commands);
        }
        for message in messages {
            match Message::decode(&message) {
                Ok(message) => self.take_message(from, message),
                Err(_) => self.close(now, from, Refusal::Kicked("malformed message".to_string())),
            }
        }
    }

    fn take_message(&mut self, from: Peer, message: Message<'_>) {
        let epoch = self.epoch;
        let phase = self.phase;
        let lobby = self.lobby;
        let Some(&slot_idx) = self.peer_to_slot.get(&from) else {
            return;
        };
        let Some(slot) = self.connections[slot_idx].as_mut() else {
            return;
        };
        let connection = &mut slot.conn;
        let switched = connection.is_switched();
        match message {
            Message::CellLoaded(loaded) => self.cell_loaded(from, loaded),
            Message::CellAction(asked) => self.cell_action(from, asked),
            // They speak of the classic form's snapshots.
            Message::Loaded { .. } | Message::Resync if switched => {}
            Message::Loaded {
                epoch: theirs,
                tick,
                check,
            } if theirs == epoch => {
                // The client may have started from a filtered snapshot, which
                // is not the host's whole one.
                let known = lookup_view(&connection.bases, tick)
                    .map(|view| Check::of(&view.hash()))
                    .or_else(|| {
                        (connection.bases.pinned.as_ref())
                            .filter(|pin| pin.stepped.tick == tick)
                            .map(|pin| pin.stepped.check())
                    })
                    .or_else(|| self.ring.get(tick).map(Stepped::check));
                let newer_confirmed = matches!(
                    connection.bases.confirmed,
                    Confirmed(Some((at, newer))) if at == epoch && newer >= tick
                );
                if known.is_some_and(|known| known != check) {
                    // It takes the install's state whole: a keyframe as soon
                    // as the world runs, not at the next step (the host's
                    // own client gates its steps, and a reload's install
                    // never agrees, I30 P13).
                    owe_keyframe(connection);
                    connection.bases.due = true;
                    self.events
                        .push_back(ServerEvent::InstallDiffers { peer: from, epoch });
                } else if known.is_some() {
                    self.ring
                        .confirm(&mut connection.bases.confirmed, epoch, tick);
                    connection.bases.large.base_arrived();
                } else if !newer_confirmed {
                    // The host no longer has the snapshot, so nobody can say
                    // whether the player's world is right.
                    owe_keyframe(connection);
                    connection.bases.due = true;
                }
                connection.loaded = Some(epoch);
                connection.bases.large.committed();
                self.events
                    .push_back(ServerEvent::Loaded { peer: from, epoch });
            }
            // The player asked before it had the keyframe on its way.
            Message::Resync if connection.bases.large.brings_keyframe() => {}
            Message::Resync => {
                // What waits behind a difference in parts is made against
                // it, so the keyframe then follows both.
                if connection.bases.large.behind.is_empty() {
                    connection.bases.large.cancel();
                }
                owe_keyframe(connection);
                connection.bases.due = true;
            }
            Message::Choose { pick, swap } if lobby == Some(Lobby::Gathering) => {
                let slot = usize::from(connection.seat.0);
                self.events
                    .push_back(ServerEvent::LobbyChoose { slot, pick, swap });
            }
            Message::Ready(on) if lobby == Some(Lobby::Gathering) => {
                let slot = usize::from(connection.seat.0);
                self.events.push_back(ServerEvent::LobbyReady { slot, on });
            }
            Message::ClientMods(mods) => {
                connection.client_mods = mods.clone();
                if lobby.is_some() {
                    let slot = usize::from(connection.seat.0);
                    self.events
                        .push_back(ServerEvent::LobbyClientMods { slot, mods });
                }
            }
            // Actions name objects by their index in the module: only a
            // player who holds this epoch's world acts on it, and none while
            // a module is coming in.
            Message::Action(action)
                if connection.loaded == Some(epoch)
                    && !matches!(phase, Phase::Installing { .. }) =>
            {
                let seat = connection.seat;
                let action = cells::action_without_cell(self.cells.as_deref(), switched, action)
                    .filter(|action| has_room(&self.actions, seat, action));
                match action {
                    Some(action) => match self.refused_action(seat, &action) {
                        Some(why) => self.notice(seat, why),
                        None => self.actions.push((seat, action)),
                    },
                    None => connection.stats.actions_dropped += 1,
                }
            }
            _ => {}
        }
    }

    fn take_commands(&mut self, now: NetTime, from: Peer, commands: &Commands) {
        let epoch = self.epoch;
        let Some(&slot_idx) = self.peer_to_slot.get(&from) else {
            return;
        };
        let Some(slot) = self.connections[slot_idx].as_mut() else {
            return;
        };
        let connection = &mut slot.conn;
        // The client uses the cell form already, and this came late.
        if connection.is_switched() {
            return;
        }
        if commands.epoch == epoch
            && let Some(tick) = commands.confirmed
        {
            let advanced = self
                .ring
                .confirm(&mut connection.bases.confirmed, epoch, tick);
            if advanced || connection.bases.confirmed == Confirmed(Some((epoch, tick))) {
                connection.bases.confirmed_mask = commands.confirmed_mask;
            }
            // By the pin's own tick: a keyframe that took seconds is older
            // than the ring.
            if (connection.bases.pinned.as_ref()).is_some_and(|pin| tick >= pin.stepped.tick) {
                connection.bases.large.base_arrived();
            }
            if connection
                .bases
                .pinned
                .as_ref()
                .is_some_and(|pin| pin.stepped.tick < tick && self.ring.get(tick).is_some())
            {
                connection.bases.pinned = None;
            }
        }
        self.take_run(now, slot_idx, commands.epoch, commands);
    }

    /// Takes the commands `commands`, which are for the epoch `of`, of the
    /// player in slot `slot_idx`.
    fn take_run(&mut self, now: NetTime, slot_idx: usize, of: u16, commands: &CommandRun) {
        let (epoch, running, last) = (self.epoch, self.phase == Phase::Running, self.last);
        let Some(slot) = self.connections[slot_idx].as_mut() else {
            return;
        };
        let connection = &mut slot.conn;
        let seat = &mut self.seats[usize::from(connection.seat.0)];
        if of != epoch || !running || connection.loaded != Some(epoch) {
            connection.stats.dropped += 1;
            return;
        }
        let stepped = last.map_or(0, |(tick, _)| tick);
        let (rate, age_us) = (self.config.rate, connection.link.age_us());
        // The player made the command for this tick at most `PRESS_US` ago,
        // however late it is for the clock of the host.
        let is_new = |tick: u64| {
            let before = time_us(rate, commands.newest.saturating_sub(tick));
            age_us.is_some_and(|age| age.saturating_add_signed(before) <= PRESS_US)
        };
        for (tick, command, lag) in commands.iter() {
            let slot = (tick % SEAT_BUFFER as u64) as usize;
            // The step of its tick is so long ago that the note of it is gone.
            let is_long_ago = seat.applied[slot].is_some_and(|applied| applied.tick > tick);
            // The host can still be stepping the tick beside the network.
            let applied = seat.applied[slot].as_mut().filter(|a| a.tick == tick);
            if tick <= stepped || applied.is_some() {
                let missed = applied.filter(|applied| applied.missed).map(|applied| {
                    applied.missed = false;
                    applied.stepped_at
                });
                let late = seat.hear(tick, command);
                if is_long_ago && let Some(late) = late.filter(|_| is_new(tick)) {
                    seat.take_late(command, lag, late);
                    connection.stats.late += 1;
                    connection.report.late += 1;
                }
                if let Some(stepped_at) = missed {
                    let late_us = stepped_at.map_or(0, |at| now.since(at));
                    if let Some(late) = late.filter(|_| late_us <= PRESS_US || is_new(tick)) {
                        seat.take_late(command, lag, late);
                    }
                    connection.stats.late += 1;
                    connection.report.late += 1;
                    connection.report.miss = connection.report.miss.max(Some(tick));
                    connection.report_due = true;
                    // How late, by the step it missed.
                    if let Some(at) = stepped_at {
                        connection.report.take(tick, -(now.since(at) as i64));
                    }
                }
                continue;
            }
            if tick > stepped + SEAT_BUFFER as u64 {
                connection.stats.dropped += 1;
                continue;
            }
            seat.note(tick, command);
            if seat.waiting[slot].is_some_and(|waiting| waiting.tick == tick) {
                continue;
            }
            seat.waiting[slot] = Some(Waiting {
                tick,
                command: *command,
                lag,
                arrived: now,
            });
        }
    }

    // -----------------------------------------------------------------
    // The authority loop's side.

    /// The commands the authority steps `tick` with (see the module docs).
    pub fn commands_for(&mut self, tick: u64) -> TickInput {
        let mut input = TickInput::default();
        let running = self.phase == Phase::Running;
        for (index, seat) in self.seats.iter_mut().enumerate() {
            let Some(_peer) = seat.occupant else {
                continue;
            };
            let Some(slot_entry) = self.connections.get_mut(index).and_then(Option::as_mut) else {
                continue;
            };
            let connection = &mut slot_entry.conn;
            if !running {
                continue;
            }
            let slot = (tick % SEAT_BUFFER as u64) as usize;
            // Still loading this epoch (a late loader): idle until it plays.
            if connection.loaded != Some(self.epoch) {
                if let Some(idle) = seat.idle {
                    input.insert(Seat(index as u8), idle);
                }
                continue;
            }
            let own = seat.waiting[slot]
                .take()
                .filter(|waiting| waiting.tick == tick);
            let arrived = own.map(|waiting| waiting.arrived);
            let (command, missed) = match own {
                Some(waiting) => {
                    let command = (waiting.command, waiting.lag);
                    seat.missing = 0;
                    seat.is_late = false;
                    seat.last = Some(command);
                    seat.idle = Some(waiting.command.idle());
                    (Some(command), false)
                }
                None => {
                    seat.missing += 1;
                    let most = match seat.is_late {
                        true => LATE_SUBSTITUTE_TICKS,
                        false => SUBSTITUTE_TICKS,
                    };
                    let repeat = seat.last.filter(|_| seat.missing <= most);
                    if repeat.is_some() {
                        connection.stats.substituted += 1;
                        connection.report.substituted += 1;
                    } else {
                        connection.stats.none += 1;
                    }
                    connection.report.miss = connection.report.miss.max(Some(tick));
                    connection.report_due = true;
                    (repeat.or(seat.idle.map(|idle| (idle, 0))), true)
                }
            };
            seat.applied[slot] = Some(Applied {
                tick,
                missed,
                arrived,
                stepped_at: None,
            });
            if let Some((mut command, lag)) = command {
                let pressed = std::mem::take(&mut seat.pressed);
                command.buttons |= pressed.buttons;
                command.holds |= pressed.holds;
                command.extra |= pressed.extra;
                input.insert(Seat(index as u8), command);
                // As the client saw it: 0 from a client in lockstep.
                input.set_view_lag(Seat(index as u8), lag);
            }
        }
        input
    }

    /// The authority stepped `snapshot` at `now` with `input` (what
    /// `commands_for` gave, with whatever the host added for seats no
    /// client occupies, or a replay's): both are kept for deltas, and due
    /// frames are marked.
    pub fn stepped(&mut self, now: NetTime, input: &TickInput, snapshot: &Snapshot) {
        self.keep_stepped(now, input, Stepped::new(snapshot));
    }

    /// `stepped` with a snapshot shared already: it is split only when a
    /// frame, a hold or a joiner reads it (`Stepped::shared`).
    pub fn stepped_shared(&mut self, now: NetTime, input: &TickInput, snapshot: Arc<Snapshot>) {
        let hides = |slot: &Slot| {
            let view = slot.conn.view.as_ref();
            view.is_some_and(|view| view.hides())
        };
        let kept = self.connections.iter().flatten().any(hides);
        self.newest_whole = kept.then(|| snapshot.clone());
        self.keep_stepped(now, input, Stepped::shared(snapshot.clone()));
        self.tell_contacts(now, &snapshot);
    }

    /// `stepped` with a snapshot split already (`Stepped::new_hashed`,
    /// made on the caller's step thread).
    pub fn stepped_split(&mut self, now: NetTime, input: &TickInput, stepped: Stepped) {
        self.keep_stepped(now, input, stepped);
    }

    /// Whether a frame can be made of `tick` (its players' snapshots go
    /// every `ServerConfig::every` ticks at the most, every multiple of it
    /// when the link is poor, and staggered by seat when `seats > 4`): the
    /// ticks worth splitting before one asks. A tick no frame reads is kept
    /// unsplit, and the ring drops it first.
    pub fn sends_on(&self, tick: u64) -> bool {
        let mut any_remote = false;
        let seats = self.config.seats;
        for slot in self.connections.iter().flatten() {
            if !slot.conn.joined || self.in_process.contains(&slot.peer) {
                continue;
            }
            any_remote = true;
            let idle_ticks = slot.conn.idle_ticks(self.idle_ticks);
            let effective = effective_every(slot.conn.every, false, idle_ticks);
            let stagger = if seats > 4 {
                u64::from(slot.conn.seat.0)
            } else {
                0
            };
            if (tick + stagger).is_multiple_of(u64::from(effective)) {
                return true;
            }
        }
        !any_remote && tick.is_multiple_of(u64::from(self.config.every.clamp(1, MAX_EVERY)))
    }

    /// Whether the peers in this process get a frame of `tick`
    /// (`set_in_process_every`).
    pub fn sends_own_on(&self, tick: u64) -> bool {
        tick.is_multiple_of(u64::from(self.in_process_every))
    }

    fn has_remote(&self) -> bool {
        self.connections
            .iter()
            .flatten()
            .any(|slot| slot.conn.joined && !self.in_process.contains(&slot.peer))
    }

    fn keep_stepped(&mut self, now: NetTime, input: &TickInput, stepped: Stepped) {
        let tick = stepped.tick;
        let was_idle = self.idle_ticks >= IDLE_TICKS;
        let is_idle = self.has_remote() && {
            let prev_input = self.applied.back().map(|(_, prev)| prev.as_ref());
            let commands_idle = input.iter().all(|(seat, c)| {
                *c == c.idle() && prev_input.is_some_and(|prev| prev.get(seat) == Some(c))
            });
            input.actions().is_empty()
                && commands_idle
                && self
                    .ring
                    .newest()
                    .is_some_and(|prev| world_content_eq(prev.parts(), stepped.parts()))
        };
        self.idle_ticks = if is_idle {
            self.idle_ticks.saturating_add(1)
        } else {
            0
        };
        self.keep_input(now, tick, input);
        self.ring.push(stepped);
        self.cache.clear();
        self.note_step(now, tick, was_idle);
    }

    /// Keeps what the authority applied at `tick`, which it stepped at `now`.
    fn keep_input(&mut self, now: NetTime, tick: u64, input: &TickInput) {
        while self.applied.back().is_some_and(|(last, _)| *last >= tick) {
            self.applied.pop_back();
        }
        self.applied.push_back((tick, Arc::new(input.clone())));
        while self.applied.len() > SERVER_RING + 1 {
            self.applied.pop_front();
        }
        self.last = Some((tick, now));
    }

    /// What follows from the step of `tick` for the connections: who joins, how
    /// early the commands came, and to whom a snapshot is due. `was_idle` says
    /// whether nothing had changed for a while before it.
    fn note_step(&mut self, now: NetTime, tick: u64, was_idle: bool) {
        self.flush_mod_notices(now, tick);
        self.join_waiting();
        let slot = (tick % SEAT_BUFFER as u64) as usize;
        let in_process = &self.in_process;
        let idle_ticks = self.idle_ticks;
        let in_process_every = self.in_process_every;
        let seats = self.config.seats;
        for slot_entry in self.connections.iter_mut().flatten() {
            let peer = slot_entry.peer;
            let connection = &mut slot_entry.conn;
            // The seat's command for this tick: how long before the step
            // it came (its slack).
            if let Some(applied) = self.seats[usize::from(connection.seat.0)].applied[slot]
                .as_mut()
                .filter(|applied| applied.tick == tick)
            {
                applied.stepped_at = Some(now);
                if let Some(arrived) = applied.arrived {
                    let slack = now.since(arrived) as i64;
                    connection.stats.commands += 1;
                    connection.stats.slack_sum_us += slack;
                    connection.report.take(tick, slack);
                    connection.report_due = true;
                }
            }
            let in_proc = in_process.contains(&peer);
            let in_process = in_proc.then_some(in_process_every);
            let base = base_every(&self.config, in_process, peer);
            adapt(connection, now, base);
            let idle_ticks = connection.idle_ticks(idle_ticks);
            let effective = effective_every(connection.every, in_proc, idle_ticks);
            let stagger = if seats > 4 {
                u64::from(connection.seat.0)
            } else {
                0
            };
            if let Some(cells) = connection.switched_cells() {
                cells.note_step(tick, effective);
                continue;
            }
            if connection.joined
                && ((was_idle && idle_ticks == 0 && !in_proc)
                    || (tick + stagger).is_multiple_of(u64::from(effective)))
            {
                connection.bases.due = true;
                // No delta goes while the player waits for a large
                // snapshot, so the report goes by itself.
                if !connection.bases.large.base_ready() && connection.paced_fragments.is_empty() {
                    connection.reported_ahead = false;
                    attach_clock_report(connection, &mut self.scratch);
                    connection.reported_ahead = true;
                }
            }
        }
    }

    /// The world stopped after its newest tick to install `request`:
    /// every client gets that tick's snapshot with the request, and starts
    /// planning.
    pub fn installing(&mut self, request: InstallRequest) {
        let Some(tick) = self.newest_tick() else {
            return;
        };
        self.encode_gen = self.encode_gen.wrapping_add(1);
        self.phase = Phase::Installing { tick };
        // The host's own word on who has which cell stays. The install can
        // still be abandoned.
        let kept = |action: &Action| matches!(action, Action::CellReady { .. });
        self.actions.retain(|(_, action)| kept(action));
        for seat in &mut self.seats {
            seat.clear();
        }
        let message = |payload: &[u8]| {
            Message::Installing {
                request: request.clone(),
                payload,
            }
            .to_bytes()
        };
        if let Some(newest) = self.ring.newest().cloned() {
            self.stop_clients(&newest, message);
        }
        self.stop_cells(&message(&[]));
    }

    /// The world holds after its newest tick (a movie, a break: the host
    /// steps none): every client gets that tick's snapshot and stops
    /// predicting until `release`. Only from running (an install holds
    /// them already). As for an install, the seats' commands made before
    /// it are dropped: each client forgets what it predicted past the hold
    /// and starts again from it.
    pub fn hold(&mut self) {
        if self.phase != Phase::Running {
            return;
        }
        let Some(tick) = self.newest_tick() else {
            return;
        };
        self.encode_gen = self.encode_gen.wrapping_add(1);
        self.phase = Phase::Held { tick };
        for seat in &mut self.seats {
            seat.clear();
        }
        if let Some(newest) = self.ring.newest().cloned() {
            self.stop_clients(&newest, |payload| Message::Hold { payload }.to_bytes());
        }
        self.hold_cells(tick);
    }

    /// The hold ends: the world goes on from where it stopped, every client
    /// told (`Resume`, as after an install), and those who came meanwhile
    /// join.
    pub fn release(&mut self, now: NetTime) {
        if let Phase::Held { tick } = self.phase {
            self.resume(now, tick, Vec::new());
            self.join_waiting();
        }
    }

    /// The players' actions waiting for the next tick stepped, by seat in
    /// arrival order (a resume the host steps again for).
    pub fn waiting(&self) -> &[(Seat, sim::action::Action)] {
        &self.actions
    }

    /// Every joined client gets `newest`'s snapshot in the message `wrap`
    /// makes of its payload; none is due a frame until the world runs.
    ///
    /// When a client has already confirmed `newest` (or received a reliable
    /// keyframe for it), emit a minimal header-only stub (~13 B) so
    /// `Client::take_payload` matches `ClientRing::holds` without re-sending
    /// a full keyframe.
    ///
    /// A guest who has nothing the payload could be made against is sent a
    /// keyframe first when the world holds, and the message after it. When
    /// a module comes in, that guest gets the message at once, without a
    /// payload, and then the keyframe of the install's result
    /// (`installed`). So does a guest who waits for a large snapshot still.
    fn stop_clients(&mut self, newest: &Stepped, wrap: impl Fn(&[u8]) -> Vec<u8>) {
        let ring = &self.ring;
        let applied = &self.applied;
        let in_process = &self.in_process;
        let holds = matches!(self.phase, Phase::Held { .. });
        let epoch = self.epoch;
        let many_seats = self.config.seats > 4;
        let newest_filtered = many_seats || newest.positions().is_some();
        for slot in self.connections.iter_mut().flatten() {
            let connection = &mut slot.conn;
            if !connection.joined || connection.is_switched() {
                continue;
            }
            let single_seat = many_seats || connection.view.is_some();
            // What the player may know of `newest`, when that is not all.
            let told = (connection.view.as_ref())
                .and_then(|view| view.told(newest, self.newest_whole.as_deref(), newest.parts()));
            let check =
                (told.as_ref()).map_or_else(|| newest.check(), |told| Check::of(&told.hash()));
            connection.bases.due = false;
            connection.bases.encoding = None;
            connection.paced_fragments.clear();
            connection.forget_report();
            let filter_view =
                newest_filtered || single_seat || !connection.bases.sent_views.is_empty();
            let already_holds = (connection.bases.confirmed
                == Confirmed(Some((epoch, newest.tick)))
                || connection
                    .bases
                    .pinned
                    .as_ref()
                    .is_some_and(|pin| pin.stepped.tick == newest.tick && !pin.from_install))
                && lookup_view(&connection.bases, newest.tick)
                    .map_or(told.is_none(), |v| Check::of(&v.hash()) == check);
            let base = baseline(ring, applied, &connection.bases)
                .filter(|base| base.stepped.tick < newest.tick);
            let own = in_process.contains(&slot.peer);
            let nothing = !own && !already_holds && base.is_none();
            let busy =
                connection.bases.large.sending() || !connection.bases.large.behind.is_empty();
            if !own && !holds && (nothing || busy || connection.bases.large.uncommitted()) {
                connection.bases.large.cancel();
                keyframe_next(connection);
                send_control(connection, None, wrap(&[]));
                continue;
            }
            let mut payload = Vec::new();
            put_payload_head(&mut payload, 0, connection.every);
            let only_seat = single_seat.then_some(connection.seat);
            if already_holds || nothing {
                let mut header = Vec::new();
                FrameHeader {
                    epoch,
                    tick: newest.tick,
                    baseline: None,
                    check,
                }
                .write(&mut header);
                let empty = TickInput::default();
                put_payload_body_for(&mut payload, &header, &empty, &empty, only_seat);
            } else if filter_view {
                let base_view = base.and_then(|base| {
                    lookup_view_for_base(&connection.bases, &base.stepped)
                        .map(|parts| (base, parts))
                });
                let full = told.map_or_else(|| Arc::clone(newest.shared_parts()), Arc::new);
                let mut frame = Vec::new();
                let empty = TickInput::default();
                let commands = applied_at(applied, newest.tick).map_or(&empty, Arc::as_ref);
                let (base_pair, base_commands) = match &base_view {
                    Some((base, base_parts)) => (
                        Some((base.stepped.tick, base_parts.as_ref())),
                        base.commands.as_ref(),
                    ),
                    None => (None, &empty),
                };
                encode_parts_frame(epoch, newest.tick, &full, base_pair, &mut frame);
                put_payload_body_for(&mut payload, &frame, commands, base_commands, only_seat);
                record_view(&mut connection.bases, ring, newest.tick, full);
            } else {
                body(
                    newest,
                    base.as_ref(),
                    applied,
                    epoch,
                    only_seat,
                    &mut payload,
                );
            }
            if nothing {
                keyframe_next(connection);
            }
            if nothing || busy {
                connection.bases.large.behind.push_back(wrap(&payload));
            } else {
                send_control(connection, None, wrap(&payload));
            }
        }
    }

    /// The world runs again after `tick`: every joined client told.
    fn resume(&mut self, now: NetTime, tick: u64, late: Vec<Peer>) {
        self.phase = Phase::Running;
        self.last = Some((tick, now));
        self.idle_ticks = 0;
        let resume = Message::Resume { tick }.to_bytes();
        for slot in self.connections.iter_mut().flatten() {
            if !slot.conn.joined || slot.conn.resume_cells(now, &resume) {
                continue;
            }
            if slot.conn.bases.large.sending() {
                slot.conn.bases.large.behind.push_back(resume.clone());
            } else {
                // A hold whose keyframe has not started never reached the
                // player.
                slot.conn.bases.large.behind.clear();
                send_control(&mut slot.conn, Some(now), resume.clone());
            }
        }
        self.events.push_back(ServerEvent::Resumed { tick, late });
    }

    /// The install `installing` announced will not happen (its plan
    /// failed): the world goes on where it stopped, in the same epoch.
    pub fn abandon_install(&mut self, now: NetTime) {
        let Phase::Installing { tick } = self.phase else {
            return;
        };
        self.resume(now, tick, Vec::new());
    }

    /// Whether a connection occupies a seat.
    pub fn occupied(&self, seat: Seat) -> bool {
        self.seats
            .get(usize::from(seat.0))
            .is_some_and(|state| state.occupant.is_some())
    }

    /// The number of the connection in `seat`. No other connection of the
    /// session has the same one, also when it gets the same seat later.
    pub fn connection_in(&self, seat: Seat) -> Option<u64> {
        let slot = self.connections.get(usize::from(seat.0))?.as_ref()?;
        Some(slot.conn.id)
    }

    /// The name of the player in `seat`, as the player gave it.
    pub fn name_in(&self, seat: Seat) -> Option<&str> {
        let slot = self.connections.get(usize::from(seat.0))?.as_ref()?;
        Some(&slot.conn.name)
    }

    /// Whether the seat was free when the player in it came. It is false for a player who
    /// came back, or whose ship came from another server, because the seat was kept then
    /// (`Self::reserve`). It is true for a player who hosts and has no character yet
    /// (`Self::reserve_for_host`).
    pub fn is_new_in(&self, seat: Seat) -> bool {
        let slot = self.connections.get(usize::from(seat.0));
        slot.and_then(Option::as_ref)
            .is_some_and(|slot| slot.conn.is_new)
    }

    /// The host committed the install: `after` (its result) starts the
    /// next epoch; every client gets the announcement.
    pub fn installed(&mut self, now: NetTime, announcement: Announcement, after: &Snapshot) {
        self.begin_install(now, announcement, after, false);
    }

    /// `installed` for a load in place (a save of the module the players
    /// are in). `after` is the save's state, which no guest can compute, so
    /// every guest gets its keyframe.
    pub fn reloaded(&mut self, now: NetTime, announcement: Announcement, after: &Snapshot) {
        self.begin_install(now, announcement, after, true);
    }

    /// `reloaded` for a save whose players are in no area, but in open space or
    /// in the room inside of a ship. An install always names an area, so the
    /// clients load the area that this space is like, and `after` is that area
    /// without anything that happened. Then the players begin in the cell form,
    /// as somebody who joins a session with several active cells.
    pub fn reloaded_outside(&mut self, now: NetTime, announcement: Announcement, after: &Snapshot) {
        self.begin_install(now, announcement, after, true);
        self.is_outside = true;
    }

    fn begin_install(
        &mut self,
        now: NetTime,
        announcement: Announcement,
        after: &Snapshot,
        reload: bool,
    ) {
        let tick = after.tick;
        self.epoch = self.epoch.wrapping_add(1);
        self.encode_gen = self.encode_gen.wrapping_add(1);
        self.actions.clear();
        self.pending_mod_notices.clear();
        self.idle_ticks = 0;
        self.end_cell_form();
        self.is_outside = false;
        self.newest_whole = None;
        self.ring.begin_epoch(self.epoch);
        let first = Stepped::new(after);
        self.ring.push(first.clone());
        self.cache.clear();
        let commands = applied_at(&self.applied, tick)
            .cloned()
            .unwrap_or_else(|| Arc::new(TickInput::default()));
        let message = |keyframe| {
            Message::Installed {
                epoch: self.epoch,
                keyframe,
                announcement: announcement.clone(),
            }
            .to_bytes()
        };
        let messages = [message(false), message(true)];
        let filter_view = self.config.seats > 4 || first.positions().is_some();
        let in_process = &self.in_process;
        for slot in self.connections.iter_mut().flatten() {
            let connection = &mut slot.conn;
            if !connection.joined {
                continue;
            }
            // The host's own client keeps what it was told: it starts from
            // a keyframe once the world runs, as fast as ever.
            let own = in_process.contains(&slot.peer);
            // A client that computed the result would know what is hidden from
            // its player.
            let hides = (connection.view.as_ref()).is_some_and(|view| view.hides());
            let whole = hides
                || (!own && (reload || connection.stash_unknown || connection.bases.keyframe_owed));
            let filter_view = filter_view || connection.view.is_some();
            if !own {
                connection.bases.large.installed(whole);
            }
            // The first keyframe of an epoch waits for none before it.
            keyframe_next(connection);
            if !whole {
                connection.bases.keyframe_owed = false;
                connection.bases.due = false;
                connection.bases.pinned = Some(Base {
                    stepped: first.clone(),
                    commands: commands.clone(),
                    from_install: true,
                });
                connection.bases.pinned_view = filter_view.then(|| {
                    let parts = Arc::clone(first.shared_parts());
                    connection
                        .bases
                        .sent_views
                        .push_back((tick, Arc::clone(&parts)));
                    (tick, parts)
                });
            }
            let message = messages[usize::from(whole)].clone();
            send_control(connection, Some(now), message);
        }
        if reload {
            for (seat, state) in (0..).map(Seat).zip(&mut self.seats) {
                state.resume(after.body(seat));
            }
        }
        self.level = LevelRequest::Module(announcement);
        self.phase = Phase::Waiting { tick, since: now };
        self.downloads_since = None;
    }

    /// Whether the world may step now. After an install it waits until
    /// every joined client has loaded, or `load_wait_us`; then it resumes
    /// (telling every client) and joins those who came meanwhile. Once it
    /// waits only for guests who still download the install's keyframe, it
    /// waits `KEYFRAME_WAIT_US` more at the most.
    pub fn can_step(&mut self, now: NetTime) -> bool {
        let (tick, since) = match self.phase {
            Phase::Running => return true,
            Phase::Installing { .. } | Phase::Held { .. } => return false,
            Phase::Waiting { tick, since } => (tick, since),
        };
        let epoch = self.epoch;
        let mut total = 0usize;
        let mut downloading = 0usize;
        let mut late = Vec::new();
        for slot in self.connections.iter().flatten() {
            if !slot.conn.joined {
                continue;
            }
            total += 1;
            if slot.conn.loaded != Some(epoch) {
                late.push(slot.peer);
                downloading += usize::from(slot.conn.bases.large.awaits_install());
            }
        }
        let loaded = total.saturating_sub(late.len());
        let min_pct = if self.config.seats > 4 {
            usize::from(self.config.quorum_percent.clamp(1, 100))
        } else {
            100
        };
        let quorum_met = total == 0 || loaded * 100 >= total * min_pct;
        self.downloads_since =
            (downloading == late.len()).then(|| self.downloads_since.unwrap_or(now));
        let waited = now.since(since) >= self.config.load_wait_us
            || (self.downloads_since).is_some_and(|began| now.since(began) >= KEYFRAME_WAIT_US);
        if !quorum_met && !waited {
            return false;
        }
        self.resume(now, tick, late);
        self.join_waiting();
        true
    }

    // -----------------------------------------------------------------
    // Sending & off-lock encoding.

    /// Extracts the next snapshot encode job without running compression
    /// under lock. Cache hits are enqueued directly; cache misses and
    /// keyframes return `Some(EncodeJob)`.
    pub fn poll_encode_job(&mut self, now: NetTime) -> Option<EncodeJob> {
        self.poll_encode_job_excluding(now, None)
    }

    /// Like `poll_encode_job`, skipping `exclude` (e.g. an in-process
    /// loopback client driven on the game thread).
    pub fn poll_encode_job_excluding(
        &mut self,
        now: NetTime,
        exclude: Option<Peer>,
    ) -> Option<EncodeJob> {
        let len = self.connections.len();
        for turn in 0..len {
            let idx = (self.poll_cursor + turn) % len;
            let Some(slot) = self.connections[idx].as_mut() else {
                continue;
            };
            flush_paced(&mut slot.conn, now);
            if Some(slot.peer) != exclude
                && let Some(job) = self.encode_job(now, idx, false)
            {
                return Some(EncodeJob(Work::Classic(Box::new(job))));
            }
        }
        self.cells_job(now, |peer| Some(peer) != exclude)
            .map(|job| EncodeJob(Work::Cells(job)))
    }

    /// The encode job of the snapshot due for connection `idx`, if it can
    /// start now. A delta that was encoded for another player already goes
    /// out at once and makes no job. With `cached`, only such a delta is
    /// taken.
    ///
    /// While the world waits after an install or holds, only a guest's
    /// keyframe starts. While a module comes in, nothing does.
    fn encode_job(&mut self, now: NetTime, idx: usize, cached: bool) -> Option<ClassicJob> {
        if matches!(self.phase, Phase::Installing { .. }) {
            return None;
        }
        let slot = self.connections[idx].as_mut()?;
        let conn = &mut slot.conn;
        if !conn.bases.due
            || conn.bases.encoding.is_some()
            || !conn.paced_fragments.is_empty()
            || conn.bases.large.sending()
            || conn.throttle.blocked(now)
        {
            return None;
        }
        let own = self.in_process.contains(&slot.peer);
        let running = self.phase == Phase::Running;
        let newest = self.ring.newest()?.clone();
        let single_seat = self.config.seats > 4 || conn.view.is_some();
        let filter_view = single_seat || newest.positions().is_some();
        let seat = conn.seat;
        let only_seat = single_seat.then_some(seat);
        let base = baseline(&self.ring, &self.applied, &conn.bases);
        if running
            && base
                .as_ref()
                .is_some_and(|base| base.stepped.tick >= newest.tick)
        {
            conn.bases.due = false;
            return None;
        }
        let (base, base_view) = with_view(conn, base, filter_view);
        let waits = match &base {
            None => cached || (own && !running) || keyframe_waits(conn, now),
            Some(_) => !running || !conn.bases.large.base_ready(),
        };
        if waits {
            return None;
        }
        let every = effective_every(conn.every, own, self.idle_ticks);
        let mut job = ClassicJob {
            peer: slot.peer,
            conn_id: conn.id,
            job_id: 0,
            seat,
            only_seat,
            filter_view,
            base_view: base_view
                .zip(base.as_ref())
                .map(|(parts, base)| (base.stepped.tick, parts)),
            entity_skips: BTreeMap::new(),
            epoch: self.epoch,
            encode_gen: self.encode_gen,
            newest,
            base,
            applied_now: applied_at(&self.applied, self.ring.newest()?.tick)
                .map_or_else(|| Arc::new(TickInput::default()), Arc::clone),
            since_us: self.last.map_or(0, |(_, at)| now.since(at)),
            every,
            own,
            view: conn.view.clone(),
            whole: self.newest_whole.clone(),
        };
        if !filter_view
            && let Some(base) = &job.base
            && let Some((_, frame)) =
                (self.cache.iter()).find(|(at, _)| *at == Some(base.stepped.tick))
        {
            let payload = job.payload(frame);
            if own || payload.len() <= whole_limit(own, false) {
                conn.bases.due = false;
                enqueue_delta(conn, now, job.newest.tick, &payload);
                attach_clock_report(conn, &mut self.scratch);
                return None;
            }
        }
        if cached {
            return None;
        }
        conn.bases.due = false;
        self.next_encode_id += 1;
        job.job_id = self.next_encode_id;
        job.entity_skips = conn.bases.entity_skips.clone();
        conn.bases.encoding = Some(Encoding {
            job_id: job.job_id,
            keyframe: job.is_keyframe(),
        });
        Some(job)
    }

    /// Commits a finished `EncodedJob` back into `Server`, caching deltas
    /// and enqueueing frames onto the connection's `Link`.
    pub fn finish_encode(&mut self, now: NetTime, done: EncodedJob) {
        match done.0 {
            Finished::Classic(done) => self.finish_classic(now, *done),
            Finished::Cells(done) => self.finish_cells(now, done),
        }
    }

    fn finish_classic(&mut self, now: NetTime, done: ClassicDone) {
        let Some(&slot_idx) = self.peer_to_slot.get(&done.peer) else {
            return;
        };
        let Some(slot) = self.connections[slot_idx].as_mut() else {
            return;
        };
        let running = slot.conn.bases.encoding.map(|encoding| encoding.job_id);
        if slot.conn.id != done.conn_id || running != Some(done.job_id) {
            return;
        }
        slot.conn.bases.encoding = None;
        if done.epoch != self.epoch || done.encode_gen != self.encode_gen {
            return;
        }
        let conn = &mut slot.conn;
        let Some(base_tick) = done.base_tick else {
            start_keyframe(conn, &self.ring, now, done);
            return;
        };
        let tick = done.newest.tick;
        match done.payload {
            Encoded::Whole(payload) => enqueue_delta(conn, now, tick, &payload),
            Encoded::Parts(bytes) => {
                conn.stats.reliable_deltas += 1;
                conn.bases.large.start(Sender {
                    cell: 0,
                    epoch: self.epoch,
                    tick,
                    bytes,
                    kind: Kind::Difference,
                });
                conn.bases.pinned_view =
                    (done.filtered_view.as_ref()).map(|view| (tick, view.clone()));
                conn.bases.pinned = Some(Base {
                    stepped: done.newest,
                    commands: done.applied_now,
                    from_install: false,
                });
            }
            Encoded::TooLarge(len) => {
                too_large(conn, len);
                return;
            }
        }
        attach_clock_report(conn, &mut self.scratch);
        if let Some(view) = done.filtered_view {
            record_view(&mut conn.bases, &self.ring, tick, view);
            apply_entity_skips(
                &mut conn.bases.entity_skips,
                &done.selected_entities,
                &done.skipped_entities,
            );
        } else if (self.ring.newest()).is_some_and(|newest| newest.tick == tick)
            && !self.cache.iter().any(|(at, _)| *at == Some(base_tick))
        {
            self.cache.push((Some(base_tick), done.frame_bytes));
        }
    }

    /// The next datagram to send at `now`. Call until `None`.
    pub fn poll_transmit(&mut self, now: NetTime) -> Option<(Peer, Vec<u8>)> {
        self.poll_transmit_inner(now, None, true)
    }

    /// Drains ready datagrams at `now` for peers other than `exclude`
    /// without encoding uncached snapshots under lock (`poll_encode_job` +
    /// `finish_encode` handle snapshot encoding off-lock).
    pub fn poll_transmit_prepared(
        &mut self,
        now: NetTime,
        exclude: Option<Peer>,
    ) -> Option<(Peer, Vec<u8>)> {
        self.poll_transmit_inner(now, exclude, false)
    }

    /// Transmits only for `target` (used by `Solo::pump()` to service the
    /// host's local loopback client without touching remote peers).
    pub fn poll_transmit_for(&mut self, now: NetTime, target: Peer) -> Option<Vec<u8>> {
        if let Some(at) = self.outbox.iter().position(|(peer, _)| *peer == target) {
            return self.outbox.remove(at).map(|(_, bytes)| bytes);
        }
        self.expire(now);
        self.send_cells(now, |peer| peer == target);
        let slot_idx = *self.peer_to_slot.get(&target)?;
        self.transmit_slot(now, slot_idx, true)
    }

    fn poll_transmit_inner(
        &mut self,
        now: NetTime,
        exclude: Option<Peer>,
        sync_encode: bool,
    ) -> Option<(Peer, Vec<u8>)> {
        match exclude {
            None => {
                if let Some(out) = self.outbox.pop_front() {
                    return Some(out);
                }
            }
            Some(skip) => {
                if let Some(at) = self.outbox.iter().position(|(peer, _)| *peer != skip) {
                    return self.outbox.remove(at);
                }
            }
        }
        self.expire(now);
        if sync_encode {
            self.send_cells(now, |peer| Some(peer) != exclude);
        }
        let len = self.connections.len();
        for turn in 0..len {
            let idx = (self.poll_cursor + turn) % len;
            let Some(peer) = self.connections[idx].as_ref().map(|slot| slot.peer) else {
                continue;
            };
            if Some(peer) == exclude {
                continue;
            }
            if let Some(bytes) = self.transmit_slot(now, idx, sync_encode) {
                self.poll_cursor = (idx + 1) % len;
                return Some((peer, bytes));
            }
        }
        None
    }

    /// The next datagram for connection `idx`, after what waits for it
    /// moved on: its control messages, its fragments, the snapshot due for
    /// it, the parts of a large one and its save copy.
    fn transmit_slot(&mut self, now: NetTime, idx: usize, sync_encode: bool) -> Option<Vec<u8>> {
        let slot = self.connections[idx].as_mut()?;
        flush_control(&mut slot.conn, now);
        if slot.conn.throttle.blocked(now) {
            return None;
        }
        flush_paced(&mut slot.conn, now);
        slot.conn.transmit_cells(now);
        if let Some(job) = self.encode_job(now, idx, !sync_encode) {
            self.warn_mod_components(&job);
            self.finish_classic(now, job.run());
        }
        let conn = &mut self.connections[idx].as_mut()?.conn;
        send_large(conn, now);
        feed_copy(conn);
        let bytes = conn.link.poll_transmit(now)?;
        conn.throttle.sent(now, bytes.len());
        Some(bytes)
    }

    /// Counts the bytes of each mod in `job`'s delta, when the player is on another computer.
    /// Reports the mods whose components changed more than
    /// `MOD_COMPONENT_FRAME_WARN_BYTES` in it, once per tick.
    fn warn_mod_components(&mut self, job: &ClassicJob) {
        let Some(base) = &job.base else {
            return;
        };
        let is_told = job.newest.tick == self.last_comp_warn_tick;
        if is_told && job.own {
            return;
        }
        self.last_comp_warn_tick = job.newest.tick;
        let (base, now) = (base.stepped.parts(), job.newest.parts());
        if !job.own && !Arc::ptr_eq(&base.mod_kv, &now.mod_kv) {
            for (mod_id, bytes) in sim::kv::changed_mod_bytes(&base.mod_kv, &now.mod_kv) {
                *self.mod_traffic.state.entry(mod_id).or_insert(0) += bytes as u64;
            }
        }
        let (base_blob, now_blob) = (&base.mod_components, &now.mod_components);
        if Arc::ptr_eq(base_blob, now_blob)
            || base_blob == now_blob
            || !(sim::components::has_mod_sections(now_blob)
                || sim::components::has_mod_sections(base_blob))
        {
            return;
        }
        for (mod_id, bytes) in sim::components::parts_changed_mod_bytes(
            base_blob,
            &base.entities,
            now_blob,
            &now.entities,
        ) {
            if !job.own {
                *(self.mod_traffic.state.entry(mod_id.clone())).or_insert(0) += bytes as u64;
            }
            if is_told || bytes <= MOD_COMPONENT_FRAME_WARN_BYTES {
                continue;
            }
            let count = self.comp_warn_counts.entry(mod_id.clone()).or_insert(0);
            *count += 1;
            let count = *count;
            if is_power_of_ten(count) {
                self.events.push_back(ServerEvent::ModComponentBudget {
                    mod_id,
                    bytes,
                    limit: MOD_COMPONENT_FRAME_WARN_BYTES,
                    count,
                });
            }
        }
    }

    /// Ends connections that broke the protocol (their seats free at once),
    /// stalled their reliable control queue beyond `CONTROL_STALL_US`, or
    /// timed out (their seats kept for their tokens).
    fn expire(&mut self, now: NetTime) {
        let kept = self.reserved.len();
        self.reserved.retain(|reserved| reserved.until > now);
        if self.reserved.len() < kept {
            self.host_takes_first_seat();
        }
        for idx in 0..self.connections.len() {
            if let Some(slot) = self.connections[idx].as_mut() {
                flush_control(&mut slot.conn, now);
                if slot.conn.dropped_mod_notices > 0
                    && slot
                        .conn
                        .last_notice_drop_log
                        .is_none_or(|at| now.since(at) >= MOD_NOTICE_DROP_LOG_US)
                {
                    let dropped = std::mem::take(&mut slot.conn.dropped_mod_notices);
                    slot.conn.last_notice_drop_log = Some(now);
                    self.events.push_back(ServerEvent::ModNoticesDropped {
                        peer: slot.peer,
                        seat: slot.conn.seat,
                        dropped,
                    });
                }
            }
            let reason = self.connections[idx].as_ref().and_then(|slot| {
                let why = if let Some(reason) = slot.conn.link.broken() {
                    Refusal::Kicked(format!("broke the protocol: {reason}"))
                } else if let Some(reason) = &slot.conn.control_failed {
                    Refusal::Kicked(reason.clone())
                } else if !slot.conn.control_queue.is_empty()
                    && slot
                        .conn
                        .control_stalled_since
                        .is_some_and(|since| now.since(since) >= CONTROL_STALL_US)
                {
                    Refusal::Kicked("reliable control channel stalled".to_string())
                } else if slot.conn.link.timed_out(now) {
                    Refusal::Timeout
                } else {
                    return None;
                };
                Some((slot.peer, why))
            });
            if let Some((peer, why)) = reason {
                self.close(now, peer, why);
            }
        }
    }

    /// `peer` runs in this process (the host's own player): its link never
    /// times out (`Link::set_in_process`), now or when it connects, and the
    /// first seat is kept for it (`free_seat`).
    pub fn in_process(&mut self, peer: Peer) {
        if !self.in_process.contains(&peer) {
            self.in_process.push(peer);
        }
        if let Some(connection) = self.connection_mut(peer) {
            connection.link.set_in_process();
        }
    }

    /// The peers in this process get a snapshot every `every` ticks (at
    /// least 1; `MAX_EVERY` is a network's) rather than every tick: a solo
    /// host shows its own world's snapshots, so its own client's rebuilds
    /// only keep the codec checked, and need not cost a rebuild a tick.
    pub fn set_in_process_every(&mut self, every: u8) {
        self.in_process_every = every.max(1);
        let peers = &self.in_process;
        for slot in self.connections.iter_mut().flatten() {
            if peers.contains(&slot.peer) {
                slot.conn.every = self.in_process_every;
            }
        }
    }

    /// `peer`'s snapshot interval when it is in this process.
    fn in_process_every(&self, peer: Peer) -> Option<u8> {
        self.in_process
            .contains(&peer)
            .then_some(self.in_process_every)
    }

    /// Ends a connection, telling the peer why, and frees its seat.
    pub fn close(&mut self, now: NetTime, peer: Peer, why: Refusal) {
        self.end(now, peer, why, true);
    }

    /// Ends every connection with `Refusal::HostQuit` (the host shuts
    /// down): the packets that say so come from `poll_transmit`.
    pub fn shutdown(&mut self, now: NetTime) {
        for idx in 0..self.connections.len() {
            if let Some(peer) = self.connections[idx].as_ref().map(|slot| slot.peer) {
                self.close(now, peer, Refusal::HostQuit);
            }
        }
    }

    /// Ends a connection (telling the peer, with `tell`). A seat whose
    /// player timed out is kept for its token `RECONNECT_US`; any other
    /// is free at once. In the lobby no seat is kept: the slot and its
    /// companion are free at once. A seat of `keep_for_good` is kept in
    /// both, unless the player goes to another server.
    fn end(&mut self, now: NetTime, peer: Peer, why: Refusal, tell: bool) {
        let Some(slot_idx) = self.peer_to_slot.remove(&peer) else {
            return;
        };
        let Some(mut slot) = self.connections[slot_idx].take() else {
            return;
        };
        if let Some(seat) = self.seats.get_mut(usize::from(slot.conn.seat.0)) {
            seat.vacate(None);
        }
        let is_for_good = self.kept_for_good.contains(&slot.conn.seat);
        let until = match why {
            Refusal::Moved { .. } => None,
            _ if is_for_good => Some(FOR_GOOD),
            Refusal::Timeout if self.lobby.is_none() => Some(now.plus(RECONNECT_US)),
            _ => None,
        };
        if let (Some(until), Some(key)) = (until, SeatKey::of(slot.conn.token)) {
            self.reserved.push(Reserved {
                key,
                seat: slot.conn.seat,
                until,
                is_new: false,
                since: now,
            });
        }
        self.leave_cells(&slot.conn);
        self.host_takes_first_seat();
        if tell {
            for bytes in super::goodbye(&mut slot.conn.link, now, &why) {
                self.outbox.push_back((peer, bytes));
            }
        }
        self.events.push_back(match self.lobby {
            Some(_) => ServerEvent::LobbyLeft {
                slot: usize::from(slot.conn.seat.0),
            },
            None => ServerEvent::Left {
                peer,
                seat: slot.conn.seat,
                why,
            },
        });
    }

    /// When `poll_transmit` next has something to do.
    pub fn next_deadline(&self) -> Option<NetTime> {
        if !self.outbox.is_empty() {
            return Some(NetTime(0));
        }
        self.connections
            .iter()
            .flatten()
            .filter_map(|slot| {
                let queued = slot.conn.control_queue.front();
                if queued.map_or_else(
                    || slot.conn.bases.large.can_send(&slot.conn.link),
                    |message| slot.conn.link.has_room(message.len()),
                ) || slot.conn.control_failed.is_some()
                {
                    return Some(slot.conn.throttle.from(NetTime(0)));
                }
                let due = slot.conn.bases.due
                    && slot.conn.bases.encoding.is_none()
                    && slot.conn.paced_fragments.is_empty()
                    && !slot.conn.bases.large.sending();
                let starts = due.then(|| self.starts_at(slot)).flatten();
                if starts == Some(NetTime(0)) {
                    return starts.map(|starts| slot.conn.throttle.from(starts));
                }
                let paced = (!slot.conn.paced_fragments.is_empty()).then_some(slot.conn.paced_at);
                let stall = (!slot.conn.control_queue.is_empty())
                    .then_some(slot.conn.control_stalled_since)
                    .flatten()
                    .map(|since| since.plus(CONTROL_STALL_US));
                let cells = self.cells_deadline(&slot.conn);
                [slot.conn.link.next_deadline(), starts, paced, stall, cells]
                    .into_iter()
                    .flatten()
                    .min()
                    .map(|at| slot.conn.throttle.from(at))
            })
            .min()
    }

    /// When the snapshot due for `slot` can start (`encode_job`): none when
    /// it waits for the player's acks, for the player's confirmation or for
    /// the world to run. The net thread hears of each of these.
    fn starts_at(&self, slot: &Slot) -> Option<NetTime> {
        let connection = &slot.conn;
        let running = self.phase == Phase::Running;
        let keyframe = baseline(&self.ring, &self.applied, &connection.bases).is_none();
        let waits = match self.phase {
            Phase::Installing { .. } => true,
            _ if keyframe => {
                keyframe_blocked(connection) || (!running && self.in_process.contains(&slot.peer))
            }
            _ => !running || !connection.bases.large.base_ready(),
        };
        if waits {
            return None;
        }
        let allowed = keyframe_allowed_at(&connection.bases).filter(|_| keyframe);
        Some(allowed.unwrap_or(NetTime(0)))
    }

    /// What went to players on other computers for each mod.
    pub fn mod_traffic(&self) -> &ModTraffic {
        &self.mod_traffic
    }

    /// Counts and measures.
    pub fn stats(&self) -> ServerStats {
        ServerStats {
            connections: self
                .connections
                .iter()
                .flatten()
                .map(|slot| {
                    let c = &slot.conn;
                    ConnectionView {
                        peer: slot.peer,
                        seat: c.seat,
                        name: c.name.clone(),
                        loaded: c.loaded,
                        every: c.every,
                        link: c.link.stats(),
                        stats: c.stats,
                        window_bytes: c.link.window_bytes(),
                        held_bytes: c.link.held_bytes(),
                        control_queued: c.control_queue.len(),
                        cells: c
                            .cells
                            .as_ref()
                            .map_or_else(Vec::new, |cells| cells.views()),
                        kept: (c.cells.as_ref()).map_or(Kept::default(), |cells| cells.kept()),
                    }
                })
                .collect(),
            ring: self.ring.len(),
            applied: self.applied.len(),
            epoch: self.epoch,
            strays: self.strays,
        }
    }

    /// Snapshots held for deltas (what memory the ring takes, without
    /// `stats`' copies).
    pub fn held(&self) -> usize {
        self.ring.len()
    }

    /// The view lag (ms) of a seat's last command.
    pub fn view_lag(&self, seat: Seat) -> Option<u16> {
        let state = self.seats.get(usize::from(seat.0))?;
        state.last.map(|(_, lag)| lag)
    }
}

/// Sends the player's clock report when one is due, once for each snapshot.
fn attach_clock_report(connection: &mut Connection, scratch: &mut Vec<u8>) {
    let ahead = std::mem::take(&mut connection.reported_ahead);
    if connection.report_due && !ahead {
        connection.report_due = false;
        scratch.clear();
        connection.report.encode(scratch);
        let _ = connection.link.queue_unreliable(frame::CLOCK, scratch);
        connection.report = ClockReport::default();
    }
}

fn flush_paced(connection: &mut Connection, now: NetTime) {
    if !connection.paced_fragments.is_empty()
        && now >= connection.paced_at
        && let Some(frag) = connection.paced_fragments.pop_front()
    {
        let _ = connection.link.queue_unreliable(frame::SNAPSHOT, &frag);
        connection.stats.fragments += 1;
        if !connection.paced_fragments.is_empty() {
            connection.paced_at = now.plus(FRAGMENT_PACE_US);
        }
    }
}

/// Queues the delta to `tick` for the player: in fragments, or to a player
/// in this process in one reliable message when it needs too many
/// (`whole_limit`).
fn enqueue_delta(connection: &mut Connection, now: NetTime, tick: u64, payload: &[u8]) {
    connection.paced_fragments.clear();
    let count = payload.len().div_ceil(FRAGMENT);
    if count > MAX_FRAGMENTS {
        if connection.control_queue.is_empty()
            && connection
                .link
                .send_reliable(&Message::Snapshot(payload).to_bytes())
                .is_ok()
        {
            connection.stats.reliable_deltas += 1;
        }
        return;
    }
    for (index, bytes) in payload.chunks(FRAGMENT).enumerate() {
        let mut out = Vec::with_capacity(FRAGMENT + 16);
        Fragment {
            tick,
            index,
            count,
            bytes,
        }
        .encode(&mut out);
        if index == 0 {
            let _ = connection.link.queue_unreliable(frame::SNAPSHOT, &out);
        } else {
            connection.paced_fragments.push_back(out);
        }
    }
    if !connection.paced_fragments.is_empty() {
        connection.paced_at = now.plus(FRAGMENT_PACE_US);
    }
    connection.stats.snapshots += 1;
}

/// Starts the keyframe `done` for the player and makes it the baseline of
/// the next delta. One that the link does not take is tried again after
/// `KEYFRAME_EVERY_US`.
fn start_keyframe(connection: &mut Connection, ring: &ServerRing, now: NetTime, done: ClassicDone) {
    flush_control(connection, now);
    if !connection.control_queue.is_empty() {
        connection.bases.due = true;
        return;
    }
    let tick = done.newest.tick;
    let kind = if connection.bases.large.awaits_install() {
        Kind::Install
    } else {
        Kind::Keyframe
    };
    let sent = match done.payload {
        Encoded::Whole(payload) => {
            let message = Message::Snapshot(&payload).to_bytes();
            let sent = connection.link.send_reliable(&message);
            if let Ok(id) = sent {
                connection.bases.large.sent_whole(id, kind);
            }
            sent.is_ok()
        }
        Encoded::Parts(bytes) => {
            connection.bases.large.start(Sender {
                cell: 0,
                epoch: done.epoch,
                tick,
                bytes,
                kind,
            });
            true
        }
        Encoded::TooLarge(len) => {
            too_large(connection, len);
            return;
        }
    };
    if !sent {
        owe_keyframe(connection);
        connection.bases.keyframe_at = Some(now);
        connection.bases.due = true;
        return;
    }
    connection.stats.keyframes += 1;
    connection.bases.entity_skips.clear();
    connection.bases.keyframe_owed = false;
    connection.bases.keyframe_at = Some(now);
    connection.stash_unknown = done.newest.parts().stash != sim::Stash::default();
    let should_pin = connection.bases.confirmed != Confirmed(Some((done.epoch, tick)))
        && (connection.bases.pinned.as_ref()).is_none_or(|pin| pin.stepped.tick < tick);
    if let Some(view) = done.filtered_view {
        let view = lookup_view(&connection.bases, tick).unwrap_or(view);
        record_view(&mut connection.bases, ring, tick, Arc::clone(&view));
        if should_pin {
            connection.bases.pinned_view = Some((tick, view));
        }
    }
    if should_pin {
        connection.bases.pinned = Some(Base {
            stepped: done.newest,
            commands: done.applied_now,
            from_install: false,
        });
    }
}

/// Ends the connection of a player whose snapshot of `len` bytes is larger
/// than a client takes.
fn too_large(connection: &mut Connection, len: usize) {
    connection.control_failed = Some(format!(
        "the world's snapshot exceeded the {} byte limit ({len} bytes)",
        MAX_PARTS * PART
    ));
}

/// Sends the next parts of the player's large snapshot (`Large::send`),
/// and after its last part the messages that wait behind it.
fn send_large(connection: &mut Connection, now: NetTime) {
    if !connection.control_queue.is_empty() {
        return;
    }
    connection.stats.snapshot_parts += connection.bases.large.send(&mut connection.link);
    while !connection.bases.large.sending()
        && !connection.bases.keyframe_owed
        && let Some(message) = connection.bases.large.behind.pop_front()
    {
        send_control(connection, Some(now), message);
    }
}

/// The commands the authority applied at `tick`, if still kept.
fn applied_at(applied: &VecDeque<(u64, Arc<TickInput>)>, tick: u64) -> Option<&Arc<TickInput>> {
    let front = applied.front()?.0;
    let (at, input) = applied.get(usize::try_from(tick.checked_sub(front)?).ok()?)?;
    (*at == tick).then_some(input)
}

/// The baseline for a player's next frame of a cell: its confirmed snapshot if
/// held (with the commands applied then), falling back through recent
/// `confirmed_mask` bits, else its pin; none means a keyframe.
fn baseline(
    ring: &ServerRing,
    applied: &VecDeque<(u64, Arc<TickInput>)>,
    bases: &BaseState,
) -> Option<Base> {
    if bases.keyframe_owed {
        return None;
    }
    let confirmed = ring
        .baseline(&bases.confirmed)
        .and_then(|stepped| {
            applied_at(applied, stepped.tick).map(|commands| Base {
                stepped: stepped.clone(),
                commands: commands.clone(),
                from_install: false,
            })
        })
        .or_else(|| {
            let Confirmed(Some((epoch, top))) = bases.confirmed else {
                return None;
            };
            if epoch != ring.epoch() {
                return None;
            }
            (0..8u64).find_map(|bit| {
                if (bases.confirmed_mask & (1 << bit)) == 0 {
                    return None;
                }
                let tick = top.checked_sub(bit + 1)?;
                let stepped = ring.get(tick)?;
                applied_at(applied, tick).map(|commands| Base {
                    stepped: stepped.clone(),
                    commands: commands.clone(),
                    from_install: false,
                })
            })
        });
    match (confirmed, &bases.pinned) {
        (Some(confirmed), Some(pin)) if pin.stepped.tick > confirmed.stepped.tick => {
            Some(pin.clone())
        }
        (Some(confirmed), _) => Some(confirmed),
        (None, pin) => pin.clone(),
    }
}

/// `base` with what the player was sent of it, when its snapshots are
/// filtered (`filter`). Without that view no difference can be made against
/// it, so the player is owed a keyframe.
fn with_view(
    connection: &mut Connection,
    base: Option<Base>,
    filter: bool,
) -> (Option<Base>, Option<Arc<Parts>>) {
    if !filter {
        return (base, None);
    }
    let view =
        (base.as_ref()).and_then(|base| lookup_view_for_base(&connection.bases, &base.stepped));
    if base.is_some() && view.is_none() {
        owe_keyframe(connection);
    }
    (view.is_some().then_some(base).flatten(), view)
}

/// The player's next frame is a keyframe, and nothing it was sent before is
/// a baseline until that keyframe starts. A keyframe that is being encoded is
/// kept: it is the one that the player is owed, and a peer that keeps asking
/// cannot start another encode before it is done.
fn owe_keyframe(connection: &mut Connection) {
    connection.bases.owe_keyframe();
    connection.paced_fragments.clear();
}

/// The player's next frame is a new keyframe, which starts as soon as it can.
fn keyframe_next(connection: &mut Connection) {
    owe_keyframe(connection);
    connection.bases.encoding = None;
    connection.bases.keyframe_at = None;
    connection.bases.due = true;
}

/// When a keyframe the player is owed may start: `KEYFRAME_EVERY_US` after
/// the last one, so a peer that keeps asking cannot fill the link. None when
/// nothing holds it back.
fn keyframe_allowed_at(bases: &BaseState) -> Option<NetTime> {
    let last = bases.keyframe_at.filter(|_| bases.keyframe_owed)?;
    Some(last.plus(KEYFRAME_EVERY_US))
}

/// Whether a keyframe for the player waits for the player's acks: behind
/// queued control messages, or for room in the link's window.
fn keyframe_blocked(connection: &Connection) -> bool {
    !connection.control_queue.is_empty() || !connection.link.has_room(PART + Large::HEAD)
}

/// Whether a keyframe for the player must wait at `now`: for the player's
/// acks, or for `keyframe_allowed_at`.
fn keyframe_waits(connection: &Connection, now: NetTime) -> bool {
    keyframe_blocked(connection)
        || keyframe_allowed_at(&connection.bases).is_some_and(|at| now < at)
}

/// Appends a payload's body: the frame of `now` against `base`, and the
/// commands applied at `now` against the base's.
fn body(
    now: &Stepped,
    base: Option<&Base>,
    applied: &VecDeque<(u64, Arc<TickInput>)>,
    epoch: u16,
    only_seat: Option<Seat>,
    out: &mut Vec<u8>,
) {
    let mut frame = Vec::new();
    encode_frame(epoch, now, base.map(|base| &base.stepped), &mut frame);
    let empty = TickInput::default();
    let commands = applied_at(applied, now.tick).map_or(&empty, Arc::as_ref);
    let base_commands = base.map_or(&empty, |base| base.commands.as_ref());
    put_payload_body_for(out, &frame, commands, base_commands, only_seat);
}

fn effective_every(every: u8, in_proc: bool, idle_ticks: u32) -> u8 {
    if !in_proc && idle_ticks >= IDLE_TICKS {
        every.max(IDLE_EVERY)
    } else {
        every
    }
}

fn world_content_eq(a: &sim::Parts, b: &sim::Parts) -> bool {
    a.tail == b.tail
        && a.crafts == b.crafts
        && a.shots == b.shots
        && a.tail_end == b.tail_end
        && a.entities.len() == b.entities.len()
        && a.tail_cold
            .iter()
            .zip(&b.tail_cold)
            .all(|(x, y)| Arc::ptr_eq(x, y) || **x == **y)
        && a.entities.iter().zip(&b.entities).all(|(x, y)| {
            x.id == y.id
                && (Arc::ptr_eq(&x.hot, &y.hot) || *x.hot == *y.hot)
                && (Arc::ptr_eq(&x.cold, &y.cold) || *x.cold == *y.cold)
                && (Arc::ptr_eq(&x.mods, &y.mods) || *x.mods == *y.mods)
        })
}

fn lookup_view(bases: &BaseState, tick: u64) -> Option<Arc<Parts>> {
    bases
        .sent_views
        .iter()
        .rev()
        .find(|(t, _)| *t == tick)
        .map(|(_, p)| Arc::clone(p))
        .or_else(|| {
            bases
                .pinned_view
                .as_ref()
                .filter(|(t, _)| *t == tick)
                .map(|(_, p)| Arc::clone(p))
        })
}

/// Like [`lookup_view`], falling back to `base.shared_parts()` when `base` was
/// never interest-filtered (`positions().is_none()`) so dynamic transitions into
/// crowded modded culling never trigger spurious keyframes.
fn lookup_view_for_base(bases: &BaseState, base: &Stepped) -> Option<Arc<Parts>> {
    lookup_view(bases, base.tick).or_else(|| {
        base.positions()
            .is_none()
            .then(|| Arc::clone(base.shared_parts()))
    })
}

/// Keeps what the player was sent of `tick` as long as `ring` has the
/// snapshots a later frame may be made against.
fn record_view(bases: &mut BaseState, ring: &ServerRing, tick: u64, parts: Arc<Parts>) {
    // Preserve the first recorded view for `tick` so a same-tick reliable
    // keyframe never overwrites a filtered delta the client already accepted.
    if lookup_view(bases, tick).is_some() {
        return;
    }
    bases.sent_views.push_back((tick, parts));
    let oldest = ring.oldest().map_or(0, |oldest| oldest.tick);
    while (bases.sent_views.front()).is_some_and(|(sent, _)| *sent < oldest)
        || bases.sent_views.len() > SERVER_RING
    {
        bases.sent_views.pop_front();
    }
}

pub(super) const MTU_ENTITY_BUDGET: usize = 900;
pub(super) const MAX_ENTITY_SKIPS: u8 = 4;

fn apply_entity_skips(entity_skips: &mut BTreeMap<u32, u8>, selected: &[u32], skipped: &[u32]) {
    for id in selected {
        entity_skips.remove(id);
    }
    for id in skipped {
        let count = entity_skips.entry(*id).or_insert(0);
        *count = count.saturating_add(1);
    }
}

fn bytes_eq(a: &std::sync::Arc<[u8]>, b: &std::sync::Arc<[u8]>) -> bool {
    Arc::ptr_eq(a, b) || *a == *b
}

/// How many bytes differ between two slices of the same length.
fn diff_bytes(a: &[u8], b: &[u8]) -> usize {
    const LOW: u64 = 0x7f7f_7f7f_7f7f_7f7f;
    let (a, a_rest) = a.as_chunks::<8>();
    let (b, b_rest) = b.as_chunks::<8>();
    let whole = a.iter().zip(b).map(|(a, b)| {
        let change = u64::from_le_bytes(*a) ^ u64::from_le_bytes(*b);
        // The highest bit of each byte is set when the byte is not zero.
        ((((change & LOW) + LOW) | change) & !LOW).count_ones() as usize
    });
    let rest = a_rest.iter().zip(b_rest).filter(|(a, b)| a != b).count();
    whole.sum::<usize>() + rest
}

/// About the bytes that go when `len` bytes were replaced by as many others, of
/// which `diff` are different.
fn est_changed(len: usize, diff: usize, more: usize) -> usize {
    match diff {
        0 => 0,
        _ => len.div_ceil(64) + diff + (diff / 3).max(1) + more,
    }
}

pub(super) fn est_entity_delta(base: &sim::EntityPart, now: &sim::EntityPart) -> usize {
    let hot_cost = if Arc::ptr_eq(&base.hot, &now.hot) {
        0
    } else if base.hot.len() == now.hot.len() {
        est_changed(now.hot.len(), diff_bytes(&base.hot, &now.hot), 2)
    } else {
        now.hot.len() + 4
    };
    let cold_cost = if bytes_eq(&base.cold, &now.cold) {
        0
    } else {
        now.cold.len() + 4
    };
    let mods_cost = if Arc::ptr_eq(&base.mods, &now.mods) {
        0
    } else if base.mods.len() == now.mods.len() {
        est_changed(now.mods.len(), diff_bytes(&base.mods, &now.mods), 4)
    } else {
        now.mods.len() + 4
    };
    hot_cost + cold_cost + mods_cost
}

/// Builds a seat's interest-filtered `Parts` when `seats > 4` or when a
/// crowded modded session (`entities.len() > 32 && has_mod_components`) is
/// active: keeps own avatar, newly spawned entities, and high-priority nearby
/// entities within `MTU_ENTITY_BUDGET` (budgeting `hot`, `cold`, and per-entity
/// `mods` bytes together), promoting any entity skipped `MAX_ENTITY_SKIPS`
/// consecutive snapshots so large updates never starve, and reusing `base_parts`
/// verbatim for skipped entities so `codec::encode` emits `OP_KEEP`.
fn filter_parts_for_seat(
    seat: Seat,
    tick: u64,
    every: u8,
    now: &Stepped,
    base_parts: &Parts,
    entity_skips: &BTreeMap<u32, u8>,
    view: Option<&SeatView>,
) -> (Parts, Vec<u32>, Vec<u32>) {
    let now_parts = now.parts();
    let Some(positions) = now.positions() else {
        return (now_parts.clone(), Vec::new(), Vec::new());
    };
    // If mod component sections were added, removed, or reordered between `base`
    // and `now`, fall back to unfiltered `now_parts` for this transition tick so
    // per-entity `section_idx` indices stay aligned with `mod_components`.
    if !sim::components::same_section_layout(&base_parts.mod_components, &now_parts.mod_components)
    {
        return (now_parts.clone(), Vec::new(), Vec::new());
    }
    let Some(own_pos) = view.map(|view| view.eye).or_else(|| {
        (positions.iter())
            .find(|(_, avatar_seat, _)| *avatar_seat == Some(seat.0))
            .map(|(_, _, pos)| *pos)
    }) else {
        return (now_parts.clone(), Vec::new(), Vec::new());
    };

    let n = now_parts.entities.len();
    let mut base_match = vec![None; n];
    let mut bi = 0usize;
    let base_len = base_parts.entities.len();
    for (ni, entity) in now_parts.entities.iter().enumerate() {
        while bi < base_len && base_parts.entities[bi].id < entity.id {
            bi += 1;
        }
        if bi < base_len && base_parts.entities[bi].id == entity.id {
            base_match[ni] = Some(bi);
        }
    }

    let mut selected = vec![false; n];
    let mut used = 0usize;
    let mut avatars: Vec<(u32, u32, usize, usize)> = Vec::new();
    let mut others: Vec<(u32, u32, usize, usize)> = Vec::new();
    let mut selected_ids = Vec::new();
    let mut skipped_ids = Vec::new();

    for (i, entity) in now_parts.entities.iter().enumerate() {
        // `SeatView::told` takes its row out.
        if view.is_some_and(|view| view.hidden.contains(&entity.id)) {
            continue;
        }
        let always = view.is_some_and(|view| view.always.contains(&entity.id));
        let pos_entry = positions
            .get(i)
            .filter(|p| p.0 == entity.id.0)
            .copied()
            .or_else(|| {
                positions
                    .binary_search_by_key(&entity.id.0, |(id, _, _)| *id)
                    .ok()
                    .map(|idx| positions[idx])
            });
        let Some((_, avatar_seat, pos)) = pos_entry else {
            selected[i] = true;
            if entity_skips.contains_key(&entity.id.0) {
                selected_ids.push(entity.id.0);
            }
            used += base_match[i].map_or(
                entity.hot.len() + entity.cold.len() + entity.mods.len() + 4,
                |bi| est_entity_delta(&base_parts.entities[bi], entity),
            );
            continue;
        };
        if avatar_seat == Some(seat.0) || always {
            selected[i] = true;
            if entity_skips.contains_key(&entity.id.0) {
                selected_ids.push(entity.id.0);
            }
            used += base_match[i].map_or(
                entity.hot.len() + entity.cold.len() + entity.mods.len() + 4,
                |bi| est_entity_delta(&base_parts.entities[bi], entity),
            );
            continue;
        }
        let Some(base_idx) = base_match[i] else {
            selected[i] = true;
            if entity_skips.contains_key(&entity.id.0) {
                selected_ids.push(entity.id.0);
            }
            used += entity.hot.len() + entity.cold.len() + entity.mods.len() + 4;
            continue;
        };
        let base_ent = &base_parts.entities[base_idx];
        if bytes_eq(&base_ent.hot, &entity.hot)
            && bytes_eq(&base_ent.cold, &entity.cold)
            && bytes_eq(&base_ent.mods, &entity.mods)
        {
            if entity_skips.contains_key(&entity.id.0) {
                selected_ids.push(entity.id.0);
            }
            continue;
        }
        let dx = pos[0] - own_pos[0];
        let dy = pos[1] - own_pos[1];
        let dz = pos[2] - own_pos[2];
        let d2 = dx * dx + dy * dy + dz * dz;
        let d2_bits = if d2.is_finite() { d2 } else { f32::MAX }.to_bits();
        let est = est_entity_delta(base_ent, entity);
        let item = (d2_bits, entity.id.0, i, est);
        if avatar_seat.is_some() {
            avatars.push(item);
        } else {
            others.push(item);
        }
    }

    avatars.sort_unstable_by_key(|&(d2, id, _, _)| (d2, id));
    others.sort_unstable_by_key(|&(d2, id, _, _)| (d2, id));

    let near_limit = (20.0f32 * 20.0f32).to_bits();
    let mid_limit = (40.0f32 * 40.0f32).to_bits();
    let slot = tick / u64::from(every.max(1));

    let mut eligible: Vec<(bool, u8, u32, usize, u32, usize)> =
        Vec::with_capacity(avatars.len() + others.len());
    for (rank, &(d2_bits, id, now_idx, est)) in avatars.iter().enumerate() {
        let skips = entity_skips.get(&id).copied().unwrap_or(0);
        let overdue = skips >= MAX_ENTITY_SKIPS;
        let tier = if overdue || (rank < 4 && d2_bits <= near_limit) {
            Some(0)
        } else if rank < 8 && d2_bits <= near_limit && (slot + u64::from(id)).is_multiple_of(2) {
            Some(1)
        } else if rank < 16 && d2_bits <= mid_limit && (slot + u64::from(id)).is_multiple_of(4) {
            Some(2)
        } else if skips > 0 || (slot + u64::from(id)).is_multiple_of(12) {
            Some(3)
        } else {
            None
        };
        if let Some(tier) = tier {
            eligible.push((!overdue, tier, d2_bits, now_idx, id, est));
        }
    }
    for (rank, &(d2_bits, id, now_idx, est)) in others.iter().enumerate() {
        let skips = entity_skips.get(&id).copied().unwrap_or(0);
        let overdue = skips >= MAX_ENTITY_SKIPS;
        let tier = if overdue || (rank < 4 && d2_bits <= near_limit) {
            Some(0)
        } else if skips > 0 || (slot + u64::from(id)).is_multiple_of(4) {
            Some(2)
        } else {
            None
        };
        if let Some(tier) = tier {
            eligible.push((!overdue, tier, d2_bits, now_idx, id, est));
        }
    }

    eligible.sort_unstable_by_key(|&(not_overdue, tier, d2, _, id, _)| (not_overdue, tier, d2, id));
    let mut picked_any = false;
    let mut picked_overdue = false;
    for (not_overdue, tier, _, now_idx, id, est) in eligible {
        let overdue = !not_overdue;
        if used + est <= MTU_ENTITY_BUDGET
            || (tier == 0 && !picked_any && used < MTU_ENTITY_BUDGET)
            || (overdue && !picked_overdue)
        {
            selected[now_idx] = true;
            used += est;
            picked_any = true;
            if overdue {
                picked_overdue = true;
            }
            if entity_skips.contains_key(&id) {
                selected_ids.push(id);
            }
        } else {
            skipped_ids.push(id);
        }
    }

    let entities: Vec<sim::EntityPart> = now_parts
        .entities
        .iter()
        .enumerate()
        .map(|(i, entity)| {
            if selected[i] {
                entity.clone()
            } else if let Some(bi) = base_match[i] {
                base_parts.entities[bi].clone()
            } else {
                entity.clone()
            }
        })
        .collect();

    for &id in entity_skips.keys() {
        if now_parts
            .entities
            .binary_search_by_key(&sim::SimId(id), |e| e.id)
            .is_err()
        {
            selected_ids.push(id);
        }
    }

    let parts = parts_with(now_parts, entities, None);
    (parts, selected_ids, skipped_ids)
}

/// A connection's snapshot interval with nothing to slow it: every tick
/// in-process (D7) unless the host set its own peers' (`in_process`), the
/// configured one over a network.
fn base_every(config: &ServerConfig, in_process: Option<u8>, _peer: Peer) -> u8 {
    in_process.unwrap_or_else(|| config.every.clamp(1, MAX_EVERY))
}

/// The adaptive snapshot interval (D7), judged every `WINDOW_US`: loss
/// over 10% of the packets sent in the window, or a round trip over twice
/// the least, steps up `EVERY_LADDER` (`2 -> 3 -> 4 -> 6 -> 8`);
/// `FAST_AFTER_US` of clean windows steps back down.
fn adapt(connection: &mut Connection, now: NetTime, least: u8) {
    let (began, sent, lost) = connection.window;
    if now.since(began) < WINDOW_US {
        return;
    }
    let stats = connection.link.stats();
    connection.window = (now, stats.packets_sent, stats.declared_lost);
    let (sent, lost) = (stats.packets_sent - sent, stats.declared_lost - lost);
    let bad = lost * 1_000_000 > SLOW_LOSS_PPM * sent.max(1)
        || (stats.rtt_min_us > 0 && stats.rtt_us > 2 * stats.rtt_min_us);
    if bad {
        connection.clean_since = now;
        if let Some(next) = EVERY_LADDER.iter().copied().find(|&r| r > connection.every) {
            connection.every = next;
            connection.stats.interval_changes += 1;
        }
    } else if now.since(connection.clean_since) >= FAST_AFTER_US && connection.every > least.max(1)
    {
        let floor = least.max(1);
        let prev = EVERY_LADDER
            .iter()
            .rev()
            .copied()
            .find(|&r| r < connection.every && r >= floor)
            .unwrap_or(floor);
        if prev < connection.every {
            connection.every = prev;
            connection.clean_since = now;
            connection.stats.interval_changes += 1;
        }
    }
}

/// Queues a reliable control message for `connection`. If the link's reliable
/// window is full or earlier control messages are already queued, appends the
/// message to `connection.control_queue` so FIFO ordering is preserved and no
/// control message is dropped silently.
fn send_control(connection: &mut Connection, now: Option<NetTime>, bytes: Vec<u8>) {
    if connection.control_failed.is_some() {
        return;
    }
    if connection.control_queue.is_empty() {
        match connection.link.send_reliable(&bytes) {
            Ok(_) => return,
            Err(link::LinkError::WindowFull) => {}
            Err(link::LinkError::TooLarge { len }) => {
                connection.control_failed = Some(format!(
                    "reliable control message exceeded the {} byte limit ({len} bytes)",
                    wire::MAX_MESSAGE
                ));
                return;
            }
            Err(_) => return,
        }
    }
    if connection.control_queue.len() >= MAX_CONTROL_QUEUE {
        connection.control_failed = Some(format!(
            "reliable control queue exceeded {MAX_CONTROL_QUEUE} messages"
        ));
        return;
    }
    if connection.control_stalled_since.is_none() {
        connection.control_stalled_since = now;
    }
    connection.control_queue.push_back(bytes);
}

/// Retries queued control messages on `connection` in FIFO order ahead of all
/// other reliable traffic.
fn flush_control(connection: &mut Connection, now: NetTime) {
    let mut moved = false;
    while let Some(front) = connection.control_queue.front() {
        match connection.link.send_reliable(front) {
            Ok(_) => {
                connection.control_queue.pop_front();
                moved = true;
            }
            Err(link::LinkError::WindowFull) => {
                let acked = connection.link.acked_bytes();
                moved |= acked > connection.control_acked;
                if moved || connection.control_stalled_since.is_none() {
                    connection.control_stalled_since = Some(now);
                    connection.control_acked = acked;
                }
                return;
            }
            Err(link::LinkError::TooLarge { len }) => {
                connection.control_queue.pop_front();
                if connection.control_failed.is_none() {
                    connection.control_failed = Some(format!(
                        "reliable control message exceeded the {} byte limit ({len} bytes)",
                        wire::MAX_MESSAGE
                    ));
                }
                return;
            }
            Err(_) => {
                connection.control_queue.pop_front();
            }
        }
    }
    connection.control_stalled_since = None;
}

/// Counts dropped mod notices for `slot` and emits `ServerEvent::ModNoticesDropped`
/// at most once per second per seat.
fn record_notice_drop(
    events: &mut VecDeque<ServerEvent>,
    slot: &mut Slot,
    now: NetTime,
    dropped: u64,
) {
    slot.conn.stats.mod_notices_dropped += dropped;
    slot.conn.dropped_mod_notices += dropped;
    if slot
        .conn
        .last_notice_drop_log
        .is_none_or(|at| now.since(at) >= MOD_NOTICE_DROP_LOG_US)
    {
        let total = std::mem::take(&mut slot.conn.dropped_mod_notices);
        slot.conn.last_notice_drop_log = Some(now);
        events.push_back(ServerEvent::ModNoticesDropped {
            peer: slot.peer,
            seat: slot.conn.seat,
            dropped: total,
        });
    }
}

/// The next part of the connection's oldest save copy, when its reliable
/// window is empty: a part never holds up the session's own messages by
/// more than itself.
fn feed_copy(connection: &mut Connection) {
    if !connection.control_queue.is_empty()
        || connection.bases.large.sending()
        || (connection.cells.as_ref()).is_some_and(|cells| cells.sending())
        || connection.link.reliable_in_flight() > 0
    {
        return;
    }
    let Some(outbound) = connection.copies.front_mut() else {
        return;
    };
    let Some(part) = SavePart::split(outbound.copy, &outbound.blob).nth(outbound.next) else {
        connection.copies.pop_front();
        return;
    };
    let last = part.part + 1 == part.parts;
    if connection
        .link
        .send_reliable(&Message::SaveCopy(part).to_bytes())
        .is_ok()
    {
        connection.stats.copy_parts += 1;
        outbound.next += 1;
        if last {
            connection.copies.pop_front();
        }
    }
}

/// Whether `host`'s build and data take a player with `theirs` in a session
/// with Jedi Academy (`ja_assets`) or without it. A player refused for the
/// stance entry is told the host's `stances`.
fn check(
    host: &Credentials,
    stances: &[(String, [u8; 32])],
    theirs: &Credentials,
    allow_client_mods: bool,
    ja_assets: bool,
) -> Result<(), Refusal> {
    Credentials::check_in_session(host, theirs, allow_client_mods, ja_assets).map_err(|refusal| {
        match refusal {
            Refusal::GameData { game, .. } if game == wire::STANCE_GAME => {
                Refusal::stances(stances)
            }
            refusal => refusal,
        }
    })
}

/// The connection holding the seat `token` keeps, but for one in this
/// process (the host's own player never hands its seat over).
fn holder<'a>(
    connections: &'a [Option<Slot>],
    in_process: &[Peer],
    token: u64,
) -> Option<(Peer, &'a Connection)> {
    connections
        .iter()
        .flatten()
        .find(|slot| slot.conn.token == token && !in_process.contains(&slot.peer))
        .map(|slot| (slot.peer, &slot.conn))
}

#[cfg(feature = "probes")]
pub mod probes {
    use sim::Level;

    use super::*;

    fn test_credentials(name: &str) -> Credentials {
        Credentials {
            build: "test".to_string(),
            rules_edition: 0,
            combat_modes: Vec::new(),
            sync_capable: false,
            games: Vec::new(),
            name: name.to_string(),
            reconnect: None,
            client_mods: wire::ClientModsSummary::default(),
            target: wire::PeerTarget::default(),
        }
    }

    fn test_server(seats: u8) -> Server {
        let config = ServerConfig {
            seats,
            rate: TickRate::default(),
            every: 2,
            link: link::Config::default(),
            load_wait_us: 1_000_000,
            secret: [7; 32],
            join_key: None,
            credentials: test_credentials("host"),
            stances: Vec::new(),
            collision: 1,
            quorum_percent: 100,
        };
        Server::new(config, LevelRequest::Stage(Level::arena().id()))
    }

    /// A player goes to another server and is told so again, until they come back with a ship.
    pub fn a_player_who_was_sent_away_is_told_again() {
        let mut server = test_server(3);
        let to = SocketAddr::from(([10, 0, 0, 2], 29_170));
        let creds = test_credentials("pilot");
        assert!(
            !server.send_away(NetTime(0), Seat(0), to),
            "nobody is there"
        );
        server.open(NetTime(0), Peer::Local(1), 42, &creds);
        let token = server.connection(Peer::Local(1)).expect("connected").token;
        let key = SeatKey::of(token).expect("it is not 0");
        while server.poll_event().is_some() {}

        assert!(server.send_away(NetTime(0), Seat(0), to));
        assert!(server.seat_keys().is_empty());
        assert!(matches!(
            server.poll_event(),
            Some(ServerEvent::Left { why: Refusal::Moved { to: told }, .. }) if told == to
        ));
        let told = |server: &mut Server, at| {
            let creds = Credentials {
                reconnect: Some(token),
                ..test_credentials("pilot")
            };
            let peer = Peer::Local(9);
            let mut client = handshake::Client::new(at, peer, at.0 + 1, creds, None)
                .expect("the credentials fit");
            for _ in 0..2 {
                let asks = client.poll_transmit(at).expect("a request");
                server.receive(at, peer, &asks);
                while let Some((_, bytes)) = server.poll_transmit(at) {
                    client.receive(at, peer, &bytes);
                }
            }
            client.outcome().cloned()
        };
        let moved = Some(Err(Refusal::Moved { to }));
        assert_eq!(told(&mut server, NetTime(1_000_000)), moved);
        // The ship comes back with the player.
        assert!(server.reserve(Seat(2), key, NetTime(90_000_000)));
        assert!(matches!(told(&mut server, NetTime(2_000_000)), Some(Ok(_))));
        assert_eq!(server.seat_keys(), [(Seat(2), key)]);

        // A player without a connection is sent away too, but not for ever.
        let other = SeatKey::of(77).expect("it is not 0");
        assert!(server.reserve(Seat(1), other, NetTime(90_000_000)));
        assert!(server.send_away(NetTime(3_000_000), Seat(1), to));
        assert_eq!(server.seat_keys(), [(Seat(2), key)]);
        assert_eq!(server.sent_away.len(), 1);
        told(&mut server, NetTime(3_000_000 + SENT_AWAY_US));
        assert!(server.sent_away.is_empty());
    }

    /// The game's client follows its character to another server by itself, and gives up when
    /// the servers send it round in a circle.
    pub fn a_client_goes_to_the_other_server() {
        use crate::session::{Client, ClientConfig, ClientEvent};

        let at = |port| SocketAddr::from(([10, 0, 0, 1], port));
        let peers = [Peer::Addr(at(1)), Peer::Addr(at(2))];
        let me = Peer::Addr(at(9));
        let mut servers = [test_server(3), test_server(3)];
        let config = ClientConfig::default();
        let now = NetTime(0);
        let mut client =
            Client::connect(test_credentials("pilot"), peers[0], 5, now, config).expect("it fits");
        let play = |client: &mut Client, servers: &mut [Server; 2], from: u64| {
            let mut events = Vec::new();
            for turn in 0..200 {
                let now = NetTime(from + turn * 10_000);
                while let Some((to, bytes)) = client.poll_transmit(now) {
                    let there = peers.iter().position(|peer| *peer == to).expect("a server");
                    servers[there].receive(now, me, &bytes);
                }
                for (server, peer) in servers.iter_mut().zip(peers) {
                    while let Some((_, bytes)) = server.poll_transmit(now) {
                        client.receive(now, peer, &bytes);
                    }
                }
                events.extend(std::iter::from_fn(|| client.poll_event()));
            }
            events
        };
        play(&mut client, &mut servers, 0);
        let token = client.token().expect("a welcome");
        let key = SeatKey::of(token).expect("it is not 0");
        assert_eq!(client.seat(), Some(Seat(0)));

        let now = NetTime(2_000_000);
        assert!(servers[1].reserve(Seat(2), key, now.plus(60_000_000)));
        assert!(servers[0].send_away(now, Seat(0), at(2)));
        let events = play(&mut client, &mut servers, now.0);
        let moved =
            |event: &ClientEvent| matches!(event, ClientEvent::Moved { to, .. } if *to == at(2));
        assert!(events.iter().any(moved));
        assert!(
            !events
                .iter()
                .any(|event| matches!(event, ClientEvent::Ended(_)))
        );
        assert_eq!(
            (client.seat(), client.token()),
            (Some(Seat(2)), Some(token))
        );
        assert_eq!(client.server(), peers[1]);
        assert_eq!(servers[1].seat_keys(), [(Seat(2), key)]);
        assert!(servers[0].seat_keys().is_empty());

        // Both servers say that the character is on the other one.
        let now = NetTime(5_000_000);
        assert!(servers[1].send_away(now, Seat(2), at(1)));
        let events = play(&mut client, &mut servers, now.0);
        let ended =
            |event: &ClientEvent| matches!(event, ClientEvent::Ended(Refusal::Moved { .. }));
        assert_eq!(events.iter().filter(|event| ended(event)).count(), 1);
    }

    pub fn reserve_rejects_zero_and_active_connection_tokens() {
        let mut server = test_server(3);
        let until = NetTime(60_000_000);

        let key = |token| SeatKey::of(token).expect("it is not 0");
        // Token 0 is reserved on the wire for "no reconnect token".
        assert_eq!(SeatKey::of(0), None);
        assert!(server.seat_keys().is_empty());

        // Open an active connection on Seat(0) and read its token.
        let creds = test_credentials("pilot");
        server.open(NetTime(0), Peer::Local(1), 42, &creds);
        let active_token = server.connection(Peer::Local(1)).expect("connected").token;
        assert_ne!(active_token, 0);

        // Reserving another seat with an active connection's token must fail.
        assert!(!server.reserve(Seat(1), key(active_token), until));
        // Reserving the occupied seat itself also fails.
        assert!(!server.reserve(Seat(0), key(999), until));
        // A distinct non-zero token on an open seat succeeds.
        assert!(server.reserve(Seat(1), key(999), until));
        // Conflicting reservation on Seat(1) for a different token fails.
        assert!(!server.reserve(Seat(1), key(1000), until));
        // Updating the reservation for the same token succeeds.
        assert!(server.reserve(Seat(1), key(999), NetTime(90_000_000)));
    }
}
