# Texture maps for texture packs

A texture pack can give any texture up to four companion maps. Each one is a file in the game's override folder, named after the texture with a suffix. For example, the Ebon Hawk's hull texture `per_eh1` can have `per_eh1_n`, `per_eh1_rm`, `per_eh1_e` and `per_eh1_h`. kjk loads every companion it finds, in the same formats as the texture itself.

A companion map is found by its whole name. Unlike a texture that a model names, its name is never cut to 16 characters. A file that the game itself ships under the same name is never a companion map, even when the override folder replaces it. For example, both games ship Darth Bandon's head texture `n_darthband01_h` next to his body texture `n_darthband01`, and that head texture is not a height map for his body.

A companion map is decoded by its own TXI alone: a loose TXI of its whole name in the override folder, or the TXI inside its own TPC. A TGA without a TXI of its own has none. It never takes the TXI of the texture it belongs to, so a glow map for an animated texture is one image, not a set of frames.

The maps are drawn under Enhanced lighting only. Eyes, wet lines and hair are the exception ("Skin, eyes, wet lines and hair"). Under Classic lighting the game looks as it always did. A texture with no companion map is drawn exactly as before.

## Which file format to use for which map

`kjk mdl tex` turns a picture into a `.tpc` texture. Its `--format` option sets how the pixels are stored. The formats `bc7` and `bc5` take 1 byte for each pixel, on disk and in the memory of the graphics card. `rgba8` takes 4 bytes, and `rgb8` takes 3 bytes on disk and 4 on the graphics card. A map of 4096 by 4096 pixels with all of its detail levels takes 22.4 MB as `bc7` or `bc5`, and 89.5 MB as `rgba8`.

Only kjk reads `bc7` and `bc5`. The original games do not, so a texture for them needs `dxt1`, `dxt5` or `rgba8`. All the older formats work as before.

| Map | Format | Notes |
|---|---|---|
| Colour, also of brows and lashes | `bc7` | |
| Colour of head hair | `bc7` with `--keep-coverage` | "Hair and other cut-out textures" below says why. |
| Normal map (`_n`) | `bc5` | The green channel points up the picture, as in OpenGL. A map from a program that writes the DirectX kind needs its green turned round. |
| Normal map with a mask in its alpha | `bc7` with `--normal-map` | `bc5` has no alpha, so it would lose the mask. The command warns about that. |
| Direction of hair strands (`_n` with `hair_flow 1`) | `bc5` | |
| Roughness map (`_rm`) | `bc7` | The alpha marks skin or paint, or names a material ("Fine surface of cloth, leather, paint and metal"). It stays exact where a block of 4 by 4 pixels has the value 0 or 255 everywhere. On the edge of a mask it was off by 19 of 255 at most on a character's body. |
| Pictures of 64 by 64 pixels or less | `rgba8` or `rgb8` | They are too small for the format to matter. |

`bc5` stores the red and the green of a normal map, and the graphics card works out the blue. Every detail level of a normal map is normalized again.

A graphics card that cannot read these formats still draws the textures. kjk then unpacks them to plain pixels while it loads them, and they take as much memory as `rgba8`.

A damaged `bc7` or `bc5` file is refused with a message in the log, because each file carries a checksum of its pixels.

### Leaving out the largest detail levels

`--max-size 2048` makes the texture at most 2048 pixels wide and high. Use it for maps that the camera never sees up close. A map of 2048 by 2048 pixels takes a quarter of the memory of one of 4096 by 4096. The companion maps of a texture can have other sizes than the texture itself.

These sizes keep a detailed character with hair under 120 MB of graphics memory. No difference from the uncompressed maps shows on the skin, the eyes and the hair, even close up. The weave of the clothing gets slightly softer in a close view.

| Map | Largest side |
|---|---|
| Face, colour and `_n` | 4096 |
| Face, `_rm` | 2048 |
| Head hair, colour | 4096 |
| Head hair, `_rm` | 2048 |
| Body skin, all three maps | 2048 |
| Iris and white of the eye, colour | 2048 |
| Iris and white of the eye, `_n` | 1024 |
| Brows and lashes, colour | 2048 |
| Brows, `_n` and `_rm` | 1024 |
| Teeth, all three maps | 1024 |
| Clothing, colour | 2048 |
| Clothing, `_n` and `_rm` | 1024 |

Hair whose `_rm` map says `hair_flow 0` does not use its `_n` map, so leave that file out.

### Hair and other cut-out textures

The smaller detail levels of a cut-out texture lose or gain pixels when the picture is made smaller, so hair looks thinner or thicker from far away. `--keep-coverage` scales the alpha of each level so that it covers the same share of the texture as the largest level. It then writes `kjk_coverage` into the texture's TXI, and the game draws the alpha as it is.

