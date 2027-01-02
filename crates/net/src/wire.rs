//! The bytes on the wire: varints, the connection-less handshake packets,
//! the session packet header and its frames.
//!
//! Every decoder takes `&[u8]` and returns a `Result`; lengths are checked
//! before they are used, a count read from the wire never reserves memory
//! before the bytes it promises are known to be there, and every limit
//! below is enforced on decode. So no received byte can panic the process
//! or make it allocate more than the datagram it came in (`MAX_DATAGRAM`).
//!
//! Two classes of datagram share a port, told apart by their first bytes
//! (`classify`):
//! - **handshake** packets start with the magic `KJKN`, a `u16` protocol
//!   version and a type byte. The prefix up to the client's nonce (magic,
//!   version, type, nonce: 15 bytes) is frozen for every protocol version,
//!   so a host can answer a client of another version with a typed
//!   refusal it can match to its attempt. `Hello` and `Connect` must be
//!   exactly `MAX_DATAGRAM` long (padded with zeros), so no reply is ever
//!   larger than the request that caused it;
//! - **session** packets start with the kind byte: the high nibble is the
//!   protocol generation, the low nibble the packet type: `PACKET_DATA`
//!   (frames and acks) or `PACKET_FIRST` (frames from a peer that has
//!   received nothing yet, so its ack fields are zero and mean nothing).
//!   Generation 4 would read as the magic's `K` (0x4B) and is never used.
//!
//! A session packet is the 23-byte `Header` followed by frames, each a
//! type byte, a varint length and that many bytes of payload, until the
//! end of the datagram. A frame of a type this build does not know is
//! skipped by its length, so a newer peer can add frames.
//!
//! All integers are little-endian.

use crate::MAX_DATAGRAM;
use std::fmt;
use std::net::{IpAddr, SocketAddr};

/// The first four bytes of every handshake packet.
pub const MAGIC: [u8; 4] = *b"KJKN";
/// The handshake's protocol version; a host refuses any other
/// (`Refusal::Protocol`). 3: commands carry the crosshair line
/// (`Command::aim`), their mask a varint. 4: and the duel modes' held
/// bits (`Command::holds`). 5: a seat may pick a stance set
/// (`Action::PickStance`), a refusal may name stance sets, and the welcome
/// says whether the host plays stance sets (`Welcome::stances`). 6: the
/// welcome names the host's collision (`Welcome::collision`). 7: a
/// command's selected power is two bytes (`Command::force`), the duel rule
/// set is kjk's own Advanced rules, and a saber in a snapshot keeps one bar
/// of block points and no mishap count. 8: a host may open a co-op lobby
/// before its world, with the messages `Lobby`, `Choose`, `Ready`, `Start`
/// and `Closed`. 9: a player may choose the story's character in the lobby
/// (`Choose` names a pick). 10: the lobby says whether chosen replies are
/// shown (`Lobby::show_replies`). A seat may say whether it joins nearby
/// conversations and whether a screen is open (`Action::JoinTalks`,
/// `Action::Screen`). A seat other than the first may take over a companion
/// that nobody plays (`Action::Play`, wire tag 69). 11: the party
/// selection screen's table carries each companion's alignment
/// (`Roster::good_evil`). 12: a seat may give the Debug Mode character
/// page's orders (`ArenaOrder::Rebuild` to `ArenaOrder::Restore`), and a
/// host may open that page for a seat (`Screen::DebugTerminal`). 13: save
/// copies use 16 KiB parts, transport hardens 64-bit acks/MTU, frames use
/// LZ4 hot/cold encoding, and seats send conversation picks reliably as
/// `Action::DialogPick` (wire tag 74). 14: a seat may send console cheat
/// orders (`Action::Cheat`, wire tag 75), and the lobby says who may cheat
/// (`Lobby::cheats`). 15: reserved for pull request 883 (Multi-PC co-op).
/// 16: Phase 2B mod input bits (`Command::extra`), mod actions
/// (`Action::Mod`, tag 81), and synced mod component snapshot parts.
/// 17: Phase 3 client-only mod digest and count in `Credentials`, duel policy
/// in `Welcome::allow_client_mods`, `Refusal::ClientMods` (code 15), batched
/// reliable `Message::ModNotices` (tag 24), and post-join reliable
/// `Message::ClientMods` (tag 25) for lobby display names.
/// 18: Phase 4 PR 4.2 per-entity `EntityPart::mods` (`OP_MOD_XOR = 6`,
/// `OP_NEW_MOD = 7`) and compact `Parts::mod_components` section header+digest
/// table so crowded modded worlds fit inside single-MTU interest-culled frames.
/// 19: Phase 4 PR 4.7 splits `rules_edition: u64` and `sync_capable: bool` out
/// of `Credentials::build` (keeping `build` pure `KJK_GIT_SHA`), adds
/// `Refusal::RulesEdition` (code 16) and `Refusal::SyncUnavailable` (code 17),
/// and introduces lobby/idle-only `.kjkmod` co-op sync (`net::mod_sync`).
/// 20: `Command::holds` widens from `u8` to `u16` to carry view-state flags
/// (`KEEP_OUT`, `LOWERED`, `EYES`) in bits 8..10.
/// 21: built-in combat modes list (`Credentials::combat_modes`) and
/// `Refusal::CombatModes` (code 18).
/// 22: optional Jedi Academy session policy (`Welcome::ja_assets`,
/// `Lobby::ja_assets`, and per-slot `Slot::has_ja`).
/// 23: peer platform target (`PeerTarget`) in `Credentials::target` and
/// `Welcome::host_target` for cross-platform refusal diagnostics.
/// 24: a snapshot of more than 16 KiB, and a difference of more than 16
/// fragments, goes in parts (`Message::CellSnapshot`, tag 29).
/// `Message::Installed` says whether the host sends the keyframe of the
/// install's result.
/// 25: the format for a session with several active cells: the frames
/// `frame::CELLS` and `frame::CELL_COMMANDS`, and the messages 26 to 28, 30
/// and 31 (`session::cells_msg`). A session with one active cell has the same
/// bytes as before.
/// 26: the axes of a pilot (`Command::vehicle_axes`, bit 11 of a command's
/// mask), entering a seat of a vehicle (`Action::EnterSeat`, tag 90), a trip to
/// a place of the records (`Action::TravelTo`, tag 91), a guest's own
/// character (`Action::MakeCharacter`, tag 92), an order for a squad of ships
/// (`Action::OrderWing`, tag 93), one for the helm of a ship
/// (`Action::OrderHelm`, tag 94), one for where it travels
/// (`Action::OrderTravel`, tag 95), the wish of a player to skip time
/// (`Action::SkipTime`, tag 97), what a player does on a screen of a mod
/// (`Action::UseScreen`, tag 98), and an order for the crew, the squad, the
/// parts or the missiles of a ship (`Action::OrderCraft`, tag 99). A player answers a duel or a war
/// (`Action::AnswerAgreement`, tag 120) and gives one up (`Action::GiveUp`, tag 121).
/// The tags 96 (`Action::AnswerTrade`) and 101 (`Action::Host`) are only for
/// recordings, because no client may send them. The host tells each player what
/// the sensors of that player's craft have found (`Message::SeatContacts`,
/// message 33). It tells the players of a session with several cells where their
/// cell is in the galaxy (`Message::SeatPlace`, message 34), and which crafts are at the ports
/// of a station that lead into it (`Message::SeatPorts`, message 35). A cell can be the room inside of
/// a ship (`CellPlace::Inside`, kind 3). A host sends a player on to another server with
/// `Refusal::Moved` (code 19).
pub const PROTOCOL_VERSION: u16 = 26;
/// The protocol generation in every session packet's kind byte (high
/// nibble). Never 4: see the module docs.
pub const GENERATION: u8 = 1;
/// Session packet type (kind byte's low nibble): frames, with acks.
pub const PACKET_DATA: u8 = 1;
/// Session packet type: frames, from a peer that has received nothing yet
/// (its ack fields are zero and mean nothing).
pub const PACKET_FIRST: u8 = 2;
/// A session packet header: kind 1, session 8, seq 2, ack 2, ack bits 8,
/// ack delay 2.
pub const HEADER_LEN: usize = 23;
/// The frozen handshake prefix: magic 4, version 2, type 1, nonce 8.
pub const HANDSHAKE_PREFIX_LEN: usize = 15;
/// A LEB128 `u64` takes at most ten bytes.
pub const MAX_VARINT_LEN: usize = 10;
/// The longest text on the wire (names, builds, games, groups, reasons),
/// in bytes of UTF-8.
pub const MAX_TEXT: usize = 128;
/// The longest group label encoded in `Refusal::GameData` so worst-case
/// `Deny` fits inside `MAX_DATAGRAM` (1120 B).
pub const MAX_REFUSAL_GROUP_TEXT: usize = 96;
/// The most entries of `Credentials::games`: KOTOR, KOTOR II, Jedi Academy,
/// the stance sets (`STANCE_GAME`), three lists of mods
/// (`GameFingerprint::of_mods`), and the mods for a server (`SERVER_MODS`).
/// A guest that joins with the profile of one game sends that profile's
/// other list and both lists of the other game's profile.
pub const MAX_GAMES: usize = 8;
/// The longest name of an entry of `Credentials::games`, so that all
/// `MAX_GAMES` entries without their groups fit in one datagram.
pub const MAX_GAME_NAME: usize = 32;
/// The most built-in combat modes a `Credentials` or `Refusal::CombatModes` names.
pub const MAX_COMBAT_MODES: usize = 8;
/// The longest built-in combat mode id encoded in `Refusal::CombatModes` so
/// worst-case `Deny` fits inside `MAX_DATAGRAM`.
pub const MAX_COMBAT_MODE_ID: usize = 48;
/// The longest built-in combat mode version encoded in `Refusal::CombatModes`.
pub const MAX_COMBAT_MODE_VERSION: usize = 16;
/// The most client-only mod IDs reported in `Credentials` / `Lobby` / `Refusal`.
pub const MAX_CLIENT_MODS: usize = 16;
/// The most groups per game in a `Credentials`, and in a
/// `Refusal::GameData`.
pub const MAX_GROUPS: usize = 8;
/// The name of the game entry that carries `StanceSets::base_digest` in
/// `Credentials::games`. It has no groups.
pub const STANCE_GAME: &str = "movie-duels-stances";
/// The name of the entry in `Credentials::games` with the mods of a server
/// that often has no files of a game (`kjk-server`). Its digest covers the
/// mods and their order, and it is zero without mods. Each group of the
/// server's entry is a mod with its version. The entry of a guest has no
/// groups.
pub const SERVER_MODS: &str = "server-mods";
/// The most stance sets a `Refusal::Stances` names.
pub const MAX_STANCE_SETS: usize = 32;
/// The longest stance set name a `Refusal::Stances` carries, in bytes.
pub const MAX_STANCE_NAME: usize = 24;
/// Bytes of a handshake cookie (a truncated keyed BLAKE3).
pub const COOKIE_LEN: usize = 16;
/// Bytes of a join password's proof (a truncated keyed BLAKE3).
pub const PROOF_LEN: usize = 16;
/// A reliable message is cut into slices of this many bytes (the last
/// one may be shorter), so a slice and a packet's header always fit one
/// datagram.
pub const SLICE: usize = 1020;
/// The largest reliable message.
pub const MAX_MESSAGE: usize = 4 * 1024 * 1024;
/// The most slices of one message: `MAX_MESSAGE / SLICE`, rounded up.
pub const MAX_PARTS: u32 = MAX_MESSAGE.div_ceil(SLICE) as u32;

