# kjk Tier-1 Modding Specification

## 1. Directory Layout

```text
my_mod/
├── mod.toml                # Required manifest
├── rules/*.toml            # Optional top-level rule overlays (sorted lexicographically; subfolders ignored)
├── records/*.rec.toml      # Optional record patches (k1/tsl only; sorted recursively)
├── powers/*.toml           # Optional power shapes for the mod's own spells.2da rows (k1/tsl only)
├── styles/*.toml           # Optional lightsaber styles (k1/tsl only)
├── text/*.toml             # Optional talk-table lines that records name by text key (k1/tsl only)
├── *.nss                   # Optional script sources, compiled when the profile loads (k1/tsl only)
└── override/...            # Optional loose override assets and script sources (k1/tsl)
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
engine_api = "0.3"           # Required: "0.1", "0.2" or "0.3"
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
styles = false               # Informational metadata (checked by `kjk mod check` warnings)
```

Unknown keys in any section or unsupported `engine_api` / `tier` values fail validation (`kjk mod check` exit code `2`).

### Engine API versions

The game accepts three values of `engine_api`. Version `"0.3"` is the newest, and it is frozen: later versions of kjk keep everything it defines.

- `"0.1"` covers everything in this file.
- `"0.2"` marks a mod written for Phase 4. The game reads it the same way as a `"0.1"` mod.
- `"0.3"` adds two sections, one key and two ABIs. A mod may replace parts of the simulation in a `[sim]` section. A mod may choose the character animation driver in a `[presentation]` section. A mod key may say what happens while the game is paused with `pause_policy`. A mod's modules may use Sim ABI v7 and View ABI v3.

A `[sim]` section, a `[presentation]` section or a `pause_policy` in a mod that declares an older version fails validation. A mod of any version may declare settings for the Options screen in `[settings.<key>]` tables. `docs/MODS.md` describes each section, and `docs/WASM.md` describes the ABIs.

`[capabilities]` flags are informational metadata only: `kjk mod check` warns when `rules = true` with no `rules/*.toml` files or `records = true` with no `records/*.rec.toml` files. It also warns when `powers = true` with no `powers/*.toml` files, or when a mod has `powers/*.toml` files and does not set `powers = true`. It warns about `styles = true` and `styles/*.toml` files in the same way. It also warns when `assets = false` and the mod has an `override/` folder, because the game reads that folder's files whatever the flag says. Setting a flag to `false` does **not** disable rules, records, assets, or TSLPatcher execution at runtime. Legacy TSLPatcher mods are mounted using a `kind = "tsl_patch"` layer in `profiles/<name>.toml`.

### Dependency Solver & Tie-Breaking

Dependencies (`requires.mods`, `order.after`, `order.before`, and `order.optional_after`) are ordered using topological dependency sorting. `requires.mods` and `order.after` fail validation if a target mod is missing or creates a cycle; `order.optional_after` ignores missing targets and drops any edge that would form a cycle. Whenever multiple mods are ready at the same step, the **player's declared `[[layers]]` index in their profile is the primary tie-breaker** (`mod.id` is used only when no profile index is present).

### Precedence Across Layer Types

1. **Assets (`override/`, loose files) and `tsl_patch` outputs** follow the exact order of `[[layers]]` in the profile. Later enabled layers win on collision: a `mod_folder` after a `tsl_patch` layer overrides the patcher's output, and each `tsl_patch` layer sees strictly preceding `mod_folder` and `tsl_patch` layers when it runs.
2. **Rule overlays (`rules/*.toml`)** follow the profile's `[[layers]]` order interleaved with the solved dependency order among `mod.toml` mods, with any profile-level `rules_override` applied last.
3. **Record patches (`records/*.rec.toml`)** merge in solved dependency order and layer **on top** of base install, `mod_folder`, and materialized `tsl_patch` resources.

---

## 3. Rule Overlays (`rules/*.toml`)

Top-level `.toml` files in `rules/` (sorted lexicographically; subdirectories under `rules/` are not loaded) use standard TOML tables or dotted keys targeting runtime rulebook fields (e.g. `[movement.ground]\nbase_speed = 300.0`). Every value is range-checked on load; invalid keys or out-of-range values fail `kjk mod check` with exit code `2`. Modified rules change the rulebook edition hash enforced when players join a co-op session.

### A mod's own numbers (`mods.<mod id>.*`)

