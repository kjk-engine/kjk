//! The messages and frames of a session with several active cells.
//!
//! A cell is one of the places that a universe simulates at once. A classic
//! session has one cell and sends the frames `COMMANDS` and `SNAPSHOT`. A
//! session with several active cells sends the frames `CELL_COMMANDS` and
//! `CELLS` in their place, and the messages 26 to 32. This is the cell form.
//!
//! ```text
//! message 26 = cell varint, urgency u8 (1: a character waits for the cell),
//!              kind u8, then per kind                     (host to client)
//!                0 module   request
//!                1 record   catalog key text
//!                2 space    system text, x zigzag, y zigzag, z zigzag
//!         27 = cell varint, epoch u16,
//!              start u8 (0: a keyframe follows, 1: the module that runs),
//!              tick varint, varint(len) the cell's frame,
//!              portals u8, portal*, level u8 (1: an announcement follows)
//!                                                         (host to client)
//!         28 = cell varint, epoch u16, tick varint, check 8
//!                                                         (client to host)
//!         29 = a part of a large snapshot (`parts`)       (host to client)
//!         30 = cell varint, epoch u16 (0: the cell was only prepared)
//!                                                         (host to client)
//!         31 = cell varint, epoch u16, entity varint (+ 1, 0 none), action
//!                                                         (client to host)
//!         32 = cell varint, epoch u16, message 11, 12, 15, 24, 33 or 34
//!                                                         (host to client)
//! CELLS         = universe, piece*
//! universe      = tick varint, since varint, every u8, time varint (ms),
//!                 gates u8, portal varint*, crossings u8 and, if not 0,
//!                 number varint (of the first crossing), crossing*
//! crossing      = back varint (ticks before `tick`), source varint,
//!                 target varint, entity varint, portal varint (+ 1, 0 none)
//! piece         = cell varint, epoch u16, index << 4 | count - 1 u8,
//!                 varint(len) bytes
//! CELL_COMMANDS = crossings varint, cells u8, confirmation*, cell varint,
//!                 newest varint, count u8, (command, lag)*
//! confirmation  = cell varint, epoch u16, tick varint (+ 1, 0 none), mask u8
//! ```
//!
//! The joined pieces of a cell are the cell form of a snapshot (`parts`)
//! against an older one. A keyframe never goes in a datagram. The frame and
//! the portals have the bytes that the sim stores them with.
//!
//! The epoch counts the cells that one connection was told to activate. It
//! therefore names one stay of a cell in a player's set. A cell that leaves
//! the set and comes back has another epoch.
//!
//! - Message 27 with the epoch that the cell has already replaces the portals
//!   of the cell and does nothing else (`CellActivate::only_portals`). The
//!   host sends it when a portal comes, goes or changes while the cell is
//!   active.
//! - Message 31 says which entity has the number of the object that its action
//!   names. The number of a visitor that left the cell is used again, and the
//!   host drops an action for another object than the player saw
//!   (`CellAction::admit`).
//! - Message 32 says in which cell a screen, a sound, an explosion, a mod's
//!   notice or a craft with its contacts is. A client that does not have the
//!   cell with that epoch drops it (`CellNotice::admit`). The messages 11, 12,
//!   15, 24 and 33 alone have no cell and are only for the classic form.
//! - Message 14 stops the world. In the cell form it has only the tick
//!   (`msg::cells_hold`). The last state of every cell that the client has goes
//!   before it in message 29, as a difference or as a keyframe.
//!
//! Here too, because the server and the client share the rules: how the parts
//! of one send are put in datagrams (`datagrams`). `cells_rows` chooses the
//! rows of a send, and `crossings` says where an entity is drawn that goes
//! from one cell to another.

use std::borrow::Cow;

use sim::action::{Action, ActionRoute, TargetRef};
use sim::{Announcement, CellFrame, CellId, InternId, Kind, Portal, SimId, Snapshot};

use super::msg::{
    CommandRun, InstallRequest, MAX_FRAGMENTS, Message, announcement, can_be_of_a_cell,
};
use super::parts::Fragments;
use crate::MAX_DATAGRAM;
use crate::codec::Check;
use crate::wire::{HEADER_LEN, Reader, WireError, put_text, put_u16, put_varint, varint_len};

