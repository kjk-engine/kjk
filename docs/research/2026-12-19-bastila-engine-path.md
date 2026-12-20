# The engine path for a photoreal Bastila

This note looks for the smallest engine change that puts a hand-made, photoreal Bastila Shan into kjk everywhere she appears in KOTOR 1. The new asset is a dense head, hair cards, eyes, teeth, lashes and a new body with her outfit, all with maps made offline. It must keep KOTOR's skeletons, the facial clips and lip sync.

Each code citation names its branch. "remaster/main" is the worktree `.claude/worktrees/remaster-main`. "character-customisation" is the worktree `.claude/worktrees/head-paint`. The two branches lay out the renderer differently. On character-customisation the spawn code and the shader live in `crates/game/src/scene.rs`, `crates/game/src/material.rs` and `crates/game/src/odyssey.wesl`. On remaster/main they moved to `crates/game_render/src/spawn.rs`, `crates/game_render/src/material.rs` and `crates/game_render/src/odyssey.wesl`.

The game data facts come from the Mac Steam install of KOTOR 1. I read its `chitin.key`, BIF files, module RIM files and texture pack with a small throwaway Python reader. Nothing was built and the game was not run.

## Short answer

The smallest change that reaches every place Bastila is drawn is a mesh patch at model load. kjk reads every model through one function, `viewer::model_arc`. The lip part test already patches Bastila's head there (`crates/game/src/viewer.rs:2407-2439` and `:2454`, character-customisation). A general version of that hook would read a `models/<model>.glb` file from a mod, put its skinned and dangly meshes in place of the model's own, and leave every node and clip of the model as it is. Area creatures, the party, a co-op seat playing Bastila, the GUI views and the cutscenes all load her head and body through that function. So all of them would get the new asset, and every system that reads the model's meshes (hair physics, first person, headgear fitting, targeting) would see the same meshes that are drawn.

Two more small changes are needed whatever path is chosen. The first is that a body's texture swap must stop overwriting every mesh's texture, or her body can only have one texture. The second is a per-material shader flag for her skin, if she is to get skin shading beyond the standard PBR path.

## What Bastila is made of today

Bastila uses three rows of `appearance.2da`. Every one of them is model type B, which means a body model with a head hung on its `headhook`.

| Row | Label | Body without armour (`modela`, `texa`) | Body in her clothes (`modelb`, `texb`) | Head |
|---|---|---|---|---|
| 4 | `Party_NPC_Bastila` | `P_BastilaBA`, `P_BastilaBA` | `P_BastilaBB`, `P_BastilaBB` | `heads.2da` row 1 |
| 375 | `Party_NPC_Bastila_CUTSCN` | `P_BastilaBA`, `P_BastilaBA` | `P_BastilaBB02`, `P_BastilaBB` | `heads.2da` row 1 |
| 381 | `Party_NPC_Bastila_SLAVE` | `P_BastilaBA`, `P_BastilaBAS` | `P_BastilaBB`, `P_BastilaBB` | `heads.2da` row 1 |

Columns `modelc` to `modelj` of all three rows name the shared female armour bodies `PFBCM` to `PFBJM`. Every woman of body size B wears these when she wears armour. A new body for Bastila therefore covers only her own clothes and her underwear. Her look in armour stays the shared armour model unless that model is remastered for every woman who wears it.

`heads.2da` row 1 names `P_BastilaH`. All six of its alignment texture columns (`headtexvvve` to `headtexvg`) are empty. Her head therefore keeps one look on both paths of the story. kjk changes a head's texture for alignment only when such a column names a texture that exists (`crates/asset_odyssey/src/creature.rs:171-186`, remaster/main). Her rows also leave `texaevil` empty, so her body has no dark side texture either (`crates/asset_odyssey/src/creature.rs:187-201`, remaster/main).

The models, as the files hold them, are these.

