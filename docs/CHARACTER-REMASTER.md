# Character remaster guide

> **Quickstart:** For new character remasters, start with the streamlined [CHARACTER-REMASTER-FAST-PLAYBOOK.md](CHARACTER-REMASTER-FAST-PLAYBOOK.md) — it uses the now-merged Rust `kjk mdl` compiler (`unpack`, `pack`, `check`, `tex`, `mannequin`) and live `kjk-studio character --watch` hot-reload workflow ([STUDIO-CHARACTER-PREVIEW-AND-HOT-RELOAD-PLAN.md](STUDIO-CHARACTER-PREVIEW-AND-HOT-RELOAD-PLAN.md)). Keep this longer guide as the full historical Bastila Shan reference log.

This guide explains how to remake a KOTOR character as a next-gen character for the kjk engine.
It uses the Bastila Shan rework (`bastila-next-gen`) as the worked example.
Another character can be remade in the same way by following each step in order and substituting that character's own project name, model names, textures, and measurements.

## 1. What the process makes and the two tracks

The process produces three things for a character.
- It makes a high-detail body sculpt and a separate high-detail head sculpt with an image-to-3D service from approved reference views.
- It makes a dense game mesh with full PBR material maps, which are a base colour map, a tangent-space normal map, and a roughness-metalness-cavity map.
- It puts the character on a new skeleton laid out like the Unreal Engine 5 mannequin, called the kjk-UE skeleton, so that animations made for that mannequin play on the character without retargeting by hand.

One sculpt is built and then used on two tracks.
- **Track A** puts the sculpt on KOTOR's original skeleton.
  It replaces the character's MDL, MDX, and texture files through a kjk mod.
  It keeps every original bone in its exact rest position and bind pose.
  Track A ships first and proves the art pipeline with little or no engine change.
- **Track B** puts the same sculpt on the kjk-UE skeleton as one combined body-and-head glTF 2.0 (`.glb`) model.
  The kjk-UE skeleton matches the Unreal Engine 5 mannequin's bone names, hierarchy, local joint axes, and reference pose.
  It also adds KOTOR's face bones and attachment hooks so facial clips and engine systems keep working.
  [SKELETON-KJK-UE.md](SKELETON-KJK-UE.md) specifies every bone of that skeleton.
  Track B requires new engine code to load skinned glTF models, play mannequin animations directly, retarget KOTOR and Jedi Academy clips, and run cloth and inverse kinematics.
  The game's simulation stays on Jedi Academy's skeleton, and the drawn Track B body follows the simulation.
  Characters that are not remade keep their original KOTOR bodies.

### Engine rules that constrain Track A

Every Track A replacement must follow how kjk loads and draws KOTOR characters.
- **File lookup.** kjk resolves files from lowest to highest priority across the game's BIF archives, texture packs, `patch.erf`, the game's `Override` folder, the Workshop override folder, and each mod in profile order ([VFS.md](VFS.md)).
  A kjk mod stores its files flat inside `<mod>/override/`, and a `--profile` TOML file mounts the mod.
- **MDL and MDX pairs.** kjk looks up a model's `.mdl` file and its `.mdx` vertex file separately by name.
  A mod must ship both files for every replaced model, or kjk draws the model with no vertex data.
- **Texture formats.** kjk reads TPC and TGA textures only, and it does not read DDS.
  A TPC file may use Grey8, RGB8, RGBA8, DXT1, or DXT5 encoding.
  kjk does not compress textures when it loads them.
  A 4096 by 4096 texture takes about 89 MB of video memory as an uncompressed TGA with mip levels, and about 22 MB as DXT5.
- **One body texture.** kjk draws every mesh of a body model with the single texture that `appearance.2da` names.
  All drawn meshes of a remade body must therefore share one texture sheet.
  A head model keeps the textures named inside its own MDL file when its row in `heads.2da` leaves the head texture column blank.
- **Material maps.** kjk loads companion maps for creature models as well as areas ([TEXTURE-MAPS.md](TEXTURE-MAPS.md)).
  Each companion map adds a suffix to the texture name that the mesh is drawn with.
  The suffix `_n` is the tangent-space normal map, `_rm` holds roughness in red, metalness in green, and cavity in blue, `_e` is the glow map, and `_h` is the height map.
  kjk draws these maps only when Enhanced lighting and PBR (`KJK_PBR=1`) are both active.
- **Mesh limits.** The MDL format stores a mesh node's vertex count as a 16-bit number, so one mesh node holds at most 65,535 vertices.
  kjk skins each vertex with at most 4 bone links.
  A bone link is a pair of a bone name and a weight from 0 to 1 that sets how strongly that bone moves the vertex.
  KotorBlender's exporter keeps at most 16 bones per skin mesh and silently drops any extra bones, so every skin mesh must use at most 16 bones.
- **Fixed skeleton.** kjk retargets Jedi Academy combat and movement clips onto KOTOR bodies using the rest pose, bone-to-child directions, skin bind rotations, pelvis height, and collar width ([SKELETON.md](SKELETON.md)).
  Moving any bone or changing any bind pose changes every animation, the ragdoll, and foot planting.
  Track A therefore keeps every bone in its exact original place.
- **Supermodels and head attachment.** A supermodel is a parent model file from which a character inherits animation clips.
  kjk attaches the head model at the body's `headhook` dummy node and looks up animation clips along the head's supermodel chain.
  Track A keeps the original supermodel names unchanged.
- **Dangly meshes.** A dangly mesh is a spring-simulated cloth or hair mesh in KOTOR.
  kjk updates all dangly meshes in a scene on the CPU inside one shared buffer of 131,072 vertices.
  When that buffer fills, kjk leaves further dangly meshes still and logs `sway list is full`.
  kjk does not recalculate dangly vertex normals as they swing, and a mesh cannot be both skinned and dangly.
- **Co-op fingerprint.** kjk includes MDL and MDX files in its co-op join fingerprint, while textures are excluded.
  Two players in co-op can join each other only if both have the replacement models or neither has them.

## 2. Project rules

### Licences and allowed tools

Original KOTOR characters belong to BioWare.
Every file made from a character's design stays out of the public MIT-licensed kjk repository and ships as a separate download.
That restriction covers extracted game models, textures, reference sheets, material label masks, sculpts, renders of the character, and Track A or Track B character mods.

The repository holds only reusable scripts, specifications, and documentation that contain no character art and no personal details.
Scripts live in `tools/character_remaster/`, and documentation lives in `docs/`.

These tools are allowed in the workflow.

| Tool | Licence | Role |
|---|---|---|
| Blender 5.2 LTS | GPL | Headless model import, guide renders, sculpt alignment, clean-up, detail shading, baking, and export |
| KotorBlender 4.0.9 | GPL-3.0 | Reads and writes KOTOR MDL and MDX files (releases 4.0.5 to 4.0.7 were withdrawn and must not be used) |
| Meshy (`meshy.ai`) | Meshy Terms of Service | Builds the high-detail sculpt from the approved sheet on the owner's paid plan, where output belongs to the account holder and stays private |
| GPT Astra 6.3 in ChatGPT | OpenAI Terms of Service | Writes the design list, paints the reference sheet, paints the material labels, and reviews renders |
| Pixal3D by TencentARC | MIT | Fallback multi-view image-to-3D model if Meshy is unavailable, gated on the owner accepting the DINOv3 licence |
| TRELLIS.2-4B by Microsoft | MIT | Second fallback single-view image-to-3D model, gated on the owner accepting the DINOv3 licence |
| Robust Weight Transfer add-on | GPL-3.0 | Transfers bone links onto parts whose shape differs from the original mesh in step A3 |
| xatlas-python | MIT | Packs texture coordinates onto one UV sheet in step A4 |
| QuadriFlow inside Blender | BSD-style | Fallback retopology tool in step A1 |
| AMD Compressonator CLI | MIT (confirm before use) | Compresses TPC textures to DXT1 or DXT5 in step A4 |
| ambientCG and Poly Haven textures | CC0 1.0 | Tiling micro-detail maps for cloth, leather, rubber, and metal |

The free tier of Meshy cannot download Meshy 6 or 7 models and licenses output under CC BY 4.0.
Meshy runs therefore use the owner's paid plan.

### Tools and animations that may not be used

These tools are forbidden in every step.
- Tencent Hunyuan3D is forbidden in any version, because its licence does not apply in the European Union.
- RMBG-2.0, the default background remover of TRELLIS.2, is forbidden because its licence is CC BY-NC.
  Every input image must already have a transparent background so fallback models skip RMBG-2.0.
- The GLB exporter inside TRELLIS.2 is forbidden because it depends on nvdiffrast, whose licence allows research and evaluation only.
  Fallback runs must export a raw mesh instead and bake textures in Blender.

These animations and Unreal assets are forbidden on Track B.
- Epic Games marks its own mannequin content as UE-only, including the Manny and Quinn meshes, the Game Animation Sample, and starter animations.
  None of those files may leave Unreal.
  The kjk-UE skeleton copies only structural facts from public documentation and MIT-licensed templates, never Epic's asset files.
- Purchased animation packs are forbidden.
- Mixamo files, LaFAN1 files, and motion produced by SMPL-based video-to-motion models are forbidden.

Allowed animations for Track B are kjk's own motion capture (such as Rokoko Vision free tier or FreeMoCap), 100STYLE under CC BY 4.0 as stand-in data, free Fab packs under the Standard Licence that are not marked UE-only, legacy, or Reference Only (shipped only in the separate download), and KOTOR and Jedi Academy clips through the engine retargets.

### Where files live

- **Repository files.** Reusable Python scripts live in `tools/character_remaster/`, and guides live in `docs/`.
  No character models, textures, images, sculpts, or personal details are committed to git.
- **Project workspace.** All extracted game files, guides, Astra briefs, returned paintings, sculpts, work folders, renders, reviews, and downloaded third-party add-ons or textures live under `context/<project>/`.
  Git ignores the entire `context/` directory.
  For Bastila, `<project>` is `bastila-next-gen`.

### Local execution and the headless rule

Everything runs locally on a Windows 10 machine with an NVIDIA GPU, not on Google Colab.
- **No game window.** kjk never opens a window during character work.
  Every `kjk` command passes `--headless`.
- **Headless Blender.** Blender 5.2 LTS runs without a window through `tools/character_remaster/run_blender.py`.
  That runner sets `BLENDER_USER_SCRIPTS` to `context/<project>/vendor/blender_scripts`, which holds `addons/io_scene_kotor` for KotorBlender 4.0.9.
  The runner then invokes `blender --background --factory-startup --python-exit-code 1 --python blender/<script> -- <arguments>`.
  KotorBlender is never installed into the user's global Blender profile.
  When `--addons` and `KJK_KOTORBLENDER_SCRIPTS` are omitted, `run_blender.py` falls back to `context/bastila-next-gen/vendor/blender_scripts`.
  For any other character project, pass `--addons context/<project>/vendor/blender_scripts` or set `KJK_KOTORBLENDER_SCRIPTS`.
- **Clean game install.** No script ever writes into the real KOTOR installation.
  `kjk view` reads `--profile <profile.toml>` when passed (including client-only `models/<model>.toml` facial settings).
  Tools that test loose files without a profile put them inside the `Override` folder of a linked game copy at `context/<project>/gamecopy/swkotor`, and remove the test files when the run ends.

### Human-run external tools

Two external services are run personally by the owner rather than directly by automated local scripts.
- **GPT Astra 6.3 in ChatGPT.** The owner runs every Astra task personally in a new ChatGPT conversation.
  Before each task, prepare a folder `context/<project>/astra/<task>/` containing `brief.md` and `send/`.
  Pack that folder into one zip file with `tools/character_remaster/astra_pack.py`.
  Each zip holds `PROMPT.txt`, `README.txt`, and an `attachments/` folder.
  `README.txt` gives step-by-step instructions and the exact `returned/` folder path where the owner saves Astra's files.
- **Meshy (`meshy.ai`).** The owner runs Meshy personally from the approved reference sheet on the owner's paid plan.
  The owner can run Meshy through its web interface or supply a local API key file to `tools/character_remaster/meshy_run.py`.
  When `meshy_run.py` runs, it reads the key from that file, sends the key only to `https://api.meshy.ai/openapi/v2`, and never prints it on a command line or in logs.

### Untrusted archives and downloads

Every downloaded archive and every archive returned from an external service is untrusted.
- Extract each archive into its own new, empty folder so its files cannot overwrite anything else.
- Run Python scripts that inspect or process returned or downloaded files with `python -I` (isolated mode).
  Isolated mode prevents files in the current directory or user environment from hijacking Python imports.
- Never extract `.blend` files from downloaded archives, such as ambientCG material packs, because a Blender file can carry embedded scripts.
- Record each downloaded pack's source page, SHA-256 hash, and licence in a `sources.json` file beside the extracted textures.

## 3. Folder layout

### Repository tools

The reusable scripts live in `tools/character_remaster/`.

```text
tools/character_remaster/
  kotor_archives.py      reads KEY, BIF, ERF, RIM, and Override in game precedence order
  mdl.py                 binary MDL and MDX reader for KOTOR 1 and KOTOR 2
  tpc.py                 TPC texture reader, TGA writer and TPC writer
  tpc_write.py           writes a PNG or TGA as a TPC file in DXT1, DXT5, RGBA8 or RGB8, with mip levels (step A4)
  tpc_selftest.py        checks the TPC writer against the original files
  extract.py             extracts models, supermodels, textures, and 2DA tables (step 0.2)
  mdl_census.py          prints a model's nodes, meshes, bones, hooks, and animations
  mdl_check.py           runs roundtrip and replacement checks (steps 0.3, A1, A2, A8)
  run_blender.py         runs any script in blender/ headless with KotorBlender loaded
  view_pictures.py       takes deterministic kjk view shots, diffs, and contact sheets (steps 0.3, 0.4)
  motion_scan.py         scans supermodel clips for largest joint bends (step 0.4)
  pictures.py            takes headless kjk play and kjk view picture sets (steps 0.4, 0.5, A8)
  astra_pack.py          packs an Astra task folder (brief.md and send/) into one zip file
  head_makeup.py         paints the lid makeup, lower-outer mascara, and liner into the head's colour, normal and roughness maps (step H5)
  head_skin.py           shifts complexion to pale ivory across head, ears, and hands, adds skin pores/normals/roughness, hairline roots, and cleans ear borders (step H5)
  compare_sheets.py      puts the before and after picture sets side by side for the reviews (steps A8 and H5)
  choice_sheets.py       makes one blind comparison sheet per candidate sculpt for Astra (step H2)
  turn_camera.py         makes extra guide cameras by turning one camera around its target (step H2)
  game_paint.py          matches the baked colours to the original's and paints the linings and soles (step A4b)
  outline_check.py       checks PNG alpha silhouette overlap against a guide (steps 0.6, 1.3, 2.2)
  label_check.py         validates palette colours and splits per-material masks (step 1.4)
  meshy_run.py           drives Meshy Multi-Image to 3D API and downloads results (step 2.1)
  ue_reference_body.py   computes kjk-UE reference bone positions and angles (step B1)
  blender/
    kb_common.py         enables KotorBlender 4.0.9 and resets the Blender scene
    roundtrip.py         imports and re-exports models unchanged (step 0.3)
    tangent_test.py      bakes the bump-grid test normal map (step 0.5)
    tangent_compare.py   compares Blender MikkTSpace tangents against kjk's shader formula (step 0.5)
    pose_guides.py       renders bind-pose orthographic guides, masks, and camera JSONs (step 1.1)
    sculpt_views.py      fits a sculpt roughly to the guide box and renders flat and clay views (steps 2.2 and H2)
    sculpt_align.py      refines sculpt fit via ICP and measures distances at 8 joints (step 2.3), or at the face bones with --part head (step H2)
    sculpt_parts.py      welds mesh, projects labels, cuts head and hands, splits parts (step 2.3)
    sculpt_collar.py     removes merged hair tail remnants, smooths rim, fills slits (step 2.3)
    sculpt_texture.py    clone-fills collar patches and projects clean pouch texture (step 2.3)
    sculpt_detail.py     applies CC0 micro-detail materials and renders M2 turntables (step 2.4)
    head_labels.py       sorts a head sculpt's texture colours into skin, lips, gold, eye and hair (step H2)
    head_parts.py        splits a fitted head sculpt into face, hair, gold and lashes (step H2)
    head_texture.py      cleans a head sculpt's colour texture on the 3D head (step H2)
    head_detail.py       adds skin and gold detail to the head and renders its turntable (step H2)
    clip_poses.py        writes the poses of chosen clips and nodes to a JSON file (step H3)
    head_pose.py         poses the head skin with those clip poses for the checks (step H3)
    head_eyes.py         measures the sculpt's eye openings, fits the eyeballs and builds lid coordinates (step H3)
    head_game_mesh.py    builds the head's game mesh, eye openings, eyeballs, blink lids and teeth (step H3)
    head_bake.py         lays out the head's texture sheet and bakes it from the sculpt (step H3)
    head_hair.py         builds the hair shell, the strand cards, the ears and the hair's textures (step H4)
    hair_strands.py      generates the strand-card texture sheet used by head_hair.py (step H4)
    game_probe.py        traces picture pixels through the exported head and lists the surfaces they meet (step H4)
    head_lashes.py       adds the liner and the lashes to the blink lids, sets the eyeballs back, and calls head_finish (step H5)
    head_finish.py       smooths the nape join and weights, couples cheek weights, lowers front upper teeth, adds hairline root ribbons, fills the left temple, and bridges both ears (step H5)
    ue_skeleton_fbx.py   builds the kjk-UE test skeleton FBX and 24-second probe animation for the Unreal check (step B1 / D4)
    game_mesh.py         builds the game mesh from the original model and the sculpt (step A1)
    game_bake.py         lays out the texture sheet and bakes the maps from the sculpt (step A4)
    game_cutscene.py     builds the cutscene body from the same game mesh (step A5)
    game_export.py       removes the bake helpers and exports the model with KotorBlender (step A7)
    uv_raster.py         draws triangles into a texture sheet by their texture coordinates (step A4)
```

The plan also names `compare.py` for before-and-after contact sheets in step A8. `compare_sheets.py` does that job instead.
The plan also names `image_to_3d.py` for a fallback image-to-3D model. That script is not written.

### Project working directory

All character-specific files live under `context/<project>/`, which git ignores.

```text
context/<project>/
  original/              extracted MDL, MDX, TPC, TGA, 2DA tables, supermodels/, and sources.json
  gamecopy/swkotor/      linked read-only game copy whose Override tests models in kjk view
  vendor/
    blender_scripts/     holds addons/io_scene_kotor (KotorBlender 4.0.9)
    downloads/ambientcg/ extracted 2K PNG detail sets (no .blend files) and sources.json
  guides/                pose guides, silhouette masks, and camera JSON files (step 1.1)
  astra/
    zips/                zip files created by astra_pack.py for the owner
    0.6-check/           brief.md, send/, and returned/ for step 0.6
    1.2-design-list/     brief.md, send/, and returned/ for step 1.2
    1.3-sheet/           brief.md, send/, returned/, and owner-work/ for step 1.3
    1.4-labels/          brief.md, send/, and returned/masks/ for step 1.4
    2.2-sculpt-choice/   brief.md, send/, and returned/ for step 2.2
    H1-head-sheet/       brief.md, send/, and returned/ for step H1
    H2-head-choice/      brief.md, send/, and returned/ for step H2
  sculpt/
    returned/            one folder per Meshy run with models, textures, and task.json
    views/               guide-camera colour and clay renders and outline-all.json (step 2.2)
    aligned/             fitted .blend and align.json (step 2.3)
    parts/               split .blend and parts.json (step 2.3)
    texture/             clean copies of Meshy's texture maps and check images (step 2.3)
    detail/              shaded .blend and M2 turntable and close-up renders (step 2.4)
    head/returned/       one folder per Meshy head run (step H2)
    head/views/          head renders from the head guide cameras, and back/ with the back and right side (step H2)
    head/aligned/        the fitted head .blend, align.json and views/ (step H2)
    head/parts/          the split head .blend, parts.json, vertex labels and part renders (step H2)
    head/texture/        texture_0_clean.png, the texel map, texture.json and views/ (step H2)
    head/detail/         the shaded head .blend and its Cycles renders (step H2)
  track-a/               Track A game meshes, baked textures, and the mod folder (steps A1 to H5)
  track-b/               Track B glTF model, animations, and test profile (steps B1 to B8)
  pictures/              before, roundtrip-compare, tangent-test, and after kjk renders
  reviews/               written review reports and summary contact sheets for each step
  work/                  intermediate files (roundtrip/, tangent/, motion_scan.json, probes)
```

## 4. Completed steps

Every step below has been completed for Bastila, where `<project>` is `bastila-next-gen`.
Each command block uses generic placeholders first, and the text below it gives the exact Bastila values.

### Step 0.2 extract the originals

**Purpose.**
This step copies the character's original models, supermodels, textures, and lookup tables out of the KOTOR installation without modifying the installation.
It also runs a model census to record every node, mesh, bone list, dangly mesh, and hook before any edits start.

**Inputs.**
- A local KOTOR 1 or KOTOR 2 installation, found via `--k1`, the `KJK_KOTOR1` environment variable, the repository `.env` file, or Steam's default path.
- The character's model names and texture names read from `appearance.2da` and `heads.2da`.

**Commands.**
Run these commands to extract the character's files and record the census.

```powershell
python tools/character_remaster/extract.py `
  --out context/<project>/original `
  --model <body_model> --model <cutscene_model> --model <head_model> --model <supermodel> `
  --texture <body_texture> --texture <head_texture>

python tools/character_remaster/mdl_census.py `
  context/<project>/original/<body_model>.mdl `
  context/<project>/original/<cutscene_model>.mdl `
  context/<project>/original/<head_model>.mdl `
  --json context/<project>/work/census.json
```

For Bastila, `<project>` is `bastila-next-gen`, `<body_model>` is `p_bastilabb`, `<cutscene_model>` is `p_bastilabb02`, `<head_model>` is `p_bastilah`, `<supermodel>` is `s_female03`, `<body_texture>` is `p_bastilabb01`, and `<head_texture>` is `p_bastilah04`.
Also extract the rest of the character's supermodel chain into `context/<project>/original/supermodels/` for step 0.4.
For Bastila, those supermodels are `s_female02`, `s_female01`, `s_male02`, and `s_male01`.

**Outputs.**
- `context/<project>/original/` holds `.mdl` and `.mdx` files for each extracted model and supermodel.
- `context/<project>/original/` holds `.tpc`, decoded `.tga`, and `.txi` files for each texture.
- `context/<project>/original/` holds `appearance.2da`, `heads.2da`, and `sources.json`.
  `sources.json` records which archive supplied each file, its byte size, node count, supermodel, texture format, dimensions, mip count, and TXI text.
- `context/<project>/work/census.json` holds the full node and mesh census.

**Checks and pass levels.**
- `extract.py` must exit with code 0 and report zero missing files.
- Every body skin mesh in the census must use at most 16 bones.
- In Bastila's census, `p_bastilabb` has supermodel `S_Female03`, 94 nodes, 3,092 total triangles, and 1,918 drawn triangles.
  Its drawn meshes are 4 skin meshes (`torso` with 16 bones, `arml` and `armr` with 14 bones each, `backflaps` with 5 bones) and 4 dangly meshes (`object06`, `frntflap`, `rlegflap01`, `llegflap`).
  `p_bastilabb02` has supermodel `P_BastilaBB` and 119 nodes.
  `p_bastilah` has supermodel `P_BastilaBB`, 36 nodes, 1,684 total triangles, and 1,418 drawn triangles.
  Its drawn meshes are `head` (16 bones), `tongue` (2 bones), `hair` and `hairbangs` (dangly), and 6 rigid meshes (`eyela`, `eyera`, `eyellid`, `eyerlid`, `teethu`, `teethl`).
  `p_bastilabb01` is 512 by 512 DXT5 with 10 mips, and `p_bastilah04` is 256 by 256 DXT1 with 9 mips and `clamp 3`.

**Lessons from Bastila.**
- `extract.py` checks the target path and refuses to write inside the game installation folder.
- Decoding TPC textures with `top_down=False` preserves KOTOR's bottom-row-first layout in the output TGA files.

### Step 0.3 round trip

**Purpose.**
This step proves that Blender 5.2 LTS and KotorBlender 4.0.9 can import and re-export every character model without losing its skeleton, bind poses, bone links, texture coordinates, or rendered look.

**Inputs.**
- Extracted original `.mdl` and `.mdx` files in `context/<project>/original/`.
- KotorBlender 4.0.9 in `context/<project>/vendor/blender_scripts/addons/io_scene_kotor`.
- A linked game copy in `context/<project>/gamecopy/swkotor` for `kjk view` tests.

**Commands.**
Run the Blender round trip, compare the binary files, and compare deterministic `kjk view` renders.

```powershell
python tools/character_remaster/run_blender.py roundtrip.py `
  --addons context/<project>/vendor/blender_scripts -- `
  --out context/<project>/work/roundtrip `
  context/<project>/original/<body_model>.mdl `
  context/<project>/original/<cutscene_model>.mdl `
  context/<project>/original/<head_model>.mdl

python tools/character_remaster/mdl_check.py roundtrip `
  context/<project>/original/<model>.mdl `
  context/<project>/work/roundtrip/<model>.mdl `
  --json context/<project>/work/roundtrip/<model>.check.json

python tools/character_remaster/view_pictures.py shoot `
  --game-copy context/<project>/gamecopy/swkotor `
  --model <model> --rig body `
  --out context/<project>/pictures/roundtrip-compare/<model>-orig --name rest

python tools/character_remaster/view_pictures.py shoot `
  --game-copy context/<project>/gamecopy/swkotor `
  --model <model> --rig body `
  --files context/<project>/work/roundtrip/<model>.mdl context/<project>/work/roundtrip/<model>.mdx `
  --out context/<project>/pictures/roundtrip-compare/<model>-rt --name rest

python tools/character_remaster/view_pictures.py compare `
  context/<project>/pictures/roundtrip-compare/<model>-orig `
  context/<project>/pictures/roundtrip-compare/<model>-rt `
  --sheet-dir context/<project>/pictures/roundtrip-compare/<model>-diff
```

For Bastila, `view_pictures.py shoot` ran at 1920 by 1080 pixels under Enhanced lighting across 8 directions, 45 degrees apart.
`p_bastilabb` was rendered at rest, in `walk` at 0.3 s, in `kneel` at 0.9 s, and in `b7a1` at 0.6 s.
`p_bastilabb02` was rendered at rest, in `walk`, and in `kneel`.
`p_bastilah` was rendered with `--rig head` at rest and in `tlknorm` at 0.25 s.
That produced 72 pairs of pictures.

**Outputs.**
- Re-exported `.mdl`, `.mdx`, and `roundtrip.json` sit in `context/<project>/work/roundtrip/`.
- `<model>.check.json` reports sit beside the exports.
- Original pictures, round-trip pictures, and pixel-difference sheets sit in `context/<project>/pictures/roundtrip-compare/`.
- The written report sits in `context/<project>/reviews/0.3-round-trip.md`.

**Checks and pass levels.**
`mdl_check.py roundtrip` checks these tolerances.
- Node names, hierarchy, and file order must match exactly.
- Each node's rest position must match within 0.01 mm, and its rotation must match within 0.01 degrees.
- Each skin's bone map must match, and its bind pose must match within 0.01 mm and 0.01 degrees.
- Each vertex's position must match within 0.1 mm, its normal within 0.5 degrees, its UV coordinates within 0.0005, and each bone-link weight within 1/255.
- Dangly period, tightness, displacement, vertex constraints, hooks, supermodel name, max 16 bones per skin, and max 4 bone links per vertex must all pass.

The step passes when all models pass, or when every reported difference is explained and shown to be invisible in the paired pictures.
On Bastila, the skeleton, bind poses (within 0.0009 mm and 0.0001 degrees), bone links (exact), UVs (exact), vertices (within 0.028 mm), dangly settings, hooks, and supermodels all passed.
Across all 72 picture pairs, the worst pair differed in 1,171 of 2,073,600 pixels.
At most 9 pixels changed by more than 8 levels out of 255, and the largest single-pixel change was 56 levels.
Every changed pixel sat on a single-pixel triangle edge and was invisible at normal size.

**Lessons from Bastila.**
- Do not use `kjk play` for pixel-exact round-trip comparisons.
  In `kjk play`, idle animations start at different times between runs, producing about 1.5 million changed pixels with anti-aliasing on and 30,000 to 93,000 with anti-aliasing off.
  `kjk view` repeats with 0 changed pixels once the script holds the animation clock from frame 0 so dangly hair and cloth do not sway with real frame time.
- KotorBlender splits and merges vertices on export, adds default controllers (scale 1, self-illumination black, alpha 1) to skin and dangly meshes, and changes face walkmesh material numbers.
  `mdl_check.py` therefore compares triangle corners rather than vertex indices.
- Original 2003 models can store corner normals pointing 90 to 174 degrees away from their own triangle.
  Blender cannot store an inward normal and writes zero instead (28 corners across Bastila's models), which kjk repairs on load by averaging adjacent face normals.
  Track A's new meshes generate clean normals, so this fault does not carry over.

### Step 0.4 before pictures

**Purpose.**
This step captures a fixed baseline set of headless kjk renders of the original character across lighting modes, distances, and extreme joint bends so every later change can be compared directly.

**Inputs.**
- The built `kjk.exe` binary (`target/release/kjk.exe`).
- An evenly lit game area with at least 4 m of open floor around a chosen sole coordinate and facing.
- The extracted body model and its full supermodel chain for scanning animation bends.

**Commands.**
Scan the animation clips for the 11 KOTOR motion poses, then capture all four baseline sets.

```powershell
python tools/character_remaster/motion_scan.py `
  --body context/<project>/original/<body_model>.mdl `
  --chain context/<project>/original/<supermodel>.mdl context/<project>/original/supermodels/<next_supermodel>.mdl ... `
  --json context/<project>/work/motion_scan.json

python tools/character_remaster/pictures.py --set turntable `
  --stage <module> --at "<x>,<y>,<z>,<facing>" `
  --body <body_model> --head <head_model> `
  --out context/<project>/pictures/before/turntable

