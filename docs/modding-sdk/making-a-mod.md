# Making a Mod

This page describes the commands that take a new mod from the first file to a package for other players. `skills/kjk-mods/SKILL.md` describes the same work for an AI, with a lightsaber as the example.

## A new mod

```sh
kjk mod new kylo-saber --template saber --game k1 --name "Kylo Ren's Lightsaber"
```

`kjk mod new` makes a small mod that works at once. Every template also writes a `README.md`, which says what each file does and what to change first.

| Template | The new mod | Games |
| --- | --- | --- |
| `item` | A sword with a model, an icon and bonuses. A player finds it in a footlocker or a shop. | KOTOR, KOTOR II |
| `saber` | A lightsaber with a hilt of its own. Comments show how to make it a crossguard or a double-bladed lightsaber. A player finds it in the same places. | KOTOR, KOTOR II |
| `armor` | A robe with pictures of its own. A player finds it in the same places. | KOTOR, KOTOR II |
| `look` | New paint for one of the game's characters. | KOTOR, KOTOR II |
| `texture` | A picture that replaces one of the game's pictures. | KOTOR, KOTOR II |
| `rules` | Two numbers of the rules, the running speed and the time in which the Force comes back. | KOTOR, KOTOR II, Jedi Academy |
| `records` | A Force power with a name, a description and an effect. | KOTOR, KOTOR II |
| `conversation` | A character who talks to the player, with two scripts. | KOTOR, KOTOR II |
| `quest` | A quest in the journal with a character, a conversation and four scripts. | KOTOR, KOTOR II |
| `area` | A change to one area of the game. | KOTOR, KOTOR II |
| `code` | A WebAssembly module in Rust. | KOTOR, KOTOR II |
| `music` | A piece of music that replaces one of the game's. | KOTOR, KOTOR II |
| `ui` | Other colours for the menus. | KOTOR, KOTOR II |

The older templates `tier1-rules`, `tier1-records`, `tier1-hybrid` and `studio` work as before.

### Where the mod goes

A bare name, such as `kylo-saber`, makes the mod in My mods. That is the folder `<kjk>/studio/projects/`. A name with a folder in it, such as `./kylo-saber`, makes the mod in that folder.

kjk adds a new mod in My mods to the active profile of its game, at the end of the load order, and turns it on. This is one change in the history. `kjk mod undo` takes the mod out of the profile again and leaves its folder alone. Pass `--no-add` to leave the profile alone.

The profile uses the folder in My mods itself. kjk makes no copy of it, so the game sees each change to a file the next time it starts.

### What `mod.toml` says

`authors` names the player or the AI that made the mod. `redistributable = false` says that nobody else may pass the mod on. Change it to `true` when everything in the mod is your own work, or when its makers allow it.

### Names

The game's names of files have at most 16 characters. The names in a new mod start with a short form of the mod's ID, so that two mods do not use the same name by accident. A new item with a model gets a model number that neither the game nor another mod in the profile or in My mods uses. [Models and Pictures](models-and-pictures.md) describes these numbers.

## Checking the mod

```sh
kjk mod check kylo-saber
```

`kjk mod check` reads every file of the mod. When the game is on the computer, the check also opens the game with only this mod and looks at what the game makes of it. Each message names the file, and the line when the file is a text file. An error means that the game cannot load the mod. A warning means that the mod loads but that something in it does not work. `--strict` makes the check fail when there is a warning.

The check finds these mistakes in the content of a mod:

- A `.kjkmdl.toml` file names a mesh or an animation that its `.glb` does not have.
- A lightsaber's hilt has no blade.
- A model uses a texture that neither the mod nor the game has.
- An item for a character's hand uses a model that neither the mod nor the game has.
- An item has no icon.
- Clothes have no picture for one of the bodies that a player can choose.
- An item's `BaseItem` is no row of `baseitems.2da`.
- The game cannot play a sound or a piece of music.
- A model has a number that the game or another mod already uses. The message names a number that is free.
- A record names a script, a conversation, an item, a character or another object that neither the mod nor the game has.
- A line of a conversation writes a journal entry that no quest has.

The check compares names with the game's own files and the mod's files only. It does not look into the player's Override folder, because other players do not have those files. A mod that names other mods in `[requires]` is not checked in this way, and the answer says so.

## Pictures of the mod

```sh
kjk mod preview kylo-saber
```

`kjk mod preview` draws the mod's items, characters, placeables, models and textures on a grey background. It opens no window. The answer lists the pictures. It also says how large each model is, where each blade starts, where it points and how long it is. For each texture it says whether the texture is from the mod or from the game, or whether no file has it.

