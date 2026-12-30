# kjk Studio Guide

kjk Studio (`kjk-studio`) is the visual editor of the kjk Modding SDK. You use it to edit existing KOTOR and KOTOR II areas, assemble new maps from KOTOR and Jedi Academy rooms, place props and collision, author quests, conversations, and scripts, tune lighting, and bake lightmaps.

Every kjk Studio project is a standard kjk mod folder. Nothing is ever written into your game install folders. What you test in Studio is the exact mod folder that players add in the mod manager.

## Starting kjk Studio

Download the kjk Studio release package (`kjk-studio-<os>-<arch>-<version>`) or install it with the kjk launcher. On macOS the app is `kjk Studio.app`. On Windows and Linux the program is `kjk-studio`. The Studio package includes its own `kjk`, which is built with the editor helper commands for test play, lightmap bakes, collision audits, and script or conversation trials.

If you build from source:

```sh
cargo build --release -p launcher --bin kjk -p studio --bin kjk-studio
```

Start `kjk-studio` with no arguments to open the project picker.

- **Recent projects** appear on the left, most recently changed first, regardless of where their folders live on disk.
- **Installed levels** for KOTOR and KOTOR II appear on the right, with a search box. Selecting a level and clicking **Open** creates a new mod folder for that level.
- **New map** creates a new map recipe that inherits its starting light, fog, and sound settings from the selected level.
- **Jedi Academy** appears as a third tab when Jedi Academy is installed. Selecting a Jedi Academy level opens the room cutter so you can cut rooms for use in KOTOR maps.
- **Import old project** converts a legacy `kjk-editor` 0.20.x project or legacy export into a kjk Studio mod folder. See [IMPORT.md](IMPORT.md).

### Opening a Mod That Was Made Elsewhere

kjk Studio opens every mod in My mods, including mods that `kjk mod new`, an AI or a person made without kjk Studio. Choose the mod in the picker or in **File > Open mod…**, or name its folder on the command line:

```sh
kjk-studio <kjk>/studio/projects/kylo-saber
```

`<kjk>` is the folder of kjk: `%APPDATA%\kjk` on Windows, `~/Library/Application Support/kjk` on macOS and `~/.config/kjk` on Linux.

Studio shows what the mod changes:

- A mod with a level opens on that level. The view starts 3 meters from the first thing that the mod adds there.
- A mod with a conversation opens the conversation window.
- A mod with items or quests opens the **Items & quests** window.
- A mod with rules or music alone has nothing that Studio can show. Studio says so and offers to open its folder.

Opening a mod writes nothing into its folder. Studio makes `.kjk-studio/project.toml` when you save for the first time.

Studio keeps the parts of a file that it does not know. Comments, unknown fields and the order of the entries stay as they were when Studio saves. These rules protect the rest of the mod:

- When Studio cannot keep something in a file, it does not write that file. A message names the file and the reason.
- When another program changed a file while the project was open, Studio leaves that file alone and names it.
- When another program deleted a file while the project was open, the file stays deleted. Studio writes the file again only when you changed something in it in Studio. A message says which of the two happened.
- Studio never replaces a link and never writes through one. A message names the link, and your change stays unsaved.
- Studio does not open a mod with a link to a file outside the mod's folder, or with a text file that is too large. A `.nss` file can have at most 1 MB, and a `.toml` or `.json` file at most 4 MB. All these files of one mod can have at most 16 MB together. The message names the file.
- When a file of one level is damaged, Studio opens the mod without that level. The Problems panel names the file, and a save leaves the files of the level alone.
- When another file that Studio reads is damaged, such as `mod.toml`, `records/quests.rec.toml`, `lighting/kinds.toml` or a conversation, Studio does not open the mod. The message names the file.

A conversation, an item or a quest that a file in `records/` makes is shown read-only, with the name of that file. Change it in the file.

