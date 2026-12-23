//! Entity and cell identities.

/// An entity's identity in the sim, stable across save, load and replay.
/// Handed out in order and never reused, so ordering by it is canonical.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct SimId(pub u32);

/// A module's cell identity in the sim, stable across save, load, stash and
/// replay. Handed out in order the first time the party enters a module and
/// kept when the module is stashed and entered again.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub struct CellId(pub u32);

impl CellId {
    /// The root / single-cell identity (`CellId(0)`).
    pub const ROOT: CellId = CellId(0);
}

/// Exhaustive engine-wide `u32` object/entity ID namespace reservations (`PR 4.0b` / `M11` / `M16`).
///
/// Compile-time assertions below guarantee zero overlap between entity `SimId`s
/// (`0..ENTITY_ID_LIMIT`), per-cell Area `ObjectId`s (`AREA_ID_BASE..=AREA_ID_MAX`),
/// inventory items (`FIRST_ITEM..`), synthetic probe IDs (`SYNTHETIC_PROBE_BASE..`),
/// script sentinels (`SCRIPT_SENTINEL_BASE..`), tagged collision/synthetic-item IDs
/// (`BODY_TAG_BIT..`), and avatar target indices (`AVATARS_BASE..`).
pub mod id_space {
    use super::CellId;

    /// Strict upper bound on dynamically leased entity `SimId`s (`0..1<<30`).
    pub const ENTITY_ID_LIMIT: u32 = 1 << 30;
    /// Bit `0x4000_0000` shared by collision `SABER` tag and script `SPELL_EVENT` handle bit.
    pub const SPELL_EVENT_BIT: u32 = 0x4000_0000;
    /// Per-cell Area `ObjectId` range (`0x7b00_0000..=0x7bff_ffff`, 16,777,216 cells).
    /// Deliberately avoids `0x7d00_0000` (already used by workshop/edit probes).
    pub const AREA_ID_BASE: u32 = 0x7b00_0000;
    pub const AREA_ID_MAX: u32 = 0x7bff_ffff;
    /// Inventory item script object IDs (`sim::inventory::FIRST_ITEM`).
    pub const FIRST_ITEM: u32 = 0x7c00_0000;
    pub const ITEM_ID_MAX: u32 = 0x7cff_ffff;
    /// Reserved for synthetic probe / studio edit IDs (`0x7d00_0000..=0x7dff_ffff`).
    pub const SYNTHETIC_PROBE_BASE: u32 = 0x7d00_0000;
    pub const SYNTHETIC_PROBE_MAX: u32 = 0x7dff_ffff;
    /// NWScript sentinels (`MODULE`, `AREA`, `PARTY`, `SWITCHED_OUT`, `OWN_NPC_XP_BASE`, `MINIGAME`, `INVALID`).
    pub const SCRIPT_SENTINEL_BASE: u32 = 0x7e00_0000;
    pub const LEGACY_MODULE_ID: u32 = 0x7e00_0001;
    pub const LEGACY_AREA_ID: u32 = 0x7e00_0002;
    pub const SCRIPT_INVALID_ID: u32 = 0x7fff_ffff;
    /// High bit (`0x8000_0000`) used for collision `BODY`, synthetic equip item IDs
    /// (`0x8000_0000 | slot`), shadow `OWNER_TAG`, and first-person `NEAR_CUT_TAG`.
    pub const BODY_TAG_BIT: u32 = 0x8000_0000;
    /// Seat avatar target numbers (`u32::MAX - MAX_SEATS` where `MAX_SEATS = 64`).
    pub const AVATARS_BASE: u32 = u32::MAX - 64;

    const _: () = {
        assert!(ENTITY_ID_LIMIT <= SPELL_EVENT_BIT);
        assert!(SPELL_EVENT_BIT < AREA_ID_BASE);
        assert!(AREA_ID_MAX < FIRST_ITEM);
        assert!(ITEM_ID_MAX < SYNTHETIC_PROBE_BASE);
        assert!(SYNTHETIC_PROBE_MAX < SCRIPT_SENTINEL_BASE);
        assert!(SCRIPT_SENTINEL_BASE < LEGACY_MODULE_ID);
        assert!(LEGACY_MODULE_ID < LEGACY_AREA_ID);
        assert!(LEGACY_AREA_ID < SCRIPT_INVALID_ID);
        assert!(SCRIPT_INVALID_ID < BODY_TAG_BIT);
        assert!(BODY_TAG_BIT < AVATARS_BASE);
    };

    /// Maps a [`CellId`] to its canonical script `ObjectId` raw value (`M11`).
    ///
    /// `CellId(0)` preserves the exact legacy `AREA = 0x7e00_0002` sentinel for
    /// 100% single-cell compatibility; cells `1..=0x00ff_ffff` map bijectively
    /// into `AREA_ID_BASE + cell.0`.
    pub const fn area_object_id(cell: CellId) -> u32 {
        if cell.0 == 0 {
            LEGACY_AREA_ID
        } else {
            assert!(
                cell.0 <= (AREA_ID_MAX - AREA_ID_BASE),
                "CellId exceeds area ID range"
            );
            AREA_ID_BASE + cell.0
        }
    }

    /// Returns `Some(cell)` if `raw_id` is either the legacy `AREA` sentinel
    /// (`CellId(0)`) or a per-cell Area `ObjectId` in `AREA_ID_BASE..=AREA_ID_MAX`.
    pub const fn cell_of_area_object_id(raw_id: u32) -> Option<CellId> {
        if raw_id == LEGACY_AREA_ID {
            Some(CellId(0))
        } else if raw_id >= AREA_ID_BASE && raw_id <= AREA_ID_MAX {
            Some(CellId(raw_id - AREA_ID_BASE))
        } else {
            None
        }
    }

    /// Returns `true` if `raw_id` denotes any area object (legacy `AREA` or per-cell Area ID).
    pub const fn is_area_object_id(raw_id: u32) -> bool {
        cell_of_area_object_id(raw_id).is_some()
    }
}

/// Collision-free owner key for NWScript local booleans/numbers (`PR 4.0b` / `B6`).
///
/// Replaces the legacy 23-bit FNV hash into `0x7c00_0000..0x7cff_ffff` that
/// collided with `inventory::FIRST_ITEM = 0x7c00_0000` and between module names.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum LocalOwnerKey {
    /// Any entity (`SimId`) or item (`FIRST_ITEM + n`) object id.
    Entity(u32),
    /// A module's own locals (`MODULE`), keyed by lowercase module name.
    Module(String),
    /// A module area's locals (`AREA`), keyed by lowercase module name.
    Area(String),
    /// A multi-cell area's locals keyed by explicit non-root [`CellId`].
    CellArea(CellId),
    /// Legacy hashed module/area owner key loaded from a pre-M4 save.
    LegacyHash(u32),
}

impl From<u32> for LocalOwnerKey {
    fn from(id: u32) -> Self {
        Self::Entity(id)
    }
}
