//! The three component rows of Classic KOTOR combat and their byte encodings.
//!
//! `rtwp_actor` (component 0, 208 bytes, kept by the host only) holds a
//! character's round clock, action queue, and current-round blows.
//! `rtwp_hud_sync` (component 1, 32 bytes, sent to every player) holds the
//! replicated HUD state. `rtwp_party` (component 2, 48 bytes, kept by the host
//! only) holds the party's memory of the Enemy Sighted pause and door delay.
//! Every integer is encoded in little-endian byte order.

use sim_core::hooks::NO_ID;
use sim_core::{ComponentRow, RigidXform};

/// Local component index for `rtwp_actor`.
pub const COMP_ACTOR: u16 = 0;
/// Local component index for `rtwp_hud_sync`.
pub const COMP_HUD: u16 = 1;
/// Local component index for `rtwp_party`.
pub const COMP_PARTY: u16 = 2;

/// Component identifier for the per-character combat state row.
pub const COMP_ACTOR_ID: &str = "rtwp_actor";
/// Component identifier for the replicated HUD state row.
pub const COMP_HUD_ID: &str = "rtwp_hud_sync";
/// Component identifier for the per-area party memory row.
pub const COMP_PARTY_ID: &str = "rtwp_party";

/// First 4 bytes of a version 1 `rtwp_actor` row (192 bytes, without `item_id`).
const MAGIC_V1: u32 = u32::from_le_bytes(*b"RTW1");
/// First 4 bytes of a version 2 `rtwp_actor` row (208 bytes, with `item_id` per slot).
const MAGIC_V2: u32 = u32::from_le_bytes(*b"RTW2");
/// First 4 bytes of a version 3 `rtwp_actor` row (236 bytes, with a pending grenade throw).
const MAGIC_V3: u32 = u32::from_le_bytes(*b"RTW3");
/// First 4 bytes of a version 4 `rtwp_actor` row (240 bytes, with a pending item or grenade use).
const MAGIC_V4: u32 = u32::from_le_bytes(*b"RTW4");
/// First 4 bytes of every `rtwp_party` row.
const PARTY_MAGIC: u32 = u32::from_le_bytes(*b"RTP1");

/// Byte length of a version 1 `rtwp_actor` row.
pub const ACTOR_BYTES_V1: usize = 192;
/// Byte length of a version 2 `rtwp_actor` row.
pub const ACTOR_BYTES: usize = 208;
/// Byte length of a version 3 `rtwp_actor` row with a pending grenade throw.
pub const ACTOR_BYTES_V3: usize = 236;
/// Byte length of a version 4 `rtwp_actor` row with a pending item or grenade use.
pub const ACTOR_BYTES_V4: usize = 240;
/// Byte length of one `rtwp_hud_sync` row.
pub const HUD_BYTES: usize = 32;
/// Byte length of one `rtwp_party` row.
pub const PARTY_BYTES: usize = 48;
/// Number of queued action slots stored in one `rtwp_actor` row.
pub const QUEUE_SLOTS: usize = 4;
/// Maximum number of blows stored for one round in an `rtwp_actor` row.
pub const MOST_BLOWS: usize = 6;

const QUEUE_AT: usize = 40;
const SLOT_BYTES: usize = 16;
const BLOWS_AT: usize = QUEUE_AT + QUEUE_SLOTS * SLOT_BYTES;
const BLOW_BYTES: usize = 14;
const TAIL_AT: usize = BLOWS_AT + MOST_BLOWS * BLOW_BYTES;
const ITEM_IDS_AT: usize = ACTOR_BYTES_V1;

/// Bits of [`ActorState::flags`].
pub mod flags {
    /// A round is running, and `round_start_ms` records when it began.
    pub const IN_ROUND: u32 = 1 << 0;
    /// The character used its free item in this round.
    pub const FREE_ITEM_USED: u32 = 1 << 1;
    /// The character attacks its target again when its queue runs empty.
    pub const AUTO_ATTACK: u32 = 1 << 2;
    /// The mode gave the character a navigation goal.
    pub const NAV: u32 = 1 << 4;
    /// The character's round runs the front action of its NWScript queue.
    pub const FROM_SCRIPT: u32 = 1 << 5;
    /// A party member who is down and has already raised the Party Down pause.
    pub const DOWN_SEEN: u32 = 1 << 6;
    /// The walk that `NAV` stands for has started.
    pub const MOVED: u32 = 1 << 7;
    /// A toggle pause resumed during a zero-dt step, suppressing same-tick re-pause.
    pub const RESUMED_NOW: u32 = 1 << 8;
    /// The character initiated a Force Jump leap for its opening melee round.
    pub const FORCE_JUMP_PENDING: u32 = 1 << 9;
    /// A party member dropped to 25% vitality or less and raised the injured pause.
    pub const INJURED_SEEN: u32 = 1 << 10;
    /// The character's current target was alive on the previous tick.
    pub const TARGET_ALIVE: u32 = 1 << 11;
    /// A party member's blow on its current target dealt 0 damage and raised the pause.
    pub const INEFFECTIVE_SEEN: u32 = 1 << 12;
    /// A Force Jump leap has already been attempted against the current target.
    pub const FORCE_JUMP_TRIED: u32 = 1 << 13;
    /// Moving the leader by hand emptied the queue and cleared auto-attack.
    pub const MOVE_CANCELLED: u32 = 1 << 14;
    /// A party member's `IN_COMBAT` bit as it stood on the previous tick.
    pub const IN_COMBAT_SEEN: u32 = 1 << 15;
}