/// The most cells in one player's set.
pub const MAX_CELLS: usize = 4;
/// The most portals of a cell, and the most open portals in one datagram.
pub const MAX_GATES: usize = 8;
/// The most bytes of crossings in one datagram, with the number of the first.
pub const CROSSING_BYTES: usize = 256;
/// The most crossings in one datagram: each has five numbers of at least one
/// byte.
pub const MAX_CROSSINGS: usize = (CROSSING_BYTES - 1) / 5;
/// The most bytes of one frame in a datagram. The frame's type and its
/// length need three bytes.
pub const ROOM: usize = MAX_DATAGRAM - HEADER_LEN - 3;
/// The longest encoding of a `CellFrame` that a client reads.
const MAX_FRAME: usize = 256;

/// Counts the stays of cells in one player's set. A stay has the next epoch,
/// from 1 on. After the last number comes 1 again, because 0 is no epoch.
#[derive(Debug, Default)]
pub struct Epochs(u16);

impl Epochs {
    /// The first stay has the epoch after `installed`, the epoch of the
    /// session's level. So a part of a keyframe in the classic form, which names
    /// that epoch and cell 0, is never taken for a part of cell 0.
    pub fn after(installed: u16) -> Epochs {
        Epochs(installed)
    }

    pub fn next_stay(&mut self) -> u16 {
        self.0 = self.0.checked_add(1).unwrap_or(1);
        self.0
    }
}

fn cell(input: &mut Reader<'_>) -> Result<CellId, WireError> {
    Ok(CellId(input.varint32("cell")?))
}

fn put_cell(out: &mut Vec<u8>, cell: CellId, epoch: u16) {
    put_varint(out, u64::from(cell.0));
    put_u16(out, epoch);
}

/// A cell and its epoch, which is never 0.
fn stay(input: &mut Reader<'_>) -> Result<(CellId, u16), WireError> {
    let cell = cell(input)?;
    match input.u16("cell epoch")? {
        0 => Err(WireError::Invalid { what: "cell epoch" }),
        epoch => Ok((cell, epoch)),
    }
}

/// An optional number as itself + 1, or 0 for none.
fn put_option(out: &mut Vec<u8>, value: Option<u64>) {
    put_varint(out, value.map_or(0, |value| value + 1));
}

/// An optional number of 32 bits that `put_option` wrote.
fn option(input: &mut Reader<'_>, what: &'static str) -> Result<Option<u32>, WireError> {
    let number = input.varint(what)?.checked_sub(1);
    let number = number.map(u32::try_from).transpose();
    number.map_err(|_| WireError::Invalid { what })
}

/// What a client loads to be ready for a cell.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CellPlace {
    /// A module of a game.
    Module(InstallRequest),
    /// An entry of the catalog, such as the port of a server.
    Record(String),
    /// Open space. It has no files. Its level is that of `like` with nothing in it
    /// (`Level::as_open_space`), and `like` is a module or a record. A host whose players
    /// have only the level of space sends none.
    Space { like: Option<Box<CellPlace>> },
    /// The room inside of a ship. It has no files either. Its level is made from the record
    /// `ship` of the ship and from the level of `like` (`Level::inside_of`).
    Inside {
        ship: InternId,
        like: Option<Box<CellPlace>>,
    },
}

/// The number of open space among the kinds of places.
const SPACE: u8 = 2;
/// The number of the room inside of a ship among them.
const INSIDE: u8 = 3;
/// The number that says that a place without files is like no other place.
const NOTHING: u8 = 255;

impl CellPlace {
    fn put(&self, out: &mut Vec<u8>) {
        match self {
            CellPlace::Module(request) => {
                out.push(0);
                request.put(out);
            }
            CellPlace::Record(key) => {
                out.push(1);
                put_text(out, key);
            }
            CellPlace::Space { like } => {
                out.push(SPACE);
                Self::put_like(like.as_deref(), out);
            }
            CellPlace::Inside { ship, like } => {
                out.push(INSIDE);
                out.extend_from_slice(&ship.0.to_le_bytes());
                Self::put_like(like.as_deref(), out);
            }
        }
    }

    fn put_like(like: Option<&CellPlace>, out: &mut Vec<u8>) {
        match like.filter(|like| like.has_files()) {
            None => out.push(NOTHING),
            Some(like) => like.put(out),
        }
    }

    fn read_like(input: &mut Reader<'_>) -> Result<Option<Box<CellPlace>>, WireError> {
        match input.u8("place like this one")? {
            NOTHING => Ok(None),
            kind => Ok(Some(Box::new(CellPlace::with_files(kind, input)?))),
        }
    }

    /// Whether the place itself has files.
    fn has_files(&self) -> bool {
        matches!(self, CellPlace::Module(_) | CellPlace::Record(_))
    }

