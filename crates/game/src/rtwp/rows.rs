//! Reads the Classic combat mode's 32-byte `rtwp_hud_sync` component row
//! from [`sim::Snapshot`] using [`combat_rtwp_types::HudSync`].

pub use combat_rtwp_types::{
    COMP_HUD_ID as HUD_SYNC_COMPONENT, HUD_BYTES as HUD_SYNC_BYTES, HudSync,
};
use sim::{SimId, Snapshot};

/// Converts the decoded queue slots into the plain `ui::rtwp::QueuedSlot`
/// array expected by `ui::rtwp::HudInput`.
pub fn queued_slots(row: &HudSync) -> [ui::rtwp::QueuedSlot; 4] {
    std::array::from_fn(|i| ui::rtwp::QueuedSlot {
        kind: row.slot_kinds[i],
        row: row.slot_rows[i],
    })
}

/// Reads and decodes the controlled character's `rtwp_hud_sync` row from
/// `snapshot`, if present.
pub fn own_hud_row(snapshot: &Snapshot, mod_id: &str, own_entity: u32) -> Option<HudSync> {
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
    HudSync::decode(bytes)
}