- `p_bastilah` has supermodel `P_BastilaBB` and 36 nodes. It draws 1,684 triangles over 10 meshes. The skinned face `head` has 554 vertices and 784 triangles. The skinned `tongue` has 22 vertices. `HAIR` (362 vertices) and `hairbangs` (120 vertices) are dangly meshes. The eyeballs `eyeLA` and `eyeRA`, the lids `eyeLlid` and `eyeRlid`, and `teethU` and `teethL` are rigid meshes. Every one of them uses the one texture `P_BastilaH04`, which is 256 by 256 texels.
- `p_bastilabb` has supermodel `S_Female03`. It draws 3,092 triangles. Its skinned meshes are `torso`, `ArmL`, `ArmR` and `backflaps`. Its flaps (`Object06`, `Frntflap`, `RLegFlap01`, `LLegFlap`) are dangly. All of them use `P_BastilaBB01`.
- `p_bastilabb02` has supermodel `P_BastilaBB` and draws 3,348 triangles. It has the same parts as `p_bastilabb`, but its four flaps are skinned instead of dangly.
- `p_bastilaba` has supermodel `P_BastilaBB` and draws 2,626 triangles, as `torso`, `LArm` and `RArm`, all on `P_BastilaBA01`.

The rig contract (`docs/research/2026-11-16-head-body-rig-contract.md`, character-customisation) lists what a head and a body must keep for the clips and lip sync. Its two checklists at its end apply to the new asset as they are. The parts that matter most here are these. The 16 skin bones and the mouth's hierarchy under `talkdummy` must keep their names. The eyeballs and lids must be rigid meshes named `eyela`, `eyera`, `eyellid` and `eyerlid`, each turning about its eyeball's centre. Bastila's head carries its own `pause1`, `talk`, `pause2`, `tlknorm` and `listen`, which win over the supermodel's.

## 1. The four paths

### Path A. Skinned and dangly meshes in the glb replacement

The replacement already runs for every placed model, characters included. The spawner asks `replacement::draw_meshes` or `replacement::unbaked_meshes` for each model, room or not (`crates/game_render/src/spawn.rs:1651-1668`, remaster/main). A file `models/p_bastilah.glb` in a mod is found today (`crates/game/src/area_data.rs:432-438`, remaster/main). It is then refused at the first mesh, because every mesh Bastila draws is skinned or dangly (`crates/game/src/replacement.rs:488-493`, remaster/main).

To make it work, these parts would change.

- The reader `read_glb` reads only positions, normals, two sets of texture places, indices and one custom attribute (`crates/game/src/model_glb.rs:289-339`, remaster/main). It would also read `JOINTS_0`, `WEIGHTS_0`, the glTF skin's joint names, and a custom attribute for each vertex's dangly constraint.
- The writer would write KOTOR's skeleton as a glTF skin, so that Blender opens the model on its own bones. Today `kjk export-model` writes only a `skinned` flag in each mesh's extras (`crates/game/src/model_glb.rs:401-415`, remaster/main).
- `fit_file` would build a `SkinIr` from the joint names. `our_head::skin` already shows how to build one on a KOTOR head's nodes, with inverse binds taken from the rest pose (`crates/game/src/our_head.rs:223-234`, character-customisation). It would also build a `DanglyIr` from the constraints (`crates/asset_odyssey/src/model.rs:141-150`, remaster/main).
- A skinned mesh's places must not be moved into its node's space, as `fit_file` moves a rigid mesh's (`crates/game/src/replacement.rs:507-518`, remaster/main).
- The cap must rise for a character. A model's replacement may hold six times its own triangles, at least 1,500 and at most 60,000 (`crates/game/src/replacement.rs:376-381`, remaster/main). For `p_bastilah` that is 10,104 triangles. A photoreal head with hair cards is well over that.
- A mesh that replaces one of the model's own must keep its texture (`crates/game/src/replacement.rs:494-506`, remaster/main). New maps would therefore come only through added meshes (`kjk_add`) with the old ones hidden.

The cost is about the reader and the fit, plus a new export. The deeper problem is that the replacement is drawn only. The systems that read the model before it is spawned keep the old meshes. The hair and flap solver builds its strands from the dangly meshes of the model as it was loaded (`crates/game/src/loose_parts.rs:311-336`, remaster/main, and `crates/loose/src/tress.rs:4-11`, remaster/main). New hair cards drawn over the old hair's strands would not follow them. A spawner made without the area's shared images also has no area data, so no replacement applies there (`crates/game_render/src/spawn.rs:1392`, remaster/main). The GUI views build such spawners (`crates/game_render/src/render_hub.rs:128-131`, remaster/main).

