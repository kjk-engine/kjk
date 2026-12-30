# Models and pictures in a mod

A mod for KOTOR or KOTOR II can have models and pictures of its own. You put ordinary files into the mod's folder, and kjk converts them to the files that the game reads. There is no build step.

| Your file | What the game gets |
| --- | --- |
| `models/<name>.glb` | the model `<name>` |
| `models/<name>.kjkmdl.toml` beside a `.glb` | what the `.glb` cannot say, such as where a lightsaber's blades start |
| `models/<name>.kjkmdl.toml` without a `.glb` | the model `<name>`, built from the shapes that the file lists |
| `textures/<name>.png` | the texture `<name>` |
| `textures/<name>.txi` beside a `.png` | the texture's settings, in KOTOR's own words |

A name has 1 to 16 characters. Each character is a lower-case letter, a digit or an underscore.

The `.kjkmdl.toml` file is called the model's sidecar in this guide.

## When kjk converts a file

kjk converts the files when it loads a profile with the mod. It keeps the results outside the mod, in its store. The store is the folder `KJK_STORE`, or kjk's folder in the computer's cache folder. kjk writes nothing into the mod's folder. The next start uses the kept files, and kjk converts only the files that changed.

- `kjk mod check <mod>` converts every file and shows what is wrong with those that fail. It names the file, and the line of a sidecar.
- `kjk mod build <mod>` converts every file ahead of time, so that the first start is faster.
- `kjk mod pack <mod>` puts the converted files into the package. It leaves out the `.glb`, `.kjkmdl.toml`, `.png` and `.txi` files that they were made from. The answer lists both. A packed mod therefore loads without converting anything. Keep the mod's folder, because you cannot get the sources back from the package.

A file that kjk cannot convert does not stop the game. The game starts without that file, and the mod manager shows the warning `M209` with the reason. The other files of the mod work. `kjk mod check`, `kjk mod build` and `kjk mod pack` treat the same mistake as an error, because the author must correct it.

When the mod also has a ready-made file, that file wins. For example, kjk does not convert `models/bench.glb` in a mod with `override/bench.mdl`. `kjk mod check` warns about it.

In co-op, a converted model counts in the same way as a ready-made `.mdl` file. Two players can therefore play together when one has the mod's folder and the other has its package.

## Places and sizes

All numbers in a sidecar are in metres. X points to the right, Y points forward and Z points up. A `.glb` file has other axes. The programs that write such files, for example Blender, turn the axes by themselves, so model with Z up and Y forward in Blender.

## A model from shapes

You can describe a simple model as text, without a modelling program. Each `[[shapes]]` table adds one shape. This file is a whole bench:

```toml
# models/bench.kjkmdl.toml
[[shapes]]
name = "seat"
kind = "box"
center = [0.0, 0.0, 0.5]
size = [1.2, 0.4, 0.05]
texture = "bench_wood"

[[shapes]]
name = "leg_left"
kind = "cylinder"
from = [-0.5, 0.0, 0.0]
to = [-0.5, 0.0, 0.475]
radius = 0.04
texture = "bench_metal"
```

| Kind | Its keys |
| --- | --- |
| `cylinder` | `from` and `to` are the middles of its two ends. `radius` is its thickness from the middle. `end_radius` is the radius at the `to` end, and 0 makes a cone. `sides` is the number of flat sides around it. |
| `box` | `center` is its middle. `size` is its width, depth and height. `turn` turns it around the X, Y and Z axis, in degrees. |
| `ball` | `center` is its middle, `radius` is its size, and `sides` is the number of flat sides around it. |

Every shape needs a `texture`, which is the name of a picture without its ending. The picture can be one of the mod's or one of the game's. `repeat = [2.0, 3.0]` repeats the picture two times around the shape and three times along it. `name` is optional. `sides` is between 3 and 64, and it is 16 when you leave it out. A model has at most 512 shapes.

## A lightsaber

The model of a lightsaber's hilt has a name that starts with `w_lghtsbr_`, `w_shortsbr_` or `w_dblsbr_`, and then a number with three digits. An item uses the model when its `ModelVariation` has the same number. The original games keep that number in one byte, so use a number up to 255. The sidecar lists each blade:

```toml
# models/w_lghtsbr_201.kjkmdl.toml, beside a .glb or with [[shapes]]
[[blades]]
name = "main"
start = [0.0, 0.0, 0.14]
length = 1.0
texture = "w_lsabrered01"

[[blades]]
name = "left"
start = [0.0, 0.03, 0.11]
direction = [0.0, 1.0, 0.0]
length = 0.2
texture = "w_lsabrered01"
```

