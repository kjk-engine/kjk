# kjk Tier-1 Modding Specification

## 1. Directory Layout

```text
my_mod/
├── mod.toml                # Required manifest
├── README.md               # Optional page about the mod for other people
├── CHANGELOG.md            # Optional list of the versions and their changes
├── LICENSE                 # Optional text of the licence
├── rules/*.toml            # Optional top-level rule overlays (sorted lexicographically; subfolders ignored)
├── records/*.rec.toml      # Optional record patches (k1/tsl only; sorted recursively)
├── powers/*.toml           # Optional power shapes for the mod's own spells.2da rows (k1/tsl only)
├── styles/*.toml           # Optional lightsaber styles (k1/tsl only)
├── text/*.toml             # Optional talk-table lines that records name by text key (k1/tsl only)
├── *.nss                   # Optional script sources, compiled when the profile loads (k1/tsl only)
├── override/...            # Optional loose override assets and script sources (k1/tsl)
├── models/<name>.glb       # Optional models, and <name>.kjkmdl.toml files (k1/tsl, models-and-pictures.md)
├── textures/<name>.png     # Optional pictures, and <name>.txi files (k1/tsl, models-and-pictures.md)
├── areas/<module>.toml     # Optional changes to a level (engine_api 0.4, section 12)
├── maps/<module>.toml      # Optional new maps built from existing rooms (engine_api 0.4)
├── lighting/kinds.toml     # Optional light kinds (engine_api 0.4)
├── bakes/<module>/...      # Optional baked lighting of a level (engine_api 0.4)
└── ja/cuts/<level>.toml    # Optional Jedi Academy rooms cut from a level (engine_api 0.4)
```

Never place files directly into a game's install directory; point a profile's `[[layers]]` entry at the mod directory instead.

Some files in a mod folder are never part of the mod. Section 13 lists them.

---

## 2. Manifest (`mod.toml`)

```toml
[mod]
id = "author.my_mod"         # Required: ASCII [a-z0-9._-] (normalized to lowercase; cannot start/end with `.` or `-`)
name = "My Mod"              # Required display name
version = "0.1.0"            # Required version string
game = "k1"                  # Required: "k1" | "tsl" | "ja" (`ja` supports rules only), or ["k1", "tsl"] for both KOTOR games
tier = 1                     # Optional (defaults to 1). 1, 2 and 3 are allowed, and the number changes nothing
engine_api = "0.4"           # Required: "0.1", "0.2", "0.3" or "0.4"
authors = ["Author"]         # Optional string array with the names of the makers as other players see them
description = "..."          # Optional description
license = "CC-BY-4.0"        # Optional short name of the licence (letters, digits, `.`, `-` and `+`, at most 64)
repository = "https://github.com/author/my-mod" # Optional address of the mod's repository (`https` only, no login, at most 200 characters)
redistributable = false      # Optional: true when others may pass the mod on

[requires]
mods = []                    # Hard dependencies (must be active & load before this mod)
interfaces = []              # Interfaces that kjk or another active mod must provide, such as "combat.realtime@1"
games = []                   # Optional: "ja" when the mod needs Jedi Academy. "k1" and "tsl" name the profile's game.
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
areas = false                # Required for `areas/` (engine_api 0.4)
lighting = false             # Required for `lighting/` and `bakes/` (engine_api 0.4)
maps = false                 # Required for `maps/` (engine_api 0.4)
ja_assets = false            # Required for `ja/` and any Jedi Academy asset (engine_api 0.4)
remove_vehicles = false      # Required to remove vehicles that the mod did not create
```

A mod with `game = ["k1", "tsl"]` loads in the profiles of both KOTOR games, and in each profile it counts as a mod of that game. It suits models, textures and room files, which name their own rooms. A record patch names its game, and a profile of the other game refuses it, so such patches belong in a mod for one game. `kjk mod check` checks the mod for the first game of the list. kjk Studio cannot edit such a mod.

Unknown keys in any section or unsupported `engine_api` / `tier` values fail validation (`kjk mod check` exit code `2`).

### What the engine provides

kjk itself provides these interfaces. A mod names them in `[requires].interfaces`. No mod may provide or replace one of these names, in any version.

| Interface | When kjk provides it |
| --- | --- |
| `game.k1@1` | The profile is for KOTOR. |
| `game.tsl@1` | The profile is for KOTOR II. |
| `game.ja@1` | Jedi Academy is installed, and the profile does not turn it off. |
| `combat.realtime@1` | The same as `game.ja@1`, because Jedi Academy combat uses Jedi Academy's animations. |
| `combat.classic@1` | Always. |
| `kjk.store@1`, `kjk.interop@1`, `kjk.systems@1`, `kjk.economy@1`, `kjk.world@1`, `kjk.vehicle@1`, `kjk.space@1`, `kjk.faction@1`, `kjk.interact@1`, `kjk.view_tables@1`, `kjk.view_vehicle@1` | Always. They are for the scripts and the modules of a mod, and [`tier2-spec.md`](tier2-spec.md) and [`tier3-spec.md`](tier3-spec.md) describe them. |

`games = ["ja"]` means the same as `interfaces = ["game.ja@1"]`, and `"k1"` and `"tsl"` work the same way. A mod must have every game that it lists. `games = ["k1", "tsl"]` therefore never loads, because a profile is for one game. A mod that sets `ja_assets = true` requires `game.ja@1` without writing it.

A mod that needs Jedi Academy pauses while Jedi Academy is off or not installed. Every mod that requires the paused mod pauses too. The game starts in Classic combat without these mods, and it names them in the log. The mods load again when Jedi Academy is on again. The issue code is `M103`.

A kjk build older than the key `games` refuses a `mod.toml` that has it. Write `interfaces = ["game.ja@1"]` in a mod that an older build must be able to read. An older build still refuses to load that mod, because it does not provide the interface.

### Engine API versions

The game accepts four values of `engine_api`. Version `"0.4"` is the newest. Later versions of kjk keep everything that versions `"0.3"` and `"0.4"` define.

