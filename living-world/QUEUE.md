# Living World — Module Execution Queue

Status legend:
- `[ ]` Ready for OpenCode (scene dump exists)
- `[~]` In progress
- `[x]` Completed & validated (awaiting or passed Neon review)
- `[!]` Flagged (`needs-neon-review`)
- `[wait]` Blocked on M3 Scene Dumper

---

## Pilot Batch (Milestone M4)

| Status | Game | Module | Area Name | Notes |
|---|---|---|---|---|
| `[x]` | `k1` | `tar_m02ae` | Taris — Upper City Cantina | Primary vertical slice (40 NPCs). Choreography validated OK, 0 warnings; 13 active, 2 pairs. Pixel-level visual QA pending Neon. |
| `[x]` | `k1` | `tar_m03aa` | Taris — Lower City | Street life, guards, mechanics. Choreography validated OK, 0 warnings; 3 guard posts. Pixel-level visual QA pending Neon. |
| `[x]` | `k1` | `danm13` | Dantooine — Jedi Enclave | Meditating Jedi, shop owners, courtyard pair. Choreography validated OK, 0 warnings; 8 active, 1 pair. Pixel-level visual QA pending Neon. |

## Batch 2 - KOTOR 1 full sweep (text-only pass)

All remaining KOTOR 1 modules with at least one [ELIGIBLE] NPC, from the full
`living-world dump k1` run. The three pilot modules above are already done. Modules
with zero eligible NPCs were skipped and are not listed here.

