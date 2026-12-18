# The ground canvas (step 3 of the ground plan)

Written on 2026-12-17 by the ground-canvas conversation, before any code. The plan it follows is section 3.4 and risk 3 of `2026-12-17-ground-plan.md`, with the decisions in that note's second part. This note says how the canvas is built, where it differs from the plan, and how steps 4 to 10 build on it.

## Terms

- **The canvas.** A set of textures, seen from above and centred on the camera, that hold the floor's composed values. It is built on the graphics card, in the same frame the floor is drawn.
- **A level.** One square of the canvas. Every level has the same number of texels across. Each level's texel is twice as wide as the one before, so each level covers twice the width. This is a clipmap in Christopher Tanner's sense (SIGGRAPH 1998).
- **A plane.** One kind of value the canvas holds, stored as one texture array with one layer per level. Step 3 makes one plane, the relief. Later steps add planes.
- **The direct path.** Today's floor shader, which blends the surfaces and the leaves itself at every pixel. It stays, for every place the canvas does not cover.
- **A tile of the update.** A square of 32 by 32 texels of one level, the unit the update pass draws.

## 1. The main change to the plan: the canvas holds the relief, not the final colour

The plan puts the floor's composed colour, normal and roughness in the canvas, and lets the floor shader read them instead of blending its layers. Measured against today's floor, that design cannot keep the look. The numbers are these.

- Today's surface pictures are 1024 texels across. The track and the soil repeat every 2.5 m, which is 2.4 mm a texel. The moss and the leaves repeat every 1.5 m, which is 1.5 mm a texel.
- The reference pictures are 3840 by 2160 pixels. With photo mode's field of view of 60 degrees, one pixel covers 0.54 mm of floor for each metre of distance. Under temporal anti-aliasing kjk samples textures one mip level sharper than that (`temporal.rs`, a mip bias of -1), so the floor's textures are read at about 0.27 mm a metre.
- In a clipmap with N texels across each level, a point at distance d is read from a level whose texel is between 2d/N and 4d/N wide.
- So at 5 m, today's floor shows its pictures at their own texel, about 2 mm. A canvas of 1024 texels would show 10 to 20 mm there, and a canvas of 2048 texels 5 to 10 mm. To match today's floor out to 10 m, each level would need 7,500 to 15,000 texels across. That is 220 MB to 900 MB for each level of colour alone.

The canvas of the plan's numbers (1024 texels, 1 cm a texel at its finest) would therefore blur the whole floor by two to three mip levels, and most of all in the close views.

The canvas of this step therefore splits the work.

- **The canvas holds what the parallax and the shadows of the relief read many times a pixel**: the composed height of the surfaces, and the height of the leaves lying on them. Today these reads are the floor's main cost. At each of up to 32 parallax steps the shader reads three surface heights, and at each of 8 shadow steps it reads three heights and up to eight leaf texels. With the canvas, each step reads one plane in two levels.
- **The floor shader still reads the surfaces and the leaves once, at the point the parallax found**, at their full sharpness. That is exactly today's last step, with today's code. The floor's colour, normal and roughness are therefore today's. Only the place the parallax lands and the shadows of the relief come from the canvas, and those are shaped by heights that vary slowly.

The plan's purpose for the canvas still holds. Every stamp of step 6 is drawn once into the canvas, so a frame costs the same however many stamps there are. A stamp's height, wetness and colour belong to the floor itself, so it cannot float or z-fight. Section 10 says how the colour of the stamps joins the floor.

## 2. The textures

The relief plane is one texture array in `Rgba8Unorm`, with one layer per level and no mipmaps. Each texel holds four values.

| Channel | Value | Written by |
|---|---|---|
| R | The surfaces' blended height, from 0 at their deepest to 1 at their top (today's `ground_height`). | Step 3 |
| G | The height of the leaf lying there, from 0 to 1 of the cover's `height_m`, and 0 where none lies (today's `ground_cover_height` before it is scaled). | Step 3 |
| B | Wetness, from 0 to 1. | Step 5. Step 3 writes 0. |
| A | Water depth over the floor, from 0 to 1 of a depth the ground file sets. | Step 5. Step 3 writes 0. |

