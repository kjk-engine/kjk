# Hero characters

These tools build the realistic people for `kjk-studio`, KOTOR, KOTOR II and Jedi Academy. They also export finished people for Unreal Engine and Blender.

A character has two models. The head hangs on the `headhook` of the body, just like the original heads. So every original animation, conversation and head swap keeps working.

## What the parts are

| Part | Where it comes from |
|---|---|
| Body | The MHR body in `tools/mpfb_mannequin`. The owner approved its shape on 2026-12-21. |
| Head | Google GNM Head version 4, under the Apache 2.0 license. It was made from scans of real heads. |
| Skin | Painted pictures that are projected onto the head, and maps for pores, roughness, thin parts and cavities. |
| Hair | Hair cards from the hair library. Each style is fitted to the head and follows its shape. |
| Clothes | Garments that are fitted to the body once and then follow every body slider. |

All work files lie in `tools/mpfb_mannequin/work_mpfb/hero`. That folder is not in the repository, because it holds data that was made from the games' own files. Below, `$W` stands for `tools/mpfb_mannequin/work_mpfb`, and `$P` stands for `$W/head_sources/venv/Scripts/python.exe`.

## Make a mod with the base man and the base woman

```
$P stage.py $W/hero/stage --body $W/h4_body/mod2
```

The mod holds both bodies, both heads, all textures and the slider banks. This command adds the hair styles:

```
$P hair_bank.py $W/hero/stage
```

Then open the mod in Studio. Appearance 4 is the woman and appearance 6 is the man.

```
kjk-studio character k1 --mod $W/hero/stage --appearance 4
```

[`docs/CHARACTER-CREATOR.md`](../../docs/CHARACTER-CREATOR.md) describes the character creator and all its commands. A character that you save there is a character file, so `character.py` can build it too.

## Make one finished character

A character file describes the person. `$W/hero/characters/bastila.json` is a complete example.

```
$P character.py $W/hero/characters/bastila.json $W/hero/bastila --body $W/h4_body/mod2
```

The result replaces the head and the body models that the file names under `models`. You can give several character files to put several people into one mod.

These are the parts of a character file:

- `face` is a file with the shape of the face. `likeness.py` writes it.
- `expression` is how much of the picture's own expression the person always wears, from 0 to 1.
- `adjust` holds small corrections by hand, such as `{"brow_height": 0.3}`. The names and the range are those of the face sliders.
- `sculpt` holds changes by hand in millimetres, for what no slider can reach, such as the rim of a nostril or a bag under the eye. `sculpt.py` describes the entries.
- `brow_pull` is how much of the frown in the game's clips the face shows, from 0 to 1. The clips of Bastila hold her brows together and low all the time. With 0 they can still raise her brows. Her expressions do not change.
- `brow_lift` is how far the inner ends of the brows go up in an expression, where 1 is as far as on other faces. Brows that are low beside the nose need more, or a sad face does not look sad. From about 2 the forehead gets a dent.
- `look` names the eyes, the brows, the lashes and the hair, and gives them their colours.
- `skin` holds a tone, how much to even out blotches (`even`, from 0 to 1) and layers such as `freckles`, `lipstick`, `stubble` and `wrinkles_eyes`. `skin_layers.py` lists all layers. The layers for make-up need their pictures first (`textures/makeup_look.py`).
- `models` names the head and the body of the game that the character replaces.

## Make a face from a picture

```
$P find_landmarks.py points.npz picture.png
$P likeness.py points.npz face.npz --gender male --group 2
```

The first tool finds 729 places on the face. The second tool finds the most likely real face whose places land on them. It keeps the expression and the camera apart from the face, so a smile or a wide lens does not change the person. It prints how far the face differs from an average face.

Use several pictures of the same head when you have them. `original_heads.py` draws every original head of both games from seven sides and fits all seven at once.

Use only pictures of game characters, of yourself, or of people who agreed to it.

## Make the skins

A painted picture gives a skin its soft colours. `skin_structure.py` computes everything that is smaller than about 1.5 millimetres. It draws the grains, the pores, the lines of the lips, the wet rims of the eyelids and the shadow at the roots of the lashes in millimetres on the surface of the head. So nothing is stretched, and no seam shows.