You can also open or switch projects and levels inside the same running window without restarting Studio. Studio supports `--headless`, `--cmds`, and `--size` for scripted and automated runs (see `docs/RUN.md`).

## Workspaces

kjk Studio organizes its tools into three workspaces, shown as tabs at the top of the window:

- **Scene** — the 3D viewport, gizmos, outliner, details panel, asset picker, lighting tools, navigation links, Jedi Academy room cutter, conversations, quests, and items.
- **Scripts** — the NWScript editor, compiler output, and step-through debugger (`try-script --debug`).
- **Agent** — what an AI did in the open project. The Agent log names the AI for each change, such as "Claude Code moved MetalBox". The page also has the switch for AI access and the list of what an AI may not do. See [AI Access in kjk Studio](AGENT.md).

Planned future workspaces (Records, Animation events, and UI layouts) will plug into the same workspace bar when added.

## Project Folder Layout

A Studio project can live in any folder you choose. By default, new projects are created under `studio/projects/<mod-id>/` inside kjk's data folder (you can override that default with `KJK_STUDIO_PROJECTS`).

```text
my-adventure/
├── mod.toml                 # Mod manifest (engine_api = "0.4")
├── override/                # Edited .git/.are files, templates, .dlg conversations, .nss scripts
├── records/
│   └── quests.rec.toml      # Project quests and edits to game quests
├── text/                    # Optional talk-table strings
├── rules/                   # Optional rule overlays
├── areas/
│   └── <module>.toml        # Boxes, props, panels, nav links, effects, lights, lamps, sun
├── maps/
│   └── <module>.toml        # New map recipes (KOTOR rooms, Jedi Academy rooms, sky)
├── lighting/
│   └── kinds.toml           # Changed light fitting kinds
├── bakes/
│   └── <module>/            # Kept lightmap bakes
├── ja/
│   └── cuts/<level>.toml    # Jedi Academy room cuts
└── .kjk-studio/             # Editor-only files, never read by the game
    ├── project.toml         # Open levels, and the mods of test play
    ├── bake-levels.toml     # Room brightness targets for baking
    ├── bakes/<module>.made-from
    └── debug/<script>.ndb   # Script debug notes
```

### Capabilities and `engine_api = "0.4"`

Studio writes `engine_api = "0.4"` in `mod.toml` and maintains the required `[capabilities]` flags automatically:

| Capability | Required when the mod uses |
|---|---|
| `areas` | Any file in `areas/` (including boxes, props, panels, navigation links, effects, placed lights, lamps, or sun) |
| `lighting` | `lighting/kinds.toml` or any kept bake in `bakes/` |
| `maps` | Any new map recipe in `maps/` |
| `ja_assets` | `ja/cuts/`, or any Jedi Academy prop, effect, room, or sky in `areas/` or `maps/` |

Both `kjk mod check` and `kjk` refuse a mod that uses one of these folders or asset types without declaring its capability. When a mod declares `ja_assets`, players must have Jedi Academy installed and turned on to play it. Without Jedi Academy, the game pauses the mod, names it in the log and starts without it. `kjk mod check --strict` then skips the Jedi Academy asset checks and lists them as skipped, so that CI does not fail.

### Editor-Only Files and Machine-Local Data

Files inside `.kjk-studio/` and any `*.ndb` debug note files are editor-only. Along with `.git/`, `.github/`, `.gitignore`, `.gitattributes`, `.claude/`, `TEMPLATE.md`, `dist/` and `target/` at the top of the folder, and OS metadata files, they are skipped when `kjk` loads a mod, computes profile digests, and keys install caches.

Changing editor settings or committing your mod folder in Git never invalidates caches or changes a mod's co-op digest.

Computer-specific data stays outside the mod folder under `<kjk>/studio/`:

- recovery copies of unsaved work;
- your custom keyboard shortcuts;
- the link folder of AI access (`studio/editor-link/`);
- temporary test-play profiles (`studio/profiles/`);
- saves made during test play (`studio/test-saves/<mod-id>/`);
- cached asset thumbnails.

