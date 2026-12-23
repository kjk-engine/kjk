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
- `direction` is where the blade points. It points up, `[0.0, 0.0, 1.0]`, when you leave it out.
- `length` is between 0.05 and 10 metres.
- `texture` is the name of a blade picture of the game. kjk takes the blade's colour from it. Every blade of one hilt has the same texture, because the game draws them in one colour. The games have `w_lsabreblue01`, `w_lsabrered01`, `w_lsabregren01`, `w_lsabreyelo01`, `w_lsabrepurp01`, `w_lsabregold01` and `w_lsabreturq01`. KOTOR II also has `w_lsabredgrn01` and `w_lsabresilv01`.

A hilt stands upright in its own file. The hand holds it at the origin, and the main blade points up. A blade that points more than 45 degrees away from the hilt is a side blade, such as the two of a crossguard. A model has at most 16 blades. A hilt without any blade is an error.

Make the main blade of a normal lightsaber 1 metre long. The game treats a hilt whose main blade is shorter than about 0.94 metres as a short lightsaber.

These hilts are made for kjk. The original games need more data for a blade than kjk writes.

## Model numbers

An item finds its model and its icon by a number. The item's kind decides the first part of the name, and `ModelVariation` is the number. For example, a lightsaber with `ModelVariation = 143` uses the model `w_lghtsbr_143` and the icon `iw_lghtsbr_143`.

Two mods with the same number replace each other's models. Use a number from 101 to 255, because the games' own models have lower numbers and the games store the number in one byte.

`kjk mod check` finds a number that is taken. It looks at the game's own files, at every mod in the active profile, also the ones that are off, and at the other mods in My mods. The warning names the file and the line with the number, the other mod, and a number that is free.

## Models from a modelling program

Export the model as glTF Binary (`.glb`). kjk takes each mesh, its material's name and its texture coordinates. The material's name is the name of the texture. A mesh with several materials becomes several meshes, because a mesh in KOTOR has one texture.

A model that does not move needs no sidecar. A model with bones or animations needs one, and so does a hilt. When it is missing, the error names the file and shows its first lines.

A sidecar can have these tables besides `[[blades]]` and `[[shapes]]`:

- `[model]` has `classification` (`effect`, `tile`, `character`, `door`, `lightsaber`, `placeable`, `flyer` or `other`) and `supermodel`, the model of the game whose animations it uses.
- `[[meshes]]` changes one mesh. `node` is the mesh's name. `bitmap` is its texture. `self_illum = [1.0, 1.0, 1.0]` makes it glow. `alpha`, `shininess`, `render` and `shadow` are the other common keys.
- `[[animations]]` has the `name`, `length`, `transition`, `root_name` and `events` of an animation in the `.glb`.

Leave out `name` and `game` in `[model]`, because kjk knows both from the file's name and from `mod.toml`. An unknown table or key is an error, so that a spelling mistake does not go unnoticed.

### Files that replace meshes of one of the game's models

`kjk export-model` writes a `.glb` of one of the game's models. Its meshes have the custom property `kjk_index`. When you put such a file into `models/` without a sidecar, kjk does not convert it to a new model. The game draws the file's meshes in place of the model's own, and the rest of the model stays. `kjk mod pack` keeps such a file as it is.

## Pictures

kjk reads `.png` pictures of up to 8,192 by 8,192 pixels. Sides that are powers of two, such as 512 or 1,024, work best. A picture that is larger than 128 pixels is compressed when both sides are a multiple of 4. A picture with see-through parts keeps them.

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
| Shapes in a sidecar | 512 |
| Models and pictures in a mod | 4,096 |