/// Frame types of a session packet. The link reads only `RELIABLE`; the
/// others are the session's, carried as opaque latest-wins payloads.
pub mod frame {
    /// A slice of a reliable message (`Slice`).
    pub const RELIABLE: u8 = 1;
    /// Client to host: commands with their ticks (slice 3).
    pub const COMMANDS: u8 = 2;
    /// Host to client: a snapshot delta or one fragment of it (slice 2).
    pub const SNAPSHOT: u8 = 3;
    /// Host to client: the input slack report that steers the clock
    /// (slice 3).
    pub const CLOCK: u8 = 4;
    /// Either side: the session ends, for this reason (a `Refusal`); sent
    /// in three packets of its own, as nothing answers it.
    pub const DISCONNECT: u8 = 5;
    /// Host to client: the state of the universe and the changes of the
    /// player's cells, in a session with several active cells
    /// (`session::cells_msg`).
    pub const CELLS: u8 = 6;
    /// Client to host: commands, and the newest snapshot of each cell, in a
    /// session with several active cells.
    pub const CELL_COMMANDS: u8 = 7;
}

/// Why bytes could not be decoded (or encoded). Received bytes that fail
/// are dropped; nothing here is fatal to the process.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WireError {
    /// Fewer bytes than the field `what` needs.
    Truncated { what: &'static str },
    /// A datagram longer than `MAX_DATAGRAM`.
    Oversized { len: usize },
    /// A handshake packet that must be padded to `MAX_DATAGRAM` is not.
    Unpadded { len: usize },
    /// A varint longer than ten bytes, over 64 bits, or not in its
    /// shortest form (one value has one encoding).
    Varint,
    /// Not a handshake packet (no `KJKN`).
    Magic,
    /// A handshake packet of another protocol version (its frozen prefix
    /// is still readable, `peek_prefix`).
    Version { got: u16 },
    /// An unknown handshake packet type, session packet type or refusal.
    Kind { what: &'static str, got: u8 },
    /// A session packet of another protocol generation.
    Generation { got: u8 },
    /// A count or length over its limit.
    Limit {
        what: &'static str,
        len: usize,
        max: usize,
    },
    /// Text that is not UTF-8.
    Text,
    /// A value that breaks a rule of its field.
    Invalid { what: &'static str },
    /// Bytes left over after a packet that has no room for them.
    Trailing { len: usize },
}

impl fmt::Display for WireError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            WireError::Truncated { what } => write!(f, "truncated at {what}"),
            WireError::Oversized { len } => {
                write!(f, "{len} bytes, over the {MAX_DATAGRAM}-byte datagram")
            }
            WireError::Unpadded { len } => {
                write!(f, "{len} bytes, not padded to {MAX_DATAGRAM}")
            }
            WireError::Varint => write!(f, "malformed varint"),
            WireError::Magic => write!(f, "not a handshake packet"),
            WireError::Version { got } => {
                write!(
                    f,
                    "protocol version {got}, this build speaks {PROTOCOL_VERSION}"
                )
            }
            WireError::Kind { what, got } => write!(f, "unknown {what} {got}"),
            WireError::Generation { got } => {
                write!(
                    f,
                    "protocol generation {got}, this build speaks {GENERATION}"
                )
            }
            WireError::Limit { what, len, max } => write!(f, "{what}: {len}, over {max}"),
            WireError::Text => write!(f, "text is not UTF-8"),
            WireError::Invalid { what } => write!(f, "invalid {what}"),
            WireError::Trailing { len } => write!(f, "{len} trailing bytes"),
        }
    }
}

impl std::error::Error for WireError {}

// ---------------------------------------------------------------------------
// Reading and writing primitives.

/// A cursor over received bytes. Every read checks the length first.
#[derive(Debug, Clone)]
pub struct Reader<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl<'a> Reader<'a> {
    /// A reader at the start of `bytes`.
    pub fn new(bytes: &'a [u8]) -> Reader<'a> {
        Reader { bytes, at: 0 }
    }

    /// Bytes not read yet.
    pub fn remaining(&self) -> usize {
        self.bytes.len() - self.at
    }

    /// The next `n` bytes.
    pub fn take(&mut self, n: usize, what: &'static str) -> Result<&'a [u8], WireError> {
        if self.remaining() < n {
            return Err(WireError::Truncated { what });
        }
        let taken = &self.bytes[self.at..self.at + n];
        self.at += n;
        Ok(taken)
    }

    /// Everything not read yet.
    pub fn rest(&mut self) -> &'a [u8] {
        let rest = &self.bytes[self.at..];
        self.at = self.bytes.len();
        rest
    }

    /// The next `N` bytes as an array.
    pub fn array<const N: usize>(&mut self, what: &'static str) -> Result<[u8; N], WireError> {
        let mut out = [0; N];
        out.copy_from_slice(self.take(N, what)?);
        Ok(out)
    }

    /// `what` names the field in an error, here and below.
    pub fn u8(&mut self, what: &'static str) -> Result<u8, WireError> {
        Ok(self.take(1, what)?[0])
    }

    /// A byte that is 0 for no and 1 for yes.
    pub fn flag(&mut self, what: &'static str) -> Result<bool, WireError> {
        match self.u8(what)? {
            0 => Ok(false),
            1 => Ok(true),
            _ => Err(WireError::Invalid { what }),
        }
    }

    pub fn u16(&mut self, what: &'static str) -> Result<u16, WireError> {
        Ok(u16::from_le_bytes(self.array(what)?))
    }

    pub fn u32(&mut self, what: &'static str) -> Result<u32, WireError> {
        Ok(u32::from_le_bytes(self.array(what)?))
    }

    pub fn u64(&mut self, what: &'static str) -> Result<u64, WireError> {
        Ok(u64::from_le_bytes(self.array(what)?))
    }

    /// An unsigned LEB128 varint, in its shortest form (`read_varint`).
    pub fn varint(&mut self, what: &'static str) -> Result<u64, WireError> {
        let (value, len) = read_varint(&self.bytes[self.at..]).map_err(|error| match error {
            VarintError::Truncated => WireError::Truncated { what },
            VarintError::Invalid => WireError::Varint,
        })?;
        self.at += len;
        Ok(value)
    }

    /// A varint that fits a u32.
    pub fn varint32(&mut self, what: &'static str) -> Result<u32, WireError> {
        u32::try_from(self.varint(what)?).map_err(|_| WireError::Invalid { what })
    }

    /// A zigzag-coded signed varint.
    pub fn zigzag(&mut self, what: &'static str) -> Result<i64, WireError> {
        Ok(unzigzag(self.varint(what)?))
    }

    /// A varint no larger than `max`, as a `usize`.
    pub fn count(&mut self, what: &'static str, max: usize) -> Result<usize, WireError> {
        let value = self.varint(what)?;
        match usize::try_from(value) {
            Ok(len) if len <= max => Ok(len),
            _ => Err(WireError::Limit {
                what,
                len: usize::try_from(value).unwrap_or(usize::MAX),
                max,
            }),
        }
    }

    /// UTF-8 text with a varint length of at most `MAX_TEXT` bytes.
    pub fn text(&mut self, what: &'static str) -> Result<String, WireError> {
        let len = self.count(what, MAX_TEXT)?;
        let bytes = self.take(len, what)?;
        std::str::from_utf8(bytes)
            .map(str::to_owned)
            .map_err(|_| WireError::Text)
    }

    /// Fails if anything is left.
    pub fn finish(&self) -> Result<(), WireError> {
        match self.remaining() {
            0 => Ok(()),
            len => Err(WireError::Trailing { len }),
        }
    }
}

/// Appends a little-endian integer, here and below.
pub fn put_u16(out: &mut Vec<u8>, value: u16) {
    out.extend_from_slice(&value.to_le_bytes());
}

pub fn put_u32(out: &mut Vec<u8>, value: u32) {
    out.extend_from_slice(&value.to_le_bytes());
}

pub fn put_u64(out: &mut Vec<u8>, value: u64) {
    out.extend_from_slice(&value.to_le_bytes());
}

/// Why bytes are not a varint.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VarintError {
    /// They end inside it.
    Truncated,
    /// Longer than a u64 holds, or padded (not its shortest form).
    Invalid,
}

