# Importing Old Editor Projects into kjk Studio

Earlier preview releases of the editor (`kjk-editor` 0.20.0, 0.20.1, and 0.20.2) saved projects in `<kjk>/projects/` and exported loose mods with `kjk-*` files into a game's `override/` folder.

kjk now uses one mod system built on `mod.toml` and profiles. The `kjk` game program no longer reads old `kjk-editor` projects or `override/kjk-*` files. To keep working on or playing those levels, import them into a mod folder with the importer of kjk Studio.

> [!IMPORTANT]
> **Removal policy.** The legacy importer lives in kjk Studio only. It will be removed **two releases after the first release of kjk Studio, or three months after that release, whichever comes later**. Import your old projects and exports before that removal date.

## How to Import

You can run the importer from kjk Studio's project picker or from the command line.

### In kjk Studio

1. Start `kjk-studio`.
2. In the project picker, click **Import old project**.
3. Choose the folder of an old project, which has a `project.toml`, or the `override` folder that has the old `kjk-mod-*.toml`.

kjk Studio makes the new mod in My mods, in the folder `<kjk>/studio/projects/<name of the old folder>/`. The mod then appears under **Recent projects**.

### From the Command Line

```sh
kjk-studio import <old-folder>
```

`<old-folder>` is the folder of an old `kjk-editor` 0.20.x project, or the `override` folder with the old `kjk-*` files.

## What the Importer Converts

### 1. Old `kjk-editor` 0.20.x Project Folders

The importer reads the old project layout and writes a valid `engine_api = "0.4"` mod folder:

| Old file | Imported location in the mod folder |
|---|---|
| `project.toml` | `mod.toml` (`engine_api = "0.4"`, computed `[capabilities]`) and `.kjk-studio/project.toml` |
| `<area>.git`, `<area>.are`, templates (`.ut*`), `.dlg`, `.nss` | `override/` (compiled `.ncs` files are not needed because `kjk` compiles `.nss` on load) |
| `kjk-area.toml`, `kjk-area-<area>.toml` | `areas/<module>.toml` |
| `kjk-map.toml`, `kjk-map-<area>.toml` | `maps/<module>.toml` |
| `kjk-lighting.toml` | `lighting/kinds.toml` (changed fitting kinds) and `.kjk-studio/bake-levels.toml` (room brightness targets) |
| `global.jrl` | `records/quests.rec.toml` (only the project's quests, not a copy of the whole game journal) |

The importer does not take over lightmap bakes and Jedi Academy cuts. Bake the lighting again in kjk Studio, and cut the Jedi Academy rooms again.

### 2. Old `override/kjk-*` Exports

When you choose an `override` folder that has a `kjk-mod-<name>.toml`, the importer reads these files:

- `kjk-mod-<name>.toml` (manifest and file list);
- `kjk-area-<area>.toml` (area additions);
- `kjk-lighting-<name>.toml` (light kinds);
- `kjk-journal-<name>.jrl` (quests);
- the exported templates, conversations, scripts, `.git`/`.are` files, and `modules/<map>.mod` listed by the old manifest.

It does not read the folders `kjk-bake` and `kjk-ja`.

The importer never changes or deletes files inside your game folder. The command `kjk-studio import` prints the list of the old files that you can delete after you have checked the imported mod. The window of kjk Studio does not show this list.

## Important Details After Importing

- **Automatic names for links, lights, and lamps.** Old area files had unnamed `[[link]]`, `[[light]]`, and `[[lamp]]` entries. The importer assigns each one a deterministic name (`<mod-id>.link-1`, `<mod-id>.light-1`, `<mod-id>.lamp-1`, and so on) so entry-by-entry merging across mods works cleanly.
- **Old exported maps without a recipe.** An old `override/kjk-*` export of a new map included only a compiled `modules/<map>.mod` file and had no map recipe (`maps/<module>.toml`). The importer keeps `modules/<map>.mod` in the new mod folder so the level still plays locally, and sets `redistributable = false` in `mod.toml`. Because `modules/<map>.mod` contains copied game room files, that mod cannot be marked redistributable. If you still have the original 0.20.x project folder (with `kjk-map.toml`), import the project folder instead so Studio creates a clean `maps/<module>.toml` recipe.

## Verifying and Cleaning Up

After importing:

1. Validate the new mod folder:
   ```sh
   kjk mod check <imported-mod-folder>
   ```
2. Open it in kjk Studio or mount it in a profile and test it:
   ```sh
   kjk --profile <profile.toml> play --stage <module>
   ```
3. If you imported from a game install's `override/` folder, delete the old files that `kjk-studio import` listed, so that your game folder stays clean.
4. The importer adds a `README.md`, a `CHANGELOG.md`, the settings for git and an empty git repository to the new folder. Write into the first two what the mod does.
5. To share the mod, share its folder as a git repository or as a `.zip` file. Other players add it in the mod manager. [Making a Mod](../making-a-mod.md) describes how you put a mod on GitHub.
