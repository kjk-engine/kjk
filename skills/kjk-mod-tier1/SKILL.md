---
name: kjk-mod-tier1
description: Author, validate, and verify Tier-1 kjk mods (mod.toml v0.1, rules/*.toml, records/*.rec.toml, virtual profiles, and legacy TSLPatcher parity) without modifying game installs.
---

# kjk Tier-1 Mod Authoring Workflow

Follow this workflow whenever creating or debugging a Tier-1 `kjk` mod.

## Hard Rules

1. **Never modify files inside a game's base install folder.** All mods live in isolated directories and are mounted via a `profiles/<name>.toml` file.
2. **Use `engine_api = "0.1"` (`tier = 1`) for rules/records mods, or `engine_api = "0.4"` for level/lighting mods** (`areas/`, `lighting/`, `bakes/`, `maps/`, `ja/`).
3. **Never write raw post-mod numeric 2DA row IDs** when referencing modded powers, feats, or appearance rows — use `{ ref_row = "<table>:<label>" }` so post-merge indices resolve automatically.
4. **Keep `[[records]]` TOML valid:** nested field tables under array entries MUST be named `[records.fields]` (not `[fields]`). Never use invalid syntax like `+add(...)`. For `global.jrl`, `Categories` entries are keyed by `Tag` (case-insensitive) and inline quest text is encoded in Windows-1252.
5. **Scope per-module GFF edits:** use `<game>:mod/<module>/<kind>/<resref>` for module templates (like `g_i_datapad002`), reserving `<game>:override/<kind>/<resref>` for shared override templates.
6. **Keep `rules/*.toml` at the top level of `rules/`:** subfolders inside `rules/` are ignored at runtime; `records/*.rec.toml` may use subfolders.
7. **Target KOTOR (`k1` or `tsl`) for records and TSLPatcher:** Jedi Academy (`ja`) supports `rules/*.toml` overlays only (`--template tier1-rules`).

## Step-by-Step Authoring Loop

1. **Scaffold:**
   ```sh
   kjk mod new my_mod --template tier1-hybrid --game k1
   ```
   A bare mod ID makes the mod in My mods (`<kjk>/studio/projects/my_mod`). The command prints the folder that it made.
   Choose `tier1-rules` (mechanics/balance only; `k1`, `tsl`, or `ja`), `tier1-records` (2DA/GFF edits only; `k1`/`tsl`), `tier1-hybrid` (both; `k1`/`tsl`), or `studio` (`engine_api = "0.4"` level and lighting files; `k1`/`tsl`).

2. **Author `mod.toml`, `rules/*.toml`, and `records/*.rec.toml`:**
   - Declare hard dependencies in `[requires].mods` / `[order].after` and cycle-safe soft ordering hints in `[order].optional_after`.
   - Write `games = ["ja"]` in `[requires]` when the mod needs Jedi Academy. The mod then pauses while Jedi Academy is off or not installed. A mod with `ja_assets = true` needs Jedi Academy without this line.
   - Use lowercase canonical record IDs (`k1:2da/spells/my_spell`, `k1:override/uti/my_item`, `k1:mod/tar_m02aa/utc/npc`).
   - Use valid TOML ops:
     - `deleted = true` for tombstones (cannot appear alongside `[fields]`/`[records.fields]`).
     - `{ ref_row = "spells:my_spell" }` for post-merge row references.
     - `{ add = [...], remove = [...] }` for GFF list mutations (not valid on 2DA columns).
     - `{ clear = true }` to blank a 2DA cell (`****`) or remove a GFF field.
   - Note that `rules`, `records`, `assets`, `powers`, and `styles` under `[capabilities]` are informational metadata for `kjk mod check` warnings, whereas the `engine_api = "0.4"` level capabilities (`areas`, `lighting`, `maps`, `ja_assets`) are enforced by both `kjk mod check` and the game.
   - Pass `--profile <file>` and `--bake <folder>` as global flags on `kjk` before or after any subcommand. Without Jedi Academy installed, `kjk mod check --strict` skips Jedi Academy asset checks and lists them in `skipped_checks` without failing. The game then pauses the mods with `ja_assets` and starts without them.

3. **Validate the Mod Offline:**
   ```sh
   kjk mod check my_mod --json
   ```
   Confirm exit code `0` and `"status": "ok"`.

4. **Validate Full Profile Integration (Paths, Load Order, Rule Ranges & Static Conflicts):**
   Mount your mod in `profiles/dev.toml`:
   ```toml
   schema_version = 1
   name = "dev"
   game = "k1"

   [[layers]]
   name = "base"
   kind = "install"
   enabled = true

   [[layers]]
   name = "my-mod"
   kind = "mod_folder"
   path = "/abs/path/to/kjk/studio/projects/my_mod"
   enabled = true
   ```
   Validate both the profile and record stack:
   ```sh
   kjk profile check ./profiles/dev.toml --json
   kjk mod check ./profiles/dev.toml --json --strict
   ```
   Remember what `kjk mod check` validates offline vs what requires opening a real game install:
   - **Checked offline:** manifest/profile schemas, missing `mod_folder` / `tsl_patch` directories, top-level rule keys & bounds, record TOML syntax, 2DA list-op errors, GFF 16-byte label limits, dependency cycles/missing mods, and cross-mod field conflicts.
   - **Checked only when opening a game install:** `{ ref_row }` target existence in merged 2DA tables, module archive existence, override-vs-module ownership conflicts, and full `tsl_patch` INI/script execution.

5. **Porting Legacy TSLPatcher Mods (Parity Verification):**
   Mount legacy `tslpatchdata/` mods via `kind = "tsl_patch"` in a profile. When opened, `kjk` logs the cached virtual overlay directory path under `<store>/vpatch-v2/<prefix>/<digest>/files` (where `<store>` is `KJK_STORE` or the OS cache directory). Compare that overlay against a HoloPatcher/TSLPatcher-patched game folder using `--only-source` so untouched vanilla files in `--against` are ignored:
   ```sh
   kjk mod legacy-parity <store>/vpatch-v2/<prefix>/<digest>/files --against ./legacy_patched --only-source --json
   ```