A mod may define numbers of its own under `mods.<mod id>`, where `<mod id>` is the mod's own ID from `mod.toml`. The engine has no such rules, so no range check applies. Each value must be a number, and each key must use only lower-case letters, digits and `_`.

```toml
# rules/balance.toml of the mod `sith-bleed`
[mods.sith-bleed]
saber_bonus = 10
```

- A mod may define keys only under its own ID. A key under another mod's ID fails `kjk mod check` with exit code `2`, and fails the profile when it loads.
- A profile's `rules_override` and a rule folder that is not a mod may not set `mods.*` keys.
- The numbers are part of the rulebook edition hash, so co-op peers with different values refuse to join each other. A profile with no such numbers keeps the edition hash it had before.
- The engine reads a value by the mod's ID and the key. No engine code reads a mod's numbers yet. The hooks of a later version will read them.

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
| `field = "@<mod id>.<key>"` | Number of a mod's own talk-table line (see section 6) | 2DA & GFF (a GFF `LocString` field becomes that line) |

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

## 6. Lightsaber Styles (`styles/*.toml`, KOTOR 1 & TSL Only)

A mod can add a lightsaber style. A mod style is a variant of one of the five base styles: `fast`, `medium`, `strong`, `dual` and `staff`. It has a stance set of its own and three multipliers. A character fights in the style while it stands in the style's stance set and fights in the base style with any melee blade. Melee blades include lightsabers, vibroblades, swords, and quarterstaffs.

Each top-level `.toml` file in `styles/` lists `[[style]]` entries:

```toml
[[style]]
id = "form_zero"                # Lower-case letters, digits, `_` and `-`
base = "medium"                 # One of the five base styles
skeleton = "_humanoid_kotor"    # The Movie Duels skeleton whose stance set the style copies
damage_permille = 900           # Each multiplier is from 500 to 2000, and 1000 when left out
swing_time_permille = 1100
block_cost_permille = 800
who = { player = true, tags = ["*sith*"] }
```

The sample mod `samples/mods/form-zero` declares this style.

### What each key does

| Key | What it does |
| --- | --- |
| `id` | The style's name. Its stance set is named after its skeleton and its ID, as `_humanoid_kotor+form_zero`. |
| `base` | The base style whose moves the style plays. It applies to all melee blades that use that base style, including lightsabers, vibroblades, swords, and quarterstaffs. |
| `skeleton` | The stance set the style copies. The style's set has the same animations as the skeleton's set. |
| `damage_permille` | The damage of each blow, in thousandths of the base style's damage. The engine scales the blow's cadence, which the damage follows. |
| `swing_time_permille` | The time of each swing, in thousandths of the base style's time. It applies to the start that winds a swing up and to the attack itself. It does not change the damage of each blow, even on chained swings. |
| `block_cost_permille` | The block points each block of a blade blow spends, in thousandths of the base style's cost. It applies under the Advanced rules, where a block spends block points. The scaled cost decides the block. A block whose scaled cost is more than the blocker's block points is an empty block. A block that costs at least 1 point still costs at least 1 point. The factor does not change the block points a blaster bolt or a beast's attack takes from a block. It also does not change the points a character loses to an unblockable blow, to a blow at a character who does not guard, or to two swings that meet. |
| `who` | The characters who start in the style's set: `player = true` for a player's own character, `templates` for creatures by template, and `tags` for creatures by tag. A name may hold `*` for any run of characters, as in `data/duel_stances.toml`. An empty name, or a name of only spaces, is refused. Without `player = true` the style never applies to a player's own character, even when a template or a tag would match it. |

### Rules

- A style takes effect only under the Advanced combat rules and only where Movie Duels' skeletons are installed, because stance sets come from Movie Duels. Without them no character stands in the style's set.
- Each style's set is added after the sets that exist, so no other set changes its number. Each style's `who` row comes before the rows of `data/duel_stances.toml`, and a later style's row comes before an earlier one's.
- A style cannot give the base style new moves or new animations. The key `sequences` is refused. A style changes only the three numbers above.
- The engine holds each multiplier between 500 and 2000 thousandths. It does this after each style and each code hook has run, before the next one runs.
- A mod for Jedi Academy (`game = "ja"`) cannot declare styles. `kjk mod check` refuses its `styles/*.toml` files.
- When two mods declare a style with the same ID, the mod later in the solved order wins. `kjk mod check` on the profile warns about it, and fails with `--strict`.
- The styles are part of the level's script library digest. Co-op peers whose mods declare different styles refuse to join each other.
- A style changes no snapshot byte. A save stores the names of the stance sets, so a character keeps the style's set across a load with the same mods.