/// The unsigned LEB128 varint `bytes` start with, in its shortest form,
/// and how many bytes it takes.
pub fn read_varint(bytes: &[u8]) -> Result<(u64, usize), VarintError> {
    let mut value = 0u64;
    for index in 0..MAX_VARINT_LEN {
        let byte = *bytes.get(index).ok_or(VarintError::Truncated)?;
        let bits = u64::from(byte & 0x7f);
        // The tenth byte holds only the top bit of a u64.
        if index == MAX_VARINT_LEN - 1 && bits > 1 {
            return Err(VarintError::Invalid);
        }
        value |= bits << (7 * index);
        if byte & 0x80 == 0 {
            // A zero last byte after the first is a padded encoding.
            if index > 0 && byte == 0 {
                return Err(VarintError::Invalid);
            }
            return Ok((value, index + 1));
        }
    }
    Err(VarintError::Invalid)
}

/// Appends `value` as an unsigned LEB128 varint (shortest form).
pub fn put_varint(out: &mut Vec<u8>, mut value: u64) {
    while value >= 0x80 {
        out.push((value as u8) | 0x80);
        value >>= 7;
    }
    out.push(value as u8);
}

/// Bytes `put_varint` writes for `value`.
pub fn varint_len(value: u64) -> usize {
    let bits = 64 - (value | 1).leading_zeros() as usize;
    bits.div_ceil(7)
}

/// Zigzag: small magnitudes of either sign take few bytes.
pub fn zigzag(value: i64) -> u64 {
    ((value << 1) ^ (value >> 63)) as u64
}

/// The inverse of `zigzag`.
pub fn unzigzag(value: u64) -> i64 {
    ((value >> 1) as i64) ^ -((value & 1) as i64)
}

/// Appends a signed value as a zigzag varint.
pub fn put_zigzag(out: &mut Vec<u8>, value: i64) {
    put_varint(out, zigzag(value));
}

/// Appends text with its varint length, cut to at most `MAX_TEXT` bytes
/// at a character boundary (so what is sent always decodes).
pub fn put_text(out: &mut Vec<u8>, text: &str) {
    let text = clip(text);
    put_varint(out, text.len() as u64);
    out.extend_from_slice(text.as_bytes());
}

/// `text` cut to at most `MAX_TEXT` bytes at a character boundary.
pub fn clip(text: &str) -> &str {
    clip_to(text, MAX_TEXT)
}

/// `text` cut to at most `max` bytes at a character boundary.
fn clip_to(text: &str, max: usize) -> &str {
    if text.len() <= max {
        return text;
    }
    let mut end = max;
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    &text[..end]
}

// ---------------------------------------------------------------------------
// Classification.

/// What a received datagram is, from its first bytes alone.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Class {
    /// Starts with `KJKN`: `Handshake::decode`.
    Handshake,
    /// Long enough for a header and of this generation: `Header::decode`.
    Session,
    /// Anything else: dropped silently.
    Other,
}

/// The class of a received datagram.
pub fn classify(bytes: &[u8]) -> Class {
    if bytes.len() > MAX_DATAGRAM {
        Class::Other
    } else if bytes.starts_with(&MAGIC) {
        Class::Handshake
    } else if bytes.len() >= HEADER_LEN && bytes[0] >> 4 == GENERATION {
        Class::Session
    } else {
        Class::Other
    }
}

// ---------------------------------------------------------------------------
// Session packets.

/// What a packet says about the peer's packets it has received.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Ack {
    /// The newest packet number received from the peer.
    pub seq: u16,
    /// Bit `n` set: packet `seq - 1 - n` was received too.
    pub bits: u64,
    /// How long ago `seq` arrived when this packet left, in 0.1 ms
    /// (saturating), so the peer measures RTT without shared clocks.
    pub delay: u16,
}

/// The header every session packet starts with (23 bytes).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Header {
    /// The id the host chose at accept; a packet with another is dropped
    /// silently.
    pub session: u64,
    /// This packet's number, wrapping (compared over half the range).
    pub seq: u16,
    /// The acks, once this side has received anything. Without, the
    /// packet type is `PACKET_FIRST` and the ack fields are zero: an ack
    /// field of 0 must never acknowledge the peer's packet 0 by accident.
    pub ack: Option<Ack>,
}

impl Header {
    /// Appends the header.
    pub fn encode(&self, out: &mut Vec<u8>) {
        let (kind, ack) = match self.ack {
            Some(ack) => (PACKET_DATA, ack),
            None => (
                PACKET_FIRST,
                Ack {
                    seq: 0,
                    bits: 0,
                    delay: 0,
                },
            ),
        };
        out.push(GENERATION << 4 | kind);
        put_u64(out, self.session);
        put_u16(out, self.seq);
        put_u16(out, ack.seq);
        put_u64(out, ack.bits);
        put_u16(out, ack.delay);
    }

    /// The header and the frame bytes after it.
    pub fn decode(bytes: &[u8]) -> Result<(Header, &[u8]), WireError> {
        if bytes.len() > MAX_DATAGRAM {
            return Err(WireError::Oversized { len: bytes.len() });
        }
        let mut input = Reader::new(bytes);
        let kind = input.u8("kind")?;
        if kind >> 4 != GENERATION {
            return Err(WireError::Generation { got: kind >> 4 });
        }
        let session = input.u64("session")?;
        let seq = input.u16("seq")?;
        let ack = Ack {
            seq: input.u16("ack")?,
            bits: input.u64("ack bits")?,
            delay: input.u16("ack delay")?,
        };
        let ack = match kind & 0x0f {
            PACKET_DATA => Some(ack),
            PACKET_FIRST
                if ack
                    == (Ack {
                        seq: 0,
                        bits: 0,
                        delay: 0,
                    }) =>
            {
                None
            }
            PACKET_FIRST => return Err(WireError::Invalid { what: "ack fields" }),
            got => {
                return Err(WireError::Kind {
                    what: "packet type",
                    got,
                });
            }
        };
        Ok((Header { session, seq, ack }, input.rest()))
    }
}

/// One frame of a session packet.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Frame<'a> {
    /// A `frame` constant, or a type from a newer build.
    pub kind: u8,
    pub payload: &'a [u8],
}

/// Bytes a frame with `payload_len` bytes of payload takes.
pub fn frame_len(payload_len: usize) -> usize {
    1 + varint_len(payload_len as u64) + payload_len
}

/// Appends one frame.
pub fn put_frame(out: &mut Vec<u8>, kind: u8, payload: &[u8]) {
    out.push(kind);
    put_varint(out, payload.len() as u64);
    out.extend_from_slice(payload);
}

/// The frames after a header, in order. Yields an error (once, then
/// stops) at a frame whose length runs past the end.
#[derive(Debug, Clone)]
pub struct Frames<'a> {
    input: Reader<'a>,
    failed: bool,
}

impl<'a> Frames<'a> {
    /// The frames in `bytes` (a packet after its header).
    pub fn new(bytes: &'a [u8]) -> Frames<'a> {
        Frames {
            input: Reader::new(bytes),
            failed: false,
        }
    }

    fn next_frame(&mut self) -> Result<Frame<'a>, WireError> {
        let kind = self.input.u8("frame type")?;
        let len = self.input.count("frame length", MAX_DATAGRAM)?;
        let payload = self.input.take(len, "frame payload")?;
        Ok(Frame { kind, payload })
    }
}

