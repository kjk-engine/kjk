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
- `look` names the eyes, the brows, the lashes and the hair, and gives them their colours.
- `skin` holds a tone and layers such as `freckles`, `lipstick`, `stubble` and `wrinkles_eyes`. `skin_layers.py` lists all layers.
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

A painted picture gives a skin its soft colours. `skin_structure.py` computes everything that is smaller than about 1.5 millimetres. It draws the cells, the furrows, the pores, the lines of the lips, the wet rims of the eyelids and the shadow at the roots of the lashes in millimetres on the surface of the head. So nothing is stretched, and no seam shows.

```
$P textures/skin_structure.py $W/hero/textures/chars/bastila female --freckles 0.25
```

The tool keeps the painted pictures in the folder `first` of the skin, and every run starts from them. It also writes the masks for the wrinkle, freckle, lipstick and eyeliner sliders of the creator.

`skin_library.py` makes new skins from the plain skin of each gender. `skins.json` lists them. Each entry names the colour of the neck, and says how old, wrinkled, freckled, spotted or red the skin is.

```
$P skin_library.py
$P skin_bank.py $W/hero/stage
```

The first command makes all 14 skins of the list, and takes about 6 minutes for each pair. The second command writes them into a mod for the character creator.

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

## Light on packed models

Every packed model must have `diffuse` and `ambient` at 1.0. `kjk mdl pack` uses 0.8 and 0.2 when the file beside the model does not name them. With those values a model takes only about 3% of the light of the surroundings, and every shadow turns grey and too dark. `build_head.py` and `body_models.py` set both values. For a model that another tool packed, call `common.take_all_light(<model>)`.

## Checks

Run these after you change the head, the rig or the sliders.

| Command | What it checks |
|---|---|
| `check_faces.py` | 1,200 random faces from all sliders. No lid, lip or tooth may pass through another part. |
| `check_mouth.py --shapes` | The lining of the mouth and the teeth stay behind the lips in 131 expressions. |
| `neck.py` | The head meets the body's ring at the neck without a gap. |

## Files

| File | Task |
|---|---|
| `common.py` | Paths, the head model, the body, and shared geometry. |
| `base_faces.py` | The base face of each gender and its place on the body. |
| `neck.py`, `neck_band.py` | The join of head and body, in shape and in the skin pictures. |
| `head_parts.py`, `build_head.py` | All meshes of a head, their weights, and the packed model with three detail levels. |
| `teeth_fit.py` | Moves the teeth of a face back by up to 4 mm, until no expression pushes them through the skin. |
| `expressions.py`, `rig_fit.py`, `drivers.py`, `face_bones.py` | The face controls, the bones that carry them, and the `.kjkface` file. |
| `face_sliders.py`, `guards.py`, `head_bank.py` | The face sliders, their safety limits, and the slider bank for Studio. |
| `shapes.py`, `original_looks.py` | The ready-made faces and what the people of the games look like. |
| `skin_layers.py`, `stage.py`, `body_models.py` | Skin recipes, textures, and the bodies of a mod. |
| `textures/skin_structure.py`, `textures/skin_marks.py` | The fine structure of a skin, and its wrinkles, spots and pigment. |
| `skin_library.py`, `skins.json`, `skin_bank.py` | The library of skins, and the skins of a mod for the creator. |
| `textures/details/` | The pictures of the eyes, brows, lashes and teeth. |
| `hair_fit.py`, `hair_bank.py` | Puts a hair style on any head, and writes the hair files for Studio. |
| `export_gltf.py` | The export for Unreal Engine and Blender. |
| `lining.py`, `lid_normals.py`, `occlusion.py` | Small repairs that keep mouth, lids and nostrils clean. |
| `textures/`, `hair/`, `fitting/` | The tools for skins, hair and clothes. |
