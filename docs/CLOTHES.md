# Clothes, hats and equipment

The hero characters can change clothes while the program runs. This page
describes the files that hold the clothes and the code that puts them on. The
player's side is in [`CHARACTER-CREATOR.md`](CHARACTER-CREATOR.md).

The body model always keeps its whole skin. An outfit is a model of its own
with the skeleton of the body. When a character puts on an outfit, the engine
adds the outfit's meshes to the body and takes out the triangles that the
outfit covers. The covered skin is not drawn, so it cannot come through the
cloth.

## Where the code is

| Place | What it does |
|---|---|
| `character_gen::wardrobe` | It reads the files. It works out the hidden triangles, the place of a hat and the place of a slot. |
| `character_gen::dressing` | It adds outfits and hats to a loaded model, takes out the hidden triangles, sets the colours, and lays equipment on a slot. |
| `character_gen::bank`, `shape`, `follow` and `regions` | They read the slider file of a body and move the points and the bones of a model with the sliders. |
| `character_gen::people` | It reads the tables that name the hero bodies and the remade outfits. |
| `character_gen::person` | It builds one dressed body for the game: the sliders, the outfits, their looks, the hidden triangles and all three models. |
| `character_gen::swing` | It gives a body four bones for the soft movement in the game. |
| `character_gen::cloth`, `loose_wear::dressed` and `loose::drape` | They move the loose cloth of the clothes: skirts, coat tails, capes and wide sleeves. [`EQUIPMENT-BUILD.md`](EQUIPMENT-BUILD.md) describes them under "Cloth in the engine". |
| `kjk_studio::creator::clothes` | It dresses the character of the creator. |
| `kjk_studio::creator::cloth` | It moves the loose cloth in the creator, and it has the `character cloth` commands. |
| `kjk_studio::creator::closet` | It draws the tab "Clothes". |
| `kjk_studio::creator::check` | It measures how well the clothes cover the character. |
| `kjk_studio::creator::swing` | It lets the chest and the buttocks swing, together with the cloth over them. |
| `kjk_game::surface::garment_tint` | It finds the colour of a garment for the renderer. |
| `tools/hero_human/fitting/wardrobe.py` | It writes the files from finished fits. |
| `tools/hero_human/fitting/in_motion.py` | It corrects a finished fit in poses that the fit did not use. `wardrobe.py` calls it. |
| `tools/hero_human/fitting/soft.py` | It writes the files for the soft movement. |
| `kjk_game::remade` | It finds out which outfit a character of the game wears, builds the body away from the drawn frame, and keeps it for other characters with the same body. |
| `game_render::body_levels` | It chooses the model of a dressed body by its distance. |
| `game_render::soft_movement` | It lets the chest and the buttocks swing in the game. |

The modules of `character_gen` know nothing about windows or entities, so
Studio and the game both use them.
[`EQUIPMENT-BUILD.md`](EQUIPMENT-BUILD.md) describes the tables and the bodies
of the game.

## The files

A mod keeps all of them in the folder `mpfb_gear`, except the models and
textures, which are in `override`.

| File | What it holds |
|---|---|
| `body_<gender>.kjkgear` | It ties the triangles of the packed body to the numbers that the hide lists use. |
| `<outfit>.kjkgear` | The facts about one outfit, its hide lists, and the same map for its own triangles. |
| `<outfit>.mpfbm` | How the outfit moves with each slider. It is a bank of version 2 with the channel names of the body's bank. |
| `soft_<gender>.kjkphys`, `<outfit>.kjkphys` | Which points of the body or of an outfit swing, and how far. An outfit without this file does not swing. |
| `<hat>.json` | The model of a hat, the bone that carries it, its movement with each slider, and the hair below it. |
| `slots_<gender>.json` | The places for equipment on a body. |
| `presets.json` | Full sets of clothes. |
| `override/<model>.mdl` | The model of an outfit. `<model>_lod1.mdl` and `<model>_lod2.mdl` are its smaller models. |
| `mpfb_hair/<style>.kjkhair` | A hair style. Pressed styles for a hat are in the same folder. |

All places are in metres. The files use the axes of our bodies. X points to the
character's left, Y points up, and Z points to the front.

## The `.kjkgear` file

The file has three parts:

1. Eight letters, `KJKGEAR1`.
2. The length of the text as a 32-bit number, and then the text. The text is
   JSON in UTF-8, with spaces at the end so that the next part starts at a
   multiple of 16 bytes.
3. Number arrays. The text names the place of each array as
   `{"at": 0, "type": "u4", "shape": [10]}`. `at` counts bytes from the start of
   the third part. `u4` is a 32-bit number without a sign.

