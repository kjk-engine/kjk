//! The session's bytes over a link: reliable messages, the commands frame,
//! the clock frame and snapshot payloads (whole or in fragments). Every
//! decoder takes `&[u8]`, checks lengths first and returns a `Result`.
//!
//! ```text
//! message   = type u8, then per type (reliable, in order):
//!   1 Welcome    seat u8, seats u8, hz varint, every u8, tick varint,
//!                epoch u16, reconnect token u64, stance sets u8 (0 or 1),
//!                collision u8, allow client mods u8 (0 or 1)
//!   2 Level      0 name text, digest 32   (a stage: arena, course)
//!                1 announcement (KJKA)     (a module)
//!   3 Snapshot   payload                   (a keyframe, or a delta too large)
//!   4 Installing request, payload          (the pre-install snapshot; empty
//!                when the client has none that the host can build on)
//!   5 Installed  epoch u16, keyframe u8 (1: the result's keyframe follows,
//!                and the client starts from it), announcement
//!   6 Resume     tick varint
//!   7 Action     a player's action (`sim::action`)   (client to host)

//!   8 Loaded     epoch u16, tick varint, check 8   (client to host)
//!   9 Resync     (client to host: send me a keyframe)
//!  10 Notice     text: something that player's action came to, or a
//!                script told it
//!  11 Screen     a screen a script opens for that player
//!                (`sim::notice::Screen`)
//!  12 Sound      a sound a script plays (`sim::notice::Sound`)
//!  15 Explosion  a mine that went off (`sim::notice::Explosion`)
//!  13 SaveCopy   copy varint, part varint, parts varint, bytes
//!                (host to client: a save, in parts, I30 P17)
//!  14 Hold       payload   (the held snapshot: a movie, a break; Resume
//!                ends it). In a session with several active cells it is
//!                only tick varint (`cells_hold`)
//!  16 Lobby      slot u8, the co-op lobby's whole state (`lobby`; host
//!                to client, before the welcome; the slot is the
//!                receiving player's)
//!  17 Choose     pick, swap u8     (client to host: the character the
//!                player wants, and whether they asked to swap with the
//!                player who has it; pick = 0 for the story's character,
//!                or 1 then the companion's npc u8)
//!  18 Ready      on u8             (client to host)
//!  19 Start      (host to client: the game is starting; the welcome
//!                follows once the host's world is loaded)
//!  20 Closed     reason text       (host to client: the lobby ended)
//!  24 ModNotices tick varint, epoch u16, count varint,
//!                (mod_index u16, tag u16, payload bytes)*  (host to client:
//!                all discrete mod notices for one seat on one tick)
//!  25 ClientMods count varint, (mod_id text)*  (client to host: active
//!                client-only mod IDs for lobby display)
//!  26 to 28, 30 to 32   a session with several active cells (`cells_msg`)
//!  33 SeatContacts contacts             (host to client: what the sensors
//!                of the player's craft have found, `contacts`)
//!  34 SeatPlace  place                (host to client: where the cell of the
//!                player's character is in the galaxy, `places`)
//!  35 SeatPorts  ports                (host to client: which crafts are at
//!                the ports that lead into the cell of the player's
//!                character, `ports`)
//!  36 Told       a notice (`sim::notice::Notice`)   (host to client: what
//!                became of the player's action, from a server that has no
//!                words for it. The player's game puts it into words)
//!  29 CellSnapshot cell varint, epoch u16, tick varint, part varint,
//!                parts varint, bytes   (host to client: a snapshot too
//!                large for 3, in parts: `parts`)
//! request   = game text, module text, arrival text, seats u8, players u8
//! payload   = since varint, every u8, varint(len) codec frame,
//!             seats varint, (seat u8, command)*    seats rising
//! fragment  = tick varint, index << 4 | count - 1, bytes     (SNAPSHOT)
//! commands  = epoch u16, confirmed varint (tick + 1, 0 none),
//!             newest varint, count u8, (command, lag)*  oldest first,
//!             each command against the one before, each view lag (ms)
//!             a zigzag varint of its change from the one before
//! clock     = least varint (tick + 1, 0 none), slack zigzag (µs),
//!             late varint, substituted varint, miss varint (tick + 1)
//! command   = mask u8 (pitch, yaw, roll, forward, right, up, buttons,
//!             the selection), then each field that differs from the one
//!             it is coded against: angles as zigzag varints of the
//!             wrapping difference, axes a byte each, buttons u16, the
//!             selection (weapon a byte, force u16, reply a byte), the
//!             aim three bytes, the duel holds u16
//! ```
//!
//! A snapshot's seat commands are coded against the commands of the
//! frame's baseline (both sides keep them by tick), so an unchanged seat
//! costs its seat byte and a zero mask.

use std::ops::{Deref, DerefMut};

use sim::{Announcement, Command, LevelId, MAX_SEATS, Seat, TickInput, VehicleAxes};

use super::cells_msg::{
    CellAction, CellActivate, CellDeactivate, CellLoaded, CellNotice, CellPrepare,
};
use super::contacts::SeatContacts;
use super::parts::{Assembly, CellPart, MAX_PARTS, PART, Part};
use crate::codec::{Check, Form, FrameHeader, MAX_ENTITIES};
use crate::wire::{self, Reader, WireError, put_text, put_u16, put_u64, put_varint, put_zigzag};

/// The most commands one commands frame carries (256 ms at 125 Hz).
pub const MAX_COMMANDS: usize = 48;
/// The most fragments of one snapshot payload.
pub const MAX_FRAGMENTS: usize = 16;
/// Bytes of payload in one fragment: a fragment, its frame header and the
/// packet header (`HEADER_LEN` = 23) fit inside `MAX_DATAGRAM` (1120).
pub const FRAGMENT: usize = 1070;

const WELCOME: u8 = 1;
const LEVEL: u8 = 2;
const SNAPSHOT: u8 = 3;
const INSTALLING: u8 = 4;
const INSTALLED: u8 = 5;
const RESUME: u8 = 6;

