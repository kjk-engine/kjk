# kjk Tier-1 Modding Specification (`engine_api = "0.1"`)

## 1. Directory Layout

```text
my_mod/
├── mod.toml                # Required manifest (engine_api = "0.1")
├── rules/*.toml            # Optional top-level rule overlays (sorted lexicographically; subfolders ignored)
├── records/*.rec.toml      # Optional record patches (k1/tsl only; sorted recursively)
├── powers/*.toml           # Optional power shapes for the mod's own spells.2da rows (k1/tsl only)
└── override/...            # Optional loose override assets (k1/tsl)
```

Never place files directly into a game's install directory; point a profile's `[[layers]]` entry at the mod directory instead.

---

## 2. Manifest (`mod.toml`)

```toml
[mod]
id = "author.my_mod"         # Required: ASCII [a-z0-9._-] (normalized to lowercase; cannot start/end with `.` or `-`)
name = "My Mod"              # Required display name
version = "0.1.0"            # Required version string
game = "k1"                  # Required: "k1" | "tsl" | "ja" (`ja` supports rules only)
tier = 1                     # Optional (defaults to 1, must be 1)
engine_api = "0.1"           # Required, must be "0.1"
authors = ["Author"]         # Optional string array
description = "..."          # Optional description

[requires]
mods = []                    # Hard dependencies (must be active & load before this mod)
conflicts = []               # Hard incompatibilities (active presence fails validation)

[order]
after = []                   # Hard "load after" dependency (target must be active; loads before this mod)
before = []                  # Load before these mod IDs when present (ignored if absent)
optional_after = []          # Soft "load after" hint (ignores missing targets and skips cycle-forming edges)

[capabilities]
rules = true                 # Informational metadata (checked by `kjk mod check` warnings)
records = true               # Informational metadata (checked by `kjk mod check` warnings)
assets = false               # Informational metadata only
tsl_patch = false            # Informational metadata only; TSLPatcher mods mount via `kind = "tsl_patch"` in a profile
powers = false               # Informational metadata (checked by `kjk mod check` warnings)
```

Unknown keys in any section or unsupported `engine_api` / `tier` values fail validation (`kjk mod check` exit code `2`).

`[capabilities]` flags are informational metadata only: `kjk mod check` warns when `rules = true` with no `rules/*.toml` files or `records = true` with no `records/*.rec.toml` files. It also warns when `powers = true` with no `powers/*.toml` files, or when a mod has `powers/*.toml` files and does not set `powers = true`. Setting a flag to `false` does **not** disable rules, records, assets, or TSLPatcher execution at runtime. Legacy TSLPatcher mods are mounted using a `kind = "tsl_patch"` layer in `profiles/<name>.toml`.

### Dependency Solver & Tie-Breaking

Dependencies (`requires.mods`, `order.after`, `order.before`, and `order.optional_after`) are ordered using topological dependency sorting. `requires.mods` and `order.after` fail validation if a target mod is missing or creates a cycle; `order.optional_after` ignores missing targets and drops any edge that would form a cycle. Whenever multiple mods are ready at the same step, the **player's declared `[[layers]]` index in their profile is the primary tie-breaker** (`mod.id` is used only when no profile index is present).

### Precedence Across Layer Types

1. **Assets (`override/`, loose files) and `tsl_patch` outputs** follow the exact order of `[[layers]]` in the profile. Later enabled layers win on collision: a `mod_folder` after a `tsl_patch` layer overrides the patcher's output, and each `tsl_patch` layer sees strictly preceding `mod_folder` and `tsl_patch` layers when it runs.
2. **Rule overlays (`rules/*.toml`)** follow the profile's `[[layers]]` order interleaved with the solved dependency order among `mod.toml` mods, with any profile-level `rules_override` applied last.
3. **Record patches (`records/*.rec.toml`)** merge in solved dependency order and layer **on top** of base install, `mod_folder`, and materialized `tsl_patch` resources.

---

## 3. Rule Overlays (`rules/*.toml`)