    /// Reads a place of a kind that has files.
    fn with_files(kind: u8, input: &mut Reader<'_>) -> Result<CellPlace, WireError> {
        match kind {
            0 => Ok(CellPlace::Module(InstallRequest::read(input)?)),
            1 => Ok(CellPlace::Record(input.text("catalog key")?)),
            got => Err(WireError::Kind { what: "place", got }),
        }
    }

    /// The place with files that a game loads for this one. There is none for a place
    /// without files that is like no other one.
    pub fn files(&self) -> Option<&CellPlace> {
        match self {
            CellPlace::Space { like } | CellPlace::Inside { like, .. } => like.as_deref(),
            place => Some(place),
        }
    }
}

/// Message 26: a cell that the player may need. It can come again for the
/// same cell, and then only the urgency is new.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CellPrepare {
    pub cell: CellId,
    /// A character waits for the cell.
    pub urgent: bool,
    pub place: CellPlace,
}

impl CellPrepare {
    pub fn put(&self, out: &mut Vec<u8>) {
        put_varint(out, u64::from(self.cell.0));
        out.push(u8::from(self.urgent));
        self.place.put(out);
    }

    pub fn read(input: &mut Reader<'_>) -> Result<CellPrepare, WireError> {
        Ok(CellPrepare {
            cell: cell(input)?,
            urgent: input.flag("urgency")?,
            place: match input.u8("place")? {
                SPACE => CellPlace::Space {
                    like: CellPlace::read_like(input)?,
                },
                INSIDE => CellPlace::Inside {
                    ship: InternId(input.u64("ship")?),
                    like: CellPlace::read_like(input)?,
                },
                kind => CellPlace::with_files(kind, input)?,
            },
        })
    }
}

/// `list` by rising number, as both sides want it. The host asks
/// `cells_rows::fits` before it lets players in a cell, so there are never too
/// many. If there are, the last ones are left out.
fn by_number<T: Clone>(list: &[T], number: impl Fn(&T) -> u32) -> Vec<T> {
    debug_assert!(list.len() <= MAX_GATES, "{} portals", list.len());
    let mut sorted = list.to_vec();
    sorted.sort_by_key(number);
    sorted.truncate(MAX_GATES);
    sorted
}

/// Message 27: a cell is now in the player's set.
#[derive(Debug, Clone, PartialEq)]
pub struct CellActivate {
    pub cell: CellId,
    pub epoch: u16,
    /// The cell is the module that the client already plays in. Its
    /// snapshots stay valid. Otherwise the cell's keyframe follows.
    pub adopt: bool,
    /// The tick of that keyframe, or the last tick in the classic form.
    pub tick: u64,
    pub frame: CellFrame,
    /// Each has another number. They are sent by rising number. The host tells
    /// them at rest (`Portal::at_rest`), and the client asks `Portal::placed`
    /// where they are at the tick that it draws.
    pub portals: Vec<Portal>,
    /// The level, to compare it with the client's. Empty space has none.
    pub level: Option<Announcement>,
}

impl CellActivate {
    /// Whether the message only replaces the portals of a cell. `active` is
    /// the epoch of the cell in the client's set, if it is there. The client
    /// then takes `portals` and leaves the cell's frame, its level and its
    /// snapshots as they are.
    pub fn only_portals(&self, active: Option<u16>) -> bool {
        active == Some(self.epoch)
    }

    pub fn put(&self, out: &mut Vec<u8>) {
        put_cell(out, self.cell, self.epoch);
        out.push(u8::from(self.adopt));
        put_varint(out, self.tick);
        let frame = sim::cell_frame_bytes(&self.frame);
        put_varint(out, frame.len() as u64);
        out.extend_from_slice(&frame);
        let portals = by_number(&self.portals, |portal| portal.spec.id);
        out.push(portals.len() as u8);
        out.extend_from_slice(&sim::portals_bytes(&portals));
        out.push(u8::from(self.level.is_some()));
        if let Some(level) = &self.level {
            out.extend_from_slice(&level.encode());
        }
    }

