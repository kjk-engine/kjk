//! The three components of the mod and their byte layouts.
//!
//! `rtwp_actor` (component 0, at most 192 bytes, kept by the host only)
//! holds a character's round clock, its action queue and the blows of its
//! current round. `rtwp_hud_sync` (component 1, 32 bytes, sent to every
//! player) holds what the HUD shows. `rtwp_party` (component 2, 48 bytes,
//! kept by the host only) holds the party's memory of the Enemy Sighted
//! pause and of the door delay (`PartyMemory`). Every number is
//! little-endian.
//!
//! A character has an `rtwp_actor` row only while classic combat is on. The
//! module creates the rows when the mode turns on and removes them when it
//! turns off, so a row tells every hook that the mode is on.

use combat_api::ComponentRow;
use mod_abi::NO_ID;

use crate::Rules;
use crate::host::Host;

pub const COMP_ACTOR: u16 = 0;
pub const COMP_HUD: u16 = 1;
pub const COMP_PARTY: u16 = 2;

/// The first 4 bytes of a version 1 `rtwp_actor` row (192 bytes, no `item_id`).
const MAGIC_V1: u32 = u32::from_le_bytes(*b"RTW1");
/// The first 4 bytes of a version 2 `rtwp_actor` row (208 bytes, with `item_id` per slot).
const MAGIC_V2: u32 = u32::from_le_bytes(*b"RTW2");

pub const ACTOR_BYTES_V1: usize = 192;
pub const ACTOR_BYTES: usize = 208;
pub const HUD_BYTES: usize = 32;
pub const QUEUE_SLOTS: usize = 4;
pub const MOST_BLOWS: usize = 6;

const QUEUE_AT: usize = 40;
const SLOT_BYTES: usize = 16;
const BLOWS_AT: usize = QUEUE_AT + QUEUE_SLOTS * SLOT_BYTES;
const BLOW_BYTES: usize = 14;
const TAIL_AT: usize = BLOWS_AT + MOST_BLOWS * BLOW_BYTES;
const ITEM_IDS_AT: usize = ACTOR_BYTES_V1;

/// Bits of [`ActorState::flags`].
pub mod flags {
    /// A round is running. `round_start_ms` says when it began.
    pub const IN_ROUND: u32 = 1 << 0;
    /// The character used its free item in this round.
    pub const FREE_ITEM_USED: u32 = 1 << 1;
    /// The character attacks its target again when its queue runs empty.
    /// Clear All and moving by hand turn it off.
    pub const AUTO_ATTACK: u32 = 1 << 2;
    // Bit 3 is unused. It marked a hostile character that had paused the
    // game, before the Enemy Sighted pause became one check for the whole
    // party (`sighted`). A row from an older save may still have it set,
    // and nothing reads it.
    /// The module gave the character a navigation goal.
    pub const NAV: u32 = 1 << 4;
    /// The character's round runs the front action of its NWScript queue.
    pub const FROM_SCRIPT: u32 = 1 << 5;
    /// A party member who is down and already paused the game.
    pub const DOWN_SEEN: u32 = 1 << 6;
    /// The walk that `NAV` stands for has started.
    pub const MOVED: u32 = 1 << 7;
    /// A toggle pause just resumed during a paused zero-dt step; suppresses
    /// the same-tick re-dispatch in `Stage::ModCombat` from re-pausing.
    pub const RESUMED_NOW: u32 = 1 << 8;
    /// The actor initiated a Force Jump leap; its opening melee round gains
    /// Force Jump attack/damage bonuses and Sneak Attack eligibility.
    pub const FORCE_JUMP_PENDING: u32 = 1 << 9;
    /// A party member dropped to <= 25% HP and already raised the injured
    /// autopause trigger until healed above 25%.
    pub const INJURED_SEEN: u32 = 1 << 10;
    /// A Force Jump leap has already been attempted against the current target
    /// so an obstructed/aborted leap never re-triggers in a loop.
    pub const FORCE_JUMP_TRIED: u32 = 1 << 13;
    /// The player walked the leader by hand and so emptied its queue. The
    /// HUD then shows KOTOR's "Player moving. Cancelling combat actions."
    /// The next order clears it.
    pub const MOVE_CANCELLED: u32 = 1 << 14;
    /// The actor's current `target` was alive on the previous tick, used to
    /// detect Target Defeated autopause transitions.
    pub const TARGET_ALIVE: u32 = 1 << 11;
    /// A party member's blow on its current target dealt no damage and
    /// already raised the Weapon Ineffective autopause trigger. It clears
    /// when the character starts fighting another target.
    pub const INEFFECTIVE_SEEN: u32 = 1 << 12;
    /// A party member's combat bit (`combatant_flags::IN_COMBAT`) as it was
    /// on the previous step. The Enemy Sighted pause notices when it turns
    /// off (`sighted`).
    pub const IN_COMBAT_SEEN: u32 = 1 << 15;
}