| Status | Game | Module | Area Name | Notes |
|---|---|---|---|---|
| `[x]` | `k1` | `danm14aa` | Dantooine - Courtyard | Choreographed (1 eligible). Validator OK, 0 warnings; 1 active, 21 locked or non-humanoid. Text-only batch, screenshots skipped. |
| `[x]` | `k1` | `danm14ab` | Dantooine - Matale Grounds | Choreographed (4 eligible). Validator OK, 0 warnings; 4 active, 11 locked. Text-only batch, screenshots skipped. |
| `[x]` | `k1` | `danm14ac` | Dantooine - Grove | Choreographed (5 eligible). Validator OK, 0 warnings; 3 active, 20 locked. Text-only batch, screenshots skipped. |
| `[x]` | `k1` | `danm14ad` | Dantooine - Sandral Grounds | Choreographed (5 eligible). Validator OK, 0 warnings; 5 active, 1 pair. Text-only batch, screenshots skipped. |
| `[x]` | `k1` | `danm14ae` | Dantooine - Crystal Cave | Choreographed (1 eligible). Validator OK, 0 warnings; 0 active (corpse left to the engine), 9 do_not_touch. Text-only batch, screenshots skipped. |
| `[x]` | `k1` | `danm15` | Dantooine - Ruins | Choreographed (1 eligible). Validator OK, 0 warnings; 0 active (corpse left to the engine), 5 do_not_touch. Text-only batch, screenshots skipped. |
| `[x]` | `k1` | `danm16` | Dantooine - Sandral Estate | Choreographed (1 eligible). Validator OK, 0 warnings; 1 active, 16 locked. Text-only batch, screenshots skipped. |
| `[x]` | `k1` | `end_m01aa` | Endar Spire - Command Module | Choreographed (5 eligible). Validator OK, 0 warnings; 5 active, 21 locked, 1 pair. Text-only batch, screenshots skipped. |
| `[x]` | `k1` | `end_m01ab` | Endar Spire - Starboard Section | Choreographed (3 eligible). Validator OK, 0 warnings; 3 active, 7 locked. Text-only batch, screenshots skipped. |
| `[x]` | `k1` | `kas_m22aa` | Kashyyyk - Czerka Landing Port | Choreographed (15 eligible). Validator OK, 0 warnings; 16 active, 1 pair, 0 locked. Text-only batch, screenshots skipped. |
| `[x]` | `k1` | `kas_m22ab` | Kashyyyk - The Great Walkway | Choreographed (5 eligible). Validator OK, 0 warnings; 5 active, 1 trio. Text-only batch, screenshots skipped. |
| `[x]` | `k1` | `kas_m23aa` | Kashyyyk - Village of Rwookrrorro | Choreographed (1 eligible). Validator OK, 0 warnings; 1 guard post, 14 script-locked. Text-only batch, screenshots skipped. |
| `[x]` | `k1` | `kas_m23ab` | Kashyyyk - Woorwill's Home | Choreographed (2 eligible). Validator OK, 0 warnings; 2 active, 1 pair. Text-only batch, screenshots skipped. |
| `[x]` | `k1` | `kas_m23ac` | Kashyyyk - Worrroznor's Home | Choreographed (1 eligible). Validator OK, 0 warnings; 1 active, 0 locked. Text-only batch, screenshots skipped. |
| `[x]` | `k1` | `kas_m23ad` | Kashyyyk - Hall of the Chieftain | Choreographed (9 eligible). Validator OK, 0 warnings; 9 active, 0 locked. Text-only batch, screenshots skipped. |
| `[x]` | `k1` | `kas_m24aa` | Kashyyyk - Upper Shadowlands | Choreographed (4 eligible). Validator OK, 0 warnings; 4 active, 25 locked. Text-only batch, screenshots skipped. |
| `[x]` | `k1` | `kas_m25aa` | Kashyyyk - Lower Shadowlands | Choreographed (5 eligible). Validator OK, 0 warnings; 5 active. Text-only batch, screenshots skipped. |
| `[x]` | `k1` | `korr_m33aa` | Korriban - Dreshdae | Choreographed (6 eligible). Validator OK, 0 warnings; 6 active, 24 locked. Text-only batch, screenshots skipped. |
| `[x]` | `k1` | `korr_m33ab` | Korriban - Sith Academy Entrance | Choreographed (2 eligible). Validator OK, 0 warnings; 2 active. Text-only batch, screenshots skipped. |
| `[x]` | `k1` | `korr_m35aa` | Korriban - Sith Academy | Choreographed (3 eligible). Validator OK, 0 warnings; 3 active, 33 locked. Text-only batch, screenshots skipped. |
| `[x]` | `k1` | `korr_m36aa` | Korriban - Valley of Dark Lords | Choreographed (3 eligible). Validator OK, 0 warnings; 3 active, 11 locked. Text-only batch, screenshots skipped. |
| `[x]` | `k1` | `lev_m40aa` | Leviathan - Prison Block | Choreographed (17 eligible). Validator OK, 0 warnings; 17 active, 6 locked, 2 trios. Text-only batch, screenshots skipped. |
| `[x]` | `k1` | `lev_m40ab` | Leviathan - Command Deck | Choreographed (3 eligible). Validator OK, 0 warnings; 3 active, 28 locked. Text-only batch, screenshots skipped. |
| `[x]` | `k1` | `lev_m40ac` | Leviathan - Hangar | Choreographed (16 eligible). Validator OK, 0 warnings; 16 active, 1 pair. Text-only batch, screenshots skipped. |
| `[x]` | `k1` | `lev_m40ad` | Leviathan - Bridge | Choreographed (5 eligible). Validator OK, 0 warnings; 5 active, 7 locked. Text-only batch, screenshots skipped. |
| `[x]` | `k1` | `manm26aa` | Manaan - Ahto West | Choreographed (4 eligible). Validator OK, 0 warnings; 11 active, 18 locked. Text-only batch, screenshots skipped. |
| `[x]` | `k1` | `manm26ab` | Manaan - Ahto East | Choreographed (4 eligible). Validator OK, 0 warnings; 5 active, 34 locked. Text-only batch, screenshots skipped. |
| `[x]` | `k1` | `manm26ac` | Manaan - West Central | Choreographed (3 eligible). Validator OK, 0 warnings; 3 active. Text-only batch, screenshots skipped. |
| `[x]` | `k1` | `manm26ad` | Manaan - Docking Bay | Choreographed (7 eligible). Validator OK, 0 warnings; 7 active, 1 pair. Text-only batch, screenshots skipped. |
| `[x]` | `k1` | `manm26ae` | Manaan - East Central | Choreographed (8 eligible). Validator OK, 0 warnings; 8 active, 23 locked, 1 pair. Text-only batch, screenshots skipped. |
| `[x]` | `k1` | `manm26mg` | Manaan - Swoop Track | Choreographed (3 eligible). Validator OK, 0 warnings; 3 active, 0 locked. Text-only batch, screenshots skipped. |
| `[x]` | `k1` | `manm27aa` | Manaan - Sith Base | Choreographed (9 eligible). Validator OK, 0 warnings; 9 active, 42 locked. Text-only batch, screenshots skipped. |
| `[x]` | `k1` | `manm28aa` | Manaan - Hrakert Station | Choreographed (1 eligible). Validator OK, 0 warnings; 0 active (corpse left to the engine), 37 do_not_touch. Text-only batch, screenshots skipped. |
| `[x]` | `k1` | `manm28ab` | Manaan - Sea Floor | Choreographed (1 eligible). Validator OK, 0 warnings; 1 active, 6 locked. Text-only batch, screenshots skipped. |
| `[x]` | `k1` | `manm28ac` | Manaan - Kolto Control | Choreographed (2 eligible). Validator OK, 0 warnings; 2 active, 7 locked, 1 pair. Text-only batch, screenshots skipped. |
| `[x]` | `k1` | `sta_m45aa` | Star Forge - Deck 1 | Choreographed (6 eligible). Validator OK, 0 warnings; 6 active, 1 trio, 19 locked. Text-only batch, screenshots skipped. |
| `[x]` | `k1` | `sta_m45ab` | Star Forge - Deck 2 | Choreographed (2 eligible). Validator OK, 0 warnings; 2 active, 10 locked. Text-only batch, screenshots skipped. |
| `[x]` | `k1` | `sta_m45ac` | Star Forge - Command Center | Choreographed (3 eligible). Validator OK, 0 warnings; 3 active, 8 locked. Text-only batch, screenshots skipped. |
| `[x]` | `k1` | `stunt_03a` | m40ad | Choreographed (13 eligible). Validator OK, 0 warnings; 13 active, 1 pair, 0 locked. Text-only batch, screenshots skipped. |
| `[x]` | `k1` | `stunt_06` | m40ad | Choreographed (9 eligible). Validator OK, 0 warnings; 9 active, 1 pair, 4 locked. Text-only batch, screenshots skipped. |
| `[x]` | `k1` | `stunt_12` | Untitled | Choreographed (5 eligible). Validator OK, 0 warnings; 5 active, 11 locked, 1 pair. Text-only batch, screenshots skipped. |
| `[x]` | `k1` | `stunt_14` | Untitled | Choreographed (3 eligible). Validator OK, 0 warnings; 3 active, 14 locked. Text-only batch, screenshots skipped. |
| `[x]` | `k1` | `stunt_18` | Untitled | Choreographed (1 eligible). Validator OK, 0 warnings; 1 active, 2 locked. Text-only batch, screenshots skipped. |
| `[x]` | `k1` | `stunt_19` | Untitled | Choreographed (4 eligible). Validator OK, 0 warnings; 4 active, 5 locked. Text-only batch, screenshots skipped. |
| `[x]` | `k1` | `stunt_42` | M12aa | Choreographed (2 eligible). Validator OK, 0 warnings; 2 active, 1 pair. Text-only batch, screenshots skipped. |
| `[x]` | `k1` | `stunt_44` | M12aa | Choreographed (2 eligible). Validator OK, 0 warnings; 2 active, 0 locked. Text-only batch, screenshots skipped. |
| `[x]` | `k1` | `stunt_50a` | Untitled | Choreographed (5 eligible). Validator OK, 0 warnings; 5 active, 0 locked. Text-only batch, screenshots skipped. |
| `[x]` | `k1` | `stunt_51a` | Untitled | Choreographed (7 eligible). Validator OK, 0 warnings; 7 active, 2 locked. Text-only batch, screenshots skipped. |
| `[x]` | `k1` | `stunt_54a` | Untitled | Choreographed (5 eligible). Validator OK, 0 warnings; 5 active, 0 locked. Text-only batch, screenshots skipped. |
| `[x]` | `k1` | `stunt_55a` | Untitled | Choreographed (2 eligible). Validator OK, 0 warnings; 2 active, 2 locked. Text-only batch, screenshots skipped. |
| `[x]` | `k1` | `stunt_56a` | Untitled | Choreographed (10 eligible). Validator OK, 0 warnings; 10 active, 2 locked, 1 pair. Text-only batch, screenshots skipped. |
| `[x]` | `k1` | `stunt_57` | Untitled | Choreographed (5 eligible). Validator OK, 0 warnings; 5 active, 0 locked. Text-only batch, screenshots skipped. |
| `[x]` | `k1` | `tar_m02ab` | Taris - Upper City North | Choreographed (3 eligible). Validator OK, 0 warnings; 3 active, 26 locked. Text-only batch, screenshots skipped. |
| `[x]` | `k1` | `tar_m02ac` | Taris - Upper City South | Choreographed (4 eligible). Validator OK, 0 warnings; 4 active, 22 locked. Text-only batch, screenshots skipped. |
| `[x]` | `k1` | `tar_m02af` | Taris - Hideout | Choreographed (1 eligible). Validator OK, 0 warnings; 1 active, 0 locked. Text-only batch, screenshots skipped. |
| `[x]` | `k1` | `tar_m03ab` | Taris - Lower City Apartments | Choreographed (3 eligible). Validator OK, 0 warnings; 3 active, 6 locked. Text-only batch, screenshots skipped. |
| `[x]` | `k1` | `tar_m03ad` | Taris - Lower City Apartments | Choreographed (1 eligible). Validator OK, 0 warnings; 1 active, 6 locked. Text-only batch, screenshots skipped. |
| `[x]` | `k1` | `tar_m03ae` | Taris - Javyar's Cantina | Choreographed (11 eligible). Validator OK, 0 warnings; 12 active, 15 locked. Text-only batch, screenshots skipped. |
| `[x]` | `k1` | `tar_m03af` | Taris - Swoop Platform | Choreographed (6 eligible). Validator OK, 0 warnings; 7 active, 2 pairs, 1 locked. Text-only batch, screenshots skipped. |
| `[x]` | `k1` | `tar_m04aa` | Taris - Undercity | Choreographed (17 eligible). Validator OK, 0 warnings; 17 active, 26 locked, 1 pair, 1 trio. Text-only batch, screenshots skipped. |
| `[x]` | `k1` | `tar_m05aa` | Taris - Lower Sewers | Choreographed (1 eligible). Validator OK, 0 warnings; 1 active, 28 locked. Text-only batch, screenshots skipped. |
| `[x]` | `k1` | `tar_m05ab` | Taris - Upper Sewers | Choreographed (2 eligible). Validator OK, 0 warnings; 2 active, 12 locked. Text-only batch, screenshots skipped. |
| `[x]` | `k1` | `tar_m08aa` | Taris - Davik's Estate | Choreographed (20 eligible). Validator OK, 0 warnings; 20 active, 14 locked. Text-only batch, screenshots skipped. |
| `[x]` | `k1` | `tar_m09aa` | Taris - Sith Base | Choreographed (6 eligible). Validator OK, 0 warnings; 6 active, 29 locked. Text-only batch, screenshots skipped. |
| `[x]` | `k1` | `tar_m10aa` | Taris - Black Vulkar Base | Choreographed (3 eligible). Validator OK, 0 warnings; 3 active, 23 locked. Text-only batch, screenshots skipped. |
| `[x]` | `k1` | `tar_m10ab` | Taris - Black Vulkar Base | Choreographed (3 eligible). Validator OK, 0 warnings; 3 active, 27 locked, 1 pair. Text-only batch, screenshots skipped. |
| `[x]` | `k1` | `tar_m10ac` | Taris - Black Vulkar Base | Choreographed (6 eligible). Validator OK, 0 warnings; 6 active, 14 locked, 2 pairs. Text-only batch, screenshots skipped. |
| `[x]` | `k1` | `tar_m11ab` | Taris - Hidden Bek Base | Choreographed (1 eligible). Validator OK, 0 warnings; 1 active, 1 locked. Text-only batch, screenshots skipped. |
| `[x]` | `k1` | `tat_m17aa` | Tatooine - Anchorhead | Choreographed (25 eligible). Validator OK, 0 warnings; 25 active, 6 pairs, 1 trio. Text-only batch, screenshots skipped. |
| `[x]` | `k1` | `tat_m17ab` | Tatooine - Docking Bay | Choreographed (4 eligible). Validator OK, 0 warnings; 5 active, 4 locked. Text-only batch, screenshots skipped. |
| `[x]` | `k1` | `tat_m17ac` | Tatooine - Droid Shop | Choreographed (2 eligible). Validator OK, 0 warnings; 3 active, 2 locked. Text-only batch, screenshots skipped. |
| `[x]` | `k1` | `tat_m17ad` | Tatooine - Hunting Lodge | Choreographed (4 eligible). Validator OK, 0 warnings; 4 active, 4 non-humanoid. Text-only batch, screenshots skipped. |
| `[x]` | `k1` | `tat_m17ae` | Tatooine - Swoop Registration | Choreographed (1 eligible). Validator OK, 0 warnings; 1 active, 7 locked. Text-only batch, screenshots skipped. |
| `[x]` | `k1` | `tat_m17ag` | Tatooine - Czerka Office | Choreographed (3 eligible). Validator OK, 0 warnings; 3 active, 1 pair. Text-only batch, screenshots skipped. |
| `[x]` | `k1` | `tat_m18aa` | Tatooine - Dune Sea | Choreographed (4 eligible). Validator OK, 0 warnings; 4 active, 10 locked. Text-only batch, screenshots skipped. |
| `[x]` | `k1` | `tat_m18ac` | Tatooine - Eastern Dune Sea | Choreographed (1 eligible). Validator OK, 0 warnings; 1 active, 6 locked. Text-only batch, screenshots skipped. |
| `[x]` | `k1` | `tat_m20aa` | Tatooine - Sand People Enclave | Choreographed (9 eligible). Validator OK, 0 warnings; 9 active, 20 locked. Text-only batch, screenshots skipped. |
| `[x]` | `k1` | `unk_m41ad` | Unknown World - Temple Exterior | Choreographed (4 eligible). Validator OK, 0 warnings; 4 active, 8 locked. Text-only batch, screenshots skipped. |
| `[x]` | `k1` | `unk_m42aa` | Unknown World - Elder Settlement | Choreographed (20 eligible). Validator OK, 0 warnings; 20 active, 1 pair, 8 locked. Text-only batch, screenshots skipped. |
| `[x]` | `k1` | `unk_m43aa` | Unknown World - Rakatan Settlement | Choreographed (27 eligible). Validator OK, 0 warnings; 27 active, 6 locked, 1 pair. Text-only batch, screenshots skipped. |
| `[x]` | `k1` | `unk_m44aa` | Unknown World - Temple Main Floor | Choreographed (10 eligible). Validator OK, 0 warnings; 10 active, 21 locked. Text-only batch, screenshots skipped. |
## Batch 3 - KOTOR II (TSL) full sweep (text-only pass)