    pub fn read(input: &mut Reader<'_>) -> Result<CellActivate, WireError> {
        let (cell, epoch) = stay(input)?;
        let adopt = input.flag("cell start")?;
        let tick = input.varint("tick")?;
        let len = input.count("cell frame", MAX_FRAME)?;
        let frame = sim::read_cell_frame(input.take(len, "cell frame")?)
            .map_err(|_| WireError::Invalid { what: "cell frame" })?;
        let count = usize::from(input.u8("portals")?);
        limit("portals", count, MAX_GATES)?;
        let (portals, len) = sim::read_portals(input.clone().rest(), count)
            .map_err(|_| WireError::Invalid { what: "portal" })?;
        input.take(len, "portal")?;
        let level = match input.flag("level")? {
            true => Some(announcement(input.rest())?),
            false => None,
        };
        Ok(CellActivate {
            cell,
            epoch,
            adopt,
            tick,
            frame,
            portals,
            level,
        })
    }
}

/// Message 28: the client loaded the cell and rebuilt its snapshot of
/// `tick`, whose check is `check`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CellLoaded {
    pub cell: CellId,
    pub epoch: u16,
    pub tick: u64,
    pub check: Check,
}

impl CellLoaded {
    pub fn put(&self, out: &mut Vec<u8>) {
        put_cell(out, self.cell, self.epoch);
        put_varint(out, self.tick);
        out.extend_from_slice(&self.check.0);
    }

    pub fn read(input: &mut Reader<'_>) -> Result<CellLoaded, WireError> {
        let (cell, epoch) = stay(input)?;
        Ok(CellLoaded {
            cell,
            epoch,
            tick: input.varint("tick")?,
            check: Check(input.array("check")?),
        })
    }
}

/// Message 30: the cell left the player's set. Without an epoch the cell was
/// only prepared, and the client no longer needs it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CellDeactivate {
    pub cell: CellId,
    pub epoch: Option<u16>,
}

impl CellDeactivate {
    pub fn put(&self, out: &mut Vec<u8>) {
        put_cell(out, self.cell, self.epoch.unwrap_or(0));
    }

    pub fn read(input: &mut Reader<'_>) -> Result<CellDeactivate, WireError> {
        Ok(CellDeactivate {
            cell: cell(input)?,
            epoch: Some(input.u16("cell epoch")?).filter(|epoch| *epoch != 0),
        })
    }
}

/// Message 31: something the player asks of a cell.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CellAction {
    pub cell: CellId,
    pub epoch: u16,
    /// Who has the number of the object that the action names, as the player
    /// saw it.
    pub object: Option<SimId>,
    pub action: Action,
}

impl CellAction {
    /// What a player asks who sees `there`, the cell's snapshot.
    pub fn new(cell: CellId, epoch: u16, action: Action, there: Option<&Snapshot>) -> CellAction {
        CellAction {
            cell,
            epoch,
            object: object_of(&action, cell, there),
            action,
        }
    }

    pub fn put(&self, out: &mut Vec<u8>) {
        put_cell(out, self.cell, self.epoch);
        put_option(out, self.object.map(|object| object.0.into()));
        out.extend_from_slice(&self.action.to_bytes());
    }

    pub fn read(input: &mut Reader<'_>) -> Result<CellAction, WireError> {
        let (cell, epoch) = stay(input)?;
        Ok(CellAction {
            cell,
            epoch,
            object: option(input, "object of an action")?.map(SimId),
            action: Action::from_bytes(input.rest())
                .map_err(|_| WireError::Invalid { what: "action" })?,
        })
    }
}

/// Message 32: something that happens in one cell for the player to see or
/// hear.
#[derive(Debug, Clone, PartialEq)]
pub struct CellNotice<'a> {
    pub cell: CellId,
    pub epoch: u16,
    /// Message 11, 12, 15, 24, 33, 34 or 35. No other one can be here.
    pub message: Box<Message<'a>>,
}

impl<'a> CellNotice<'a> {
    /// The message, if the client has the cell with this epoch. `active` is
    /// the epoch of the cell in the client's set, if it is there. The host can
    /// have sent the message before it knew that the client left the cell, so
    /// another epoch is no error.
    pub fn admit(self, active: Option<u16>) -> Option<Message<'a>> {
        (active == Some(self.epoch)).then_some(*self.message)
    }

    pub fn put(&self, out: &mut Vec<u8>) {
        put_cell(out, self.cell, self.epoch);
        let start = out.len();
        self.message.encode(out);
        debug_assert!(can_be_of_a_cell(out[start]), "message {}", out[start]);
    }

    pub fn read(input: &mut Reader<'a>) -> Result<CellNotice<'a>, WireError> {
        let (cell, epoch) = stay(input)?;
        let bytes = input.rest();
        // This is tested before the message is read, so no message 32 can be
        // in another one.
        match bytes.first() {
            Some(kind) if can_be_of_a_cell(*kind) => {}
            kind => {
                return Err(WireError::Kind {
                    what: "message of a cell",
                    got: kind.copied().unwrap_or(0),
                });
            }
        }
        Ok(CellNotice {
            cell,
            epoch,
            message: Box::new(Message::decode(bytes)?),
        })
    }
}

