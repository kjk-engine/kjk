# Boss fight benchmarks

This document lists the party of four playtest saves, each taken just before a boss fight. They are the benchmark for playtesting the Force rules and the companion and enemy AI. The fights are Darth Malak in KOTOR 1, and Darth Nihilus, Darth Sion and Darth Traya in KOTOR 2.

The command `kjk combat bosses sheets --out docs/BOSS-BENCHMARKS.md` writes this document from the files in `data/benchmarks/bosses`. Do not edit it by hand. The names come from the game installs on the machine that ran the command. The numbers in the second column of each table come from the sheet the game makes of the character when it restores the party in the boss's module, with everything the character wears.

## How to read the numbers

- The files keep hit points and Force points in hundredths of a point (`hp`, `fp`). This document shows them in whole points.
- `max_hp` and `max_fp` in the files are the character's own sheet values. `max_fp` is the Force dice its levels rolled. It is not the character's most Force points.
- A Force user's most Force points are worked out each time the game asks for them (`Sheet::force_points`). They are `max_fp`, plus the Wisdom modifier for each level, plus in KOTOR 1 the Charisma modifier for each level as well, plus KOTOR 2's bonus Force points. They are never fewer than the character's level. So a file's `fp` can be higher than its `max_fp`, and that is not an error.
- A character with no Force points (`max_fp` 0 after the restore) has Stamina in the same bar. Its size comes from the Constitution modifier (`Sheet::pool`). Such a companion's `fp` is its Stamina.
- Feats, powers, classes and skills are rows of `feat.2da`, `spells.2da`, `classes.2da` and `skills.2da`. Each row number is kept beside its name.
- An item's template is its resref. A template with `@module` after it is a module's own item of that name.
- Alignment runs from 0 (dark side) to 100 (light side).

## Darth Malak

The fight is in KOTOR 1 in module `sta_m45ad` ("Star Forge - Viewing Platform"). The save stands at waypoint `wp_transabort`, at position (201.78, 295.49, 0.77), facing -92.2 degrees.
The save was made with kjk v0.20.0 (commit `3f27af6f8018255f37f731e800e87203df0322ff`). Its formats are save 92, snapshot 118, story 1. Its file's BLAKE3 hash is `761dbcc8c6afb0089ef573b8312a2696326be6c000e98de59370218f51efbc3d`.

Of the 9 characters in the party table, 1 fight: Cant Do Nathaniel. The party holds 15183 credits, 0 components and 0 chemicals. The party's AI setting is 0.

### Cant Do Nathaniel (the player's character)

The character has 8 levels of Soldier (row 0) and 12 levels of Jedi Guardian (row 3). Its total level is 20. It has 212633 experience points. Its alignment is 93.

| Ability | In the file | With items worn |
|---|---|---|
| Strength | 21 (+5) | 23 (+6) |
| Dexterity | 20 (+5) | 20 (+5) |
| Constitution | 13 (+1) | 13 (+1) |
| Intelligence | 20 (+5) | 20 (+5) |
| Wisdom | 20 (+5) | 25 (+7) |
| Charisma | 20 (+5) | 20 (+5) |

| Skill (row) | Ranks in the file | Ranks with feats, items worn |
|---|---|---|
| Computer Use (0) | 0 | 0 |
| Demolitions (1) | 0 | 0 |
| Stealth (2) | 0 | 0 |
| Awareness (3) | 10 | 10 |
| Persuade (4) | 23 | 23 |
| Repair (5) | 20 | 20 |
| Security (6) | 0 | 0 |
| Treat Injury (7) | 6 | 6 |

| Number | In the file | As the game works it out |
|---|---|---|
| Hit points now | 226.97 (hp 22697) | 226.97 |
| Most hit points | 240 (max_hp) | 240 |
| Force points or Stamina now | 240 (fp 24000) | 240 |
| Force dice (max_fp) | 88 | 88 |
| Most Force points or Stamina (the bar) | - | 328 Force points |
| Defense | - | 24 |
| Fortitude, Reflex and Will saves | - | +17, +17, +17 |
| Base attack bonus | - | +20 |

The character knows 48 feats: Two-Weapon Fighting (3), Armor Proficiency: Heavy (4), Armor Proficiency: Light (5), Armor Proficiency: Medium (6), Critical Strike (8), Improved Two-Weapon Fighting (9), Improved Power Attack (17), Improved Power Blast (18), Improved Critical Strike (19), Power Attack (28), Power Blast (29), Weapon Focus: Blaster Pistol (32), Weapon Focus: Blaster Rifle (33), Weapon Proficiency: Blaster Pistol (39), Weapon Proficiency: Blaster Rifle (40), Weapon Proficiency: Heavy Weapons (42), Weapon Proficiency: Lightsaber (43), Weapon Proficiency: Melee Weapons (44), Weapon Specialization: Blaster Pistol (46), Weapon Specialization: Blaster Rifle (47), Jedi Defense (55), Master Critical Strike (81), Master Power Blast (82), Master Power Attack (83), Toughness (84), Master Two-Weapon Fighting (85), Force Jump (101), Improved Force Jump (102), Master Force Jump (103), Jedi Sense (107), Knight Sense (108), Master Sense (109), Dueling (113), Improved Dueling (114), Master Dueling (115), Force Sensitive (116), Improved Toughness (123), Close Combat (139), Improved Close Combat (140), Regenerate Force Points (143), Unarmed Specialist I (212), Unarmed Specialist II (213), Unarmed Specialist III (214), Precise Shot I (240), Precise Shot II (241), Precise Shot III (242), Precise Shot IV (243), Precise Shot V (244).

| Force power | Row | Listed cost |
|---|---|---|
| Burst of Speed | 8 | 20 |
| Cure | 10 | 25 |
| Force Valor | 22 | 20 |
| Force Push | 23 | 10 |
| Force Storm | 25 | 20 |
| Heal | 28 | 25 |
| Knight Speed | 34 | 20 |
| Force Lightning | 35 | 20 |
| Master Speed | 37 | 20 |
| Shock | 43 | 20 |
| Master Heal | 134 | 25 |
| Battle Meditation | 138 | 35 |
| Improved Battle Meditation | 139 | 35 |

What the character wears:

| Slot | Template | Name | Stack | Upgrades |
|---|---|---|---|---|
| right arm | `tar03_brejikband@tar_m03af` | Brejik's Arm Band | 1 | none |
| head | `tar08_davikmask@tar_m08aa` | Davik's Visor | 1 | none |
| right hand | `g_w_lghtsbr03` | Lightsaber | 1 | row 10 (Bondar_crystal), row 11 (Sigil_crystal) |
| hands | `g_i_gauntlet02` | Eriadu Strength Amplifier | 1 | none |
| belt | `g_i_belt005` | Nerve Amplifier Belt | 1 | none |
| second set, left hand | `g_w_hvyblstr05` | Cassus Fett's Heavy Pistol | 1 | row 17 (Imp_Energy_Cell), row 18 (Beam_Splitter), row 19 (Hair_Trigger) |
| second set, right hand | `g_w_hvyblstr05` | Cassus Fett's Heavy Pistol | 1 | row 17 (Imp_Energy_Cell), row 19 (Hair_Trigger) |
| left hand | `g_w_shortsbr05` | Short Lightsaber | 1 | row 1 (Damind_crystal), row 8 (Luxum_crytsal) |
| left arm | `g_i_frarmbnds07` | Echani Dueling Shield | 1 | none |
| body | `g_a_mstrrobe07` | Star Forge Robes | 1 | none |

### Companions not in the fight

These companions are in the party table but not in the party when the save was made.

| Companion | Classes | Level | Hit points now | Most hit points | Force points or Stamina now | The bar | Powers |
|---|---|---|---|---|---|---|---|
| p_cand | Soldier 19 | 19 | 247 | 247 | 120 | 120 Stamina | 0 |
| p_carth | Soldier 15 | 15 | 180 | 180 | 110 | 110 Stamina | 0 |
| p_hk47 | Combat Droid 17 | 17 | 209 | 209 | 100 | 100 Stamina | 0 |
| p_jolee | Jedi Consular 19 | 19 | 120 | 133 | 266 | 266 Force points | 25 |
| p_juhani | Jedi Guardian 19 | 19 | 247 | 247 | 114 | 114 Force points | 21 |
| p_mission | Scoundrel 7 | 7 | 56 | 56 | 110 | 110 Stamina | 0 |
| p_t3m4 | Expert Droid 7 | 7 | 70 | 70 | 120 | 120 Stamina | 0 |
| p_zaalbar | Scout 7 | 7 | 104 | 104 | 150 | 150 Stamina | 0 |

### The party's inventory

The party shares 183 stacks of items.

