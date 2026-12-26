# Texture maps for texture packs

A texture pack can give any texture up to four companion maps. Each one is a file in the game's override folder, named after the texture with a suffix. For example, the Ebon Hawk's hull texture `per_eh1` can have `per_eh1_n`, `per_eh1_rm`, `per_eh1_e` and `per_eh1_h`. kjk loads every companion it finds, in the same formats as the texture itself.

A companion map is found by its whole name. Unlike a texture that a model names, its name is never cut to 16 characters. A file that the game itself ships under the same name is never a companion map, even when the override folder replaces it. For example, both games ship Darth Bandon's head texture `n_darthband01_h` next to his body texture `n_darthband01`, and that head texture is not a height map for his body.

A companion map is decoded by its own TXI alone: a loose TXI of its whole name in the override folder, or the TXI inside its own TPC. A TGA without a TXI of its own has none. It never takes the TXI of the texture it belongs to, so a glow map for an animated texture is one image, not a set of frames.

The maps are drawn under Enhanced lighting only. Under Classic lighting the game looks as it always did. A texture with no companion map is drawn exactly as before.

## Normal map (`_n`)

A tangent-space normal map. The light follows its bumps.

## Roughness and metalness map (`_rm`)

- Red is the roughness, from 0 (a mirror) to 1 (fully rough).
- Green is the metalness, from 0 (not metal) to 1 (bare metal).
- Blue is the cavity. 0 is a fully closed recess, which takes the least light, and 255 is open surface. A map whose blue is 0 everywhere has no cavity at all, and leaves the light whole.
- Alpha marks paint. Where the alpha is under 255, the surface carries a clear coat over its paint. The coat's share is 1 minus the alpha. The paint under the coat turns a little rougher, and the coat adds a sharp highlight and a reflection of its own. The coat's reflection comes from the screen-space reflections, so it shows only where they are on.

## Glow map (`_e`)

The colour of the light the surface gives off. It is added to the lit surface, so black adds nothing. Bloom spreads the brightest parts. Lit windows, screens and lamp tubes are typical uses.

## Height map (`_h`)

The surface's relief, in the red channel. Grey 128 is the surface itself. Darker texels lie under it, down to the parallax depth at black, and lighter texels stand up to a quarter of that depth above it. With a height map:

- The surface shows its relief as the camera moves (parallax occlusion mapping). Recesses hide what lies behind their rims, and walls of the relief show on screen.
- The raised parts shade the parts next to them, away from the area's main light and from the nearest lamps.
- Recesses and corners take less light, and show less of what they reflect.

The effect fades out with distance, so that far surfaces do not swim. A height map stored as plain RGBA (an uncompressed TGA, for example) is also prepared when the area loads, which makes it cheaper to draw. A height map that holds one grey everywhere has no relief, and it is not drawn.

A texture whose alpha cuts holes in it, such as a grate or a leaf, takes no height map. Water, including the shore that modern water draws, takes no glow map, height map or paint coat.

## Wear map of a building (`_w`)

A wear map says where one building is worn, stained and dusty. It belongs to a light picture (a lightmap) and not to a texture. It is named after the light picture, so `m17aa_19_lm2` has the wear map `m17aa_19_lm2_w`, and it is read at the same texture coordinates. It is a file in a mod's override folder. kjk reads it only for the room meshes of built materials, which are the `[[built]]` entries of a mod's surface file (`surface/<module>.materials.toml`).

- Red is where rust runs down. It shows the material's `rust` layer.
- Green is where dust and sand collect. It shows the material's `dust` layer.
- Blue is where dirt, soot or damp has stained the surface. It shows the material's `stain` layer.
- Alpha is where edges are worn. It shows the material's `steel` layer, which is whatever lies under the surface, such as bare metal or stone.

0 is no wear and 255 is full wear. A layer that the material does not have shows no wear. A mesh whose light picture has no wear map is drawn without wear. The map must have an alpha channel with some texel under 255, because edges would otherwise be worn everywhere. kjk ignores a map without one and says so in the log. A TPC with DXT5 compression suits it well.

kjk Studio shows a changed wear map in the drawn area at once, without drawing the area again.