Eight bits over today's 4 cm of relief is a step of 0.16 mm, which is finer than any parallax step. The heights are stored before the distance fade, so one texel serves every view.

The levels at Ultra are these. The finest texel, 2 mm, is about the texel of today's pictures.

| Level | Texel | Width covered | Reach from its centre |
|---:|---:|---:|---:|
| 0 | 2 mm | 4.1 m | 2.0 m |
| 1 | 4 mm | 8.2 m | 4.1 m |
| 2 | 8 mm | 16.4 m | 8.2 m |
| 3 | 16 mm | 32.8 m | 16.4 m |

Each level is 2048 by 2048 texels, so the plane takes 64 MB. Today's relief fades out between 8 m and 16 m from the camera (`ground_surface_at`), so four levels cover all of it. Beyond 16 m the floor has no parallax and no relief shadow today, and it draws by the direct path as it does now.

The plan's numbers were 1024 texels, three levels, 1 cm at the finest and 160 m in all. A debug variable (`KJK_GROUND_CANVAS`, in its own commit) chooses 1024 or 2048 texels or turns the canvas off. The proof measures both sizes, and the size the proof shows to be clean becomes the default. 1024 texels with five levels from 2 mm takes 20 MB.

## 3. The update pass

The update is a compute pass in kjk's render graph, run before the cameras draw (`RenderGraphSystems::Render`, before `camera_driver`), as the water's wave passes are. It reads the same inputs as the floor shader: the mask, the surface pictures, the cover's pictures and the ground's params.

- The main world, after the camera's transform is final in `PostUpdate`, works out each level's place and the list of tiles to draw. It sends them to the render world as one resource.
- The render world writes the levels' places into the canvas buffer and runs one dispatch over the list. Each workgroup of 8 by 8 threads draws one eighth of a tile's rows and columns, and the third dispatch dimension counts the tiles.
- Each thread finds the game X and Y of its texel's centre, reads the layer weights there from the mask, blends the surfaces' heights by today's rule, finds the leaf there by today's rule, and writes the texel. It reads the pictures with a footprint of one canvas texel, as if a camera looked straight down at the level's resolution.

The composition code moves from `odyssey_ground.wesl` into a module both shaders import, `ground_compose.wesl`. The floor shader and the update pass then run the same functions, so the canvas cannot drift away from the direct path.

The camera is the scene camera (`FlyCamera`), in the game and in kjk Studio alike. Another view of the floor, such as a picture of the surroundings, reads the same canvas at its true place in the world, and falls back to the direct path where the canvas does not reach.

## 4. How the strips scroll

Each level is a torus. The texel for the world texel at column i and row j sits at column i mod N and row j mod N, and the sampler repeats. Content never moves inside the texture, so nothing swims.

### Where each level is centred

A level centred on the camera wastes half its texels on the floor behind the camera, and the floor a third-person view shows is mostly 3 to 8 m in front of it. Each level's centre is therefore placed ahead of the camera. Level k's centre lies at the camera's place seen from above, moved along the camera's direction seen from above by 0.75 times the level's reach times the cosine of the camera's pitch. A camera that looks along the floor moves its levels forward the most. A camera that looks straight down keeps them under itself. The camera itself always stays inside every level.

The table gives the texel the canvas has on the floor straight ahead of each standard camera at 3, 5 and 8 m, with the levels centred on the camera and with them moved ahead. The last row is the floor that one pixel of a 3840 by 2160 picture covers at that distance.

| Camera (pitch down) | Centred on the camera, 3 / 5 / 8 m | Moved ahead, 3 / 5 / 8 m |
|---|---|---|
| `402dxn-wide` (18 degrees) | 4 / 8 / 16 mm | 2 / 4 / 8 mm |
| `402dxn-close` (35 degrees) | 4 / 8 / 16 mm | 4 / 4 / 8 mm |
| `402dxn` character view (18 degrees) | 4 / 8 / 16 mm | 2 / 4 / 8 mm |
| `fern-bank-third` (8 degrees) | 4 / 8 / 16 mm | 2 / 4 / 8 mm |
| `flowers-ridge-third` (22 degrees) | 4 / 8 / 16 mm | 4 / 4 / 8 mm |
| One pixel at 4K | 1.6 / 2.7 / 4.3 mm | 1.6 / 2.7 / 4.3 mm |

