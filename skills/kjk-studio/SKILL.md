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
6. **Never copy stock KOTOR room files into redistributable mods.** New maps are recipes in `maps/<module>.toml` built lazily from the player's own installs. `kjk mod pack` refuses `redistributable = true` if `modules/*.mod` contains copies of stock room files.

## Step-by-Step Workflow

### 1. Create or Open a Studio Mod Folder

Scaffold a starter Studio mod folder without launching Studio:

```sh
kjk mod new ./my-adventure --template studio --game k1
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

### Reload an Area's Remaster Files

The remaster systems read their files for the drawn area from the project and the profile's mods: the flora file (`flora/<area>.toml` and its sheet of plant pictures), the look file (`looks/<area>.toml` and `env/<area>.png`), the light file (`lights/<area>.toml`) and the room and model replacements (`rooms/<room>.glb`, `models/<model>.glb`). After you change one of these files, send:

```text
reload
```

Studio reads the files again and answers which systems changed, for example `ok: changed flora; its plants are placed again, and the area is not drawn again`. A change of the flora file places the plants again. A change of the look, light, rock or ground file is applied without drawing the area again. A change of a room or model replacement draws the area again. `remaster reload` does the same. Unlike edits, these files may be written directly in the project folder, because Studio does not save them.

To see where each plant grows, draw the flora as a map in flat colours. `flora view layers` draws each layer in the colour of its height (feet pale green, hips yellow, head red, above blue). `flora view kinds` draws each plant kind in its flora file's `map` colour. `flora view off` draws the plants again. The flora draws only with temporal anti-aliasing, so start Studio with `KJK_AA=taa` to see it. Take pictures with `camera` and `shot view`, which also work in a headless run. `viewer on` (or F11, or Alt+V, because macOS takes F11 to show the desktop) shows only the view, with no panel or editor overlay, for looking at the plants with the person at the screen; `viewer off` brings the panels back.

### Change a Remaster File Without a Restart

kjk Studio watches the drawn area's remaster files: the files that `reload` reads, the rock's material file and the ground's file. Twice a second it reads them again, and it applies a change as `reload` does, with no command. A change of the flora, look, light, rock or ground file is applied without loading the area again. A change of a room or model replacement, or of the picture of the area's surroundings, draws the area again.

- A changed file that does not parse is refused. The area keeps the last version of that system that parsed. A message says so once for each broken version of the file, and `live.json`'s `watch` block lists the refused systems under `refused` until their files parse again.
- `watch off` stops the watcher, and `watch on` starts it again. `reload` reads the files once, on command.
- `redo walls` shapes the rock walls again from the files as they are now. `redo materials` writes the rock's numbers again, and its pictures when their files changed, with the ground's numbers and pictures. `redo ground` makes the ground again. `redo scene` spawns every object again from the area already loaded.
- A redo is finished when `live.json`'s `redos` block counts it under `finished`. Wait for that, not on a sleep. A picture asked while a redo runs waits for it.

### See a Change Without a Restart

Keep one kjk Studio running while you work on the look of a level. Start it from a look-dev build (`cargo studio-dev`, which gives `target/dev/release/kjk-studio`). That build reads its shaders from disk, and only that build can change the main shader's numbers and spare slots without a compile.

- **A shader.** Save the `.wesl` file. Studio compiles it again while it runs, and it keeps drawing with the last version until the new one is ready. Do not restart Studio for a shader.
- **A number in the main shader.** Save the file. The first edit that changes only float numbers in a function compiles once. Every later edit of that function's numbers compiles nothing (`docs/MAIN-SHADER.md`).
- **A value, a texture or a switch to try.** Name it in `lookdev.toml` in the shader folder and read it in the shader. A change of a value or a switch compiles nothing. Give the value a real field before the shader ships, because a players' build refuses a shader that names a spare slot.
- **Rust.** Build again with `cargo studio-dev` and start Studio again.

### Take a Picture

- **From the running Studio.** Send `shot view <name>.png` through the agent link. It writes a picture of the view alone, without the panels, into the link folder. The picture is taken once every pipeline of the frame is compiled and the view has been drawn so for 10 frames in a row. `shot <name>.png` takes the whole window. `live.json`'s `pictures` lists the pictures written, so wait for the name there and not on a sleep.
- **In one command, with no link.** `kjk-studio tsl <module> --headless --viewer --size 1920x1080 --camera X Y Z YAW PITCH --shot /path/<name>.png` opens the level at that camera, takes the picture of the view once it has settled, writes it and quits. The exit code says whether the picture was written. The scene's clock stands still until the start's pipelines are ready, so two such pictures of an unchanged scene are the same.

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
path = "/abs/path/to/my-adventure"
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

### 4. Validate, Pack, and Verify

```sh
kjk mod check ./my-adventure --json
kjk mod pack ./my-adventure --out ./my-adventure.kjkmod
kjk mod verify ./my-adventure.kjkmod
```

- `kjk mod check` validates schemas, coordinates, box sizes (>= 0.02 m), prop scales (`0.05..=20.0`), unique names per kind, capabilities, map room references, scripts (when installs are present), and Jedi Academy level digests. Without Jedi Academy installed, JA checks are listed under `skipped_checks` so `--strict` still passes in CI.
- `kjk mod pack` strips `.kjk-studio/`, `*.ndb`, `.git/`, `.claude/`, top-level `target/`, and system files, blocks symlink cycles (depth limit 64), and enforces archive hard limits (128 MiB compressed, 256 MiB uncompressed, 32 MiB per entry, 8,192 entries, 240-byte paths).
- If kept lightmap bakes push a redistributable mod near or over the 64 MiB co-op sync limit, split `bakes/` into a separate client-only lighting mod.

### 5. Importing Legacy 0.20.x Projects

To convert an old `kjk-editor` 0.20.x project or legacy export into an `engine_api = "0.4"` mod folder:

```sh
kjk-studio import <old-folder>
```

## Reference Documents

- [docs/modding-sdk/studio/GUIDE.md](../../docs/modding-sdk/studio/GUIDE.md) — full kjk Studio guide.
- [docs/modding-sdk/studio/AGENT.md](../../docs/modding-sdk/studio/AGENT.md) — full agent link protocol and command list.
- [docs/modding-sdk/studio/IMPORT.md](../../docs/modding-sdk/studio/IMPORT.md) — legacy project importer and removal policy.
- [docs/modding-sdk/tier1-spec.md](../../docs/modding-sdk/tier1-spec.md) — complete schema for `mod.toml`, `areas/`, `maps/`, `lighting/`, `bakes/`, `ja/`, and `records/`.