python tools/character_remaster/pictures.py --set closeups `
  --stage <module> --at "<x>,<y>,<z>,<facing>" `
  --body <body_model> --head <head_model> `
  --out context/<project>/pictures/before/closeups

python tools/character_remaster/pictures.py --set classic `
  --stage <module> --at "<x>,<y>,<z>,<facing>" `
  --body <body_model> --head <head_model> `
  --out context/<project>/pictures/before/classic

python tools/character_remaster/pictures.py --set motion `
  --stage <module> --at "<x>,<y>,<z>,<facing>" `
  --body <body_model> --head <head_model> `
  --poses context/<project>/work/motion_scan.json `
  --out context/<project>/pictures/before/motion
```

For Bastila, `--stage` is `manm26ab` (the evenly lit hall of Ahto West on Manaan), `--at` is `-87.82,28.05,56.38,0.0`, `--body` is `p_bastilabb`, and `--head` is `p_bastilah`.
Her supermodel chain is `s_female03`, `s_female02`, `s_female01`, `s_male02`, and `s_male01`.
`pictures.py` places cameras from four character heights measured from the rest pose.
For Bastila, those heights are 1.30 m for chest, 0.88 m for body aim, 1.58 m for eyes, and 1.50 m for head aim.
For a character of noticeably different height, adjust those four constants in `pictures.py`.

**Outputs.**
- `context/<project>/work/motion_scan.json` lists 11 KOTOR poses (walk, run, kneel or sit, Force power, death, dialogue, plus the 5 largest single-joint and total bends with no repeated clip) and bounding boxes for camera fitting.
- Four folders in `context/<project>/pictures/before/` (`turntable`, `closeups`, `classic`, `motion`) each hold 1920 by 1080 PNGs, kjk's log, and `manifest.json`.
- Each manifest records the git commit, exact command, environment variables, camera coordinates, clip, and clip time.
- `turntable`, `closeups`, and `classic` each produce 8 pictures, 45 degrees apart.
- `motion` produces 24 pictures, showing front-left (45 degrees) and back-right (225 degrees) views of the 11 KOTOR poses in `kjk view` plus a 12th Jedi Academy lightsaber swing at simulation tick 820 in `kjk play`.

**Checks and pass levels.**
- `pictures.py` must exit with code 0 and report every expected PNG present.
- Every Enhanced-lighting manifest must record `"KJK_PBR": "1"`.
- No picture may clip into level geometry or hide the character in shadow.

**Lessons from Bastila.**
- Passing `--lighting enhanced` does not turn PBR on if the local machine's settings file has PBR turned off.
  Bastila's first before pictures were taken with PBR off, so the turntable, close-up, and motion sets were shot again once step 0.5 found the issue (`pictures/before-pbr-off/` keeps the first run).
  `pictures.py` now sets `KJK_PBR=1` on every run and records it in each manifest.
- Do not pass `--walk` to `kjk play` when using `--at`, because walk mode runs no scripts and skips the `--at` jump.
- Because `kjk play` has no console verb to play an arbitrary KOTOR clip, `pictures.py --set motion` shoots the 11 KOTOR clips in `kjk view` (body alone) and shoots only the Jedi Academy swing in `kjk play`.

### Step 0.5 normal map and tangent test

**Purpose.**
This step tests whether kjk's per-pixel screen-space tangents agree with Blender's MikkTSpace baked normal maps on a skinned character, and decides whether Track A needs engine task E1.

**Inputs.**
- The original body model `<body_model>.mdl` and `.mdx`.
- A sunlit game area with hard directional light so surface bumps show clearly.
  For Bastila, that area is `korr_m33ab` (Valley of the Dark Lords on Korriban) at `10.38,3.21,63.72,0.0`.
- A temporary mod folder `context/<project>/work/mods/tangent/override/` and a profile `context/<project>/work/profiles/tangent.toml` mounting it.

**Commands.**
Bake the test normal map on the original UV layout and on an even layout, measure the angular error analytically, render in kjk, and pack an Astra review zip.

```powershell
python tools/character_remaster/run_blender.py tangent_test.py `
  --addons context/<project>/vendor/blender_scripts -- `
  --body context/<project>/original/<body_model>.mdl `
  --texture <body_texture> `
  --out context/<project>/work/tangent --size 1024 --dots 16 --height 0.02

python tools/character_remaster/run_blender.py tangent_compare.py `
  --addons context/<project>/vendor/blender_scripts -- `
  --body context/<project>/original/<body_model>.mdl `
  --texture <body_texture> `
  --map context/<project>/work/tangent/<body_texture>_n.tga `
  --out context/<project>/work/tangent

python tools/character_remaster/run_blender.py tangent_test.py `
  --addons context/<project>/vendor/blender_scripts -- `
  --body context/<project>/original/<body_model>.mdl `
  --texture <body_texture> `
  --out context/<project>/work/tangent-flat --size 1024 --dots 16 --height 0.02 --unwrap

python tools/character_remaster/pictures.py --set torso `
  --stage <sunlit_module> --at "<x>,<y>,<z>,<facing>" `
  --body <body_model> --head <head_model> `
  --profile context/<project>/work/profiles/tangent.toml `
  --out context/<project>/pictures/tangent-test/pbr-torso

python tools/character_remaster/astra_pack.py `
  context/<project>/astra/0.5-tangent-review `
  --out context/<project>/astra/zips
```

Copy `context/<project>/work/tangent/<body_texture>_n.tga` into `context/<project>/work/mods/tangent/override/` before running `pictures.py`.
Also take a matching `--set torso` run without `--profile` so Astra can compare the mapped and unmapped renders.

**Outputs.**
- `work/tangent/` and `work/tangent-flat/` each hold `<body_texture>_n.tga` (1024 by 1024, red +U, green +V), `tangent-error.png`, and `tangent_compare.json`.
- `context/<project>/pictures/tangent-test/` holds `pbr-turntable/`, `pbr-torso/`, and `pbr-torso-without/`.
- `context/<project>/astra/0.5-tangent-review/returned/review.md` holds Astra's review, and `context/<project>/reviews/0.5-tangent-test.md` holds the full report.

**Checks and pass levels.**
- Analytical error across tilted points (tilted more than 5 degrees) must stay small on an even UV layout, with negligible inverted bumps.
- In kjk renders, bumps must read as raised domes on both normal and mirrored islands with no bright seam lines along UV borders.
- On Bastila's skewed 2003 layout, mean error was 7.3 degrees across 29,508 points, with 51 inverted points (under 0.2%).
  On an even layout of the same mesh, mean error dropped to 2.0 degrees across 26,965 points, with 15 inverted points.
  Meshes with nearly flat islands differed by less than 0.1 degrees on average.
  Astra confirmed no dents and no new seams in the renders, so engine task E1 is not needed for Track A as long as step A4 uses an even layout with no mirrored islands.

**Lessons from Bastila.**
- Do not bake the test map by subdividing a copy of the low-poly model and displacing its vertices.
  Subdividing a low-poly mesh keeps its flat facets, so the bake fills with facet creases instead of bumps.
  Put the bump grid into a ShaderNodeBump on each original mesh and bake the shading normal directly.
- Blender's default OpenGL normal layout (red +U, green +V) matches kjk directly because KOTOR TPC and TGA rows are stored bottom-up.
- Check `KJK_PBR=1` immediately if a normal map appears invisible in kjk.
- The split highlight Astra noticed at Bastila's right elbow came from narrow stretched triangles in the 2003 UV layout, not from kjk's tangent math (mean tangent error was 2.7 degrees at the elbow compared with 3.4 degrees across the arm).

### Step 0.6 Astra check

**Purpose.**
This step verifies before phase 1 that GPT Astra 6.3 can paint over a pose guide with a transparent background and accurate outline, and can write an accurate visual defect review from kjk renders.

**Inputs.**
- One front pose guide (`guides/body-000.png` from step 1.1, copied as `send/guide-front.png`).
- Two kjk before pictures (for Bastila, one crouched motion pose as `send/picture-1.png` and one head close-up as `send/picture-2.png`).
- `context/<project>/astra/0.6-check/brief.md`, with owner notes above a `---` line and the Astra prompt below it.

**Commands.**
Pack the task zip for the owner, wait for the owner to save Astra's outputs into `returned/`, and check the returned PNG with Python in isolated mode.

```powershell
python tools/character_remaster/astra_pack.py `
  context/<project>/astra/0.6-check `
  --out context/<project>/astra/zips

python -I tools/character_remaster/outline_check.py `
  context/<project>/astra/0.6-check/returned/painted-front.png `
  context/<project>/guides/body-000-mask.png `
  --json context/<project>/astra/0.6-check/returned/outline-check.json
```

**Outputs.**
- `context/<project>/astra/zips/astra-0.6-check.zip` is handed to the owner.
- `context/<project>/astra/0.6-check/returned/` holds `painted-front.png`, `painted-front-2048.png` (the scaled copy), `painted-front-outline.png` (the diff image), `outline-check.json`, and `review.md`.
- `context/<project>/reviews/0.6-astra-check.md` holds the written report.

**Checks and pass levels.**
- The returned painting must be a square PNG with an alpha channel, all four corners transparent (alpha below 128), and an outline overlap of at least 95% against `body-000-mask.png`.
- The written review must answer every question within the requested word count (100 to 200 words per picture) and locate real defects accurately.
- On Bastila, Astra returned a 2000 by 2000 PNG with an 86.2% fully transparent background.
  After scaling to 2048 by 2048, the outline overlapped the guide by 99.9%, with only 0.13% holes inside the silhouette.
  Both written reviews were 153 words long and placed every named defect correctly.

**Lessons from Bastila.**
- Astra produces square images of 2000 by 2000 pixels rather than 2048 by 2048 pixels.
  `outline_check.py` adapts by scaling any square PNG with Lanczos resampling to the guide's 2048 by 2048 size and saving `<name>-2048.png` for downstream steps.
- Ask Astra for 2000 by 2000 square PNGs in the briefs of steps 1.3 and 1.4.
- **Milestone M0** completes when steps 0.2 through 0.6 pass.

### Step 1.1 pose guides

**Purpose.**
This step renders bind-pose reference views, silhouette masks, and camera JSON files of the original character so Astra's paintings stay locked to the exact skeleton proportions.

**Inputs.**
- Original body model `<body_model>.mdl` and `.mdx`, original head model `<head_model>.mdl` and `.mdx`, and their decoded textures in `context/<project>/original/`.

**Commands.**
Run `pose_guides.py` headless through `run_blender.py`.

```powershell
python tools/character_remaster/run_blender.py pose_guides.py `
  --addons context/<project>/vendor/blender_scripts -- `
  --body context/<project>/original/<body_model>.mdl `
  --head context/<project>/original/<head_model>.mdl `
  --out context/<project>/guides --size 2048 --fov 20
```

For Bastila, `--body` is `context/bastila-next-gen/original/p_bastilabb.mdl` and `--head` is `context/bastila-next-gen/original/p_bastilah.mdl`.

**Outputs.**
- `context/<project>/guides/` holds four body views (head attached at `headhook`) at 0, 90, 180, and 270 degrees, named `body-000.png`, `body-090.png`, `body-180.png`, and `body-270.png`, with matching `-mask.png` and `.json` files.
- The same folder holds three head-alone views at 0, 45, and 90 degrees (front, three-quarter left, left side), named `head-000.png`, `head-045.png`, and `head-090.png`, with matching `-mask.png` and `.json` files.
- Each camera JSON records the Blender and OpenCV `camera_to_world` matrices, intrinsics, target, distance, `fov_deg` (20.0), and the model's `box_low` and `box_high` in metres.
  For Bastila, `body-000.json` records `box_low` `[-0.52646, -0.14256, -0.00213]`, `box_high` `[0.52645, 0.13658, 1.73898]`, camera target height 0.86842 m, and camera distance 5.8768 m.

**Checks and pass levels.**
- All 7 guides must be 2048 by 2048 RGBA PNGs with flat lighting, transparent backgrounds, and clean binary silhouette masks.
- The character must face +Y with +Z up, and 90 degrees must look at the character's own left side.
- Outer faces of double-layered garments must display their outer texture rather than dark inner linings.

**Lessons from Bastila.**
- Place the level camera (elevation 0 degrees) at the vertical midpoint of the bounding box rather than at real eye height.
  A level camera at real eye height cannot fit the whole body inside a 20 degree field of view.
- Enable backface culling (`shading.show_backface_culling = True`) in Blender's Workbench renderer.
  Bastila's hanging flaps have two coincident layers, an outer red-brown layer and a near-black inner lining, and without backface culling the lining bled through the outer side.

### Step 1.2 design list

**Purpose.**
This step builds an owner-approved written inventory of every part of the character's outfit, hair, colours, materials, left-right asymmetry, and ambiguous details before painting begins.

**Inputs.**
- The four body guides, the three head guides, and PNG copies of the original body and head textures (`texture-body.png`, `texture-head.png`), placed in `context/<project>/astra/1.2-design-list/send/`.
- `context/<project>/astra/1.2-design-list/brief.md`, requesting one table for the body and one for the head (Part, Where it sits, Colour with hex sampled from the texture, Material, Details, Seen in), explicit left-versus-right notes in the character's own frame, a hair breakdown, and an Open questions list.

**Commands.**
Pack the zip for the owner with `astra_pack.py`.

```powershell
python tools/character_remaster/astra_pack.py `
  context/<project>/astra/1.2-design-list `
  --out context/<project>/astra/zips
```

No standalone repository script checks hex samples yet.
Once `returned/design-list.md` arrives, verify every hex sample against the source textures and a UV usage mask.
For Bastila, two short helper scripts in `context/bastila-next-gen/work/design-list-check/` (`uv_probe.py` and `sole_probe.py`) checked pixel colours and UV coverage.

**Outputs.**
- `context/<project>/astra/1.2-design-list/returned/design-list.md` preserves Astra's answer unchanged.
- `context/<project>/astra/1.2-design-list/returned/design-list-corrected.md` applies factual UV and model corrections.
- `context/<project>/astra/1.2-design-list/returned/design-list-approved.md` records the owner's answers to all open questions.
- `context/<project>/reviews/1.2-design-list.md` holds the check report.

**Checks and pass levels.**
- Every sampled hex colour must match the exact pixel in the source texture and sit on a texel used by a drawn mesh.
- Left and right descriptions must match the character's own frame for every asymmetric part.
- Open questions answered by the 3D model itself (such as boot soles or separate teeth and tongue meshes) must be resolved from the model before asking the owner.
- On Bastila, Astra returned 54 body rows, 29 head rows, 66 hex samples, and 26 open questions.
  All 66 hex codes matched their pixels exactly, 61 lay on used texels, and 2 samples were moved onto used texels in the corrected copy.
  The owner resolved the two sculpt-affecting questions (the orange top and trousers are one suit, and all four flap linings are dark leather) and accepted Astra's preferred answers on the other 24 questions.

**Lessons from Bastila.**
- Original game textures contain dark unused gutters between UV islands.
  Always check sampled pixels against a UV coverage mask so hex codes come from real mesh texels.
- Explain double-layered flaps and left-versus-right orientation clearly in the brief so Astra does not mistake an inner lining seen from behind for a different colour of garment.

### Step 1.3 reference sheet

**Purpose.**
This step paints four consistent, flat-lit, realistic next-gen views (front, left, back, right) directly over the body pose guides while following the approved design list.

**Inputs.**
- The four body guides, `texture-body.png`, and `design-list-approved.md` in `context/<project>/astra/1.3-sheet/send/`.
- `context/<project>/astra/1.3-sheet/brief.md`, specifying 2000 by 2000 RGBA PNGs, fully transparent backgrounds, flat lighting with no cast shadows or painted highlights, exact pose lock, and painting the front view first so it can be attached as reference for the other three views.

**Commands.**
Pack the zip for the owner, then run `outline_check.py` in isolated mode on the returned views.

```powershell
python tools/character_remaster/astra_pack.py `
  context/<project>/astra/1.3-sheet `
  --out context/<project>/astra/zips

python -I tools/character_remaster/outline_check.py `
  --json context/<project>/astra/1.3-sheet/returned/outline-check-all.json `
  --pairs `
  context/<project>/astra/1.3-sheet/returned/front.png:context/<project>/guides/body-000-mask.png `
  context/<project>/astra/1.3-sheet/returned/left.png:context/<project>/guides/body-090-mask.png `
  context/<project>/astra/1.3-sheet/returned/back.png:context/<project>/guides/body-180-mask.png `
  context/<project>/astra/1.3-sheet/returned/right.png:context/<project>/guides/body-270-mask.png
```

**Outputs.**
- `context/<project>/astra/1.3-sheet/returned/` holds `front.png`, `left.png`, `back.png`, and `right.png` (2000 by 2000), their scaled 2048 by 2048 copies (`*-2048.png`), `*-outline.png` diff maps, `outline-check-all.json`, and `notes.md`.
- Working drafts stay in `owner-work/`, and any unedited Astra image stays beside local repairs (for Bastila, `right-astra.png`).
- `context/<project>/reviews/1.3-sheet.md` holds the check report, and `reviews/1.3-sheet-four-views.png` shows the four views side by side.

**Checks and pass levels.**
- Every view must pass `outline_check.py` with at least 95% silhouette overlap and transparent corners.
- Visual review must confirm flat lighting, no cast shadows, and consistent placement of every asymmetric detail across all four views.
- On Bastila, outline overlap was 99.0% for front, 98.4% for left, 98.5% for back, and 97.2% for right after repair.

**Lessons from Bastila.**
- GPT Image outputs 1254 by 1254 pixels internally and can zoom in too far on the first try.
  Bastila's first front attempt overlapped the guide by 57.8%, rising to 93.1% after two edit rounds.
  Scaling to 2000 by 2000 and masking alpha strictly to the guide's silhouette brought the front view to 99.0% while leaving internal empty areas open.
- Check asymmetric side details by casting rays from the guide camera into the original 3D model, not just by eye.
  Astra painted Bastila's outer right-hip pouch behind her forearm, where the model has only side-flap leather, and painted the pouch in front of her forearm with pale bars instead of buckle frames.
  A targeted 7,753-pixel repair mirrored the clean left-side leather behind the forearm and corrected the buckle frames before step 1.4 and Meshy.
- Small differences in face and hair across the four body views do not block approval, because phase H replaces the head and hair completely.

### Step 1.4 material labels

**Purpose.**
This step creates flat colour-coded material masks for all four approved views so step 2.3 can split the 3D sculpt by material and step A4 can set per-material roughness and metalness.

**Inputs.**
- The four approved 2000 by 2000 views (`front.png`, `left.png`, `back.png`, `right.png`) and `design-list-approved.md` in `context/<project>/astra/1.4-labels/send/`.
- `context/<project>/astra/1.4-labels/brief.md`, specifying the fixed palette below plus `legend.md` for any extra materials.

| Material | Colour | Hex |
|---|---|---|
| Skin | red | `#FF0000` |
| Hair | brown | `#804000` |
| Soft cloth | blue | `#0000FF` |
| Quilted or padded cloth | cyan | `#00FFFF` |
| Leather | orange | `#FF8000` |
| Metal | grey | `#A0A0A0` |
| Extra material 1 | green | `#00FF00` |
| Extra material 2 | yellow | `#FFFF00` |
| Extra material 3 | purple | `#8000FF` |

**Commands.**
Pack the zip for the owner, then validate the returned label PNGs against the 2048-pixel copies of the paintings with `label_check.py` in isolated mode.

```powershell
python tools/character_remaster/astra_pack.py `
  context/<project>/astra/1.4-labels `
  --out context/<project>/astra/zips

python -I tools/character_remaster/label_check.py `
  --out context/<project>/astra/1.4-labels/returned/masks `
  --pairs `
  context/<project>/astra/1.4-labels/returned/labels-front.png:context/<project>/astra/1.3-sheet/returned/front-2048.png `
  context/<project>/astra/1.4-labels/returned/labels-left.png:context/<project>/astra/1.3-sheet/returned/left-2048.png `
  context/<project>/astra/1.4-labels/returned/labels-back.png:context/<project>/astra/1.3-sheet/returned/back-2048.png `
  context/<project>/astra/1.4-labels/returned/labels-right.png:context/<project>/astra/1.3-sheet/returned/right-2048.png
```

**Outputs.**
- `context/<project>/astra/1.4-labels/returned/` holds `labels-front.png`, `labels-left.png`, `labels-back.png`, `labels-right.png`, and `legend.md`.
- `returned/masks/` holds 2048 by 2048 binary masks (`<label>-<material>.png`) and `labels.json`.
- `context/<project>/reviews/1.4-labels.md` holds the check report.

**Checks and pass levels.**
- `label_check.py` requires at least 98% outline overlap against each painted view and at least 98% of visible pixels within RGB distance 40 of a palette colour.
- Cross-check each label image against its painting to confirm every part carries the same material in every view where it appears.
- On Bastila, outline overlap was 99.6% to 99.7% across all four views, 100.0% of visible pixels matched the palette, and `label_check.py` wrote 35 binary masks.
  Astra used green for rubber (boot soles and heel blocks), yellow for eye tissue, and purple for lip tissue.

**Lessons from Bastila.**
- `label_check.py` scales 2000 by 2000 label images to 2048 by 2048 using nearest-pixel sampling (`Image.NEAREST`) so borders between two materials never blend into invalid colours.
- **Milestone M1** completes when the owner approves the design list, the four-view reference sheet, and the material labels.

### Step 2.1 body sculpt runs

**Purpose.**
This step generates multiple candidate 3D sculpts from the four approved body views in Meshy so step 2.2 can compare candidates and pick the cleanest base geometry.

**Inputs.**
- The four approved 2000 by 2000 views (`front.png`, `left.png`, `back.png`, `right.png`), supplied strictly in that order with the front view first.
- The owner's paid Meshy plan, either through Meshy's web interface or through `meshy_run.py` with the owner's local API key file.

**Commands.**
Check credits and run Multi-Image to 3D jobs with `meshy_run.py`, or run the same settings in Meshy's web interface and extract each downloaded archive into its own new folder under `context/<project>/sculpt/returned/`.

```powershell
python tools/character_remaster/meshy_run.py balance --key-file <key_file>

python tools/character_remaster/meshy_run.py run `
  --key-file <key_file> --name <run_name> `
  --out context/<project>/sculpt/returned `
  --views `
  context/<project>/astra/1.3-sheet/returned/front.png `
  context/<project>/astra/1.3-sheet/returned/left.png `
  context/<project>/astra/1.3-sheet/returned/back.png `
  context/<project>/astra/1.3-sheet/returned/right.png `
  --model meshy-7.5 --geometry 4k
```

Every run keeps Image Enhancement off so Meshy does not redraw the approved pictures.
Every run leaves pose mode unset so the pose stays as drawn, leaves remeshing off, turns on 4K PBR texturing with `meshy-7`, and requests GLB, OBJ, and FBX formats.
For Bastila, four runs were generated at 35 credits each (140 credits in total).
Three runs used Meshy 7.5 at 4K (`body-75-1` with 2,289,788 faces, `body-75-2` with 2,230,012 faces, and `body-75-3` with 4,829,308 faces), and one comparison run used Meshy 7.1 at 2K (`body-71-1` with 498,932 faces).

**Outputs.**
- Each run gets its own folder `context/<project>/sculpt/returned/<run_name>/` holding `request.json` (without images), `task.json`, the GLB, OBJ, and FBX models, 4096 by 4096 colour and normal maps, 2048 by 2048 roughness and metalness maps, and Meshy preview pictures.
- `context/<project>/reviews/2.1-meshy-runs.md` records the settings, face counts, outline overlaps, and mesh checks.

**Checks and pass levels.**
- Inspect the first completed run before launching the rest to confirm asymmetric parts land on the right side (for Bastila, both pouches on her right hip).
- After welding vertices that share a position, every candidate mesh should be closed with 0 open edges and 0 non-manifold edges.
- Flat-lit renders should show no painted shadows under the arms, between the legs, or under the belt.

**Lessons from Bastila.**
- Meshy 7.5 Multi-Image to 3D supports 4K geometry directly (2.2 to 4.8 million faces), while Meshy 7.1 at 2K (0.50 million faces) smoothed away most folds and seams.
  Single-image 4K runs were therefore unnecessary once Meshy 7.5 4K multi-view succeeded.
- Meshy deletes API task results after 3 days, so `meshy_run.py` downloads every file as soon as a task finishes and offers a `fetch` subcommand if a download stops early.
- When downloading zip archives from Meshy's web interface, extract each archive into its own new folder and inspect it with `python -I`.

### Step 2.2 choice of sculpt

**Purpose.**
This step renders every candidate sculpt from the exact pose-guide cameras in flat colour and plain grey, measures silhouette overlap, and asks Astra to rank the candidates blind.

**Inputs.**
- Candidate GLB files in `context/<project>/sculpt/returned/<run_name>/`.
- Pose guide cameras and masks in `context/<project>/guides/`.
- The approved reference sheet and `design-list-approved.md`.

**Commands.**
Render flat-colour and clay views for each candidate, run `outline_check.py`, build one comparison sheet per candidate under blind letters (`result-A.png`, `result-B.png`, and so on), and pack the Astra zip.

```powershell
python tools/character_remaster/run_blender.py sculpt_views.py `
  --addons context/<project>/vendor/blender_scripts -- `
  --model context/<project>/sculpt/returned/<run_name>/model.glb `
  --guides context/<project>/guides `
  --out context/<project>/sculpt/views --name <run_name>

python tools/character_remaster/run_blender.py sculpt_views.py `
  --addons context/<project>/vendor/blender_scripts -- `
  --model context/<project>/sculpt/returned/<run_name>/model.glb `
  --guides context/<project>/guides `
  --out context/<project>/sculpt/views --name <run_name> --clay

python -I tools/character_remaster/outline_check.py `
  --json context/<project>/sculpt/views/<run_name>-outline.json `
  --pairs `
  context/<project>/sculpt/views/<run_name>-000.png:context/<project>/guides/body-000-mask.png `
  context/<project>/sculpt/views/<run_name>-090.png:context/<project>/guides/body-090-mask.png `
  context/<project>/sculpt/views/<run_name>-180.png:context/<project>/guides/body-180-mask.png `
  context/<project>/sculpt/views/<run_name>-270.png:context/<project>/guides/body-270-mask.png

python tools/character_remaster/astra_pack.py `
  context/<project>/astra/2.2-sculpt-choice `
  --out context/<project>/astra/zips
```

`sculpt_views.py` turns glTF models 180 degrees around Z so they face +Y (matching KOTOR space) and fits their bounding box height and centre to the guide camera JSON.

**Outputs.**
- `context/<project>/sculpt/views/` holds flat-colour renders (`<run_name>-<angle>.png`), silhouette masks, clay renders (`<run_name>-clay-<angle>.png`), `<run_name>-fit.json`, and `outline-all.json`.
- `context/<project>/astra/2.2-sculpt-choice/returned/review.md` holds Astra's blind ranking.
- `context/<project>/reviews/2.2-sculpt-choice.md` records the winning sculpt and assigns every defect Astra listed to a later step.

**Checks and pass levels.**
- Compare front, back, and side outline overlap percentages across all candidates, and check Astra's main visual claims with direct pixel measurements.
- On Bastila, `body-75-1` (blind letter A) won with 96.7% front, 96.6% back, 92.6% left, and 92.7% right overlap (average 94.7%).
  Pixel checks at rows 1450 and 1500 of the 2048-pixel front mask confirmed Astra's main reason for picking A over B (`body-75-2`) and C (`body-75-3`).
  The guide's right side flap measured 25 and 9 pixels wide, A measured 24 and 10 to 11 pixels, B was too narrow at 22 and 6 to 7 pixels, and C was too wide at 30 and 17 to 18 pixels.
  D (`body-71-1`) averaged 91.7% and lost major surface forms.

**Lessons from Bastila.**
- Present candidates to Astra under blind letters with both flat-colour and plain-grey clay views so texture polish cannot hide weak geometry and model names cannot bias the ranking.
- Side-view outline scores naturally run 3 to 4 percentage points lower than front and back scores whenever thin hanging flaps appear edge-on.
- Record a fix-tracking table in `2.2-sculpt-choice.md` so every defect Astra spots is assigned explicitly to step 2.3, A1, A3, or A4.

### Step 2.3 sculpt clean-up and repairs

**Purpose.**
This step fits the chosen sculpt onto the original KOTOR body surface, verifies every joint lies within 1 cm of the original skeleton, welds UV-split vertices into a closed mesh, transfers 2D material labels onto 3D faces, cuts off the head and hands, repairs merged hair-to-clothing joins and mislabelled hardware, and writes clean copies of Meshy's texture maps.

**Inputs.**
- Chosen sculpt GLB in `context/<project>/sculpt/returned/<run_name>/`.
- Original body model `<body_model>.mdl` and `.mdx`.
- Pose guide cameras in `context/<project>/guides/`.
- Per-material binary masks in `context/<project>/astra/1.4-labels/returned/masks/`.
- Any approved reference painting needed to repair blurred local texture areas (for Bastila, `context/bastila-next-gen/astra/1.3-sheet/returned/right.png`).