/// Why the host does not take an action of a player. The action is dropped
/// and counted. The player stays, because an honest client can be one round
/// trip late.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ActionRefusal {
    /// The cell is not in the player's set.
    Cell,
    /// The epoch names an earlier stay of the cell in the set.
    Epoch,
    /// The client has not told that it loaded the cell.
    NotLoaded,
    /// The action names a cell itself.
    Nested,
    /// The action is for the whole universe and goes in message 7.
    Universe,
    /// The action is for one cell and goes in message 31.
    OneCell,
    /// The object that the player saw does not have its number any more.
    Object,
    /// Too many of the player's actions wait.
    Full,
    /// Only the host orders this action.
    HostOnly,
}

/// What the host knows of a cell in a player's set.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CellStay {
    pub epoch: u16,
    /// The client told that it loaded the cell, with the right check.
    pub loaded: bool,
}

/// Whether `action` is for the whole universe and not for one cell.
pub(super) fn of_universe(action: &Action) -> bool {
    action.route(CellId(0), &|_| None) == ActionRoute::Universe
}

/// The entity in `there`, the snapshot of `cell`, whose number `action` names.
fn object_of(action: &Action, cell: CellId, there: Option<&Snapshot>) -> Option<SimId> {
    let Some(TargetRef::Object { index, .. }) = action.target_ref(cell) else {
        return None;
    };
    let is_it = |kind| matches!(kind, Kind::Object(_, number) if number == index);
    let mut entities = there?.entities.iter();
    Some(entities.find(|entity| is_it(entity.kind))?.id)
}

impl CellAction {
    /// The action as the universe takes it. `stay` is the cell in the
    /// player's set, `there` is its newest snapshot, and `room` says whether
    /// another action of the player may wait.
    pub fn admit(
        self,
        stay: Option<CellStay>,
        there: Option<&Snapshot>,
        room: bool,
    ) -> Result<Action, ActionRefusal> {
        let stay = stay.ok_or(ActionRefusal::Cell)?;
        if stay.epoch != self.epoch {
            return Err(ActionRefusal::Epoch);
        }
        if !stay.loaded {
            return Err(ActionRefusal::NotLoaded);
        }
        not_for_clients(&self.action)?;
        if of_universe(&self.action) {
            return Err(ActionRefusal::Universe);
        }
        if self.object.is_some() && self.object != object_of(&self.action, self.cell, there) {
            return Err(ActionRefusal::Object);
        }
        if !room {
            return Err(ActionRefusal::Full);
        }
        Ok(self.action.in_cell(self.cell))
    }
}

/// Refuses the actions that no client may send. `Action::route` returns the cell
/// that an action names before it looks at the action inside, so no client may
/// name one that way. And only the host knows which cells a client has, and what the project
/// says about a trade.
fn not_for_clients(action: &Action) -> Result<(), ActionRefusal> {
    match action {
        Action::InCell { .. } => Err(ActionRefusal::Nested),
        Action::CellReady { .. } | Action::AnswerTrade { .. } | Action::Host(_) => {
            Err(ActionRefusal::HostOnly)
        }
        _ => Ok(()),
    }
}

/// Whether the host takes `action` from message 7, which has no cell. In the
/// cell form only actions for the whole universe go in this message.
pub fn admit_without_cell(action: &Action, cell_form: bool) -> Result<(), ActionRefusal> {
    not_for_clients(action)?;
    if cell_form && !of_universe(action) {
        return Err(ActionRefusal::OneCell);
    }
    Ok(())
}