Use it for the colour of head hair, and for any other texture that is cut out. Do not use it for an `_rm` map, whose alpha is not a shape, or for brows and lashes, which are blended (`hair_soft 1`). The command does it by itself only for a `bc7` texture whose TXI has `blending punchthrough`, and `--no-keep-coverage` turns that off.

### Sharing the pixels of another texture

A texture can take the pixels of another one and keep its own keys. Its file then holds a TXI and no picture, and it takes no memory of its own. The key is `kjk_share`, followed by the name of the other texture:

```
kjk mdl tex --share mpfbf_hr_rm --out mpfbf_brow_rm.tpc --txi "hair_shader 1; hair_soft 1"
```

This works for a texture and for each of its companion maps. The other texture can share in turn, for at most four steps. A texture that shares in a circle, or whose other texture is missing, counts as missing.

### Texture size settings for characters

The graphics options hold a texture size for heads, bodies and hair. Each can be Auto, 1024, 2048 or 4096. Auto follows the option Texture Detail. A size drops the detail levels that are larger than it when the texture is loaded, for the texture and all of its companion maps.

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

## Skin, eyes, wet lines and hair

A texture can ask for a surface of its own with keys in the TXI of its `_rm` map. The keys work as the ones under "Tuning one texture" do. Colour keys take three numbers, for red, green and blue, from 0 to 4. A texture takes one of the kinds eye, wet line and hair. When it asks for more than one, the eye wins over the hair, and the hair wins over the wet line.

An eye, a wet line and hair are drawn under Classic lighting too. A texture without an `_rm` map can hold the keys that start with `eye_`, `sclera_`, `wet_` and `hair_` in its own TXI. A material that asks for none of these kinds costs nothing more, because each kind is compiled only into its own variants of the shader. The fine surface of garments and weapons is one more kind, and it has a section of its own below.

### Skin

`skin_sss` or `skin_sheen` above 0 turns a texture into skin. The alpha of the `_rm` map then marks skin instead of paint. A texel with alpha 0 is skin, and a texel with alpha 255 is not. The head and the body of a character match when both textures hold the same values.

| Key | Default | Range | What it sets |
|---|---|---|---|
| `skin_sss` | 0 | 0 to 1 | How far light spreads under the skin. Red light spreads the farthest, green light 44% as far, and blue light 20% as far. |
| `skin_sheen` | 0 | 0 to 1 | How bright the soft light at the skin's outline is. |
| `skin_micro_scale` | 22 | 1 to 160 | How many times the pore pattern repeats over the texture. |
| `skin_micro_strength` | 0.42 | 0 to 1.5 | How deep the pores are. |
| `skin_oil_roughness` | 0.28 | 0.12 to 0.65 | The roughness of the thin film of oil on the skin. |
| `skin_oil_strength` | 0.45 | 0 to 1.5 | How bright the highlight of that oil is. |
| `skin_film` | 0 | 0 to 1 | How much of a film of water lies on the surface, as on teeth, gums and the tongue. The film mirrors the lamps and the room. The green of the `_rm` map then says how wet each place is. 255 is fully wet, and 0 is dry. |
| `skin_film_size` | 0.12 | 0.02 to 0.5 | The size of a lamp's reflection in that film. |
| `skin_def_masks` | 0 | 0 to 1 | Above 0.5, the green of the `_rm` map holds the masks of the muscle definition. |
| `skin_tone` | 1 1 1 | 0 to 4 for each | A colour that the skin's texture is multiplied by. Texels that are not skin keep their colour. |
| `skin_thin` | 0 | 0 to 1 | How much light shines through thin parts, such as ears and nostrils. The green of the `_rm` map is then the thinness. 255 is the thinnest, and 0 lets nothing through. It does nothing together with `skin_def_masks`. |
| `wrinkles` | 1 | 0 to 3 | How deep the wrinkles of a moving face are. The `_w` picture holds their shape. 0 turns them off. |

A deep recess in the skin, such as the inside of a nostril, is never fully black. The shader adds a little dark red light there, which stands for the light that comes through the walls of the nose.

A small change of `skin_tone` shows clearly. On the light skin of the mannequin, `skin_tone 0.55 0.54 0.52` gives a dark brown skin. A red of 0.58 looks too red there, and a red of 0.50 looks green.

The alpha of a skin's `_rm` map is 0. Many image programs multiply the colours by the alpha when they resize a picture, which turns the whole map black. Resize each channel on its own.

