//! Decodes the Classic combat mode's 32-byte `rtwp_hud_sync` component row
//! from [`sim::Snapshot`].

use sim::{SimId, Snapshot};

/// Byte length of one `rtwp_hud_sync` row.
pub const HUD_SYNC_BYTES: usize = 32;

/// Component identifier for the Classic HUD sync row.
pub const HUD_SYNC_COMPONENT: &str = "rtwp_hud_sync";

/// Decoded `rtwp_hud_sync` row (schema v1).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct HudSyncRow {
    pub in_round: bool,
    pub auto_attack: bool,
    pub tsl: bool,
    pub closing: bool,
    pub move_cancelled: bool,
    pub queue_len: u8,
    pub blows_left: u8,
    pub slot_kinds: [u8; 4],
    pub slot_rows: [u16; 4],
    pub target: u32,
    pub round_start_ms: u32,
    pub round_ms: u16,
    pub rounds_fought: u16,
    pub front_target: u32,
}

impl HudSyncRow {
    /// Decodes a 32-byte schema v1 `rtwp_hud_sync` row. Returns `None` when
    /// the slice is shorter than 32 bytes or carries another version byte.
    pub fn decode(bytes: &[u8]) -> Option<Self> {
        if bytes.len() < HUD_SYNC_BYTES || bytes[0] != 1 {
            return None;
        }
        let bits = bytes[1];
        let slot_kinds = [bytes[4], bytes[5], bytes[6], bytes[7]];
        let slot_rows = [
            u16::from_le_bytes([bytes[8], bytes[9]]),
            u16::from_le_bytes([bytes[10], bytes[11]]),
            u16::from_le_bytes([bytes[12], bytes[13]]),
            u16::from_le_bytes([bytes[14], bytes[15]]),
        ];
        Some(Self {
            in_round: bits & 1 != 0,
            auto_attack: bits & (1 << 1) != 0,
            tsl: bits & (1 << 2) != 0,
            closing: bits & (1 << 3) != 0,
            move_cancelled: bits & (1 << 4) != 0,
            queue_len: bytes[2],
            blows_left: bytes[3],
            slot_kinds,
            slot_rows,
            target: u32::from_le_bytes([bytes[16], bytes[17], bytes[18], bytes[19]]),
            round_start_ms: u32::from_le_bytes([bytes[20], bytes[21], bytes[22], bytes[23]]),
            round_ms: u16::from_le_bytes([bytes[24], bytes[25]]),
            rounds_fought: u16::from_le_bytes([bytes[26], bytes[27]]),
            front_target: u32::from_le_bytes([bytes[28], bytes[29], bytes[30], bytes[31]]),
        })
    }

    /// Converts the decoded queue slots into the plain `ui::rtwp::QueuedSlot`
    /// array expected by `ui::rtwp::HudInput`.
    pub fn queued_slots(&self) -> [ui::rtwp::QueuedSlot; 4] {
        std::array::from_fn(|i| ui::rtwp::QueuedSlot {
            kind: self.slot_kinds[i],
            row: self.slot_rows[i],
        })
    }
}

/// Reads and decodes the controlled character's `rtwp_hud_sync` row from
/// `snapshot`, if present.
pub fn own_hud_row(snapshot: &Snapshot, mod_id: &str, own_entity: u32) -> Option<HudSyncRow> {
    if own_entity == mod_abi::NO_ID {
        return None;
    }
    let section = snapshot.mod_components.iter().find(|sec| {
        sec.mod_id.eq_ignore_ascii_case(mod_id) && sec.component_id == HUD_SYNC_COMPONENT
    })?;
    let (_, bytes) = section
        .rows
        .iter()
        .find(|(eid, _)| *eid == SimId(own_entity))?;
    HudSyncRow::decode(bytes)
}