fn limit(what: &'static str, len: usize, max: usize) -> Result<(), WireError> {
    if len > max {
        return Err(WireError::Limit { what, len, max });
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// CELLS: from the host to the client.

/// An entity that went from one cell to another in the step to `tick`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Crossing {
    pub tick: u64,
    pub source: CellId,
    pub target: CellId,
    pub entity: SimId,
    pub portal: Option<u32>,
}

impl Crossing {
    /// Appends the crossing for a datagram of `tick`, which is not before it
    /// (`crossings::CrossingList::run`).
    pub(super) fn put(&self, tick: u64, out: &mut Vec<u8>) {
        debug_assert!(self.tick <= tick, "{} is after {tick}", self.tick);
        put_varint(out, tick.saturating_sub(self.tick));
        for id in [self.source.0, self.target.0, self.entity.0] {
            put_varint(out, u64::from(id));
        }
        put_option(out, self.portal.map(u64::from));
    }

    fn read(tick: u64, input: &mut Reader<'_>) -> Result<Crossing, WireError> {
        let wrong = || WireError::Invalid { what: "crossing" };
        let crossing = Crossing {
            tick: tick
                .checked_sub(input.varint("crossing")?)
                .ok_or_else(wrong)?,
            source: cell(input)?,
            target: cell(input)?,
            entity: SimId(input.varint32("crossing entity")?),
            portal: option(input, "crossing portal")?,
        };
        if crossing.source == crossing.target {
            return Err(wrong());
        }
        Ok(crossing)
    }
}

/// Crossings with rising numbers, the oldest first.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CrossingRun {
    /// The number of the first one. The numbers of a connection start at 1.
    pub first: u64,
    pub entries: Vec<Crossing>,
}

impl CrossingRun {
    fn put(&self, tick: u64, out: &mut Vec<u8>) {
        out.push(self.entries.len() as u8);
        if self.entries.is_empty() {
            return;
        }
        put_varint(out, self.first);
        for crossing in &self.entries {
            crossing.put(tick, out);
        }
    }

    fn read(tick: u64, input: &mut Reader<'_>) -> Result<CrossingRun, WireError> {
        let count = usize::from(input.u8("crossings")?);
        limit("crossings", count, MAX_CROSSINGS)?;
        if count == 0 {
            return Ok(CrossingRun::default());
        }
        let before = input.remaining();
        let wrong = WireError::Invalid { what: "crossings" };
        let first = input.varint("crossing number")?;
        if first == 0 || first.checked_add(count as u64).is_none() {
            return Err(wrong);
        }
        let entries = (0..count)
            .map(|_| Crossing::read(tick, input))
            .collect::<Result<Vec<_>, _>>()?;
        limit("crossings", before - input.remaining(), CROSSING_BYTES)?;
        if !entries.is_sorted_by_key(|crossing| crossing.tick) {
            return Err(wrong);
        }
        Ok(CrossingRun { first, entries })
    }
}

/// What every datagram of one send starts with, so that each can be used
/// without the others.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct UniversePart {
    /// The tick of every cell in the datagram.
    pub tick: u64,
    /// Microseconds from the tick's step to the send.
    pub since_us: u64,
    /// The host's snapshot interval for this client, in ticks.
    pub every: u8,
    /// The campaign's time.
    pub time_ms: u64,
    /// The portals that this player's character can go through now. They are
    /// sent by rising number.
    pub gates: Vec<u32>,
    pub crossings: CrossingRun,
}

impl UniversePart {
    pub fn put(&self, out: &mut Vec<u8>) {
        put_varint(out, self.tick);
        put_varint(out, self.since_us);
        out.push(self.every);
        put_varint(out, self.time_ms);
        let gates = by_number(&self.gates, |gate| *gate);
        out.push(gates.len() as u8);
        for gate in gates {
            put_varint(out, u64::from(gate));
        }
        self.crossings.put(self.tick, out);
    }

    pub fn read(input: &mut Reader<'_>) -> Result<UniversePart, WireError> {
        let tick = input.varint("tick")?;
        let since_us = input.varint("since")?;
        let every = input.u8("every")?;
        let time_ms = input.varint("time")?;
        let count = usize::from(input.u8("gates")?);
        limit("gates", count, MAX_GATES)?;
        let gates = (0..count)
            .map(|_| input.varint32("gate"))
            .collect::<Result<Vec<_>, _>>()?;
        if !gates.is_sorted_by(|a, b| a < b) {
            return Err(WireError::Invalid { what: "gates" });
        }
        Ok(UniversePart {
            tick,
            since_us,
            every,
            time_ms,
            gates,
            crossings: CrossingRun::read(tick, input)?,
        })
    }
}

/// A cell's change, or one fragment of it: fragment `index` of `count`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CellPiece<'a> {
    pub cell: CellId,
    pub epoch: u16,
    pub index: usize,
    pub count: usize,
    pub bytes: &'a [u8],
}

impl<'a> CellPiece<'a> {
    pub fn put(&self, out: &mut Vec<u8>) {
        put_cell(out, self.cell, self.epoch);
        out.push(((self.index << 4) | (self.count - 1)) as u8);
        put_varint(out, self.bytes.len() as u64);
        out.extend_from_slice(self.bytes);
    }