All numbers have the lowest byte first. The text starts with
`"version": 1` and with `"kind": "body"` or `"kind": "outfit"`. A program must
refuse a version that it does not know.

### Surfaces

A hide list names triangles of a surface. There are three surfaces:

- `skin` is the whole skin of our body, before the packer changed anything.
- `underwear` is all pieces of the sports underwear together.
- `own` is the garment that the file belongs to.

### Triangle maps

The packer splits meshes, changes the order of the triangles and makes the
smaller models from new triangles. A hide list therefore cannot name triangles
of the packed model. `levels` has one list for each detail level, and each list
has one map for each mesh:

| Key | Meaning |
|---|---|
| `mesh` | The name of the mesh in the packed model. |
| `surface` | The surface that the map points to. |
| `triangles`, `points` | How many triangles and points the mesh has. |
| `check` | The CRC-32 of the mesh's triangle list. |
| `start` | For each triangle, where its part of `of` starts. It has one number more than there are triangles. |
| `of` | The numbers of the surface's triangles that lie at each triangle. |

A triangle of the full model has exactly one entry. A triangle of a smaller
model has one entry for each triangle of the surface that lies below it. The
exporter looks at 21 places on the triangle to find them. The number
`0xffffffff` stands for a triangle that is not in the surface, and such a
triangle is never hidden.

A triangle is hidden when all of its entries are hidden. A triangle of a
smaller model that covers one visible triangle therefore stays, and no hole
appears.

The exporter proves the map of the full model. It stops with an error unless
every triangle of the unpacked mesh is found exactly once in the packed model.
The engine compares `check` with the model that it loaded. When the two do not
match, it hides nothing on that mesh and tells the person to write the clothes
again.

### The text of a body

`gender`, `model` and `levels`, and `surfaces` with the number of triangles of
the skin and of the underwear.

### The text of an outfit

| Key | Meaning |
|---|---|
| `name`, `label`, `gender` | The name for commands, the name for people, and `female` or `male`. |
| `layer` | `skin`, `under`, `middle`, `outer` or `belt`. The list goes from the inside out. |
| `place` | Where the outfit is worn: `torso`, `legs`, `feet` or `whole body`. |
| `chest_fit` | `natural`, `supported` or `compressed`. It is empty when the outfit does not cover the chest. |
| `model`, `bank` | The names of the model and of the file with the sliders. |
| `tints` | The parts that can have a colour of their own. `color` is the middle colour of the part's texture as a screen shows it. |
| `meshes` | The meshes of the outfit without the packer's endings, and the number of the tint of each one. |
| `triangles` | How many triangles the surface `own` has. |
| `hide` | The hidden triangles of the `skin` and of the `underwear`. `outfits` has the hidden triangles of each outfit that can be worn below this one. |
| `lift` | How far the outfit lifts an object on each slot, in metres. |
| `author`, `licence` | Who made the outfit and under which licence. |

## Outfits that can be worn together

Two outfits can be worn together when one of them has a list for the other one
in `hide.outfits` and when both hold the chest in the same way. The outfit with
the list is the upper one. When a character puts on an outfit that does not go
with the ones they wear, those are taken off.

The hide lists of all worn outfits are joined. Skin that a shoe covers and skin
that the trousers cover are both hidden, and so are the parts of the shoe that
the trousers cover.

The exporter finds the pairs. A fit that was made over another outfit already
has the list. For shoes below any other outfit, the exporter measures the list
on the bodies and poses that the fit itself uses. It leaves a pair out when
more than 2% of the covered cloth comes through the upper outfit.

## Detail levels, shadows and the depth prepass

The engine takes the hidden triangles out of the triangle list of the mesh.
Every pass draws the same mesh, so the triangles are gone in the picture, in
the shadow and in the depth prepass.

The banks only know the points of the full model. When the creator shows a
smaller model, it moves the full model in memory and copies the places to the
smaller one, whose points are all points of the full model.

A smaller model has large, flat triangles, so the skin and the cloth could cut
through each other where the cloth ends. Points of a smaller model that lie
below cloth therefore move inward. They move 4 mm on the middle model and 8 mm
on the smallest one, and twice as far below two or more layers.

## The chest

An outfit that covers the chest sets its form. The person's own choice stays in
the character file and comes back when the outfit is taken off.

The chest and the buttocks swing a little when the character moves.
`character_gen::soft_body` works out the movement of the left and the right
side of both. The `.kjkphys` files say how far each point follows each of these
four movements. Each point of a garment follows as far as the closest point of
the skin, so the cloth and the skin move together. The form of the chest sets
how far it swings:

| Form | Movement |
|---|---|
| `natural` | the full movement |
| `supported` | 28% of the full movement |
| `compressed` | none |

An upright character that stands still has exactly the form that the sliders
give. The creator and the game let only the full model swing. The smaller models
stay still. The creator moves each point of the meshes. The game moves four
bones instead, so all characters in the same outfit can share its meshes.

## Colours

Each part of an outfit has one colour, and the engine multiplies the light that
the texture sends back by it. The model file stores the colour of a mesh in the
place of its diffuse colour. Only meshes whose names start with `of_` are read
this way.

The colour is stored as a screen shows it. The shader multiplies the stored
values and then turns them into light with the power 2.2. That gives the same
result as a multiplication of the light itself.

A colour in a command, in the creator, in a preset or in a character file is the
colour that the cloth should get. The engine divides it by the part's `color` to
find the number that it multiplies by. That number is at most 4, so black cloth
cannot become white.

Skin tone, skin shading and skin details never change a mesh whose name starts
with `of_`.

## Hats

A hat is a stiff model on one bone of the head. `<hat>.json` has these keys:

| Key | Meaning |
|---|---|
| `model`, `hook` | The model, and the bone that carries it. |
| `origin` | The place of the model's own origin. |
| `middle` | The place that the hat is scaled and tilted around. |
| `channels` | Seven numbers for each slider: the move in X, Y and Z, the tilt, and the change of width, height and depth. |
| `hair` | For each hair style, the pressed style that fits below the hat. |
| `short` | The pressed style for hair that the hat does not know. |
| `tints` | The one part that can have a colour. |

The seven numbers of all sliders are multiplied by the weights of the sliders
and added up. The result is one matrix that moves the whole hat.

A character with a hat shows the pressed style. The person's own style stays in
the character file and comes back when the hat is taken off.

## Slots for equipment

`slots_<gender>.json` has the slots `belt_left`, `belt_right`, `back`, `chest`,
`thigh_left`, `thigh_right`, `hand_left`, `hand_right`, `head` and `face`. A
slot is a patch of points on the skin. For each point the file has its place on the base body,
its four strongest bones and its movement with every slider.

The engine moves the points with the sliders and with the pose. It lays a flat
plane over the patch so that no point lies above the plane. The object touches
this plane with its back. X points to the side, Y points up, and Z points away
from the body. The usual gap and the largest `lift` of the worn outfits are
added to the distance.

The object is turned so that its thinnest side points away from the body. It
hangs down on a belt, a thigh, the chest and a hand, and it points up on the
back. On a belt, the upper end of a long object is 7 cm above the slot, so most
of the object hangs below the belt. On the other slots the middle of the object
lies on the middle of the slot. An object on the head or on the face keeps the axes of its own model.

## Presets

`presets.json` has a list `presets`. Each entry has `name`, `label`, `gender`
and `outfits`, and it can have `hat`, `tints` and `equipment`. A tint is written
as `{"<outfit>": {"<part>": "#8a7355"}}`, and equipment as
`{"belt_left": "w_lghtsbr_001"}`.

## Writing the files

    python wardrobe.py <mod folder> [outfit ...] [--hats hat ...] [--no-pairs]

Run it in `tools/hero_human/fitting`. The mod folder must already hold the body
models. Run it again after a body was packed again, because the triangle maps
belong to one packed body.

The tool writes an outfit only when its fit in `outfits/<outfit>/fit.npz` is
finished.

Before it writes an outfit, the tool puts the garment into 20 poses. Thirteen of
them are the poses of the fit. The others are a run and a walk with the left leg
in front, and a high kick. The tool then corrects three things. The fit itself
stays as it is.

- Cloth that is folded tightly at rest can open in a kick. Its light directions
  would then point the wrong way, and the cloth would look like a dark hole.
  Such points get a direction that is right where the cloth is open. Only
  points around which a pose stretches the cloth to more than 1.5 times its size
  at rest are changed. The hollow of a bent knee therefore stays as it is.
- The engine does not draw the back of cloth. An inner sheet shows it, 1.2 mm
  behind the outer one. The sheet reaches as far as someone can look below the
  cloth in any of the poses.
- Skin and underwear that can be seen in one of the poses are taken off the hide
  lists. Shoes keep their lists, because a foot fills its shoe almost completely.

    python soft.py <mod folder> [--only female male outfit ...]

Run this tool after `wardrobe.py`. It writes the `.kjkphys` files for both
bodies and for every outfit in the mod folder.