Real skin is not one colour. `skin_colour.py` holds how much redder, yellower and lighter each of 17 areas of a face is than the forehead, and how rough its shine is. The numbers come from measured scans and photographs of real people. The `areas` value of a skin scales these differences, and 0 leaves them out. The `marks` value adds a few faint red points and one to three small moles.

```
$P textures/skin_structure.py $W/hero/textures/chars/bastila female --freckles 0.25
```

The tool keeps the painted pictures in the folder `first` of the skin, and every run starts from them. It also writes the pictures behind the wrinkle, freckle, lipstick and eyeliner sliders of the creator.

The wrinkles of the forehead and the cheeks are folds of the skin, and nobody should paint them as dark lines. The skin between two furrows of the forehead is a soft roll, and the cheek hangs over the lip as a step. The colour picture stays almost the same inside a furrow, so the lamps make its shadow. The wrinkles of a moving face (`textures/skin_moving.py`) lie in the same places and deepen the ones at rest. The pictures `layers/wrinkles_forehead_n.png`, `layers/wrinkles_eyes_n.png` and `layers/wrinkles_mouth_n.png` are normal maps with green pointing up. A character whose `skin_look` has `wrinkles` needs no wrinkle layers in its `skin`, because both would add up.

`skin_library.py` makes new skins from the plain skin of each gender. `skins.json` lists them. Each entry names the colour of the neck, and says how old, wrinkled, freckled, spotted or red the skin is.

```
$P skin_library.py
$P skin_bank.py $W/hero/stage
```

The first command makes all 14 skins of the list, and takes about 6 minutes for each pair. The second command writes them into a mod for the character creator.

## Put on make-up

```
$P textures/makeup_look.py $W/hero/characters/bastila_2.json $W/hero/textures/chars/bastila_2
```

This tool paints the pictures of nine layers on the shape of this one face, such as `lid_shade`, `wing`, `lip_color` and `contour`. It measures them from the lids, the lips and the cheekbones, so a wing starts exactly at the corner of the eye. Run it again after every change of the face's shape. The `skin` of the character file then sets the colour and the amount of each layer.

## Export for Unreal Engine or Blender

```
$P export_gltf.py $W/hero/cast p_bastilaba p_bastilah $W/hero/export/bastila --fbx --lods
```

The export joins head and body into one skeleton with 53 bones. The bones have the names of Unreal's mannequin. The face gets 60 face shapes. 52 of them have the names that Apple's ARKit uses, so face capture apps such as Live Link Face drive them without a mapping. The other 8 move the tongue, the cheeks and the lips.

The folder holds one `.glb` and one `.fbx` file for each of the three detail levels, and all pictures as `.png` files.

Both formats were opened in Blender 5.2 and checked there with closed lids, an open jaw, a smile and bent limbs. Nobody has imported them into Unreal Engine yet. These are the planned steps for Unreal Engine 5:

1. Import `p_bastilah.fbx` as a skeletal mesh. Turn on "Import Morph Targets" and leave the skeleton field empty, so that Unreal makes a new skeleton.
2. Open the mesh and add `p_bastilah_lod1.fbx` and `p_bastilah_lod2.fbx` as LOD 1 and LOD 2.
3. Turn off "sRGB" in the textures that end in `_orm`, `_n` and `_thin`. In the `_orm` pictures, red is occlusion, green is roughness and blue is metal. The normal maps have green pointing up, so turn on "Flip Green Channel" in them.
4. Give the face and the body the shading model "Subsurface Profile". `_face_thin` shows where light shines through the ears and the nostrils.
5. Give the hair, the brows and the lashes the shading model "Hair" and turn on "Two Sided". The blend mode is "Masked" for the hair and "Translucent" for the brows, the lashes and the wet line of the eyes.
6. Make an IK Rig and an IK Retargeter from the mannequin to this skeleton. Unreal finds the chains by the bones' names. The mannequin has more bones in its spine and its fingers, and the retargeter spreads the movement over the bones that exist.

## Make the face move like a real one