/// Wire flag bits packed in byte 1 of `rtwp_hud_sync`.
pub mod hud_flags {
    /// A combat round is currently running.
    pub const IN_ROUND: u8 = 1 << 0;
    /// The character keeps attacking when its queue runs empty.
    pub const AUTO_ATTACK: u8 = 1 << 1;
    /// The current game is KOTOR 2 rather than KOTOR 1.
    pub const TSL: u8 = 1 << 2;
    /// The character is closing distance to its target to attack.
    pub const CLOSING: u8 = 1 << 3;
    /// Manual movement emptied the character's action queue.
    pub const MOVE_CANCELLED: u8 = 1 << 4;
}

/// The party's memory of the Enemy Sighted pause and the door delay (`rtwp_party`, 48 bytes).
///
/// The party shares one memory by keeping a copy on every party member. The
/// newest copy by `written_ms` is authoritative so control swaps preserve it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct PartyMemory {
    /// Simulation timestamp when this memory was last written, in milliseconds.
    pub written_ms: u64,
    /// Whether the party saw an enemy recently and suppresses new Enemy Sighted pauses.
    pub enemy_seen: bool,
    /// Simulation time when `enemy_seen` expires if no enemy stays in view, in milliseconds.
    pub seen_until_ms: u64,
    /// Simulation time when the door-action pause delay ends, or 0 when inactive.
    pub door_until_ms: u64,
    /// Autopause reason held back by a door delay, or 0 for none.
    pub held_reason: u16,
    /// Simulation time when `held_reason` fires, in milliseconds.
    pub held_at_ms: u64,
    /// Host conversation counter seen on the previous tick, or `None` before the first tick.
    pub conversations: Option<u32>,
}

impl PartyMemory {
    const ENEMY_SEEN: u32 = 1 << 0;
    const HAS_CONVERSATIONS: u32 = 1 << 1;

    /// Encodes the party memory into its 48-byte little-endian layout.
    pub fn encode(&self) -> [u8; PARTY_BYTES] {
        let mut b = [0u8; PARTY_BYTES];
        let mut bits = if self.enemy_seen { Self::ENEMY_SEEN } else { 0 };
        if self.conversations.is_some() {
            bits |= Self::HAS_CONVERSATIONS;
        }
        b[0..4].copy_from_slice(&PARTY_MAGIC.to_le_bytes());
        b[4..8].copy_from_slice(&bits.to_le_bytes());
        b[8..16].copy_from_slice(&self.written_ms.to_le_bytes());
        b[16..24].copy_from_slice(&self.seen_until_ms.to_le_bytes());
        b[24..32].copy_from_slice(&self.door_until_ms.to_le_bytes());
        b[32..40].copy_from_slice(&self.held_at_ms.to_le_bytes());
        b[40..42].copy_from_slice(&self.held_reason.to_le_bytes());
        b[44..48].copy_from_slice(&self.conversations.unwrap_or(0).to_le_bytes());
        b
    }

    /// Decodes a 48-byte `rtwp_party` row, or returns `None` on wrong length or magic.
    pub fn decode(b: &[u8]) -> Option<Self> {
        let b: &[u8; PARTY_BYTES] = b.try_into().ok()?;
        if u32_at(b, 0) != PARTY_MAGIC {
            return None;
        }
        let bits = u32_at(b, 4);
        Some(PartyMemory {
            written_ms: u64_at(b, 8),
            enemy_seen: bits & Self::ENEMY_SEEN != 0,
            seen_until_ms: u64_at(b, 16),
            door_until_ms: u64_at(b, 24),
            held_at_ms: u64_at(b, 32),
            held_reason: u16_at(b, 40),
            conversations: (bits & Self::HAS_CONVERSATIONS != 0).then(|| u32_at(b, 44)),
        })
    }
}

