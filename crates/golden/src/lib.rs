//! Shared schema and assertion engine for the Classic KOTOR RTwP diagnostic
//! overlay (`rtwp debug`) and Golden KOTOR Scenarios (`data/golden/*.toml`).
//!
//! This crate intentionally stays Bevy-free so both headless simulation tests,
//! the console `await` command, the Bevy diagnostic overlay, and the `kjk
//! golden` launcher runner share one canonical schema and evaluator.

pub mod diag;
pub mod expect;
pub mod report;
pub mod scenario;
