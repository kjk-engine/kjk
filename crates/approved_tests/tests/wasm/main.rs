//! The approved tests of the WASM mod host (`--features wasm`), built as
//! one test binary. A file in this folder is built only when it is declared
//! here, which `cargo xtask publish-check` checks.

mod mod_hybrid_saber_blaster;
mod mod_predicted_motion_abi_v5;
mod mod_view_abi_v2;
mod phase2a3_wasm_host;
mod phase2a3_wasm_mods;
mod phase2a3_wasm_timing;
mod phase3_mod_notices;
mod phase3_sample_view_mod;
mod phase3_view_wasm;
mod phase4_mod_rpc_determinism;
