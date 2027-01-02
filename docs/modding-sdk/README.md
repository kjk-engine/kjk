# kjk Modding SDK

`kjk` mounts every mod virtually over untouched game installs using profiles (`profiles/<name>.toml`). Your base KOTOR, KOTOR II, and Jedi Academy folders are never modified, and co-op players verify identical rules, simulation files, and merged records before a session starts.

## The Four Parts of the SDK

| Part | Where it lives | Who uses it |
|---|---|---|
| **Documents** | `docs/modding-sdk/`, including kjk Studio guides in `docs/modding-sdk/studio/` | Modders learning formats, workflows, and limits |
| **AI agent instructions** | `skills/` and `docs/skills/`, including [kjk Studio skill](../../skills/kjk-studio/SKILL.md) | AI agents building or checking mods |
| **CLI tools** | `kjk mod` and `kjk profile` inside `kjk` | Modders, agents, and CI |
| **kjk Studio** | The `kjk-studio` program, in its own release package (`kjk-studio-<os>-<arch>-<version>`) | Modders who want a visual level, script, and lighting editor |

kjk Studio creates ordinary kjk mods. A mod authored in Studio uses the same `mod.toml` manifest, loads through the same profiles, and passes the same `kjk mod check` as any hand-authored mod.

## Guides and Specifications