impl<'a> Iterator for Frames<'a> {
    type Item = Result<Frame<'a>, WireError>;

    fn next(&mut self) -> Option<Self::Item> {
        if self.failed || self.input.remaining() == 0 {
            return None;
        }
        let frame = self.next_frame();
        self.failed = frame.is_err();
        Some(frame)
    }
}

/// A reliable frame's payload: slice `part` of `count` of message `id`.
/// Every slice but the last carries exactly `SLICE` bytes; the last
/// carries 1 to `SLICE` (0 only for an empty message of one part), and
/// the message is at most `MAX_MESSAGE` long.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Slice<'a> {
    pub id: u16,
    pub part: u32,
    pub count: u32,
    pub data: &'a [u8],
}

impl Slice<'_> {
    /// Bytes of the payload before `data`.
    pub fn head_len(part: u32, count: u32) -> usize {
        2 + varint_len(u64::from(part)) + varint_len(u64::from(count))
    }

    /// Bytes this slice takes as a frame.
    pub fn frame_len(&self) -> usize {
        frame_len(Slice::head_len(self.part, self.count) + self.data.len())
    }

    /// Appends this slice as a `frame::RELIABLE` frame.
    pub fn put_frame(&self, out: &mut Vec<u8>) {
        out.push(frame::RELIABLE);
        let len = Slice::head_len(self.part, self.count) + self.data.len();
        put_varint(out, len as u64);
        self.encode(out);
    }

    /// Appends the payload (without the frame's type and length).
    pub fn encode(&self, out: &mut Vec<u8>) {
        put_u16(out, self.id);
        put_varint(out, u64::from(self.part));
        put_varint(out, u64::from(self.count));
        out.extend_from_slice(self.data);
    }

    /// Reads a reliable frame's payload, checking the slice rules above.
    pub fn decode(payload: &[u8]) -> Result<Slice<'_>, WireError> {
        let mut input = Reader::new(payload);
        let id = input.u16("message id")?;
        let part = input.count("slice part", MAX_PARTS as usize)? as u32;
        let count = input.count("slice count", MAX_PARTS as usize)? as u32;
        let data = input.rest();
        if count == 0 || part >= count {
            return Err(WireError::Invalid { what: "slice part" });
        }
        let last = part + 1 == count;
        let fits = if last {
            let total = (count as usize - 1) * SLICE + data.len();
            data.len() <= SLICE && (count == 1 || !data.is_empty()) && total <= MAX_MESSAGE
        } else {
            data.len() == SLICE
        };
        if !fits {
            return Err(WireError::Invalid {
                what: "slice length",
            });
        }
        Ok(Slice {
            id,
            part,
            count,
            data,
        })
    }
}

// ---------------------------------------------------------------------------
// Handshake packets.

/// Handshake packet types (the byte after the version).
mod kind {
    pub const HELLO: u8 = 1;
    pub const CHALLENGE: u8 = 2;
    pub const CONNECT: u8 = 3;
    pub const ACCEPT: u8 = 4;
    pub const DENY: u8 = 5;
}

/// A game's data as the host must match it: `vfs::fingerprint`'s digest
/// and its per-group digests (`data`, `modules`, `override`, …), carried
/// as opaque names and bytes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GameFingerprint {
    pub game: String,
    pub digest: [u8; 32],
    pub groups: Vec<(String, [u8; 32])>,
}

impl GameFingerprint {
    /// The name of the entry with the mods that a guest's profile of `game`
    /// has in a session with Jedi Academy (`ja_assets`) or without it.
    pub fn mods_name(game: &str, ja_assets: bool) -> String {
        let state = if ja_assets { "with" } else { "without" };
        format!("{game} mods {state} ja")
    }

    /// The mods that a profile has in a session with Jedi Academy
    /// (`ja_assets`) or without it. Its digest covers the files of the
    /// profile's game (`self`), the rules, and whether the profile has
    /// client-only mods.
    ///
    /// A mod that needs Jedi Academy makes a profile two lists of mods. A
    /// guest with such a profile sends one list as its credentials and the
    /// other one as this entry. The host can then check the guest for the
    /// session that it plays (`Credentials::check_in_session`), and its lobby
    /// can switch between the two. The entry is one more entry of
    /// `Credentials::games`, so the format of the handshake is the same.
    pub fn of_mods(&self, ja_assets: bool, rules_edition: u64, client_mods: bool) -> Self {
        let mut hasher = blake3::Hasher::new();
        hasher.update(b"kjk-session-mods-v1\n");
        hasher.update(&self.digest);
        hasher.update(&rules_edition.to_le_bytes());
        hasher.update(&[u8::from(client_mods)]);
        Self {
            game: Self::mods_name(&self.game, ja_assets),
            digest: *hasher.finalize().as_bytes(),
            groups: Vec::new(),
        }
    }
}

/// Fixed-size summary of a peer's active client-only mods sent inside
/// `Handshake::Connect` so the datagram stays within `MAX_DATAGRAM`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ClientModsSummary {
    /// Number of distinct active client-only mods on this peer.
    pub count: u16,
    /// BLAKE3 digest of the lowercased, sorted, deduplicated client-only mod
    /// IDs, or `[0; 32]` when `count` is 0.
    pub digest: [u8; 32],
}

impl ClientModsSummary {
    /// Builds the summary from `ids`. Letter case and load order do not change
    /// the digest.
    pub fn from_ids(ids: &[String]) -> Self {
        let mut normalized: Vec<String> = ids.iter().map(|id| id.to_ascii_lowercase()).collect();
        normalized.sort();
        normalized.dedup();
        let count = u16::try_from(normalized.len()).unwrap_or(u16::MAX);
        if count == 0 {
            return Self::default();
        }
        let mut hasher = blake3::Hasher::new();
        hasher.update(b"kjk-client-mods-v1\n");
        hasher.update(&u32::from(count).to_le_bytes());
        for id in &normalized {
            hasher.update(&(id.len() as u32).to_le_bytes());
            hasher.update(id.as_bytes());
        }
        Self {
            count,
            digest: *hasher.finalize().as_bytes(),
        }
    }
}

/// Operating system and processor architecture of a peer, carried in the
/// handshake and welcome so cross-platform level refusals can tell whether
/// the two machines run different processors.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct PeerTarget {
    /// Operating system code (`0` unknown, `1` Windows, `2` macOS, `3` Linux).
    pub os: u8,
    /// Processor architecture code (`0` unknown, `1` x86_64, `2` aarch64, `3` wasm32).
    pub arch: u8,
}

impl PeerTarget {
    pub const OS_UNKNOWN: u8 = 0;
    pub const OS_WINDOWS: u8 = 1;
    pub const OS_MACOS: u8 = 2;
    pub const OS_LINUX: u8 = 3;

    pub const ARCH_UNKNOWN: u8 = 0;
    pub const ARCH_X86_64: u8 = 1;
    pub const ARCH_AARCH64: u8 = 2;
    pub const ARCH_WASM32: u8 = 3;

    /// The operating system and processor architecture this binary was built for.
    pub const fn current() -> PeerTarget {
        let os = if cfg!(target_os = "windows") {
            Self::OS_WINDOWS
        } else if cfg!(target_os = "macos") {
            Self::OS_MACOS
        } else if cfg!(target_os = "linux") {
            Self::OS_LINUX
        } else {
            Self::OS_UNKNOWN
        };
        let arch = if cfg!(target_arch = "x86_64") {
            Self::ARCH_X86_64
        } else if cfg!(target_arch = "aarch64") {
            Self::ARCH_AARCH64
        } else if cfg!(target_arch = "wasm32") {
            Self::ARCH_WASM32
        } else {
            Self::ARCH_UNKNOWN
        };
        PeerTarget { os, arch }
    }

    /// Plain name of the operating system code.
    pub const fn os_name(self) -> &'static str {
        match self.os {
            Self::OS_WINDOWS => "windows",
            Self::OS_MACOS => "macos",
            Self::OS_LINUX => "linux",
            _ => "unknown",
        }
    }

    /// Plain name of the processor architecture code.
    pub const fn arch_name(self) -> &'static str {
        match self.arch {
            Self::ARCH_X86_64 => "x86_64",
            Self::ARCH_AARCH64 => "aarch64",
            Self::ARCH_WASM32 => "wasm32",
            _ => "unknown",
        }
    }

    /// Whether both peers reported a known processor architecture and they differ.
    pub const fn differs_arch(self, other: PeerTarget) -> bool {
        self.arch != Self::ARCH_UNKNOWN
            && other.arch != Self::ARCH_UNKNOWN
            && self.arch != other.arch
    }

    /// Plain-language description of the operating system and processor for
    /// player-facing messages.
    pub const fn plain_name(self) -> &'static str {
        match (self.os, self.arch) {
            (Self::OS_WINDOWS, Self::ARCH_X86_64) => "Windows on an x86-64 processor",
            (Self::OS_WINDOWS, Self::ARCH_AARCH64) => "Windows on an ARM processor",
            (Self::OS_MACOS, Self::ARCH_AARCH64) => "macOS on an Apple processor",
            (Self::OS_MACOS, Self::ARCH_X86_64) => "macOS on an Intel processor",
            (Self::OS_LINUX, Self::ARCH_X86_64) => "Linux on an x86-64 processor",
            (Self::OS_LINUX, Self::ARCH_AARCH64) => "Linux on an ARM processor",
            (_, Self::ARCH_X86_64) => "an x86-64 processor",
            (_, Self::ARCH_AARCH64) => "an ARM processor",
            (_, Self::ARCH_WASM32) => "WebAssembly",
            _ => "an unknown platform",
        }
    }
}