**Commands.**
Run alignment, part splitting (which calls `sculpt_collar.py` internally), and texture repair in order.

```powershell
python tools/character_remaster/run_blender.py sculpt_align.py `
  --addons context/<project>/vendor/blender_scripts -- `
  --model context/<project>/sculpt/returned/<run_name>/model.glb `
  --original context/<project>/original/<body_model>.mdl `
  --guides context/<project>/guides `
  --out context/<project>/sculpt/aligned --name <run_name>

python tools/character_remaster/run_blender.py sculpt_parts.py `
  --addons context/<project>/vendor/blender_scripts -- `
  --sculpt context/<project>/sculpt/aligned/<run_name>-aligned.blend `
  --original context/<project>/original/<body_model>.mdl `
  --guides context/<project>/guides `
  --masks context/<project>/astra/1.4-labels/returned/masks `
  --out context/<project>/sculpt/parts --name <run_name>

python tools/character_remaster/run_blender.py sculpt_texture.py `
  --addons context/<project>/vendor/blender_scripts -- `
  --parts context/<project>/sculpt/parts/<run_name>-parts.blend `
  --meshy context/<project>/sculpt/returned/<run_name> `
  --sheet context/<project>/astra/1.3-sheet/returned/right.png `
  --guides context/<project>/guides `
  --masks context/<project>/astra/1.4-labels/returned/masks `
  --out context/<project>/sculpt/texture --name <run_name>
```

While tuning collar cut rules on a new character, run `sculpt_collar.py` standalone for quick Workbench preview renders without overwriting the `.blend` file.

```powershell
python tools/character_remaster/run_blender.py sculpt_collar.py `
  --addons context/<project>/vendor/blender_scripts -- `
  --parts context/<project>/sculpt/parts/<run_name>-parts.blend `
  --out context/<project>/work/collar-check --name <run_name>
```

For Bastila, `<run_name>` is `body-75-1` and `<body_model>` is `p_bastilabb`.
Height cutoffs and region boxes in `sculpt_align.py`, `sculpt_parts.py`, `sculpt_collar.py`, and `sculpt_texture.py` are tuned to Bastila's proportions (for example `NECK_CUT = 1.44 m`, collar top `1.514 m`, skin cutoff `1.30 m`, neck axis band `1.44 m` to `1.50 m`, and the right-hip pouch pixel box).
Check and adjust those constants for any other character.

**Outputs.**
- `context/<project>/sculpt/aligned/` holds `<run_name>-aligned.blend` and `<run_name>-align.json`.
- `context/<project>/sculpt/parts/` holds `<run_name>-parts.blend`, `<run_name>-parts.json`, and label verification renders.
  The `.blend` file holds one mesh object per kept material plus the whole welded mesh carrying `label`, `cut`, and `patch` face attributes.
- `context/<project>/sculpt/texture/` holds `texture_0_clean.png`, `texture_0_normal_clean.png`, `texture_0_roughness_clean.png`, `texture_0_metallic_clean.png`, `<run_name>-patch-check.png`, and `<run_name>-pouch-check.png`.
  Meshy's original textures in `sculpt/returned/` are never modified.
- `context/<project>/reviews/2.3-clean-up.md` holds the full report.

**Checks and pass levels.**
- **Joint alignment.** `sculpt_align.py` refines the fit with 60 rounds of iterative closest point search (excluding the head) and measures median surface distance across 400,000 points in 4 cm rings around 8 joint groups.
  Every joint must stay under 1.0 cm median distance.
  On Bastila, every joint passed, with an overall surface median of 3.4 mm and 90% of the surface within 9.1 mm.

| Joint | Bastila median distance | Bastila signed median | Result |
|---|---:|---:|---|
| Pelvis | 0.81 cm | -0.81 cm | Pass |
| Chest | 0.54 cm | -0.54 cm | Pass |
| Shoulders | 0.19 cm | 0.03 cm | Pass |
| Elbows | 0.28 cm | 0.00 cm | Pass |
| Wrists | 0.19 cm | -0.14 cm | Pass |
| Hips | 0.30 cm | 0.08 cm | Pass |
| Knees | 0.34 cm | -0.02 cm | Pass |
| Ankles | 0.34 cm | -0.28 cm | Pass |

- **Closed mesh.** After welding UV-split vertices, the mesh must have 0 open edges and 0 non-manifold edges (Bastila had 1,144,800 welded vertices).
- **Label agreement.** Label-coloured renders from the 4 guide cameras are compared pixel by pixel with Astra's masks.
  On Bastila, agreement was 98.9% (front), 97.3% (left), 99.2% (back), and 97.1% (right).
- **Clean cuts and filled slits.** After `sculpt_collar.py` removes tail remnants, loose neck pieces, and collar-rim shards and fills the slits with constrained Delaunay patches smoothed 1,500 times plus 10 Taubin rim passes, zero open edges remain at the slits and the post-cut tidy reports 0 slivers and 0 holes.

**Lessons from Bastila.**
- **Do not use a voxel remesh.** The original plan asked for Blender's voxel remesh in step 2.3, but it was dropped for three reasons.
  First, after welding vertices that share a position, Meshy's mesh already had 0 open edges and 0 holes, which is what the remesh was meant to fix.
  Second, thin cloth flaps are closed shells about 0.5 mm thick, and 18% of a 60,000-face sample was under 3 mm thick.
  Preserving 0.5 mm shells requires 0.25 mm voxels, which would produce about 40 million faces, while any practical voxel size destroys the flaps.
  Third, a voxel remesh destroys Meshy's texture coordinates, without which step A4 cannot bake the colour map from the sculpt.
- **Image-to-3D merges long hair with the clothes behind it.** Meshy fused Bastila's two hair tails into the leather yoke behind her collar.
  Cutting by height and 2D hair masks removed only the outer faces of the tails, leaving dark open undersides and two narrow slits through the yoke.
  Always inspect close-up renders behind the neck and shoulders after cutting the head.
  `sculpt_collar.py` fixes this by growing hair cuts across inward-facing tail remnants, stripping loose pieces under 3,000 faces, and smoothing jagged collar-rim shards by eroding and regrowing 7 face rings inside a 16-ring rim band.
  It then widens each slit rim by 2 face rings (about 3 mm), fills each loop with constrained Delaunay triangulation at 1.2 mm spacing, smooths the patch to match the yoke curve, and maps the patch into unused head or hand UV space at 2 texels per millimetre.
  `sculpt_texture.py` then clone-fills each patch and a 3 mm border around it with Criminisi's method (9 by 9 pixel squares) so leather stitch rows continue cleanly across the patch.
- **2D material labels scatter small wrong regions onto 3D surfaces.** When small hardware such as pouch buckle frames is sharp in the 2D painting but blurred in the 3D sculpt, projecting the 2D metal mask onto the 3D mesh scatters isolated metal faces across leather.
  Those stray metal faces render as black and white smudges.
  Similarly, gaps between sculpted fingers expose a cloth flap behind the hand to a side-view skin mask.
  Restrict skin, hair, eye, and lip votes to valid height or hand zones, merge stray patches smaller than 40 vertices (8 for metal), override scattered hardware faces back to their base material when step A1.3 will model that hardware separately, and project the clean approved painting onto smudged local areas with median colour matching and edge fading (`sculpt_texture.py`).

### Step 2.4 fine detail and milestone M2 renders

**Purpose.**
This step applies tiling CC0 micro-detail (cloth weave, leather grain, rubber texture, light metal scratches) to each split material part and renders high-sample GPU turntables and close-ups for the owner's milestone M2 approval.

**Inputs.**
- Split sculpt `context/<project>/sculpt/parts/<run_name>-parts.blend`.
- Clean texture maps `texture_0_clean.png` and `texture_0_normal_clean.png` from step 2.3.
- 2K PNG CC0 material sets from ambientCG extracted into `context/<project>/vendor/downloads/ambientcg/<AssetName>/`, one folder per archive, with `.blend` files never extracted and each archive's URL, SHA-256 hash, and CC0 1.0 licence logged in `sources.json`.

Bastila used these five ambientCG sets.

| Part | ambientCG material | Tile size | Relief height | Base roughness | Metalness |
|---|---|---:|---:|---:|---:|
| Soft cloth | Fabric035 | 10 cm | 0.30 mm | 0.85 | 0.0 |
| Padded cloth | Fabric041 | 10 cm | 0.30 mm | 0.80 | 0.0 |
| Leather | Leather037 | 8 cm | 0.25 mm | 0.50 | 0.0 |
| Rubber | Rubber004 | 10 cm | 0.30 mm | 0.90 | 0.0 |
| Metal | Metal038 | 10 cm | 0.05 mm | 0.35 | 1.0 |

**Commands.**
Run `sculpt_detail.py` headless on the NVIDIA GPU through `run_blender.py`.

```powershell
python tools/character_remaster/run_blender.py sculpt_detail.py `
  --addons context/<project>/vendor/blender_scripts -- `
  --parts context/<project>/sculpt/parts/<run_name>-parts.blend `
  --textures context/<project>/vendor/downloads/ambientcg `
  --out context/<project>/sculpt/detail --name <run_name> `
  --colour context/<project>/sculpt/texture/texture_0_clean.png `
  --normal context/<project>/sculpt/texture/texture_0_normal_clean.png `
  --samples 128
```

Pass `--views <name ...>` (such as `--views pouch collar-back`) to re-render only specific close-up views after a targeted repair.

**Outputs.**
- `context/<project>/sculpt/detail/<run_name>-detail.blend` holds the shaded parts.
- `context/<project>/sculpt/detail/` holds 8 colour turntable renders and 8 clay turntable renders at 1200 by 1800 pixels, 45 degrees apart, from chest height 1.25 m at 6.5 m distance with an 85 mm lens, rendered in Cycles GPU at 128 samples with denoising and a key, fill, and rim light rig turning with the camera.
- The same folder holds 1200 by 1200 close-up colour and clay renders of the chest, right-hip pouch (front and side), boots, and back of the collar (135, 180, and 225 degrees).
- `context/<project>/reviews/` holds the summary contact sheets (`2.4-turntable-colour.png`, `2.4-turntable-clay.png`, `2.4-close-views.png`, `2.4-collar-back.png`, `2.4-repair-before-after.png`) and the written report `2.4-fine-detail.md`.

**Checks and pass levels.**
- Close-up renders must show crisp cloth weave, leather grain, tooled lines, and clean collar and pouch repairs with no dark tears or smudges.
- **Milestone M2** completes when the owner approves the sculpt from the turntable and close-up renders.

**Lessons from Bastila.**
- Apply fine surface detail as shading-only box-projected bump maps on top of Meshy's normal map, not as geometric vertex displacement.
  The sculpt's edges average about 1.4 mm long, which is coarser than fabric weave and leather grain.
  Moving vertices samples the pattern too coarsely and turns it into noise, whereas Cycles reads the bump shading normal cleanly during the step A4 normal map bake.
- Project tiling height maps from 6 sides (Blender box projection) so Meshy's UV island seams never appear in the weave or grain.
- Always include close-up renders of hair-to-collar joins and small hardware pouches in the M2 pack.
  On Bastila, those close-ups caught both the hair-tail collar tears and the right-hip pouch smudges before Track A started.

## 5. Track A and phase H

This section describes Track A (steps A1 to A8) and phase H (steps H1 to H5).
Steps A1, A2, A4, A5 and A7 are done for Bastila, and each one records what was done and what was learned.
The steps marked "not yet done" still describe the planned method.

### Step A1 game mesh

**Purpose.**
This step builds the game mesh, which is the mesh that kjk draws.
It keeps the original model's skeleton, mesh names, joint edge loops and bone links, and it takes its shape from the sculpt.

**Inputs.**
- The original body model, `context/<project>/original/<body_model>.mdl` with its MDX file.
- The split sculpt from step 2.3, `context/<project>/sculpt/parts/<run_name>-parts.blend`.

**Commands.**
Run `game_mesh.py` through `run_blender.py`.
Every path must be absolute, because Blender's library loader does not find a relative path.

```powershell
cd tools/character_remaster
python run_blender.py game_mesh.py --log <abs>/track-a/mesh/game-mesh-run.log -- `
  --original <abs>/original/<body_model>.mdl `
  --sculpt <abs>/sculpt/parts/<run_name>-parts.blend `
  --out <abs>/track-a/mesh --name <run_name> --texture <body_texture>
```

**Method.**
The script handles two kinds of mesh in two different ways.

The torso and the arms are wrapped onto the sculpt.
1. Each mesh is subdivided twice. The subdivision keeps the original edge loops at the joints, the texture coordinates and the bone links.
2. Each vertex is cast along its normal, in both directions, onto the sculpt. The hit nearest to the vertex wins. Where a vertex and its neighbours disagree about which layer of the sculpt they land on, the vertex takes the median choice of its neighbours.
3. The hands keep their original shape. A vertex with at least 80% of its weight on the hand and finger bones stays where it is. A vertex with 30% or less moves fully onto the sculpt. A vertex between the two moves part of the way.
4. Where two neighbouring vertices land more than 4 mm apart along their normals, the sculpt has an overhang, such as the lower edge of a hip panel. The vertices within one ring of such a step are raised toward the average of their neighbours, over 4 rounds, and then stay fixed. Without this, the edge loops cross the overhang at an angle and the step looks torn.
5. All other vertices are evened out over 4 rounds, and each vertex keeps its 4 strongest bone links.

The skirt flaps and other thin pieces are rebuilt from the sculpt.
The original flaps do not have the sculpt's shape, so wrapping them tears them.
1. The script finds the thin sheets of the sculpt. A face counts as thin when a ray from it, against its normal, hits a face that points the other way within 6 mm.
2. Each sheet of at least 100 cm² goes to the original flap nearest to it. On Bastila, 6 sheets were found. The back panels went to `backflaps`.
3. Each flap is sampled again on an 8 mm grid along its average outward direction. The outer layer comes from rays cast from outside the sheet. The lining comes from rays cast inward from each outer vertex. A lining vertex lands on the sheet's inner side when the ray finds it, and otherwise sits 0.6 mm behind the outer vertex.
4. The lining vertices on the flap's edge are moved onto the outer vertices there, so the two layers meet at the edge. kjk's strand solver joins vertices that lie at one place, so the whole flap becomes one piece and swings as one strand.
5. The flap's bone links or sway weights are copied from the original flap, from the nearest original face. The sway weights are blended as freedom, as explained below.
6. Each flap's texture coordinates are set, for now, to the place in the original texture that each vertex had. The outer layer reads them from the original faces that point outward, and the lining from the faces that point inward, because the original flap's two sides lie on top of each other. Step A4 reads these coordinates and then lays the flap out again.

**How the game reads sway weights.**
A dangly vertex's sway weight w lets the vertex sway 1 − w of the way, and a weight of exactly 0 holds it still.
A weight just above 0 therefore makes the vertex almost fully free.
A plain blend between a held vertex (weight 0) and a free one (weight 0.8, say) gives weights just above 0, so a band of almost fully free vertices appears below the held part.
The first export of Bastila had such a band on every flap, with between 180 and 300 vertices per flap that could sway 50% to 100% of the way.
The original flaps let their vertices sway at most 30% to 40% of the way.
In motion, the flaps bent sharply at that band, and their stripes jumped sideways.
The script therefore blends the freedom, 1 − w, and turns it back into a weight. A blended freedom of 0 stays a weight of 0.

The body is wrapped onto the sculpt without the flap sheets.
Otherwise the hips land on the outside of the flaps instead of on the trousers.

**Outputs.**
- `track-a/mesh/<run_name>-game-mesh.blend` holds the game mesh, and copies of the hand faces in the collection "bake-sources".
- `track-a/mesh/<run_name>-game-mesh.json` records the counts and the distances below.
- `track-a/mesh/<run_name>-flap-faces.npz` records which sculpt faces belong to each flap, for the bake of step A4.
- Four Workbench renders from the front, left, back and right, with the wire frame drawn over them.

**Checks and pass levels.**
- The target is 40,000 to 60,000 triangles. Bastila's game mesh has 51,120 triangles.
  The torso has 23,904. Each arm has 7,848. The four skirt flaps have 2,256 to 2,738 each, and `backflaps` has 1,806.
- The script measures how far the sculpt's surface is from the game mesh, at 300,000 random points.
  On Bastila, the median distance is 0.36 mm, 90% of the points are within 2.98 mm, and 0.51% of the sculpt's area is more than 1 cm away.
- The renders must show no tears and no folded edge loops. The flaps must be clean sheets.
- `mdl_check.py replacement` checks the exported model in step A7.

**Lessons from Bastila.**
- Blender 5 keeps the names of vertex groups on the mesh. A new mesh given to an object has no groups, so the script must create them again before it writes weights.
- KotorBlender reads the sway weight of every vertex of a dangly mesh. Its "constraints" group must hold every vertex, also the ones at 0, or the export stops with "Vertex not in group".
- QuadriFlow refused most flap sheets, because they were not manifold, and Blender's Decimate left ragged edges. The grid sampling of step 3 above gives clean sheets every time.
- Never blend dangly sway weights directly. Blend the freedom that the game reads from them, as described above. After the fix, the freest vertex of Bastila's flaps sways 26% to 37% of the way, against 30% to 40% in the originals.
- Join a flap's two layers at its edge. With the layers 0.6 mm apart everywhere, kjk made two strands per flap, one for each layer. In motion the two strands drifted apart, and the outer face showed through the lining.
- Small raised parts, such as the buckle frames of the pouches, stand about 2 mm high on the sculpt. They come through the normal map and the `_rm` map of step A4. Bastila needed no separate small meshes, which the plan had foreseen as step A1.3.

### Step A2 fixed bones and hooks

**Done for Bastila** as part of steps A1 and A7.
No bone moves and no skin bind pose changes on Track A.
The scripts only replace the mesh data of the drawn meshes, so every node, bone, hook and bone shape mesh (texture `null`) stays as KotorBlender imported it.
`mdl_check.py replacement` compares every bone's rest position (to 0.01 mm), rest rotation (to 0.01 degrees) and skin bind pose with the original, and it fails on any difference.
Both of Bastila's body models pass.

### Step A3 bone links

**Partly done for Bastila.**
The torso and the arms keep the original bone links, which the subdivision carries to every new vertex.
The rebuilt flaps take their links from the nearest face of the original flap.
Each vertex keeps its 4 strongest links, and they add up to 1.
The check of the joints in the motion pictures is still to be done.

The planned method for meshes whose shape differs a lot from the original, such as a thicker robe, is the Robust Weight Transfer add-on.
That add-on needs `scipy`, `libigl 2.5.1` and `robust-laplacian` inside Blender's Python.
Bastila did not need it.

### Step A4 textures and bake

**Purpose.**
This step lays out one texture sheet for all body meshes and bakes the colour, the normal map, the roughness, the metalness and the ambient occlusion from the sculpt onto it.

**Commands.**

```powershell
python run_blender.py game_bake.py --log <abs>/track-a/bake/bake-run.log -- `
  --game <abs>/track-a/mesh/<run_name>-game-mesh.blend `
  --flaps <abs>/track-a/mesh/<run_name>-flap-faces.npz `
  --detail <abs>/sculpt/detail/<run_name>-detail.blend `
  --original-texture <abs>/original/<body_texture>.tga `
  --out <abs>/track-a/bake --name <run_name> --size 4096 --samples 16 --ao-samples 64
```

A trial at `--size 1024 --samples 4` takes about 3 minutes and shows the layout and the maps.
The full bake at 4096 by 4096 pixels took about 10 minutes on an RTX 4070 Ti SUPER.

**Method.**
1. The torso and the arms get seams at every border of the original texture islands. The flaps get no seams, because each flap layer is one smooth sheet.
2. Blender unwraps every mesh again, gives all islands the same number of pixels per centimetre, and shrinks the flap linings to half of that. It then packs the islands onto the sheet.
3. Each flap bakes only from its own sculpt faces. The torso and the arms bake from the rest of the sculpt. Without this split, a leg would pick up the flap that hangs in front of it.
4. The sculpt has no hands. Each arm also bakes from a copy of its own hand faces, made before the new layout, which still shows the original texture. The copy lies exactly on the game mesh, so the old hand texture comes through without stretching and the hand's normal map stays flat.
5. Cycles bakes on the GPU from the selected sources to the active game mesh, with a cage of 2 cm and a reach of 4 cm. Each mesh bakes with no margin, so it never paints over a mesh baked before it. At the end, every map grows outward by 16 pixels.
6. The ambient occlusion is baked on the game mesh alone. The dangly flaps swing, so they are hidden while the torso and the arms bake. Each flap bakes with everything in place.
7. Two guide maps are drawn without Cycles, for the paint step A4b. `<body_texture>_orig.png` is the original texture laid onto the new sheet. Each texel takes the colour that its place on the body had in the original texture. `<body_texture>_ids.png` holds, for each texel, its texture island's number (red + 256 × blue) and flags in green. The flags are 1 for a flap lining, 2 for a boot sole, 4 for a flap and 8 for a hand. A sole face points down and lies less than 5 cm above the floor.
8. A surface map, `<body_texture>_surface.npz`, is drawn the same way. For each texel it holds the texel's position on the body in the bind pose, the share of its skin weight that belongs to the upper-arm bones, and the number of its mesh, with 255 for a texel that no mesh covers. It also holds the list of mesh names. Its rows run from the top of the sheet down, as in a PNG. Drawing it takes about 7 seconds.

**Outputs.**
- `<body_texture>.png` is the colour.
- `<body_texture>_n.png` is the tangent-space normal map, with red for +U and green for +V. This is Blender's default, and kjk reads it the same way.
- `<body_texture>_rm.png` holds the roughness in red, the metalness in green and the cavity in blue. Its alpha is 255 everywhere, because kjk treats an alpha under 255 as paint.
- `<body_texture>_orig.png`, `<body_texture>_ids.png` and `<body_texture>_surface.npz` are the guide maps. They are not shipped.
- `<run_name>-game-baked.blend` is the game mesh with the new texture coordinates. The export of step A7 reads it.

The paint step A4b then corrects the colours, and `tpc_write.py` turns its maps into TPC files.
The colour and the `_rm` map are written as DXT1, and the normal map as DXT5 with `--normal-map`.

**Checks and pass levels.**
- On Bastila, 59.3% of the sheet is baked. The body gets about 22.6 pixels per centimetre, and the flaps about 17.9.
- Look at each map at full size. The hands and the fingers must show the original hand texture with a flat normal map.

**Lessons from Bastila.**
- Clear the seams of rebuilt sheets before the unwrap. When the flaps kept the seams that every face border had made, each flap became thousands of one-face islands and only 36.5% of the sheet was used.
- An earlier version baked the hands from the original low-poly hand. Its facets showed up as rainbow stripes in the normal map, and the finger texture was smeared.
- Blender only works out an object's place in the world for objects in the scene. After objects are removed or loaded, call `view_layer.update()` before using them.
- Do not bake the shadow of a swinging flap into the body. The first bake did, and the flap's 8 mm grid printed dark squares on the legs and on the boot tops. Under Enhanced lighting the squares showed as black blocks below the boot rim, and they stayed in place when the flap swung away.

### Step A4b colours and linings

**Purpose.**
The bake copies the colours of the sculpt. The sculpt's cloth came out brighter, yellower and more even than the original texture, and its leather redder.
The design list takes its colours from the original texture, so this step brings the broad colours of the bake back to the original's and keeps the sculpt's fine detail.
It also paints the flap linings and the boot soles.

**Commands.**

```powershell
python game_paint.py --bake <abs>/track-a/bake --out <abs>/track-a/paint --texture <body_texture>
```

It takes about 4 minutes at 4096 by 4096 pixels. The TPC files of step A7 are then written from `track-a/paint/`.

**Method.**
1. The broad colours are matched to the original. The script blurs the baked colour and the original colour from `<body_texture>_orig.png`. The ratio of the two blurred colours, in linear light and for each of red, green and blue, gives a gain for each texel, held between 0.25 and 3. The baked colour is multiplied by the gain. A stripe or a stud keeps its contrast with the cloth around it, and the cloth takes the original's colour.
   - The blur is done on the body, not on the texture sheet. Each texel's position comes from the surface map of step A4.
   - The blur only mixes texels of a similar colour in the sculpt. Each texel gets two tone numbers from its baked colour, blurred over about 3 mm. The first is its brightness, and the second is how much redder than green it is, both on a log scale.
   - The colours are added into a grid with five axes. Three axes are the position, in cells of 1.5 cm. Two axes are the tone numbers, in steps of 0.6. The grid is blurred with three passes of a box 3 cells wide along every axis. The blurred colours are then read back at each texel's position and tone. On the body, the blur spreads about 2 cm to each side.
   - The torso and both arms share one grid. Each flap mesh, and the back panels, have a grid of their own.
2. The hems of the short over-sleeves are moved to the line between the torso mesh and the arm meshes, where the original has them. The script looks at every texel within 2.5 cm of that line. It calls a texel dark if its brightness, lightly blurred, is below 0.06 in linear light. Where the painted colour and the original colour disagree, the texel takes the colour of the nearby painted texels of the right kind, blurred over about 5 mm. Where none is near, it takes the original colour. The edge of each change is softened over about 2 pixels.
3. The flap linings become plain dark leather, `#130605`, as the design list asks. The sculpt has the outer design on both faces of some flaps, and the bake copied it onto the linings. The lining keeps a little of its baked grain as light and dark. Its normal map is made flat and its roughness is set to 0.6.
4. The boot soles take the original texture's colours, with the ochre rectangle under the heel. The sculpt's soles were plain black.
5. The cavity in the blue channel of the `_rm` map is softened. It is first raised to at least 0.5, and then only 60% of its darkening is kept, so no texel is darker than 0.7.
6. Every map grows outward again by 16 pixels from the covered texels.

**Outputs.**
`track-a/paint/` holds `<body_texture>.png`, `<body_texture>_n.png`, `<body_texture>_rm.png` and a report, `<body_texture>-paint.json`. The report gives the size and the mean gain of each colour grid, the number of texels each hem change touched, and the number of lining and sole texels.

**Checks.**
- Draw the texels at their body positions to look at the paint without the game. `game_paint.py` does not do this itself. A short script that sorts the texels by depth and draws them from a chosen direction is enough, because each texel already knows its position.
- Look at the shoulders from behind. The colour must change gradually across each shoulder cap.
- Look at the top of each arm. The dark over-sleeve must reach down to the line where the arm mesh starts.

**Lessons from Bastila.**
- The first version blurred each texture island on its own, about 1.2 cm wide. It left a sharp diagonal line across each shoulder cap. The line was not the island seam. It was the edge of the light back panel in the original texture, which reaches further up the shoulder than the sculpt's back panel does. A gain taken from a small neighbourhood copies such edges of the original design onto the sculpt.
- A second try blurred on the body in 3D, still about 1.2 cm wide. It removed the seam differences but not the line, for the same reason.
- A blur that mixes texels by tone as well as by position needs the tone from a slightly blurred colour. When each texel used its own colour, the thin dark lines and pale stitches of the sculpt found no match in the original. They were pulled towards the original's colour and lost their contrast.
- On Bastila the sculpt's over-sleeve hem sat 5 to 8 mm above the join between the torso and the arm. 53,014 texels of orange cloth on the torso side became dark, and 12,558 texels of dark streaks below the armpits became orange. The strip lies where the skin weights blend between the torso and the upper arm, so it stretches when the arm rises. The orange gaps and the streaks that Astra saw in poses 06 to 09 came from this strip.

### Step A5 cutscene body

**Purpose.**
Some cutscenes use a second body model, `<cutscene_model>`.
This step builds it from the same game mesh and keeps the differences between the two originals.

**Commands.**

```powershell
python run_blender.py game_cutscene.py --log <abs>/track-a/export/cutscene-run.log -- `
  --baked <abs>/track-a/bake/<run_name>-game-baked.blend `
  --original01 <abs>/original/<body_model>.mdl --original02 <abs>/original/<cutscene_model>.mdl `
  --out <abs>/track-a/<mod_name>/override --report <abs>/track-a/export/<cutscene_model>-export.json
