//! The 13 Classic KOTOR combat actions and their wire encodings.
//!
//! Each tag and byte layout matches `mod_abi::kotor_hud` exactly so senders
//! using either representation exchange identical bytes over `Action::Mod`.

use sim_core::hooks::NO_ID;

use crate::rows::kind;

/// Action tags for the 13 Classic KOTOR combat actions.
pub mod tag {
    pub const QUEUE_PUSH: u16 = 1;
    pub const QUEUE_CANCEL: u16 = 2;
    pub const QUEUE_CLEAR: u16 = 3;
    pub const CLICK_MOVE: u16 = 4;
    pub const SET_TARGET: u16 = 5;
    pub const SWAP_WEAPONS: u16 = 7;
    /// Legacy variable-length `use_consumable` tag kept for older callers.
    pub const USE_CONSUMABLE_LEGACY: u16 = 8;
    pub const USE_POWER: u16 = 9;
    pub const USE_FEAT: u16 = 10;
    pub const MINE_SIGHTED: u16 = 11;
    pub const TARGET_CHANGED: u16 = 12;
    pub const MENU_USED: u16 = 13;
    /// Fixed 14-byte `use_consumable` tag carrying exact `item_id` and `actor`.
    pub const USE_CONSUMABLE: u16 = 14;
}

/// Bit flags in [`UseConsumable::flags`].
pub mod use_consumable_flags {
    /// Item used from the inventory screen, eligible for the free item per round.
    pub const FREE: u8 = 1 << 0;
}

/// Byte length of the fixed [`UseConsumable`] payload (`tag::USE_CONSUMABLE`).
pub const USE_CONSUMABLE_LEN: usize = 14;
/// Byte length of the base [`UsePower`] payload before the optional 4-byte actor.
pub const USE_POWER_LEN: usize = 18;
/// Byte length of the base [`UseFeat`] payload before the optional 4-byte actor.
pub const USE_FEAT_LEN: usize = 6;
/// Byte length of the base [`QueuePush`] payload before the optional 4-byte actor.
pub const QUEUE_PUSH_LEN: usize = 20;
/// Byte length of the base `click_move` payload before the optional 4-byte actor.
pub const CLICK_MOVE_LEN: usize = 12;
/// Byte length of the base `set_target` payload before the optional 4-byte actor.
pub const SET_TARGET_LEN: usize = 4;

/// Payload of `use_consumable` (`tag::USE_CONSUMABLE`, 14 bytes) and
/// `use_consumable_legacy` (`tag::USE_CONSUMABLE_LEGACY`, 2 to 10 bytes).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UseConsumable {
    pub kind: u8,
    pub flags: u8,
    pub target: u32,
    pub item_id: u32,
    pub actor: u32,
}

/// Payload of `use_power` (`tag::USE_POWER`, 18 bytes plus optional 4-byte actor).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct UsePower {
    pub row: u16,
    pub target: u32,
    pub point: [f32; 3],
    pub actor: u32,
}

/// Payload of `use_feat` (`tag::USE_FEAT`, 6 bytes plus optional 4-byte actor).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UseFeat {
    pub row: u16,
    pub target: u32,
    pub actor: u32,
}

/// Payload of `queue_push` (`tag::QUEUE_PUSH`, 20 bytes plus optional 4-byte actor).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct QueuePush {
    pub kind: u8,
    pub flags: u8,
    pub row: u16,
    pub target: u32,
    pub point: [f32; 3],
    pub actor: u32,
}

/// One of the 13 actions accepted by the Classic KOTOR combat mode.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ClassicAction {
    QueuePush(QueuePush),
    QueueCancel { slot: u8, actor: u32 },
    QueueClear { actor: u32 },
    ClickMove { point: [f32; 3], actor: u32 },
    SetTarget { target: u32, actor: u32 },
    SwapWeapons { actor: u32 },
    UseConsumableLegacy(UseConsumable),
    UsePower(UsePower),
    UseFeat(UseFeat),
    MineSighted { mine_id: u32 },
    TargetChanged,
    MenuUsed,
    UseConsumable(UseConsumable),
}

impl ClassicAction {
    /// Builds a basic weapon attack action on `target`.
    #[inline]
    pub const fn attack(target: u32) -> Self {
        Self::QueuePush(QueuePush {
            kind: kind::ATTACK,
            flags: 0,
            row: 0,
            target,
            point: [0.0; 3],
            actor: NO_ID,
        })
    }

    /// Returns the wire tag of this action.
    #[inline]
    pub const fn tag(&self) -> u16 {
        match self {
            Self::QueuePush(_) => tag::QUEUE_PUSH,
            Self::QueueCancel { .. } => tag::QUEUE_CANCEL,
            Self::QueueClear { .. } => tag::QUEUE_CLEAR,
            Self::ClickMove { .. } => tag::CLICK_MOVE,
            Self::SetTarget { .. } => tag::SET_TARGET,
            Self::SwapWeapons { .. } => tag::SWAP_WEAPONS,
            Self::UseConsumableLegacy(_) => tag::USE_CONSUMABLE_LEGACY,
            Self::UsePower(_) => tag::USE_POWER,
            Self::UseFeat(_) => tag::USE_FEAT,
            Self::MineSighted { .. } => tag::MINE_SIGHTED,
            Self::TargetChanged => tag::TARGET_CHANGED,
            Self::MenuUsed => tag::MENU_USED,
            Self::UseConsumable(_) => tag::USE_CONSUMABLE,
        }
    }