impl fmt::Display for PeerTarget {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}/{}", self.os_name(), self.arch_name())
    }
}

/// What a client says about itself in `Connect`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Credentials {
    /// The build (`KJK_GIT_SHA` — kept pure in protocol v19; rulebook overlay
    /// identity is carried separately in `rules_edition`).
    pub build: String,
    /// Runtime rulebook overlay handshake edition (`RuleBook::handshake_edition()`,
    /// split out of `build` in protocol v19 so lobby mod sync can negotiate
    /// mismatched modded rule overlays without tripping a false build mismatch).
    pub rules_edition: u64,
    /// Built-in native combat modes registered in this build as `(id, version)`
    /// pairs (`CombatModeRegistry::mode_versions()`). Two peers with different
    /// built-in mode lists cannot play together (`Refusal::CombatModes`).
    pub combat_modes: Vec<(String, String)>,
    /// Whether this peer supports opt-in lobby/idle `.kjkmod` co-op sync.
    pub sync_capable: bool,
    /// The games the session needs, with their fingerprints.
    pub games: Vec<GameFingerprint>,
    /// The player's name.
    pub name: String,
    /// The token of a seat to take back after a drop.
    pub reconnect: Option<u64>,
    /// Fixed-size count and digest of active client-only mods, checked by the
    /// host when `allow_client_mods` is false.
    pub client_mods: ClientModsSummary,
    /// Operating system and processor architecture of this peer.
    pub target: PeerTarget,
}

impl Credentials {
    /// Returns these credentials stamped with the build's registered combat modes.
    pub fn with_combat_modes(mut self, combat_modes: Vec<(String, String)>) -> Self {
        self.combat_modes = combat_modes;
        self
    }

    /// Appends the credentials; fails over the limits (`MAX_GAMES`,
    /// `MAX_GAME_NAME`, `MAX_GROUPS`, `MAX_COMBAT_MODES`, `MAX_TEXT`).
    pub fn encode(&self, out: &mut Vec<u8>) -> Result<(), WireError> {
        let long = [self.build.as_str(), self.name.as_str()]
            .into_iter()
            .chain(
                self.combat_modes
                    .iter()
                    .flat_map(|(id, version)| [id.as_str(), version.as_str()]),
            )
            .chain(
                self.games
                    .iter()
                    .flat_map(|game| game.groups.iter().map(|(name, _)| name.as_str())),
            )
            .find(|text| text.len() > MAX_TEXT);
        if let Some(text) = long {
            return Err(WireError::Limit {
                what: "credentials text",
                len: text.len(),
                max: MAX_TEXT,
            });
        }
        limit("combat_modes", self.combat_modes.len(), MAX_COMBAT_MODES)?;
        limit("games", self.games.len(), MAX_GAMES)?;
        for game in &self.games {
            limit("game name", game.game.len(), MAX_GAME_NAME)?;
            limit("groups", game.groups.len(), MAX_GROUPS)?;
        }
        if self.client_mods.count == 0 && self.client_mods.digest != [0; 32] {
            return Err(WireError::Invalid {
                what: "client_mods digest",
            });
        }
        put_text(out, &self.build);
        put_u64(out, self.rules_edition);
        put_varint(out, self.combat_modes.len() as u64);
        for (id, version) in &self.combat_modes {
            put_text(out, id);
            put_text(out, version);
        }
        out.push(u8::from(self.sync_capable));
        put_text(out, &self.name);
        match self.reconnect {
            Some(token) => {
                out.push(1);
                put_u64(out, token);
            }
            None => out.push(0),
        }
        put_varint(out, self.games.len() as u64);
        for game in &self.games {
            put_text(out, &game.game);
            out.extend_from_slice(&game.digest);
            put_varint(out, game.groups.len() as u64);
            for (name, digest) in &game.groups {
                put_text(out, name);
                out.extend_from_slice(digest);
            }
        }
        put_u16(out, self.client_mods.count);
        out.extend_from_slice(&self.client_mods.digest);
        out.push(self.target.os);
        out.push(self.target.arch);
        Ok(())
    }

    /// Removes the group list of the game with the most groups, so a
    /// `Connect` that is too long for one datagram can fit. The game's
    /// digest stays, so the host still refuses data that differs. Its
    /// refusal only stops naming the groups that differ. Returns false
    /// when no game has groups left to remove.
    pub fn drop_largest_groups(&mut self) -> bool {
        let largest = self
            .games
            .iter_mut()
            .filter(|game| !game.groups.is_empty())
            .max_by_key(|game| game.groups.len());
        match largest {
            Some(game) => {
                game.groups.clear();
                true
            }
            None => false,
        }
    }

    /// Reads credentials, refusing anything over the limits.
    pub fn decode(input: &mut Reader<'_>) -> Result<Credentials, WireError> {
        let build = input.text("build")?;
        let rules_edition = input.u64("rules_edition")?;
        let mode_count = input.count("combat_modes", MAX_COMBAT_MODES)?;
        let mut combat_modes = Vec::with_capacity(mode_count);
        for _ in 0..mode_count {
            let id = input.text("combat mode id")?;
            let version = input.text("combat mode version")?;
            combat_modes.push((id, version));
        }
        let sync_capable = match input.u8("sync_capable")? {
            0 => false,
            1 => true,
            _ => {
                return Err(WireError::Invalid {
                    what: "sync_capable",
                });
            }
        };
        let name = input.text("name")?;
        let reconnect = match input.u8("reconnect flag")? {
            0 => None,
            1 => Some(input.u64("reconnect token")?),
            _ => {
                return Err(WireError::Invalid {
                    what: "reconnect flag",
                });
            }
        };
        let count = input.count("games", MAX_GAMES)?;
        let mut games = Vec::with_capacity(count);
        for _ in 0..count {
            let game = input.text("game")?;
            let digest = input.array("game digest")?;
            let group_count = input.count("groups", MAX_GROUPS)?;
            let mut groups = Vec::with_capacity(group_count);
            for _ in 0..group_count {
                groups.push((input.text("group")?, input.array("group digest")?));
            }
            games.push(GameFingerprint {
                game,
                digest,
                groups,
            });
        }
        let client_mod_count = input.u16("client_mods count")?;
        let client_mod_digest = input.array("client_mods digest")?;
        if client_mod_count == 0 && client_mod_digest != [0; 32] {
            return Err(WireError::Invalid {
                what: "client_mods digest",
            });
        }
        let target_os = input.u8("target os")?;
        let target_arch = input.u8("target arch")?;
        Ok(Credentials {
            build,
            rules_edition,
            combat_modes,
            sync_capable,
            games,
            name,
            reconnect,
            client_mods: ClientModsSummary {
                count: client_mod_count,
                digest: client_mod_digest,
            },
            target: PeerTarget {
                os: target_os,
                arch: target_arch,
            },
        })
    }

    /// The host's check of a client's build and data against its own under the
    /// default co-op policy (`allow_client_mods = true`).
    pub fn check(host: &Credentials, here: &Credentials) -> Result<(), Refusal> {
        Self::check_with_policy(host, here, true)
    }

    /// The host's check of a client's build, simulation world data, and
    /// (when `allow_client_mods` is `false`, as in PvP duels) client-only mod
    /// list against its own.
    pub fn check_with_policy(
        host: &Credentials,
        here: &Credentials,
        allow_client_mods: bool,
    ) -> Result<(), Refusal> {
        if host.build != here.build {
            return Err(Refusal::Build {
                host: host.build.clone(),
                here: here.build.clone(),
            });
        }
        if host.combat_modes != here.combat_modes {
            return Err(Refusal::CombatModes {
                host: host.combat_modes.clone(),
                here: here.combat_modes.clone(),
            });
        }
        // The mods come before the rules, because other mods often have other
        // rules, and the names of the mods say more.
        Self::check_server_mods(host, here)?;
        if host.rules_edition != here.rules_edition {
            return Err(Refusal::RulesEdition {
                host: host.rules_edition,
                here: here.rules_edition,
            });
        }
        for game in host.games.iter().filter(|game| game.game != SERVER_MODS) {
            let theirs = here.games.iter().find(|other| other.game == game.game);
            let differ = match theirs {
                Some(theirs) if theirs.digest == game.digest => continue,
                // The client removed its groups to fit one datagram
                // (`drop_largest_groups`), so there is nothing to compare.
                Some(theirs) if theirs.groups.is_empty() => Vec::new(),
                Some(theirs) => {
                    let mut names: Vec<String> = game
                        .groups
                        .iter()
                        .filter(|group| !theirs.groups.contains(group))
                        .chain(
                            theirs
                                .groups
                                .iter()
                                .filter(|group| !game.groups.contains(group)),
                        )
                        .map(|(name, _)| name.clone())
                        .collect();
                    names.sort();
                    names.dedup();
                    names
                }
                None => game.groups.iter().map(|(name, _)| name.clone()).collect(),
            };
            return Err(Refusal::GameData {
                game: game.game.clone(),
                groups: differ,
            });
        }
        if !allow_client_mods && here.client_mods.count > 0 {
            return Err(Refusal::ClientMods {
                count: here.client_mods.count,
            });
        }
        Ok(())
    }

