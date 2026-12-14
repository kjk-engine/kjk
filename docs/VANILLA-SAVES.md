# The save files of KOTOR and KOTOR 2

This document describes the save files that the original KOTOR (K1) and KOTOR 2: The Sith Lords (TSL) write. It is the format reference for importing such a save into kjk. The plan for that import is `docs/vanilla-save-import-plan.md`.

A "vanilla save" here means a save that the original game wrote, with or without mods. Field names are written exactly as they appear in the files. Field types use the GFF type names: BYTE, CHAR, WORD, SHORT, DWORD, INT, DWORD64, FLOAT, CExoString, ResRef, CExoLocString, VOID (raw bytes), Struct and List. All numbers in the files are little-endian.

This document contains no value from a real save. Where an example needs numbers, the numbers are made up, and the text says so. Real saves contain players' names, and they must never be added to the repository.

## Where the facts come from

Each fact below names its evidence. There are four kinds.

- **The census.** A Python script read 534 real saves with its own GFF and ERF reader. It counted every field in every file: how often the field appears, its type, and the range of its values. It read every save without an error. The script and its results stay in a scratch folder and are not part of the repository.
- **The K1 code.** This is the reconstructed source of K1 at github.com/mattlgroff/swkotor1-reconstruction, commit `ac462c8`. This document describes what that code does in its own words. TSL was not checked in a decompilation. A fact about TSL rests on the census and the open-source readers only, unless the text says otherwise.
- **The open-source readers.** These are KotOR.js, nadrino's fork of the KotOR Save Editor (called KSE below, github.com/nadrino/kotor-savegame-editor), PyKotor and sotor. They are wrong in places. The section "Where other sources are wrong" lists those places.
- **The game and mod files.** These are each game's own 2DA tables, read from its `chitin.key` and BIF archives, and the installed files of TSLRCM, K1CP and K1R.

### The saves in the census

| Collection | Game | Saves | Mods found in the saves |
|---|---|---|---|
| Deadly Stream file 2180, light side female saves | K1 | 221 | K1CP before version 1.10.0. Their global list is the unmodded one. |
| Deadly Stream file 74, Taris collection | K1 | 101 | None |
| Deadly Stream file 1667, before Bastila's romance scene | K1 | 1 | An older K1R, and another mod whose globals start with `JC2_` and `di_u_` |
| Deadly Stream file 771, before Kashyyyk | K1 | 1 | An older K1R |
| GitHub FlorianGG/savesKOTOR | K1 | 3 | None |
| The owner's K1 saves | K1 | 2 | The Endar Spire save has none. The damaged quicksave was made with K1R 1.2. |
| Deadly Stream file 76, the whole game | TSL | 84 | None. This is the retail game from 2005, before Aspyr's update. |
| Deadly Stream file 764, TSLRCM and M4-78 saves | TSL | 65 | TSLRCM and M4-78EP |
| GitHub sliplow/Saves | TSL | 49 | An older TSLRCM |
| GitHub FlorianGG/saves | TSL | 3 | TSLRCM |
| The owner's TSL saves | TSL | 4 | The two Peragus saves have TSLRCM. The two Telos saves have TSLRCM and M4-78EP. |

That is 329 K1 saves and 205 TSL saves. The plan's section "Tests and the real saves" has the download addresses. A mod is "found" in a save when the mod's own globals are in the save's global list. The section "Mods" explains this.

## Platforms and save folders

The game writes each save as a folder inside its saves folder. The saves folder differs by platform.