- `"0.1"` covers everything in this file except the level files of section 12.
- `"0.2"` marks a mod written for Phase 4. The game reads it the same way as a `"0.1"` mod.
- `"0.3"` adds two sections, one key and two ABIs. A mod may replace parts of the simulation in a `[sim]` section. A mod may choose the character animation driver in a `[presentation]` section. A mod key may say what happens while the game is paused with `pause_policy`. A mod's modules may use Sim ABI v7 and View ABI v3.
- `"0.4"` adds the level files of section 12 and the four capabilities `areas`, `lighting`, `maps` and `ja_assets`.

The game compares versions as two numbers, the major and the minor version, never as text. Version `0.10` would be newer than `0.4`.

A `[sim]` section, a `[presentation]` section or a `pause_policy` in a mod that declares an older version fails validation. A mod below `"0.4"` fails validation when it declares one of the four level capabilities or has one of the level folders. A mod of any version may declare settings for the Options screen in `[settings.<key>]` tables. `docs/MODS.md` describes each section, and `docs/WASM.md` describes the ABIs.

`[capabilities]` flags are informational metadata only: `kjk mod check` warns when `rules = true` with no `rules/*.toml` files or `records = true` with no `records/*.rec.toml` files. It also warns when `powers = true` with no `powers/*.toml` files, or when a mod has `powers/*.toml` files and does not set `powers = true`. It warns about `styles = true` and `styles/*.toml` files in the same way. It also warns when `assets = false` and the mod has an `override/` folder, because the game reads that folder's files whatever the flag says. Setting a flag to `false` does **not** disable rules, records, assets, or TSLPatcher execution at runtime. Legacy TSLPatcher mods are mounted using a `kind = "tsl_patch"` layer in `profiles/<name>.toml`.

The four level capabilities are not informational. A mod must declare each one that its level files need, or `kjk mod check` and the game refuse the mod. Section 12 says which files need which capability.

The capability `remove_vehicles` is a permission. The scripts and the modules of a mod can always remove the vehicles and the objects in space that this mod created. A mod with `remove_vehicles = true` can also remove those of other mods, of the game and of the players. Nobody can remove a vehicle while somebody is in it, or a ship that has rooms. The capability works in a mod of every `engine_api`. A kjk build older than this capability refuses a `mod.toml` that has it.

### Dependency Solver & Tie-Breaking

Dependencies (`requires.mods`, `order.after`, `order.before`, and `order.optional_after`) are ordered using topological dependency sorting. `requires.mods` and `order.after` fail validation if a target mod is missing or creates a cycle; `order.optional_after` ignores missing targets and drops any edge that would form a cycle. Whenever multiple mods are ready at the same step, the **player's declared `[[layers]]` index in their profile is the primary tie-breaker** (`mod.id` is used only when no profile index is present).

### Precedence Across Layer Types

1. **Assets (`override/`, loose files) and `tsl_patch` outputs** follow the exact order of `[[layers]]` in the profile. Later enabled layers win on collision: a `mod_folder` after a `tsl_patch` layer overrides the patcher's output, and each `tsl_patch` layer sees strictly preceding `mod_folder` and `tsl_patch` layers when it runs.
2. **Rule overlays (`rules/*.toml`)** follow the profile's `[[layers]]` order interleaved with the solved dependency order among `mod.toml` mods, with any profile-level `rules_override` applied last.
3. **Record patches (`records/*.rec.toml`)** merge in solved dependency order and layer **on top** of base install, `mod_folder`, and materialized `tsl_patch` resources.

---

## 3. Rule Overlays (`rules/*.toml`)

Top-level `.toml` files in `rules/` (sorted lexicographically; subdirectories under `rules/` are not loaded) use standard TOML tables or dotted keys targeting runtime rulebook fields (e.g. `[force.pool]\nrefill_ms = 10000`). Every value is range-checked on load; invalid keys or out-of-range values fail `kjk mod check` with exit code `2`. Modified rules change the rulebook edition hash enforced when players join a co-op session.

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
- A WebAssembly module of the mod gets these numbers when it loads. The list `rules` under `[wasm]` names their keys without `mods.<mod id>.`, for example `rules = ["saber_bonus"]` ([`tier3-spec.md`](tier3-spec.md)). Nothing else in kjk reads them.

Jedi Academy (`ja`) supports rule-overlay mods (`--template rules`) and does not support `records/*.rec.toml` patches or `tsl_patch` layers.

---

## 4. Record Patches (`records/*.rec.toml`, KOTOR and KOTOR II only)

Every `.rec.toml` file must be strictly valid TOML and target canonical record ID strings:

### Canonical Record ID Formats