impl ComponentRow for PartyMemory {
    const INDEX: u16 = COMP_PARTY;
    type Bytes = [u8; PARTY_BYTES];

    fn encode_row(&self) -> [u8; PARTY_BYTES] {
        self.encode()
    }

    fn decode_row(bytes: &[u8]) -> Option<Self> {
        Self::decode(bytes)
    }
}

/// Replicated HUD state for one character (`rtwp_hud_sync`, 32 bytes, schema v1).
///
/// Byte layout:
/// - byte `0`: schema version (1)
/// - byte `1`: [`hud_flags`] bitmask
/// - byte `2`: number of visible queued actions (`queue_len`)
/// - byte `3`: unlanded blows remaining in the current round (`blows_len`)
/// - bytes `4..8`: [`Slot::kind`] of each of the 4 visible queue slots
/// - bytes `8..16`: [`Slot::row`] of each of the 4 visible queue slots
/// - bytes `16..20`: current combat target entity ID
/// - bytes `20..24`: low 32 bits of the simulation timestamp when the round began
/// - bytes `24..26`: length of one combat round in milliseconds
/// - bytes `26..28`: total combat rounds fought
/// - bytes `28..32`: target entity ID of the front queue slot
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct HudSync {
    pub in_round: bool,
    pub auto_attack: bool,
    pub tsl: bool,
    pub closing: bool,
    pub move_cancelled: bool,
    pub queue_len: u8,
    pub blows_len: u8,
    pub slot_kinds: [u8; QUEUE_SLOTS],
    pub slot_rows: [u16; QUEUE_SLOTS],
    pub target: u32,
    pub round_start_ms: u32,
    pub round_ms: u16,
    pub rounds: u16,
    pub front_target: u32,
}

impl HudSync {
    const VERSION: u8 = 1;

    /// Packs the five boolean flags into the wire flag byte.
    #[inline]
    pub const fn flags_byte(&self) -> u8 {
        (if self.in_round {
            hud_flags::IN_ROUND
        } else {
            0
        }) | (if self.auto_attack {
            hud_flags::AUTO_ATTACK
        } else {
            0
        }) | (if self.tsl { hud_flags::TSL } else { 0 })
            | (if self.closing { hud_flags::CLOSING } else { 0 })
            | (if self.move_cancelled {
                hud_flags::MOVE_CANCELLED
            } else {
                0
            })
    }

    /// Encodes the HUD sync row into its 32-byte little-endian layout.
    pub fn encode(&self) -> [u8; HUD_BYTES] {
        let mut b = [0u8; HUD_BYTES];
        b[0] = Self::VERSION;
        b[1] = self.flags_byte();
        b[2] = self.queue_len;
        b[3] = self.blows_len;
        b[4..8].copy_from_slice(&self.slot_kinds);
        for (i, row) in self.slot_rows.iter().enumerate() {
            put(&mut b, 8 + i * 2, &row.to_le_bytes());
        }
        put(&mut b, 16, &self.target.to_le_bytes());
        put(&mut b, 20, &self.round_start_ms.to_le_bytes());
        put(&mut b, 24, &self.round_ms.to_le_bytes());
        put(&mut b, 26, &self.rounds.to_le_bytes());
        put(&mut b, 28, &self.front_target.to_le_bytes());
        b
    }

    /// Decodes a 32-byte schema v1 `rtwp_hud_sync` row.
    ///
    /// Returns `None` when `b` is shorter than 32 bytes or carries another
    /// schema version byte.
    pub fn decode(b: &[u8]) -> Option<Self> {
        if b.len() < HUD_BYTES || b[0] != Self::VERSION {
            return None;
        }
        let bits = b[1];
        Some(Self {
            in_round: bits & hud_flags::IN_ROUND != 0,
            auto_attack: bits & hud_flags::AUTO_ATTACK != 0,
            tsl: bits & hud_flags::TSL != 0,
            closing: bits & hud_flags::CLOSING != 0,
            move_cancelled: bits & hud_flags::MOVE_CANCELLED != 0,
            queue_len: b[2],
            blows_len: b[3],
            slot_kinds: [b[4], b[5], b[6], b[7]],
            slot_rows: [u16_at(b, 8), u16_at(b, 10), u16_at(b, 12), u16_at(b, 14)],
            target: u32_at(b, 16),
            round_start_ms: u32_at(b, 20),
            round_ms: u16_at(b, 24),
            rounds: u16_at(b, 26),
            front_target: u32_at(b, 28),
        })
    }
}

