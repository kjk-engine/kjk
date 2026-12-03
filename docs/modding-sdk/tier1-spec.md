# kjk Tier-1 Modding Specification (`engine_api = "0.1"`)

## 1. Directory Layout

```text
my_mod/
├── mod.toml                # Required manifest (engine_api = "0.1")
├── rules/*.toml            # Optional RuleBook overlays (sorted lexicographically)
├── records/*.rec.toml      # Optional RecordDB patches (sorted recursively)
└── override/...            # Optional loose override assets
```

Never place files directly into a game's install directory; point a profile's `[[layers]]` entry at the mod directory instead.

---

## 2. Manifest (`mod.toml`)

```toml
[mod]
id = "author.my_mod"         # Required: lowercase ASCII [a-z0-9._-]
name = "My Mod"              # Required display name
version = "0.1.0"            # Required version string
game = "k1"                  # Required: "k1" | "tsl" | "ja"
tier = 1                     # Optional (defaults to 1, must be 1)
engine_api = "0.1"           # Required, must be "0.1"
authors = ["Author"]         # Optional string array
description = "..."          # Optional description

[requires]
mods = []                    # Hard dependencies (must be active & load before this mod)
conflicts = []               # Hard incompatibilities (active presence fails validation)

[order]
after = []                   # Load after these mod IDs when present
before = []                  # Load before these mod IDs when present
optional_after = []          # Soft "load after" hint

[capabilities]
rules = true                 # Ships rules/*.toml
records = true               # Ships records/*.rec.toml
assets = false               # Ships loose override/ assets
tsl_patch = false            # Paired with tslpatchdata/
```

Unknown keys in any section or unsupported `engine_api` / `tier` values fail validation (`kjk mod check` exit code `2`).

### Topological Solver & Tie-Breaking

Dependencies (`requires.mods`, `order.after`, `order.optional_after`, and `order.before`) are solved via Kahn topological sorting. Whenever multiple mods are ready at the same step, the **player's declared `[[layers]]` index in their profile is the primary tie-breaker** (`mod.id` is used only when no profile index is present).

---

## 3. Rule Overlays (`rules/*.toml`)

Standard TOML tables or dotted keys targeting `RuleBook` fields (e.g. `[movement.ground]\nbase_speed = 300.0`). Every value is range-checked on load; invalid keys or out-of-range values fail `kjk mod check` with exit code `2`. Modified rules alter `rules::RuleBook::edition()` and `handshake_edition()`, enforced on co-op join.

---

## 4. Record Patches (`records/*.rec.toml`)

Every `.rec.toml` file must be strictly valid TOML and target canonical `RecordId` strings:

### Canonical `RecordId` Formats

- **2DA Row:** `<game>:2da/<table>/<label>` (case-insensitive; matched via the table's `label` column, or appended at a sequential row if absent)
- **Global Override GFF:** `<game>:override/<kind>/<resref>` (GFF types such as `uti`, `utc`, `dlg`, `utp`, `utd`, `utm`, `ute`, `uts`, `utt`, `utw`, `jrl`, `gui`, ...)
- **Module-Scoped GFF:** `<game>:mod/<module>/<kind>/<resref>` (scoped strictly to `<module>`'s resources)

### Single-Record vs Batch (`[[records]]`) Syntax

Single record in a file:

```toml
record = "k1:override/uti/my_blade"

[fields]
Cost = 250
Tag = "MY_BLADE"
```

Multiple records in one file (note TOML requires `[records.fields]` under `[[records]]`):

```toml
[[records]]
record = "k1:2da/spells/kjk_force_push"
[records.fields]
forcepoints = "25"
prerequisites = { ref_row = "spells:force_power_keep" }

[[records]]
record = "k1:2da/spells/obsolete_power"
deleted = true
```

### Supported Field Operations

| Form | Meaning | Scope |
| --- | --- | --- |
| `field = <scalar>` | Set string / int / float / bool | 2DA & GFF |
| `field = { clear = true }` | Blank 2DA cell (`****`) / remove GFF field | 2DA & GFF |
| `field = { ref_row = "<table>:<label>" }` | Resolve post-merge 2DA row index | 2DA & GFF (incl. inside list tables) |
| `field = { add = [...], remove = [...] }` | Add/remove matching GFF list structs | GFF lists |
| `deleted = true` | Tombstone row (`****`, preserves other indices) or GFF | Both (disallowed alongside `[fields]`) |

### Merging & Provenance

1. **Stage 1 (2DA merge):** All 2DA patches merge in solved mod order; missing rows and columns are appended cleanly. Disjoint column writes by different mods merge cleanly with zero conflicts; same-column collisions emit a structured `ConflictDiagnostic` (last writer wins).
2. **Stage 2 (`ref_row` resolution):** `{ ref_row = "<table>:<label>" }` references resolve against the final post-merge 2DA row indices. Unresolved references fail `RecordDB::build`.
3. **Stage 3 (GFF merge):** Global and module GFF edits apply in solved mod order with inline `{ ref_row }` resolution inside scalar fields, nested structs, and `{ add, remove }` list elements.

---

## 5. Legacy `tsl_patch` Layers & Save Survival

In `profiles/<name>.toml`, existing TSLPatcher mods mount cleanly without touching the base install:

```toml
[[layers]]
name = "hlfp"
kind = "tsl_patch"
path = "mods/HighLevelForcePowers"
namespace = "Standard" # optional namespaces.ini selection
enabled = true
```

Both `TslPatch` outputs and `RecordDB` digests (`RecordDB::digest()`) are hashed into `WorldData` under the `"profile"` group so co-op peers with differing mod states refuse connection cleanly.

Saves persist `spells.2da` and `feat.2da` row-label maps (`power_labels`, `feat_labels`). Reordering, adding, or removing power/feat mods remaps saved characters cleanly on load and strips missing modded powers/feats with structured warnings instead of silent ID drift.

---

## 6. CLI Reference (`kjk mod`)

- `kjk mod new <dir> --template <tier1-rules|tier1-records|tier1-hybrid> [--game <k1|tsl|ja>] [--id <id>] [--name <name>]`
  - Scaffolds a starter Tier-1 mod directory. Exits `2` if `<dir>` already exists and is non-empty.
- `kjk mod check <mod-or-profile> [--format <text|json>] [--strict]`
  - Validates a mod directory / `mod.toml` (manifest, `rules/*.toml`, `records/*.rec.toml`) or a profile TOML (profile schema, load-order solver, rule overlays, record syntax, and cross-mod field conflicts).
  - Exit `0`: valid (or clean with warnings unless `--strict` promotes conflicts/warnings to exit `2`).
  - Exit `2`: schema, rule, record, dependency, conflict, cycle, or I/O error.
- `kjk mod legacy-parity <source> --against <reference_dir> [--format <text|json>]`
  - Compares two directories semantically across 2DA, GFF, TLK, ERF/MOD, RIM, SSF, and NCS payloads (`patcher::parity`). Exit `0` on full semantic parity, `2` on differences.