### Path B. Our head for named characters

`our_head` builds the character designer's head from its kit and its sliders (`head_live::Kit::meshes`), paints it, and puts its meshes in place of the meshes of the KOTOR head the body wears (`crates/game/src/our_head.rs:1-11`, `:243-270` and `:283-348`, character-customisation). Only two places call it. They are the designer's view (`crates/game/src/gui_scene.rs:1015-1019`, character-customisation) and a seat's own baked head in play (`crates/game/src/play.rs:1441-1448` and `:950`, character-customisation). Area characters are placed by `place_look`, which never calls it (`crates/game/src/viewer.rs:5889-5897`, remaster/main).

Extending it to Bastila would mean making her a kit, which is a parametric head with a procedural paint. On 2026-12-19 David decided that the photoreal Bastila is a fixed asset with authored maps, and that it does not go through the slider kit or the skin paint. This path is therefore out. Three pieces of it are worth reusing. The first is `our_head::skin`, which weights a mesh to a KOTOR head's nodes. The second is `closing_lids`, which scales the clips' lid turns so that lids that are part of the skin close fully (`crates/game/src/our_head.rs:655-662`, character-customisation). The third is the `OUR_SKIN` material flag, which question 2 covers.

### Path C. A mesh patch at model load, as the lip part does it

Every model kjk reads goes through `viewer::model_arc`. It parses the file, builds the `ModelIr` and keeps it in a cache by file (`crates/game/src/viewer.rs:2674-2702`, remaster/main). On character-customisation, the lip part test changes Bastila's head right there, before the model is cached (`crates/game/src/viewer.rs:2441-2462`, character-customisation). Its patch puts new positions, normals, texture places, triangles, joints and weights into the head's skinned mesh, and adds one more mesh like it (`crates/game/src/viewer.rs:2407-2439`, character-customisation). It is driven by `KJK_LIP_PART` and was tested on `p_bastilah`.

All the places that draw Bastila load her through this function.

- Area creatures and party members load the body and the head through `viewer::cached`, which calls it (`crates/game/src/viewer.rs:5671` and `:5890`, and `:6168-6187`, remaster/main).
- A co-op seat can play Bastila. `ROSTER` gives a seat the pair `p_bastilabb` and `p_bastilah` (`crates/game/src/play.rs:136-143`, remaster/main), and `play::dress` loads them through the same cache (`crates/game/src/play.rs:1598-1612`, remaster/main).
- The hair solver loads the head through it too (`crates/game/src/loose_parts.rs:327-329`, remaster/main).
- The cutscene stunt models are loaded through `model_arc` (`crates/game/src/lifecycle.rs:571-596`, remaster/main). As question 3 shows, kjk takes only their clips.

A general version would read `models/<model>.glb` from the mods with path A's skinned reader. It would put the file's meshes in place of the model's meshes, and keep the model's nodes, its clips, its supermodel and its animation scale. The mods' replacement files do not depend on the area (`crates/game/src/area_data.rs:915-922`, remaster/main), so the list can be read once for the session. The code it touches is `viewer::model_arc` (one call, as `lip_part` is called), `model_glb::read_glb` (joints, weights and dangly constraints), and the writer for the export. The fit itself is smaller than path A's, because a patch is not drawn beside the model's own meshes and needs no slots, no template rule and no room cap.

This is the path the rest of this note recommends. Its costs and limits are these.

- The cache holds the patched model, keyed by the model's file (`crates/game/src/viewer.rs:2675-2692`, remaster/main). A changed patch shows after the next load of the area, not at once.
- A model with reference nodes skips the patch, as it skips `lip_part` today (`crates/game/src/viewer.rs:2463-2470`, character-customisation). Heads and bodies have no reference nodes, so this does not matter here.
- The hair solver would make one strand of every separate piece of free vertices (`crates/loose/src/tress.rs:6-11`, remaster/main), with up to 8 points each (`crates/loose/src/tress.rs:31-36`, remaster/main). Hair made of hundreds of separate cards would give hundreds of strands. Cards that should move together need to share vertices along their roots, or be skinned to a few guide strands. This was not measured.

