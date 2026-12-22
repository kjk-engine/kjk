# Clothes, armour and equipment for the hero characters

These tools put a garment on the two hero bodies. A garment is fitted once. After that it follows all 28 body sliders and every animation, and the skin that it always covers is left out of the model.

There are three kinds of things to wear:

| Kind | Examples | How it is worn |
|---|---|---|
| Outfit | Shirts, trousers, skirts, robes, armour, shoes | It becomes a part of the body model and gets a movement for every body slider. |
| Hat | Hats and helmets | It is a model of its own on the head bone. The face sliders move and scale it as one piece. |
| Equipment | Holsters, lightsaber hilts, backpacks | It hangs on one of ten slots. A slot stays outside of the body on every shape. |

In the commands below, `$W` stands for `tools/mpfb_mannequin/work_mpfb`, and `$P` stands for `$W/head_sources/venv/Scripts/python.exe`. Set `PYTHONUTF8=1` and `OPENBLAS_NUM_THREADS=4` first. Results go to `$W/hero/outfits`, which is not in the repository.

## Add an outfit

1. Put the garment's files into `$W`. The tools read `.glb`, `.gltf`, `.obj` and MakeHuman's `.mhclo`. Use only garments whose licence allows it, such as CC0 or CC BY.
2. Write a first outfit file. This command reads the garment and lists its materials and meshes.

   ```
   $P fit.py new female_coat01 $W/downloads/coat.glb female
   ```

3. Open `outfits/female_coat01.json`. Set the label, the layer, the slot, the author and the licence.
4. If the file also holds the body that the garment was made on, name that mesh in `body_meshes`. This gives the best result.
5. Fit the outfit and check it. This takes 5 to 10 minutes.

   ```
   $P fit.py fit female_coat01
   ```

6. Look at it in clay. Skin is red and underwear is green, so everything that comes through the cloth is easy to see.

   ```
   $P fit.py picture female_coat01,female_shoes01 coat.png --bodies base,0,3 --poses=-1,0,7
   ```

7. Write it into a mod folder that Studio can open. Name all outfits that the character wears.

   ```
   $P fit.py export $W/hero/outfits/my_mod female_coat01 female_shoes01
   ```

The export starts from the undressed characters in `$W/hero/stage`. Another folder can be named with `--base`. That folder is only read, and it needs the same body model.

The export makes two folders. `my_mod` holds the version 2 slider bank with all sliders and their corrections. `my_mod_v1` holds a version 1 bank for a Studio that cannot read version 2 yet.

## The outfit file

These fields are needed:

| Field | Meaning |
|---|---|
| `name` | Up to 24 small letters, digits and `_`. The words `bare`, `clothed`, `underwear` and `undw` are not allowed, because Studio uses them for the body itself. |
| `label` | The name that people see. |
| `gender` | `female` or `male`. This is the body that the garment is fitted to. |
| `source` | The garment's file. The path starts at `$W` or is a full path. |
| `author`, `licence` | Who made it, and `CC0`, `CC BY`, `own` or `private`. |
| `layer` | `skin`, `under`, `middle`, `outer` or `belt`. It sets the distance to the skin: 1.5, 3, 5, 8 or 12 mm. |
| `slot` | `torso`, `legs`, `feet`, `hands`, `head`, `belt`, `back` or `whole body`. |

These fields are optional:

| Field | Meaning |
|---|---|
| `chest_fit` | How the garment holds the chest: `natural`, `supported` or `compressed`. The usual value is `supported`. Outfits that are worn together need the same value. |
| `over` | A list of outfits that are worn below this one, for example the shoes below trousers. They have to exist as outfit files. |
| `tints` | The names of the parts that can get another colour. |
| `body_meshes` | The meshes of the file that are the body the garment was made on. |
| `made_on` | `ours` means that the garment was made on our own base body. |
| `meshes`, `without` | Only these meshes are read, or these meshes are not read. |
| `leave_out` | Parts that are taken away. The entries look like those of `rigid`. |
| `rigid`, `soft` | Parts that keep their form, and parts that do not. An entry is `{"piece": 3}`, `{"material": "metal"}` or `{"box": [[x, y, z], [x, y, z]]}` in metres on our body. |
| `hide`, `show` | Skin that is always or never left out. After a change here, `fit.py hide <outfit>` is enough and no new fit is needed. The zones are `head`, `neck`, `chest`, `belly`, `hips`, `upper arms`, `forearms`, `hands`, `thighs`, `shins` and `feet`. |
| `clearance` | The distance to the skin in metres, in place of the layer's own value. |
| `taut` | How much of the hollows of the body the cloth spans, from 0 to 1. |
| `hang` | How much loose cloth hangs straight down from the widest part, from 0 to 1. The usual value is 1. |
| `reach` | How far a push spreads over the cloth, in metres. The usual value is 0.03. |
| `boots` | `true` for a whole outfit that has shoes in it. |
| `ground` | `false` leaves the sole below the foot. Normally the sole is moved up so that it stands on the ground. A sole that leans by more than 2 degrees is always turned level first. |
| `soles` | `false` leaves the lowest 2.2 cm of a shoe soft. |
| `refine` | `false` keeps the triangles as they are. Normally coarse garments get finer triangles, so that they can bend with the body. |
| `scale` | A size that is multiplied with the file's own size. |
| `roughness` | From 0 for a mirror to 1 for wool, when the garment has no picture for it. |
| `pictures` | Pictures for a material that the file does not name, such as `{"metal": {"color": "plate.png"}}`. |
| `stiff`, `room` | For hats. `stiff` keeps a helmet's proportions, and `room` is the space around the skull in metres. |