Cardio Package (`g_i_implant101`), Ion Blaster (`g_w_ionblstr01`), Prototype Vibroblade (`g_w_vbroshort09`), Adrenal Strength (`g_i_adrnaline001`) x4, Vulkar Shock Stick (`ptar_shockstick@tar_m03aa`), Military Suit (`g_a_class6001`) x2, Advanced Adrenaline Amplifier (`g_i_belt004`), Motion Detection Goggles (`g_i_mask02`), Sith Energy Shield (`g_i_frarmbnds02`) x5, Heavy Combat Suit (`g_a_class5001`) x2, Mission's Vibroblade (`g_w_vbroshort08`), Star Forge Robes (`g_a_mstrrobe07`), Darth Revan's Robes (`g_a_mstrrobe06`), Dark Jedi Master Robe (`g_a_mstrrobe05`), Dark Jedi Lightsaber (`g_w_drkjdisbr001`), Heavy Blaster (`g_w_hvyblstr01`), Improved Energy Cell (`g_i_upgrade002`), Pazaak Card +3 (`g_i_pazcard_003`), Memory Package (`g_i_implant103`), Power Belt (`tar11_powerbelt@tar_m11ab`), Vibro Double-Blade (`g_w_vbrdblswd01`), Double-Bladed Lightsaber (`g_w_dblsbr004`), Heavy Blaster (`g_w_hvyblstr01`), Bendak's Blaster (`g_w_blstrpstl005`), (no name) (`g_a_class9041`), Strength Gauntlets (`g_i_gauntlet01`), Heavy Blaster (`g_w_hvyblstr01`), Pazaak Card +/-1 (`g_i_pazcard_013`), Pazaak Card -3 (`g_i_pazcard_009`), Datapad (`g_i_datapad002@tar_m08aa`), Davik's War Suit (`g_a_class6007`), Blaster Carbine (`g_w_blstrcrbn001`), Mandalorian Datapad (`g_mandat2@danm14ac`), Mandalorian Datapad (`g_mandat1@danm14ab`), Jedi Robe (`g_a_jedirobe01`), Jedi Knight Robe (`g_a_kghtrobe04`), Star Map: Dantooine (`dan_starpad@danm15`), Energy Shield (`g_i_frarmbnds01`), Manaan Visitor's Guide (`g_manaanvis@manm26ac`), Retinal Combat Implant (`g_i_implant202`), Nerve Enhancement Package (`g_i_implant203`), Echani Foil (`g_w_vbroswrd04`), Water Pump Analysis (`g_puzdat@manm27aa`), Adv. Gravity Generator (`g_i_drdutldev011`), Datapad (`w_sdatapad@manm27aa`), Neural Band (`g_i_mask10`), Bio-Antidote Package (`g_i_implant304`), Token (`w_token@manm27aa`), Hyper-battle Stimulant (`g_i_cmbtshot002`) x2, Breath Mask (`g_i_mask12`), Star Map: Manaan (`man_starpad@manm28ad`), Calo Nord's Battle Armor (`g_a_class8005`), Arkanian Heavy Pistol (`g_w_hvyblstr02`), Arkanian Sonic Rifle (`g_w_sonicrfl03`), Cardio Power System (`g_i_implant305`), Sharina's Wraid Plate (`tat18_wraidplate@tat_m17aa`), Datapad (`tat17_datapad@tat_m17aa`), Crystal, Damind (`g_w_sbrcrstl02`) x2, Sith Assassin Pistol (`g_w_hldoblstr03`), Crystal, Red (`g_w_sbrcrstl18`) x3, Hunter's License (`tat17_huntpermit@tat_m17ag`), Gaffi Stick (`tat20_gaffistick@tat_m18aa`), Sand People Clothing (`tat17_sandperdis`), Map of the Eastern Dune Sea (`tat20aa_westmap@tat_m20aa`), Crystal, Opila (`g_w_sbrcrstl06`), Crystal, Violet (`g_w_sbrcrstl17`), Jedi Master Robe (`g_a_mstrrobe01`), Star Map: Tatooine (`tat_starpad@tat_m18ac`), Datapad (`geno_datapad`), Holocron (`holocron@tat_m18ac`), Mandalorian Armor (`g_a_class8004`), Mandalorian Battle Armor (`g_a_class9003`), Mandalorian Assault Armor (`g_a_class9010`), Mandalorian Ripper (`g_w_dsrptpstl002`), Mandalorian Heavy Repeater (`g_w_hvrptbltr02`), Mandalorian Assault Rifle (`g_w_blstrrfl003`), Baragwin Assault Blade (`g1_w_vbroswrd01`), Baragwin Assault Blade (`g1_w_vbroswrd01`), Cassus Fett's Battle Armor (`g_a_class9009`), Czerka Corp. Resource ID (`kas22_resouceid@kas_m22ab`), Lightsaber (`g_w_lghtsbr05`), Datapad (`kas22_datapad@kas_m22ab`), Crystal, Nextor (`g_w_sbrcrstl05`), Bowcaster (`g_w_bowcstr001`), Krath Double Sword (`g_w_dblswrd003`), Darth Bandon's Fiber Armor (`g_a_class4006`), Droid Head (`kas24_droidhead@kas_m24aa`), Jedi Knight Robe (`g_a_kghtrobe01`), Mesh Underlay (`g_i_upgrade006`), Adhesive Grenade (`g_w_adhsvgren001`) x7, Star Map: Kashyyyk (`kas_starpad@kas_m25aa`), Bacca's sword hilt (`kas25_swordhilt@kas_m23ad`), Security Spike Tunneler (`g_i_secspike02`) x4, Droid Motion Sensors Type 2 (`g_i_drdmtnsen002`), Droid Medium Plating Type 2 (`g_i_drdmdplat002`), Flame Thrower (`g_i_drdutldev006`), Stun Ray (`g_i_drdutldev001`), Stealth Field Generator (`g_i_belt010`), Pazaak Deck (`g_i_pazdeck`), Pazaak Card +/-6 (`g_i_pazcard_018`), Hair Trigger (`g_i_upgrade004`) x2, Pazaak Card +1 (`g_i_pazcard_001`), Pazaak Card +2 (`g_i_pazcard_002`), Stun Baton (`g_w_stunbaton01`), Combat Suit (`g_a_class4001`) x2, Long Sword (`g_w_lngswrd01`) x2, Short Sword (`g_w_shortswrd01`) x4, Advanced Medpac (`g_i_medeqpmnt02`) x20, CryoBan Grenade (`g_w_cryobgren001`) x11, Security Spike (`g_i_secspike01`) x5, Parts (`g_i_parts01`) x53, Construction Kit (`g_i_drdrepeqp003`) x12, Computer Spike (`g_i_progspike01`) x7, Medpac (`g_i_medeqpmnt01`) x35, Frag Grenade (`g_w_fraggren01`) x30, Antidote Kit (`g_i_medeqpmnt04`) x18, Blaster Pistol (`g_w_blstrpstl001`) x6, Repair Kit (`g_i_drdrepeqp001`) x14, Vibroblade (`g_w_vbroshort01`) x5, Adrenal Stamina (`g_i_adrnaline003`) x5, Blaster Rifle (`g_w_blstrrfl001`) x7, Concussion Grenade (`g_w_stungren01`) x26, Cardio-Regulator (`g_i_belt001`) x2, Sonic Grenade (`g_w_sonicgren01`) x21, Energy Shield (`g_i_frarmbnds01`) x4, Advanced Repair Kit (`g_i_drdrepeqp002`) x11, Dark Jedi Master Robe (`g_a_mstrrobe02`) x2, Plasma Grenade (`g_w_firegren001`) x10, Pazaak Card -2 (`g_i_pazcard_008`) x2, Ion Grenade (`g_w_iongren01`) x15, Light Battle Armor (`g_a_class7001`) x2, Verpine Cardio-Regulator (`g_i_belt002`) x3, Vibrosword (`g_w_vbroswrd01`) x3, Arkanian Energy Shield (`g_i_frarmbnds03`) x2, Mandalorian Melee Shield (`g_i_frarmbnds05`) x3, Battle Stimulant (`g_i_cmbtshot001`) x3, Crystal, Blue (`g_w_sbrcrstl14`) x2, Crystal, Rubat (`g_w_sbrcrstl01`) x2, Crystal, Yellow (`g_w_sbrcrstl15`) x4, Poison Grenade (`g_w_poisngren01`) x8, Double-Bladed Lightsaber (`g_w_dblsbr002`) x4, Short Lightsaber (`g_w_shortsbr02`) x4, Advanced Aural Amplifier (`g_i_mask09`) x2, Crystal, Jenruax (`g_w_sbrcrstl07`) x3, Echani Dueling Shield (`g_i_frarmbnds07`) x3, Dark Jedi Knight Robe (`g_a_kghtrobe02`) x3, Thermal Detonator (`g_w_thermldet01`) x12, Hyper-adrenal Stamina (`g_i_adrnaline006`) x4, Adrenal Alacrity (`g_i_adrnaline002`) x6, Disruptor Rifle (`g_w_dsrptrfl001`), Light Repeating Blaster (`g_w_rptnblstr01`), Durasteel Heavy Armor (`g_a_class9002`), Echani Battle Stimulant (`g_i_cmbtshot003`), Powered Light Battle Armor (`g_a_class7003`) x3, Battle Armor (`g_a_class8001`) x2, Sith Assault Gun (`g_w_blstrcrbn002`) x8, Shield Disruptor (`g_i_drdutldev003`), Hyper-adrenal Alacrity (`g_i_adrnaline005`) x3, Space Suit (`lev40_spacesuit@lev_m40ab`), Heavy Blaster (`g_w_hvyblstr01`), Light-Scan Visor (`g_i_mask01`), Sith Passcard (`k35_itm_sithpass@korr_m35aa`), Sith Datapad (`k35_itm_sithdata@korr_m35aa`), Yusanis' Dueling Shield (`g_i_frarmbnds08`), Marka Ragnos' Gauntlets (`kor38a_gauntlet@korr_m38aa`), Crystal, Sigil (`g_w_sbrcrstl12`), Silver Lined Sword (`k37_itm_freednf1@korr_m37aa`), Vibrosword (`k37_itm_freednf2@korr_m37aa`), Ajunta Pall's Blade (`k37_itm_ajunta@korr_m37aa`), Sith Lightsaber (`k39_itm_cersaber@korr_m39aa`), Eriadu Strength Amplifier (`g_i_gauntlet02`), Cinnagaran Carbine (`g_w_blstrcrbn003`), Naga Sadow's Poison Blade (`g_w_lngswrd03`), Star Map: Korriban (`kor_starpad@korr_m39aa`), Mandalorian Head (`g_head@unk_m41ad`), Life Support Pack (`g_i_medeqpmnt03`) x3, Vibrosword (`g_w_vbroswrd002@unk_m43aa`) x2, Crystal, Sapith (`g_w_sbrcrstl04`), Sith Sniper Rifle (`g_w_blstrrfl002`) x2, Datapad (`unk44_data@unk_m44ab`), Nerve Amplifier Belt (`g_i_belt005`), (no name) (`custom_disguise`), (no name) (`custom_disguise`).

### Notes on the data

- Cant Do Nathaniel has 240 Force points with `max_fp` 88. This is not an error. The most Force points the game works out for this character are 328, because each level adds the Wisdom modifier (and in KOTOR 1 the Charisma modifier) to the Force dice.
- p_jolee has 266 Force points with `max_fp` 152. This is not an error. The most Force points the game works out for this character are 266, because each level adds the Wisdom modifier (and in KOTOR 1 the Charisma modifier) to the Force dice.
- p_juhani has 114 Force points with `max_fp` 76. This is not an error. The most Force points the game works out for this character are 114, because each level adds the Wisdom modifier (and in KOTOR 1 the Charisma modifier) to the Force dice.
- These characters have no Force points, so their `fp` is Stamina, which pays for lightsaber and feat specials: p_cand (120 of 120), p_carth (110 of 110), p_hk47 (100 of 100), p_mission (110 of 110), p_t3m4 (120 of 120), p_zaalbar (150 of 150).
- The restore could not bring this back: party: item g_a_class9041, not among this module's items or the install's.
- The restore could not bring this back: party: item custom_disguise, not among this module's items or the install's.
- The restore could not bring this back: party: item custom_disguise, not among this module's items or the install's.

## Darth Nihilus

The fight is in KOTOR 2 in module `852nih` ("Ravager - Bridge"). The save stands at waypoint `mn_bridge`, at position (-91.08, 41.11, 12.43), facing -179.9 degrees.
The save was made with kjk v0.20.0 (commit `3f27af6f8018255f37f731e800e87203df0322ff`). Its formats are save 92, snapshot 118, story 1. Its file's BLAKE3 hash is `03ee1ce3638d037c7ffdce125cf5230addb47861381db7dfd105a67676a92023`.

Of the 9 characters in the party table, 3 fight: Meetra Surik, p_mand, p_visas. The party holds 11862 credits, 137 components and 194 chemicals. The party's AI setting is 0.

### Meetra Surik (the player's character)

The character has 20 levels of Jedi Guardian (row 3) and 7 levels of Jedi Weapon Master (row 11). Its total level is 27. It has 377780 experience points. Its alignment is 100.

| Ability | In the file | With items worn |
|---|---|---|
| Strength | 21 (+5) | 26 (+8) |
| Dexterity | 14 (+2) | 14 (+2) |
| Constitution | 18 (+4) | 19 (+4) |
| Intelligence | 12 (+1) | 16 (+3) |
| Wisdom | 13 (+1) | 17 (+3) |
| Charisma | 14 (+2) | 16 (+3) |

| Skill (row) | Ranks in the file | Ranks with feats, items worn |
|---|---|---|
| Computer Use (0) | 7 | 7 |
| Demolitions (1) | 0 | 0 |
| Stealth (2) | 0 | 0 |
| Awareness (3) | 15 | 15 |
| Persuade (4) | 21 | 21 |
| Repair (5) | 0 | 0 |
| Security (6) | 2 | 2 |
| Treat Injury (7) | 15 | 15 |

| Number | In the file | As the game works it out |
|---|---|---|
| Hit points now | 383 (hp 38300) | 383 |
| Most hit points | 383 (max_hp) | 383 |
| Force points or Stamina now | 210 (fp 21000) | 210 |
| Force dice (max_fp) | 162 | 162 |
| Most Force points or Stamina (the bar) | - | 243 Force points |
| Defense | - | 26 |
| Fortitude, Reflex and Will saves | - | +21, +20, +16 |
| Base attack bonus | - | +27 |

The character knows 45 feats: Two-Weapon Fighting (3), Armor Proficiency: Heavy (4), Armor Proficiency: Light (5), Armor Proficiency: Medium (6), Critical Strike (8), Improved Two-Weapon Fighting (9), Flurry (11), Improved Critical Strike (19), Power Attack (28), Power Blast (29), Rapid Shot (30), Sniper Shot (31), Weapon Focus: Lightsaber (36), Weapon Focus: Melee Weapons (37), Weapon Proficiency: Blaster Pistol (39), Weapon Proficiency: Blaster Rifle (40), Weapon Proficiency: Lightsaber (43), Weapon Proficiency: Melee Weapons (44), Weapon Specialization: Lightsaber (50), Jedi Defense (55), Master Critical Strike (81), Toughness (84), Master Two-Weapon Fighting (85), Improved Flurry (91), Force Jump (101), Improved Force Jump (102), Master Force Jump (103), Jedi Sense (107), Greater Prestige Sense (109), Force Sensitive (116), Regenerate Force Points (143), Superior Weapon Focus: Lightsaber I (156), Superior Two-Weapon Fighting I (159), Superior Two-Weapon Fighting II (160), Deflect (168), Inner Strength I (169), Inner Strength II (170), Increase Melee Damage I (172), Force Chain (205), Complex Unarmed Animations (207), Unarmed Specialist I (212), Unarmed Specialist II (213), Unarmed Specialist III (214), Unarmed Specialist IV (215), Unarmed Specialist V (216).

