# KJK Mod Authoring Skill — Tier 1 (Declarative Rules, Records, Powers, Styles & UI Tokens)

Use this skill when building **Tier-1 declarative mods** that require zero compiled code (`rules/*.toml`, `records/*.rec.toml`, `powers/*.toml`, `styles/*.toml`, `text/*.toml`, `ui/tokens.toml`, `override/*`).

## 1. Scaffold & Manifest (`mod.toml`)
```bash
kjk mod new my-mod --template tier1-hybrid --game tsl
# Or for level/lighting edits (engine_api = "0.4"):
kjk mod new my-level-mod --template studio --game k1
```
A bare mod ID makes the mod in My mods (`<kjk>/studio/projects/<id>`). An argument with a folder in it, such as `./my-mod`, makes the mod in that folder.
Key `[mod]` fields:
- `id`: lowercase `[a-z0-9._-]`, `<= 64` bytes.
- `version`: SemVer string (`"1.0.0"`).
- `schema_version`: optional `u32` (bump ONLY on breaking state layout changes, never on balance patches).
- `redistributable`: `true` if co-op hosts may sync the `.kjkmod` to joining peers (default `false`).
- `capabilities`: declare only what the mod uses (`rules`, `records`, `powers`, `styles`, `ui`, `assets`, and for `engine_api = "0.4"` the enforced level capabilities `areas`, `lighting`, `maps`, `ja_assets`).

## 2. Authoring Rules & Records
- **Rules (`rules/*.toml`):** Override `RuleBook` constants or define mod-local numbers under `[mods.<id>]`.
- **Records (`records/*.rec.toml`):** Field-level 2DA/GFF patches keyed by `RecordId` (`<game>:<kind>/<name>`). Never ship full monolithic `.2da` copies when a record patch suffices.
- **UI Tokens (`ui/tokens.toml`):** Override `UiTokens` colors, spacing, and `numbers.*` (including `dialog_letterbox`). Client-only if no sim capabilities or sim-affecting override files are present.

## 3. Validate
```bash
kjk mod check my-mod --json
```
The mod folder is the finished mod. Profiles load it, and players install it or a `.zip` file of it. `docs/modding-sdk/making-a-mod.md` describes `kjk mod pack` for a player who asks for one signed `.kjkmod` file.

Write `README.md`, `CHANGELOG.md` and the `description` in `mod.toml` again before you say that the mod is finished. They describe the mod for other people. Never write your own name into a file of the mod.

## 4. Engine API 0.3, 0.4 and 0.5
- `engine_api` may be `"0.1"`, `"0.2"`, `"0.3"`, `"0.4"` or `"0.5"`. Version `"0.3"` is frozen, so later builds of kjk keep every key it defines.
- `[settings.<key>]` declares an option on the Combat Mode page of Options. Each setting has a `kind` (`"bool"`, `"int"`, `"float"`, `"string"` or `"choice"`), a `default`, a `label` and a `description`. Set `sim_relevant = true` when the setting changes the simulation. A mod may declare at most 64 settings.
- `[presentation]` with `anim_driver = "odyssey_native"` plays KOTOR's own animations on KOTOR's own models. A profile with such a mod starts without Jedi Academy installed unless a mod declares `capabilities.ja_assets = true`. It needs `engine_api = "0.3"`.
- `engine_api = "0.5"` adds `[controls]`: how the controller menu shows a mod's inputs, what a combat mode binds, and controller presets (`[[controls.presets]]`). `docs/MODS.md` describes its keys.
- `engine_api = "0.4"` adds `areas/<module>.toml` (`capabilities.areas`), `lighting/kinds.toml` and `bakes/<module>/` (`capabilities.lighting`), `maps/<module>.toml` (`capabilities.maps`), and `ja/cuts/<level>.toml` / Jedi Academy props and effects (`capabilities.ja_assets`). Collision boxes and solid props/panels change `sim_profile_digest`; lights, lamps, sun, effects, kinds and bakes stay client-only. Pass `--profile <file>` or `--bake <folder>` as global `kjk` flags.
- `global.jrl` `Categories` entries are keyed by `Tag` (case-insensitive) with Windows-1252 inline quest text.
- `docs/MODS.md` and `docs/modding-sdk/tier1-spec.md` describe each section in full.
