# Repainting the Ebon Hawk's hull texture with an image model

This note is the plan for a new hull texture for the Ebon Hawk, and the
record of how it is made. The Hawk is the test case. The method is written
so that it can be used again for other ships, placeables and rooms.

## Where we start

The Nar Shaddaa remaster slice (branch `remaster/nar-shaddaa-slice`, assets
in `kjk-engine/remaster`) changed the Hawk in three ways. We compared each
change on its own, rendered headless in kjk (the Hawk viewer, made by
`hawk-compare.sh` in the slice folder).

- The bevelled mesh changes nothing visible. The slice bevelled 1,065 hull
  edges by 1.8 cm, on a ship about 25 m long, and the Hawk's mesh now has
  about 11,900 triangles. We drop this pass.
- The hull texture `per_eh1` is the original 512×512 texture enlarged 8 times
  by an AI upscaler. It has more contrast than the original, which David
  likes. Its fine detail is invented by the upscaler, so the "greebles" are
  too sharp and do not read as anything.
- Its normal map was generated from the upscaled colours, so the lighting
  draws the same invented lines a second time.

Parallax occlusion mapping now exists on branch `remaster/parallax`. It reads
a `<texture>_h` height map when `KJK_REMASTER` is set, and only under
Enhanced lighting. A first height map, drawn by agy, showed that a height map
traced from the current texture inherits its problems: invented panel grids,
traced noise in the trenches, and depths with no rule.

## The goal

A new hull texture that is a reinterpretation of the Hawk, faithful to the
original in style and feel. It keeps KOTOR's worn Corellian freighter look,
the orange and white livery, big calm panels, and detail packed into the
trenches and around the engines. Every detail on it must read as something:
a seam, a plate, a vent, a grate, a pipe.

The colour texture, the height map, the normal map and the roughness and
metal map are made from the same shapes, so that they agree.

## The method

The method is the one that worked for the character designer's skin in
December 2026 (Superd22/kjk issue 92). An image model (Gemini's, run through
agy) repaints a texture that already has the right UV layout. The prompt
says to keep the layout and to paint something new. Variants are edits of an
approved picture, never new pictures. Fine work happens in crops at full
scale, which are pasted back with colour matching and a feathered edge.

The Hawk's atlas differs from a face texture in two ways, and the plan
answers both.

- The atlas has many hard-edged UV islands instead of one smooth one. So the
  work happens in tiles of 1024×1024 over the 4096×4096 atlas, and the model
  is told which island is which part of the ship.
- The model must know what each area is meant to be. So every tile's prompt
  describes its content, generated from a label map: "this island is the top
  of the left mandible, an orange painted plate; the strip across it is a
  grated trench".

## Steps

Each step ends with pictures for David to judge before the next one starts.

1. **The island map.** Read the Hawk's mesh (`ehok01` in room `301nara`) and
   write a map of its UV islands at 4096×4096. Each island gets a number, its
   place on the ship ("left mandible, top"), its size on the ship in metres,
   and its texel density. The map also records which island edges meet on the
   ship, so that seams can be checked later. A render of the ship with each
   island in its own colour shows that the map is right.
1b. **A new unwrap.** Added after step 1. The 2004 layout mirrors half of the
   ship and shares texels between the tops and the undersides (see "Step 1
   result"), which rules out markings, varied wear and detail that makes
   sense. David chose on 2026-12-09 to re-unwrap the Hawk into zones that make
   sense: one region of the texture per part of the ship (the nose, each
   mandible, the cockpit, the dorsal dome, the rear hull, each engine nacelle,
   the landing gear, the ramp), with no mirroring and no shared texels. The new
   UVs reach the game through the remaster's room override
   (`<KJK_REMASTER>/rooms/301nara.glb`). The original texture is transferred
   onto the new layout by 3D position, so that the image model still gets a
   layout reference that matches the ship. From here on, a "crop" means one
   zone of the new layout, not a fixed tile. On 2026-12-09 David chose 8192×8192
   for the new hull texture, so that one texel covers about 8 mm of hull, as
   sharp as the slice's texture with no texel shared.
2. **The label map.** Draw, per island, what each area is: orange plate, white
   plate, seam, trench, grate, vent, hatch, engine, cockpit frame, markings.
   The distinct objects agy found (vents, hatches, the ring with its fins, the
   boarding ramp, the thruster rings, the radiator fins) are kept as fixed
   points. The panel layout and the trench greebles are left open for the
   repaint.
3. **The style anchor.** Repaint one tile first, from its labels and the art
   direction above. David approves it. It is then attached to every later
   tile so that the tiles keep one style.
3b. **All maps on the nose first.** Added on 2026-12-09 at David's request:
   before any other zone is painted, the nose is taken to a finished material,
   to prove that the maps look good and can be made cleanly. The height map
   comes from the label map and the stage masks recorded while painting (one
   kind of detail per edit), with fixed depths: seams about 1 cm, hatch
   outlines about 1 cm, vents and trenches 5 to 8 cm, greebles raised or
   recessed as one extra Gemini edit per crop ("the same image as a height
   map") decides, checked against the masks. If that edit is unreliable,
   greebles are shallow and raised by default. The normal map comes from the
   height map only, never from the colours. The roughness and metal map
   (`_rm`: R roughness, G metalness, B cavity) comes from the labels and
   masks: paint matte, chipped paint bare metal, grime and rust rougher,
   trench machinery and engines metal. The nose is rendered with all four maps
   in the parallax build, from the usual views plus close and grazing angles,
   next to the colour alone. The method is fixed until the nose looks right,
   and only then do the other zones start.
4. **A seam test.** Repaint two or three neighbouring tiles, weld them, and
   render the ship where they meet and where islands join across tiles.
5. **All tiles.** Repaint the rest, align each tile to the layout, and weld
   the seams.
6. **Height, normal and shine maps.** Make them from the labels and the
   approved paint, with fixed depth rules: seams about 1 cm, plates about
   2 cm, vents and trenches 5 to 8 cm. Check them on the ship across the UV
   joins, with parallax on.
7. **The record.** Keep the prompts, the scripts and what failed in this note,
   so that the method can be used on the next asset.

## Open questions

- Whether one style anchor keeps sixteen tiles consistent. Step 3 and step 4
  answer it early.
- How to handle islands that cross a tile edge. The plan is to paint each one
  in the tile that holds most of it, and to check the seams in step 4.
- Whether the 4096 atlas is enough. Each texel covers about 1 to 3 cm of hull,
  so detail finer than that needs a detail layer in the shader later.

## Files

- The slice and the comparison scripts: `~/perso/kjk-support/nar-shaddaa-slice/`
  (`hawk-compare.sh`, `hawk-views.txt`).
- The original texture, decoded: `work/hawk-soften/orig/per_eh1.png` in that
  folder. It is flipped vertically compared with the TGA row order.
- agy's first height map and its script: `work/hawk-height/` in that folder.
- The skin work this method comes from: Superd22/kjk issue 92, and agy's
  scripts in `~/.gemini/antigravity-cli/brain/a84d449c-b8fa-4d3c-8461-2ab02357ecf3/scratch/`
  (`seam_weld.py` for alignment and welding, `make_layout_refs.py`).

## Step 1 result

The island map is built. Everything is in
`~/perso/kjk-support/nar-shaddaa-slice/work/hawk-islands/`. The scripts are in
`scripts/`: `islands.py` builds the data, `draw.py` draws the pictures and the
TGAs, and `compare_remaster_uvs.py` checks the slice's mesh.

### What was measured

Only one mesh in `301nara` uses `per_eh1`: `ehok01`, with 3,325 triangles. The
mesh was exported from the stock game with `kjk export-room`.

The slice's bevelled mesh keeps the original UVs. 99.6% of its vertices sit
within 1 texel (at 4096) of a stock vertex's UV. The bevel created 26 vertices
with the UV (0, 0), on the dorsal dome and on two small pieces on the forward
hull. They cover 0.05% of the texture, so the map is valid for both meshes.

The Hawk stands at an angle in the room. Its nose points 33.5 degrees from +X.
The descriptions use the ship's own sides: port is the left side when facing the
nose, starboard the right side.

- **Islands.** The texture has 300 islands. An island is a set of triangles
  joined by shared UV edges. Two of them are tiled pieces (see below), so 298
  appear on the map.
- **Pieces.** An island can be shown in several places on the ship. Each such
  place is a piece. There are 408 pieces. 93 islands carry two or more pieces,
  most often a port and a starboard copy.
- **Mirroring.** 204 of the 408 pieces show the texture mirrored. They cover
  952 m² of the ship's 2,111 m². Port and starboard are mirror copies almost
  everywhere, so any lettering or arrow painted on the hull reads backwards on
  one side.
- **Stacking.** Many islands also share texels without sharing UV points.
  44% of the 4096 atlas is covered by two islands or more. 246 islands share at
  least half of their texels with another island. They form 42 stacks, and the
  biggest has 33 islands. Three stacks matter most for the repaint:
  - The top of the rear hull (islands 23 and 27) and its underside (22 and 26)
    use the same texels. The underside gets the top's paint, stripes included.
  - The patch in the top left corner (island 6, the top of the forward hull to
    starboard of the nose) is a library of greebles. About 40 small islands
    reuse parts of it: side fins, landing gear, undersides and bits of the
    forward hull.
  - The top of the nose (island 70) contains the centre line of the rear hull
    between the engine nacelles (island 135).
- **Texel density.** At 4096 the median is 118 texels per metre, so one texel
  covers 8.5 mm of hull. 90% of the hull area lies between 97 and 178 texels
  per metre. The earlier estimate of 1 to 3 cm per texel was too coarse. At
  512, the original has 15 texels per metre, or 6.8 cm per texel.
  - The landing legs, the side fins, the dorsal dome and the curved pipes are
    2 to 3 times denser than the hull, at 250 to 360 texels per metre.
  - The top plate of the forward hull to starboard of the nose (piece 69a,
    6.3 m²) is squeezed into a patch of 46 × 44 texels. That is 12 texels per
    metre, so it can hold almost no detail. Its underside (181a) has 70 texels
    per metre.
  - The undersides of the two front landing feet (islands 15 and 290) have no
    UV area at all. Each of them shows a single texel.
  - Two pieces of 0.07 m² on the forward hull (islands 299 and 300) have UVs that
    run from 0 to 30. They show the whole atlas 30 times over. They are left
    out of the maps.
- **Seams.** 587 pairs of islands meet on the ship, through 1,447 pairs of UV
  edges. Together the seams are 1,796 m long. In 29 of them both sides lie in
  the same island. The mesh also has 361 open edges, where the hull has no
  neighbouring face.
- **Tiles.** 109 of the 298 islands cross the 1024 tile grid. 79 of them have
  more than 10% of their texels outside their main tile. A quarter of all used
  texels lie outside their island's main tile. Every large panel is cut:
  - The four quarters of the rear hull (22, 23, 26 and 27) spread over 3 or 4
    tiles each, with 26% to 46% outside the main tile.
  - The top of each engine nacelle (112 and 113) spreads over 4 tiles, with
    61% outside the main tile.
  - The outer and inner sides of the mandibles (133 and 173) spread over 4 and
    5 tiles, with 55% outside the main tile.
  - The top, sides and underside of the nose (70, 71 and 74) are cut in two by
    the line between tile rows 1 and 2.
- **Unused space.** 24% of the atlas is empty. Each tile uses between 63% and
  88% of its texels.

### What this means for the repaint

- Painting fixed 1024 tiles would cut the big panels in half. The crops should
  follow the islands instead: one crop per large island or stack, placed
  around it, and painted back at full size.
- The paint of a stack shows in every place its islands go. A prompt for a
  stack must describe all of its places, or the stack must be split by
  re-UVing it. The rear hull's underside showing the top's livery is the
  clearest case.
- Mirrored copies rule out text and asymmetric markings, unless the mesh's UVs
  are changed.
- Piece 69a, the landing feet and the two tiled pieces need new UVs to get any
  detail at all.

### Files

- `islands.json` holds the data. For each island it gives its UV and pixel
  bounding boxes, its texels, its area on the ship, its texel density, its
  pieces and their places, its tiles, the islands it overlaps and the islands
  it shares texels with. For each piece it gives its place, its area, its
  density, whether it is mirrored, and its centroid and bounding box in metres.
  The file also lists the seams with their UV edges and the stacks.
- `island_id_4096.png` is the island ID map: 16-bit grey, 0 for empty, the
  island number otherwise. It is in image orientation, like
  `work/hawk-soften/orig/per_eh1.png`. The game's TGA stores the V = 0 row
  first, so TGA row r is PNG row 4095 − r. Where islands are stacked, the
  smaller island is kept.
- `islands_4096.png` shows every island in its own colour with its number.
  Texels shared by two or more islands are cross-hatched.
  `islands_tile_grid_1024.png` is the same picture at 1024 with the tile grid.
  `islands_bigontop_4096.png` keeps the bigger island where islands are
  stacked.
- `seams_4096.png` draws each seam's two sides in the same colour, with the
  seam's number on both sides.
- `per_eh1_islands.tga` and `per_eh1_islands_bigontop.tga` are the island
  pictures in the format and row order of the slice's `per_eh1.tga`.

### The check on the ship

The two TGAs were put into clones of the game copy, `tsl-islands` and
`tsl-islands-b`, and rendered on the original mesh with the variants `islands`
and `islands-b` of `hawk-compare.sh`. The renders use the five views of
`hawk-views.txt` and three more (from above, from the front and from the rear),
listed in `work/hawk-islands/hawk-islands-views.txt`. The pictures are in
`hawk/islands/` and `hawk/islands-b/`.

Every number I checked lands on the part its description names. They include
these: 70 is on the top of the nose, 138 and 169 on its front, 21 on the top of the starboard
mandible, 133 on the mandibles' outer sides, 23 and 27 on the top of the rear
hull to port and starboard, 112 and 113 on the engine nacelles, 117 on the
exhausts, and 82 on the boarding ramp. Mirrored copies show their numbers
backwards. Where islands are stacked, the render shows the number of whichever
island was drawn last. This is why the top of the forward hull shows the small
islands' numbers in `islands` and its own island 6 in `islands-b`.

## Step 1b result

The Hawk has a new UV layout. Every face has its own texels. Nothing is
mirrored, nothing overlaps, and every UV lies between 0 and 1. The texture is
split into 13 zones, and each zone is one rectangle of the atlas. Everything
is in `~/perso/kjk-support/nar-shaddaa-slice/work/hawk-unwrap/`.

### The zones

The zone rectangles are in `layout.json`, in image pixels at 4096 (x right,
y down, the orientation of `work/hawk-soften/orig/per_eh1.png`). At 8192 every
number doubles.

| Zone | Rectangle at 4096 [x0, y0, x1, y1] | Area on the ship | Texels per metre at 4096 |
|---|---|---|---|
| nose | 0, 2152, 824, 4072 | 229 m² | 61.7 |
| cockpit | 2336, 3156, 2700, 3804 | 31 m² | 61.7 |
| port mandible | 2680, 1260, 3944, 2400 | 229 m² | 61.7 |
| starboard mandible | 1344, 0, 2268, 1384 | 199 m² | 61.7 |
| central hull top | 0, 0, 932, 2152 | 294 m² | 61.7 |
| central hull underside | 1152, 3156, 2336, 4012 | 146 m² | 61.7 |
| rear hull top | 1152, 1624, 2680, 3156 | 335 m² | 61.7 |
| rear hull underside | 2268, 0, 4064, 1260 | 336 m² | 61.7 |
| port nacelle | 932, 0, 1344, 1624 | 90 m² | 61.7 |
| starboard nacelle | 2700, 3000, 3804, 3552 | 90 m² | 61.7 |
| landing gear | 2680, 2400, 3872, 3000 | 47 m² | 92.5 |
| ramp | 2700, 3552, 3892, 4000 | 26 m² | 123.4 |
| small parts | 824, 2152, 1152, 3916 | 57 m² | 61.7 |

The zones follow the ship's parts:

- The nose is the long spine in the middle of the ship. The cockpit is its
  front end, from 12 m forward of the dorsal dome, around the windows.
- The central hull holds the dorsal dome, the hull between the nose and the
  mandibles, and the band of the round hull level with the dome. The rear
  hull is the round hull behind it.
- The central and the rear hull are each split into a top and an underside
  zone, because both are large and the undersides are painted differently.
  The rim of the round hull goes with the top.
- Each nacelle zone holds the nacelle's cowling and its exhaust.
- The landing gear zone holds the three landing legs and their feet.
- The ramp zone holds only the boarding ramp: its slanted plate and the
  plate at its foot.
- The small parts zone holds the two side fins, the antennas on the dome and
  the hatch ring under the dome.

The zones come from step 1's pieces. A piece of the 2004 unwrap goes whole to
one zone, so the zone borders follow the original panel lines.

### The unwrap

The unwrap is made by Python scripts, without Blender. Each zone is cut into
charts along edges sharper than 30 degrees. Each chart is cut open into a
disk if needed, with its seams placed on undersides and hard edges first. It
is then flattened with LSCM and ARAP, so that one metre on the ship is one
metre in the chart. A chart that stretches by more than 12%, overlaps itself,
or fills less than 60% of its bounding rectangle is cut again along its
sharpest edges. A flat panel is never cut through. Small charts (under
1.5 m², or narrower than 40 cm) are joined to the neighbour they share the
longest edge with, when the joined chart still flattens cleanly and stays
compact. The result is 500 charts.

Each chart is turned so that its longest side runs along U or V. Among the
four such turns, the one that points the ship's forward direction up (or, on
walls, the ship's up direction) is kept. The packer may still turn a chart by
90 degrees to fit it, so some labels on the checker run sideways or upside
down. None of them is mirrored.

Each zone is packed on its own, at several widths, and the smallest rectangle
is kept. The zone rectangles are then placed in the atlas. The density is the
highest one at which every zone fits.

### The checks

`verify.json` holds the checks of the final layout:

- No triangle is mirrored. All UVs lie between 0.002 and 0.998.
- No two charts come closer than 16 texels at 4096. This is measured on the
  rasterized layout, not only promised by the packer.
- Stretch is measured per triangle against its zone's density. Half of the
  hull area is within 0.1% of the target, 99% within 2.5%, and the worst
  triangle is at 11.6%.
- The charts cover 51% of the atlas. The rest is padding between the charts
  and space between the zones.

### Texel density

| | Hull | Landing gear (1.5 times) | Ramp (2 times) |
|---|---|---|---|
| 4096 | 61.7 texels per metre, 16.2 mm per texel | 92.5 texels per metre, 10.8 mm per texel | 123.4 texels per metre, 8.1 mm per texel |
| 8192 | 123.4 texels per metre, 8.1 mm per texel | 185 texels per metre, 5.4 mm per texel | 247 texels per metre, 4.1 mm per texel |

For comparison, the slice's 4096 texture on the 2004 layout has a median of
118 texels per metre (8.5 mm per texel), but it reaches that only by sharing
and mirroring texels. The original 512 texture has 15 texels per metre.

### The override

`remaster-unwrap/rooms/301nara.glb` is a copy of the slice's room with its
Hawk replaced by the stock `ehok01` (3,325 triangles, not bevelled) carrying
the new UV1. Positions, normals and UV2 are exactly the stock mesh's. The
mesh has 7,861 vertices instead of 7,817, because a vertex is split where the
new UV1 needs it. The slice's other meshes, including the `kjk:add:*` meshes,
are copied unchanged. `kjk export-room` reports "remaster override accepted:
39 meshes (11 added), 8853 triangles", and the renders log "301nara draws 39
meshes" from that file.

### The textures

`scripts/transfer.py` finds, for every texel of the new layout, its point on
the ship, and reads the old texture at that point's old UV (bilinear, wrapping
like the game). The padding is filled with the nearest chart texel. The files
are in `textures/`, in the format and row order of the slice's `per_eh1.tga`:

- `per_eh1_orig.tga` is the original 512 texture on the new layout, at 4096.
- `per_eh1_slice.tga` is the slice's 4096 texture on the new layout.
- `per_eh1_n_slice.tga` and `per_eh1_rm_slice.tga` are the slice's normal map
  and shine map on the new layout, at 2048 like the originals. They are moved
  too, because the old ones would no longer match the new UVs. The normal
  map's tilt is turned per triangle, by the same 2D turn that takes the
  triangle's old UVs to its new ones, so that each texel tilts the same way
  on the hull as before.
- `per_eh1_checker.tga` is a checker of 32-texel cells, tinted per zone, with
  the zone's name written across it. `*_preview.png` are 2048 previews of the
  three colour textures, in image orientation.

Where the old layout shared or mirrored texels, the transferred textures
copy that paint as it was. For example, the rear hull's underside still shows
the stripes of its top. The repaint will replace it.

### The check on the ship

The textures were put into clones of the game copy. `tsl-unwrap-checker` and
`tsl-unwrap-orig` have the new `per_eh1.tga` and no `per_eh1_n` or
`per_eh1_rm`. `tsl-unwrap-slice` has all three moved files. `tsl-hawkorig-eh1`
is the slice without its three `per_eh1` files, so that the stock 512 texture
shows. `hawk-compare.sh` has four new variants: `unwrap-checker`,
`unwrap-orig`, `unwrap-slice`, and the reference `oldmesh-origtex` (the stock
mesh and layout with the stock texture). The views are in
`hawk-unwrap-views.txt`. They are the eight views of step 1 and three close
views of the boarding ramp. The pictures are in `hawk/unwrap-checker/`,
`hawk/unwrap-orig/`, `hawk/unwrap-slice/` and `hawk/oldmesh-origtex/`.
`compare/` holds the old and new layouts side by side for every view
(`orig-*.jpg` and `slice-*.jpg`).

On the checker, the cells are square and even, and no label reads mirrored.
The cells change direction at chart seams, and they are smaller on the
landing gear and the ramp, which have more texels. The transferred textures
look the same as the old layout in every view, the ramp included.

A first run put the starboard front landing leg in the ramp zone. The ramp
close-ups showed it, and the rule was narrowed.

### Which size

I would choose 8192. At 4096 the new layout gives 16 mm per texel on the
hull. That is half the sharpness of today's slice texture, because the old
layout doubled its density by sharing texels. At 8192 the hull gets 8.1 mm
per texel, as sharp as today, with every face painted on its own. The zones
are then between 730 and 3,600 pixels on a side, which suits crops for the
image model. The cost is memory: an 8192 colour texture is 256 MB
uncompressed, or about 85 MB in BC7 with its mips.

### Files

- `scripts/`: `zones.py` (the zones), `unwrap.py` (the charts),
  `pack.py` (the layout), `verify.py` (the checks), `write_glb.py` (the
  override), `transfer.py` (the textures), `draw_layout.py` and
  `show_charts.py` (debug pictures), `sheets.py` (the side-by-side pictures).
  They run with `uv run --with numpy --with scipy --with pillow --with
  matplotlib python scripts/<name>.py`, in that order.
- `layout.json`: the zones and the density. `verify.json`: the checks.
- `debug/layout.png`: every chart in the atlas with the zone rectangles.
  `debug/zones_views.png`: the zones on the ship from six sides.
- `debug/new_uv.npy`: the new UV1 per triangle corner, in the triangle order
  of the stock `ehok01`.

## Step 2 result

The label map is built on the new layout at 8192×8192. Every used texel has
one label. Everything is in
`~/perso/kjk-support/nar-shaddaa-slice/work/hawk-labels/`.

This is the second version. David found faults in the first one: a markings
square, struts and a collar labelled as cockpit frame, ragged livery edges,
hatches on ochre paint, grate strips and dark crescents the original does not
have, and treads on a plain ramp. The version below fixes them. A measured
check against the original paint, described further down, flagged every one
of those faults in the first version.

### The labels

There are eight labels. `legend.json` lists them with their colours, their
area on the ship and the reason each one exists.

| Label | Area on the ship | Why it exists |
|---|---|---|
| orange painted plate | 633 m² (29%) | The Hawk's livery colour. Olive and ochre patches of the original are orange paint with dirt, so they count as orange. |
| white or bare durasteel plate | 1,214 m² (57%) | The other livery colour. White, light grey, light beige and blue-grey bare metal plates read the same from the landing pad, so they share one label. |
| dark trench | 206 m² (10%) | The recessed channels and bays. In the original they are dark fields with light pipes in them. The repaint fills them with greebles. |
| grate, grille or fins | 5 m² (0.2%) | The band of radiator fins on the front of the central hull, which the original paints as ribs. |
| vent | 9 m² (0.4%) | Small recessed boxes with slats or a slot that the original shows: grille boxes on the central hull and the mandibles, a slot and an intake on the nose, the long slot on the central hull's front. |
| hatch | 14 m² (0.6%) | Access panels whose outline the original shows: the framed hatch on each mandible's top and the two maintenance plates on each half of the rear hull's top. |
| engine nozzle or exhaust | 57 m² (2.7%) | The round exhausts of the nacelles: the olive cowl lip, the thruster rings, the bore and the inner ring with its fins. |
| bare metal part | 13 m² (0.6%) | Unpainted mechanical parts: the landing legs above their feet and the pipes along the side arms. |

There is no cockpit glass label, because the windows are a separate mesh,
`ehok02`, with its own texture `per_eh2`. There is no cockpit frame label,
because the struts in front of the cockpit are orange painted structure in
the original and the collar of the core is white and grey metal. There are no
markings areas for now; they will be decided later with David.

### How the labels are made

`scripts/labels.py` builds the map in these steps.

1. **Livery as clean shapes.** The original 512 texture is smoothed with a
   5×5 median and sorted into orange, white and trench by colour. A trench is
   a dark area, or a field where more than a third of the 9×9 neighbourhood
   is dark. Four rounds of a 3×3 majority vote remove speckle, and patches
   smaller than 40 texels of the original (about 0.18 m²) are removed. This
   removes the chipped paint. Each region is then outlined, the outline is
   simplified to straight segments (1.2 texels of the original at most, so
   arcs become short segments), and the polygons are filled again at 8192 in
   the old layout. agy's outlines of the recessed bays are added as trench
   polygons, but not the noise agy traced inside them. Each new texel reads
   the polygons at its old UV. `debug/livery_old_layout.png` shows the
   polygons next to the original texture.
2. **Undersides.** A triangle counts as shared when more than 30% of its old
   texels are also used by another part of the ship (`scripts/shared.py`).
   Shared faces that look down get the decisions listed below. They apply
   only to the real undersides: below 12 m on the mandibles and below 13.5 m
   on the central hull top. Small downward faces higher up keep the original
   paint.
3. **Parts.** The landing legs above their feet and the pipes are bare metal.
4. **agy's objects.** They are redrawn from the coordinates in
   `build_hawk_height.py`, in the old layout, and moved to the new one by
   each texel's old UV. Each object is kept only on the parts listed in
   `OBJECTS`, and only where the original paint shows it. Inside the exhaust
   ellipse on the nacelles, olive and dark paint is engine.
5. **Port and starboard.** The rear hull top and underside, the central hull
   top and the small parts are copied from starboard to port at the mirrored
   point of the ship. Every zone is then compared with its mirror
   (`scripts/symmetry.py`).
6. **Slivers.** Specks under 0.02 m², left where two polygons meet, take the
   label around them.

### Decisions where the old paint was shared or mirrored

- The rear hull's underside used the same texels as its top. It showed the
  top's orange arcs and dark maintenance plates. It is now a white plate. Its
  own orange keel is kept: a tapered band from under the dome to the rear
  rim.
- The central hull's underside, and the low faces of the central hull that
  look down, used the top's texels. They are now white plate.
- The mandibles' undersides used their tops' texels. They are now a white
  plate with an orange band 0.6 m wide along the inner and outer edges, and
  their bevels are orange.
- The nose's underside stays orange, like the rest of the nose.
- The two halves of the rear hull's top had different details. The port
  half is now a mirror of the starboard half, with two maintenance plates as
  hatches on each side.
- The central hull's top, the side fins, the pipes and the rear hull's
  underside are mirrored from starboard to port where the ship has the same
  shape on both sides. The forward hull plate exists only on starboard, so
  it keeps its own labels.

### agy's objects that were dropped

- The ramp's treads. The original ramp top is a white plate.
- The pentagon on each mandible's top. It is about 6 m², too big to read as
  one hatch, and it is orange plate until David chooses how to show it.
- The access plate on the nose's top and the inspection hatch under the
  nose. The original paint shows no outline there.
- The toothed channel, a dark detail inside the side trenches.
- The radiator fins on the rear hull's rim and on the landing legs. The
  original has ribs only on the front of the central hull.
- Copies of objects on shared undersides.

### The measured check against the original paint

`scripts/check_paint.py` compares the label map with the original paint,
texel by texel, at 2048. For each texel it reads the original 512 texture at
the texel's old UV and sorts it into orange, white, trench or other (green)
with the same colour rules as `legend.json`. Orange, white and trench must
match. Any other label placed over orange, white or trench counts as a
relabel. Texels within 1.5 texels of the original of a colour boundary are
not counted, since a boundary that moves by less than one old texel is not a
change. Texels under an underside decision or copied by the mirror are
counted apart. `scripts/check_report.py` sorts the charts above 3%.

The check was run first on the faulty first version (`debug/labels_8192_v1.png`).
It flagged 228 charts. Among them were all the cockpit frame charts (the
struts and the collar, 100% relabelled), the mandibles' front faces (charts
62 and 103, 100% hatch, and charts 61 and 102, 48% hatch), the grate strips
on the rear hull's rim (charts 261 and 277) and the ramp's top (chart 434,
96% grate). In that version, 17.4% of the compared texels differed from the
original, with the decisions included.

