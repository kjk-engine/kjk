---
name: kjk-studio
description: Drive kjk Studio headlessly or via its agent link, author engine_api 0.4 mod folders (areas, maps, lighting, bakes, Jedi Academy cuts, quests, scripts), and validate, pack, and test them with kjk mod and --profile.
---

# kjk Studio Agent Workflow

Follow this workflow whenever creating, editing, testing, or packing level, map, lighting, quest, conversation, or script mods with kjk Studio (`kjk-studio`) and `kjk`.

## Hard Rules

1. **Never open a window.** Always pass `--headless` when running `kjk` or `kjk-studio` from an agent (`kjk-studio ... --headless`, `kjk --profile <file> play --headless`, `kjk --profile <file> playthrough`, `kjk --profile <file> collision audit`, `kjk --profile <file> try-script`, `kjk --profile <file> try-conversation`).
2. **Never modify files inside a game install folder.** Game installs are read-only. Mount mods through a `--profile <file>` TOML file.
3. **Every Studio project is an `engine_api = "0.4"` mod folder.**
   - Valid folders: `mod.toml`, `override/`, `records/quests.rec.toml`, `text/`, `rules/`, `areas/<module>.toml`, `maps/<module>.toml`, `lighting/kinds.toml`, `bakes/<module>/`, `ja/cuts/<level>.toml`.
   - Editor-only files (`.kjk-studio/` and `*.ndb`) are never packed, hashed, or read by the game.
   - Never store `.ncs` files in a mod folder; store `.nss` sources in `override/` so `kjk` compiles them when the profile loads.
4. **Declare exact `[capabilities]` in `mod.toml`:**
   - `areas = true` for `areas/` (including boxes, props, panels, links, effects, lights, lamps, sun).
   - `lighting = true` for `lighting/` and `bakes/`.
   - `maps = true` for `maps/`.
   - `ja_assets = true` for `ja/` or any Jedi Academy prop, effect, room, or sky (`ja_sky`) in `areas/` or `maps/`.
5. **Respect agent-link boundaries:**
   - Do not edit files in the open project folder directly while `kjk-studio` has it open; send commands through `inbox.txt`.
   - Write temporary `.nss` scripts or clipboard files inside the link's own folder (`<kjk>/studio/editor-link/`) before sending `script text` or `paste from`. Paths outside the link folder or project folder are refused.
   - Never send `ui confirm`, `recover`, or `keys set/clear/reset` through the agent link; those require user choice in Studio's window.
6. **Never copy stock KOTOR room files into redistributable mods.** New maps are recipes in `maps/<module>.toml` built lazily from the player's own installs. `kjk mod check` refuses `redistributable = true` if `modules/*.mod` contains copies of stock room files.

## Step-by-Step Workflow

### 1. Create or Open a Studio Mod Folder

Scaffold a starter Studio mod folder without launching Studio. A bare mod ID makes the mod in My mods (`<kjk>/studio/projects/my-adventure`), where kjk Studio finds it. The command prints the folder that it made.

```sh
kjk mod new my-adventure --template studio --game k1
```

Or launch kjk Studio headlessly with the agent link enabled (using an isolated `KJK_HOME` for automated runs):

```sh
KJK_HOME=/tmp/kjk-studio-run KJK_EDITOR_LINK=1 \
  kjk-studio k1 ebo_m12aa --headless
```

For a named, isolated link folder (`studio/editor-link-worker1`), set `KJK_EDITOR_LINK=worker1`.

### 2. Drive Edits via the Agent Link

All edits pass through `studio_core::bus::CommandBus` and share one undo history:

1. Wait until `<KJK_HOME>/studio/editor-link/live.json` exists and contains `"answered"`.
2. Record `before = live["answered"]`.
3. Write commands to `inbox.tmp` inside the link folder, then atomically rename to `inbox.txt`.
4. Wrap multi-step changes in `begin` and `end` so they form one undo step and stop immediately on the first error.
5. Wait until `live["answered"] >= before + len(lines)` and check every answer (`ok` or error).

Useful inspection commands (each writes a JSON file in the link folder):

- `list` → `objects.json`
- `catalog` → `catalog.json`
- `floormap 2` → `floor.json` (walkable points, room bounds, doorways)
- `details <target>` → `details.json`
- `conversation <name> show` → `conversation.json`
- `properties` → `properties.json`
- `level` → `level.json`

When adding scripts through the link, copy the `.nss` file into `<link-folder>/scripts/` first, then send:

```text
script text my_script <link-folder>/scripts/my_script.nss
script compile
save
```

When switching levels (`ui file level <module>`) or adding a new map (`ui file new <name>`), Studio switches in-process without restarting. Wait until `live.json`'s `module` matches the target level before sending edits for it.

### Look at the Level as the Game Draws It

`viewer on` (or F11, or Alt+V, because macOS takes F11 to show the desktop) shows only the view, filling the window, with no menu, toolbar, panel, marker, gizmo, box or trigger outline. `viewer off` brings the panels back, and `viewer toggle` switches between the two. Edits and agent link commands keep working while it is on.

### Take a Picture

- **From the running Studio.** Send `shot view <name>.png` through the agent link. It writes a picture of the view alone, without the panels, into the link folder. The picture is taken once every pipeline of the frame is compiled and the view has been drawn so for 10 frames in a row. `shot <name>.png` takes the whole window. `live.json`'s `pictures` lists the pictures written, so wait for the name there and not on a sleep.
- **In one command, with no link.** `kjk-studio tsl <module> --headless --viewer --size 1920x1080 --camera X Y Z YAW PITCH --shot /path/<name>.png` opens the level at that camera, takes the picture of the view once it has settled, writes it and quits. The exit code says whether the picture was written. Two such pictures of an unchanged scene are nearly the same. They differ a little only where something moves with time, such as rain, plants in the wind or a flickering light.