    /// Compares the mods of a server that has an entry for them
    /// (`SERVER_MODS`). A guest without such an entry has no mods. The refusal
    /// names all mods of the server.
    fn check_server_mods(host: &Credentials, here: &Credentials) -> Result<(), Refusal> {
        let entry = |of: &Credentials| {
            of.games
                .iter()
                .find(|game| game.game == SERVER_MODS)
                .cloned()
        };
        let Some(mods) = entry(host) else {
            return Ok(());
        };
        if entry(here).map_or([0; 32], |theirs| theirs.digest) == mods.digest {
            return Ok(());
        }
        Err(Refusal::GameData {
            game: mods.game,
            groups: mods.groups.into_iter().map(|(name, _)| name).collect(),
        })
    }

    /// [`Self::check_with_policy`] for a session with Jedi Academy
    /// (`ja_assets`) or without it. When the client sent the mods that its
    /// profile has in such a session (`GameFingerprint::of_mods`), they are
    /// compared instead of the rules, the game's files and the client-only
    /// mods of `here`.
    pub fn check_in_session(
        host: &Credentials,
        here: &Credentials,
        allow_client_mods: bool,
        ja_assets: bool,
    ) -> Result<(), Refusal> {
        let sent = host.games.iter().find_map(|game| {
            let name = GameFingerprint::mods_name(&game.game, ja_assets);
            let mods = here.games.iter().find(|mods| mods.game == name)?;
            Some((game, mods))
        });
        let Some((game, mods)) = sent else {
            return Self::check_with_policy(host, here, allow_client_mods);
        };
        let mut rest = here.clone();
        rest.rules_edition = host.rules_edition;
        rest.client_mods = ClientModsSummary::default();
        (rest.games.iter_mut())
            .filter(|theirs| theirs.game == game.game)
            .for_each(|theirs| *theirs = game.clone());
        Self::check_with_policy(host, &rest, allow_client_mods)?;
        let agrees =
            |client_mods| *mods == game.of_mods(ja_assets, host.rules_edition, client_mods);
        if agrees(false) || (allow_client_mods && agrees(true)) {
            return Ok(());
        }
        // The digest of the mods names no groups. The guest's own mods often
        // differ in the same way, and then their refusal says more.
        Self::check_with_policy(host, here, allow_client_mods)?;
        Err(Refusal::GameData {
            game: game.game.clone(),
            groups: vec!["profile".to_string()],
        })
    }
}

fn limit(what: &'static str, len: usize, max: usize) -> Result<(), WireError> {
    if len > max {
        Err(WireError::Limit { what, len, max })
    } else {
        Ok(())
    }
}

/// Why a connection is refused or ended, typed so both sides can say it
/// in words (`Display`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refusal {
    /// Another protocol version.
    Protocol { host: u16, here: u16 },
    /// Different commits. A `-dirty` build is accepted only against the
    /// same dirty SHA.
    Build { host: String, here: String },
    /// Named groups of a game's data differ (e.g. `override`).
    GameData { game: String, groups: Vec<String> },
    /// Every seat is taken.
    Full { seats: u8 },
    /// After accept, from the client: the host's level is not the one this
    /// machine builds.
    Level(String),
    /// After accept, from the client: it cannot plan the host's level.
    Plan(String),
    /// No answer in time (made by the side that waited; never sent).
    Timeout,
    /// The host removed this player.
    Kicked(String),
    /// The host ended the session.
    HostQuit,
    /// The player left the session.
    Left,
    /// The host has a join password, and the client gave none (`given`
    /// false) or another.
    Password { given: bool },
    /// The seat the reconnect token names is still played by a connection
    /// the host hears from (`session::TAKEOVER_QUIET_US`): not taken over.
    InUse,
    /// The host plays stance sets that this machine lacks or has with other
    /// frames. It holds the host's sets, each by its name and the first 4
    /// bytes of its digest, and whether the host has more sets than fit.
    Stances {
        sets: Vec<(String, [u8; 4])>,
        more: bool,
    },
    /// The host does not allow client-only mods (for example in a duel), and
    /// the joining player reported `count` active client-only mods.
    ClientMods { count: u16 },
    /// Runtime rulebook overlay editions differ between host and peer (protocol v19).
    RulesEdition { host: u64, here: u64 },
    /// The joining player needs mods synced from the host, but the host is in
    /// active gameplay (`.kjkmod` co-op sync is strictly lobby/idle only).
    SyncUnavailable,
    /// Built-in combat mode lists differ between host and peer (protocol v21).
    CombatModes {
        host: Vec<(String, String)>,
        here: Vec<(String, String)>,
    },
    /// The player's character is on another server now, which has this
    /// address. The player joins there with the same reconnect token.
    Moved { to: SocketAddr },
}

impl Refusal {
    /// The refusal a host sends for a `GameData` refusal of `STANCE_GAME`.
    /// It keeps the first `MAX_STANCE_SETS` sets, cuts each name to
    /// `MAX_STANCE_NAME` bytes at a character boundary, and keeps the first
    /// 4 bytes of each digest.
    pub fn stances(host: &[(String, [u8; 32])]) -> Refusal {
        let sets = host
            .iter()
            .take(MAX_STANCE_SETS)
            .map(|(name, digest)| {
                let mut short = [0; 4];
                short.copy_from_slice(&digest[..4]);
                (clip_to(name, MAX_STANCE_NAME).to_string(), short)
            })
            .collect();
        Refusal::Stances {
            sets,
            more: host.len() > MAX_STANCE_SETS,
        }
    }

    /// What a client tells its player about a `Refusal::Stances`, given the
    /// stance sets this machine has. It names the host's sets that this
    /// machine lacks or has with another digest. A host's name is cut to
    /// `MAX_STANCE_NAME` bytes, so two names with the same first 24 bytes
    /// cannot be told apart.
    pub fn stances_text(
        sets: &[(String, [u8; 4])],
        more: bool,
        here: &[(String, [u8; 32])],
    ) -> String {
        if here.is_empty() {
            return "The host plays Movie Duels Advanced with Movie Duels' stances. This machine has no Movie Duels, so it cannot join.".to_string();
        }
        let differ: Vec<&str> = sets
            .iter()
            .filter(|(name, digest)| {
                !here.iter().any(|(have, theirs)| {
                    clip_to(have, MAX_STANCE_NAME) == name && theirs[..4] == digest[..]
                })
            })
            .map(|(name, _)| name.as_str())
            .collect();
        let tail = if more { " There are more." } else { "" };
        if differ.is_empty() {
            return format!("The host's Movie Duels stance sets differ from this machine's.{tail}");
        }
        format!(
            "The host's Movie Duels stance sets differ from this machine's: {}.{tail}",
            differ.join(", ")
        )
    }

    /// What a client tells its player about `Refusal::ClientMods`, naming the
    /// client-only mods active on this machine.
    pub fn client_mods_text(here: &[String]) -> String {
        if here.is_empty() {
            "The host does not allow client-only mods.".to_string()
        } else {
            format!(
                "The host does not allow client-only mods. Disable these client-only mods to join: {}.",
                here.join(", ")
            )
        }
    }

