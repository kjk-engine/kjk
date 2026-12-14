These are the largest changes:

- Saves of the original KOTOR and KOTOR 2 can be imported into kjk with the save editor.

## Importing saves from the original KOTOR and KOTOR 2

- The save editor can now turn a save of the original KOTOR or KOTOR 2 into a kjk save, so a player can go on in kjk from where they are. The original save is only read and never changes.
- Press "Import a KOTOR save…" at the top of the save editor's list of kjk saves. The window lists the KOTOR and KOTOR 2 saves that the editor finds on the computer, newest first, with each save's picture, name, game, area and time played. A save can also be chosen by its folder or as a .zip file.
- The editor finds the saves of the Steam, GOG and CD versions on Windows, of the Aspyr versions on macOS, and of the Steam and native versions on Linux and the Steam Deck. It also finds KOTOR 2 saves in Steam Cloud's folder.
- Check reads the whole save and shows a report in four groups: what comes over as it was, what comes over with a difference, what does not come over, and the mods. The report names companions, areas and items as the game does, for example "Endar Spire - Command Module". A line that starts with "!" is a warning.
- The import brings over the player's character and companions with their classes, levels, XP, skills, feats, Force powers, equipment and looks. It also brings over the party, the credits, the items, the journal, the story's progress, the explored maps, and the state of each area the party has visited: opened doors, defeated enemies, emptied containers, store stock and the objects that scripts made.
- Scripted events that were still waiting, effects that were still running, items on the floor, the pazaak side deck, the swoop race records, the logs, and the game's date and time do not come over. The report lists each of these for the save.
- In kjk every companion has the same XP as the player's character. In the original game a companion has about 80% of it, so an imported companion has about 25% more XP and may be able to level up soon after the import.
- Before the editor writes the new save, it rebuilds the game from it and checks it four ways. It checks that the game loads and plays, that it keeps everything the report says came over, that the party, credits, items, journal and global variables match the original save, and that the party stands where the original save left it. If a check fails, nothing is written, and the report can be copied for a bug report.
- The new save has the original save's name with "(from KOTOR)" or "(from KOTOR 2)" after it. The editor opens it after the import, and it loads in kjk like any other save.
- The import knows the common mods: TSLRCM, the M4-78 Enhancement Project, the KOTOR 1 Community Patch and KOTOR 1 Restoration. When the game that made the save had one of them and kjk's install does not, the report names the mod and says what is left out. When the party stands in an area that only a mod adds, such as M4-78, the import is refused until kjk's install has the mod.
- A KOTOR 2 save from a game without mods can be imported into kjk with TSLRCM. The report warns first, because TSLRCM's own readme says that such saves do not work with it.
- The import also runs from the command line, without a window: `kjk-save-editor --import "<save folder or .zip>" [--saves <folder>] [--check] [--report <file>]`. With `--check`, it builds and checks the new save, prints the report and writes nothing.
- We checked the import with 528 saves that players have shared over the years, from both games, with and without mods. 519 of them import, and their checks pass. The other 9 stand in M4-78's areas, and the import refuses them because kjk's install did not have the M4-78 Enhancement Project.