The layers lie on each other in a fixed order. From the bottom to the top they are `paint`, `stain`, `steel`, `rust` and `dust`. A worn edge or a crack (`steel`) therefore cuts through the dirt, and rust and dust lie over both. To let a crack cut through rust or dust as well, lower the red or the green of the wear map along the crack.

A `[[built]]` entry can have a `[built.through]` table, for a thin skin or a cloth that the suns shine through. Its `colour` is the light that comes through, as three linear numbers from 0 to 4. Where a face looks away from a sun, kjk traces the light that falls on the other side, so a bone or a second skin behind it throws a shadow into the glow. The alpha of the texture's `_n` map says how much light each place lets through, and such a material has no rust in that alpha. The blue of the wear map makes a whole skin thicker, so that skins with the same texture can glow differently. This needs ray-traced direct light. With live bounced light on, the skin also lights what lies below it. `below` is that light as a share of the texture's own colour, and `below_pale` says how far it loses that colour, from 0 to 1.

```toml
[[built]]
name = "bantha-hide"
textures = ["sb_hide"]

[built.through]
colour = [1.25, 0.76, 0.35]
below = [2.7, 2.0, 1.25]
below_pale = 0.45
```

The `edge` of a `[[built]]` entry says how crisply the layers end, from 0 (as soft as the wear map) to 1. The `stain`, `steel`, `rust` and `dust` layers can each have an `edge` of their own, which takes the place of the entry's. For example, this material has soft dirt and sharp cracks, and its rust and dust end with the entry's 0.3:

```toml
[[built]]
name = "plaster"
textures = ["as_plaster"]
edge = 0.3

[built.paint]
picture = "plaster/base.png"
pbr = "plaster/base_pbr.png"
tile_m = 3.0

[built.stain]
picture = "plaster/dirt.png"
pbr = "plaster/dirt_pbr.png"
tile_m = 3.0
own_colour = 1.0
edge = 0.1

[built.steel]
picture = "plaster/worn.png"
pbr = "plaster/worn_pbr.png"
tile_m = 3.0
own_colour = 1.0
metal = 0.0
edge = 1.0

[built.rust]
picture = "plaster/rust.png"
pbr = "plaster/rust_pbr.png"
tile_m = 2.6
own_colour = 1.0

[built.dust]
picture = "plaster/sand.png"
pbr = "plaster/sand_pbr.png"
tile_m = 2.0
own_colour = 1.0
```

A wear map must be made again when the building's light picture is laid out again.

## Tuning an area with a look file

The strength of each effect has a default that suits most textures. An area can change them in its look file, `looks/<module>.toml`, inside a mod of the profile. A mod folder holds it at `looks/<module>.toml` under the folder, and a packed mod holds it at the same path. When several mods have a look file for the same area, the latest mod in the load order wins, and the others are not read. A kjk Studio project is a mod folder, so a project can carry an area's look. For example, `looks/301nar.toml` tunes Nar Shaddaa's Refugee Landing Pad. Every key sits at the top level of the file, and a key that is left out keeps its default.

| Key | Default | What it sets |
|---|---|---|
| `emissive_strength` | 1.0 | How bright the glow maps are. 0 turns them off. |
| `parallax_depth` | 0.04 | How deep a black texel of a height map lies under the surface, in metres. 0 turns the height maps off. |
| `parallax_shadow` | 1.0 | How dark the shadows of the raised parts are, away from the main light, from 0 to 1. |
| `parallax_fade_near`, `parallax_fade_far` | 30, 70 | The distances in metres where the relief starts to fade and where it is gone. |
| `height_occlusion` | 1.0 | How much recesses and corners darken, from 0 to 1. |
| `height_occlusion_reach` | 3.0 | How far that darkening reaches, in multiples of the map's own relief. The value is kept between 0.1 and 20, and the distance it gives is kept between 0.08 and 0.8 metres. |
| `height_occlusion_specular` | 1.0 | How much of the darkening also dims highlights and reflections, from 0 to 1. |
| `height_lamp_shadows` | 1.0 | How dark the shadows are that the raised parts cast from the nearest lamps, from 0 to 1. |
| `clear_coat` | 1.0 | How strong the clear coat over painted texels is, from 0 to 1. 0 turns it off. |
| `clear_coat_roughness` | 0.07 | The coat's roughness, from 0 to 1. The lights' highlights on the coat never get sharper than a roughness of 0.16, because the light fittings are lamps, not points. A lower value sharpens the coat's reflection alone. |
| `paint_roughen` | 0.12 | How much rougher the paint under the coat is. |
| `clear_coat_highlight` | 1.0 | How bright the lights' highlights on the coat are. A dark area may want more, such as 9 on the landing pad. |