### Path D. A new KOTOR model file

kjk reads `.mdl` and `.mdx` files from a mod's override, as it reads the game's own. A new `p_bastilah.mdl`, exported from Blender with the community tool kotorblender, would need no engine change at all. kjk's reader has no 16-bone limit, because it reads the bone map and not the file's 16 bone slots (`crates/asset_odyssey/src/model.rs:243-257`, remaster/main). A mesh may hold up to 65,535 vertices, because the file counts them in 16 bits (`crates/fmt_odyssey/src/mdl.rs:619`, remaster/main). kjk's own model writer cannot write a skin or a dangly mesh (`crates/fmt_odyssey/src/mdl.rs:1590-1625`, remaster/main), so the file would come from kotorblender.

The costs are in the tools, not the engine. The file must carry the whole node tree and every clip of `p_bastilah`, including its own `talk`, `tlknorm`, `listen`, `pause1` and `pause2`. An export that changes one key or one node name loses clips (rig contract, "Shared clips key node names"). The skin's inverse binds must match the rest pose, which `kjk formats` checks (rig contract, "Skinning rules for bodies"). Texture names are KOTOR resource names of at most 16 characters. Path D is a good first test, because it shows the rig working in kjk before any code is written. It is a weak place to keep the asset, because every change goes through an export that rewrites the clips.

### What all paths share

Two engine changes are needed on every path.

1. Her body can only have one texture today. `retexture` gives every mesh of a body the texture of its `appearance.2da` row (`crates/game/src/viewer.rs:5350-5358`, remaster/main). For row 4 that is `P_BastilaBB01`, built from `texb` and the texture variation (`crates/asset_odyssey/src/creature.rs:1099-1110`, remaster/main). A body with separate materials for skin, cloth, leather and metal would be drawn with one texture. The fix is to change only the meshes that wear the body model's own texture, or to skip meshes that the patch marks. Without the fix, her body must be one texture atlas named `P_BastilaBB01`, and the slave outfit must lay `P_BastilaBAS01` out on the same places as `P_BastilaBA01`. `retexture_head` changes only meshes that have a texture, and only when a head texture is set for alignment (`crates/game/src/viewer.rs:5361-5369`, remaster/main). Bastila's head row sets none, so her head is safe.
2. Her skin needs a shader flag if it is to get more than the standard PBR shading. Question 2 covers it.

## 2. The companion maps and per-material flags

### Which maps load

Both branches load a texture's normal map `<texture>_n` and its roughness and metalness map `<texture>_rm` for every model, characters and heads included. They differ in where the file may come from.

- On character-customisation, `viewer::textures` asks for `<texture>_n` and `<texture>_rm` of every mesh's texture of every placed model, wherever the files are (`crates/game/src/viewer.rs:2753-2763` and `:2783-2789`, character-customisation). The spawner then binds them by those names (`crates/game/src/scene.rs:2786-2823`, character-customisation).
- On remaster/main, the companions are `_n`, `_rm`, a glow map `_e` and a height map `_h` (`crates/game/src/material_maps.rs:237-248`, remaster/main). They load only when a mod's folder holds them and the game does not (`crates/game/src/viewer.rs:3021-3034`, remaster/main, and `Resolver::mod_only_texture` at `crates/vfs/src/resolver.rs:1894-1909`, remaster/main). They are kept under `<texture>.kjk_n` and the like, so no game texture is taken for one (`crates/game/src/material_maps.rs:250-256`, remaster/main). A companion's own TXI can tune its material (`crates/game/src/viewer.rs:1092-1113` and `crates/game/src/material_maps.rs:141-158`, remaster/main).

### Under which lighting

All of these maps are used under Enhanced lighting only.