| Force power | Row | Listed cost |
|---|---|---|
| Advanced Throw Lightsaber | 4 | 20 |
| Burst of Speed | 8 | 25 |
| Heal | 10 | 30 |
| Death Field | 11 | 25 |
| Disable Droid | 12 | 15 |
| Destroy Droid | 13 | 15 |
| Drain Life | 15 | 25 |
| Force Armor | 17 | 20 |
| Force Aura | 18 | 20 |
| Force Immunity | 20 | 25 |
| Force Valor | 22 | 25 |
| Force Shield | 24 | 20 |
| Force Storm | 25 | 20 |
| Improved Heal | 28 | 30 |
| Knight Valor | 33 | 25 |
| Force Lightning | 35 | 20 |
| Master Valor | 36 | 25 |
| Force Resistance | 41 | 25 |
| Shock | 43 | 20 |
| Stun | 46 | 25 |
| Stun Droid | 47 | 15 |
| Throw Lightsaber | 49 | 20 |
| Master Heal | 134 | 25 |
| Battle Meditation | 138 | 35 |
| Force Deflection | 162 | 0 |
| Precognition | 178 | 0 |
| Force Enlightenment | 180 | 30 |
| Beast Trick | 182 | 20 |
| Beast Confusion | 184 | 30 |
| Determination (Shii-Cho Lightsaber Form) | 258 | 0 |
| Contention (Makashi Lightsaber Form) | 259 | 0 |
| Resilience (Soresu Lightsaber Form) | 260 | 0 |
| Aggression (Ataru Lightsaber Form) | 261 | 0 |
| Perseverance (Shien Lightsaber Form) | 262 | 0 |
| Ferocity (Juyo Lightsaber Form) | 264 | 0 |
| Force Channel | 265 | 0 |
| Breath Control | 270 | 20 |

What the character wears:

| Slot | Template | Name | Stack | Upgrades |
|---|---|---|---|---|
| belt | `a_belt_01` | {01}Adrenaline Amplifier | 1 | none |
| right arm | `a_band_c01` | {c01}<FullName>'s Armband | 1 | none |
| left arm | `a_shield_02` | Mandalorian Melee Shield | 1 | none |
| head | `a_helmet_09` | {09}Shielding Visor | 1 | none |
| implant | `e_imp3_05` | {imp3 05}Bavakar Strength System | 1 | none |
| hands | `a_gloves_14` | {14}Eriadu Strength Amplifier | 1 | none |
| right hand | `g_w_dblsbr008` | Double-Bladed Lightsaber | 1 | <FullName> Crystal{04_VL} (`qcrystal_4_4`), (no name) (``), {cr 13}Crystal, Opila (`u_l_crys_13`), {le 08}Pure Byrothsis Lens (`u_l_lens_08`), {em 08}Improved Fencing Emitter (`u_l_emit_08`), {ce 03}Ion Energy Cell (`u_l_cell_03`) |
| body | `a_robe_21` | {21}Ossus Keeper Robe | 1 | (no name) (``), (no name) (``) |

### p_mand (companion `NPC_*` 2, template `p_mand`)

The character has 26 levels of Soldier (row 0). Its total level is 26. It has 0 experience points. Its alignment is 38.

| Ability | In the file | With items worn |
|---|---|---|
| Strength | 20 (+5) | 22 (+6) |
| Dexterity | 12 (+1) | 12 (+1) |
| Constitution | 15 (+2) | 15 (+2) |
| Intelligence | 12 (+1) | 12 (+1) |
| Wisdom | 12 (+1) | 12 (+1) |
| Charisma | 12 (+1) | 12 (+1) |

| Skill (row) | Ranks in the file | Ranks with feats, items worn |
|---|---|---|
| Computer Use (0) | 0 | 0 |
| Demolitions (1) | 0 | 0 |
| Stealth (2) | 2 | 2 |
| Awareness (3) | 29 | 29 |
| Persuade (4) | 2 | 2 |
| Repair (5) | 0 | 0 |
| Security (6) | 0 | 0 |
| Treat Injury (7) | 27 | 27 |

| Number | In the file | As the game works it out |
|---|---|---|
| Hit points now | 364 (hp 36400) | 364 |
| Most hit points | 364 (max_hp) | 364 |
| Force points or Stamina now | 120 (fp 12000) | 120 |
| Force dice (max_fp) | 0 | 0 |
| Most Force points or Stamina (the bar) | - | 120 Stamina |
| Defense | - | 30 |
| Fortitude, Reflex and Will saves | - | +17, +9, +9 |
| Base attack bonus | - | +26 |

The character knows 33 feats: Two-Weapon Fighting (3), Armor Proficiency: Heavy (4), Armor Proficiency: Light (5), Armor Proficiency: Medium (6), Critical Strike (8), Improved Two-Weapon Fighting (9), Flurry (11), Improved Power Attack (17), Improved Power Blast (18), Improved Critical Strike (19), Improved Sniper Shot (20), Power Attack (28), Power Blast (29), Rapid Shot (30), Sniper Shot (31), Weapon Focus: Blaster Rifle (33), Weapon Focus: Melee Weapons (37), Weapon Proficiency: Blaster Pistol (39), Weapon Proficiency: Blaster Rifle (40), Weapon Proficiency: Melee Weapons (44), Weapon Specialization: Blaster Rifle (47), Weapon Specialization: Melee Weapons (51), Master Critical Strike (81), Master Power Blast (82), Master Power Attack (83), Toughness (84), Master Two-Weapon Fighting (85), Improved Toughness (123), Master Toughness (124), Close Combat (139), Regenerate Vitality Points (196), Mandalorian Courage (200), Implant Switching (203).

The character knows no Force powers.

What the character wears:

| Slot | Template | Name | Stack | Upgrades |
|---|---|---|---|---|
| right hand | `w_melee_20` | {20}Trandoshan Double-Blade | 1 | none |
| body | `a_heavy_x01` | {hvy x01}Mandalore's Armor | 1 | (no name) (``), (no name) (``) |
| second set, right hand | `w_brifle_10` | {10}Repeating Blaster Rifle | 1 | (no name) (``), (no name) (``), (no name) (``) |
| other slot | `g_i_crhide007` | Canderous' Hide | 1 | none |
| hands | `a_gloves_18` | {18}Gamorrean Power Gauntlets | 1 | none |

### p_visas (companion `NPC_*` 9, template `p_visas`)

The character has 25 levels of Jedi Sentinel (row 5). Its total level is 25. It has 0 experience points. Its alignment is 100.

| Ability | In the file | With items worn |
|---|---|---|
| Strength | 12 (+1) | 12 (+1) |
| Dexterity | 23 (+6) | 25 (+7) |
| Constitution | 12 (+1) | 12 (+1) |
| Intelligence | 10 (+0) | 10 (+0) |
| Wisdom | 12 (+1) | 12 (+1) |
| Charisma | 15 (+2) | 15 (+2) |

| Skill (row) | Ranks in the file | Ranks with feats, items worn |
|---|---|---|
| Computer Use (0) | 0 | 4 |
| Demolitions (1) | 0 | 0 |
| Stealth (2) | 28 | 28 |
| Awareness (3) | 28 | 28 |
| Persuade (4) | 0 | 0 |
| Repair (5) | 0 | 0 |
| Security (6) | 0 | 4 |
| Treat Injury (7) | 28 | 28 |

| Number | In the file | As the game works it out |
|---|---|---|
| Hit points now | 226 (hp 22600) | 226 |
| Most hit points | 226 (max_hp) | 226 |
| Force points or Stamina now | 157 (fp 15700) | 157 |
| Force dice (max_fp) | 132 | 132 |
| Most Force points or Stamina (the bar) | - | 157 Force points |
| Defense | - | 27 |
| Fortitude, Reflex and Will saves | - | +15, +22, +12 |
| Base attack bonus | - | +25 |

The character knows 29 feats: Advanced Jedi Defense (1), Two-Weapon Fighting (3), Critical Strike (8), Improved Two-Weapon Fighting (9), Flurry (11), Improved Critical Strike (19), Weapon Focus: Lightsaber (36), Weapon Proficiency: Blaster Pistol (39), Weapon Proficiency: Lightsaber (43), Weapon Proficiency: Melee Weapons (44), Master Flurry (53), Jedi Defense (55), Master Critical Strike (81), Toughness (84), Master Two-Weapon Fighting (85), Improved Flurry (91), Force Immunity: Fear (98), Force Immunity: Stun (99), Force Immunity: Paralysis (100), Jedi Sense (107), Regenerate Force Points (143), Finesse: Lightsabers (193), Regenerate Vitality Points (196), Unarmed Specialist I (212), Unarmed Specialist II (213), Unarmed Specialist III (214), Unarmed Specialist IV (215), Unarmed Specialist V (216), Unarmed Specialist VI (217).

| Force power | Row | Listed cost |
|---|---|---|
| Advanced Throw Lightsaber | 4 | 20 |
| Burst of Speed | 8 | 25 |
| Choke | 9 | 20 |
| Heal | 10 | 30 |
| Drain Life | 15 | 25 |
| Fear | 16 | 15 |
| Force Aura | 18 | 20 |
| Force Immunity | 20 | 25 |
| Force Valor | 22 | 25 |
| Force Push | 23 | 20 |
| Force Storm | 25 | 20 |
| Force Wave | 26 | 25 |
| Force Whirlwind | 27 | 25 |
| Improved Heal | 28 | 30 |
| Horror | 30 | 15 |
| Insanity | 31 | 15 |
| Knight Valor | 33 | 25 |
| Force Lightning | 35 | 20 |
| Master Valor | 36 | 25 |
| Force Resistance | 41 | 25 |
| Energy Resistance | 42 | 20 |
| Shock | 43 | 20 |
| Throw Lightsaber | 49 | 20 |
| Wound | 50 | 20 |
| Master Heal | 134 | 25 |
| Beast Trick | 182 | 20 |
| Determination (Shii-Cho Lightsaber Form) | 258 | 0 |
| Contention (Makashi Lightsaber Form) | 259 | 0 |
| Resilience (Soresu Lightsaber Form) | 260 | 0 |
| Aggression (Ataru Lightsaber Form) | 261 | 0 |
| Force Channel | 265 | 0 |

What the character wears:

| Slot | Template | Name | Stack | Upgrades |
|---|---|---|---|---|
| implant | `e_imp1_01` | {imp1 01}Reflex Package | 1 | none |
| hands | `a_gloves_11` | {11}Infiltrator Gloves | 1 | none |
| right arm | `a_shield_04` | Echani Shield | 1 | none |
| body | `g_a_clothes01` | Clothing | 1 | none |
| belt | `a_belt_13` | {13}Thermal Shield Generator | 1 | none |
| right hand | `g_w_dblsbr002` | Double-Bladed Lightsaber | 1 | {cr 14}Crystal, Eralam (`u_l_crys_14`), (no name) (``), {cr 05}Crystal, Dragite (`u_l_crys_05`), {le 06}Pure Kunda Lens (`u_l_lens_06`), {em 08}Improved Fencing Emitter (`u_l_emit_08`), (no name) (``) |

### Companions not in the fight

These companions are in the party table but not in the party when the save was made.

| Companion | Classes | Level | Hit points now | Most hit points | Force points or Stamina now | The bar | Powers |
|---|---|---|---|---|---|---|---|
| p_atton | Scoundrel 26 | 26 | 208 | 208 | 120 | 120 Stamina | 0 |
| p_baodur | Tech Specialist 19 | 19 | 152 | 152 | 86 | 120 Stamina | 0 |
| p_g0t0 | none kept | 6 | 66 | 66 | 130 | 130 Stamina | 0 |
| p_mira | Scout 25 | 25 | 250 | 250 | 110 | 110 Stamina | 0 |
| p_t3m4 | Expert Droid 25 | 25 | 188 | 300 | 130 | 140 Stamina | 0 |
| p_disciple | Soldier 21 | 21 | 306 | 306 | 24 | 140 Stamina | 0 |

### The party's inventory