## Tuning one texture

A texture pack can tune one texture with the same keys, so that each of its textures is drawn the way it was made. It writes them in the TXI of one of that texture's companion maps, with one key and its number per line. The TXI is a loose file named after the map, such as `per_eh1_h.txi` next to `per_eh1_h.tga`, or the TXI inside the map's TPC. For example, this `per_eh1_h.txi` makes the hull's relief deeper and its occlusion lighter:

```
parallax_depth 0.08
height_occlusion 0.6
```

An area's look file can also tune one texture for that area alone, in a table named after the texture:

```toml
[texture.per_eh1]
parallax_depth = 0.12
emissive_strength = 2.0
```

The values are taken in this order, and a later one wins:

1. The defaults in the table above.
2. The keys at the top level of the area's look file.
3. The keys in the TXI of the texture's companion maps, in the order `_n`, `_rm`, `_e`, `_h`.
4. The keys in the area look file's table for the texture.

A texture that no TXI and no table tunes is drawn with the area's values, and costs nothing more. In a `[texture.<name>]` table, a key that is not one of the keys above is left out, and the game reports it in its log. A companion map's TXI can also hold the game's own TXI keys, such as `mipmap`, so the game passes over a key it does not know there without a report. In both places, one of the keys above with no number after it, or with a value that is not a finite number, is left out and reported in the log.

## Surroundings for reflections

Screen-space reflections only show what is on screen. A texture pack can give an area a picture of its surroundings, which a reflection takes where it finds nothing on screen, such as a floor that reflects the sky behind the camera.

The picture is `env/<module>.png`, inside a mod of the profile, found as the look file is. When several mods have one for the same area, the latest mod in the load order wins. It holds six square views, 90 degrees wide, taken from one point of the area and stacked top to bottom, in this order: along +X, -X, +Z and -Z of the engine's Bevy space, then up and down. `surroundings::FACES` in the game crate gives each view's yaw and pitch for the `camera` command. The game can shoot them with its `camera` and `screenshot` commands, with the interface hidden. Its height must be six times its width.

The area's look file tunes it with these keys at its top level.

| Key | Default | What it sets |
|---|---|---|
| `env_strength` | 1.0 | How much of the picture a missed reflection takes. 0 turns it off. |
| `env_origin` | none | Where the picture was shot: an array of three numbers `[x, y, z]`, in metres in the game's coordinates. |
| `env_radius` | none | With `env_origin`, the radius in metres of the sphere a missed reflection is read on, so that nearby lights land where they stand. Without both, the picture counts as infinitely far. |
| `env_blur` | 1.5 | How much the glossy copy of each view is blurred, in percent of a view's side. A second copy is blurred by 10% for semi-gloss surfaces. |

For example, this look file reads a picture shot at the point (10, 20, 3) on a sphere of 40 metres around it, and takes 80% of it:

```toml
env_strength = 0.8
env_origin = [10.0, 20.0, 3.0]
env_radius = 40.0
```

A key with a value of the wrong kind, such as `env_origin = "10 20 3"`, or a number that is not finite, is left out and reported in the game's log. A surface farther from `env_origin` than `env_radius` reads the picture as infinitely far, for the rays that do not cross the sphere ahead of them.

An area without a picture, or whose look file sets `env_strength` to 0, draws its reflections as before, and the game does not read the picture. The views are made at most 512 texels wide, so the texture on the graphics card is at most 1024 by 3072 texels. Under Ultra's ray-traced reflections, a reflection that the ray tracing does not find either, because the surface is too rough to trace or the ray hits nothing within 36 metres, takes the picture too.
