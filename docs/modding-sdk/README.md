# kjk Modding SDK (Tier 1, `engine_api = "0.1"`)

`kjk` stages every mod **virtually** over untouched game installs using scoped profiles (`profiles/<name>.toml`). Your base KOTOR / TSL / JA folder never has files overwritten, and two co-op players automatically verify identical rulebooks, virtual patches, and merged records before starting a session.

## What Tier-1 Mods Can Do

Tier-1 mods combine up to four declarative layers:

1. **Runtime Rule Overlays (`rules/*.toml`)** — tune movement, combat, XP, cooldowns, and rulebook constants checked against valid min/max bounds (`RuleBook::apply_toml`).
2. **Field-Level Record Merges (`records/*.rec.toml`)** — create, edit, or tombstone 2DA rows and global/module GFF templates (`RecordDB`) with:
   - Module-scoped template IDs (`k1:mod/<module>/<kind>/<resref>`) so per-module items/creatures never collide.
   - Post-merge row references (`{ ref_row = "spells:kjk_force_push" }`) resolved automatically after all 2DA rows are numbered.
   - Valid TOML list mutations (`{ add = [...], remove = [...] }`), scalar edits, `{ clear = true }`, and tombstones (`deleted = true`).
3. **Override Assets (`override/`)** — textures, models, sounds, GUI layouts, or custom assets layered cleanly in solved load order.
4. **Legacy TSLPatcher Mods (`kind = "tsl_patch"` in a profile)** — existing community TSLPatcher / HoloPatcher mods (`tslpatchdata/`) executed virtually into `kjk`'s content-addressed cache (`store`), including in-process cross-platform NWScript compilation (`[CompileList]`).

## Quickstart

```sh
# 1. Scaffold a starter mod (rules, records, or hybrid)
kjk mod new ./my_force_mod --template tier1-hybrid --game tsl

# 2. Validate manifest, rules, and record patches (JSON output supported)
kjk mod check ./my_force_mod --format json

# 3. Validate an entire staging profile (load order, cycles, conflicts, rules)
kjk mod check ./profiles/my_run.toml --format json
kjk profile check ./profiles/my_run.toml --json

# 4. Compare a virtual overlay against a legacy HoloPatcher/TSLPatcher reference
kjk mod legacy-parity ./virtual_overlay --against ./legacy_patched --format json
```

See [tier1-spec.md](tier1-spec.md) for the complete schema reference.