/// The first 4 bytes of every `rtwp_party` row.
const PARTY_MAGIC: u32 = u32::from_le_bytes(*b"RTP1");
pub const PARTY_BYTES: usize = 48;

/// The party's memory of the Enemy Sighted pause and of the door delay. The
/// party shares one memory. A copy is kept on every party member, so the
/// memory stays when the player takes control of another member. The
/// newest copy counts (`written_ms`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct PartyMemory {
    /// When the memory was last written (ms).
    pub written_ms: u64,
    /// Whether the party saw an enemy recently. While it is set, no new
    /// enemy pauses the game.
    pub enemy_seen: bool,
    /// When `enemy_seen` turns off if no enemy is in view by then (ms).
    pub seen_until_ms: u64,
    /// When the delay that a door action began ends (ms). 0 for none.
    pub door_until_ms: u64,
    /// A pause that the door delay holds back (an `autopause` reason), and
    /// when it fires. 0 for none.
    pub held_reason: u16,
    pub held_at_ms: u64,
    /// The conversation count (`CombatStepCtx::conversations`) on the last
    /// step, or `None` before the first step. A new count means that a
    /// conversation started since then.
    pub conversations: Option<u32>,
}

impl PartyMemory {
    const ENEMY_SEEN: u32 = 1 << 0;
    const HAS_CONVERSATIONS: u32 = 1 << 1;

    pub fn encode(&self) -> [u8; PARTY_BYTES] {
        let mut b = [0u8; PARTY_BYTES];
        let mut flags = if self.enemy_seen { Self::ENEMY_SEEN } else { 0 };
        if self.conversations.is_some() {
            flags |= Self::HAS_CONVERSATIONS;
        }
        b[0..4].copy_from_slice(&PARTY_MAGIC.to_le_bytes());
        b[4..8].copy_from_slice(&flags.to_le_bytes());
        b[8..16].copy_from_slice(&self.written_ms.to_le_bytes());
        b[16..24].copy_from_slice(&self.seen_until_ms.to_le_bytes());
        b[24..32].copy_from_slice(&self.door_until_ms.to_le_bytes());
        b[32..40].copy_from_slice(&self.held_at_ms.to_le_bytes());
        b[40..42].copy_from_slice(&self.held_reason.to_le_bytes());
        b[44..48].copy_from_slice(&self.conversations.unwrap_or(0).to_le_bytes());
        b
    }

