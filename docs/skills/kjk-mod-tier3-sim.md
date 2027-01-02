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
- `kjk mod test` plays a short fight with the mod and compares two games (`--verify-determinism`) or the same moment before and after a rewind (`--verify-rollback`). It fails when they differ, when the mod cannot be loaded, when no call succeeded, or when a call that was not for an event failed. `calls` in the report is the number of calls of the mod's functions. With 0 calls, nothing of the mod was tested.

## 4. Engine API 0.3 and Sim ABI v7 (frozen)
- A mod with `engine_api = "0.3"` may replace the game's combat with a `[sim]` section (`replaces = ["combat.action", "decide.combat_ai"]`, `locomotion_mode`, `switchable`, `mode_title`).
- Its module returns 7 from `kjk_abi_version()` and exports `kjk_combat_tick` and, for a switchable mode, `kjk_on_mode_change`. Both run on the host only.
- The module reads the world through the `"kjk_sim"` imports and changes it only through `emit_sim_cmd`, with at most 128 commands per call. While the game is paused, only seven commands run, and any other returns -7.
- Use `rng_next_u32` for random numbers. Each mod has its own sequence, saved with the game.
- Only the host's player turns a switchable mode on or off. The switch also works while the game is paused, and no time passes during it.
- In co-op, any player may end any pause with `Action::Resume`; a mod may request an automatic pause with `REQUEST_PAUSE`, never resume one.
- `docs/WASM.md`, section "Engine API 0.3", lists every import, command and error code.