const ACTION: u8 = 7;
const LOADED: u8 = 8;
const RESYNC: u8 = 9;
const NOTICE: u8 = 10;
const SCREEN: u8 = 11;
const SOUND: u8 = 12;
const SAVE_COPY: u8 = 13;
const HOLD: u8 = 14;
const EXPLOSION: u8 = 15;
const LOBBY: u8 = 16;
const CHOOSE: u8 = 17;
const READY: u8 = 18;
const START: u8 = 19;
const CLOSED: u8 = 20;
// Tags 21..=23 are reserved for PR #883 (Multi-PC co-op lobby messages).
const MOD_NOTICES: u8 = 24;
const CLIENT_MODS: u8 = 25;
const CELL_PREPARE: u8 = 26;
const CELL_ACTIVATE: u8 = 27;
const CELL_LOADED: u8 = 28;
const CELL_SNAPSHOT: u8 = 29;
const CELL_DEACTIVATE: u8 = 30;
const CELL_ACTION: u8 = 31;
const CELL_NOTICE: u8 = 32;
const SEAT_CONTACTS: u8 = 33;
const SEAT_PLACE: u8 = 34;
const SEAT_PORTS: u8 = 35;
const TOLD: u8 = 36;

/// Maximum payload bytes accepted in one notice inside `Message::ModNotices`.
pub const MAX_MOD_NOTICE_PAYLOAD: usize = 256;
/// Maximum notices packed into one `Message::ModNotices` batch (one seat, one tick).
pub const MAX_MOD_NOTICES_PER_BATCH: usize = 16;

/// Bytes of a save copy in one `SaveCopy` message. A connection sends a
/// part only when nothing else of its reliable channel is in flight, so a
/// message after it (an install, a notice) waits for one part at most:
/// ~62 ms at the default budget.
pub const SAVE_PART: usize = PART;
/// The most parts of one save copy: 32 MiB.
pub const MAX_SAVE_PARTS: usize = MAX_PARTS;

/// One part of a save copy (I30 P17): copy `copy`'s part `part` of
/// `parts`; every part but the last carries `SAVE_PART` bytes. The bytes
/// are opaque here: what the host's game packed (its save and its meta).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SavePart<'a> {
    pub copy: u32,
    pub part: usize,
    pub parts: usize,
    pub bytes: &'a [u8],
}

impl<'a> SavePart<'a> {
    /// `blob` as copy `copy`'s parts, in order.
    pub fn split(copy: u32, blob: &'a [u8]) -> impl Iterator<Item = SavePart<'a>> {
        let parts = blob.len().div_ceil(SAVE_PART);
        blob.chunks(SAVE_PART)
            .enumerate()
            .map(move |(part, bytes)| SavePart {
                copy,
                part,
                parts,
                bytes,
            })
    }

    fn part(&self) -> Part<'a> {
        Part {
            part: self.part,
            parts: self.parts,
            bytes: self.bytes,
        }
    }
}

/// A save copy coming in part by part, in order (the reliable channel's).
/// A copy is kept whole or not at all.
#[derive(Debug, Default)]
pub struct CopyAssembly(Assembly<u32>);

impl CopyAssembly {
    /// Takes `part`, and returns the copy when it was the last
    /// (`Assembly::take`).
    pub fn take(&mut self, part: &SavePart<'_>) -> Option<Vec<u8>> {
        self.0.take(part.copy, &part.part())
    }

    /// Bytes held for a copy not yet whole.
    pub fn held(&self) -> usize {
        self.0.held()
    }
}

/// What the host tells a client right after accepting it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Welcome {
    /// The seat this connection occupies.
    pub seat: Seat,
    /// How many seats the world has (each one's avatar is drawn).
    pub seats: u8,
    /// Ticks per second.
    pub hz: u32,
    /// Snapshots every this many ticks, to start with.
    pub every: u8,
    /// The host's newest tick.
    pub tick: u64,
    /// The install epoch the session is in.
    pub epoch: u16,
    /// What a new connection names (`Credentials::reconnect`) to take
    /// this seat back after this one times out.
    pub token: u64,
    /// Whether the host's session plays stance sets: it is under MDA, and
    /// its level has them. A client builds its levels with stance sets only
    /// then, so its fighters stand in the same sets as the host's.
    pub stances: bool,
    /// The host's collision (`collision_odyssey::Collision::code`). A
    /// client builds its levels with it, so its walls are the host's.
    pub collision: u8,
    /// Whether the host allows client-only mods (`true` in co-op, `false` in
    /// duels unless overridden).
    pub allow_client_mods: bool,
    /// Whether the host's session uses Jedi Academy assets (`true`) or runs
    /// strictly JA-free on `AnimTable::stand_in()` (`false`).
    pub ja_assets: bool,
    /// Operating system and processor architecture of the host machine.
    pub host_target: wire::PeerTarget,
}

/// The level a client builds to join: a stage by its id, or the current
/// module install's announcement.
#[allow(clippy::large_enum_variant)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LevelRequest {
    /// A level without a module (`arena`, `course`), by name and digest.
    Stage(LevelId),
    /// A module, as the host installed it.
    Module(Announcement),
}

/// What a host is installing: enough for a client to start planning the
/// same module at once (`session::Request` in the launcher's terms).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstallRequest {
    /// `k1`, `tsl`, or `kjk` for a built level.
    pub game: String,
    pub module: String,
    /// The door or waypoint arrived at; empty for the module's entry.
    pub arrival: String,
    /// The players installed with.
    pub seats: u8,
    /// The players the module is planned for (I30 P21).
    pub players: u8,
}

impl InstallRequest {
    /// The request an announcement answers.
    pub fn of(announcement: &Announcement) -> InstallRequest {
        InstallRequest {
            game: announcement.game.clone(),
            module: announcement.module.clone(),
            arrival: announcement.arrival.clone(),
            seats: announcement.seats,
            players: announcement.players,
        }
    }

    /// The arrival, as `SimWorld::install` takes it.
    pub fn arrival(&self) -> Option<&str> {
        (!self.arrival.is_empty()).then_some(self.arrival.as_str())
    }

    pub(super) fn put(&self, out: &mut Vec<u8>) {
        for text in [&self.game, &self.module, &self.arrival] {
            put_text(out, text);
        }
        out.extend_from_slice(&[self.seats, self.players]);
    }

    pub(super) fn read(input: &mut Reader<'_>) -> Result<InstallRequest, WireError> {
        Ok(InstallRequest {
            game: input.text("game")?,
            module: input.text("module")?,
            arrival: input.text("arrival")?,
            seats: input.u8("seats")?,
            players: input.u8("players")?,
        })
    }
}

