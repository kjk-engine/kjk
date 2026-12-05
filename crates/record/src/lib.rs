//! Tier-1 structured record database (`mod.toml` v0.1, `*.rec.toml`,
//! topological load-order solving, field-level merging, and virtual VFS layers),
//! and the power shapes mods declare (`powers/*.toml`).
//!
//! `record` depends strictly on `vfs` and never the reverse, keeping the
//! workspace dependency graph acyclic.

mod db;
mod id;
mod manifest;
mod patch;
mod powers;
mod solver;

pub use db::{
    ConflictDiagnostic, FieldOrigin, RecordDB, RecordError, collect_rec_files,
    scan_static_conflicts,
};
pub use id::{RecordId, gff_file_type, is_gff_restype};
pub use manifest::{
    ModCapabilities, ModManifest, SUPPORTED_ENGINE_API, SUPPORTED_TIER, validate_mod_id,
};
pub use patch::{
    FieldOp, FieldValue, RecordPatch, parse_record_file, parse_record_toml, validate_patch_offline,
};
pub use powers::{PowerShape, mod_power_shapes, parse_power_toml, power_files};
pub use solver::{ModEntry, SolveError, SolvedMod, SolvedOrder, solve_order};