- The shader samples the normal map and the `_rm` map only inside `ENHANCED_LIGHTING` and only when `pbr_on` is true (`crates/game_render/src/odyssey.wesl:786-807`, remaster/main). `pbr_on` is false whenever Enhanced lighting is off (`crates/game_render/src/odyssey.wesl:688-692`, remaster/main).
- The shading normal is the mesh's own normal, unless Enhanced lighting turns a normal map into a new one (`crates/game_render/src/odyssey.wesl:880-884`, remaster/main).
- The material properties come from the `_rm` map only under Enhanced lighting (`crates/game_render/src/odyssey.wesl:898-907`, remaster/main).
- The shader variant that binds the `_rm` map is built only for Enhanced lighting (`crates/game_render/src/material.rs:4086-4088`, remaster/main).
- remaster/main says the same of the glow and height maps in plain words (`crates/game/src/material_maps.rs:1-4`, remaster/main).

The shader builds its tangent frame from screen-space derivatives of the position and the texture places (`crates/game/src/odyssey.wesl:4569-4579` and `:4643-4645`, character-customisation). A model therefore needs no tangents of its own for its normal map.

### A per-material flag like `OUR_SKIN`

Yes, a character's material can carry such a flag. `OUR_SKIN` works like this on character-customisation.

1. The spawner sets it on a mesh whose texture name says it is our head's skin (`crates/game/src/scene.rs:2854-2858`, character-customisation). The test is the texture name prefix `kjkhead_` (`crates/game/src/our_head.rs:48-50` and `:745-748`, character-customisation).
2. The material then binds the skin's zone map in place of a lightmap and its thin skin map in place of a flat env map (`crates/game/src/material.rs:2277-2298`, character-customisation).
3. The flag is part of the material's pipeline key (`crates/game/src/material.rs:3826`, character-customisation), and the key turns it into the shader define `OUR_SKIN` (`crates/game/src/material.rs:4286-4287`, character-customisation).
4. Under Enhanced lighting the skin is then lit by `skin_facing`, which is a soft red edge and a shadow colour for each zone of the face (`crates/game/src/odyssey.wesl:884-900`, character-customisation). Under Classic lighting it is lit as KOTOR's heads are (`crates/game/src/material.rs:1621-1627`, character-customisation).

Three things stand between Bastila and this flag. The first is that remaster/main has no `OUR_SKIN` at all, because the character designer's branch is not merged into it. The second is that the flag is chosen by a texture name prefix that belongs to the designer's head. The third is that its shading reads the designer's zone map, which Bastila's authored maps do not have. The smallest version for her is a second flag of the same kind. A key in her skin texture's TXI could choose it, read into the texture's facts as remaster/main already reads companion tuning. It could bind her own authored maps as companions, such as a thickness map and a cavity map, in the same slots. Its shading would be new shader code for a photoreal skin, which `docs/research/2026-12-19-bastila-face-lighting.md` (character-customisation) covers.

## 3. Every model that draws Bastila in KOTOR 1

### Her creature templates

These creature templates use one of her three appearance rows.

| Where | Template | Tag | Row |
|---|---|---|---|
| `templates.bif` | `p_bastilla` | Bastila | 4 |
| Taris, `tar_m03af` (the swoop race) | `tar03_bastila` | Bastilla03 | 381 (slave outfit) |
| Dantooine, `danm15` | `dan15_bastila` | Bastila | 4 |
| Ebon Hawk, `ebo_m40aa` and `ebo_m41aa` | `lev40_bastila001`, `p_bastilla001` | Bastilla, Bastila | 4 |
| Leviathan, `lev_m40aa` | `p_bastilla001` | Bastila | 4 |
| Lehon temple, `unk_m44ac` | `p_bastilla001` to `p_bastilla006`, and `unk44_evilbast` | Bastila, Bastilae | 4 |
| Star Forge, `sta_m45aa` and `sta_m45ac` | `sta_bastila`, and `sta_bastila001` | sta_bastila, sta_bastila_dead | 4 |
| Cutscene modules `STUNT_07`, `STUNT_16`, `STUNT_18`, `STUNT_44` | `p_bastilla001` | Bastila | 4 |
| Cutscene module `STUNT_55a` | `p_bastilla001` | Bastila | 375 |
| Cutscene module `STUNT_57` | `bastila00c` | Bastila | 4 |