```

**Method.**
1. The script imports the original cutscene body, so its node tree, its extra bones and its hooks stay as they are.
2. For each drawn mesh, it works out how the bone links of the cutscene body differ from those of the normal body, vertex by vertex. This is the link change.
3. It puts the game mesh in place of each drawn mesh.
4. It adds the link change to each new vertex, read from the nearest face of the original cutscene mesh. Where the two originals agree, the new links stay exactly as they are.
5. Each mesh keeps links only to the bones that its original uses, and each vertex keeps its 4 strongest links.
6. The flaps and the shoulder pieces are made coarse. Their outer layer is collapsed to 80 triangles, and the lining is made again behind it, one lining vertex behind each outer vertex. They then take their bone links straight from the original cutscene meshes.

Step 6 is needed because kjk's robe solver simulates every outer vertex of a skin mesh that hangs from garment bones.
The solver was built for 100 to 400 particles per robe.
With the dense flaps of the normal body, Bastila's cutscene body got a cloth sheet of 2,383 particles, and each frame took 20 to 30 seconds.
The normal body keeps its dense flaps, because they are dangly meshes, and kjk's strand solver moves each of them as a few strands.

**What Bastila's two bodies differ in.**
- The cutscene body has 26 more bones, in 6 chains, for the 4 skirt flaps and the 2 shoulder pieces.
- Its 4 skirt flaps are skin meshes moved by those bones. In the normal body they are dangly meshes.
- Its `backflaps` mesh is also linked to the 6 shoulder bones.
- Its torso is linked differently around the waist, and no vertex uses the neck bone. 16 vertices at the front of the hips sit up to 1.3 cm from those of the normal body.
- The arms are the same in both.

**Checks and pass levels.**
- The script reports the median distance from the new meshes to the original surfaces. On Bastila it is 0.3 to 0.5 cm for every mesh. A distance of many centimetres means that the mesh landed in the wrong place.
- `mdl_check.py replacement` must pass against the original cutscene body.

### Step A6 robe skirt

**Not yet done for Bastila.**

Today 4 dangly flaps move Bastila's skirt in the normal body.
The research for this step is in `context/<project>/track-a/a5-a6-research.md`. It found these facts.
- kjk's strand solver takes over every dangly mesh of a body. It turns each piece of joined vertices into one strand of at most 8 points, and it uses one slot of the shared sway buffer per vertex.
- The robe solver's legs skirt works only on skin meshes. It also needs at least 0.25 m² of skirt more than 12 cm from the legs. Bastila's 4 flaps together have 0.08 m².
- The cutscene body's flaps are skin meshes on garment bones, so they already go into the robe solver's cloth sheet with no code change. The cloth sheet simulates the outer vertices of those meshes, and it was built for 100 to 400 particles per robe. Step A5 therefore makes the cutscene body's flaps coarse.
- The strand solver joins vertices that are closer than 0.1 mm. In the first export, the outer layer and the lining of each new flap were about 0.6 mm apart everywhere, so each flap became two strands, one for each layer. The two strands drifted apart in motion. Step A1 now joins the layers at the flap's edge, so each flap is one strand.
- The strand solver reads the sway weights as freedom (see step A1). It places each vertex part of the way between its rest place and the strand, by its freedom against the freest vertex of the flap.

### Step A7 export and mod

**Purpose.**
This step writes the model files and builds the mod folder.

**Commands.**

```powershell
python run_blender.py game_export.py --log <abs>/track-a/export/export-run.log -- `
  --baked <abs>/track-a/bake/<run_name>-game-baked.blend `
  --out <abs>/track-a/<mod_name>/override --report <abs>/track-a/export/<body_model>-export.json
python mdl_check.py replacement <abs>/original/<body_model>.mdl <abs>/track-a/<mod_name>/override/<body_model>.mdl --texture <body_texture>
python tpc_write.py <abs>/track-a/paint/<body_texture>.png <abs>/track-a/<mod_name>/override/<body_texture>.tpc --encoding dxt1
python tpc_write.py <abs>/track-a/paint/<body_texture>_n.png <abs>/track-a/<mod_name>/override/<body_texture>_n.tpc --encoding dxt5 --normal-map
python tpc_write.py <abs>/track-a/paint/<body_texture>_rm.png <abs>/track-a/<mod_name>/override/<body_texture>_rm.tpc --encoding dxt1
```

**Method.**
`game_export.py` opens the baked game mesh and deletes the bake helpers in the collection "bake-sources".
It checks that each drawn mesh has exactly one texture coordinate layer, named "UVMap", because KotorBlender only exports that name.
It fills in the missing sway weights of each dangly mesh with 0, and then KotorBlender exports the model.

The mod folder holds `mod.toml`, a README with the licence notice and the co-op note, and the files in `override/`.
A profile file in `track-a/profiles/` mounts the mod for the checks.
Model files are part of kjk's co-op join check, and textures are not. Two players can only join each other if both have the mod's models or neither has them.

**Checks and pass levels.**
- `mdl_check.py replacement` must pass against each original. Both of Bastila's bodies pass.
- The sway weights of each dangly flap must spread like the original's. On Bastila, 34% to 36% of the vertices of the back flap and the two side flaps are held still, against 38% to 39% in the originals. The front flap holds 5% of its vertices still, against 12% in the original.
- The freest vertex of each flap must sway about as far as the original's. Read each weight as freedom (see step A1). Bastila's new flaps reach 26% to 37%, and the originals 30% to 40%.

### Step A8 checks

**Done for Bastila.** The checks below ran on 15 December 2026. Astra's third review found the body ready, and the owner approved it on the same day.

**Commands.**
Every kjk command runs with `--headless`, so no game window opens.

```powershell
cd tools/character_remaster
# The pictures in the area read the mod through the profile.
python pictures.py --set turntable --profile <abs>/track-a/profiles/<mod_name>.toml --out <abs>/pictures/after-a/turntable
python pictures.py --set closeups --profile <abs>/track-a/profiles/<mod_name>.toml --out <abs>/pictures/after-a/closeups
python pictures.py --set classic --profile <abs>/track-a/profiles/<mod_name>.toml --out <abs>/pictures/after-a/classic
python pictures.py --set torso --profile <abs>/track-a/profiles/<mod_name>.toml --out <abs>/pictures/after-a/torso
# The motion set needs both. The model viewer reads the files from a game copy, and the swing in the area reads the profile.
python pictures.py --set motion --profile <abs>/track-a/profiles/<mod_name>.toml --game-copy <abs>/gamecopy/swkotor `
  --files <the model files and the three TPC files> --out <abs>/pictures/after-a/motion
```

The cutscene body is checked on its own, with `kjk play --body <cutscene_model>`, once with the original files and once with the profile.
The script dumps the game's vitals twice, 15 seconds apart, and the log gives the size of the cloth sheet.

```powershell
kjk play --stage manm26ab --at=-87.82,28.05,56.38,0.0 --body <cutscene_model> --head <head_model> --headless --mute --no-splash `
  --size 1280x720 --profile <abs>/track-a/profiles/<mod_name>.toml --cmds 'wait world; wait 5s; dump first; wait 15s; dump last; quit'
```

The frame time runs put the character in the area with two party members, `--party p_carth --party p_mission`, at 1920 by 1080 pixels under Enhanced lighting.
Each one dumps the vitals after 8 seconds and again 20 seconds later.
Run each of the two cases twice, because one run can be off by a few tenths of a millisecond.

**Results for Bastila.**
- Both bodies pass `mdl_check.py replacement` against their originals.
- kjk's log has no warning about the mod's files, no missing file, and no "sway list is full".
- The turntable, close-up, Classic and torso pictures show no tears and no seams.
- The cutscene body's cloth sheet has 260 particles and 293 triangles. It runs at 60 frames a second, as the original does.
- With Bastila, Carth and Mission in the area, the main thread takes 5.81 ms a frame on average with the original files, and 6.22 ms with the mod. The render thread takes 3.6 ms in both cases. Headless runs are held at 60 frames a second, so these runs do not measure the GPU's time.
- A script counts the faces whose baked normal tilts more than 60 degrees from the surface. On Bastila, they cover about 18 cm² at each wrist, just above the hand, and 327 cm² of the torso, at the armpits and the top of the collar. These places are hard to see, so they are left for the Astra review to judge.

**The Astra review.**
The before and after sheets put the original body above the new body for each camera.
`compare_sheets.py` makes them from the two picture folders. It crops each picture to the character, so the details stay large enough to judge.
It writes one sheet for each of the turntable, close-up, Classic and torso sets, and two sheets for the motion set.

```powershell
python compare_sheets.py --before <abs>/pictures/before --after <abs>/pictures/after-a --out <abs>/astra/A8-body-review/send
python astra_pack.py <abs>/astra/A8-body-review --out <abs>/astra/zips
```

The task folder is `astra/A8-body-review/`. Copy `design-list-approved.md` into its `send/` folder too, so Astra can check the body against the approved design.
`astra_pack.py` packs the folder into a zip for the owner.

**The first Astra review and its fixes.**
Astra's first review, on 15 December 2026, found that the body was not ready. These were its main findings, and the fixes that followed.
- The four skirt flaps bent sharply in motion, and their stripes jumped sideways below the hips. The cause was the blend of the sway weights, and step A1 now blends the freedom instead.
- The front and back flaps showed their outer design on the inside. Step A4b now paints every lining plain dark leather.
- The cloth was brighter, yellower and more even than the original, and the leather was redder. Step A4b now matches the broad colours to the original texture.
- The soles were plain black. Step A4b now gives them the original texture's colours.
- Small black blocks showed below a boot rim under Enhanced lighting. They came from the baked ambient occlusion. The swinging flaps no longer cast baked shadows, and step A4b softens the cavity.
- The right hand passes into the thigh in the standup animation. The original body does the same, so the animation causes it, and Track A keeps the animations.

The second review task is `astra/A8-body-review-2/`. It sends the first review with the new pictures, and it asks Astra to mark each finding as fixed, better or unchanged.

**The second Astra review and its fixes.**
Astra's second review marked the flap bends, the linings, the yellow cast, the soles and the boot blocks as fixed. It held the approval for two reasons.
- A sharp diagonal line crossed each shoulder cap from behind. The paint step had copied the edge of the original's light back panel onto the caps. Step A4b now compares colours on the body, over about 2 cm to each side, and only between texels of a similar colour in the sculpt.
- The burgundy over-sleeves lost their shape when the arms rose. The sculpt's hem sat 5 to 8 mm above the join between the torso and the arms, and the strip below it stretched with the arm. Step A4b now carries the dark over-sleeve down to that join and removes the dark streaks below the armpits.

The third set of pictures is in `pictures/after-a3/`. In poses 06, 07 and 08, the over-sleeve hem is now a solid dark band down to the sleeve. Some brown streaks remain at the right armpit in pose 07. The caps change colour gradually under both Enhanced and Classic lighting.
The third review task is `astra/A8-body-review-3/`. It sends both earlier reviews with the new pictures.

**The third Astra review.**
Astra's third review found the body ready for the owner's approval. It marked the shoulder caps as fixed under both lightings. It marked the over-sleeve in pose 09 as fixed, and the over-sleeves in poses 06, 07 and 08 as better but not fixed. Small points and marks remain at the armpits. Astra advised leaving the arm weights alone, because the over-sleeve now follows the original closely enough.
The hem change had two small side effects. A small burgundy point now shows below the three narrow stripes on the outside of each upper arm in profile. The dark area at the front of the left armpit reaches further onto the fitted top, with an angular lower corner.
Astra suggested leaving these, and the smaller items of the second review, for a detail pass after the owner has seen the body.

Make each new round of pictures in a new folder, such as `after-a2` and `after-a3`. The older rounds are then still there to compare with.

**Lessons from Bastila.**
- The swing pose of the motion set is taken in the area, so it needs `--profile`. Without it, the "after" swing shows the original body.
- Check the cutscene body's cloth sheet before anything else. A dense sheet makes every frame take many seconds.
- Check the flaps in the motion pictures yourself before the Astra review. A sharp bend just below the held part of a flap means the sway weights are wrong.
- kjk multiplies all diffuse light by the cavity. Bake the cavity softly, or not at all, because a value of 0.25 shows as a black patch under Enhanced lighting.

**Milestone M3** completes when the owner approves the Track A body. The owner approved Bastila's body on 15 December 2026, after Astra's third review. The owner chose to start phase H next and to leave Astra's smaller body findings for a later detail pass.

### Step H1 head sheet

**Done for Bastila.** The Astra task was packed on 15 December 2026, and the views came back the same day. The owner approved the likeness and sent the Meshy key for step H2.

**Purpose.**
This step paints three realistic, flat-lit views of the head over the head guides of step 1.1. Meshy builds the head sculpt from them in step H2. A face that no longer looks like the character is the largest risk of the whole plan, so the brief puts likeness first.

**Inputs.**
The task folder is `astra/H1-head-sheet/`. Its `send/` folder holds 8 files.
- The three head guides of step 1.1, renamed `guide-head-front.png`, `guide-head-three-quarter.png` and `guide-head-side.png`. They come from `guides/head-000.png`, `head-045.png` and `head-090.png`.
- Three crops of the original head from the "before" close-up pictures of step 0.4, named `game-front.png`, `game-three-quarter.png` and `game-side.png`. They come from `closeups-000.png`, `closeups-045.png` and `closeups-090.png`, and they show the head under the game's lighting. Astra uses them to judge the likeness.
- `texture-head.png` and `design-list-approved.md`.

**The brief.**
The brief follows the body sheet of step 1.3, with these rules added for the head.
- Every feature stays in the place and at the size that the guide shows. Astra may refine the forms of the low-poly original but may not move a feature or change the proportions between features.
- The character keeps her age, a calm neutral expression, open eyes that look straight ahead in the front view, and a closed mouth. The game close-ups show parted lips because of the idle animation, and the brief says so.
- The makeup, the eye colour and every lock of hair follow the design list and the owner's answers to its open questions.
- The hair is painted as solid masses with visible strand direction, with no loose hairs outside the guide's outline.
- The neck ends where the guide's neck ends, with no collar.
- The written check compares each feature with the guides and the close-ups, and lists every change to the shape of the face.

**Commands.**

```powershell
python tools/character_remaster/astra_pack.py context/<project>/astra/H1-head-sheet --out context/<project>/astra/zips

python -I tools/character_remaster/outline_check.py `
  --json context/<project>/astra/H1-head-sheet/returned/outline-check-all.json `
  --pairs `
  context/<project>/astra/H1-head-sheet/returned/head-front.png:context/<project>/guides/head-000-mask.png `
  context/<project>/astra/H1-head-sheet/returned/head-three-quarter.png:context/<project>/guides/head-045-mask.png `
  context/<project>/astra/H1-head-sheet/returned/head-side.png:context/<project>/guides/head-090-mask.png
```

For Bastila the zip is `astra-H1-head-sheet.zip`, 8.1 MB with 10 files.

**Outputs.**
- `astra/H1-head-sheet/returned/` holds `head-front.png`, `head-three-quarter.png` and `head-side.png` (2000 by 2000), their 2048 by 2048 copies, the outline pictures, `outline-check-all.json` and Astra's `notes.md`.
- `reviews/H1-head-sheet.md` holds the check report. `reviews/H1-head-sheet-compare.png` puts each guide beside its painting, and `reviews/H1-head-sheet-likeness.png` puts the game close-ups above the paintings.

**Checks and pass levels.**
- Every view must pass `outline_check.py` with at least 95% overlap.
- The owner judges the likeness against the original close-ups before the views go to Meshy.
- On Bastila, the overlaps were 98.1% for the front, 96.6% for the three-quarter view and 98.1% for the side. Astra listed only small changes to the face. The eyelids, the nose tip, the chin and the jaw are smoother, the front brows sit slightly lower, and the front mouth is slightly narrower.

**Lessons from Bastila.**
- Astra reached the three-quarter view's overlap by scaling and moving its painting by hand. Ask for the guide's framing to be kept exactly, and expect a manual fit for turned views.
- The paintings keep small reflections in the eyes. This does not matter for the game, because step H3 rebuilds the eyes as separate meshes.

### Step H2 head sculpt

**Done for Bastila.** Three Meshy runs were made and checked on 15 December 2026. Astra chose `head-75-3` in a blind review on the same day. The chosen head was then fitted onto the original head, split into parts, cleaned and rendered with fine detail.

**Purpose.**
Meshy builds the head sculpt from the three approved head views alone. A run on the head alone puts far more of Meshy's detail into the face than a full-body run does.

**Commands.**
The views go in the order front, three-quarter, side. The settings are the same as for the body in step 2.1.

```powershell
python tools/character_remaster/meshy_run.py run --key-file <key_file> --name head-75-1 `
  --out context/<project>/sculpt/head/returned `
  --views context/<project>/astra/H1-head-sheet/returned/head-front.png `
          context/<project>/astra/H1-head-sheet/returned/head-three-quarter.png `
          context/<project>/astra/H1-head-sheet/returned/head-side.png `
  --model meshy-7.5 --geometry 4k
```

Check the first run before starting the others. Runs 2 and 3 can then run at the same time.
`sculpt_views.py` renders a head sculpt from the head guide cameras with `--guide-set head --angles 0 45 90`. Run it once without and once with `--clay`, and compare the renders with the guide masks with `outline_check.py`.

```powershell
python tools/character_remaster/run_blender.py sculpt_views.py --addons context/<project>/vendor/blender_scripts -- `
  --model context/<project>/sculpt/head/returned/<run_name>/model.glb --guides context/<project>/guides `
  --out context/<project>/sculpt/head/views --name <run_name> --guide-set head --angles 0 45 90 [--clay]
```

**Results for Bastila.**
- Each run costs 35 credits. The account had 1,060 credits before the head runs.
- `head-75-1` took about 3 minutes and has 2,254,306 faces. It copies the paintings closely. The fringe strands, the side locks, the crown clasp, the two tails and their ties are all separate shapes, not only painted colour. Meshy invented a plausible back of the head, which no view showed.
- Its outlines overlap the head guides by 92.7% from the front, 93.5% at three-quarter and 94.2% from the side. The body runs scored 92.6% to 96.7% under the same rough fit. The difference is an even thin band around the head, and the neck ends higher than the guide's neck, because Astra trimmed the painted neck.
- `head-75-2` has 5,596,486 faces. Its outlines overlap the guides by 93.7%, 94.3% and 95.0%. It is in 76 separate pieces, and the biggest piece holds 96.2% of its points.
- `head-75-3` has 2,189,648 faces. Its outlines overlap the guides by 94.4%, 95.0% and 95.4%, which are the best of the three runs. It is one piece.
- All three meshes are closed, with 0 open edges and 0 non-manifold edges after welding. All three copy the paintings closely, and all three have eyelashes and lip lines as real geometry.
- `reviews/H2-meshy-head-runs.md` holds the full table and the notes on each run.

**Blind choice by Astra.**
The head gets the same blind choice as the body in step 2.2. The paintings show only the front, the three-quarter view and her left side, so Meshy invents the back and the right side. The comparison must show those two sides too.

1. Make camera records for the back (180 degrees) and her right side (270 degrees) with `turn_camera.py`. It turns the front camera record `head-000.json` around its target, and it puts a copy of `head-000.json` in the same folder. The fit uses the first angle's record, so the fit stays the same as for the other renders.
2. Render every run from those cameras with `--guides context/<project>/work/head-cameras --angles 0 180 270`, without and with `--clay`, into `sculpt/head/views/back/`.
3. Build one sheet per run with `choice_sheets.py`. Give each run a shuffled letter, so that the order of the runs does not show. The sheet has a row of the paintings, a colour row, a grey row, and a row of close-ups of the face.
4. Add pictures of the original head in the game from behind and from her right side, cropped from the `closeups` picture set, so that Astra can judge what Meshy invented.
5. Pack the task with `astra_pack.py`.

```powershell
python -I tools/character_remaster/turn_camera.py --guides context/<project>/guides `
  --out context/<project>/work/head-cameras --set head --source 0 --angles 180 270

python -I tools/character_remaster/choice_sheets.py --out context/<project>/astra/H2-head-choice/send/result-A.png `
  --title "Result A" --labels front three-quarter "left side" back "right side" `
  --reference <painting-front-2048> <painting-three-quarter-2048> <painting-side-2048> - - `
  --flat views/<run>-000.png views/<run>-045.png views/<run>-090.png views/back/<run>-180.png views/back/<run>-270.png `
  --clay views/<run>-clay-000.png views/<run>-clay-045.png views/<run>-clay-090.png views/back/<run>-clay-180.png views/back/<run>-clay-270.png `
  --detail views/<run>-000.png views/<run>-clay-000.png views/<run>-clay-090.png `
  --detail-box 580 640 1480 1540 580 640 1480 1540 360 640 1260 1540 `
  --detail-labels "face, colour" "face, grey" "left profile, grey"
```

For Bastila, result A is `head-75-3`, result B is `head-75-1`, and result C is `head-75-2`. The game pictures are crops of `closeups-180.png` (860, 20, 1560, 900) and `closeups-270.png` (380, 20, 1080, 900). The zip is `astra-H2-head-choice.zip`, with 6 files.

The brief tells Astra which faults matter and which do not. The game head is reshaped over the sculpt, so the face's shapes and proportions matter. The eyes and the hair are rebuilt, so the eyeballs and single strands do not matter. The lips are cut apart later, so fused lips are not a fault. Painted shadows and highlights do matter, because the colours are baked into the new textures.

**Astra's choice for Bastila.**
Astra chose result A, which is `head-75-3`. Its review is in `astra/H2-head-choice/returned/review.md`.
- Result A keeps the closest relationship between the nose tip, the lips and the rounded chin in profile, and it keeps her calm expression. Its main weakness is shallow lower eyelids.
- Result B, which is `head-75-1`, has the clearest lower lid rims, but its sharp eye corners and the ledge under its lower lip change her expression.
- Result C, which is `head-75-2`, separates the raised crown most clearly, but its thin lower lids and the raised border of its upper lip make it a less reliable guide for the moving parts of the face.
- `reviews/H2-head-sculpt.md` assigns every fault Astra listed to a step.

**Fit onto the original head.**
`sculpt_align.py --part head` fits the chosen head onto the original head's skin. Astra asked that the eye corners, the nose, the mouth corners and the chin be matched before the hair, so only the sculpt's skin and lips take part in the fit.
1. The original head is hung on the body's headhook, as the head guides were made, so it stands at the height of the guides.
2. `head_labels.py` sorts the colour under every vertex of the sculpt into skin, lips, gold, eye or hair. The rules are written out in the module. On Bastila, 324,680 of the 1,174,586 vertices are skin or lips.
3. The fit takes those vertices and the original's skin mesh `head` alone, without its two hair meshes. It runs 60 rounds of the iterative closest point search, and it drops pairs more than 1.5 cm apart.
4. The fit is measured at the face bones, in 1 cm rings, and a group passes when its median distance is under 0.5 cm. The jaw bone `f_jaw_g` sits inside the head, about 4 cm behind the skin, so its ring would land on the original's mouth interior, which the closed sculpt does not have. The chin point is measured instead.

```powershell
python tools/character_remaster/run_blender.py sculpt_align.py --addons context/<project>/vendor/blender_scripts -- `
  --model context/<project>/sculpt/head/returned/<run_name>/model.glb `
  --original context/<project>/original/<head_model>.mdl --body context/<project>/original/<body_model>.mdl `
  --guides context/<project>/guides --out context/<project>/sculpt/head/aligned --name <run_name> --part head
```

On Bastila, every group passed. The skin's overall median distance is 0.163 cm. The fit shrank the head by 3.4% from the rough fit, because the rough fit had matched the height of the whole hair.

| Face bone group | Median distance | Signed median | Result |
|---|---:|---:|---|
| Lower eyelids | 0.06 cm | 0.02 cm | Pass |
| Brows | 0.09 cm | -0.03 cm | Pass |
| Nose | 0.06 cm | -0.06 cm | Pass |
| Upper lip | 0.22 cm | 0.09 cm | Pass |
| Mouth corners | 0.17 cm | -0.06 cm | Pass |
| Lower lip | 0.14 cm | 0.14 cm | Pass |
| Chin | 0.22 cm | 0.22 cm | Pass |

`sculpt_views.py --as-is` renders the fitted .blend file where it stands. Laid over the approved paintings, the eyes, the nose and the mouth fall on top of each other from the front. In profile, the outlines differ by about 2 to 4 mm. `reviews/H2-head-fit-overlay.png` shows the overlay. The outline overlaps after the fit are 94.9% from the front, 92.8% at three-quarter and 93.3% from the side, because the hair was left out of the fit on purpose.

**Parts.**
`head_parts.py` splits the fitted head into four objects: the face, the hair, the gold and the lashes. Step H3 wraps the original head mesh onto the face alone, and step H4 builds hair cards over the hair alone. The method is written out in the script. In short, a vertex belongs to the face when it has a skin, lip or eye colour, or when it lies less than 3 mm from the original skin. The second rule keeps the brows, the eyelid makeup and the lash lines with the face.

```powershell
python tools/character_remaster/run_blender.py head_parts.py --addons context/<project>/vendor/blender_scripts -- `
  --sculpt context/<project>/sculpt/head/aligned/<run_name>-aligned.blend `
  --original context/<project>/original/<head_model>.mdl --body context/<project>/original/<body_model>.mdl `
  --guides context/<project>/guides --cameras context/<project>/work/head-cameras `
  --out context/<project>/sculpt/head/parts --name <run_name>
```

On Bastila, the face has 786,280 triangles, the hair has 1,297,148, the gold has 45,217 and the lashes have 61,003. The run takes about 40 seconds. `reviews/H2-head-parts.png` shows the parts in flat colours from five directions.

**Texture clean-up.**
`head_texture.py` fixes the colour faults that Astra listed, on a copy of Meshy's texture. Meshy cuts the head texture into many small islands, so the script finds each texel's place on the 3D head first, with `uv_raster.cover`. That function handles 2.2 million triangles in about 25 seconds.
1. Meshy painted the dark colour of the locks onto the skin beside them. The script recolours hair-coloured skin texels in a cheek zone between the eye corners and the ears, with the mean skin colour around them in 3D. On Bastila, it recoloured 34,329 texels on her left cheek and 17,308 on her right cheek.
2. The lower lip is matched to the approved front painting. The lips are found inside a box around the original's mouth-corner bones. The line between the lips is found in 2 mm columns, and the lower lip lies below it. On Bastila, the line spans 4.8 cm. The painting's lower lip has a median colour of 173, 91, 73 in sRGB, and the sculpt's lower lip had 154, 69, 54.
3. The gold highlights are cut. Every gold texel brighter than 70% of the gold texels keeps 35% of its brightness above that level. The tail ties are then matched to the side painting's ties. The crown clasp gets only the highlight cut.

```powershell
python tools/character_remaster/run_blender.py head_texture.py --addons context/<project>/vendor/blender_scripts -- `
  --sculpt context/<project>/sculpt/head/aligned/<run_name>-aligned.blend `
  --labels context/<project>/sculpt/head/parts/<run_name>-vertex-labels.npz `
  --original context/<project>/original/<head_model>.mdl --body context/<project>/original/<body_model>.mdl `
  --painting context/<project>/astra/H1-head-sheet/returned/head-front-2048.png --camera context/<project>/guides/head-000.json `
  --side-painting context/<project>/astra/H1-head-sheet/returned/head-side-2048.png --side-camera context/<project>/guides/head-090.json `
  --out context/<project>/sculpt/head/texture --name <run_name>
```

`sculpt_views.py --texture` shows the clean texture on the fitted head. `reviews/H2-texture-check.png` puts the painting, the sculpt before and the sculpt after side by side for the face, the cheek, a tail tie and the clasp.

**Fine detail and renders.**
`head_detail.py` is the head's version of step 2.4. Every part shows the clean colour texture and Meshy's normal map.
- The face is skin, with subsurface scattering at a weight of 0.25 and a roughness of 0.45. It gets a fine pore pattern as bump shading, made in Blender from a Voronoi pattern with 0.8 mm cells and a noise pattern, at a relief of 0.06 mm. The pattern needs no download.
- The gold gets the CC0 material Metal038 from ambientCG, as the body's metal did, with 3 cm tiles and a relief of 0.03 mm. It is fully metallic.
- The hair and the lashes keep only their colour, with a roughness of 0.4, because steps H3 and H4 rebuild them.

```powershell
python tools/character_remaster/run_blender.py head_detail.py --addons context/<project>/vendor/blender_scripts -- `
  --parts context/<project>/sculpt/head/parts/<run_name>-parts.blend `
  --textures context/<project>/vendor/downloads/ambientcg `
  --colour context/<project>/sculpt/head/texture/texture_0_clean.png `
  --out context/<project>/sculpt/head/detail --name <run_name>
```

The script renders 8 directions at eye height and 7 close views: the face from the front, at three-quarter and in profile, the eyes, the mouth, her left ear, and the back of the head with the ties. Each view is rendered in colour and in plain grey, at 1200 by 1200 pixels with 128 samples on the GPU. The 30 renders took about 4 minutes on the RTX 4070 Ti SUPER. `reviews/H2-turntable-colour.png`, `reviews/H2-turntable-clay.png` and `reviews/H2-close-views.png` are the contact sheets.

On Bastila, the grey close views show the lid folds, the fine lines of the lips, the nostrils and the folds of the ears. The hair looks glossy and solid under studio light, because it is still Meshy's closed shell.

**Lessons from Bastila.**
- Fit a head on its skin alone. The sculpt's hair is fuller than the original's low-poly hair, and it would pull a whole-head fit off the face.
- Measure the chin, not the jaw bone. A KOTOR jaw bone sits inside the head, and its ring lands on the mouth interior.
- A colour rule alone cannot split a head. Brows and eye makeup are dark like hair. The distance from the original skin separates them, because they lie on the skin and the locks stand off it.
- A hair patch that is cut off from the hair mass can still be hair. Only patches that lie on the skin, with a median distance under 6 mm, may join the face. Without that rule, patches at the hairline, behind the ears and at the nape became face.
- Limit every colour fix to a 3D zone. The lip colour rule also matches the inner ears, and a seam search over the whole head spanned 13.6 cm instead of the mouth's 4.8 cm.
- Do not match a small part to a painting by projection. The clasp is a few millimetres tall, and a fit that is 2 to 3 mm off lands on the hair beside it.

### Step H3 head game mesh

**Done for Bastila** on 15 December 2026. The game mesh comes from `head_game_mesh.py`, and its texture sheet from `head_bake.py`.

**Commands.**

```powershell
cd tools/character_remaster
python run_blender.py head_game_mesh.py -- --original <abs>/original/<head_model>.mdl --body <abs>/original/<body_model>.mdl `
  --parts <abs>/sculpt/head/parts/<sculpt>-parts.blend --sculpt <sculpt> --poses <abs>/sculpt/head/game/<supermodel>-poses.json `
  --out <abs>/sculpt/head/game --name <sculpt>
python run_blender.py head_bake.py -- --game <abs>/sculpt/head/game/<sculpt>-game-head.blend --body <abs>/original/<body_model>.mdl `
  --detail <abs>/sculpt/head/detail/<sculpt>-detail.blend --sculpt <sculpt> --out <abs>/sculpt/head/bake --name <sculpt> --size 4096