- A lightsaber has lit blades. One more picture shows the whole lightsaber, because the other pictures show only the hilt and the start of the blades.
- Clothes and headgear are on a character.
- An item also has its picture in the inventory.
- A texture is on the character or the model that uses it. A texture that no model uses is a flat picture.

A preview shows at most eight things and names the others. Name one thing to see only that one. It can be a thing of the mod or of the game, for example the game's own lightsaber:

```sh
kjk mod preview kylo-saber w_lghtsbr_001
```

| Option | What it does |
| --- | --- |
| `--turn 8` | Takes 8 pictures of each thing, from as many sides. The number can be from 1 to 16, and it is 4 without this option. |
| `--out <folder>` | Writes the pictures to this folder. Without this option they go to a folder of the mod manager. kjk keeps the pictures of the last 20 runs there and removes older ones by itself. |
| `--stock <texture>` | Writes one of the game's own textures as a flat picture, as it is without the mod. Use it as the base of a new texture. The answer also has the settings from the texture's `.txi` file. |
| `--in-profile` | Uses the other mods of the active profile too. A mod that needs other mods needs this option. |
| `--json` | Prints the answer as one JSON object. |

The pictures are made in a second process with its own settings and saves. A file that crashes the game ends as an error message, and the player's settings and saves stay as they are.

## Trying the mod in the game

```sh
kjk mod try kylo-saber
```

`kjk mod try` starts the game with only this mod, plays for a few seconds and takes pictures. It opens no window and makes no sound. The game uses its own settings and saves for this, so the player's saves stay as they are. The game ends by itself. When it hangs, kjk stops it after three minutes.

Without an option kjk tries the first of these things that the mod adds:

1. An item. A character in a test area holds or wears it. With a weapon, the character also fights an enemy, and a lightsaber is lit. The last picture is the equipment screen with the item's name and description.
2. A Force power. A Jedi in the test area casts it at an enemy.
3. A character with a conversation. The player talks to this character.
4. A change to an area. The pictures show the place where the player comes into the area, and each new thing from three sides.
5. Files for the menus or the music. The pictures show the main menu and five other screens.

Any other mod is tried in a fight in the test area. When the mod has more to try, the answer lists the options for it.

| Option | What it does |
| --- | --- |
| `--give <item>` | Gives the item with this template to the player, who holds or wears it. `<item>=3` gives three. Use the option again for more items, which the player has in the inventory. |
| `--power <label>` | Casts the Force power with this label in `spells.2da`. |
| `--talk <tag>` | Talks to the character with this tag. |
| `--picks 1,2` | Says which reply the player chooses each time, counted from 1. Without this option the player takes the first reply. |
| `--quest <tag>=<entry>` | Starts with the quest at this journal entry. |
| `--script <script>` | Runs this script and prints each function that it calls. `--on <tag>` runs it for that object. Without `--on` it runs for the player. |
| `--module <module>` | Uses this module of the game for the conversation, the script or the pictures of an area. |
| `--in-profile` | Uses the other mods of the active profile too. A mod that needs other mods needs this option. |
| `--out <folder>` | Writes the pictures to this folder. Without this option they go to a folder of the mod manager, which keeps the last 20 runs. |
| `--window` | Opens the game in a window, so that a person can play. The command ends when the game is closed. |
| `--json` | Prints the answer as one JSON object. |

The answer has these parts:

- `tried` says in a sentence what the trial showed.
- `pictures` lists the pictures, and `shown` says what each one shows.
- `said` has the lines of a conversation with their replies, the journal entries, and the functions that the scripts called.
- `issues` has what `kjk mod check` finds in the mod.
- `log` has the warnings and errors of the game. Those with `names_mod` name a file or a record of the mod, and they come first. `log_files` lists the whole logs.
- `failure` says why the game did not end as it should. The exit code is 2 then, and it is 0 otherwise. kjk does not start the game when the mod has an error, and `failure` says so.

A fight uses Jedi Academy's rules when that game is installed, and otherwise KOTOR's own rules. Without Jedi Academy the pictures cannot show how a character casts a Force power.

### Scripts and conversations

```sh
kjk mod try my-quest --talk my_quest --picks 1
kjk mod try my-quest --script my_quest_pay --on my_quest
```

The first command runs the conversation twice. The first time it prints each line, each offered reply, each journal entry and what the conversation's scripts called. The second time it takes pictures of the same conversation in the game. The second command runs one script and takes no pictures.