Top-level `.toml` files in `rules/` (sorted lexicographically; subdirectories under `rules/` are not loaded) use standard TOML tables or dotted keys targeting runtime rulebook fields (e.g. `[movement.ground]\nbase_speed = 300.0`). Every value is range-checked on load; invalid keys or out-of-range values fail `kjk mod check` with exit code `2`. Modified rules change the rulebook edition hash enforced when players join a co-op session.

Jedi Academy (`ja`) supports rule-overlay mods (`--template tier1-rules`) and does not support `records/*.rec.toml` patches or `tsl_patch` layers.

---

## 4. Record Patches (`records/*.rec.toml`, KOTOR 1 & TSL Only)

Every `.rec.toml` file must be strictly valid TOML and target canonical record ID strings:

### Canonical Record ID Formats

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

1. **Stage 1 (2DA merge):** All 2DA patches merge in solved mod order; missing rows and columns are appended cleanly. Disjoint column writes by different mods merge cleanly with zero conflicts; same-column collisions emit a field conflict diagnostic (last writer wins).
2. **Stage 2 (`ref_row` resolution):** `{ ref_row = "<table>:<label>" }` references resolve against the final post-merge 2DA row indices. Unresolved references fail when opening the profiled install.
3. **Stage 3 (GFF merge):** Global and module GFF edits apply in solved mod order with inline `{ ref_row }` resolution inside scalar fields, nested structs, and `{ add, remove }` list elements.

---

## 5. Power Shapes (`powers/*.toml`, KOTOR 1 & TSL Only)

A mod that adds a row to `spells.2da` can tell the engine to cast that row as one of the engine's own Force powers. Without a power file, a mod row is cast by its impact script alone. With one, the engine casts the row as the power it names, at the level it names. The row's own columns still decide its Force point cost, range, icon, name and prerequisites.

Each top-level `.toml` file in `powers/` lists `[[power]]` entries. An entry has exactly three keys:

```toml
[[power]]
row = "STORM_BOLT"     # The row's label in spells.2da
shape = "lightning"    # One of the shapes a mod row may take (see below)
level = 2              # 1, 2 or 3
```

The level is the rank of the power. For the `lightning` shape, level 1 acts as Force Shock, level 2 as Force Lightning, and level 3 as Force Storm. The sample mod `samples/mods/storm-bolt` declares one row this way.

### Shapes a mod row may take

A mod row may take 11 of the engine's 17 shapes: `push`, `lightning`, `drain`, `grip`, `heal`, `rage`, `sight`, `valor`, `resist`, `slow` and `dispel`.

The engine refuses the other six, because each depends on the first-party rows:

| Shape | Why a mod row cannot take it |
| --- | --- |
| `pull` | Force Pull is cast from Force Push's row and has no row of its own. |
| `stun` | The crowd control shape chooses its effect, reach and splash by the first-party row. |
| `mind_trick` | The mind trick shape runs an impact script only for the droid rows and KOTOR 2's own rows, which it finds by their row numbers. |
| `speed`, `protect`, `absorb` | The engine matches the lasting effects of a toggled power to its toggle by the first-party rows alone. |

An enemy who knows a mod row of the `dispel` shape may cast it at a target with no running power to end. An enemy checks for such a power only before it casts the first-party Force Suppression or Force Breach rows.

### Rules

- A label must name a row that a mod's record patch adds, or a first-party row the engine does not already cast as a power. A mod cannot change the shape of a first-party power such as `FORCE_POWER_LIGHTNING`.
- When two or more mods declare the same row, the mod latest in the solved order wins. `kjk mod check` on the profile warns about it once and names every mod that declares the row. With `--strict` the check fails.
- Jedi Academy (`ja`) mods cannot have `powers/*.toml` files. `kjk mod check` fails on one that does.
- Power shapes are part of the level's script library digest. Co-op peers whose mods give rows different shapes refuse to join each other.
- A save keeps the label of every power a character knows, so a character keeps a mod's power across a change in row numbers.

---

## 6. Legacy `tsl_patch` Layers & Save Survival

In `profiles/<name>.toml`, existing TSLPatcher mods mount cleanly without touching the base install (`k1` and `tsl` only):