/// A reliable message, borrowing its payloads from the bytes it was read
/// from.
#[derive(Debug, Clone, PartialEq)]
pub enum Message<'a> {
    Welcome(Welcome),
    Level(LevelRequest),
    /// A snapshot payload sent reliably: a keyframe, or a delta too large
    /// for `MAX_FRAGMENTS` datagrams.
    Snapshot(&'a [u8]),
    /// The host stopped after this payload's tick to install a module.
    Installing {
        request: InstallRequest,
        payload: &'a [u8],
    },
    /// The host installed; `epoch` starts with the install's result. With
    /// `keyframe`, the result's keyframe follows, and the client starts
    /// from it instead of installing by itself.
    Installed {
        epoch: u16,
        keyframe: bool,
        announcement: Announcement,
    },
    /// The world steps again after `tick`.
    Resume {
        tick: u64,
    },
    /// The client holds `epoch`'s snapshot of `tick`, whose check is
    /// `check`, and can play.
    Loaded {
        epoch: u16,
        tick: u64,
        check: Check,
    },
    /// The client cannot rebuild frames: send a keyframe.
    Resync,
    /// Something the client's player asks of the world (applied at the
    /// next tick the host steps).
    Action(sim::action::Action),
    /// What became of a player's action, or a script's words, for that
    /// player.
    Notice(String),
    /// The same from a server that has no words for it (host to client). A notice without
    /// bytes of its own (`sim::notice::Notice::to_bytes`) is not sent in this way.
    Told(sim::notice::Notice),
    /// A screen a script opens for that player.
    Screen(sim::notice::Screen),
    /// A sound a script plays, for that player to hear.
    Sound(sim::notice::Sound),
    /// A mine that went off, for that player to see and hear.
    Explosion(sim::notice::Explosion),
    /// A part of a save the host made (I30 P17).
    SaveCopy(SavePart<'a>),
    /// The host holds its world after this payload's tick (a movie, a
    /// break): no ticks until `Resume`. In the cell form the payload is
    /// `cells_hold`.
    Hold {
        payload: &'a [u8],
    },
    /// The co-op lobby's whole state, before the welcome, and the slot of
    /// the player it is sent to.
    Lobby {
        slot: u8,
        lobby: Box<::session::lobby::Lobby>,
    },
    /// The player wants `pick`, the story's character or a companion.
    /// `swap` says the player asked to swap characters with the player who
    /// has it.
    Choose {
        pick: ::session::lobby::Pick,
        swap: bool,
    },
    /// The player's Ready mark.
    Ready(bool),
    /// The game is starting: the welcome follows.
    Start,
    /// The lobby ended, with the reason a player reads.
    Closed(String),
    /// Batched discrete events emitted by sim mod hooks for one seat on one tick.
    ModNotices {
        tick: u64,
        epoch: u16,
        notices: Vec<sim::notice::ModNotice>,
    },
    /// Client-only mod display IDs sent reliably after join for the lobby.
    ClientMods(Vec<String>),
    /// A part of a snapshot too large for `Snapshot`.
    CellSnapshot(CellPart<'a>),
    /// A cell that the player may need (host to client).
    CellPrepare(CellPrepare),
    /// A cell that is now in the player's set (host to client).
    CellActivate(Box<CellActivate>),
    /// A cell that the client loaded (client to host).
    CellLoaded(CellLoaded),
    /// A cell that left the player's set (host to client).
    CellDeactivate(CellDeactivate),
    /// Something the player asks of a cell (client to host).
    CellAction(CellAction),
    /// A screen, a sound, an explosion, a batch of mod notices, the contacts of
    /// the player's craft, the place or the crafts at the ports in a cell (host
    /// to client).
    CellNotice(CellNotice<'a>),
    /// What the sensors of the player's craft have found (host to client).
    SeatContacts(SeatContacts),
    /// Where the cell of the player's character is in the galaxy (host to client).
    SeatPlace(sim::InGalaxy),
    /// The crafts at the ports that lead into the cell of the player's character (host to client).
    SeatPorts(Vec<sim::CraftAtPort>),
}

impl Message<'_> {
    /// Appends the message.
    pub fn encode(&self, out: &mut Vec<u8>) {
        match self {
            Message::Welcome(welcome) => {
                out.push(WELCOME);
                out.push(welcome.seat.0);
                out.push(welcome.seats);
                put_varint(out, u64::from(welcome.hz));
                out.push(welcome.every);
                put_varint(out, welcome.tick);
                put_u16(out, welcome.epoch);
                put_u64(out, welcome.token);
                out.push(u8::from(welcome.stances));
                out.push(welcome.collision);
                out.push(u8::from(welcome.allow_client_mods));
                out.push(u8::from(welcome.ja_assets));
                out.push(welcome.host_target.os);
                out.push(welcome.host_target.arch);
            }
            Message::Level(LevelRequest::Stage(id)) => {
                out.extend_from_slice(&[LEVEL, 0]);
                put_text(out, &id.name);
                out.extend_from_slice(&id.digest);
            }
            Message::Level(LevelRequest::Module(announcement)) => {
                out.extend_from_slice(&[LEVEL, 1]);
                out.extend_from_slice(&announcement.encode());
            }
            Message::Snapshot(payload) => {
                out.push(SNAPSHOT);
                out.extend_from_slice(payload);
            }
            Message::Installing { request, payload } => {
                out.push(INSTALLING);
                request.put(out);
                out.extend_from_slice(payload);
            }
            Message::Installed {
                epoch,
                keyframe,
                announcement,
            } => {
                out.push(INSTALLED);
                put_u16(out, *epoch);
                out.push(u8::from(*keyframe));
                out.extend_from_slice(&announcement.encode());
            }
            Message::Resume { tick } => {
                out.push(RESUME);
                put_varint(out, *tick);
            }

            Message::Loaded { epoch, tick, check } => {
                out.push(LOADED);
                put_u16(out, *epoch);
                put_varint(out, *tick);
                out.extend_from_slice(&check.0);
            }
            Message::Resync => out.push(RESYNC),
            Message::Action(action) => {
                out.push(ACTION);
                out.extend_from_slice(&action.to_bytes());
            }
            Message::Notice(text) => {
                out.push(NOTICE);
                put_text(out, text);
            }
            Message::Told(notice) => {
                out.push(TOLD);
                out.extend_from_slice(&notice.to_bytes().unwrap_or_else(Vec::new));
            }
            Message::Screen(screen) => {
                out.push(SCREEN);
                out.extend_from_slice(&screen.to_bytes());
            }
            Message::Sound(sound) => {
                out.push(SOUND);
                out.extend_from_slice(&sound.to_bytes());
            }
            Message::Explosion(explosion) => {
                out.push(EXPLOSION);
                out.extend_from_slice(&explosion.to_bytes());
            }
            Message::SaveCopy(part) => {
                out.push(SAVE_COPY);
                put_varint(out, u64::from(part.copy));
                part.part().put(out);
            }
            Message::Hold { payload } => {
                out.push(HOLD);
                out.extend_from_slice(payload);
            }
            Message::Lobby { slot, lobby } => {
                out.extend_from_slice(&[LOBBY, *slot]);
                super::lobby::put_lobby(out, lobby);
            }
            Message::Choose { pick, swap } => {
                out.push(CHOOSE);
                match pick {
                    ::session::lobby::Pick::Hero => out.push(0),
                    ::session::lobby::Pick::Companion(npc) => out.extend_from_slice(&[1, *npc]),
                }
                out.push(u8::from(*swap));
            }
            Message::Ready(on) => out.extend_from_slice(&[READY, u8::from(*on)]),
            Message::Start => out.push(START),
            Message::Closed(reason) => {
                out.push(CLOSED);
                put_text(out, reason);
            }
            Message::ModNotices {
                tick,
                epoch,
                notices,
            } => {
                out.push(MOD_NOTICES);
                put_varint(out, *tick);
                put_u16(out, *epoch);
                let batch = &notices[..notices.len().min(MAX_MOD_NOTICES_PER_BATCH)];
                put_varint(out, batch.len() as u64);
                for notice in batch {
                    put_u16(out, notice.mod_index);
                    put_u16(out, notice.tag);
                    let payload =
                        &notice.payload[..notice.payload.len().min(MAX_MOD_NOTICE_PAYLOAD)];
                    put_varint(out, payload.len() as u64);
                    out.extend_from_slice(payload);
                }
            }
            Message::ClientMods(mods) => {
                out.push(CLIENT_MODS);
                let items = &mods[..mods.len().min(wire::MAX_CLIENT_MODS)];
                put_varint(out, items.len() as u64);
                for id in items {
                    put_text(out, id);
                }
            }
            Message::CellSnapshot(part) => {
                out.push(CELL_SNAPSHOT);
                put_varint(out, u64::from(part.cell));
                put_u16(out, part.epoch);
                put_varint(out, part.tick);
                part.part.put(out);
            }
            Message::CellPrepare(prepare) => {
                out.push(CELL_PREPARE);
                prepare.put(out);
            }
            Message::CellActivate(activate) => {
                out.push(CELL_ACTIVATE);
                activate.put(out);
            }
            Message::CellLoaded(loaded) => {
                out.push(CELL_LOADED);
                loaded.put(out);
            }
            Message::CellDeactivate(deactivate) => {
                out.push(CELL_DEACTIVATE);
                deactivate.put(out);
            }
            Message::CellAction(action) => {
                out.push(CELL_ACTION);
                action.put(out);
            }
            Message::CellNotice(notice) => {
                out.push(CELL_NOTICE);
                notice.put(out);
            }
            Message::SeatContacts(contacts) => {
                out.push(SEAT_CONTACTS);
                contacts.put(out);
            }
            Message::SeatPlace(place) => {
                out.push(SEAT_PLACE);
                super::places::put(place, out);
            }
            Message::SeatPorts(crafts) => {
                out.push(SEAT_PORTS);
                super::ports::put(crafts, out);
            }
        }
    }

    /// The message's bytes.
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut out = Vec::new();
        self.encode(&mut out);
        out
    }

    /// Reads a message; the bytes must hold exactly one.
    pub fn decode(bytes: &[u8]) -> Result<Message<'_>, WireError> {
        let mut input = Reader::new(bytes);
        let message = match input.u8("message")? {
            WELCOME => Message::Welcome(Welcome {
                seat: Seat(input.u8("seat")?),
                seats: input.u8("seats")?,
                hz: input.varint32("hz")?,
                every: input.u8("every")?,
                tick: input.varint("tick")?,
                epoch: input.u16("epoch")?,
                token: input.u64("token")?,
                stances: input.flag("stances")?,
                collision: input.u8("collision")?,
                allow_client_mods: input.flag("allow client mods")?,
                ja_assets: input.flag("ja assets")?,
                host_target: wire::PeerTarget {
                    os: input.u8("host target os")?,
                    arch: input.u8("host target arch")?,
                },
            }),
            LEVEL => match input.u8("level kind")? {
                0 => Message::Level(LevelRequest::Stage(LevelId {
                    name: input.text("level")?,
                    digest: input.array("digest")?,
                })),
                1 => Message::Level(LevelRequest::Module(announcement(input.rest())?)),
                got => {
                    return Err(WireError::Kind {
                        what: "level kind",
                        got,
                    });
                }
            },
            SNAPSHOT => Message::Snapshot(input.rest()),
            INSTALLING => Message::Installing {
                request: InstallRequest::read(&mut input)?,
                payload: input.rest(),
            },
            INSTALLED => Message::Installed {
                epoch: input.u16("epoch")?,
                keyframe: input.flag("keyframe")?,
                announcement: announcement(input.rest())?,
            },
            RESUME => Message::Resume {
                tick: input.varint("tick")?,
            },

            LOADED => Message::Loaded {
                epoch: input.u16("epoch")?,
                tick: input.varint("tick")?,
                check: Check(input.array("check")?),
            },
            RESYNC => Message::Resync,
            ACTION => Message::Action(
                sim::action::Action::from_bytes(input.rest())
                    .map_err(|_| WireError::Invalid { what: "action" })?,
            ),
            NOTICE => Message::Notice(input.text("notice")?),
            TOLD => Message::Told(
                sim::notice::Notice::from_bytes(input.rest())
                    .map_err(|_| WireError::Invalid { what: "notice" })?,
            ),
            SCREEN => Message::Screen(
                sim::notice::Screen::from_bytes(input.rest())
                    .map_err(|_| WireError::Invalid { what: "screen" })?,
            ),
            SOUND => Message::Sound(
                sim::notice::Sound::from_bytes(input.rest())
                    .map_err(|_| WireError::Invalid { what: "sound" })?,
            ),
            EXPLOSION => Message::Explosion(
                sim::notice::Explosion::from_bytes(input.rest())
                    .map_err(|_| WireError::Invalid { what: "explosion" })?,
            ),
            SAVE_COPY => {
                let copy = input.varint32("copy")?;
                let Part { part, parts, bytes } = Part::read(&mut input, "save part")?;
                Message::SaveCopy(SavePart {
                    copy,
                    part,
                    parts,
                    bytes,
                })
            }
            HOLD => Message::Hold {
                payload: input.rest(),
            },
            LOBBY => Message::Lobby {
                slot: input.u8("slot")?,
                lobby: Box::new(super::lobby::read_lobby(&mut input)?),
            },
            CHOOSE => Message::Choose {
                pick: match input.u8("pick")? {
                    0 => ::session::lobby::Pick::Hero,
                    1 => ::session::lobby::Pick::Companion(input.u8("npc")?),
                    _ => return Err(WireError::Invalid { what: "pick" }),
                },
                swap: input.u8("swap")? != 0,
            },
            READY => Message::Ready(input.u8("ready")? != 0),
            START => Message::Start,
            CLOSED => Message::Closed(input.text("reason")?),
            MOD_NOTICES => {
                let tick = input.varint("mod notices tick")?;
                let epoch = input.u16("mod notices epoch")?;
                let count = input.count("mod notices", MAX_MOD_NOTICES_PER_BATCH)?;
                let mut notices = Vec::with_capacity(count);
                for _ in 0..count {
                    let mod_index = input.u16("mod notice mod_index")?;
                    let tag = input.u16("mod notice tag")?;
                    let len = input.count("mod notice payload", MAX_MOD_NOTICE_PAYLOAD)?;
                    let payload = input.take(len, "mod notice payload")?.to_vec();
                    notices.push(sim::notice::ModNotice {
                        mod_index,
                        tag,
                        payload,
                    });
                }
                Message::ModNotices {
                    tick,
                    epoch,
                    notices,
                }
            }
            CLIENT_MODS => {
                let count = input.count("client mods", wire::MAX_CLIENT_MODS)?;
                let mut mods = Vec::with_capacity(count);
                for _ in 0..count {
                    mods.push(input.text("client mod")?);
                }
                Message::ClientMods(mods)
            }
            CELL_SNAPSHOT => Message::CellSnapshot(CellPart {
                cell: input.varint32("cell")?,
                epoch: input.u16("epoch")?,
                tick: input.varint("tick")?,
                part: Part::read(&mut input, "snapshot part")?,
            }),
            CELL_PREPARE => Message::CellPrepare(CellPrepare::read(&mut input)?),
            CELL_ACTIVATE => Message::CellActivate(Box::new(CellActivate::read(&mut input)?)),
            CELL_LOADED => Message::CellLoaded(CellLoaded::read(&mut input)?),
            CELL_DEACTIVATE => Message::CellDeactivate(CellDeactivate::read(&mut input)?),
            CELL_ACTION => Message::CellAction(CellAction::read(&mut input)?),
            CELL_NOTICE => Message::CellNotice(CellNotice::read(&mut input)?),
            SEAT_CONTACTS => Message::SeatContacts(SeatContacts::read(&mut input)?),
            SEAT_PLACE => Message::SeatPlace(super::places::read(&mut input)?),
            SEAT_PORTS => Message::SeatPorts(super::ports::read(&mut input)?),
            got => {
                return Err(WireError::Kind {
                    what: "message",
                    got,
                });
            }
        };
        input.finish()?;
        Ok(message)
    }
}

