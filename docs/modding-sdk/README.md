# kjk Modding SDK (Tier 1, `engine_api = "0.1"`)

`kjk` stages every mod **virtually** over untouched game installs using scoped profiles (`profiles/<name>.toml`). Your base KOTOR / TSL / Jedi Academy folder never has files overwritten, and two co-op players automatically verify identical rulebooks, virtual patches, and merged records before starting a session.

## What Tier-1 Mods and Profiles Support

A Tier-1 mod directory (`mod.toml`) can combine up to three declarative layers:

1. **Runtime Rule Overlays (`rules/*.toml`)** — tune movement, combat, XP, cooldowns, and rulebook constants checked against valid min/max bounds. Supported for `k1`, `tsl`, and `ja` (Jedi Academy supports rules-only mods).
2. **Field-Level Record Merges (`records/*.rec.toml`)** — create, edit, or tombstone 2DA rows and global/module GFF templates (`k1` and `tsl` only) with:
   - Module-scoped template IDs (`k1:mod/<module>/<kind>/<resref>`) so per-module items/creatures never collide.
   - Post-merge row references (`{ ref_row = "spells:kjk_force_push" }`) resolved automatically after all 2DA rows are numbered.
   - Valid TOML list mutations (`{ add = [...], remove = [...] }`), scalar edits, `{ clear = true }`, and tombstones (`deleted = true`).
3. **Override Assets (`override/`)** — textures, models, sounds, GUI layouts, or custom assets staged virtually (`k1` and `tsl`).

Separately, a staging profile (`profiles/<name>.toml`) can also mount:

- **Legacy TSLPatcher Mods (`kind = "tsl_patch"` in `[[layers]]`)** — existing community TSLPatcher / HoloPatcher mods (`tslpatchdata/` or `changes.ini` / `namespaces.ini`, `k1` and `tsl` only) executed virtually into `kjk`'s content-addressed cache (`KJK_STORE` or the OS cache directory), including in-process cross-platform NWScript compilation (`[CompileList]`).

### Precedence Model

- **Override assets (`override/`, loose files) and `tsl_patch` outputs** follow their exact order in the profile's `[[layers]]` (later enabled layers win; a `mod_folder` placed after a `tsl_patch` layer overrides the patcher's output, and each `tsl_patch` layer sees earlier `mod_folder` and `tsl_patch` layers when running).
- **`rules/*.toml` overlays** follow the profile's `[[layers]]` order interleaved with the solved dependency order among `mod.toml` mods, with any profile-level `rules_override` applied last.
- **`records/*.rec.toml` merges** run in solved dependency order (using the profile `[[layers]]` index as the primary tie-breaker) and layer **on top** of base, `mod_folder`, and materialized `tsl_patch` resources.

## Quickstart

```sh
# 1. Scaffold a starter mod (tier1-rules for k1/tsl/ja; tier1-records or tier1-hybrid for k1/tsl)
kjk mod new ./my_force_mod --template tier1-hybrid --game tsl

# 2. Validate manifest, rules, and record patches (--json or --format json supported)
kjk mod check ./my_force_mod --json

# 3. Validate an entire staging profile (paths, load order, cycles, conflicts, rules)
kjk mod check ./profiles/my_run.toml --json
kjk profile check ./profiles/my_run.toml --json

# 4. Compare a virtual overlay against a legacy HoloPatcher/TSLPatcher-patched game folder
kjk mod legacy-parity ./virtual_overlay --against ./legacy_patched --only-source --json
```

See [tier1-spec.md](tier1-spec.md) for the complete schema reference.

A Tier-3 mod also brings code as a WebAssembly module. [tier3-spec.md](tier3-spec.md) describes its `[wasm]` section, `kjk mod build`, and what co-op peers and replays compare.
