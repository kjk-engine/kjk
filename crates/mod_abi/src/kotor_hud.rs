//! Fixed-layout payloads for the Classic KOTOR HUD inputs, shared between
//! the engine and the Classic KOTOR combat mod (`Part 4.3`).
//!
//! Every function here is `#![no_std]` and uses explicit little-endian byte
//! encoding so the host and the WASM mod read and write the exact same bytes.

use crate::NO_ID;

/// Input tags declared in the Classic KOTOR combat mod's `mod.toml`.
pub mod tag {
    pub const QUEUE_PUSH: u16 = 1;
    pub const QUEUE_CANCEL: u16 = 2;
    pub const QUEUE_CLEAR: u16 = 3;
    pub const CLICK_MOVE: u16 = 4;
    pub const SET_TARGET: u16 = 5;
    pub const SWAP_WEAPONS: u16 = 7;
    /// Legacy variable-length `use_consumable` tag kept for older mods/callers.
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
    /// Item used from the inventory screen (eligible for the 1 free item per round rule).
    pub const FREE: u8 = 1 << 0;
}

/// Byte length of the fixed [`UseConsumable`] payload (`tag::USE_CONSUMABLE`).
pub const USE_CONSUMABLE_LEN: usize = 14;
/// Byte length of the base [`UsePower`] payload (plus optional 4-byte actor).
pub const USE_POWER_LEN: usize = 18;
/// Byte length of the base [`UseFeat`] payload (plus optional 4-byte actor).
pub const USE_FEAT_LEN: usize = 6;
/// Byte length of the base [`QueuePush`] payload (plus optional 4-byte actor).
pub const QUEUE_PUSH_LEN: usize = 20;
/// Byte length of the base `click_move` payload (plus optional 4-byte actor).
pub const CLICK_MOVE_LEN: usize = 12;
/// Byte length of the base `set_target` payload (plus optional 4-byte actor).
pub const SET_TARGET_LEN: usize = 4;

/// Fixed 14-byte payload of `use_consumable` (`tag::USE_CONSUMABLE`).
///
/// Layout (all fields always present, little-endian):
/// - byte `0`: `kind` (`consumable_kind::*`)
/// - byte `1`: `flags` (`use_consumable_flags::*`)
/// - bytes `2..6`: `target` (`NO_ID` means no target / self)
/// - bytes `6..10`: `item_id` (`0` means first item of `kind`)
/// - bytes `10..14`: `actor` (`NO_ID` means the sender's own character)
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UseConsumable {
    pub kind: u8,
    pub flags: u8,
    pub target: u32,
    pub item_id: u32,
    pub actor: u32,
}

/// Encodes [`UseConsumable`] into its fixed 14-byte payload.
#[inline]
pub fn encode_use_consumable(v: UseConsumable) -> [u8; USE_CONSUMABLE_LEN] {
    let mut out = [0u8; USE_CONSUMABLE_LEN];
    out[0] = v.kind;
    out[1] = v.flags;
    out[2..6].copy_from_slice(&v.target.to_le_bytes());
    out[6..10].copy_from_slice(&v.item_id.to_le_bytes());
    out[10..14].copy_from_slice(&v.actor.to_le_bytes());
    out
}

/// Decodes a fixed 14-byte `use_consumable` payload (`tag::USE_CONSUMABLE`).
#[inline]
pub fn decode_use_consumable(bytes: &[u8]) -> Option<UseConsumable> {
    if bytes.len() != USE_CONSUMABLE_LEN {
        return None;
    }
    Some(UseConsumable {
        kind: bytes[0],
        flags: bytes[1],
        target: u32_le(bytes, 2)?,
        item_id: u32_le(bytes, 6)?,
        actor: u32_le(bytes, 10)?,
    })
}

/// Decodes a legacy variable-length `use_consumable` payload (`tag::USE_CONSUMABLE_LEGACY`).
///
/// Layout: `kind: u8`, `flags: u8`, optional `target: u32`, optional `actor: u32`.
/// Always produces `item_id = 0` (first item of `kind`).
#[inline]
pub fn decode_use_consumable_legacy(bytes: &[u8]) -> Option<UseConsumable> {
    if bytes.len() < 2 {
        return None;
    }
    let kind = bytes[0];
    let flags = bytes[1];
    let target = u32_le(bytes, 2).unwrap_or(NO_ID);
    let actor = u32_le(bytes, 6).unwrap_or(NO_ID);
    Some(UseConsumable {
        kind,
        flags,
        target,
        item_id: 0,
        actor,
    })
}

/// Payload of `use_power` (`tag::USE_POWER`): 18 bytes plus optional 4-byte `actor`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct UsePower {
    pub row: u16,
    pub target: u32,
    pub point: [f32; 3],
    pub actor: u32,
}

/// Encodes `use_power` into its 18-byte payload (without trailing actor).
#[inline]
pub fn encode_use_power(row: u16, target: u32, point: [f32; 3]) -> [u8; USE_POWER_LEN] {
    let mut out = [0u8; USE_POWER_LEN];
    out[0..2].copy_from_slice(&row.to_le_bytes());
    out[2..6].copy_from_slice(&target.to_le_bytes());
    out[6..10].copy_from_slice(&point[0].to_le_bytes());
    out[10..14].copy_from_slice(&point[1].to_le_bytes());
    out[14..18].copy_from_slice(&point[2].to_le_bytes());
    out
}