## Hats and the hair below them

A hat is an outfit file with the slot `head`. Fit it in the same way. Then press the hair styles that are worn with it:

```
$P fit.py fit female_hat01
$P fit.py hair female_hat01 bob_female braid_female
$P fit.py export $W/hero/outfits/my_mod female_hat01
```

Each hair style becomes a new style folder in `$W/hero/outfits/hair`, for example `bob_female_female_hat01`. `hair_bank.py` and `build_head.py` can use it like any other style. Hair that lies deep inside the hat is left out, and the hair at the edge is pressed flat.

Studio of today cannot hang such a hat on a head. For pictures, this command writes head models that hold the hair and the hat. It prints the line to type in Studio for each of them.

```
$P fit.py preview $W/hero/outfits/my_mod female_hat01 bob_female braid_female
```

The export writes the hat's model and `mpfb_gear/<hat>.json`. That file tells the engine how each face slider moves and scales the hat, and which hair belongs below it.

## Slots for equipment

There are ten slots: `belt_left`, `belt_right`, `back`, `chest`, `thigh_left`, `thigh_right`, `hand_left`, `hand_right`, `head` and `face`.

A slot is a patch of points on the skin. A flat plane is laid over the patch, so that no point of the patch lies above it. The back of the object goes on this plane. X points to the side, Y points up, and Z points away from the body.

```
$P fit.py slots                       checks all slots with typical objects
$P fit.py slots $W/hero/outfits/my_mod    also writes mpfb_gear/slots_female.json and slots_male.json
```

This command draws a character with a yellow box on every slot. Each box has the size of a typical object.

```
$P fit.py picture female_sportsuit01,female_shoes01 slots.png --objects --bodies base,0,3 --poses=-1,0
```

`$W/hero/outfits/<outfit>/info.json` tells under `slot lift` how thick a garment is at each slot. Move the object out by that distance when the garment is worn.

## What the check prints

`fit.py check <outfit>` measures the garment on the base body, on every slider end, on 7 heavy stacks of sliders, on 200 random bodies, in 13 poses of the game, and with 5 stacks in all 13 poses. The numbers also go to `$W/hero/outfits/<outfit>/check.json`.

| Number | Meaning | Good value |
|---|---|---|
| skin above | The part of the drawn skin below the garment that comes out through it and can be seen | 0 % on standing bodies, less than 0.5 % in poses |
| deepest | How far the worst place comes out | |
| underwear above | The same for the underwear | |
| least gap | The smallest distance between garment and skin. Shoes have a negative value, because their sole lies inside the unseen foot. | more than 0 |
| layers crossed | The part of all places with two layers where the lower one lies above the upper one | less than 0.5 % |
| holes in the cloth | Triangles of the garment that were left out although they can be seen on a standing body, or in a pose with no other cloth behind them | 0 on standing bodies, less than 30 in poses |
| skin missed | Triangles of skin and underwear that were left out, have no cloth in front of them and no cloth close behind them. A few of them lie deep inside a sleeve or below a hem, where nobody looks. | less than 100 |
| stretch, squash | How much longer or shorter the edges of the triangles get. The worst 0.5 % are left out. | |
| turned triangles | Triangles that face the other way than on the base body. In a pose, they are the sharp folds at the armpits, the knees and the crotch, or a flap that has twisted. | less than 1 % on standing bodies, less than 7 % in poses |

Always look at pictures too. The numbers do not tell whether a garment looks right.

## When something looks wrong