---

## 7. Text Lines (`text/*.toml`, KOTOR 1 & TSL Only)

A mod adds lines to the game's talk table in the top-level `.toml` files of its `text/` folder. Each file has one table, `[lines]`, of keys and texts:

```toml
# text/strings.toml
[lines]
name = "Force Bleed"
description = "The Force tears open the target's wounds."
```

A record field names a line by its text key, `"@<mod id>.<key>"`:

```toml
# records/spells.rec.toml
record = "tsl:2da/spells/SITH_BLEED"

[fields]
name = "@sith-bleed.name"
spelldesc = "@sith-bleed.description"
```

### Rules

- A key uses only lower-case letters, digits and `_`. A key that two of a mod's text files define fails the check.
- A text key may stand in a 2DA cell, in a GFF field, and as the `strref` of a GFF localized string (`{ strref = "@sith-bleed.name" }`). In a 2DA cell and as a `strref` it becomes the line's number. A GFF field whose whole value is a text key becomes a localized string that names the line. A GFF field of another type, such as a plain string or a number, cannot take a text key, and the load fails. The `text` of a localized string is the text itself, so `{ text = "@sith-bleed.name" }` stays as it is written.
- A record may name another mod's line. Checking a single mod only warns about a text key it does not define, because another mod may define it. Checking a profile, or loading it, fails on a text key that no mod defines.
- When the profile loads, the lines are added after the talk table's own lines. The mods' lines are numbered in the solved load order, and one mod's lines in the order of their keys. The same profile therefore numbers every line the same way on every machine.
- The text is stored as bytes in the talk table's code page. A character that neither Windows-1252 nor Windows-1251 can write fails the check.
- The talk table holds at most 16,777,216 lines. A higher number marks a line that the other game lends, so a mod's line that would get one fails the load.
- Jedi Academy mods have no talk table, and `kjk mod check` refuses their `text/*.toml` files.
- The line numbers and texts are part of the record digest, and so of the profile's digest. Co-op peers with different lines refuse to join each other.
- No `dialog.tlk` is written. The lines are added to the talk table in memory.

---

## 8. Scripts (`*.nss`, KOTOR 1 & TSL Only)

kjk compiles a mod folder's NWScript source when it loads the profile. It compiles the `.nss` files at the top of the mod folder and in `override/`, and in TSL also those one folder deeper in `override/`. A file without `main` or `StartingConditional` is an include, and only scripts that include it compile it. The mod needs no `.ncs` files, and the repository refuses them.

- A script that does not compile stops the load. The error names the mod, the file and the line.
- A compiled script is served exactly where the profile would serve the mod's other files, as if the `.ncs` stood beside its `.nss`.
  - Inside one mod folder, a file at the folder's top level comes before one in `override/`. The top level of `override/` comes before its subfolders, and the subfolders come in name order.
  - Across the profile's layers, a later layer comes first. A later layer's `.ncs` (a `tsl_patch` layer, a plain folder or another mod) comes before the mod's compiled script, and the mod's compiled script comes before an earlier layer's `.ncs`. A `.ncs` in the same folder as its `.nss` gives way to the compiled source.
- An include (`#include "name"`) that several Tier-1 mods have is read from the mod last in the solved load order, the order the records merge in. An include that a later `tsl_patch` layer, a plain folder or the game's `override/` serves over every mod's copy is read from there.
- The compiled scripts are part of the record digest, and so of the profile's digest.

### Row numbers in scripts (`ROW_<TABLE>_<LABEL>`)

A script names a row of a merged 2DA table as `ROW_<TABLE>_<LABEL>`. The compiler writes in the row's number after every mod's records are merged. The table and the label are matched without regard to case. The number is the row's install number, the number the game's own scripts speak. On KOTOR 1 kjk serves `spells.2da` and `feat.2da` with other numbers inside the engine, and a script still gets the install number. A name with no label after the table, such as `ROW_SPELLS_`, names no row.

```c
// The poison.2da row SITH_BLEED and the effecticon.2da row SITH_BLEED.
ApplyEffectToObject(DURATION_TYPE_PERMANENT, EffectPoison(ROW_POISON_SITH_BLEED), oTarget);
effect eIcon = SetEffectIcon(EffectVisualEffect(VFX_PRO_AFFLICT), ROW_EFFECTICON_SITH_BLEED);
```

