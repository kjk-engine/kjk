# Bastila's body and outfit for a photoreal remaster

Research date: 2026-12-19.

This note is about Bastila Shan's body and outfit, from KOTOR 1, remade as a photoreal hero asset. A hero asset here means one fixed model, made by hand offline, with authored maps: colour without lighting, normal, roughness, metalness, cavity and the rest. Other notes cover her head, the skin shader and the triangle budgets of the head. The character designer is out of scope for Bastila, so this note plans no support for her in it.

The note answers five questions. They are the workflow to remake a body with its outfit, the shading of cloth, leather and metal, how her flaps should move, the budgets of hero bodies in shipped games, and a pipeline for her from the cheapest to the deepest. Before those, two sections give what the game data says she wears and what kjk can take today.

Facts about the game come from the KOTOR 1 install on this Mac, read with the dump tool in `~/.claude/tools/kotor-heads/dump`. Facts about kjk come from the branch `remaster/main` at commit `8f792d59d`, with paths given as `path:line`. Outside facts have their source linked next to them. A claim marked **(not verified)** could not be checked at a primary source.

Licences are not a filter in this note. The work is personal and non-commercial, and David decides what to use. A tool's licence gets one neutral line at most.

"AI" in this note mostly means an LLM such as Claude that drives Blender itself, through Blender's Python API and an MCP bridge. Neural generators are helpers that such an agent may call.

## Summary

- **Bastila has two outfits of her own.** Her own clothes are the body `p_bastilabb`, the dress with flaps that she wears in most of the game. Her underwear is the body `p_bastilaba`, which carries three textures. In any armour she uses the shared female medium bodies `pfbcm` to `pfbjm`. A full remaster therefore needs 2 meshes of her own with 4 textures, and 8 shared armour meshes with 48 texture variants.
- **Her dress is small and has one 512 by 512 texture.** The gameplay body has 1,918 triangles and 1,799 vertices in 8 meshes. Its four flaps are dangly meshes. The cutscene copy `p_bastilabb02` skins the same flaps to 26 extra bones.
- **The cutscene copy names its bones oddly.** The bones called `cape01_g` to `cape05_g` drive the front flap, not a cape. The `bflap` bones drive the back flap. The `lshldr` and `rshldr` bones drive the short upper back piece called `backflaps`.
- **kjk loads a new character body only as a binary MDL and MDX file in the override folder.** Its glTF replacement path refuses skinned meshes (`crates/game/src/replacement.rs:488-492`). An MDL mesh holds at most 65,535 vertices, 4 bone weights per vertex, and no tangents.
- **kjk draws characters with its own material, not Bevy's StandardMaterial.** A new outfit can use `_n`, `_rm` (roughness, metalness, cavity and a clear coat) and `_e` companion maps today, under Enhanced lighting. Sheen, a tiling weave normal, cavity used as specular occlusion and reflections on rough cloth all need new shader code in kjk. That code is a change to kjk's own shader files, and kjk renders in forward, so no G-buffer change is needed.
- **Bevy 0.20.1, the version kjk uses, has no sheen.** No Bevy release from 0.17 to 0.20.1 has a sheen field, and its glTF loader does not read `KHR_materials_sheen`.
- **kjk's cloth solver can already drive her flaps.** Robe and cape physics (PR 736) simulates skinned garment meshes as particle cloth sheets. A new dress that keeps the cutscene body's 26 flap bones and its skin weights is found and simulated by the existing rules, with no profile entry.
- **An LLM in Blender can do most steps of this outfit.** It can draft the dress as flat panels, simulate them with Blender's cloth, use the flat panels as UVs, transfer weights, bake and check its work with numbers and renders. A person is still needed for the fold design, for how the folds read at game distance, and for judging the final look. Marvelous Designer is still clearly better for drafting layered garments.
- **Recommended path.** Tier 1 first: a new dress mesh on the old rig, about 25,000 to 40,000 triangles with one 4K texture set, exported as MDL into override. The engine needs no change for it. Tier 2 then adds a sheen lobe, a weave detail normal and proper tangents to kjk's shader.

## What Bastila wears in the game

### Her rows in the appearance table

KOTOR 1's `appearance.2da` has three rows for Bastila. Each row gives a body model and a texture for each armour letter, from A to J. The letter of a worn item comes from the `bodyvar` column of `baseitems.2da`.

| Row | Label | Default body | A, no armour | B, clothing |
|---|---|---|---|---|
| 4 | `Party_NPC_Bastila` | `P_BastilaBB` | model `P_BastilaBA`, texture `P_BastilaBA` | model `P_BastilaBB`, texture `P_BastilaBB` |
| 375 | `Party_NPC_Bastila_CUTSCN` | `P_BastilaBB02` | model `P_BastilaBA`, texture `P_BastilaBA` | model `P_BastilaBB02`, texture `P_BastilaBB` |
| 381 | `Party_NPC_Bastila_SLAVE` | `P_BastilaBB` | model `P_BastilaBA`, texture `P_BastilaBAS` | model `P_BastilaBB`, texture `P_BastilaBB` |

In all three rows, the letters C to I give the shared female medium bodies `PFBCM` to `PFBIM` with the textures `PFBC` to `PFBI`. Row 4 also gives letter J as the model `PFBJM` with the texture `PMBJ`. Rows 375 and 381 leave J empty. KOTOR 2's `appearance.2da` keeps the same three rows with the same values.

The letters mean these items in `baseitems.2da`.

| Letter | Base items |
|---|---|
| A | No armour, so the character is in underwear |
| B | `Basic_Clothing` and `Disguise_Item` |
| C | `Armor_Class_4` |
| D | `Armor_Class_5` |
| E | `Armor_Class_6` |
| F | `Armor_Class_7` |
| G | `Armor_Class_8` |
| H | `Armor_Class_9` |
| I | `Jedi_Robe`, `Jedi_Knight_Robe` and `Jedi_Master_Robe` |
| J | `Revan_Armor` |

The game adds a two-digit variation number to the texture name, so `P_BastilaBB` is drawn with `p_bastilabb01`. The texture packs hold these variations.

| Body | Texture variations | Size of the first variation in `swpc_tex_tpa.erf` |
|---|---|---|
| `p_bastilaba` (underwear) | `p_bastilaba01`, `p_bastilaba02`, and `p_bastilabas01` for row 381 | 512 by 512, 256 by 256, 512 by 512 |
| `p_bastilabb` (her dress) | `p_bastilabb01` | 512 by 512, with alpha |
| `pfbcm` | `pfbc01` to `pfbc07` | 512 by 512 |
| `pfbdm` | `pfbd01` to `pfbd08` | |
| `pfbem` | `pfbe01` to `pfbe08` | |
| `pfbfm` | `pfbf01` to `pfbf07` | |
| `pfbgm` | `pfbg01` to `pfbg06` | |
| `pfbhm` | `pfbh01` to `pfbh07` | |
| `pfbim` | `pfbi01` to `pfbi04` | 512 by 512 |
| `pfbjm` | `pfbj02` only, while row 4 asks for `PMBJ` | |

Row 381's label says "slave". Which scene uses it was not checked. The underwear texture `p_bastilabas01` is the only thing that changes in that row.

### Her dress, mesh by mesh

The gameplay body `p_bastilabb` has the supermodel `s_female03`, 94 nodes and 8 meshes. All 8 meshes use the one texture `p_bastilabb01`. KOTOR characters face +y, so a mesh at negative y is at the back.