| Platform | K1 | TSL | Evidence |
|---|---|---|---|
| Windows, all stores | `<install>\saves` | `<install>\saves`, and `<install>\cloudsaves\<Steam account number>\` for the Steam version after Aspyr's update | KSE and PyKotor. KSE takes only the first folder inside `cloudsaves`. PyKotor lists all of them. |
| Windows, old disc installs under `Program Files` | `%LOCALAPPDATA%\VirtualStore\Program Files\LucasArts\SWKotOR\saves`, and the same under `Program Files (x86)` | The same with `SWKotOR2` | KSE and PyKotor. Windows redirects an old program's writes into `Program Files` to this folder. |
| Windows, other places | `%APPDATA%\LucasArts\kotor\saves` | `%APPDATA%\LucasArts\kotor2\saves` | PyKotor only. PyKotor marks the TSL folder as a guess. |
| macOS, Steam | `~/Library/Application Support/Knights of the Old Republic/saves` | `~/Library/Application Support/Steam/steamapps/common/Knights of the Old Republic II/cloudsaves/<Steam account number>/`, and `~/Library/Application Support/Star Wars Knights of the Old Republic II/saves` | Seen on the owner's machine. The second TSL folder exists there but is empty. KSE's settings file names both TSL folders. |
| macOS, App Store | not known | `~/Library/Containers/com.aspyr.kotor2.appstore/Data/Library/Application Support/Star Wars Knights of the Old Republic II/saves` | PyKotor only |
| Linux, native TSL | not applicable | `$XDG_DATA_HOME/aspyr-media/kotor2/saves`, or `~/.local/share/aspyr-media/kotor2/saves` | PyKotor only |
| Linux and Steam Deck under Proton | The Windows folders inside the Proton prefix | The same | Not checked |
| Android | `Android/data/com.aspyr.swkotor/files/saves` | `Android/data/com.aspyr.swkotorii/files/saves` | One earlier research pass only. Not confirmed. |
| iOS | The app's `Documents/saves` folder | The same | One earlier research pass only. Not confirmed. |
| Nintendo Switch | Only with a save dumper on a modified console | The same | The files are compressed. See the next section. |

### The Switch wrapper

The Switch versions compress whole files. A compressed file starts with the 10 bytes `_ASPRCOMP_`. A zlib stream follows directly after them. The stream has the 2-byte zlib header, the deflate data and the Adler-32 checksum, as RFC 1950 describes. The file has no other header and no stated length.

KSE reads such a file with Perl's `IO::Uncompress::Inflate`, which expects exactly this zlib format. It writes the file back with `IO::Compress::Deflate` (`lib/Bioware/GFF.pm`, `read_gff_file` and `write_gff_file`). KSE checks for the 10 bytes on every GFF file it opens and on `SAVEGAME.sav` (`lib/Bioware/ERF.pm`). It does not check the entries inside `SAVEGAME.sav`. So the wrapper is on the files in the save folder, and the archive's entries are plain.

None of the 534 saves in the census starts with `_ASPRCOMP_`, so no real Switch save was available to check this against. The reader must decompress such a file with a limit on the output size.

## The save folder

A save folder is named `NNNNNN - GameN` for a normal save, `000000 - QUICKSAVE` for the quicksave and `000001 - AUTOSAVE` for the autosave. TSL's `SAVENUMBER` field matches the folder's number in 198 of 205 saves. The other 7 were probably renamed by their collectors.

| File | Format | Seen in | What it is |
|---|---|---|---|
| `savenfo.res` | GFF, signature `NFO V3.2` | 533 of 534 saves | The save's name, area, play time, portraits and hints. Only the damaged K1 quicksave lacks it. |
| `GLOBALVARS.res` | GFF, signature `GVT V3.2` | all | Every global variable |
| `PARTYTABLE.res` | GFF, signature `PT  V3.2` (with two spaces) | all | The party, gold, XP pool, journal, galaxy map, pazaak cards and more |
| `SAVEGAME.sav` | ERF, signature `MOD V1.0` | 533 of 534 saves | The archive of creatures, items and module states. Only the damaged K1 quicksave lacks it. |
| `Screen.tga` | TGA | 525 saves | The screenshot |
| `pifo.ifo` | GFF, signature `IFO V3.2` | 3 K1 and 4 TSL autosaves | The player character while the party moves between modules |

The K1 code asks for the version `V2.0` when it writes `GLOBALVARS.res`, but every GFF file in the census has `V3.2`. The reader must accept both versions.

Every `Screen.tga` in the census is 256 by 256 pixels, 24 bits per pixel, uncompressed (TGA image type 2), with no colour map and no image id. The 7 autosaves and the damaged quicksave have no screenshot. One K1 save names its screenshot `Screen.` with no extension, so the reader must find the screenshot by its name without the extension.

Every `SAVEGAME.sav`, and every module archive inside one, has the signature `MOD V1.0`. No save has `SAV V1.0`. Other tools accept both, so the reader accepts both.

### The case of names

The games write names in different cases, so the reader must compare every file name, entry name and module name without regard to case.

- K1 writes the entries of `SAVEGAME.sav` in upper case, such as `AVAILNPC0`, `INVENTORY`, `PC` and `REPUTE`.
- The retail TSL of 2005 (file 76) and the sliplow saves also write upper case.
- TSL after Aspyr's update writes lower case, such as `availnpc0`, `inventory` and `pc`. This covers file 764, the FlorianGG TSL saves and the owner's TSL saves.
- Module names are in mixed case, even inside one save. One archive can be `201TEL` while the next is `202tel`. `LASTMODULE` can differ in case from the module's archive name.

## SAVEGAME.sav

`SAVEGAME.sav` is an ERF archive. Each entry has a name of up to 16 characters and a resource type. The census found these entries.

| Entry | Type | Seen in | What it is |
|---|---|---|---|
| `<module>` | `sav`, an inner ERF | all 533 archives | One archive for each module whose state the game keeps. Each contains exactly three entries: `Module.ifo`, `<area>.git` and `<area>.are`. |
| `availnpcN` | `utc` | K1 1,864 files, TSL 1,258 files | The full creature of companion number N. K1 uses numbers 0 to 8. TSL uses 0 to 11. |
| `availpupN` | `utc` | TSL only, 135 files | A companion's puppet, such as Bao-Dur's Remote |
| `inventory` | `res` (GFF) | all | The party's inventory, in its `ItemList` |
| `repute` | `fac` (GFF) | all | The reputation between factions |
| `pc` | `utc` | all 205 TSL saves, and 66 of 328 K1 saves | The real player character while a companion is in control. At other times it is a leftover. See "The player character". |

An `availnpcN.utc` can belong to a companion who is not available. Only the numbers that `PT_AVAIL_NPCS` marks available count.

The K1 code writes `SAVEGAME.sav` by putting every file of its working folder into the archive. That folder has the kept modules, the companions, the inventory, the reputation table and, after the first switch to a companion, `pc.utc`.

### Which modules a save keeps

A K1 save keeps up to 41 module archives, and 16.2 on average. A TSL save keeps up to 52, and 17.2 on average.

The game decides this with `modulesave.2da`. The K1 code works like this.

1. When the party leaves a module, the game looks up the module's row in `modulesave.2da`. It keeps the module's state when `IncludeInSave` is not 0. It also keeps the state when the table or the row is missing.
2. When the party enters a module, the game reads that module's `DeleteSaveGroupOnEnter`. It then deletes the kept state of every module whose `SaveGroup` has that value.
3. A save puts every kept module into `SAVEGAME.sav`.

For example, entering `201tel` in TSL deletes save group 2, which is Peragus, the Harbinger and `005ebo`. That is why a save on Telos keeps no Peragus module. In K1, entering `danm13` deletes save group 2, which is Taris.

The unmodded tables never keep these modules.

- K1: the minigame modules `manm26mg`, `tar_m03mg`, `tat_m17mg`, `m12mg` and `m45mg`, every cutscene module named `stunt_*`, and `m12ab` to `m12ag`.
- TSL: `007ebo`, `107per`, `154har`, `205tel`, `211tel`, `352nar`, `371nar`, `421dxn`, `505ond`, `510ond`, `853nih` and `950cor`.

TSLRCM installs its own `modulesave.2da`.

The same table's `AutoSaveOnEnter` decides the autosaves. The value `force` always makes an autosave when the party enters the module. The value `no` never does. The value `yes` makes one when the player has turned autosaves on in the options.

## savenfo.res

| Field | Type | Game | Seen | Meaning | kjk |
|---|---|---|---|---|---|
| `SAVEGAMENAME` | CExoString | both | 1 to 16 characters. Missing in autosaves. | The name the player typed | `meta.json`'s `name` |
| `AREANAME` | CExoString | both | 0 to 42 characters | The area's name in the game's language | `meta.json`'s `area` |
| `LASTMODULE` | CExoString | both | a module name, in any case | The module the party is in | `meta.json`'s `module` |
| `TIMEPLAYED` | DWORD | both | seconds | The time played. It always equals the party table's `PT_PLAYEDSECONDS`. | `meta.json`'s `played` |
| `CHEATUSED` | BYTE | both | K1 always 0. TSL 0 or 2. | See "Cheats" below | `meta.json`'s `cheats` |
| `GAMEPLAYHINT` | BYTE | both | 1 to 91 | A row of the game's hint table | `hints` |
| `STORYHINT` | BYTE | K1 | 0 to 37 | A row of the story hint table | `hints` |
| `STORYHINT0` to `STORYHINT9` | BYTE | TSL | 0 to 23 | One story hint for each of ten story threads | `hints` |
| `PORTRAIT0` to `PORTRAIT2` | ResRef | both | portrait names such as `po_pcarth` | The party's portraits. `PORTRAIT1` and `PORTRAIT2` are missing when the party is smaller. | `meta.json`'s `party` |
| `LIVE1` to `LIVE6`, `LIVECONTENT` | CExoString, BYTE | both | always empty or 0 | Downloaded Xbox Live content | not brought over |
| `PCNAME` | CExoString | TSL | a name | The player character's name. This is private player data. | the character's `name` |
| `SAVENUMBER` | DWORD | TSL | 0 to 136 | The folder's number | not brought over |
| `TIMESTAMP` | DWORD64 | TSL | from 2005 to 2026 | The time of the save as a Windows FILETIME, which counts 100-nanosecond steps since 1 January 1601 in UTC | the `imported` record, and the date the import window shows. K1's saves record no time, so the window shows the date of a K1 save's files. |
| `PCAUTOSAVE` | BYTE | both | 1, autosaves only | The save is an autosave | see "Autosaves" |
| `AUTOSAVEPARAMS` | Struct | both | autosaves only | Where and how an autosave arrives | see "Autosaves" |
| `SCREENSHOT` | CExoString | both | autosaves only | The loading screen an autosave shows in place of a screenshot, such as `load_tar_m08aa` | not brought over |

### Cheats

In the K1 code, the party table has one cheat flag. The game sets it to 1 the first time the player runs a cheat command while `EnableCheats` in the `[Game Options]` section of `swkotor.ini` is not 0. The flag never goes back to 0 in that playthrough, because every save writes it and every load reads it back. A save writes the flag to three places: `PT_CHEAT_USED`, `CHEATUSED`, and the last entry of `PT_PAZAAKCARDS` (see "Pazaak"). The K1 code writes only 0 and 1.

The census agrees for K1. `CHEATUSED` and `PT_CHEAT_USED` are 0 in all 329 K1 saves.

TSL's `CHEATUSED` is 2 in 70 saves: all 65 of file 764, all 3 of the FlorianGG TSL saves, and the owner's 2 Peragus saves. It is 0 in the retail saves of file 76, in the sliplow saves and in the owner's Telos saves. `PT_CHEAT_USED` is 0 in all 205 TSL saves. The value 2 appears only in saves made after Aspyr's 2015 update. In each of those three collections it is the same in every save, at every point of the story. So it probably records a setting of the game, not a cheat the player used. Its meaning was not settled, because TSL was not checked in a decompilation.

## GLOBALVARS.res

`GLOBALVARS.res` keeps every global variable that the game's `globalcat.2da` declares. The game writes all of them, set or not.

| Field | Type | What it is |
|---|---|---|
| `CatBoolean` | List of structs with `Name` (CExoString) | The names of the boolean globals |
| `ValBoolean` | VOID | The boolean values, eight to a byte |
| `CatNumber` | List of structs with `Name` | The names of the number globals |
| `ValNumber` | VOID | The number values, one byte each |
| `CatLocation` | List of structs with `Name` | The names of the location globals |
| `ValLocation` | VOID | The location values, 24 bytes each, always 2,400 bytes in total |
| `CatString` | List of structs with `Name` | The names of the string globals |
| `ValString` | List of structs with `String` (CExoString) | The string values, one struct for each name |

| Kind | K1 unmodded | TSL unmodded | Seen in the census | K1 code's limit |
|---|---|---|---|---|
| Booleans | 809 | 160 | K1 809 to 851, TSL 160 to 165 | 900 |
| Numbers | 369 | 834 | K1 369 to 396, TSL 834 to 963 | 500 |
| Locations | 5 | 3 | K1 5 or 6, TSL 3 | 100 |
| Strings | 2 | 2 | K1 2 to 4, TSL 2 | 5 |

TSL's limits must be larger, because its saves have up to 963 numbers. They were not checked.

### The order of the names

The K1 code keeps the globals in a hash table and writes them in the order of that table's slots. So the order of the names in a save is not the order of `globalcat.2da`, and it is not alphabetical. The census agrees. Only the strings are in `globalcat.2da`'s order in every save. The order is the same in all the saves of one collection.

Value number `i` of each kind belongs to name number `i` of the same kind in the save's own catalog. The reader must pair them by position in the save, and the translator must then look globals up by name.

When the K1 code loads a save, it adds every name of the save that its own `globalcat.2da` lacks. So a save made with a mod probably keeps the mod's globals in later saves, even after the player removes the mod. This was not tested.

### Booleans

Boolean number `i` is in byte `i / 8` of `ValBoolean`. Inside that byte, the first boolean is the highest bit, so boolean `i` is bit `7 - i % 8`. The K1 code reads and writes the bits in this order.

The census agrees. In 148 early K1 saves, made before the party reaches the other planets, this order sets no boolean of a planet the party has not reached. The opposite order would set 1,368 such booleans. In 73 early TSL saves, this order sets 77 such booleans and the opposite order sets 233. The 77 are names such as `300NAR_Visquis_Call` and `601DAN_Winners`, which the game probably sets at the start.

`ValBoolean` has `count / 8 + 1` bytes, rounded down before adding 1. So a count that is a multiple of 8 has one byte more than it needs. Every TSL save has 21 bytes, including the retail saves with exactly 160 booleans. The reader must accept a longer buffer and ignore the extra bits. The K1 code reads at most 113 bytes.

### Numbers

`ValNumber` has exactly one byte for each name in `CatNumber`. A script's `GetGlobalNumber` reads the byte as a signed number from -128 to 127, so a stored 254 is -2. `SetGlobalNumber` stores the low byte of any value without a check, so 300 is stored as 44.

The census agrees with the signed reading. Bytes of 128 or more appear only in counters that scripts count below zero, such as `000_Workbench` and `K_PARTY_STORE1`. Two K1 globals, `K_ZAALBAR_ITEMS` and `K_MISSION_ITEMS`, have values above 127 that look like bit flags. kjk keeps a global number as a signed value, so the bits stay the same either way.

### Locations

`ValLocation` is always 2,400 bytes, which is room for 100 locations of 24 bytes. Location number `i` starts at byte `24 × i`. Each location is six FLOATs.

| Bytes | Value |
|---|---|
| 0 to 11 | The position: x, y and z, in metres |
| 12 to 23 | The facing as a direction vector: x, y and z. It is not an angle. A set location has a vector of length 1. |

A script's `Location` call makes the vector from an angle in degrees as `(cos a, sin a, 0)`. `GetFacingFromLocation` turns it back with `atan2(y, x)`. A location has no area. kjk keeps a location as a position and a facing in degrees, so the import takes `atan2(y, x)` in degrees. Unused slots are all zero.

### Strings

`ValString` has one struct for each name in `CatString`, in the same order. Each struct has one field, `String`. The K1 code reads at most 5 strings.

## PARTYTABLE.res

| Field | Type | Game | Seen | Meaning | kjk |
|---|---|---|---|---|---|
| `PT_GOLD` | DWORD | both | 0 to 994,410 | The party's credits | `gold` |
| `PT_XP_POOL` | INT | both | 0 to 619,514 | The party's XP pool. See "XP" below. | none, see "XP" |
| `PT_PLAYEDSECONDS` | DWORD | both | seconds | The time played, the same as `TIMEPLAYED` | `meta.json`'s `played` |
| `PT_CHEAT_USED` | BYTE | both | always 0 | See "Cheats" | `meta.json`'s `cheats` |
| `PT_CONTROLLED_NP` | INT | both | K1 -1 or 5, TSL -1 to 9 | The companion number the player controls in place of the player character, or -1 when the player controls the player character. The label is `PT_CONTROLLED_NPC` cut to 16 characters. | `switched` |
| `PT_SOLOMODE` | BYTE | both | 0 or 1 | The party is in solo mode | `solo` |
| `PT_NUM_MEMBERS` | BYTE | both | 0 to 2 | The number of entries in `PT_MEMBERS` | none |
| `PT_MEMBERS` | List | both | 0 to 2 entries | The companions in the party | each companion's `member` |
| `PT_MEMBERS[]/PT_MEMBER_ID` | INT | both | K1 0 to 8, TSL 0 to 11 | The companion's number | |
| `PT_MEMBERS[]/PT_IS_LEADER` | BYTE | both | 0 or 1 | This companion leads the party | `leader` |
| `PT_AVAIL_NPCS` | List | both | K1 9 entries, TSL 12 | One entry for each companion number | |
| `PT_AVAIL_NPCS[]/PT_NPC_AVAIL` | BYTE | both | 0 or 1 | The companion is available | which companions the story lists |
| `PT_AVAIL_NPCS[]/PT_NPC_SELECT` | BYTE | both | 0 or 1 | The player can choose the companion for the party | `unselectable` |
| `PT_INFLUENCE` | List of `PT_NPC_INFLUENCE` (INT) | TSL | 12 entries, -1 to 100 | Each companion's influence, or -1 for none | each companion's `influence` |
| `PT_AISTATE` | INT | both | always 0 | The party's AI setting | `party_ai` |
| `PT_FOLLOWSTATE` | INT | both | always 0 | The party's follow setting | none |
| `PT_TUT_WND_SHOWN` | VOID | both | K1 6 bytes, TSL 33 bytes | One bit for each tutorial window already shown | `tutorials` |
| `PT_LAST_GUI_PNL` | INT | both | 0 to 7 | The last menu panel the player opened | none |
| `PT_ITEM_COMPONEN` | DWORD | TSL | 0 to 5,500 | The party's components. The label is cut to 16 characters. | `components` |
| `PT_ITEM_CHEMICAL` | DWORD | TSL | 0 to 1,758 | The party's chemicals | `chemicals` |
| `PT_NUM_PUPPETS` | BYTE | TSL | 0 or 1 | The number of entries in `PT_PUPPETS` | none |
| `PT_PUPPETS` | List of `PT_PUPPET_ID` (INT) | TSL | 0 or 1 entries, always 0 | The puppets in the party | `puppets` |
| `PT_AVAIL_PUPS` | List | TSL | 3 entries | One entry for each puppet number, with `PT_PUP_AVAIL` and `PT_PUP_SELECT` (BYTE) | `puppets` |
| `PT_PAZAAKCARDS` | List of `PT_PAZAAKCOUNT` | both | K1 19 entries, TSL 24 | The number of each pazaak card the player has. See "Pazaak". | card items |
| `PT_PAZSIDELIST` | List of `PT_PAZSIDECARD` (INT) | both | 10 entries, -1 to 21 | The last side deck the player chose | not brought over |
| `PT_SWOOP1` to `PT_SWOOP3` | DWORD | TSL | | The best swoop times. The bits are a FLOAT. The value `0x7F000000` means no time. | not brought over |
| `PT_FB_MSG_LIST`, `PT_DLG_MSG_LIST`, `PT_COM_MSG_LIST` | List | both | up to 64 entries | The feedback, dialogue and combat logs | not brought over |
| `PT_COST_MULT_LIS` | List of `PT_COST_MULT_VAL` (FLOAT) | both | K1 92 entries, TSL 104, always 1.0 | Store price multipliers | not brought over |
| `GlxyMap` | Struct | both | | The galaxy map. See below. | `galaxy` |
| `JNL_Entries` | List | both | K1 up to 63, TSL up to 118 | The journal | `journal` |
| `JNL_SortOrder` | INT | both | always 0 | The journal's sort setting | none |

### Fields in the last struct of a list

TSL writes several single values into the last struct of a list, and never into the root struct. A reader that looks for them in the root finds nothing.

- The last struct of `PT_COST_MULT_LIS` (index 103) has `PT_DISABLEMAP` and `PT_DISABLEREGEN` (INT). kjk keeps them as `no_map` and `no_regen`.
- The same struct has a group of status fields: `XP`, `CREDITS`, `CREDITSNET`, `INFGAIN`, `INFLOST`, `MAXFPGAIN`, `MAXFPLOST`, `STEALTHXP` and `SUPPRESSED` (INT), and `COMPLETESOUND`, `DARKALIGNSOUND`, `DARKSHIFT`, `DISPLAYSPENDING`, `ITEMLOST`, `ITEMRECEIVED`, `JOURNAL`, `LEVELUPSOUND`, `LIGHTALIGNSOUND`, `LIGHTSHIFT`, `NEWQUESTSOUND` and `SOUNDPENDING` (BYTE). They describe messages and sounds that wait to be shown. K1 writes the same kind of group, called `STATUSSUMMARY`, only into an autosave's `AUTOSAVEPARAMS`.
- The last struct of `PT_PAZSIDELIST` (index 9) has `FORFEITVIOL` and `FORFEITCONDS` (INT), the pazaak forfeit settings.

K1's party table has none of these fields.

### The galaxy map

`GlxyMap` has `GlxyMapNumPnts`, `GlxyMapPlntMsk` and `GlxyMapSelPnt` (INT). The low 16 bits of `GlxyMapPlntMsk` mark the planets that are available. The high 16 bits mark the planets that can be selected. Bit `n` stands for row `n` of `planetary.2da`. `GlxyMapSelPnt` is the selected planet, or -1 for none. The census agrees with KotOR.js (`Planetary.ts`) on this.

### The journal

Each entry of `JNL_Entries` has `JNL_PlotID` (CExoString, the quest's tag), `JNL_State` (INT, the quest's state), `JNL_Date` (DWORD, the game's day) and `JNL_Time` (DWORD, the time of day in milliseconds). In K1, `JNL_Date` is 0 in most entries, so sorting by date alone does not find the latest update.

### Pazaak

`PT_PAZAAKCARDS` has one entry for each card type, in the order below. KotOR.js (`PazaakCards.ts`) uses the same order. The count includes the cards the player starts with.

| Index | Card | kjk's `ModelVariation` |
|---|---|---|
| 0 to 5 | +1 to +6 | 7 to 12 |
| 6 to 11 | -1 to -6 | 13 to 18 |
| 12 to 17 | ±1 to ±6 | 1 to 6 |
| 18 (TSL) | Tie Breaker | 21 |
| 19 (TSL) | Double | 20 |
| 20 (TSL) | Flip 2 and 4 | 22 |
| 21 (TSL) | Flip 3 and 6 | 23 |
| 22 (TSL) | ±1 or ±2 | 19 |

The last entry of the list (index 18 in K1, index 23 in TSL) is not a card. The K1 code writes the cheat flag there as a BYTE. Every other `PT_PAZAAKCOUNT` is an INT. In the census, that last entry is a BYTE and 0 in every save of both games.

In K1, a new game starts with two each of +1 to +5. That is row 0 of `pazaakdecks.2da`. In TSL, a new game starts with one each of +1 to +6 and -1 to -4 (indexes 0 to 9). That is not row 0 of TSL's `pazaakdecks.2da`, which is two each of +1 to +5 and is named `PlayerDefault_NOTUSED`.

kjk keeps the player's cards as items, and it adds row 0 of `pazaakdecks.2da` by itself (`Decks::owned` in `sim::pazaak`). The import therefore makes card items for each count minus row 0's count of the same card, and never fewer than 0. The mapping to `ModelVariation` above was checked against KotOR.js and kjk's `Card` only, not against the games' card items.

kjk keeps no side deck between matches (`docs/PAZAAK.md`), so `PT_PAZSIDELIST` is not brought over.

### XP

The K1 code works like this.

- `PT_XP_POOL` is the sum of every XP award the party received. Awards come from plot XP, journal quests, kills, stealth, dialogue, scripts' `GiveXPToCreature` and cheats. The pool adds each award in full. A script's `SetXP` and the player's starting XP never reach the pool.
- When the party receives an award, each companion in the active party receives the award times its `PercentXP` in `npc.2da`, divided by 100, and rounded up. The character the player controls receives the award too. Every creature's amount is also multiplied by `PercentXP` of the row `GAME_XP_General`, divided by 100. A character with more than one class can receive less, because of a penalty for mixed classes.
- A companion outside the active party receives nothing at the time. When the game places a companion in the world, it raises the companion's XP to about the pool times the companion's `PercentXP` divided by 100, plus the companion's `JoiningXP`.
- While the player controls a companion, the real player character is not in the world. It receives no XP until the player switches back.

The unmodded `npc.2da` sets `PercentXP` to 80 for every companion and 100 for `GAME_XP_General`, in both games. TSL's Remote has 0.

The census agrees for K1. The pool equals the player's XP in every K1 save before the first switch to a companion. After the switch on the Leviathan, the pool is larger than the player's XP by the same amount in every later save of the playthrough. That amount is the XP the party received while the player controlled a companion. Companions sit at exactly 80% of the pool.

In TSL, the pool differs from the player's XP in both directions, and companions also sit at 80% of the pool. TSL was not checked in a decompilation.

kjk keeps one XP pool, which the player and every available companion use (`sim::script::xp`). The import sets that pool to the player character's own `Experience`. The player then reaches the next level at the same XP as in the original game. A companion's level comes from its class list, so it does not change. But in kjk every available companion has the party's full XP. That is 25% more than the 80% of the pool that the original game left it with. kjk may therefore offer a companion a level-up soon after the import. The report lists this as approximate.

## The player character

The current player character is in one of three places.

1. While a companion is in control (`PT_CONTROLLED_NP` is 0 or more), the real player character is in `pc.utc`. The current module's `Mod_PlayerList` has the controlled companion's live body.
2. Otherwise, in an autosave, the player is the first entry of `pifo.ifo`'s `Mod_PlayerList`. No `pifo.ifo` in the census has the field `Mod_IsPrimaryPlr`, so the reader cannot look for that flag there.
3. Otherwise, the player is the entry of the current module's `Mod_PlayerList` with `Mod_IsPrimaryPlr` set.

The K1 code confirms this order.

- The game writes `pc.utc` only when control moves from the player character to a companion. It saves the player character to `pc.utc` and removes it from the world. When control moves back, it reads `pc.utc` to make the player character again. It never deletes the file. So after the first switch, every later save has a stale `pc.utc`.
- While a companion is in control, that companion has `IsPC` set and stands in `Mod_PlayerList` and in `pifo.ifo`. The party table keeps its number in `PT_CONTROLLED_NPC`. On a load, the game places the other party members in the world only when no companion is in control.
- A normal load takes the player from the first entry of the current module's `Mod_PlayerList` with `Mod_IsPrimaryPlr` set. It does not read `pifo.ifo` or `pc.utc`.
- The game writes `pifo.ifo` only when the party moves to another module, and copies it into a save only for the autosave made at that moment. A load of that autosave skips the module's `Mod_PlayerList`. It takes the player from `pifo.ifo` instead. This part was inferred from the code's setup and not traced to the end.

Every module archive has a `Mod_PlayerList` with whoever was the player when the party left that module. It can be a companion or a droid the player controlled there.

TSL writes `pc.utc` in every save. K1 writes it only after the first switch to a companion. In the census, 66 K1 saves have it. Two of them are saved on the Leviathan while a companion is in control. The other 64 are later saves with no companion in control.

## Creatures

A creature is a `.utc` file (`availnpcN.utc`, `availpupN.utc` or `pc.utc`), an entry of a `Mod_PlayerList`, or an entry of a `.git`'s `Creature List`. All have the same fields. These are the fields the import uses.

| Field | Type | Seen in companions | Meaning | kjk |
|---|---|---|---|---|
| `Tag` | CExoString | | The creature's tag, such as `carth` | finds the template |
| `FirstName`, `LastName` | CExoLocString | | The name, as a string reference or a typed text | `name` |
| `Conversation` | ResRef | | The creature's dialogue | finds the template |
| `Appearance_Type` | WORD | | A row of `appearance.2da` | `appearance` |
| `PortraitId` | WORD | | A row of `portraits.2da` | `portrait` |
| `Gender` | BYTE | K1 0 or 1, TSL 0 to 4 | A row of `gender.2da` | `gender` |
| `Race` | BYTE | 5 or 6 | A row of `racialtypes.2da`. Race 5 is a droid. | none |
| `SubraceIndex` | BYTE | K1 0 or 1, TSL 0 or 3 | A row of `subrace.2da` | none |
| `IsPC` | BYTE | 0 or 1 | The creature is the player character, or the companion the player controls. Every entry of a `Mod_PlayerList` has 1. | none |
| `ClassList` | List | 1 or 2 entries | Each entry has `Class` (INT, a row of `classes.2da`), `ClassLevel` (SHORT) and, for a Force user, `KnownList0`, the list of known Force powers | `classes`, `level` and `powers` |
| `Str`, `Dex`, `Con`, `Int`, `Wis`, `Cha` | BYTE | 8 to 24 | The six abilities | `abilities` |
| `SkillList` | List | 8 entries | Each entry has `Rank` (BYTE) | `skills` |
| `SkillPoints` | WORD | 0 to 13 | Skill points not yet spent | `unspent` |
| `FeatList` | List | 3 to 49 entries | Each entry has `Feat` (WORD, a row of `feat.2da`) | `feats` |
| `Experience` | DWORD | | The creature's XP | `xp` |
| `HitPoints`, `CurrentHitPoints`, `MaxHitPoints` | SHORT | | See "Hit points" | `max_hp` and `hp` |
| `ForcePoints`, `CurrentForce`, `MaxForcePoints` | SHORT | | See "Force points" | `max_fp` and `fp` |
| `BonusForcePoints` | INT | TSL, 0 or 50 | See "Force points" | none |
| `GoodEvil` | BYTE | 20 to 100 | The alignment, from 0 to 100 | `alignment` |
| `BaseCNPCAlignmen` | CHAR | TSL, 20 to 62 | A companion's base alignment. The label is cut to 16 characters. | `base` |
| `AIState` | INT | K1 0 or 5, TSL 0 to 14 | The companion's AI style | `ai_style` |
| `SWVarTable` | Struct | | The creature's local variables. See "Local variables". | `locals` |
| `Equip_ItemList` | List | 0 to 11 entries | The equipped items. Each struct's id is the slot's bit. | `items`, with `slot` |
| `ItemList` | List | 0 to 3 entries | Items in the creature's own inventory, outside the party's inventory | `items` |
| `XPosition`, `YPosition`, `ZPosition` | FLOAT | | The position, in metres | the leader's position |
| `XOrientation`, `YOrientation` | FLOAT | | The facing as a direction vector | the leader's facing |
| `CreatnScrptFird` | BYTE | K1 0 or 1, TSL always 1 | The creature's spawn script has run | see "What a load runs" |
| `CombatRoundData` | Struct | | The creature's combat round. See "Saves made in combat". | none |

The equipped slots seen are these struct ids: 1 (head), 2 (body armour), 8 (hands), 16 (right hand), 32 (left hand), 128 (left arm), 256 (right arm), 512 (implant), 1024 (belt), 131072 (the creature's own weapon or hide) and, in TSL only, 262144 (the second right-hand weapon).

### Companion feats

TSL's `feat.2da` has a column for each of seven companions: `atton`, `baodur`, `g0t0`, `handmaiden`, `hk47`, `kreia` and `hanharr`. A number from 1 to 254 in a companion's column is the character level at which the companion receives that feat. The number 255 means that the companion may never take the feat. K1's `feat.2da` has no such columns.

The columns of Bao-Dur and the Handmaiden grant Unarmed Specialist I to VIII at levels 2, 6, 10, 14, 18, 22, 26 and 30. Every Jedi class grants the same eight feats at the same levels of that class, in its `<class>_granted` column. The saves show that once one of these two companions has become a Jedi, the original game grants Unarmed Specialist by the level of the Jedi class and not by the companion's column. Bao-Dur at level 17, a Tech Specialist of level 6 and a Jedi Guardian of level 11, has Electrical Strike, which Bao-Dur's column grants at level 13. The same Bao-Dur does not have Unarmed Specialist IV, which the column grants at level 14. The Handmaiden at level 18, a Soldier of level 16 and a Jedi Guardian of level 2, has Echani Strike III from the column at level 17, but not Unarmed Specialist V from level 18. TSL was not checked in a decompilation, so this rule comes from the saves alone.

kjk grants a companion every feat of the companion's column up to the companion's character level. It does so at each level-up and at each load (`sim::levels::Classes::catch_up_companion`). The import brings the save's feats over as they are. The restore then adds the feats of the column that the save lacks, and a later load would add them too. The import's report names the companion and the feats added. In the census, kjk adds feats to Bao-Dur in 36 TSL saves and to the Handmaiden in 11. Each feat added is one of Unarmed Specialist IV to VII. Nine of the 36 Bao-Dur saves are in M4-78's areas, where the import is refused, so the report line shows in the other 38 saves.

### Hit points

A creature's current hit points are `MaxHitPoints + CurrentHitPoints - HitPoints`.

- `HitPoints` is the base the creature's maximum is built on.
- `CurrentHitPoints` is the current value, counted against that base.
- `MaxHitPoints` is the maximum at the time of the save. It includes the Constitution bonus and the toughness feats. It never includes temporary hit points, which a save drops.

As a made-up example, a creature with `HitPoints` 50, `CurrentHitPoints` 30 and `MaxHitPoints` 70 has 50 hit points out of 70. A creature at full health has `CurrentHitPoints` equal to `HitPoints`, so the rule returns its maximum. A K1 player at the very start of the game can have `HitPoints` 0, `CurrentHitPoints` 0 and the full maximum, which is full health too. Reading `CurrentHitPoints` alone would import that player dead.

The K1 code saves `CurrentHitPoints` as the base minus the gap between the maximum and the current hit points. On a load it never reads `MaxHitPoints`. It computes the maximum again and puts the same gap below it. The code has no subrace, race or appearance term in any of these steps. The same rule is therefore right for Wookiees and beasts.

The census checked the rule on every creature. At full health, every creature has `HitPoints` equal to `CurrentHitPoints`, so the rule returns exactly its maximum. This is true for Wookiees (`SubraceIndex` 1: Zaalbar, Hanharr and the Wookiees of Kashyyyk) and for beasts (`SubraceIndex` 2). Dead creatures come out at exactly -11.

`SubraceIndex` is not the same field as `Subrace`. `Subrace` is a CExoString, and it is empty in almost every creature. In TSL, `SubraceIndex` 3 is Bao-Dur. Entries of `Mod_PlayerList` always have `SubraceIndex` 0.

### Force points

A creature's current Force points follow the same rule: `MaxForcePoints + CurrentForce - ForcePoints`.

In the K1 code, the maximum is 0 for a droid and for a creature with no Jedi class. For the player character, it is also 0 when the last class in the class list is not a Jedi class. Otherwise the game goes through `LvlStatList`, which records the Force points gained at each level. For each level with Force points, it adds those points plus the Wisdom and Charisma bonuses, and at least 1. For any other creature, the maximum is `ForcePoints` plus the level times the Wisdom and Charisma bonuses. Both add 40 for feat 116 and 50 for a Jedi Consular under one effect. On a load, the game computes the maximum again and keeps the saved gap below it, as for hit points. A creature with a maximum of 0 has 0 Force points. Such creatures have stray values in `CurrentForce`, up to several thousand, so the import must check `MaxForcePoints` first.

K1 has no `BonusForcePoints` field. TSL's creatures have it as an INT. In the census it is 0 to 99 on the player character and 50 on Visas Marr. Whether TSL's `MaxForcePoints` already counts it was not settled, because TSL was not checked in a decompilation. The import takes `MaxForcePoints` as the maximum and does not add `BonusForcePoints` to it. This is safe, because the saved maximum is the maximum the game showed at the time of the save.

### Local variables

The local variables of a creature, a placeable, a door, a trigger, an area and a module are in a struct named `SWVarTable`.

| Field | Type | Seen | What it is |
|---|---|---|---|
| `BitArray` | List of structs with `Variable` (DWORD) | K1 3 entries, TSL 5 entries | The local booleans, 32 to an entry |
| `ByteArray` | List of structs with `Variable` (BYTE) | K1 8 entries, TSL 32 entries | The local numbers, one byte each |

So K1 has 96 local booleans and 8 local numbers for each object. TSL has 160 booleans and 32 numbers.

Boolean number `i` is bit `i % 32` of entry `i / 32`, counted from the lowest bit. This is the opposite of the global booleans. The K1 code works this way, and kjk's `local_boolean_read` uses the same order. The K1 code reads at most 3 entries of `BitArray` and 8 of `ByteArray`.

A script's `GetLocalNumber` reads the byte as a number from 0 to 255. `SetLocalNumber` accepts only -128 to 127 and ignores any other value. So a script that stores -2 reads back 254. kjk already behaves this way.

In the K1 code, `GetLocalBoolean` returns the masked bit itself, not 0 or 1. For example, boolean 5 reads as 32 when it is set.

Objects also have a `VarTable` list for named local variables. It is empty in every save of the census.

### Effects

A creature's effects are in its `EffectList`. Each effect has its type, its subtype, its creator and its parameters. The plan's section "Characters" describes which effects the import keeps.

## Items

An item in `inventory.res`'s `ItemList`, a creature's `Equip_ItemList` or `ItemList`, a placeable's `ItemList` or a store's lists is a full item instance. It has no template name. These are the fields the import uses.

| Field | Type | Game | Seen | Meaning | kjk |
|---|---|---|---|---|---|
| `Tag` | CExoString | both | 6 to 27 characters | The item's tag. In nearly every item it equals the template's name. | finds the template |
| `BaseItem` | INT | both | K1 0 to 91, TSL 0 to 103 | A row of `baseitems.2da` | checks the template |
| `LocalizedName` | CExoLocString | both | | The item's name | the report |
| `StackSize` | WORD | both | 1 to 166 | The number of items in the stack | `stack` |
| `Charges`, `MaxCharges` | BYTE | both | 0 to 50 | The charges left and the maximum | `charges` |
| `Plot` | BYTE | both | 0 or 1 | A plot item | `plot` |
| `Dropable` | BYTE | both | always 1 | The item can be dropped | `droppable` |
| `Identified` | BYTE | both | always 1 | The item is identified | `identified` |
| `NonEquippable` | BYTE | both | K1 0 or 1, TSL always 0 | The item cannot be equipped | `non_equippable` |
| `Stolen` | BYTE | both | 0 or 1 | The item was stolen | none |
| `NewItem` | BYTE | both | 0 or 1 | The inventory marks the item as new | none |
| `Upgrades` | DWORD | K1 | a bit mask. Always 0 in TSL. | One bit for each fitted upgrade | `upgrades` |
| `UpgradeSlot0` to `UpgradeSlot5` | INT | TSL | -1 or a row | The upgrade fitted in each slot, as a row of `upgrade.2da`, or -1 for an empty slot | `fitted` |
| `UpgradeLevel` | BYTE | TSL | 0 to 4 | The item's upgrade level | none |
| `PropertiesList` | List | both | up to 38 entries | The item's properties | compared with the template |
| `Cost`, `AddCost` | DWORD | both | | The price | compared with the template |
| `ModelVariation`, `BodyVariation`, `TextureVar` | BYTE | both | | The item's look | compared with the template |

Every item in an inventory has its position at 0 and its orientation at `(1, 0, 0)`. `DELETING` is always 0.

## Module.ifo

Each module archive has a `Module.ifo`. Most of its fields copy the module's own `module.ifo` from the game files. These fields have saved state.

| Field | Type | Seen | What it is | kjk |
|---|---|---|---|---|
| `Mod_PlayerList` | List | 1 or 2 entries | The player character when the party left the module, or now in the current module. Each entry is a full creature. It also has `Mod_IsPrimaryPlr` (BYTE), `Mod_FirstName`, `Mod_CommntyName` and `ObjectId`. | see "The player character" |
| `EventQueue` | List | K1 up to 6, TSL up to 31 entries | Pending events, such as delayed script commands. See "The event queue". | not brought over, counted in the report |
| `SWVarTable` | Struct | | The module's local variables | `module_locals` |
| `Mod_Tokens` | List | up to 10 entries | Custom dialogue tokens, each with `Mod_TokensNumber` (DWORD) and `Mod_TokensValue` (CExoString) | kjk's custom tokens |
| `Mod_StartYear` to `Mod_StartMiliSec`, `Mod_PauseDay`, `Mod_PauseTime`, `Mod_Transition` | various | | The game's calendar and clock | not brought over |
| `Mod_DawnHour`, `Mod_DuskHour`, `Mod_MinPerHour` | BYTE | | The day's length | not brought over |
| `Mod_NextObjId0`, `Mod_NextCharId0` | DWORD | | The next object ids the game will use | not brought over |
| `Mod_IsSaveGame` | BYTE | always 1 | Marks a saved module | none |

`Creature List` and `VarTable` are always empty. The structs of `Mod_PlayerList` have the struct id `0xBEAD`. The structs of `EventQueue` have `0xABCD`.

### The event queue

The K1 code saves the module's whole queue of pending events in `EventQueue`, in queue order. Each entry has these fields.

| Field | Type | What it is |
|---|---|---|
| `Day`, `Time` | DWORD | The game's day and time when the event is due |
| `ObjectId` | DWORD | The object the event is for |
| `CallerId` | DWORD | The object that made the event |
| `EventId` | DWORD | The kind of event |
| `EventData` | Struct | The event's data. Its layout depends on `EventId`. |

A delayed or assigned script command (`DelayCommand` or `AssignCommand`) has `EventId` 1. Its `EventData` is a frozen script. It has `CodeSize` (INT), `Code` (VOID, the whole compiled script), `CRC`, `InstructionPtr` and `SecondaryPtr` (INT), `Name` (CExoString), `StackSize` (INT) and a `Stack` struct with the script's stack. The K1 code knows these other kinds.

- 4 removes an object from the area.
- 5 and 14 apply and remove an effect.
- 8 and 19 are about a Force power or spell.
- 9 tells a creature that it was attacked in melee.
- 10 is a signal to a script (`SignalEvent`).
- 15 and 21 contain the data of a combat attack.
- 17 makes a body bag.
- 18 is a forced action.
- 20, 22, 24, 26 and 27 are other kinds that the census never saw.

On a load, the K1 code puts the saved events back in their order, with their saved times. It drops forced actions (`EventId` 18). When the party leaves a module, the game empties the queue. The events of the module the party left stay only in that module's kept archive. They run when the party returns there.

The census found these kinds:

- `EventId` 1 in 1,404 K1 and 1,180 TSL events;
- `EventId` 5 in 8 K1 and 218 TSL events;
- `EventId` 11 in 32 K1 and 12 TSL events, always without `EventData`.

188 K1 saves and 117 TSL saves have at least one event in some module. 54 saves have an event in the current module.

kjk cannot resume another engine's script stack. The import therefore does not bring events over, and the report counts them.

### What a load runs

The K1 code runs these scripts when the player loads a save.

1. The module's load script (`Mod_OnModLoad`). The game queues it on every load of a module, from a save or not.
2. The module's entry script (`Mod_OnClientEntr`) for the player character. When the player character is dead, the module's death script follows.
3. The area's entry script (`OnEnter` in the `.are`) for the player character only. Inside it, `GetLoadFromSaveGame` returns 1.
4. The saved events, each when its time comes.

The game never runs a saved creature's spawn script again. The creature's `CreatnScrptFird` field records that the spawn script ran. A creature from a save that lacks the field counts as spawned too. The saved creatures also get no area entry script. Heartbeat scripts go on as before.

`GetLoadFromSaveGame` returns 1 from the moment the player loads a save from the load menu or with the quickload key. The flag goes back to 0 when the game places the player character in the area. The area's entry script keeps the value the flag had when the event was queued. Whether the flag is still 1 when the module's load script and entry script run was not settled.

A fresh first entry into a module runs the scripts in this order: an area entry script for every creature, the module's load script, the module's entry script, the area's entry script for the player character, and then each creature's spawn script on its first update. When the party returns to a kept module during play, the game follows the same path as a load, but `GetLoadFromSaveGame` returns 0.

The K1 code never runs `Mod_OnModStart`, as far as a search of the code found. Whether companions in the party get an area entry script on a load was not settled.

## The area state (.git)

The `.git` in a module archive is the area's current state. These are its parts.

| Field | Type | What it is |
|---|---|---|
| `Creature List` | List | Every creature in the area now. K1 up to 41, TSL up to 147. |
| `Door List` | List | Every door. A door the party bashed open stays in the list with `CurrentHP` at 0 or less. |
| `Placeable List` | List | Every placeable, with its `ItemList` |
| `TriggerList` | List | Every trigger, with its local variables |
| `Encounter List` | List | Every encounter, with `Active`, `Exhausted` and its spawn counts |
| `StoreList` | List | Every store, with its stock |
| `WaypointList`, `SoundList`, `CameraList` | List | Waypoints, sounds and cameras |
| `List` | List | Items lying on the floor. K1 up to 49. Always empty in TSL. |
| `AreaEffectList` | List | Always empty |
| `AreaProperties` | Struct | The area's changeable properties. See below. |
| `AreaMap` | Struct | The explored part of the area's map. See below. |
| `SWVarTable` | Struct | The area's own local variables |
| `CurrentWeather`, `WeatherStarted` | BYTE | The weather |

Saved objects have no template name. A creature, door, placeable or trigger has its tag, position and full current state.

### Area properties

`AreaProperties` has these fields:

- `Unescapable` (BYTE), and TSL's `DisableTransit` (BYTE);
- `RestrictMode` (BYTE);
- the music: `MusicDay`, `MusicNight`, `MusicBattle` and `MusicDelay` (INT);
- the ambient sound: `AmbientSndDay`, `AmbientSndNight`, `AmbientSndDayVol` and `AmbientSndNitVol` (INT);
- `SunFogColor` (DWORD);
- the stealth XP: `StealthXPEnabled`, `StealthXPCurrent`, `StealthXPMax` and `StealthXPLoss`;
- `TransPending`, `TransPendNextID` and `TransPendCurrID` (BYTE).

The `.git` has the current value of `Unescapable`. The `.are` in the same archive keeps the value from the game files.

The K1 code works like this. A script's `SetAreaUnescapable` changes only the current area's flag in memory. A save writes that flag into the `.git`'s `AreaProperties`. The save copies the `.are` unchanged from the version the game loaded. On a load, the game reads the `.are` first and then lets the `.git`'s value replace it. A fresh area's `.git` from the game files has no `AreaProperties`, so the `.are`'s value counts there.

The census agrees.

- In K1, 163 module archives have `Unescapable` 1 in the `.git` and 0 in the `.are`.
- In TSL, 169 archives have `Unescapable` 1 in the `.git` and 0 in the `.are`, and 57 have 0 in the `.git` and 1 in the `.are`.
- TSL's `DisableTransit` behaves the same way in the census. 115 TSL `.are` files have no `DisableTransit` at all. TSL was not checked in a decompilation.

### The area map

`AreaMap` has `AreaMapResX` (INT), `AreaMapResY` (INT), `AreaMapDataSize` (DWORD) and `AreaMapData` (VOID).

In the K1 code, the map's width `w` is the `.are`'s `MapResX`, at most 88. A `MapResX` of 0 also counts as 88. The height `h` is `w × 0.58181816`, rounded down and at least 1. That factor is 256 / 440, the map image's height divided by its width.

- The explored cells form a grid of `(w + 1) × (h + 1)` bits.
- Cell `(x, y)` is bit number `(w + 1) × y + x`.
- The bits are in 32-bit words, and the lowest bit of each word comes first.
- The game keeps `(w + 1) × (h + 1) / 32 + 1` words, rounded down before adding 1. `AreaMapDataSize` is that number times 4.
- Every update of the game marks the cells around each party member as explored.

The game saves `AreaMap` only when the area has a map. On a load it uses the saved bits only when the saved width, height and word count all equal what it computes from the `.are`. Otherwise the area starts unexplored.

The census agrees with all of this for K1. In TSL, the census shows `AreaMapResY` equal to `AreaMapResX / 2` in every map, with the same grid of `(w + 1) × (h + 1)` bits. An area with `ResX` and `ResY` 1 and 4 bytes of data has an empty map. 38 K1 and 60 TSL `.git` files have no `AreaMap`.

kjk's explored grid (`sim::fog`, `Chart::new`) is `w` by `h` cells. That is one column and one row smaller than the game's grid. kjk also uses the K1 rule for the height in TSL, while TSL uses `w / 2`.

### Saves made in combat

Every creature has a `CombatRoundData` struct and a `CombatInfo` struct. The K1 code fills `CombatRoundData` only while the creature's combat round has started. Then it has `RoundStarted`, `Engaged`, `RoundPaused`, `Timer`, `RoundLength`, the attack lists and other fields. On a load, the game restores the round when `RoundStarted` is 1.

The K1 code has no rule against saving in combat that a search found. A check in the menus that open the save screen cannot be ruled out.

`RoundStarted` is 1 on 63 K1 creatures and 83 TSL creatures in the census. The section "Special cases among the downloads" names saves where the player character or creatures of the current module are in a combat round.

## The area (.are)

The `.are` in a module archive is the area's static data, as the game loaded it from the game files. The import uses it only to compare with the `.git` and to check the map's size.

## repute.fac

`repute.fac` has `FactionList` and `RepList`.

- `FactionList` has one struct for each faction, with `FactionName` (CExoString), `FactionGlobal` (WORD) and `FactionParentID` (DWORD, always `0xFFFFFFFF`). K1 saves have 21 factions.
- `RepList` has one struct for each pair of factions, with `FactionID1`, `FactionID2` and `FactionRep` (DWORD). `FactionRep` is from 0 to 100. K1 saves list 405 to 407 of the 441 pairs.

## Autosaves

An autosave has `PCAUTOSAVE` 1 in `savenfo.res`. The census has 3 K1 and 4 TSL autosaves. They have no `SAVEGAMENAME` and no `Screen.tga`. They name a loading screen in `SCREENSHOT` instead.

The K1 code makes an autosave when the party moves into a module whose row in `modulesave.2da` asks for one. The destination module often has no archive in the autosave yet. The player is in `pifo.ifo`, and the player's position is the position in the previous module.

`AUTOSAVEPARAMS` has these fields:

- `STARTWAYPOINT` (CExoString), the waypoint where the party arrives. The K1 code uses it unless it is `*`.
- `MOVIE1` to `MOVIE6` (CExoString), the movies that play before the module. They are empty when there are fewer.
- `LOADMUSIC` (CExoString), the music of the loading screen.
- `TIME_YEAR`, `TIME_MONTH`, `TIME_DAY`, `TIME_HOUR`, `TIME_MINUTE`, `TIME_SECOND`, `TIME_MILLISECOND`, `TIME_PAUSEDAY` and `TIME_PAUSETIME`, the game's calendar and clock.
- `STATUSSUMMARY`, a struct with the messages and sounds that wait to be shown.

In the census, all 3 K1 autosaves name a waypoint in `STARTWAYPOINT`. All 4 TSL autosaves leave it empty. `MOVIE1` to `MOVIE6` are empty in all 7.

## Mods

The game writes every global from its `globalcat.2da` into the save. A mod that adds globals adds rows to `globalcat.2da`. The global names in a save therefore show which mods were installed when the save was made.

### TSLRCM

These facts come from TSLRCM's Steam Workshop copy (item 485537937). Its Deadly Stream installer is an Inno Setup program that could not be unpacked on the machine used.

- TSLRCM adds 67 globals and removes none.
  - 4 booleans: `262TEL_Hand_Send`, `CUT_BAO_G0T0_3`, `CUT_DXUN_REPAIR` and `CUT_HK47_VS_HK50`.
  - 63 numbers: `000_Atton_Forms`, `000_Atton_Learn`, `000_Bao_Learn`, `000_Bao_Mand_PC`, `000_Before_Visas_Trn`, `000_Chano_Dead`, `000_Clans_Gath`, `000_Disciple_Found`, `000_Duel_Fail_2`, `000_Hand_Jedi_Align`, `000_HK47_Memory`, `000_HK_50_Encounter`, `000_HK_Part`, `000_HK_Torture`, `000_Kaevee_Dead`, `000_Lairgrek_Dead`, `000_Mand_Dead`, `000_Mira_Forms`, `000_Mira_Learn`, `000_Remote_Dead`, `000_SkillBest_lvl`, `000_SkillWorst_lvl`, `000_T1N1_Dead`, `000_T3_Astro_Fix`, `000_Visas_Forms`, `000_Visas_Learn`, `003_Bao_FightTech`, `003_Bao_Forms`, `003_Bao_Techn`, `003_Bao_Training`, `003_Mand_Ship`, `003_Mand_Trg`, `003_PC_Died_Vis`, `003_Visas_Training`, `003_Visas_Trn_Won`, `201TEL_HK50_Spawn`, `262_Sis_Dead`, `262TEL_HK_Factory`, `262TEL_Sis_Stun`, `298TEL_Droid_Cut`, `299TEL_HK50_Core`, `299TEL_HK51_Active`, `299TEL_HK51_Core`, `300_zbyl_refix`, `301_Bao_Tienn`, `301NAR_HK_Spawn`, `303NAR_HK_Spawn`, `306NAR_Zhug`, `401_DXN_Repair`, `501OND_HK_Spawn`, `503_INF_Visa`, `512OND_Bst`, `512OND_Citi`, `512OND_Salv`, `512OND_Thug`, `601DAN_Battle_Start`, `601DAN_Door_Chose`, `601DAN_HK50_Spawn`, `650DAN_Masters_Dead`, `903_Atton_Sion`, `906_Atton_Free`, `906_HandDisc_Free` and `906_Visas_Free`.
- TSLRCM adds 9 modules: `012ebo`, `225tel`, `235tel`, `298tel`, `299tel`, `307nar`, `350nar`, `908mal` and `909mal`.
- TSLRCM ships 85 module archives. 9 of them are its new modules, and the other 76 replace the game's own archives. It leaves these 6 of the game's modules alone: `211tel`, `371nar`, `421dxn`, `505ond`, `510ond` and `603dan`.
- It also ships its own `modulesave.2da`, in its `override` folder.

Older TSLRCM versions add fewer globals. The FlorianGG TSL saves have 66 of the 67, without `000_Disciple_Found`. The sliplow saves have 50 of them. All the saves with M4-78EP's globals also lack `000_Disciple_Found`, while the owner's Peragus saves, made without M4-78EP, have it. Either those players had an older TSLRCM, or M4-78EP installs its own copy of `globalcat.2da` that is based on an older TSLRCM. This was not checked in M4-78EP's files.

### M4-78EP

M4-78EP's installer could not be unpacked on the machine used, so these facts come from the 67 saves that have its globals. They are the 65 saves of file 764 and the owner's 2 Telos saves.

- M4-78EP adds 68 globals beyond TSLRCM's. Most of them do not start with `800DRO_`.
  - 1 boolean: `801DRO_FIRST_ENTER`.
  - 67 numbers: `000_Kaah_Dead`, `000_M478_Army`, `000_M478_Found`, `000_T3_worked`, `000_Vash_Dead`, `221_Droid_Pet`, `705KOR_CUTSCENE`, `800_ENV_open`, `800_partsquest`, `800_rapidtransit`, `800_Telos_Fuel`, `800DRO_M478_Active`, `802_c2dead`, `802_InfoUnit`, `802_SithDroid_Quest`, `802DRO_3Items`, `802DRO_GasLeak`, `803_ans1`, `8045_Alt`, `804_DesDead`, `804_Export_Bad`, `804_holo`, `804_I101`, `804_I101_lie`, `804_Loading`, `804_missdro`, `804_missdro_q`, `804_Persuaded`, `804_RDdead`, `804_RoboZombie`, `804_RougeEmpl`, `804_Rumour`, `804_Telos_Export`, `804DRO_mtn_scene`, `804DRO_PartFound`, `805_M4_status`, `805_mute`, `809DRO_IS18_Talk`, `DESdone`, `env_quest01`, `I101_know`, `k_powercore_check`, `M478_Cons_report`, `M478_Console_01`, `M478_Console_03`, `M478_Console_40` to `M478_Console_44`, `M478_Console_51` to `M478_Console_54`, `M478_Console_56`, `M478_Console_57`, `M478_Console_59`, `M478_HiddenEnding`, `RD_done`, `Station1` to `Station4`, `TesterDied`, `TesterDone`, `TestFight` and `TestingAccess`.
- The saves visit 9 modules that neither the game nor TSLRCM has: `801dro` to `809dro`. The unmodded `modulesave.2da` already has rows for `801dro` to `807dro`.
- The global `705KOR_CUTSCENE` suggests a module `705kor`. No save visits a module named `703kor` or `705kor`, so M4-78EP's other modules are not known.

### K1CP

These facts come from K1CP 1.10.0's `changes.ini`.

- K1CP 1.10.0 adds one global, the boolean `K1CP_XOR_SPAWNED`. Older versions add none, so they cannot be seen in a save.
- It adds no module.
- It installs 95 whole module archives in place of the game's own. Its patch steps then change 62 `.git`, `.are` and `.ifo` files and many scripts, dialogues and templates inside them. So the placements of those modules can differ from the unmodded game.

The 221 saves of file 2180 have the unmodded global list. They were therefore made with a K1CP older than 1.10.0.

Phase 6 found another sign of K1CP that every version leaves. K1CP names its own scripts and templates, and the tags of the objects it adds, with the prefix `cp_`, such as the tag `cp_ebo41_wallcmp`. A module that a save keeps names these in its `Module.ifo`, `.git` and `.are` when the save's game had K1CP's version of that module. So a save older than 1.10.0 shows K1CP when one of its kept modules names a resource or a tag that starts with `cp_`.

- 199 of the 221 saves of file 2180 show K1CP this way. The other 22 keep no module that names one.
- No save of the other K1 collections names a `cp_` resource or tag.
- kjk's install shows K1CP by the `cp_` scripts in its override folder.

### K1R

These facts come from K1R 1.2's archive.

- K1R renames 6 rows of `globalcat.2da`: rows 940, 941, 943, 944, 945 and 956 become `UNK_PUZM_STATE`, `UNK_PUZM_TALK`, `UNK_PUZS_STATE`, `UNK_PUZS_TALK`, `UNK_PUZB_TALK` and `UNK_PUZB_DONE`. A K1R save therefore lacks the game's `UNK_PUZG_DONE`, `UNK_PUZD_FINAL`, `UNK_PUZD_STATE`, `UNK_PUZE_FINAL`, `UNK_PUZE_STATE` and `UNK_PUZF_FINAL`.
- K1R adds 53 globals.
  - 30 booleans: `k1r_armor_carth`, `K1R_CALO_SINGLE`, `K1R_DUAN_DRUNK`, `K1R_DUAN_SLEEP`, `K1R_FIZ_DONE`, `K1R_HEAT_QUESTION`, `K1R_HURKA_GO`, `K1R_Hurka_stand`, `K1R_HURKA_TRICK`, `K1R_JUH_CAND`, `K1R_KOR_DONE`, `K1R_KORR_DROIDS`, `K1R_MAN_HUKTA_MAD`, `K1R_MAN_SBASE_START`, `K1R_MECH_ID`, `k1r_paz_cutscene`, `k1r_paz_matchwon`, `k1r_paz_orgrep`, `K1R_POWER_CELL`, `K1R_PRIS_ESCAPED`, `K1R_Seen_Heat`, `K1R_SWOOPCHECK`, `K1R_SWOOPTALK`, `K1R_TAR_ARM_PLOT_DONE`, `K1R_TAR_ARM_PRTY_DONE`, `K1R_TAR_ARM_SARN_TALK`, `K1R_TAR_ARM_YUNG_TALK`, `K1R_TAR_INTERR`, `K1R_THERMAL_SEC` and `K1R_VIGLO_DRUNK`.
  - 20 numbers: `K1r_DuVig_Drunk`, `K1R_Hukta_Ambush`, `K1R_HURKA_STATE`, `k1r_inprelim`, `k1r_Isa_state`, `K1R_JOLEE_FIGHT`, `K1R_Paz_Beaten`, `k1r_paz_chadra`, `k1r_paz_comnum`, `k1r_paz_conts`, `k1r_paz_defconts`, `k1r_paz_prelim`, `k1r_paz_speconts`, `k1r_paz_totconts`, `k1r_pazprelimwon`, `k1r_paztourney`, `K1R_PKOR_GREN`, `K1R_SUNRY_REC`, `K1R_TAR_BASE_SAR_DEAL` and `K1R_TAR_BASE_YUN_DEAL`.
  - 1 location: `K1R_SMRE_LOC`.
  - 2 strings: `k1r_paz_pot` and `k1r_paz_winner`.
- K1R installs 41 whole module archives. Three of them are new modules: `tar_m03ac`, `stunt_56b` and `k1r_paztourney`. It patches 24 module archives, among them the game's own `tar_m10ab`.

The owner's damaged K1 quicksave matches K1R 1.2 exactly: it has the 53 added globals, the 6 renamed ones, and lacks the 6 the renaming removes. The single saves of files 1667 and 771 have an older K1R. They have `K1R_CRA_CRYST`, and their `K1R_JOLEE_FIGHT` is a boolean.

### Which version of a module the save's game had

A save's game can have a mod and still keep the original version of a module. This happens when the player visited the module before installing the mod. The game then loads the module's saved state and never reads the mod's version. The global names show only that the game had the mod, so phase 6 looks at each kept module's `.git` as well.

A mod that replaces a module often puts new doors, placeables, waypoints, stores and encounters where the original game has none. These objects do not move. When the save's game had the mod's version of the module, they stand in the save's `.git` at the mod's places. When it had the original version, they are not there.

- Over the public saves, a module of the mod's version has at least 85% of these objects at their places.
- A module of the original game, or of an older version of the mod, has at most 40% of them.
- The import counts a module as the mod's version when at least half of them stand at their places.
- Triggers are left out of this count, because many scripts destroy their trigger once it fires.
- A module where the mod put no such object counts as the mod's version when the save's globals show the mod.

### Where an object's tag comes from

A `.git` entry has a `Tag` field, but the game does not always use it. Only a waypoint takes its tag from the module's `.git` entry, and in KOTOR 2 a door does too. Every other object takes its tag from its template, whatever its entry writes. To compare a save's objects with the original game's placements, the import therefore reads the tag from the `.git` entry only for waypoints, and for doors in KOTOR 2. For every other object it compares the template and the place.

## Special cases among the downloads

The plan asked for five kinds of save. The census found each of them. "File 2180" means the folder `K1CP + All Romances LS Female Saves` inside Deadly Stream file 2180. The other collections have their save folders at the top.

| Case | Save | What it has |
|---|---|---|
| K1 on the Leviathan, with a companion in control | File 2180, `000160 - Game159` and `000161 - Game160` | `lev_m40aa`, `PT_CONTROLLED_NP` 5 (Juhani), no party members, a `pc.utc` with the real player character |
| TSL, Atton's section on Nar Shaddaa | sliplow, `000036 - Game35` | `306nar`, `PT_CONTROLLED_NP` 0 (Atton), no party members. It is also saved in combat. |
| | sliplow, `000049 - Game48` | `351nar`, Atton in control, Visas Marr in the party and leading it |
| | file 764, `000097 - Game96` | `301nar`, Atton in control, with T3-M4 and Mira in the party |
| | sliplow, `000001 - AUTOSAVE` | An autosave in `307nar`, one of TSLRCM's modules |
| | sliplow, `000039 - Game38` | `305nar`, Mira in control (`PT_CONTROLLED_NP` 7) |
| A companion leads the party | file 74, `000003 - Game2` | `end_m01aa`, Trask leads |
| | file 74, `000095 - Game94` | `tar_m04aa`, Mission leads in solo mode |
| | file 764, `000100 - Game99` | `401dxn`, Kreia leads |
| | sliplow, `000002 - Game1` and `000003 - Game2` | `351nar`, a companion leads |
| | the owner's K1 save `000002 - Game1` | The Endar Spire, a companion leads |
| Made in combat | file 2180, `000104 - Game103` | `kas_m24aa`, five creatures of the current module in a combat round, Jolee among them |
| | file 2180, `000100 - Game99` | `kas_m22ab` |
| | sliplow, `000036 - Game35` | `306nar`, the Twin Suns in a combat round |
| | sliplow, `000039 - Game38` | `305nar`, Mira, whom the player controls, and Hanharr in a combat round |
| | file 76, `000079 - Game78` | `403dxn` |
| A delayed command in the event queue | file 2180, `000002 - Game1` | `end_m01aa`, 2 events in the current module |
| | file 2180, `000109 - Game108` | `manm26ad`, 4 events in the current module |

Pending events are common. 54 saves have at least one in the current module. Many more have one only in a module the party has left.

Solo mode (`PT_SOLOMODE` 1) appears in 1 K1 save and 6 TSL saves. Two of them are file 74's `000095 - Game94` and file 764's `000094 - Game93`, which is in `306nar`.

## Where other sources are wrong

- **KotOR.js** (`CreatureStatsService.getHP`) uses `HitPoints + CurrentHitPoints` for creatures of subrace 1 (Wookiee) and 2 (beast). The K1 code has no such case, and the census shows the general rule is right for those creatures. With the KotOR.js rule, a Wookiee or a beast at full health has about twice its maximum.
- **kjk's map exploration** (`sim::fog`) uses a grid one column and one row smaller than the game's, and the K1 height rule for TSL. Its comment says the grid is `AreaMapResX` by `AreaMapResY` cells, but the game's grid is one larger in each direction.
- **The earlier research passes for the plan** were wrong in these places:
  - K1R does not add `tar_m10ab`. That module is the game's own, and K1R only patches it. K1R's new modules are `tar_m03ac`, `stunt_56b` and `k1r_paztourney`.
  - Most of M4-78EP's globals do not start with `800DRO_`. Its modules seen in saves run from `801dro` to `809dro`, not to `807dro` or `811dro`.
  - TSLRCM adds 67 globals, not about 40.
