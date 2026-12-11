//! Living World tooling: module scene dumper, choreography schema, and
//! deterministic validator shared between the OpenCode local-model workflow
//! (M3/M4) and the view-layer Ambient Director (M2).

pub mod director;
pub mod dump;
pub mod schema;

pub use schema::{
    BehaviorPreset, ChoreographyPack, NpcAssignment, NpcCard, PlaceableCard, SceneDump,
    ScriptFlags, Tone, ValidationIssue, ValidationReport, validate_pack,
};