```

For Bastila, `<sculpt>` is `head-75-3`. The game mesh takes about 30 seconds, and the bake about 4.5 minutes on the RTX 4070 Ti SUPER.
Set the environment variable `HEAD_DEBUG` to a folder to get the game mesh's check pictures, such as the worst eye turn of each clip.

These are the facts the game mesh rests on.

- The original head `p_bastilah` has 406 vertices and 784 triangles in its skin mesh `head`. Its only open edges are the scalp opening under the hair (24 edges) and the neck edge (8 edges).
- The original head has no real eye openings. Its skin dives into a deep socket, and the eyeball mesh pokes out of it. The new head needs real openings, because the sculpt has them.
- The sculpt's eye surface is a sphere. A sphere fit to about 10,000 ray hits inside each opening gives a radius of 14.42 mm, with a root mean square error of 0.045 mm. Its centre lies 1.6 mm toward the nose, 2.0 mm forward and 2.85 mm down from the eye node. The new eyeball is that sphere with a 0.3 mm cornea bump over the painted iris, whose radius is 6.5 mm.
- An eye turns about its node, not about the eyeball's centre. With the centre 2.6 mm from the node across the turning plane, a 19-degree turn moves the eyeball by about 0.85 mm. The lining under the lids must hide that.
- The sculpt's openings are 23.6 mm wide and 9.3 mm tall.
- The blink sheet turns about the lid node's X axis. The body's idle clips turn it by 17.2 to 20.9 degrees, a talking blink by 21.1 degrees, a laugh by 28.6 degrees, and death by 12.8 degrees. A turn of about 18 degrees cannot close an opening that is 9.3 mm tall, because the sheet's edge sweeps only about 3.5 mm. Talking blinks and death close the eye further, because they also raise the lower lid bone by 6.4 mm and 11.4 mm.
- The mouth's inner pocket is the set of faces that lie more than 2 mm inside the sculpt in the box around the mouth. A limit of 1.5 mm also took two faces of the philtrum, which then stuck out under the nose as a long strip.
- Choosing the eye area by growing rings of faces on the original mesh does not work. The original's triangles near the eye are so large that two rings reached 74 mm from the eye. The rings must grow on the subdivided mesh, where a ring is about a millimetre wide.
- Rays cast from the eye's centre graze the side of the nose at the inner corner of the eye and can hit the nose far away. The eye area is laid out in a flat view from in front of the eye, turned 20 degrees outward, which sees both the side of the nose and the temple.
- `clip_poses.py` records each node's rotation and its offset from the rest place. KotorBlender keys the rest pose 5 frames before each clip, so the rest place is the location at that frame.
- A KOTOR head mesh stores copies of a vertex wherever a texture seam runs through it. The script welds those copies back into one vertex before it cuts anything, but only copies of the same original node. A weld by distance would also join the upper and the lower lip, which touch at rest.
- The eyelid (`eyeLlid`, `eyeRlid`) is a curved sheet around its node's X axis, because the clips only turn that node about X. At rest its lower edge lies 3 degrees above the opening's upper rim, hidden behind the upper lid. Every point of the sheet clears the eyeball by at least 0.3 mm at every angle the clips use.

#### The mouth

The first wrap moved the original lip seam onto the sculpt's lip line. That mouth looked jagged. The original has only about 20 vertices along each lip, and two rounds of subdivision on a wrapped seam gave spikes along the lip line, pinched corners, and a hard-edged block under the lower lip when the mouth opened. Astra reviewed it and recommended a new patch built for the lips. The script now builds that patch. These are the facts and the method.

- The animation moves the mouth with 6 bones. In the talk clip's widest frame, the jaw bone `f_jaw_g` moves the lip line about 9 mm back and 6.3 to 8.7 mm down. The lower lip bones `f_llm_g` and `f_rlm_g` hang from the jaw and move it 6 mm back and about 10 mm down. Each corner bone (`f_lmc_g`, `f_rmc_g`) moves its corner about 8.6 mm toward the middle, 5 mm forward and 1 mm down, and it also rolls, so points nearer the middle rise. `f_um_g` moves the upper lip only 1.5 mm back.
- The original lower lip uses only the two lower lip bones and the corner bones. Its jaw share is 0.9 at 6.8 mm from the middle, 0.5 at 14 mm and 0.15 at 21 mm. That is cos squared of the place along the lip, which is 1 in the middle and 0 at the corners. The rest of each point's weight goes to the corner bones. The original upper lip uses `f_um_g`, `head_g` and the corner bones. The chin is fully `f_jaw_g` from 18 mm below the lip line down.
- The sculpt's mouth corners lie 23.5 mm to each side of the middle, but the original's lie 27.9 mm out. The face turns about 40 degrees to the side at the corners. A section of the sculpt at lip height fits a circle of radius 38.7 mm, so the mouth is laid out in a flat view unrolled from that cylinder. In that view, the sculpt's lip line is 55 mm long and the original's lips are about 69 mm long.
- The lip line is the deepest point of the sculpt's crease in each column. It is smoothed 8 times, set 0.3 mm inside the crease, and split into 40 equal steps per lip, about 1.4 mm each. The upper and the lower lip have separate vertices along it and share only the two corner vertices.
- Seven rows run around the line, at 0.4, 0.9, 1.6, 2.5, 3.7, 5.3 and 7.4 mm above it and at 0.4, 0.9, 1.6, 2.5, 3.7, 5.5 and 7.8 mm below it. Each row rounds each corner as a quarter ellipse, and the columns near a corner spread evenly over it. Without the rounded corners, the rows' tips poked out of the cut, and only 94% of the last row lay inside it.
- The cut is made before the wrap. It takes the mouth pocket and every skin face within 12 mm above the line, 14 mm below it and 13 mm beyond each corner, measured in the flat view. The cut must be one disc. For Bastila it had 1,977 faces and 140 edge vertices.
- Two blending rows lie between the last fixed row and the cut's edge, and a band of triangles joins the outer one to the old skin. The reach of the blending rows is limited where the cut's edge has sharp teeth, and it is smoothed 6 times. The blending rows and two rings of old skin are then relaxed in 8 rounds, each moving a point halfway to the middle of its neighbours and back onto the sculpt. The relax pulled some old vertices on the cut's top edge to 0.2 mm apart, which made sliver faces that folded. Join vertices closer than 0.4 mm are now welded, and any join face that faces against the sculpt moves its loose corners to the middle of their neighbours. For Bastila that welded 16 vertices and moved 3.
- Three rows turn in behind the lips, 0.5, 1.2 and 2.5 mm deep. Five pocket rows follow, 5 to 26 mm deep, narrowing to 62% of the lip's width, and a back wall closes the pocket. Their weights fade from the lip's weights to `head_g` above and `f_jaw_g` below between 1.2 and 13 mm deep.
- Each point of each fixed row takes the bone weights of the matching point on the original head. The script lays out the original's own lips the same way, with 40 steps per lip and the same row distances, and reads the weights from the faces of that lip's side only. Within 2 mm of the lip line, each lip keeps only its own bones, and this fades out by 11 mm. This keeps the upper lip from following the jaw when the mouth opens.
- Each column of the lower lip has one jaw share from the lip line down through its rows, cos squared of its place along the lip. An earlier version smoothed the jaw's share of the outer rows while the rows near the line kept the original's narrower jaw zone. That made upright walls in the open mouth, 8 mm to each side of the middle. A rounder curve (cos instead of cos squared) was also tried. It turned over 27 faces near the corners, so cos squared stays.
- Each corner bone takes over fully at its corner and fades out over 9 mm. A fade of 6 mm gave edges that stretched 4 times their length beside the corners.
- After the patch is built, two weight smoothers run. The jaw's share (the jaw bone and the two lower lip bones together) is smoothed over 40 rounds within 44 mm to each side of the middle and 30 mm below the lip line. The lip line and the first four rows of the lower lip keep their weights. The rows at 3.7 and 5.5 mm take part at one third and two thirds strength, so that the lip's lower half blends into the chin. Each corner bone's share is then smoothed within 22 mm of its corner, out of the weights other than the jaw's. Only the 1 mm around each corner is left alone.
- Each neighbour in the smoothing counts by one over its distance. With plain averaging, edges shorter than 0.5 mm got the same weight step as edges of 2 mm and stretched up to 7 times. Distance weighting brought the edges stretching past twice their length from 32 to 4.
- The checks for Bastila's final mouth are these. Rays cast at the closed lips from straight on, 45 degrees to each side, and 20 degrees above and below found the pocket, teeth or tongue 0 times out of 3,108 rays per direction. No lip face folds at rest. In the talk clip's widest frame, 1 of 1,847 lip edges stretches past twice its length (2.2 times at most), 132 shrink below half, and no face turns over. Before the weight fixes, 46 edges stretched past twice (4.1 times at most) and 2 faces turned over. The head has 23,676 triangles.
- The join code (relax, weld and untangle) is one shared function in `head_game_mesh.py`. The eye patches use it too.
- The teeth keep the original's place, but the new lips can sit further back. On Bastila the front of the new lips lies 2.6 mm behind the original's. A ray forward from the original's upper teeth travels at least 3.9 mm before it meets the lip skin, and from its lower teeth at least 7.0 mm. On the new head the same rays travelled only 0.9 mm and 5.2 mm, so the upper teeth showed as a white band whenever the mouth opened. The script now moves each row of teeth straight back until its rays travel at least the original's distance. The rays start at the 6 front-most points of each row and count the inside of the lips as skin. On Bastila the upper teeth moved back 3.0 mm and the lower teeth 1.8 mm. The tip of the tongue still lies 3.7 mm behind the lower teeth, and rays cast at the closed lips still reach nothing inside the mouth. A first version measured only to the outer lip skin, found 8.3 mm of room, and moved nothing.
- The lower teeth also move down. The new lower lip drops further than the lower teeth when the mouth opens, so Astra's second review of the game head saw the lower teeth as a broad crescent while she talked and laughed. The script finds the frame where the jaw turns furthest in the `talk` clip and in the `tlklaugh` clip. It poses the skin and the teeth in that frame and casts rays at the mouth, 0.25 mm apart, within 2 mm of the middle. The median height of the lower teeth that the rays meet first is how far they show. The rays come from in front, tilted 10 degrees down, because kjk's face pictures look at the mouth from a little above. From there they also see the tops of the lower teeth along their arch, over the lip. The lower teeth move down until they show at most 0.4 mm in the `talk` clip, but by no more than 8 mm. Each move is measured again, up to 3 times. On Bastila the lower teeth move down 7.32 mm. In the `talk` clip they show 7.14 mm before and 0.25 mm after. In the `tlklaugh` clip they show 7.63 mm before and 0.74 mm after, so a small glint stays in the laugh. Rays from each point of the lower teeth at rest, in 5 outward directions, all meet the skin, so no tooth comes out through the chin. The upper teeth stay where they are. The tip of the tongue still lies behind the lower teeth, and rays cast at the closed lips still reach nothing inside the mouth. The first measure used level rays from straight in front. After a move of 4.45 mm it found 0.5 mm, while kjk's talking picture still showed a bright crescent about 2.5 mm deep and 47 pixels wide. Measure from the direction the pictures use.
- The open mouth still forms a box shape seen from the front, with the lower lip's sides upright next to each corner. The bones cause it. Each corner bone pushes its corner 5 mm forward while the jaw pulls the middle of the lower lip 6 to 9 mm back, so the lip next to each corner turns to face forward. The original head shows the same block shape. Astra judged the rebuilt mouth better than the original in the widest frame.

#### The eyes and the rest of the skin

After the mouth, the eye areas had flaps along the edge of the new patch, mostly above each eye and toward the temple. Pink pieces showed at both corners, and the outer corners had deep dark notches. The fold check had missed all of it, because it ignores faces more than 4 mm from the sculpt. These are the causes and the fixes.

- The flaps were in the new patch, not in the old skin. A plot of each skin point's distance from the sculpt showed the old skin within 0.3 mm everywhere around the eyes. The patch at each outer corner stood more than 3 mm off.
- The cut reaches about 27 mm out at the outer corner, because the original's eye socket is deep and wide there. The skin rings are placed by rays from a view turned 20 degrees outward. Near the temple the face turns further away than that, so rays missed or landed far off. The old fallback was the straight line from the cut's edge to the lid's front edge, and that line runs several millimetres above the curving skin. A ring point whose ray misses now takes the sculpt's nearest point.
- The eye patch now uses the mouth's join code. Its skin rings and 2 rings of old skin are relaxed in 8 rounds and put back on the sculpt. Points closer than 0.4 mm are welded, and backward faces are untangled in up to 30 rounds. The upper lid's points that were pushed out over the blink sheet stay where they are.
- The pink pieces were the blink sheet, which the renders draw in pink, not the lining. The lid's turning axis runs close to the eye's corners, where the upper rim lies only 2.6 to 3.0 mm from it. To clear the eyeball during a blink, the sheet's ends needed a radius of about 6 mm, so they stood in front of the corner skin at rest. After the skin is finished, each sheet point that shows from one of 5 directions now moves toward the axis in 0.2 mm steps until the skin hides it. For Bastila that moved 31 points on the left eye and 35 on the right, by up to 4 mm. The points next to them are smoothed, but the rest of the sheet keeps its shape. A first version smoothed the whole sheet, which lowered its high points everywhere and cut one blink's coverage from 33% to 11%.
- A limit on the sheet from the sculpt's surface, set before the skin exists, did not work. Rays from outside often missed through the eye's opening, and the eyeball's clearance overruled the limit at the corners.
- The opening's two corners are rounded by a circle of 3 degrees on the eyeball, about 0.75 mm. Bastila's corners are blunt, 70 to 80 degrees, so each tip moved in only about 0.5 mm. That removed the dark notch at the outer corner.
- The lining now tucks under the lids only above and below the opening, by the square of the sine of its direction. At the corners it goes straight back into the eyeball.
- The rest of the skin is untangled the same way at the end. Any old skin face within 4 mm of the sculpt that faces against it moves its corners to the middle of their neighbours and back onto the sculpt. This fixed 31 folded faces inside the nostrils, where the wrap pulls the old mesh into the sculpt's deep holes, and 12 on the scalp and the back of the neck.
- The checks for Bastila after these fixes are these. No skin face folds against the sculpt, down from 45. One blink sheet point shows at rest on each eye, out of 336, down from 18 and 28. It sits at the sheet's very end, where the axis itself lies in front of the skin. The blink coverage dropped by 0.03 or less in every blink except one. An idle blink on the right eye dropped from 0.33 to 0.27. The head has 23,620 triangles.
- Three small flaws remain. A tiny speck of the sheet shows at each outer corner in close-ups. The upper lid overhangs slightly at the outer corner. Each eye join still has 6 to 10 lid faces that face away from the nearest sculpt surface, at the lid margins and the corners.

#### Astra's eye review and its fixes

Astra reviewed the eyes on 15 December 2026. It found four problems. The lower lid's edge became a sawtooth when the lid rose in the talk and death poses. The upper lid made a shelf at the outer corner. A pink tip of the blink sheet showed at the outer corner. Creases crossed the brow in the listen clip. Astra advised keeping the skeleton, the clips and the corner radius. These are the fixes.

- The lower lid bones `f_llweye_g` and `f_rlweye_g` only move, they never turn. The clips raise them by up to 6.4 mm when talking, 10 mm when laughing and 11.4 mm in death. The original head gives the lower rim a lower lid weight of 0.22 to 0.29 in the middle and 0.33 to 0.40 at most. The new head now sets that weight outright to 0.55 times each rim point's lowness, which is minus the sine of its angle around the eye: 1 at the bottom and 0 at the corners. The weight fades out over the patch's rings. The other bones share the rest of each point's weight, with `head_g` taking it where there is no other bone. The earlier rule used 0.75 and a steeper curve, and the lid's edge rose in teeth.
- The lower rim now sits up to 0.5 mm further off the eyeball, by the same lowness, so that the rising lid does not scrape the ball.
- After the patch is built, all bone weights over the patch's skin rings and 3 rings of old skin are smoothed in 30 rounds. Each neighbour counts by one over its distance, as in the mouth. The rim and the lining keep their weights. This removed the creases at the brow, which came from a step in the brow bones' weights at the patch's edge. The largest change to a weight was 0.23 on the left and 0.26 on the right.
- The upper lid's push over the blink sheet is now capped. The cap is 0.3 mm at the corners and rises to 3.5 mm over the first 35 degrees of the rim. Each ring's pushes then spread along the ring over 2.5 mm and outward from ring to ring, and a push is never lowered. The largest push is 2.47 mm on the left and 2.57 mm on the right.
- After the blink sheet is tucked behind the skin, each end column of the sheet moves toward its neighbour in steps of a tenth until the skin hides it. A column that lands on its neighbour is dropped. The sheet now has 324 points instead of 336, and each end is about 0.9 mm shorter.

The checks after these fixes are these.
- No skin face folds against the sculpt.
- No blink sheet point shows at rest from any of the 5 directions, on either eye.
- Rays at the closed lips find the mouth's pocket 0 times out of 3,108 per direction.
- The head has 23,590 triangles.
- The blink covers less of the eye than before, because the lower lid's weight is now close to the original's. The talking blink covers 0.63 to 0.65 of the opening, down from about 0.82, and death covers 0.51 to 0.56, down from about 0.93.

| Clip | Left eye | Right eye |
|---|---|---|
| pause1 | 0.40 | 0.53 |
| pause2 | 0.49 | 0.25 |
| tlknorm | 0.63 | 0.65 |
| listen | 0.38 | 0.40 |
| tlklaugh | 0.50 | 0.48 |
| dead | 0.51 | 0.56 |

The eyes turn about their nodes, and each eyeball's centre lies 3.8 mm from its node. The clips turn the eyes by up to 25.7 degrees in pause2, 15.2 degrees in listen, 14.1 degrees in pause1 and 32.1 degrees in death. A turn therefore swings the eyeball outward under the lids, by 0.55 to 1.61 mm depending on the place around the opening. The skin then sinks into the eyeball by up to 1.0 mm in pause2, 0.55 mm in listen and 0.5 mm in pause1. The pictures show only a small notch at the outer corner. Moving each eye node onto its eyeball's centre would fix this, but that is a bone move, which this plan does not allow. The owner decides at milestone M4 whether to allow it.

Three small flaws remain. A speck or crease shows at the outer end of her left brow in posed frames, and faintly at rest. The upper lid shows faint streaks of shading that run outward from the eye. In the death pose, the 32-degree eye roll pushes the iris through the blink sheet.

#### The texture bake

`head_bake.py` lays out one texture sheet for the head skin, both eyeballs, both blink sheets, the teeth and the tongue, and bakes it from the sculpt. The hair has its own sheet in step H4.

- The head skin keeps the seams of the original's texture islands, and seams also run where the skin meets the mouth's pocket or the eyes' lining. Blender then unwraps the skin and the tongue again. Each island gets a share of pixels for its size: 1 for the skin, 0.5 for the blink sheets, the lining and the teeth, 0.3 for the tongue, 0.25 for the mouth's pocket, and 2.5 for each eyeball, because the iris is seen up close in dialogue. Bastila's skin has 12 islands, and the islands fill 60% of the 4096 by 4096 sheet.
- Cycles bakes the colour without light, the tangent-space normal map and the roughness from the sculpt's face onto the skin and the blink sheets. Each skin point looks for the sculpt from 3 mm outside to 3 mm inside. Each blink sheet point looks from 6 mm outside, because the sheet lies up to 4 mm behind the upper lid's skin.
- Along the hairline, the bake's rays met the inside of the sculpt's hair shell, and the normals there leaned backward. A baked normal that leans more than about 60 degrees from the game surface now fades to flat. On Bastila that faded 341,170 texels, almost all of them under the hair.
- The ambient occlusion is baked on the skin, the teeth and the tongue, with the eyeballs and the blink sheets hidden, because they move. kjk multiplies all diffuse light by the cavity, so the cavity is softened as in step A4b. It is raised to at least 0.5, and 60% of what remains below 1 is kept.
- The eyeball is painted from the sculpt's iris. The sculpt shows only about the lower half of each iris, because her upper lid is low. The iris is read in 48 rings of 256 points, and the sculpt shows 3,628 of the 12,288 points on the left eye and 3,380 on the right. In each ring, a hidden stretch takes the ring's shown points mirrored about each of its two ends, and the two mirror images cross-fade in the middle. A mirror image meets the shown points without a step, and the iris's fibres keep running outward.
- The white of the eye in the sculpt is shaded and pink, with a median of (0.59, 0.50, 0.47) in sRGB. It moves halfway to its own grey and is then scaled so that its brightest channel is 0.80. Bastila's eye white is now (0.80, 0.73, 0.71).
- The mouth's pocket, the eyes' lining and the tongue get flat colours.
- The teeth are shaded. Their base colour is the ivory (0.80, 0.76, 0.68) in sRGB. Distances run along the arch of the teeth, which the script takes as a circle of 25 mm radius behind the front teeth. Teeth more than 8 mm from the middle of the arch darken, down to 45% of the base colour at 23 mm. A thin darker line, 0.4 mm wide and 35% darker, parts the teeth every 7.5 mm, starting at the middle. The teeth also darken by up to 30% over the 2 mm next to the gum. Astra's first review of the game head found that flat white teeth of (0.89, 0.86, 0.79) showed as one bright band when she talked, while the original showed a dark mouth.
- Skin that the bake did not reach takes the colour of the nearest baked skin, found in 3D among 400,000 baked texels. On Bastila that is 114,106 texels, almost all under the hair. The sculpt's face part ends in a ragged edge under the hair, and the original head's opening for the hair starts lower at the front than the sculpt's hairline. So a band of forehead under the roll of hair shows from the front. A first version painted unbaked skin a flat dark brown, which looked like a hole there.
- The strip of forehead that the sculpt's diagonal lock of hair covered is evened out. The sculpt painted that strip without pores and a few shades lighter, and the strip had a darker edge along the lock. Step H4 removes the lock, and Astra's third review then saw a faint diagonal band from her right temple up across the forehead. The strip's middle line is the line that step H4 uses to remove the lock. Seen from the front, a texel changes fully up to 5 mm from that line, and not at all from 8 mm. Only skin up to 30 mm behind the eyes and along the visible length of the strip changes, and the change fades out over 10 mm at both ends. Texels whose blurred colour is darker than a luma of 0.45 are painted hair and stay as they are. Two changes are made. First, the strip's colour is averaged along the line in bins 5 mm long and 0.5 mm wide, and that profile is smoothed across the line over 1.5 mm. Each texel moves by the difference between the smoothed and the raw profile, so the lighter strip and its darker edge fade into the skin around them, while the slow darkening toward the hairline stays. Second, each texel takes the pores of the skin 18 mm further down her forehead. A pore is that texel's colour less its colour blurred over about 6 texels, and it is limited to 0.025 either way, so that a crease or an island's edge does not copy over. No texel changes by more than 0.06. On Bastila 961,901 texels change, and 403,491 of them fully.

Lessons from the bake.
- The first version of the forehead strip took its pores from skin 12 mm down. Points near the strip's upper edge then landed inside the strip, and the nearest source texel was the same row on the strip's lower edge for many of them, which drew streaks. The first version also smoothed painted hair at the strip's left end into the skin, which left a dark smudge. Taking the pores from 18 mm down and leaving texels darker than the skin alone fixed both.
- The first iris fill copied a shown stretch of the same width from elsewhere in the ring. Bastila's iris shows less than half of each ring, so no shown stretch was wide enough, and the upper half stayed black. The fill before that took the colour at the mirror angle or the nearest shown angle, which left blocks at the sides of the iris.
- A darkening of the skin under the hair was tried. A skin point counted as under the hair when a ray along its normal met the sculpt's hair within 12 mm. It darkened her cheeks under the locks in front of her ears and missed the back of the head, where the hair stands more than 12 mm off the skin. It was dropped, because the opaque hair shell of step H4 covers the scalp.

Subdivide the original head mesh and wrap it onto the head sculpt so edge loops stay aligned with KOTOR's 13 face bones (`f_llweye_g`, `f_rlweye_g`, `f_lns_g`, `f_rns_g`, `f_mdbrw_g`, `f_um_g`, `f_lmc_g`, `f_rmc_g`, `f_jaw_g`, `f_rlm_g`, `f_llm_g`, `f_rbrw_g`, `f_lbrw_g`).
The target is 15,000 to 25,000 triangles for the face, eyes, and mouth.
Keep the head skin at 16 bones (`necklwr_g`, `neck_g`, `head_g`, and the 13 face bones), and keep `tongue` at 2 bones (`f_jaw_g` and `f_tonguetip_g`).
Keep `eyela` and `eyera` as separate meshes for first-person view, with full eyeball and cornea geometry.
Keep the eyelids (`eyellid`, `eyerlid`) and teeth (`teethu`, `teethl`) as separate meshes, keep every bone unmoved, and test lip sync on the head's talk clips.

### Step H4 hair cards

**Done for Bastila.** The owner still has to approve the head at milestone M4.

**Purpose.**
This step builds the new hair as one dangly mesh named `HAIR`. The hair has three parts. The shell is an opaque copy of the outside of the sculpt's hair, baked from the sculpt. The gold is the crown clasp and the two rings that tie her tails. The cards are thin strips with a transparent texture of hair strands, which lie on the shell or hang from the tails and locks. A cap under the shell closes the head skin's opening under the hair.

**Commands.**

```powershell
cd tools/character_remaster
python run_blender.py hair_strands.py -- --out <abs>/sculpt/head/hair/strands --detail <abs>/sculpt/head/detail/<sculpt>-detail.blend --seed 7
python run_blender.py head_hair.py --addons <abs>/vendor/blender_scripts -- `
  --head <abs>/sculpt/head/bake/<sculpt>-head-baked.blend --body <abs>/original/<body_model>.mdl `
  --detail <abs>/sculpt/head/detail/<sculpt>-detail.blend --sculpt <sculpt> --strands <abs>/sculpt/head/hair/strands `
  --head-texture <abs>/sculpt/head/bake/<head_texture>.png --out <abs>/sculpt/head/hair --name <sculpt>
```

`hair_strands.py` renders the strand sheet in about 30 seconds. `head_hair.py` takes about 4 minutes on the RTX 4070 Ti SUPER. Run `head_bake.py` of step H3 first, because the hair reads its saved head and its head texture. The hair step writes a copy of the head's colour texture into its own folder, with the skin next to the hair evened out. The game uses that copy, and step H5 turns it into the skin's TPC file.

To check one spot of a game picture quickly, run the game-ray probe on the saved hair blend. It is described under the lessons below.

```powershell
python run_blender.py game_probe.py -- --blend <abs>/sculpt/head/hair/<sculpt>-head-hair.blend `
  --report <abs>/sculpt/head/hair/<sculpt>-hair.json --hair-texture <abs>/sculpt/head/hair/<hair_texture>.png `
  --pictures <abs>/pictures/after-h/rest --out <abs>/work/probe [--skin-texture <abs>/sculpt/head/hair/<head_texture>.png] `
  [--sides] [--half 50 --scale 4] [--camera-z 0.16 --pitch -2.386] 090:965:558:ear 000:822:413:temple