GNM comes with a set of face controls that somebody made by hand. Its smile lifts the chin and leaves the eyes still. A real smile lowers the chin, lifts the cheeks, widens the nostrils and narrows the eyes. So `muscles.py` measures three controls on thousands of scanned expressions instead: `lip_corner_puller`, `cheek_raiser` and `nose_wrinkler`. The pull at the corners of the mouth keeps the lips closed at every strength.

Two muscles make the mouth wider, `lip_corner_puller` and `lip_stretcher`. Each of them flattens the lower lip, and in a wide smile their effects add up. The lower lip then kept about 71% of its height. The lower lips of 15 filmed women keep 84% in such a smile, and those of 15 filmed men keep 93%. So `rig_fit.py` takes 80% of this flattening away on the heads of women and all of it on the heads of men. The line where the lips meet does not change.

The face moves on 83 bones. After you change a control, solve the bones again and write the rig. The first command takes about 3 minutes. The last one shows every expression on 28 random faces and smooths the places where a few triangles of the skin turn over. It takes about 30 minutes.

```
$P face_bones.py 76 8 again
$P face_bones.py 76 rig
$P check_smile.py
$P untwist.py 76
```

The expressions themselves are in `crates/face_act/src/cues.rs`. The check tools read them from there.

The heads speak with the crate `face_act`, which `docs/FACE.md` describes. The tools in [tools/face_lines](../face_lines/README.md) prepare the voice lines of both games for it.

## Work fast

- `creator_mod.py <mod folder>` builds the whole mod of the character creator in about 3 minutes. Give it the names of the steps to build only a part: `shapes`, `stage`, `skins` and `hair`.
- Results that did not change come from the folder `hero/kept`. You can delete that folder at any time. It grows with every change of the tools, because results of the old code stay there. `check_emotions.py` does not save its random faces.
- Skins are made on the graphics card. One skin takes about 35 seconds and 4.5 GB of the card's memory (`KJK_GPU_GB=4.4`).
- Every tool that uses the graphics card or much memory should start through the job queue of the PC.

## Light on packed models

Every packed model must have `diffuse` and `ambient` at 1.0. `kjk mdl pack` uses 0.8 and 0.2 when the file beside the model does not name them. With those values a model takes only about 3% of the light of the surroundings, and every shadow turns grey and too dark. `build_head.py` and `body_models.py` set both values. For a model that another tool packed, call `common.take_all_light(<model>)`.

## Checks

Run these after you change the head, the rig or the sliders.

| Command | What it checks |
|---|---|
| `check_faces.py` | 1,200 random faces from all sliders. No lid, lip or tooth may pass through another part, and no triangle of the skin may show its back. |
| `check_smile.py` | The size of the teeth and of the open smile, compared with photographs of six smiling women. |
| `check_emotions.py female male --count 200` | Every expression with open, half closed and closed eyes, on 200 random faces of each gender. It prints how many triangles show their back and how large they are, how far teeth come through a lip, how far the lids cross, and how many faces have such a fault. |
| `check_mouth.py --shapes` | The lining of the mouth and the teeth stay behind the lips in 141 expressions. |
| `neck.py` | The head meets the body's ring at the neck without a gap. The turn of the head spreads evenly over the skin of the neck, so that the skin under the chin does not fold into itself. |

## Files

