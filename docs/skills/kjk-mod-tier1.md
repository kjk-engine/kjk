# KJK Mod Authoring Skill — Tier 1 (Declarative Rules, Records, Powers, Styles & UI Tokens)

Use this skill when building **Tier-1 declarative mods** that require zero compiled code (`rules/*.toml`, `records/*.rec.toml`, `powers/*.toml`, `styles/*.toml`, `text/*.toml`, `ui/tokens.toml`, `override/*`).

## 1. Scaffold & Manifest (`mod.toml`)
```bash
kjk mod new my-mod --template tier1-hybrid --game tsl
```
Key `[mod]` fields:
- `id`: lowercase `[a-z0-9._-]`, `<= 64` bytes.
- `version`: SemVer string (`"1.0.0"`).
- `schema_version`: optional `u32` (bump ONLY on breaking state layout changes, never on balance patches).
- `redistributable`: `true` if co-op hosts may sync the `.kjkmod` to joining peers (default `false`).
- `capabilities`: declare only what the mod uses (`rules`, `records`, `powers`, `styles`, `ui`, `assets`).

## 2. Authoring Rules & Records
- **Rules (`rules/*.toml`):** Override `RuleBook` constants or define mod-local numbers under `[mods.<id>]`.
- **Records (`records/*.rec.toml`):** Field-level 2DA/GFF patches keyed by `RecordId` (`<game>:<kind>/<name>`). Never ship full monolithic `.2da` copies when a record patch suffices.
- **UI Tokens (`ui/tokens.toml`):** Override `UiTokens` colors, spacing, and `numbers.*` (including `dialog_letterbox`). Client-only if no sim capabilities or sim-affecting override files are present.

## 3. Validate, Pack & Sign
```bash
kjk mod check ./my-mod --json
kjk mod keygen --out ./signing.key.toml
kjk mod pack ./my-mod --compression deflate --key ./signing.key.toml --json
kjk mod verify ./my-mod-1.0.0.kjkmod --json
```
Mount directly in a profile with `kind = "kjkmod"` — zero disk extraction.

## 4. Engine API 0.3 (frozen)
- `engine_api` may be `"0.1"`, `"0.2"` or `"0.3"`. Version `"0.3"` is frozen, so later builds of kjk keep every key it defines.
- `[settings.<key>]` declares an option on the Combat Mode page of Options. Each setting has a `kind` (`"bool"`, `"int"`, `"float"`, `"string"` or `"choice"`), a `default`, a `label` and a `description`. Set `sim_relevant = true` when the setting changes the simulation. A mod may declare at most 64 settings.
- `[presentation]` with `anim_driver = "odyssey_native"` plays KOTOR's own animations on KOTOR's own models. A profile with such a mod starts without Jedi Academy installed. It needs `engine_api = "0.3"`.
- `docs/MODS.md` describes both sections in full.