The party shares 213 stacks of items.

Mining Laser (`mininglaser@101per`), {03}Stealth Field Generator (`a_belt_03`), Plasma Torch (`plasmatorch@101per`), Datapad: Peragus Depot Survey (`mine_datapad001@103per`), Space Suit (`lev40_spacesuit@103per`), Comlink (`comlink`), Telos Mining Shield (`100_fore01@102per`) x2, Miner Uniform (`mineruniform`), Advanced Mining Laser (`advancedminingla@102per`), Adrenal Alacrity (`g_i_adrnaline002`) x6, Datapad: Miner Log (`datapadminer1@105per`), Guidon Beacon (`guidonbeacon@105per`), Miner Log (`datapadminecoort@105per`), Datapad: Storage Log (`datapadminer003@105per`), {un 05}Flexible Underlay Mark I (`u_a_unde_05`), Mandalorian Melee Shield (`a_shield_02`) x2, (no name) (`classfit`), Mining Laser (`mininglaser@101per`), (no name) (`g_a_revan_02`), {imp3 01}Bio-Antidote System (`e_imp3_01`), {pp 05}Power Pulsator Mark II (`u_r_powe_05`), (no name) (`g_a_revan_01`), <FullName> Datapad (`medpcdatapad@152har`), {ov 02}Armorply Plating Mark I (`u_a_over_02`), {06}Gamorrean Gauntlets (`a_gloves_06`), {06}Vibrosword (`w_melee_06`) x2, {04}Blaster Rifle (`w_brifle_04`), Clothing (`g_a_clothes01`), Clothing (`g_a_clothes01`), Arkanian Energy Shield (`a_shield_03`) x4, {fc 05}Mandalorian Chamber Mark I (`u_r_firi_05`), Security Tunneler (`g_i_secspike01`) x8, Sonic Grenade (`g_w_sonicgren01`) x5, Deadly Sonic Mine (`g_i_trapkit015`) x2, Broken Item (`brokenitem`) x15, Adrenal Strength (`g_i_adrnaline001`) x9, Droid Neural Pacifier (`d_device_01`) x2, Parts (`g_i_parts01`) x30, Energy Shield (`a_shield_01`) x8, Mining Laser (`mininglaser@105per`) x3, Advanced Medpac (`g_i_medeqpmnt02`) x8, Adhesive Grenade (`g_w_adhsvgren001`) x8, Droid Motion Tracker (`d_tool_01`) x2, Adrenal Stamina (`g_i_adrnaline003`) x7, Repair Kit (`g_i_drdrepeqp001`) x12, Computer Spike (`g_i_progspike01`), Battle Stimulant (`g_i_cmbtshot001`) x4, {fc 03}Precision Chamber Mark I (`u_r_firi_03`) x2, Ion Grenade (`g_w_iongren01`) x6, {fc 01}Broadening Chamber Mark I (`u_r_firi_01`) x2, Arkanian Energy Shield (`a_shield_03`), Mining Laser (`mininglaser@101per`), {04}Stealth Field Enhancer (`a_helmet_04`), Modified Hold Out Blaster (`g_w_hldoblstr002@201tel`), Benok's Blaster (`benoksblaster@208tel`), Plasma Grenade (`g_w_firegren001`) x8, {ov 08}Heavy Bonded Plates Mark I (`u_a_over_08`), {imp4 01}Strength D-Package (`e_imp4_01`), {x05}Luxa's Disruptor (`w_blaste_x05`), {08}Exchange Negotiator (`w_melee_08`) x2, {imp4 03}Perception D-Package (`e_imp4_03`), Credentials (`drdtchcrds@203tel`), Droid Flame Thrower (`d_device_03`), Ithorian Passkey (`ith_key@204tel`), {14}Force Pike (`w_melee_14`), {13}Disruptor Rifle (`w_brifle_13`), Droid Advanced Upgrade Slot (`d_tool_04`), Droid Modular Plating Mark I (`d_armor_02`), Datapad {Shuttle} (`ptel_datapad@232tel`), Hyper-adrenal Strength (`g_i_adrnaline004`) x2, {med 07}Verpine Fiber Mesh (`a_medium_07`) x2, Security Spike Tunneler (`g_i_secspike02`) x2, Frag Grenade (`g_w_fraggren01`) x14, Droid Impact Armor Mark II (`d_armor_03`), Droid Deflector Mark II (`d_shield_02`) x2, Droid Defense Barrier (`d_shield_03`), Droid Machine Interface (`d_interface_03`), HK-47 Hide 0 (`g_i_crhide013`), HK-47 Hide 0 (`g_i_crhide013`), Droid Neural Scrambler (`d_device_05`), Datapad: Twi'lek Treasure Hunter (`twilek_datapad@702kor`), Thermal Detonator (`g_w_thermldet01`) x2, Datapad: Lonna Vash (`datapad_vash@702kor`), {mc 05}Ion Cell Mark II (`u_m_cell_05`), {07}Jal Shey Neophyte Armor (`a_robe_07`), Poison Grenade (`g_w_poisngren01`) x4, Advanced Repair Kit (`g_i_drdrepeqp002`) x5, Hyper-adrenal Alacrity (`g_i_adrnaline005`) x2, Datapad: Tuk'ata and Shyrak (`datapad_tukata@710kor`), {03}Energy Baton (`w_melee_03`), {pp 03}Basic Rylith Power Cell (`u_r_powe_03`), Blown out Datapad (`pad_shyrak@711kor`), {14}Eriadu Stealth Unit (`a_belt_14`), {x03}Ludo Kressh's Armband (`a_band_x03`), {imp3 04}Advanced Combat System (`e_imp3_04`), Hyper-adrenal Stamina (`g_i_adrnaline006`) x3, {fc 09}Beam Splitter Mark II (`u_r_firi_09`), {11}Jal Shey Advisor Armor (`a_robe_11`), Double-Bladed Lightsaber (`g_w_dblsbr003`), Phase Pulse Converter: Assembly (`phasepulseconver@402dxn`), Phase Pulse Converter: Power (`phasepulseps@402dxn`), HK-47 Hide 0 (`g_i_crhide013`), HK-47 Hide 0 (`g_i_crhide013`), {color 02}Crystal, Green (`u_l_colo_02`) x2, Droid Modular Plating Mark III (`d_armor_07`), Droid Energy Collector (`d_shield_04`), {11}Rodian Blade (`w_melee_11`), {09}Detonator Gloves (`a_gloves_09`), {hvy 08}Mandalorian Heavy Armor (`a_heavy_08`), {hvy 10}Mandalorian Assault Armor (`a_heavy_10`), {hvy 08}Mandalorian Heavy Armor (`a_heavy_08`), {hvy 10}Mandalorian Assault Armor (`a_heavy_10`), {hvy 07}Mandalorian Battle Armor (`a_heavy_07`), {09}Republic Blaster (`w_blaste_09`), {light 04}Mandalorian Combat Suit (`a_light_04`), {10}Unarmed Accuracy Gloves (`a_gloves_10`), Echani Shield (`a_shield_04`), {21}Echani Vibrosword (`w_melee_21`), CryoBan Grenade (`g_w_cryobgren001`) x3, {hvy 09}Verpine Zal Alloy Mesh (`a_heavy_09`) x2, {19}Mandalorian Assault Rifle (`w_brifle_19`), Double-Bladed Lightsaber (`g_w_dblsbr003`) x2, <FullName>'s Starport Visa (`firstnamesstarpo@501ond`), HK-47 Hide 0 (`g_i_crhide013`), HK-47 Hide 0 (`g_i_crhide013`), Droid Deflector Mark III (`d_shield_05`) x3, {imp2 06}Insight Implant (`e_imp2_06`), {20}Verpine Droid Disruptor (`w_brifle_20`), Hyper-battle Stimulant (`g_i_cmbtshot002`), {fc 07}Amplifying Chamber Mark II (`u_r_firi_07`), Remnants of S-0D3 (`pl_alibi_s0d3@512ond`), {18}Gand Silencer (`w_melee_18`) x2, HK-47 Hide 0 (`g_i_crhide013`), HK-47 Hide 0 (`g_i_crhide013`), Droid Dura Plating Mark I (`d_armor_09`), {pp 09}Advanced Rylith Power Cell (`u_r_powe_09`), HK-47 Hide 0 (`g_i_crhide013`), HK-47 Hide 0 (`g_i_crhide013`), Droid Unity Grid (`d_shield_06`) x4, Droid Perception Sensors (`d_tool_08`) x2, Clothing {Variant 01} (`g_a_clothes07`), Datapad: Azkul's Orders (`datapad_merc@610dan`), Construction Kit (`g_i_drdrepeqp003`) x2, {17}Heavy Sonic Blaster (`w_blaste_17`), Dead Salvager (`qu_deadsalvager1@610dan`), {color 05}Crystal, Violet (`u_l_colo_05`), Datapad: Mercenary Orders (`pl_mercorders@604dan`), {19}Nerve Amplifier Belt (`a_belt_19`) x2, Mandalorian Power Shield (`a_shield_05`) x2, {cr 09}Crystal, Velmorite (`u_l_crys_09`), Khoonda Security Card Key (`pl_khoonda_key@602dan`), Akkere's Hydrospanner (`akkere_spanner@602dan`), Lightsaber (`g_w_lghtsbr05`), HK-47 Hide 0 (`g_i_crhide013`), HK-47 Hide 0 (`g_i_crhide013`), Echani Dueling Shield (`a_shield_06`) x3, {17}Sith Power Gauntlets (`a_gloves_17`), Double-Bladed Lightsaber (`g_w_dblsbr002`), {08}Disruptor Carbine (`w_brifle_08`) x2, Freedon Nadd's Short Lightsaber (`w_sls_x02`), {cr 15}Crystal, Stygium (`u_l_crys_15`), {09}Dark Jedi Robe (`a_robe_09`), {hvy 13}Iotran Braceman Armor (`a_heavy_13`), {color 06}Crystal, Cyan (`u_l_colo_06`), Life Support Pack (`g_i_medeqpmnt03`) x5, {24}Zeison Sha Gloves (`a_gloves_24`) x2, {12}Jal Shey Perception Gloves (`a_gloves_12`), {cr 18}Crystal, Pontite (`u_l_crys_18`), {color 09}Crystal, Viridian (`u_l_colo_09`), {24}Shyarn (`w_melee_24`), {hvy 01}Battle Armor (`a_heavy_01`), {29}Improved Automation Gloves (`a_gloves_29`) x2, {gr 14}Superior Basket Hilt (`u_m_grip_14`), Droid Battle Upgrade (`d_tool_11`) x2, Droid Memory Upgrade (`d_tool_09`) x2, {color 03}Crystal, Yellow (`u_l_colo_03`), {ce 09}Superior Discharge Energy Cell (`u_l_cell_09`), {01}Blaster Pistol (`w_blaste_01`), {05}Vibroblade (`w_melee_05`), Verpine Prototype Shield (`a_shield_07`) x5, Kyber Dart (`w_rocket_04`), Echani Battle Stimulant (`g_i_cmbtshot003`) x2, {27}Qel-Droma Belt (`a_belt_27`), {28}Mandalorian Disintegrator (`w_blaste_28`), Average Frag Mine (`g_i_trapkit005`) x2, Droid CESS (`d_tool_13`) x2, Droid Warfare Upgrade (`d_tool_10`), HK Chassis (`hkpart02`), {12}Mandalorian Blaster (`w_blaste_12`), {23}Gand Shockstaff (`w_melee_23`), {26}Darth Malak's Armor (`a_robe_26`), {28}Force Shield (`a_helmet_28`), {med 11}Exar Kun's Light Battle Suit (`a_medium_11`), {05}Bowcaster (`w_brifle_05`), {22}Stabilizer Mask (`a_helmet_22`), Droid Ion Blast Mark II (`d_device_13`) x4, Droid Bio-Assault Spray (`d_device_10`), Droid Carbonite Emitter (`d_device_11`), Droid Scavenger Upgrade (`d_interface_13`), {27}Elite Watchman Blaster (`w_blaste_27`), Ion Rocket (`w_rocket_10`), {x02}Twi'lek Spinning Blade (`w_melee_x02`), {x03}Twi'lek Spinning Blade (`w_melee_x03`), HK-47 Hide 0 (`g_i_crhide013`), HK-47 Hide 0 (`g_i_crhide013`), Concussion Grenade (`g_w_stungren01`) x3, HK-47 Hide 0 (`g_i_crhide013`), HK-47 Hide 0 (`g_i_crhide013`), Droid Dura Plating Mark II (`d_armor_11`) x2, HK-47 Hide 0 (`g_i_crhide013`), HK-47 Hide 0 (`g_i_crhide013`), {cr 13}Crystal, Opila (`u_l_crys_13`), Double-Bladed Lightsaber (`g_w_dblsbr005`).