    /// Encodes the payload bytes of this action in little-endian layout.
    pub fn encode_payload(&self) -> Vec<u8> {
        match *self {
            Self::QueuePush(v) => {
                let mut out = Vec::with_capacity(if v.actor == NO_ID {
                    QUEUE_PUSH_LEN
                } else {
                    QUEUE_PUSH_LEN + 4
                });
                out.push(v.kind);
                out.push(v.flags);
                out.extend_from_slice(&v.row.to_le_bytes());
                out.extend_from_slice(&v.target.to_le_bytes());
                out.extend_from_slice(&v.point[0].to_le_bytes());
                out.extend_from_slice(&v.point[1].to_le_bytes());
                out.extend_from_slice(&v.point[2].to_le_bytes());
                if v.actor != NO_ID {
                    out.extend_from_slice(&v.actor.to_le_bytes());
                }
                out
            }
            Self::QueueCancel { slot, actor } => {
                let mut out = Vec::with_capacity(if actor == NO_ID { 1 } else { 5 });
                out.push(slot);
                if actor != NO_ID {
                    out.extend_from_slice(&actor.to_le_bytes());
                }
                out
            }
            Self::QueueClear { actor } | Self::SwapWeapons { actor } => {
                if actor == NO_ID {
                    Vec::new()
                } else {
                    actor.to_le_bytes().to_vec()
                }
            }
            Self::ClickMove { point, actor } => {
                let mut out = Vec::with_capacity(if actor == NO_ID {
                    CLICK_MOVE_LEN
                } else {
                    CLICK_MOVE_LEN + 4
                });
                out.extend_from_slice(&point[0].to_le_bytes());
                out.extend_from_slice(&point[1].to_le_bytes());
                out.extend_from_slice(&point[2].to_le_bytes());
                if actor != NO_ID {
                    out.extend_from_slice(&actor.to_le_bytes());
                }
                out
            }
            Self::SetTarget { target, actor } => {
                let mut out = Vec::with_capacity(if actor == NO_ID {
                    SET_TARGET_LEN
                } else {
                    SET_TARGET_LEN + 4
                });
                out.extend_from_slice(&target.to_le_bytes());
                if actor != NO_ID {
                    out.extend_from_slice(&actor.to_le_bytes());
                }
                out
            }
            Self::UseConsumableLegacy(v) => {
                let mut out = Vec::with_capacity(10);
                out.push(v.kind);
                out.push(v.flags);
                if v.actor != NO_ID {
                    out.extend_from_slice(&v.target.to_le_bytes());
                    out.extend_from_slice(&v.actor.to_le_bytes());
                } else if v.target != NO_ID {
                    out.extend_from_slice(&v.target.to_le_bytes());
                }
                out
            }
            Self::UsePower(v) => {
                let mut out = Vec::with_capacity(if v.actor == NO_ID {
                    USE_POWER_LEN
                } else {
                    USE_POWER_LEN + 4
                });
                out.extend_from_slice(&v.row.to_le_bytes());
                out.extend_from_slice(&v.target.to_le_bytes());
                out.extend_from_slice(&v.point[0].to_le_bytes());
                out.extend_from_slice(&v.point[1].to_le_bytes());
                out.extend_from_slice(&v.point[2].to_le_bytes());
                if v.actor != NO_ID {
                    out.extend_from_slice(&v.actor.to_le_bytes());
                }
                out
            }
            Self::UseFeat(v) => {
                let mut out = Vec::with_capacity(if v.actor == NO_ID {
                    USE_FEAT_LEN
                } else {
                    USE_FEAT_LEN + 4
                });
                out.extend_from_slice(&v.row.to_le_bytes());
                out.extend_from_slice(&v.target.to_le_bytes());
                if v.actor != NO_ID {
                    out.extend_from_slice(&v.actor.to_le_bytes());
                }
                out
            }
            Self::MineSighted { mine_id } => {
                if mine_id == NO_ID {
                    Vec::new()
                } else {
                    mine_id.to_le_bytes().to_vec()
                }
            }
            Self::TargetChanged | Self::MenuUsed => Vec::new(),
            Self::UseConsumable(v) => {
                let mut out = Vec::with_capacity(USE_CONSUMABLE_LEN);
                out.push(v.kind);
                out.push(v.flags);
                out.extend_from_slice(&v.target.to_le_bytes());
                out.extend_from_slice(&v.item_id.to_le_bytes());
                out.extend_from_slice(&v.actor.to_le_bytes());
                out
            }
        }
    }

    /// Encodes both the wire tag and payload bytes of this action.
    #[inline]
    pub fn encode(&self) -> (u16, Vec<u8>) {
        (self.tag(), self.encode_payload())
    }

