# The datapad's body

This folder holds the source of the datapad that the graphics menu sits in
during play (https://github.com/kjk-engine/roadmap/issues/27). The datapad is
kjk's own art, drawn in the style of KOTOR's menu frames. It reuses no pixel
of the games.

- `frame3d.py` builds the datapad as a 3D model in Blender and renders it from
  straight above. It is the source. Every shape in it is a number or an outline
  near the top of the file.
- `datapad-k1.png` and `datapad-tsl.png` are the renders the game ships, in
  KOTOR 1's blue and KOTOR 2's brown. They are rendered at 200%, so each is
  2324 by 2160 pixels with a transparent background. The game builds them in
  (`crates/ui/src/components/datapad.rs`) and resamples them to the window's
  height. The render draws the screen's opening black, and the game clears
  that opening when it reads the picture, so the menu shows through it.
- `datapad-frame-model.blend` is the last model the script saved, for looking
  at it in Blender. The script does not read it. No build reads it either:
  it is not built into the game and not packed with the `ui` crate.
- A mod can replace the body with its own render. It puts a picture named
  `kjk_datapad_body` in the game's override folder, drawn like these renders,
  with the screen's opening at the same place in proportion. The game clears
  the opening and resamples the picture to the window's height, as it does
  with its own. A mod can also replace the screen's other pictures by name:
  `kjk_datapad_tint`, `kjk_datapad_glare`, `kjk_datapad_edges` and
  `kjk_datapad_shadow`.
- The design the owner approved on 2026-12-05 is in the prototype's
  `tools/datapad-frame/reference/` folder, on the branch
  `prototype/graphics-menu`. The `in-game-*` pictures are the datapad with
  the menu in its screen. The `main-menu-*` pictures are the same menu as the
  main menu opens it, on KOTOR's own options page.

## Rendering

The script needs Blender 5.3 or newer. It renders with Cycles.

```
blender -b -P frame3d.py -- GAME out.png [percent] [samples] [--save]
```

- `GAME` is `K1` or `TSL`.
- `percent` is the size of the picture, where 100 is the size for a 1080p
  window. 200 gives the picture for a 4K window.
- `samples` is the number of Cycles samples. The pictures here use 300, at
  200%: `blender -b -P frame3d.py -- K1 datapad-k1.png 200 300`.
- `--save` also writes the model next to the picture as a `.blend` file.

## The numbers a layout needs

All of these are in pixels of a picture at 100%, for a 1080p window. The
layout `data/ui/layouts/graphics_datapad.toml` divides them by 1.5, because
its frame is 720 tall.

- The picture is 1162 wide and 1080 tall. The datapad is flush with the left,
  top and bottom edges of the window.
- The screen is the hole from x 110 to x 1066 and from y 64 to y 988. It is
  956 wide and 924 tall, and its corners are rounded with a radius of 44.
- The front face ends at x 1126. The 36 pixels to its right show the
  datapad's side wall.

## The screen effect

The effect lies over the whole screen, on top of the menu, and is cut to the
screen's rounded corners.

- A tint in the game's colour covers the screen. It is `rgba(58, 150, 255,
  0.085)` on KOTOR 1 and `rgba(46, 214, 164, 0.075)` on KOTOR 2.
- A scan line one pixel tall, black at 20%, repeats every 3 pixels.
- Each corner has a soft white glare. The two top glares are 10% white and
  the two bottom ones 7%.
- The screen darkens toward its edges, up to 35% black.
- The datapad throws a shadow to its right onto the game.