### Notes on the data

- Meetra Surik has 210 Force points with `max_fp` 162. This is not an error. The most Force points the game works out for this character are 243, because each level adds the Wisdom modifier (and in KOTOR 1 the Charisma modifier) to the Force dice.
- p_baodur has `max_fp` 48 in the file, but the restored sheet has none. A companion whose classes all have no Force die, and who lacks Force Sensitive, is given no Force points when a story is restored (`Restore::sheet`).
- p_g0t0 has no class levels in the file, at level 6. The restore keeps the template's own sheet for such a companion and sets only its scores, feats, powers and points.
- p_visas has 157 Force points with `max_fp` 132. This is not an error. The most Force points the game works out for this character are 157, because each level adds the Wisdom modifier (and in KOTOR 1 the Charisma modifier) to the Force dice.
- p_disciple has `max_fp` 24 in the file, but the restored sheet has none. A companion whose classes all have no Force die, and who lacks Force Sensitive, is given no Force points when a story is restored (`Restore::sheet`).
- These characters have no Force points, so their `fp` is Stamina, which pays for lightsaber and feat specials: p_atton (120 of 120), p_baodur (86 of 120), p_mand (120 of 120), p_g0t0 (130 of 130), p_mira (110 of 110), p_t3m4 (130 of 140), p_disciple (24 of 140).
- The restore could not bring this back: party: item classfit, not among this module's items or the install's.
- The restore could not bring this back: party: item g_a_revan_02, not among this module's items or the install's.
- The restore could not bring this back: party: item g_a_revan_01, not among this module's items or the install's.

## Darth Sion

The fight is in KOTOR 2 in module `903mal` ("Sion"). The save stands at waypoint `wp_sithass3_1`, at position (8.95, 75.70, 3.61), facing -179.9 degrees.
The save was made with kjk v0.20.0 (commit `3f27af6f8018255f37f731e800e87203df0322ff`). Its formats are save 92, snapshot 118, story 1. Its file's BLAKE3 hash is `8fee7fce3908446ef96ae2104cbdde95d5b200cf16cb69451f3caa96a5e312dd`.

Of the 9 characters in the party table, 1 fight: Meetra Surik. The party holds 11862 credits, 137 components and 216 chemicals. The party's AI setting is 0.

### Meetra Surik (the player's character)

The character has 20 levels of Jedi Guardian (row 3) and 9 levels of Jedi Weapon Master (row 11). Its total level is 29. It has 426905 experience points. Its alignment is 100.

| Ability | In the file | With items worn |
|---|---|---|
| Strength | 22 (+6) | 27 (+8) |
| Dexterity | 14 (+2) | 14 (+2) |
| Constitution | 18 (+4) | 19 (+4) |
| Intelligence | 14 (+2) | 14 (+2) |
| Wisdom | 14 (+2) | 18 (+4) |
| Charisma | 14 (+2) | 14 (+2) |

| Skill (row) | Ranks in the file | Ranks with feats, items worn |
|---|---|---|
| Computer Use (0) | 7 | 7 |
| Demolitions (1) | 0 | 0 |
| Stealth (2) | 0 | 0 |
| Awareness (3) | 17 | 17 |
| Persuade (4) | 32 | 32 |
| Repair (5) | 0 | 0 |
| Security (6) | 2 | 2 |
| Treat Injury (7) | 32 | 32 |

| Number | In the file | As the game works it out |
|---|---|---|
| Hit points now | 413 (hp 41300) | 413 |
| Most hit points | 413 (max_hp) | 413 |
| Force points or Stamina now | 253 (fp 25300) | 253 |
| Force dice (max_fp) | 174 | 174 |
| Most Force points or Stamina (the bar) | - | 290 Force points |
| Defense | - | 28 |
| Fortitude, Reflex and Will saves | - | +22, +20, +17 |
| Base attack bonus | - | +29 |

The character knows 47 feats: Two-Weapon Fighting (3), Armor Proficiency: Heavy (4), Armor Proficiency: Light (5), Armor Proficiency: Medium (6), Critical Strike (8), Improved Two-Weapon Fighting (9), Flurry (11), Improved Critical Strike (19), Power Attack (28), Power Blast (29), Rapid Shot (30), Sniper Shot (31), Weapon Focus: Lightsaber (36), Weapon Focus: Melee Weapons (37), Weapon Proficiency: Blaster Pistol (39), Weapon Proficiency: Blaster Rifle (40), Weapon Proficiency: Lightsaber (43), Weapon Proficiency: Melee Weapons (44), Weapon Specialization: Lightsaber (50), Jedi Defense (55), Master Critical Strike (81), Toughness (84), Master Two-Weapon Fighting (85), Improved Flurry (91), Force Jump (101), Improved Force Jump (102), Master Force Jump (103), Jedi Sense (107), Greater Prestige Sense (109), Force Sensitive (116), Regenerate Force Points (143), Superior Weapon Focus: Lightsaber I (156), Superior Two-Weapon Fighting I (159), Superior Two-Weapon Fighting II (160), Superior Two-Weapon Fighting III (161), Deflect (168), Inner Strength I (169), Inner Strength II (170), Increase Melee Damage I (172), Increase Melee Damage II (173), Force Chain (205), Complex Unarmed Animations (207), Unarmed Specialist I (212), Unarmed Specialist II (213), Unarmed Specialist III (214), Unarmed Specialist IV (215), Unarmed Specialist V (216).

| Force power | Row | Listed cost |
|---|---|---|
| Advanced Throw Lightsaber | 4 | 20 |
| Burst of Speed | 8 | 25 |
| Heal | 10 | 30 |
| Death Field | 11 | 25 |
| Disable Droid | 12 | 15 |
| Destroy Droid | 13 | 15 |
| Drain Life | 15 | 25 |
| Force Armor | 17 | 20 |
| Force Aura | 18 | 20 |
| Force Immunity | 20 | 25 |
| Force Valor | 22 | 25 |
| Force Shield | 24 | 20 |
| Force Storm | 25 | 20 |
| Improved Heal | 28 | 30 |
| Knight Valor | 33 | 25 |
| Knight Speed | 34 | 25 |
| Force Lightning | 35 | 20 |
| Master Valor | 36 | 25 |
| Master Speed | 37 | 25 |
| Force Resistance | 41 | 25 |
| Shock | 43 | 20 |
| Stun | 46 | 25 |
| Stun Droid | 47 | 15 |
| Throw Lightsaber | 49 | 20 |
| Master Heal | 134 | 25 |
| Battle Meditation | 138 | 35 |
| Force Deflection | 162 | 0 |
| Precognition | 178 | 0 |
| Force Enlightenment | 180 | 30 |
| Beast Trick | 182 | 20 |
| Beast Confusion | 184 | 30 |
| Determination (Shii-Cho Lightsaber Form) | 258 | 0 |
| Contention (Makashi Lightsaber Form) | 259 | 0 |
| Resilience (Soresu Lightsaber Form) | 260 | 0 |
| Aggression (Ataru Lightsaber Form) | 261 | 0 |
| Perseverance (Shien Lightsaber Form) | 262 | 0 |
| Ferocity (Juyo Lightsaber Form) | 264 | 0 |
| Force Channel | 265 | 0 |
| Breath Control | 270 | 20 |

What the character wears:

| Slot | Template | Name | Stack | Upgrades |
|---|---|---|---|---|
| belt | `a_belt_01` | {01}Adrenaline Amplifier | 1 | none |
| right arm | `a_band_c01` | {c01}<FullName>'s Armband | 1 | none |
| left arm | `a_shield_02` | Mandalorian Melee Shield | 1 | none |
| head | `a_helmet_09` | {09}Shielding Visor | 1 | none |
| implant | `e_imp3_05` | {imp3 05}Bavakar Strength System | 1 | none |
| hands | `a_gloves_14` | {14}Eriadu Strength Amplifier | 1 | none |
| right hand | `g_w_dblsbr008` | Double-Bladed Lightsaber | 1 | <FullName> Crystal{04_VL} (`qcrystal_4_4`), (no name) (``), {cr x23}Crystal, Hurrikaine (`u_l_crys_x23`), {le 08}Pure Byrothsis Lens (`u_l_lens_08`), {em 08}Improved Fencing Emitter (`u_l_emit_08`), {ce 03}Ion Energy Cell (`u_l_cell_03`) |
| body | `a_robe_30` | {30}Nomi's Robe | 1 | (no name) (``), (no name) (``) |

### Companions not in the fight

These companions are in the party table but not in the party when the save was made.

| Companion | Classes | Level | Hit points now | Most hit points | Force points or Stamina now | The bar | Powers |
|---|---|---|---|---|---|---|---|
| p_atton | Scoundrel 27 | 27 | 9 | 216 | 120 | 120 Stamina | 0 |
| p_remote | none kept | 1 | 58 | 150 | 100 | 100 Stamina | 0 |
| p_mand | Soldier 26 | 26 | 364 | 364 | 120 | 120 Stamina | 0 |
| p_g0t0 | none kept | 6 | 66 | 66 | 130 | 130 Stamina | 0 |
| p_mira | Scout 25 | 25 | 250 | 250 | 110 | 110 Stamina | 0 |
| p_t3m4 | Expert Droid 25 | 25 | 188 | 300 | 130 | 140 Stamina | 0 |
| p_visas | Jedi Sentinel 25 | 25 | 226 | 226 | 157 | 157 Force points | 31 |
| p_disciple | Soldier 21 | 21 | 1 | 306 | 24 | 140 Stamina | 0 |

### The party's inventory

The party shares 222 stacks of items.

