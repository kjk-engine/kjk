# KJK Mod Authoring Skill — Tier 2 (Host-Only Cold Event Scripts)

Use this skill when building **Tier-2 event-driven mods** (quests, bounties, dialogue actions/conditions, item triggers, module entry handlers, and save schema upgrades).

## 1. Execution Model & Sandbox
- Tier-2 scripts run **host-only** on cold simulation hooks (`on_module_enter`, `on_trigger`, `on_dialog_cond`, `on_dialog_action`, `on_item_use`, `on_entity_death`, `on_quest_stage`, `on_save_upgrade`).
- Never runs per-tick (`on_tick` / `on_update` do not exist by design).
- Deterministic sandbox: no wall-clock time, no OS I/O, no ambient RNG, canonicalized floats (`canon_f32`), shared op budget (`5,000` for a function that answers an event, `25,000` for the others ops/call across nested calls), and `ColdCx` atomic savepoint rollback on any runtime error.

## 2. Persistent State (`ModKvStore` & Per-Mod RNG)
- Declare `kv = true` in `[capabilities]` and optional `[kv]` quotas (`max_bytes <= 32768`, `max_keys <= 256`, `all_peers_max_bytes <= 1024`, `exported_prefixes = ["public."]`).
- Default sync scope is `authority_only` (kept dormant on disk if a mod is temporarily disabled under `SaveLoadPolicy::Fit`).
- Use `all_peers` KV (`<= 1 KiB/mod`) only for small quest state read by `[view_wasm]` HUDs.
- Use `cx.rng_u32()` for deterministic isolated per-mod randomness keyed by `(world_seed, blake3(mod_id), counter++)`.

## 3. Save Schema Upgrades
- Increment `[mod].schema_version` when migrating KV/component keys.
- `on_save_upgrade(from_schema, to_schema, cx)` receives `u32::MAX` (`LEGACY_SCHEMA_VERSION`) for pre-Phase-4 saves with existing data and `0` when the mod is brand-new to the save.

## 4. Validate & Test
```bash
kjk mod check ./my-quest-mod --json
kjk mod test ./my-quest-mod --verify-determinism --verify-rollback --json
kjk save inspect ./saves/0001 --json
```
- `kjk mod test` plays a short fight with the mod and compares two games (`--verify-determinism`) or the same moment before and after a rewind (`--verify-rollback`). It fails when they differ, when the mod cannot be loaded, when no call succeeded, or when a call that was not for an event failed. `calls` in the report is the number of calls of the mod's functions. With 0 calls, nothing of the mod was tested.