/// Whether a message of this type can be inside message 32 (`CellNotice`).
pub(super) fn can_be_of_a_cell(kind: u8) -> bool {
    matches!(
        kind,
        SCREEN | SOUND | EXPLOSION | MOD_NOTICES | SEAT_CONTACTS | SEAT_PLACE | SEAT_PORTS
    )
}

pub(super) fn announcement(bytes: &[u8]) -> Result<Announcement, WireError> {
    Announcement::decode(bytes).map_err(|_| WireError::Invalid {
        what: "announcement",
    })
}

// ---------------------------------------------------------------------------
// Commands.

const PITCH: u16 = 1;
const YAW: u16 = 1 << 1;
const ROLL: u16 = 1 << 2;
const FORWARD: u16 = 1 << 3;
const RIGHT: u16 = 1 << 4;
const UP: u16 = 1 << 5;
const BUTTONS: u16 = 1 << 6;
const SELECT: u16 = 1 << 7;
const AIM: u16 = 1 << 8;
const HOLDS: u16 = 1 << 9;
const EXTRA: u16 = 1 << 10;
const VEHICLE: u16 = 1 << 11;
const ALL: u16 = (VEHICLE << 1) - 1;

/// Appends `command` coded against `before`: a varint mask of the fields
/// that changed (one byte while only the first seven do), then each.
/// Every field is named (no `..`), here and in `read_command`: a field
/// added to `Command` does not compile until both code it.
pub fn put_command(out: &mut Vec<u8>, before: &Command, command: &Command) {
    let Command {
        angles,
        forward,
        right,
        up,
        buttons,
        weapon,
        force,
        reply,
        aim,
        holds,
        extra,
        vehicle_axes,
    } = *command;
    let mut body = Vec::new();
    let mut mask = 0;
    for (axis, bit) in [PITCH, YAW, ROLL].into_iter().enumerate() {
        if angles[axis] != before.angles[axis] {
            mask |= bit;
            let change = angles[axis].wrapping_sub(before.angles[axis]);
            put_zigzag(&mut body, i64::from(change));
        }
    }
    for (value, was, bit) in [
        (forward, before.forward, FORWARD),
        (right, before.right, RIGHT),
        (up, before.up, UP),
    ] {
        if value != was {
            mask |= bit;
            body.push(value as u8);
        }
    }
    if buttons != before.buttons {
        mask |= BUTTONS;
        put_u16(&mut body, buttons);
    }
    if (weapon, force, reply) != selected(before) {
        mask |= SELECT;
        body.push(weapon);
        put_u16(&mut body, force);
        body.push(reply);
    }
    if aim != before.aim {
        mask |= AIM;
        body.extend(aim.map(|step| step as u8));
    }
    if holds != before.holds {
        mask |= HOLDS;
        put_u16(&mut body, holds);
    }
    if extra != before.extra {
        mask |= EXTRA;
        put_varint(&mut body, extra);
    }
    if vehicle_axes != before.vehicle_axes {
        mask |= VEHICLE;
        put_varint(&mut body, u64::from(vehicle_axes.0));
    }
    put_varint(out, u64::from(mask));
    out.extend(body);
}