    pub fn read(input: &mut Reader<'a>) -> Result<CellPiece<'a>, WireError> {
        let (cell, epoch) = stay(input)?;
        let byte = usize::from(input.u8("piece")?);
        let (index, count) = (byte >> 4, (byte & 0x0f) + 1);
        let len = input.count("piece length", ROOM)?;
        if index >= count || len == 0 {
            return Err(WireError::Invalid { what: "piece" });
        }
        Ok(CellPiece {
            cell,
            epoch,
            index,
            count,
            bytes: input.take(len, "piece")?,
        })
    }

    /// The bytes of a piece before its own.
    fn head_len(cell: CellId) -> usize {
        varint_len(u64::from(cell.0)) + 2 + 1 + varint_len(ROOM as u64)
    }
}

/// Joins the pieces of one cell. A client has one for each stay of a cell in
/// its set.
#[derive(Debug)]
pub struct CellJoin {
    epoch: u16,
    /// The newest tick whose change is whole.
    finished: Option<u64>,
    fragments: Fragments,
}

impl CellJoin {
    pub fn new(epoch: u16) -> CellJoin {
        CellJoin {
            epoch,
            finished: None,
            fragments: Fragments::default(),
        }
    }

    pub fn epoch(&self) -> u16 {
        self.epoch
    }

    /// Takes a piece of a datagram of `tick`. Returns the cell's change when
    /// it is whole.
    ///
    /// A piece of another stay is dropped, and so is one of a tick that is
    /// finished. A fragment is also dropped when a later tick is finished. It
    /// would only take the place of a newer change that is being joined. A
    /// change in one piece can be late, because it needs no place, and its
    /// snapshot can still be a base.
    pub fn take<'a>(
        &mut self,
        tick: u64,
        piece: &CellPiece<'a>,
    ) -> Result<Option<Cow<'a, [u8]>>, WireError> {
        let late = match piece.count {
            1 => self.finished == Some(tick),
            _ => self.finished >= Some(tick),
        };
        if piece.epoch != self.epoch || late {
            return Ok(None);
        }
        let whole = match piece.count {
            1 => Some(Cow::Borrowed(piece.bytes)),
            count => (self.fragments)
                .take(tick, piece.index, count, piece.bytes)?
                .map(Cow::Owned),
        };
        if whole.is_some() {
            self.finished = self.finished.max(Some(tick));
        }
        Ok(whole)
    }

    /// Ticks that wait for fragments.
    pub fn joining(&self) -> usize {
        self.fragments.len()
    }
}

/// What one send has for one cell: `codec::encode_state` against an older
/// snapshot, and `msg::put_cell_seats` after it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CellChange<'a> {
    pub cell: CellId,
    pub epoch: u16,
    pub bytes: &'a [u8],
}

/// The `CELLS` payloads of one send, in the order in which they leave.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Datagrams {
    pub payloads: Vec<Vec<u8>>,
    /// The cells whose change needs more than `MAX_FRAGMENTS` fragments. It
    /// goes in message 29 (`parts`).
    pub large: Vec<CellId>,
}

/// Puts the changes of one send in datagrams, which all start with
/// `universe`. The cell of the player's body, `own`, goes first, then the
/// others by their numbers. A change that does not fit in an empty datagram
/// is cut, and each fragment has a datagram of its own. A lost datagram
/// therefore costs no cell more than its own update. There is always at least
/// one datagram, because the crossings must arrive too.
pub fn datagrams(universe: &UniversePart, own: CellId, changes: &[CellChange<'_>]) -> Datagrams {
    let mut head = Vec::new();
    universe.put(&mut head);
    let mut order: Vec<&CellChange> = changes.iter().collect();
    order.sort_by_key(|change| (change.cell != own, change.cell));
    let mut made = Datagrams::default();
    let mut open = head.clone();
    for change in order {
        let room = ROOM - head.len() - CellPiece::head_len(change.cell);
        let count = change.bytes.len().div_ceil(room);
        if count > MAX_FRAGMENTS {
            made.large.push(change.cell);
            continue;
        }
        let full = open.len() + CellPiece::head_len(change.cell) + change.bytes.len() > ROOM;
        if full && open.len() > head.len() {
            made.payloads
                .push(std::mem::replace(&mut open, head.clone()));
        }
        for (index, bytes) in change.bytes.chunks(room).enumerate() {
            let piece = CellPiece {
                cell: change.cell,
                epoch: change.epoch,
                index,
                count,
                bytes,
            };
            piece.put(&mut open);
            if count > 1 {
                made.payloads
                    .push(std::mem::replace(&mut open, head.clone()));
            }
        }
    }
    if open.len() > head.len() || made.payloads.is_empty() {
        made.payloads.push(open);
    }
    made
}

/// A `CELLS` frame as it was received.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Cells<'a> {
    pub universe: UniversePart,
    /// At most one piece of each cell.
    pub pieces: Vec<CellPiece<'a>>,
}