The dark side Bastila is the same row 4 with the same head. That covers `unk44_evilbast` on the temple summit, `sta_bastila` on the Star Forge, and Bastila in the party after she falls. On the light side path, row 4 is used too. No row, head or body of hers changes with alignment, as the first section shows. Every one of these characters draws her with the bodies `P_BastilaBA`, `P_BastilaBB` or `P_BastilaBB02`, the shared armour bodies, and the head `P_BastilaH`. A patch of those four models of her own reaches all of them, because they all load through `model_arc`.

### Her cutscene stunt models

The conversations that stage cutscenes name a stunt model for each participant. These are the ones for Bastila, with what they draw.

| Conversation | Bastila's stunt model | Its supermodel | Meshes it draws with her textures |
|---|---|---|---|
| `STUNT_07` `scene_start` | `m12aa_c07_char02` | `S_Female03` | `HAIR` (372 vertices), both lids, both eyes, both teeth, on `P_BastilaH04` |
| `STUNT_16` and `ebo_m40aa` `sc16_converse` | `m12aa_c02_char01` | `P_BastilaBB` | lids, eyes and teeth on `p_BastillaH01` and `h_f_lo01headtest` |
| `STUNT_18` `m44aa_c02` | `m44aa_c02_char01` | `P_BastilaBB` | lids, eyes and teeth on `P_BastilaH04` |
| `STUNT_44` `m12aa_c06` | `m12aa_c06_char04` | `P_BastilaBB` | lids, eyes and teeth on `p_BastillaH01` and `h_f_lo01headtest` |
| `STUNT_55a` `end_55a` | `m44ac_c01_char01` | `P_BastilaBB02` | a dangly `HAIR` (372 vertices), on `P_BastilaH04` |
| `STUNT_57` `m41ad_c01` (the medal ceremony) | `m41ad_c01_char19` | `S_Female03` | lids, eyes and teeth on `P_BastilaH04` |
| `danm13` `k_player_dialog` | `m13aa_c01_char01` | `S_Female03` | lids, eyes and teeth on `p_BastillaH01`, eye shadow cards, and a vibrosword |

The brief named `m41ad_c01_char01`. In `m41ad_c01` that stunt model is Dodonna's. Bastila's is `m41ad_c01_char19`. The texture name `p_BastillaH01` is spelt with two l's, and no texture of that name was found in the install's texture pack.

kjk does not draw these stunt models. It takes each one's clip and its `cutscenedummy` for the participant's mark (`crates/game/src/play_view.rs:5719-5756`, remaster/main). It then plays that clip on the participant's own body and its hung head, which stay the character's own models (`crates/game/src/play_view.rs:5644-5692`, remaster/main). From the stunt models' meshes, the spawner keeps only the names of the nodes their clips move (`crates/game_render/src/spawn.rs:3579-3582`, remaster/main). In kjk, every cutscene therefore shows Bastila's own head and body, and a patch of those reaches the cutscenes with no work. The stunt models' clips key nodes by name, so the new asset keeps working as long as it keeps the rig contract's names. Their copies of her hair and lids would matter only if kjk started drawing stunt geometry, which this note advises against.

### Pre-rendered movies

The `movies` folder holds 62 Bink videos. One of them is `31a.bik`, whose subtitles tell of Revan's capture and training by the Jedi. These videos are pictures, not models. No engine change can put the new Bastila into them. A part of an ending that is not staged in `STUNT_57` or another module is one of these videos. No creature template or staged conversation places Bastila in a dark side ending scene, so that ending is probably a video. I did not find which file it is, because the install holds subtitles for only 6 of the 62 videos.

## 4. What Classic lighting would show

Under Classic lighting the new Bastila would show her new shape and her colour texture. It would show none of her maps.

- The dense mesh is drawn as it is. Classic lighting lights it by the mesh's own normals, so the new shape shows in the light. The shading normal stays the mesh's normal (`crates/game_render/src/odyssey.wesl:880-884`, remaster/main).
- The normal map, the `_rm` map, the glow map and the height map are not used (`crates/game_render/src/odyssey.wesl:786-807`, remaster/main). Pores, fine wrinkles, roughness changes and the sheen of the skin disappear. The face is lit like a smooth matte surface in the colour of the texture.
- Hair cards lose their soft edges. Alpha to coverage is used only under Enhanced lighting (`crates/game_render/src/material.rs:3986`, remaster/main). Under Classic lighting a cut-out card shows hard, stepped edges.
- A skin shader flag would fall back to KOTOR's head lighting, as `OUR_SKIN` does (`crates/game/src/material.rs:1621-1627`, character-customisation).