- [Tier-1 Modding Specification](tier1-spec.md) — `mod.toml` (`engine_api = "0.1"` through `"0.4"`), rule overlays, record patches, powers, styles, text tables, scripts, and `engine_api = "0.4"` level folders (`areas/`, `maps/`, `lighting/`, `bakes/`, `ja/`).
- [Making a Mod](making-a-mod.md) — the templates of `kjk mod new`, the folder of a mod, and the way from a new mod to a mod on GitHub.
- [Models and Pictures](models-and-pictures.md) — `.glb` models, `.kjkmdl.toml` files, models from shapes, lightsaber blades and `.png` pictures in a mod folder.
- [Tier-2 Modding Specification](tier2-spec.md) — scripts (`[scripts]`) that react to the story, events (`[events.subscribe]`), values in the save (`[kv]`), conditions of conversations, and services of other mods.
- [Vehicles in the Scripts of KOTOR Mods](vehicle-scripts.md) — the functions that kjk adds to NWScript for vehicles and ships, and the scripts that a vehicle runs when something happens to it.
- [Tier-3 Modding Specification](tier3-spec.md) — WebAssembly modules (`[wasm]`), systems that run at a fixed rate, `kjk mod build`, and co-op/replay verification.
- [Tables, Trades and the Campaign's Clock](campaign.md) — tables in the save (`[tables]`), owners and trades, prices, groups of creatures (`[encounters]`), skips of time, and the rules of a project (`[session]`), for scripts and modules.
- [Factions, Reputation and Who Fights Whom](factions.md) — guilds and armies with ranks, fame and infamy, duels, wars, bounties, groups of players and safe zones.
- [Interactions between Characters](interactions.md) — a move of two characters, unconscious characters, stealth, noises and silent blows.
- [Screens of Mods](screens.md) — a screen of the mod's own with tables, buttons and a key (`ui/screens/`).
- [Animations of a Mod](animations.md) — animations with keys for the bones or from a model, for moves of two characters and for the seats of vehicles.
- [The Event Log of a Game](event-log.md) — `kjk mod audit`, which lists every event of a recorded game.
- [Programs of a Project](native/README.md) — native crates in Rust, and how a project builds its own game, kjk Studio and server with them.
- [Sample Projects](../../samples/projects/README.md) — four small games that are made of mods: one for a player with a ship, one that is played alone, together or on a server, one with factories and gates, and one with a server program of its own.
- [kjk Studio Guide](studio/GUIDE.md) — editing existing areas, building new maps, placing props and lights, baking lightmaps, authoring quests/scripts/conversations, test play, and sharing the mod.
- [AI Access in kjk Studio](studio/AGENT.md) — how an AI works in the open Studio through `kjk mod mcp`, what it may do, and every command.
- [kjk Studio Demo](studio/DEMO.md) — a walk through kjk Studio with commands to copy, from opening a level to playing the mod.
- [Importing Legacy Projects](studio/IMPORT.md) — converting `kjk-editor` 0.20.x projects and legacy exports into kjk Studio mod folders.

## What Mods and Profiles Support

A mod folder (`mod.toml`) can combine declarative and visual layers:

1. **Runtime Rule Overlays (`rules/*.toml`)** — tune movement, combat, XP, cooldowns, and rulebook constants checked against valid min/max bounds (`rules-only` mods work for `k1`, `tsl`, and `ja`).
2. **Field-Level Record Merges (`records/*.rec.toml`)** — create, edit, or tombstone 2DA rows and global or module GFF templates (`k1` and `tsl`), including journal quests in `records/quests.rec.toml` keyed by quest tag.
   - Module-scoped template IDs (`k1:mod/<module>/<kind>/<resref>`) keep per-module edits isolated.
   - Post-merge row references (`{ ref_row = "spells:kjk_force_push" }`) resolve after all 2DA rows are numbered.
3. **Override Assets and Source Scripts (`override/`)** — textures, models, sounds, GUI layouts, conversations, templates, edited `.git`/`.are` files, and `.nss` script sources compiled automatically when the profile loads (`k1` and `tsl`).
4. **Level, Lighting, and Map Data (`engine_api = "0.4"`)** — area additions (`areas/<module>.toml`), new map recipes (`maps/<module>.toml`), custom light fitting kinds (`lighting/kinds.toml`), kept lightmap bakes (`bakes/<module>/`), and Jedi Academy room cuts (`ja/cuts/<level>.toml`), declared under `[capabilities]` (`areas`, `lighting`, `maps`, `ja_assets`).
5. **Scripts (Tier 2)** — text files in the language Rhai that react to deaths, triggers, quests, items and conversations, covered in [tier2-spec.md](tier2-spec.md).
6. **WebAssembly Modules (Tier 3)** — custom simulation and view hooks in `[wasm]`, covered in [tier3-spec.md](tier3-spec.md).

A profile (`profiles/<name>.toml`) can mount mod folders (`kind = "mod_folder"`), packed archives (`kind = "kjkmod"`), and legacy TSLPatcher / HoloPatcher mods (`kind = "tsl_patch"`). Folders and packed `.kjkmod` archives behave identically and produce the same simulation digest.

### Precedence Model

- **Override assets (`override/`, loose files), modules, and `tsl_patch` outputs** follow their exact order in the profile's `[[layers]]`. Later enabled layers win on collision.
- **Area entries (`areas/<module>.toml`) and light kinds (`lighting/kinds.toml`)** merge entry by entry across layers. Later layers replace matching names or remove them with `remove = [...]`, while keeping untouched entries from earlier layers.
- **`rules/*.toml` overlays** follow the profile's `[[layers]]` order interleaved with solved mod dependencies, with any profile-level `rules_override` applied last.
- **`records/*.rec.toml` merges** run in solved dependency order (using profile `[[layers]]` index as primary tie-breaker) on top of base, `mod_folder`, `kjkmod`, and `tsl_patch` resources.

## Quickstart

```sh
# 1. Make a new mod from a template. "Making a Mod" lists every template.
#    A bare ID makes the mod in My mods (<kjk>/studio/projects/my-adventure)
#    and turns it on in the active profile.
kjk mod new my-adventure --template studio --game k1

# 2. Open and edit the mod folder visually in kjk Studio
kjk-studio

# 3. Validate a mod folder or an entire profile
kjk mod check my-adventure --json
kjk profile check ./profiles/my_run.toml --json

# 4. Play with a profile (global --profile flag works with any subcommand)
kjk --profile ./profiles/my_run.toml play --stage ebo_m12aa

# 5. Compare a virtual overlay against a legacy HoloPatcher/TSLPatcher-patched folder
kjk mod legacy-parity ./virtual_overlay --against ./legacy_patched --only-source --json
```

The mod folder is the finished mod. Share it as a git repository or as a `.zip` file. [Making a Mod](making-a-mod.md) describes both, and it also describes `kjk mod pack` for a maker who wants one signed file.
