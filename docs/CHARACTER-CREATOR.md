# The character creator in Studio

The character creator makes a head and a body from sliders, faces, skin layers,
hair and clothes. It then writes a finished character for the game. It is the left
panel of Studio's Character Preview.

The creator starts when the shown character comes from a mod folder that holds
a version 2 slider bank (`mpfb_morphs/<body>.mpfbm`). `HERO-CHARACTERS-PLAN.md`
describes the format of the bank, of the hair files and of the character files.
A version 1 bank still opens the older panel of `mpfb.rs`.

    kjk-studio character k1 --mod <mod folder> --appearance 4

Appearance 4 is the woman and appearance 6 is the man.

## Files

The creator reads these folders of the mod. All of them can be missing, and
then the panel hides what it cannot offer.

| folder | what it holds |
|---|---|
| `mpfb_morphs/` | the slider banks `mpfbf.mpfbm` (woman) and `mpfbm.mpfbm` (man) |
| `mpfb_hair/` | hair styles and beards, one `.kjkhair` file each |
| `mpfb_skins/<mpfbf or mpfbm>/` | the plain face: `face_color.png`, `face_rough.png`, `face_normal.png`, `face_cavity.png`, `face_thin.png` |
| `mpfb_skins/<mpfbf or mpfbm>/layers/` | one mask for each skin layer, such as `freckles.png`. The three wrinkle layers are normal maps with green pointing up, such as `wrinkles_mouth_n.png`. |
| `mpfb_skins/shared/` | the pictures of eyes, brows and lashes (`eye_*_color.png`, `brow_*.png`, `lash_*.png`) |
| `mpfb_skins/scalp/` | the painted scalp of a hair style, `<style>.png` |
| `mpfb_skins/stubble/` | the painted skin below a beard, `<beard>.png` |
| `mpfb_skins/chars/<name>/` | a finished skin, which a face can start from. It is the skin of a character, or one of the 14 skins of the library, such as `f_olive` or `m_weathered`. `skin.json` holds its label, its gender, its natural tone and the factor its colour was darkened by |
| `mpfb_gear/` | clothes, hats, slots for equipment and full outfits. [`CLOTHES.md`](CLOTHES.md) describes the files |
| `characters/` | saved characters, one `<id>.json` each |

When a picture is not in the mod, the creator looks in the work folder of the
Python tools. That is the folder in `KJK_HERO_DIR`, or a folder `hero` beside
or above the mod, or `tools/mpfb_mannequin/work_mpfb/hero` of the repository.

## How a change reaches the picture

- **Shape.** Each slider has one or two channels of the bank. The creator keeps
  the sum of all channels. When a slider moves, only the difference of its own
  channels is added to that sum. The normals of skin are then worked out again
  from the moved points, so they stay right when many sliders are used
  together.
- **Bones.** Some channels also move bones. The creator moves the bone at rest
  and the place where the skin is bound to it by the same amount.
- **Face file.** The numbers of the `.kjkface` file change with the shape of the
  head, so expressions and speech fit every face.
- **Hair.** The hair follows the skin under it in the same three steps as
  `hair_fit.py`.
- **Clothes.** The creator loads the character again when an outfit, a hat or an
  object on a slot changes. The outfits follow every slider with banks of their
  own, and a new colour shows at once. Hidden skin is taken out of the mesh.
- **Skin.** A worker thread mixes the pictures. It first makes them at 1024
  texels, which takes about 60 ms. It makes the full size when the character
  rests.

A face can be mixed from up to four faces. Each of the regions eyes, nose,
mouth, jaw and skull can also have a mix of its own. The creator works out
where these regions are from the bones of the eyes and the mouth. Their edges
are soft.

## Commands

Every button has a command. Write them into the agent link's `inbox.txt` with
the word `character` in front, for example `character slider nose_width 0.5`.
An answer that starts with `ok` means that the command worked. A command with
missing words answers with its correct form.