A name the script defines itself wins over a row name. A row name that matches no row fails to compile, as any unknown name does.

---

## 9. Legacy `tsl_patch` Layers & Save Survival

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

## 10. Offline Validation vs Install-Time Checks

`kjk mod check` runs **offline** for everything except scripts. It verifies:
- `mod.toml` schema, normalized IDs, `engine_api`, `tier`, game key, and `[capabilities]` warnings.
- Profile schema, layer paths (`mod_folder` and `tsl_patch` directories and `tslpatchdata`/INI presence), dependency solving, conflicts, and cycle detection.
- Top-level `rules/*.toml` syntax and min/max range bounds, and that `mods.*` keys use the mod's own ID.
- `text/*.toml` syntax, keys and characters, and that every text key in a record names a defined line.
- `styles/*.toml` syntax, keys, IDs, base styles, multiplier ranges and `who` rows. It refuses an empty or blank name in `who.templates` or `who.tags`, and any style file on a mod for Jedi Academy. It warns about a style ID that two mods declare. Where Movie Duels is installed, it warns about a skeleton that names none of its skeletons.
- `powers/*.toml` syntax, keys, shape names and levels. It refuses a shape that a mod row may not take, and a first-party row that the engine already casts as a power. Checking a single mod only warns about a label that no record patch and no first-party row defines, because another mod may define it. Checking a profile reads the profile's merged `spells.2da` when the game is installed. A label that this table has passes, whether a `tsl_patch` layer, a loose `spells.2da` or the game's own table defines it. A label that the table lacks fails. Without an install the check warns about the label and does not fail.
- `records/*.rec.toml` syntax, game key match, offline patch validity (rejecting 2DA `{ add/remove }` list ops, non-scalar 2DA edits, and GFF field labels over 16 bytes), and cross-mod static field conflicts.

When it finds an install of the mod's game, `kjk mod check` also merges the records over the clean install and compiles every script, as loading the profile does. It warns about a `spells.2da` row whose `impactscript` names a script that no layer serves, because casting that power does nothing. Without an install it reports that the scripts were not compiled. Checking a single mod that names another mod's text lines does not compile its scripts, because the mod loads only with that other mod. A profile check ignores `tsl_patch` layers here.

Opening the profile against an actual game install additionally checks install-dependent constraints:
- Whether `{ ref_row = "<table>:<label>" }` targets resolve in the merged 2DA tables.
- Whether `<game>:mod/<module>/...` targets an existing module.
- Whether `<game>:override/<kind>/<resref>` collides with a resource owned exclusively inside a module archive.
- Full `tsl_patch` execution (`changes.ini` / `namespaces.ini` / `[CompileList]`).

---

## 11. CLI Reference (`kjk mod`)

- `kjk mod new <dir> --template <tier1-rules|tier1-records|tier1-hybrid> [--game <k1|tsl|ja>] [--id <id>] [--name <name>]`
  - Scaffolds a starter Tier-1 mod directory. Exits `2` if `<dir>` already exists and is non-empty, or if `--game ja` is passed with `tier1-records` or `tier1-hybrid`.
- `kjk mod check <mod-or-profile> [--format <text|json> | --json] [--strict]`
  - Validates a mod directory / `mod.toml` or a profile `.toml` offline, and compiles the mods' scripts when it finds an install of the game.
  - The summary line counts the text lines and the compiled scripts, for example `2 text line(s), 1 script(s) compiled`. The JSON output has the fields `text_lines` and `scripts_compiled` (`null` when nothing was compiled).
  - Exit `0`: validation succeeded. Any non-fatal warnings (or non-strict record conflicts) are included in the output.
  - Exit `2`: validation failed due to a schema, rule, record, missing path, dependency, cycle, or I/O error — or due to a conflict/warning when `--strict` is set.
- `kjk mod legacy-parity <source> --against <reference_dir> [--only-source] [--format <text|json> | --json]`
  - Compares two directories semantically across 2DA, GFF, TLK, ERF/MOD, RIM, SSF, and NCS payloads.
  - By default, compares the full union of files in both directories (best when comparing two overlay trees or two full game trees).
  - Pass `--only-source` when comparing a virtual overlay (such as a cached `<store>/vpatch-v2/<prefix>/<digest>/files` directory) directly against a full HoloPatcher/TSLPatcher-patched game install so untouched vanilla files in `--against` are ignored.
  - Exit `0` on full semantic parity, `2` on missing files or semantic differences.