Moved ahead, the canvas's texel is 1.3 to 2.5 times the width of a 4K pixel on the floor these cameras show. A crumb of 1 to 4 cm is then 2.5 to 20 texels across at 3 to 5 m, and 1 to 5 texels at 8 m, where it covers only 2 to 9 pixels of the picture anyway. Centred on the camera, the same floor would be twice as soft.

This is the overlay's resolution for step 6. If David's close pictures show the stamps too soft even so, step 6 can add a plane that stores, for the stamp lying on top in each texel, which stamp it is and where. The floor shader then reads that stamp's own picture at full sharpness, and the canvas's resolution no longer shows at all. That costs one more read per pixel and needs no change to what step 3 builds.

A camera that turns moves the levels' centres. A turn of 180 degrees moves level 0's centre by 3 m and level 3's centre by 25 m, so every level is drawn again over the turn. A turn that takes half a second redraws about 0.6 million texels a frame at 60 frames a second, and the recordings of a fast turn check that this shows no late strip and no hitch.

### Snapping

Each level's centre is snapped to a grid of 32 texels of that level. When the centre crosses a grid line, the square moves by 32 texels, and the update draws the one column or row of tiles that came in. A run at 10 m a second moves 17 cm a frame at 60 frames a second, which is 85 texels of level 0. That is three columns of tiles, about 200,000 texels, for level 0, and less for each coarser level.

## 5. How the levels blend

For each pixel the floor shader picks two neighbouring levels and a share between them, once, at the pixel's place.

- **By footprint.** The level whose texel matches the pixel's narrower footprint, as a mip level is chosen, with the view's mip bias. The share between that level and the next follows the fraction, as trilinear filtering does.
- **By reach.** A level counts only where the point lies inside its square, less a margin. Because the levels are moved ahead of the camera, a level's square is not centred on the pixel's distance, and the reach is tested against the square itself. The margin is 0.5 m, the farthest the parallax can move a point today (4 cm of relief seen at the lowest angle it runs at). Over the outer eighth of each level's reach, the share moves to the next level.
- The finer of the two rules wins.

Every level holds the same composition at a different resolution, so moving from one level to the next changes only the filtering, never the content. The shader reads the plane with `textureSampleGrad` and the pixel's own footprint, so the graphics card's anisotropic filter still works inside a level at grazing angles.

## 6. After a load or a camera cut

The canvas has a generation number. A new area, a new ground file or new pictures (`redo::AreaUploads`) raise it. A raised generation draws every tile of every level in the same frame, before the floor draws. A camera that jumps further than a level's reach also redraws that whole level, because every one of its tiles is new.

A full redraw of the four levels is 16.8 million texels, done once. It never shows a floor drawn from old content, because it runs before the floor in the same frame. If the one-frame cost of a full redraw shows as a hitch, the redraw can be spread over a few frames while the floor uses the direct path for the levels not yet drawn. This is not built unless the recordings show the need.

## 7. How the parallax reads the canvas

- `ground_parallax` steps down the view ray as today, but reads the relief plane's R channel at each step, in the pixel's two levels.
- `ground_shadow` climbs toward the light as today, and reads R and G from the plane at each of its 8 steps.
- At the point the parallax found, the shader reads the surfaces and the leaves once with today's code. The colour, the normal, the roughness, the occlusion, whether a leaf lies there, and the height used for the wet hollows all come from that read, as today.
- The distance fade and the angle fade multiply the plane's heights in the shader, as they multiply today's heights.

One small difference from today remains on purpose. Today the parallax blends the surface heights along the whole ray with the layer weights of the pixel where the ray starts. The canvas blends them with the weights at each point. The mask's cells are 50 cm, and a ray moves at most 50 cm, so the difference is very small. The canvas's way is the correct one.

## 8. When the canvas is off

The floor draws by the direct path, exactly as today, in each of these cases.