Use the same camera and the same size to compare a change.

### 3. Test Headlessly with `--profile`

Write a clean-install profile (`override` and `workshop` disabled) pointing at your mod folder or packed `.kjkmod` archive:

```toml
schema_version = 1
name = "dev-test"
game = "k1"

[[layers]]
name = "install"
kind = "install"
enabled = true

[[layers]]
name = "override"
kind = "override"
enabled = false

[[layers]]
name = "workshop"
kind = "workshop"
enabled = false

[[layers]]
name = "my-adventure"
kind = "mod_folder"
path = "/abs/path/to/kjk/studio/projects/my-adventure"
enabled = true
```

Run headless checks with the global `--profile` flag (and optional `--bake <folder>` for an unkept lightmap bake):

```sh
# Play a level headlessly with scripted commands
kjk --profile ./dev-test.toml play --stage ebo_m12aa --headless --cmds 'wait world; quit'

# Run a collision containment audit
kjk --profile ./dev-test.toml collision audit k1 ebo_m12aa

# Test a script or conversation headlessly
kjk --profile ./dev-test.toml try-script k1 ebo_m12aa my_script --on my_door
kjk --profile ./dev-test.toml try-conversation k1 ebo_m12aa my_dlg --on my_npc --picks 1,2
```

### 4. Validate

```sh
kjk mod check my-adventure --json
```

The mod folder is the finished mod, and the player shares it as it is. Before you say that the mod is finished, write its `README.md`, its `CHANGELOG.md` and the `description` in `mod.toml` again, so that they describe the mod as it is. Never write your own name into them.

- `kjk mod check` validates schemas, coordinates, box sizes (>= 0.02 m), prop scales (`0.05..=20.0`), unique names per kind, capabilities, map room references, scripts (when installs are present), and Jedi Academy level digests. Without Jedi Academy installed, JA checks are listed under `skipped_checks` so `--strict` still passes in CI.
- Use `kjk mod pack` only when the player asks for one `.kjkmod` file. It leaves out what is not part of the mod, and it enforces hard limits (128 MiB compressed, 256 MiB uncompressed, 32 MiB per entry, 8,192 entries, 240-byte paths).
- If kept lightmap bakes push a redistributable mod near or over the 64 MiB co-op sync limit, split `bakes/` into a separate client-only lighting mod.

### 5. Character Preview Mode & Live Asset Hot-Reload

Preview characters, armor, headgear, weapons, clips, facial/speech rigs, and live mod-folder asset edits without cold-booting `kjk`:

```sh
# Launch persistent headless Character Preview with auto-watch + agent link
KJK_HOME=/tmp/kjk-char-run KJK_EDITOR_LINK=char \
  kjk-studio character k1 --mod ./my-char-mod --appearance 4 --stage neutral --watch --headless --viewer

# Or preview on a canonical mannequin with custom equipment attached to hooks
kjk-studio character tsl --mannequin female --mod ./my-armor-mod \
  --armor my_armor_mdl --headgear my_mask_mdl --rhand w_lghtsbr_001 --watch --headless --viewer

# Unpack a canonical Blender authoring mannequin kit (body + head .glb + .kjkmdl.toml + hooks)
kjk mdl mannequin k1 female --out ./mannequin-kit
```

Over `inbox.txt`, Character Mode accepts:
- `reload` (waits until remount + reload completes before `shot view` fires; exposes `reload_generation`, `last_reload_ms`, `last_reload_tier`, `reload_error` in `live.json`)
- `camera preset front|back|flank|left|right|face|eyes|mouth|nape|hips|full`
- `lighting enhanced|classic|baked`, `light_yaw <deg>`, `stage neutral|<module> [x y z yaw]`
- `character mannequin|appearance|body|body_tex|head|head_tex|armor|headgear|rhand|lhand <val>`
- `character hook <node> <mdl|none>`, `character compare on|off`
- `clip <name> [time_s]`, `clip play|pause|speed <f>|rest`
- `talk <vo_resref> [time_s]`, `talk off`, `speech coarticulation on|off`, `eyelids <gain> <max_turn_deg>`
- `physics on|off|reset|wind <x>|impulse spin|hop|shake`
- `debug off|wireframe|bones|dangly|capsules|channel <albedo|normal|roughness|metalness|cavity|coat>`

### 6. Importing Legacy 0.20.x Projects

To convert an old `kjk-editor` 0.20.x project or legacy export into an `engine_api = "0.4"` mod folder:

```sh
kjk-studio import <old-folder>
```

## Reference Documents

- [docs/modding-sdk/studio/GUIDE.md](../../docs/modding-sdk/studio/GUIDE.md) — full kjk Studio guide.
- [docs/modding-sdk/studio/AGENT.md](../../docs/modding-sdk/studio/AGENT.md) — full agent link protocol and command list.
- [docs/modding-sdk/studio/IMPORT.md](../../docs/modding-sdk/studio/IMPORT.md) — legacy project importer and removal policy.
- [docs/modding-sdk/tier1-spec.md](../../docs/modding-sdk/tier1-spec.md) — complete schema for `mod.toml`, `areas/`, `maps/`, `lighting/`, `bakes/`, `ja/`, and `records/`.