    /// Decodes an action from `tag` and `payload` without a context target fallback.
    #[inline]
    pub fn decode(action_tag: u16, payload: &[u8]) -> Option<Self> {
        Self::decode_with_target(action_tag, payload, NO_ID)
    }

    /// Decodes an action from `tag` and `payload`, using `default_target` when
    /// an empty `queue_push` or short `mine_sighted` payload omits its target.
    pub fn decode_with_target(
        action_tag: u16,
        payload: &[u8],
        default_target: u32,
    ) -> Option<Self> {
        match action_tag {
            tag::QUEUE_PUSH if payload.is_empty() => Some(Self::attack(default_target)),
            tag::QUEUE_PUSH => {
                if payload.len() < QUEUE_PUSH_LEN {
                    return None;
                }
                Some(Self::QueuePush(QueuePush {
                    kind: payload[0],
                    flags: payload[1],
                    row: u16_le(payload, 2)?,
                    target: u32_le(payload, 4)?,
                    point: [
                        f32_le(payload, 8)?,
                        f32_le(payload, 12)?,
                        f32_le(payload, 16)?,
                    ],
                    actor: u32_le(payload, QUEUE_PUSH_LEN).unwrap_or(NO_ID),
                }))
            }
            tag::QUEUE_CANCEL => Some(Self::QueueCancel {
                slot: payload.first().copied().unwrap_or(0),
                actor: u32_le(payload, 1).unwrap_or(NO_ID),
            }),
            tag::QUEUE_CLEAR => Some(Self::QueueClear {
                actor: u32_le(payload, 0).unwrap_or(NO_ID),
            }),
            tag::CLICK_MOVE => {
                if payload.len() < CLICK_MOVE_LEN {
                    return None;
                }
                Some(Self::ClickMove {
                    point: [
                        f32_le(payload, 0)?,
                        f32_le(payload, 4)?,
                        f32_le(payload, 8)?,
                    ],
                    actor: u32_le(payload, CLICK_MOVE_LEN).unwrap_or(NO_ID),
                })
            }
            tag::SET_TARGET => Some(Self::SetTarget {
                target: u32_le(payload, 0)?,
                actor: u32_le(payload, SET_TARGET_LEN).unwrap_or(NO_ID),
            }),
            tag::SWAP_WEAPONS => Some(Self::SwapWeapons {
                actor: u32_le(payload, 0).unwrap_or(NO_ID),
            }),
            tag::USE_CONSUMABLE_LEGACY => {
                if payload.len() < 2 {
                    return None;
                }
                Some(Self::UseConsumableLegacy(UseConsumable {
                    kind: payload[0],
                    flags: payload[1],
                    target: u32_le(payload, 2).unwrap_or(NO_ID),
                    item_id: 0,
                    actor: u32_le(payload, 6).unwrap_or(NO_ID),
                }))
            }
            tag::USE_POWER => {
                if payload.len() < USE_POWER_LEN {
                    return None;
                }
                Some(Self::UsePower(UsePower {
                    row: u16_le(payload, 0)?,
                    target: u32_le(payload, 2)?,
                    point: [
                        f32_le(payload, 6)?,
                        f32_le(payload, 10)?,
                        f32_le(payload, 14)?,
                    ],
                    actor: u32_le(payload, USE_POWER_LEN).unwrap_or(NO_ID),
                }))
            }
            tag::USE_FEAT => {
                if payload.len() < USE_FEAT_LEN {
                    return None;
                }
                Some(Self::UseFeat(UseFeat {
                    row: u16_le(payload, 0)?,
                    target: u32_le(payload, 2)?,
                    actor: u32_le(payload, USE_FEAT_LEN).unwrap_or(NO_ID),
                }))
            }
            tag::MINE_SIGHTED => Some(Self::MineSighted {
                mine_id: u32_le(payload, 0).unwrap_or(default_target),
            }),
            tag::TARGET_CHANGED => Some(Self::TargetChanged),
            tag::MENU_USED => Some(Self::MenuUsed),
            tag::USE_CONSUMABLE => {
                if payload.len() != USE_CONSUMABLE_LEN {
                    return None;
                }
                Some(Self::UseConsumable(UseConsumable {
                    kind: payload[0],
                    flags: payload[1],
                    target: u32_le(payload, 2)?,
                    item_id: u32_le(payload, 6)?,
                    actor: u32_le(payload, 10)?,
                }))
            }
            _ => None,
        }
    }
}

#[inline]
fn u16_le(bytes: &[u8], at: usize) -> Option<u16> {
    let s = bytes.get(at..at + 2)?;
    Some(u16::from_le_bytes([s[0], s[1]]))
}

#[inline]
fn u32_le(bytes: &[u8], at: usize) -> Option<u32> {
    let s = bytes.get(at..at + 4)?;
    Some(u32::from_le_bytes([s[0], s[1], s[2], s[3]]))
}

#[inline]
fn f32_le(bytes: &[u8], at: usize) -> Option<f32> {
    u32_le(bytes, at).map(f32::from_bits)
}