impl ComponentRow for HudSync {
    const INDEX: u16 = COMP_HUD;
    type Bytes = [u8; HUD_BYTES];

    fn encode_row(&self) -> [u8; HUD_BYTES] {
        self.encode()
    }

    fn decode_row(bytes: &[u8]) -> Option<Self> {
        Self::decode(bytes)
    }
}

/// Action kinds stored in [`Slot::kind`].
pub mod kind {
    pub const NONE: u8 = 0;
    /// A round of weapon attacks on the slot's target.
    pub const ATTACK: u8 = 1;
    /// A round of weapon attacks with the combat feat `row`.
    pub const FEAT: u8 = 2;
    /// The Force power `row` (`spells.2da`) on the target or point.
    pub const POWER: u8 = 3;
    /// An item of kind `row` (`consumable_kind`) on the target.
    pub const ITEM: u8 = 4;
    /// A walk or run to the stored point.
    pub const MOVE: u8 = 5;
    /// A switch to the other weapon set.
    pub const SWAP: u8 = 6;
    pub const LAST: u8 = SWAP;
}

/// One queued combat action in an [`ActorState`].
#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub struct Slot {
    pub kind: u8,
    pub flags: u8,
    pub row: u16,
    pub target: u32,
    /// Target point of a move or point-targeted power, in decimetres.
    pub point_dm: [i16; 3],
    /// Exact inventory item ID for `kind::ITEM` (0 means first item of `row`'s kind).
    pub item_id: u32,
}

/// Bits of [`Slot::flags`].
pub mod slot_flags {
    /// The mode queued the action itself to keep attacking.
    pub const AUTO: u8 = 1 << 0;
    /// The action came from the character's NWScript queue.
    pub const SCRIPT: u8 = 1 << 1;
    /// An item used from the inventory screen, eligible for the free item per round.
    pub const FREE: u8 = 1 << 2;
    /// A move ordered at a walk (`bRun` false).
    pub const WALK: u8 = 1 << 3;
}

impl Slot {
    /// Builds a basic attack queue slot targeting `target`.
    pub fn attack(target: u32) -> Self {
        Slot {
            kind: kind::ATTACK,
            target,
            ..Slot::default()
        }
    }

    /// Whether the action goes to [`Self::point_dm`]. A move or a power without
    /// a target always does. Any other action has zeros when it has no point.
    pub fn has_point(&self) -> bool {
        let needs_one = matches!(self.kind, kind::MOVE | kind::POWER) && self.target == NO_ID;
        needs_one || self.point_dm != [0; 3]
    }

    /// Returns the stored point converted from decimetres to metres.
    pub fn point_m(&self) -> [f32; 3] {
        self.point_dm.map(|dm| f32::from(dm) / 10.0)
    }

    /// Returns the arrival distance for a move slot in metres.
    ///
    /// A script-ordered move stores its range in centimetres in `row`. A
    /// player-ordered move stores 0 and walks to within 0.5 metres.
    pub fn range_m(&self) -> f32 {
        if self.row == 0 {
            0.5
        } else {
            f32::from(self.row) / 100.0
        }
    }
}

/// Converts a point in metres to whole decimetres clamped to the `i16` range.
pub fn to_dm(point_m: [f32; 3]) -> [i16; 3] {
    point_m.map(|m| {
        if m.is_finite() {
            (m * 10.0).clamp(-32_000.0, 32_000.0) as i16
        } else {
            0
        }
    })
}

/// One pre-rolled attack of the current round, delivered at `due_ms`.
#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub struct Blow {
    /// Milliseconds after the round started when the blow lands.
    pub due_ms: u16,
    /// Damage after mitigation, in whole points.
    pub damage: i16,
    pub roll_bonus: i16,
    pub defense: u8,
    /// Outcome code passed to `DealCombatBlow`.
    pub outcome: u8,
    pub d20: u8,
    pub damage_type: u8,
    pub flags: u8,
    /// 0 for the main hand and 1 for the off hand.
    pub hand: u8,
    pub shield_drain: u16,
}

/// Bits of [`Blow::flags`].
pub mod blow_bits {
    pub const CRIT: u8 = 1 << 0;
    /// First main-hand landed hit of Critical Strike or Sniper Shot.
    pub const STUN: u8 = 1 << 1;
    pub const SNEAK: u8 = 1 << 2;
    /// First main-hand critical hit of KOTOR 2 Power Attack or Power Blast.
    pub const KNOCKBACK: u8 = 1 << 3;
    /// A deflected blaster bolt that cleared the reflection margin.
    pub const REFLECTED: u8 = 1 << 4;
    /// A landed blow reduced to 0 damage by immunity, shield, or damage reduction.
    pub const INEFFECTIVE: u8 = 1 << 5;
    /// First attack of the combat round.
    pub const FIRST_ATTACK: u8 = 1 << 6;
    /// A reflected blaster bolt returning toward its original shooter.
    pub const REFLECT_IMPACT: u8 = 1 << 7;
}