```

Each spot is the picture's angle, the pixel's column and row, and a label. `--skin-texture` draws the textures instead of the parts. `--sides` draws the hair of her left side in green and of her right side in brown, with the cards in lighter shades, so that the two tails can be told apart in a profile. `--half` sets half the side of the probed square in pixels, and `--scale` enlarges the written picture. `--camera-z` sets the height of every camera in the unhung blend, in metres, and `--pitch` sets their pitch in degrees, with negative values looking down. The closeups look at the nape from a little lower than the rest pictures, and a lower camera shows what they see under the hair's edge. The game's picture beside the probe then no longer matches it.

**The strand sheet.**
`hair_strands.py` renders a sheet of 2048 by 1024 pixels with eight strips of strands in Cycles. It renders the colour with alpha, the normal map and the roughness. Six strands in ten start a little below a strip's top edge, within its first 12%, so that a card's root end is ragged. Astra's first review of the game head found that the straight root ends of the cards showed as square patches along the sides and the back. Strips 1 to 4 are dense, with 158 to 164 strands each and 59% to 62% of their pixels covered. Strips 5 and 6 are clumped, with 134 and 140 strands and 40% and 43% covered. Strips 7 and 8 are sparse, with 38 and 40 strands and 30% covered. The strand colours come from 200,000 samples of the sculpt's hair texture. In sRGB, the darkest tenth of the samples is (49, 23, 8), the median is (63, 36, 17), and the brightest tenth is (93, 56, 27). The same seed gives the same pixels.

**Method.**
`head_hair.py` describes its eleven steps in its opening comment. These are the main points.

- The strand direction comes from the sculpt's hair texture, which shows the strands as stripes. A structure tensor gives the stripes' direction at 30,000 points, and each triangle's texture coordinates carry it onto the surface. At the back of her head, the hair parts down the middle and runs sideways to the two tails. The colour, its fine detail and the sculpt's normal map all agree on that.
- The owner asked for the diagonal lock across her forehead to be removed. Astra's reviews had found it bowing out into a loop at her right temple, with a hook and a spike on it. In the sculpt the lock is not one piece. It is 53 small strand pieces in a band that runs from 34 mm above her right eye to about 70 mm above her left eye. The script deletes a loose piece of the sculpt's hair before anything is built from it when the middle of its box lies within 7 mm of the band's middle line, between 40 mm to her left and 64 mm to her right of the head's middle, and when its whole box lies from 25 mm to 76 mm above the eyes. On Bastila that deletes 53 of the sculpt's 414 hair pieces, with 17,085 vertices. The roots of her left fringe lie further out at the temple and stay. The band's line and limits are set for Bastila's sculpt in `head_hair.py`. Another character needs its own values, or none.
- The shell is the sculpt's hair thickened by 4 mm, remeshed on a 4 mm grid, smoothed 4 times and put back 0.4 mm outside the sculpt's hair. The remesh has an inner side and an outer side. The sculpt's hair is made of thin sheets, so both sides land on the front of the same sheet, facing opposite ways. A face that faces against the nearest sculpt surface is deleted, and so is a face whose normal ray meets the shell from behind. On Bastila, 10,328 of 24,140 faces go. The rest is reduced to 4,000 triangles.
- After the reduction, every hole in the shell whose edge is shorter than 30 mm is filled with triangles. Astra's first review of the game head found a pinhole at the rear point of her crown and small openings under the roll. On Bastila the shell has 89 open edges, and 74 of them are holes from 5 to 30 mm round, which get 78 new faces.
- The 4 mm grid fuses locks that hang close together, and the shell then spans the gap between them with a web. Astra's second review saw such a web as a bar joining the two fine points on her left cheek. Below 20 mm above the eyes, more than 45 mm to the side of the head's middle and in front of the ears, every face of the shell whose middle lies more than 2 mm from the sculpt's hair is deleted. On Bastila 16 faces go, and the two points hang apart.
- A loose piece of the shell smaller than 3 cm² is dropped when its middle lies over the forehead or the temples. On Bastila there are none after the lock is gone.
- The shell's open edges are smoothed along their length, so that the edges of the broad locks run smoothly instead of breaking into hooks. Astra's second review saw hooks along the back edge of the lock on her left cheek. Each of 8 passes moves an edge point halfway toward the middle of its two neighbours on the edge, and then 53% of the way back, so the edges do not shrink. On Bastila 491 edge points move, by 1.1 mm at the median, 2.3 mm at the 90th percentile and 9.3 mm at most.
- The shell over her forehead and temples is laid down toward the skin. In the sculpt, the roots of her left fringe stand 5 to 16 mm off the skin, and the game showed the background through that gap. The area runs from 12 mm to 80 mm above the eyes and up to 85 mm to each side of the head's middle. It covers skin that faces forward, and also the temples. A temple is skin that faces sideways, on points no further than 25 mm behind the eyes, so the area stops in front of the ears. A point more than 2 mm off the skin keeps 2 mm plus 20% of the rest of its distance. The pull is full on points up to 12 mm off the skin and fades to nothing at 20 mm, so that the roll keeps its volume. The pull also fades out over 8 mm at the area's edges. On Bastila 146 points move. Their distance off the skin was 6.4 mm at the median, 11.4 mm at the 90th percentile and 19.1 mm at most. It is now 3.0 mm, 6.9 mm and 18.5 mm.
- A band of faces, the skirt, closes the gap under the front of the roll. Where the shell's open edge lies more than 3 mm from the forehead or a temple, up to 110 mm above the eyes, the skirt runs from the edge to the nearest point of the skin, and ends 0.5 mm off it. The game had shown the dark inside of the roll through that gap. The distance counts in full, and not only along the skin's normal. Near her temples the nearest skin point lies on the edge of the skin's opening under the hair, and the shell's edge stands 6 to 7 mm beside it but only 0.3 to 2.6 mm above it. Astra's third review saw the room through that slot at her right temple, and a black slit above her left fringe root. The slot looked into the hollow head, whose inside the game does not draw. An edge gets a piece of skirt when one of its ends lies at least 3 mm from the skin. Its other end gets a foot of its own when it lies more than 0.8 mm from the skin. Otherwise the piece is a triangle from that end. On Bastila the skirt has 78 pieces, and the gaps it closes are 6.5 mm at the median, 14.0 mm at the 90th percentile and 17.0 mm at most.
- The centre line at the back of her head is pressed in, so that the division between the two tails reads. Astra's second review found that the sweep read as one rounded mass down to the nape. Between 12 mm above the gold rings and 70 mm above the eyes, the shell within 18 mm of the head's middle moves level toward the head's upright middle line by up to 8 mm. The push is full on the middle line and fades with the square of the distance from it. It runs level, and not along the skin's normal, because the skin is open under the hair at the back. Astra's third review still found the division weak, so the first values of 14 mm and 5 mm were raised. On Bastila 42 points move, by 2.7 mm at the median and 7.8 mm at most.
- The gold is only reduced, to 1,200 triangles, because it is already closed. Each gold ring is a band about as tall as it is wide, so the spread of its points does not show its axis. On Bastila that first guess tilted her right ring's axis by about 40 degrees. The axis is now the direction that the band's surface normals avoid, which is the least eigenvector of their area-weighted spread. The two axes now mirror each other, at (-0.15, -0.27, -0.95) and (0.13, -0.30, -0.95).
- The guide curves run over the shell along the strand direction, about 6 mm apart. A curve stops where it would jump across a gap to the next lock. That is where the middle of a step lies more than 1.2 mm off the shell, or where the shell's normal turns by more than 60 degrees in one 2.5 mm step. Astra's second review saw a strand bridging the two fine points of her left fringe. Each curve is resampled every 6 mm. A curve that turns by more than 60 degrees over two of those pieces is dropped, because such cards stood out as broad flaps where her left fringe turns from the sideways sweep into its fall. The other curves are smoothed 4 times with their ends held and laid back onto the shell, which removed kinks and zigzags at the tips of the hanging cards. A card that does not hang is dropped when 60% of its points lie over the forehead or the temples, up to 65 mm above the eyes. The cards' ends had shown there as square steps, short teeth and pointed tabs along the hairline, and the shell's baked strands show there anyway. A card that does not hang is also dropped when any of its points lies within 4 mm of the gold clasp on her crown. Astra's third review saw a card cross the middle of the clasp, with its square end standing above the crown. A card that ends up at its narrowest width at 40% or more of its points is dropped as well, because it shows as a loose thread. On Bastila there are 229 cards after 10 bent ones, 4 on the forehead and 16 at the clasp are dropped. No card is dropped as a thread. Their lengths are 27, 75 and 123 mm at the 10th, 50th and 90th percentiles. Each card is 7 to 10 mm wide. Its root starts at 40% of the width and widens to the full width over 12 mm, so that no card ends in a square. Astra's second review saw light square patches where the cards from both sides meet down the back of her head. Where a card's edge would lie more than 1.5 mm further from the shell than the card's lift, the card narrows there, by a quarter at a time and down to 2 mm wide. Astra's first review saw stray strips between the two fine points of her left fringe, where cards wider than the points hung out beside them. On Bastila the cards narrow at 35 points. The plan named Blender's Hair Curves tools and Geometry Nodes' Curve to Mesh for this. The script builds the same strips in Python, because it needs the curves to follow the baked strand direction, which Hair Curves does not read.
- The ears come from the sculpt. The original head's skin has no ears, because its opening for the hair runs past them, and the original hair mesh carried them. The game skin of step H3 has the same opening, so the first game head had no ears at all. Its cap and shell crossed the place where each ear should be, and the bake painted bits of the sculpt's ears onto the cap as pink specks. Now a triangle of the sculpt's face part belongs to an ear when its middle lies more than 1 mm from the game skin, more than 60 mm to the side of the skin's middle, and between 70 mm below and 50 mm above the eyes. The choice grows by 3 rings of the sculpt's faces, so that each ear reaches under the skin's edge and no crack shows. The sculpt's mesh is cut along its texture seams, so points closer than 0.02 mm are welded first. A piece counts as an ear when its middle lies more than 40 mm behind the eyes. The other pieces are strips along the forehead. Each ear faces away from the head, sits 0.3 mm inside the sculpt surface so that the skin draws over the overlap, and is reduced to about 1,500 triangles. The ears are part of the hair mesh and its texture, and they are held still with the head. They bake a second time from the face part alone, so that a lock of hair in front of an ear does not paint it.
- The cap moves away from the ears. Within 8 mm of an ear's outline, seen from the side, the cap's inner points move toward the head's middle until they lie 3 mm inside the ear's root.
- The cap closes the head skin's opening under the hair. The original head leaves its scalp open for its hair. The opening's edge has 96 points and runs from the front hairline over the top to 72 mm below the eyes at the back. The sculpt's hair does not cover it behind the ears. The cap is a height field over the plane of the edge: 6 rings of 48 points shrink toward the middle and rise in a dome of 21 mm. The head bone `head_g` holds the edge's vertices fully, and the hair hangs from that bone, so the cap never parts from the skin. The cap has 576 triangles.
- The texture sheet `p_bastilah_hr` is 4096 by 4096 pixels. The top half holds the shell, the cap and the gold. The cap's islands get 30% of the pixels their size would give, because the hair hides most of the cap. The bottom half holds the strand sheet.
- Cycles bakes the colour, the normal map and the roughness of the shell, the cap and the gold from the sculpt's hair, gold and face. Then it bakes the ambient occlusion with the head skin in place. 4.35 million texels are baked.
- The sculpt's parts are baked with a metalness of 0. Cycles bakes the diffuse colour of a metal surface as black, and the sculpt's gold has a metalness of 1. The game's roughness and metalness map still marks the gold as metal.
- Some texels of the shell and the cap need a new colour after the bake. These are the texels that no ray reached, and the texels whose ray passed through a gap in the sculpt's hair and caught the sculpt's skin. A texel caught skin when its blue is more than 0.36 of its red and its red is above 0.35, in sRGB. The sculpt's hair has a blue of about 0.25 of its red, and its skin about 0.45. Each such texel takes the colour and the roughness of the nearest texel that caught hair, measured in 3D. Gold texels that no ray reached take the nearest baked gold in the same way.
- The hair is darker than the bake. Astra's second review measured the side and back of the hair in the game at about `#41240f`, against the approved dark brown of about `#29160d`, and found the hair a little too orange. The hair's colours, on the shell, the cap and the strand strips, are multiplied by 0.67 in sRGB and then moved 15% of the way toward their own grey. The gold and the ears keep their colours. Their texels are found from the bake's coverage and grown by 16 texels, the same margin that the texture's islands are grown by. On Bastila 7.17 million texels of the top half are darkened. The back of the hair, her right side and the front of the roll then all measured about `#2a190d` in kjk's model viewer, against `#41240f`, `#3f230f` and `#432511` before. Astra's third review found the base colour right, but the lit ridges of the roll, the sides and the tails too dim. So the factor now grows with a texel's brightness. Each texel is multiplied by 0.67 times the square root of its brightness over the median brightness of the hair. A texel at the median is still multiplied by 0.67, a brighter one by more and a darker one by less. No factor is below 0.45 or above 1. A texel brighter than the median is also greyed less, and one twice as bright as the median is not greyed at all.
- The cavity of the hair is deeper than the skin's. It is raised to at least 0.4, and then 80% of what remains below 1 is kept. Astra's second review asked for more difference between the lit ridges and the shadowed roots. The skin keeps the floor of 0.5 and 60%.
- kjk culls back faces, as KOTOR does. The only way to turn that off for a KOTOR texture is `decal 1` in its TXI, and that also makes the surface blended, which sorts badly for hair. So every face of the shell, the cap and the gold has a copy with its corners in the other order, and so does every card face that sways. Each copy's vertices sit 0.05 mm behind the originals. kjk's strand solver welds vertices closer than 0.1 mm, so each copy sways with its front.

**Fixes after Astra's fourth review.**
Astra's fourth review listed five fixes. Before each change, a game-ray probe showed what the game draws at the spot that Astra named. The probe is described under the lessons below. These are the changes, in the order of Astra's list.

1. The forehead and the temples.
   - The notch under the roll and the small triangle at the front right were one channel. It ran under the front roll from the root of her left fringe across to her right temple. A ray there met only a fully transparent part of a card and then left the head. Behind the forehead's edge the cap dipped into a trough, and that kept the channel open. The cap's inner points now rise straight up there. The rise is full from 5 mm behind the eyes forward and fades out by 25 mm behind the eyes. It is at most 30 mm, and each point stops 2 mm under the shell. On Bastila 20 points rose, by 16.4 mm at the median.
   - The skirt now starts where the shell's edge lies more than 1.5 mm off the skin, against 3 mm before. The roots of her left fringe stood 2.2 to 2.8 mm off. The skirt also reaches down onto the cap where the cap lies nearer than the skin. On the cap, the test of whether an edge faces outward uses the direction from the head's middle, because the cap's normals point up and back. On the skin it still uses the skin's normal. Where one end of an edge lies inside the head or touches it, a corner triangle closes the gap. On Bastila the skirt has 98 pieces.
   - The lighter square under the roll and the dark tab at her right temple were skirt panels, 10 to 11 mm and 5 mm tall. Their bake had caught the underside of the roll or the forehead. Every skirt texel now takes the colour, the roughness and the shading of the nearest texel of the shell, and a flat normal.
   - The flat brown strip at her right temple was the sculpt's painted hairline, baked onto the skin next to the hair's edge. The hair step now evens out the skin there, in a copy of the head texture that it writes to its own folder. The game uses that copy. A skin texel counts as covered when none of 16 cameras sees it. The cameras look from 8 directions around the head, level and from 30 degrees above. An uncovered texel within 4 mm of covered skin takes the tone of the skin 6 to 10 mm from the hair, and the change fades out over a further 1.5 mm. The texel keeps only its detail finer than about 1.3 mm, so the pores stay. Right at the hair's edge the tone is 15% darker, as a soft shadow. The skin is measured from 30 mm below the eyes upward, and behind the ears from 100 mm below the eyes, so that it takes in the nape under the arch. Afterwards the texels around the skin texture's islands take the islands' new colours, 16 texels deep.
   - A short brown smudge on her right temple lay where that change fades out. From 4 mm to 20 mm from the hair, and more than 30 mm above the eyes, a texel darker than 95% of the nearby clean tone is now drawn to that tone. The sculpt painted a shadow along her right hairline that fades out over about 20 mm, so the clean skin there is itself dark. The spot's tone is therefore the median of the brighter half of the 192 nearest clean texels. It is measured once for each patch of 16 by 16 texels, because measuring it for every texel made the step take 580 seconds instead of 62. A first limit of 88%, against the median of the 48 nearest clean texels, barely changed the smudge. A limit of 95% against the same median changed its brightness by less than 2%.
2. The fine points on her left cheek and the broad locks.
   - In the locks in front of the ears, a card whose points lie a median of less than 3 mm from the shell's open edge is dropped. A card in the locks also ends at its first point that lies within 3 mm of that edge, or that is squeezed to its narrowest width. Such cards had run on past the shorter point as thin threads.
   - The longer point flared and pinched in the talking blink because of the sway. That picture is taken 14.4 seconds into the talking animation, while the locks still swing. A point of the locks that lies within 4 mm of the skin is held, so that the sway never pushes it into the cheek. Near the tip of the longer point, held points lay among points that swayed by up to 3.5 mm, so the tip tore apart as it moved. Each point of the locks now takes the share of the points within 8 mm of it that stand further off the skin, and its freedom is scaled by that share. On Bastila 909 points lie in the locks. 101 of them were held before and 67 are held now, and no held point lies among swaying ones near the tips.
3. The cuffs and the tail tips.
   - Each gold ring is now measured in 16 sectors around its axis as well as in slices along it. Within a ring's height, the hair reaches out to 0.6 mm inside the ring's outer side, which is the 98th percentile of the gold's distances from the axis in each slice and sector. Between the bands, where a slice holds too little gold, the outer side runs straight from band to band. Hair within 8 mm of a band moves onto that line. The narrow rings had stood past the hair at the tail's edge.
   - Each tail of the sculpt ends in a long main point and a shorter point beside it. Below each ring, the tail's middle line now runs from the ring's centre to the main point. From 55% of the way along it, no point of the shell or the cards may lie further from that line than a limit that narrows to nothing at the main point. The limit starts at the 90th percentile of the distances measured there. On Bastila each tail is about 105 mm long, and about 108 points on each tail moved in, by 3.1 to 3.5 mm at the median.
4. The back of the head.
   - The original head shows the neck in an arch between the two tails, but the sculpt's hair ended in a level line there. Within 24 mm to each side of the head's middle, the hair's lower edge now rises by up to 20 mm at the middle. The rise follows a quarter of a cosine wave to the sides, and it fades out over 45 mm above the edge, so the hair above is pressed together rather than cut. Each point moves straight up. If it then lies less than 3 mm outside the head, it moves out along the head's normal to 3 mm. The head here is the game skin with the cap over its opening. The shell's triangles there were too large to bend, so each of their edges is first cut into 4 pieces. The raise runs after the bake, on the shell and the cards together, so the raised hair keeps the strands that were baked where it first lay. The cap's texels under the arch are painted as skin, with a flat normal and no baked shading, and brought to the head texture's tone. On Bastila 778 points rose, by 8.5 mm at the median and 19.1 mm at most.
   - The card roots now narrow to 12% of the card's width over the first 20 mm, against 40% over 12 mm before. The strand sheet fades out at each strand's tip but not at its root. The square roots had shown as short square ends along the centre division and as warm streaks that stop in a step above her left temple.
5. The ears.
   - The ears now have their own corner of the hair texture, 16% of the top half's width and height, with a gap of 1% of the width beside it. Every empty texel of that corner takes the values of the nearest ear texel. The game draws the head at a distance with smaller copies of the texture, and the dark gaps between the ears' islands had outlined the ears.
   - Each ear is brought to the head texture's tone where it joins the head. The ear texels within 3 mm of the head's skin are compared with the skin texels nearest to them. The whole ear takes the ratio of the two colours' medians. Near the join it also takes the remaining difference, the median over 24 join texels, which fades out over 10 mm from the join. On Bastila the ratios are about 0.97 for red and green and 0.93 to 0.95 for blue.
   - The ear's root had lain about 0.1 mm from the head's skin, so the two surfaces crossed each other along the join. That showed as fine dotted lines in front of both ears. A point of an ear that lies less than 1.5 mm outside the skin now moves along the skin's normal, to 0.8 mm inside the skin at the join.
   - The sculpt painted dark hair onto its skin around each ear, and the ear's bake copied it. An ear texel that fails the skin colour test now takes the colour and the roughness of the nearest ear texel that passes it.

**Fixes after Astra's fifth review.**
Astra's fifth review listed six fixes. As in the round before, the game-ray probe found the cause of each spot before anything changed. A test build of the hair, the export, the textures and the rest pictures took about 17 minutes, against about 35 minutes for the full chain. These are the changes, in the order of Astra's list.

1. The nape.
   - The sculpt's hair does not end at one height. Beside her left cuff, a block of hair hung about 12 mm lower than the hair beside her right cuff, and its square end showed below the arch. The hair across the nape is now measured in columns 2 mm wide. In each column, the lowest point within 20 mm below the edge is lifted onto the arch, and the lift fades out over 45 mm above that point. Up to 6 mm beyond the arch's sides, a column's lowest point is lifted to the height of the arch's ends. Hair within 17 mm of a gold ring's axis belongs to a tail and does not move.
   - The cap under the arch sloped forward at about 30 degrees from the upright neck below it. The light fell on the two differently, and the join showed as a hard line across the neck. Each edge of the cap's faces there is now cut into 4 pieces. Each cap point under the arch moves forward or back until the cap continues the slope of the neck, which is measured on the skin over the 8 mm below the opening's edge. The move is full up to 3 mm above the arch and fades out over a further 12 mm. Hair that the cap would then come within 1 mm of moves out along the head's normal.
   - The soft hairline had shaded the skin along the opening's edge, where the hair used to meet it. Under the arch the hair no longer reaches that edge, and the shade showed as a dark line across the neck. Where the arch lifts the hair more than 2 mm above the edge, the edge now gets no shade.
   - A test build then showed two new dark marks on the skin under the arch. The probe found two causes. Some cap triangles under the arch still counted as cover for the soft hairline, so the skin beside them was shaded as if hair lay there. The head texture also had a dark spot at the opening's edge, and the tone match carried it onto the cap. The cap triangles under the arch, and those within 3 mm of an ear, no longer count as cover. The tone match also skips every skin sample darker than 85% of the median of its piece's samples.
   - A second test build showed a smaller dark mark and dark dashes under the arch. Since the cap there follows the neck's slope, a few spots of the head's skin poke through it. That skin still carried the sculpt's painted hair, because the hair had covered it before the arch. Every skin texel within 6 mm of the opening's edge under the arch is now evened in full, also where the cap covers it, and without the shade of a hair's edge. Its tone is the median of the 48 nearest skin texels beyond the band, which is the neck. A first try evened only the covered texels there. The visible skin beside them then lay too far from any cover to count as next to the hair, and the painted band along the edge came back. A second try also evened the skin along the ears' stretches of edge. The ears' tone match then brightened her right ear by 12% to 18%, so the rule holds under the arch only.
2. The underside of the roll and the forehead.
   - From the front, the game shows the cap's front and the skirt between the forehead and the roll. Their bake caught little of the sculpt's hair. Their texels had taken the colour of single nearest texels, which showed as flat panels and a pale wedge. Each texel of the cap or the skirt in that area is now redone. The area runs from 8 mm to 80 mm above the eyes, up to 85 mm to each side of the head's middle and no more than 25 mm behind the eyes. Each texel takes the mean colour of the 32 nearest texels of the shell that caught hair, weighted by the inverse square of their distance. That colour is then shaded by the dense strips of the strand sheet, so that streaks run up from the hairline. The strands of a strip lie over a gap at half their brightness. The pattern is averaged into cells of 0.8 mm a side, because the cap has only about 0.65 texels per millimetre. The middle 80% of one strip spans 6.8 mm around the head and 64 mm in height. Each texel's shade is the pattern's ratio to its mean, held between 0.5 and 1.6. These texels get a flat normal.
   - The cap's rings lie about 15 mm apart, so the lift of the round before turned its few faces at the front into flat panels. Each inner edge of the cap at the front whose two ends are lifted is now cut in two before the lift. The opening's edge is not cut.
   - The tab above her right brow was the skirt's square end. The skirt stopped at 12 mm above the eyes and at 85 mm to the side of the head's middle. Within 8 mm of those limits, a foot of the skirt now reaches only part of the way down to the skin, in proportion to its distance from the limit, so that the skirt tapers to nothing.
   - The two grey marks beside her left fringe were rays that passed between the skirt and the skin at the head's outline and reached the room. Each foot of the skirt now lies 0.5 mm inside the skin or the cap, instead of 0.5 mm off it.
   - The smudge at her right temple was 7% darker than the skin beside it, and the change of the round before had evened only about a quarter of that. The change is now full at 3% below the limit instead of 6%.
   - The fine line above the smudge was a light streak of the painted hair, narrow enough to pass as fine detail. The pores of clean skin on her forehead differ from their local mean by less than 0.025 on a scale of 0 to 1. The detail that the soft hairline keeps is now held to 0.025 either way.
3. The ears.
   - The skin's opening runs just in front of each ear, where the ear's root dips under the skin. The game showed the cap's hair through that crease as a thin dark line. The soft hairline also shaded the skin along the opening's edge there, as if hair began at the edge. The cap's texels within 3 mm of an ear are now painted as skin, as under the arch, with the ear's median colour and roughness, a flat normal and no baked shading. The opening's edge within 3 mm of an ear counts as bare skin to the soft hairline.
   - The angular mark above her right lobe and the dash above her left one were the sculpt's painted hair. The fill of the round before copied the single nearest ear texel, which left flat patches with sharp edges. The dark shadows inside each ear had also failed the skin test, because their red is low. On the ears the test now uses the blue alone. An ear texel whose blue is at most 0.36 of its red takes the mean of the 16 nearest ear texels that pass, weighted by the inverse square of their distance in 3D.
4. The cuffs and the tail tips.
   - The dark nick on a ring seen from behind was hair in the gold's bake, where the sculpt's hair overlapped the cuff. The gold's green is 70% to 86% of its red. A gold texel whose green is under 62% of its red and whose brightness is under 0.25 is hair. It takes the colour and the roughness of the nearest gold texel that passes that test.
   - The brown patch over the top ring of her right cuff had two causes. First, the slices and sectors had measured that thin ring's outer side too far out. Each point of hair within a cuff's height now also takes the 8 nearest points of gold that lie within 1 mm of its own height along the axis. It may lie no further from the axis than the furthest of them, less 0.6 mm. A test build still showed the patch, and the probe found a card that runs into the ring from above. Its last point above the ring lay out on the widening hair, so its face crossed the ring. A point of a card within 6 mm above or below a ring no longer widens out. A second test build still showed the patch. This time the cause was the fit itself. Within a ring's height, the fit pushes the hair out onto the bands' outer side, so that the bands sit on the hair. It had pushed one card out to 16.6 mm from the axis, between two bands that lie 13.5 mm from it. A card's points within a ring's height now lie under the ring's inner side, and the fit never pushes them out. The shell alone carries the outline there.
   - Astra saw both tails fork in profile. The limit of the round before was measured from a straight line, and each tail curves away from that line. The tip is now cut into 16 steps along its length. Its middle line is the mean of the tip's points in each step, smoothed twice, and it ends at the main point. Each point's distance is measured from that curved line, and a point outside the limit moves straight in toward the line. Around the line, the tip is also cut into 12 sectors. In each sector, the outline may not widen again below a narrower step. A test build with this rule still showed a fork in each profile. The probe then drew the solid hair of her left side in green and of her right side in brown. In her left profile, the short point is her right tail, and in her right profile it is her left tail. Each tail on its own ends in one point. The camera's perspective shows the far tail a little closer to the middle of the picture than the near one, so its front edge shows in front of the near tail. The rule stays, because it tidies each tip, but the second point in a profile is the other tail and stays as well.
5. The broad locks.
   - Astra saw steps on the cheek edges of both broad locks, a short spur toward the jaw and a sideways tick on the longer fine point. The open edges of the locks in front of the ears now get 16 more smoothing passes. A point where the edge turns back on itself, with less than 70 degrees between its two edge segments, is held, so that the points of the locks keep their length.
6. The hair's highlights.
   - The centre division is the shell's groove, pressed in out of the bake's reach. Its texels had taken the colour of single nearest texels, which showed as short angular ends and square changes of colour. The groove's texels that did not catch hair, within 18 mm of the head's middle, now get the same smooth colour and streaks as the underside of the roll. Here the streaks run out sideways from the middle line, the way the hair is drawn toward each tail.
   - The warm streak with a hard edge above her left temple, and the dashes beside it, were bright locks in the shell's texture that the cards cut with their edges. Where a card lies within 2 mm of the shell, each shell texel brighter than the median of the shell's hair now keeps only half of its excess brightness. The cards carry the highlights there instead.

**Fixes after Astra's sixth review.**
Astra's sixth review passed the cuffs, the highlights and the tail tips. It read the two points in each profile as the two tails, and it withdrew its request to merge them. It listed four remaining fixes. The probe again found the cause of each spot before anything changed. These are the changes, in the order of Astra's list.

1. The nape.
   - The closeups look at the nape from a little lower than the rest pictures, so a new option of the probe, `--camera-z`, lowers its cameras. From 6 cm lower, the probe showed what the dark wedge beside her right gold ring is. The head texture still held the original game's painted hair in a patch on the back of the neck, 22 to 30 mm to her right of the head's middle and up to 6 mm below the opening's edge. The fix of the round before evened the skin under the arch only, and this patch lies just outside it. The hair hides it from a level view, but not from below. A second, short dark tick of painted hair lay under the arch, 9 mm to her right. On the back of the neck, out to 12 mm beyond the arch's sides and from 20 mm below the old hair's edge up to 5 mm above the top of the arch, every skin texel darker than 95% of the neck's tone is now drawn to that tone. The neck's tone is the median of the brighter half of the 192 nearest texels of the neck.
   - The dark stroke across the neck in the back views, and the faint smudge under the arch, were the shape of the skin. Slices through the nape showed that the neck's skin ends in a small ledge just below the opening's edge. For its last 1 to 2 mm the skin turns back from the upright neck. On her right it also leans back at about 45 degrees over its last 6 mm. Those faces point 67 to 86 degrees below level, so the game's light from above leaves them dark. Each skin point at the back of the neck, from 8 mm below the opening's edge up to the edge, now moves forward onto the line of the neck below it when it lies behind that line. The line runs through the neck at 8 mm and at 16 mm below the edge. The move is full under the arch and fades out over 6 mm beyond its sides. This is the only change that the hair step makes to the head's own mesh. The cap is built on the moved edge, so it follows.
   - The first test of these fixes showed a new dark tooth in the hair's lower edge beside her left cuff. Three points of the shell had dropped 4.5 mm, to 2 mm below the hairline. They lie under the cap's lower edge beside the arch, and the step that keeps the hair off the head found the cap's underside nearest to them. The outward normal there points down and back, so the push carried them down. Before the ledge was flattened, the cap sat further back and pushed them up by chance. The push at the nape now never moves hair down. Its downward part is dropped, and where less than 30% of the push's length is left, the hair moves straight back from the head's middle instead.