Because none of those live inside your mod folder, you can keep a Studio project directly in version control.

## Working with Multiple Mods and Layered Areas

Mods can change the same level without overwriting each other's entire area file.

- **Entry-by-entry merging.** Every entry in `areas/<module>.toml` — props, panels, boxes, links, effects, placed lights, and lamps — has a name that is unique for its kind within the module. Studio prefixes new entries with your mod ID (such as `my-adventure.box-1`) so unrelated mods do not collide by chance.
- **Editing lower-mod entries.** When your project needs other mods, or when you chose a profile by its name for test play, Studio shows entries from lower mods as read-only. If you edit one, Studio saves a replacement entry with the same name in your project's `areas/<module>.toml` and leaves the lower mod untouched.
- **Removing lower-mod entries.** Deleting a lower mod's entry adds it to your area file's `remove` list (for example `remove = ["box:other-mod.door-block", "light:other-mod.lamp-1"]`). Removing a custom sun writes `remove = ["sun"]`, which restores the level's original sun.
- **Light kinds.** Entries in `lighting/kinds.toml` merge by their glowing texture name and whether they light rooms or placeables.
- **Map recipes and cuts.** Each `maps/<module>.toml` and `ja/cuts/<level>.toml` is replaced as a single unit if a later mod provides the same name. `kjk mod check` and in-game mod notices report every cross-mod replacement.
- **Shared area names.** Edited `.git`, `.are`, and `.dlg` files live in `override/`. If two modules share the same area name, editing `override/<area>.git` affects both modules. Studio warns you when you edit a shared area name.

## Editing a Scene

### Objects, Props, Panels, and Collision Boxes

- **Game objects.** Move, rotate, duplicate, and delete creatures, placeables, doors, waypoints, triggers, sounds, stores, and encounters, or drag new ones in from the asset picker. Changing an object's template copies only that template into your project's `override/` folder.
- **KOTOR props and Jedi Academy props.** Place models from KOTOR or Jedi Academy into any level. A prop stores only its source (`kotor` or `ja`), model name, position, facing, scale, and whether it is solid. No game models are copied into the mod.
- **Textured panels.** Place flat textured cards for signs, decals, or covers using any KOTOR texture.
- **Collision boxes.** Place oriented boxes with one of four roles: `solid` (blocks movement and sight), `walkable` (adds walkable floor), `block` (cuts an obstacle out of the navigation mesh), or `floor` (adds a navigation surface without adding solid collision).
- **Several levels in one project.** Use **File > Project levels** to add installed modules or new maps to the same mod folder and switch between them. Templates, items, conversations, scripts, and quests are shared across all levels in the mod.

### Navigation Mesh and Jump or Drop Links

Turn on the **Nav** overlay in the **View** menu to inspect the area's navigation mesh, walkable islands, and links.

