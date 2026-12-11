# KJK Mod Authoring Skill — Tier 3 Simulation WASM (`[wasm]`)

Use this skill when building **Tier-3 high-frequency simulation mods** in Rust targeting `wasm32-unknown-unknown` (custom movement physics, lightsaber stances, damage/status formulas, AI tactics, predicted actions, and entity components).

## 1. Zero-Dependency `#![no_std]` SDK (`mod_abi`)
- Depend on `mod_abi` with `default-features = false` (`#![no_std]`, zero `dlmalloc`, zero `format!`, zero `serde`).
- Use `mod_abi::sdk::*` helpers (`kjk_sim_mod!`, `CompReader`, `CompWriter`, `kjk_sin`/`kjk_cos`/`kjk_atan2`/`kjk_sqrt`).
- Keep hot hooks (`kjk_move_tick`, `kjk_component_tick`, `kjk_tick`, `kjk_eval_move`, `kjk_score`, `kjk_on_damage`) **100% pure** — store all per-entity state in `[components.<id>]` rather than WASM globals so prediction rewind is bit-exact.

## 2. Components & Bandwidth Discipline
- Prefer `sync = "authority_only"` for host-only state; use `sync = "all_peers"` only for predicted motion or HUD-visible rows (`<= 32 B/entity/mod`).
- For non-predicted HUD telemetry, mirror from `authority_only` into `all_peers` with `mirror = { from = "src_comp", every_ms = 100 }` (runs deterministically in `Stage::ModMirror`).
- Gate `kjk_move_tick` with `motion_require_feat` or `motion_require_component` in `[wasm]` so actors without the ability incur zero WASM calls.

## 3. Build, Verify & Benchmark
```bash
kjk mod build ./my-sim-mod
kjk mod check ./my-sim-mod --strict --json
kjk mod test ./my-sim-mod --verify-stateless --verify-determinism --verify-rollback --json
kjk mod bench ./my-sim-mod --ticks 1250 --runs 7 --rewind 50 --actors 40 --json
```
