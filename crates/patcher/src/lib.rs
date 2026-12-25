//! Clean-room virtual TSLPatcher engine (`docs/tslpatcher-cleanroom-spec.md`).
//!
//! Reads base Odyssey installations read-only, executes `namespaces.ini` and
//! `changes.ini` directives in canonical section order into an isolated virtual
//! overlay, materializes outputs atomically in `store::Store`, and verifies
//! semantic parity across patched resources and module archives.

pub mod cache;
mod error;
pub mod exec;
pub mod ini;
pub mod parity;
pub mod tokens;

pub use cache::{
    CachedPatch, VPATCH_KEY_FORMAT, VPATCH_STORE_KIND, cached_report, materialize_cached,
};
pub use error::PatchError;
pub use exec::{BaseWorld, ModStep, PatchReport, VirtualPatchOutput, run_mod, run_mods};
pub use ini::{
    ArchiveTargetKind, DestTarget, IniDoc, IniSection, NamespaceSelector, ResolvedNamespace,
    discover_namespaces, normalize_rel_path, parse_bool, safe_join_under, select_namespace,
};
pub use parity::{ParityDiff, ParityReport, compare_dirs, compare_overlays, compare_payload};
pub use tokens::TokenEnv;