2. The underside of the roll and the forehead.
   - The zigzags along the top of the underside were the shell's own baked strands. In the sculpt they curl under the roll, and they met the straight streaks of the underside at a sharp line. The shell's texels within 6 mm of the underside now blend into the same streaked fill. The blend is full at the underside and fades to nothing at 6 mm, along a smooth step. The fill's colour now comes only from the shell's texels beyond that reach, so that the band takes the tone of the roll above it instead of the dark underside of the sculpt's roll.
   - The first test of that blend left the two zigzags that Astra pointed at unchanged. Both lie at the middle of her forehead, where the roll's edge is about 85 mm above the eyes. The underside's zone ended 80 mm above the eyes, so neither the fill nor the blend reached them. The skirt is always part of the underside, so the skirt's texels in the forehead area now count at any height. The shell's texels within 6 mm of them blend too.
   - The straight shadow across the strip of skin between two locks on her left cheek first looked like a texture fault. The top of the strip is covered in the cover test, so a covered texel within 3 mm of skin that is not covered is now evened as if it lay right at the hair's edge. The test then showed the strip only 5 levels of brightness lighter, still about 30% darker at the top than below. The probe's texture view shows the strip's colour even from top to bottom, and the head's normal and roughness maps are even there too. The shadow is the lock above the strip, which shades it from the game's light. This round leaves it, because a lock shading the skin under it is correct.
   - The fine line on her right temple is the edge of the original game's painted hair in the head texture. The soft hairline finds dark spots on a grid of 1,024 by 1,024 texels. A grid texel at the paint's edge mixes hair and skin and often counts as light enough, so the change faded out over the paint's last few texels. Those texels kept part of their dark colour. The skin darkened over 14 texels toward the paint's edge, from 122 to 99 levels of brightness, and then stepped up to 127 on the untouched side. After the change, every changed texel of the full texture that is still darker than 97% of its target tone now moves toward that tone. The share of the move is its lack of brightness over 3% of the tone, up to the whole move. The share is then scaled by twice the strength of the hairline's own change at that texel, up to 1. The pass works only on skin more than 30 mm above the eyes, as the dark spots do. A first test without the scale and the height limit lifted 333,021 texels. These included texels that the hairline step had barely touched, and the pass wiped the eye shadow off both upper lids. With both limits, it lifts 114,826 texels. At the temple the skin now steps by 4 levels of brightness at the paint's old edge instead of 28.
   - The mark at her right temple lay within the band that the soft hairline shades as the hair's soft shadow. That shade was lowered from 15% to 8%.
   - The two blue-grey pixels beside her left fringe were the soft edge of the hair's outline against the room. The probe found no opening there.
   - The corner of the band's lower edge above her left brow, and its straight sections, are the outline of the original head's opening in the skin. This round leaves that outline as it is.
3. The ears.
   - The ears' normal map had come out of the bake pointing into the ear on 6,525 texels of her right ear, about 12% of it, and on 238 texels of her left ear. These lie mostly along the upper rim at the back, where a ray from the bake's cage can meet the far side of a fold first. An ear texel whose normal leans more than about 72 degrees from its surface now takes the normal, the colour and the roughness of the 16 nearest good ear texels.
   - The pointed patch in her right ear's lower fold had sharp steps of colour from the bake. Each ear's colour is now blurred within its islands by a box of 9 by 9 texels, twice, which spans about 1 mm.
4. The broad locks.
   - The probe showed that the sudden change of slope on her left lock's cheek edge, the short ticks and the step on her right lock lie on the outline of the shell's surface where it turns around the lock. They do not lie on its open edges, so the edge smoothing of the round before never reached them. The shell's inner points in the locks' area now get the same smoothing without shrinking, over their neighbours on the mesh. The open edges stay where they are. The smoothing fades out over 5 mm inside the area's top and its sides. The first test used 10 passes. They moved points by up to 10 mm, and both locks came out visibly thinner, with a frayed lower end on her left lock. The smoothing now runs 3 passes, and no point moves more than 1.5 mm, which is enough for steps and ticks of 1 to 2 mm.

**Fixes after Astra's seventh review.**
Astra's seventh review held the approval for a last local cleanup, with the blinks set aside. It passed the cuffs, the tails and the highlights, and it accepted the corner above her left brow and the shadow on her left cheek. It listed four fixes. These are the changes, in the order of Astra's list.

1. The nape seen from below.
   - The thin bright lip and the fine line across the nape lie where the neck's skin meets the scalp cap under the arch. The skin and the cap are separate meshes, so each has its own normals at the join, and the game's light falls on the two differently. Slices through the nape showed the difference. At the head's middle, the skin's last row of points tilted 33 degrees down from the neck. 15 mm to her right, the skin's last point tilted 12 degrees up, which made the bright lip, while the cap tilted 6 degrees down.
   - Near the join, both meshes now get the neck's own normal. Only the normals change, not the points. The neck's normal at each point of the opening's edge is the mean normal of the skin about 16 mm below that point, counting only skin more than 12 mm from the edge. It is averaged along the edge over 8 mm. Each point of the skin and the cap within 7 mm of the edge takes that normal in full. Further out, the share fades along a smooth step to nothing at 12 mm. The change is full under the arch and out to 6 mm beyond its sides, and it fades out over a further 6 mm.
   - The full share reaches 7 mm because the skin's opening has a point only every 8 to 12 mm across the nape. The skin's next row lies 6 to 7 mm below the edge, and a first try that reached only 4 mm left that row untouched.
   - Blender keeps such normals as custom normals on each face corner. KotorBlender's exporter writes the face corners' normals, so the game uses them. After the change, the skin and the cap at the join tilt 1 degree up at the middle, 2 to 3 degrees down at 15 mm to the side, and 5 to 6 degrees down at 25 mm. 64 points of the skin and 105 points of the cap changed their normals.
2. The right temple and the roll.
   - The blunt mark on her right temple is in the skin texture. A first look at the texture only sampled inside the mark, where it is even, and that pointed to a shadow instead. The sculpt painted a shadow along her right temple's hairline, about 15 mm wide. In the game, the skin there measures 100 to 125 levels of brightness, and just beyond it 160. The soft hairline takes its tone from a ring of clean skin 6 to 10 mm from the hair, and that ring lies inside the painted shadow. So the shadow kept its dark tone and ended in a blunt edge.
   - On the temples, the band along the hair and the dark spots now take their tone from a ring of clean skin 16 to 24 mm from the hair instead. The temples are the skin whose normal points sideways by at least 0.5, more than 12 mm above the eyes and no more than 25 mm behind them. The far ring's share of the tone rises from nothing to full as the sideways part of the normal goes from 0.4 to 0.6. It also rises over 8 mm inside the height and the depth limits, so the band has no seam where the temple meets the forehead.
   - The first test of this used only the normal to find the temples. High on the forehead, under the hair, the skin has large faces whose flat normals tilt sideways by different amounts. So the change acted on some of those faces and not on their neighbours, and darker triangles showed along the top of her forehead's hairline, 20 to 31 mm from the middle of the head and about 60 mm above the eyes. The far ring's share now also rises from nothing at 36 mm from the middle to full at 44 mm. The painted shadow lies 46 to 57 mm from the middle. In that test, the mark's pixels in the game went from 125 to 143 levels of brightness on average, and the blunt edge was gone.
   - The ledge above her right brow was the tapered end of the skirt's wall. After the pull toward the skin, the shell's open edge on her right temple still stood 2 to 3 mm off the skin, and the skirt closed that gap with a wall straight down. On skin that faces sideways by at least 0.5, the shell's open edge is now laid down to 0.2 mm inside the skin, where it lies no more than 4 mm off it. The points one step in from the edge move half of the way, so the lock thins out to its edge. This works only on her right temple. A test on both temples moved 41 of 51 points on her left temple, and it widened the strip of skin between two locks there, which Astra had accepted as it was.
   - The row of short bright strokes at the top of the roll's underside was the cap's front between 80 mm and 86 mm above the eyes. The underside's colour reached only 80 mm above the eyes on the cap, so that strip kept its old colour. The cap's texels now count up to the top of the skirt, which is 86.4 mm above the eyes on Bastila.
3. The left lock edges.
   - The broken thread beside the shorter fine point is a card that runs over the fine points. Cards in the locks whose points lie, for the most part, less than 12 mm behind the eyes are now dropped. Only the two fine points reach that far forward, and they are too narrow to hold a card. The other cards of the locks lie at least 22 mm behind the eyes. 3 cards were dropped by this rule.
   - The spur toward the longer point and the curl at the broad left lock's back edge were short cards of 5 points each. Cards in the locks with fewer than 6 points are now dropped. 3 cards were dropped by this rule.
   - The small corner on the cheek edge of her left lock lies on the shell's outline. The locks' surface smoothing now runs 6 passes instead of 3, and no point moves more than 2 mm instead of 1.5 mm.
4. The ridge above her right lobe.
   - The ear's colour was still made of flat patches 2 to 3 mm wide, left by the bake and the nearest fills, and one of them showed as a small triangle with a pale rim. The blur of each ear's colour now spans about 2 mm instead of 1 mm.
   - The ears' islands lie only a few texels apart in the texture. The first test of the wider blur mixed the colours of islands that do not meet on the ear, and it drew thin dark lines along her ear's rim and lobe.
   - The ears have 471 small islands. A second test blurred each island on its own, from its own texels only. That made each small island one flat colour, with a step at its edge, and her right ear showed many-sided flat patches.
   - The ears' colour is now blurred over the ear's surface in 3D, so the layout of the islands no longer matters. Each ear's texels are summed into a grid of 0.5 mm cells. The grid is blurred by a box of 3 cells on each side, twice, and each texel takes the blurred colour at its own point, read between the 8 nearest cells. On a test sheet with a sharp step of colour, this blur spread the step over about 2 mm on each side. 4 mm from the step, it cut the random noise between texels from 0.03 to 0.001 of full brightness.
   - The small triangle above her right lobe had a second cause. A check of the ears' texture layout found 316 texels that two ear faces share, and 313 of them belong to 17 pairs of faces that lie 8 to 10 mm apart. Almost all of them lie in one fold of her right ear. Blender's smart projection lays each group of faces that face about the same way flat in one island, and in that fold it laid three faces over faces of the fold's deeper layer. Those texels hold one colour for two places, so the fold showed the deeper layer's colour. In earlier rounds the same overlap showed as a pale ridge, and after the 3D blur as a darker triangle.
   - Before the ears are packed, `split_overlaps` in `head_hair.py` now finds every pair of ear faces whose texture areas overlap by more than 1% of the smaller face, leaving out faces that share a point of the mesh. It gives the faces of those pairs two groups, so that no pair has both faces in one group, and moves one group by a small step in the texture. The moved faces leave their islands, and the packing gives them room of their own. On the head of chain 13 it found 20 pairs and moved 8 faces. In the next test, the step found the same 20 pairs, moved 8 faces and left no pair overlapping. The pale ridge and the triangle above her right lobe were gone from the rest pictures.

**The motion.**
The plan asked for a choice between three ways to move the hair. The first is a dangly mesh with a sway weight on each vertex. The second binds the hair rigidly to the head bone `head_g`. The third is the hair module in `crates/loose_wear`. The hair is a dangly mesh, because kjk reads a dangly mesh in both of its sway modes. kjk's classic sway is the original game's spring. kjk's loose wear solver turns each piece of swaying vertices into a strand with its root where the piece meets held vertices. A rigid binding would keep her tails still.

The tails below the two gold rings sway, and so do the locks that hang in front of her ears. Everything on the head is held, and so is the cap. A held vertex gets a sway weight of 0. A swaying vertex gets 0.97 where it starts to hang and 0.86 at its tip, the values the original hair used. The sway settings are those of the original HAIR: displacement 0.035, period 3 and tightness 1. In the locks, a point within 4 mm of the skin would push into the cheek if it swayed. Each point of the locks therefore takes the share of the points within 8 mm of it that stand further off the skin than that, and its freedom is scaled by that share. The sway then fades in smoothly across the lock. A test of each point alone held single points among swaying ones, and the locks tore apart as they moved. Each hanging card is joined at one vertex to the swaying shell of its tail or lock, so that the strand solver moves both as one strand. All 59 hanging cards are joined.

The tails stay inside their gold rings. Astra's second review saw brown points of hair rise through the gold bands from behind. In the sculpt the hair passes through each ring at the ring's own radius, about 13.5 mm from its axis. Within a ring's height, every point of hair that lies outside the ring's inner side, and within 15 mm of it, moves in toward the ring's axis until it lies 0.8 mm inside the inner side. The inner side is measured height by height. The ring is cut into slices 1.5 mm tall along its axis, and in each slice that holds at least 20 points of gold, the inner side is the 5th percentile of the gold's distances from the axis. Between the slices it runs straight. Within the ring's height, a point of hair up to 4 mm inside the inner side also moves out onto it, so that the narrow bands sit on the hair. For 8 mm above and below the ring, the hair may flare out again, by 1 mm for each mm along the axis. The gold, the cap and the ears do not move. The first version used one inner side for the whole ring. Astra's third review then saw the narrow bands stand away from the hair, with skin showing through the gap. On Bastila the inner side lies 10.4 to 13.2 mm from the axis on her left ring and 10.0 to 13.5 mm on her right, and the rings are 28.5 mm and 31.0 mm tall. 223 points move on her left tail and 236 on her right, by 4.0 mm and 3.3 mm at the median and 13.5 mm at most.

**Results for Bastila.**
- The new HAIR has 20,093 vertices and 25,954 triangles, with the ears. 15,493 vertices are held and 4,600 sway. Before the arch at the nape, it had 21,912 triangles. The faces at the nape were cut into smaller ones so that the arch could bend. The cap's faces under the front roll and under the arch were also cut, which added 158 and 440 faces. The counts in this step change a little from run to run with the same sculpt. Four runs in a row gave 229 to 236 cards and 146 to 149 points moved over the forehead, so compare pictures between runs, not only counts.
- The original head drew HAIR and a second dangly mesh, `hairbangs`. The new HAIR holds all of her hair, so `hairbangs` is now an empty node with the same parent and place. KotorBlender exports only nodes that turn by quaternions, so the empty node turns by quaternions too.
- The whole head model has 49,066 triangles. The skin has 17,820 of them.

**Lessons.**
- The first texture coordinates of the shell were read through a reference that Blender frees when it leaves edit mode. The packed islands were then read from freed memory, and a fifth of the shell's faces pointed at black texels or into the strand half. Read the texture coordinates again after every trip through edit mode.
- The packing doubled the islands' height so that a square packing would fill the 2 by 1 half sheet. That spilled the islands into a second tile. Halving the width instead keeps every island in the first tile.
- The shell's two sides showed as black patches in every picture until the inner side was deleted. Before that, rays from outside met the shell's back 681 times and its front 873 times. After that, they met its front 1,557 times and its back once.
- A rule that also deleted shell faces facing the head skin within 25 mm removed the underside of the roll of hair over her forehead, which shows from the front. That rule was dropped.
- The first cap was built on a sphere around the head's middle. The opening reaches down in front of the ears, so some of its rings swung forward across her face. The height field over the edge's plane cannot do that.
- The black arch over her forehead in the Cycles pictures was not a texture. Cycles shades the back of a face with a normal map as black, and the arch was the back of the roll of hair. kjk culls those faces instead, so the arch was a see-through gap in the game. The back faces of the hair fixed it. The Cycles pictures now hide back faces as kjk does.
- A back face on exactly the same vertices as its front makes Cycles see through both after a transparent strand, so each copy sits 0.05 mm behind its front.
- The first hair texture had a black gold. 95% of the 73,118 metal texels were black, because Cycles bakes no diffuse colour for a metal. In the game the clasp and the rings looked dark brown, which first looked like the lack of metal reflections in kjk's pictures. Check the colour of every metal part in the texture itself, not only in pictures.
- The hook and the spike above her right temple were not loose pieces of the shell, so a rule that dropped small pieces there found nothing. They were folds of the diagonal lock's own shell. Look at a part-colour picture, with the shell in grey and each card in its own colour, before choosing a fix.
- The first groove at the back of the head pushed along the skin's normal and kept 2 mm off the skin. Only 23 points moved, because the skin is open under the hair at the back and its nearest points lay at the opening's edge. Pushing level toward the head's middle line works.
- The first guess at each gold ring's axis took the direction in which its points spread least. That works for a flat ring, but Bastila's rings are about as tall as they are wide. The rule that keeps the tails inside the rings then moved hair by 8 mm at the median, in the wrong direction on her right tail.
- The first ear choice kept the largest piece of the sculpt's face part on each side. The sculpt's mesh is cut along its texture seams, so on her right side the largest piece was a strip of the temple, 28 to 55 mm in front of the ear. Welding the pieces first and keeping only pieces behind the eyes found both ears.
- The first forehead fix moved every point to 2 mm off the skin. A lock is a thin tube, so its front and its back landed on the same height and folded through each other. Keeping a share of the distance above 2 mm keeps the two sides in order. The share was 30% at first and is 20% now.
- A part-colour picture with the shell's back faces removed overstates the openings, because the game draws those back faces. Draw the back faces in their own colour, the skin in another and the background in a third. Only the background then marks a real opening. At Bastila's temples that showed a slot of 6 to 7 mm between the shell's edge and the edge of the skin's opening, through which the game showed the room.
- The first hair texture had pink specks around both ears and at the temples. Rays from the shell and the cap had passed through gaps in the sculpt's hair and caught the skin of the sculpt's face. 164 faces of the shell and 62 faces of the cap had skin colour in their middle. 285 of the cap's 576 faces had the flat colour that marked unbaked texels.
- A full chain of export, pictures and sheets takes 50 to 60 minutes, and a picture shows what is wrong but not why. `game_probe.py` traces kjk's camera rays through the saved hair blend in one or two minutes. It skips back faces as kjk does, and it cuts the hair's texture where its alpha is at most 0.35, read from a copy of 1,024 by 1,024 pixels. It draws each part in its own colour, or the textures with `--skin-texture`, beside the game's own picture of the same spot, and it lists the faces that the rays met, with the point and the texture coordinates where a ray met each one. Map each spot that a review names to the camera's pixels first. Every cause in round 5 was found this way before anything changed.
- The see-through notch under the roll was not a hole in any one surface. The cap behind the forehead's edge dipped into a trough, the shell lay above it, and a fully transparent stretch of a card lay in between. A ray passed the card, ran along the trough and left the head on the far side.
- The game draws the head at a distance with smaller copies of the texture, and each texel of a smaller copy mixes the texels around it. A dark gap between two islands therefore shows as a dark outline at the islands' edges. Give each part its own corner of the sheet, and fill the empty texels around its islands with the islands' own colours. That held for the ears, and also for the border around the skin texture's islands along the skin's opening.
- The first nape arch was raised before the bake. The raised shell then baked from hair that no longer lay under it, and it showed as a flat dark patch above the neck. Raising it after the bake keeps the strands that were baked where the hair first lay.
- The first nape skin was chosen face by face on the cap. The cap has only 6 rings of 48 points, so almost no face lay wholly under the arch, and the cap still showed hair colour there. Choosing texel by texel fixed it.
- The first tone match of the nape read the skin at the very edge of the skin's opening. Half of those samples read the dark border around the texture's island, and the other half read the sculpt's painted hairline, which the soft hairline had left alone because it counted that skin as covered. The nape came out at half brightness. The match now skips dark samples, and the soft hairline counts cover with the arch raised.
- The first soft hairline multiplied each texel's colour by a ratio, and it turned the brown strip orange. Moving the local mean to the target tone, and keeping only the finer detail, evens the strip and keeps the pores. A test of cover along the skin's normal counted the strip under the overhang of the roll as covered. Cover is now the lack of a free line of sight from any of 16 cameras.
- The first nape arch pushed each raised point off the sculpt's skull. The sculpt's skull does not reach under the hair at the nape, so the nearest skull was the neck below, and the push dragged the outer hair 13 mm down instead of up. A second try slid each point along the head at its own distance, and it pulled the shell's two sides apart, so the inside of the hair showed. A straight lift, with a push off the game skin and the cap only where a point comes within 3 mm, works.
- The cards that hang were left out of the first rule that ends lock cards at the lock's edge. The locks in front of her ears sway, so almost every card there hangs, and the rule ended no card at all.
- A face pose picture of kjk's model viewer is a frame of motion, not a still pose. The viewer steps the clock in fixed steps up to the held time, so the swaying hair is caught mid-swing, the same way on every run. kjk's classic sway moves each vertex on its own spring, limited by its own sway weight. Two neighbouring vertices with very different weights therefore drift apart. To see the weights, draw the hair's faces from the side, coloured by weight, and mark every face that has both held and swaying corners.
- A painted shadow can hide behind the tone that a fix compares against. The clean tone beside her right temple was measured in skin that the sculpt had already darkened, so the smudge looked only slightly dark against it. Measure the texture's brightness across the spot before and after a change. A picture alone does not show whether the change acted at all.
- A test build must use the hair textures from its own run. One test reused the textures of an earlier run with a new mesh. The new mesh's texture coordinates no longer matched the old texture, and the colours came out scrambled.
- In the fifth round the probe again found every cause before a change. Thin cap triangles lay in the crease in front of each ear. A slit lay between the skirt and the skin at the head's outline. A card crossed the top ring of her right cuff. The short point of each tail belonged to the shell, not to the cards.
- A fork in a profile picture need not be a fork in one tail. Two tails that hang side by side show as two points in profile, because the camera's perspective moves the far one toward the middle of the picture. Run the probe with `--sides`, which draws the hair of her left side in green and of her right side in brown, before changing a tail's shape.
- A rule that pushes hair outward, such as the cuff fit that sets the bands on the hair, must leave the cards out. The cards hang loose around the shell, and a card pushed out to the bands' outer side shows over the gold.
- A fill that copies the single nearest texel leaves flat patches with sharp edges. A weighted mean of many nearest texels, with the strand sheet's pattern laid over it, reads as hair.
- A dark line where two surfaces meet need not be in either texture. Under the arch the skin's texture was even across the join, and the line was the last row of skin faces, which faced down. Cut the head and the hair into slices across the spot, and draw the skin, the cap and the shell in their own colours, before changing a texture.
- A picture taken from another height can show skin that every rest picture hides. Probe the spots of the closeups with the cameras lowered to their height.
- Check a baked normal map for normals that point into the surface. The ears' bake had 6,763 of them, almost all on one ear, and no picture showed them as such, only as odd patches of light.
- A smoothing of a mesh's open edges does not reach a bend in its outline that lies on the surface itself. Find out with the probe whether an outline is an open edge or a fold before choosing the smoothing.
- Cap every smoothing of a surface by the distance a point may move. Ten passes over the locks' surface moved points by up to 10 mm and changed the locks' shape, while the steps to remove were 1 to 2 mm.
- A fix in one place can move something else that depends on it. Flattening the skin's ledge at the nape moved the cap, the cap no longer pushed three points of hair up by chance, and they made a new tooth in the hair's edge. Compare every test against the last chain's pictures at all the reviewed spots, not only at the spot that was fixed.
- Check that a spot lies inside the zone of the rule meant to fix it. The zigzags lay 85 mm above the eyes, and the underside's zone ended at 80 mm.
- A pass that corrects texels by a rule of its own must be limited to the area that it is meant for. The pass for the last dark texels of the painted hair also met the eye shadow, which is dark on purpose. Compare the whole new texture with the last one, as a picture of their difference, after every change to a texture step.
- Before changing a texture for a dark area, look at the probe's texture view and at the material maps there. If they are even, the darkness is the game's light, such as a lock's shadow on the skin.
- Sample a dark spot's texture from inside the spot out to clean skin, not only around its middle. The mark on her right temple looked even in a small crop of the texture, because the whole crop lay inside the painted shadow. A change of the hair's geometry beside it then left the game's pixels at the mark exactly as they were, which showed that the cause was not a shadow.
- Count where a change acts before judging it by the one spot it was made for. The press of the lock's edge onto the skin was meant for her right temple, but 41 of the 51 points it moved lay on her left temple.
- Where two meshes meet, compare their normals across the join. Each mesh has its own normals there, and a difference of 10 to 30 degrees shows as a bright or a dark line under the game's light, even when the points meet exactly. Custom normals on the face corners fix it without moving any point.
- A rule that picks texels by the normal of flat faces works face by face. Where large faces meet at an angle, the rule switches on and off at their edges and draws their triangles on the skin. Pick such an area by position as well, with a soft limit.
- Check a texture layout for faces that share texels. Count, for every texel, how many faces cover it, and look at the pairs of faces that lie far apart on the model. A projection that lays a fold flat can put two layers of the fold on the same texels, and no change of colour can then fix the spot.
- Do not blur a texture with many small islands in the texture itself. Islands that lie a few texels apart in the texture are often far apart on the model, so a blur that crosses the gap draws a line along the island's edge. A blur kept inside each island flattens each small island to one colour. Blur over the model's surface in 3D instead, with the texels' own points.
- The points of an open edge can lie far apart. The skin's opening has a point only every 8 to 12 mm across the nape, so a fix that reaches 4 mm from the edge touched almost no points of the skin.

### Step H5 head export and checks

**Purpose.**
This step writes the finished head into the Track A mod's `override/` folder, as a model and six textures. It then checks the model against the original head, draws it in kjk without a window, and sends the pictures to Astra for review. **Milestone M4** completes when the owner approves the head. The Track A mod is then ready for separate download.

**Commands.**

```powershell
cd tools/character_remaster
# The model.
# The liner, lashes, hairline/ear bridges, and nape/speech finishing pass, then lid makeup and skin/complexion finishing.
python run_blender.py head_lashes.py --addons <abs>/vendor/blender_scripts -- `
  --head <abs>/sculpt/head/hair/<sculpt>-head-hair.blend --out <abs>/sculpt/head/eyes
python head_makeup.py --colour <abs>/sculpt/head/hair/<head_texture>.png --bake <abs>/sculpt/head/bake --eyes <abs>/sculpt/head/eyes
python head_skin.py --eyes <abs>/sculpt/head/eyes --hair <abs>/sculpt/head/hair `
  --body <abs>/track-a/paint --body-bake <abs>/track-a/bake --out <abs>/sculpt/head/finish
python run_blender.py game_export.py --addons <abs>/vendor/blender_scripts --log <abs>/track-a/export/<head_model>-export-run.log -- `
  --baked <abs>/sculpt/head/eyes/head-eyes.blend --out <abs>/track-a/<mod>/override `
  --model <head_model> --texture <head_texture>,<hair_texture> --report <abs>/track-a/export/<head_model>-export.json
python mdl_check.py replacement <abs>/original/<head_model>.mdl <abs>/track-a/<mod>/override/<head_model>.mdl --texture <head_texture>,<hair_texture>
# The skin's textures. The original skin texture's TXI says `clamp 3`, so the new one keeps it.
python tpc_write.py <abs>/sculpt/head/finish/<head_texture>.png <override>/<head_texture>.tpc --encoding dxt1 --txi "clamp 3"
python tpc_write.py <abs>/sculpt/head/finish/<head_texture>_n.png <override>/<head_texture>_n.tpc --encoding dxt5 --normal-map
python tpc_write.py <abs>/sculpt/head/finish/<head_texture>_rm.png <override>/<head_texture>_rm.tpc --encoding dxt5 --txi "skin_sss 0.24; skin_sheen 0.58; clear_coat 0.90; clear_coat_roughness 0.19; paint_roughen 0.04; clear_coat_highlight 2.45"
# The hair's textures (with pale-matched ears + ear SSS alpha) and pale-matched hands on the body texture.
python tpc_write.py <abs>/sculpt/head/finish/<hair_texture>.png <override>/<hair_texture>.tpc --encoding dxt5 --txi "blending punchthrough"
python tpc_write.py <abs>/sculpt/head/hair/<hair_texture>_n.png <override>/<hair_texture>_n.tpc --encoding dxt5 --normal-map
python tpc_write.py <abs>/sculpt/head/finish/<hair_texture>_rm.png <override>/<hair_texture>_rm.tpc --encoding dxt5 --txi "skin_sss 0.34; skin_sheen 0.38; clear_coat 0.55; clear_coat_roughness 0.22; paint_roughen 0.02; clear_coat_highlight 1.35"
python tpc_write.py <abs>/sculpt/head/finish/<body_texture>.png <override>/<body_texture>.tpc --encoding dxt1
# The head alone in kjk's model viewer, using --profile so models/<head_model>.toml applies.
python view_pictures.py shoot --profile <abs>/track-a/profiles/<mod>.toml --model <head_model> --rig head --out <abs>/pictures/after-h/rest --name rest
python view_pictures.py shoot --profile <abs>/track-a/profiles/<mod>.toml --model <head_model> --rig head --out <abs>/pictures/after-h/<pose> `
  --clip <clip> --hold <seconds> --name <pose>
python view_pictures.py shoot --game-copy <abs>/gamecopy/swkotor --model <head_model> --rig head --out <abs>/pictures/before-h/<pose> `
  --clip <clip> --hold <seconds> --name <pose>
# The whole character in the game's scenes, and the sheets that compare them with the body's pictures.
python pictures.py --set closeups --profile <abs>/track-a/profiles/<mod>.toml --out <abs>/pictures/after-h/closeups
python compare_sheets.py --before <abs>/pictures/after-a --after <abs>/pictures/after-h --out <abs>/pictures/sheets-h --sets closeups turntable classic
python compare_sheets.py --before <abs>/pictures/before-h --after <abs>/pictures/after-h --out <abs>/pictures/sheets-h --sets `
  --poses talk-open laugh-jaw laugh-lids talk-blink eye-turn listen