| Mesh | Kind | Vertices | Triangles | Where it sits |
|---|---|---|---|---|
| `torso` | skinned, 16 bones | 991 | 996 | The whole body from the feet to the neck, 1.51 m tall |
| `arml`, `armr` | skinned, 14 bones each | 268 each | 327 each | The arms and hands |
| `backflaps` | skinned | 112 | 136 | A short piece across the upper back, 1.06 to 1.31 m high |
| `frntflap` | dangly | 51 | 40 | The front flap, from the waist at 0.99 m down to 0.53 m |
| `object06` | dangly | 57 | 48 | The back flap, from the waist at 1.07 m down to 0.54 m |
| `rlegflap01`, `llegflap` | dangly | 26 each | 22 each | Two side flaps on the thighs, 0.82 to 0.37 m high |
| **Total** | | **1,799** | **1,918** | |

The loose parts census gives the dangly values of all four flaps as a displacement of 0.03, a tightness of 3 and a period of 8 (`2026-11-19-loose-parts-census.md:98-100`).

The cutscene body `p_bastilabb02` has `p_bastilabb` as its supermodel, 119 nodes and the same 8 meshes. Here every mesh is skinned, and the model adds 26 bones. Its torso has 968 vertices instead of 991. A count of the vertices with a weight of at least 0.2 on the new bones gives this.

| Mesh | Vertices | Vertices on the new bones | Bones that move it |
|---|---|---|---|
| `frntflap` (front flap) | 51 | 45 | `cape01_g` to `cape05_g` |
| `object06` (back flap) | 57 | 51 | `bflap01_g` to `bflap05_g` |
| `rlegflap01` (right thigh flap) | 26 | 20 | `rflap01_g` to `rflap05_g` |
| `llegflap` (left thigh flap) | 26 | 20 | `lflap01_g` to `lflap05_g` |
| `backflaps` (upper back piece) | 112 | 84 | `lshldr01_g` to `lshldr03_g` and `rshldr01_g` to `rshldr03_g` |
| `torso`, `arml`, `armr` | 1,504 | 0 | Only the ordinary body bones |

The older census note says that `backflaps` in `p_bastilabb02` is weighted to the torso bone only (`2026-11-19-loose-parts-census.md:147`). The weights read for this note show 84 of its 112 vertices on the shoulder bones, so that line is out of date. The census line is right about the gameplay body `p_bastilabb`.

The names of these bones mislead. The `cape` chain is the front flap, and the dress has no cape. The `lshldr` and `rshldr` chains hang down the upper back, under the shoulders.

### Her cutscene models

Two cutscene models use her bodies.
- `m44ac_c01_char01`, the dark side ending, has `p_bastilabb02` as its supermodel. It adds its own hair and 26 untextured boxes of 24 vertices, one on each new bone. These boxes are bone markers, not clothing. Its 6 clips key the flap bones, with no motion past 60 degrees (`2026-11-19-cape-flourishes.md:117`, `185`, `198`).
- `m44aa_c02_char01`, the scene where Malak tortures her, has `p_bastilabb` as its supermodel. It adds only eyes, lids and teeth.

So in every scene she wears the same dress. The cutscene copy differs only in its skinning.

### How many outfits a full remaster needs

- **Her dress.** One new mesh replaces both `p_bastilabb` and `p_bastilabb02`, with one texture set. This is the outfit seen in nearly every scene.
- **Her underwear.** One new mesh replaces `p_bastilaba`, with three looks for `p_bastilaba01`, `p_bastilaba02` and `p_bastilabas01`.
- **Armour.** Seven shared meshes, `pfbcm` to `pfbim`, have 47 texture variations between them. `pfbjm` adds one more mesh and one texture. The female main character of medium size wears the same meshes, so a remake of them serves her too. If Bastila's new body has her own proportions, each armour must be fitted to her body or it will not sit on her.

The dress is the first priority. The armour meshes are a separate, shared project.

## What kjk gives a new outfit today

### How a new body gets into kjk

- **Only as MDL and MDX in override.** Characters load as KOTOR's binary MDL and MDX by resref, through the file resolver (`crates/game/src/viewer.rs:2835-2839`). The resolver lets the override folder win over the game's files (`docs/VFS.md:41-48`). A new Bastila is therefore a file named `p_bastilabb.mdl` with its `.mdx` in override.
- **The glTF path is for rooms and props only.** kjk reads `models/<model>.glb` and `rooms/<room>.glb` from a mod (`crates/game/src/replacement.rs:1-14`). It refuses any mesh that is skinned, dangly or referenced (`crates/game/src/replacement.rs:488-492`). Its own `.glb` reader takes only position, normal and two UV sets (`crates/game/src/model_glb.rs:7-13`). Bevy's glTF loader is not enabled (`Cargo.toml:142-170`).
- **The MDL format sets these limits.**
  - Face indices are 16-bit, so one mesh holds at most 65,535 vertices (`crates/fmt_odyssey/src/mdl.rs:289`, `303`).
  - Each vertex has 4 bone weights (`crates/fmt_odyssey/src/mdl.rs:315`).
  - A mesh stores positions, normals and two UV sets, but no tangents (`crates/fmt_odyssey/src/mdl.rs:282-285`).
  - Each mesh node has its own texture. A body with several materials is therefore several mesh nodes, as Bastila's 8 meshes already are.