- **2DA Row:** `<game>:2da/<table>/<label>` (case-insensitive; matched via the table's `label` column, or appended at a sequential row if absent)
- **Global Override GFF:** `<game>:override/<kind>/<resref>` (GFF types such as `uti`, `utc`, `dlg`, `utp`, `utd`, `utm`, `ute`, `uts`, `utt`, `utw`, `jrl`, `gui`, ...)
- **Module-Scoped GFF:** `<game>:mod/<module>/<kind>/<resref>` (scoped strictly to `<module>`'s resources)
- **New content:** `<owner>:<kind>/<name>`, such as `my_mod:vehicle/my_speeder`. The owner is the ID of the mod that adds the record, or `kjk.vehicles` and `kjk.space` for the records of kjk. The kinds of vehicles are `vehicle`, `handling`, `part`, `loadout`, `shot`, `damage_type`, `guidance`, `pilot`, `gunner`, `formation`, `encounter`, `duel`, `path`, `mount`, `object` and `furniture`, and `docs/VEHICLES.md` lists their fields. The kinds of star systems are `galaxy`, `system`, `body`, `station`, `site`, `lane`, `port`, `poi`, `look`, `travel`, `good`, `market`, `economy` and `traffic`, and `docs/STAR-SYSTEMS.md` describes them. The kind `faction` is in `factions.md`, and the kind `anim` is in `animations.md`. A file with such a record starts with `schema = 1`.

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

### Texts

A text in a record is stored as one byte for each character. The games have fonts for two sets of characters, Windows-1252 for Western Europe and Windows-1251 for Russian. Dashes (– —), curly quotes (‘ ’ “ ”), the ellipsis (…) and the bullet (•) are in both. A character gets its byte in Windows-1252, or in Windows-1251 when Windows-1252 does not have it. The bytes are the same on every computer, so two players of a co-op game always have the same records.

A character that neither set has becomes `?` in the game. A character that only the set of another language has shows as another character. `kjk mod check` warns about both, with the file and the line.

### Journal Quests (`global.jrl`)

For `global.jrl`, kjk keys entries in the `Categories` list by their `Tag` field, compared without case. Adding a quest whose `Tag` matches an earlier quest replaces that quest in place (later layer wins) instead of duplicating it. When a mod replaces a quest added by another mod, kjk records a conflict shown by `kjk mod check` and mod notices.

### Shops (`.utm`)

A shop is a file of the kind `utm`, and a record such as `k1:override/utm/my_shop` makes a new one. The name after the last slash is the shop's template.

| Field | What it means |
| --- | --- |
| `ResRef` | The template again. |
| `Tag` | The name with which a script finds the shop, `GetObjectByTag("my_shop")`. |
| `LocName` | The name of the shop, such as `{ text = "Daro's Goods" }`. |
| `MarkUp` | The price for the player in percent of an item's value. With 150, an item with the value 100 has the price 150. |
| `MarkDown` | What the player gets for an item, in percent of its value. |
| `BuySellFlag` | 1 for a shop that only sells, 2 for a shop that only buys, and 3 for a shop that does both. |
| `ItemList` | The goods. |
| `OnOpenStore` | A script that runs when the shop opens. Leave it out when the shop needs none. |

Each struct in `ItemList` is one item. `InventoryRes` is the template of the item. With `Infinite = 1` the shop never runs out of it. With `Infinite = 0` the shop has one.

```toml
[[records]]
record = "k1:override/utm/my_shop"

[records.fields]
ResRef = "my_shop"
Tag = "my_shop"
LocName = { text = "Daro's Goods" }
MarkUp = 100
MarkDown = 25
BuySellFlag = 3
ItemList = { add = [
    { __struct_id = 0, InventoryRes = "g_i_medeqpmnt01", Infinite = 1 },
    { __struct_id = 1, InventoryRes = "g_w_blstrpstl001", Infinite = 0 },
] }
```

A script opens the shop. A line of a conversation names the script in its field `Script`, and the player sees the goods when the conversation is over. The shop has to stand in the area first, so the script makes it on the first visit:

```c
// override/my_shop.nss
void main()
{
    object oShop = GetObjectByTag("my_shop");
    if (!GetIsObjectValid(oShop)) {
        oShop = CreateObject(OBJECT_TYPE_STORE, "my_shop", GetLocation(OBJECT_SELF));
    }
    OpenStore(oShop, GetPCSpeaker());
}
```

`kjk mod new <name> --template conversation --kind merchant` makes a mod with a character who opens such a shop. `kjk mod try <mod> --talk <tag> --picks 1` shows the shop in its last picture when the first reply leads to it.

A shop that the game already has takes more goods from a record for the same file. `kjk mod find shops --game k1 --module <module>` finds its template, and `kjk mod find goods` lists what it sells.

### Merging & Provenance

1. **Stage 1 (2DA merge):** All 2DA patches merge in solved mod order; missing rows and columns are appended cleanly. Disjoint column writes by different mods merge cleanly with zero conflicts; same-column collisions emit a field conflict diagnostic (last writer wins).
2. **Stage 2 (`ref_row` resolution):** `{ ref_row = "<table>:<label>" }` references resolve against the final post-merge 2DA row indices. Unresolved references fail when opening the profiled install.
3. **Stage 3 (GFF merge):** Global and module GFF edits apply in solved mod order with inline `{ ref_row }` resolution inside scalar fields, nested structs, and `{ add, remove }` list elements.

---

## 5. Power Shapes (`powers/*.toml`, KOTOR and KOTOR II only)

A mod that adds a row to `spells.2da` can tell the engine to cast that row as one of the engine's own Force powers. Without a power file, a mod row is cast by its impact script alone. With one, the engine casts the row as the power it names, at the level it names. The row's own columns still decide its Force point cost, range, icon, name and prerequisites. A row can have a shape and an impact script at the same time (see [A shape and an impact script](#a-shape-and-an-impact-script)).

Each top-level `.toml` file in `powers/` lists `[[power]]` entries. An entry has exactly three keys:

```toml
[[power]]
row = "STORM_BOLT"     # The row's label in spells.2da
shape = "lightning"    # One of the shapes a mod row may take (see below)
level = 2              # 1, 2 or 3
```

The level is the rank of the power. For the `lightning` shape, level 1 acts as Force Shock, level 2 as Force Lightning, and level 3 as Force Storm. The sample mod `samples/mods/storm-bolt` declares one row this way.

### Shapes a mod row may take

A mod row may take 11 of the engine's 17 shapes. The table shows the power of the game that each level acts as.

| Shape | Level 1 | Level 2 | Level 3 | Whom it reaches |
| --- | --- | --- | --- | --- |
| `push` | Force Push | Force Whirlwind | Force Wave | Enemies |
| `lightning` | Shock | Force Lightning | Force Storm | Enemies |
| `drain` | Drain Force | Drain Life | Death Field | Enemies |
| `grip` | Wound | Choke | Kill | One enemy |
| `slow` | Slow | Affliction | Plague | One enemy |
| `dispel` | Force Suppression | Force Breach | Force Breach | One enemy |
| `heal` | Cure (Heal in KOTOR II) | Heal (Improved Heal in KOTOR II) | Master Heal | The caster and the party |
| `valor` | Force Valor | Knight Valor | Master Valor | The caster and the party |
| `resist` | Energy Resistance | Improved Energy Resistance | Improved Energy Resistance | The caster at level 1, and the party too from level 2 |
| `rage` | Fury | Improved Fury | Master Fury | The caster |
| `sight` | Force Sight | Force Sight | Force Sight | The caster |

Drain Force, the three Fury powers and Force Sight are powers of KOTOR II. KOTOR has no power of its own with the shapes `rage` and `sight`.

The engine refuses the other six, because each depends on the first-party rows:

| Shape | Why a mod row cannot take it |
| --- | --- |
| `pull` | Force Pull is cast from Force Push's row and has no row of its own. |
| `stun` | The crowd control shape chooses its effect, reach and splash by the first-party row. |
| `mind_trick` | The mind trick shape runs an impact script only for the droid rows and KOTOR II's own rows, which it finds by their row numbers. |
| `speed`, `protect`, `absorb` | The engine matches the lasting effects of a toggled power to its toggle by the first-party rows alone. |

An enemy who knows a mod row of the `dispel` shape may cast it at a target with no running power to end. An enemy checks for such a power only before it casts the first-party Force Suppression or Force Breach rows.

### A shape and an impact script

An impact script is the script that the column `impactscript` of the row names. Its source is a file `override/<name>.nss` of the mod, and `mod.toml` then needs `assets = true`. Jedi Academy combat and Classic combat use the shape and the script differently:

| The row has | Jedi Academy combat | Classic combat |
| --- | --- | --- |
| A shape and no script | The shape finds the targets, shows the power, and does the damage or the other work of the power. | The engine runs the impact script of the game's own power with the same shape and level. The target gets what that power does in Classic combat. |
| A shape and a script | The shape finds the targets, shows the power, and pushes, lifts or holds them. The script does all of the damage, the healing and the other effects. | The script does everything. The shape does nothing. |
| A script and no shape | The script does everything. | The script does everything. |

In Jedi Academy combat the shapes `rage` and `sight` also stay on for their usual time.

A power with a shape and a script therefore needs all of its damage and healing in the script. A push, a lift or a hold of the shape does not happen in Classic combat. Put an effect into the script that has the same result, for example `EffectStunned()` for 3 seconds.

When the game has no power of the same level, the engine takes the next lower level, and otherwise the next higher one. In KOTOR a row with the shape `rage` or `sight` and no script does nothing in Classic combat, because the game has no such power.

In the script of a row with a shape, these functions return whom the shape reached:

- `GetSpellTargetObject()` returns the target. For `heal`, `valor`, `resist`, `rage` and `sight` it returns the caster. For level 3 of `push` it returns no valid object, because that power has no single target.
- `GetFirstObjectInShape` and `GetNextObjectInShape` go through every character that the shape reached. The size of the shape in the script changes nothing. In Classic combat the two functions return only the target.

`kjk mod new <name> --template records` makes a mod with a new power, and its `README.md` has a full example with two effects.

### Pushing and pulling in an impact script

The shape `push` moves the targets by itself. The impact script of a row that a mod adds can also move a target when the row has no shape, or a shape other than `push`:

```c
// override/my_power.nss
void main()
{
    object oTarget = GetSpellTargetObject();
    // This pushes the target away from the caster.
    ApplyEffectToObject(DURATION_TYPE_INSTANT, EffectForcePushed(), oTarget);
}
```

The pushed target falls down. `EffectForcePushTargeted(lCentre)` pushes the target away from a place instead of the caster. For a pull, choose a place behind the target:

```c
    vector vTarget = GetPosition(oTarget);
    vector vAway = VectorNormalize(vTarget - GetPosition(OBJECT_SELF));
    location lBehind = Location(vTarget + vAway * 3.0, 0.0);
    ApplyEffectToObject(DURATION_TYPE_INSTANT, EffectForcePushTargeted(lBehind), oTarget);
```

A target can also jump to the caster. It then stays on its feet:

```c
    ApplyEffectToObject(DURATION_TYPE_INSTANT, EffectForceJump(OBJECT_SELF), oTarget);
```

In Jedi Academy combat these effects do nothing in the script of a row with the shape `push`, in the script of one of the game's own powers, and in the script of a grenade. The engine has already pushed the targets of those by Jedi Academy's rules.

### Rules

- A label must name a row that a mod's record patch adds, or a first-party row the engine does not already cast as a power. A mod cannot change the shape of a first-party power such as `FORCE_POWER_LIGHTNING`.
- When two or more mods declare the same row, the mod latest in the solved order wins. `kjk mod check` on the profile warns about it once and names every mod that declares the row. With `--strict` the check fails.
- Jedi Academy (`ja`) mods cannot have `powers/*.toml` files. `kjk mod check` fails on one that does.
- Power shapes are part of the level's script library digest. Co-op peers whose mods give rows different shapes refuse to join each other.
- A save keeps the label of every power a character knows, so a character keeps a mod's power across a change in row numbers.

---

## 6. Lightsaber Styles (`styles/*.toml`, KOTOR and KOTOR II only)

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

## 7. Text Lines (`text/*.toml`, KOTOR and KOTOR II only)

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
- The text is stored as bytes in the talk table's code page. A character that this code page cannot write becomes `?` in the game. `kjk mod check` warns about it, with the file and the line.
- The talk table holds at most 16,777,216 lines. A higher number marks a line that the other game lends, so a mod's line that would get one fails the load.
- Jedi Academy mods have no talk table, and `kjk mod check` refuses their `text/*.toml` files.
- The line numbers and texts are part of the record digest, and so of the profile's digest. Co-op peers with different lines refuse to join each other.
- No `dialog.tlk` is written. The lines are added to the talk table in memory.

---

## 8. Scripts (`*.nss`, KOTOR and KOTOR II only)

kjk compiles a mod folder's NWScript source when it loads the profile. It compiles the `.nss` files at the top of the mod folder and in `override/`, and in KOTOR II also those one folder deeper in `override/`. A file without `main` or `StartingConditional` is an include, and only scripts that include it compile it. The mod needs no `.ncs` files, and the repository refuses them.

- A script that does not compile stops the load. The error names the mod, the file and the line.
- A compiled script is served exactly where the profile would serve the mod's other files, as if the `.ncs` stood beside its `.nss`.
  - Inside one mod folder, a file at the folder's top level comes before one in `override/`. The top level of `override/` comes before its subfolders, and the subfolders come in name order.
  - Across the profile's layers, a later layer comes first. A later layer's `.ncs` (a `tsl_patch` layer, a plain folder or another mod) comes before the mod's compiled script, and the mod's compiled script comes before an earlier layer's `.ncs`. A `.ncs` in the same folder as its `.nss` gives way to the compiled source.
- An include (`#include "name"`) that several Tier-1 mods have is read from the mod last in the solved load order, the order the records merge in. An include that a later `tsl_patch` layer, a plain folder or the game's `override/` serves over every mod's copy is read from there.
- The compiled scripts are part of the record digest, and so of the profile's digest.

### Vehicles in scripts

The line `#include "kjk_vehicles"` gives a script functions for vehicles, ships and objects in space. [`vehicle-scripts.md`](vehicle-scripts.md) explains them. The include is a part of kjk, so the mod has no file with that name. kjk does not read a mod's own file with that name.

### Row numbers in scripts (`ROW_<TABLE>_<LABEL>`)

A script names a row of a merged 2DA table as `ROW_<TABLE>_<LABEL>`. The compiler writes in the row's number after every mod's records are merged. The table and the label are matched without regard to case. The number is the row's install number, the number the game's own scripts speak. In KOTOR kjk serves `spells.2da` and `feat.2da` with other numbers inside the engine, and a script still gets the install number. A name with no label after the table, such as `ROW_SPELLS_`, names no row.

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

`kjk mod check` runs **offline** for everything except scripts. It first reads every file of the mod. When it cannot read some of them, it fails, and its error names all of them, one on each line. It verifies:
- `mod.toml` schema, normalized IDs, `engine_api`, `tier`, game key, and `[capabilities]` warnings.
- Profile schema, layer paths (`mod_folder` and `tsl_patch` directories and `tslpatchdata`/INI presence), dependency solving, conflicts, and cycle detection.
- Top-level `rules/*.toml` syntax and min/max range bounds, and that `mods.*` keys use the mod's own ID.
- `text/*.toml` syntax, keys and characters, and that every text key in a record names a defined line.
- The characters in the texts of the records. It warns about a character that the games cannot show. When the game is installed, it also warns about a character that the language of that game does not have.
- `styles/*.toml` syntax, keys, IDs, base styles, multiplier ranges and `who` rows. It refuses an empty or blank name in `who.templates` or `who.tags`, and any style file on a mod for Jedi Academy. It warns about a style ID that two mods declare. Where Movie Duels is installed, it warns about a skeleton that names none of its skeletons.
- `powers/*.toml` syntax, keys, shape names and levels. It refuses a shape that a mod row may not take, and a first-party row that the engine already casts as a power. Checking a single mod only warns about a label that no record patch and no first-party row defines, because another mod may define it. Checking a profile reads the profile's merged `spells.2da` when the game is installed. A label that this table has passes, whether a `tsl_patch` layer, a loose `spells.2da` or the game's own table defines it. A label that the table lacks fails. Without an install the check warns about the label and does not fail.
- `records/*.rec.toml` syntax, game key match, offline patch validity (rejecting 2DA `{ add/remove }` list ops, non-scalar 2DA edits, and GFF field labels over 16 bytes), and cross-mod static field conflicts.
- The level files of section 12. It reads every file in `areas/`, `maps/`, `lighting/`, `bakes/` and `ja/`, and refuses a file with a bad value, a file in the wrong place, and a file whose capability the mod does not declare. It refuses every level file in a mod below `engine_api = "0.4"`. Every Jedi Academy room in `maps/` must name a cut and room in the mod or a required mod. When checking a profile, it merges `areas/`, `maps/`, `ja/cuts/`, `lighting/kinds.toml` and `bakes/` in load order and lists every entry, file or bake that a later mod replaces or removes in an earlier mod (`level_changes`).
- When an install of the mod's game is found, `kjk mod check` checks that every KOTOR room model named in `maps/*.toml` exists in the stock install. Without an install, that check is skipped and listed in `skipped_checks` without adding a warning.
- When a mod declares `ja_assets` or references Jedi Academy props, effects, cuts, rooms or skies in `areas/*.toml`, `maps/*.toml` or `ja/cuts/*.toml`, `kjk mod check` verifies those assets and compares each cut's `.bsp` digest against the installed Jedi Academy level. Without Jedi Academy installed, the check is skipped and listed in the summary (`skipped_checks`) without adding a warning, so `kjk mod check --strict` still passes.

When it finds an install of the mod's game, `kjk mod check` also merges the records over the clean install and compiles every script, as loading the profile does. It warns about a `spells.2da` row whose `impactscript` names a script that no layer serves, because casting that power does nothing. Without an install it reports that the scripts were not compiled. Checking a single mod that names another mod's text lines does not compile its scripts, because the mod loads only with that other mod. A profile check ignores `tsl_patch` layers here.

Opening the profile against an actual game install additionally checks install-dependent constraints:
- Whether `{ ref_row = "<table>:<label>" }` targets resolve in the merged 2DA tables.
- Whether `<game>:mod/<module>/...` targets an existing module.
- Whether `<game>:override/<kind>/<resref>` collides with a resource owned exclusively inside a module archive.
- Full `tsl_patch` execution (`changes.ini` / `namespaces.ini` / `[CompileList]`).

---

## 11. CLI Reference (`kjk mod`)

- `kjk mod guide [<topic>] [<section>] [--json]`
  - Prints the documents about making mods, which are in the program. Without a topic it lists them. A document of more than 16 KB prints its introduction and the list of its sections. The topic `rules` prints rules from the rulebook, by the name of a part or by words. Exits `2` when there is no such topic, section or rule.
- `kjk mod find <kind> [<text>] --game <k1|tsl> [--module <module>] [--json]`
  - Looks up names in the player's install with the mods of the active profile ([Making a Mod](making-a-mod.md) lists the kinds). It prints at most 50 entries. Exits `2` when the game is missing or when a kind that belongs to one area has no `--module`.
- `kjk mod new <id-or-dir> --template <template> [--kind <sword|pistol|single|double|short|merchant>] [--game <k1|tsl|ja>] [--id <id>] [--name <name>] [--author <name>] [--no-add] [--no-git] [--expect-rev <rev>] [--dry-run] [--json]` ([Making a Mod](making-a-mod.md) lists the templates and describes the folder)
  - Makes a new mod from a template (`studio` makes an `engine_api = "0.4"` mod with `areas/` and `lighting/kinds.toml`). A bare mod ID, with no folder in it, makes the mod in My mods (`<kjk>/studio/projects/<id>`) and turns it on at the end of the active profile, unless `--no-add` is there. An argument with a folder in it is a folder path. `--kind` chooses the weapon of the templates `item` and `saber`, and `merchant` makes the character of the template `conversation` a merchant. Without `--game` the mod is for KOTOR. `--no-git` leaves out the git repository. Exits `2` if the folder already exists and is non-empty, or if `--game ja` is passed with a template other than `rules` and `tier1-rules`.
- `kjk mod check <mod-or-profile> [--format <text|json> | --json] [--strict]`
  - Validates a mod directory / `mod.toml` or a profile `.toml` offline, compiles the mods' scripts when an install of the game is found, and verifies referenced Jedi Academy assets when Jedi Academy is found.
  - The first line of the text output names what the check found, for example `OK: my-mod v0.1.0 (KOTOR, affects saves and co-op): 2 text lines, 1 compiled script, 0 warnings.` It leaves out everything that the mod does not have. The JSON output has the fields `text_lines`, `scripts_compiled` (`null` when nothing was compiled), `ja_assets_checked` (`null` when skipped), `kotor_map_rooms_checked` (`null` when skipped), and `skipped_checks`.
  - The JSON output of a single mod has `notes`, which say what is missing before a public release: a name in `authors`, a `license` for a mod with `redistributable = true`, and a part in `CHANGELOG.md` about the version in `mod.toml`. A note is no warning, so it does not fail `--strict`. `diagnostics` has the file, the line and the code of a warning about `README.md` (`KJK-M005`).
  - The first line also counts the level files of a mod, for example `1 level file`. The JSON output has the fields `level_files` and `level_capabilities`. Profile checks also include `level_files` and `level_changes` (every area entry, map, cut, light kind, or bake replaced or removed across mods).
  - When two mods change the same field of a record, the later mod counts. The output has a line for each such conflict, with the record, the field, both mods and their files. When the game starts, its log names the first 20 conflicts in the same way.
  - Exit `0`: validation succeeded. Any non-fatal warnings (or non-strict record conflicts) are included in the output. Skipped script, KOTOR map room, or Jedi Academy checks do not fail `--strict`.
  - Exit `2`: validation failed due to a schema, rule, record, missing path, dependency, cycle, or I/O error — or due to a conflict/warning when `--strict` is set.
- `kjk mod drive [<dir>] [--vehicle <name>] [--msec <n>] [--format <text|json> | --json]`
  - Drives every vehicle that the mod adds or changes over flat ground, and flies it through empty space when it has a handling record for a vacuum. It prints the top speed, the time to reach 90% of it, the speed with boost, the way to a stop and the turn rates. No game is needed. Without `<dir>` it drives the vehicles of kjk.
- `kjk mod fight <dir> [--fight <name>] [--runs <n>] [--seconds <n>] [--format <text|json> | --json]`
  - Plays the ship fights of the mod (records of the kind `encounter`) without a player and without the game. The ship of the players flies by itself, and its crew fires the turrets. It prints whether each fight was won, how long it took, how much of the hull was left, and when the first enemy was out of action. `--runs` is how many times each fight is played (5 by default, and every time goes differently). `--seconds` is when a fight without an end is stopped (600 by default).
- `kjk mod audit <recording>... [--topic <topic>] [--actor <name>] [--from <mod>] [--from-tick <n>] [--to-tick <n>] [--count] [--json] [--out <file>]`
  - Replays recordings of a game and lists every event in them ([The event log of a game](event-log.md)). It ends with exit code `1` when a recording does not replay in the same way.
- `kjk mod schemas <dir> [--json]`
  - Writes the file `kjk-records.schema.json` into `<dir>`. It has the fields of every kind of new content. An editor that reads JSON schemas for TOML then completes the names of the fields and marks mistakes. The command prints the line that a record file has to start with for this.
- `kjk mod legacy-parity <source> --against <reference_dir> [--only-source] [--format <text|json> | --json]`
  - Compares two directories semantically across 2DA, GFF, TLK, ERF/MOD, RIM, SSF, and NCS payloads.
  - By default, compares the full union of files in both directories (best when comparing two overlay trees or two full game trees).
  - Pass `--only-source` when comparing a virtual overlay (such as a cached `<store>/vpatch-v2/<prefix>/<digest>/files` directory) directly against a full HoloPatcher/TSLPatcher-patched game install so untouched vanilla files in `--against` are ignored.
  - Exit `0` on full semantic parity, `2` on missing files or semantic differences.
- `kjk mod init [<dir>] [--no-git] [--json]` adds `README.md`, `CHANGELOG.md`, `.gitignore`, `.gitattributes` and an empty git repository to a mod folder. It adds only what is not there, and it does not change the files that are there. The folder can be in My mods, in the Downloads folder or in a folder of your own, and not in the library or in kjk's other folders.
- `kjk mod pack <dir>` packs a mod folder into a `.kjkmod` archive. No mod needs it, because kjk also loads and installs the folder. The archive is `dist/<id>-<version>.kjkmod` in the mod folder, unless `--out` names another file. The same files make the same archive on every computer. It refuses a mod that has an error in `kjk mod check`. It also refuses level files and map cut references that do not fit together. The new archive replaces an older one only when it is complete. It leaves out the files of section 13, and also a `target/` folder that sits beside a `Cargo.toml` deeper in the mod, which is the build output of a Rust crate such as a mod's `wasm/` folder. When a KOTOR mod sets `redistributable = true`, `kjk mod pack` compares candidate room models, walkmeshes, and textures (in `modules/*.mod`, and loose room files when the stock install is present) against the stock install and refuses to pack if any file copies a stock game file. `kjk mod check` finds the same copies. Without an install of the mod's game, `kjk mod pack` refuses `redistributable = true` for a mod that contains `modules/*.mod` because the copy check cannot run. When a simulation-changing redistributable archive exceeds the 64 MiB co-op lobby sync limit, `kjk mod pack` warns and suggests moving `bakes/` into a separate client-only mod. A co-op host runs the same copied-room check before registering a `.kjkmod` archive in the lobby sync catalog so copied stock room files are never sent to joining players.
  - A mod with models or pictures of its own gets the converted files in its archive, and not the `.glb`, `.kjkmdl.toml`, `.png` and `.txi` files that they were made from. [Models and Pictures](models-and-pictures.md) describes this.
- `kjk mod build <dir>` converts the mod's models and pictures ahead of time and keeps them in kjk's store. It also builds the module of a mod with a `wasm/` crate, as [the Tier-3 specification](tier3-spec.md) describes.
- `kjk mod verify <archive>` checks an archive's entries, its manifest, its level files and capabilities, and its signature. It refuses an archive that has any of the files of section 13.
- Global flags `--profile <file>` and `--bake <folder>` apply to every `kjk` subcommand (including the main menu, `--load`, `play`, `host`, `join`, `module`, `detail-bake`, `collision audit`, `try-script`, `try-conversation`, `sim replay`, and `sim view`).

---

## 12. Level Files (`engine_api = "0.4"`, KOTOR and KOTOR II only)

A mod that asks for `engine_api = "0.4"` may change levels and add new maps with five kinds of files. kjk Studio writes these files, and an author may also write them by hand. When the game opens a profile, it loads the `areas/`, `maps/`, `lighting/`, `bakes/`, and `ja/cuts/` files of every active layer into that install's level data. Mod folders and packed `.kjkmod` archives are read the same way, and packed bakes are never unpacked to disk. Level data is looked up by lowercase module name. Any active mod that declares `ja_assets` requires a Jedi Academy install in every walking mode. While Jedi Academy is missing or turned off, the game pauses the mod and starts without it.

When a level loads:
- Collision boxes and solid props and panels from `areas/<module>.toml` are added to area collision and navigation. Solid Jedi Academy props take their collision mesh from the player's Jedi Academy install.
- Props, panels, lamps, lights, sun and ambient effects are placed from the profile's merged level data.
- Mod `[[light]]` and `[[lamp]]` entries add to built-in lights from `data/lights/fittings.toml`; `own_lights = true` turns off the built-in lights for that module first. Under Enhanced lighting, a level renders live when no mod has a bake for it and a mod adds lights or lamps or sets `own_lights = true`. Under Classic lighting, mod lights and lamps stay off.
- Baked lighting is selected in order: `--bake <folder>`, then the latest mod in load order with `bakes/<module>/`, then the official lighting download.
- `cargo xtask publish-lights <mod folder>` copies a mod's `lighting/kinds.toml`, `areas/*.toml` lights/lamps, and `.kjk-studio/` room brightness targets into the files of `data/lights/` in kjk's source code.

| File | What it holds | Capability it needs |
| --- | --- | --- |
| `areas/<module>.toml` | Changes to the level `<module>`: props, panels, collision boxes, links, effects, lights, lamps and a sun | `areas` |
| `maps/<module>.toml` | A new map named `<module>`, built from rooms of existing levels | `maps` |
| `lighting/kinds.toml` | Light kinds, which say how a texture of a room or a placeable gives off light | `lighting` |
| `bakes/<module>/...` | The baked lighting of the level `<module>`, in the files `fill.txt`, `floor.txt`, `unlit.txt`, `indirect.txt`, `sky.txt`, `stored.txt`, `placeables.txt`, `props.txt`, `probes-hybrid.txt`, `probes-hybrid.bin` and `fingerprint.txt`, and in files whose names end in `.klm`, `.png` or `.dir.png` after a name, such as `m13aa_01a.klm`. The game compares `fingerprint.txt` with the player's files, and leaves out the lightmaps that do not fit them | `lighting` |
| `ja/cuts/<level>.toml` | Rooms cut from the Jedi Academy level `maps/<level>.bsp` | `ja_assets` |

An area file or a map also needs `ja_assets` when it uses a Jedi Academy asset. That is a Jedi Academy prop or effect in an area file, and a Jedi Academy room or sky (`ja_sky`) in a map. A light, a lamp or a sun needs only `areas`.

### Rules for every level file

- Each TOML file starts with `schema_version = 1`. A file with another version is refused.
- The name of an area file or a map is its `module` field followed by `.toml`. A module name has at most 16 characters, and the name of a new map has at most 12. The name of a cut file is its level's path without `maps/` and `.bsp`, with every `/`, `\` and `:` replaced by `-`, followed by `.toml`. For example, the level `maps/mp/ffa3.bsp` gives `ja/cuts/mp-ffa3.toml`.
- Every number is finite. A box or a panel is at least 0.02 metres along each side. A prop's scale is from 0.05 to 20. A light's radius is above 0, and its colour, cone and half are at least 0. The sun's colour and multiplier are at least 0, and its radius is at least 100 metres. A light kind's reach is above 0, and its colour, strength and cone are at least 0. A light kind may have a `reason`, a text that says why it was changed. The reason does not change how the kind shines.
- Every entry has a `name`. Two entries of one kind in one file may not have the same name. kjk Studio names a new entry with the project's mod ID first, such as `my-adventure.box-1`, so that two unrelated mods never use the same name by chance.
- A file in a level folder that is not one of the files above is refused, such as `areas/notes.txt`.

### Area files

An area file lists entries in tables of arrays: `[[prop]]`, `[[panel]]`, `[[box]]`, `[[link]]`, `[[effect]]`, `[[light]]` and `[[lamp]]`. It may also have one `[sun]` table.

```toml
# areas/danm13.toml
schema_version = 1
module = "danm13"
own_lights = true
remove = ["box:base.door_block"]

[[box]]
name = "my-adventure.ledge-1"
centre = [12.0, 4.0, 2.5]
size = [2.0, 1.0, 0.25]
yaw = 0.0
role = "walkable"

[[link]]
name = "my-adventure.drop-1"
kind = "drop"
from = [10.0, 4.0, 3.0]
to = [12.0, 4.0, 0.0]

[[light]]
name = "my-adventure.lamp-light"
at = [3.0, 3.0, 2.0]
colour = [1.0, 0.9, 0.8]
radius = 5.0
```

- A solid KOTOR prop needs `box_low` and `box_high`, the corners of its collision box. A Jedi Academy prop may not have them.
- A link of `kind = "drop"` may not rise. A link of `kind = "jump"` may rise by at most 1.27 metres, the height of a plain jump without a crouch. A jump may fall any distance.
- An effect comes from Jedi Academy, so its `source` is `"ja"`.
- A mod's lights and lamps add to the level's own lights. A mod that sets `own_lights = true` turns off the level's own lights first.

### How level files of several mods merge

Mods merge their level files in load order. A later mod wins over an earlier one.

- Area entries merge by kind and name. When a later mod has an entry with the kind and name of an earlier mod's entry, the later entry replaces the earlier one in place. An entry with a new name is added.
- `remove` lists entries of earlier mods to take away, each written as `<kind>:<name>`. The kinds are `prop`, `panel`, `box`, `link`, `effect`, `light` and `lamp`. `remove = ["sun"]` takes away an earlier mod's sun, so the level has its own sun again. A file may not remove an entry that it sets itself.
- `own_lights` is optional. A mod that leaves it out keeps the value of the mod before it.
- Light kinds have no name. They merge by their texture and by whether they light rooms or placeables.
- A map and a cut are each one unit. A later mod's file replaces an earlier mod's file whole.
- The merge lists every entry or file that a mod replaces or removes in another mod, such as "The mod studio replaces box:base.ledge of the mod base in areas/danm13.toml."

### New maps and Jedi Academy cuts

A new map lives in `maps/<module>.toml` as a recipe instead of copied game files in `modules/<module>.mod`. Its own authored files, such as its area file, object list, templates, conversations, and scripts, stay ordinary files in `override/`.

- Each room in `maps/<module>.toml` is either a stock KOTOR room (read from the stock game install alone, ignoring `override/`, Steam Workshop, and other mods) or a Jedi Academy room cut from `ja/cuts/<level>.toml`.
- When the game opens a recipe map, it mounts the map at the rank of a `.mod` file and builds each room lazily on first access. Built rooms are cached in kjk's content-addressed store by recipe, game, source or Jedi Academy level digest, and builder version.
- Each cut file records the BLAKE3 digest of the Jedi Academy `.bsp` level it was cut from. When the player's installed `.bsp` has a different digest, the game refuses to open the profile with a message that names the level.
- Setting `ja_sky` in `maps/<module>.toml` draws a Jedi Academy sky box around the map. When no bake is active, props placed in a Jedi Academy room are lit from that level's light grid.

### Level files and the simulation

A mod changes the simulation when one of its level files has a collision box, a solid prop, a solid panel, a link, a new map, or a Jedi Academy cut.

- Merged boxes, solid props and panels, links, and solid Jedi Academy prop collision meshes are hashed into the `areas_sim` section of the simulation profile digest.
- Merged map recipes (without `ja_sky`), every Jedi Academy cut those recipes reference, and the installed digest of each referenced Jedi Academy `.bsp` level are hashed into the `maps_sim` section of the simulation profile digest.
- Both sections are omitted when empty so profiles without those files keep their earlier digest.
- Changing `ja_sky` leaves the simulation profile digest unchanged and updates only the full profile digest for local caches.
- A mod whose level files have only bakes, light kinds, lights, lamps, a sun, effects, or props without collision is client-only, changing only the full profile digest and local caches. A level file that cannot be read makes the mod count as one that changes the simulation.

---

## 13. Files That Are Not Part of a Mod

A mod folder can have files that belong to the maker's tools rather than to the mod. kjk leaves these out of every walk of a mod folder:

- the system files that a file browser leaves in a folder: `.DS_Store`, `Thumbs.db` and `desktop.ini`;
- the files whose names start with `._`, and a `__MACOSX/` folder, anywhere in the mod, which macOS adds to a `.zip` file and to some disks;
- a `.git/` folder or `.git` file, anywhere in the mod;
- the files `.gitignore` and `.gitattributes`, and a `.github/` folder, anywhere in the mod;
- a `.claude/` folder, anywhere in the mod;
- a `.kjk-studio/` folder, anywhere in the mod, which holds a kjk Studio project's own settings;
- a `target/` folder at the top of the mod, where a Rust mod built inside its own folder writes its build, and a `target/` folder beside a `Cargo.toml` anywhere in the mod;
- a `dist/` folder at the top of the mod, where `kjk mod pack` writes the archive;
- the file `TEMPLATE.md` at the top of the mod, which is the lesson about the template of `kjk mod new`;
- every file that ends in `.ndb`, which holds a compiled script's debug notes.

The game does not read these files. They are not part of a profile's digests, so a commit to the mod's git repository or a change to the kjk Studio project leaves co-op checks and the install cache the same. The mod manager leaves them out too when it copies a mod into the library, so a folder, a clone of it and a `.zip` file of either one become the same library entry. A walk of a game install keeps every file. `kjk mod pack` leaves these files out, and `kjk mod verify` refuses an archive that has any of them.