impl<'a> Cells<'a> {
    pub fn put(&self, out: &mut Vec<u8>) {
        self.universe.put(out);
        for piece in &self.pieces {
            piece.put(out);
        }
    }

    pub fn read(payload: &'a [u8]) -> Result<Cells<'a>, WireError> {
        let mut input = Reader::new(payload);
        let universe = UniversePart::read(&mut input)?;
        let mut pieces: Vec<CellPiece<'_>> = Vec::new();
        while input.remaining() > 0 {
            limit("cells", pieces.len() + 1, MAX_CELLS)?;
            let piece = CellPiece::read(&mut input)?;
            if pieces.iter().any(|other| other.cell == piece.cell) {
                return Err(WireError::Invalid { what: "cells" });
            }
            pieces.push(piece);
        }
        Ok(Cells { universe, pieces })
    }
}

// ---------------------------------------------------------------------------
// CELL_COMMANDS: from the client to the host.

/// The newest snapshot of a cell that the client rebuilt.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CellConfirm {
    pub cell: CellId,
    pub epoch: u16,
    /// None asks for a keyframe.
    pub tick: Option<u64>,
    /// Bit `i` is set when the client also has the snapshot of
    /// `tick - (i + 1)`.
    pub mask: u8,
}

impl CellConfirm {
    fn put(&self, out: &mut Vec<u8>) {
        put_cell(out, self.cell, self.epoch);
        put_option(out, self.tick);
        out.push(self.mask);
    }

    fn read(input: &mut Reader<'_>) -> Result<CellConfirm, WireError> {
        let (cell, epoch) = stay(input)?;
        let tick = input.varint("confirmed")?.checked_sub(1);
        let mask = input.u8("confirmed mask")?;
        if tick.is_none() && mask != 0 {
            return Err(WireError::Invalid {
                what: "confirmed mask",
            });
        }
        Ok(CellConfirm {
            cell,
            epoch,
            tick,
            mask,
        })
    }
}

/// A `CELL_COMMANDS` frame: the player's commands, and what the client
/// confirms.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CellCommands {
    /// The client applied every crossing up to this number.
    pub crossings: u64,
    /// One for each cell of the player's set.
    pub confirms: Vec<CellConfirm>,
    /// The cell in which the client predicted the commands. The host never
    /// decides by it where the player is.
    pub cell: CellId,
    pub run: CommandRun,
}

impl CellCommands {
    /// Appends the frame's payload, which has at most `ROOM` bytes. When all
    /// commands need more, the oldest ones are left out. An earlier frame
    /// had them.
    pub fn put(&self, out: &mut Vec<u8>) {
        let start = out.len();
        put_varint(out, self.crossings);
        let confirms = &self.confirms[..self.confirms.len().min(MAX_CELLS)];
        out.push(confirms.len() as u8);
        for confirm in confirms {
            confirm.put(out);
        }
        put_varint(out, u64::from(self.cell.0));
        let head = out.len();
        for skip in 0..=self.run.len() {
            out.truncate(head);
            self.run.put(skip, out);
            if out.len() - start <= ROOM {
                break;
            }
        }
    }

    pub fn read(payload: &[u8]) -> Result<CellCommands, WireError> {
        let mut input = Reader::new(payload);
        let crossings = input.varint("crossings")?;
        let count = usize::from(input.u8("cells")?);
        limit("cells", count, MAX_CELLS)?;
        let mut confirms: Vec<CellConfirm> = Vec::with_capacity(count);
        for _ in 0..count {
            let confirm = CellConfirm::read(&mut input)?;
            if confirms.iter().any(|other| other.cell == confirm.cell) {
                return Err(WireError::Invalid { what: "cells" });
            }
            confirms.push(confirm);
        }
        let commands = CellCommands {
            crossings,
            confirms,
            cell: cell(&mut input)?,
            run: CommandRun::read(&mut input)?,
        };
        input.finish()?;
        Ok(commands)
    }
}