- The area has no ground file. The canvas is then never made, and no texture is allocated.
- Classic lighting is on. The ground is drawn under Enhanced lighting only, today and after this step.
- A layer of the ground file grows only in shade (`shade = [...]`). Its weight depends on the room's lightmap at each pixel, which the canvas pass cannot read from above. `402dxn`'s file has no such layer. Step 1 projects the floors' lightmaps from above, and once that light is in, the canvas pass can read it and this case goes away.
- The pixel lies outside the canvas's reach.
- The debug variable turns the canvas off.

The canvas's textures, its buffer and its two new bindings (71 and 72 of the material group) exist in every floor material that binds the ground, as small placeholders when the canvas is off.

## 9. The lower presets

The plan's cost table gave High two levels, Medium one level at 4 cm and Low one level at 8 cm without parallax. In this design the canvas carries only the relief, so a preset without the canvas still draws today's look by the direct path. The step therefore ships these choices, which change nothing on screen.

- **Ultra.** 2048 texels a level, four levels.
- **High.** 1024 texels a level, five levels from 2 mm, 20 MB.
- **Medium and Low.** The direct path, as today.

Step 11 decides the real fallbacks from pictures. The plan's lighter presets (fewer parallax steps on Medium, no parallax on Low) are cheaper still with the canvas, because each step then costs one read.

## 10. What steps 4 to 10 use

- **Step 4, the new mud.** A new surface is a layer of the ground file, as today. The canvas composes its height with the others, through `ground_compose.wesl`, without new code.
- **Decision 5, hex tiling.** A layer may ask for hex tiling, as the rock walls have it. The tiling lives in `ground_compose.wesl`, so the canvas's heights and the pixel's colour use the same tiles and stay in step. With today's file no layer asks for it, so step 3 does not change the look. Decision 5 says hex tiling costs nothing per frame in the canvas. In this design it costs three reads per layer once per pixel for the colour, because the colour stays at full sharpness, and nothing per parallax step.
- **Step 5, the floor shape bake and its puddles.** The bake writes its water levels as an area grid seen from above, like the mask, in its own file (decision 6). The canvas pass reads it and fills the plane's B and A channels. The floor shader reads the water depth at the parallax's point.
- **Step 6, stamps.** The bake's stamp list goes to the graphics card as a storage buffer, with an index of which stamps touch each square metre. The canvas pass loops over the stamps of a texel's square and blends each into the relief plane's height. A second plane, the overlay, holds the stamps' colour with their cover in alpha, and a third holds their normal and roughness. The floor shader lays the overlay over the surfaces it read directly. The overlay is the one place where the canvas's resolution shows on screen. Section 4 gives its texel at 3, 5 and 8 m in the standard cameras, and the way to full sharpness if David finds it too soft.
- **Step 7, the green edge.** Its gradient is an area grid and a measure of the mask rules, so the canvas follows it through the weights. The flora reads the same grid.
- **Step 8, roots.** Root lines are stamps drawn as strokes: a ridge into the height, bark into the overlay.
- **Step 9, the foot of the walls.** The rock walls already bind the ground (`GroundBound`) and run its shader on their soil bank. They read the same canvas through the same functions.
- **Step 10, rain rings.** They read the water depth from the plane's A channel.

The update pass is written so that adding a plane means one more storage texture in its bind group, one more output of the compose function and one more binding in the floor material.

## 11. How the step is proved

- The four reference cameras and the nine corridor cameras are shot before and after, in the game's own light and never brightened. The difference is measured per pixel in linear light over the floor.
- Today's corridor is nearly black (a median of 0.0001 in linear light in the close view), so the pictures in the game's light cannot show a difference. The same cameras are therefore also shot with a debug view that draws the floor's colour unlit. Those pictures are used only to measure. They are labelled as such and are never given as pictures of the look.
- A recording runs fast down the corridor and one turns the camera fast. A debug view tints each level in its own colour, so seams and late strips can be seen and checked.
- A load and a camera cut are each recorded, to show the first frame is complete.
- With no ground file, and under Classic lighting, the floor must draw exactly as before. The pictures are compared pixel for pixel.
- Once step 1's lightmap bake is merged, the same proof runs again under the new light.

## 12. If the canvas cannot be made clean

The fallback is the plan's: texture bombing in the floor shader, with fewer kinds of stamps and fewer parallax steps. The direct path stays in the code in every case, so falling back costs no work on what is built here.