    /// Appends the refusal. Texts are cut to `MAX_TEXT` bytes and groups
    /// to `MAX_GROUPS`, so an encoded `Deny` always fits a datagram (the
    /// longest is 1187 bytes).
    pub fn encode(&self, out: &mut Vec<u8>) {
        match self {
            Refusal::Protocol { host, here } => {
                out.push(1);
                put_u16(out, *host);
                put_u16(out, *here);
            }
            Refusal::Build { host, here } => {
                out.push(2);
                put_text(out, host);
                put_text(out, here);
            }
            Refusal::GameData { game, groups } => {
                out.push(3);
                put_text(out, game);
                let groups = &groups[..groups.len().min(MAX_GROUPS)];
                put_varint(out, groups.len() as u64);
                for group in groups {
                    let group = clip_to(group, MAX_REFUSAL_GROUP_TEXT);
                    put_varint(out, group.len() as u64);
                    out.extend_from_slice(group.as_bytes());
                }
            }
            Refusal::Full { seats } => {
                out.push(4);
                out.push(*seats);
            }
            Refusal::Level(text) => {
                out.push(5);
                put_text(out, text);
            }
            Refusal::Plan(text) => {
                out.push(6);
                put_text(out, text);
            }
            Refusal::Timeout => out.push(7),
            Refusal::Kicked(text) => {
                out.push(8);
                put_text(out, text);
            }
            Refusal::HostQuit => out.push(9),
            Refusal::Left => out.push(10),
            Refusal::Password { given } => {
                out.push(11);
                out.push(u8::from(*given));
            }
            Refusal::InUse => out.push(12),
            Refusal::Stances { sets, more } => {
                out.push(13);
                let sets = &sets[..sets.len().min(MAX_STANCE_SETS)];
                put_varint(out, sets.len() as u64);
                for (name, digest) in sets {
                    let name = clip_to(name, MAX_STANCE_NAME);
                    put_varint(out, name.len() as u64);
                    out.extend_from_slice(name.as_bytes());
                    out.extend_from_slice(digest);
                }
                out.push(u8::from(*more));
            }
            Refusal::ClientMods { count } => {
                // Code 14 is reserved for PR #883 (`SamePlayer`).
                out.push(15);
                put_u16(out, *count);
            }
            Refusal::RulesEdition { host, here } => {
                out.push(16);
                put_u64(out, *host);
                put_u64(out, *here);
            }
            Refusal::SyncUnavailable => out.push(17),
            Refusal::CombatModes { host, here } => {
                out.push(18);
                for list in [host, here] {
                    let list = &list[..list.len().min(MAX_COMBAT_MODES)];
                    put_varint(out, list.len() as u64);
                    for (id, version) in list {
                        let id = clip_to(id, MAX_COMBAT_MODE_ID);
                        put_varint(out, id.len() as u64);
                        out.extend_from_slice(id.as_bytes());
                        let version = clip_to(version, MAX_COMBAT_MODE_VERSION);
                        put_varint(out, version.len() as u64);
                        out.extend_from_slice(version.as_bytes());
                    }
                }
            }
            Refusal::Moved { to } => {
                out.push(19);
                match to.ip() {
                    IpAddr::V4(ip) => {
                        out.push(4);
                        out.extend_from_slice(&ip.octets());
                    }
                    IpAddr::V6(ip) => {
                        out.push(6);
                        out.extend_from_slice(&ip.octets());
                    }
                }
                put_u16(out, to.port());
            }
        }
    }

    /// Reads a refusal, refusing texts and groups over the limits.
    pub fn decode(input: &mut Reader<'_>) -> Result<Refusal, WireError> {
        Ok(match input.u8("refusal")? {
            1 => Refusal::Protocol {
                host: input.u16("host version")?,
                here: input.u16("client version")?,
            },
            2 => Refusal::Build {
                host: input.text("host build")?,
                here: input.text("client build")?,
            },
            3 => {
                let game = input.text("game")?;
                let count = input.count("groups", MAX_GROUPS)?;
                let mut groups = Vec::with_capacity(count);
                for _ in 0..count {
                    groups.push(input.text("group")?);
                }
                Refusal::GameData { game, groups }
            }
            4 => Refusal::Full {
                seats: input.u8("seats")?,
            },
            5 => Refusal::Level(input.text("level")?),
            6 => Refusal::Plan(input.text("plan")?),
            7 => Refusal::Timeout,
            8 => Refusal::Kicked(input.text("reason")?),
            9 => Refusal::HostQuit,
            10 => Refusal::Left,
            11 => Refusal::Password {
                given: match input.u8("password given")? {
                    0 => false,
                    1 => true,
                    _ => {
                        return Err(WireError::Invalid {
                            what: "password given",
                        });
                    }
                },
            },
            12 => Refusal::InUse,
            13 => {
                let count = input.count("stance sets", MAX_STANCE_SETS)?;
                let mut sets = Vec::with_capacity(count);
                for _ in 0..count {
                    let name = input.text("stance set")?;
                    if name.len() > MAX_STANCE_NAME {
                        return Err(WireError::Limit {
                            what: "stance set",
                            len: name.len(),
                            max: MAX_STANCE_NAME,
                        });
                    }
                    sets.push((name, input.array("stance digest")?));
                }
                let more = match input.u8("more stance sets")? {
                    0 => false,
                    1 => true,
                    _ => {
                        return Err(WireError::Invalid {
                            what: "more stance sets",
                        });
                    }
                };
                Refusal::Stances { sets, more }
            }
            15 => Refusal::ClientMods {
                count: input.u16("client mods count")?,
            },
            16 => Refusal::RulesEdition {
                host: input.u64("host rules_edition")?,
                here: input.u64("client rules_edition")?,
            },
            17 => Refusal::SyncUnavailable,
            18 => {
                let mut read_list =
                    |what: &'static str| -> Result<Vec<(String, String)>, WireError> {
                        let count = input.count(what, MAX_COMBAT_MODES)?;
                        let mut modes = Vec::with_capacity(count);
                        for _ in 0..count {
                            let id = input.text("combat mode id")?;
                            if id.len() > MAX_COMBAT_MODE_ID {
                                return Err(WireError::Limit {
                                    what: "combat mode id",
                                    len: id.len(),
                                    max: MAX_COMBAT_MODE_ID,
                                });
                            }
                            let version = input.text("combat mode version")?;
                            if version.len() > MAX_COMBAT_MODE_VERSION {
                                return Err(WireError::Limit {
                                    what: "combat mode version",
                                    len: version.len(),
                                    max: MAX_COMBAT_MODE_VERSION,
                                });
                            }
                            modes.push((id, version));
                        }
                        Ok(modes)
                    };
                let host = read_list("host combat modes")?;
                let here = read_list("client combat modes")?;
                Refusal::CombatModes { host, here }
            }
            19 => {
                let ip = match input.u8("address family")? {
                    4 => IpAddr::from(input.array::<4>("IPv4 address")?),
                    6 => IpAddr::from(input.array::<16>("IPv6 address")?),
                    _ => {
                        return Err(WireError::Invalid {
                            what: "address family",
                        });
                    }
                };
                let port = input.u16("port")?;
                if port == 0 || ip.is_unspecified() || ip.is_multicast() {
                    return Err(WireError::Invalid {
                        what: "server address",
                    });
                }
                Refusal::Moved {
                    to: SocketAddr::new(ip, port),
                }
            }
            got => {
                return Err(WireError::Kind {
                    what: "refusal",
                    got,
                });
            }
        })
    }
}

impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Refusal::Protocol { host, here } => write!(
                f,
                "the host speaks network protocol {host}, this build speaks {here}"
            ),
            Refusal::Build { host, here } => {
                write!(f, "the host runs build {host}, this is build {here}")
            }
            Refusal::GameData { game, groups } if game == SERVER_MODS => match &groups[..] {
                [] => write!(
                    f,
                    "The server plays without mods, and your mods change the game. Take these mods out of your profile."
                ),
                mods => write!(
                    f,
                    "The server plays with these mods: {}. Your profile needs the same mods in the same versions and in the same order. It can have more mods only when they change nothing but pictures, sounds or screens.",
                    mods.join(", ")
                ),
            },
            Refusal::GameData { game, groups } => {
                // A group is a folder, a file at the data's root, a Steam
                // Workshop item (`workshop/<id>`, the items past the groups
                // a handshake carries in `workshop/later`), the mod profile
                // (`profile`), the WASM modules of the profile's mods
                // (`wasm`), what KOTOR 2 lends KOTOR's data
                // (`kotor2-lent`), or the folders that did not fit in the
                // groups (`more/data`).
                let named: Vec<String> = groups
                    .iter()
                    .map(|group| match group.strip_prefix("workshop/") {
                        Some("later") => "later Steam Workshop items".to_string(),
                        Some(id) => format!("Steam Workshop item {id}"),
                        None if group == "wasm" => "WASM code of the profile's mods".to_string(),
                        None if group == "additive_txi" => {
                            "additive TXI texture blending overrides".to_string()
                        }
                        None if group == "more/data" => "other game data".to_string(),
                        None if group == "profile" => "mod profile".to_string(),
                        None if group == "kotor2-lent" => {
                            "set of Force powers and feats from KOTOR 2".to_string()
                        }
                        None if group.contains('.') => group.clone(),
                        None => format!("{group} folder"),
                    })
                    .collect();
                let name = match game.as_str() {
                    "k1" => "KOTOR",
                    "tsl" => "KOTOR 2",
                    "ja" => "Jedi Academy",
                    other => other,
                };
                write!(f, "Your {name} files do not match the host's.")?;
                if let Some((last, rest)) = named.split_last() {
                    let list = if rest.is_empty() {
                        format!("The {last} differs.")
                    } else {
                        format!("The {} and {last} differ.", rest.join(", "))
                    };
                    write!(f, " {list}")?;
                }
                if groups.iter().any(|group| group == "kotor2-lent") {
                    write!(
                        f,
                        " KOTOR gets some Force powers and feats from KOTOR 2, so your active KOTOR 2 mods must match the host's too."
                    )?;
                }
                write!(
                    f,
                    " Check that you and the host have the same game files, the same mods and the same Steam Workshop items."
                )
            }
            Refusal::Full { seats } => write!(f, "the host's {seats} seats are all taken"),
            Refusal::Level(text) => {
                write!(f, "this machine builds another world than the host: {text}")
            }
            Refusal::Plan(text) => write!(f, "this machine cannot build the host's level: {text}"),
            Refusal::Timeout => write!(f, "no answer from the other side in time"),
            Refusal::Kicked(text) => write!(f, "removed by the host: {text}"),
            Refusal::HostQuit => write!(f, "the host ended the session"),
            Refusal::Left => write!(f, "the player left"),
            Refusal::Password { given: true } => write!(f, "wrong password"),
            Refusal::Password { given: false } => {
                write!(f, "the host asks for a password, and none was given")
            }
            Refusal::InUse => write!(
                f,
                "this player's seat is still played by a connection the host hears from"
            ),
            Refusal::Stances { sets, more } => {
                let names: Vec<&str> = sets.iter().map(|(name, _)| name.as_str()).collect();
                let tail = if *more { ", and more" } else { "" };
                write!(
                    f,
                    "the host plays Movie Duels stance sets this machine lacks or has with other frames: {}{tail}",
                    names.join(", ")
                )
            }
            Refusal::ClientMods { count } => {
                let noun = if *count == 1 { "mod" } else { "mods" };
                write!(
                    f,
                    "the host does not allow client-only mods, and this machine has {count} active client-only {noun}"
                )
            }
            Refusal::RulesEdition { host, here } => write!(
                f,
                "the host runs rulebook edition {host:016x}, this machine runs {here:016x}"
            ),
            Refusal::SyncUnavailable => write!(
                f,
                "the host is currently in active gameplay; mod sync is only available while the host is in the lobby or idle"
            ),
            Refusal::CombatModes { host, here } => {
                let format_list = |modes: &[(String, String)]| {
                    if modes.is_empty() {
                        "none".to_string()
                    } else {
                        modes
                            .iter()
                            .map(|(id, version)| format!("{id} ({version})"))
                            .collect::<Vec<_>>()
                            .join(", ")
                    }
                };
                write!(
                    f,
                    "the host build includes combat modes [{}], this build includes [{}]",
                    format_list(host),
                    format_list(here)
                )
            }
            Refusal::Moved { to } => {
                write!(f, "this player's character is on the server {to} now")
            }
        }
    }
}