python astra_pack.py --out <abs>/astra/zips <abs>/astra/H5-head-review
```

Run `pictures.py` once each for the sets `closeups`, `turntable` and `classic`. Every picture command passes `--headless` to kjk, so no game window opens. The export takes about 6.5 minutes on the RTX 4070 Ti SUPER machine.

The face poses for Bastila were these. Each one holds a clip at one moment.

| Pose | Clip | Seconds | What it shows |
|---|---|---|---|
| talk-open | `talk` | 0.17 | The mouth open while talking |
| laugh-jaw | `tlklaugh` | 1.00 | The jaw at its lowest in a laugh |
| laugh-lids | `tlklaugh` | 2.67 | The lids at their lowest in a laugh |
| talk-blink | `tlknorm` | 14.40 | A blink while talking |
| eye-turn | `pause2` | 0.67 | The eyes turned to one side |
| listen | `listen` | 1.70 | The face while listening |

The picture sheets of the poses put the original head beside the new head, from the front and from the front left. `compare_sheets.py --poses` makes them. Each pose is one row of four pictures, cropped to the box that holds the head in all four, and each sheet holds three poses.

**Results for Bastila.**
- The model has 9 meshes and 60,302 triangles after the final H5 polish, forehead hair-card, and lower-lash pass (up from 51,632 after chain 14, with 466 hairline root and ear-bridge ribbons plus 54 lower-outer liner/lash strips added to `head`, and 15 swept forehead/temple 4K hair cards added to `HAIR`). The skin `head` has 18,385 vertices and 25,080 triangles, and it uses 16 bones with at most 4 bones per vertex. The hair `HAIR` is a dangly mesh with 21,130 vertices and 27,230 triangles, and it carries both ears. Each eyeball has 1,920 triangles. Each blink sheet has 1,922 triangles with its lashes and liner, against 572 before the eye task. Each row of teeth has 64 and the tongue 180.
- The Track A mod also ships a client-only facial settings file, `models/p_bastilah.toml`, which opts Bastila's head into capped eyelid blink gain (`gain = 1.48`, `max_turn = 30.5` degrees) and the coarticulated speech rig (`coarticulation = true`).
- `mdl_check.py` passes the new model as a replacement for the original. No mesh has more than 65,535 vertices, no skin uses more than 16 bones, and no vertex has more than 4 bone links. No bone moved, no bind pose changed, and every hook stayed.
- The six textures are 4,096 by 4,096 pixels with 13 mips each. The colour and the roughness maps of the skin are DXT1, and the normal maps and the hair's colour are DXT5. Together they take 100 MB.
- kjk loads 1 model, 9 meshes and 6 textures, with 0 missing. Its log also counts 17 refused parts, and it counts 17 for the original head as well.
- The original head drew two hair meshes, `HAIR` and `hairbangs`. The new head draws 9 meshes against the original's 10, because `hairbangs` is now an empty node.

**Astra's reviews of the head.**
Each review task is a folder under `astra/` named `H5-head-review`, `H5-head-review-2` and so on, and `astra_pack.py` packs it into a zip. Each task sends Astra's earlier reviews with the new pictures, so that Astra can say which of its fixes are done. Astra's answer goes into the task's `returned/` folder.
- The first and second reviews held the approval. Their fixes covered the mouth, the eyes, the hairline, the gaps under the roll of hair, the cuffs and the hair colour.
- The owner then had the diagonal lock across her forehead removed. The third review held the approval with seven fixes. The first three were the openings under the roll at her temples, the lower teeth while she talks, and loose threads beside the fine points on her left cheek.
- The fourth review task, `H5-head-review-4`, sends the head after the skirt reached the slots at her temples, the forehead strip was evened out in the texture, the lower teeth moved down by 7.32 mm in all, the rings were fitted height by height, the cards at the clasp were dropped, and the hair's ridges were brightened. In `head-turn.png` the hair's median now measures `#2c1b0d` to `#2e1b0d`, and the brightest tenth of the front roll measures `#4c2e18`, against `#362113` in the third review.
- The fourth review held the approval with five fixes. The mouth passed in all six poses. The room still showed through the root of her left fringe, and the longer point beside her left eye changed shape between poses.
- The fifth review task, `H5-head-review-5`, sends the head after the round of fixes described in step H4. The cap rose under the front roll, the skirt closed gaps from 1.5 mm, the painted hairline was evened out, the lock cards end at the lock's edge, the sway fades in smoothly across the locks, the cuffs were fitted in sectors, the tails end in one point, the nape rises in an arch, and the ears were matched to the skin. The head then had 48,060 triangles.
- The fifth review held the approval with six fixes. The two fine points on her left cheek passed in all six poses. The square block of hair beside her left cuff and a hard line across the neck under the arch were the main faults.
- The sixth review task, `H5-head-review-6`, sends the head after the round of fixes that followed the fifth review, described in step H4. The nape's lower edge was lifted column by column, and the cap under the arch follows the neck. The underside of the roll and the centre division have smooth colour with strand streaks. The skirt tapers at its ends and its feet sink into the skin. The ears' joins and marks were evened. The cards stay under the gold rings. The task also sends `tails-in-profile.png`, a probe picture with each side's tail in its own colour, which shows that each fork in profile is the far tail. The head then had 49,022 triangles.
- The sixth review held the approval with four fixes, apart from the blinks. It passed the cuffs, the highlights and the tail tips, and it withdrew its request to merge the two points of each profile. The fixes were a dark wedge at the nape, the zigzags and marks at the roll and the temples, two marks on her right ear, and steps and ticks on the broad locks.
- The seventh review task, `H5-head-review-7`, sends the head after the round of fixes that followed the sixth review, described in step H4. The painted hair left on the back of the neck was evened, and the skin's ledge under the nape was flattened. The skirt joins the underside's smooth colour at any height, and the roll's strands blend into it. The last dark texels of the old painted hair at the temples were lifted. The ears' inverted normals were refilled and their colour softened. The locks' surface was smoothed by at most 1.5 mm. The head now has 49,066 triangles. The task explains that the shadow on the strip of skin between two locks on her left cheek is the lock's own shadow.
- The seventh review held the approval for a last local cleanup, with the blinks set aside. It passed the cuffs, the tails and the highlights, and it kept the shadow on her left cheek and the corner above her left brow. The fixes were a bright lip and a fine line at the nape seen from below, the mark and the ledge at her right temple with a row of short strokes in the roll, a thread, a spur and a curl at the left locks, and a small pale-rimmed triangle above her right lobe.
- The eighth review task, `H5-head-review-8`, sends the head after the round of fixes that followed the seventh review, described in step H4, and with Astra's new eyes, lids and lashes. The skin and the cap at the nape share the neck's normal. The temples take their tone from clean skin beyond the painted shadow. The right temple's lock edge lies on the skin. Short cards and cards over the fine points are dropped. The ears' colour is blurred over their 3D surface.
- The eighth review held the approval for one last small cleanup, with the talking blink set aside. It passed the right temple mark and roll, the right ear ridge, the cuffs, the tails, and the highlights, and accepted the minor left-lock slope change at dialogue size. It asked for three remaining fixes: narrow a newly noticed forked skin opening at her right temple, clean up front-left lash-line joins across poses, and blend the remaining fine nape line under Enhanced lighting.

**The final polish, hair seams, complexion, and next-gen lip sync pass (`H5-polish-and-lipsync-1`).**
After inspecting the eighth review and a 30 fps in-game close-up speaking video (`pictures/videos/bastila-speaking-closeup.mp4`), the owner gave five art and animation directions plus marked-up screenshots of three hair disconnects (the left-temple oval hole, the bare strip above both ears, and the disconnected baked-hair blotch below both earlobes). Astra implemented the first pass (new Rust `model_file.rs` and `speech.rs`, `head_finish.py`, `head_skin.py`, and updated `head_makeup.py` and `head_lashes.py`) before hitting its ChatGPT usage limit; the parent agent picked up from that checkpoint, refined the hairline, skin relief, nape neck weights, tongue damping, nasolabial speech coupling, and all three marked-up hair gaps on both sides, verified the Rust gate and renders, and promoted the finished assets to `track-a/bastila-hd/`.
- **Hairline transition and hair-to-ear seams (`head_finish.py`, `head_skin.py`).** The hard cap edge along the forehead and temples is replaced by 365+ tapered 3D root ribbons sweeping back into the hair over a 3,100-fibre feathered root bed on `p_bastilah04.png`. A 16-ribbon fan closes the right-temple fork, and a 32-ribbon curved fan plus dark scalp backing fills the left-temple oval hole completely. Above both ears, 28 sweeping ribbons per side project onto the combined `head + HAIR` surface (skipping the protruding ear helix cartilage at `|x| > 73.5`, `y < 10`, `z < 150`) to bridge the hair over the ear root seamlessly, paired with 9 fine sideburn wisps strictly in front of each ear (`y` in `+12` to `+22` mm). Below and behind both earlobes, the disconnected brown baked-hair smudge is lifted to clean pale neck skin forward of `y = -25` mm while dark roots tuck behind the back hair. At the nape, `neck_g` weights near the cap join (`|x| < 36`, `y < -49`, `dz > -15` mm) transfer smoothly to `head_g` so animated head pitch no longer kinks the boundary strip.
- **Complete lower-outer eye mascara, 3D lower lashes, and full talking blinks (`head_makeup.py`, `head_finish.py`, `crates/game/src/model_file.rs`).** `head_makeup.py` computes exact 2D perpendicular distance to the real curved lower eyelid polyline extended cleanly into the outer corner wing so dark charcoal-plum mascara, fine outer lash clusters, and darkened lower-outer `lining` waterline wrap uniformly all the way around both outer-bottom edges without pale breaks. `head_finish.py` (`lower_lashes()`) adds a sleek dark lower-outer liner bead and 26 fine 3D lower eyelashes per eye (copying nearest lower-lid skin vertex weights so they stay locked during expressions). Client-only `[eyelids]` settings in `models/p_bastilah.toml` (`gain = 1.48`, `max_turn = 30.5` degrees, loaded only when the same mod supplies the MDL) scale smaller lid rotations and cap them cleanly so talking blinks (`tlknorm` at 14.40 s) close both eyes completely without over-rotating the deepest laugh.
- **Photorealistic real-time skin SSS, dual-lobe specular, and bounded 4K skin maps (`crates/game/src/material_maps.rs`, `crates/game/src/odyssey.wesl`, `head_skin.py`).** Following an owner-approved Nano Banana skin reference pass, `material_maps.rs` and `odyssey.wesl` add opt-in per-texture `skin_sss` and `skin_sheen` TXI tuning (stored in `MapParams::glow.z/w` and masked per-texel by `1 - rm.a` inside `HAS_PAINT_COAT`, keeping eyeballs, teeth, brows, lashes, hair, and all non-skin surfaces untouched, while suppressing mirror SSR on skin). Living skin receives wavelength-dependent wrapped diffuse subsurface scattering with warm hemoglobin terminator bleed and backlit cartilage translucency evaluated with a softened epidermal normal, paired with crisp pore-broken dual-lobe GGX micro-oil specular using the full tangent normal and a soft grazing peach-fuzz rim sheen. `head_skin.py` produces a cool porcelain-ivory complexion with rose-pink hemoglobin blush zones, cool under-eye/temple undertones, `tanh`-bounded fine youthful micro-pores (preventing dark cavity outliers around the chin/mouth by keeping skin cavity `>= 212/255`), crisp vertical lip furrows, and DXT5 `_rm` skin/oil alpha masks on both `p_bastilah04_rm.tpc` and the ear island of `p_bastilah_hr_rm.tpc`.
- **Next-generation lip sync (`crates/game/src/speech.rs`, `crates/audio/src/clip.rs`, `crates/game/src/dialogue_view.rs`, `head_finish.py`).** Opt-in `[speech] coarticulation = true` in `models/p_bastilah.toml` drives a deterministic, seek-safe facial speech rig on top of KOTOR's `.lip` tracks and decoded voice audio (`Clip::rms_10ms`). It fixes the 16-shape `talk` clip endpoint indexing (`N - 1 = 15` intervals instead of 16, which previously sampled B/M/P roughly 23 ms early), integrates the heavier jaw over a wider coarticulation window (`29` ms) than the nimble lips (`17` ms), preserves hard B/M/P bilabial lip seals against adjacent loud vowels, modulates articulation with the decoded voice's smoothed RMS envelope, calibrates rounded/spread/dental phoneme poses, damps `f_tonguetip_g` so the tongue stays behind the incisors, and couples subtle mid-face nasolabial lift (`f_lns_g` and `f_rns_g`) to wide vowels and vocal energy (resetting cleanly at line end). On the mesh, `head_finish.py` couples mouth-corner weights (`f_lmc_g`, `f_rmc_g`) into 201 cheek vertices and lowers the front incisal edge of `teethU` by up to 1.7 mm so upper teeth read naturally during speech.
- **Swept forehead hairline, diagonal strand, and right-temple wisp (`head_finish.py`, `head_skin.py`).** Following an owner-approved Nano Banana concept pass based on original 2003 Bastila, `forehead_cards()` adds 15 smooth 3-vertex arched 4K hair cards directly onto `HAIR` (using the bottom-half alpha-feathered dense, clumped, and wispy strips of `p_bastilah_hr.png` with `constraints = 0.0`, inserted before `neck_join()` so cap face indices and split normals remain intact): 8 shingled combed cards sweeping continuously from the crown hair roll diagonally down across the forehead to the right hanging lock, 3 tight cards forming the iconic slender separated diagonal forehead strand, and 4 cards bridging the upper right temple seamlessly into a delicate gossamer comma-curved wisp beside the outer right eye corner. `head_skin.py` pairs these with subtle warm ambient-occlusion contact shading and scalp root grounding on `p_bastilah04.png`, plus matched glossy hair-card strip roughness (`p_bastilah_hr_rm.png`) and warm chestnut highlight lift (`p_bastilah_hr.png`).
- **Verification and owner M4 verdict.** `mdl_check.py replacement` passes on the live mod; `cargo fmt --all -- --check`, `cargo clippy -p audio -p game -p launcher --all-targets -- -D warnings`, `cargo clippy -p launcher --all-targets --no-default-features -- -D warnings`, and `cargo test --release -p approved_tests -p launcher --features rig --test model_files` (3 tests covering `model_file::parse`, `LidGain::turn`, and `speech::weights`) all pass. Before-and-after 30 fps speaking videos are saved at `context/bastila-next-gen/astra/H5-polish-and-lipsync-1/returned/bastila-speaking-compare.mp4` and `pictures/videos/bastila-speaking-closeup-v2.mp4`, and the 1:1 concept-to-in-game hairline showcase is saved at `context/bastila-next-gen/astra/H5-polish-and-lipsync-1/returned/pictures/hairline-1to1-showcase.png`.

### Step B1 kjk-UE skeleton specification and Unreal test FBX (Track B)

**Purpose.**
Before Track B builds a combined glTF body-and-head model on the Unreal Engine 5 mannequin layout, step B1 specifies every bone of the kjk-UE skeleton and builds a standalone stick-figure test FBX for **decision D4** (verifying Compatible Skeletons and bone axes inside Unreal Engine 5).

**Status for Bastila.**
- The full 119-bone specification is written at [SKELETON-KJK-UE.md](SKELETON-KJK-UE.md) (UE5 mannequin Quinn scaled by 0.94 to match Bastila's limb proportions, plus KOTOR face bones and 15 engine hooks).
- `tools/character_remaster/ue_reference_body.py` computes the reference bone positions and angles and writes `context/bastila-next-gen/track-b/unreal-check/kjk-ue-reference.json`.
- `tools/character_remaster/blender/ue_skeleton_fbx.py` generates `context/bastila-next-gen/track-b/unreal-check/kjk-ue-test.fbx` with the 24-second axis probe animation and self-checks all 119 bones to within 0.001 degrees and 0.001 cm on re-import into Blender.
- **Not yet run:** Decision D4 (importing `kjk-ue-test.fbx` into Unreal Engine 5, marking it compatible with the UE5 mannequin, and checking the probe animation and stock mannequin clips) and steps **B2 through B8** (fitting Bastila's combined mesh to the kjk-UE skeleton, glTF `.glb` export, kjk glTF skinned-model loader, animation conversion/retargeting, cloth/IK, and Track B visual verification) have not been started yet.

**The blinks.**
The new head's blinks close the eyes only partly. The face clips turn each lid node by 17 to 29 degrees, and that moves the blink sheet's edge by only 4.5 to 7 mm. The new eye opening is 9.3 mm tall. The original head has no real eye openings, and its blink sheet covers the whole eye. These are the shares of each opening that the blink sheet covers at the deepest moment of each clip, on her left eye and then her right.

| Clip | Left | Right |
|---|---|---|
| `tlklaugh` | 0.50 | 0.48 |
| `tlknorm` | 0.63 | 0.65 |
| `pause1` | 0.40 | 0.53 |
| `pause2` | 0.49 | 0.25 |
| `listen` | 0.38 | 0.40 |
| `dead` | 0.51 | 0.56 |

A full blink needs one of three changes, and each one needs the owner's decision. The first moves both lid nodes about 17 mm deeper into the head, so the same turn sweeps the sheet's edge about 9 mm. The laugh turns the lid node by 28.6 degrees, so it would then likely push the sheet through the lower lid. The second adds an option to kjk that scales the turn of a model's lid nodes and stops it when the lid is closed. The third gives Bastila her own face clips, which breaks the rule that the head keeps the original animations.

**The eyes, the lids and the lashes.**
The owner looked at the eyes in the game and compared them with the approved painting `sheet-front.png`. The upper lid looked like a beige arc laid over the eye, and it did not meet the lashes. The painting has dark lashes, a winged liner and smoky shadow on the lids, and the owner asked for that look at rest, half closed and closed. The cause was that the game head had no lashes at all. The sculpt has its lashes as separate geometry, with 61,003 triangles, but step H3 builds the game mesh without them and bakes the texture without them. So the game showed the bare skin of the upper lid's edge.

The owner gave this task to Astra as `astra/H5-eyes-1`, with permission to change the meshes and the textures but not the bones, the nodes, the weights or the animations. Astra wrote two scripts, `head_lashes.py` and `head_makeup.py`. They run after step H4 and before the export, and step H3 and step H4 need no change.
- `head_lashes.py` builds the liner and the lashes as part of each blink lid's own mesh, so they move with the lid. Each lid gets 24 groups of three curved fibres and 6 longer lashes at the outer corner, 78 fibres per eye and 156 in all. Each fibre has a separate back face, because the game draws only the front of each face. A rolled dark margin runs along the lid's edge and ends in the liner's wing at the outer corner.
- The same script raises the lid sheet's leading edge by 0.28 mm under the fold. It moves the upper rows of the sheet forward by up to 0.80 mm, so that they clear the cornea when the eyes look up. It sets the eyeball's points back by 1.05 mm inside each eye node, and it extends the two inner lining rings back by 1.25 mm to meet them. In the laugh, the eyeball had passed through the lid sheet by up to 0.69 mm. After the change, no tested point of either lid sheet entered an eyeball in any of the 2,072 tested frames from 8 clips.
- `head_makeup.py` paints the lids. It blends a plum shadow into the crease and tapers the liner toward the temple. It gives the lid sheet and the skin above it matching colours, so the sheet no longer shows as a separate band when it comes down. It softens the bright white of each eyeball toward the corners and leaves the iris as it was. The lashes take their colour from a 40 by 40 pixel patch of unused skin texture, dark plum at the root and softer brown at the tip.
- The bake had left 3,780 transparent texels on her left lid sheet and 3,929 on her right. They drew a black arc when the sheet came down. The makeup step makes those texels opaque. It also spreads the new colours 5 pixels past the texture seams, so the game's smaller copies of the texture do not pull in the old pink edge.
- The pink spot on her right upper lid was the skin of the upper lid itself, 1.14 to 2.04 mm in front of the blink sheet. The new paint covers it.
- The head grew from 49,066 to 51,766 triangles. The 2,700 new triangles are 1,560 for the fibres and 1,140 for the two rolled margins. Each lid grew from 572 to 1,922 triangles. The model still has 9 meshes and 6 textures, and the skin still uses 16 bones with at most 4 per point.
- The makeup changes 3.11% of the colour map's pixels, 1.03% of the normal map's and 1.48% of the roughness map's. The export now writes all three of the skin's maps from the makeup step, not only the colour.

Astra measured how far the lids close as the share of each eyeball that a straight front view no longer sees, compared with the head's own rest pose. The measure leaves out the loose lash fibres. A negative number means that more eyeball shows than at rest.

| Pose | Left before | Right before | Left after | Right after |
|---|---:|---:|---:|---:|
| talk at 0.17 s | 0% | 0% | 0% | 0% |
| tlklaugh at 1.00 s | 34% | 33% | 91% | 90% |
| tlklaugh at 2.67 s | 50% | 48% | 100% | 100% |
| tlknorm at 14.40 s | 63% | 65% | 77% | 77% |
| pause2 at 0.67 s | 7% | -7% | 8% | 5% |
| listen at 1.70 s | -3% | 3% | -3% | -1% |

The deepest laugh now closes both eyes, because the laugh also raises the lower lids. The talking blink still closes only about 77% of each eye, so the owner's decision on the blinks still stands. Astra recommends the second option for it. That option is an opt-in setting in kjk that turns the smaller lid rotations further and stops each lid where it meets the lower lid. A single scale without that stop would push the deepest laugh too far.

Astra listed these remaining flaws. The painting has softer lash tips and a brighter eye. Fine strands still show jagged edges at close range. The liner looks thicker at the outer corner from her front left. A faint curve marks where the two lid surfaces overlap in the deepest laugh. A rigid lid that turns about one axis cannot stretch the fold or sweep the lashes around the corners the way a real lid does.

**Lessons.**
- Check that every part of the sculpt that the paintings show reaches the game. The lashes were real geometry in the sculpt, but the game mesh and the bake both left them out, and nothing in the pictures named them as missing.
- KotorBlender exports only nodes that turn by quaternions. The empty node that replaced `hairbangs` first turned by Euler angles, and the export stopped with "Object 'hairbangs' must have Quaternion rotation mode".
- A helper object that only the bake needs must be removed before the blend is saved. The sculpt's face part stayed in the first saved hair blend. KotorBlender did not export it, because it had no game flags, but it made the saved file much larger.
- Check every metal part's colour in the texture itself. The gold looked dark in kjk's pictures, which first looked like the missing metal reflections. The real cause was a black base colour from the bake.

**Real-time hair and outfit flap physics (`loose::Tresses`).**
After the hairline, pale photorealistic skin SSS, and lower-lash mascara passes, real-time physics was authored and verified across all 6 owner-approved dangling zones on `p_bastilabb` and `p_bastilah` (10 XPBD strands, 83 solver points across 6 meshes, running in `< 0.12 ms` per frame):
- **Body (`tools/character_remaster/blender/body_physics.py`, `p_bastilabb.mdl`):**
  - Converted `backflaps` (the two upper-back shoulder strips, 1,062 vertices in 2 clean welded components) from a static `SKIN` mesh to a `DANGLYMESH` parented to `torsoUpr_g` with `0.0000 mm` world-space rest drift (`2` independent strands, max freedom `0.86`).
  - Reparented `LLegFlap` and `RLegFlap01` from `lthigh_g` / `rthigh_g` to `pelvis_g` (`0.0001 mm` rest drift) so the outer thigh flaps hang vertically from the hip belt under gravity instead of tilting rigidly with the femur bones during strides.
  - Replaced flat horizontal pin cutoffs with curved top-edge rim pinning (`pin_rim_m = 0.012 m`, pinning only the `1.8%–3.2%` of vertices tucked directly into the belt/shoulder seam, plus tiny `< 20`-vert strap clips) followed by a C² quintic `smootherstep` freedom gradient (`ramp_frac = 0.25` on `Frntflap`, `LLegFlap`, `RLegFlap01`, and `backflaps`; `ramp_frac = 0.40` on `Object06` to glide smoothly over the glute curve without poke-through; max freedom `0.94` on hip flaps, `0.86` on `backflaps`), eliminating the rigid top-cap crease/seam when flaps swing.
- **Hair (`tools/character_remaster/blender/hair_physics.py`, `p_bastilah.mdl`):**
  - Welded all 24 previously detached outer pigtail hair cards AND all 29 gold tie-band components into their same-side braid cores using 1 zero-alpha bridge triangle per piece (`UV = (0.125, 0.4921875)` in a 64×64 transparent patch of `p_bastilah_hr.png`).
  - Raised the braid pin root above the gold tie bands (`z >= -0.048 m`) so the gold tie bands tilt and swing kinetically with the 4-segment braids below them (`max_freedom = 0.78`), while keeping all 15 forehead/temple hairline cards, scalp, ears, and crown clasp rigidly pinned (`constraints = 0.0`).
  - Tuned tight top hinges on the left/right front face-framing cheek locks (`z < +0.036 m`, max freedom `0.58`) so they ride cleanly on the face-cleared spline without clipping into Bastila's cheeks.
- **Solver (`crates/loose/src/tress.rs`, `crates/loose/src/solver.rs`, `crates/loose/src/body.rs`, `crates/loose_wear/src/hair.rs`):**
  - Added `Hair::flap()` (`hang = 0.96`, `drive = 0.18`, `bend = 0.016`, `thickness = 0.042`) for supple vertical-hanging leather flaps and `Hair::hair_strand()` (`hang = 0.80`, `drive = 0.042`, `bend = 0.0045`, `thickness = 0.025`) for head dangly hair (`solid = false` so layered human hair cards are not stiffened by `width^4`, while skinned Twi'lek lekku keep `solid = true`).
  - Added `Solver::new_tress` with a tight `0.5 mm` rest-pose collision margin (eliminating the `5 mm` inward sink that let hair clip into cheeks/neck and flaps sink into thighs), full bone-segment collision, and outward-directed `out_along` push across leg, head, and trunk capsules so striding thighs sweep flaps strictly outward/forward without leg clipping.
  - Added deterministic left/right strand asymmetry (`±22%` damping/bend/drive spread) to break robotic mirror-symmetric braid bobbing during walking, and increased strand resolution (`SEGMENT = 0.032`, `MOST_SEGMENTS = 10`).
- **Verification:** Both promoted live models (`p_bastilabb.mdl` and `p_bastilah.mdl`) pass `mdl_check.py replacement`. Headless 30 fps 1280×720 motion captures (`bastila-physics-v4-showcase.mp4`) and 3× zoomed hip/back strips across idle, slow walk, sprint, turns, jumps, and lightsaber strikes verified seam-free full-flap vertical leather drape, zero leg/glute/face/neck clipping, kinetic gold tie bands, and natural asymmetric walking braids.

## 6. Checklist for starting the next character

Complete every item in this checklist before running step 0.2 on a new character.

### Tables to read

Read both 2DA tables from the game installation, or extract them first with `extract.py`.
- **`appearance.2da`.** Find the character's main row and every alternate or cutscene row (for Bastila, rows 4 `Party_NPC_Bastila`, 375 `Party_NPC_Bastila_CUTSCN`, and 381 `Party_NPC_Bastila_SLAVE`).
  Record the model type (`modeltype`, such as `B`), the body model column (`modelb` or the matching armour column), the body texture column (`texb`) plus its variation suffix, and the normal head row index (`normalhead`).
- **`heads.2da`.** Look up the `normalhead` row number (row 1 for Bastila).
  Record the head model name (`head`), and check whether the head texture column overrides the texture or stays blank so the head keeps the texture named inside its MDL file.

### Numbers and facts to record

Run `extract.py` and `mdl_census.py` and record these numbers before starting step 0.3.
- Record the project folder name (`context/<project>/`) and the target mod folder name.
- Record all body model names, cutscene or alternate body model names, and the head model name.
- Record the full supermodel chain from the body model up to the root supermodel (for Bastila, `s_female03`, `s_female02`, `s_female01`, `s_male02`, and `s_male01`).
- Record the body texture name, the head texture name, their pixel dimensions, their TPC encoding, their mip counts, and any TXI directives.
- Record each model's total node count, total triangle count, drawn triangle count, and hidden bone-shape meshes.
- Record every drawn mesh's name, kind (`skin`, `dangly`, or `mesh`), triangle count, vertex count, texture name, exact bone list (confirming 16 bones or fewer per skin), and dangly settings (`period`, `tightness`, `displacement`, and constraint count).
- Record the exact list of face bones and hook dummy nodes.
- Record the character's bounding box height and camera rig heights in metres (chest, body aim, eyes, head aim) from the bind pose, plus the height thresholds needed by `sculpt_align.py`, `sculpt_parts.py`, and `sculpt_collar.py` (neck cut, collar top, and hair or skin cutoffs).
- Record the evenly lit stage module and sole coordinates (`<x>,<y>,<z>,<facing>`) for `pictures.py`, and the sunlit stage module and coordinates for step 0.5.

### Owner approvals across milestones M0 to M4

The owner approves the work at five fixed milestones before the next phase starts.

| Milestone | When it happens | What the owner approves |
|---|---|---|
| M0 | After steps 0.2 to 0.6 | Round trip passes with no visible change, baseline before pictures exist with `KJK_PBR=1`, tangent test has a verdict on task E1, and Astra passed its check |
| M1 | After steps 1.1 to 1.4 | Open questions in the design list are decided (`design-list-approved.md`), all four reference sheet views pass outline checks and visual review, and material label masks pass |
| M2 | After steps 2.1 to 2.4 | Chosen sculpt is approved from the 8 colour and clay turntable renders and the close-up renders of chest, hardware, boots, and collar back |
| M3 | After steps A1 to A8 | Track A body passes `mdl_check.py replacement`, clean headless logs, before-and-after Astra review, and frame-time check |
| M4 | After steps H1 to H5 | Track A head and hair pass likeness, lip-sync, and close-up checks, clearing Track A for separate download |