On the fixed map:

- 4.2% of the compared texels differ for no decision. The underside decision
  covers another 4.2% and the mirror 1.7%.
- 64 charts above 3% are object or part labels: the exhausts (engine), the
  landing legs and pipes (bare metal), the radiator fins, and the vents and
  hatches listed above. Each one is a label the original shows as an object.
- 19 charts above 3% differ in livery. 15 of them are greeble fields that
  the label calls trench where the check sees some white. They include the
  side arms' top (charts 141, 142, 153, 161, 162 and 166), the rim side of
  the rear hull (261 and 277) and the mandibles' outer slots (91 and 127).
  Their light pixels are pipes inside a dark field, which the repaint draws
  as greebles. The other four are edge shifts of 4% to 6%. Two are on the
  nose (chart 1) and the dome (chart 195). The other two are thin trench
  edges on a mandible (chart 51) and a side fin (chart 458).

`renders/check_before.png` and `renders/check_after.png` show the
differences on the ship. Red is a livery difference, blue a relabel, yellow
the underside decision and green the mirror. `renders/check_before.txt` and
`renders/check_after.txt` list every chart above 3%, with its place on the
ship.

### Symmetry

After the copy, the mirrored zones have the same label on both sides
everywhere they can be compared. The other zones have the same label on 98%
to 99.8% of the compared texels. The central hull top can be compared on
only 53% of its texels, because the forward hull plate exists only on
starboard.

### Orientation and descriptions

`zones.json` holds, for each zone, a plain description for a prompt: what
part of the ship it is, its size in metres, what is on it, how the player
sees it, and which zones it joins. It also gives the zone's labels in m²,
the edges it shares with each neighbouring zone, and its orientation.

The packer turned charts freely, so no zone has one orientation. For each of
the 500 charts, `zones.json` gives its rectangle at 8192, its area, the side
it faces, and the ship direction that the top and the right of the texture
point to. For example, the nose's underside (chart 5) has the top of the
texture toward the nose and the right toward port. A tile prompt should use
the chart list of the charts in its crop.

### The check on the ship

`per_eh1_labels.tga` is the label colours at 8192, in the format and row
order of the slice's `per_eh1.tga`, with the padding between charts filled
by the nearest chart texel. It is in a new clone of the game copy,
`tsl-unwrap-labels`, and `hawk-compare.sh` renders it as the variant
`unwrap-labels`. The views are in `hawk-labels-views.txt`: the eleven views
of `hawk-unwrap-views.txt` (which include those of `hawk-views.txt` and
`hawk-islands-views.txt`), three low views from under the hull and one of
the cockpit's port side. `unwrap-orig` was rendered with the same fifteen
views. `renders/compare_1.jpg` and `renders/compare_2.jpg` show every view
with the original paint on the left and the labels on the right.

### Files

- `labels_8192.png`: the label map, indexed, 8192×8192, in image orientation
  (row 0 is V = 1). The game's TGA stores the V = 0 row first, so TGA row r
  is PNG row 8191 − r.
- `legend.json`, `zones.json`, `labels_2048_legend.png`, `per_eh1_labels.tga`.
- `renders/`: the side-by-side pictures, `ortho_labels.png` and
  `ortho_original_paint.png` (the ship from six sides, drawn by
  `scripts/lib.py`, the undersides included), and the check results.
- `scripts/`: `shared.py`, `labels.py`, `zone_facts.py`, `finalize.py` in that
  order, then `check_paint.py` and `check_report.py`. `lib.py`, `texinfo.py`
  and `symmetry.py` are shared code, and `chart_pair.py` draws charts with
  their original paint next to their labels. They run with `uv run --with
  numpy --with scipy --with pillow --with matplotlib --with
  opencv-python-headless python scripts/<name>.py`.

### Open points

- How to show the pentagon on each mandible's top. It is orange plate for
  now.
- Markings, to be decided with David.
- The white undersides with an orange keel and orange mandible edges are a
  decision, not the original paint.

On 2026-12-09, after the first nose anchor (step 3), David judged all three
versions to match the style and preferred "weathered", partly for its detail
and partly because the 2004 original itself reads weathered. He loves the
panelling, the hatches and the access plates. What is missing is character:
the greebles of the 2004 original. He expects the metal, bump and parallax
maps of step 6 to add a lot on top.

On 2026-12-09 David accepted the label map as it stands, with these three
points left open, to start step 3. They are to be fixed later if the repaint
shows a need.

## Step 3 result

The nose zone (`[0, 4304, 1648, 8144]` at 8192, `1648×3840` texels, 23 charts,
229.2 m² on the ship) is repainted as the style anchor in three 1:1-edited
variants (`clean`, `base`, and `weathered`), and rendered headless on the ship
alongside the 2004 paint on the other twelve zones. Everything is in
`~/perso/kjk-support/nar-shaddaa-slice/work/hawk-anchor/`.

### How it is made

1. **Palette and 3D-projected layout guide (`scripts/build_guides.py`).**
   Measuring `per_eh1_orig.tga` across `nose`, `cockpit` and `central hull top`
   showed that the 2004 Ebon Hawk's unlit albedo livery is a dusty
   terracotta-orange (median sRGB `(142, 91, 67)` on `nose`, `(145, 96, 71)` on
   `cockpit`) and a warm weathered off-white durasteel (median `(181, 182, 174)`
   on `nose`, `(183, 184, 174)` on `cockpit`, `(185, 187, 181)` on
   `central hull top`), whereas `legend.json`'s diagnostic colours are neon
   orange `(222, 108, 40)` and electric blue `(60, 120, 255)` for vents.
   `debug/nose_guide_8192.png` fills every used texel strictly from
   `labels_8192.png` with the calibrated `per_eh1_orig` material colours and
   projects calm structural seam guides directly from each texel's 3D ship
   coordinates `(F, L, Z)`:
   - five transverse hull station seams (`F = 3.65, 6.55, 9.37, 12.35, 15.05 m`,
     giving ~2.8–3.0 m bays, with `F = 9.37 m` placed on the coplanar
     `Chart #0 ↔ Chart #6` top join where the 2004 paint already has a joint);
   - two calm longitudinal side-strake seams (`|L| = 0.92 m`) on horizontal
     top and underside plates, and one longitudinal stringer seam on each
     vertical beam side (`Z = 15.32 m` upper, `Z = 12.26 m` lower);
   - longitudinal pipe/conduit tracks along `F` inside the dark trenches, and
     recessed dark intake louvers aligned to `(F, L)` inside the three vent
     boxes;
   - flat neutral slate padding `(52, 54, 58)` outside `used_nose` so chart
     outlines stay unmistakable without black-border bleed.
   Because the guides are evaluated in 3D `(F, L, Z)`, every panel line
   automatically runs along each chart's ship directions from `zones.json`
   (including `Chart #6`, `Chart #11`, `Chart #18` and `Chart #16`, which are
   turned 90° from the vertical charts) and wraps continuously across the 45°
   bevel strips.
2. **Level 1: whole-zone style and wear pass (`1024×1024`).**
   `image-generator` (`gemini-3.1-flash-image`) outputs `1024×1024` squares on
   1:1 inputs. To paint all 23 charts of the `1648×3840` zone in a single call
   with isotropic pixels, `debug/level1_guide_1024.png` packs the upper half
   (`y = 0..1988`) on the left (`494×596`) and the lower half (`y = 1852..3840`,
   `136 px` overlap at 8192) on the right (`494×596`).
   - `raw/level1_clean_raw.jpg` repaints `level1_guide_1024.png` (`0.037 px`
     max registration drift).
   - `raw/level1_base_raw.jpg` is a strict 1:1 edit of `level1_clean_raw.jpg`
     adding moderate KOTOR Corellian freighter edge paint chipping, seam grime
     and four calm flush access hatches (`0.035 px` drift).
   - `raw/level1_weathered_raw.jpg` is a strict 1:1 edit of
     `level1_base_raw.jpg` adding heavier chipped terracotta paint down to dull
     grey durasteel on bevels, warm olive-ochre dirt patches, lengthwise vent
     and trench soot streaks, and bolted service hatches on the white side walls
     (`0.045 px` drift).
3. **Level 2: native 8192-scale crops (`2×4` grid of `1024×1024`).**
   `scripts/anchor_pipeline.py` aligns the two Level-1 panels by phase
   correlation, fits per-channel gain and offset on the `136 px` vertical
   overlap, upsamples to `1648×3840`, strips the outer `4.5 px` chart rim and
   sharpens label boundaries back to 1-texel steps, then extracts eight
   overlapping native `1024×1024` crops (`X = [0, 624]`, `400 px` horizontal
   overlap; `Y = [0, 938, 1877, 2816]`, `85–86 px` vertical overlap).
   `scripts/make_crop_prompts.py` builds a word-for-word prompt for each crop
   from `zones.json`, listing every chart in that crop, the ship face it lies
   on, its materials, and which ship directions point up and right in the image.
   Calls were run three at a time (27 calls total across Level 1 and Level 2)
   with zero rate-limit errors.
4. **Paste-back, 3D internal seam weld, masking and dilation.**
   Each generated `1024×1024` crop is registered to its input reference by FFT
   phase correlation on locally normalized Sobel edge gradients (`0.026` to
   `0.146 px` drift across all 24 crops), chroma-deblocked in OKLab
   (`sigma = 0.9 px` on `a, b`), stripped of any `2.5 px` outer rim bleed by
   Euclidean interior extrapolation, fitted for per-channel gain and offset on
   its overlap collar + Level-1 macro anchor, and blended with a
   variance-preserving 2D smoothstep partition of unity. Next, 6,108 3D shared
   edge sample pairs across all internal chart-to-chart joins inside `nose`
   (where both sides share the same plate label) are low-frequency welded in
   OKLab over a `22 px` (`~18 cm`) collar so coplanar and bevelled chart joins
   have zero value step. Finally, all pixels outside `used_nose` are zeroed
   (`variants/nose_<variant>_masked.png`) and empty padding is filled by exact
   Euclidean nearest-texel dilation (`variants/nose_<variant>.png`).

### The variants

- **`anchor-clean` (`variants/nose_clean.png`)**: big calm terracotta and
  off-white durasteel plates, crisp recessed seams, small corner rivets, very
  light lengthwise seam grime, slatted dark-metal vents, and bundled steel
  pipes and clamps in the dark trenches.
- **`anchor-base` (`variants/nose_base.png`)**: 1:1 edit adding moderate worn
  KOTOR freighter character — chipped terracotta paint revealing grey durasteel
  along seams and outer bevels, subtle warm grime along joints, and four flush
  latched access plates on the broad bays.
- **`anchor-weathered` (`variants/nose_weathered.png`)**: 1:1 edit adding
  heavier Outer-Rim smuggler wear that reads strongly at 15–40 m on the pad —
  bolder bare-metal bevel chipping, warm olive-ochre dirt patches on the orange
  plates (echoing the 2004 paint), lengthwise vent/seam soot streaks, and
  bolted rectangular service plates with dark latch slots on the white side
  walls.

### Prompts

All 27 prompts sent to `image-generator` are stored word for word in
`work/hawk-anchor/prompts/`.

**Level 1 base (`prompts/level1_base.txt`):**

```text
Edit the reference UV texture sheet at `~/perso/kjk-support/nar-shaddaa-slice/work/hawk-anchor/debug/level1_guide_1024.png` to repaint a crisp, high-craft 1024x1024 flat diffuse albedo spacecraft hull texture onto this exact 1:1 UV layout for the Ebon Hawk's 15.8 m nose spine (a worn Corellian freighter from Star Wars: Knights of the Old Republic).

Strict layout & geometry rules:
- Keep every single UV island/chart silhouette, every terracotta-orange vs warm off-white livery boundary, every dark recessed trench region, every slatted vent box, and the main panel seam lines in their EXACT 1:1 pixel positions.
- Keep the flat uniform dark grey padding outside the UV charts completely clean and empty; paint NOTHING outside the chart outlines.

Art direction & material rules:
- Pure unlit diffuse ALBEDO texture (lit by the game engine): NO directional sunlight, NO cast shadows, NO glossy specular highlights; only subtle contact ambient occlusion inside recessed panel grooves, vents, and deep mechanical trenches.
- Terracotta-orange painted hull plates: keep the exact dusty burnt terracotta-orange hue and mid-value of the reference. Keep the big plates calm and broad with crisp panel seams, a few subtle flush access plates with small corner latches, realistic chipped paint revealing dull grey durasteel primer strictly along panel seams and chart edges, and subtle warm grime along the joints. Nothing busy on the big plates.
- Warm off-white / light-grey durasteel plates: keep the exact weathered warm off-white durasteel value of the reference. Big calm hull plates with sharp panel seams, subtle fastener rivets at seam corners, and light oil/soot streaking following the existing lengthwise seam directions.
- Dark recessed trenches: pack real mechanical freighter greebles strictly inside the dark trench shapes along their existing lengthwise pipe tracks — steel pipes, bundled conduits, hose clamps, and recessed valve housings that clearly read as real machinery, never random noise.
- Vents (the three slatted dark boxes set into the orange plates): paint crisp recessed dark-metal intake louvers/slats inside a bolted metal collar in their exact positions.
- Strictly NO text, NO stencils, NO logos, NO glowing lights, and NO busy invented sub-grids on the big calm plates. Return the saved file path.
```

**Level 1 worn base edit (`prompts/level1_worn_base.txt`):**