- `start` is the place where the blade leaves the hilt. When it is inside the hilt, the game moves the start of the blade to the hilt's opening.
- `direction` is where the blade points. It points up, `[0.0, 0.0, 1.0]`, when you leave it out. Only the direction of the arrow counts, so its length can be any number except 0.
- `length` is between 0.05 and 10 metres. The game does not use every length as it is. The section "How long a blade is" below explains this.
- `texture` is the name of a blade picture of the game. kjk takes the blade's colour from it. Every blade of one hilt has the same texture, because the game draws them in one colour. The section "The colours of blades" below lists the pictures.

A hilt stands upright in its own file. The hand holds it at the origin. A model has at most 16 blades. A hilt without any blade is an error.

### Main blades and side blades

A blade that points at most 45 degrees away from the Z axis is a main blade. Every other blade is a side blade, such as the two short ones of a crossguard.

- A hilt has at least one main blade. Without a main blade, the game does not light the hilt.
- A hilt has at most one main blade above the hand and one below it. A double-bladed lightsaber has both.
- A main blade above the hand points up, and one below the hand points down.
- A main blade can lean, for example with `direction = [0.0, 0.3, 0.95]` at the end of a curved hilt. The game draws it from its `start` along its `direction`. The hand turns the hilt so that the blade still points where the character strikes.

`kjk mod check` says which blade breaks one of these rules, and what to write instead.

### The colours of blades

| Colour | Picture | Games |
| --- | --- | --- |
| Blue | `w_lsabreblue01` | KOTOR and KOTOR II |
| Red | `w_lsabrered01` | KOTOR and KOTOR II |
| Green | `w_lsabregren01` | KOTOR and KOTOR II |
| Yellow | `w_lsabreyelo01` | KOTOR and KOTOR II |
| Purple | `w_lsabrepurp01` | KOTOR and KOTOR II |
| Orange | `w_lsabregold01` | KOTOR and KOTOR II |
| Cyan | `w_lsabreturq01` | KOTOR and KOTOR II |
| Dark green | `w_lsabredgrn01` | KOTOR II only |
| Silver | `w_lsabresilv01` | KOTOR II only |

The orange blade of KOTOR II is `w_lsabregold01`, although its name says gold. No picture has the word orange in its name.

These hilts are made for kjk. The original games need more data for a blade than kjk writes.

### How long a blade is

The game decides how long the main blade is. `kjk mod preview` draws the same length as a fight in the game, and its answer has that number.

| Lightsaber | Length of the main blade in the game |
| --- | --- |
| The model has one main blade, and `length` is 0.94 or more | 1.02 metres |
| The model has one main blade, and `length` is less than 0.94 | 0.85 metres. The game treats this lightsaber as a short one. |
| Double-bladed | Each blade ends 1.1 metres from the middle between the two starts. A blade that starts 0.29 metres from the middle is therefore 0.81 metres long. `length` changes nothing. |

A side blade keeps its proportion to the main blade. For example, a side blade with `length = 0.2` beside a main blade with `length = 1.0` is 0.20 metres long in the game.

### Where the hand is

The hand holds a single and a short lightsaber at the origin of the model, and it covers the hilt from 0.05 metres below the origin to 0.05 metres above it. It holds a double-bladed lightsaber in the middle between the starts of the two blades, and it covers the hilt from that middle to 0.09 metres above it. Let the two blades of a double-bladed lightsaber start at the same distance from the origin. The hand is then at the origin there too.

The game's own hilts have these sizes in metres. They are the same in both games.

| Kind | Name | Length of the hilt | Ends of the hilt | Where a blade starts |
| --- | --- | --- | --- | --- |
| Single | `w_lghtsbr_` | 0.33 | 0.20 below the hand and 0.13 above it | 0.12 to 0.14 above the hand |
| Short | `w_shortsbr_` | 0.33 | 0.10 to 0.16 below the hand and 0.18 to 0.23 above it | 0.10 to 0.16 above the hand |
| Double-bladed | `w_dblsbr_` | 0.59 | 0.30 below the hand and 0.30 above it | 0.22 below the hand and 0.22 above it |

The short and the double-bladed hilts of the game end in a guard. It is a piece of metal about 0.07 metres long that goes around most of the blade. Inside a guard the game draws only the white core of the blade, and the glow starts where the guard ends. The game treats the metal past the start of the blade as a guard when it covers at least half of the directions around the blade.

`kjk mod new my-saber --template saber --kind single` makes a mod with a hilt of these sizes. The other kinds are `double` and `short`.

## A blaster and other weapons

A weapon's hand is at the origin of its model. A sword points up, along Z. A blaster points forward, along Y, and its barrel is above the hand.

