# kjk Studio Agent Link

This guide is for AI agents and automation tools driving kjk Studio (`kjk-studio`). When the agent link is enabled, an agent on the same computer can read what the user has selected, inspect the open mod folder and scene, and run edits through the same command bus that Studio's own UI uses.

See [GUIDE.md](GUIDE.md) for kjk Studio's mod-folder layout and workflows, and `skills/kjk-studio/SKILL.md` for a quick-reference skill file.

## Turning the Link On

The link is off by default. Turn it on in the **Agent** workspace inside kjk Studio, or start Studio with `KJK_EDITOR_LINK=1` (add `--headless` for automated runs so no window opens).

While enabled, Studio uses a folder inside `<kjk>/studio/`:

- `%APPDATA%\kjk\studio\editor-link` on Windows;
- `~/Library/Application Support/kjk/studio/editor-link` on macOS;
- `~/.config/kjk/studio/editor-link` on Linux.

To run two Studio instances side by side without sharing an inbox, set `KJK_EDITOR_LINK=NAME` (letters, digits, `-`, and `_`, anything other than `1`). That instance uses `studio/editor-link-NAME`. Setting `KJK_HOME` moves kjk's folder and the link folder with it.

Nothing listens on the network. Only a local program with write access to the link folder can send commands.

If `live.json` is missing or stale, the link is off; ask the user to enable it in the **Agent** workspace.

A headless Studio rests while it has no work. Three seconds after its last work (a command answered, an edit, a picture, a redo, a bake, a change seen by the watcher, or pipelines compiling), the view stops drawing, so an idle Studio leaves the graphics card to other programs. A command written to `inbox.txt` wakes it within about 10 ms, and a picture asked then settles as it would without the rest. `live.json`'s `resting` says whether it rests now. A Studio with a window never rests.

One picture needs no link. `kjk-studio tsl 402dxn --headless --viewer --size 1920x1080 --camera X Y Z YAW PITCH --shot /path/rock.png` opens the level at that camera, takes the picture of the view once it has settled, as `shot view` does, writes it to the file and quits. The exit code says whether the picture was written.

## Unified Command Bus (`studio_core::bus::CommandBus`)

Every command in kjk Studio — whether triggered from the GUI window, passed via `--cmds`, or sent through the agent link's `inbox.txt` — runs through `studio_core::bus::CommandBus::dispatch`. This guarantees identical state transitions and undo history across all three paths:

- **One undo history.** Every edit, script draft update (`SetDraft`), logic-block change (`SetBlocks`), and template edit goes through the command bus and can be undone or redone cleanly.
- **State-ID batching.** `begin` and `end` record the editor's `state_id` rather than undo stack depth, so a batch always collapses into a single undo step even when the 200-step undo cap is reached.
- **Strict batch stop.** Nested `begin` commands are refused. If any command inside a `begin` ... `end` batch fails, every following command in that batch (including `camera` and `begin`) is answered with a skip error and does not execute until `end` closes the batch.
- **In-process level and project switching.** Switching levels (`ui file level <module>`) or creating a new map (`ui file new <name>`) happens inside the same process without restarting Studio. Wait until `module` in `live.json` names the new level before sending edits for it.
- **Per-instance inbox state.** Whether existing inbox lines are kept (`keep_inbox`) lives in per-instance `AgentLinkState` rather than a process-wide environment variable. Returning to the project picker never leaks stale inbox lines into another project.

## Reading State (`live.json`)

Studio writes `live.json` up to four times per second whenever state changes:

- `project`, `folder`, `game`, `module`, `area` — the open mod ID, mod folder path, game (`k1` or `tsl`), active module, and area name. `new_map` is `true` for a map recipe in `maps/<module>.toml`.
- `unsaved` — `true` when unsaved edits exist.
- `selected` and `selection` — primary selected target and full selection list (for example `Object(Placeable, 3)`, `Prop(0)`, `Box(2)`, `Room(1)`, `Light(0)`).
- `select_command` — the exact command that selects the current target again (for example `edit select MetalBox` or `edit select placeable 3`).
- `details` — template, tag, position, facing, `behaviour` (scripts, events, numbers, container flags, items), and `links` (`names` and `named_by`, read from compiled scripts).
- `camera` — viewport position (`at`, in meters), `yaw` and `pitch` (in degrees), and the `camera` command to restore it.
- `messages` — recent Studio status messages, newest last.
- `answers` and `answered` — the last **200** answered commands, numbered from `1` since the link turned on. Record `answered` before writing a batch of `N` lines; your batch's answers are numbered `answered + 1` through `answered + N`.
- `script_errors` — scripts in `override/*.nss` that failed to compile, with file, line, and reason.
- `trying` and `last_try` — running or most recent headless `try-script` or `try-conversation` result (script name, success flag, up to 200 output lines, and debug stop count).
- `recovery_found` — `true` when Studio is offering a recovery copy from an unclean exit.
- `lights_own`, `kinds_own`, `levels_own` — whether this level sets `own_lights`, which fitting kinds the mod overrides in `lighting/kinds.toml`, and whether custom room bake targets exist in `.kjk-studio/bake-levels.toml`.
- `markers_hidden` — object kinds whose viewport markers are hidden.
- `auditing`, `audit` — running status and lines from the latest collision containment audit.
- `distance` — the far view's tools (`docs/DISTANCE.md`): `running` names the tool that runs, `wrote` lists the files of the last run, and `failed` says why it failed.
- `baking`, `bake_shown`, `bake_kept`, `bake_stale`, `light_view` — bake progress, active viewport bake, kept bake under `bakes/<module>/`, staleness flag, and viewport lighting mode (`Off`, `Live`, `LampsOnly`, or `Baked`). `lighting` is the Lighting the view is drawn with (`classic`, `enhanced`, `baked`, or `options` when the game's options choose it).
- `resting` — whether a headless Studio rests now and draws nothing until work arrives.
- `memory` — `footprint_mb`, the process's memory now, and `peak_mb`, the highest since Studio started, in megabytes. On macOS the footprint counts the graphics card's allocations. Three seconds after each drawing of the area, placement of the plants, redo, or change the watcher applied, the log says the footprint then, how it changed since the step before, and the highest it reached in between (`memory: ... MB after ...`).
- `timings` — `frame_ms`, `frame_worst_ms`, `redraw_ms`, and `save_ms` in milliseconds.

Coordinates use Z-up meters. Facing (`yaw`) is in degrees counterclockwise from `+X`.

## Sending Commands (`inbox.txt`)

Write one command per line to a temporary file in the link folder (such as `inbox.tmp`), then atomically rename it to `inbox.txt`. Studio picks up `inbox.txt` within 250 ms, removes it, executes the lines in order through `CommandBus`, and records every result in `answers` and in the **Agent** workspace log.

- Every command — including `ui` commands — is answered in `answers` with `ok` (optionally followed by `: <details>`, such as `ok: line 3` or a listing) when accepted, or with an error message when invalid or refused. Accepted `ui` commands take effect on the next UI frame.
- Lines left in `inbox.txt` while the link was off do not run when the user turns the link on. Studio moves them to `inbox-old.txt` and records answer `0` explaining that they were set aside.

## Safety Rules and Refusals

Because an agent may read untrusted text from third-party mods or dialogues, `studio_core::agent_link` enforces two hard boundaries.

### Commands the Link Refuses

- `ui confirm save`, `ui confirm discard`, `ui confirm cancel` — only the user answers the Save changes prompt in Studio's window.
- `recover` and `recover discard` — only the user takes or discards a recovery copy in Studio's window.
- `keys set`, `keys clear`, `keys reset` — only the user changes saved keyboard shortcuts (`keys` alone still lists them).

There is no `publish` command in kjk Studio. Built-in lighting data is updated by developers outside Studio with `cargo xtask publish-lights <mod-folder>`.

### Allowed File Paths

Every file path passed through the link is canonicalized (resolving the nearest existing parent and rejecting `..` escapes and dangling symlinks) and checked against per-use roots:

| Command | Allowed folders |
|---|---|
| `copy to FILE` | Link folder only |
| `paste from FILE`, `script text NAME FILE` | Link folder or open project folder |
| `export FOLDER` | Subfolder inside `<kjk>/studio/exports` only (the exports root itself is refused) |
| `light view baked FOLDER` | Open project folder, Studio bakes folder, or link folder |

Always write temporary scripts or clipboard files inside the link folder before referencing them with `script text` or `paste from`. Never write directly into the open project folder from outside Studio while Studio has it open, because Studio's next save writes its own in-memory state. The remaster files that `reload` reads (`flora/`, `looks/`, `env/`, `lights/`, `water/`, `rooms/` and `models/`, and the model and texture files in `override/`) are the exception: Studio never saves them, so they may be changed in the project folder and then read again with `reload`.

## Command Reference

Commands may be written with or without a leading `edit`. Wrap arguments containing spaces in double quotes (for example `tag "Metal Box"`).

### Core `CommandBus` Commands

These lines parse directly through `studio_core::bus::parse_line`:

| Command | Action |
|---|---|
| `begin` / `end` | Group edits into one undo step; stops the batch on the first failure |
| `undo` / `redo` | Undo or redo one step |
| `save` | Validate and save the mod folder (`mod.toml`, `override/`, `areas/`, `maps/`, `lighting/`, `records/quests.rec.toml`, `.kjk-studio/`) and end the current edit run |
| `select none` / `select sun` / `select entry` | Clear selection, select the custom sun, or select the map entry point |
| `select <kind> <index>` | Select target by kind (`creature`, `placeable`, `door`, `waypoint`, `trigger`, `sound`, `encounter`, `store`, `prop`, `panel`, `box`, `room`, `light`, `fitted`, `lamp`, `effect`) and 0-based index |
| `move <x> <y> <z>` / `move by <dx> <dy> <dz>` | Move primary selection to coordinates, or offset all selected targets |
| `turn <degrees>` | Set yaw of primary selection in degrees |
| `resize <sx> <sy> <sz>` | Resize selected collision box (each side >= 0.02 m) |
| `scale <factor>` | Scale selected prop or panel (`0.05` to `20.0`) |
| `role <solid\|walkable\|block\|floor>` | Change selected collision box role |
| `duplicate` / `delete` | Duplicate or delete all selected targets |
| `add box <x> <y> <z> <sx> <sy> <sz> [<yaw> <role>]` | Add a collision box |
| `add prop <kotor\|ja> <model> <x> <y> <z>` | Add a KOTOR or Jedi Academy prop |
| `add panel <texture> <x> <y> <z>` | Add a textured panel |
| `add light <x> <y> <z> <r> <g> <b> <radius>` | Add a placed point light |
| `add lamp <model> [<mesh> <room\|placeable>] <x> <y> <z>` | Add a visible lamp |
| `add effect <path> <x> <y> <z>` | Add a Jedi Academy ambient effect |
| `add link <jump\|drop> <fx> <fy> <fz> <tx> <ty> <tz>` | Add a navigation link |
| `sun <x> <y> <z> <r> <g> <b> <mult> <radius>` / `sun reset` | Set or clear the custom sun |
| `remove <kind> <name>` | Write a `remove` entry for a lower mod's area entry (`prop`, `panel`, `box`, `link`, `effect`, `light`, `lamp`, or `sun`) |
| `draft <name> <source...>` / `draft clear <name>` | Set or remove a script draft through undo |

### Scene, Query, and Workspace Commands

Studio's Agent workspace also accepts viewport, inspection, template, conversation, quest, item, script, and export commands:

- **Inspection (writes JSON or PNG into the link folder):**
  - `list` → `objects.json` (every object, prop, panel, box, lamp, light, room, and entry with its select command).
  - `catalog` → `catalog.json` (templates, items, scripts, modules, KOTOR rooms, Jedi Academy props and skies, lamps, and logic block kinds).
  - `floormap [metres]` → `floor.json` (walkable floor grid points, bounds, room boxes, and doorways).
  - `details <target>` → `details.json` (full details of one object without changing selection).
  - `conversation <name> show` → `conversation.json` (lines, replies, scripts, journal entries, and links).
  - `properties` → `properties.json` (all item property definitions and table rows).
  - `level` → `level.json` (complete level dump including counts, lighting, nav stats, quests, items, scripts, and problems).
  - `shot [<name>.png] [<width>x<height>]` / `shot view [<name>.png] [<width>x<height>]` → a picture of the whole window, or of the view alone without the panels, written to `<name>.png` in the link folder (`view.png` when no name is given). In a headless run the picture is taken of the image Studio draws into, first brought to the size given. The picture is taken once every pipeline of the frame is compiled and 10 frames in a row have been drawn so, as the game's `screenshot` command does. Pictures asked one after another are taken in that order, each after the view has settled. The file is written under a temporary name and renamed, so it is whole as soon as it exists, and an older file of that name is removed when the picture is taken, so a file that appears after that is this picture. `live.json`'s `pictures` lists the latest pictures written, newest first, each with its file, its error if it failed, and a note if it was taken before the view had settled, after the wait for it ran out.
  - `ground <x> <y>` / `floor <x> <y>` — answers surface or walkable floor heights at `(x, y)`.
- **Camera and placement:** `camera <x> <y> <z> <yaw> <pitch> [<fov>]` (the optional field of view is vertical, in degrees), `frame`, `drop`, `add room <model> [home | <x> <y> <z>]`, `entry [<x> <y> <z>]`, `seam`, `nav on|off`, `add <creature|placeable|door|waypoint|trigger|sound|store|encounter> <template> <x> <y> <z>`.
- **Behaviour, items, quests, conversations, scripts:**
  - `tag <name>`, `name <field> <text>`, `number <field> <value>`, `flag <useable|inventory> <on|off>`, `link <module> [<waypoint>]`, `entrance add <module> <template> <x> <y> <z> <tag>`.
  - `blocks <event> add <kind> [args...]` — attaches logic blocks (stored as `kjb_` scripts).
  - `item new|name|text|tag|number|add|give|remove|drop|find|properties|property ...`.
  - `quest new|entry|end|show|drop ...` (stored in `records/quests.rec.toml`).
  - `conversation new|screen|say|replies|lead|script|quest|try ...`.
  - `script text <name> <file-in-link-folder>`, `script compile`, `script <event> <name>`, `script try <script> [<tag>]`, `script debug <script> [<tag>]`.
- **Lighting, testing, and export:**
  - `light colour|radius|cone|strip|reason ...`, `light view <game|live|lamps|baked [folder]>`.
  - `lighting <classic|enhanced|baked>` draws the view with that Lighting, as a player's options set it, without a restart: `classic` for the original game's lighting, `enhanced` for kjk's Enhanced lighting, and `baked` for Enhanced Lightmaps. It takes the place of `KJK_LIGHTING` for the rest of the run. The area is drawn again with it, and the view keeps its unsaved edits, its weather and its bake. `classic` also sets the light view to `game`, because under Classic the game keeps mod lights and bakes off. `baked` also sets the light view to `baked`, because under Enhanced Lightmaps a player sees the area's bake. The view then shows Studio's newest bake, or the mods' bake when Studio has made none. Under `baked` the view draws with Enhanced Lightmaps, so "Ray-traced direct light" at "auto" draws the two suns of a bake that leaves their direct light out, as the game does. Studio does not read the game's graphics options: its view draws with 4x MSAA and with ray-traced direct light off. Start Studio with `KJK_AA=taa KJK_RT_DIRECT=auto` to see such a bake's suns traced, with their crisp shadows. Without them, the shader draws the suns from each texel's sunlit share, with no shadows of characters. Sent in one write with `light view baked <folder>`, both are drawn in one drawing. `live.json`'s `lighting` names the Lighting chosen, or `options` when the game's options choose it. `light view` is a different choice: it picks which lights the rooms take, while `lighting` also decides the tone mapping, the HDR frame and the Enhanced effects.
  - `distance inspect` and `distance check` save the project and run `kjk distance` on it. `live.json`'s `distance` says when the tool is done and which files it wrote.
  - `bake`, `bake keep`, `bake drop`, `bake renew`, `audit`, `play`, `mod version [<semver>]`, `export [<folder>]`.
- **Remaster files:**
  - `reload` (or `remaster reload`) reads the drawn area's remaster files again from the project and the profile's mods: the flora file and its sheet of plant pictures, the look file and the picture of the area's surroundings, the light file, and the room and model replacements. The answer names the systems that changed, or says `ok: nothing changed`. A change of the flora file places the plants again. A change of the look file or the light file spawns the area again as `redo scene` does. A change of the rock's material file asks `redo materials`, and `redo walls` as well when the rock's shape numbers or its textures changed. A change of the ground file asks `redo ground`, and `redo walls` as well when the ground's textures changed. None of these draws the area again. A change of a room or model replacement, of a water file (`water/materials.toml` or `water/<area>.toml`), or of the picture of the area's surroundings, draws the area again, and so does a rock file new to an area that had no rock walls. A change of a model or texture file at the top of a mod folder's `override/` (`.mdl`, `.mdx`, `.tga`, `.tpc`, `.dds` or `.txi`, a texture's `_n`, `_rm`, `_e` and `_h` maps among them) also draws the area again, with the changed files read again. This is how a character's new model shows without a restart: a creature's body and head are read through the same files. The wear map of a building (a light picture's name with `_w` at the end) is the exception: it asks `redo materials`, and the area is not drawn again. A file added to a mod's `override/` while Studio runs is read too. A file removed from it stays drawn until Studio starts again. A changed file that does not parse is refused, and the area keeps the last version of that system that parsed. The answer then says which files are refused and why, and a message says it once for each broken version of a file. These files are not saved by Studio, so an agent may write them in the project folder directly before sending `reload`.
  - `sky set <place> <value...>` changes one number of the area's sky file in the drawn scene at once, such as `sky set air.dust 4`, `sky set sun.1.colour 0.7 0.6 0.5` or `sky set draw calculated`. `sky place sun.1 <bearing> <height>` puts a sun in the sky, in degrees. `sky add sun` and `sky remove sun.2` add and remove one. `sky add lane <x> <y> <z>` adds a closed lane of ships around a place, `sky lane 2` chooses a lane, `sky point 2 5 <x> <y> <z>` moves the fifth point of the second lane, and `sky set lane.2.speed 40` or `sky set ship.1.trail_length 45` changes a number. `sky show` answers with the whole file. `sky save` writes `sky/<module>.toml` in the project, as `save` does too, and `sky revert` goes back to the saved file. `docs/SKY.md` lists every key. `ui sky on` and `ui sky off` show and hide the Sky window.
  - `clay on` and `clay off` draw every creature, its head and what hangs on them, in one flat grey with no env map, or with their own textures again. Clay shows a shape without its textures, so two heads can be compared by shape alone. The meshes are lit by their own normals, since a texture's maps go with its name. The area is drawn again. `live.json`'s `clay` says whether it is on.
  - `pose <clip>` makes every creature loop the clip of that name, from its model's supermodel chain, in place of the clip its state picks. A head hung on a body takes the clip of that name from its own chain first, as Bastila's own `talk` and `tlknorm` win over the shared ones. A creature without such a clip keeps its own, and a message names it. `pose off` gives every creature its own clip again. Both draw the area again. `live.json`'s `pose` names the clip.
  - `anim <seconds>` holds the animation time of every clip at that time, and `anim run` lets it run with the clock again. Starting Studio with `KJK_ANIM_HOLD=<seconds>` holds it from the start. Two Studios that hold the same time show a creature in the same pose, and a film is made by stepping the held time and taking a `shot view` at each step.
  - `live.json`'s `drawing` block says whether a drawing of the area is asked and not yet made (`asked`), such as one that a change of the watched files, `clay` or `pose` asked for, and how many drawings were made since Studio started (`made`). A script waits until `asked` is false before it takes a picture of the change.
  - `watch on` and `watch off` turn the watcher of the drawn area's remaster files on and off. It is on when Studio starts. Twice a second it reads the files that `reload` reads, off the main thread, and applies a change as `reload` does, with no command. A message says what changed. `live.json`'s `watch` block says whether the watcher is on, how many changes it applied (`changes_applied`), and which systems' files are refused now and why (`refused`).
  - `redo scene` spawns every object of the drawn area again from the area Studio already loaded, with nothing read again from the game or the mods. The answer gives the redo's number. `live.json`'s `redos` block counts the redos asked (`asked`) and finished (`finished`) by kind, lists those running (`running`), and gives the latest ones with their time in milliseconds and any error (`last`). A redo is finished once its frame is drawn and, with ray-traced shadows on, once the rooms' ray tracing structures were built again. A `shot` asked while a redo runs waits for it, so `redo scene` and `shot view after.png` can be sent together.
  - `redo walls` shapes the rock walls again in the running Studio, from the rooms already loaded and the rock's and the ground's files as they are now, as `kjk bake-walls` shapes them. The new shapes then take the place of the old ones, and the area is spawned again as `redo scene` spawns it. The new shapes are kept in memory only, so no bake file is written. A `redo walls` asked while the walls are being shaped waits for that shaping to end. A development build of Studio (one that reads its shaders from disk) asks a `redo walls` itself when it draws an area whose wall bake is stale or missing, so the walls draw unshaped only until the shaping ends.
  - `redo materials` writes the area's shared shader data again without spawning anything again: the rock's numbers, read again from its material file, and its pictures when their files changed, the ground's numbers and pictures, and the built materials' entries, with the pictures and wear maps whose files changed. The ray tracing structures and the materials each object was spawned with stay as they are. A change of the rock's shape numbers or of its texture list needs `redo walls` as well.
  - `redo ground` makes the area's ground again from its ground file as it is now, with the rooms' walk faces and the plants standing now, and uploads it as `redo materials` does. When the ground's list of textures changed, the area is spawned again as `redo scene` spawns it. A ground file that does not read keeps the ground as it was. The plants placed again after a change of the flora file ask a `redo ground` themselves, because the ground's mask reads where the plants stand.
  - `flora view layers` draws each flora layer in the colour of its height (feet pale green, hips yellow, head red, above blue), unlit and with no fade. `flora view kinds` draws each plant kind in its flora file's `map` colour. `flora view off` draws the plants again. The flora draws only with temporal anti-aliasing, so start Studio with `KJK_AA=taa` to see it.
- **Viewer mode:** `viewer on`, `viewer off` and `viewer toggle` show only the view, filling the window, with no menu, toolbar, panel, marker, gizmo, box or trigger outline, so the person at the screen sees the level as the game draws it. The F11 key toggles it too, and so does Alt+V, because macOS takes F11 to show the desktop. Edits and agent link commands still work while it is on.
- **Workspace UI:** `ui file level <module>`, `ui file new <name>`, `ui file open [<project>]`, `ui view [<script>]`, `ui conversation`, `ui link off`, `ui quit`.

## Examples

Place two crates as a single undoable batch:

```text
begin
add placeable plc_crate 53.1 61.6 8.76
add placeable plc_crate 54.1 61.6 8.76
end
```

Stage a custom script inside the link folder, load it, compile it, and test it headlessly:

```text
script text kje_door_open /path/to/studio/editor-link/kje_door_open.nss
script compile
script try kje_door_open kje_seal_door
```

Remove a collision box contributed by a lower mod in the profile:

```text
remove box other-mod.box-3
save
```

Build a quiz conversation and test it headlessly without opening a game window:

```text
conversation new kje_quiz
conversation kje_quiz screen computer
conversation kje_quiz say start "Which Sith Lord was buried here first?"
conversation kje_quiz replies line 0 "Marka Ragnos." "Ajunta Pall."
conversation kje_quiz say reply 1 "Correct. The seal opens."
conversation kje_quiz script line 1 kje_door_open
conversation try kje_quiz kje_terminal 2
```