The lighting can change while the game runs. The spawner rebuilds the materials when it does (`crates/game_render/src/spawn.rs:4262-4275`, remaster/main). It does not reload models. A load-time patch therefore draws the same mesh under both lightings, and any choice of mesh by lighting would only take effect at the next load.

There are three fallbacks. David should see each one before choosing, since they are choices of look.

1. Keep the new Bastila under Classic lighting with a colour texture made for it. Our head already does this. A cached head loads a skin with its grain and sheen baked in when Classic lighting is on (`crates/game/src/our_head.rs:312-322`, character-customisation). For Bastila the patch would name a second colour texture for Classic lighting, with the normal map's large shapes and the cavity baked in. The hair would get a cut-out alpha that holds up under a hard alpha test.
2. Keep the new Bastila under Classic lighting with the same colour texture as Enhanced lighting. This costs nothing, and she looks flatter.
3. Draw KOTOR's own Bastila under Classic lighting. Room parts already follow this rule for rooms (`crates/game/src/replacement.rs:16-23`, remaster/main). For a character it means a different person on screen when the player switches lighting, and the switch would only take effect at the next load.

## 5. Recommended path

The recommended path is C, the mesh patch at model load, with D used once as a first test. Path C keeps every node and clip of KOTOR's models, because it changes meshes only. It reaches every place that loads her, and it keeps the glTF round trip that rooms and props already use. The steps are these.

1. Test the rig before any code. Export `p_bastilah` with kotorblender, put a rough dense head in it on the same bones, and load it from a kjk mod folder (path D). Look at blinking, glances, `talk` and `tlknorm` in a voiced Bastila conversation. Check the file with `kjk formats`.
2. Teach `model_glb` to write a model's skeleton as a glTF skin. The joints are the model's nodes by name, and the bind pose is the rest pose. Make `kjk export-model` write every mesh of `p_bastilah`, `p_bastilabb`, `p_bastilabb02` and `p_bastilaba` with their joints, weights and dangly constraints.
3. Teach `read_glb` to read `JOINTS_0`, `WEIGHTS_0`, the skin's joint names and a dangly constraint attribute. Refuse a file whose joint names are not nodes of the model.
4. Add the patch to `viewer::model_arc`, where `lip_part` sits on character-customisation. For a model that has a `models/<model>.glb` in a mod, put the file's meshes in place of the model's, with each skin built on the model's nodes in the way `our_head::skin` builds one. Keep the model's nodes, clips, supermodel and animation scale. Read the mods' file list once for the session. Remove `lip_part`'s own hook, or make it the first user of the new one.
5. Change `retexture` so that it gives the appearance's texture only to the meshes that wore the body model's own texture. Her new body may then use several materials.
6. Point her patch at her own texture names, with `_n`, `_rm` and the other companions beside each in the mod folder. On remaster/main these load as they are. On character-customisation they load by their plain names.
7. Give `p_bastilabb02` the same patch as `p_bastilabb`. Give `p_bastilaba` one patch whose texture places suit both `P_BastilaBA01` and `P_BastilaBAS01`, if the slave outfit keeps its texture swap.
8. Author the hair so that the strand solver gets a sensible number of strands. Weld the cards into a few locks at their roots, or skin them to a few guide meshes that are dangly.
9. If her eyelids are part of the skin, weight the lid vertices to the `eyellid` and `eyerlid` nodes, and use `our_head::closing_lids` so that the clips close them fully.
10. Add a skin flag in the way `OUR_SKIN` works, chosen by her skin texture's TXI, and its shading in the shader. Do this when the face lighting work asks for it, since the standard PBR path works without it.
11. Make the Classic lighting choice from the three fallbacks above, after David has seen each one in kjk next to her KOTOR head.
12. Check every place in question 3. That means one area scene for each template, every staged conversation in the table, a co-op seat wearing her, and the party views.