```text
Edit the exact reference UV texture sheet at `~/perso/kjk-support/nar-shaddaa-slice/work/hawk-anchor/raw/level1_clean_raw.jpg` — produce the EXACT same 1024x1024 image onto this exact 1:1 layout with ONLY the surface wear, chipped paint, seam grime, and a few flush maintenance access hatches added to give it the authentic worn Star Wars: Knights of the Old Republic Ebon Hawk Corellian freighter feel.

Strict 1:1 edit rules:
- Keep every single UV chart outline, every orange/white livery boundary, every existing main panel seam line, every slatted vent box, every pipe/conduit trench, and the clean flat dark-grey padding outside the charts in their EXACT same pixel positions. Paint NOTHING into the grey padding.
- Keep it a pure unlit diffuse ALBEDO texture (NO directional sunlight, NO cast shadows, NO glossy specular glints).
- On the terracotta-orange and warm off-white hull plates: keep the big plates calm and readable, adding realistic worn Corellian freighter weathering strictly following the panel seams and chart bevel edges — small patches of chipped terracotta-orange paint revealing dull grey durasteel metal along seams and leading/bevel edges, subtle warm ochre/dusty oil grime and faint soot streaks trailing lengthwise along the panel joints, and 3 or 4 clean flush rectangular maintenance access plates with small corner latches integrated calmly into the large orange and white bays (never busy micro-grids).
- Keep the median terracotta-orange and warm off-white palette faithful to the input image (only darker/dirtier right along seams, crevices, and subtle ochre dirt patches).
- No text, no stencils, no logos, no random speckle noise. Return the saved file path.
```

**Level 1 weathered edit (`prompts/level1_weathered.txt`):**

```text
Edit the exact reference UV texture sheet at `~/perso/kjk-support/nar-shaddaa-slice/work/hawk-anchor/raw/level1_base_raw.jpg` — produce the EXACT same 1024x1024 image onto this exact 1:1 layout with ONLY heavier KOTOR Outer-Rim smuggler weathering, bolder chipped paint, warm olive-ochre dirt patches, vent/trench soot streaks, and a few secondary bolted service plates added on the white side hull panels.

Strict 1:1 edit rules:
- Keep every single UV chart outline, every orange/white livery boundary, every existing panel seam, every existing flush hatch, every slatted vent box, every pipe/conduit trench, and the clean flat dark-grey padding outside the charts in their EXACT same pixel positions. Paint NOTHING into the grey padding.
- Keep it a pure unlit diffuse ALBEDO texture (NO directional sunlight, NO cast shadows, NO bright specular highlights).
- Increase the wear level clearly so it reads from 15 to 40 metres away on a landing pad, matching the gritty 2004 KOTOR Ebon Hawk feel:
  - Bolder chipped terracotta-orange paint revealing bare grey durasteel metal along leading edges, chart bevel strips, and panel seam corners.
  - Noticeable warm olive-ochre dirt and oil stains across parts of the terracotta-orange plates and darker soot/hydraulic grime streaks trailing lengthwise from the slatted vents, trench lips, and transverse panel joints.
  - Add 2 or 3 clean bolted rectangular service/inspection plates with dark latch slots on the large white vertical side hull plates (left half of the sheet), keeping the big plates readable and structured, never noisy.
- Strictly NO text, NO stencils, NO logos, NO glowing lights, and NO random speckle noise. Return the saved file path.
```

**Level 2 native `1024×1024` crop prompt example (`prompts/level2_base_r0_c0.txt`; all 24 crop prompts follow this template with per-crop chart lists from `zones.json`):**

```text
Edit the exact 1024x1024 reference UV crop at `~/perso/kjk-support/nar-shaddaa-slice/work/hawk-anchor/debug/crops_base_in/crop_r0_c0.png` — repaint onto this EXACT 1:1 pixel layout at native 8192 hull scale (1 pixel = 8.1 mm on the Ebon Hawk's nose spine).

Strict 1:1 pixel-lock rules:
- Keep every UV chart outline, every terracotta-orange vs warm off-white livery boundary, every existing panel seam, every dark trench boundary, and every vent box in the EXACT same pixel positions.
- Keep the flat uniform dark-grey padding outside the UV charts completely clean and empty; paint NOTHING into the padding.
- Keep the exact same overall colour palette and brightness as the reference crop so this crop blends seamlessly with neighbouring crops.
- Pure unlit diffuse ALBEDO texture (lit by the game): NO directional sunlight, NO drop shadows, NO bright specular highlights.

Charts in this crop and their ship directions (panel lines, brush grain, and grime streaks MUST follow these axes):
- Chart #3 (middle-left of crop, faces toward starboard on ship): terracotta-orange painted hull plate, warm off-white durasteel plate, recessed dark mechanical greeble trench; in this chart, IMAGE UP points 'toward the nose' and IMAGE RIGHT points 'down'.
- Chart #5 (middle-right of crop, faces down on ship): terracotta-orange painted hull plate; in this chart, IMAGE UP points 'toward the nose' and IMAGE RIGHT points 'toward port'.
- Chart #2 (middle-center of crop, faces toward port on ship): warm off-white durasteel plate, recessed dark mechanical greeble trench; in this chart, IMAGE UP points 'toward the rear' and IMAGE RIGHT points 'down'.
- Chart #17 (upper-right of crop, faces down on ship): warm off-white durasteel plate, recessed dark mechanical greeble trench; in this chart, IMAGE UP points 'toward the nose' and IMAGE RIGHT points 'toward port'.
- Chart #7 (lower-left of crop, faces toward port on ship): warm off-white durasteel plate; in this chart, IMAGE UP points 'toward the rear' and IMAGE RIGHT points 'down'.
- Chart #20 (lower-right of crop, faces toward starboard, tilted up on ship): terracotta-orange painted hull plate; in this chart, IMAGE UP points 'toward the nose' and IMAGE RIGHT points 'down, tilted toward starboard'.
- Chart #21 (upper-center of crop, faces up, tilted toward port on ship): terracotta-orange painted hull plate, warm off-white durasteel plate; in this chart, IMAGE UP points 'toward the rear' and IMAGE RIGHT points 'toward port, tilted down'.

Detail instructions:
- Restore razor-sharp native 8192-scale (8 mm per pixel) KOTOR Corellian freighter hull detail onto this exact 1:1 crop: crisp recessed panel seam grooves, subtle flush fastener rivets and small corner latches on access plates, realistic fine chipped terracotta-orange paint revealing dull grey durasteel metal right along panel seams and outer bevel edges, subtle oil/soot grime streaking strictly along each chart's forward-to-rear ship direction listed below, sharp recessed dark-metal vent louvers where vents appear, and crisp steel pipes, ribbed conduits, and clamps inside any dark trenches. Keep the big plates calm and broad — do NOT add busy extra sub-grids or invented noise.
- Strictly NO text, NO numbers, NO logos, NO glowing lights, and NO random speckle noise. Return the saved file path.
```

### What failed or needed care

- **Label diagnostic colours vs 2004 albedo palette.** Passing `legend.json`'s
  neon orange `(222, 108, 40)` and electric-blue vents `(60, 120, 255)` raw
  would have clashed with `per_eh1_orig`'s dusty terracotta `(142, 91, 67)` at
  the `cockpit` and `central hull` joins. Replacing the guide's fill colours
  with `per_eh1_orig`'s measured medians while keeping `labels_8192.png`'s exact
  pixel masks made the repainted nose match its 2004 neighbours cleanly.
- **First Level-1 pass wear strength.** The first Level-1 output
  (`level1_clean_raw.jpg`) locked onto the layout (`0.037 px` drift) with calm
  panels and clean trench pipes, but its wear was lighter than the 2004 Hawk
  from 25–40 m away. Rather than discarding it, we kept it as the `clean`
  variant and derived `base` and `weathered` as sequential 1:1 edits of it.
- **Minor edge grain on one overlap corner.** In `base` crop `r2_c1`, a tiny
  corner wedge of `Chart #2` at the top-left border of the crop showed faint
  horizontal brush grain; because that corner sits inside the `400 px × 86 px`
  feather margin where `r1_c0` and `r2_c0` have full weight `1.0`, it did not
  affect the composite.
- **Open choices for David.** Which wear and panel-density level (`clean`,
  `base`, or `weathered`) should anchor the remaining twelve zones, and whether
  the ~3.0 m 3D transverse hull station spacing should continue across
  `cockpit` and the mandibles.

### The check on the ship

Each dilated nose PNG was pasted into an 8192 bilinear enlargement of
`hawk-unwrap/textures/per_eh1_orig.tga`, written as a 32-bit bottom-up TGA
(`268,435,474` bytes, 18-byte header, V = 0 row first), placed into APFS clones
`tsl-anchor-clean`, `tsl-anchor-base`, and `tsl-anchor-weathered` (replacing
only `override/per_eh1.tga`), and rendered headless via `hawk-compare.sh`
(`anchor-*` case added) across all 15 views of
`work/hawk-labels/hawk-labels-views.txt` (which includes all views of
`hawk-views.txt` and `work/hawk-unwrap/hawk-unwrap-views.txt`, plus
`cockpit-port` and three underside views).

Across all views (`5 m` close-ups in `cockpit-port`, `15–40 m` pad views in
`hawk`, `hawk-high`, `hawk-left`, `hawk-right`, and overhead `isl-front-high`
and `isl-top`), the diagonal orange livery bands and white U-collar align
cleanly with `cockpit` and `central hull top`, the coplanar `Chart #0 ↔ Chart #6`
top join and all 45° bevel joins show no UV seams, and the calm plates and
recessed pipe trenches read clearly from the landing pad.

### Round 2: bringing back the 2004 plate greebles on `nose_weathered`

David chose `weathered` as the new base — keeping its panelling, hatches,
access plates and weathering as they are — and asked to bring back the 2004
original's painted plate greeble language (inset rectangles, small machinery
shapes, surface conduits, darker sub-panels and non-text geometric technical
markings) at native scale, crop by crop, in two strengths:

- **`anchor-greeble-light` (`variants/nose_greeble-light.png`)**: plate
  greebles clustered along panel seams, edges and trench margins across roughly
  a third of the plate area (`22.4%` active modified plate pixels, ~33% of plate
  footprint including sub-panel interiors), leaving the centres of the big
  plates open.
- **`anchor-greeble-dense` (`variants/nose_greeble-dense.png`)**: denser
  Corellian plate greebling closer to the 2004 original's busyness (`55.2%`
  active modified plate pixels, ~65–70% of plate footprint) — symmetric stepped
  spine recesses, ladder-rung recessed channels on the lower beams, parallel
  surface conduits and stepped side-wall equipment bays.

**Method (`scripts/greeble_round_pipeline.py`).** Each call is a strict 1:1
native `1024×1024` edit of `nose_weathered` (`Image 1`), with the matching
`1024×1024` crop of `per_eh1_orig.tga` on the new layout (`Image 2`) attached
as a motif and density reference (`ImagePaths = [weathered_crop, orig_crop]`).
To prevent overlap ghosting when new greebles are invented at native scale
without a separate Level-1 pass:

1. **Exact horizontal column ownership.** Every one of the 23 nose charts fits
   whole inside either `c = 0` (`x = 0..1024`, 13 charts) or `c = 1`
   (`x = 624..1648`, 10 charts). Each chart takes its pixels exclusively from
   its owning column, so no chart is blended horizontally.
2. **Two-pass alternating vertical rows.** Pass A runs the non-overlapping even
   rows (`r = 0` and `r = 2`) first and pastes them onto `nose_weathered`.
   Pass B then extracts the odd rows (`r = 1` and `r = 3`) with their top and
   bottom `86 px` overlap bands already carrying Pass A's finished greebles, and
   the Pass-B prompt locks those `86 px` border bands so vertical feathering
   joins identical shapes (`0.004–0.038 px` registration drift across all 16
   crops).
3. **Unchanged-base colour lock and durasteel chroma guardrail.** Per-channel
   gain and offset is fitted only on unchanged base-paint pixels
   (`|edit - weathered| < 0.065`) plus the pre-seeded overlap collars, so newly
   added dark recessed sub-panels never pull up the brightness of surrounding
   paint; OKLab `(a, b)` on white durasteel (`label == 2`) is bounded within
   `±0.007` of `nose_weathered` so blue-grey 2004 shared-UV artifacts in
   `Image 2` never tint the white plates.

**Round 2 prompt example (`prompts/round2_greeble-dense_r1_c0.txt`; all 16
Round-2 prompts are stored word for word in `prompts/round2_*.txt`):**

```text
Edit Image 1 (`~/perso/kjk-support/nar-shaddaa-slice/work/hawk-anchor/debug/crops_greeble-dense_in/crop_r1_c0.png`) onto its EXACT 1:1 1024x1024 pixel layout, using Image 2 (`~/perso/kjk-support/nar-shaddaa-slice/work/hawk-anchor/debug/crops_orig_2004_in/orig_r1_c0.png`, the 2004 original Ebon Hawk texture crop of this exact same UV area) as a reference guide for mechanical plate greeble motifs and character.
Pass BOTH `~/perso/kjk-support/nar-shaddaa-slice/work/hawk-anchor/debug/crops_greeble-dense_in/crop_r1_c0.png` (first, the exact base image to edit 1:1) and `~/perso/kjk-support/nar-shaddaa-slice/work/hawk-anchor/debug/crops_orig_2004_in/orig_r1_c0.png` (second, the 2004 motif reference) to the image generator.

Strict 1:1 preservation rules on Image 1:
- Image 1 is the approved `nose_weathered` texture crop at native 8192 scale (1 px = 8.1 mm). Produce the EXACT same image with ONLY crisp mechanical plate greebles added onto the orange and off-white hull plates.
- Keep EVERY UV chart silhouette, every terracotta-orange vs warm off-white livery boundary, every main panel seam, every dark pipe trench, and the clean flat dark-grey padding `(52, 54, 58)` outside the charts 100% locked in their EXACT pixel positions. Paint NOTHING outside the chart outlines.
- NEVER cover, move, or erase Image 1's existing bolted rectangular service plates, flush rounded-corner access hatches, latches, or slatted intake vents — keep every one of them completely intact and clear, placing the new greebles on the surrounding plate areas.
- Keep the weathering at Image 1's exact `weathered` level (chipped paint along edges, warm olive-ochre dirt, and lengthwise soot/oil streaks), integrating the new mechanical greebles naturally with subtle seam grime and occasional fine edge wear.
- Pure unlit diffuse ALBEDO texture (lit by the game): NO directional 3D sunlight, NO cast drop shadows, NO bright specular glints; only crisp recessed/raised seam grooves and subtle contact ambient occlusion.
- SEAMLESS VERTICAL CONTINUITY: The top ~86 px band and bottom ~86 px band of Image 1 ALREADY contain the newly painted greebles from the adjacent upper and lower crops. Keep all existing details in those top ~86 px and bottom ~86 px border bands intact in their exact pixel positions, and continue the exact same greeble motifs, scale, and density smoothly across the interior of the crop so there is zero seam.

Greeble density & motif target (greeble-dense):
- DENSE KOTOR PLATE GREEBLING (closer to Image 2's 2004 original busyness, covering ~60–70% of the hull plate area with structured mechanical sub-detail): Using Image 2 (the 2004 original texture crop) as your guide to what kind of mechanical motifs belong in each area and their density, redraw rich, crisp Corellian freighter plate greebles across Image 1's orange and off-white bays — stepped inset darker-shaded sub-panels and recessed equipment bays (like the 2004 original's stepped spine recesses and side-wall machinery panels), parallel narrow recessed surface conduits and piping tracks, small dark recessed machinery slots and sensor/coupling pockets, raised bolted cover plates, and crisp non-text geometric technical/stencil markings (alignment bars, tie-down ticks, small graphic technical blocks, NO readable words). Do NOT trace Image 2's blurry pixels literally; reinterpret its motifs cleanly and sharply in Image 1's 8192 style and weathered patina so every single shape reads as real recessed or raised spacecraft hardware, never random noise.
- All added sub-panels, conduits, pockets, and technical trim MUST align strictly with Image 1's panel seams and each chart's ship directions listed below:
- Chart #2 [PRIMARY, middle-center, faces toward port]: terracotta-orange plate, warm off-white durasteel plate, dark pipe trench; IMAGE UP = 'toward the rear', IMAGE RIGHT = 'down'.
- Chart #5 [context, middle-right, faces down]: terracotta-orange plate, slatted vent; IMAGE UP = 'toward the nose', IMAGE RIGHT = 'toward port'.
- Chart #3 [PRIMARY, middle-left, faces toward starboard]: warm off-white durasteel plate, dark pipe trench; IMAGE UP = 'toward the nose', IMAGE RIGHT = 'down'.
- Chart #7 [PRIMARY, middle-left, faces toward port]: warm off-white durasteel plate; IMAGE UP = 'toward the rear', IMAGE RIGHT = 'down'.
- Chart #15 [PRIMARY, lower-right, faces toward starboard]: terracotta-orange plate, warm off-white durasteel plate; IMAGE UP = 'toward the nose', IMAGE RIGHT = 'down'.
- Chart #22 [PRIMARY, lower-left, faces toward the rear, tilted down]: terracotta-orange plate; IMAGE UP = 'toward port', IMAGE RIGHT = 'up, tilted toward the rear'.

Return the saved file path.
```

*(For `greeble-light`, the `Greeble density & motif target` paragraph asks for
`~30–35%` coverage clustered near panel seams, livery edges, bevel margins and
trench borders; see `prompts/round2_greeble-light_r0_c0.txt`.)*

### Recording structure while painting (`stages/` and `masks/`)

Because height, normal, roughness and metal maps must come from structure rather
than from colours, `scripts/build_stages_and_masks.py` saves every aligned
full-size stage (`00_guide` through `04b_greeble-dense`, `0.002–0.022 px` global
drift) and every aligned `1024×1024` crop in `work/hawk-anchor/stages/`, and
writes consecutive OKLab difference masks in `work/hawk-anchor/masks/`
(`masks_diagnostic_overview.jpg`).

- **Splitting mixed edits after the fact (`clean → base → weathered`) vs
  single-kind edits (`weathered → greeble-*`).** For the mixed Round-1 edits,
  topological hole-filling on sharp dark high-pass lines recovered all eight
  real hatches (the four rounded-corner hatches of `base` and the four bolted
  side service plates of `weathered`), OKLab orange-chroma loss near seams and
  chart edges isolated the bare-metal paint chips (`3.8%` of plate texels), and
  low-frequency OKLab residual isolated the grime and ochre/rust blotches
  (`17.8%`). However, post-hoc splitting produced four false-positive "hatch"
  rectangles where a dark grime streak closed a loop against an existing bay
  seam (`Chart #0` rear bay, top of `Charts #9` and `#10`, and a small wedge
  beside a `Chart #2` hatch), and required threshold arbitration where grime
  overlapped a chip edge. By contrast, the Round-2 greeble stages changed only
  greebles, so `04a_greeble-light_vs_weathered_greebles.png` and
  `04b_greeble-dense_vs_weathered_greebles.png` came out clean in a single
  thresholded subtraction, with exact zero-delta cutouts over every hatch and
  vent.
  - **Layer-order rule (from `nose_greeble-dense-v2`).** In the first
    `greeble-dense` composite, added greeble shapes crossed over panel seams on
    `Charts #2/#5` and `Chart #0`, breaking the seam lines. `scripts/build_dense_v2_layer_order.py`
    fixes this by compositing (with no new generation), laying the exact panel
    seams and corner rivets from `01_clean` and the hatch and access-plate
    outlines/latches from `02_base` and `03_weathered` back over `greeble-dense`
    with zero-halo multiplicative shoulder matching (`variants/nose_greeble-dense-v2.png`,
    rendered as `anchor-greeble-dense-v2`, native seam crops in
    `comparisons/dense_v1_vs_v2_seam_crops.jpg`). **Rule for all zones:** the
    layer order from top to bottom is **(1) panel seams and rivets, (2) hatch
    and access-plate outlines, (3) greebles, (4) plate paint**; and every
    greeble edit prompt for the remaining zones must explicitly state that
    greeble shapes stop at panel seams and never cross them, complemented by
    compositing the seam and hatch-outline masks back on top afterwards.
- **Proposed single-kind edit order for the remaining twelve zones.** Paint each
  zone in five consecutive 1:1 stages, one structural kind per edit, saving the
  stage and its difference mask at every step:
  1. **Panels and seams** (calm bays, recessed panel grooves, corner rivets and
     trench pipes on clean livery plates -> seam depth ~1 cm, trench depth
     5–8 cm);
  2. **Hatches, access plates and vents** (outlined service doors, latches and
     intake louvers -> plate step ~1–2 cm, vent recess 5–8 cm);
  3. **Greebles** (stepped inset sub-panels, surface conduits, recessed
     machinery pockets and technical trim, guided by the 2004 crop -> sub-panel
     and conduit relief ~0.5–2 cm);
  4. **Chipped paint** (bare grey durasteel flakes along seams and bevels ->
     high metalness, altered roughness, shallow ~0.3 mm paint-coat step);
  5. **Grime, streaks and rust** (soot/oil streaks and warm olive-ochre dirt ->
     albedo and higher roughness only, zero height or normal bump).

### Files

All in `~/perso/kjk-support/nar-shaddaa-slice/work/hawk-anchor/`:

- `variants/nose_{clean,base,weathered,greeble-light,greeble-dense,greeble-dense-v2}.png`
  (`1648×3840`, image orientation, padding dilated) and `*_masked.png` (zeroed
  outside chart shapes).
- `variants/per_eh1_anchor_{clean,base,weathered,greeble-light,greeble-dense,greeble-dense-v2}.tga`
  (full 8192 TGAs, in `tsl-anchor-<name>/override/per_eh1.tga`) and
  `variants/report_*.json`.
- `stages/`: `00_guide_panels_seams_8192.png`, `01_clean_8192.png`,
  `02_base_8192.png`, `03_weathered_8192.png`, `04a_greeble-light_8192.png`,
  `04b_greeble-dense_8192.png`, `04c_greeble-dense-v2_8192.png`, and
  `stages/crops_<stage>/crop_r*_c*_aligned.png`.