| Fault | What to try |
|---|---|
| The garment is placed wrongly, turned or far too big | Name the body in `body_meshes`, or set `scale`. The first lines of the fit tell which body or skeleton was found. |
| A buckle or a plate bends | Add it to `rigid`. |
| A small piece of cloth stays stiff | Add it to `soft`. Connected pieces under 10 cm are hard unless you say otherwise. |
| Skin comes through in a pose | Raise `clearance`, or add the zone to `hide` when the garment covers it completely. |
| There is a hole at a neckline or a cuff | Add the zone to `show`, and run `fit.py hide <outfit>`. |
| The cloth clings to the chest or the belly | Raise `taut`. |
| Toes come through a closed shoe or boot | Add `feet` to `hide`. The whole foot is left out then. |
| Trousers and shoes cut through each other | List the shoes in `over`. |

## How it works

1. **The source body.** `source_body.py` finds the body that the garment was made on: our own body, the MakeHuman body, a body in the same file, a skeleton, or landmarks of the garment itself. It also finds the scale, the axes and the facing.
2. **The warp.** `register.py` lays the source body onto ours. `warp.py` carries the garment along with a smooth warp that is made from about 1,500 body points. Folds, seams and buckles keep their form.
3. **Hard parts.** `rigid.py` finds buckles, buttons, plates and soles. They only move, turn and change their size as one piece.
4. **Clearance.** `base_fit.py`, `contact.py` and `push.py` lift the garment off the skin and the underwear. The lift is the smoothest one that is large enough, so it makes no lumps. `layers.py` keeps the order of all layers, and `hollows.py` lets loose cloth span the hollows of the body.
5. **Skin weights.** `weights.py` copies the weights of the skin below. Where the cloth hangs free, it fills them in smoothly. Skirts go over from one thigh to the other. A loose strip that is narrower than 16 cm, such as the flap in front of the legs, gets even weights across its width, so it hangs flat and does not twist when the legs part. Upper layers move like the layer below them.
6. **Poses.** `pose_fit.py` tries 13 poses and gives the garment up to 8 mm more room where it needs it. Openings get up to 3 mm. A collar follows the neck of the head model, because the body model ends at the collarbones. The male body model has no neck bone, so the collars of men stay with the chest.
7. **Sliders.** `follow.py` works out how the garment moves with each of the 104 female and 101 male channels. Then it tries 7 heavy stacks and 60 random bodies and shares what is still missing among the channels. It does the same with the 7 stacks in all 13 poses.
8. **Hidden skin.** `cover.py` looks at every triangle of the skin from 18 directions, on all test bodies and in all test poses. Skin that nobody can see is left out, with a margin of 1.5 cm around all visible skin. The same step leaves out the parts of the underwear, of the lower outfits and of the garment's own lower layers that nobody can see.
9. **Export.** `export.py` adds the garment to the body model, compiles the textures and writes the slider bank. The body mesh without underwear is left out of a dressed model.
10. **Smaller models.** The packer makes two smaller models for the distance, with half and a quarter of the triangles. `lods.py` then tucks covered skin inward by 3 mm and 9 mm, because large triangles of skin and cloth would cut through each other. The export prints how much skin shows through the clothes in all 13 poses, before and after.

The idea of a garment that is fitted to one body and then warped to others is also used by Unreal's MetaHuman. No code, file or data of Epic Games was used here.

## Files

| File | Task |
|---|---|
| `fit.py` | The command line. |
| `core.py` | Paths, the bodies and small mesh helpers. |
| `outfit.py` | Reads the outfit file, runs all steps and keeps the result. |
| `read_files.py`, `subdivide.py` | Read the garment files and make coarse garments finer. |
| `source_body.py`, `register.py`, `warp.py`, `place.py` | Bring the garment onto our body. |
| `rigid.py`, `base_fit.py`, `push.py`, `contact.py`, `layers.py`, `hollows.py`, `rays.py` | Hard parts, clearance and layers. |
| `underwear.py`, `below.py` | The underwear and the outfits that are worn below. |
| `weights.py`, `motion.py`, `pose_fit.py` | Skin weights and poses. |
| `follow.py` | The movement for each slider. |
| `cover.py`, `zones.py` | The skin that is left out. |
| `headwear.py`, `hair_under.py`, `gear.py` | Hats, the hair below them and models of their own. |
| `slots.py` | The slots for equipment. Their points are kept in the folder `slots`. |
| `model_space.py`, `bank_file.py`, `textures.py`, `export.py`, `lods.py` | Write the mod. |
| `proof.py`, `look.py` | The checks and the clay pictures. |