| command | what it does |
|---|---|
| `sliders [face\|body]` | lists the sliders and their values |
| `slider <id> [value]` | sets a slider, or shows its value |
| `beyond <on\|off>` | lets every slider go to 1.5 times its range |
| `reset <all\|shape\|look\|skin\|face\|body\|group name>` | puts a part of the character back to its start |
| `shape <face> <weight>` | mixes a complete face in. A weight of 0 takes it out |
| `region <region> <face> <weight>` | mixes a face in for one region. `region <region> reset` lets the region follow the whole face again |
| `preset <id>` | takes the shape and the look of a preset |
| `random <number> [strength] [face\|body]` | makes a random face. The same number always gives the same face |
| `lock <group name> <on\|off>` | keeps a group as it is when a random face is made |
| `looks` | lists the hair styles, beards, eyes, brows, lashes and finished skins |
| `hair`, `beard`, `eye`, `brow`, `lash` `<name>` | takes a hair style, a beard or a picture. `hair none` takes the hair off, and `beard none` shaves the face |
| `color <hair\|beard\|brow\|lash\|eye\|skin\|layer name> <name, or three numbers>` | sets a colour |
| `layer <name> <amount\|off> [red green blue]` | sets a layer of the skin |
| `base <finished skin\|plain>` | starts the skin from a finished skin, and sets the tone to the natural tone of that skin. `tone` can change the tone afterwards |
| `tone <red> <green> <blue>` | sets the tone of the skin recipe directly |
| `pores <0 to 1.5>` | sets how deep the pores and the fine lines of the face are. 1 is the painted skin as it is |
| `key <eye\|brow\|lash\|hair\|beard\|skin> <key> <numbers\|reset>` | sets a material key. `TEXTURE-MAPS.md` explains the keys |
| `underwear <colour>`, `fit <supported\|natural\|compressed>` | sets the colour and the fit of the sports underwear. An outfit that covers the chest sets the fit, and `fit` answers with an error while such an outfit is worn |
| `clothes` | lists the outfits, hats, slots and full outfits, and says what the character wears |
| `clothes check` | measures how much of the body comes through the clothes in the pose of the moment. `clothes` then shows the result |
| `wear <clothes>` | puts on an outfit. Worn outfits that do not go with it are taken off, and the answer names them |
| `undress [clothes or hat]` | takes off one outfit or the hat. Without a name it takes off everything except the underwear |
| `hat <hat\|none>` | puts on a hat or takes it off. The hair is pressed flat below a hat |
| `equip <slot> <model\|none>` | hangs a model of the game on a slot, for example `equip belt_left w_lghtsbr_001` |
| `tint <clothes or hat> <part> <colour name, three numbers, or reset>` | colours one part of an outfit or a hat |
| `outfit <full outfit\|none>`, `outfit random <number>` | puts on a full outfit with its hat and colours, or a random one. The same number always gives the same clothes |
| `soft <off\|subtle\|natural\|expressive\|0 to 1.5\|status\|freeze\|live>` | sets how far the chest and the buttocks swing when the character moves |
| `undo`, `redo` | goes one step back or forward |
| `new` | starts a new character |
| `gender <female\|male>` | shows the woman or the man. Each has its own character and its own undo steps |
| `save <id> [name]`, `load <id or file>`, `list` | saves, opens and lists characters |
| `bake <id> [folder] [body=<name>] [head=<name>] [tex=<name>]` | writes the finished character |
| `viseme <0 to 15\|off>` | holds one of the 16 lip shapes |
| `camera <face\|eyes\|mouth\|profile\|bust\|full>` | moves the camera. Every camera except `full` stays on the head while an animation plays. This ends when another command or the user puts the camera somewhere else |
| `panel <face\|body\|skin\|hair\|style\|clothes\|expression>` | opens a tab of the panel |
| `times` | shows how long the last changes took and how much memory the creator uses |

The expressions use the `face` and `talk` commands of `FACE.md`. Studio runs
those commands at the end of the frame. When `viseme` or `camera` stands behind
one of them in the same batch, it waits for its turn, and its answer does not
say whether it worked.

The repro line holds everything that changes the character. Its parts `morph`,
`shape`, `region`, `look`, `keys`, `tone`, `paint`, `outfit`, `hat`, `dye` and
`gear` are the creator's. `outfit` has the worn outfits from the inside out,
`dye` has the colours of their parts, and `gear` has the objects on the slots.
Lines of older versions still work.

## The character file

`characters/<id>.json` has the keys that `tools/hero_human/character.py` reads
(`gender`, `label`, `look`, `skin` and others) and these new ones:

| key | what it holds |
|---|---|
| `sliders` | the value of each slider that is not at rest |
| `shapes` | the weight of each complete face |
| `regions` | for each region with a mix of its own, the weight of each face |
| `hair` | the hair style. It repeats `look.hair` |
| `outfit` | the clothes. The table below lists its keys |

`outfit` is missing when the character wears only the underwear. It has these
keys, and empty ones are left out:

| key | what it holds |
|---|---|
| `id` | the outfit closest to the skin |
| `over` | the other outfits, from the inside out |
| `hat` | the hat |
| `tints` | for each outfit or hat, the colour of each coloured part as three numbers from 0 to 1 |
| `equipment` | for each used slot, the model of the object |
| `settings` | keys that other tools wrote |

The person's own hair style stays in `hair`, and their own fit of the underwear
stays in `look.fit`. Hats and outfits do not change them.

The creator keeps keys that it does not know. A file that another tool wrote
loses nothing when it is saved here.

## The bake

`character bake <id>` writes a mod folder with these files:

- `override/<body>.mdl` and `override/<head>.mdl` with their `.mdx` files, and
  the models `_lod1` and `_lod2` for a distance
- the textures of the skin, eyes, brows, lashes, hair, underwear and clothes
- `models/<body>.toml`, `models/<head>.toml` and `models/<head>.kjkface`
- `characters/<id>.json`, which can be opened again
- `characters/<id>.glb` with the skeleton and the textures, for other programs

The clothes and the hat become a part of the baked models, in their colours. The
skin that they cover is cut out at every detail level. The equipment stays in
the character file, because the game hangs objects on a character itself.

The bake writes no rows of the game's tables. To use a new name in the game,
`appearance.2da` needs the body's name in `modela` and `texa`, and `heads.2da`
needs the head's name in `head`. The bake replaces a character of the game when
it gets that character's names instead.

## Tests

`crates/approved_tests/tests/character_creator.rs` checks the bank reader, the
guards, the regions, the hair, the skin mix, the character file, undo, random
faces and the repro line with small data that the tests make themselves.

One more test compares the creator with the Python tools on real banks:

    python tools/creator_reference.py <hero_human folder> <mod folder> <output folder>
    KJK_CREATOR_REFERENCE=<output folder> cargo test -p approved_tests --features rig --test character_creator -- --ignored --nocapture

Write the reference again after the pictures or the banks change.