/// The selections a command carries, sent together.
fn selected(command: &Command) -> (u8, u16, u8) {
    (command.weapon, command.force, command.reply)
}

/// Reads a command coded against `before`. A field the mask names must
/// differ from `before`'s (one command has one encoding).
pub fn read_command(input: &mut Reader<'_>, before: &Command) -> Result<Command, WireError> {
    let mask = u16::try_from(input.varint("command mask")?)
        .ok()
        .filter(|mask| mask & !ALL == 0)
        .ok_or(WireError::Invalid {
            what: "command mask",
        })?;
    let mut angles = before.angles;
    for (axis, bit) in [PITCH, YAW, ROLL].into_iter().enumerate() {
        if mask & bit != 0 {
            let change = i16::try_from(input.zigzag("angle")?)
                .map_err(|_| WireError::Invalid { what: "angle" })?;
            if change == 0 {
                return Err(WireError::Invalid { what: "angle" });
            }
            angles[axis] = before.angles[axis].wrapping_add(change);
        }
    }
    let mut axes = [before.forward, before.right, before.up];
    for (field, bit) in axes.iter_mut().zip([FORWARD, RIGHT, UP]) {
        if mask & bit != 0 {
            let value = input.u8("axis")? as i8;
            if value == *field {
                return Err(WireError::Invalid { what: "axis" });
            }
            *field = value;
        }
    }
    let mut buttons = before.buttons;
    if mask & BUTTONS != 0 {
        buttons = input.u16("buttons")?;
        if buttons == before.buttons {
            return Err(WireError::Invalid { what: "buttons" });
        }
    }
    let (mut weapon, mut force, mut reply) = selected(before);
    if mask & SELECT != 0 {
        weapon = input.u8("weapon")?;
        force = input.u16("force")?;
        reply = input.u8("reply")?;
        if (weapon, force, reply) == selected(before) {
            return Err(WireError::Invalid { what: "selection" });
        }
    }
    let mut aim = before.aim;
    if mask & AIM != 0 {
        for step in &mut aim {
            *step = input.u8("aim")? as i8;
        }
        if aim == before.aim {
            return Err(WireError::Invalid { what: "aim" });
        }
    }
    let mut holds = before.holds;
    if mask & HOLDS != 0 {
        holds = input.u16("holds")?;
        if holds == before.holds {
            return Err(WireError::Invalid { what: "holds" });
        }
    }
    let mut extra = before.extra;
    if mask & EXTRA != 0 {
        extra = input.varint("extra")?;
        if extra == before.extra {
            return Err(WireError::Invalid { what: "extra" });
        }
    }
    let mut vehicle_axes = before.vehicle_axes;
    if mask & VEHICLE != 0 {
        vehicle_axes = VehicleAxes(input.varint32("vehicle axes")?);
        if vehicle_axes == before.vehicle_axes {
            return Err(WireError::Invalid {
                what: "vehicle axes",
            });
        }
    }
    let [forward, right, up] = axes;
    Ok(Command {
        angles,
        forward,
        right,
        up,
        buttons,
        weapon,
        force,
        reply,
        aim,
        holds,
        extra,
        vehicle_axes,
    })
}