Every playable KOTOR II module with at least one [ELIGIBLE] NPC, from the full
`living-world dump tsl` run. `stunt_*` cutscene modules and modules with zero
eligible NPCs were skipped and are not listed here.

| Status | Game | Module | Area Name | Notes |
|---|---|---|---|---|
| `[x]` | `tsl` | `001ebo` | Ebon Hawk - Interior | Choreographed (1 eligible). Validator OK, 0 warnings; 1 active. Text-only batch, screenshots skipped. |
| `[x]` | `tsl` | `004ebo` | Ebon Hawk - Interior | Choreographed (27 eligible). Validator OK, 0 warnings; 27 active, 1 pair. Text-only batch, screenshots skipped. |
| `[x]` | `tsl` | `102per` | Peragus - Mining Tunnels | Choreographed (1 eligible). Validator OK, 0 warnings; 1 active. Text-only batch, screenshots skipped. |
| `[x]` | `tsl` | `106per` | Peragus - Hangar Bay | Choreographed (1 eligible). Validator OK, 0 warnings; 1 active. Text-only batch, screenshots skipped. |
| `[x]` | `tsl` | `152har` | Harbinger - Crew Quarters | Choreographed (3 eligible). Validator OK, 0 warnings; 0 active, deactivated droids left to the engine. Text-only batch, screenshots skipped. |
| `[x]` | `tsl` | `154har` | Harbinger - Command Deck | Choreographed (1 eligible). Validator OK, 0 warnings; 1 active. Text-only batch, screenshots skipped. |
| `[x]` | `tsl` | `201tel` | Citadel Station - Dock Module | Choreographed (7 eligible). Validator OK, 0 warnings; 8 active. Text-only batch, screenshots skipped. |
| `[x]` | `tsl` | `202tel` | Citadel Station - Entertainment | Choreographed (9 eligible). Validator OK, 0 warnings; 9 active. Text-only batch, screenshots skipped. |
| `[x]` | `tsl` | `203tel` | Citadel Station - Residential 082 East | Choreographed (10 eligible). Validator OK, 0 warnings; 10 active, 2 pairs. Text-only batch, screenshots skipped. |
| `[x]` | `tsl` | `204tel` | Citadel Station - Residential 082 West | Choreographed (3 eligible). Validator OK, 0 warnings; 7 active, 1 pair. Text-only batch, screenshots skipped. |
| `[x]` | `tsl` | `207tel` | Citadel Station - Cantina | Choreographed (11 eligible). Validator OK, 0 warnings; 11 active, 3 pairs. Text-only batch, screenshots skipped. |
| `[x]` | `tsl` | `208tel` | Citadel Station - Bumani Exchange Corp. | Choreographed (6 eligible). Validator OK, 0 warnings; 6 active, 1 pair. Text-only batch, screenshots skipped. |
| `[x]` | `tsl` | `209tel` | Czerka Offices | Choreographed (8 eligible). Validator OK, 0 warnings; 5 active, 2 corpses left to the engine. Text-only batch, screenshots skipped. |
| `[x]` | `tsl` | `220tel` | Citadel Station - Suburban | Choreographed (12 eligible). Validator OK, 0 warnings; 12 active. Text-only batch, screenshots skipped. |
| `[x]` | `tsl` | `221tel` | Citadel Station - Suburban | Choreographed (12 eligible). Validator OK, 0 warnings; 12 active. Text-only batch, screenshots skipped. |
| `[x]` | `tsl` | `222tel` | Citadel Station - Entertainment Module 081 | Choreographed (24 eligible). Validator OK, 0 warnings; 24 active, 2 pairs, 1 trio. Text-only batch, screenshots skipped. |
| `[x]` | `tsl` | `231tel` | Telos - Restoration Zone | Choreographed (11 eligible). Validator OK, 0 warnings; 11 active. Text-only batch, screenshots skipped. |
| `[x]` | `tsl` | `232tel` | Telos - Underground Base | Choreographed (5 eligible). Validator OK, 0 warnings; 0 active (5 corpses left to the engine), 45 do_not_touch. Text-only batch, screenshots skipped. |
| `[x]` | `tsl` | `233tel` | Telos - Czerka Site | Choreographed (14 eligible). Validator OK, 0 warnings; 14 active, 2 pairs. Text-only batch, screenshots skipped. |
| `[x]` | `tsl` | `261tel` | Telos - Polar Plateau | Choreographed (4 eligible). Validator OK, 0 warnings; 4 active. Text-only batch, screenshots skipped. |
| `[x]` | `tsl` | `262tel` | Telos - Secret Academy | Choreographed (6 eligible). Validator OK, 0 warnings; 6 active, 1 pair. Text-only batch, screenshots skipped. |
| `[x]` | `tsl` | `301nar` | Nar Shaddaa - Refugee Landing Pad | Choreographed (23 eligible). Validator OK, 0 warnings; 23 active, 1 pair, 2 trios. Text-only batch, screenshots skipped. |
| `[x]` | `tsl` | `302nar` | Nar Shaddaa - Refugee Quad | Choreographed (19 eligible). Validator OK, 0 warnings; 19 active. Text-only batch, screenshots skipped. |
| `[x]` | `tsl` | `303nar` | Nar Shaddaa - Docks | Choreographed (15 eligible). Validator OK, 0 warnings; 15 active, 1 pair, 2 trios. Text-only batch, screenshots skipped. |
| `[x]` | `tsl` | `304nar` | Nar Shaddaa - Jekk'Jekk Tarr | Choreographed (71 eligible). Validator OK, 0 warnings; 71 active, 14 pairs, 3 trios. Text-only batch, screenshots skipped. |
| `[x]` | `tsl` | `305nar` | Nar Shaddaa - Jekk'Jekk Tarr Tunnels | Choreographed (35 eligible). Validator OK, 0 warnings; 35 active. Text-only batch, screenshots skipped. |
| `[x]` | `tsl` | `306nar` | Nar Shaddaa - Entertainment Promenade | Choreographed (13 eligible). Validator OK, 0 warnings; 14 active, 1 pair, 1 trio. Text-only batch, screenshots skipped. |
| `[x]` | `tsl` | `351nar` | Nar Shaddaa - Goto's Yacht | Choreographed (15 eligible). Validator OK, 0 warnings; 15 active, all droids. Text-only batch, screenshots skipped. |
| `[x]` | `tsl` | `352nar` | Untitled | Choreographed (11 eligible). Validator OK, 0 warnings; 11 active. Text-only batch, screenshots skipped. |
| `[x]` | `tsl` | `401dxn` | Dxun - Jungle Landing | Choreographed (3 eligible). Validator OK, 0 warnings; 3 active, 27 non-humanoid. Text-only batch, screenshots skipped. |
| `[x]` | `tsl` | `402dxn` | Dxun - Jungle | Choreographed (5 eligible). Validator OK, 0 warnings; 3 active, 1 pair. Text-only batch, screenshots skipped. |
| `[x]` | `tsl` | `403dxn` | Dxun - Mandalorian Ruins | Choreographed (9 eligible). Validator OK, 0 warnings; 9 active, 2 pairs. Text-only batch, screenshots skipped. |
| `[x]` | `tsl` | `410dxn` | Dxun - Jungle Tomb | Choreographed (12 eligible). Validator OK, 0 warnings; 12 active, 1 pair. Text-only batch, screenshots skipped. |
| `[x]` | `tsl` | `411dxn` | Dxun - Sith Tomb | Choreographed (5 eligible). Validator OK, 0 warnings; 5 active, 44 locked. Text-only batch, screenshots skipped. |
| `[x]` | `tsl` | `501ond` | Onderon - Iziz Spaceport | Choreographed (7 eligible). Validator OK, 0 warnings; 7 active, 1 pair. Text-only batch, screenshots skipped. |
| `[x]` | `tsl` | `502ond` | Onderon - Merchant Quarter | Choreographed (22 eligible). Validator OK, 0 warnings; 22 active, 1 pair, 1 trio. Text-only batch, screenshots skipped. |
| `[x]` | `tsl` | `503ond` | Onderon - Iziz Cantina | Choreographed (9 eligible). Validator OK, 0 warnings; 9 active. Text-only batch, screenshots skipped. |
| `[x]` | `tsl` | `506ond` | Onderon - Royal Palace | Choreographed (13 eligible). Validator OK, 0 warnings; 7 active, 6 corpses left to the engine. Text-only batch, screenshots skipped. |
| `[x]` | `tsl` | `511ond` | Merchant Quarter | Choreographed (6 eligible). Validator OK, 0 warnings; 3 active, 1 trio, 3 corpses left to the engine. Text-only batch, screenshots skipped. |
| `[x]` | `tsl` | `512ond` | Iziz - Western Square | Choreographed (12 eligible). Validator OK, 0 warnings; 12 active. Text-only batch, screenshots skipped. |
| `[x]` | `tsl` | `601dan` | Dantooine - Khoonda Plains | Choreographed (3 eligible). Validator OK, 0 warnings; 3 active. Text-only batch, screenshots skipped. |
| `[x]` | `tsl` | `605dan` | Dantooine - Enclave Courtyard | Choreographed (2 eligible). Validator OK, 0 warnings; 2 active. Text-only batch, screenshots skipped. |
| `[x]` | `tsl` | `610dan` | Dantooine - Enclave Sublevel | Choreographed (3 eligible). Validator OK, 0 warnings; 0 active (3 corpses left to the engine), 47 do_not_touch. Text-only batch, screenshots skipped. |
| `[x]` | `tsl` | `650dan` | Dantooine - Rebuilt Jedi Enclave | Choreographed (3 eligible). Validator OK, 0 warnings; 3 active. Text-only batch, screenshots skipped. |
| `[x]` | `tsl` | `702kor` | Korriban - Sith Academy | Choreographed (3 eligible). Validator OK, 0 warnings; 3 active. Text-only batch, screenshots skipped. |
| `[x]` | `tsl` | `711kor` | Korriban - Secret Tomb | Choreographed (1 eligible). Validator OK, 0 warnings; 0 active (corpse left to the engine), 38 do_not_touch. Text-only batch, screenshots skipped. |
| `[x]` | `tsl` | `851nih` | Ravager - Command Deck | Choreographed (56 eligible). Validator OK, 0 warnings; 56 active. Text-only batch, screenshots skipped. |
| `[x]` | `tsl` | `852nih` | Ravager - Bridge | Choreographed (28 eligible). Validator OK, 0 warnings; 28 active. Text-only batch, screenshots skipped. |
| `[x]` | `tsl` | `903mal` | Malachor V - Trayus Academy | Choreographed (69 eligible). Validator OK, 0 warnings; 69 active, 1 pair, 1 trio. Text-only batch, screenshots skipped. |
| `[x]` | `tsl` | `905mal` | Malachor V - Trayus Crescent | Choreographed (34 eligible). Validator OK, 0 warnings; 34 active. Text-only batch, screenshots skipped. |
| `[x]` | `tsl` | `906mal` | Malachor V - Trayus Proving Grounds | Choreographed (51 eligible). Validator OK, 0 warnings; 51 active. Text-only batch, screenshots skipped. |
| `[x]` | `tsl` | `950cor` | Ebon Hawk - Interior | Choreographed (4 eligible). Validator OK, 0 warnings; 4 active. Text-only batch, screenshots skipped. |
