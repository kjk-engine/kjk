# Importing KOTOR and KOTOR 2 saves into kjk

Plan of 2026-12-13, against `origin/main` at `11f866516`. A Gemini 4 Neon review of the first draft (`docs/vanilla-save-import-plan-review.md`) found 7 blockers and 8 should-fix problems. This version includes every finding that held up when checked. The section "Changes after the review" at the end lists them.

Phase 0 then checked the plan against 534 real saves, the K1 decompilation and the mods' files, on the same day. It answered the open questions and corrected the plan where the plan was wrong. Its format reference is `docs/VANILLA-SAVES.md`. The section "Changes after the review" lists its corrections too.

## Goal

A player who has played KOTOR or KOTOR 2 in the original game finds kjk and wants to go on from where they are. They open kjk's save editor and choose "Import a KOTOR save…". The editor finds the original game's saves by itself and lists them with their names, areas, character names and screenshots. The player picks one. The editor then shows a report of what comes over exactly, what comes over approximately, and what does not come over. The player confirms, and the editor writes a normal kjk save in the current kjk formats. The player then loads that save in kjk like any other.

The original save is never changed. The import only reads it.

The import must be safe for any file. A damaged, truncated, compressed, modded or hand-edited save must never crash the editor and must never produce a kjk save that fails to load. When the import cannot bring something over, it says so in plain words.

## What a vanilla save contains

These facts first came from decoding the real saves on the owner's machine, and from the open-source tools that read and write vanilla saves: KotOR.js, sotor and the KotOR Save Editor (KSE). Phase 0 checked them against 534 real saves and the K1 decompilation. `docs/VANILLA-SAVES.md` describes every file and field in full, with the evidence for each fact. TSL was not checked in a decompilation.

Some sources are wrong and must not be followed. The OpenKotOR wiki's page on saves lists global variable fields that no real save has. reone cannot load vanilla saves at all, because it writes its own format.

A vanilla save is a folder such as `000002 - Game1`. It has these files:

| File | What it is |
|---|---|
| `savenfo.res` | A GFF file of type `NFO`. It has the save's name, the last module, the area's name, the time played, the party's portraits, whether cheats were used, and the gameplay and story hints. TSL adds the player's name, a save number and a timestamp. |
| `GLOBALVARS.res` | A GFF file of type `GVT`. It has every global variable's name and value. |
| `PARTYTABLE.res` | A GFF file of type `PT`. It has the gold, the party's XP pool, the party members, the leader, the available companions, TSL's influence, the galaxy map, the journal, the pazaak cards and more. |
| `SAVEGAME.sav` | An ERF archive. Real saves use the signature `MOD V1.0`. Other tools also accept `SAV V1.0`, so the reader accepts both. |
| `Screen.tga` | The screenshot, an uncompressed 256 × 256 picture. Autosaves of both games have none and name a loading screen instead. |
| `pifo.ifo` | Only in autosaves. It has the player character while the party is between two modules. |

`SAVEGAME.sav` contains these resources:

| Resource | What it is |
|---|---|
| `<module>.sav` | One inner archive for each module whose state the game keeps. It contains the module's `Module.ifo`, the area's `.git` (every object in the area as it is now, the area's own local variables, and its `AreaProperties`) and the area's `.are`. A save keeps up to 41 modules in K1 and up to 52 in TSL. When the party enters certain modules, the game drops a whole group of kept modules, as `modulesave.2da` says. For example, entering `201tel` drops every Peragus module. |
| `availnpcN.utc` | The full creature of companion number N. K1 has 9 numbers and TSL has 12. A file can be left over from a companion who is no longer available, so only numbers marked available in the party table count. |
| `availpupN.utc` | TSL only. A companion's puppet, such as Bao-Dur's Remote. |
| `inventory.res` | The party's shared inventory. |
| `repute.fac` | The reputation table between factions. |
| `pc.utc` | The real player character while a companion is in control (`PT_CONTROLLED_NPC` is 0 or more). At any other time it is a leftover from the last switch. TSL writes it in every save. K1 writes it first when control moves to a companion, and it then stays in every later save. |

Seven facts shape the whole design.

1. The current player is stored inside the current module's `Module.ifo`, in its `Mod_PlayerList`, or in `pifo.ifo` for an autosave. Every module archive has a `Mod_PlayerList` with whoever was the player when the party left that module. In TSL, the archives of `203tel` and `209tel` can have B-4D4 there, from the section where the player controls that droid.
2. Hit points are stored relative to a base. A creature's current hit points are `MaxHitPoints + CurrentHitPoints - HitPoints`. This rule is right for every creature, Wookiees and beasts included. KotOR.js uses another rule for subraces 1 and 2, and that rule is wrong (see question 3). A K1 player at the very start of the game can have `HitPoints` 0, `CurrentHitPoints` 0 and the full maximum, which is full health. Reading `CurrentHitPoints` alone would import that player dead.
3. Saved items have no template name. An item is stored as a full instance with its tag, base item type, name, properties, stack size, charges, upgrades and flags. Equipped items record their slot as the GFF struct id, which is the slot's bit (2 for body armour, 16 for the right hand, 262144 for TSL's second right-hand weapon).
4. Saved area objects also have no template name. A creature, door, placeable or trigger is stored with its tag, position and full current state. A door the player bashed open stays in the list with `CurrentHP` at 0 or less.
5. Global booleans are packed eight to a byte, with the first name in the highest bit. The buffer always has `count / 8 + 1` bytes, so it can be one byte longer than the booleans need. Global numbers are one signed byte each, so a stored 254 is -2. Global locations are 24 bytes each, with room for 100. Each is a position followed by a facing direction vector, not an angle. The names are in the order of the game's hash table, not of `globalcat.2da`, so each value belongs to the name at the same position in the save's own catalog.
6. `Module.ifo` keeps an `EventQueue` of pending events. Most of them are delayed script commands, each with a frozen script stack and program counter. They are common: 54 of the 534 saves in phase 0's census have one in the current module, and many more have one in a module the party has left. Creatures also keep queued actions. kjk cannot resume another engine's script stack.
7. The game writes every global from its `globalcat.2da` into the save. The list of global names therefore shows which mods that add globals were installed. A save that lists `299TEL_HK51_Core` was made with TSLRCM. A save that lists `801DRO_FIRST_ENTER` was made with the M4-78 Enhancement Project. A save that lists `K1R_SMRE_LOC` was made with K1 Restoration. The section "Mods" lists each mod's globals.

## How the import works

The import goes through kjk's story format and not straight into kjk's world format.

kjk already has a story format (`crates/saves/src/story.rs`). A story records the player's progress only by the games' own names: global names, quest tags, item templates, companion numbers and the placements of each module in GIT order. It never records a kjk object id. kjk writes a story beside every save, and `Story::restore` (`crates/saves/src/story/restore.rs`) rebuilds a whole world from a story in the story's module. The game already uses this when a save from an older kjk cannot be loaded exactly.

A vanilla save describes progress by the same game names. So the import has three steps.

1. **Read.** The vanilla save is decoded into typed data, with no kjk meaning yet.
2. **Translate.** The typed data and the kjk install's game files are turned into a `Story` and an import report. This step resolves every item to a template, every companion to a creature template, and every saved area object to a placement of its module.
3. **Build.** The editor plans the story's module, runs `Story::restore`, checks the result, and writes a normal kjk save with its world, its meta, its story and its screenshot.

This approach has four advantages.

- The restore is already written and tested by kjk's own save migrations.
- The written save has a story, so later kjk versions can restore it even when the world format changes. This is what "a save that works for the latest version" needs.
- Everything kjk cannot express goes into the report at one place, the translation step.
- The story gains facts that kjk's own migrations lose today, so they get better too.

A direct translation into kjk's world format was considered and rejected. It would duplicate the restore, it would break with every world format change, and it would need kjk object ids that a vanilla save does not have.

## Where the parts live

