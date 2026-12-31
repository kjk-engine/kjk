//! Tier-1 structured record database (`mod.toml` v0.1, `*.rec.toml`,
//! topological load-order solving, field-level merging, and virtual VFS layers),
//! the power shapes mods declare (`powers/*.toml`), the talk-table lines
//! they add (`text/*.toml`), the lightsaber styles they declare
//! (`styles/*.toml`), and their scripts compiled at load (`.nss`).
//!
//! `record` depends strictly on `vfs` and never the reverse, keeping the
//! workspace dependency graph acyclic.

mod campaign;
mod content;
mod db;
pub mod differ;
pub mod engine;
mod id;
mod level;
pub mod limits;
mod manifest;
mod patch;
pub mod pkg;
mod powers;
mod rule_files;
mod same_mods;
mod scripts;
pub mod shown;
mod solver;
mod space;
mod styles;
mod text;
pub mod trust;
mod vehicle;

pub use campaign::{
    AbsentRule, BetweenGroups, CampaignSections, ClockRule, Conversations, DefeatRule,
    EncounterSection, GuestPlays, HelperRule, ModuleMoves, NewcomerSection, PauseRule,
    ReputationOwner, SessionSection, SystemSection, TableKey, TableSection, TableValue,
};
pub use content::{
    ContentFiles, ContentRecord, ContentRecords, GameRecords, RECORD_SCHEMA, RecordProblem,
    SpaceAreas, animations, catalog_of, list_problems, own_records,
};
pub use db::{
    BrokenRecords, ConflictDiagnostic, FieldOrigin, RecordDB, RecordError, RecordScan,
    collect_rec_files, content_again, mod_files_in, mod_record_files, mod_record_files_in,
    scan_records, scan_static_conflicts,
};
pub use engine::{ENGINE_INTERFACES, EngineInterfaces, is_engine_interface};
pub use id::{
    CustomRecordPack, RecordId, TagId, gff_file_type, is_gff_restype, tag_id, validate_interface_id,
};
pub use level::{AreaLayers, area_layers, check_level_files, mod_level_files};
pub use manifest::{
    ActionPausePolicy, AnimDriver, BUILTIN_MULTI_CELL_MODES, ClientCapability, EngineApi,
    EventSpec, HudSlotKind, LEVEL_DATA_ENGINE_API, LocomotionMode, MAX_MOD_SETTINGS,
    MAX_SETTING_CHOICES, MAX_SETTING_TEXT_BYTES, MOST_MOD_ID_BYTES, MOST_WASM_BYTES,
    MOST_WASM_NUMBERS, ModCapabilities, ModComponentKind, ModComponentLifetime, ModComponentMirror,
    ModComponentSize, ModComponentSpec, ModComponentSync, ModFileReadError, ModInputKind,
    ModInputSpec, ModKvSpec, ModManifest, ModSettingKind, ModSettingSpec, ModSettingValue,
    ModSimImpact, PresentationSection, ProvidedInterface, SIM_REPLACE_ENGINE_API,
    SUPPORTED_ENGINE_API, SUPPORTED_ENGINE_APIS, SUPPORTED_TIER, SUPPORTED_TIERS, ScriptsSection,
    SimSection, SimStageKey, StreamingSection, ViewWasmSection, WASM_HOOKS, WasmSection,
    classify_mod_sim_impact, classify_mod_sim_impact_in, classify_mod_sim_impact_with_stock,
    is_multi_cell_allowed, mod_has_txi_or_tpc_files, package_name, read_mod_file_bounded,
    read_script, read_view_wasm_module, read_wasm_module, sim_mod_index_map, sim_mod_indices,
    sim_mod_indices_with_stock, validate_mod_id, validate_mod_version,
};
pub use patch::{
    FieldOp, FieldValue, RecordPatch, parse_record_file, parse_record_toml, validate_patch_offline,
};
pub use pkg::{ModSource, ModSources};
pub use powers::{
    PowerShape, mod_power_shapes, mod_power_shapes_in, parse_power_toml, power_files,
    power_shapes_digest,
};
pub use rule_files::{ModRules, apply_rule_files, rules_of};
pub use same_mods::SameMods;
pub use scripts::{
    Compiler, ModScript, ScriptFile, compile_mod_scripts, compile_mod_scripts_in, is_entry,
    mod_scripts, mod_scripts_in, row_names,
};
pub use solver::{
    ModEntry, SolveError, SolvePause, SolvedMod, SolvedOrder, providers, solve_order,
    solve_order_pausing,
};
pub use space::{GeneratorSection, ProviderSection, SpaceSections, SpaceWay};
pub use styles::{
    BASE_STYLES, PERMILLE_RANGE, SaberStyle, mod_saber_styles, mod_saber_styles_in,
    parse_style_toml, saber_styles_digest, style_files, styles_allowed,
};
pub use text::{
    LineNumbers, TalkLine, TextLine, assign, mod_text_lines, mod_text_lines_in, parse_text_toml,
    patch_text_keys, resolve_text_keys, text_files, text_key, unwritable, valid_key,
};
pub use vehicle::{HandlingKeySection, HandlingSection, TurnSection, VehicleSections};