- `masks/`: `00_label_{dark_trenches,vents}.png`,
  `01_clean_panel_seams_and_rivets.png`, `02_base_vs_clean_all_added.png`,
  `02_base_split_{hatches,chips,grime_rust}.png`,
  `03_weathered_vs_base_all_added.png`,
  `03_weathered_split_{hatches,chips,grime_rust}.png`,
  `03_cumulative_split_{hatches,chips,grime_rust}.png`,
  `04a_greeble-light_{vs_weathered_greebles,relief_hint}.png`,
  `04b_greeble-dense_{vs_weathered_greebles,relief_hint}.png`,
  `04c_greeble-dense-v2_pure_greebles.png`,
  `05a_exact_{seams_and_rivets,seams_only,rivets_only}.png`,
  `05b_exact_hatch_outlines_and_latches.png`,
  `05c_exact_hatch_full_plates.png`,
  `mask_stats.json`, and `masks_diagnostic_overview.jpg`.
- `prompts/`: `level1_*.txt` (3), `level2_*.txt` (24), and
  `round2_greeble-{light,dense}_r{0..3}_c{0..1}.txt` (16).
- `raw/`: `level1_*_raw.jpg` and
  `raw/{clean,base,weathered,greeble-light,greeble-dense}/crop_r*_c*_raw.jpg`.
- `renders/anchor-{clean,base,weathered,greeble-light,greeble-dense,greeble-dense-v2}/`
  (also in `~/perso/kjk-support/nar-shaddaa-slice/hawk/anchor-*`): 15 headless
  `1920×1080` renders per variant.
- `comparisons/`:
  - Layer-order fix: `dense_v1_vs_v2_seam_crops.jpg`;
  - Round 2: `round2_texture_nose_overview.jpg`,
    `round2_texture_native_crops_compare.jpg`, `round2_renders_grid.jpg`,
    `texture_orig_vs_greeble-{light,dense}.jpg`, and
    `renders_orig_vs_greeble-{light,dense}.jpg`;
  - Round 1: `texture_nose_overview_all.jpg`,
    `texture_nose_native_crops_compare.jpg`, `renders_all_variants_grid.jpg`,
    `ortho_nose_4sides_compare.jpg`, and `*_orig_vs_{clean,base,weathered}.jpg`.
- `scripts/`: `inspect_nose.py`, `check_neighbours_and_3d.py`,
  `build_guides.py`, `anchor_pipeline.py`, `make_crop_prompts.py`,
  `greeble_round_pipeline.py`, `build_stages_and_masks.py`,
  `build_dense_v2_layer_order.py`, `make_comparisons.py`, `render_ortho_nose.py`.

## Step 3b result

The approved nose anchor (`nose_greeble-dense-v2`) now has all three companion
material maps at full `8192×8192` scale (`per_eh1_h.tga`, `per_eh1_n.tga`, and
`per_eh1_rm.tga`), with the other twelve zones kept neutral, and is rendered
headless in the parallax build (`remaster/parallax`) under Enhanced lighting in
three ways (`anchor-3b-colour`, `anchor-3b-pbr`, and `anchor-3b-parallax`)
across fourteen views including two new close grazing-angle views along the
nose's port and starboard side walls.

### Depth scale and how each map is made (`scripts/build_step3b_maps.py`)

1. **Physical depth scale (`parallax_depth = 0.064` m).**
   In `odyssey.wesl`, `PARALLAX_SURFACE = 128.0 / 255.0` (`128` = `0.00 m` hull
   polygon surface), black (`0`) sits `-parallax_depth` below the hull surface,
   and `PARALLAX_RAISE = 0.25` clamps raised texels above `160` (`128 + 32`).
   We set **`1 grey level = 0.0005 m` (`0.50 mm`, so `20` grey levels = `1.00 cm`)**,
   giving **`parallax_depth = 128 × 0.0005 m = 0.064 m` (`6.4 cm`)** in
   `remaster-unwrap-anchor-3b/looks/301nar.toml`, with a `+1.60 cm` (`grey 160`)
   raised ceiling.
2. **Height map (`maps/per_eh1_h.tga`, `8192×8192`, 8-bit uncompressed greyscale
   TGA type 3, V = 0 row first, `67,108,882` bytes).**
   Built strictly in top-to-bottom structural layer order (with flat `128` on
   all twelve non-nose zones and zero height contribution from grime, rust,
   soot, bare-metal paint chips, or orange/white paint boundaries):
   - **Flat hull plate**: exact `128` (`0.00 cm`).
   - **Greebles** (strictly gated inside `masks/04c_greeble-dense-v2_pure_greebles.png`,
     excluding hatches, vents, trenches, and seams): per-crop baseline-corrected
     Gemini height relief (see reliability audit below), soft-clamped to
     `[-25, +25]` grey levels (`grey 103..153`, **`-1.25 cm` recessed sub-panels
     and slots to `+1.25 cm` raised cover plates and surface conduits**, safely
     below the `160` ceiling).
   - **Hatch and access-plate outlines, bolts and latch slots**: the exact
     closed perimeter ring of `05c_exact_hatch_full_plates.png` carves an
     unbroken **`1.00 cm` deep groove (`grey 108`)** around all eleven flush
     hatches and bolted service plates (with flush door tops at `130` = `+1.0 mm`
     and compact corner bolts / latch handles at `105` = `-1.15 cm`).
   - **Slatted vents (`label == 5`)**: crisp bolted outer collar (`132` = `+2.0 mm`)
     stepping down across a `1.5 px` vertical lip into a **`5.0–5.7 cm` deep**
     vent cavity (`slot floor = grey 14 = -5.70 cm`, angled intake louver slats
     at `grey 46 = -4.10 cm`).
   - **Dark mechanical pipe trenches (`label == 3`)**: crisp `1.4 px` vertical
     hull-lip drop into a **`5.0–5.9 cm` deep** recessed trench box (`trench
     floor = grey 10 = -5.90 cm`, bundled cylindrical steel pipes and clamps
     rising smoothly to `grey 48–64 = -4.0 to -3.2 cm`).
   - **Panel seams and corner rivets (`05a_exact_seams_only.png`,
     `05a_exact_rivets_only.png`) — topmost layer**: carved last with
     `np.minimum(h, seam_profile)` to **`1.00 cm` full depth (`grey 108`)**,
     cutting unbroken right through every raised or recessed greeble (`-0.55 cm`
     countersunk dimples at `grey 117` on corner rivets).
3. **Normal map (`maps/per_eh1_n.tga`, `8192×8192`, 24-bit uncompressed BGR TGA
   type 2, V = 0 row first, `201,326,610` bytes).**
   Derived **exclusively from `per_eh1_h.tga`** on the stored V = 0-first grid
   (`sigma = 0.95 px` Gaussian machined bevel + 3×3 Scharr derivatives,
   `slope_scale = 0.125`, `+R = -dh/du`, `+G = -dh/dv`, `+B = +1`,
   `corr(dh/du, R - 128) = -0.921`, `corr(dh/dv, G - 128) = -0.946`), and
   exact flat `(128, 128, 255)` across all flat plates and all twelve non-nose
   zones.
4. **Roughness, metalness and cavity map (`maps/per_eh1_rm.tga`, `8192×8192`,
   24-bit TGA, V = 0 row first, `201,326,610` bytes; `R` roughness, `G`
   metalness, `B` cavity).**
   Built from `labels_8192.png`, the stage masks, and `per_eh1_h.tga`:
   - **Painted hull plates**: matte spacecraft paint (`median R = 186` (`0.73`),
     `G = 0`, `B = 255`); outside `nose`, all twelve zones are uniform neutral
     matte `(190, 0, 255)`.
   - **Chipped paint (`03_cumulative_split_chips.png`)**: bare durasteel metal
     (`core R = 74` (`0.29`), `G = 236` (`0.93`); `median (85, 217, 252)`
     including feathered edges).
   - **Grime, soot streaks and warm ochre/rust (`03_cumulative_split_grime_rust.png`)**:
     rougher matte (`R` raised up to `238` (`0.93`), `G = 0`).
   - **Trench machinery (`label == 3`), slatted vents (`label == 5`), hatch
     latches/bolts, and dark bare-steel greeble fittings**: smooth bare steel on
     pipe crowns and louver slats (`R = 92–98`, `G = 218–224`), duller/rougher in
     greasy trench floors (`R = 188`, `G = 125`).
   - **Cavity (`B`)**: multi-scale local horizon/depth occlusion computed purely
     from `per_eh1_h.tga` (`255` on open plates, `~150–170` in `1 cm` seams and
     hatch grooves, `~70–120` in deep vents and pipe trenches).

### Reliability of the Gemini per-crop greyscale height-map edit

For each of the eight native `1024×1024` crops of `nose_greeble-dense-v2` (with
empty UV padding pre-filled to `128`), `image-generator` ran one 1:1 edit
(`prompts/step3b_height_r{0..3}_c{0..1}.txt`). Quantitative audit results
(`maps/step3b_audit.json`, visual comparison in Columns 2 vs 3 of
`comparisons/step3b_maps_full_overview.jpg` and
`comparisons/step3b_maps_native_crops.jpg`):

- **What was reliable (relative relief inside the greeble mask).**
  - *1:1 registration and neutrality*: FFT phase-correlation drift was
    `0.013–0.077 px` across all eight crops (`mean |R-G|+|G-B| = 0.34–0.85` grey
    levels).
  - *Repeatability of raised vs recessed polarity*: on the six `86 px` vertical
    overlap bands between independently generated adjacent rows (`r0↔r1`,
    `r1↔r2`, `r2↔r3`), baseline-corrected height deltas on greeble pixels had
    Pearson **`r = 0.738–0.962`** (five of six bands `>= 0.897`) and
    **`96.1%–98.9%` raised-vs-recessed sign agreement**! Stepped inset
    sub-panels and sensor slots consistently came out recessed (`< 128`), while
    bolted cover plates and parallel surface conduits consistently came out
    raised (`> 128`).
  - *Ignoring surface dirt and chips*: after per-chart flat-plate baseline
    subtraction, grime/rust pixels differed from clean flat plate by only
    `-1.8 to +2.2` grey levels (vs `17–30` grey-level std on real greebles).
- **What was NOT reliable raw (why baseline normalization + mask gating is
  mandatory).**
  - *Floating flat-plate DC offset*: even though the `128` background padding
    stayed at `126.9–128.0`, Gemini placed the flat hull plates inside the UV
    islands `9` to `39` grey levels brighter than `128` (`136.5` in `r0_c1` up to
    `166.6` in `r2_c1`), and in two crops (`r1_c0`, `r1_c1`) left a `13–25`
    grey-level step between flat white and flat orange plates. Using the raw
    stitched output directly (`stages/05_gemini_height_raw_stitched_8192.png`)
    would float plates above the `128` surface and create visible DC steps across
    crop rows.
  - *Faint seam-soot halos*: around the heaviest soot-stained transverse seams,
    raw Gemini outputs retained a `3–6` grey-level soft dark halo outside the
    groove.
  - **Conclusion for the remaining zones**: the extra per-crop Gemini height
    edit IS worth keeping for greeble polarity and stepped sub-panel detail,
    **provided** each chart's non-greeble flat-plate baseline is subtracted
    first and the resulting delta is multiplied strictly by the pure greeble
    difference mask (`04c_greeble-dense-v2_pure_greebles.png`), while flat
    plates (`128`), seams, hatches, vents and trenches come deterministically
    from the stage and label masks.

**Step 3b height prompt (`prompts/step3b_height_r0_c0.txt`; all 8 prompts use
this exact text with their crop path):**

```text
Edit `~/perso/kjk-support/nar-shaddaa-slice/work/hawk-anchor/debug/crops_dense_v2_height_in/crop_r0_c0.png` onto its EXACT 1:1 1024x1024 pixel layout: produce the exact same image as a greyscale height map, raised parts light, recessed parts dark, flat plate mid-grey.

Strict 1:1 height-map rules:
- Output a pure neutral greyscale height/elevation map (`R = G = B`) registered 1:1 pixel-for-pixel to the input UV texture crop (NO directional 3D lighting, NO cast shadows, NO specular highlights — brightness encodes ONLY physical surface height).
- Flat hull plate = uniform mid-grey (`128`): BOTH the terracotta-orange painted hull plates AND the warm off-white durasteel hull plates lie at the exact same flat hull surface height (`128`), and the uniform mid-grey (`128`) padding outside the UV charts must stay completely untouched at `128`.
- Grime, rust, soot streaks, warm ochre dirt blotches, chipped paint flakes, and orange-vs-white paint colour boundaries have ZERO height change — ignore surface colour, dirt, and paint wear completely so flat plates render as clean, smooth uniform mid-grey (`128`).
- Raised mechanical greebles = lighter than mid-grey (`138` to `168`): proud bolted cover plates, raised surface conduits and piping tracks, raised collars, and proud mechanical housings stand cleanly above `128` with crisp mechanical edges.
- Recessed mechanical greebles, seams, vents, and trenches = darker than mid-grey:
  - Narrow panel seam grooves and hatch perimeter outlines: crisp narrow dark grooves (`105` to `115`).
  - Stepped inset sub-panels, recessed equipment bays, and recessed machinery/sensor pockets: clean flat-bottomed or stepped recesses below the hull plate (`92` to `118`), with any inner fittings or ribs inside a recess sitting at intermediate grey levels.
  - Slatted intake vents and deep mechanical pipe trenches: deep dark recesses (`20` to `65` on the trench/vent floor, with steel pipes, clamps, and louver slats rising to `75` to `105` inside the recess).

Return the saved file path.
```

### What failed or needed care on the ship

- **Grazing-angle `S`-curve bending on vertical trench clamps (caught on first
  parallax render and fixed).** In the first parallax test (`parallax_depth =
  0.08` m, with a `4.5 px` sloped chamfer at the trench rim and `5.3 cm` height
  swings between horizontal pipes and dark pipe gaps), `nose-graze-port`
  (`10°–26°` grazing angle along the port side wall) showed a slight `S`-curve
  bend on three vertical cross-clamps hanging under the upper white plate lip:
  where a vertical clamp crossed the `4.5 px` ramp and the deep gaps between
  horizontal pipes, parallax shifted those texels ~`20 px` further aft than
  where the clamp crossed a pipe crown. Replacing the wide `4.5 px` ramp with a
  crisp `1.4 px` vertical hull-lip cut into a `5.0–5.9 cm` recessed trench box
  (`parallax_depth = 0.064` m, smooth `1.9 cm` cylindrical pipe relief inside
  the trench) eliminated the clamp bending completely while preserving strong
  3D overhang occlusion under the hull lip (`comparisons/step3b_grazing_closeups_3way.jpg`).
- **Eliminating interior grime dimples inside hatch doors.** Three bolted side
  hatches had small dark soot specks inside their painted doors that passed a
  colour-only high-pass threshold; requiring hatch-interior hardware recesses to
  also be recessed (`delta < -3.5`) in the aligned Gemini height map kept all
  corner bolts and latch handles sharp while keeping the painted door faces
  completely flat.
- **Verification across all 14 views (`anchor-3b-colour` vs `anchor-3b-pbr` vs
  `anchor-3b-parallax`).** Across `hawk-views.txt`, `hawk-unwrap-views.txt`,
  `cockpit-port`, and the two new grazing views (`nose-graze-port` at
  `-124.98 37.24 14.85 -129.8 -2.2 48` and `nose-graze-starboard` at
  `-128.24 24.41 16.55 56.0 -4.5 48`), seams read as crisp continuous grooves,
  stepped spine/wall greebles and conduits read as recessed and raised hardware,
  chipped paint along bevels and hatch edges catches the landing-pad floodlights
  as bare metal while ochre dirt and soot stay matte, the twelve non-nose zones
  show no old-layout normal/shine artifacts, and nothing swims or stretches.

### Files

All in `~/perso/kjk-support/nar-shaddaa-slice/work/hawk-anchor/` (plus slice
clones in `~/perso/kjk-support/nar-shaddaa-slice/`):

- `maps/`: `per_eh1_h.tga` (`8192×8192`, 8-bit greyscale TGA), `per_eh1_n.tga`
  (`8192×8192`, 24-bit TGA), `per_eh1_rm.tga` (`8192×8192`, 24-bit TGA),
  `nose_{height,rm}_{masked,dilated}.png`, `nose_normal_dilated.png`, and
  `step3b_audit.json`.
- `stages/`: `05_gemini_height_raw_stitched_8192.png` and
  `stages/crops_height_gemini/crop_r{0..3}_c{0..1}_aligned.png`.
- `raw/height_dense_v2/crop_r{0..3}_c{0..1}_raw.jpg` and
  `prompts/step3b_height_r{0..3}_c{0..1}.txt` (8 word-for-word prompts).
- Slice clones and view list:
  - `remaster-unwrap-anchor-3b/` (`looks/301nar.toml` with `parallax_depth = 0.064`);
  - `tsl-anchor-3b-colour/` (`per_eh1.tga` only), `tsl-anchor-3b-pbr/`
    (`per_eh1.tga` + `_n` + `_rm`), `tsl-anchor-3b-parallax/` (all four maps);
  - `work/hawk-anchor/hawk-3b-views.txt` (14 views) and `anchor-3b-*` rule in
    `hawk-compare.sh`.
- `renders/anchor-3b-{colour,pbr,parallax}/` (mirrored from
  `hawk/anchor-3b-{colour,pbr,parallax}/`): 14 headless `1920×1080` renders per
  variant in the parallax build under Enhanced lighting.
- `comparisons/`: `step3b_maps_full_overview.jpg`,
  `step3b_maps_native_crops.jpg`, `step3b_grazing_closeups_3way.jpg`, and
  `step3b_renders_3way_grid.jpg`.
- `scripts/`: `prep_step3b_height_crops.py`, `build_step3b_maps.py`,
  `make_step3b_comparisons.py`.

### Step 3c: material, seam-depth, round-pipe and paint-boundary rules

Following David's review of Step 3b, five refinements were applied on the nose
(`scripts/build_step3c_maps.py`), rendered in the parallax build under Enhanced
lighting (`anchor-3c-2cm`, `anchor-3c-3cm`, and promoted winner `anchor-3c`
across all 14 views of `hawk-3b-views.txt`), and recorded as **fixed rules for
all remaining twelve zones**:

1. **Shine contrast (`_rm` rule for all zones).** Terracotta-orange painted
   hull plate (`label == 1`) is **semi-gloss paint** (`R = 84` / roughness
   `0.33`, `G = 0`), clearly shinier than the white durasteel (`label == 2`),
   which is **matte ceramic / bead-blasted metal** (`R = 224` / roughness
   `0.88`, `G = 0`). Chipped paint exposes bare metal (`R = 72`, `G = 236`) and
   stays metallic; grime, soot and rust still push roughness up (`R = 228–244`,
   `G → 0`) on both orange and white.
2. **Greebles (`dense` kept).** `greeble-dense` density and baseline-corrected,
   mask-gated Gemini relief (`grey 103..153`, `-1.25..+1.25 cm`) are kept as
   the standard for all zones.
3. **Bevelled panel seam depth (`3 cm` wins over `2 cm`; rule for all zones).**
   Both `2 cm` (`40` grey levels → `grey 88`, hatch outlines `1.5 cm` → `98`)
   and `3 cm` (`60` grey levels → `grey 68`, hatch outlines `2.2 cm` → `84`)
   were built at `0.50 mm / grey level` (`parallax_depth = 0.064` m) with a
   slightly wider machined bevelled cross-section (`r_core = 1.15 px`, beveled
   shoulders out to `3.85 px` on each side). Comparing both on the ship
   (`comparisons/step3c_3b_vs_3c_changed_points.jpg`), **`3 cm` reads clearly
   better**: at grazing angles (`nose-graze-starboard`, `nose-graze-port`) and
   raking overhead views (`isl-front-high`, `cockpit-port`), `3 cm` seams
   produce an unmistakable parallax shadow-gap recess and bright bevel rim
   without any swimming or stretching. **Rule:** `3 cm` bevelled panel seams
   (`60` grey levels at `0.50 mm / level`) and `2.2 cm` (`44` grey levels) hatch
   outlines on all zones.
4. **Round pipes and rounded/angled grille/vent slats, with no baked colour
   shading (rule for all zones).** In all six dark pipe trenches (`Charts #2,
   #3, #8, #9, #10, #17`, `105,527` pipe px and `24,092` clamp px), pipes are
   built from a direction-following pipe mask with an exact mathematical
   half-round cross-section (`sqrt(1 - u²)` across each pipe's width, rising
   from trench floor `grey 8` / `-6.0 cm` to `grey 44–56` / `-4.2..-3.6 cm`,
   with half-round cross-clamps to `grey 62`) and smooth bare-steel PBR
   (`R = 86, G = 232`). In all three vents (`Charts #0, #5, #6`, `12,020` slat
   px), each louver bar gets a rounded/angled cross-section (`0.72·sqrt(1-u²) +
   0.28·(0.5+0.5u)`, floor `grey 10` to crowns `grey 64`, `R = 90, G = 226`).
   All baked directional shading inside trenches and vents is stripped from the
   diffuse colour (`variants/per_eh1_anchor_greeble-dense-v3.tga`) and replaced
   with flat unlit dark-steel albedo so the normal and PBR maps shade every
   pipe and bar as true 3D cylinders and slats.
5. **Paint boundaries are NOT seams (rule for all zones, plus full nose
   audit).** Orange is paint on the same rectangular hull plate as white; panel
   seams stay strictly rectangular and independent of paint boundaries.
   Auditing all 23 nose charts found **9 charts** where a false dark seam line
   and height groove had been drawn along an orange/white paint split (none of
   which coincided with a true 3D rectangular seam, except where perpendicular
   rectangular seams cross them):
   - Forward diagonal side-wall paint splits: **`Chart #2`** (upper port wall),
     **`Chart #3`** (upper starboard wall), **`Chart #7`** (lower port wall),
     **`Chart #15`** (lower starboard wall), and **`Chart #21`** (port upper
     45° bevel forward edge).
   - Longitudinal orange-stripe paint borders on narrow bevel/trim strips:
     **`Chart #1`**, **`Chart #11`**, **`Chart #13`**, and **`Chart #19`**.
   All `17,934` false paint-boundary seam pixels were stripped from the seam
   and height masks (`masks/05d_exact_rect_seams_no_paint_splits.png`), and the
   dark painted border lines were cleaned from `dense-v3` colour while keeping
   every crossing perpendicular rectangular seam intact.