| Part | Place | Depends on |
|---|---|---|
| The vanilla save reader | `crates/fmt_odyssey/src/save.rs` (new) | `erf`, `gff` |
| The translator, the report, and the index of the install's item and creature templates | `crates/save_import` (new crate, no Bevy, no egui) | `fmt_odyssey`, `saves`, `sim`, `session`, `vfs`, `edit` |
| Planning a module by name | `edit::plan_module(discovery, game, module, seats)` (new public function over today's `pub(crate) fn planned`) | `edit` |
| Listing a visited module's placements in kjk's order, without collision | a new public function in `edit`, beside `plan_module` (see question 8) | `edit` |
| The story additions | `crates/saves/src/story.rs` and `story/restore.rs` | `sim` |
| Restoring facts in modules the party has left | `sim::reconcile` and `sim::install` | `sim` |
| The window | `crates/save_editor/src/ui/import.rs` (new) | `save_import` |
| The command line | `kjk-save-editor --import` | `save_import` |

The reader knows nothing of kjk. It decodes the five files and the archives into typed structs, and it keeps the raw GFF trees of the creatures, items and areas for the translator.

The template index belongs in `save_import`, not in `session`. `session` does not depend on `vfs`, and the game's `ItemSearch` (`crates/game/src/lifecycle.rs`) only finds templates by name, while the import also needs to find them by tag.

The owner decided on 2026-12-13 that the import is only in the save editor for now, so the command line is the save editor's too. The save editor is a window program on Windows (`windows_subsystem = "windows"`), so it has no console there. With `--import` or `--help`, it attaches to the console of the program that started it (`AttachConsole(ATTACH_PARENT_PROCESS)`) before it prints. Phase 4 checks that it prints on Windows.

## Translation, part by part

### Which game

The translator decides between K1 and TSL from several signs together. TSL's party table has `PT_ITEM_CHEMICAL` and `PT_INFLUENCE`, which is also how sotor decides. TSL's `savenfo.res` has `PCNAME`, `TIMESTAMP` and `STORYHINT0` to `STORYHINT9`, while K1's has one `STORYHINT`. Each game's module names differ (`end_m01aa` and `danm13` in K1, `101per` and `233tel` in TSL). The last module must exist in the chosen game's kjk install. If the signs disagree, the import is refused with the reason.

### Globals

| Vanilla | kjk story |
|---|---|
| `CatBoolean` and `ValBoolean`, the first name in the highest bit of the first byte, in a buffer of `count / 8 + 1` bytes | `globals.booleans` |
| `CatNumber` and `ValNumber`, one signed byte each | `globals.numbers` |
| `CatLocation` and `ValLocation`, 24 bytes each: x, y and z, then a direction vector | `globals.places`, as metres and the facing `atan2(y, x)` in degrees |
| `CatString` and `ValString` | `globals.strings` |

The game writes the names in the order of its hash table, not in the order of `globalcat.2da`. The reader therefore pairs each value with the name at the same position in the save's own catalog. The translator then takes the values by name, never by position, because the positions differ between installs and mods. The reader checks every count against the data's length. It accepts a boolean buffer that is longer than the count needs. A global the install's `globalcat.2da` does not declare is left out of the story, because kjk's scripts ignore undeclared globals (`declared` in `sim::script::engine`). The report lists these globals by name and names the mod that probably added them (see "Mods").

### The save's information file

| Vanilla | kjk |
|---|---|
| `SAVEGAMENAME`, `AREANAME`, `LASTMODULE` | `meta.json`'s `name` (with " (from KOTOR)" added for a KOTOR save, and " (from KOTOR 2)" for a KOTOR 2 save), `area` and `module` |
| `TIMEPLAYED` or `PT_PLAYEDSECONDS` | `meta.json`'s `played` |
| `CHEATUSED` and `PT_CHEAT_USED` | `meta.json`'s `cheats`, true when `CHEATUSED` is 1 or `PT_CHEAT_USED` is not 0. TSL after Aspyr's update writes `CHEATUSED` 2 in saves made without cheats, so 2 does not count (see question 5). The `imported` record keeps both raw values. |
| `PORTRAIT0` to `PORTRAIT2` | `meta.json`'s `party` |
| `GAMEPLAYHINT`, `STORYHINT` or `STORYHINT0` to `STORYHINT9` | `hints` |
| `Screen.tga` | the save's screenshot, through `saves::write_shot` |

### The party table

| Vanilla | kjk |
|---|---|
| `PT_GOLD` | `gold` |
| `PT_ITEM_COMPONEN`, `PT_ITEM_CHEMICAL` (TSL) | `components`, `chemicals` |
| The player's own `Experience` | the party's XP (see question 1). `PT_XP_POOL` is kept in the `imported` record only. |
| `PT_MEMBERS` with `PT_MEMBER_ID` | each companion's `member` |
| `PT_MEMBERS` with `PT_IS_LEADER` | `leader` (kjk's `Party::leader`). On the Endar Spire, Trask leads this way while `PT_CONTROLLED_NPC` is -1. |
| `PT_CONTROLLED_NPC` (-1 means none) | `switched` (a story addition, kjk's `Party::switched`) |
| `PT_AVAIL_NPCS` with `PT_NPC_AVAIL` | which companions the story lists |
| `PT_AVAIL_NPCS` with `PT_NPC_SELECT` | `unselectable` (a story addition, kjk's `Party::unselectable`) |
| `PT_INFLUENCE` (TSL; -1 means none) | each companion's `influence` |
| `PT_AISTATE` | `party_ai` |
| `PT_SOLOMODE` | `solo` (a story addition, kjk's `Party::solo`) |
| `PT_DISABLEMAP`, `PT_DISABLEREGEN` (TSL, in the last struct of `PT_COST_MULT_LIS`) | `no_map`, `no_regen` (story additions, kjk's `Party` has both) |
| `PT_TUT_WND_SHOWN` (6 bytes in K1, 33 in TSL) | `tutorials` (a story addition), filled with zeros up to kjk's 33 bytes |
| `PT_PUPPETS`, `PT_AVAIL_PUPS` and `availpupN.utc` (TSL) | `puppets` (a story addition, kjk's `Party::puppets`) |
| `GlxyMap` | `galaxy`. `GlxyMapPlntMsk` has the available planets in bits 0 to 15 and the selectable planets in bits 16 to 31 (KotOR.js, `Planetary.ts`). `GlxyMapSelPnt` is the selected planet, -1 for none. |
| `JNL_Entries` (`JNL_PlotID`, `JNL_State`, `JNL_Date`, `JNL_Time`) | `journal`, sorted by date and time so the latest update is last |
| `PT_PAZAAKCARDS` (a count for each card, the starting cards included) | pazaak card items in the party's inventory, because kjk keeps the player's cards as items (`session::pazaak`). Each count is lowered by the count of the same card in row 0 of `pazaakdecks.2da`, because kjk adds that row by itself (`Decks::owned`), and never below 0. The last entry of the list is the cheat flag, not a card. |
| `PT_PAZSIDELIST` | not brought over. kjk keeps no side deck between matches (see question 7). |
| `PT_FOLLOWSTATE`, `PT_LAST_GUI_PNL`, `PT_COST_MULT_LIS`, `FORFEITVIOL`, `FORFEITCONDS` | brought over where kjk has the same fact, else reported |
| `PT_FB_MSG_LIST`, `PT_DLG_MSG_LIST`, `PT_COM_MSG_LIST` | not brought over (message logs) |

GFF labels are at most 16 characters, so several names are cut short in the files: `PT_ITEM_COMPONEN`, `PT_CONTROLLED_NP` and `PT_COST_MULT_LIS`. The reader looks them up by the short names.

TSL writes several single values into the last struct of a list instead of the root. `PT_DISABLEMAP`, `PT_DISABLEREGEN` and a group of status fields are in the last struct of `PT_COST_MULT_LIS`. `FORFEITVIOL` and `FORFEITCONDS` are in the last struct of `PT_PAZSIDELIST`. The reader looks for them there.

### Characters

The player character comes from these places, in this order.

1. When `PT_CONTROLLED_NPC` is 0 or more, a companion is in control. The real player character is in `pc.utc`, and `Mod_PlayerList` has the controlled companion's live body.
2. Otherwise, for an autosave, the player is in `pifo.ifo`.
3. Otherwise, the player is the entry of the current module's `Mod_PlayerList` with `Mod_IsPrimaryPlr` set.

`pc.utc` is never used in the other cases, because it is a leftover from the last switch. The K1 code confirms this order. It writes `pc.utc` only when control moves to a companion and reads it only when control moves back. A normal load takes the player from the current module's `Mod_PlayerList`. While a companion is in control, the game places no other party member in the world on a load. Each available companion comes from its `availnpcN.utc`. A file for a companion who is not available is ignored.

| Vanilla creature field | kjk story character |
|---|---|
| `FirstName` and `LastName` (or `PT_PCNAME`) | `name` |
| `Gender`, `Appearance_Type`, `PortraitId` | `gender`, `appearance`, `portrait` |
| `ClassList` (class and level), in the order of `LvlStatList` | `classes` and `level` |
| `Str`, `Dex`, `Con`, `Int`, `Wis`, `Cha` | `abilities`, in kjk's order |
| `SkillList` (8 ranks) | `skills` |
| `SkillPoints` | `unspent` (a story addition, kjk's `State::unspent`) |
| `FeatList` | `feats` |
| `KnownList0` of every class | `powers` |
| `MaxHitPoints`, and the current hit points by the formula above | `max_hp`, and `hp` in hundredths |
| `MaxForcePoints`, `CurrentForce`, `ForcePoints`, `BonusForcePoints` (TSL) | `max_fp` and `fp` (see below) |
| `GoodEvil` | `alignment` |
| `BaseCNPCAlignmen` (TSL) | `base` |
| `Experience` | `xp` for the player character. A companion's `xp` is the party's XP in kjk (see question 1). |
| `AIState` | `ai_style` |
| `SWVarTable` | `locals` (a story addition). Player characters and companions often have local variables set. |
| `Equip_ItemList`, `ItemList` | `items` under `player0` or `npc<number>` |

Force points follow the hit points' rule, with one guard. A creature with `MaxForcePoints` 0 has 0 Force points, whatever its other fields say. Such creatures have stray values in `CurrentForce`, up to several thousand. The import takes the saved `MaxForcePoints` as the maximum and does not add TSL's `BonusForcePoints` to it (see question 2).

Values outside kjk's ranges are clamped and reported.

The companion's creature template is not in the save. The translator finds it by the creature's tag, conversation and appearance among the install's creature templates. It prefers the `p_*` templates and the templates of the modules the save has visited. On the Endar Spire, companion number 0 is Trask (tag `end_trask`), not Bastila. A companion's template can exist only inside one module's archives. `Story::restore` looks templates up in the current module only today, so it gains a lookup over the whole install that fills `Npc::template_data`, as `sim::install` already does for such companions. A companion whose template cannot be found is reported and stays out of the party.

Effects on a creature come in three kinds. An effect whose creator is one of the creature's own items comes back by itself when the item is equipped again. An effect the creature puts on itself with subtype 4 is innate, and kjk makes its own. Any other effect, such as a Force power still running, is not brought over, and the report counts how many were dropped.

### Items

Every item needs a template name, and the save does not record one. The translator resolves each item in this order.

1. The install has a template whose name equals the item's tag, and its base item type is the same. This covers nearly every item, because KOTOR's item tags are their template names.
2. Otherwise the translator looks for templates whose `Tag` field equals the item's tag, and keeps those with the same base item type.
3. When more than one template is left, it compares the name's string reference, the property list and the cost.
4. A template found only in one module's own archives is named the way kjk names a module's own items (`fmt_odyssey::own_template`), and its facts go into the restore's `state.known`.

The index covers the install's override folder, its `templates.bif`, every module's archives and every mounted mod. It is built once for each import.

An item that cannot be resolved is reported by its name and tag. A plot item that cannot be resolved is reported as a warning, because a quest may need it. The translator never invents an item.

| Vanilla item field | kjk story item |
|---|---|
| struct id in `Equip_ItemList` (the slot's bit) | `slot` |
| `StackSize`, `Charges` | `stack`, `charges` |
| `Plot`, `Dropable`, `Identified`, `NonEquippable` | `plot`, `droppable`, `identified`, `non_equippable` |
| `Upgrades` (K1, a bit for each fitted upgrade) | `upgrades` |
| `UpgradeSlot0` to `UpgradeSlot5` (TSL, a row of `upgrade.2da`, -1 for none) | `fitted`, one entry for each of the item's upgrade slots in order (`ItemFacts::slot_kinds`), through `upgrade.2da`'s `template` column, with an empty name for an empty slot. A lightsaber's colour slot is skipped as `session::items` skips it, and its crystal picks the lightsaber's template through `upcrystals.2da`. |

### Reputation

`repute.fac` lists how each faction regards each other faction. kjk's story records only the changes against the game's `repute.2da`. The translator writes each cell where the saved value differs from the table's, as the saved value minus the table's. A pair the save does not list is unchanged. K1 saves list 405 to 407 of the 441 pairs. A faction the install does not have is reported.

### Modules the player has visited

Each inner `<module>.sav` becomes an entry in the story's `visited` with `spawns_ran` set. The hard part is to name each saved object as a placement of the module, because the save has no template names and no placement numbers.

The translator reads the module's placements from the kjk install, in kjk's own GIT order. It then matches the saved objects to them, kind by kind, for creatures, doors, placeables, triggers and encounters.

- An object matches a placement only if both have the same kind and the same tag, ignoring case.
- Doors, placeables and triggers do not move, so a match also needs the same position within 0.05 metres. When two placements tie, the bearing and the appearance decide.
- Creatures can move. A creature matches a placement only if its appearance and conversation are the same as the placement's template. Among those, the translator pairs saved creatures and placements so that the total distance is the smallest, with no pair further apart than 20 metres. Without that limit, a creature a script spawned could be paired with a dead placement of the same tag across the area.
- Body bags (`IsBodyBag`) and dropped item piles (`GroundPile`) are not placements. They are created during play.

The result of the matching is used like this.

| Result | Story fact |
|---|---|
| A creature placement with no saved creature, or whose creature has 0 hit points or fewer | `destroyed` |
| A door or placeable placement with no saved object, or whose object has `CurrentHP` at 0 or less | `destroyed` |
| A trigger placement with no saved trigger | `destroyed` |
| A door's `OpenState` and `Locked`, or a placeable's `Open` and `Locked`, that differ from the placement | `doors` |
| A matched object's local variables (`SWVarTable`) | `locals`. Triggers matter here, because one-time scenes and ambushes record that they ran in their own locals. |
| A placeable's inventory (`ItemList`) | `contents` (a story addition) |
| An encounter's `Active`, `Exhausted` and spawn count | `encounters` (a story addition, kjk's `State::encounters`) |
| A saved creature or placeable that matches no placement | `spawned` (a story addition) |
| The module's own local variables, from `Module.ifo`'s `SWVarTable` | `module_locals` (a story addition) |
| The area's own local variables, from the `.git` root's `SWVarTable` | `area_locals` (a story addition) |
| `Unescapable` and TSL's `DisableTransit` in the `.git`'s `AreaProperties` | `unescapable` and `transit`. The `.git` has the current value, and it wins over the `.are`'s (see question 6). When the `.git` has no `AreaProperties`, the `.are`'s value counts. |

Local booleans come from `SWVarTable`'s `BitArray`, a list of 32-bit words. Boolean number `i` is bit `i % 32` of word `i / 32`, counted from the lowest bit. This is the order of the K1 code and of kjk's own `local_boolean_read`. K1 keeps 3 words (96 booleans) for each object, and TSL keeps 5 (160 booleans). Local numbers come from `ByteArray`, one byte each: 8 in K1 and 32 in TSL. Scripts read a local number from 0 to 255, as kjk already does.

The translator scores each module's matching. The score is the fraction of the saved doors and placeables that match a placement, leaving out body bags and item piles. Objects the player destroyed are not in that count, so they never lower the score. When the score is under 90%, the module's data probably differs from the data the save was made with. The translator then keeps only the facts of exact matches, marks no placement as destroyed, and reports that the module will be partly reset. Resetting a module only brings back enemies. Marking a quest character as destroyed by mistake could break a quest, which is worse.

### Modules the party has left, in kjk

The restore writes each visited module except the current one as a stash entry, which `sim::reconcile` matches with the module's placements on the next arrival. Today that path drops part of what the story says. `Restore::left_objects` skips every local variable of a creature (it counts them as lost), it can make no creature that a script spawned, and it has no way to fill a container. A late save can have a hundred or more creatures with local variables in the modules the party has left. All of them would forget, for example, that the player has talked to them.

So the stash entry gains what the next arrival needs, and `sim::reconcile` applies it when the module's level is loaded:

- the local variables of each creature placement, applied to the creature when the arrival places it,
- the creatures and placeables to spawn, by template, position, facing, hit points, local variables and items, made by `sim::install` with the module's level as it makes any placement,
- each container's contents, which replace the stock the container was placed with.

The order inside `left_objects` changes too. Doors and placeables get their open and lock state before contents and locals look up the same object, because `Left::object` does nothing for an object it has already made. The restore also puts the facts of every module-only item in `contents` and `spawned` into `state.known`, as it already does for the story's `items`.

### The current module

The current module is the save's `LASTMODULE`. Its saved state goes through the same matching. The leader stands at the player's `XPosition`, `YPosition` and `ZPosition`, facing the angle of `XOrientation` and `YOrientation`. The restore then puts the party on the walkable mesh, as it does today. Before contents are put into a container of the current module, the restore removes the stock that `SimWorld::new` already placed in it.

The restore installs the current module fresh, and `SimWorld::new` queues every creature's spawn script, the module's load script, and the module's and the area's entry scripts. A load in the original games runs the module's load script, the module's entry script and the area's entry script for the player, in that order (see question 4). It never runs a creature's spawn script again, and it runs no area entry script for the creatures already in the area. Vanilla spawn scripts do not check `GetLoadFromSaveGame`. Running them again would overwrite the creatures' restored local variables, create their items a second time and reset their AI. So, when the restore lays a story over a module whose spawns already ran, it removes the queued spawn scripts and area entry scripts of the creatures that were already there. It keeps the module's load script, the module's entry script and the area's entry script for the player. It also queues the area's entry script for the companions the restore made, as `SimWorld::new` does today. Phase 0 could not settle whether the original game does that for companions.

`GetLoadFromSaveGame` returns 0 in kjk today. The restore sets a flag in `sim::script::State`, and kjk returns 1 while the flag is set. The flag is cleared after the first step. It is not a story field, because the story written after the first step would differ from the translated one. In the K1 code, the load screen sets the flag, and the game clears it when it places the player in the area. The area's entry script for the player still reads 1.

The creatures of the current module that the story keeps are placed anew at their placements. A creature a script moved, turned hostile, or wounded would come back as placed. The story addition `creatures` records, for the current module only, each matched creature's position, facing, hit points and faction where they differ from the placement. The restore applies them after it places the creatures.

### Autosaves

An autosave has `PCAUTOSAVE` set to 1. The destination module often has no saved state yet, and the player's position in `pifo.ifo` is the position in the previous module. All 3 K1 autosaves in phase 0's census name a `STARTWAYPOINT`. All 4 TSL autosaves leave it empty.

The translator therefore sets the arrival place itself.

1. When `AUTOSAVEPARAMS` names a `STARTWAYPOINT` other than `*`, the party stands at that waypoint of the destination module, facing its way.
2. When it is empty, the party stands at the destination module's entry point, `Mod_Entry_X`, `Mod_Entry_Y`, `Mod_Entry_Z` and `Mod_Entry_Dir_X` and `Mod_Entry_Dir_Y` in the install's `module.ifo`.

`Restore::on_ground` ignores `place.waypoint` today. It learns to put the party at that waypoint when the story names one and asks for it, so a restore does not depend on coordinates alone. The report says that the movies `MOVIE1` to `MOVIE6` will not play.

## What the story must gain

These additions raise the story schema from 1 to 2. Each is a field with a default, so a story of schema 1 still reads. `Story::of` writes each of them, so kjk's own saves keep them too.

| Addition | Where kjk keeps it today | Phase |
|---|---|---|
| `unselectable`, `switched`, `solo`, `no_map`, `no_regen`, `tutorials`, `puppets` | `sim::script::party::Party` | 2a |
| A character's `locals` and `unspent` | `State::locals` under the creature's id, and `State::unspent` | 2a |
| `module_locals` and `area_locals`, for each module | `State::locals` under ids made from the module's name (`local_owner`, made public so the story computes the same ids) | 2a |
| `creatures`, for the current module only | the snapshot's entities | 2a |
| Trigger placements in `destroyed` and `locals` | already possible, the matching adds them | 2a |
| Creature locals in modules the party has left | `sim::reconcile`, as described above | 2b |
| `spawned` and `contents`, for each module | `sim::reconcile` and `sim::install` | 2b |
| `encounters` | `State::encounters` | 2b |
| `stores`, each store's stock | `State::items`, under the store's id | 2b |

kjk already keeps map exploration (`Snapshot::explored`), and a vanilla `.git`'s `AreaMap` can be turned into it (see question 7). The game's grid has one column and one row more than kjk's grid (`sim::fog`), and TSL's grid has `MapResX / 2` rows, while kjk uses K1's rule for both games. kjk's grid is wrong for kjk's own maps too, but correcting it changes the maps in every kjk save, so it is a separate parity fix and not part of the import. The import converts a saved map into kjk's grid as it is. For each cell of kjk's grid, it finds the game's cell at the same place in the area and copies that cell's bit. The import uses a saved map only when its width equals the install's `MapResX` for that area. Otherwise that map starts unexplored, and the report says so.

## What cannot come over

The report has three groups. "Exact" lists what comes over as it was. "Approximate" lists what comes over with a known difference. "Not brought over" lists what is lost. Each line says what it is in player words, how many there are, and what the player will notice.

| Not brought over | What the player will notice |
|---|---|
| Pending events (`EventQueue`), most of them delayed script commands | A timed event that was about to happen, such as a reinforcement wave, may not happen. The original game runs them after a load, and also when the party returns to a module it left. The report counts them, for the current module and for the modules the party has left, and advises saving in a quiet place. |
| Queued actions of creatures | Characters stop what they were doing and go back to their routines. |
| Effects other than those of equipped items and innate ones | A Force power that was still running ends. |
| Mines the player placed, and traps' armed state | Mines the party laid are gone, and disarmed traps may be armed again. |
| Items lying on the floor (the `.git`'s `List`) | Items the party dropped are gone. |
| Swoop race records (`PT_SWOOP1` to `PT_SWOOP3`) | kjk does not keep them, so the best times start empty. |
| The calendar (`Mod_StartYear` to `Mod_PauseTime`) | The game's date and time of day start again. |
| Message logs and the conversation log | The logs start empty. |
| An autosave's movies | The movies before arriving do not play. |
| Items with no template in the install | Listed by name. A plot item gets a warning. |
| Globals the install does not declare | Listed by name, with the mod that probably added them. |
| Store stock, until phase 2b settles it | Stores have their original stock. |
| Maps whose width differs from the install's | Those maps start unexplored. |
| The pazaak side deck (`PT_PAZSIDELIST`) | The player picks the side deck again before the next match. |

A module's custom dialogue tokens (`Mod_Tokens`, which TSL's `207tel` uses for its swoop times) go into kjk's custom tokens (`dialogue::Talk::tokens`).

When the save was made in combat, the report says so, because enemies will be back at full alert and at their placements. The original game saves each creature's combat round (`CombatRoundData` with `RoundStarted` 1) and goes on with it after a load. kjk does not. The K1 code has no rule against saving in combat that phase 0 found.

## Mods

A save can come from a game with mods that kjk's install does not have, or the reverse. kjk mounts mods from the game's override folder, from `.mod` files and from Steam Workshop items, so kjk's install can have TSLRCM or K1CP too (`docs/VFS.md`).

### What the common mods change

These facts first came from two independent research passes of 2026-12-13. Phase 0 checked them against the mods' own files and the saves the same day. `docs/VANILLA-SAVES.md` lists every global each mod adds.

| Mod | What it changes in a save |
|---|---|
| TSLRCM 1.8.6 (The Sith Lords Restored Content Mod) | It adds 9 modules: `012ebo`, `225tel`, `235tel`, `298tel`, `299tel`, `307nar`, `350nar`, `908mal` and `909mal`. It ships 85 module archives: its 9 new ones and 76 that replace the game's own. It leaves 6 of the game's modules alone: `211tel`, `371nar`, `421dxn`, `505ond`, `510ond` and `603dan`. It ships its own `modulesave.2da`. It adds 67 globals, 4 booleans and 63 numbers, such as `299TEL_HK51_Active` and `906_Visas_Free`, and it removes none. Older versions add fewer: the FlorianGG saves have 66 of them and the sliplow saves have 50. It adds no party member and no global that names its version. Its readme says: "You cannot use savegames made with vanilla Sith Lords or TSLRCM 1.8.2 or lower." (https://deadlystream.com/files/file/578-tsl-restored-content-mod) |
| M4-78 Enhancement Project | It needs TSLRCM. The saves visit 9 modules of its own, `801dro` to `809dro`. No save visits `703kor` or `705kor`. It adds 68 globals beyond TSLRCM's: 1 boolean, `801DRO_FIRST_ENTER`, and 67 numbers, such as `805_M4_status` and `M478_HiddenEnding`. Most of them do not start with `800DRO_`. Every save with these globals lacks TSLRCM's `000_Disciple_Found`. Its installer could not be unpacked, so these facts come from the 67 saves that have its globals. (https://deadlystream.com/files/file/277-m4-78-enhancement-project) |
| K1CP (KOTOR 1 Community Patch) | It adds no module. It installs 95 whole module archives in place of the game's own, and its patch steps then change 62 `.git`, `.are` and `.ifo` files inside them. So the placements of those modules can differ from vanilla. Since version 1.10.0 (December 2023) it adds one global, `K1CP_XOR_SPAWNED`. Older versions add none, so they cannot be seen in a save. (https://github.com/KOTORCommunityPatches/K1_Community_Patch) |
| K1R 1.2 (KOTOR 1 Restoration) | It installs 41 whole module archives. Three of them are new modules: `tar_m03ac`, `stunt_56b` and `k1r_paztourney`. It patches 24 more, among them the game's own `tar_m10ab`. It adds 53 globals: 30 booleans, 20 numbers, 1 location (`K1R_SMRE_LOC`) and 2 strings. It also renames 6 rows of `globalcat.2da`, so its saves lack 6 of the game's globals, such as `UNK_PUZD_STATE`. Older versions differ: they have `K1R_CRA_CRYST`, and their `K1R_JOLEE_FIGHT` is a boolean. It cannot be combined with K1CP. (https://deadlystream.com/topic/3292-downloadkotor-1-restoration/) |

The translator must treat a global the save lacks as unset. A K1R save lacks 6 of the game's own globals, and an older TSLRCM save lacks some of TSLRCM's.

### How the import compares a save with the install

The translator compares four fingerprints of the save with the install.

1. **Globals.** Global names the install does not declare mean the save's game had a mod that added them. Names the install declares and the save lacks mean the install has a mod the save's game did not have. The known name sets above name the mod.
2. **Modules.** Every module in `SAVEGAME.sav`, and `LASTMODULE`, must exist in the install.
3. **Templates.** Items and companions that cannot be resolved.
4. **Table rows.** A vanilla save stores rows of `appearance.2da`, `portraits.2da`, `classes.2da`, `feat.2da`, `spells.2da`, `upgrade.2da`, `baseitems.2da` and `planetary.2da` as bare numbers. A mod that adds rows can put them at other numbers than the mod in the player's game did. The translator checks that each row exists in the install. Where the row's label is known from the save (a feat's or a power's name), it checks that the label is the same. A row that is missing or different is reported as a possible table mismatch, and that feat, power or appearance is left out rather than changed into another.

The rules are these.

- When the current module does not exist in the install, the import is refused. The report names the mod that probably has the module and tells the player how to install it into the game folder kjk uses.
- When something else is missing, the import is allowed. The report names the mod and lists what will be lost.
- When the install has a mod the save's game did not have, the import is allowed with a clear warning. For TSLRCM, the warning quotes TSLRCM's own advice that vanilla saves do not work with it. Content the mod restores before the save's point in the story will not happen.
- When a module's placements in the install come from a mod layer the save's game did not have, the matching compares that layer's GIT with the stock GIT. Placements the mod added are never marked destroyed, because they never existed in the player's game. Stock placements are matched as usual, so a bug-fix mod such as K1CP does not bring back every enemy the player killed.

## Platforms and finding the saves

The editor already finds the games' installs (`save_editor::model::locate`). It looks for saves in the places below, and the player can always choose a folder or a `.zip` file by hand. Places marked "to confirm" came from one research pass only.

| Platform | K1 saves | TSL saves |
|---|---|---|
| Windows (CD, Steam, GOG) | `<install>\saves` | `<install>\Saves`, and every folder inside `<install>\cloudsaves\` since Aspyr's 2015 update (GOG got the update in 2022). Each folder there is named after a Steam account id. |
| Windows, old retail installs under `Program Files` | `%LOCALAPPDATA%\VirtualStore\Program Files\LucasArts\SWKotOR\saves`, and the same under `Program Files (x86)` (KSE and PyKotor) | the same with `SWKotOR2` (KSE and PyKotor) |
| Windows, other places | `%APPDATA%\LucasArts\kotor\saves` (PyKotor only) | `%APPDATA%\LucasArts\kotor2\saves` (PyKotor only, marked there as a guess) |
| macOS (Aspyr, Steam) | `~/Library/Application Support/Knights of the Old Republic/saves` (seen on the owner's machine) | `~/Library/Application Support/Steam/steamapps/common/Knights of the Old Republic II/cloudsaves/<Steam account id>/` and `~/Library/Application Support/Star Wars Knights of the Old Republic II/saves` (both seen on the owner's machine, the second one empty) |
| macOS, App Store | not known | `~/Library/Containers/com.aspyr.kotor2.appstore/Data/Library/Application Support/Star Wars Knights of the Old Republic II/saves` (PyKotor only) |
| Linux and Steam Deck | `<install>/saves` under Proton | `$XDG_DATA_HOME/aspyr-media/kotor2/saves`, else `~/.local/share/aspyr-media/kotor2/saves`, for the native version (PyKotor only), and the Windows places under Proton |
| Android | `Android/data/com.aspyr.swkotor/files/saves` (to confirm). A player reported that Windows saves load unchanged. | `Android/data/com.aspyr.swkotorii/files/saves` (to confirm) |
| iOS | The app's `Documents/saves` folder, copied out with Finder (to confirm) | The same |
| Nintendo Switch | Only with a save dumper on a modified console | The same |

Two platforms change the files. iOS and Android write lower-case file names (`savegame.sav`), and the iOS game needs them that way. The reader therefore matches every file name without regard to case, as it must anyway. K1 and the retail TSL of 2005 write `AVAILNPC0.utc`, while TSL after Aspyr's update writes `availnpc0.utc`. Module names come in mixed case even inside one save.

The Switch versions compress each file. A compressed file starts with the 10 bytes `_ASPRCOMP_`, followed by a zlib stream. nadrino's KSE reads them this way (`lib/Bioware/GFF.pm`, `read_gff_file`). KSE checks for the wrapper on the files in the save folder and on `SAVEGAME.sav`, but not on the entries inside `SAVEGAME.sav`. The reader decompresses such files with a limit on the decompressed size. No save among the 534 that phase 0 read has the wrapper, so it is untested against a real Switch save.

Steam Cloud has a small quota for TSL, so newer saves may be only in the local folder and not in `cloudsaves` (to confirm). The discovery lists both and shows the newest first.

The discovery accepts a save folder inside another save folder, because players copy them around. The owner's machine has `000005 - Game6/000007 - Game6`. A folder without `SAVEGAME.sav` or without `savenfo.res` is listed by its folder name as damaged and cannot be imported. The owner's K1 `000000 - QUICKSAVE` has neither.

## The save editor's window and the command line

The save list gets a button "Import a KOTOR save…" beside "Choose folder…". It opens a window with these parts.

1. A list of the vanilla saves found, newest first. Each row shows the screenshot, the save's name, the game, the area, the character's name and the time played.
2. "Check" reads and translates the chosen save in a background thread. It then shows the report in its three groups, and a fourth group for mods.
3. "Import" builds, checks and writes the kjk save. It is enabled only after a check without a refusal. The new save is named after the vanilla save, for example "Endar Spire (from KOTOR)" for a KOTOR save and "Peragus (from KOTOR 2)" for a KOTOR 2 save.
4. When the import is written, the editor opens the new save, so the player sees the party, the items and the quests.

The report text follows `docs/PLAYER-TEXT-GUIDELINES.md`.

The command line runs the same steps without a window.

```
kjk-save-editor --import "<vanilla save folder or .zip>" [--saves <kjk saves folder>] [--check] [--report <file>]
```

`--check` stops after the report and writes nothing. The tests and the owner's agents use it. With `--import`, the editor never opens a window.

## Making it bulletproof

### Reading

- The reader never panics. Every offset, count and length is checked before use, with `fmt_odyssey`'s `Reader`.
- The GFF reader already stops at 64 levels of nesting and already limits how often it reads a shared struct (`REVISITS` in `gff.rs`), so a crafted GFF cannot loop or grow without end.
- The ERF reader checks that each entry's offset and size lie inside the file. The save reader also adds up the bytes of all entries it reads, because entries can point at the same bytes, and stops at a limit.
- A file over 64 MiB is refused. Archives nested more than two deep are refused.
- A `.zip` is read in memory and never extracted to disk. It may have at most 64 entries and 128 MiB uncompressed in total, and a path with `..` is refused.
- A Switch file's zlib stream is decompressed to at most 64 MiB.
- Two fuzz targets cover the GFF reader and the whole save reader, seeded with the real saves' files. Pull requests run them for 60 seconds. A scheduled job runs them for 10 minutes.

### Failing part by part

Each part of a save is read and translated on its own, and a broken part becomes a line in the report.

| A broken part | What happens |
|---|---|
| `GLOBALVARS.res`, `PARTYTABLE.res`, the current module (for a normal save), or the player character | The import is refused, because the game cannot go on without them. |
| A companion's `availnpcN.utc` | That companion is reported and left out. |
| A visited module's archive | That module is reported and will be fresh on the next visit. |
| `repute.fac` | The reputation stays as the game starts it, and this is reported. |
| `inventory.res` | The party's inventory is empty, and this is reported as a warning. |
| `savenfo.res` | The name and the area come from the folder's name and the party table, and this is reported. |
| `Screen.tga` | The save has no picture. |

### Checking what is written

Before the import writes anything, it checks the result in four ways. The import is refused if any check fails.

1. The restored world is encoded, decoded and stepped for 60 ticks with `edit::load_and_step`, as every save editor write is checked today (`TICKS` in `save_editor::model::write`). The import also reads the script errors of those steps, which `load_and_step` does not return today, and refuses on any error that a fresh kjk save of the same module does not have.
2. The story of the restored world (`Story::of`) is compared with the translated story, entry by entry. `Story::compare` returns only the names of the fields that differ today, so it gains a form that lists each differing entry. Each difference must match a line the restore reported as lost.
3. The party, the gold, the number of items, the journal and a sample of globals are compared with the vanilla save once more.
4. The leader stands within 2 metres of the vanilla position. When the restore had to move the party to a waypoint, or an autosave used the module's entry point, the check accepts that place and the report says so.

### Writing

- The import writes a new kjk save with a new id through `saves::write_encoded`, so the write is atomic like every kjk save.
- The vanilla save is opened read-only and never written.
- `meta.json` gets an optional `imported` record: the game, the vanilla save's name and folder name, the mods found, the import's date, and the editor's version. `meta.json`'s fields are read with defaults, so older kjk versions still read the save.
- The full report is written to kjk's `logs` folder, and the record in `meta.json` names that file.

## Tests and the real saves

Real saves contain players' character names, so they are not added to the repository. The owner decided on 2026-12-13 that there is no kept corpus of vanilla saves. The real saves are used for one run while the importer is built, and then left where they are. The results of that run go into the pull request's description.

The research pass downloaded 528 public saves into the session's scratchpad. Phase 0 unpacked them from `.rar` and `.7z` into a scratch folder (macOS's `bsdtar` reads both) and read them with its own code, together with the owner's 6 saves. The mods in this table are the ones whose globals are in the saves.

| Saves | Game | Mods |
|---|---|---|
| 84 saves through the whole game, 2005 | TSL | none (the original retail game) |
| 65 saves, 2015 | TSL | TSLRCM and M4-78EP, after Aspyr's update |
| 49 saves, 2013 (sliplow, GitHub) | TSL | an older TSLRCM |
| 3 saves, 2017 (FlorianGG, GitHub) | TSL | TSLRCM |
| 221 saves, 2022 | K1 | K1CP, before version 1.10.0 |
| 101 saves on Taris, 2006 | K1 | none |
| 3 saves (FlorianGG, GitHub) | K1 | none |
| 2 single saves, before Kashyyyk and before Bastila's romance scene | K1 | an older K1R. The save before the romance scene also has globals of another mod (`JC2_` and `di_u_`). |

The scratchpad can be cleared, so these are the sources. Deadly Stream lets guests download without an account.

- https://deadlystream.com/files/file/76-tsl-entire-game-save-collection-1of2/
- https://deadlystream.com/files/file/764-kotor-iitsl-rcm-m4-78-saves/
- https://github.com/sliplow/Saves and https://github.com/FlorianGG/saves
- https://deadlystream.com/files/file/2180-light-side-female-saves-with-kotor-1-community-patch-and-all-romances/
- https://deadlystream.com/files/file/74-k1-taris-save-collection-1of2/
- https://github.com/FlorianGG/savesKOTOR, https://deadlystream.com/files/file/771-pre-kashyyyk-save/ and https://deadlystream.com/files/file/1667-k1-savegame-before-bastila-romance-scene/

The tests that stay in the repository use only synthetic saves. The run on real saves is a one-time check, listed last.

| Test | Where | What it checks |
|---|---|---|
| Reader unit tests | `fmt_odyssey` | Synthetic saves built with `Gff::write` and `erf::write`, so no player data is committed. Bit orders, the boolean buffer of `count / 8 + 1` bytes, signed numbers, locations with a direction vector, the hit point formula, counts that do not match, cut-short labels, fields in the last struct of a list, case of names, nested archives, both archive signatures, Switch compression. |
| Fault tests | `fmt_odyssey` and `save_import` | One test for each row of "Failing part by part". |
| Translator unit tests | `save_import` | Each mapping table above, with small synthetic GFF trees. Item resolution with ties. Matching with moved creatures, duplicate tags, body bags, bashed doors and placements a mod added. |
| Fuzzing | `fmt_odyssey` | No panic on any input. |
| The run on real saves (once) | a scratch folder, by hand | Every real save is imported with `--check`, and the build checks must pass. The K1 Endar Spire save, the TSL Peragus autosave, the TSL Telos save and one save of each special case below are also imported, loaded with `--headless`, and played for 60 seconds of game time with no script errors, and the party then walks through a door to another module. |

The owner's saves lack five special cases. Phase 0 found each of them among the downloads. The section "Special cases among the downloads" in `docs/VANILLA-SAVES.md` names each save by its collection and folder.

- A K1 save on the Leviathan where the player controls a companion: two saves in Deadly Stream file 2180, where Juhani is in control.
- A TSL save in Atton's solo section on Nar Shaddaa: saves in the sliplow collection and in file 764. One more sliplow save has Mira in control.
- A save with a companion as party leader: saves in files 74 and 764, in the sliplow collection and among the owner's own.
- A save made in combat: two saves in file 2180, two in the sliplow collection and one in file 76.
- A save with a delayed command in its `EventQueue`: 54 saves have one in the current module, such as two in file 2180.

## Phases

Each phase is one pull request, made from `origin/main`.

| Phase | Work | Done when | Status |
|---|---|---|---|
| 0 | Unpack the downloads into a scratch folder. Decode the real saves and write `docs/VANILLA-SAVES.md` as the format reference. Settle the open questions below with real saves, the K1 decompilation and the mods' files. | The format reference exists, and each open question has an answer backed by a save or by code. | Done, on the branch `vanilla-import/phase-0-format-doc`. |
| 1 | The reader in `fmt_odyssey::save`: its limits, ERF entry bounds, `.zip` and Switch decompression, the unit and fault tests, and the fuzz targets. | All real saves read, and the fuzz targets run for 10 minutes with no panic. | Done, on the branch `vanilla-import/phase-1-reader`. |
| 2a | Story schema 2, part one: the `Party` facts, character locals and unspent skill points, module and area locals, the current module's creatures, triggers in the matching, spawn scripts not run again while the module's load script still runs, the `GetLoadFromSaveGame` flag, and arrival at a named waypoint. | kjk's own save corpus still passes, and a kjk save round-trips through its story with the new facts. | Done, on the branch `vanilla-import/phase-2a-story`. |
| 2b | Story schema 2, part two, in `sim::reconcile` and `sim::install`: creature locals in modules the party has left, spawned objects, container contents, encounters and store stock. | A kjk save whose story has all five comes back with them on the next arrival in each module. | Done, on the branch `vanilla-import/phase-2b-story`. |
| 3 | `crates/save_import` with the template index, the translation and the report, and the function in `edit` that lists a module's placements. | Every real save translates, and a sample of the reports reads correctly. | Done, on the branch `vanilla-import/phase-3-translator`. |
| 4 | The build step: `edit::plan_module`, the restore, the four checks, the write, the `imported` record, and `kjk-save-editor --import`. | The one-time run on real saves passes. | Done, on the branches `vanilla-import/phase-4-build` and `vanilla-import/phase-4b-creature-flags`. |
| 5 | The window in the save editor and the discovery of vanilla saves on each platform. | The owner imports a save from the window on macOS and on Windows. | Built, on the branch `vanilla-import/phase-5-window`. The owner's import from the window on macOS and on Windows is still to do. |
| 6 | The mod fingerprints, checked with the TSLRCM, M4-78EP and K1CP saves among the downloads, the player help text, and the release notes. | A TSLRCM save imported into an install without TSLRCM is refused or reported with the mod named. | Done, on the branches `vanilla-import/phase-6-mods` and `vanilla-import/phase-6-text`. The second one merges every phase, writes the report in the names a player knows, and adds the help text to the package's `README.txt` and the release notes to `docs/release-notes-v0.26.0.md`. On 2026-12-13, 519 of the 528 public saves passed the full check, and the 9 that stand in M4-78EP's areas were refused. |

## Open questions

Phase 0 answered questions 1 to 9 on 2026-12-13, from 534 real saves (the census), the K1 decompilation, and the mods' and games' own files. Each answer names its evidence. TSL was not checked in a decompilation, so an answer about TSL rests on the census alone. `docs/VANILLA-SAVES.md` has the details.

1. **XP.** kjk keeps one XP pool for the party, which the player's character uses (`sim::script::xp`). In a vanilla save, the party table's pool and the player's XP differ, and each companion has its own XP. The plan uses the player's own `Experience` for the pool, so the character's level matches the original game. Phase 0 finds out why the pool and the player differ.

   **Answer.** In the K1 code, `PT_XP_POOL` is the sum of every XP award the party received, each in full. Awards come from plot XP, quests, kills, stealth, dialogue, scripts' `GiveXPToCreature` and cheats. A script's `SetXP` and the player's starting XP never reach the pool. Each award goes at once to the character the player controls and to each companion in the active party. A companion receives the award times its `PercentXP` in `npc.2da`, divided by 100. That is 80 for every companion of both games. A companion outside the party receives nothing at the time. When the game later places it in the world, the game raises its XP to about 80% of the pool, plus its `JoiningXP`. While the player controls a companion, the real player character is not in the world and receives nothing.

   So the pool is larger than the player's XP mainly because the player character misses the awards made while a companion is in control. Rounding and a penalty for mixed classes change each award a little too. The census agrees for K1. The pool equals the player's XP in every K1 save before the Leviathan. In every later save of the same playthrough, the pool is larger by the same amount. Companions sit at 80% of the pool in both games.

   The plan keeps the player's own `Experience` as the party's XP. When a companion is in control, that value comes from `pc.utc`. The plan's other half was wrong. kjk does not keep a companion's own XP while the companion is available, because every available companion uses the party's XP (`holder` in `sim::script::xp` and in `saves::story`). A companion's level comes from its class list, so the level does not change. But its XP becomes 25% higher than in the original game, because it is 100% of the party's XP instead of 80% of the pool. kjk may therefore offer the companion a level-up soon after the import. The report lists this as approximate.

2. **Force points.** The formula, and whether `MaxForcePoints` counts `BonusForcePoints`.

   **Answer.** The formula is `MaxForcePoints + CurrentForce - ForcePoints`, and 0 when `MaxForcePoints` is 0. The K1 code saves `CurrentForce` as `ForcePoints` minus the gap between the maximum and the current Force points, as it does for hit points. On a load it never reads `MaxForcePoints`. It computes the maximum again from the classes, the levels, the Wisdom and Charisma bonuses and two special cases, and puts the saved gap below it. The maximum is 0 for droids and for characters with no Jedi class. That explains the stray `CurrentForce` values of such characters, up to several thousand.

   K1 has no `BonusForcePoints`. TSL's creatures have it as an INT: 0 to 99 on player characters, and 50 on Visas Marr. Whether TSL's `MaxForcePoints` already counts it was not settled, because TSL was not checked in a decompilation. The import takes the saved `MaxForcePoints` as the maximum and does not add the bonus. The saved maximum is the maximum the game showed at the time of the save, so it is right whichever way TSL computes it.

3. **Hit points of Wookiees and beasts.** KotOR.js uses another formula for subraces 1 and 2. The K1 decompilation must confirm it, because Zaalbar is a Wookiee.

   **Answer.** KotOR.js is wrong. The general rule `MaxHitPoints + CurrentHitPoints - HitPoints` is right for every creature. The K1 code saves `CurrentHitPoints` as `HitPoints` minus the gap between the maximum and the current hit points, and it never saves temporary hit points. On a load it computes the maximum again and puts the saved gap below it. No step has a subrace, race or appearance term.

   The census agrees. Every creature at full health has `HitPoints` equal to `CurrentHitPoints`, Wookiees (`SubraceIndex` 1) and beasts (`SubraceIndex` 2) included, so the rule returns exactly its maximum. Dead creatures come out at exactly -11. The phase 1 reader found that the KotOR.js rule puts Zaalbar above his maximum in 30 of the 203 saves that include him. Fact 2 now says this.

4. **What a load runs.** That the original games run the module's and the area's entry scripts on a load with `GetLoadFromSaveGame` returning 1, and no spawn script and no module load script. To be confirmed in the K1 decompilation.

   **Answer.** The plan was wrong about the module's load script. The K1 code queues these scripts when the player loads a save, in this order.

   1. The module's load script (`Mod_OnModLoad`). The game queues it on every load of a module, from a save or not.
   2. The module's entry script (`Mod_OnClientEntr`) for the player. When the player is dead, the module's death script follows.
   3. The area's entry script for the player. Inside it, `GetLoadFromSaveGame` returns 1.
   4. The saved events, each when its time comes.

   The game runs no area entry script for the creatures already in the area. It never runs a creature's spawn script again, because each saved creature records that its spawn script ran (`CreatnScrptFird`). Heartbeats go on as before. The load menu and the quickload key set the flag that `GetLoadFromSaveGame` reads, and the game clears it when it places the player in the area. Whether the module's load and entry scripts still read 1 was not settled. When the party returns to a kept module during play, the game takes the same path with the flag at 0. No code was found that runs `Mod_OnModStart`. Whether companions in the party get an area entry script on a load was not settled either.

   So the restore keeps the module's load script, and drops only the spawn scripts and area entry scripts of the creatures already there. The section "The current module" now says this.

5. **`CHEATUSED` 2.** What the value 2 in TSL's `savenfo.res` means, when `PT_CHEAT_USED` is 0.

   **Answer.** Not settled, because TSL was not checked in a decompilation. In the K1 code, the party table has one cheat flag. It becomes 1 the first time the player runs a cheat command while `EnableCheats` is on in `swkotor.ini`, and it never goes back to 0. Every save writes it to `CHEATUSED`, to `PT_CHEAT_USED` and to the last entry of `PT_PAZAAKCARDS`. K1 writes only 0 and 1, and all 329 K1 saves have 0.

   In TSL, `CHEATUSED` is 2 in all 65 saves of file 764, in all 3 FlorianGG TSL saves and in the owner's 2 Peragus saves. It is 0 in the 84 retail saves, in the 49 sliplow saves and in the owner's 2 Telos saves. Within each collection, the value never changes along the story. `PT_CHEAT_USED` is 0 in all 534 saves. So 2 probably records a setting of Aspyr's version rather than a cheat.

   The plan's rule changes. `cheats` is true when `CHEATUSED` is 1 or `PT_CHEAT_USED` is not 0. The `imported` record keeps both raw values.

6. **Area properties.** Whether a script's `SetAreaUnescapable` changes the `.git`'s `AreaProperties`, the `.are`, or both.

   **Answer.** It changes the `.git`. In the K1 code, `SetAreaUnescapable` changes only the area's flag in memory. A save writes that flag into the `.git`'s `AreaProperties` and copies the `.are` unchanged. A load reads the `.are` first, and the `.git`'s value then replaces it when the `.git` has `AreaProperties`. The census agrees. 163 K1 and 169 TSL module archives have `Unescapable` 1 in the `.git` and 0 in the `.are`, and 57 TSL archives have the opposite. TSL's `DisableTransit` behaves the same way in the census. The table in "Modules the player has visited" now says this.

7. **The side deck and the map.** How kjk keeps the pazaak side deck, and whether a vanilla `AreaMap` can be turned into kjk's `explored`.

   **Answer.** kjk keeps no side deck between matches. The player picks one before each match (`docs/PAZAAK.md`). So `PT_PAZSIDELIST` is not brought over, and the report says so.

   The map can be turned into kjk's `explored`. In the K1 code, the map's width `w` is the `.are`'s `MapResX`, at most 88, and a `MapResX` of 0 counts as 88. The height `h` is `w × 256 / 440`, rounded down and at least 1. The explored cells form a grid of `(w + 1) × (h + 1)` bits, row by row, with the lowest bit of each 32-bit word first. The game keeps `(w + 1) × (h + 1) / 32 + 1` words, rounded down before adding 1, and every map in the census has that size. TSL's maps have `h = w / 2`. On a load, the game uses the saved bits only when the width, the height and the size match the area. kjk's grid (`sim::fog`) is one column and one row smaller, and it uses K1's height rule in TSL too. The import converts each saved map into kjk's grid by position, as the section "What the story must gain" says. Correcting kjk's grid is a separate parity fix.

8. **Planning every visited module.** Matching needs each visited module's placements in kjk's order. A late save can have 30 or more modules. Phase 3 measures whether planning each one is fast enough, with a whole import in under 30 seconds as the target, or whether a lighter function that only lists placements is needed.

   **Answer.** A lighter function is needed. Phase 0 measured `kjk lifecycle plan` on 7 modules of the owner's installs.

   | Game | Module | Time to plan |
   |---|---|---|
   | K1 | `end_m01aa` | 1,292 ms, of which collision took 1,195 ms |
   | K1 | `tar_m02aa` | 565 ms |
   | K1 | `danm13` | 2,289 ms |
   | TSL | `101per` | 1,219 ms |
   | TSL | `201tel` | 1,321 ms |
   | TSL | `301nar` | 744 ms |
   | TSL | `711kor` | 705 ms |

   Building the module and its objects took 11 to 25 ms in each case. Collision took most of the rest. A save keeps up to 52 modules, so planning each one in full would take about 50 to 65 seconds, which is over the 30-second target. Phase 3 therefore adds a function in `edit` that lists a module's placements in kjk's order, with the same steps the planner uses to build the module and its objects (`ModuleIr::build` and the object, door and encounter steps after it), and without collision. The current module is still planned in full.

9. **The mods' exact facts.** The modules M4-78EP and K1R add, where the two research passes disagreed, and the full lists of globals each mod adds.

   **Answer.** The table in "Mods" now has the checked facts, and `docs/VANILLA-SAVES.md` lists every global. Both research passes were wrong in places.

   - TSLRCM adds 67 globals, not about 40, and 9 modules.
   - The M4-78EP saves visit `801dro` to `809dro`. No save visits `703kor` or `705kor`. Most of its 68 globals do not start with `800DRO_`.
   - K1R's new modules are `tar_m03ac`, `stunt_56b` and `k1r_paztourney`. `tar_m10ab` is the game's own module, which K1R only patches.
   - K1CP installs 95 whole modules and patches 62 `.git`, `.are` and `.ifo` files.

   TSLRCM's facts come from its Steam Workshop copy. K1CP's and K1R's come from their own files. TSLRCM's Deadly Stream installer and M4-78EP's installer are Inno Setup programs, and phase 0 could not unpack them on the machine it used. M4-78EP's facts therefore come from the 67 saves that have its globals, and its full list of modules is not known.

The owner answered these on 2026-12-13.

10. **The corpus.** There is no kept corpus. The real saves are used for one run while the importer is built, and then left where they are.
11. **A vanilla save into an install with TSLRCM.** It is allowed, with a warning that quotes TSLRCM's advice.
12. **The launcher.** The import is only in the save editor for now, its command line included.

## Changes after the review

The Neon review (`docs/vanilla-save-import-plan-review.md`) was checked finding by finding against `origin/main`, KotOR.js, nadrino's KSE and the real saves. Every finding below held up and is in this version.

- **The base.** The first draft was written against a local `main` that was 417 commits behind `origin/main`. `origin/main` already has the GFF reader's limit on shared structs, the story's hints and item flags, the meta's play time, cheats and party, `write_shot`, the party's switched, solo, tutorials and puppets, and map exploration. The plan now builds on them.
- **Hit and Force points.** They are stored relative to a base, and the first draft would have imported full-health characters dead. KotOR.js confirms the formula and adds the Wookiee and beast exception, which the review did not mention.
- **The leader and the switched character** are now two separate facts, and `pc.utc` is used only while a companion is in control.
- **Stale companion files** are ignored unless the party table marks the companion available.
- **Modules the party has left.** The restore's stash path drops creature locals and cannot make spawned objects, so this work moved into its own phase 2b in `sim::reconcile`.
- **Autosaves.** They arrive at the destination's waypoint or entry point, because the saved position belongs to the previous module.
- **Spawn scripts** of creatures already there are no longer run again, and `GetLoadFromSaveGame` is a flag in the script state instead of a story field.
- **Area locals** come from the `.git` and are kept apart from module locals.
- **Triggers and encounters** are matched too. The matching also handles body bags, bashed doors, a distance limit for creatures, a fairer score, and mods that only add placements.
- **Items.** They keep their flags, and TSL's fitted upgrades keep their slot positions.
- **The checks and the command line.** The checks now match the code (60 ticks, an entry-by-entry story comparison, script errors). The save editor prints nothing on Windows, so its command line now attaches to the parent console.
- **Mods and platforms.** These sections now have both research passes, table row checks for mods, and Switch decompression.

Phase 0 then changed these parts of the plan on 2026-12-13. Each change comes from the answers to the open questions or from the census of 534 saves.

- **Hit points (fact 2, question 3).** The Wookiee and beast exception from KotOR.js is gone. The general rule is right for every creature.
- **Globals (fact 5 and "Globals").** The names are in the order of the game's hash table, so values are paired with names by position in the save's own catalog. The boolean buffer has `count / 8 + 1` bytes. A location stores a direction vector, and the facing is `atan2(y, x)`.
- **The event queue (fact 6 and "What cannot come over").** Pending events are common, not rare. 54 saves have one in the current module. The original game also runs them when the party returns to a module.
- **Mods (fact 7 and "Mods").** The table has the checked facts. TSLRCM adds 67 globals and 9 modules. M4-78EP's modules in the saves are `801dro` to `809dro`. K1R's new modules are `tar_m03ac`, `stunt_56b` and `k1r_paztourney`. K1CP patches 62 area files on top of its 95 modules. The translator treats a global the save lacks as unset.
- **Cheats ("The save's information file", question 5).** `CHEATUSED` 2 no longer counts as a cheat. The plan had assumed that the owner's Peragus saves were made with cheats, because they have `CHEATUSED` 2. That value does not show a cheat.
- **XP ("The party table", "Characters", question 1).** The party's XP is the player's own `Experience`, as before. Companions do not keep their own XP in kjk, because every available companion uses the party's XP. Their XP becomes 25% higher than in the original game, and the report lists this as approximate.
- **The party table.** TSL's `PT_DISABLEMAP`, `PT_DISABLEREGEN`, `FORFEITVIOL` and `FORFEITCONDS` are in the last struct of a list. The pazaak counts include the starting cards, and the last entry is the cheat flag. `PT_PAZSIDELIST` is not brought over.
- **Characters.** The K1 code confirms where the player character is. TSL writes `pc.utc` in every save. Force points use the saved `MaxForcePoints` without TSL's `BonusForcePoints` (question 2).
- **The current module (question 4).** The restore keeps the module's load script and drops only the spawn scripts and area entry scripts of the creatures already there.
- **Modules the player has visited (question 6).** The `.git`'s `Unescapable` and `DisableTransit` win over the `.are`'s.
- **Map exploration (question 7).** A vanilla `AreaMap` can be imported. kjk's grid is one column and one row too small and uses K1's height rule in TSL. The import converts each saved map into kjk's grid by position. Correcting kjk's grid is a separate parity fix, because it changes the maps in every kjk save.
- **Planning (question 8).** Phase 3 adds a function that lists a module's placements without collision, because planning every visited module in full would take about a minute.
- **Autosaves.** `STARTWAYPOINT` is used unless it is `*`. All 4 TSL autosaves in the census leave it empty.
- **Platforms.** KSE and PyKotor confirm the VirtualStore folders. The table adds PyKotor's other Windows folder, the macOS App Store folder, the second macOS TSL folder and the native Linux folder.
- **Tests.** The table of downloads names the mods phase 0 found in each collection. File 76 has no mods. The sliplow saves have an older TSLRCM, and the FlorianGG TSL saves have TSLRCM. The five special cases are found, and the run on real saves includes one save of each.
- **No values from real saves.** Appendix A and the examples in the plan had values from the owner's saves, such as XP amounts, influence values and a save's name. Phase 0 replaced them with general facts, because no value from a real save may be added to the repository.

## Appendix A. Fields seen in the real saves

The first version of this appendix listed the fields of the owner's five saves, with their values. Phase 0 replaced it with `docs/VANILLA-SAVES.md`, which describes every file and field of 534 saves in general terms. It lists each field's type, meaning, range and kjk counterpart, and the evidence for each fact. It contains no value from a real save.