Mining Laser (`mininglaser@101per`), {03}Stealth Field Generator (`a_belt_03`), Plasma Torch (`plasmatorch@101per`), Datapad: Peragus Depot Survey (`mine_datapad001@103per`), Space Suit (`lev40_spacesuit@103per`), Comlink (`comlink`), Telos Mining Shield (`100_fore01@102per`) x2, Miner Uniform (`mineruniform`), Advanced Mining Laser (`advancedminingla@102per`), Adrenal Alacrity (`g_i_adrnaline002`) x6, Datapad: Miner Log (`datapadminer1@105per`), Guidon Beacon (`guidonbeacon@105per`), Miner Log (`datapadminecoort@105per`), Datapad: Storage Log (`datapadminer003@105per`), {un 05}Flexible Underlay Mark I (`u_a_unde_05`), Mandalorian Melee Shield (`a_shield_02`) x2, (no name) (`classfit`), Mining Laser (`mininglaser@101per`), (no name) (`g_a_revan_02`), {imp3 01}Bio-Antidote System (`e_imp3_01`), {pp 05}Power Pulsator Mark II (`u_r_powe_05`), (no name) (`g_a_revan_01`), <FullName> Datapad (`medpcdatapad@152har`), {ov 02}Armorply Plating Mark I (`u_a_over_02`), {06}Gamorrean Gauntlets (`a_gloves_06`), {06}Vibrosword (`w_melee_06`) x2, {04}Blaster Rifle (`w_brifle_04`), Clothing (`g_a_clothes01`), Clothing (`g_a_clothes01`), Arkanian Energy Shield (`a_shield_03`) x4, {fc 05}Mandalorian Chamber Mark I (`u_r_firi_05`), Security Tunneler (`g_i_secspike01`) x8, Sonic Grenade (`g_w_sonicgren01`) x7, Deadly Sonic Mine (`g_i_trapkit015`) x2, Broken Item (`brokenitem`) x17, Adrenal Strength (`g_i_adrnaline001`) x9, Droid Neural Pacifier (`d_device_01`) x2, Parts (`g_i_parts01`) x30, Energy Shield (`a_shield_01`) x8, Mining Laser (`mininglaser@105per`) x3, Advanced Medpac (`g_i_medeqpmnt02`) x5, Adhesive Grenade (`g_w_adhsvgren001`) x8, Droid Motion Tracker (`d_tool_01`) x2, Adrenal Stamina (`g_i_adrnaline003`) x7, Repair Kit (`g_i_drdrepeqp001`) x12, Computer Spike (`g_i_progspike01`), Battle Stimulant (`g_i_cmbtshot001`) x4, {fc 03}Precision Chamber Mark I (`u_r_firi_03`) x2, Ion Grenade (`g_w_iongren01`) x6, {fc 01}Broadening Chamber Mark I (`u_r_firi_01`) x2, Arkanian Energy Shield (`a_shield_03`), Mining Laser (`mininglaser@101per`), {04}Stealth Field Enhancer (`a_helmet_04`), Modified Hold Out Blaster (`g_w_hldoblstr002@201tel`), Benok's Blaster (`benoksblaster@208tel`), Plasma Grenade (`g_w_firegren001`) x10, {ov 08}Heavy Bonded Plates Mark I (`u_a_over_08`), {imp4 01}Strength D-Package (`e_imp4_01`), {x05}Luxa's Disruptor (`w_blaste_x05`), {08}Exchange Negotiator (`w_melee_08`) x2, {imp4 03}Perception D-Package (`e_imp4_03`), Credentials (`drdtchcrds@203tel`), Droid Flame Thrower (`d_device_03`), Ithorian Passkey (`ith_key@204tel`), {14}Force Pike (`w_melee_14`), {13}Disruptor Rifle (`w_brifle_13`), Droid Advanced Upgrade Slot (`d_tool_04`), Droid Modular Plating Mark I (`d_armor_02`), Datapad {Shuttle} (`ptel_datapad@232tel`), Hyper-adrenal Strength (`g_i_adrnaline004`) x2, {med 07}Verpine Fiber Mesh (`a_medium_07`) x2, Security Spike Tunneler (`g_i_secspike02`) x2, Frag Grenade (`g_w_fraggren01`) x25, Droid Impact Armor Mark II (`d_armor_03`), Droid Deflector Mark II (`d_shield_02`) x2, Droid Defense Barrier (`d_shield_03`), Droid Machine Interface (`d_interface_03`), HK-47 Hide 0 (`g_i_crhide013`), HK-47 Hide 0 (`g_i_crhide013`), Droid Neural Scrambler (`d_device_05`), Datapad: Twi'lek Treasure Hunter (`twilek_datapad@702kor`), Thermal Detonator (`g_w_thermldet01`) x2, Datapad: Lonna Vash (`datapad_vash@702kor`), {mc 05}Ion Cell Mark II (`u_m_cell_05`), {07}Jal Shey Neophyte Armor (`a_robe_07`), Poison Grenade (`g_w_poisngren01`) x5, Advanced Repair Kit (`g_i_drdrepeqp002`) x5, Hyper-adrenal Alacrity (`g_i_adrnaline005`) x2, Datapad: Tuk'ata and Shyrak (`datapad_tukata@710kor`), {03}Energy Baton (`w_melee_03`), {pp 03}Basic Rylith Power Cell (`u_r_powe_03`), Blown out Datapad (`pad_shyrak@711kor`), {14}Eriadu Stealth Unit (`a_belt_14`), {x03}Ludo Kressh's Armband (`a_band_x03`), {imp3 04}Advanced Combat System (`e_imp3_04`), Hyper-adrenal Stamina (`g_i_adrnaline006`) x3, {fc 09}Beam Splitter Mark II (`u_r_firi_09`), {11}Jal Shey Advisor Armor (`a_robe_11`), Double-Bladed Lightsaber (`g_w_dblsbr003`), Phase Pulse Converter: Assembly (`phasepulseconver@402dxn`), Phase Pulse Converter: Power (`phasepulseps@402dxn`), HK-47 Hide 0 (`g_i_crhide013`), HK-47 Hide 0 (`g_i_crhide013`), {color 02}Crystal, Green (`u_l_colo_02`) x2, Droid Modular Plating Mark III (`d_armor_07`), Droid Energy Collector (`d_shield_04`), {11}Rodian Blade (`w_melee_11`), {09}Detonator Gloves (`a_gloves_09`), {hvy 08}Mandalorian Heavy Armor (`a_heavy_08`), {hvy 10}Mandalorian Assault Armor (`a_heavy_10`), {hvy 08}Mandalorian Heavy Armor (`a_heavy_08`), {hvy 10}Mandalorian Assault Armor (`a_heavy_10`), {hvy 07}Mandalorian Battle Armor (`a_heavy_07`), {09}Republic Blaster (`w_blaste_09`), {light 04}Mandalorian Combat Suit (`a_light_04`), {10}Unarmed Accuracy Gloves (`a_gloves_10`), Echani Shield (`a_shield_04`), {21}Echani Vibrosword (`w_melee_21`), CryoBan Grenade (`g_w_cryobgren001`) x6, {hvy 09}Verpine Zal Alloy Mesh (`a_heavy_09`) x2, {19}Mandalorian Assault Rifle (`w_brifle_19`), Double-Bladed Lightsaber (`g_w_dblsbr003`) x2, <FullName>'s Starport Visa (`firstnamesstarpo@501ond`), HK-47 Hide 0 (`g_i_crhide013`), HK-47 Hide 0 (`g_i_crhide013`), Droid Deflector Mark III (`d_shield_05`) x3, {imp2 06}Insight Implant (`e_imp2_06`), {20}Verpine Droid Disruptor (`w_brifle_20`), Hyper-battle Stimulant (`g_i_cmbtshot002`), {fc 07}Amplifying Chamber Mark II (`u_r_firi_07`), Remnants of S-0D3 (`pl_alibi_s0d3@512ond`), {18}Gand Silencer (`w_melee_18`) x2, HK-47 Hide 0 (`g_i_crhide013`), HK-47 Hide 0 (`g_i_crhide013`), Droid Dura Plating Mark I (`d_armor_09`), {pp 09}Advanced Rylith Power Cell (`u_r_powe_09`), HK-47 Hide 0 (`g_i_crhide013`), HK-47 Hide 0 (`g_i_crhide013`), Droid Unity Grid (`d_shield_06`) x4, Droid Perception Sensors (`d_tool_08`) x2, Clothing {Variant 01} (`g_a_clothes07`), Datapad: Azkul's Orders (`datapad_merc@610dan`), Construction Kit (`g_i_drdrepeqp003`) x2, {17}Heavy Sonic Blaster (`w_blaste_17`), Dead Salvager (`qu_deadsalvager1@610dan`), {color 05}Crystal, Violet (`u_l_colo_05`), Datapad: Mercenary Orders (`pl_mercorders@604dan`), {19}Nerve Amplifier Belt (`a_belt_19`) x2, Mandalorian Power Shield (`a_shield_05`) x2, {cr 09}Crystal, Velmorite (`u_l_crys_09`), Khoonda Security Card Key (`pl_khoonda_key@602dan`), Akkere's Hydrospanner (`akkere_spanner@602dan`), Lightsaber (`g_w_lghtsbr05`), HK-47 Hide 0 (`g_i_crhide013`), HK-47 Hide 0 (`g_i_crhide013`), Echani Dueling Shield (`a_shield_06`) x4, {17}Sith Power Gauntlets (`a_gloves_17`), Double-Bladed Lightsaber (`g_w_dblsbr002`), {08}Disruptor Carbine (`w_brifle_08`) x2, Freedon Nadd's Short Lightsaber (`w_sls_x02`), {cr 15}Crystal, Stygium (`u_l_crys_15`), {09}Dark Jedi Robe (`a_robe_09`), {hvy 13}Iotran Braceman Armor (`a_heavy_13`) x2, {color 06}Crystal, Cyan (`u_l_colo_06`), Life Support Pack (`g_i_medeqpmnt03`) x15, {24}Zeison Sha Gloves (`a_gloves_24`) x3, {21}Ossus Keeper Robe (`a_robe_21`), {12}Jal Shey Perception Gloves (`a_gloves_12`), {cr 18}Crystal, Pontite (`u_l_crys_18`), {color 09}Crystal, Viridian (`u_l_colo_09`), {24}Shyarn (`w_melee_24`), {hvy 01}Battle Armor (`a_heavy_01`), {29}Improved Automation Gloves (`a_gloves_29`) x3, {gr 14}Superior Basket Hilt (`u_m_grip_14`), Droid Battle Upgrade (`d_tool_11`) x2, Droid Memory Upgrade (`d_tool_09`) x2, {color 03}Crystal, Yellow (`u_l_colo_03`), {ce 09}Superior Discharge Energy Cell (`u_l_cell_09`), {01}Blaster Pistol (`w_blaste_01`), {05}Vibroblade (`w_melee_05`), Verpine Prototype Shield (`a_shield_07`) x6, Kyber Dart (`w_rocket_04`), Echani Battle Stimulant (`g_i_cmbtshot003`) x2, {27}Qel-Droma Belt (`a_belt_27`), {28}Mandalorian Disintegrator (`w_blaste_28`) x3, Average Frag Mine (`g_i_trapkit005`) x2, Droid CESS (`d_tool_13`) x2, Droid Warfare Upgrade (`d_tool_10`), HK Chassis (`hkpart02`), {12}Mandalorian Blaster (`w_blaste_12`), {23}Gand Shockstaff (`w_melee_23`), {26}Darth Malak's Armor (`a_robe_26`), {28}Force Shield (`a_helmet_28`), {med 11}Exar Kun's Light Battle Suit (`a_medium_11`), {05}Bowcaster (`w_brifle_05`), {22}Stabilizer Mask (`a_helmet_22`), Droid Ion Blast Mark II (`d_device_13`) x4, Droid Bio-Assault Spray (`d_device_10`), Droid Carbonite Emitter (`d_device_11`), Droid Scavenger Upgrade (`d_interface_13`), {27}Elite Watchman Blaster (`w_blaste_27`), Ion Rocket (`w_rocket_10`), {x02}Twi'lek Spinning Blade (`w_melee_x02`), {x03}Twi'lek Spinning Blade (`w_melee_x03`), HK-47 Hide 0 (`g_i_crhide013`), HK-47 Hide 0 (`g_i_crhide013`), Concussion Grenade (`g_w_stungren01`) x3, HK-47 Hide 0 (`g_i_crhide013`), HK-47 Hide 0 (`g_i_crhide013`), Droid Dura Plating Mark II (`d_armor_11`) x2, HK-47 Hide 0 (`g_i_crhide013`), HK-47 Hide 0 (`g_i_crhide013`), {cr 13}Crystal, Opila (`u_l_crys_13`) x2, Double-Bladed Lightsaber (`g_w_dblsbr005`), {imp3 09}Physical Boost System (`e_imp3_09`), {color 04}Crystal, Red (`u_l_colo_04`), Short Lightsaber (`g_w_shortsbr11`), {mc 14}Vibration Cell Mark IV (`u_m_cell_14`), {28}Immortality Belt (`a_belt_28`), {28}Disruption Gloves (`a_gloves_28`), {imp3 08}Numbness System (`e_imp3_08`), {med 14}Electromesh Armor (`a_medium_14`).

### Notes on the data

- Meetra Surik has 253 Force points with `max_fp` 174. This is not an error. The most Force points the game works out for this character are 290, because each level adds the Wisdom modifier (and in KOTOR 1 the Charisma modifier) to the Force dice.
- p_atton has 9 of 216 hit points. The character is not in the fight, so this does not change the benchmark. The party table keeps the points the companion had when it left the party.
- p_remote has no class levels in the file, at level 1. The restore keeps the template's own sheet for such a companion and sets only its scores, feats, powers and points.
- p_g0t0 has no class levels in the file, at level 6. The restore keeps the template's own sheet for such a companion and sets only its scores, feats, powers and points.
- p_visas has 157 Force points with `max_fp` 132. This is not an error. The most Force points the game works out for this character are 157, because each level adds the Wisdom modifier (and in KOTOR 1 the Charisma modifier) to the Force dice.
- p_disciple has `max_fp` 24 in the file, but the restored sheet has none. A companion whose classes all have no Force die, and who lacks Force Sensitive, is given no Force points when a story is restored (`Restore::sheet`).
- p_disciple has 1 of 306 hit points. The character is not in the fight, so this does not change the benchmark. The party table keeps the points the companion had when it left the party.
- These characters have no Force points, so their `fp` is Stamina, which pays for lightsaber and feat specials: p_atton (120 of 120), p_remote (100 of 100), p_mand (120 of 120), p_g0t0 (130 of 130), p_mira (110 of 110), p_t3m4 (130 of 140), p_disciple (24 of 140).
- The restore could not bring this back: party: item classfit, not among this module's items or the install's.
- The restore could not bring this back: party: item g_a_revan_02, not among this module's items or the install's.
- The restore could not bring this back: party: item g_a_revan_01, not among this module's items or the install's.