/// Decodes a `use_power` payload (18 bytes, or 22 bytes with trailing actor).
#[inline]
pub fn decode_use_power(bytes: &[u8]) -> Option<UsePower> {
    if bytes.len() < USE_POWER_LEN {
        return None;
    }
    Some(UsePower {
        row: u16_le(bytes, 0)?,
        target: u32_le(bytes, 2)?,
        point: [f32_le(bytes, 6)?, f32_le(bytes, 10)?, f32_le(bytes, 14)?],
        actor: u32_le(bytes, USE_POWER_LEN).unwrap_or(NO_ID),
    })
}

/// Payload of `use_feat` (`tag::USE_FEAT`): 6 bytes plus optional 4-byte `actor`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UseFeat {
    pub row: u16,
    pub target: u32,
    pub actor: u32,
}

/// Encodes `use_feat` into its 6-byte payload (without trailing actor).
#[inline]
pub fn encode_use_feat(row: u16, target: u32) -> [u8; USE_FEAT_LEN] {
    let mut out = [0u8; USE_FEAT_LEN];
    out[0..2].copy_from_slice(&row.to_le_bytes());
    out[2..6].copy_from_slice(&target.to_le_bytes());
    out
}

/// Decodes a `use_feat` payload (6 bytes, or 10 bytes with trailing actor).
#[inline]
pub fn decode_use_feat(bytes: &[u8]) -> Option<UseFeat> {
    if bytes.len() < USE_FEAT_LEN {
        return None;
    }
    Some(UseFeat {
        row: u16_le(bytes, 0)?,
        target: u32_le(bytes, 2)?,
        actor: u32_le(bytes, USE_FEAT_LEN).unwrap_or(NO_ID),
    })
}

/// Payload of `queue_push` (`tag::QUEUE_PUSH`): 20 bytes plus optional 4-byte `actor`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct QueuePush {
    pub kind: u8,
    pub flags: u8,
    pub row: u16,
    pub target: u32,
    pub point: [f32; 3],
    pub actor: u32,
}

/// Encodes `queue_push` into its 20-byte payload (without trailing actor).
#[inline]
pub fn encode_queue_push(v: QueuePush) -> [u8; QUEUE_PUSH_LEN] {
    let mut out = [0u8; QUEUE_PUSH_LEN];
    out[0] = v.kind;
    out[1] = v.flags;
    out[2..4].copy_from_slice(&v.row.to_le_bytes());
    out[4..8].copy_from_slice(&v.target.to_le_bytes());
    out[8..12].copy_from_slice(&v.point[0].to_le_bytes());
    out[12..16].copy_from_slice(&v.point[1].to_le_bytes());
    out[16..20].copy_from_slice(&v.point[2].to_le_bytes());
    out
}

/// Encodes a basic attack `queue_push` payload on `target` (`kind = 1`).
#[inline]
pub fn encode_attack(target: u32) -> [u8; QUEUE_PUSH_LEN] {
    encode_queue_push(QueuePush {
        kind: 1,
        flags: 0,
        row: 0,
        target,
        point: [0.0; 3],
        actor: NO_ID,
    })
}

/// Decodes a `queue_push` payload (20 bytes, or 24 bytes with trailing actor).
#[inline]
pub fn decode_queue_push(bytes: &[u8]) -> Option<QueuePush> {
    if bytes.len() < QUEUE_PUSH_LEN {
        return None;
    }
    Some(QueuePush {
        kind: bytes[0],
        flags: bytes[1],
        row: u16_le(bytes, 2)?,
        target: u32_le(bytes, 4)?,
        point: [f32_le(bytes, 8)?, f32_le(bytes, 12)?, f32_le(bytes, 16)?],
        actor: u32_le(bytes, QUEUE_PUSH_LEN).unwrap_or(NO_ID),
    })
}

/// Encodes `queue_cancel` for `slot` (1 byte).
#[inline]
pub fn encode_queue_cancel(slot: u8) -> [u8; 1] {
    [slot]
}

/// Decodes `queue_cancel` (empty defaults to slot 0; optional trailing actor).
#[inline]
pub fn decode_queue_cancel(bytes: &[u8]) -> (u8, u32) {
    let slot = bytes.first().copied().unwrap_or(0);
    let actor = u32_le(bytes, 1).unwrap_or(NO_ID);
    (slot, actor)
}

/// Encodes `set_target` for `target` (4 bytes).
#[inline]
pub fn encode_set_target(target: u32) -> [u8; SET_TARGET_LEN] {
    target.to_le_bytes()
}

/// Decodes `set_target` (4 bytes, or 8 bytes with trailing actor).
#[inline]
pub fn decode_set_target(bytes: &[u8]) -> Option<(u32, u32)> {
    let target = u32_le(bytes, 0)?;
    let actor = u32_le(bytes, SET_TARGET_LEN).unwrap_or(NO_ID);
    Some((target, actor))
}

/// Encodes `click_move` to `point` (12 bytes).
#[inline]
pub fn encode_click_move(point: [f32; 3]) -> [u8; CLICK_MOVE_LEN] {
    let mut out = [0u8; CLICK_MOVE_LEN];
    out[0..4].copy_from_slice(&point[0].to_le_bytes());
    out[4..8].copy_from_slice(&point[1].to_le_bytes());
    out[8..12].copy_from_slice(&point[2].to_le_bytes());
    out
}

/// Decodes `click_move` (12 bytes, or 16 bytes with trailing actor).
#[inline]
pub fn decode_click_move(bytes: &[u8]) -> Option<([f32; 3], u32)> {
    if bytes.len() < CLICK_MOVE_LEN {
        return None;
    }
    let point = [f32_le(bytes, 0)?, f32_le(bytes, 4)?, f32_le(bytes, 8)?];
    let actor = u32_le(bytes, CLICK_MOVE_LEN).unwrap_or(NO_ID);
    Some((point, actor))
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