```toml
[[layers]]
name = "hlfp"
kind = "tsl_patch"
path = "mods/HighLevelForcePowers"
namespace = "Standard" # optional namespaces.ini selection
enabled = true
```

When the profile is opened, each enabled `tsl_patch` layer is materialized into a cached virtual overlay directory under `<store>/vpatch-v2/<prefix>/<digest>/files` (where `<store>` is `KJK_STORE` or your OS cache folder, and the exact directory path is logged at launch). Both materialized `tsl_patch` outputs and merged record digests are hashed into the co-op profile world state so peers with differing mod states refuse connection cleanly.

Saves persist `spells.2da` and `feat.2da` row-label maps (`power_labels`, `feat_labels`). Reordering, adding, or removing power/feat mods remaps saved characters cleanly on load and strips missing modded powers/feats with structured warnings instead of silent ID drift.

---

## 7. Offline Validation vs Install-Time Checks

`kjk mod check` runs **offline** without opening a game install folder. It verifies:
- `mod.toml` schema, normalized IDs, `engine_api`, `tier`, game key, and `[capabilities]` warnings.
- Profile schema, layer paths (`mod_folder` and `tsl_patch` directories and `tslpatchdata`/INI presence), dependency solving, conflicts, and cycle detection.
- Top-level `rules/*.toml` syntax and min/max range bounds.
- `powers/*.toml` syntax, keys, shape names and levels. It refuses a shape that a mod row may not take, and a first-party row that the engine already casts as a power. Checking a single mod only warns about a label that no record patch and no first-party row defines, because another mod may define it. Checking a profile reads the profile's merged `spells.2da` when the game is installed. A label that this table has passes, whether a `tsl_patch` layer, a loose `spells.2da` or the game's own table defines it. A label that the table lacks fails. Without an install the check warns about the label and does not fail.
- `records/*.rec.toml` syntax, game key match, offline patch validity (rejecting 2DA `{ add/remove }` list ops, non-scalar 2DA edits, and GFF field labels over 16 bytes), and cross-mod static field conflicts.

Opening the profile against an actual game install additionally checks install-dependent constraints:
- Whether `{ ref_row = "<table>:<label>" }` targets resolve in the merged 2DA tables.
- Whether `<game>:mod/<module>/...` targets an existing module.
- Whether `<game>:override/<kind>/<resref>` collides with a resource owned exclusively inside a module archive.
- Full `tsl_patch` execution (`changes.ini` / `namespaces.ini` / `[CompileList]`).

---

## 8. CLI Reference (`kjk mod`)

- `kjk mod new <dir> --template <tier1-rules|tier1-records|tier1-hybrid> [--game <k1|tsl|ja>] [--id <id>] [--name <name>]`
  - Scaffolds a starter Tier-1 mod directory. Exits `2` if `<dir>` already exists and is non-empty, or if `--game ja` is passed with `tier1-records` or `tier1-hybrid`.
- `kjk mod check <mod-or-profile> [--format <text|json> | --json] [--strict]`
  - Validates a mod directory / `mod.toml` or a profile `.toml` offline.
  - Exit `0`: validation succeeded. Any non-fatal warnings (or non-strict record conflicts) are included in the output.
  - Exit `2`: validation failed due to a schema, rule, record, missing path, dependency, cycle, or I/O error — or due to a conflict/warning when `--strict` is set.
- `kjk mod legacy-parity <source> --against <reference_dir> [--only-source] [--format <text|json> | --json]`
  - Compares two directories semantically across 2DA, GFF, TLK, ERF/MOD, RIM, SSF, and NCS payloads.
  - By default, compares the full union of files in both directories (best when comparing two overlay trees or two full game trees).
  - Pass `--only-source` when comparing a virtual overlay (such as a cached `<store>/vpatch-v2/<prefix>/<digest>/files` directory) directly against a full HoloPatcher/TSLPatcher-patched game install so untouched vanilla files in `--against` are ignored.
  - Exit `0` on full semantic parity, `2` on missing files or semantic differences.