**Step 3c files** (all in `~/perso/kjk-support/nar-shaddaa-slice/work/hawk-anchor/`
and slice clones):

- Updated colour: `stages/04d_greeble-dense-v3_8192.png`,
  `variants/nose_greeble-dense-v3{,_masked}.png`, and
  `variants/per_eh1_anchor_greeble-dense-v3.tga`.
- Maps & audit: `maps/step3c_{2cm,3cm}/per_eh1_{h,n,rm}.tga`,
  `masks/05d_exact_rect_seams_no_paint_splits.png`, and `maps/step3c_audit.json`.
- Clones & renders: `tsl-anchor-3c` (promoted `3 cm` winner), `tsl-anchor-3c-2cm`,
  `tsl-anchor-3c-3cm`, `hawk/anchor-3c{,-2cm,-3cm}/` (mirrored in
  `renders/anchor-3c{,-2cm,-3cm}/`).
- Comparisons: `comparisons/step3c_fixes_native_verify.jpg`,
  `comparisons/step3c_3b_vs_3c_changed_points.jpg`, and
  `comparisons/step3c_renders_3b_vs_3c_grid.jpg`.
- Scripts: `scripts/build_step3c_maps.py`, `scripts/make_step3c_comparisons.py`.

### Step 3d: restored trench paint, zero-groove paint splits, and curvy livery

Three fixes were applied on top of Step 3c (`scripts/build_step3d_maps.py`,
rendered in the parallax build at 1080p and 4K as `anchor-3d`), establishing
two additional rules for all remaining twelve zones:

1. **Trench and vent colour restored — roundness comes from height and normal
   only (rule for all zones).** Replacing trench and vent colour with synthetic
   flat steel in Step 3c erased `dense-v2`'s painted pipes, valves, flanges,
   ribbed hoses, and slatted vents. Step 3d restores `dense-v2`'s exact painted
   colour across all six dark pipe trenches (`Charts #2, #3, #8, #9, #10, #17`)
   and all three slatted vents (`Charts #0, #5, #6`), while keeping the
   direction-following half-round cylinder profiles (`sqrt(1 - u²)`) plus subtle
   aligned valve/rib micro-relief (`±5` grey levels) and rounded/angled louver
   bars strictly in `per_eh1_h.tga`, `per_eh1_n.tga`, and `per_eh1_rm.tga`.
   **Rule:** roundness comes from height and normal only, never by replacing
   painted detail.
2. **Smooth anti-aliased trench lip (fixed jagged diagonal edge).** The jagged
   light stair-step edge along the diagonal bottom of the white plate where it
   meets the port trench in `hawk4k/anchor-3c/cockpit-port.jpg` came from
   differentiating a steep `1.4 px` drop along an integer binary staircase of
   `trench_m`. Replacing that with a Gaussian-smoothed sub-pixel signed-distance
   trench lip (`ramp_px = 2.6`) and keeping the outer `3.5 px` trench rim dark
   matte non-metallic eliminated the jagged highlight completely.
3. **Zero groove separation across orange/white paint boundaries (measured
   before and after).** Sampling height across every orange/white boundary pixel
   on the nose (excluding crossing 3D rectangular seams, corner rivets, and
   trench corners):
   - **Before (`3b`)**: `8,138` boundary pixels tested — `min = 103`, `max =
     144`, `median 5×5 span = 17.0` grey levels (`8.5 mm`), `p99 = 41.0` grey
     levels (`20.5 mm`), `max = 43.0` (`21.5 mm`).
   - **After (`3d`, new curvy boundary)**: `8,009` boundary pixels tested —
     **`min = 128.0`, `max = 128.0`, `median 5×5 span = 0.0` grey levels
     (`0.0 mm`), `p99 = 0.0` grey levels (`0.0 mm`)** (with a single `max 5×5
     span = 19.0` where an adjacent rectangular greeble edge sits 2 px away
     from a flat `128` boundary pixel). All residual dark diagonal shadow/grime
     bands along the old straight borders were erased (`18 px` band) before
     repainting the new curved livery.
4. **Smooth rounded-corner livery boundaries (rule for all zones, replacing
   the earlier straight-segment rule in Step 2 result).** The nose's angular
   sharp orange/white corners were replaced with clean, monotone,
   port↔starboard symmetric single-arc rounded fillets in 3D ship coordinates
   `(F, |L|, Z)` — smooth single-arc corner curves on the upper (`Charts #2,
   #3`) and lower (`Charts #7, #15`) forward side walls and gentle forward
   corner fillets where the longitudinal bevel stripes (`Charts #1, #11, #21,
   #13, #19`) meet the collar (with no S-curves or wavy oscillations along the
   straight stripes) — switching `45,429` plate texels while crossing `0` hatch
   pixels and `0` vent pixels. Colour was transferred cleanly in OKLab
   (preserving all seams, rivets, greebles and grime underneath) with crisp
   bare-metal edge chipping along the new curves, and both `per_eh1_rm.tga` and
   `work/hawk-labels/labels_8192.png` (straight backup saved as
   `labels_8192_straight_backup.png`) were updated to match. **Rule:** replace
   angular sharp livery corners with smooth rounded curves (single-arc fillets,
   not wavy S-curves) across all remaining zones.

**Step 3d files** (all in `~/perso/kjk-support/nar-shaddaa-slice/work/hawk-anchor/`
and slice clones):

- Updated colour & labels: `stages/04e_greeble-dense-v4_8192.png`,
  `variants/nose_greeble-dense-v4{,_masked}.png`,
  `variants/per_eh1_anchor_greeble-dense-v4.tga`,
  `maps/step3d_nose_labels_curvy.png`, and updated
  `work/hawk-labels/labels_8192.png` (`labels_8192_straight_backup.png`).
- Maps & audit: `maps/step3d/per_eh1_{h,n,rm}.tga` and `maps/step3d_audit.json`.
- Clone & renders: `tsl-anchor-3d/`, `hawk/anchor-3d/` (mirrored in
  `renders/anchor-3d/`), and 4K renders in `hawk4k/anchor-3d/`.
- Comparisons: `comparisons/step3d_trench_and_curves_native_compare.jpg` and
  `comparisons/step3d_3b_3c_3d_trench_and_curves_ingame.jpg`.
- Scripts: `scripts/build_step3d_maps.py`, `scripts/make_step3d_comparisons.py`.

### Step 3e: exact corner fillets and streak-free paint edges

Two final nose fixes were applied (`scripts/build_step3e_nose.py`, rendered at
1080p and 4K as `anchor-3e`):

1. **Removed all dark chevron/diagonal streaks along paint boundaries.** The
   dark streaks in 3d came from wide-band `edt_extrapolate` (`18 px`) smearing
   dark greeble corners across the paint border. Replacing that with a narrow
   `4.5 px` local 75th-percentile clean-plate fill removed all **`798` dark
   artifact strokes (`48,381` px)** within `40 px` of paint boundaries (`0`
   remaining in `3e`), leaving only light bare-metal edge chipping and keeping
   the mixed detail inside the moved corner paint.
2. **Exact circular corner fillets on the original livery (rule for all
   zones).** Starting strictly from `labels_8192_straight_backup.png`, every
   straight run stays at its exact original pixel position and only sharp
   corners are replaced by circular fillets (`opening` + `closing` by disk `R`,
   bending the exact same way as the original corner: convex stays convex,
   concave stays concave; `R = 38 px / 31 cm` on upper walls `#2/#3`, `R =
   30 px / 24 cm` on lower walls `#7/#15`, `R = 14 px` on `#11/#21`, `12,981`
   px switched, `0` hatch/vent px crossed, `min = max = 128.0` height across
   all `8,919` tested non-seam boundary pixels). Updated colour
   (`variants/per_eh1_anchor_3e.tga`), `maps/step3e/per_eh1_{h,n,rm}.tga`, and
   `work/hawk-labels/labels_8192.png`; native straight-vs-fillet overlay in
   `comparisons/step3e_fillets_and_clean_edges_native.jpg`.

### Step 3f: `cockpit` zone and `nose ↔ cockpit` join

To prove the full single-kind workflow on a second zone and verify seamless
continuity across a 3D zone boundary, we repainted the **`cockpit`** zone
(`[4672, 6312, 5400, 7608]` at 8192, `728×1296` texels, 28 charts, `31.4 m²`,
holding the forward faces, 45° corner bevels and recess truss struts of the
upper and lower nose blocks; `39.1 m` shared edge with `nose`, `4,825` 3D
shared edge sample pairs from Step 1 / 1b).

1. **Label check, rounded livery fillets and 3D-projected seam continuity
   (`scripts/prep_cockpit_zone.py`).** The zone's two orange/white paint corners
   (`Charts #25, #26`, `77 px` switched) were filleted with the same circular
   opening/closing rule and written back to `work/hawk-labels/labels_8192.png`.
   Exact 3D seam planes matching `nose` (`|L| = 0.92 m`, `Z = 15.32 m` upper,
   `Z = 12.26 m` lower, `F = 15.05 m`, plus centreline `L = 0` on `Charts #27,
   #23`) were projected onto every `cockpit` chart so every horizontal and
   vertical seam meets `nose`'s seams on the 45° bevels without a step
   (`cockpit/stages/00_guide_panels_seams_8192.png`).
2. **Full 5-stage single-kind edit order + Stage 6 height map
   (`scripts/cockpit_stage_io.py`, prompts saved word for word in
   `work/hawk-anchor/cockpit/prompts/`).** Packed into two `1024×1024` native
   crops (`top` covering `92%` of cockpit area, `bot` covering the small recess
   truss struts) with `nose_3e` as the style reference, one structural kind per
   edit: `01_panels_seams` → `02_hatches_plates` → `03_greebles_dense`
   (explicitly stopping at seams) → `04_chips` → `05_grime_rust` (registration
   drift `0.000–0.042 px` across all crops), followed by Stage 6 greyscale
   height map.
3. **Layer order, companion maps and 3D join weld
   (`scripts/build_step3f_cockpit.py`).** Panel seams, rivets and hatch outlines
   were composited back on top of the greebles, and all `nose` material rules
   were applied (`3 cm` bevelled panel seams at `grey 68`, `2.2 cm` hatch
   outlines at `grey 84`, semi-gloss orange `R = 84` vs matte white `R = 224`,
   bare-metal chips `R = 72, G = 236`, zero groove at paint boundaries, `0.50 mm`
   per grey level, `parallax_depth = 0.064 m`). Low-frequency OKLab colour and
   height welding across the `3,072` same-label 3D shared edge pairs between
   `nose` and `cockpit` produced (`cockpit/step3f_audit.json`):
   - **Before weld**: `mean_oklab_dE = 0.0603` (`p95 = 0.1548`), `mean_srgb_l1 =
     18.04` (`p95 = 47.0`), `mean_height_diff = 3.43` grey levels (`1.72 mm`,
     `p95 = 14.0` grey).
   - **After weld**: **`mean_oklab_dE = 0.0224` (`p95 = 0.0719`),
     `mean_srgb_l1 = 6.53` (`p95 = 21.0`), `mean_height_diff = 1.79` grey
     levels (`0.90 mm`, `median = 0.0 mm`, `p95 = 10.0` grey)**.
4. **What failed or needed care.**
   - *Image-generation quota interruption*: the daily quota was exhausted after
     Stage 1; saving per-stage outputs and prompts in `cockpit/` let us resume
     cleanly from Stage 2 after reset with zero rework.
   - *Transient `503 MODEL_CAPACITY_EXHAUSTED` on Stage 6 `bot`*: Stage 6 `top`
     (92% of cockpit area) succeeded at `0.037 px` drift (`snr = 875.3`), while
     the tiny lower truss-strut crop `bot` hit a transient 503; falling back to
     the Stage 3 single-kind greeble luminance delta on those struts kept height
     clean without stalling.
   - *Chroma drift and padding bleed on `bot`*: `bot` Stage 3 drifted slightly
     toward the 2004 tan tint and Stage 4 bled slightly into padding; anchoring
     orange OKLab chroma to `nose_3e` and masking strictly by `used_c` before
     dilation eliminated both.
5. **Renders and verification (`anchor-3f`).** Deployed in `tsl-anchor-3f/` and
   rendered headless with the `parallax` build under Enhanced lighting at 1080p
   (15 views in `hawk/anchor-3f/` and `renders/anchor-3f/`) and at 4K
   (`3840×2160`, 9 views from `hawk-views-4k.txt` plus the close join view
   `cockpit-nose-join` in `hawk4k-ours/anchor-3f/`). Inspecting both the native
   join sheet (`comparisons/step3f_nose_cockpit_join_native.jpg`) and the 4K
   `cockpit-nose-join` / `cockpit-port` / `isl-front-high` renders confirms that
   all horizontal and vertical panel seams wrap continuously across the 45°
   `nose ↔ cockpit` bevels, greeble density and wear match, and the semi-gloss
   orange and bevelled 3 cm seams read cleanly with no step or swimming.

**Step 3f files** (all in `~/perso/kjk-support/nar-shaddaa-slice/work/hawk-anchor/`
and slice clones):

- Cockpit stages, masks, raw outputs, prompts & audit: `cockpit/stages/`,
  `cockpit/masks/`, `cockpit/raw/`, `cockpit/prompts/`, `cockpit/step3f_audit.json`,
  `cockpit/hawk-3f-views-{1080p,4k}.txt`.
- Combined 8192 maps: `variants/per_eh1_anchor_3f.tga`,
  `maps/step3f/per_eh1_{h,n,rm}.tga`.
- Clone & renders: `tsl-anchor-3f/`, `hawk/anchor-3f/` (mirrored in
  `renders/anchor-3f/`), and 4K renders in `hawk4k-ours/anchor-3f/`.
- Comparisons: `comparisons/step3f_cockpit_stages_and_maps.jpg`,
  `comparisons/step3f_nose_cockpit_join_native.jpg`,
  `comparisons/step3f_3e_vs_3f_cockpit_join_ingame.jpg`.
- Scripts: `scripts/prep_cockpit_zone.py`, `scripts/cockpit_stage_io.py`,
  `scripts/build_step3f_cockpit.py`.

#### Step 3f round 2 (`anchor-3g` — fixing repetition, symmetry, and density on `cockpit`)

Reviewing `hawk4k-ours/anchor-3f/cockpit-nose-join.jpg` exposed three faults on
the `cockpit` front faces (the `nose` and the `nose ↔ cockpit` join itself were
already clean):

1. **Repeated yellow-green panel-center blotches -> uneven brown/grey downward
   streaks.** In `3f`, almost every panel on `#27` and `#23` had a similar
   yellow-green blotch in its middle (inter-panel grime Pearson correlation
   peaked at **`r = 0.5166`** across the 190 front-panel pairs). Redoing Stage 5
   strictly in the nose's dark brown and charcoal-grey grime palette (zero
   yellow/olive/green, enforced both in prompt and OKLab guardrail) as uneven
   downward streaks trailing from seams, rivets, and hatch latches toward ship
   DOWN (heavier at lower edges and corners) dropped the highest inter-panel
   grime correlation across all `105` pairs of the `15` front panels to
   **`max r = 0.1354`** (`mean r = 0.0054`, **`0`** yellow-green stain pixels).
2. **Mirrored circuit-board checkerboard -> varied asymmetric plates & hatches.**
   In `3f`, adding both `L = 0.0` and `Z = 14.48` divided `#27` and `#23` into a
   uniform symmetric grid, which caused the generator to paint mirrored
   micro-circuit tracks inside every bay. Dropping `L = 0.0` and `Z = 14.48`
   while keeping every seam that continues from `nose` (`|L| = 0.92`, `Z =
   15.32`, `Z = 12.26`, `F = 15.05`) and adding staggered off-center sub-seams
   (`L = +0.34`, `Z = 14.32` on `#27`; `L = -0.36` on `#23`) created varied
   plate sizes (wide header plate, large central plate with a prominent flush
   rounded-corner hatch, off-center bolted access panels) with completely
   asymmetric, non-mirrored chunky greebles in every bay.
3. **Greeble density matched to the nose's dense level (measured per m²).**
   Replacing `3f`'s crowded micro-tracks with chunky architectural sub-panels
   and conduits (`scripts/prep_cockpit_3g.py`, `scripts/cockpit_3g_io.py`,
   `scripts/build_step3g_cockpit.py`, prompts saved in `cockpit_3g/prompts/`)
   brought greeble mask coverage on plate area to:
   - **`nose (3e)`**: **`0.5123 m²/m²` (`51.2%`)**
   - **`cockpit (3g)`**: **`0.4413 m²/m²` (`44.1%` overall; `0.4464 m²/m²` =
     `44.6%` on front faces `#27/#23`)**
4. **3D `nose ↔ cockpit` join mismatch (`3,072` same-label shared edge pairs,
   `cockpit_3g/step3g_audit.json`).**
   - **Before weld**: `mean_oklab_dE = 0.0702` (`p95 = 0.1780`), `mean_srgb_l1 =
     20.82`, `mean_height_diff = 4.14` grey (`2.07 mm`).
   - **After weld**: **`mean_oklab_dE = 0.0262` (`p95 = 0.0828`), `mean_srgb_l1
     = 7.64`, `mean_height_diff = 2.06` grey (`1.03 mm`, `median = 0.0 mm`)**.
   - **Stage 6 height top**: `dx = 0.029 px, dy = -0.026 px, snr = 1072.9`.
5. **Step 3g files**: `cockpit_3g/{stages,masks,raw,prompts,maps}/`,
   `cockpit_3g/step3g_audit.json`, `variants/per_eh1_anchor_3g.tga`,
   `maps/step3g/per_eh1_{h,n,rm}.tga`, `tsl-anchor-3g/`, 1080p renders in
   `hawk/anchor-3g/` (`renders/anchor-3g/`), 4K renders in
   `hawk4k-ours/anchor-3g/`, and comparisons
   `comparisons/step3g_cockpit_3f_vs_3g_native.jpg` and
   `comparisons/step3g_3f_vs_3g_cockpit_ingame.jpg`.

#### Step 3g fix (`anchor-3h` — starboard upper-wall white band and plate detail)

Reviewing `hawk4k-ours/anchor-3g/hawk.jpg` caught a white L-shaped band along
the top and forward edges of the starboard upper-wall orange patch (`nose`
`Chart #3`) separating it from the orange bevel and cockpit front, plus plain
detail inside that patch compared with the port side (`Chart #2`).

- **Cause.** In Step 3e (`scripts/build_step3e_nose.py`) and Step 3f
  (`scripts/prep_cockpit_zone.py`), `fillet_polygon_corners_per_chart` clamped
  its morphological padding window to the zone array bounds
  (`max(0, min_coord - pad)`). Because `Chart #3` sits at `(x = 14, y = 15)`
  inside the `nose` rectangle, `binary_opening` with disk `R = 38` (using
  `border_value = 0`) eroded `24 px` from its left edge (ship top) and `23 px`
  from its top edge (ship forward), turning **`12,461` orange texels white** in
  `labels_8192.png`, colour, and `_rm`. The same clamp eroded `2 px` (**`33`
  texels**) on one edge of `cockpit` `Chart #25` (`x = 14, R = 16`). Neither
  the port side (`Chart #2`) nor the lower block (`Charts #7, #15`) was
  affected.
- **Fix.** Both fillet scripts now pad explicitly with
  `np.pad(..., pad_width=pad, mode="edge")` before opening/closing (**rule for
  all zones**: always pad outside the array before morphological corner
  filleting). `scripts/build_step3h_chart3_fix.py` restored those `12,461` px
  on `Chart #3` and `33` px on `Chart #25` in `work/hawk-labels/labels_8192.png`
  (leaving every other pixel unchanged), painted matching stepped Corellian
  plate greebles and a 1:1 aligned greyscale height map (`dx = 0.022 px, dy =
  -0.024 px`) on `Chart #3`'s orange patch (mirrored in layout to `Chart #2`
  without pixel copying), composited the `3 cm` bevelled seams and rivets on
  top, rebuilt `_n` and semi-gloss `_rm` (`R = 84, G = 0`, metallic edge chips,
  height-derived cavity), and applied a one-sided OKLab edge weld into
  `Chart #3` (`653` shared orange edge pairs: `mean_oklab_dE = 0.0684 → 0.0396`)
  so zero approved pixels outside `Chart #3` and the `33` px of `Chart #25`
  were altered.
- **Measurement (white texels within `20 px` of every `nose` + `cockpit` UV
  edge that is orange on both sides on the ship, `87` orange-orange UV edges):**
  - **Before (`anchor-3g`)**: **`17,213` px** total (`Chart #3`: `13,331` px;
    `Chart #25`: `34` px).
  - **After (`anchor-3h`)**: **`4,791` px** total (`Chart #3`: **`942` px**,
    matching port `Chart #2`'s `924` px and `straight_backup`'s `924` px where
    the diagonal paint split meets the edge endpoints; `Chart #25`: **`1` px**).
- **Files**: `step3h_chart3_fix/step3h_audit.json`,
  `variants/per_eh1_anchor_3h.tga`, `maps/step3h/per_eh1_{h,n,rm}.tga`,
  `tsl-anchor-3h/`, 4K renders in `hawk4k-ours/anchor-3h/`, and before/after
  crops `comparisons/step3h_chart3_before_after_texture.jpg` and
  `comparisons/step3h_chart3_before_after_ingame.jpg`.

### Step 3i: `starboard mandible` zone (`anchor-3i`)