/// A player's commands by tick, each with its view lag (how far behind the
/// tick its player saw the world when it was made, ms: C18's view stamp,
/// which the authority rewinds shots by).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CommandRun {
    /// The tick of the last command.
    pub newest: u64,
    count: usize,
    list: [Command; MAX_COMMANDS],
    lags: [u16; MAX_COMMANDS],
}

impl Default for CommandRun {
    fn default() -> CommandRun {
        CommandRun {
            newest: 0,
            count: 0,
            list: [Command::default(); MAX_COMMANDS],
            lags: [0; MAX_COMMANDS],
        }
    }
}

impl CommandRun {
    /// Adds the command of the tick after the last one (the first may be
    /// any tick) with its view lag (ms); false when full.
    pub fn push(&mut self, tick: u64, command: Command, lag: u16) -> bool {
        if self.count == MAX_COMMANDS
            || (self.count > 0 && Some(tick) != self.newest.checked_add(1))
        {
            return false;
        }
        self.list[self.count] = command;
        self.lags[self.count] = lag;
        self.count += 1;
        self.newest = tick;
        true
    }

    /// The commands, oldest first, with their ticks and view lags. No tick
    /// is past `newest`, so no tick overflows, whatever a frame said.
    pub fn iter(&self) -> impl Iterator<Item = (u64, &Command, u16)> {
        let first = self
            .newest
            .saturating_sub((self.count as u64).saturating_sub(1));
        self.list[..self.count]
            .iter()
            .zip(&self.lags[..self.count])
            .enumerate()
            .map(move |(index, (command, lag))| (first + index as u64, command, *lag))
    }

    pub fn len(&self) -> usize {
        self.count
    }

    pub fn is_empty(&self) -> bool {
        self.count == 0
    }

    /// Appends the newest tick and all commands but the `skip` oldest.
    pub(super) fn put(&self, skip: usize, out: &mut Vec<u8>) {
        put_varint(out, self.newest);
        out.push(self.count.saturating_sub(skip) as u8);
        let (mut before, mut lag) = (Command::default(), 0i64);
        let commands = self.list[..self.count].iter().zip(&self.lags);
        for (command, &next) in commands.skip(skip) {
            put_command(out, &before, command);
            put_zigzag(out, i64::from(next) - lag);
            (before, lag) = (*command, i64::from(next));
        }
    }

    pub(super) fn read(input: &mut Reader<'_>) -> Result<CommandRun, WireError> {
        let newest = input.varint("newest")?;
        let count = usize::from(input.u8("count")?);
        if count > MAX_COMMANDS {
            return Err(WireError::Limit {
                what: "commands",
                len: count,
                max: MAX_COMMANDS,
            });
        }
        // No tick is u64::MAX: the tick after the newest is always one.
        if (count as u64).saturating_sub(1) > newest || newest == u64::MAX {
            return Err(WireError::Invalid {
                what: "command ticks",
            });
        }
        let mut run = CommandRun::default();
        let (mut before, mut lag) = (Command::default(), 0i64);
        for index in 0..count {
            let command = read_command(input, &before)?;
            lag = lag
                .checked_add(input.zigzag("view lag")?)
                .filter(|lag| (0..=i64::from(u16::MAX)).contains(lag))
                .ok_or(WireError::Invalid { what: "view lag" })?;
            run.list[index] = command;
            run.lags[index] = lag as u16;
            before = command;
        }
        run.count = count;
        run.newest = newest;
        Ok(run)
    }
}

/// A client's commands frame: its commands, and what the client confirms.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Commands {
    /// The install epoch the commands are for.
    pub epoch: u16,
    /// The newest snapshot the client rebuilt and verified.
    pub confirmed: Option<u64>,
    /// Bit `i` set when the client also holds `confirmed - (i + 1)`.
    pub confirmed_mask: u8,
    run: CommandRun,
}