## Darth Traya

The fight is in KOTOR 2 in module `904mal` ("Malachor V - Trayus Core"). The save stands at waypoint `from_903mal`, at position (0.07, -55.99, 1.09), facing 90.0 degrees.
The save was made with kjk v0.20.0 (commit `3f27af6f8018255f37f731e800e87203df0322ff`). Its formats are save 92, snapshot 118, story 1. Its file's BLAKE3 hash is `ab6f494f5b4740c19178c2cab132aca5bc163f0540e4a5238565f89cfc05062d`.

Of the 9 characters in the party table, 1 fight: Meetra Surik. The party holds 11862 credits, 137 components and 216 chemicals. The party's AI setting is 0.

### Meetra Surik (the player's character)

The character has 20 levels of Jedi Guardian (row 3) and 9 levels of Jedi Weapon Master (row 11). Its total level is 29. It has 426905 experience points. Its alignment is 100.

| Ability | In the file | With items worn |
|---|---|---|
| Strength | 22 (+6) | 27 (+8) |
| Dexterity | 14 (+2) | 14 (+2) |
| Constitution | 18 (+4) | 19 (+4) |
| Intelligence | 14 (+2) | 14 (+2) |
| Wisdom | 14 (+2) | 18 (+4) |
| Charisma | 14 (+2) | 14 (+2) |

| Skill (row) | Ranks in the file | Ranks with feats, items worn |
|---|---|---|
| Computer Use (0) | 7 | 7 |
| Demolitions (1) | 0 | 0 |
| Stealth (2) | 0 | 0 |
| Awareness (3) | 17 | 17 |
| Persuade (4) | 32 | 32 |
| Repair (5) | 0 | 0 |
| Security (6) | 2 | 2 |
| Treat Injury (7) | 32 | 32 |

| Number | In the file | As the game works it out |
|---|---|---|
| Hit points now | 413 (hp 41300) | 413 |
| Most hit points | 413 (max_hp) | 413 |
| Force points or Stamina now | 253 (fp 25300) | 253 |
| Force dice (max_fp) | 174 | 174 |
| Most Force points or Stamina (the bar) | - | 290 Force points |
| Defense | - | 28 |
| Fortitude, Reflex and Will saves | - | +22, +20, +17 |
| Base attack bonus | - | +29 |

The character knows 47 feats: Two-Weapon Fighting (3), Armor Proficiency: Heavy (4), Armor Proficiency: Light (5), Armor Proficiency: Medium (6), Critical Strike (8), Improved Two-Weapon Fighting (9), Flurry (11), Improved Critical Strike (19), Power Attack (28), Power Blast (29), Rapid Shot (30), Sniper Shot (31), Weapon Focus: Lightsaber (36), Weapon Focus: Melee Weapons (37), Weapon Proficiency: Blaster Pistol (39), Weapon Proficiency: Blaster Rifle (40), Weapon Proficiency: Lightsaber (43), Weapon Proficiency: Melee Weapons (44), Weapon Specialization: Lightsaber (50), Jedi Defense (55), Master Critical Strike (81), Toughness (84), Master Two-Weapon Fighting (85), Improved Flurry (91), Force Jump (101), Improved Force Jump (102), Master Force Jump (103), Jedi Sense (107), Greater Prestige Sense (109), Force Sensitive (116), Regenerate Force Points (143), Superior Weapon Focus: Lightsaber I (156), Superior Two-Weapon Fighting I (159), Superior Two-Weapon Fighting II (160), Superior Two-Weapon Fighting III (161), Deflect (168), Inner Strength I (169), Inner Strength II (170), Increase Melee Damage I (172), Increase Melee Damage II (173), Force Chain (205), Complex Unarmed Animations (207), Unarmed Specialist I (212), Unarmed Specialist II (213), Unarmed Specialist III (214), Unarmed Specialist IV (215), Unarmed Specialist V (216).

| Force power | Row | Listed cost |
|---|---|---|
| Advanced Throw Lightsaber | 4 | 20 |
| Burst of Speed | 8 | 25 |
| Heal | 10 | 30 |
| Death Field | 11 | 25 |
| Disable Droid | 12 | 15 |
| Destroy Droid | 13 | 15 |
| Drain Life | 15 | 25 |
| Force Armor | 17 | 20 |
| Force Aura | 18 | 20 |
| Force Immunity | 20 | 25 |
| Force Valor | 22 | 25 |
| Force Shield | 24 | 20 |
| Force Storm | 25 | 20 |
| Improved Heal | 28 | 30 |
| Knight Valor | 33 | 25 |
| Knight Speed | 34 | 25 |
| Force Lightning | 35 | 20 |
| Master Valor | 36 | 25 |
| Master Speed | 37 | 25 |
| Force Resistance | 41 | 25 |
| Shock | 43 | 20 |
| Stun | 46 | 25 |
| Stun Droid | 47 | 15 |
| Throw Lightsaber | 49 | 20 |
| Master Heal | 134 | 25 |
| Battle Meditation | 138 | 35 |
| Force Deflection | 162 | 0 |
| Precognition | 178 | 0 |
| Force Enlightenment | 180 | 30 |
| Beast Trick | 182 | 20 |
| Beast Confusion | 184 | 30 |
| Determination (Shii-Cho Lightsaber Form) | 258 | 0 |
| Contention (Makashi Lightsaber Form) | 259 | 0 |
| Resilience (Soresu Lightsaber Form) | 260 | 0 |
| Aggression (Ataru Lightsaber Form) | 261 | 0 |
| Perseverance (Shien Lightsaber Form) | 262 | 0 |
| Ferocity (Juyo Lightsaber Form) | 264 | 0 |
| Force Channel | 265 | 0 |
| Breath Control | 270 | 20 |

What the character wears:

| Slot | Template | Name | Stack | Upgrades |
|---|---|---|---|---|
| belt | `a_belt_01` | {01}Adrenaline Amplifier | 1 | none |
| right arm | `a_band_c01` | {c01}<FullName>'s Armband | 1 | none |
| left arm | `a_shield_02` | Mandalorian Melee Shield | 1 | none |
| head | `a_helmet_09` | {09}Shielding Visor | 1 | none |
| implant | `e_imp3_05` | {imp3 05}Bavakar Strength System | 1 | none |
| hands | `a_gloves_14` | {14}Eriadu Strength Amplifier | 1 | none |
| right hand | `g_w_dblsbr008` | Double-Bladed Lightsaber | 1 | <FullName> Crystal{04_VL} (`qcrystal_4_4`), (no name) (``), {cr x23}Crystal, Hurrikaine (`u_l_crys_x23`), {le 08}Pure Byrothsis Lens (`u_l_lens_08`), {em 08}Improved Fencing Emitter (`u_l_emit_08`), {ce 03}Ion Energy Cell (`u_l_cell_03`) |
| body | `a_robe_30` | {30}Nomi's Robe | 1 | (no name) (``), (no name) (``) |

### Companions not in the fight

These companions are in the party table but not in the party when the save was made.

| Companion | Classes | Level | Hit points now | Most hit points | Force points or Stamina now | The bar | Powers |
|---|---|---|---|---|---|---|---|
| p_atton | Scoundrel 27 | 27 | 9 | 216 | 120 | 120 Stamina | 0 |
| p_remote | none kept | 1 | 58 | 150 | 100 | 100 Stamina | 0 |
| p_mand | Soldier 26 | 26 | 364 | 364 | 120 | 120 Stamina | 0 |
| p_g0t0 | none kept | 6 | 66 | 66 | 130 | 130 Stamina | 0 |
| p_mira | Scout 25 | 25 | 250 | 250 | 110 | 110 Stamina | 0 |
| p_t3m4 | Expert Droid 25 | 25 | 188 | 300 | 130 | 140 Stamina | 0 |
| p_visas | Jedi Sentinel 25 | 25 | 226 | 226 | 157 | 157 Force points | 31 |
| p_disciple | Soldier 21 | 21 | 1 | 306 | 24 | 140 Stamina | 0 |

### The party's inventory

The party shares 232 stacks of items.

