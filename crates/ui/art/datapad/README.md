# The datapad's body

This folder holds the source of the datapad that the graphics menu sits in
during play (https://github.com/kjk-engine/roadmap/issues/27). The datapad is
kjk's own art, drawn in the style of KOTOR's menu frames. It reuses no pixel
of the games.

- `frame3d.py` builds the datapad as a 3D model in Blender and renders it from
  straight above. It is the source. Every shape in it is a number or an outline
  near the top of the file.
- `datapad-frame-k1.png` and `datapad-frame-tsl.png` are the renders for a
  1080p window, in KOTOR 1's blue and KOTOR 2's brown. Each is 1162 by 1080
  pixels with a transparent background.
- `datapad-frame-model.blend` is the last model the script saved, for looking
  at it in Blender. The script does not read it.
- `reference/` shows the design the owner approved on 2026-12-05. The
  `in-game-*` pictures are the datapad with the menu in its screen. The
  `main-menu-*` pictures are the same menu as the main menu opens it, on
  KOTOR's own options page. `board.dc.html` is the canvas board that composed
  the in-game pictures. Its style rules give the exact screen effect.

## Rendering

The script needs Blender 5.3 or newer. It renders with Cycles.

```
blender -b -P frame3d.py -- GAME out.png [percent] [samples] [--save]
```

- `GAME` is `K1` or `TSL`.
- `percent` is the size of the picture, where 100 is the size for a 1080p
  window. 200 gives the picture for a 4K window.
- `samples` is the number of Cycles samples. The pictures here use 300.
- `--save` also writes the model next to the picture as a `.blend` file.

## The numbers a layout needs

All of these are in pixels of the 1080p picture.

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