impl Deref for Commands {
    type Target = CommandRun;

    fn deref(&self) -> &CommandRun {
        &self.run
    }
}

impl DerefMut for Commands {
    fn deref_mut(&mut self) -> &mut CommandRun {
        &mut self.run
    }
}

impl Commands {
    /// A frame with no commands yet.
    pub fn new(epoch: u16, confirmed: Option<u64>) -> Commands {
        Commands {
            epoch,
            confirmed,
            confirmed_mask: 0,
            run: CommandRun::default(),
        }
    }

    /// Appends the frame's payload.
    pub fn encode(&self, out: &mut Vec<u8>) {
        put_u16(out, self.epoch);
        put_varint(out, self.confirmed.map_or(0, |tick| tick + 1));
        out.push(self.confirmed_mask);
        self.run.put(0, out);
    }

    /// Reads a frame's payload.
    pub fn decode(payload: &[u8]) -> Result<Commands, WireError> {
        let mut input = Reader::new(payload);
        let epoch = input.u16("epoch")?;
        let confirmed = input.varint("confirmed")?.checked_sub(1);
        let confirmed_mask = input.u8("confirmed mask")?;
        if confirmed.is_none() && confirmed_mask != 0 {
            return Err(WireError::Invalid {
                what: "confirmed mask",
            });
        }
        let commands = Commands {
            epoch,
            confirmed,
            confirmed_mask,
            run: CommandRun::read(&mut input)?,
        };
        input.finish()?;
        Ok(commands)
    }
}

// ---------------------------------------------------------------------------
// The clock report.

/// The host's report of how a client's commands arrive (design section
/// 7): the command that came with the least slack since the last report
/// (a frame makes several commands at once, so the oldest of them is the
/// one to keep in time), and what went wrong since.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ClockReport {
    /// A command's tick and how long before its step it arrived (µs;
    /// negative is late).
    pub least: Option<(u64, i64)>,
    /// Commands that came after their tick was stepped.
    pub late: u32,
    /// Ticks stepped with a substitute for the seat's command.
    pub substituted: u32,
    /// The newest tick missed (late or substituted).
    pub miss: Option<u64>,
}

impl ClockReport {
    /// A command's slack, kept if it is the least since the last report.
    pub fn take(&mut self, tick: u64, slack_us: i64) {
        if self.least.is_none_or(|(_, least)| slack_us < least) {
            self.least = Some((tick, slack_us));
        }
    }

    /// Appends the frame's payload.
    pub fn encode(&self, out: &mut Vec<u8>) {
        match self.least {
            Some((tick, slack)) => {
                put_varint(out, tick + 1);
                put_zigzag(out, slack);
            }
            None => put_varint(out, 0),
        }
        put_varint(out, u64::from(self.late));
        put_varint(out, u64::from(self.substituted));
        put_varint(out, self.miss.map_or(0, |tick| tick + 1));
    }

    /// Reads a frame's payload.
    pub fn decode(payload: &[u8]) -> Result<ClockReport, WireError> {
        let mut input = Reader::new(payload);
        let least = match input.varint("least")?.checked_sub(1) {
            Some(tick) => Some((tick, input.zigzag("slack")?)),
            None => None,
        };
        let count = |input: &mut Reader<'_>, what| {
            u32::try_from(input.varint(what)?).map_err(|_| WireError::Invalid { what })
        };
        let report = ClockReport {
            least,
            late: count(&mut input, "late")?,
            substituted: count(&mut input, "substituted")?,
            miss: input.varint("miss")?.checked_sub(1),
        };
        input.finish()?;
        Ok(report)
    }
}

// ---------------------------------------------------------------------------
// Snapshot payloads and fragments.

/// A snapshot payload, read up to its seat commands (which need the
/// baseline's to decode: `read_seats`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Payload<'a> {
    /// Microseconds from the tick's step to the send. Only an unreliable
    /// payload's is read.
    pub since_us: u64,
    /// The host's snapshot interval for this client, in ticks. Only an
    /// unreliable payload's is read.
    pub every: u8,
    /// Which snapshot this is, and what its delta is made against.
    pub header: FrameHeader,
    /// How `packed` is coded.
    pub form: Form,
    /// The packed delta (`codec::pack`).
    pub packed: &'a [u8],
    seats: &'a [u8],
}