A blaster needs one more thing in its sidecar. The point `bullethook` is the end of the barrel, where the shots start:

```toml
# models/w_blstrpstl_201.kjkmdl.toml, beside a .glb or with [[shapes]]
[[points]]
name = "bullethook"
at = [0.0, 0.32, 0.08]
```

A point has a name and a place, and it is not visible. Without `bullethook`, the shots start at the height of the hand and not at the barrel, and `kjk mod check` warns about it.

The game's own blasters have these sizes in metres. They are the same in both games.

| Blaster | Name | From the back to the front (Y) | From the bottom to the top (Z) | `bullethook` |
| --- | --- | --- | --- | --- |
| Blaster pistol | `w_blstrpstl_` | -0.07 to 0.30 | -0.07 to 0.15 | `[0.0, 0.32, 0.08]` |
| Heavy blaster | `w_hvyblstr_` | -0.11 to 0.37 | -0.07 to 0.12 | `[0.0, 0.36, 0.08]` |
| Blaster rifle | `w_blstrrfl_` | -0.12 to 0.58 | -0.10 to 0.16 | `[0.0, 0.56, 0.09]` |

`kjk mod new my-blaster --template item --kind pistol` makes a mod with a blaster pistol of these sizes. `kjk mod preview` answers with `from` and `to`, the two corners of a model, with `hand`, the place where the hand holds it, and with `muzzle`, the end of a blaster's barrel.

## Model numbers

An item finds its model and its icon by a number. The item's kind decides the first part of the name, and `ModelVariation` is the number. For example, a lightsaber with `ModelVariation = 143` uses the model `w_lghtsbr_143` and the icon `iw_lghtsbr_143`.

Two mods with the same number replace each other's models. Use a number from 101 to 255, because the games' own models have lower numbers and the games store the number in one byte.

`kjk mod check` finds a number that is taken. It looks at the game's own files, at every mod in the active profile, including the mods that are turned off, and at the other mods in My mods. The warning names the file and the line with the number, the other mod, and a number that is free.

## Models from a modelling program

Export the model as glTF Binary (`.glb`). kjk takes each mesh, its material's name and its texture coordinates. The material's name is the name of the texture. A mesh with several materials becomes several meshes, because a mesh in KOTOR has one texture.

A model that does not move needs no sidecar. A model with bones or animations needs one, and so does a hilt. When it is missing, the error names the file and shows its first lines.

A sidecar can have these tables besides `[[blades]]`, `[[points]]` and `[[shapes]]`:

- `[model]` has `classification` (`effect`, `tile`, `character`, `door`, `lightsaber`, `placeable`, `flyer` or `other`) and `supermodel`, the model of the game whose animations it uses.
- `[[meshes]]` changes one mesh. `node` is the mesh's name. `bitmap` is its texture. `self_illum = [1.0, 1.0, 1.0]` makes it glow. `alpha`, `shininess`, `render` and `shadow` are the other common keys.
- `[[animations]]` has the `name`, `length`, `transition`, `root_name` and `events` of an animation in the `.glb`.

Leave out `name` and `game` in `[model]`, because kjk knows both from the file's name and from `mod.toml`. An unknown table or key is an error, so that a spelling mistake does not go unnoticed.

### Files that replace meshes of one of the game's models

`kjk export-model` writes a `.glb` of one of the game's models. Its meshes have the custom property `kjk_index`. When you put such a file into `models/` without a sidecar, kjk does not convert it to a new model. The game draws the file's meshes in place of the model's own, and the rest of the model stays. `kjk mod pack` keeps such a file as it is.

## Pictures

kjk reads `.png` pictures of up to 8,192 by 8,192 pixels. The width and the height work best as powers of two, such as 512 or 1024. A picture that is larger than 128 pixels is compressed when both sides are a multiple of 4. A picture with transparent parts keeps them.

The `.txi` file has the same settings as in other KOTOR mods. For example, `envmaptexture cm_baremetal` makes metal shine, and `blending additive` makes a picture glow.

## Limits

kjk refuses a file that is larger than these limits, so that a damaged file cannot fill the computer's memory.

| What | The most |
| --- | --- |
| Size of a `.glb` or `.png` file | 64 MB |
| Size of a sidecar | 2 MB |
| Size of a `.txi` file | 64 KB |
| Vertices in a model | 1,000,000 |
| Nodes in a model | 8,192 |
| Joints in all skins of a model | 262,144 |
| Memory for all conversions that run at the same time | 1 GB |
| Materials on one mesh | 64 |
| Blades of a hilt | 16 |
| Points in a model | 64 |
| Shapes in a sidecar | 512 |
| Models and pictures in a mod | 4,096 |