/// A connection-less packet (section 9 of the design).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Handshake {
    /// Client to host, padded: "I would like to join".
    Hello { nonce: u64 },
    /// Host to client: a cookie that proves the client receives at its
    /// address, valid until `expiry` (host time, microseconds).
    Challenge {
        nonce: u64,
        expiry: u64,
        cookie: [u8; COOKIE_LEN],
    },
    /// Client to host, padded: the cookie back, the proof that it knows
    /// the host's join password (over the cookie: the password itself is
    /// never sent), and who it is.
    Connect {
        nonce: u64,
        expiry: u64,
        cookie: [u8; COOKIE_LEN],
        proof: Option<[u8; PROOF_LEN]>,
        credentials: Credentials,
    },
    /// Host to client: in, with this session id.
    Accept { nonce: u64, session: u64 },
    /// Host to client: not in, and why.
    Deny { nonce: u64, refusal: Refusal },
}

impl Handshake {
    /// The client's nonce, which every handshake packet carries.
    pub fn nonce(&self) -> u64 {
        match self {
            Handshake::Hello { nonce }
            | Handshake::Challenge { nonce, .. }
            | Handshake::Connect { nonce, .. }
            | Handshake::Accept { nonce, .. }
            | Handshake::Deny { nonce, .. } => *nonce,
        }
    }

    /// Whether this packet is padded to `MAX_DATAGRAM` (the requests).
    pub fn padded(&self) -> bool {
        matches!(self, Handshake::Hello { .. } | Handshake::Connect { .. })
    }

    /// The packet's bytes, `Hello` and `Connect` padded to
    /// `MAX_DATAGRAM`. Fails only when credentials are over their limits
    /// or do not fit one datagram.
    pub fn encode(&self) -> Result<Vec<u8>, WireError> {
        self.encode_as(PROTOCOL_VERSION)
    }

    /// `encode` with another protocol version in the prefix (probes play
    /// an old client with it).
    pub fn encode_as(&self, version: u16) -> Result<Vec<u8>, WireError> {
        let mut out = Vec::with_capacity(MAX_DATAGRAM);
        out.extend_from_slice(&MAGIC);
        put_u16(&mut out, version);
        match self {
            Handshake::Hello { nonce } => {
                out.push(kind::HELLO);
                put_u64(&mut out, *nonce);
            }
            Handshake::Challenge {
                nonce,
                expiry,
                cookie,
            } => {
                out.push(kind::CHALLENGE);
                put_u64(&mut out, *nonce);
                put_u64(&mut out, *expiry);
                out.extend_from_slice(cookie);
            }
            Handshake::Connect {
                nonce,
                expiry,
                cookie,
                proof,
                credentials,
            } => {
                out.push(kind::CONNECT);
                put_u64(&mut out, *nonce);
                put_u64(&mut out, *expiry);
                out.extend_from_slice(cookie);
                match proof {
                    Some(proof) => {
                        out.push(1);
                        out.extend_from_slice(proof);
                    }
                    None => out.push(0),
                }
                credentials.encode(&mut out)?;
            }
            Handshake::Accept { nonce, session } => {
                out.push(kind::ACCEPT);
                put_u64(&mut out, *nonce);
                put_u64(&mut out, *session);
            }
            Handshake::Deny { nonce, refusal } => {
                out.push(kind::DENY);
                put_u64(&mut out, *nonce);
                refusal.encode(&mut out);
            }
        }
        if out.len() > MAX_DATAGRAM {
            return Err(WireError::Oversized { len: out.len() });
        }
        if self.padded() {
            out.resize(MAX_DATAGRAM, 0);
        }
        Ok(out)
    }

    /// Decodes a handshake packet of this protocol version. A packet of
    /// another version is `WireError::Version` (read its prefix with
    /// `peek_prefix`); requests must be exactly `MAX_DATAGRAM` long, and
    /// their padding is not read.
    pub fn decode(bytes: &[u8]) -> Result<Handshake, WireError> {
        let prefix = peek_prefix(bytes)?;
        if prefix.version != PROTOCOL_VERSION {
            return Err(WireError::Version {
                got: prefix.version,
            });
        }
        let nonce = prefix.nonce;
        let mut input = Reader::new(&bytes[HANDSHAKE_PREFIX_LEN..]);
        let padded = matches!(prefix.kind, kind::HELLO | kind::CONNECT);
        if padded && bytes.len() != MAX_DATAGRAM {
            return Err(WireError::Unpadded { len: bytes.len() });
        }
        let packet = match prefix.kind {
            kind::HELLO => Handshake::Hello { nonce },
            kind::CHALLENGE => Handshake::Challenge {
                nonce,
                expiry: input.u64("expiry")?,
                cookie: input.array("cookie")?,
            },
            kind::CONNECT => Handshake::Connect {
                nonce,
                expiry: input.u64("expiry")?,
                cookie: input.array("cookie")?,
                proof: match input.u8("proof flag")? {
                    0 => None,
                    1 => Some(input.array("proof")?),
                    _ => return Err(WireError::Invalid { what: "proof flag" }),
                },
                credentials: Credentials::decode(&mut input)?,
            },
            kind::ACCEPT => Handshake::Accept {
                nonce,
                session: input.u64("session")?,
            },
            kind::DENY => Handshake::Deny {
                nonce,
                refusal: Refusal::decode(&mut input)?,
            },
            got => {
                return Err(WireError::Kind {
                    what: "handshake packet",
                    got,
                });
            }
        };
        if !padded {
            input.finish()?;
        }
        Ok(packet)
    }
}

/// The frozen first 15 bytes of a handshake packet of any version.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Prefix {
    pub version: u16,
    pub kind: u8,
    pub nonce: u64,
}

impl Prefix {
    /// Whether the packet is a request (`Hello` or `Connect`), which a
    /// host of any version may answer with `Refusal::Protocol`.
    pub fn is_request(&self) -> bool {
        matches!(self.kind, kind::HELLO | kind::CONNECT)
    }

    /// Whether the packet is a `Hello` (rate limited).
    pub fn is_hello(&self) -> bool {
        self.kind == kind::HELLO
    }
}

/// Reads the frozen prefix (magic, version, type, nonce).
pub fn peek_prefix(bytes: &[u8]) -> Result<Prefix, WireError> {
    if bytes.len() > MAX_DATAGRAM {
        return Err(WireError::Oversized { len: bytes.len() });
    }
    let mut input = Reader::new(bytes);
    if input.array::<4>("magic")? != MAGIC {
        return Err(WireError::Magic);
    }
    Ok(Prefix {
        version: input.u16("version")?,
        kind: input.u8("handshake type")?,
        nonce: input.u64("nonce")?,
    })
}