- **Jump and drop links** connect separate walkable areas or provide shortcuts such as dropping from a balcony. Each link has a name, a kind (`jump` or `drop`), a start point, and a landing point, saved in `areas/<module>.toml`.
- **Speed and height checks.** Studio calculates the lowest running speed needed for each jump link and displays it in the details panel. It warns whenever a jump needs more than 4.0 m/s (KOTOR's normal running speed) and refuses any jump link that rises higher than a plain 1.27 m jump without a crouch.
- **In play.** Links work in both standard movement and Classic combat. Characters use links only during routed movement (such as followers, combat pathing, scripted walks, or clicking a target across a gap). Walking manually into a link never triggers an automatic jump. Legless droids and characters who can only walk take drop links but not jump links.

### Room Echo

Each room has a room type, such as cave, hangar, or bathroom. The room type sets the reverb of the sounds in the game.

- **View it.** Turn on **Room echo** in the **View** menu, or press F8. Studio colors the floor of each room by its room type and lists the colors in the Details panel.
- **Change it.** With nothing selected, open **Room echo** in the Details panel. Pick a room type for a single room, or for every room at once under **All rooms**. Rooms set to **Not set** use the type Generic. Studio saves the types in the level's `.are` file in your project's `override/` folder, in the field that the original games use.
- **Preview it.** Select a sound object and choose **Preview sound**. Studio plays the sound with the echo of its room. Clear the **Room echo** box to hear it without the echo. Previews always use the **Medium** setting of the game.

### Listening to Sounds in a Level

In the game, walls and closed doors muffle sounds, and distant sounds lose some treble. If a wall blocks a sound but an open doorway leads to it, the sound comes from the doorway. Studio shows and plays this for any position in your level.

- **Range.** Select a sound object to see its range. It plays at full volume inside the inner sphere and is silent outside the outer sphere. Sounds without a position, such as alarms, have no spheres.
- **Listener.** Choose the **Listen** tool and click or drag on the floor to place a listener. Their ears are 1.7 m above the floor. In the game, walls muffle sounds for the player's character, so the listener stands for the character. The listener is not saved with the level.
- **Blocked sounds.** Studio draws five lines from the listener to the selected sound. Green lines are clear, and red lines are blocked by a wall or a door. The more lines are blocked, the more muffled the sound is. If the sound object is inside a wall, the lines go to the wall in front of it. The label shows the distance, the volume, and the remaining treble. Sounds without a position have no lines, because walls don't affect them.
- **Route.** If the sound reaches the listener through a doorway, an orange line shows its route. The label shows the length of the route and how far it turns. Routes with more turns sound more muffled.
- **Sound map.** Select a sound object and turn on **Sound map** in the Details panel or the **View** menu. Studio colors the floor by the volume of the sound, from yellow (loud) to dark blue (barely audible). Sharp edges in the colors are caused by walls and doors.
- **All sounds.** Turn on **All sounds** in the Details panel to draw a line to every sound in range. Green means clear, orange means partly blocked, and red means fully blocked.
- **Doors.** Turn on **Doors open** in the Details panel to open every door that can be opened, for the listener and the sound map. Otherwise, the doors are in their starting state.
- **Direction.** The arrow shows which way the listener faces. By default, the listener turns with the view. To set a fixed direction, clear **Turn with the view** in the Details panel or enter an angle under **Facing**.
- **Preview one sound.** While there is a listener in the level, **Preview sound** plays the selected sound from the listener's position.
- **Preview the whole level.** Turn on **Listen from here** in the Details panel to play all sound objects from the listener's position. You can drag the listener while the sounds play. Sounds that are started by a script stay silent.
- **Headphones.** Turn on **Headphones** in the Details panel to use the game's headphone mode. Leave it off for speakers.

Transparent windows, grates, and placeables don't block sounds. The thickness of a wall or door makes no difference. Routes use the navigation mesh, so openings that characters can't walk through, such as balconies, are not used as routes.

These features need the level's collision. If Studio can't build it, the Details panel shows a message. Studio then ignores walls and doors, and the sound map is not available.

### Quests, Items, Conversations, and Scripts

- **Items.** Create custom items in the **Items & quests** window by copying any base game item, then change its name, description, value, tag, and item properties. Items are saved as `.uti` files in `override/`.
- **Quests.** Add new quests or edit existing game quests in **Items & quests**. Studio writes only your project's own quests and your edits to game quests into `records/quests.rec.toml`. When the game loads your profile, it merges them into `global.jrl` by quest tag (ignoring case, later layer wins), never shipping a copy of the whole `global.jrl` file. Inline quest text uses Windows-1252 encoding, or you can name a line of the mod's `text/` files with its key, such as `Name = { strref = "@my-mod.title" }`. Studio shows the key as the text, and it keeps the key when it saves.
- **Conversations and skill checks.** Build dialogue trees in the conversation editor, attach scripts or journal updates, and add built-in skill checks (Computer Use, Repair, Security, Persuade, Awareness, Demolitions, Stealth, or Treat Injury, with optional spike or part costs). Skill checks generate `kjc_` condition scripts and `kjp_` action scripts automatically. Use **Try** to run a conversation headlessly and inspect its transcript and script calls.
- **Logic blocks.** On any object event (`OnUsed`, `OnFailToOpen`, `ScriptOnEnter`, `ScriptDeath`, and others), assemble ordered blocks such as `once`, `if_has_item`, `unlock`, `open_door`, `give_item`, `journal`, or `message` without writing NWScript by hand. Studio writes them as `kjb_` scripts in `override/`.
- **Scripts workspace.** Write and edit NWScript files in `override/*.nss`. Studio compiles scripts when you check or save to catch errors and update script-to-object links, and stores debug notes in `.kjk-studio/debug/<script>.ndb`. Compiled `.ncs` files are not stored in the mod folder because `kjk` compiles `override/*.nss` automatically when loading the profile. Use **Try** and **Debug** to run a script headlessly on any tagged object and step forward or backward through every line, local variable, and global.

## New Maps and Jedi Academy Rooms

### New Maps as Recipes

Instead of copying KOTOR room models and walkmeshes into a `.mod` archive, a new map is stored as a lightweight recipe in `maps/<module>.toml`.

The recipe records the map's title, base level (for starting lighting and fog), entry point, module scripts, optional Jedi Academy sky (`ja_sky`), and list of rooms with their positions and rotations. When `kjk` first loads that map, it builds the rooms lazily from the player's own untouched installs and caches them in kjk's local store. Because no game files are copied into the mod folder, new maps stay small, and you can share them.

### Cutting Jedi Academy Rooms

Jedi Academy levels are single large worlds rather than separate rooms. Open a Jedi Academy level from the picker to slice it into reusable rooms:

1. Click surfaces in the viewport to place boundary points around a room (drag points to adjust, hold Shift to move vertically, hold Alt to snap to surfaces, or click an edge to insert a point).
2. Set **Extrude up**, **Extrude down**, and **Margin** to cover the room's walls and ceiling.
3. Click **Cut new room** (or **Add to room** to combine multiple convex shapes for L-shaped rooms).

Cuts are saved in `ja/cuts/<level>.toml` together with the source Jedi Academy level's digest. When a KOTOR map places a cut room, Studio references it right beside KOTOR rooms inside `maps/<module>.toml`. If a player has a different version of that Jedi Academy level (a mismatched digest), `kjk` and `kjk mod check` report the exact level name instead of building mismatched geometry.

## Vehicles and Ships

The vehicle editor is a window of its own. Start it with the folder of a mod.

```text
kjk mod new my_ship --template ship --game k1
kjk-studio vehicle my_ship
```

The list on the left has the records of the mod: its vehicles, sets of parts, parts, handling, creatures to ride, AI pilots, AI gunners, formations and ship fights. The button New makes a record in a file of its own. A new record can be a copy of any other one, also of one that comes with kjk. The ships and stations of a game, such as the Ebon Hawk, are there when the mod is for that game.

A vehicle is shown from above, from the right and from the front. The grey lines are its model, and the brown lines are the models of its parts. They appear when the game is installed.

| Colour | Item |
|---|---|
| Blue | A box of the hull. Shots and walls hit these boxes. |
| Green | A seat. The line shows where the character looks. The green rings are the places where the character gets out. |
| Orange | A hardpoint, which is a place for a part. The line shows where the part looks. |
| Cyan | A dock port, a ramp or a place where boarders break in. |
| Beige | A box of the room inside of a ship, such as a wall or the floor. |
| Pale blue | A window of the room inside. |
| Purple | A wheel. |
| Red | An item with a mistake in one of its fields. |

- Drag an item to move it. Its place snaps to multiples of 5 cm. Hold Alt for exact places.
- Click a box, and drag one of its squares to make it longer, wider or higher. A box that is turned has no squares, and its size can be changed in the form.
- Turn the wheel to see more or less of the vehicle. Drag with the right mouse button to move the view. The button "Fit the view" shows the whole vehicle again.
- The button Mirror adds a copy of an item on the other side of the vehicle. A hardpoint named `gun_left` gets a copy named `gun_right`.
- The button Copy (Ctrl+D) adds a copy at the same place, and Remove (Delete) takes the item away.
- The boxes of the room inside hide much of the other items. The check box "Show the room" above the plans hides them.
- Changing the name of a hardpoint also changes it in the sets of parts of the mod.

The form on the right has every field of the picked item. Without a picked item it has the fields of the whole vehicle. Point at the name of a field to read what the field does. "Set" adds a field that the record does not have, and "×" takes one away. A field that names another record has a list of the records that fit. For a hardpoint these are the parts of the right kind and size.

The line at the bottom says at once what is wrong with the records, in the same words as `kjk mod check`. Click a message to go to the item. When nothing is wrong, the line shows the mass, the speed, the shields and the power of the vehicle with its parts.

Undo (Ctrl+Z) and Redo (Ctrl+Y) work on all files of the mod. Save (Ctrl+S) writes only the files that changed. Comments and the order of the fields stay as they are. When another program changed a file in the meantime, the editor does not write over it and says so.

A mod that uses parts of another mod needs that mod too. Name its folder with `--mod`, which can be there more than once. The editor knows the handling models that come with kjk. It does not know those that a project adds with its own Rust code.

`--headless` runs the editor without a window, and `--cmds` gives it commands, such as `edit pick seats.pilot; edit set seats.pilot.at [2.0, 0.0, 0.3]; edit save; quit`. The commands are `show ID`, `pick PATH`, `set PATH VALUE`, `add hull|wheels|seats|hardpoints|inside.walls|inside.windows`, `copy`, `mirror`, `rename NAME`, `remove`, `create KIND NAME [LIKE]`, `undo`, `redo` and `save`.

## Lighting, Lamps, Sun, and Bakes

- **Built-in vs. mod lights.** For an installed level, Studio displays kjk's built-in placed lights and lamps as read-only entries. Any `[[light]]` or `[[lamp]]` you add is saved in `areas/<module>.toml` and adds on top of the built-in lights. Set `own_lights = true` in the Lighting menu to turn off the level's built-in lights and replace them with your own. New maps have no built-in lights.
- **Lamps.** Unlike KOTOR objects (which rotate around Z only), lamps are visible light-fitting models or room light meshes that rotate on yaw, pitch, and roll. They emit light according to their fitting kind and cast no shadows on themselves.
- **Light kinds and room brightness.** Changing a fitting's light kind writes to `lighting/kinds.toml` and affects all fittings of that kind across your mod. Room brightness targets for lightmap baking are editor-only and stay in `.kjk-studio/bake-levels.toml`.
- **Sun.** Set a custom sun direction, color, strength, and radius in `areas/<module>.toml`, or reset it back to the level's default.
- **Classic vs. Enhanced lighting.** Under Classic lighting, mod lights, mod lamps, and mod bakes stay off so the game matches the original look. Under Enhanced lighting, `kjk` picks a bake in this order: first `--bake <folder>` if passed, then the latest mod in load order with `bakes/<module>/`, then the official lighting download. If no mod provides a bake for a level and a mod adds lights/lamps or sets `own_lights = true`, Enhanced lighting renders that level live.
- **Baking from Studio.** Use **Lighting > Bake lighting** to run a lightmap bake on your current scene. Studio passes your temporary profile via `--profile` and previews the unkept bake via `--bake <folder>` during test play. Choose **Keep bake** to copy the finished bake into `bakes/<module>/` so that your mod includes it.
- **Updating kjk's built-in light data (engine developers).** Engine developers who tune kjk's built-in light kinds, fittings, or bake targets do so in an ordinary Studio project and then run:

```sh
cargo xtask publish-lights <mod-folder>
```

That command updates `data/lights/<game>.toml`, `data/lights/fittings.toml`, `data/lights/levels/<module>.txt`, and `data/lights/bake.toml` directly from the project folder.

## Test Play, Audits, and Trials

Whenever you click **Play**, **Play here**, **Audit**, **Bake**, or **Try**, Studio saves your project, writes a temporary profile atomically to `<kjk>/studio/profiles/`, and starts its sibling `kjk` with `--profile <temp-profile>`. If you have a fresh bake that is not yet saved in `bakes/`, Studio also passes `--bake <folder>`.

Test play uses the mods that you play with. The **Play** menu has a list with these choices:

1. **Active profile (default).** Studio copies the profile that you play the project's game with.
2. **Another profile.** Studio copies the profile that you choose from the list.
3. **Only the game.** Studio uses the game without its `override/` folder and without the Steam Workshop. Choose this when you want to see your mod without any other mod.

Studio then adds your project from its own folder, and it adds the mods that your project needs. When the profile has your project already, the project keeps its place in the load order, and it is there only once. Test play changes none of your profiles.

Studio keeps the choice in `.kjk-studio/project.toml`. An older project with `test_play = "clean"` keeps **Only the game**. A project with `test_play = "with_install_overrides"` uses the game with its `override/` folder and the Steam Workshop.

An audit, a bake and the trial of a script use only the game, the mods that your project needs, and your project. So the other mods that you play with cannot change a bake. When you chose a profile by its name, they use that profile too.

**Manage mods** in the Play menu opens the kjk launcher on the mods of the chosen profile. Studio finds the launcher after you have started the launcher once.

Saves created during test play are stored separately in `<kjk>/studio/test-saves/<mod-id>/` so they never mix with your personal playthrough saves. Test-play saves load with the Fit policy so you can keep reusing a test save even when your mod's schema version or dependencies change.

## The Problems Panel

Click **Problems** in the menu bar to see what is wrong with your project. The panel lists:

- the scripts that do not compile;
- the levels and files that Studio left out when it opened the project;
- objects and settings that Studio cannot save;
- everything that `kjk mod check` finds in the files of the project;
- the issues that the profile of test play has with the project, in the same words as the kjk launcher.

kjk looks at the files and at the profile when you open a project, after each save, and when you choose other mods for test play. You can go on with your work during that time. **Check again** starts a new look after you changed a file in another program.

Click a problem to go to its place. Studio selects the object in the level, or it opens the script at the line. A file that Studio has no editor for opens in a window at the line.

A mistake in a script or in a record does not keep your project closed. Studio then shows the level without the scripts, records, textures and models of the project, and the panel says why. Correct the mistake, save, and open the project again.

## Sharing Your Mod

A mod is finished when it is saved, and its folder is the whole mod. There is nothing to export. The game loads the mod from its folder, and **Open folder** in the File menu shows that folder.

Check the mod before you share it:

```sh
kjk mod check my-adventure
```

Share the folder as a git repository or as a `.zip` file. The other player adds it in the mod manager. [Making a Mod](../making-a-mod.md) describes how you put a mod on GitHub.

A new mod from Studio has a `README.md`, a `CHANGELOG.md`, the settings for git and an empty git repository. Write into the first two what the mod does. `kjk mod init my-adventure` adds these files to a mod that does not have them.

In co-op, every player adds the mod in the mod manager before they play together. The game does not send a mod folder to the players who join.

### Co-op Compatibility

The game compares the mods of the players in co-op:

- **Checked in the co-op handshake:** collision boxes, solid props and panels, navigation links, new map recipes (excluding the sky), Jedi Academy cuts (including the source level digest), solid Jedi Academy prop collision meshes, edited `.git`/`.are` files, templates, conversations, quests, scripts, and rules.
- **Visual-only (not required to match):** placed lights, lamps, sun, light fitting kinds, kept lightmap bakes, non-solid props and panels, ambient effects, and skies. Players with different lighting mods or bakes can still play co-op together.

### Only for kjk

The mods of kjk Studio work in kjk only. Studio makes no mods for the original programs of BioWare and Obsidian, because that needs copies of the games' room models in `.mod` files.

## Working with an AI Agent

An AI app with MCP, the Model Context Protocol, can work in the Studio that you have open. It adds, moves and deletes things, writes conversations and scripts, and looks at pictures of the level. You see each change in the window and can undo it.

1. Set up kjk in your AI app once. For Claude Code, the command is `claude mcp add kjk -- "<kjk>/bin/kjk" mod mcp`. The kjk launcher shows the right command for your computer.
2. Start kjk Studio, and turn on **AI access** at the top right of the window. It is off each time Studio starts, and an AI cannot turn it on.
3. Ask the AI for a change, such as "add a crate beside the door".

One call of an AI is one undo step. The Agent log names the AI that made the change.

The choice for AIs in the kjk launcher applies in kjk Studio too. With **Ask first**, an AI can change the open project, and only you can save, bake, test, start the game, or add a level or a map. With **Off** and with **Pause AI**, an AI can only read the project. It cannot take pictures or move the camera. When an AI wants to open another project or to close Studio, and the project has unsaved changes, Studio asks you first.

**Copy context** copies the current project, the level, the place of the camera and the details of the selected object. You can paste the text into any AI chat.

A program without MCP can write commands into a file. [AI Access in kjk Studio](AGENT.md) describes the tools, that file, the rules and every command. The skill `kjk-studio` in kjk's source code is the short version for an AI.

## Known Limits

- **GUI toolkit version.** kjk Studio currently uses egui 0.36 (via `bevy_egui` 0.43), while `kjk-save-editor` uses egui 0.37. Studio will upgrade to egui 0.37 when `bevy_egui` updates to support it.
- **Rooms come from installed games.** New maps assemble existing KOTOR rooms and cut Jedi Academy rooms. Custom room geometry authored outside the games is not imported yet.
- **No mods for the original KOTOR or TSL programs.** Studio mods play in `kjk` only.
- **Shared area names.** Editing `override/<area>.git` affects every module that uses that area name. Studio warns when you edit a shared area.
- **Props and the navigation mesh.** Solid props block characters and projectiles, but characters do not automatically path around or over them unless you place a matching `block` or `walkable` collision box.
- **Rotation axes.** Only lamps rotate on pitch and roll; other objects, props, panels, and collision boxes rotate around Z (yaw) only.
- **Jump link height.** Jump links are limited to a plain 1.27 m jump without crouch; Force-Jump-only links are not supported yet.
- **Jedi Academy room movers.** Doors and lifts inside cut Jedi Academy rooms stay closed and static when placed in a KOTOR map.

## Benchmarks and Verification Tools

Repository benchmarks under `tools/kjk-studio/` exercise kjk Studio end to end against a local KOTOR install without ever touching the game folder:

- `tools/kjk-studio/tomb-replay/replay.py` — builds the Tomb of Vessk Tarn through the inbox of AI access (17 rooms, quest, items, quiz terminal, scripts, lights), checks facts and quiz trials, and validates/packs the resulting mod folder.
- `tools/kjk-studio/tomb-speedrun/run.py` — builds the tomb and runs a headless `kjk --profile` playthrough from the Valley of the Dark Lords to the final reward.
- `tools/kjk-studio/three-maps/build.py` — creates a four-level adventure (three new map recipes plus Dreshdae) in one mod folder and optionally walks all transitions via `kjk --profile`.
- `tools/kjk-studio/big-level/measure.py` — populates a 17-room map with 1,000 objects, 200 lights, and 50 conversations and checks frame rate, save time, and full scene redraw time (requires a window for frame-rate measurement).