A head with a face file (`docs/FACE.md`) can have a `_w` picture, which holds the wrinkles that its face makes when it moves. Grey 128 is the skin at rest. White stands 0.6 mm above it, and black lies 0.6 mm below it, when `wrinkles` is 1. Each channel holds one group of wrinkles, and the engine sets the depth of each group on each side of the face.

| Channel | Wrinkles |
|---|---|
| Red | The lines across the forehead. |
| Green | The folds between the brows and on the nose. |
| Blue | The lines beside and under the eyes. |
| Alpha | The folds beside the nose and the mouth. |

### Eye

`eye_shader 1` draws a closed eyeball. The iris lies behind the cornea at its true depth. The cornea takes no bumps from the normal map.

The texture is centred on the pupil, and its top points to the brow. A direction at the angle `a` from the eye's forward axis lies at the distance `0.5 * (a / 180 degrees)^0.7` from the texture's centre. The edge of the iris lies at the distance `eye_iris_r`. The pupil that is painted on the texture has 0.33 of the radius of the iris. Inside the iris the `_n` map is the relief of the iris, and outside it the map is the bumps of the white. In the `_rm` map, red is the roughness of the white and blue is its cavity. Green is not used.

| Key | Default | Range | What it sets |
|---|---|---|---|
| `eye_iris_r` | 0.141 | 0.05 to 0.3 | The distance of the iris's edge from the centre of the texture. |
| `eye_pupil` | 0.33 | 0.12 to 0.8 | The size of the pupil, as a share of the iris's radius. The edge of the iris stays where it is. |
| `eye_rough` | 0.04 | 0.01 to 0.5 | The roughness of the cornea. |
| `eye_ring` | 0.55 | 0 to 1 | How dark the ring around the iris is. |
| `eye_depth` | 1 | 0 to 2 | How deep the iris lies behind the cornea. 1 is a human eye. |
| `eye_caustic` | 1 | 0 to 2 | How much the iris brightens on the side away from a light. |
| `eye_occlusion` | 1 | 0 to 1 | How much the eyeball darkens near the lids. |
| `eye_light_size` | 0.11 | 0.02 to 0.5 | The size of a lamp's reflection on the cornea. |
| `eye_tint` | 1 1 1 | 0 to 4 for each | A colour that the iris's texture is multiplied by. |
| `eye_color` | none | 0 to 4 for each | A colour for the iris in place of its own. The texture then only gives light and dark. |
| `sclera_tint` | 1 1 1 | 0 to 4 for each | A colour that the white of the eye is multiplied by. |
| `sclera_rough` | 1 | 0.1 to 2.5 | A number that the roughness of the white is multiplied by. |

### Wet line

`wet_shader 1` draws the thin film of tears along the lids. The film adds a highlight and has no colour of its own. The same mesh darkens the eyeball under the upper lid.

In the texture, u runs along the lid. v is 0 at the edge of the lid and 1 on the eyeball. Red is how much film there is. Green is how the film leans across the line, and 128 is flat. Blue is not used. Alpha is how dark the shadow is.

| Key | Default | Range | What it sets |
|---|---|---|---|
| `wet_rough` | 0.08 | 0.02 to 0.6 | The roughness of the film. |
| `wet_strength` | 1 | 0 to 4 | How bright the film's highlight and reflection are. |
| `wet_shadow` | 1 | 0 to 1 | How dark the shadow in the texture's alpha is drawn. |
| `wet_light_size` | 0.12 | 0.02 to 0.5 | The size of a lamp's reflection on the film. |

### Hair

`hair_shader 1` draws hair cards, brows and lashes. The strands run along v, with the root at v 0. The alpha of the texture is the shape of the strands.

In the `_rm` map, red is the roughness, and 128 leaves `hair_rough` as it is. Green is a number for each strand, which varies its colour and its highlight. Blue is how open the hair is, and 0 is deep inside it. Alpha is the position along the strand, from 0 at the root to 255 at the tip.

| Key | Default | Range | What it sets |
|---|---|---|---|
| `hair_rough` | 0.5 | 0.1 to 1 | The roughness of the hair. |
| `hair_shine` | 0.6 | 0 to 4 | How bright the highlights are. |
| `hair_shift` | 0.09 | -0.4 to 0.4 | How far the two highlights are moved along the strand, away from each other. |
| `hair_through` | 1 | 0 to 4 | How much light passes through the hair from behind. |
| `hair_root` | 0.35 | 0 to 1 | How much darker the roots are. |
| `hair_vary` | 0.7 | 0 to 1 | How much the strands differ from each other. |
| `hair_inside` | 1 | 0 to 1 | How much darker the inside of the hair is. |
| `hair_flow` | 0 | 0 or 1 | 1 reads the direction of the strands from the red and green of the `_n` map. |
| `hair_soft` | 0 | 0 or 1 | 1 blends the edges of the strands with what is behind them. Brows and lashes need it, because their hairs are thinner than a pixel. Head hair does not, because its many layers of cards would be drawn in the wrong order. |
| `hair_tint` | 1 1 1 | 0 to 4 for each | A colour that the hair's texture is multiplied by. |
| `hair_color` | none | 0 to 4 for each | A colour for the hair in place of its own. The texture then only gives light and dark. |