/// The [`PendingItem::item_kind`] of a grenade
/// (`mod_abi::sim_v7::consumable_kind::GRENADE`).
const GRENADE: u8 = 4;

/// A Classic consumable use or grenade throw waiting for its impact or release moment.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct PendingItem {
    /// Simulation timestamp when the effect applies or the grenade spawns, in milliseconds.
    pub due_ms: u64,
    /// Target entity ID for the item or grenade.
    pub target: u32,
    /// Inventory item ID to deduct when the threshold is reached.
    pub item_id: u32,
    /// `spells.2da` row of the item or grenade.
    pub spell_row: u16,
    /// Consumable category (`mod_abi::sim_v7::consumable_kind`).
    pub item_kind: u8,
    /// Fallback target position in metres encoded as IEEE-754 `f32` bits.
    pub at_bits: [u32; 3],
}

impl PendingItem {
    /// Whether it goes to [`Self::at`]. A grenade always does. An item that is
    /// used on somebody has zeros.
    fn has_point(&self) -> bool {
        self.item_kind == GRENADE || self.at_bits != [0; 3]
    }

    /// Decodes the fallback target position in metres.
    #[inline]
    pub fn at(&self) -> [f32; 3] {
        self.at_bits.map(f32::from_bits)
    }
}

/// Encoded byte buffer for an `rtwp_actor` row.
///
/// Rows without a pending item use the 208-byte version 2 layout.
/// Rows with a pending item or grenade use the 240-byte version 4 layout.
#[derive(Clone, Copy, Debug)]
pub enum ActorRowBytes {
    V2([u8; ACTOR_BYTES]),
    V4([u8; ACTOR_BYTES_V4]),
}

impl AsRef<[u8]> for ActorRowBytes {
    #[inline]
    fn as_ref(&self) -> &[u8] {
        match self {
            Self::V2(bytes) => bytes,
            Self::V4(bytes) => bytes,
        }
    }
}

/// Per-character Classic combat state stored in `rtwp_actor` (208 bytes, or 240 bytes while an item or grenade use is pending).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct ActorState {
    pub flags: u32,
    /// Low 16 bits of the conversation counter when the current round began.
    pub round_conversations: u16,
    pub round_start_ms: u64,
    /// Earliest simulation timestamp when the character may start its next round.
    pub next_round_ms: u64,
    /// Current target entity ID, or `NO_ID`.
    pub target: u32,
    /// Melee opponent entity ID used for the 1.5-second stagger.
    pub engaged_with: u32,
    /// Target entity ID of the current round's blows.
    pub round_target: u32,
    pub rounds: u16,
    pub queue_len: u8,
    pub blows_len: u8,
    pub queue: [Slot; QUEUE_SLOTS],
    pub blows: [Blow; MOST_BLOWS],
    /// 0 for KOTOR 1 and 1 for KOTOR 2.
    pub game: u8,
    /// Action kind of the currently executing round.
    pub round_kind: u8,
    /// Number of ticks waited for an ordered walk to start moving.
    pub nav_wait: u8,
    /// Compact 1-byte active feat code for the current round.
    pub round_feat: u8,
    /// Pending item use or grenade throw awaiting its impact or release frame.
    pub pending_item: Option<PendingItem>,
}

impl ActorState {
    /// Creates an empty Classic combat state for `game` (0 for KOTOR 1, 1 for KOTOR 2).
    pub fn new(game: u8) -> Self {
        ActorState {
            flags: 0,
            round_conversations: 0,
            round_start_ms: 0,
            next_round_ms: 0,
            target: NO_ID,
            engaged_with: NO_ID,
            round_target: NO_ID,
            rounds: 0,
            queue_len: 0,
            blows_len: 0,
            queue: [Slot::default(); QUEUE_SLOTS],
            blows: [Blow::default(); MOST_BLOWS],
            game,
            round_kind: kind::NONE,
            nav_wait: 0,
            round_feat: 0,
            pending_item: None,
        }
    }

    /// Returns whether every bit in `flag` is set on this character.
    #[inline]
    pub fn has(&self, flag: u32) -> bool {
        self.flags & flag != 0
    }