To scale the proven 5-stage + Stage 6 height workflow to a large multi-crop zone
with all five structural label types (orange plate, white durasteel, dark pipe
trenches, slatted grille vent, and framed access hatch), we repainted the
**`starboard mandible`** zone (`[2688, 0, 4536, 2768]` at 8192, `1848×2768`
texels, 38 charts, `199.4 m²`, joining `central hull top` across `20.3 m`,
`central hull underside` across `16.2 m`, and `small parts` across `2.5 m`).
Everything is in `~/perso/kjk-support/nar-shaddaa-slice/work/hawk-anchor/stbd_mandible/`.

1. **Label fillets, white-band audit, and 3D seam guide (`scripts/prep_stbd_mandible.py`).**
   - Exact circular corner fillets (`R = 34 / 24 / 16 px` proportional to chart
     area, with explicit `np.pad(..., mode="edge")` per Step 3h) switched
     `1,456` plate px while crossing `0` hatch px and `0` vent px, and updated
     `work/hawk-labels/labels_8192.png` (pre-fillet backup in
     `stbd_mandible/debug/labels_stbd_before_fillet.png`).
   - **Step 3h white-band check** (white texels within `20 px` of every
     orange-orange UV edge, `18,678` edge pts): **`6,337` px before → `5,804` px
     after** (zero chart-edge erosion).
   - **3D-projected asymmetric seams** aligned to `nose`'s bay rhythm:
     transverse `F = 3.65, 6.55, 9.37, 11.75 m` everywhere; longitudinal
     `L = -9.65, -12.05 m` gated to horizontal faces (`|Nz| > 0.45`); vertical
     stringers `Z = 12.26, 14.55 m` gated to side faces (`|Nz| <= 0.45`).
     All border seam crossings and paint-edge `(F, L, Z)` positions are recorded
     in `stbd_mandible/border_continuity.json` so `central hull top`,
     `central hull underside`, and `small parts` can continue them later.
2. **4-pass zero-overlap pre-seeded `3×2` native `1024×1024` crops (`scripts/stbd_stage_io.py`).**
   `1848×2768` tiles into 6 crops (`X = [0, 824]`, `200 px` overlap;
   `Y = [0, 872, 1744]`, `152 px` overlap). Within each of the 5 single-kind
   paint stages (`01_panels_seams` → `02_hatches_plates_vents` →
   `03_greebles_dense` → `04_chips` → `05_grime_rust`), crops ran in 4 passes
   (`{r0_c0, r2_c0}` → `{r0_c1, r2_c1}` → `r1_c0` → `r1_c1`) so every overlap
   band was pre-seeded and locked before its neighbour generated, with FFT
   phase-correlation registration (`0.000–0.025 px` drift across all 30 paint
   crops; `0.014–0.062 px` across all 6 Stage 6 height crops, SNR `795–1253`).
3. **Layer order, companion maps, welds, and quantitative audits (`scripts/build_step3i_stbd_mandible.py`, `stbd_mandible/step3i_audit.json`).**
   All Step 3c–3h rules were applied: `3 cm` bevelled panel seams (`grey 68`),
   `2.2 cm` hatch outlines (`grey 84`, including Chart #102's framed hatch),
   semi-gloss orange (`R = 84, G = 0`) vs matte white (`R = 224, G = 0`),
   metallic chips (`R = 72, G = 236`, `2.9%` plate coverage), rougher grime
   (`19.3%` plate coverage), half-round trench pipes (`sqrt(1 - u²)`, smooth
   anti-aliased lip, matte rim) and rounded/angled louver slats on Chart #98's
   vent with painted trench/vent colour preserved, and seams/hatch outlines
   composited on top of greebles.
   - **Greeble coverage**: `41.4%` raw Stage 3 diff on plate (`37.6%` /
     `0.3755 m²/m²` after excluding dilated seam/hatch/paint-border guards;
     chunky architectural sub-panels matching `nose`/`cockpit` visually).
   - **Inter-panel grime correlation** (`70` panels, `2,415` pairs):
     **`mean_pearson_r = 0.013`**, **`yellow_green_stain_px = 1`**.
   - **Paint-boundary height flatness** (`6,179` non-seam boundary px):
     **`median_5x5_span = 0.0` grey levels** (`0.0 mm`).
   - **Internal chart-to-chart join (`15,616` same-label pairs)**:
     - Before weld: `mean_oklab_dE = 0.0583` (`p95 = 0.1743`), `mean_srgb_l1 = 17.15`, `mean_height_diff = 9.78` grey (`4.89 mm`).
     - After weld: **`mean_oklab_dE = 0.0236` (`p95 = 0.0696`), `mean_srgb_l1 = 6.86`, `mean_height_diff = 1.60` grey (`0.80 mm`, `median = 0.0 mm`)**.
   - **Neighbour joins (one-sided 18 px collar weld against 2004 paint)**:
     - `central hull top` (`222` same-label pairs): `mean_oklab_dE = 0.1190 → 0.0461` (`srgb_l1 = 38.36 → 14.41`).
     - `central hull underside` (`817` same-label pairs): `mean_oklab_dE = 0.3645 → 0.0940` (`srgb_l1 = 104.57 → 24.96`).
     - `small parts` (`315` same-label pairs): `mean_oklab_dE = 0.0997 → 0.0293` (`srgb_l1 = 30.77 → 9.20`).
4. **What failed or needed care.**
   - *Surface-normal gating on 3D seam planes*: initial un-gated `Z` planes
     skimmed diagonally across sloped horizontal plates (`#98`, `#107`); gating
     `L` seams to `|Nz| > 0.45` and `Z` seams to `|Nz| <= 0.45` made every seam
     cleanly rectangular.
   - *Style-reference leakage when attaching Stage 5 `nose_3e` or 2004 `orig` as Image 2*:
     attaching `nose_3e` in Stage 1 `r2_c1` caused premature greebles/hatches to
     copy over (discarded and redone as a single-image edit); attaching 2004
     `orig` in Stage 3 `r0_c0` leaked tan shared-UV tint onto the right end of
     Chart #112 and left Chart #98's white bays sparse (fixed in one single-image
     refinement pass). Running all subsequent crops as single-image edits (with
     calibrated palette + pre-seeded overlap already inside Image 1) eliminated
     leakage completely.
   - *Chart #114 white plate in Stage 1 `r0_c1`*: the narrow `1.02 m²` strip had
     its white plate replaced by trench pipes in `r0_c1`; restored `14,945` px
     from Stage 0 before Stage 2.
   - *Server capacity & auth interruptions*: see Image quota section below.
5. **Renders and verification (`anchor-3i`).**
   Deployed in `tsl-anchor-3i/` (APFS clone of `tsl-anchor-3h/` via `/bin/cp -c -R`)
   and rendered headless in the parallax build at 1080p (6 views: `hawk-views.txt`
   + `stbd-mandible-close -111.5 11.5 15.2 152 -12 52` in `hawk/anchor-3i/` and
   `renders/anchor-3i/`) and at 4K (`3840×2160`, 9 views: `hawk-views-4k.txt` +
   `stbd-mandible-close` in `hawk4k-ours/anchor-3i/`). Inspecting all 1080p and
   4K renders plus `comparisons/step3i_stbd_mandible_native_and_maps.jpg` and
   `comparisons/step3i_3h_vs_3i_stbd_mandible_ingame.jpg` confirms seamless
   style/material match with `nose` and `cockpit`, zero white bands at
   orange-orange edges, zero grooves at paint splits, crisp round trench pipes
   and vent slats, and clean joins with the 2004 neighbours.

- **Step 3i files**: `stbd_mandible/{stages,masks,raw,prompts,maps,debug}/`,
  `stbd_mandible/{stbd_mandible_meta.npz,border_continuity.json,stage_log.json,step3i_audit.json}`,
  `stbd_mandible/hawk-3i-views-{1080p,4k}.txt`,
  `variants/per_eh1_anchor_3i.tga`, `maps/step3i/per_eh1_{h,n,rm}.tga`,
  `tsl-anchor-3i/`, `hawk/anchor-3i/` (`renders/anchor-3i/`),
  `hawk4k-ours/anchor-3i/`, `comparisons/step3i_stbd_mandible_native_and_maps.jpg`,
  `comparisons/step3i_3h_vs_3i_stbd_mandible_ingame.jpg`, and scripts
  `scripts/{inspect_stbd_mandible.py,prep_stbd_mandible.py,stbd_stage_io.py,build_step3i_stbd_mandible.py}`.

#### Step 3i round 2 (`anchor-3j` — straightened livery runs and zero paint-boundary normal steps)

Auditing all 12 orange/white paint boundaries in `starboard mandible` against
the 2004 straight livery runs and checking `_h` and `_n` along every boundary
(`scripts/build_step3j_stbd_fixes.py`, `stbd_mandible/step3j_audit.json`, zero
new image generations):

1. **Straightened all five wandering orange/white boundaries (`> 4 px` at 8192).**
   The other 7 boundary charts were already straight (`<= 4.4 px`). Replacing
   each wavy run with exact straight-line polylines matching the 2004 livery +
   circular corner fillets (`np.pad(..., mode="edge")`, `10,312` plate px
   switched, `0` hatch/vent px crossed) and transferring colour in OKLab
   (preserving all greebles, seams, chips, and grime) brought every straight run
   to **`<= 2.00 px`** (`p95 <= 1.39 px`):
   - `Chart #98` (top, `R = 34 px`, `4,406` px switched): `20.52 px (p95 14.56) → 1.49 px (p95 1.35)`
   - `Chart #107` (underside, `R = 34 px`, `3,899` px): `16.12 px (p95 11.87) → 1.49 px (p95 1.35)`
   - `Chart #129` (rear, `R = 16 px`, `1,396` px): `13.76 px (p95 11.70) → 1.49 px (p95 1.39)`
   - `Chart #96` (underside rear bevel `x >= 700`, `R = 18 px`, `431` px): `6.01 px (p95 2.80) → 2.00 px (p95 1.10)`
   - `Chart #103` (bevel, `R = 14 px`, `180` px): `4.11 px (p95 3.69) → 1.25 px (p95 1.16)`
   Updated `work/hawk-labels/labels_8192.png` and rebuilt `_rm` to match.
2. **Eliminated all `_h` and `_n` steps along every paint boundary.**
   Computing `delta_h` separately for orange and white per chart, replacing the
   hard `8 px` binary `~pb_flat` cutout with a smooth `14 px` cosine taper on
   `gr_gate`, and locking `h = 128.0` smoothly within `5.5 px` of non-seam paint
   boundaries after the internal height weld removed the visible diagonal and
   horizontal normal lines completely (`29,436` px in the `4 px` non-seam band:
   `h = [113, 131]` in `3i` → **`h_min = h_max = 128`**, `median_5x5_h_span =
   0.0`, `band_n_tilt_p95 = 0.0` in `3j`, verified on pure `albedo_mix = 0.0`
   side-lit normals in `comparisons/step3j_3i_vs_3j_boundaries_native.jpg`).
3. **Re-welded internal and neighbour joins (measured before → after in `3j`):**
   - **Internal (`15,606` pairs)**: `mean_oklab_dE = 0.0236 → 0.0218` (`p95 = 0.0635`), `mean_srgb_l1 = 6.87 → 6.32`, `mean_height_diff = 9.80 → 1.61` grey (`median = 0.0 mm`).
   - **`central hull top` (`222` pairs)**: `mean_oklab_dE = 0.0461 → 0.0312` (`srgb_l1 = 14.41 → 9.36`).
   - **`central hull underside` (`817` pairs)**: `mean_oklab_dE = 0.0940 → 0.0294` (`srgb_l1 = 24.96 → 7.62`).
   - **`small parts` (`315` pairs)**: `mean_oklab_dE = 0.0293 → 0.0160` (`srgb_l1 = 9.20 → 5.06`).
4. **Files**: `stbd_mandible/step3j_audit.json`, `variants/per_eh1_anchor_3j.tga`,
   `maps/step3j/per_eh1_{h,n,rm}.tga`, `tsl-anchor-3j/` (APFS clone of
   `tsl-anchor-3i/`), `hawk/anchor-3j/` (`renders/anchor-3j/`),
   `hawk4k-ours/anchor-3j/`, `comparisons/step3j_3i_vs_3j_boundaries_native.jpg`,
   and `scripts/build_step3j_stbd_fixes.py`.

### Step 3k: `central hull top` zone (`anchor-3k`, 20 cm parallax scale + `hawk-tex`)

The **`central hull top`** zone (`[0, 0, 1864, 4304]` at 8192, `1864×4304` texels,
92 charts, `293.7 m²`, spanning the dorsal dome, forward deck plate, and side arms
with labels 1–5: orange plate `27.7 m²`, white durasteel `177.1 m²`, dark trenches
`86.4 m²`, radiator fins `4.97 m²` on Charts `#176, #184`, and slatted vents
`4.42 m²` on 9 charts) is repainted as `anchor-3k`, built directly onto the 20 cm
height scale with `tools/hawk-tex`. Everything is in
`~/perso/kjk-support/nar-shaddaa-slice/work/hawk-anchor/central_top/`.

1. **Label audit, corner fillets, and 3D seam continuity (`scripts/prep_central_top.py`).**
   - Checked all 8 charts with orange/white boundaries (`#130, #132, #133, #135,
     #190, #193, #200, #203`) visually against the 2004 original paint. All
     straight runs matched the 2004 livery within `1–2 px`. Using a large
     initial radius (`R = 32 px`) would have erased Chart `#132`'s narrow orange
     corner tab and shortened `#130`/`#135`'s thin slivers; capping `R = 10 px`
     on `#130, #132, #135` (`R = 22 px` on dome `#133`, `R = 10–16 px` on small
     charts) with explicit `np.pad(..., mode="edge")` switched `702` plate px
     while crossing `0` grate px and `0` vent px, and updated
     `work/hawk-labels/labels_8192.png` (pre-fillet backup in
     `central_top/debug/labels_central_before_fillet.png`).
   - **Step 3h white-band check** (`7,885` orange-orange UV edge pts):
     `4,654 px before → 4,685 px after` (zero chart-edge erosion).
   - **3D-projected seams continuing `nose`, `cockpit`, and `starboard mandible`**
     (`stbd_mandible/border_continuity.json`): `F = [-1.95, 0.85, 3.65, 6.55,
     9.37, 12.35] m`, `L = [-12.05, -9.65, -6.45, -3.55, 3.65, 6.55, 9.65,
     12.05] m` (`|Nz| > 0.45`), `Z = [12.26, 14.55, 15.32] m` (`|Nz| <= 0.45`).
     All border seam crossings and paint edges across all 10 neighbours are
     recorded in `central_top/border_continuity.json`.
2. **4-pass zero-unseeded-overlap `5×2` native `1024×1024` crops (`scripts/central_stage_io.py`, `hawk-tex ingest/finalize`).**
   - `1864×4304` tiled into **10 crops** (`X = [0, 840]`, `184 px` overlap;
     `Y = [0, 820, 1640, 2460, 3280]`, `204 px` overlap), run as single-image
     edits (1 call at a time) across 5 paint stages (`01_panels_seams` →
     `02_hatches_plates_vents` → `03_greebles_dense` → `04_chips` →
     `05_grime_rust`, `0.000–0.030 px` registration drift) plus Stage 6 height
     (`0.004–0.045 px` drift, SNR `1,280–2,334`).
   - **Chart `#184` radiator-fin fix**: Stage 3 had painted pipes and a round
     housing on `#184` (`label 4`) instead of fins; `#184` was repainted in
     `r4_c0` as evenly spaced parallel vertical steel cooling fins matching
     `#176` (`dx = 0.001 px`), followed by chips (`dx = 0.001 px`), grime
     (`dx = 0.001 px`), and Stage 6 height on the updated `r4_c0`.
   - **Images used**: **64 succeeded** (63 used: 50 paint crops + 10 height
     crops + 3 Chart `#184` fix stages; 1 rejected Stage 4 `r1_c0`). Hit one
     15-minute `503 Deadline expired` capacity backoff on Stage 4 `r3_c1`, and
     one `QUOTA_EXHAUSTED` pause at 55 images (resumed cleanly after the 20:27
     local reset from `central_top/quota_state.json`).
3. **Composite, `hawk-tex maps` (20 cm scale + label 4 fins + clear coat), and audits (`scripts/composite_step3k_central_top.py`, `central_top/composite_audit.json`, `tsl-anchor-3k/override/maps_audit.json`).**
   - **Greeble coverage**: **`41.3%`** raw Stage 3 diff on plate (**`38.5%`** /
     `0.3855 m²/m²` pure after seam/hatch/paint-border guards), matching
     `starboard mandible` (`41.4%` raw / `37.6%` pure).
   - **Chipped paint & grime**: `3.7%` chips on plate, `9.9%` grime on plate;
     inter-panel grime correlation (`69` panels, `2,346` pairs):
     **`mean_pearson_r = 0.0052`**, **`yellow_green_stain_px = 3`**.
   - **Paint-boundary `_h` / `_n` check** (`1,461` non-seam boundary px, `7,151`
     px in `4 px` band): **`band_h_min = band_h_max = 128`**,
     **`median_5x5_h_span = 0.0`**, `band_n_tilt_mean = 0.966`,
     `band_n_tilt_p95 = 2.5`.
   - **Internal chart-to-chart join (`14,250` same-label pairs)**:
     - Before weld: `mean_oklab_dE = 0.0824` (`p95 = 0.2169`), `srgb_l1 = 24.83`, `mean_height_diff = 8.24` grey (6.4 cm scale).
     - After weld: **`mean_oklab_dE = 0.0294` (`p95 = 0.0892`), `srgb_l1 = 8.86`, `mean_height_diff = 1.94` grey (`median = 0.0`)**.
   - **Neighbour joins (before → after weld, OKLab `dE` / `srgb_l1`)**:
     - `starboard mandible` (`222` pairs): `0.1106 → 0.0421` (`35.48 → 12.99`)
     - `nose` (`6,004` pairs): `0.0770 → 0.0349` (`23.33 → 10.49`)
     - `cockpit` (`1,104` pairs): `0.1142 → 0.0553` (`33.93 → 16.46`)
     - `port mandible` (`778` pairs): `0.0915 → 0.0358` (`28.70 → 11.23`)
     - `central hull underside` (`13,112` pairs): `0.2600 → 0.0722` (`72.22 → 17.16`)
     - `rear hull top` (`1,354` pairs): `0.1473 → 0.0472` (`45.49 → 14.48`)
     - `rear hull underside` (`1,960` pairs): `0.2318 → 0.0640` (`67.64 → 17.76`)
     - `port nacelle` (`355` pairs): `0.1926 → 0.0627` (`55.38 → 17.43`)
     - `starboard nacelle` (`354` pairs): `0.1788 → 0.0618` (`51.16 → 17.23`)
     - `small parts` (`337` pairs): `0.1385 → 0.0406` (`43.40 → 12.96`)
4. **Renders and verification (`anchor-3k`).**
   Deployed in `tsl-anchor-3k/` (APFS clone of `tsl-anchor-3j-deep/` via
   `/bin/cp -c -R`), added `anchor-3k` case to `hawk-compare.sh` (using
   `remaster-unwrap-anchor-3b-abc` and the `parallax` release binary, matching
   `px-abc3`), and rendered all 10 views of `central_top/hawk-3k-views-4k.txt`
   (`hawk-3i-views-4k.txt` + `central-top-close -120.0 17.0 23.5 142 -32 52`) at
   1080p (`hawk/anchor-3k/`, mirrored in `renders/anchor-3k/`) and 4K
   (`hawk4k-ours/anchor-3k/`). Inspecting
   `comparisons/step3k_central_top_native_and_maps.jpg`,
   `comparisons/step3k_3j_vs_3k_central_top_ingame.jpg`, and
   `hawk4k-ours/anchor-3k/central-top-close.jpg` confirms crisp 3 cm bevelled
   seams continuing cleanly from `nose` and `starboard mandible`, round-profiled
   metallic radiator fins on both `#176` and `#184`, deep 20 cm trenches with
   straight walls, zero paint-boundary normal lines, and seamless joins.

- **Step 3k files**: `central_top/{stages,masks,raw,prompts,maps,debug}/`,
  `central_top/{central_top_meta.npz,border_continuity.json,stage_log.json,composite_audit.json,quota_state.json,hawk-3k-views-4k.txt}`,
  `tsl-anchor-3k/override/{per_eh1.tga,per_eh1_h.tga,per_eh1_n.tga,per_eh1_rm.tga,maps_audit.json}`,
  `hawk/anchor-3k/` (`renders/anchor-3k/`), `hawk4k-ours/anchor-3k/`,
  `comparisons/step3k_central_top_native_and_maps.jpg`,
  `comparisons/step3k_3j_vs_3k_central_top_ingame.jpg`, and scripts
  `scripts/{inspect_central_top.py,prep_central_top.py,central_stage_io.py,composite_step3k_central_top.py}`.

## Height scale since the parallax trial (2026-12-10)

The parallax trial on `anchor-3j` (renders in `hawk4k-parallax/`, variant
`px-abc3`) made the height map's range deeper. Since then the Hawk's height map
covers 20 cm instead of 6.4 cm. David chose this look. The next zones are built
at this scale directly, not at 6.4 cm and converted afterwards.

### What the grey levels mean

Grey 128 is the hull's surface. Grey 0 lies 20 cm under it. One grey level is
1.56 mm (it was 0.5 mm). A grey level `g` under 128 lies `(128 - g) / 128 × 20`
cm deep. Lighter than 128 is raised, by up to 5 cm at grey 160.