`hair_color 0.10 0.085 0.08` gives black hair. Dark hair lets less light through than fair hair does.

Where shadows are traced with rays, one card of hair stops 36% of the light, and three cards stop all of it.

## Fine surface of cloth, leather, paint and metal

An outfit's texture of 2048 pixels has about 11 pixels for a centimetre of the garment. A thread is thinner than that, so the texture cannot show it. `fine_metres` above 0 in the TXI of the `_rm` map adds these details to a garment or a weapon. The game then lays small repeating pictures of threads, leather grain and scratches over the surface. It works the pictures out from formulas at its first start, so a texture pack does not bring them.

The alpha of the `_rm` map names the material of each pixel. It no longer marks paint.

| Alpha | Material | What the picture shows |
|---|---|---|
| 255 | Paint, metal, plastic, glass and rubber | Fine scratches and a very faint uneven surface. The scratches show most on metal and on smooth paint. |
| 170 | Leather | Small pebbles with creases between them. |
| 85 | Fine cloth | A plain weave for suits, shirts and trousers. |
| 0 | Coarse cloth | A thick weave for robes. |

The game takes the material whose number is nearest. The details fade out where the alpha is not close to one of the four numbers, so no wrong threads show on the border between two materials. A program that writes a smaller map should take the alpha of one of the pixels and should not mix two of them, because a mix of 255 and 85 is the number of leather. The smaller detail levels that `kjk mdl tex` makes do mix them, but only along the borders.

Both kinds of cloth also reflect light in their own way. Cloth has no sharp highlight. It has a soft shine at its outline, in the colour of the cloth.

Details that are smaller than a pixel of the screen turn into roughness. The surface then neither flickers nor gets glossy far away.

| Key | Default | Range | What it sets |
|---|---|---|---|
| `fine_metres` | 0 | 0 to 100 | How many metres of the surface the texture is wide. 0 turns the fine surface off. |
| `fine_strength` | 1 | 0 to 2 | How deep the threads, the grain and the scratches are. |
| `fine_weave_mm` | 0.6 | 0.2 to 10 | The distance between two threads of the fine cloth, in millimetres. |
| `fine_coarse_mm` | 1.6 | 0.2 to 20 | The distance between two threads of the coarse cloth, in millimetres. |
| `fine_leather_mm` | 1.4 | 0.2 to 20 | The size of a pebble of the leather, in millimetres. |
| `fine_scratches` | 1 | 0 to 2 | How deep the scratches in paint and metal are. |
| `fine_shine` | 1 | 0 to 3 | How bright the soft shine of the cloth is. |
| `fine_coat` | 0 | 0 to 1 | A clear coat over the paint. It takes the place of the coat that the alpha gives to other textures. |
| `fine_gaps` | 0 | 0 to 20 | A value above 0 makes the alpha of the colour texture a map of distances to panel gaps. The value is the distance between black and white, in millimetres. |

`fine_gaps` is for panel gaps, slots, screws and the edges of seams. A gap of 2 mm is only two pixels wide in an outfit's texture, so a painted gap always looks soft. With `fine_gaps`, the alpha of the colour texture holds how far each pixel lies from the edge of the nearest gap. A grey of 128 is the edge itself. A darker pixel lies inside the gap, and a brighter pixel lies on the surface beside it. The game draws the gap from these distances, with a small bevel, a steep wall and a dark ground, so its edge is sharp from any distance. A gap needs a width of at least two pixels of the texture. Its colour should be painted half as dark as it would be without the key, because the game darkens the ground too. The normal map should leave the gaps out. The whole texture counts as opaque while `fine_gaps` is above 0.

A texture that is 2.2 metres wide on the garment needs `fine_metres 2.2`. Measure it as the square root of the garment's area in square metres divided by the area that the garment takes in the texture, where the whole texture counts as 1. The parts of the garment should all have about the same scale in the texture, because the key holds one number for the whole texture.

A texture without `fine_metres` looks the same as before and costs nothing more. The keys work in every lighting mode in which the fine relief of skin works.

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