    /// Sets or clears the bits in `flag`.
    #[inline]
    pub fn set(&mut self, flag: u32, on: bool) {
        if on {
            self.flags |= flag;
        } else {
            self.flags &= !flag;
        }
    }

    /// Returns the front action of the queue, if any.
    #[inline]
    pub fn front(&self) -> Option<Slot> {
        (self.queue_len > 0).then(|| self.queue[0])
    }

    /// Appends `slot` to the queue.
    ///
    /// Returns `false` when the 4-slot queue is full or `slot.kind` is empty
    /// or out of range.
    pub fn push(&mut self, slot: Slot) -> bool {
        let len = usize::from(self.queue_len);
        if len >= QUEUE_SLOTS || slot.kind == kind::NONE || slot.kind > kind::LAST {
            return false;
        }
        self.queue[len] = slot;
        self.queue_len += 1;
        true
    }

    /// Removes the action at `index` and shifts subsequent slots forward.
    pub fn cancel(&mut self, index: usize) -> Option<Slot> {
        let len = usize::from(self.queue_len);
        if index >= len {
            return None;
        }
        let removed = self.queue[index];
        self.queue.copy_within(index + 1..len, index);
        self.queue[len - 1] = Slot::default();
        self.queue_len -= 1;
        Some(removed)
    }

    /// Removes and returns the front action of the queue.
    pub fn pop(&mut self) -> Option<Slot> {
        self.cancel(0)
    }

    /// Empties all 4 queue slots.
    pub fn clear_queue(&mut self) {
        self.queue = [Slot::default(); QUEUE_SLOTS];
        self.queue_len = 0;
    }

    /// Empties the queue, clears the target, and disables automatic attacks.
    pub fn clear_all(&mut self) {
        self.clear_queue();
        self.target = NO_ID;
        self.set(flags::AUTO_ATTACK, false);
    }

    /// Replaces the queue with a move order to `point_dm` and turns off automatic attacks.
    pub fn move_to(&mut self, point_dm: [i16; 3]) {
        self.clear_queue();
        self.set(flags::AUTO_ATTACK, false);
        self.push(Slot {
            kind: kind::MOVE,
            point_dm,
            ..Slot::default()
        });
    }

    /// Drops leading automatic or script-queued actions so a player order runs next.
    ///
    /// Returns `true` when at least one slot was removed.
    pub fn drop_auto(&mut self) -> bool {
        let mut dropped = false;
        while self
            .front()
            .is_some_and(|slot| slot.flags & (slot_flags::AUTO | slot_flags::SCRIPT) != 0)
        {
            self.pop();
            self.set(flags::NAV | flags::MOVED, false);
            dropped = true;
        }
        dropped
    }

    /// Returns whether the queue holds at least one player-queued command.
    pub fn has_player_queue(&self) -> bool {
        let len = usize::from(self.queue_len).min(QUEUE_SLOTS);
        self.queue[..len]
            .iter()
            .any(|slot| slot.flags & (slot_flags::AUTO | slot_flags::SCRIPT) == 0)
    }

    /// Marks that the mode just issued a navigation goal for this character.
    pub fn start_nav(&mut self) {
        self.set(flags::NAV, true);
        self.set(flags::MOVED, false);
        self.nav_wait = 0;
    }

    /// Tracks whether an ordered walk is still running, giving up after `patience` ticks.
    pub fn follow_nav_with_patience(&mut self, moving: bool, patience: u8) {
        if !self.has(flags::NAV) {
            return;
        }
        if moving {
            self.set(flags::MOVED, true);
            self.nav_wait = 0;
        } else if self.has(flags::MOVED) || self.nav_wait >= patience {
            self.set(flags::NAV | flags::MOVED, false);
            self.nav_wait = 0;
        } else {
            self.nav_wait += 1;
        }
    }