Mining Laser (`mininglaser@101per`), {03}Stealth Field Generator (`a_belt_03`), Plasma Torch (`plasmatorch@101per`), Datapad: Peragus Depot Survey (`mine_datapad001@103per`), Space Suit (`lev40_spacesuit@103per`), Comlink (`comlink`), Telos Mining Shield (`100_fore01@102per`) x2, Miner Uniform (`mineruniform`), Advanced Mining Laser (`advancedminingla@102per`), Adrenal Alacrity (`g_i_adrnaline002`) x6, Datapad: Miner Log (`datapadminer1@105per`), Guidon Beacon (`guidonbeacon@105per`), Miner Log (`datapadminecoort@105per`), Datapad: Storage Log (`datapadminer003@105per`), {un 05}Flexible Underlay Mark I (`u_a_unde_05`), Mandalorian Melee Shield (`a_shield_02`) x2, (no name) (`classfit`), Mining Laser (`mininglaser@101per`), (no name) (`g_a_revan_02`), {imp3 01}Bio-Antidote System (`e_imp3_01`), {pp 05}Power Pulsator Mark II (`u_r_powe_05`), (no name) (`g_a_revan_01`), <FullName> Datapad (`medpcdatapad@152har`), {ov 02}Armorply Plating Mark I (`u_a_over_02`), {06}Gamorrean Gauntlets (`a_gloves_06`), {06}Vibrosword (`w_melee_06`) x2, {04}Blaster Rifle (`w_brifle_04`), Clothing (`g_a_clothes01`), Clothing (`g_a_clothes01`), Arkanian Energy Shield (`a_shield_03`) x4, {fc 05}Mandalorian Chamber Mark I (`u_r_firi_05`), Security Tunneler (`g_i_secspike01`) x8, Sonic Grenade (`g_w_sonicgren01`) x8, Deadly Sonic Mine (`g_i_trapkit015`) x2, Broken Item (`brokenitem`) x17, Adrenal Strength (`g_i_adrnaline001`) x9, Droid Neural Pacifier (`d_device_01`) x2, Parts (`g_i_parts01`) x30, Energy Shield (`a_shield_01`) x8, Mining Laser (`mininglaser@105per`) x3, Advanced Medpac (`g_i_medeqpmnt02`) x5, Adhesive Grenade (`g_w_adhsvgren001`) x9, Droid Motion Tracker (`d_tool_01`) x2, Adrenal Stamina (`g_i_adrnaline003`) x7, Repair Kit (`g_i_drdrepeqp001`) x12, Computer Spike (`g_i_progspike01`), Battle Stimulant (`g_i_cmbtshot001`) x4, {fc 03}Precision Chamber Mark I (`u_r_firi_03`) x2, Ion Grenade (`g_w_iongren01`) x6, {fc 01}Broadening Chamber Mark I (`u_r_firi_01`) x2, Arkanian Energy Shield (`a_shield_03`), Mining Laser (`mininglaser@101per`), {04}Stealth Field Enhancer (`a_helmet_04`), Modified Hold Out Blaster (`g_w_hldoblstr002@201tel`), Benok's Blaster (`benoksblaster@208tel`), Plasma Grenade (`g_w_firegren001`) x10, {ov 08}Heavy Bonded Plates Mark I (`u_a_over_08`), {imp4 01}Strength D-Package (`e_imp4_01`), {x05}Luxa's Disruptor (`w_blaste_x05`), {08}Exchange Negotiator (`w_melee_08`) x2, {imp4 03}Perception D-Package (`e_imp4_03`), Credentials (`drdtchcrds@203tel`), Droid Flame Thrower (`d_device_03`), Ithorian Passkey (`ith_key@204tel`), {14}Force Pike (`w_melee_14`), {13}Disruptor Rifle (`w_brifle_13`), Droid Advanced Upgrade Slot (`d_tool_04`), Droid Modular Plating Mark I (`d_armor_02`), Datapad {Shuttle} (`ptel_datapad@232tel`), Hyper-adrenal Strength (`g_i_adrnaline004`) x2, {med 07}Verpine Fiber Mesh (`a_medium_07`) x2, Security Spike Tunneler (`g_i_secspike02`) x2, Frag Grenade (`g_w_fraggren01`) x25, Droid Impact Armor Mark II (`d_armor_03`), Droid Deflector Mark II (`d_shield_02`) x2, Droid Defense Barrier (`d_shield_03`), Droid Machine Interface (`d_interface_03`), HK-47 Hide 0 (`g_i_crhide013`), HK-47 Hide 0 (`g_i_crhide013`), Droid Neural Scrambler (`d_device_05`), Datapad: Twi'lek Treasure Hunter (`twilek_datapad@702kor`), Thermal Detonator (`g_w_thermldet01`) x2, Datapad: Lonna Vash (`datapad_vash@702kor`), {mc 05}Ion Cell Mark II (`u_m_cell_05`), {07}Jal Shey Neophyte Armor (`a_robe_07`), Poison Grenade (`g_w_poisngren01`) x5, Advanced Repair Kit (`g_i_drdrepeqp002`) x5, Hyper-adrenal Alacrity (`g_i_adrnaline005`) x2, Datapad: Tuk'ata and Shyrak (`datapad_tukata@710kor`), {03}Energy Baton (`w_melee_03`), {pp 03}Basic Rylith Power Cell (`u_r_powe_03`), Blown out Datapad (`pad_shyrak@711kor`), {14}Eriadu Stealth Unit (`a_belt_14`), {x03}Ludo Kressh's Armband (`a_band_x03`), {imp3 04}Advanced Combat System (`e_imp3_04`), Hyper-adrenal Stamina (`g_i_adrnaline006`) x3, {fc 09}Beam Splitter Mark II (`u_r_firi_09`), {11}Jal Shey Advisor Armor (`a_robe_11`), Double-Bladed Lightsaber (`g_w_dblsbr003`), Phase Pulse Converter: Assembly (`phasepulseconver@402dxn`), Phase Pulse Converter: Power (`phasepulseps@402dxn`), HK-47 Hide 0 (`g_i_crhide013`), HK-47 Hide 0 (`g_i_crhide013`), {color 02}Crystal, Green (`u_l_colo_02`) x2, Droid Modular Plating Mark III (`d_armor_07`), Droid Energy Collector (`d_shield_04`), {11}Rodian Blade (`w_melee_11`), {09}Detonator Gloves (`a_gloves_09`), {hvy 08}Mandalorian Heavy Armor (`a_heavy_08`), {hvy 10}Mandalorian Assault Armor (`a_heavy_10`), {hvy 08}Mandalorian Heavy Armor (`a_heavy_08`), {hvy 10}Mandalorian Assault Armor (`a_heavy_10`), {hvy 07}Mandalorian Battle Armor (`a_heavy_07`), {09}Republic Blaster (`w_blaste_09`), {light 04}Mandalorian Combat Suit (`a_light_04`), {10}Unarmed Accuracy Gloves (`a_gloves_10`), Echani Shield (`a_shield_04`), {21}Echani Vibrosword (`w_melee_21`), CryoBan Grenade (`g_w_cryobgren001`) x7, {hvy 09}Verpine Zal Alloy Mesh (`a_heavy_09`) x2, {19}Mandalorian Assault Rifle (`w_brifle_19`), Double-Bladed Lightsaber (`g_w_dblsbr003`) x2, <FullName>'s Starport Visa (`firstnamesstarpo@501ond`), HK-47 Hide 0 (`g_i_crhide013`), HK-47 Hide 0 (`g_i_crhide013`), Droid Deflector Mark III (`d_shield_05`) x3, {imp2 06}Insight Implant (`e_imp2_06`), {20}Verpine Droid Disruptor (`w_brifle_20`), Hyper-battle Stimulant (`g_i_cmbtshot002`), {fc 07}Amplifying Chamber Mark II (`u_r_firi_07`), Remnants of S-0D3 (`pl_alibi_s0d3@512ond`), {18}Gand Silencer (`w_melee_18`) x2, HK-47 Hide 0 (`g_i_crhide013`), HK-47 Hide 0 (`g_i_crhide013`), Droid Dura Plating Mark I (`d_armor_09`), {pp 09}Advanced Rylith Power Cell (`u_r_powe_09`), HK-47 Hide 0 (`g_i_crhide013`), HK-47 Hide 0 (`g_i_crhide013`), Droid Unity Grid (`d_shield_06`) x4, Droid Perception Sensors (`d_tool_08`) x2, Clothing {Variant 01} (`g_a_clothes07`), Datapad: Azkul's Orders (`datapad_merc@610dan`), Construction Kit (`g_i_drdrepeqp003`) x2, {17}Heavy Sonic Blaster (`w_blaste_17`), Dead Salvager (`qu_deadsalvager1@610dan`), {color 05}Crystal, Violet (`u_l_colo_05`), Datapad: Mercenary Orders (`pl_mercorders@604dan`), {19}Nerve Amplifier Belt (`a_belt_19`) x2, Mandalorian Power Shield (`a_shield_05`) x2, {cr 09}Crystal, Velmorite (`u_l_crys_09`), Khoonda Security Card Key (`pl_khoonda_key@602dan`), Akkere's Hydrospanner (`akkere_spanner@602dan`), Lightsaber (`g_w_lghtsbr05`), HK-47 Hide 0 (`g_i_crhide013`), HK-47 Hide 0 (`g_i_crhide013`), Echani Dueling Shield (`a_shield_06`) x4, {17}Sith Power Gauntlets (`a_gloves_17`), Double-Bladed Lightsaber (`g_w_dblsbr002`), {08}Disruptor Carbine (`w_brifle_08`) x2, Freedon Nadd's Short Lightsaber (`w_sls_x02`), {cr 15}Crystal, Stygium (`u_l_crys_15`), {09}Dark Jedi Robe (`a_robe_09`), {hvy 13}Iotran Braceman Armor (`a_heavy_13`) x2, {color 06}Crystal, Cyan (`u_l_colo_06`), Life Support Pack (`g_i_medeqpmnt03`) x18, {24}Zeison Sha Gloves (`a_gloves_24`) x3, {21}Ossus Keeper Robe (`a_robe_21`), {12}Jal Shey Perception Gloves (`a_gloves_12`), {cr 18}Crystal, Pontite (`u_l_crys_18`), {color 09}Crystal, Viridian (`u_l_colo_09`), {24}Shyarn (`w_melee_24`), {hvy 01}Battle Armor (`a_heavy_01`), {29}Improved Automation Gloves (`a_gloves_29`) x3, {gr 14}Superior Basket Hilt (`u_m_grip_14`), Droid Battle Upgrade (`d_tool_11`) x2, Droid Memory Upgrade (`d_tool_09`) x2, {color 03}Crystal, Yellow (`u_l_colo_03`), {ce 09}Superior Discharge Energy Cell (`u_l_cell_09`), {01}Blaster Pistol (`w_blaste_01`), {05}Vibroblade (`w_melee_05`), Verpine Prototype Shield (`a_shield_07`) x8, Kyber Dart (`w_rocket_04`), Echani Battle Stimulant (`g_i_cmbtshot003`) x2, {27}Qel-Droma Belt (`a_belt_27`), {28}Mandalorian Disintegrator (`w_blaste_28`) x3, Average Frag Mine (`g_i_trapkit005`) x2, Droid CESS (`d_tool_13`) x2, Droid Warfare Upgrade (`d_tool_10`), HK Chassis (`hkpart02`), {12}Mandalorian Blaster (`w_blaste_12`), {23}Gand Shockstaff (`w_melee_23`), {26}Darth Malak's Armor (`a_robe_26`), {28}Force Shield (`a_helmet_28`), {med 11}Exar Kun's Light Battle Suit (`a_medium_11`), {05}Bowcaster (`w_brifle_05`), {22}Stabilizer Mask (`a_helmet_22`), Droid Ion Blast Mark II (`d_device_13`) x4, Droid Bio-Assault Spray (`d_device_10`), Droid Carbonite Emitter (`d_device_11`), Droid Scavenger Upgrade (`d_interface_13`), {27}Elite Watchman Blaster (`w_blaste_27`), Ion Rocket (`w_rocket_10`), {x02}Twi'lek Spinning Blade (`w_melee_x02`), {x03}Twi'lek Spinning Blade (`w_melee_x03`), HK-47 Hide 0 (`g_i_crhide013`), HK-47 Hide 0 (`g_i_crhide013`), Concussion Grenade (`g_w_stungren01`) x3, HK-47 Hide 0 (`g_i_crhide013`), HK-47 Hide 0 (`g_i_crhide013`), Droid Dura Plating Mark II (`d_armor_11`) x2, HK-47 Hide 0 (`g_i_crhide013`), HK-47 Hide 0 (`g_i_crhide013`), {cr 13}Crystal, Opila (`u_l_crys_13`) x2, Double-Bladed Lightsaber (`g_w_dblsbr005`), {imp3 09}Physical Boost System (`e_imp3_09`), {color 04}Crystal, Red (`u_l_colo_04`), Short Lightsaber (`g_w_shortsbr11`), {hvy 12}M'uhk'gfa (`a_heavy_12`), {mc 14}Vibration Cell Mark IV (`u_m_cell_14`), {28}Immortality Belt (`a_belt_28`), {28}Disruption Gloves (`a_gloves_28`), {imp3 08}Numbness System (`e_imp3_08`), {med 14}Electromesh Armor (`a_medium_14`), {un 28}Strengthening Underlay Mark V (`u_a_unde_28`), {30}Freedon Nadd's Blaster (`w_blaste_30`), {light 14}Zabrak Field Armor (`a_light_14`), {30}Force Focusing Visor (`a_helmet_30`) x2, {ov 28}Ablative Plating Mark IV (`u_a_over_28`), {18}Dark Jedi Master Robe (`a_robe_18`), Lightsaber (`g_w_lghtsbr02`), {em 12}Expert Fencing Emitter (`u_l_emit_12`), {cr 21}Crystal, Solari (`u_l_crys_21`).

### Notes on the data

- Meetra Surik has 253 Force points with `max_fp` 174. This is not an error. The most Force points the game works out for this character are 290, because each level adds the Wisdom modifier (and in KOTOR 1 the Charisma modifier) to the Force dice.
- p_atton has 9 of 216 hit points. The character is not in the fight, so this does not change the benchmark. The party table keeps the points the companion had when it left the party.
- p_remote has no class levels in the file, at level 1. The restore keeps the template's own sheet for such a companion and sets only its scores, feats, powers and points.
- p_g0t0 has no class levels in the file, at level 6. The restore keeps the template's own sheet for such a companion and sets only its scores, feats, powers and points.
- p_visas has 157 Force points with `max_fp` 132. This is not an error. The most Force points the game works out for this character are 157, because each level adds the Wisdom modifier (and in KOTOR 1 the Charisma modifier) to the Force dice.
- p_disciple has `max_fp` 24 in the file, but the restored sheet has none. A companion whose classes all have no Force die, and who lacks Force Sensitive, is given no Force points when a story is restored (`Restore::sheet`).
- p_disciple has 1 of 306 hit points. The character is not in the fight, so this does not change the benchmark. The party table keeps the points the companion had when it left the party.
- These characters have no Force points, so their `fp` is Stamina, which pays for lightsaber and feat specials: p_atton (120 of 120), p_remote (100 of 100), p_mand (120 of 120), p_g0t0 (130 of 130), p_mira (110 of 110), p_t3m4 (130 of 140), p_disciple (24 of 140).
- The restore could not bring this back: party: item classfit, not among this module's items or the install's.
- The restore could not bring this back: party: item g_a_revan_02, not among this module's items or the install's.
- The restore could not bring this back: party: item g_a_revan_01, not among this module's items or the install's.
