//! The two components of the mod and their byte layouts.
//!
//! `rtwp_actor` (component 0, at most 192 bytes, kept by the host only)
//! holds a character's round clock, its action queue and the blows of its
//! current round. `rtwp_hud_sync` (component 1, 32 bytes, sent to every
//! player) holds what the HUD shows. Every number is little-endian.
//!
//! A character has an `rtwp_actor` row only while classic combat is on. The
//! module creates the rows when the mode turns on and removes them when it
//! turns off, so a row tells every hook that the mode is on.

use mod_abi::NO_ID;

use crate::host;

pub const COMP_ACTOR: u16 = 0;
pub const COMP_HUD: u16 = 1;

/// The first 4 bytes of every `rtwp_actor` row.
const MAGIC: u32 = u32::from_le_bytes(*b"RTW1");

pub const ACTOR_BYTES: usize = 192;
pub const HUD_BYTES: usize = 32;
pub const QUEUE_SLOTS: usize = 4;
pub const MOST_BLOWS: usize = 6;

const QUEUE_AT: usize = 40;
const SLOT_BYTES: usize = 16;
const BLOWS_AT: usize = QUEUE_AT + QUEUE_SLOTS * SLOT_BYTES;
const BLOW_BYTES: usize = 14;
const TAIL_AT: usize = BLOWS_AT + MOST_BLOWS * BLOW_BYTES;

/// Bits of [`ActorState::flags`].
pub mod flags {
    /// A round is running. `round_start_ms` says when it began.
    pub const IN_ROUND: u32 = 1 << 0;
    /// The character used its free item in this round.
    pub const FREE_ITEM_USED: u32 = 1 << 1;
    /// The character attacks its target again when its queue runs empty.
    /// Clear All and moving by hand turn it off.
    pub const AUTO_ATTACK: u32 = 1 << 2;
    /// A hostile character that the party has already seen, so it does not
    /// pause the game again.
    pub const SIGHTED: u32 = 1 << 3;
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
    /// The actor's current `target` was alive on the previous tick, used to
    /// detect Target Defeated autopause transitions.
    pub const TARGET_ALIVE: u32 = 1 << 11;
    /// A party member's blow on its current target dealt no damage and
    /// already raised the Weapon Ineffective autopause trigger. It clears
    /// when the character starts fighting another target.
    pub const INEFFECTIVE_SEEN: u32 = 1 << 12;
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
    /// A deflected blaster bolt that beat the reflection threshold (+10);
    /// `Blow::damage` holds reflected damage back to the shooter and
    /// `Blow::shield_drain` holds the deflection roll total.
    pub const REFLECTED: u8 = 1 << 4;
    /// A landed blow completely negated to 0 damage (immunity, shield, or DR),
    /// raising the Weapon Ineffective autopause trigger.
    pub const INEFFECTIVE: u8 = 1 << 5;
}

/// A character's state in classic combat (`rtwp_actor`).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct ActorState {
    pub flags: u32,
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
        put(&mut b, 0, &MAGIC.to_le_bytes());
        put(&mut b, 4, &self.flags.to_le_bytes());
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
        if b.len() < ACTOR_BYTES || u32_at(b, 0) != MAGIC {
            return None;
        }
        let mut s = ActorState::new(b[TAIL_AT]);
        s.flags = u32_at(b, 4);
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
    pub fn load(entity: u32) -> Option<Self> {
        let mut buf = [0u8; ACTOR_BYTES];
        let n = host::read_component(entity, COMP_ACTOR, &mut buf);
        Self::decode(&buf[..n])
    }

    /// Writes the row and the HUD row that follows from it. Each is written
    /// only when it changed, so a quiet step sends nothing to the players.
    pub fn store(&self, entity: u32, before: Option<&ActorState>) {
        if before == Some(self) {
            return;
        }
        host::write_component(entity, COMP_ACTOR, &self.encode());
        let hud = self.hud();
        let mut old = [0u8; HUD_BYTES];
        let n = host::read_component(entity, COMP_HUD, &mut old);
        if n != HUD_BYTES || old != hud {
            host::write_component(entity, COMP_HUD, &hud);
        }
    }

    /// Removes both rows of the character.
    pub fn remove(entity: u32) {
        host::remove_component(entity, COMP_ACTOR);
        host::remove_component(entity, COMP_HUD);
    }

    /// The front action of the queue.
    pub fn front(&self) -> Option<Slot> {
        (self.queue_len > 0).then(|| self.queue[0])
    }

    /// The `rtwp_hud_sync` row:
    ///
    /// | Bytes | Field |
    /// | --- | --- |
    /// | 0 | version, 1 |
    /// | 1 | bits: 1 in a round, 2 keeps attacking, 4 KOTOR 2 |
    /// | 2 | queued actions |
    /// | 3 | blows not yet dealt |
    /// | 4..8 | the kind of each queue slot |
    /// | 8..16 | the row of each queue slot |
    /// | 16..20 | the target |
    /// | 20..24 | when the round began, the low 32 bits of the sim time |
    /// | 24..26 | the length of a round in milliseconds |
    /// | 26..28 | rounds fought |
    /// | 28..32 | the target of the front slot |
    pub fn hud(&self) -> [u8; HUD_BYTES] {
        let mut b = [0u8; HUD_BYTES];
        b[0] = 1;
        b[1] = u8::from(self.has(flags::IN_ROUND))
            | (u8::from(self.has(flags::AUTO_ATTACK)) << 1)
            | (u8::from(self.game == 1) << 2);
        b[2] = self.queue_len;
        b[3] = self.blows_len;
        for i in 0..QUEUE_SLOTS {
            let slot = if i < usize::from(self.queue_len) {
                self.queue[i]
            } else {
                Slot::default()
            };
            b[4 + i] = slot.kind;
            put(&mut b, 8 + i * 2, &slot.row.to_le_bytes());
        }
        put(&mut b, 16, &self.target.to_le_bytes());
        put(&mut b, 20, &(self.round_start_ms as u32).to_le_bytes());
        put(&mut b, 24, &(crate::rules().round_ms as u16).to_le_bytes());
        put(&mut b, 26, &self.rounds.to_le_bytes());
        let front = self.front().map_or(NO_ID, |slot| slot.target);
        put(&mut b, 28, &front.to_le_bytes());
        b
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