    /// Encodes the character state into its 208-byte version 2 layout.
    pub fn encode(&self) -> [u8; ACTOR_BYTES] {
        let mut b = [0u8; ACTOR_BYTES];
        put(&mut b, 0, &MAGIC_V2.to_le_bytes());
        put(&mut b, 4, &(self.flags as u16).to_le_bytes());
        put(&mut b, 6, &self.round_conversations.to_le_bytes());
        put(&mut b, 8, &self.round_start_ms.to_le_bytes());
        put(&mut b, 16, &self.next_round_ms.to_le_bytes());
        put(&mut b, 24, &self.target.to_le_bytes());
        put(&mut b, 28, &self.engaged_with.to_le_bytes());
        put(&mut b, 32, &self.round_target.to_le_bytes());
        put(&mut b, 36, &self.rounds.to_le_bytes());
        b[38] = self.queue_len;
        b[39] = self.blows_len;
        for (i, slot) in self.queue.iter().enumerate() {
            let at = QUEUE_AT + i * SLOT_BYTES;
            b[at] = slot.kind;
            b[at + 1] = slot.flags;
            put(&mut b, at + 2, &slot.row.to_le_bytes());
            put(&mut b, at + 4, &slot.target.to_le_bytes());
            for (j, dm) in slot.point_dm.iter().enumerate() {
                put(&mut b, at + 8 + j * 2, &dm.to_le_bytes());
            }
            put(&mut b, ITEM_IDS_AT + i * 4, &slot.item_id.to_le_bytes());
        }
        for (i, blow) in self.blows.iter().enumerate() {
            let at = BLOWS_AT + i * BLOW_BYTES;
            put(&mut b, at, &blow.due_ms.to_le_bytes());
            put(&mut b, at + 2, &blow.damage.to_le_bytes());
            put(&mut b, at + 4, &blow.roll_bonus.to_le_bytes());
            b[at + 6] = blow.defense;
            b[at + 7] = blow.outcome;
            b[at + 8] = blow.d20;
            b[at + 9] = blow.damage_type;
            b[at + 10] = blow.flags;
            b[at + 11] = blow.hand;
            put(&mut b, at + 12, &blow.shield_drain.to_le_bytes());
        }
        b[TAIL_AT] = self.game;
        b[TAIL_AT + 1] = self.round_kind;
        b[TAIL_AT + 2] = self.nav_wait;
        b[TAIL_AT + 3] = self.round_feat;
        b
    }

    /// Encodes the character state into its version 2 (208-byte) or version 4
    /// (240-byte) byte buffer.
    pub fn encode_bytes(&self) -> ActorRowBytes {
        let base = self.encode();
        let Some(pending) = self.pending_item else {
            return ActorRowBytes::V2(base);
        };
        let mut b = [0u8; ACTOR_BYTES_V4];
        b[..ACTOR_BYTES].copy_from_slice(&base);
        put(&mut b, 0, &MAGIC_V4.to_le_bytes());
        put(&mut b, ACTOR_BYTES, &pending.due_ms.to_le_bytes());
        put(&mut b, ACTOR_BYTES + 8, &pending.target.to_le_bytes());
        put(&mut b, ACTOR_BYTES + 12, &pending.spell_row.to_le_bytes());
        b[ACTOR_BYTES + 14] = pending.item_kind;
        for (i, bits) in pending.at_bits.iter().enumerate() {
            put(&mut b, ACTOR_BYTES + 16 + i * 4, &bits.to_le_bytes());
        }
        put(&mut b, ACTOR_BYTES + 28, &pending.item_id.to_le_bytes());
        ActorRowBytes::V4(b)
    }