| File | Task |
|---|---|
| `common.py` | Paths, the head model, the body, and shared geometry. |
| `base_faces.py` | The default face of each gender (`FACES`) and its place on the body. The average of all scans is only used for measuring. |
| `muscles.py` | The movements of a smile and of a wrinkled nose, measured on scans. |
| `face_measures.py` | Named distances and angles of a face, and the edges of the lips as a viewer sees them. |
| `creator_mod.py` | Builds the whole mod of the character creator. |
| `neck.py`, `neck_band.py` | The join of head and body, in shape and in the skin pictures. The lowest row of the head lies on the body's skin, and the throat bends smoothly from there up to the chin. The body's pictures are coarser than the head's, so the finest relief of the head fades out towards the join. |
| `head_parts.py`, `build_head.py` | All meshes of a head, their weights, and the packed model with three detail levels. |
| `finer.py` | More points on the chin, along the edge of the jaw and on the throat, wherever the outline would show corners. Only the packed skin has them. Hair, beards and sliders are still fitted to the points of the head model. |
| `jaw_skin.py` | Chooses at most four bones for each point of the chin, the jaw and the neck, because the game allows no more. A point also counts how much its error differs from the errors of its neighbours. When each point chose alone, lines and small steps showed under the chin when the mouth opened. |
| `lash_bones.py` | Three bones for the upper lashes of each eye. They keep the lashes in front of the skin when the brow comes down, and they turn the lashes down when the eye closes. The first build of a head takes about 3 minutes longer because of them. |
| `lids_meet.py` | Extra controls that let the lids of a head touch in a blink without crossing, at rest and in every expression. There is one for each eye and each of seven muscles. |
| `lip_tuck.py` | Measures how the lower lip of a head reaches the upper teeth for an F or a V, and how strong the smile of the head may be. It weakens the smile where the mouth would get too wide, or where the lower teeth or more than 0.2 mm of the gum above the six front teeth would show. It also closes the jaw a little for these sounds on a head whose upper teeth would come through the lip. |
| `crowns.py` | Gives the teeth the size and the shape of real crowns. The biting edges are slightly rounded, and the row follows a soft arc. |
| `settle.py` | Repairs one face while its head is built. It moves the teeth down where the upper lip hides them, moves them back, tucks the lining of the mouth behind the cheeks, and changes the bones' shares of this one face until no triangle of the skin shows its back in any expression. It leaves the edges of the eyelids alone at first, because `lids_meet.py` fitted them. It changes them only where a fold touches them, and it keeps the version with the fewest folds and with eyes that close. Where that is not enough, it makes the control that folds the skin up to 70% weaker. A face without these faults stays as it is. |
| `teeth_fit.py` | Moves the teeth of a face down by up to 2.5 mm, until 1.2 mm of the upper teeth shows when the lips part. It then moves them back by up to 4 mm, until no expression pushes them through the skin. |
| `expressions.py`, `rig_fit.py`, `drivers.py`, `face_bones.py` | The face controls, the bones that carry them, and the `.kjkface` file. |
| `turned.py`, `untwist.py` | Finds triangles of the skin that show their back, and smooths the shares of the bones that all heads start from. |
| `smooth_sliders.py` | Changes the face sliders by up to half a millimetre where a mix of them folds the skin of the resting face. It practises on 4000 random faces. The men needed `--count 12000`, because rare mixes of their sliders fold as well. It rewrites `face_sliders_female.npz` and `face_sliders_male.npz` in the `hero` folder. |
| `face_sliders.py`, `guards.py`, `head_bank.py` | The face sliders, their safety limits, and the slider bank for Studio. |
| `shapes.py`, `original_looks.py` | The ready-made faces and what the people of the games look like. |
| `sculpt.py` | Small changes of one face by hand, in millimetres. |
| `skin_layers.py`, `stage.py`, `body_models.py` | Skin recipes, textures, and the bodies of a mod. |
| `textures/skin_structure.py`, `textures/skin_marks.py` | The fine structure of a skin, and its wrinkles, spots and pigment. |
| `textures/skin_grain.py` | The fine relief of a skin. It has small grains in rows, as the scans of real faces show. |
| `textures/makeup_look.py` | The pictures of the make-up layers, painted on the shape of one face. |
| `textures/skin_colour.py` | The colours of the areas of a face, and the uneven pattern of blood and pigment. |
| `skin_library.py`, `skins.json`, `skin_bank.py` | The library of skins, and the skins of a mod for the creator. |
| `textures/details/` | The pictures of the eyes, brows, lashes and teeth. |
| `hair_fit.py`, `hair_bank.py` | Puts a hair style on any head, and writes the hair files for Studio. |
| `export_gltf.py` | The export for Unreal Engine and Blender. |
| `lining.py`, `lid_normals.py`, `lid_fold.py`, `occlusion.py` | Small repairs that keep mouth, lids and nostrils clean. `occlusion.py mouth` makes only the picture of the mouth. |
| `textures/`, `hair/`, `fitting/` | The tools for skins, hair and clothes. |