impl<'a> Payload<'a> {
    /// Reads a classic payload.
    pub fn read(bytes: &'a [u8]) -> Result<Payload<'a>, WireError> {
        let mut input = Reader::new(bytes);
        let since_us = input.varint("since")?;
        let every = input.u8("every")?;
        let len = input.count("frame", wire::MAX_MESSAGE)?;
        let frame = input.take(len, "frame")?;
        let (header, packed) =
            FrameHeader::read(frame).map_err(|_| WireError::Invalid { what: "frame" })?;
        Ok(Payload {
            since_us,
            every,
            header,
            form: Form::Classic,
            packed,
            seats: input.rest(),
        })
    }

    /// Reads the joined bytes of the snapshot of `tick` that came in parts
    /// (`parts`).
    pub fn read_cell(epoch: u16, tick: u64, bytes: &'a [u8]) -> Result<Payload<'a>, WireError> {
        let mut input = Reader::new(bytes);
        let baseline = match input.varint("baseline")? {
            0 => None,
            back => Some(
                tick.checked_sub(back)
                    .ok_or(WireError::Invalid { what: "baseline" })?,
            ),
        };
        let check = Check(input.array("check")?);
        let len = input.count("exact", MAX_PARTS * PART)?;
        Ok(Payload {
            since_us: 0,
            every: 1,
            header: FrameHeader {
                epoch,
                tick,
                baseline,
                check,
            },
            form: Form::Cell,
            packed: input.take(len, "exact")?,
            seats: input.rest(),
        })
    }

    /// The seat commands, coded against `base` (the baseline's; empty for
    /// a keyframe).
    pub fn read_seats(&self, base: &TickInput) -> Result<TickInput, WireError> {
        self.read_all(base).map(|(commands, ..)| commands)
    }

    /// The seat commands, and the places of the rows that wait
    /// (`codec::CellState::waiting`). A classic payload does not say which
    /// rows wait.
    pub fn read_behind(&self, base: &TickInput) -> Result<(TickInput, Vec<u32>), WireError> {
        (self.read_all(base)).map(|(commands, waiting, _)| (commands, waiting))
    }

    /// `read_behind`, and the places of the crafts that the player only sees, which `drawn::read`
    /// reads.
    pub fn read_all(&self, base: &TickInput) -> Result<(TickInput, Vec<u32>, &'a [u8]), WireError> {
        let mut input = Reader::new(self.seats);
        let count = input.count("seats", usize::from(MAX_SEATS))?;
        let mut commands = TickInput::default();
        let mut last = None;
        for _ in 0..count {
            let seat = input.u8("seat")?;
            if last.is_some_and(|last| seat <= last) || seat >= MAX_SEATS {
                return Err(WireError::Invalid { what: "seat" });
            }
            last = Some(seat);
            let before = base.get(Seat(seat)).copied().unwrap_or(Command::default());
            commands.insert(Seat(seat), read_command(&mut input, &before)?);
        }
        let mut waiting = Vec::new();
        let mut drawn = &[][..];
        if self.form == Form::Cell {
            waiting = read_waiting(&mut input)?;
            let mut section = |what| {
                let len = input.count(what, MAX_PARTS * PART)?;
                input.take(len, what)
            };
            drawn = section("view only")?;
            // What only the player knows. A later host may send some, which this
            // build does not read.
            section("private")?;
        }
        input.finish()?;
        Ok((commands, waiting, drawn))
    }
}

/// Reads the places that `put_cell_seats` wrote. They rise by themselves,
/// and each needs at least one byte.
fn read_waiting(input: &mut Reader<'_>) -> Result<Vec<u32>, WireError> {
    let wrong = WireError::Invalid {
        what: "waiting rows",
    };
    let count = input.count("waiting rows", MAX_ENTITIES)?;
    if count > input.remaining() {
        return Err(wrong);
    }
    let mut next = 0u32;
    (0..count)
        .map(|_| {
            let at = (next.checked_add(input.varint32("waiting row")?))
                .filter(|at| (*at as usize) < MAX_ENTITIES)
                .ok_or(wrong.clone())?;
            next = at + 1;
            Ok(at)
        })
        .collect()
}

/// The payload of `Message::Hold` in a session with several active cells: only
/// the tick after which the host holds its world. The last state of every cell
/// that the client has goes before it in message 29, as a difference or as a
/// keyframe.
pub fn cells_hold(tick: u64) -> Vec<u8> {
    let mut out = Vec::new();
    put_varint(&mut out, tick);
    out
}

/// Reads what `cells_hold` wrote. Only a client in the cell form calls this. It
/// refuses the payload of a classic hold, and `Payload::read`, which a classic
/// client calls, refuses this one.
pub fn read_cells_hold(payload: &[u8]) -> Result<u64, WireError> {
    let mut input = Reader::new(payload);
    let tick = input.varint("tick")?;
    input.finish()?;
    Ok(tick)
}

/// Appends a payload's frame and seat commands (all but the send stamp,
/// which `put_payload_head` writes first).
pub fn put_payload_body(out: &mut Vec<u8>, frame: &[u8], commands: &TickInput, base: &TickInput) {
    put_payload_body_for(out, frame, commands, base, None);
}

/// Like `put_payload_body`, writing only `only_seat`'s command when given
/// (used for `seats > 4` so each client receives only its own echo).
pub fn put_payload_body_for(
    out: &mut Vec<u8>,
    frame: &[u8],
    commands: &TickInput,
    base: &TickInput,
    only_seat: Option<Seat>,
) {
    put_varint(out, frame.len() as u64);
    out.extend_from_slice(frame);
    put_seats(out, commands, base, only_seat);
}

/// Appends what follows the cell form of a snapshot (`parts`): the seat
/// commands, the places of the rows that wait (`codec::CellState::waiting`),
/// the crafts that the player only sees (`drawn::Chosen::places`), and a section
/// that is always empty yet. The place of a row is written as its
/// distance from the row after the last one, so it needs one byte unless more
/// than 127 rows are between them.
pub fn put_cell_seats(
    out: &mut Vec<u8>,
    commands: &TickInput,
    base: &TickInput,
    only_seat: Option<Seat>,
    waiting: impl ExactSizeIterator<Item = u32>,
    drawn: &[u8],
) {
    put_seats(out, commands, base, only_seat);
    put_varint(out, waiting.len() as u64);
    let mut next = 0;
    for at in waiting {
        put_varint(out, u64::from(at - next));
        next = at + 1;
    }
    put_varint(out, drawn.len() as u64);
    out.extend_from_slice(drawn);
    out.push(0);
}

fn put_seats(out: &mut Vec<u8>, commands: &TickInput, base: &TickInput, only_seat: Option<Seat>) {
    if let Some(seat) = only_seat {
        if let Some(command) = commands.get(seat) {
            put_varint(out, 1);
            out.push(seat.0);
            let before = base.get(seat).copied().unwrap_or(Command::default());
            put_command(out, &before, command);
        } else {
            put_varint(out, 0);
        }
        return;
    }
    put_varint(out, commands.len() as u64);
    for (seat, command) in commands.iter() {
        out.push(seat.0);
        let before = base.get(seat).copied().unwrap_or(Command::default());
        put_command(out, &before, command);
    }
}

/// Appends a payload's send stamp and interval.
pub fn put_payload_head(out: &mut Vec<u8>, since_us: u64, every: u8) {
    put_varint(out, since_us);
    out.push(every);
}

/// One fragment of a snapshot payload.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Fragment<'a> {
    pub tick: u64,
    pub index: usize,
    pub count: usize,
    pub bytes: &'a [u8],
}

impl<'a> Fragment<'a> {
    /// Appends the fragment as a frame payload.
    pub fn encode(&self, out: &mut Vec<u8>) {
        put_varint(out, self.tick);
        out.push(((self.index << 4) | (self.count - 1)) as u8);
        out.extend_from_slice(self.bytes);
    }

    /// Reads a fragment.
    pub fn decode(payload: &'a [u8]) -> Result<Fragment<'a>, WireError> {
        let mut input = Reader::new(payload);
        let tick = input.varint("tick")?;
        let byte = usize::from(input.u8("fragment")?);
        let (index, count) = (byte >> 4, (byte & 0x0f) + 1);
        if index >= count {
            return Err(WireError::Invalid { what: "fragment" });
        }
        let bytes = input.rest();
        if bytes.is_empty()
            || bytes.len() > FRAGMENT
            || (index + 1 < count && bytes.len() != FRAGMENT)
        {
            return Err(WireError::Invalid {
                what: "fragment length",
            });
        }
        Ok(Fragment {
            tick,
            index,
            count,
            bytes,
        })
    }
}