    /// Decodes a version 1 (192-byte), version 2 (208-byte), version 3
    /// (236-byte), or version 4 (240-byte) `rtwp_actor` row.
    pub fn decode(b: &[u8]) -> Option<Self> {
        if b.len() < ACTOR_BYTES_V1 {
            return None;
        }
        let magic = u32_at(b, 0);
        let (has_item_ids, pending_ver) = if magic == MAGIC_V4 && b.len() >= ACTOR_BYTES_V4 {
            (true, 4u8)
        } else if magic == MAGIC_V3 && b.len() >= ACTOR_BYTES_V3 {
            (true, 3u8)
        } else if magic == MAGIC_V2 && b.len() >= ACTOR_BYTES {
            (true, 0u8)
        } else if magic == MAGIC_V1 {
            (false, 0u8)
        } else {
            return None;
        };
        let mut s = ActorState::new(b[TAIL_AT]);
        s.flags = u32::from(u16_at(b, 4));
        s.round_conversations = u16_at(b, 6);
        s.round_start_ms = u64_at(b, 8);
        s.next_round_ms = u64_at(b, 16);
        s.target = u32_at(b, 24);
        s.engaged_with = u32_at(b, 28);
        s.round_target = u32_at(b, 32);
        s.rounds = u16_at(b, 36);
        s.queue_len = b[38].min(QUEUE_SLOTS as u8);
        s.blows_len = b[39].min(MOST_BLOWS as u8);
        for (i, slot) in s.queue.iter_mut().enumerate() {
            let at = QUEUE_AT + i * SLOT_BYTES;
            *slot = Slot {
                kind: b[at],
                flags: b[at + 1],
                row: u16_at(b, at + 2),
                target: u32_at(b, at + 4),
                point_dm: [0, 1, 2].map(|j| u16_at(b, at + 8 + j * 2) as i16),
                item_id: if has_item_ids {
                    u32_at(b, ITEM_IDS_AT + i * 4)
                } else {
                    0
                },
            };
        }
        for (i, blow) in s.blows.iter_mut().enumerate() {
            let at = BLOWS_AT + i * BLOW_BYTES;
            *blow = Blow {
                due_ms: u16_at(b, at),
                damage: u16_at(b, at + 2) as i16,
                roll_bonus: u16_at(b, at + 4) as i16,
                defense: b[at + 6],
                outcome: b[at + 7],
                d20: b[at + 8],
                damage_type: b[at + 9],
                flags: b[at + 10],
                hand: b[at + 11],
                shield_drain: u16_at(b, at + 12),
            };
        }
        s.round_kind = b[TAIL_AT + 1];
        s.nav_wait = b[TAIL_AT + 2];
        s.round_feat = b[TAIL_AT + 3];
        if pending_ver == 4 {
            s.pending_item = Some(PendingItem {
                due_ms: u64_at(b, ACTOR_BYTES),
                target: u32_at(b, ACTOR_BYTES + 8),
                item_id: u32_at(b, ACTOR_BYTES + 28),
                spell_row: u16_at(b, ACTOR_BYTES + 12),
                item_kind: b[ACTOR_BYTES + 14],
                at_bits: [
                    u32_at(b, ACTOR_BYTES + 16),
                    u32_at(b, ACTOR_BYTES + 20),
                    u32_at(b, ACTOR_BYTES + 24),
                ],
            });
        } else if pending_ver == 3 {
            s.pending_item = Some(PendingItem {
                due_ms: u64_at(b, ACTOR_BYTES),
                target: u32_at(b, ACTOR_BYTES + 8),
                item_id: 0,
                spell_row: u16_at(b, ACTOR_BYTES + 12),
                item_kind: GRENADE,
                at_bits: [
                    u32_at(b, ACTOR_BYTES + 16),
                    u32_at(b, ACTOR_BYTES + 20),
                    u32_at(b, ACTOR_BYTES + 24),
                ],
            });
        }
        Some(s)
    }
}

/// Moves the places of an encoded `rtwp_actor` row along `way`: the points of
/// its queued moves and powers, and where a pending throw goes. It returns
/// `false` and leaves the row as it is when a point no longer fits into the
/// `i16` that it is stored in.
pub fn rebase_actor_row(row: &mut Vec<u8>, way: RigidXform) -> bool {
    let Some(mut state) = ActorState::decode(row) else {
        return true;
    };
    for slot in state.queue.iter_mut().filter(|slot| slot.has_point()) {
        // A decimetre is stored for its middle.
        let mm = slot.point_dm.map(|dm| i64::from(dm) * 100 + 50);
        let moved: [i64; 3] = match way.turns() {
            false => std::array::from_fn(|axis| mm[axis].saturating_add(way.delta_mm[axis])),
            true => (way.apply_metres(mm.map(|mm| mm as f32 / 1000.0)))
                .map(|metres| (f64::from(metres) * 1000.0).floor() as i64),
        };
        for (dm, mm) in slot.point_dm.iter_mut().zip(moved) {
            let Ok(moved) = i16::try_from(mm.div_euclid(100)) else {
                return false;
            };
            *dm = moved;
        }
        if !slot.has_point() {
            // Zeros would now say that the point is not known. One decimetre
            // above it is close enough.
            slot.point_dm[2] = 1;
        }
    }
    if let Some(item) = &mut state.pending_item
        && item.has_point()
    {
        item.at_bits = way.apply_metres(item.at()).map(f32::to_bits);
    }
    row.clear();
    row.extend_from_slice(state.encode_bytes().as_ref());
    true
}

impl ComponentRow for ActorState {
    const INDEX: u16 = COMP_ACTOR;
    type Bytes = ActorRowBytes;

    fn encode_row(&self) -> ActorRowBytes {
        self.encode_bytes()
    }

    fn decode_row(bytes: &[u8]) -> Option<Self> {
        Self::decode(bytes)
    }
}

fn put(b: &mut [u8], at: usize, bytes: &[u8]) {
    b[at..at + bytes.len()].copy_from_slice(bytes);
}

#[inline]
fn u16_at(b: &[u8], at: usize) -> u16 {
    u16::from_le_bytes([b[at], b[at + 1]])
}

#[inline]
fn u32_at(b: &[u8], at: usize) -> u32 {
    u32::from_le_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]])
}

#[inline]
fn u64_at(b: &[u8], at: usize) -> u64 {
    u64::from(u32_at(b, at)) | (u64::from(u32_at(b, at + 4)) << 32)
}