- **kjk has no MDL writer.** `crates/fmt_odyssey` reads MDL and writes only GFF. A new model must come from an outside exporter. KotorBlender is a Blender add-on that imports and exports KOTOR MDL ([Deadly Stream page](https://deadlystream.com/files/file/1853-kotorblender-for-blender-33/)). Whether its export keeps skin weights and dangly meshes correct for this body was **not verified**. Forum reports mention dangly export errors in 2021 ([Deadly Stream thread](https://deadlystream.com/topic/8587-toolkotorblender-for-blender-33/)).

### Materials

- **Characters use kjk's own material.** The material is `OdysseyMaterial`, which implements Bevy's `Material` trait directly (`crates/game_render/src/material.rs:729-800`, `4316`). Its shader is `crates/game_render/src/odyssey.wesl`, which draws rooms, characters and placeables alike (`docs/MAIN-SHADER.md:126`). Bevy's StandardMaterial and its features therefore do not reach Bastila.
- **Rendering is forward.** kjk runs a depth and normal prepass and then a forward pass (`crates/game_render/src/material.rs:4360-4379`). No deferred G-buffer is involved.
- **Four companion maps exist.** A texture can have `_n`, `_rm`, `_e` and `_h` maps (`crates/game/src/material_maps.rs:239`, `docs/TEXTURE-MAPS.md:3`). Each is a TPC or TGA in override, named after the whole texture name plus the suffix (`crates/vfs/src/resolver.rs:1885-1911`). Skinned characters get them, because creatures and dressed bodies go through the same texture step as rooms (`crates/game/src/viewer.rs:5024-5044`, `crates/game/src/play.rs:1644`).
  - `_n` is a tangent-space normal map. Its XY strength comes from the texture's TXI `bumpmapscaling` (`crates/game_render/src/odyssey_material_maps.wesl:91-95`).
  - `_rm` holds roughness in red, metalness in green and cavity in blue. An alpha below 255 adds a clear coat, with a share of 1 minus alpha (`docs/TEXTURE-MAPS.md:15-20`).
  - `_e` is an added glow colour (`docs/TEXTURE-MAPS.md:22-24`).
  - `_h` is a height map for parallax occlusion (`docs/TEXTURE-MAPS.md:26-36`). How it behaves on a deforming skinned mesh was not checked.
- **The maps draw only under Enhanced lighting.** Classic lighting is unchanged (`docs/TEXTURE-MAPS.md:9`).
- **Textures go to the GPU as stored.** The formats are RGBA8, BC1, BC3 and RGBA16F (`crates/game/src/scene.rs:846-852`). BC5 and BC7 are not supported. A normal map is therefore DXT5 or uncompressed.
- **The normal map uses a frame built from screen-space derivatives, not vertex tangents** (`crates/game_render/src/odyssey_material_maps.wesl:79-89`). A normal map baked in Blender or Substance uses MikkTSpace tangents. The two frames differ, which shows as faint seams and wrong shading where UVs stretch. A photoreal body needs MikkTSpace tangents computed at load time.
- **Several things are missing.** There are no per-material factors, no sheen, no anisotropy, no subsurface light, no tiling detail normal, and no second material layer (`crates/game_render/src/material.rs:693-721`). All 32 flag bits of the material are in use, so a new feature needs a new uniform field (`crates/game_render/src/material.rs:404-406`).
- **Lighting gives characters these things.** They take the light probes where they stand, ray-traced global illumination under Ultra, SSAO, contact shadows, capsule shadows and ray-traced light visibility (`crates/game_render/src/odyssey.wesl:1488-1519`, `2214-2291`). Image-based reflections come from the KOTOR cube map, and only on materials flagged as env-mapped. Their strength is masked by `max(shiny, metalness)` (`crates/game_render/src/odyssey.wesl:2447-2460`). A rough cloth therefore gets no reflected light from the room, and metal trims get it only through an env map.
- **There is no cloth shading anywhere on `remaster/main`.** Bark moss has a rim term "after Estevez and Kulla" (`crates/game_render/src/odyssey_rock_wall.wesl:761-768`). It is the nearest code to a sheen. An old commit, `17045c775`, tried a `pow(1 - NdotV, 4.2)` cloth sheen on side branches, but it is not part of `remaster/main`.

## 1. The workflow to remake a body with its outfit

### The standard order

A game character's outfit is made in this order. The garment is drafted and simulated, detail is sculpted on top, the result is retopologized to a game mesh, the UVs are unwrapped, the high detail is baked onto the game mesh, the mesh is textured, and it is skinned to the skeleton. Don't Nod described exactly this order for the outfits of Banishers, with Marvelous Designer, ZBrush, Maya or TopoGun, RizomUV, Substance Painter and Substance Designer ([80.lv, 24 June 2024](https://80.lv/articles/don-t-nod-s-banishers-character-art-workflows-digital-outfits-creation)). In that pipeline the team built S, M, L and XL base bodies from scans, faked contact between cloth layers with elastic bands instead of simulated collisions, and triangulated folds that did not follow the topology. One shader drove about 20 fabric fuzz looks through an ID map.

Few studios publish their outfit pipeline. No primary outfit breakdown was found for The Last of Us Part II, Jedi: Survivor, Star Wars Outlaws, Baldur's Gate 3, Hellblade II, Spider-Man 2 or Dragon Age: The Veilguard.

Bastila's case is easier than a new character in one way. The skeleton exists, and the KOTOR body already bends well on it. No auto-rigger has to invent bones.

### Each step, with the strongest tools first

**Garment drafting and simulation.**
- Marvelous Designer is the strongest tool. It has a 2D pattern window linked live to the 3D drape, seam tools, live dragging and a library of fabric presets ([CG Channel, Marvelous Designer 2026.2](https://www.cgchannel.com/2026/12/clo-virtual-fashion-releases-marvelous-designer-2026-2/)). Version 2026.0 added a 3D pencil and lacing tools ([Digital Production, April 2026](https://digitalproduction.com/2026/04/15/marvelous-designer-2026-0-adds-3d-pencil-and-lacing/)). It has a Python API with five groups, but no example of building patterns and seams through it was found ([developer docs](https://developer.marvelousdesigner.com/)). Licence: a rental, about $280 a year for personal use.
- Style3D Atelier is the main competitor ([CG Channel, August 2024](https://www.cgchannel.com/2024/08/tools-to-watch-in-fall-2024-style3d-atelier-and-simulator/)).
- In Blender, the ZOZO Contact Solver add-on is the strongest open option. It simulates shells without intersections, runs on Apple silicon through Metal, has six fabric presets calibrated with the Cusick drape test, sews panels with "Snap A to B", and has a Python API and its own MCP server ([ZOZO add-on docs](https://st-tech.github.io/ppf-contact-solver/blender_addon/index.html), [fabric presets](https://st-tech.github.io/ppf-contact-solver/blender_addon/workflow/params/fabric_presets.html)). It has not been tested on a real dress for this note. Licence: open source.
- Garment Tool draws panels as 2D curves, checks seam lengths and offers three solvers, one of which (Style3D) needs an NVIDIA GPU ([Garment Tool docs](https://joseconseco.github.io/GarmentToolDocs/solvers.html)). Simply Cloth Studio 2.0 was rebuilt for Blender 5.0 ([Digital Production, January 2026](https://digitalproduction.com/2026/01/27/simply-cloth-studio-2-0-rebuilds-cloth-in-blender/)). Both are paid add-ons.
- Blender's own Cloth modifier has sewing springs, pinning and self-collision, and 5 presets ([Blender manual, cloth](https://docs.blender.org/manual/en/latest/physics/cloth/settings/shape.html)). It is slow on dense meshes, and layered collision is fragile. Blender 5.2 added an experimental XPBD cloth node in Geometry Nodes that reports a residual error number but has no self-collision ([Blender manual, Cloth Dynamics node](https://docs.blender.org/manual/en/latest/modeling/geometry_nodes/simulation/cloth_dynamics.html)).
- GarmentCode writes parametric sewing patterns from code, for skirts, bodices and sleeves ([GitHub](https://github.com/maria-korosteleva/GarmentCode)). It does not cover belts, sashes or armour pieces.

**Sculpting.** ZBrush is the strongest tool for hand-placed fabric detail, seams and leather creases ([Maxon plan page](https://www.maxon.net/zbrush-plan-options)). Blender's sculpt mode with multiresolution is free and good enough for this dress.

**Retopology.** Retopology by hand in Maya, TopoGun or Blender is still the norm for a hero garment, because the edge flow must follow folds and joints. Quad Remesher is the best automatic tool ([Exoside](https://exoside.com/quadremesher/quadremesher-buy/)). ZRemesher is part of ZBrush. Blender's QuadriFlow is free, but the Blender manual says it should not make final topology for a mesh that deforms ([Blender manual, retopology](https://docs.blender.org/manual/en/latest/modeling/meshes/retopology.html)). Instant Meshes is free and standalone ([GitHub](https://github.com/wjakob/instant-meshes)). For Bastila's body, the KOTOR body mesh is the best start, because its loops already bend correctly on `s_female03`.

**UVs.** RizomUV 2027 is the strongest unwrapper and packer ([Digital Production, October 2026](https://digitalproduction.com/2026/10/13/rizomuv-2027-more-uvs-less-wrestling.md)). Blender's unwrap with its SLIM "Minimum Stretch" method, added in 4.3, and its island packer are good enough for one character ([Blender 4.3 notes](https://developer.blender.org/docs/release_notes/4.3/modeling/)). Cloth panels need no unwrap at all, because their flat layout before the drape is already a UV map with no stretch. kjk has no virtual texturing, so the outfit ships as a few texture sets, not as UDIM tiles.

**Baking.** Marmoset Toolbag 5 is the strongest baker ([Marmoset](https://marmoset.co/?p=59629)). Substance Painter bakes inside the texturing tool. Blender's Cycles bake gives normal, AO and other maps with a cage, but has no cavity or curvature type ([Blender manual, baking](https://docs.blender.org/manual/en/latest/render/cycles/baking.html)). Curvature comes from the Pointiness output baked as emission.

**Texturing.** Substance 3D Painter is the strongest tool for character wear, with smart masks and live paint on the model ([Adobe plans](https://www.adobe.com/products/substance3d/compare-plans.html)). It is also sold on Steam as a perpetual licence ([Steam](https://store.steampowered.com/sub/1513532)). ArmorPaint is the open alternative ([GitHub](https://github.com/armory3d/armortools)). Quixel Mixer was discontinued in February 2026 ([CG Channel](https://www.cgchannel.com/2026/02/quixel-mixer-has-been-discontinued-get-the-final-version-for-free/)).

**Skinning to the existing skeleton.**
- Robust Skin Weights Transfer via Weight Inpainting (Abdrashitov, Raichstat, Monsen and Hill, SIGGRAPH Asia 2023) is the best method for clothing ([project page](https://www.dgp.toronto.edu/~rinat/projects/RobustSkinWeightsTransfer/index.html)). It copies weights only where the garment is close to the body and the normals agree, then fills the other vertices by a smooth solve. This gives clean weights between the legs of a long dress, where nearest-vertex transfer fails.
- The Blender add-on Robust Weight Transfer implements it ([GitHub](https://github.com/sentfromspacevr/robust-weight-transfer)). Its operator `bpy.ops.object.skin_weight_transfer()` can be called from Python, and its own tests run it in background mode up to Blender 5.3.1. Licence: GPL-3.0.
- Blender's Data Transfer modifier copies vertex groups by nearest face ([Blender manual](https://docs.blender.org/manual/en/latest/modeling/modifiers/modify/data_transfer.html)).
- The 26 flap and shoulder bones cannot get weights from the body, because the body has none on them. The best source is `p_bastilabb02` itself, whose flaps already carry those weights. A script can also weight each flap along its length.
- Auto-riggers such as Mixamo, AccuRIG, UniRig and Puppeteer make their own skeletons. They fit badly with a fixed skeleton and shared animations.

### What an LLM in Blender can do at each step

An agent can reach Blender in three ways.
- The official Blender Lab MCP server reached version 1.0.0 on 2026-04-27 and has 26 tools ([projects.blender.org](https://projects.blender.org/lab/blender_mcp)). They include running code in the open Blender, running code in a separate `blender --background` process, screenshots of an area or the window, viewport renders, and search over bundled API docs and the manual.
- The community bridge "MCP for Blender" (formerly blender-mcp) has 13 tools ([GitHub](https://github.com/ahujasid/blender-mcp)). `execute_blender_code` runs any Python, and `look` captures the viewport, the camera, several angles or frames in solid, rendered, wireframe or x-ray mode. It also fetches Poly Haven assets and calls 3D generators. Its socket has no authentication.
- With a shell alone, the agent runs `blender --background --factory-startup --python-exit-code 1 file.blend --python step.py`. Without `--python-exit-code`, a failed script still exits with 0 ([Blender manual, command line](https://docs.blender.org/manual/en/latest/advanced/command_line/arguments.html)). Each step is then a script that can be kept, rerun and compared.

kjk already uses this pattern. Since 2026-12-16, new meshes such as flora are modelled in Blender by an agy conversation on the Neon model, and KOTOR-style menu art was modelled in Blender after hand-drawn SVG failed.

This table says what an agent can do for Bastila's dress through `bpy`.

| Step | What the agent does | How good the result is |
|---|---|---|
| Panels | It writes each panel as a flat quad grid from an outline in centimetres. The panels are the front and back skirt, the bodice pieces, the four flaps, the upper back piece and the sash. It can start from GarmentCode patterns, or from the KOTOR dress unfolded with the free Seams to Sewing Pattern add-on ([thomaskole.nl](https://thomaskole.nl/s2s/)). | Exact and repeatable. The agent learns how a panel shape becomes a fold only by simulating and looking. |
| Sewing and drape | It joins the panels with loose edges as sewing springs, sets `use_sewing_springs` and `sewing_force_max`, pins the waist and the belt line with `vertex_group_mass`, adds a Collision modifier to the body, steps the frames and applies the cloth at the rest frame ([ClothSettings API](https://docs.blender.org/api/current/bpy.types.ClothSettings.html)). The ZOZO solver can replace Blender's cloth through its own Python API. | Good for a long skirt and the flaps. Weaker than Marvelous Designer where layers overlap, such as the sash over the dress and the flaps over the skirt. |
| Retopology of the dress | None is needed, because the quad grid panels keep their topology through the simulation. | Better than by hand. |
| Retopology of the body, gloves and boots | It starts from the KOTOR body mesh and subdivides or shrinkwraps it onto a sculpt. | Good if it starts from the KOTOR mesh. Poor from scratch, because loops at joints are a design choice. |
| Fine detail | It adds stitches, hems, belt holes and seams with geometry nodes, displacement and procedural normals. | Good for regular detail. Clearly worse than ZBrush for hand-placed wrinkles and leather creases. |
| UVs | It writes each panel's flat X and Y into the UV layer at one scale for all panels, then unwraps the belts, gloves and boots with seams and packs everything. | Zero stretch on the cloth, and the weave follows the grain. A person should check seam placement on the gloves and boots. |
| Skinning | It imports `s_female03` with the 26 bones of `p_bastilabb02`, copies weights from the KOTOR body and flaps with Robust Weight Transfer, then runs `vertex_group_clean`, `vertex_group_limit_total(limit=4)` and `vertex_group_normalize_all`, in that order. | Good starting weights that it can measure. Problem areas need tuning in stress poses. |
| Baking | It bakes normal and AO from the drape and the sculpt onto the game mesh with a Cycles cage, and curvature from Pointiness. | As good as a person running the same bake. |
| Base materials | It builds fabric, leather and metal from procedural nodes, CC0 scans and edge masks from AO and curvature, and bakes them to colour, `_rm` and `_n`. | Good as a base layer. Clearly worse than Substance Painter for wear that the story places, such as a frayed hem. |
| Export | It exports the result with KotorBlender as MDL, with one mesh node per texture and the bone names of `s_female03`. FBX export adds leaf bones by default, so `add_leaf_bones=False` is needed if FBX is used on the way. | Depends on KotorBlender's skin export, which was not verified. |

### How the agent checks its own work

The research results agree on one point. Scripts that fail to run are no longer the problem, and judging shapes from pictures is.
- In 3DCodeBench, Claude Opus 4.7 had the highest rate of scripts that ran, 91%. Up to two retries with the error text raised the average of 12 models from about 70% to about 97% ([arXiv 2606.01057](https://arxiv.org/abs/2606.01057)).
- In BlenderWorld, GPT-6-Astra scored 79.9, Opus 5 scored 73.0 and Opus 4.8 scored 57.0. Every model scored worst on characters and on realism ([arXiv 2610.23986](https://arxiv.org/abs/2610.23986)).
- In BlenderGym, humans beat every model. As a judge of renders, Claude 3.5 Sonnet agreed with human judges 66% of the time, against 79% between humans and 50% for chance ([arXiv 2504.01786](https://arxiv.org/abs/2504.01786)).
- In 3DHarnessBench, every model rebuilt characters better with a free camera than from fixed views ([arXiv 2609.06535](https://arxiv.org/abs/2609.06535)).
- No published report was found of an agent making a game-ready skinned garment with cloth simulation, UVs and bakes.

So the agent should turn every check it can into a number, and use pictures for the rest.
- **Numbers.** It checks non-manifold edges and unexpected open edges with `bmesh`. It finds the dress passing through the body with `BVHTree.overlap`, and the gap between dress and body with `BVHTree.find_nearest` ([mathutils.bvhtree](https://docs.blender.org/api/current/mathutils.bvhtree.html)). It measures UV stretch as the ratio of UV area to 3D area per face. It checks that every vertex has at most 4 weights summing to 1, and no weight on a bone of the wrong side. It compares edge lengths in each stress pose with the rest pose to find collapse at the knees and hips. It counts triangles, vertices after seam splits, and meshes.
- **Pictures.** It renders 6 to 8 fixed cameras, a 36-frame turntable, and close-ups of the armpits, the crotch, the flap roots and the hem. It shows weights headless by writing them to a colour attribute and rendering Workbench in vertex colour mode. It renders stress poses, best taken from KOTOR's own clips such as running, a lightsaber attack and sitting.
- **Reference.** It renders the KOTOR body and the new body from the same cameras, and compares silhouettes by intersection over union.

### What still needs a person or a dedicated tool

- **Fold design and taste.** Which folds read well at KOTOR's camera distance, how much the flaps flare, and how heavy the fabric looks are decisions for David. The agent can offer options as renders.
- **Layered drape.** The sash over the dress, the flaps over the skirt and the belts over everything need collision that Blender's cloth handles poorly. Marvelous Designer, or the ZOZO solver if it holds up, is clearly better here.
- **Hand sculpted detail and wear.** ZBrush and Substance Painter are clearly better for wrinkles, creases and wear placed by story.
- **The final look.** David judges it, in kjk, next to her KOTOR body.

### Neural AI helpers

These tools are ranked by how much they help this outfit.
1. **Material maps from photos.** Substance 3D Sampler's Image to Material makes tileable fabric, leather and metal maps from one picture ([Adobe docs](https://helpx.adobe.com/substance-3d-sampler/filters/tools/image-to-material.html)). Ubisoft's Chord estimates PBR maps from an image ([GitHub](https://github.com/ubisoft/ubisoft-laforge-chord), research-only licence). DeepBump makes normal and height maps from one picture ([GitHub](https://github.com/HugoTini/DeepBump)). These help most, because the weave, leather grain and brushed metal are tiling maps.
2. **Concept and blockout meshes.** TRELLIS.2 makes a mesh with base colour, roughness and metalness from an image and needs an NVIDIA GPU with 24 GB ([GitHub](https://github.com/microsoft/TRELLIS.2)). Hunyuan3D 2.1 and its Paint model make meshes and textures ([GitHub](https://github.com/Tencent-Hunyuan/Hunyuan3D-2.1)). Meshy, Tripo and Rodin are hosted services ([Meshy pricing](https://www.meshy.ai/pricing)). All of them give one fused mesh with no separate body, dress or belts, and no topology for simulation or skinning. They are useful only as a shape reference seen from all sides.
3. **Sewing patterns.** ChatGarment ([GitHub](https://github.com/biansy000/ChatGarment)), AIpparel ([GitHub](https://github.com/georgeNakayama/AIpparel-Code)) and Design2GarmentCode ([GitHub](https://github.com/Style3D/design2garmentcode-impl)) write GarmentCode patterns from images or text. Sewformer and DressCode do the same ([Sewformer](https://github.com/sail-sg/sewformer), [DressCode](https://github.com/IHe-KaiI/DressCode)). They handle skirts and bodices, but not sashes, belts or flaps. For one outfit, an agent drafting panels by hand is about as fast.
4. **Texture projection.** StableGen projects diffusion images onto a mesh through ComfyUI ([GitHub](https://github.com/sakalond/StableGen)). It gives a plausible base colour with baked lighting and seams. For a photoreal hero it is a starting layer at best.
5. **Retopology and rigging models.** MeshAnything V2 cannot make more than 1,600 faces ([GitHub](https://github.com/buaacyw/MeshAnythingV2)). UniRig, Puppeteer and MagicArticulate predict their own skeletons ([UniRig](https://github.com/VAST-AI-Research/UniRig), [Puppeteer](https://github.com/Seed3D/Puppeteer)). None of them helps here.

## 2. Cloth, leather and metal shading

### Sheen models

A sheen lobe gives cloth its soft light at the rim, which plain GGX cannot give. The Order: 1886's artists could not make cloth look right with GGX, and photographs of their textile library showed fibres, not mirror facets ([Neubelt and Pettineo, SIGGRAPH 2013 notes, page 5](https://blog.selfshadow.com/publications/s2013-shading-course/rad/s2013_pbs_rad_notes.pdf)).

- **Ashikhmin velvet.** It is an inverted Gaussian distribution with an amplitude of 4 and an offset of 1, and no shadowing term. The Order: 1886 used it with a smoother denominator, `4 (NdotL + NdotV - NdotL * NdotV)` (equations 21 to 23 of the same notes). It costs one `exp` per light and no lookup texture. The original 2000 paper itself was not read **(not verified at the paper)**.
- **Charlie sheen (Estevez and Kulla, 2017).** Its distribution is `D = (2 + 1/r) sin^(1/r)(θ) / (2π)`, with a fitted shadowing term of five coefficients ([Imageworks PDF](https://fpsunflower.github.io/ckulla/data/s2017_pbs_imageworks_sheen.pdf)). The distribution costs one `pow`. The full shadowing adds two `exp` and two to four `pow` calls per light. Unity HDRP skips that shadowing as too expensive ([HDRP Fabric.hlsl](https://github.com/Unity-Technologies/Graphics/blob/09e812d2cbd497aa507fe67c07319cd9e384388c/Packages/com.unity.render-pipelines.high-definition/Runtime/Material/Fabric/Fabric.hlsl#L435-L438)).
- **Filament's sheen.** Filament uses the Charlie distribution with the Neubelt-Pettineo visibility ([surface_brdf.fs](https://github.com/google/filament/blob/3cd45c525741b83078ae0559b2ec213b70f60462/shaders/src/surface_brdf.fs#L47-L48)). It scales the base lobes by `1 - max(sheenColor) * sheenDFG`, where `sheenDFG` is the blue channel of its 128 by 128 lookup table. For reflections it samples the ordinary GGX cube map at the sheen roughness ([surface_light_indirect.fs](https://github.com/google/filament/blob/3cd45c525741b83078ae0559b2ec213b70f60462/shaders/src/surface_light_indirect.fs#L399-L411)). It costs one `pow` per light, one table channel and one cube map fetch.
- **glTF `KHR_materials_sheen`.** It is ratified by Khronos and has four parameters: `sheenColorFactor`, `sheenColorTexture` (RGB), `sheenRoughnessFactor` and `sheenRoughnessTexture` (alpha), so one RGBA texture holds both ([specification](https://github.com/KhronosGroup/glTF/blob/main/extensions/2.0/Khronos/KHR_materials_sheen/README.md)). The lobe is Charlie with `alpha = sheenRoughness²`. The base is scaled by `1 - max3(sheenColor) * E(NdotV)`, where E is the lobe's directional albedo from a 2D table. The Khronos sample renderer ships that table at 1,024 by 1,024.
- **Zeltner, Burley and Chiang 2022.** This sheen fits a volume of fibres, with multiple scattering, by one linearly transformed cosine and a 32 by 32 table ([project page](https://tizianzeltner.com/projects/Zeltner2022Practical/), [code](https://github.com/tizian/ltc-sheen)). MaterialX added it in version 1.39.0, and its GLSL replaces the table with closed-form fits that need no texture ([mx_microfacet_sheen.glsl](https://github.com/AcademySoftwareFoundation/MaterialX/blob/0cea7c652bf29b85401724e179c798a15dfa7389/libraries/pbrlib/genglsl/lib/mx_microfacet_sheen.glsl#L94-L156)). Unreal's Substrate uses it for its fuzz, with the comment that its cost is affordable and its quality better ([SubstrateEvaluation.ush](https://github.com/EpicGames/UnrealEngine/blob/57158df66100894d30bfab1ef1050c8ca62b4707/Engine/Shaders/Private/Substrate/SubstrateEvaluation.ush#L1073-L1126), Epic login needed). It costs one 3 by 3 transform per light and about 30 ALU operations per pixel.
- **OpenPBR's fuzz lobe.** OpenPBR Surface 1.1.2 has `fuzz_weight`, `fuzz_color` and `fuzz_roughness` on top of every other layer, and it recommends the Zeltner model ([OpenPBR specification](https://academysoftwarefoundation.github.io/OpenPBR/)).

The Zeltner model with the MaterialX fits is the best choice for kjk. It is the current standard in OpenPBR and Unreal, it needs no lookup texture, and its cost per light is small.

### What Bevy 0.20.1 supports

kjk uses Bevy 0.20.1 (`Cargo.toml:105` on `main`, `Cargo.toml:142` on `remaster/main`). Version 0.20.1 was published on 2026-10-28 and is the newest release.
- StandardMaterial has no sheen field in any release from 0.17.3 to 0.20.1, and none on main on 2026-12-19 ([pbr_material.rs at v0.20.1](https://github.com/bevyengine/bevy/blob/v0.20.1/crates/bevy_pbr/src/pbr_material.rs)).
- It does have `specular_tint`, `diffuse_transmission`, `specular_transmission`, `thickness`, `ior`, `clearcoat` with its own roughness and normal map, and anisotropy with strength, rotation and a texture (lines 200 to 642 of that file).
- The glTF loader reads `KHR_materials_clearcoat`, `KHR_materials_anisotropy` and `KHR_materials_specular`, but not `KHR_materials_sheen` ([loader/mod.rs](https://github.com/bevyengine/bevy/blob/v0.20.1/crates/bevy_gltf/src/loader/mod.rs#L1418)). A project can read sheen itself through the `on_material` hook of `GltfExtensionHandler`.
- The only Bevy issue that asks for sheen is [https://github.com/bevyengine/bevy/issues/5178](https://github.com/bevyengine/bevy/issues/5178), which is open. No pull request mentions sheen.
- Bevy's deferred G-buffer is 128 bits per pixel and every bit is used, so a sheen in Bevy would work in forward only ([deferred/functions.wesl](https://github.com/bevyengine/bevy/blob/v0.20.1/crates/bevy_pbr/src/deferred/functions.wesl#L21-L84)).

None of this decides kjk's case, because kjk draws characters with its own `OdysseyMaterial` and renders forward. Bevy's anisotropy and clear coat code is still a good reference to copy from.

### Weave detail, leather and metal

- **Weave detail.** A small tiling normal map at a high UV scale gives the weave. It is combined with the garment's own normal map by Reoriented Normal Mapping, which costs about 8 instructions ([Barré-Brisebois and Hill, 2012](https://blog.selfshadow.com/publications/blending-in-detail/)). Unity HDRP packs a "thread map" with AO in red, normal Y in green, smoothness in blue and normal X in alpha ([Unity docs](https://docs.unity3d.com/Packages/com.unity.shadergraph@14.0/manual/ThreadMapDetail-Node.html)). Naughty Dog used several tiling layers in Uncharted 4 instead of scanned fabrics, for less texture memory and no mipmap problems ([Jiang, SIGGRAPH 2016](https://advances.realtimerendering.com/s2016/index.html)). For silk they used Kajiya-Kay, for cotton and wool a variation of Ready at Dawn's cloth model, and a wrap diffuse `saturate(dot(N, L) + w) / (1 + w)` for scattering.
- **Silk and satin.** Anisotropic GGX stretches the highlight along the threads ([Burley 2012 notes](https://media.disneyanimation.com/uploads/production/publication_asset/48/asset/s2012_pbs_disney_brdf_notes_v3.pdf)). It needs real tangents. Bastila's dress reads as matt wool or cotton in KOTOR, so anisotropy is a low priority.
- **Leather.** Leather is a dielectric with a reflectance of about 4% ([Adobe PBR guide, part 2](https://www.adobe.com/learn/substance-3d-designer/web/the-pbr-guide-part-2)). Most of its look comes from the roughness map, with rough valleys and smoother worn ridges. Cavity should dim both the diffuse light and the reflections in the grain. Polished leather can use kjk's existing clear coat in the `_rm` alpha.
- **Metal trims.** A metal has a metalness of 1 and a base colour between 180 and 255 sRGB. An edge-wear mask lowers the roughness on rubbed edges and raises it in recesses. This is common practice with no specification behind it. kjk's PBR mix keeps 28% of the diffuse light on metals (`crates/game_render/src/odyssey.wesl:2082`), which is not physically standard and will look wrong on photoreal buckles.

### What each technique needs in kjk

"New shader code" here means a change to kjk's own `.wesl` files and a new field in `OdysseyParams` (`crates/game_render/src/material.rs:693-721`), with no change to Bevy.

| Technique | What kjk needs |
|---|---|
| Fabric, leather and metal base with roughness, metalness and cavity | Nothing. The `_rm` map gives it today. |
| Polished leather | Nothing. The clear coat in the `_rm` alpha gives it. |
| Authored normal map that matches the baker | MikkTSpace tangents computed at load for this mesh, and a shader path that uses them instead of the derivative frame. This is a small Rust and shader change. |
| Cavity used as specular occlusion | New shader code. The cavity value already reaches the shader and only needs to dim the reflections too. |
| Reflections on rough cloth and leather | New shader code. Today the reflection is masked by `max(shiny, metalness)`, so rough dielectrics get none. |
| Metals without the 28% diffuse floor | A one-line shader change, which may affect other remastered textures. |
| Weave detail normal | New shader code and a new tiling texture, with a tiling scale per material. |
| Sheen | New shader code, with a sheen colour and roughness per material. The best source of the per-texel values is a fifth companion map, for example `_s`, with sheen colour in RGB and roughness in alpha, as in `KHR_materials_sheen`. kjk renders forward, so no G-buffer change is needed. |
| Anisotropy for silk | New shader code, mesh tangents and a direction map. Low priority for this dress. |
| Wrap diffuse or subsurface for bare arms | New shader code. The skin shader note covers this. |

## 3. How the flaps and cape should move

### What kjk's loose parts give today

Robe and cape physics came into `remaster/main` with PR 736, squash commit `0344676b0` of 4 December 2026. It is one XPBD solver with two kinds of part, cloth sheets and strands. It runs in the view only, not in the simulation (`crates/loose/src/lib.rs:1-9`).

- **Cloth sheets.** A sheet is a real skinned garment mesh whose vertices are particles (`crates/loose/src/cloth.rs:1-63`). It has edge and hinge constraints, self-collision, tangle undoing and air drag (`crates/loose/src/cloth.rs:85-166`). Only the outer side is simulated, and the inner side follows it.
- **Strands and locks.** Hair, lekku and every dangly mesh become locks of up to 8 points, 4 cm apart, on the strand solver (`crates/loose/src/tress.rs:31-36`, `crates/loose_wear/src/hair.rs:66-99`). The original dangly sway of the game is the fallback when the solver is off (`crates/game/src/dangly.rs:1-33`).
- **Body collision.** The body is the 14 tapered ragdoll capsules fitted from the skeleton, plus a trunk backstop and the floor (`crates/loose/src/body.rs:1-11`). The capsules cover the pelvis, belly, chest, head, arms and legs (`crates/ragdoll/src/humanoid.rs:115-203`). Walls are not tested (`docs/RAGDOLLS.md:517`).
- **Rate.** The solver runs 240 substeps a second within 12 m and 120 a second up to 25 m (`crates/loose_wear/src/wearing.rs:310`, `crates/game/src/loose_parts.rs:159-189`).
- **Finding parts.** Rules on bone names and skin weights find the garment bones. A node counts if the model is humanoid, the node is not a mapped body bone, it carries a skin weight of at least 0.25, and a mapped bone lies above it (`crates/asset_ja/src/loose.rs:15-45`). The anchor decides the kind. A leg anchor gives a Flap. A chest anchor gives a Cape if the chain is at least 0.5 m long, otherwise a Flap. A low trunk anchor gives a robe skirt if it has two or more trees, otherwise a Flap (`crates/asset_ja/src/loose.rs:779-790`, `99-102`). Capes, robe skirts and flaps all become one sheet (`crates/loose_wear/src/model.rs:44-47`).
- **Clips.** Bones that the solver moves are reset to their rest frame under their animated parent before each solve, so cutscene keys on them are dropped (`crates/loose_wear/src/wearing.rs:61-63`, `296-305`). Only hood bones blend into clip keys. Bastila's cutscene clips fake physics with no motion past 60 degrees, so losing them costs nothing.
- **Profiles.** Data files tune what the rules found. They are `data/loose/k1.toml`, which has no entries yet, and `data/loose/tsl.toml` (`crates/loose_wear/src/profiles.rs:1-14`). A profile is keyed by the model name. For example, `[pmbmm.fabric]` sets `bend = 0.0025`, `aero = 0.35`, `along = 0.3` and `damping = 1.8` (`data/loose/tsl.toml:36-43`). `loose-replay profile k1 <body>` prints what the cloth found (`crates/loose_wear/src/bin/loose-replay.rs:261-268`).
- **Bastila is never special-cased** in the solver.

On today's `p_bastilabb`, the four dangly flaps become strand locks that meet the capsules. The flaps were not checked in kjk for this note. The `p_bastilabb02` route, with its 26 bones, was not run either. Its flaps hang from the pelvis and thighs, so the rules should give one sheet, but which kind each chain gets was not confirmed.

### What a new outfit must provide

1. **The skeleton of `s_female03`, unchanged.** Every humanoid `*_g` bone keeps its name and rest place, with `pelvis_g` as the solve anchor (`crates/asset_ja/src/rig.rs:84-112`, `crates/loose_wear/src/model.rs:224-241`).
2. **The 26 garment bones of `p_bastilabb02`, in the gameplay body too.** The new `p_bastilabb` should carry `cape01_g` to `cape05_g`, `bflap01_g` to `bflap05_g`, `lflap01_g` to `lflap05_g`, `rflap01_g` to `rflap05_g`, `lshldr01_g` to `lshldr03_g` and `rshldr01_g` to `rshldr03_g`, under the same parents. Then the gameplay body and the cutscene body are the same mesh, and the cutscene copy can become a plain alias. The animation clips of `s_female03` do not key these bones, so nothing in gameplay fights the solver.
3. **Flaps as skinned meshes, not dangly meshes.** A skinned flap becomes part of a sheet with real cloth behaviour and collision. A dangly flap becomes a strand lock, which suits hair better than a wide panel.
4. **Skin weights with these thresholds.** A flap vertex needs a weight of at least 0.25 on garment bones to join the sheet (`crates/loose/src/cloth.rs:213-215`). A vertex with a trunk weight of at least 0.5 is pinned (`crates/loose/src/cloth.rs:216-217`). The top row of each flap, at the belt, should be pinned this way. Each vertex keeps at most 4 weights.
5. **A garment mesh of reasonable density.** The sheet simulates the garment mesh's own vertices, so a dense render mesh makes a dense simulation. The merge commit of PR 736 reports per-step costs of 891 µs for `n_darthrevan`, 461 µs for `pmbim` and 182 µs for `pmbjm`. NVIDIA's 2012 test dress had 1,500 simulated vertices ([Kim, Chentanez and Müller-Fischer, SCA 2012](https://matthias-research.github.io/pages/publications/sca2012cloth.pdf)). The flaps should therefore stay at a few hundred vertices each, with their detail in the normal map. kjk has no way today to simulate a coarse proxy and drive a denser render mesh from it. Adding that would be engine work.
6. **Separate mesh nodes for the parts that move and the parts that do not.** The bodice, belts and boots follow the body bones. The flaps, the upper back piece and the sash ends are garment meshes. Keeping them as separate nodes, as KOTOR does, keeps the sheet small.
7. **A profile entry if the defaults look wrong.** A `[p_bastilabb.fabric]` table in `data/loose/k1.toml` can set bend, drag and damping for a heavier wool. A `[p_bastilabb.garment.cape01_g]` table can set `lift` or `self_collision` for one chain.
8. **No collision data.** The capsules are fitted from the skeleton (`crates/loose_wear/src/model.rs:242-247`).

The sash is not in KOTOR's dress. If the new outfit adds hanging sash ends, they need their own short bone chains under `pelvis_g`, named so that the finder keeps them. Two chains of three bones are enough. The same holds for any part that should swing and has no bone today.

## 4. Triangle and texture budgets

Few studios publish body and outfit budgets. These are the numbers that trace to the studio or the engine maker.

| Game, year | Character | Polygons or triangles | Textures | Bones | Source |
|---|---|---|---|---|---|
| God of War, 2018, PS4 | Kratos | 80,000 polygons in total, 32,000 of them in the face | More than 140 textures | Not given | [PlayStation Blog, 2019](https://blog.playstation.com/2019/12/16/the-polygonal-evolution-of-5-iconic-playstation-characters/) |
| Final Fantasy VII Remake, 2020, PS4 | Cloud | About 110,000 polygons, half of them in the hair | Not given | Not given | [PlayStation Blog, 2024](https://blog.playstation.com/2024/03/21/final-fantasy-vii-rebirth-the-polygonal-evolution-from-1997-to-the-modern-remake-project/) |
| Final Fantasy VII Rebirth, 2024, PS5 | Cloud | About 220,000 polygons | Not given | Not given | Same post |
| Killzone Shadow Fall, 2013, PS4 | All characters | 40,000 polygons at the top LOD, then 20,000, 10,000, 3,200, 800, 350 and 150 | Six 2048 by 2048 textures for the body, plus detail and head maps | Up to 8 influences per vertex | [Guerrilla slides, slide 54](https://www.slideshare.net/slideshow/killzone-shadow-fall-demo-postmortem/21167452) |
| Hunt: Showdown, 2019 | Main characters | 35,000 to 70,000 triangles at LOD0 | About 15 materials, such as hands at 4096 by 2048, backpack 2048 by 2048, harness 2048 by 1024, chest gear 1024 by 1024 | Not given | [CRYENGINE manual](https://www.cryengine.com/docs/static/engines/cryengine-5/categories/23756816/pages/23307976) |
| MetaHuman guideline | Body | 30,500 vertices at LOD0, then 7,600, 3,350 and 1,507 | Up to 8,192 on PC | Up to 8 influences per vertex | [Epic docs](https://dev.epicgames.com/documentation/en-us/metahuman/platform-support-and-lod-specifications-for-metahumans) |
| Ryse, 2013, Xbox One | Marius | 85,000 polygons, cut from 150,000 | Not given | More than 770 joints, over 500 deforming, 260 in the face | Secondary: [VideoGamer](https://www.videogamer.com/news/only-upgrades-for-ryse-since-e3-no-downgrades-says-crytek-boss), [Digital Production](https://digitalproduction.com/2015/07/20/gladiatoren-in-der-pipeline/) |
| Final Fantasy XV, 2016 | Main characters | At most 100,000 polygons | Not given | About 600 | Secondary: [Gematsu](https://www.gematsu.com/2014/12/final-fantasy-xv-detailed-famitsu) |

No numbers were found for The Last of Us Part II, Horizon Forbidden West, Hellblade II, Jedi: Fallen Order and Survivor, Star Wars Outlaws, the Resident Evil remakes, Death Stranding, Ghost of Tsushima, Cyberpunk 2077, Spider-Man 2, Black Myth: Wukong, Alan Wake 2, Stellar Blade or God of War Ragnarök. Unreal's Nanite skeletal meshes keep every source triangle and have no published target ([Epic docs](https://dev.epicgames.com/documentation/en-us/unreal-engine/nanite-virtualized-geometry-in-unreal-engine)).

No shipped game publishes how many simulated vertices a hero's dress has. Frostbite's layered cloth costs 0.4 ms per 30 Hz step for one character on one thread, and a layered skirt alone costs 0.2 ms ([Lewin, GDC 2018](https://media.contentapi.ea.com/content/dam/eacom/frostbite/files/gdc2018-chrislewin-clothselfcollisionwithpredictivecontacts.pdf)). NVIDIA's evening dress of 1,500 vertices cost 0.91 ms per frame on one CPU core of 2010.

### A budget for Bastila

These numbers are my reading of the sources above, not published figures.
- **Body and outfit without the head: 25,000 to 40,000 triangles at the top level.** This is the range of Killzone's whole character and half of Kratos's. It is 13 to 21 times today's 1,918 triangles. Every mesh stays far under the 65,535-vertex limit of MDL.
- **Simulated flaps: a few hundred vertices each, about 1,000 to 1,500 in total.** Their fine shape goes in the normal map.
- **Textures: one 4096 by 4096 set for the dress, bodice and flaps, and one 2048 by 2048 set for the belts, gloves, boots and metal trims.** Each set has colour, `_n` and `_rm`, and later a sheen map. A tiling weave normal at 512 or 1024 adds detail at close range. In BC3, a 4096 by 4096 texture with mipmaps takes about 22 MB, so the two sets with three maps each take about 85 MB.
- **Bones: the 41 to 42 skin bones of today's bodies plus the 26 garment bones, about 68.** That is far below AAA heroes, which spend most of their joints on the face.
- **Lower levels of detail are not needed at first.** kjk does not switch character LODs, and the party is small.

## 5. A pipeline for Bastila's body and outfit, from cheapest to deepest

Each tier keeps the work of the tiers before it.

### Tier 0. New textures on the KOTOR mesh

- **What.** A new `p_bastilabb01` at 2048 by 2048 with `_n` and `_rm`, on today's mesh and UVs.
- **How.** The agent models a high-detail dress in Blender over the KOTOR body, bakes its normals and AO onto the KOTOR UVs, and paints colour, roughness and cavity.
- **Engine change.** None. The companion maps already work under Enhanced lighting.
- **What it gives.** Better material response in close views. The silhouette stays 2003's, which no map can hide. This tier tests the material pipeline only.

### Tier 1. A new mesh on the old rig, as MDL in override

- **What.** A new `p_bastilabb` with 25,000 to 40,000 triangles, the `s_female03` skeleton and the 26 garment bones of `p_bastilabb02`. It has skinned flaps, one 4K texture set and one 2K set. The node names follow today's model, with separate mesh nodes for the torso, the arms, the four flaps and the upper back piece, plus new nodes for the belts and trims.
- **Steps.**
  1. The agent imports the KOTOR body and the cutscene body into Blender with KotorBlender and checks the skeleton and the 26 bones.
  2. It drafts the dress as flat quad panels and drapes them on the KOTOR body in its rest pose with Blender cloth or the ZOZO solver. David picks the drape from renders of two or three options.
  3. It sculpts or bakes in the seams, hems and weave folds, and builds the belts, gloves and boots from the KOTOR mesh.
  4. It writes the UVs from the flat panels, unwraps the rest and packs two sets.
  5. It transfers weights from `p_bastilabb02` with Robust Weight Transfer, weights the flaps to their chains, pins the belt rows, then cleans, limits to 4 and normalizes.
  6. It bakes normal, AO and curvature and builds colour and `_rm` from CC0 fabric and leather scans and procedural masks.
  7. It checks the numbers and the stress poses and renders the turntable.
  8. It exports MDL and MDX with KotorBlender into an override folder, together with the TPC textures and companion maps.
  9. David looks at her in kjk, next to her KOTOR body, in her real scenes and in motion.
- **Engine change.** None for the mesh, if KotorBlender exports skins correctly. If it does not, a small MDL writer is needed, either in kjk's `fmt_odyssey` or as a Blender script.
- **What it gives.** The new silhouette, real folds, and flaps that move as cloth on the existing solver.
- **What still needs a person.** The fold design, the choice of drape, and the final look.

### Tier 2. Shading for cloth, leather and metal

- **What.** Shader work in kjk's own `.wesl` files, in this order.
  1. MikkTSpace tangents for the normal map of this mesh.
  2. Cavity used as specular occlusion, and reflections on rough dielectrics.
  3. A Zeltner sheen lobe with the MaterialX fits, fed by a new `_s` companion map with sheen colour and roughness.
  4. A tiling weave detail normal, blended with Reoriented Normal Mapping, with a scale per texture.
  5. A metal mix without the 28% diffuse floor, checked against the other remastered textures.
- **Engine change.** New fields in `OdysseyParams` and new shader code. No Bevy change, and no G-buffer change, since kjk renders forward. The `lookdev.toml` spare slots can prototype the sheen without a Rust build (`docs/MAIN-SHADER.md:206-235`).
- **What it gives.** Cloth that reads as wool or cotton under every light, leather that reads as leather, and trims that read as metal.

### Tier 3. Deeper engine support

- **What.** Work that only pays off after tiers 1 and 2.
  - A skinned glTF path for characters, so that Blender's glTF export with skins and materials goes straight into kjk, without MDL. The existing `.glb` reader refuses skins, so this is new code.
  - A simulation proxy for cloth, so that a coarse sheet drives a denser render mesh.
  - Separate texture sets per material, beyond one texture per mesh node, if the outfit needs more than two sets.
- **What it gives.** A faster loop from Blender to kjk, and denser flaps without a higher simulation cost.

### Tier 4. Her other outfits

- **What.** The underwear body `p_bastilaba` with its three looks. Then the shared female armour bodies `pfbcm` to `pfbjm`, 8 meshes with 48 textures between them.
- **How.** The underwear reuses tier 1's body and skin. The armour is a separate, shared project. It needs a decision on whether Bastila's new body is the shared female medium body. If it is not, every armour mesh must be fitted to her as well as to the main character.

### What to do first

Tier 1 with Blender driven by an agent is the first step, because it gives the largest change with no engine work. Two checks come first.
1. **Does KotorBlender export a skinned body with 26 extra bones that kjk loads?** The test is a round trip of today's `p_bastilabb02`, unchanged, from KotorBlender into override, then a look in kjk.
2. **Does the loose-parts finder turn the skinned flaps into one sheet?** `loose-replay profile k1 p_bastilabb02` prints what it finds.

Both checks use only today's game files, so they can run before any modelling starts.