| Feature | Depth | Grey |
|---|---|---|
| Orange and white plates | 0 | 128 |
| Panel seams (David's decision, keep exactly) | 3 cm | 109 |
| Hatch outlines | 2.2 cm | 114 |
| Plate greebles | up to 1.25 cm either way | 120 to 136 |
| Vents and grates (since the deep recess rule) | floor 15 cm, slat and fin crowns 4 cm | 32 and 102 |
| Pipe crowns in a trench | about 10.5 to 12 cm | about 52 to 60 |
| Pipe sides, down to the floor | 12 to 18 cm | 13 to 52 |
| Trench floor | 18 cm | 13 |
| The deepest point of the range | 20 cm | 0 |

Greebles have 8 grey levels at most at this scale. Fine relief under one level
(1.56 mm) is lost, and the normal map has to carry it.

A trench wall should be a steep drop from the plate (grey 128) to the pipe
crowns, over about 1.5 texels. It should not be a rounded rim. The shader only
treats a slope as a wall where it is steep, so a rounded top would show the
rim's texels stretched into streaks hanging off the plate edge.

The wall's edge should not follow the label raster texel by texel. At 20 cm
depth, parallax magnifies the raster's steps along a shallow diagonal edge into
visible stairs. `build_parallax_deep.py` therefore places the edge on the
trench's distance field smoothed over 2 texels. The edge then runs between
texels as a smooth line, and the wall drops from it over 1.5 texels.

### How the shader treats walls

The shader counts a hit as a wall when two things are true. First, the height
map's first mip is steep at the hit, with more than 1 metre of drop per metre.
Second, the height map averaged over 8 texels (its third mip) lies more than
3 cm deep there. A seam, a hatch or a greeble is too narrow to sink that
average, so they are always shaded as plate. Both tests read mips, which change
smoothly as the hit slides along an edge, so the wall's outline does not step.
On a wall, the shader reads every texture at the point where the view ray
reaches the bottom of the range, so nothing is stretched. It shows that point
blurred and darkened, from 55% at the top of the wall to 20% at its foot. A
recess that is meant to look like a wall must therefore be deep and wide enough
to bring that 8-texel average past 3 cm. A recess that is meant to look like a
groove must stay narrow and shallow.

### The look file keys

The remaster look file (`looks/301nar.toml`) has four parallax keys. The values
of the chosen look are in `remaster-unwrap-anchor-3b-abc/looks/301nar.toml`.

| Key | Chosen value | Default when the key is missing | What it does |
|---|---|---|---|
| `parallax_depth` | 0.20 | 0.04 | How deep black (grey 0) lies, in metres |
| `parallax_shadow` | 1.0 | 0 (off) | How dark the height map's self-shadowing is, from 0 to 1 |
| `parallax_fade_near` | 60 | 30 | The distance in metres where parallax starts to fade |
| `parallax_fade_far` | 120 | 70 | The distance in metres where parallax is gone |

### Files

- `scripts/build_parallax_deep.py` converts a 6.4 cm height map to the 20 cm
  scale. Texels outside the trenches keep their depth in metres. Trench texels
  go deeper as in the table above. It wrote
  `tsl-anchor-3j-deep/override/per_eh1_h.tga`.
- `tsl-anchor-3j-deep/` is `tsl-anchor-3j/` with the 20 cm height map.
- `remaster-unwrap-anchor-3b-abc/` holds the look file with the four keys.
- `hawk-compare.sh` renders the trial's variants: `px-baseline`, `px-a-deep`,
  `px-b-shadow`, `px-c-fade`, `px-abc`, `px-abc2` and `px-abc3`.
- `hawk4k-parallax/sheets-abc3/` holds native crops of the trenches and seams
  for `px-baseline`, `px-abc2` and `px-abc3`.
- The shader and look file code is in the `parallax` worktree, uncommitted.

## Heavy steps in Rust (2026-12-10)

From now on, every zone uses the Rust tool `hawk-tex` for the steps below.
They used to be Python. Any new heavy step, meaning anything that loops over
the texels of a zone or of the 8192 atlas, is written in Rust as a new
subcommand of `hawk-tex`, not as a new Python script. Python stays for light
glue only: writing prompts, choosing crop origins, and making comparison sheets.

The reason is time. On the starboard mandible, Python scripts took 52 of the
conversation's 156 minutes. The map build alone ran three times for 36 minutes
in total, and one of those runs failed after 28 minutes on a typo in its last
lines. The same map build, with the 20 cm height and the clear coat, takes
2.2 seconds in `hawk-tex` against 204 seconds in Python, both measured on the
same machine on the same evening.

The tool is a standalone cargo project in
`~/perso/kjk-support/nar-shaddaa-slice/tools/hawk-tex`. Build it once per
session (cargo is not on the PATH):

```
PATH=$HOME/.rustup/toolchains/1.98.1-aarch64-apple-darwin/bin:$PATH cargo build --release --manifest-path ~/perso/kjk-support/nar-shaddaa-slice/tools/hawk-tex/Cargo.toml
HT=~/perso/kjk-support/nar-shaddaa-slice/tools/hawk-tex/target/release/hawk-tex
```

Each subcommand reads the zone's folder (`work/hawk-anchor/<zone>/`), its
`*_meta.npz` and its `debug/*_labels_idx.png`. `$HT <subcommand> --help`
lists every option.

### Ingesting generated crops

`ingest` replaces `*_stage_io.py ingest`. It aligns each generated crop to its
input crop by phase correlation, locks its gain on the overlap that earlier
crops already filled, and welds it into `debug/work_<stage>/canvas.png` with
the feathered blend. Give it every crop of one pass in one call. Each agy
command costs 3 to 20 seconds of overhead whatever it runs, so one call per
pass is much faster than one call per crop. Each crop is written as
`TAG:X:Y:IMAGE`, where X and Y are the crop's origin in the zone.

```
$HT ingest --zone work/hawk-anchor/central_top --stage 01_panels_seams r0_c1:840:0:/path/a.jpg r2_c1:840:1640:/path/b.jpg
```

### Finishing a stage

`finalize` replaces `*_stage_io.py finalize`. It writes
`stages/<stage>_8192.png` and `masks/<stage>_diff_mask.png`.

```
$HT finalize --zone work/hawk-anchor/central_top --stage 02_hatches_plates_vents --prev 01_panels_seams
```

### Stitching crops by chart ownership

`stitch` replaces `cockpit_stage_io.py ingest_stage`, for zones whose crops
overlap and must be split by chart rather than by a feathered blend. Each
chart goes to the first crop that holds its whole bounding box, keeping 6
texels clear of the crop's right and bottom edges. A chart that no crop
holds whole goes to the last crop. For each crop, the command then runs the
chroma deblock, the phase alignment and the rim fill. It copies the charts
that crop owns, and writes the stage, the difference mask and the next
stage's input crops. It logs the alignment in `stage_log.json`. With
`--grey`, it writes a greyscale height stage.

```
$HT stitch --zone <zone> --stage <stage> --prev <previous stage png> top:0:0:<raw crop> bot:0:272:<raw crop> [--grey]
```

### Building the maps and the TGAs

`maps` replaces the map half of the `build_step3*.py` scripts, together with
`build_parallax_deep.py` and `build_coat.py`. Its input is the zone's final
colour before the welds, the label map, the masks (`masks/01_exact_seams_only.png`,
`01_exact_rivets_only.png`, `02_exact_hatch_outlines.png` and the stage 3, 4
and 5 difference masks), the stitched height from the image model
(`stages/06_height_gemini_raw_8192.png`) and the seam pairs in `debug/`. It
then does the following:

- It builds the height with the rules of Step 3j. Each chart and each paint
  gets its own flat baseline, greebles taper away from paint boundaries, and
  trenches, vents, hatch outlines, seams and rivets follow their rules.
- It welds the internal chart joins and the joins with the neighbouring zones.
- It builds the normal and the roughness-metal-cavity map from that height.
- It converts the height to the 20 cm scale of the section above.
- It writes the clear coat into the alpha of the rm map.
- It measures the joins before and after the weld and the paint boundaries,
  and writes these measures to `maps_audit.json`.
- It pastes the zone into the four TGAs of `--base` and writes them to `--out`.

```
$HT maps --zone work/hawk-anchor/central_top --colour work/hawk-anchor/central_top/stages/07_final_before_weld.png \
  --base tsl-anchor-3j-final/override --out tsl-anchor-3k/override --tag central_3k
```

The colour file in this example is the zone's composite before the welds. The
zone's Python script writes it, as Step 3i did, and then calls `maps`. The
`tsl-anchor-3k/override` folder needs its other files copied from the base
first, the same way as for every earlier variant. `--prev-labels` adds the
paint boundaries of an earlier label map to the greeble taper, as Step 3j
did. `--no-coat` keeps the base's rm alpha.

`coat` writes the clear coat over the whole atlas, the same way as
`hawk4k-paint/build_coat.py`.

### The rules for each label

Since the evening of 2026-12-10, `maps` has a rule for every label of
`hawk-labels/legend.json`. It can therefore build the maps of any zone, not
only the starboard mandible's. Each rule comes from the label map and the
painted colour stage, and reuses a value that an earlier zone already
settled. Heights below are on the old 6.4 cm scale that `maps` builds first.
The table's last column gives the grey after the conversion to 20 cm.

| Label | Height | Roughness and metal | Clear coat | 20 cm grey |
|---|---|---|---|---|
| 1 orange | Plate at 128, with greebles, seams and rivets | R 84, G 0, with grime and chips | Yes | 128 |
| 2 white | The same as orange | R 224, G 0, with grime and chips | No | 128 |
| 3 trench | Floor 8, half-round pipes up to 66 | Pipes R 86, G 232; floor R 196, G 90 | No | 13 to 60 |
| 4 grate | Floor 14, round-profiled fins up to 64, fine louvres between them up to 40 | Fins and louvres R 90, G 226; floor R 200, G 70; edge R 232, G 0 | No | Floor 32 (15 cm), louvres 69 (9.3 cm), fins 102 (4 cm) |
| 5 vent | Floor 14, slats up to 64 | The same as label 4 | No | Floor 32 (15 cm), slats 102 (4 cm) |
| 6 hatch | Plate at 128 with a 2.2 cm outline | As orange (R 84, G 0) | No | 128, outline 114 |
| 7 engine | The image model's relief, up to 1.25 cm either way | Between bare steel and soot, by how light the paint is | No | 120 to 136 |
| 8 bare metal | The same as label 7 | Bare steel, R 86, G 232, with grime | No | 120 to 136 |

Labels 1, 2 and 3 keep the rules of Step 3j unchanged. Label 5 keeps its
6.4 cm shape, but since the deep recess rule below it is much deeper at 20 cm.
A rebuild of the starboard mandible with the new rules gives the same colour,
normal and rm maps and the same `maps_audit.json`, byte for byte. Only its
height map changes, in 17,478 vent texels and 44 plate texels at the vents'
new walls.

**Label 4 (grate, grille or fins).** The grate is a recess built the same
way as a vent, so it reads like the vents and trench pipes next to it. The fins are taken
from the paint, not drawn by a formula. Inside each chart, a texel is a fin
when it lies more than 2.5 texels inside the grate and its brightness is over
the chart's median plus 0.15 of its spread. This is the same test that finds
the pipes in a trench. Dark dots that the paint puts on a fin, such as rivets
and dirt, would make pits in it. So every dark gap that never reaches the
grate's edge is filled back into the fin. The gaps between two fins always
reach the grate's top or bottom edge, so they stay open. The painted fins
have uneven outlines, and many are two light lines with a darker middle. At
the deep recess rule's depth, those uneven outlines showed as notches and
pits. So each painted fin is then made a straight slat. The slat lies along
the fin's main axis and keeps its centre line, its length and its area, so
its width is the fin's area divided by its length. Pieces of fewer than 20
texels are dropped. Each slat gets an exact half-round profile across its
width, from the floor at grey 14 to the crown at grey 64. The image model's
fine relief is not added to the fins, because the deep range magnified it
into blotches. Those are the vent's floor and crown on the 6.4 cm scale. Their
depths at 20 cm are set by the deep recess rule below.

Between the fins, the paint shows fine louvres, about 3.5 texels apart. They
are found with a smaller brightness test. A texel is a louvre when it is
more than 2 luma levels brighter than the paint blurred over 2 texels around
it. It must also lie in a bay, which is the part of the grate more than 1.5
texels from every fin and more than 2.5 texels inside the grate's edge.
Pieces of fewer than 6 texels are paint specks and are dropped. Each painted
louvre then becomes a straight bar along its main axis. The bar runs across
the whole bay it lies in, so all louvres end on the same clean line 1.5
texels short of the fins. Each bar gets a half-round profile across its
width, from the floor at grey 14 to a crown at grey 40. Their material is
the fins' material.

Fins and louvres are bare steel and the floor between them is dark machinery, with the
vent slats' values. The outer 3.5 texels of the grate are matte (R 232, G 0),
as a vent's collar is.

**The deep recess rule for labels 4 and 5 (2026-12-10, late evening).** David
found that the radiator fin bands on the central hull's front face did not
look 3D in `final-3k`. Those bands are label 4, charts #176 (the upper band)
and #184 (the lower band). At that point the grates and vents kept their
6.4 cm depth in metres at 20 cm. Their floors lay only 5.6 cm deep and the
fins rose 2.4 cm from them, while the trenches next to them go to 18 cm. The
bands are mostly seen head-on and in shadow, where parallax moves little, so
they need real depth and self-shadowing to read. Since then the 20 cm
conversion maps the 6.4 cm shape of a grate or vent onto a deeper range.

- The floor (grey 14 on the 6.4 cm scale) lies 15 cm deep, at grey 32. That is
  close to the trench floor's 18 cm.
- The fin and slat crowns (grey 64) lie 4 cm under the plate, at grey 102.
- A fin stands 11 cm above the floor. Seen at a slant, the fins hide the
  floor and cast self-shadows on it. From the louvre crowns (grey 40) to the
  fin crowns (grey 64), depths are linear, from 13 cm to 4 cm.
- The louvres rise only 2 cm above the floor at 20 cm. Between the floor
  (grey 14) and the louvre crowns (grey 40), depths are linear, from 15 cm to
  13 cm. When the louvres stood 5.7 cm above the floor, the step between
  louvre and floor showed as a strong parallax sawtooth along both sides of
  every fin. The normal map still has the louvres' full 6.4 cm shape, so
  they keep their shading.
- Above the crowns, up to the plate, the depth goes linearly from 4 cm to 0.
- The edge of every grate and vent gets the trench's straight wall. The edge
  lies on the recess's distance field smoothed over 2 texels. The wall drops
  from the plate to the crowns over 1.5 texels. Within 4 texels of the edge,
  nothing is deeper than that wall, so the rim is a straight drop and not a
  rounded shoulder. The recesses average far more than 3 cm deep, so the
  shader shades this edge as a wall.

The check was `final-3k-vents` against `final-3k`, rendered at 3840 × 2160 in
`hawk4k-paint/final-all`, with the comparison crops in
`hawk4k-paint/final-all/vents-compare/`. The extra view `front-vents`
(`-116 26.5 13.6 180 -3 30`) looks straight at both bands. In it the fins
stand out as round slats with shadowed gaps, and the louvres sit far behind
them. In the `hawk` view the bands are darker and deeper, but the change is
small at that distance. The new depth has one visible cost. Along the lower
band's bottom edge, the camera sees the new 15 cm wall from slightly above,
and the shader draws it as a darkened, blurred strip, as it does for trench
walls. The `hawk-close` view does not show the front grates, and in
`isl-front-high` the bands are too small to change visibly.

A second round, `final-3k-vents2` (`tsl-anchor-3k-vents2`), added the
louvre bars and the 2 cm louvre rise above. The crops of `final-3k`,
`final-3k-vents` and `final-3k-vents2` are stacked in
`hawk4k-paint/final-all/vents-compare/v2_*.jpg`. In them the upper band's
fins have clean straight edges. The round also tried a sloped lip on the
grates' edges, a slope from the plate to the fin crowns over 6 texels, gentle
enough to escape the shader's wall test. It made blobby artifacts along the
lower band and did not remove the smeared strip, so it was dropped. The
smeared strip along the lower band's bottom edge is still there. A texture
change cannot remove it without giving up the depth. Removing it would take
a change to the shader's wall shading.

A third round, `final-3k-vents3` (`tsl-anchor-3k-vents3`), removed most of
the strip with two changes.

- In the shader (the `hawk-paint` worktree, uncommitted), a wall hit used to
  read its colour where the view ray reaches the bottom of the 20 cm range.
  In a recess shallower than 20 cm, that point lies past the far wall, on the
  light plate beyond it. Now, when that point is shallower than the hit, the
  wall reads its colour 3 texels inside the recess from the wall's foot.
  Trench walls, whose far point stays inside the trench, read as before.
- In the height map, 62% of the grates' edge is also a chart's edge. The
  padding outside the chart used to take the grate's depth, so view rays from
  near the face's edge ran into the padding and showed its smeared fill
  colours. The padding next to a grate or a vent now stays at plate height
  (grey 128). A ray that runs off the chart then meets a wall at the chart's
  edge, which the shader shades as a dark wall. Trench padding is unchanged.

The lower band's bottom strip is now a dark wall with faint grey streaks at
its foot. The starboard mandible's trench looks the same in
`stbd-mandible-close`. The `hawk` view takes 19.1 ms a frame both before and
after (90 frames in 1,721 ms before, 1,722 ms after, headless at 3840 × 2160).
The crops are `hawk4k-paint/final-all/vents-compare/v3_*.jpg`.

`maps` applies this rule to the zone it builds. The `recesses` subcommand
applies it to a whole 20 cm height TGA whose grates and vents still have the
old depth, for zones that were built before the rule. It reads the old
6.4 cm grey back from the 20 cm grey, so its fins have steps of about 0.7 cm
where `maps` has smooth ones. It made `tsl-anchor-3k-vents` from
`tsl-anchor-3k`:

```
$HT recesses --height tsl-anchor-3k/override/per_eh1_h.tga --labels work/hawk-labels/labels_8192.png \
  --out tsl-anchor-3k-vents/override/per_eh1_h.tga
```

**Label 5 (vent).** The vents follow the deep recess rule above, with the
same depths as the grates.

**Label 6 (hatch).** A hatch is a plate with an outline seam. Its 2-texel
perimeter is always added to the hatch outline mask, as Step 3i did by hand
for chart #102. The outline is 2.2 cm deep (grey 114), which is the depth that
Step 3c fixed for hatch outlines on all zones. It is not the 3 cm of a panel
seam. A hatch keeps the orange roughness (R 84) that Step 3i gave it, and has
no clear coat, because the coat follows label 1 only.

**Label 7 (engine nozzle or exhaust).** The engine has no recess of its own
in the label map. Its shape comes from the mesh, so its height is the image
model's relief, measured around the median of each chart's engine texels.
The relief is squashed like the plate greebles to at most 1.25 cm either way,
and fades in over the 4 texels inside the label's edge. The material comes
from the paint. Within each chart, the lightest 10% of the engine's texels
are bare steel (R 86, G 232, the trench pipes' values). The darkest 10% are
soot (R 196, G 90, the trench floor's values). Texels in between are blended.
Grime pushes roughness to 244 and metal to 0. Engines have no clear coat.

**Label 8 (bare metal part).** The height follows the engine's rule. The
material is bare steel (R 86, G 232) everywhere, with grime pushing it to
R 244 and G 0. Bare metal has no clear coat.

The central hull top has labels 4 and 5, and no 6, 7 or 8. Its first build
(colour stage 5, a flat stand-in for the height stage, which was not stitched
yet) gave round fins on chart #176 that follow the painted fins, with a regular
row of louvres in every bay between them. On chart #184 the image model
painted pipes, a round housing and fins only at one end, and the maps follow
that paint. That chart is being repainted as fins. Labels 6, 7 and 8 are built
by the code but have not been seen on a zone yet. The first zone with them
(the rear hull, the nacelles or the landing gear) should check them on side-lit
normal crops.

### How the Rust output was checked

The starboard mandible's Step 3j was rebuilt both ways from the same inputs,
and the two outputs were compared texel by texel over the zone's rectangle of
1848 × 2768 texels:

- The colour TGA and the zone colour are identical.
- At most 71 texels per channel of the normal map differ, by one grey level.
- In the rm map, 7 texels of roughness differ by up to 7 levels and 2 texels
  of cavity by one level.
- One texel of the 20 cm height and 10 texels of the coat alpha differ by one
  level.
- Every number in the audit (joins before and after the weld, paint-boundary
  height and normal tilt) is the same.

`ingest` gives the same canvas as Python to within one level on PNG crops. On
the JPEG crops the image model returns, values differ by up to 4 levels (mean
0.017). The cause is the JPEG decoder, not the alignment or the blend.
`finalize` is byte-identical.

### What is still Python

The zone preparation (`prep_<zone>.py`, seam pairs and guides), the stitching
of the image model's height crops, the seam and hatch masks taken from stages
1 and 2, and the colour composite still run in each zone's Python script. They
should move into `hawk-tex` the next time one of them is changed.

## Zones up to height (2026-12-10)

Since the evening of 2026-12-10, a new zone gets only three image-model stages:
01 panels and seams, 02 hatches, plates and vents, and 03 greebles. Stages 04
(chips), 05 (grime and rust) and 06 (the greyscale height picture) are no longer
painted. The height is built by a rule in `hawk-tex` from stages 01 to 03 and their
masks. Chips and grime will be added later, in one pass over the whole ship.
David chose this after comparing the rules with the image model's stages on the
starboard mandible (`work/hawk-procedural/`, sheets in
`work/hawk-procedural/sheets/`).

### The command

One command takes a zone from its finished stage 03 to its maps in a game copy.
The game copy is made first, as always, with `/bin/cp -c -R` from the copy that
holds the latest zones, never with symlinks.

```
cd ~/perso/kjk-support/nar-shaddaa-slice
/bin/cp -c -R tsl-anchor-<previous> tsl-anchor-<new>
tools/hawk-tex/target/release/hawk-tex zone-height --zone work/hawk-anchor/<zone> \
  --base tsl-anchor-<previous>/override --out tsl-anchor-<new>/override --tag <zone>_<new>
```

The port mandible was built this way:

```
/bin/cp -c -R tsl-anchor-3l-pad tsl-anchor-3l
tools/hawk-tex/target/release/hawk-tex zone-height --zone work/hawk-anchor/port_mandible \
  --base tsl-anchor-3l-pad/override --out tsl-anchor-3l/override --tag port_3l
SIZE=3840x2160 OUT_DIR=hawk4k-ours ./hawk-compare.sh <views file> final-3l
```

The zone folder needs its meta (`*_meta.npz`), its label map
(`debug/*_labels_idx.png`, or `--labels`), the seam pairs in `debug/`, the three
stages and their masks (`masks/00_guide_3d_rect_seams.png` and the difference masks
of stages 02 and 03). The command does four things, in this order.

1. **The exact masks.** It writes `masks/01_exact_seams_only.png`,
   `masks/01_exact_rivets_only.png` and `masks/02_exact_hatch_outlines.png` with the
   rule of Step 3i, which each zone's Python composite used to apply. A seam or a
   rivet is a texel where stage 01 is more than 0.018 darker (OKLab lightness) than
   its paint's lightness smoothed over 9 texels, or a texel of the 3D seam guide.
   Nothing within 8 texels of a paint boundary counts, unless it is on the guide. A
   piece of 80 texels or more is a seam, and a piece of 8 to 79 texels is a rivet. A
   hatch outline is a texel that stage 02 changed and made more than 0.016 darker
   than its surroundings. If the three masks already exist, they are kept, unless
   `--remake-masks` is given.
2. **The height** (`stages/06_height_proc_8192.png`, on the 6.4 cm scale that
   `maps` reads). The rule is described below.
3. **The colour before the welds** (`stages/07_final_before_weld.png`). It is stage
   03 with the plate colours anchored to the approved nose, as in Step 3i. The
   trenches take stage 01's colour and the vents stage 02's.
4. **`maps`**, with the clear coat and the deep recess rule for grates and vents.
   The chips and grime masks are an empty mask (`masks/00_none.png`), so the
   roughness and metal map has no chips and no grime yet.

On the port mandible the whole command takes 5.2 seconds.

### The height rule

The image model paints every greeble with its light coming from the top left of
the texture. The rule reads the greebles' shape from that paint.

- It compares stage 03 with stage 02, in OKLab lightness. The difference is what
  the greebles added.
- A texel more than 0.03 darker is dark. A dark line up to 2 texels wide is a
  groove. A dark area 3 texels wide or more is a pocket, but only where it is more
  than 0.05 darker than its surroundings (the difference with a 6-texel blur taken
  away). A dark area 5 texels wide or more that fails this test is dropped. This
  keeps out the broad darker tone the image model sometimes paints over a whole
  plate, which made a blotchy patch in the normal map. Dark and light pieces under
  8 texels are paint specks and are dropped.
- A light line more than 0.025 lighter is a raised strip, such as a pipe or a
  conduit, with a half-round profile.
- The grooves cut the plate into pieces. A piece that does not reach the open plate
  outside the greebles is a cover plate or a bay. It is a raised plate when its
  top-left rim is lighter than its bottom-right rim, and a recessed bay in the
  opposite case. When the two rims are about equal, a piece as light as the plate
  is raised.
- Raised plates stand 4.5 mm proud and bays lie 4.5 mm deep. Pockets lie 8 mm
  deep, and grooves 3 to 4.5 mm. Raised strips rise 3 to 6 mm. `maps` then squashes
  all greeble relief to 1.25 cm at most.
- Inside trenches, the height follows stage 01's lightness, which `maps` uses only
  for the pipes' fine relief.

On the starboard mandible this rule picks the same raised or recessed direction as
the image model's height stage on 90% of the greeble texels, and the side-lit
normals look the same. Seams, hatch outlines, trenches, vents and grates keep the
rules of the sections above.

### What was compared on the starboard mandible

The rules for chips and grime were also built (`hawk-tex chips`, `grime` and
`compose`), but they are kept for the whole-ship pass and are not used per zone.

- **Chips.** They run along the plates' convex edges, seams and hatch rims, in
  dashes. A chip takes its width from the nearest point of its edge, so it is long
  along the edge and short across it, and it follows the edge round corners. Outer
  corners get wider chips. A seam, a hatch outline and every groove of the height
  stop a chip one texel short of the crease. The ship's convex edges are found from
  the mesh: each chart edge compares its face's normal with the face on the other
  side of the UV join.
- **Grime.** Streaks run down the ship's real down direction, found per chart from
  the mesh: the ship's down axis is projected onto the face and converted into the
  texture's direction. On faces that are nearly level, streaks run aft and are
  shorter. The image model ran its streaks down the texture instead, which is about
  90° wrong on charts 117, 125, 126 and 129. Close up, the image model's grime still
  looks richer, so the grime rule needs more work before the whole-ship pass.

The comparison is in `work/hawk-procedural/` (`run_stbd.sh`, `maps_stbd.sh`,
`sheets/`, `renders/`) and in the game copy `tsl-anchor-3k-proc`.

### Changes from the batch zones (2026-12-10)

- Engines (label 7) and bare metal parts (label 8) get relief from stage 03. A line
  more than 0.04 darker than its surroundings becomes a groove 4 mm deep. A line
  more than 0.04 lighter becomes a raised strip of 2 to 5 mm. Pieces under 8 texels
  are dropped.
- Trenches and vents now keep stage 03's paint, and the trench relief reads stage 03
  too. Step 3k took them from stages 01 and 02 only because stages 04 and 05 painted
  grime over them.
- A machinery bay floor needs stage 03 to have darkened the texel by more than 0.06.
  Otherwise a dark livery, like the nacelle's pipes, became one flat pit.
- The ramp's walking deck is label 3 in the atlas, but it is built as a bare metal
  part: `--labels work/hawk-anchor/ramp/debug/ramp_deck_as_part.png` (label 3 turned
  into 8). As a trench it became an 18 cm deep recess, and its grip ribs were lost
  where stage 03 is darker.

### For the whole-ship pass

- Until 2026-12-11 the starboard mandible was the Gemini build of Step 3j, with
  the image model's chips and grime in its colour. The paint fixes of
  2026-12-11 (`hawk-anchor/fixes/README.md`) made its chart 97 fully orange in
  stages 01 to 03, so it was rebuilt with `zone-height` like the port mandible.
  It now has stage 03's colour and the procedural height. Its join to the
  central hull underside went from 0.092 to 0.024 (mean OKLab difference after
  the weld).
- The central hull top is still the Gemini build of Step 3k. After the green
  vent on chart 185 was recoloured, only its maps were rebuilt, with
  `hawk-tex maps` from the fixed `07_final_before_weld.png` and tag
  `central_3l`. Its height is still the image model's stage 06.
- Since 2026-12-10 the remaining zones are built in place in `tsl-anchor-3l`.
  Before each zone, `tsl-anchor-3l-prev` is replaced by a clone of it, so the
  last good state can always be restored.

## Image quota

agy calls its image model with David's Google account (OAuth, consumer sign-in), through Google's Code Assist backend (`daily-cloudcode-pa.googleapis.com`). The images are not billed per image. They count against the account's Antigravity quota.

Google does not publish this quota. Its help text describes compute-based limits that refresh every 5 hours, up to a weekly limit. Users see only a percentage of the limit used, and Google changes the limits without notice.

What agy's logs showed (approximate, from two cutoffs):

- The window is 5 hours and starts at the first image. On 2026-12-09 the first Hawk image was at 22:10 UTC, and the reset came at 03:10 UTC.
- agy made 101 Nano Banana 3 images (`gemini-nano-banana-3`) before `QUOTA_EXHAUSTED` at 00:40 UTC on 2026-12-10. On 2026-12-07, during the skin work, it made 89 Nano Banana 2 images (`gemini-3.1-flash-image`) before the same error. That puts the allowance at roughly 90 to 100 images per window for both models.
- Calls sent too close together get `RATE_LIMIT_EXCEEDED` with a wait of under a second to about 45 seconds. Google sometimes has no capacity and returns `503 MODEL_CAPACITY_EXHAUSTED`.

What is not known:

- Whether the two models share one allowance. The quota error names the model, which hints at a count per model, but Google describes the limit as one compute budget. Nano Banana 3 costs half as much as Nano Banana 2 on the paid API ($0.0336 against $0.067 per 1K image), so if the budget is compute-based, a Nano Banana 3 image may use less of it.
- The test: the next time agy hits `QUOTA_EXHAUSTED` on Nano Banana 3, it makes one call to `gemini-3.1-flash-image`. If that call works, the pools are separate, and the older model can carry on when the newer one runs out, as long as its results match the style.

The rest of the hull needs an estimated 1,000 to 2,000 images, about 10 to 20 windows at the rate observed. On the paid Gemini API at the Nano Banana 3 rate, the same images would cost about $40 to $75, with no waiting for resets.

### Step 3i observations (2026-12-10)

- **Images used for `starboard mandible`**: **38 succeeded** (36 used across 6 crops × 6 stages + 1 Stage 3 `r0_c0` white-bay refinement + 1 discarded Stage 1 `r2_c1`). Never hit `QUOTA_EXHAUSTED`.
- **Server capacity outage vs quota**: Running 2 image calls in parallel frequently triggered `503 MODEL_CAPACITY_EXHAUSTED` on `gemini-nano-banana-3`; switching to strictly 1 call at a time reduced 503s sharply. Between 16:07 and 16:31 local time, `gemini-nano-banana-3` had a ~24-minute server-side capacity outage (`503 MODEL_CAPACITY_EXHAUSTED` and 10-minute `503 Deadline expired` timeouts) — this was a capacity outage, not the 5-hour quota, and recovered cleanly at 16:31.
- **Transient 1-hour OAuth expiry**: At 15:58–16:05 (~1 hour into the session), `generate_image` briefly returned `401 UNAUTHENTICATED` while text calls still succeeded; it self-recovered on the next call at 16:06.
- **Model selection limitation in `image-generator`**: During the 16:31 capacity outage we attempted to test `gemini-3.1-flash-image` on one Stage 6 height crop (`r0_c0`). The `image-generator` subagent's `generate_image` tool schema only exposes `Prompt`, `ImageName`, `ImagePaths`, and `AspectRatio` — it does **not** expose a `Model` parameter, so `gemini-3.1-flash-image` cannot be explicitly selected through that tool. The call ran on the default model (`gemini-nano-banana-3`, which had just regained capacity) and succeeded. Testing whether `gemini-3.1-flash-image` shares the quota pool will require either a `Model` parameter in `generate_image` or calling it through a different client when `QUOTA_EXHAUSTED` occurs.

## Eight zones painted with the paid Gemini API (2026-12-10)

On the evening of 2026-12-10, agy hit its image quota. The last eight zones were then painted up to stage 03 by a Claude conversation through the paid Gemini API, with the `banana` tool. These zones are the central hull underside, the rear hull underside, the rear hull top, the port nacelle, the starboard nacelle, the landing gear, the ramp and the small parts. Each zone got stages 01, 02 and 03 only. The height and the maps were built afterwards by the conversation kjk-5d with `hawk-tex zone-height`.

### How the images were made

- Every crop is one image from `gemini-nano-banana-3` at 1K (1024 × 1024). The input crop, which is the previous stage with the overlap of finished neighbours already filled in, is the only reference image. This is the same single-image edit that agy made, and Step 3i found that a second reference image leaks its paint into the result.
- The prompts are agy's prompts, word for word, with one change. The first line says "Edit the attached input image" instead of naming a file path. `scripts/banana_jobs.py` turns a zone's prompt files into banana job lines.
- Each pass of a stage is part of one `banana batch submit`, at half price. All the zones that were ready went into the same batch. A batch of 2 to 18 images took 3 to 4 minutes to come back.
- `scripts/hawk_queue.py` keeps every zone's stage and pass in `banana/queue.json`. Its `ingest` command runs `hawk-tex ingest` on every finished pass, prepares the next pass, and runs `hawk-tex finalize` at the end of a stage. A zone then waits for a look before its next stage starts (`approve`). `scripts/cycle.sh` runs one round: ingest, write the next jobs, submit.
- The six new zones were prepared with `scripts/prep_zone.py`. It is `prep_rear_hull_underside.py` made general: each zone's choices sit in its `prep_config.json`. These choices are the rectangle, the crop origins, the seam planes, the paint-boundary fixes and the fillet caps. `scripts/zone_stage_io.py` cuts the crops and writes the prompts for those zones. It pads a crop with the background colour when the zone is narrower or shorter than 1024 texels. The port nacelle is 824 texels wide, the small parts 656 and the ramp 896 tall.
- The pass order is the same for every zone. First come the crops in even rows and even columns, then even rows and odd columns, then odd rows and even columns, and then odd rows and odd columns. No two crops in one pass overlap, and every overlap band is filled before the crop that continues it.

### A fix in `hawk-tex ingest`

The ingest matches the tone of a new crop to the overlap that earlier crops already filled. It used every texel of the overlap. On the nacelles, the small parts and the ramp, the overlap was mostly pipes, engine metal or the dark deck. The match then shifted the whole crop's colour: the port nacelle's white plates turned pink and the ramp's deck turned purple. The tone match now reads only orange and white plate texels, and its shift is capped at 0.04 per channel. The stages already ingested were rebuilt from their saved crops (`hawk_queue.py replay`). The central hull underside and the rear hull underside did not change, because their overlaps are almost all plate.

### Colour corrections after a stage

Two light scripts correct the image model's colour where the labels say what the paint must be. They work only on a zone's own texels.

- `scripts/fix_tint.py` removes slow colour drift on the plates. For each paint, it blurs the plate colour over 30 texels inside its own label and pulls that blur to the zone's median colour of the paint. The texel detail is kept. With `noblot` left out, it also repaints in orange any pale patch on orange-labelled plate. With `trench` it also treats the trench label. With `chroma` it moves only the hue and leaves the lightness alone, which stage 03 needs: there, the dark equipment bays pull the blur down, and a lightness correction puts pale halos around them. It ran on stage 02 of the starboard nacelle, the landing gear and the rear hull top. It also ran on stage 03 of the starboard nacelle, and on stage 03 of the rear hull top with `chroma` and `trench`.
- `scripts/strip_orange.py` turns orange paint on white-labelled plate to the white plate's colour, keeping each texel's lightness. It ran on the ramp's stage 03.

Each script saves the stage it changes as `debug/<stage>_before_*.png`.

### Step 3m: central hull underside

agy had prepared this zone and painted stage 01 and five of the six stage 02 crops. The last stage 02 crop (`r1_c1`) and the six stage 03 crops were painted with the paid API, with agy's grid of 2 × 3 crops and its pass order. Stage 03 covers 26.5% of the plate. The zone took 7 images.

### Step 3n: rear hull underside

agy had prepared this zone, painted stage 01 and made two of the stage 02 crops (`r0_c0` and `r0_c2`). Those two were ingested from agy's folder. The other ten stage 02 crops and the twelve stage 03 crops were painted with the paid API, with agy's grid of 3 × 4 crops. Stage 03 covers 32.6% of the plate. Some of the dark equipment bays came out a little warm, a tan grey instead of a neutral grey. The zone took 22 images.

### Step 3o: rear hull top

The zone is 3056 × 3064 texels and is painted as 4 × 4 crops.

- The two orange arcs that follow the rim had wavy edges in the labels, about 10 texels off a true arc. In the ship's coordinates the arcs are two circles around the point F = -0.4 m, L = 0. Their radii are 8.595 m and 11.303 m, measured from the labels' boundary texels with a spread of 8 cm. Every white or orange texel within 0.35 m of either circle on the arc charts was set by the circle (`radial_bands` in `prep_config.json`, 37,368 texels). The boundaries now sit within 1.2 texels of the circles at the 95th percentile.
- An orange island on chart 279 was set to white, because the 2004 paint is white there.
- The hatch labels were ragged outlines with pieces of trench beside them. Each hatch is now its bounding rectangle, and the small trench pieces touching a hatch were merged into it. The guide fills each hatch with the plate colour that surrounds most of it.
- In stage 01, one crop painted a white plate across part of the long trench. That piece was repainted as trench with one `banana gen` and pasted back on the trench texels.
- In stages 01 and 02, the long vertical trench at the zone's right edge kept the guide's diagonal stripes on about 180,000 texels. Three `banana gen` calls repainted it as pipes, and the trench texels were pasted back.
- The image model painted an orange patch from the 2004 paint (9,628 texels on chart 259) as white plate, so the patch is now white in the labels too.
- All trench texels are the same in stages 01, 02 and 03, because `zone-height` takes the trench colour from stage 01.
- `fix_tint.py` ran on stage 02, and on stage 03 in hue-only mode (`chroma`), which also covers the trench. A first run on stage 03 that also moved lightness put pale halos around the dark equipment bays, so it was undone.
- Stage 03 covers 30.4% of the plate. The zone took 64 images. This includes the 4 images of a first stage 01 pass that was thrown away when the arcs and hatches were fixed.

### Step 3p: port nacelle

The zone is 824 × 3248 texels and is painted as one column of 4 crops. The 2004 orange and white boundary was already within a few texels of the 2004 paint. The engine charts (label 7) came out as gunmetal and olive thruster rings, a dark bore and a finned inner ring. The zone took 16 images.

### Step 3q: starboard nacelle

The zone is 2208 × 1104 texels and is painted as 2 × 3 crops. Its painting differs from the port nacelle's: the two share a style but are not copies. A pale wash on one hatch and across the orange of stage 02 was corrected with `fix_tint.py`. Stage 03 covers 41.6% of the plate. The zone took 20 images.

### Step 3r: landing gear

The zone is 2384 × 1200 texels and is painted as 2 × 3 crops. The struts and springs (label 8) came out as bare grey steel. Some white plates in stage 01 and 02 drifted green or blue, and `fix_tint.py` removed it before stage 03. The zone took 20 images.

### Step 3s: ramp

The zone is 2384 × 896 texels and is painted as one row of 3 crops. The first version was wrong, and David pointed it out. The ramp was covered in greebles, and most of its walking surface was white plate. The labels had made only part of the ramp's top face (chart 431) a dark deck and the rest white plate, so stage 03 put greebles where people walk.

The ramp was then redone as follows.

- Chart 431 is the ramp's top face, which faces the nose and tilts up. It is now label 3 in full. Chart 434 is the top of the foot plate, which faces up. It is now label 3 too.
- Two `banana gen` calls painted them as tread plate. Chart 431 is dark gunmetal tread with grip ribs across the ramp, which matches the 2004 paint, with a bolted border. Chart 434 is mid-grey tread. The tread was written into stages 01, 02 and 03.
- Stage 03 is the same as stage 02, so the ramp has no greebles. Its plates, which are the underside, the foot's underside and the side strips, keep only the stage 01 seams and the stage 02 flush hatches.
- A strip of conduits that the image model painted on the edge of chart 429 was painted over with plain plate.

kjk-5d builds both tread charts as bare metal parts, not as trenches 18 cm deep. The zone took 15 images.

### Step 3t: small parts

The zone is 656 × 3528 texels and is painted as one column of 4 crops. The fins are orange and white plate with trenches. The pipes along the side arms (label 8) came out as bare metal. The zone took 16 images.

### Cost

The eight zones used 180 images, which cost $4.44 on the paid API. Most were batch images at about $0.024 each. Eight were live images at about $0.05 each. Seven of them were fixes, and the eighth was the ramp's repainted stage 03 crop. The cost log is `~/.local/state/banana/cost.jsonl`. Other conversations use the same log, so the Hawk share is the lines whose output path contains `hawk-anchor`.

### Step 3u: fixes after David's underside review (2026-12-11)

David found four faults in the underside view (`under-port`) and the port mandible close-up (`port-mandible-close`). Each fault was found by ray-casting the game camera onto the mesh, so that every pixel names its chart and texel. The 2004 paint and the remaster were then sampled through the same view. Three faults were in the labels and one was in the paint.

- **The rear hull underside had no orange ring.** The 2004 paint has an orange ring on both sides of the underside, between 8.85 m and 11.303 m from the point F = -0.4 m, L = 0. That is the same centre as the rear hull top's arcs, and the same outer radius. The label step of 2026-12-09 had made the whole underside white plate, because its 2004 texels are shared with the top. David wants the ring as the remaster shows it, so it is now orange on 13 charts (714,567 texels). Its edges are exact circles.
- **The raised pipe runs under the central hull were white plate.** Charts 226, 227 and 233 on the port side, and 229, 230 and 231 on the starboard side, are dark pipe runs in the 2004 paint. They are now trench (label 3), 387,821 texels.
- **There was a white triangle in the port mandible's livery.** Half of chart 68 was labelled white, but the 2004 paint has the whole chart orange. Chart 68 and its starboard twin, chart 97, are now fully orange.
- **There was a green stripe on the central hull top.** The image model painted the vent on chart 185 green in stage 02. The 2004 paint has a dark slit there, and every other vent of the zone is neutral grey. The vent and the chart's other green texels keep their lightness and take the grey of the zone's other vents, in every stage from 01 to 07. No new image was needed.

Repainting the new orange began with a recolour. In Lab, each texel's offset from the zone's white median was moved onto the zone's orange median, so every seam, hatch and greeble stays in place. That recolour is what stages 01 and 02 use. For stage 03, the image model repainted the recoloured crops as the same terracotta enamel as the zone's other orange plates. Each crop was then tone-matched to the zone's orange. The new trench was given the 2004 pipes as a blurry guide, and the image model repainted them as crisp pipe runs. The same pipes are in stages 01, 02 and 03, because `zone-height` reads the trench colour from stage 01. Only the changed texels were pasted back. The fixes took 17 batch images ($0.42), so the Hawk's paid total is now $4.86. The scripts and the copies of every changed file are in `work/hawk-anchor/fixes/`. The remaster also shows tan strips on both sides of chart 185's slit, where our labels have white plate (chart 173). That was not changed.