    pub fn decode(b: &[u8]) -> Option<Self> {
        let b: &[u8; PARTY_BYTES] = b.try_into().ok()?;
        let u32_at = |at: usize| u32::from_le_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]]);
        let u64_at = |at: usize| u64::from(u32_at(at)) | u64::from(u32_at(at + 4)) << 32;
        if u32_at(0) != PARTY_MAGIC {
            return None;
        }
        Some(PartyMemory {
            written_ms: u64_at(8),
            enemy_seen: u32_at(4) & Self::ENEMY_SEEN != 0,
            seen_until_ms: u64_at(16),
            door_until_ms: u64_at(24),
            held_at_ms: u64_at(32),
            held_reason: u16::from_le_bytes([b[40], b[41]]),
            conversations: (u32_at(4) & Self::HAS_CONVERSATIONS != 0).then(|| u32_at(44)),
        })
    }

    /// The newest copy among the party members of `others` (id and side
    /// bits), or an empty memory.
    pub fn read(host: &Host<'_>, others: &[(u32, u16)]) -> Self {
        let mut newest: Option<Self> = None;
        for &(id, _) in party(others) {
            if let Some(memory) = host.read_row::<Self>(id)
                && newest.is_none_or(|old| memory.written_ms >= old.written_ms)
            {
                newest = Some(memory);
            }
        }
        newest.unwrap_or(PartyMemory::default())
    }

    /// Writes the memory, stamped `now`, on every party member of `others`
    /// when it differs from `before`.
    pub fn write(mut self, host: &mut Host<'_>, before: &Self, others: &[(u32, u16)], now: u64) {
        if self == *before {
            return;
        }
        self.written_ms = now;
        for &(id, _) in party(others) {
            host.write_row(id, &self);
        }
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

/// Replicated HUD state for one character (`rtwp_hud_sync`, 32 bytes).
///
/// | Bytes | Field |
/// | --- | --- |
/// | 0 | version, 1 |
/// | 1 | bits: 1 in a round, 2 keeps attacking, 4 KOTOR 2, 8 runs to its target to attack, 16 moving by hand emptied the queue |
/// | 2 | queued actions |
/// | 3 | blows not yet dealt |
/// | 4..8 | the kind of each queue slot |
/// | 8..16 | the row of each queue slot |
/// | 16..20 | the target |
/// | 20..24 | when the round began, the low 32 bits of the sim time |
/// | 24..26 | the length of a round in milliseconds |
/// | 26..28 | rounds fought |
/// | 28..32 | the target of the front slot |
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct HudSync {
    pub flags: u8,
    pub queue_len: u8,
    pub blows_len: u8,
    pub slot_kinds: [u8; QUEUE_SLOTS],
    pub slot_rows: [u16; QUEUE_SLOTS],
    pub target: u32,
    pub round_start_lo: u32,
    pub round_ms: u16,
    pub rounds: u16,
    pub front_target: u32,
}

impl HudSync {
    const VERSION: u8 = 1;

    pub fn encode(&self) -> [u8; HUD_BYTES] {
        let mut b = [0u8; HUD_BYTES];
        b[0] = Self::VERSION;
        b[1] = self.flags;
        b[2] = self.queue_len;
        b[3] = self.blows_len;
        b[4..8].copy_from_slice(&self.slot_kinds);
        for (i, row) in self.slot_rows.iter().enumerate() {
            put(&mut b, 8 + i * 2, &row.to_le_bytes());
        }
        put(&mut b, 16, &self.target.to_le_bytes());
        put(&mut b, 20, &self.round_start_lo.to_le_bytes());
        put(&mut b, 24, &self.round_ms.to_le_bytes());
        put(&mut b, 26, &self.rounds.to_le_bytes());
        put(&mut b, 28, &self.front_target.to_le_bytes());
        b
    }

    pub fn decode(b: &[u8]) -> Option<Self> {
        let b: &[u8; HUD_BYTES] = b.try_into().ok()?;
        if b[0] != Self::VERSION {
            return None;
        }
        Some(Self {
            flags: b[1],
            queue_len: b[2],
            blows_len: b[3],
            slot_kinds: [b[4], b[5], b[6], b[7]],
            slot_rows: [u16_at(b, 8), u16_at(b, 10), u16_at(b, 12), u16_at(b, 14)],
            target: u32_at(b, 16),
            round_start_lo: u32_at(b, 20),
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

/// The party members among `others` (id and side bits).
fn party(others: &[(u32, u16)]) -> impl Iterator<Item = &(u32, u16)> {
    others
        .iter()
        .filter(|(_, side)| side & mod_abi::sim_v7::combatant_flags::PARTY != 0)
}

/// What a queue slot holds ([`Slot::kind`]).
pub mod kind {
    pub const NONE: u8 = 0;
    /// A round of weapon attacks on the slot's target.
    pub const ATTACK: u8 = 1;
    /// A round of weapon attacks with the combat feat `row`.
    pub const FEAT: u8 = 2;
    /// The Force power `row` (`spells.2da`) on the target or the point.
    pub const POWER: u8 = 3;
    /// An item of the kind `row` (`consumable_kind`) on the target.
    pub const ITEM: u8 = 4;
    /// A walk or run to the point.
    pub const MOVE: u8 = 5;
    /// A switch to the other weapon set.
    pub const SWAP: u8 = 6;
    pub const LAST: u8 = SWAP;
}

/// One action in the queue.
#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub struct Slot {
    pub kind: u8,
    pub flags: u8,
    pub row: u16,
    pub target: u32,
    /// The point of a move or a power, in decimetres.
    pub point_dm: [i16; 3],
    /// The exact inventory item ID for `kind::ITEM` (`0` = first item of `row`'s kind).
    pub item_id: u32,
}

/// Bits of [`Slot::flags`].
pub mod slot_flags {
    /// The module queued the action itself, to keep attacking.
    pub const AUTO: u8 = 1 << 0;
    /// The action comes from the character's NWScript queue.
    pub const SCRIPT: u8 = 1 << 1;
    /// An item used from the inventory screen. It does not take the
    /// character's round, but a character uses one such item per round
    /// (spec section 1.3).
    pub const FREE: u8 = 1 << 2;
    /// A move the character's script ordered at a walk (`bRun` false).
    /// Every other move runs.
    pub const WALK: u8 = 1 << 3;
}

impl Slot {
    pub fn attack(target: u32) -> Self {
        Slot {
            kind: kind::ATTACK,
            target,
            ..Slot::default()
        }
    }

    pub fn point_m(&self) -> [f32; 3] {
        self.point_dm.map(|dm| f32::from(dm) / 10.0)
    }

    /// How near a move goes to its point, in metres. A move the script
    /// ordered keeps its own range in `row` (centimetres). A move the player
    /// ordered has none and goes to within 0.5 m.
    pub fn range_m(&self) -> f32 {
        if self.row == 0 {
            0.5
        } else {
            f32::from(self.row) / 100.0
        }
    }
}

/// Converts a point in metres to whole decimetres, held to what an `i16`
/// holds.
pub fn to_dm(point_m: [f32; 3]) -> [i16; 3] {
    point_m.map(|m| {
        if m.is_finite() {
            (m * 10.0).clamp(-32_000.0, 32_000.0) as i16
        } else {
            0
        }
    })
}

/// One attack of the current round, rolled when the round began and dealt
/// at its hit moment.
#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub struct Blow {
    /// When the blow lands, in milliseconds after the round began.
    pub due_ms: u16,
    /// The damage after mitigation, in whole points.
    pub damage: i16,
    pub roll_bonus: i16,
    pub defense: u8,
    /// The `DealCombatBlow` outcome code.
    pub outcome: u8,
    pub d20: u8,
    pub damage_type: u8,
    pub flags: u8,
    /// 0 for the main hand, 1 for the off hand.
    pub hand: u8,
    pub shield_drain: u16,
}

/// Bits of [`Blow::flags`].
pub mod blow_bits {
    pub const CRIT: u8 = 1 << 0;
    /// The first main-hand landed hit of Critical Strike or Sniper Shot;
    /// rolls a Fortitude save vs 6.0 s Stun on delivery.
    pub const STUN: u8 = 1 << 1;
    pub const SNEAK: u8 = 1 << 2;
    /// The first main-hand critical hit of TSL Power Attack or Power Blast;
    /// rolls a Fortitude save vs Knockback on delivery.
    pub const KNOCKBACK: u8 = 1 << 3;
    /// A deflected blaster bolt that beat the reflection threshold (+6);
    /// `Blow::damage` holds reflected damage back to the shooter and
    /// `Blow::shield_drain` holds the deflection roll total.
    pub const REFLECTED: u8 = 1 << 4;
    /// A reflected blaster bolt currently flying back toward the original
    /// shooter; delivers `Blow::damage` to the shooter once its return flight
    /// completes (`due_ms`).
    pub const REFLECT_IMPACT: u8 = 1 << 7;
    /// Attack index 0 of the combat round (for C18/C19 first-attack riders).
    pub const FIRST_ATTACK: u8 = 1 << 6;
    /// A landed blow completely negated to 0 damage (immunity, shield, or DR),
    /// raising the Weapon Ineffective autopause trigger.
    pub const INEFFECTIVE: u8 = 1 << 5;
}

/// A character's state in classic combat (`rtwp_actor`).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct ActorState {
    pub flags: u32,
    /// Low 16 bits of `CombatStepCtx::conversations` when the current round
    /// started; a round whose counter is older than the current conversation
    /// count drops its unlanded blows and ends cleanly.
    pub round_conversations: u16,
    pub round_start_ms: u64,
    /// The character starts its next round at this time or later.
    pub next_round_ms: u64,
    /// The character's chosen target, or `NO_ID`.
    pub target: u32,
    /// The character it fights in melee, for the 1.5-second stagger.
    pub engaged_with: u32,
    /// The target of the current round's blows.
    pub round_target: u32,
    pub rounds: u16,
    pub queue_len: u8,
    pub blows_len: u8,
    pub queue: [Slot; QUEUE_SLOTS],
    pub blows: [Blow; MOST_BLOWS],
    /// 0 for KOTOR 1, 1 for KOTOR 2.
    pub game: u8,
    /// The kind of the action the current round runs.
    pub round_kind: u8,
    /// How many steps the character has waited for an ordered walk to
    /// start.
    pub nav_wait: u8,
    /// Encoded active feat (`feats::encode_feat`) of the current round.
    pub round_feat: u8,
}

impl ActorState {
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
        }
    }

    pub fn has(&self, flag: u32) -> bool {
        self.flags & flag != 0
    }

    pub fn set(&mut self, flag: u32, on: bool) {
        if on {
            self.flags |= flag;
        } else {
            self.flags &= !flag;
        }
    }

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

    pub fn decode(b: &[u8]) -> Option<Self> {
        if b.len() < ACTOR_BYTES_V1 {
            return None;
        }
        let magic = u32_at(b, 0);
        let has_item_ids = if magic == MAGIC_V2 && b.len() >= ACTOR_BYTES {
            true
        } else if magic == MAGIC_V1 {
            false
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
        Some(s)
    }

    /// The character's row, or `None` while classic combat is off for it.
    pub fn load(host: &Host<'_>, entity: u32) -> Option<Self> {
        host.read_row(entity)
    }

    /// Writes the row and the HUD row that follows from it. Each is written
    /// only when it changed, so a quiet step sends nothing to the players.
    pub fn store(&self, host: &mut Host<'_>, entity: u32, before: Option<&ActorState>) {
        if before == Some(self) {
            return;
        }
        host.write_row(entity, self);
        let hud = self.hud_sync(host.rules());
        if host.read_row::<HudSync>(entity).as_ref() != Some(&hud) {
            host.write_row(entity, &hud);
        }
    }

    /// Removes the character's rows: its own two and its copy of the
    /// party's memory.
    pub fn remove(host: &mut Host<'_>, entity: u32) {
        host.remove_row::<ActorState>(entity);
        host.remove_row::<HudSync>(entity);
        host.remove_row::<PartyMemory>(entity);
    }

    /// The front action of the queue.
    pub fn front(&self) -> Option<Slot> {
        (self.queue_len > 0).then(|| self.queue[0])
    }

    /// Builds the typed [`HudSync`] row for this actor state.
    pub fn hud_sync(&self, rules: &Rules) -> HudSync {
        let in_round = self.has(flags::IN_ROUND);
        let hud_flags = u8::from(in_round)
            | (u8::from(self.has(flags::AUTO_ATTACK)) << 1)
            | (u8::from(self.game == 1) << 2)
            | (u8::from(self.has(flags::NAV) && self.has(flags::AUTO_ATTACK)) << 3)
            | (u8::from(self.has(flags::MOVE_CANCELLED)) << 4);
        // Match KOTOR's `CSWGuiMainInterface::UpdateQueue`: while a round is
        // actively executing (`in_round`), slot 0 (`LBL_QUEUE0`, the large
        // active icon) shows the executing round's action, and slots 1..4 show
        // the pending queued actions behind it.
        let active_slot = (in_round && self.round_kind != kind::NONE).then(|| {
            let row = match self.round_kind {
                kind::FEAT => crate::feats::feat_row(self.round_feat),
                kind::POWER | kind::ITEM if self.blows_len == 0 => self.blows[0].due_ms,
                _ => 0,
            };
            Slot {
                kind: self.round_kind,
                row,
                target: self.round_target,
                ..Slot::default()
            }
        });
        let total =
            (usize::from(active_slot.is_some()) + usize::from(self.queue_len)).min(QUEUE_SLOTS);
        let mut slot_kinds = [0u8; QUEUE_SLOTS];
        let mut slot_rows = [0u16; QUEUE_SLOTS];
        let mut out = 0usize;
        if let Some(slot) = active_slot {
            slot_kinds[0] = slot.kind;
            slot_rows[0] = slot.row;
            out = 1;
        }
        for i in 0..usize::from(self.queue_len) {
            if out >= QUEUE_SLOTS {
                break;
            }
            let slot = self.queue[i];
            slot_kinds[out] = slot.kind;
            slot_rows[out] = slot.row;
            out += 1;
        }
        HudSync {
            flags: hud_flags,
            queue_len: total as u8,
            blows_len: self.blows_len,
            slot_kinds,
            slot_rows,
            target: self.target,
            round_start_lo: self.round_start_ms as u32,
            round_ms: rules.round_ms as u16,
            rounds: self.rounds,
            front_target: self.front().map_or(NO_ID, |slot| slot.target),
        }
    }
}

impl ComponentRow for ActorState {
    const INDEX: u16 = COMP_ACTOR;
    type Bytes = [u8; ACTOR_BYTES];

    fn encode_row(&self) -> [u8; ACTOR_BYTES] {
        self.encode()
    }

    fn decode_row(bytes: &[u8]) -> Option<Self> {
        Self::decode(bytes)
    }
}

fn put(b: &mut [u8], at: usize, bytes: &[u8]) {
    b[at..at + bytes.len()].copy_from_slice(bytes);
}

pub fn u16_at(b: &[u8], at: usize) -> u16 {
    u16::from_le_bytes([b[at], b[at + 1]])
}

pub fn u32_at(b: &[u8], at: usize) -> u32 {
    u32::from_le_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]])
}

fn u64_at(b: &[u8], at: usize) -> u64 {
    u64::from(u32_at(b, at)) | (u64::from(u32_at(b, at + 4)) << 32)
}
