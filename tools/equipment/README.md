# Remade garments

These programs remake the armors, robes and clothes of KOTOR 1 and 2 for the hero characters. Each garment has one file in `outfits/`.
The file holds outlines, thicknesses, materials and details. Everything else is made from it by the same programs for all garments.
Each program explains itself in its first lines. This page tells in which order they are used.

All results go to `tools/mpfb_mannequin/work_mpfb/equipment`, which git ignores. Files of the games and pictures made from them stay there.
`docs/EQUIPMENT-BUILD.md` describes the files that the game reads.

## Before you start

```bash
cd tools/equipment
export PYTHONUTF8=1 PYTHONPATH=.
PY=../mpfb_mannequin/work_mpfb/equipment/venv/Scripts/python.exe
Q=~/Tools/build-queue/gpuq.exe        # every heavy program goes through this queue
```

An outfit has a name such as `h_m`. The letter is the design and `m` or `f` is the gender. `python item_list.py` lists all looks of all
designs, and `python item_list.py open` lists the ones that are not finished.

## A new armor

1. Look at the original. `python originals.py k1 pmbhm pmbh01` unpacks the mesh and the texture. `$Q --gb 3 -- $PY charts.py k1 pmbhm m pmbh01`
   draws the original on our body and unrolls its trunk, arms, legs and feet into pictures with a measuring grid. Look at the texture
   itself as well. The painter of the original often drew parts that the mesh does not have.
   Then run `$PY finish.py h_01 --original`. It takes pictures of the original in Studio, with a head, from all sides and from close up.
   `$PY far.py pictures h_01 h_02 --original` does the same for many rows on Colab, see "Pictures on Google Colab".
   They decide what the neck, the hands and the feet look like. The mesh on our body is misleading at the neck, because its hidden
   end stands inside the head of the game. There it looks like a high collar or a white cone.
2. Write `outfits/<name>.json`. `outfits/h_m.json` is the best example. List the parts from the inside to the outside. Draw an outline
   for each plate, strap and box on its chart, in the numbers of the grid. `parts.py` describes the fields.
   Finish the man's file first. `$Q --gb 2 -- $PY transfer.py e_m e_f pfbem pfbe01` then drafts the woman's file. It bends the man's drawing until
   it lies on the woman's original. `transfer.py --draw e_f <folder>` shows the outlines over her original. Correct the small parts by hand.
   Check outlines that join two charts, such as armholes and straps from the hip to the thigh, with `$PY covers.py e_f out.png 0.17 1.3 0 0.3 0,0 180,0 --parts vest`.
   It draws them on the smoothed surface that the build uses, needs no graphics card and builds nothing.
   A woman's file can also have `"like": "<name of the man's file>"`. It then takes the parts from there, and only the outlines that differ are written again.
   The armors C, D and E have the same trousers, boots, gloves, belt and holster. These parts lie in `crew_man.json` and `crew_woman.json`, and their `"shared"` field holds the materials and the details.
   So a man's file of these armors begins with `"like": "crew_man"`, and a woman's file with `"like": ["<name of the man's file>", "crew_woman"]`.
   Clear shapes that are painted on the original become real parts when they stand out by more than 2 mm. Smaller ones
   become details of a look, such as grooves, slots, bolts and ribs. `maps.py` describes them.
3. Build it with `$PY rebuild.py <name>`. This one command runs all steps that are not up to date: `build.py` makes the fine form,
   `bind.py` ties it to the sliders and the bones, `light.py` makes three detail levels and the texture layout, `suit_folds.py` lays the
   suit of an armor in folds, `check.py` tests each
   level on more than 250 bodies and in every frame of 20 clips, `maps.py` paints, and `to_game.py` writes the files of the game.
   The logs are in `equipment/stamps/<name>`. `rebuild.py` takes one place in the queue for each garment by itself, so it is started
   without `$Q`. All steps run in one process, because loading the libraries takes longer than most steps.
   A change of the looks in an outfit file only starts the painting and the export.
   `$PY relief_test.py` tests that the game reads the normal maps in the way in which `maps.py` means them. It takes half a minute and needs no
   finished garment. Run it after a change of the normal maps in `canvas.py`, `maps.py`, `to_game.py` or the shader.
   While the form is still changing, `$PY check.py <name> quick 0,1,2` tests only the bodies and frames that were the worst in the last full test.
   The test also names parts that float in front of the part that they sit on, such as a buckle in front of its belt. It measures how far each
   stiff plate stands off the cloth or the skin below it. A garment fails when a plate stands off more than 20 mm in half of the frames, or more
   than 45 mm in any frame. `check.py <name> leaves` runs only these two parts of the test, which takes a minute or two. The numbers count
   only when the steps `bind`, `light`, `folds` and `guides` have run before.
   `check.py` draws on processor cores (`render_cpu.py`) and needs 1 GB of memory, so it runs without `$Q`. A full test takes two to four minutes.
   Two tests run at once on a computer, and further ones wait. Set `CUDA_VISIBLE_DEVICES=-1` for it, so that it leaves the graphics card alone.
4. Look at it. `$PY clay.py h_m out.jpg 0 1.3 0 0.9 0,5 180,15` draws the bare form in grey light, here 90 cm around the height of 1.3 m from the
   front and from the back. It needs no graphics card and shows dents and folds best. With `--frame "kneel 1.0000"` it draws the mesh of the game
   in this frame. `$Q --gb 3 -- $PY closeup.py h_m out.png -1 0 1.3 0 0.9` draws the fine form with its colours. `$PY overpaint.py views h_m k1_01`
   draws the finished garment and the original from the same six places.
   `$PY buried.py h_m 4` lists parts that come through a part which lies on them. It is a report without a limit, so look at each pair in a picture.
   `$PY folded.py e_f` lists the triangles of plates and other stiff parts that are folded over. It is also a report without a limit.
5. Compare every part with the original from all four sides, and correct the outlines until number, form, place and colour match.

## Clothing, pockets and belts of an armor

`outfits/g_m.json` is the example of an armor with a leather vest, trousers and many small parts. `parts.py` describes all fields.

- A vest, trousers or long cuffs have the kind `layer`. A layer lies on the suit and bends with the body. It is left out below hard
  plates by the same rule as the suit. A layer that goes over two charts gets its second outline in `also`.
- Pockets, flaps and pouches have the kind `pad`. A pad is soft and moves with the part that it lies on. `drape` lets a flap hang over
  the rounded edge of its pocket.
- A belt over several parts names them in `over` and gets a `taut`. It then goes straight over the gaps between them.
- The original often has a belt or a pocket as a bump in its mesh. A `zone` with a `fair` smooths the original there, so that the
  bump is not counted twice.
- Some originals have straps or bags as loose pieces around the clothes. `"loose": false` at the top of the file leaves these pieces out,
  so that the cloth below them is smooth. The outfit then makes them as parts.
- Some originals are torn on one side, or their two halves differ by up to 3 cm. `"mirror": "right"` at the top of the file uses the
  right half for both sides of the body, and `"mirror": "left"` uses the left half.
- Many originals fold over themselves at a hem, in the crotch or below a shoulder pad. Black patches or a torn scrap of cloth are seen
  there. `"patch_folds": true` at the top of the file puts new cloth over these places. New garments should say it.
- The female armors of both games have their legs 1.5 to 2.5 cm farther out than our woman, and her trousers then get too wide.
  `"centre_legs": true` at the top of the file moves the legs of the original until they stand around our legs. Do not use it with a
  skirt that lies over both legs, because the skirt would get wider.
- A detail with `inset` follows the edge of its part, which suits stitches along a seam and a groove along a rim.

## The edge of a hard part

- Every `plate` and every `box` has a crisp edge. From the outside inward come a straight wall, a flat slope of 45 degrees, and the flat
  face. `round` is the width of the slope in millimetres. It is never more than 2.5 mm, and at least 60 % of the thickness stays as wall.
- A hard part with a `lift` of 1 mm or more ends above the cloth, and a dark gap shows below its wall. A plate looks best with a
  `lift` of 2 to 3 mm and a `thick` of 5 to 6 mm.
- `"edge": "round"` gives a hard part a round edge. `"edge": "crisp"` gives a soft part the crisp edge, which suits a belt of thick leather.
- `stiff` draws a hard part as a sheet with few bends, so that the muscles of the original do not show in it. The part moves by about this
  many millimetres for that. `"stiff": 0` keeps the form of the original.
- Two hard parts that lie beside each other keep a gap of `apart` millimetres, which is 3.5 by itself. Let their outlines touch or overlap by
  up to 12 mm. Do not name such a neighbour in `over`, because `over` lays one part on top of the other.
- `sides` in `light.py` gives the wall, the slope and the face a direction of their own at the corners between them. A point at such a corner
  has one copy for each side in the first two levels, and the number of triangles stays the same. With one common direction the light
  would run softly over the edge as on clay, and the normal map is too coarse to correct that. The game also uses these directions for its
  shadows, so a wrong direction shows as a dark dent in a flat plate. The largest triangle at a corner collects all triangles that look nearly
  the same way, and the others form sides of their own.
- Only the first level shows the gap below a plate. The second level has a wall that goes straight into the cloth, and the third level has no
  slope either. `merge`, `foot` and `flat` in `parts.npz` tell `light.py` which points stand for others there.

## Soft clothes and carried things

`outfits/bl_m.json` is the example for trousers, a vest, a backpack and straps. `outfits/b_m.json` is the example for a tunic with a skirt.

- A part of the kind `solid` is a thing with a form of its own, such as a backpack, a rolled blanket, a canister or a metal ring. The head
  of `solids.py` describes its fields.
- A `zone` with a `form` gives the body a smooth ground of its own there. `form` lists places along the chart with the distance from the skin
  in millimetres. The clothes then do not follow the pockets and the torn places of the original.
  A zone must not end on a foot, because the cloth folds over itself there and leaves a cleft beside the arch. Give the shin a zone down to
  130 and the whole foot a second one on the chart `boot`, as `base_foot` in `outfits/bm_f.json` does.
- A part that one can look into needs an inner side, such as a jacket, a vest or the upper end of a boot. `"inside": 55` makes one that is
  55 mm deep. Without it, skin shows at the upper end of a boot when the knee bends.
- A collar that names `tunic` in `over` lies on the tunic and rises to the neck behind it. `soft` says how far the corners of its
  outline are rounded, in steps of 1.2 degrees around the neck. The usual value is 4, and 1.2 keeps a pointed collar pointed.
- The details `step`, `paint`, `slot` and `ribs` can follow a `line`. `width` then says how wide they are in millimetres.
- `suit_folds` makes the folds of trousers and sleeves. `{"seconds": 0.9, "loose": 2.3}` gives cloth that hangs loosely.
  `{"soft": 22}` evens out the places where the cloth folds over itself, over 22 millimetres. A height cannot show such a fold. Without the
  entry it becomes a hard edge, such as above the elbow of a wide sleeve.
  `{"tilt": 20}` lets no fold stand steeper than about 20 degrees. A steep side of a fold turns away from the light, so on cloth that sits
  close it looks like a dark stripe. Wide sleeves can have about 24, trousers 5 to 20 and a tight shirt about 11.
  `loose` and `tilt` can also have a number for each limb, such as `{"tilt": {"trunk": 11, "thigh": 5, "shin": 5}}`.
  `{"inside": 4}` holds the cloth where it lies 4 mm or more inside the body. An original with an open armhole needs it, because the cover of
  the hole lies deep in the armpit, and the folds would push it out in patches.
- In the smallest mesh the suit lies 11 mm lower near plates, pads and layers, so that it stays below them. Where no such part is near, it
  lies 3 mm lower, so that legs and arms keep their width there. `open_cloth` in `light.py` does this.

## Rules that every garment keeps

- At most 0.1 % of the covered skin shows on any body and in any frame, at all three levels. This limit is never made wider.
- A plate moves, turns and grows along its own axes. It never bends, and it never grows by more than 25 %.
- 20,000 to 35,000 triangles at the first level, 6,000 to 10,000 at the second and 1,500 to 2,500 at the third.
- At most 4 bones for each point and 16 for each mesh.
- A fault is corrected in the program that causes it, and not for one garment alone. After such a change `rebuild.py` runs for all garments.
- Clothes are never made by pushing the skin of the body outward.

## When skin shows

At the second and the third level the game moves the skin below a garment 4 and 8 mm inward, because flat triangles would cut through each
other. The test does the same. The rule is `Tuck` in `crates/character_gen/src/dressing.rs`, and `TUCK` in `check.py` has the same numbers.

`check.py` prints the worst bodies and frames. These are the usual causes and cures.

- Two plates leave each other at a joint, and there is no suit between them. The suit is left out below a plate only where the edge of
  the plate is far enough away. That distance is `HIDE`, which is 14 mm, plus the way that the suit slides below the plate in the clips.
  `slides` in `build.py` measures this way, and `SLIDE` limits it to 60 mm.
- A plate lifts off when the body moves, such as a shoulder plate when the arm goes up, and a camera looks under it. `"open": true` on this
  plate keeps the suit whole below it, and the suit then moves with the body and not with the plate. The plate also needs a complete inner
  side, so give it `"inside": 200`. Otherwise one looks at the back of its outer side, where the game draws nothing.
  Where the suit would come out through such a plate, it still gets a part of the plate's movement, see the next rule.
- Cloth comes out through a plate when the body bends. `stay_below` in `bind.py` gives the cloth a part of the plate's movement, up to
  1.5 cm. Below a plate that is mounted on a layer of clothing with `on_top_of` it is up to 3.5 cm. Far below a plate nobody sees the
  cloth, so there it may go along further. It gets 4 mm more for each millimetre between the point and the nearest place that no plate
  covers, and the first centimetre does not count.
  A boot below a greave follows the same rule, or its upper end comes out at the back of the greave when the foot points down.
- The hidden edge of one layer comes through the layer above it. `lie_together` in `bind.py` gives the hidden edge the movement of the
  part above it, up to 2.5 cm below that part. This share runs out over 2 cm, so what can be seen keeps its own movement. It works on
  garments without loose cloth. Robes and tunics have `cinch` for the cloth below a belt, for the bones and for the sliders.
- A long triangle of a smaller mesh lies across a joint and turns over when the joint bends. The simplifier in `light.py` keeps triangles where the weights of
  the bones change. At the second and the third level it looks at the weights of each part alone (`patterns_of_parts`), so that small joints such as the toes count too.
  A joint counts by how far its bones move apart in the clips (`places`), so that the twist of the forearm does not take triangles from other places.
- The sole of a boot shows a hole from below while the foot rolls off, or the suit comes out through it at the toes. A long triangle of a smaller mesh cut straight
  across the ball of the foot. The weights change evenly there, so the patterns do not see the bend. `bends` in `light.py` measures the bend of the soles in the clips
  and gives it to the simplifier for both smaller meshes.
- The suit of an armor lies only 2 to 3 mm below a boot or below the top of a skirt, and in the middle mesh a corner of the one can cut through the other. `stay_inside` in `light.py`
  follows the hidden places of the suit through the clips and moves them up to 5 mm inward where they would come through. They always stay above the skin. The test names this fault as inner layers.
  `all_inside` does the same for every other soft part in the largest mesh, such as a vest below a back plate or trousers below a pad at the hip. Only the parts that lie above count,
  and corners of triangles that can be seen stay where they are. The outside of a part alone decides what lies above it. The inner side of a boot looks at the foot, and with
  its corners in the count the sole did not lie on the boot. `below_all` does the same for the suit in the smallest mesh, whose points have a depth of their own (`low2`).
- The suit of an armor folds over in the armpit of a raised arm. With the helper bones of the new bodies a point there hangs on up to nine bones, and the game
  allows four. `strongest` takes the share of the fifth bone from all others, which moved such points by up to 72 mm. `four_bones` in `bind.py` leaves out the bones
  that the others can replace best in the clips, and gives the rest the shares that keep the point on its way. It works on the soft parts of all garments.
  In robes it takes 4 to 6 minutes. A stiff plate has the same bones everywhere and still uses `strongest`.
- A jacket or a vest hangs away from the body, and the long triangles of its light meshes cut into the shirt below when the back bends.
  `"bends": 3` on the part keeps about three times as many triangles where it bends, in the two smaller meshes. `"bends": [3, 1]` does so only
  in the first of them. `"below": 5` lets the suit lie 5 mm deeper below the part in the smallest mesh, where nobody sees it.
- A back plate with `bends` and the vest below it came through each other in the middle mesh, although the plate had enough triangles. The weights change evenly between the pelvis and the chest, so
  `bends` in the outfit file sees no bend there. When a part with `bends` lies on a soft part that has none of its own, both now follow the bend that they make in the clips, as soles do.
  One of the two alone does not help. A `"bends": 1` on the lower part turns this off.
- A layer of a robe folds over itself at a joint because its points take the weights of different places of the skin. `"loose": [4, 60]` on
  the layer evens out its weights over 4 times the distance from the skin, and over 60 mm at most.
- A camera that looks up between the belt and the belly sees the skin behind the hem of a tunic. `"hem_inner": 30` on the tunic makes 30 mm
  of its inner side at the hem. `"hem_inner": [100, 220]` makes only the strip from 100 mm to 220 mm above the belt.
  Nobody sees the cloth right above the belt from the inside, and that cloth folds over when the body twists.
  `"lining": true` on the tunic adds a sheet behind the belt that joins the hem to the trousers. It closes the gap for a camera near the floor.
- A stiff part that belongs to one bone takes it with `bone`. The field names the bone of the left side, and the right part of a pair takes the
  bone on its own side. The shin pad of the armor G has `"bone": "lshin_g"`, so it does not turn with the knee.
- Spots of a plate show on the thin panel that lies on it. `pressed` in `light.py` lowers the plate below the panel by 2.5 mm.
- A neck that bends comes through a scarf. A `cloth` with a `snug` lies on the skin. `ride` in `bind.py` gives it the weights with which it
  stays above the skin in the clips. In the smallest mesh `rim_points` in `light.py` keeps enough points at the openings, and `off_skin`
  moves them up to 8 mm outward where skin would still come through.
- A scarf or a collar goes up to the chin. The mesh of the original misleads at the neck, because its upper end stands inside the head.
  `$PY finish.py g_01 --original` takes pictures of the original with a head. Draw the collar as it is there.
- The outline of a plate ends in the middle of a joint. Move it to where the original ends, or a few millimetres off the bend.
- A plate over a joint that bends far stands off like an open hoop, such as a knee guard on a bent knee. `"joint": 0` on this plate gives it a
  helper joint between the bones around it (`joints.py`). The helper joint turns by the share of each bone and keeps the size of the plate. The
  number says how many millimetres its fixed place lies below the middle of the plate. The parts that sit on the plate follow it.
  A plate on a soft part, such as a slide on a strap, gets such a joint by itself when less than 60 % of the skin below it hangs on the plate's own bones
  (`JOINED`). It could not follow both the pelvis and the thigh otherwise, and it stood off the strap by up to 44 mm.
  The game and Studio work out the helper joint in each frame, and `docs/EQUIPMENT-BUILD.md` describes how the files hold it.
- The body comes out through the lower end of a plate, or the plate stands far off the body. The plate then goes with the wrong bone. `best_bone` in `bind.py`
  takes the bone that follows the skin best, or another one when the body stays clearly closer below the plate with it (`gaps`). A shoulder plate went with
  the shoulder joint, and a raised arm came out below it. `"hang"` in an outfit file asks for fixed shares of bones. Shares from the time before the helper bones often name a limb
  bone that carries hardly any skin any more, such as `lbicep_g`. `carried` then gives the share to the helper bone of the limb that fits best, such as `lhlp_upper0_g`.
- A hand, a forearm or a sleeve goes into the belt, the tunic or the hip in calm clips, because the clothes are thicker than those of the
  games. `"arms_out": 4` in the outfit file turns the upper arms outward by 4 degrees while the outfit is worn (`arms_out.py`). The game and
  Studio use the same rule (`crates/character_gen/src/arms_out.rs`). `$PY arms_out.py` compares the two, and has to run after a change of either.
- The skin of an armpit or a groin comes through the suit. `out_of_skin` in `build.py` lifts the suit, and `unfold` smooths folds.

## Lines, screws, seams and folds

One dot of the colour texture covers about 1.2 mm of a garment, so a painted line always looks soft. These four things look sharp anyway.

- **Panel gaps, slots and screws** are the details `groove`, `slot` and `bolt`. The texture does not hold their picture. It holds how far
  each dot is from the nearest edge, and the game draws the bevel, the wall and the dark ground from that. `fine_gaps` in
  `docs/TEXTURE-MAPS.md` describes it. A gap is at least 2.4 mm wide. The two smaller detail levels only have a painted line.
- **Seams** are the detail `seam`. It lays a flat strip of doubled cloth with a line of stitches along both sides. Give a suit seams where a
  tailor would sew it, which is down the sides, down the back, around the waist, along the sleeves and along the trousers.
- **Folds of the suit** come from the cloth simulation in `suit_folds.py`. The field `suit_folds` of an outfit file changes them.
  `$Q --gb 0 -- $PY suit_folds.py h_m out.png` draws them alone.
- **Threads, leather grain and scratches** are drawn by the game over the texture. The field `fine` of a look changes them, for example
  `"fine": {"fine_weave_mm": 1.1}` for a coarser cloth.

White or pale plates show every fault. Their colour stays even, and only their shine is uneven. The materials do this by themselves.
The field `painted` of a look says how much of a painter's work is laid over the materials, from 0 to 1. The usual value is 0.45. Close
to a border between two materials the painting is always left out, because a painter never meets the border exactly.

## Paint

The materials in `materials.py` paint metal, leather, rubber, cloth and wear without any picture. After that a painter works over
pictures of the finished mesh. A painter works only on a garment that has passed its tests.

1. `$Q --gb 3 -- $PY overpaint.py views h_m k1_01` draws six square pictures into `build/h_m/paint`. They show the upper and the lower
   half from the front, from the back and from both sides. The garment looks new in them, because a painter keeps every scratch that is
   already there. Each picture has a partner with the name `_original`, which shows the original from the same place.
2. The painter paints over each picture, with the original as a reference, and saves it as `front_top_painted.png` and so on. The painter
   adds chipped paint, scratches, stains, seams and the grain of the cloth. Outlines, light and frame stay as they are.
3. `$Q --gb 3 -- $PY overpaint.py back h_m` brings the painted detail onto the garment. The next `rebuild.py h_m` uses it. Where no
   picture shows the surface, the wear of `materials.py` stays.
4. Look at the garment in Studio from 1 metre away. Repaint a picture when an edge has moved, or when light was painted.

The paintings survive a change of the body or of an outline. Run only step 3 again after such a change.

Loose clothes of cloth use the material `woven` from `worn.py` (`"like": "woven"`). The older `cloth` paints bundles of threads that are 1.6 mm
wide, and from 1 metre they look like a net. `woven` leaves the threads to the game and has creases in the relief instead of painted shade.
The heads of `worn.py` and `cut.py` describe all fields. These are the important ones.

- `"fine": {"fine_coarse_mm": 0.65, "fine_weave_mm": 0.5}` in the first look says how thick the threads are that the game draws. Fine wool and
  linen have 0.4 to 0.7 mm. Without the field a coarse cloth has threads of 1.6 mm.
- `cut` at the top of the outfit file says which way the threads of each panel run, and which layers show their sewn seams. After a
  change of `cut` the texture has another layout. Run `light.py`, `guides.py` for hanging cloth, and `overpaint.py back` for painted looks again.
- `creases` in a material of the kind `woven` says how high the wide creases are, and the usual value is 1. A garment whose shape has these
  folds already takes `"creases": 0, "thin": 1`, which leaves only creases of about 5 mm.
- `"thin": 1` also works on the suit below other clothes.
- `use` in a look says how much the garment has been worn. Without it nothing is worn.

A material in an outfit file can have these numbers for its wear.

- `wear` says how much paint has come off and how many scratches there are. The usual value is 0.5.
- `dirt` says how much dirt lies in hollows, along the edges of plates and on the lower legs. The usual value is 1.
- `least_light` is for the other looks. `looks.py` makes a colour at most this much darker than the original texture. The usual value is 0.8.
- `grain` says how strong the fine creases of leather are. The usual value is 1, and smooth leather has less, such as 0.4.
- `stained` covers whole faces of hard plates with dull grey and brown patches of 1 to 6 centimetres, with more of them on the legs.
  The usual value is 0, which gives clean faces. H1 has 1 on its white plates, because the plates of its original are stained like that.
  Compare the median brightness of the plates with the original before you change the colour of a plate.
- `rubbed` from 0 to 1 gives old paint pale edges, torn pale patches and long scratches. `rubbed_colour` is the colour of the pale places.
  The backpack of the soldier (BL) has 0.75.
- `faded` from 0 to 1 makes cloth and leather paler where the sun and long wear reach them. These places are the thighs, the
  seat, the shoulders and the upper back. `faded_colour` is the colour of worn places. `seat` from 0 to 1 makes the seat paler than the
  rest. The trousers of the scoundrel (BS) have 0.8 for the man and 0.7 for the woman.
- Gloves have seams with stitches, creases at the joints and worn knuckles (`glove_lines.py` finds their places from the bones of the hand). `seams`
  says how strong all of this is. The usual value is 1, and with 0 the glove is plain thin leather. `thread` is the colour of the stitches.
- `creases` adds fine creases where the body bends, for cloth that sits close. A usual value is 1, and the denim of the scout (BM) has 1.5.
  On leather it gives a jacket the creases of years. They fan out from the armpits over the chest and the back, and they wind along the
  sleeves. The red suede jacket of the scoundrel (BS) has 1.
- `crests` says how much lighter the crests of large folds are painted. The usual value is 1. A small value such as 0.2 keeps large folds
  from looking like painted stripes.
- `threads` says how strongly the bundles of threads differ from each other. The usual value is 1, and denim has 3 to 4.
- `dyed` from 0 to 1 keeps trousers darker where nothing rubs them. These places are the crotch, the sides of the legs, the backs of the
  knees and the cloth below the belt. It works well together with `faded`.
- `clouds` from 0 to 1 gives leather large soft dark clouds, about 15 cm wide. The red jacket of the scoundrel (BS) has them.
- `soiled` from 0 to 1 rubs brown earth into the knees and shins of trousers.
- `dry` is the colour of the pale places of `stains` on leather. Leather with a strong colour, such as a red jacket, turns grey there without it.

## The other looks of a design

Somebody writes the first look of a design by hand, with its materials and details. The other looks have the same parts in other colours,
with other stripes, signs and panel lines. Nobody writes these down.

1. `looks.py h_m` reads the colour of each part from the original textures and writes `outfits/looks/h_m.json` with one entry for each
   look. A small strap or patch that is sewn on a part changes its colour as much as the original does around this place. The colour of a
   narrow strap can come out wrong, because it is hard to find in a texture. `"colour_of": "belt"` on the strap then gives it the colour that the belt has in each look. `rebuild.py` runs it by itself when the list of all items has more looks than the outfit file. Its step has the name `looks`. The first look can have four more fields that correct what the tool reads: `colour_of`, `by_hand`, `always` and
   `others`. The top of `looks.py` describes them, and `outfits/f_m.json` uses all of them.
2. `$Q --gb 3 -- $PY overpaint.py views h_m k1_02` draws the six pictures of one look into `build/h_m/paint/k1_02`.
3. The painter paints the pattern of the original onto our plates, and the wear with it. The brief for the painter is
   `equipment/pictures/LOOK.md`. The hard plates take their whole colour from the painting. Cloth keeps its weave and its colour, and takes
   only what is painted on it. On dark paint most of the light in a picture is shine. So the tool also measures how much light a painted
   line adds, and divides it by the light of the lamps of `render.py`. Without that, gold lines on black plates were almost lost.
   A painter adds a little light to the folds of plain cloth, so the tool weakens wide changes on it. Mottled leather and prints have much
   stronger changes. The tool measures them on each soft part and takes such a pattern whole (`patterned`).
4. `$PY rebuild.py h_m h_f` brings the painting onto both garments and writes the files of the game.

The colours of a look may change after its pictures were painted, for example when `looks.py` reads a strap better. The tool compares the
pictures below the paintings with the colours of today and finds such parts (`older`). There it takes the colour of the painting and not a
factor on a colour that no longer exists. When the painter gave a part of one colour another hue, that hue wins (`another_hue`). Each sewn
stripe has a colour of its own in `outfits/looks`, such as `arm_piping/yellow_stripe`.

A painter sometimes gives one part a wrong colour in one of the pictures. The field `unpainted_in` in the first look of the outfit file then
names the look and the parts that keep their own material there. A name with a stroke, such as `vest/piping`, means one material on one part.
The colour of such a part can be written down in `by_hand`:

    "unpainted_in": {"k1_02": ["suit", "upper_suit", "vest/piping"]},
    "by_hand": {"k1_02": {"vest/piping": [0.48, 0.33, 0.13]}}

A dot of the mesh that lies more than 3 mm below another part in a picture takes nothing from this picture. A plate lies only a few
millimetres above the leather, and without this rule its colour came out on the leather beside it.

A detail with the field `looks`, such as `"looks": ["k1_02", "k1_07"]`, is only drawn in these looks. The belt that runs over the front panel
of the woman's E uses it, because only four of the ten originals have a belt there.

Some looks have lamps, such as the blue tubes on the chest of C look 7. The field `lights` in the first look of the outfit file names the
look, the parts with lamps and the colour of the light. Bright dots with this hue on these parts then glow in their painted colour:

    "lights": {"k1_07": {"in": ["chest_flap", "vest", "back_pad"], "glow": [0.2, 0.7, 1.0]}}

No picture shows the inner side of a shin or of a forearm. There the tool continues the painted pattern of the plate, turned around like
a cloth that is folded back.

One set of pictures serves the man and the woman, because the games paint the same pattern on both. `overpaint.py` moves the painted dots
from one body to the other, and then moves and stretches each part until its edges lie on the same part of the other garment. When a
garment has pictures of its own for a look, it uses those. The two bodies can have different fields of colour on the same plate, such as a
stripe on the man's chest that the woman does not have. So the painting brings the plain colours that it was painted on along with it, and
only the usual colour of each plate comes from the body that receives it. When the legs of a look only have other colours, the painter can leave out the
pictures `front_low`, `back_low` and `sides_low`.

Some looks only have other colours and no other pattern, as most robes do. The field `"only_colours"` of the outfit file names them, such as
`["tsl_02", "tsl_03"]`, or it is `"all"`. Such a look needs no painter. It takes the painted wear of the first look.

A look that nobody has painted yet does not go into the game, so its item keeps the model of the original.

## Robes and loose cloth

`cloth_layers.py` builds garments of cloth, `drape.py` lays the cloth in folds, and `guides.py` makes the sheets that move in the game.
`outfits/i_m.json` is the example.

A long flat triangle of moving cloth cuts into a knee or into the seat, although its corners lie outside of the body. So the largest light
mesh of a robe gets no edge longer than 34.5 mm in the parts whose names begin with `skirt`, `coat` or `shawl`. `even.py` does this, and
`budget.py` calls it for the outfits with the field `worth`. The mesh keeps its number of triangles, because short triangles may be wider than
long ones. The parts that do not hang are simplified as before. `budget.py` compares the result with a mesh with long triangles. When the
garment would lose more than 5 % more of its form, or when the light on more than 3 % of a part would get dents, the mesh keeps its long
triangles. The step `light` prints what was taken. Robes B and I have 34.5 mm. Robes N, I2 and J keep their long triangles because of their
long folds and narrow pleats.

Where long edges are left, as in robes N, I2 and J and in the scales of M and M2, `to_game.py` calls `shorter.py`. This program puts a new point in the
middle of every edge of the moving cloth that is longer than 35 mm. The outfit must not have more than 35,000 triangles at the largest level.
If it would have more, the program tries 40 mm, 45 mm and so on, and prints the length that fits.
A lower number in the field `largest` of the outfit file leaves more room for these points. `light.npz`, the texture layout and the pictures
stay as they are. `python shorter.py i_m` proves for a finished garment that its form at rest, its picture, its bones and its sliders stay the
same, and that no gap opens. This command writes no file.

The light meshes of a layer may lose too much form at a joint, so that the cloth gets thin over a bent knee and the empty skin below it counts
as a hole. A part with the same name as the layer can ask for a more exact form there. It has the kind `cloth`, `"form": "layer"`, a limb in
`on`, and the field `worth`. The usual value is 1, and a smaller value keeps more triangles in that layer. This part draws nothing itself.
`trousers` in `outfits/b_f.json` has the value 0.35.

`$PY far_cloth.py i_f --mod <mod folder> --fps 30 --json out.json` tests the moving cloth on a Colab machine without a graphics card, so a trial does not
wait for the processor of this PC. It plays all 21 clips of `cloth_clips.json`, or the ones after `--clips`, and writes the same table and the same
JSON file as `cloth-check`. All 21 clips at 30 pictures per second take about 1.5 minutes when the machine is free. The machine
has to be started before with `far.py up <name> --gpu none`, and `--session` names it. Several trials may run at the same time, and they leave half
of the cores to the garments that are built there. The time for a picture is not measured there, because its limit belongs to this PC. So a
finished garment still needs `cloth_check.py` here.

## A finished look

`$PY finish.py h_01` writes `equipment/finished/h_01/numbers.json` and `sheet.png`, which shows the original and the remade garment from
four sides and from close up. Somebody who did not work on it judges the look, and `--verdict "words"` writes the judgment down.
`$PY play.py` puts all finished garments and weapons into one mod for each game.

## Building on Google Colab

`far.py` builds and tests garments on a machine of Google Colab with a graphics card. Use it when the job queue of this PC is full, or when
several garments have to be built again. The machine belongs to the owner's Colab account and costs compute units until it is stopped.
Read the skill `kjk-colab` before the first use, because `far.py` uses the sign-ins of that skill. It is started without `$Q`.

```bash
$PY far.py up mac-gear-1-gpu                 # starts a machine and gives it the shared files, which takes about two minutes
$PY far.py rebuild h_m h_f g_m g_f           # builds these garments there and brings the results back
$PY far.py status                            # shows the running machines and the compute units that are left
$PY far.py down mac-gear-1-gpu               # stops the machine
```

`rebuild` sends the files that have changed, runs `rebuild.py` on the machine, and shows its output here. Each garment comes back as soon as it is
finished. After that `rebuild.py --show` finds nothing to do on this PC. A garment that was built on this PC does not start again on Colab either.
`rebuild --all` runs every step again.

The owner's account allows one machine with a graphics card at a time, and another computer of the owner may take that place as soon as it is
free. So never stop the machine to get a larger one, unless you can do without any machine for some hours.
`$PY far.py up mac-gear-cpu --gpu none` starts a machine that has only processor cores. It can run beside the one with a graphics card, and it
costs about an eighth. It suits small jobs with `far.py try`, and the steps from `build` to `check`. `far.py` leaves out the painting steps there, and
`rebuild.py` does them on this PC.
The account allows three machines of all kinds at the same time.

This PC and the machines on Colab round numbers differently. A garment whose steps `build`, `bind` and `light` ran on the other kind of
computer therefore counts as changed, and all later steps run again. So these steps of finished garments always run on Colab, on the machine
with the graphics card.

The step `cloth` also measures the time for a picture, so it only runs on this PC. `far_cloth.py` tests trials on Colab, see "Robes and loose cloth".
`rebuild` names the garments that still need it at the end, and
`$PY rebuild.py <garments>` runs it. With `rebuild --cloth`, `far.py` starts this test itself and waits for it.

While a garment is on Colab, `rebuild.py` waits here until its results are back. Do not edit the scripts or the outfit file of the garment during that
time. Otherwise the steps that use the edited file have to run again. `far.py` names these steps at the end.

| Machine | Command | Units per hour | Garments at the same time | Measured time of the steps | Units per garment |
|---|---|---|---|---|---|
| T4 with 8 processor cores | `up <name>` | 2.17 | 4 | 4 armors in 9 minutes | 0.08 |
| L4 with 12 processor cores | `up <name> --gpu L4` | 2.73 | 6 | 6 garments in 11 minutes | 0.08 |
| T4 with 2 processor cores | `up <name> --small` | 1.32 | 2 | 2 armors in 16 minutes | 0.17 |

The start of the machine and the transfers come on top. A garment then costs 0.15 to 0.2 units when the machine is full. `far.py` chooses the
number of garments at the same time by itself. With seven garments on a T4 the memory of the graphics card ran out.

- **The number of machines.** The account allows one machine with a graphics card at a time. When another agent uses it, `up` says that Colab has
  refused the machine. Machines without a graphics card can run beside it.
- **Robes.** The step `cloth` measures the time for a picture, and its limit belongs to this PC. So this step runs here, through the job queue, after
  the results are back. The installed games are never sent. `far_cloth.py` only sends seven models of KOTOR 2 and three files of Jedi Academy, which
  hold the movements.
- **Weapons** have no command of their own on Colab. `far.py try` can build them.
- **Files of the games.** `far.py` unpacks the original model and the original textures of a garment on this PC and sends only these few files.
- **Google Drive.** All files travel through the private folder `kjk-colab/gear` on the owner's Drive. A packed copy of the shared files stays there. It
  has about 1.3 GB, and new machines start from it. Everything else is deleted when it has arrived. Google sometimes refuses requests for up
  to a minute, because all users of the program rclone share one limit. `far.py` then tries again by itself.
- **Room on the disk.** An armor needs about 0.9 GB here, and twice as much for a moment while it is unpacked. `far.py` does not start when less than
  4 GB are free.
- **Trials.** With the variable `EQUIPMENT_BUILD` the results go to another folder, as in `EQUIPMENT_BUILD=F:/trial/build`. A trial never changes the files
  in `outfits/looks`. So the steps that read these files stay due after a trial.

`far.py` remembers in `equipment/far` which files a machine has.

### Small jobs of your own on Google Colab

`far.py try` runs a small bash job on the machine, such as a trial build of one garment or a script that measures something. It does not wait
in the job queue of this PC.

```bash
$PY far.py try job.sh --send bind.py h_f.json pairs.py --out F:/trial/result
```

- The job starts in an empty folder with the sent files. `python` is the environment of the tools.
- `$TOOLS` is a copy of `tools/equipment` that belongs to this job alone. `far.py` compares it with this PC first and sends every tool and every
  outfit file that has changed. A file after `--send` replaces the tool or the outfit file of the same name in it.
- `$EQ` is the data folder, as the last `rebuild` has left it. Never write into it. Copy what you need from `$EQ/build/h_f` into the folder
  `build/h_f` of the job. The tools use this folder for their results.
- A garment that no `rebuild` has sent to the machine is missing in `$EQ`. `$PY far.py give e_m e_f --session <name>` sends the files that the
  step `build` of these garments reads, and the pictures and models of their originals. It builds nothing.
- Whatever the job puts into its folder `out` arrives in the folder after `--out`. Everything else is deleted.
- At most three of these jobs run at once on a machine with a graphics card, beside the garments of `rebuild`. Without a graphics card there
  are places for five. The other jobs wait. A job should need less than 3 GB of video memory
  and only a few minutes.
- Some steps need more video memory than `rebuild.py` books. For robe B with a painting, `maps` needs 9.9 GB and `paint` needs 5.4 GB. So only one
  garment of B at a time fits on a graphics card with 16 GB.
- The program here only asks for news every few seconds. Do not start it with a limit of time, because the job over there would go on
  without anybody who takes its results.

### Pictures on Google Colab

`far.py pictures` takes the pictures of `finish.py` and `shoot3.py` on the same machine, so they do not wait in the job queue of this PC. It can work
while `far.py rebuild` builds garments there.

```bash
$PY far.py up mac-gear-1-gpu --pictures           # starts a machine that only takes pictures. A machine for garments also takes them
$PY far.py pictures h_02 h_03 g --original        # the work of `finish.py <row> --original`. `g` stands for all rows of the design g
$PY far.py pictures h_01 g_01                     # the work of `finish.py <row>`, with numbers.json and sheet.png
$PY far.py pictures --list mod female shots.lst out      # the work of `shoot3.py mod female shots.lst out`. `--game tsl` is for KOTOR 2
```

The pictures come to the same places on this PC as before. `--list` can be given several times. `--to <folder>` puts the results of rows into
another folder, for trials. `--original` leaves out pictures that are already there, and `--again` takes them again.
The command takes rows of garments only. The rows of weapons and masks still take their pictures on this PC.

- **Time.** The first use of a machine takes about four to six minutes, because the installed games and the graphics driver are prepared. After that a machine
  with a T4 takes pictures for six rows and bodies at the same time. One row with both bodies then takes about 22 seconds and costs about
  0.013 units. All 142 sets of originals took 26 minutes.
- **The same pictures.** Pictures from Colab and from this PC were compared for the originals of h_01, g_01, c_01 and b_02_tsl and for our garment
  h_m. Colour, light and frame are the same. The average difference is below 0.9 of 255 steps, and it lies on fine edges.
- **Patched models.** KOTOR 1 on this PC has 559 files of patches that the copy on Colab does not have. Among them are the woman's bodies of the
  designs f, h and j and the textures of the clothes b_01 to b_08. The installed games are never sent. So `far.py` takes these pictures on this PC, as one
  single job in the job queue, or uses the ones that are already there. `--only-colab` leaves them out. KOTOR 2 is the same on both computers.
- **The Studio program.** It was built once from the code of this checkout, and Google Drive keeps it. When the code changes, `far.py` says so and goes on
  with the old program. `--build` builds it again, which takes about 20 minutes on a new machine. Do this when a change concerns the look of
  characters or clothes.
- **Areas.** Studio sometimes closes when it changes the area. `far.py` therefore starts a new run of Studio at each command `stage` of a list
  that names another area. The first picture after it needs all commands that put on the clothes. An area puts the character at its entrance, so
  every picture there also needs `> camera preset full`, `> camera preset back` or another preset. Without it, the camera looks at the origin of the
  area. Ahto City (`manm26ab`) works. In the Endar Spire (`end_m01aa`) Studio refuses the command `character wear`, and the character stands there in underwear.

## Weapons

`rebuild.py` also rebuilds and tests weapons when their names are given, for example `$PY rebuild.py w_lghtsbr_001 short_sword`. The
scripts that build KOTOR's weapons are not in the repository. They lie in `equipment/weapons`, which git ignores.

- A weapon is built again when its own design, a shared program that it uses, its painting, or the picture or texture of its original has changed. The
  designs of other weapons do not count.
- All weapons share lists such as `areas.json` and `weapons.json`. Only the rows of the weapon itself count.
- Shapes and strips that are kept to save time do not count. The programs make them again when they are missing.
- The build stops with a message when a part of a painting is missing. A new design has no painting yet, so its first build is
  `$PY make_gun.py <design> --plain`, in the folder of the weapons.
- `check_gun.py` and `check_weapon.py` refuse a note of the painted places that belongs to another build than the texture.

**A computer without the game.** One file can only be made on a computer with the game installed. It is `kjk_steel.tpc`, the picture of
polished steel that the metal of all weapons and masks reflects. The first build in an empty folder makes it from the picture `cm_baremetal` of
the installed game. When the game is not installed, the build goes on without the file and writes a note into its log.

- Without the file, metal still mirrors the soft light of the area, but not the picture of steel. So it looks duller than it should. This is not
  a fault of the weapon.
- To repair it, run `$PY ../mpfb_mannequin/work_mpfb/equipment/weapons/kit/mirror.py` on a computer with the game. The program writes the file for
  all weapons and masks, and nothing has to be built again.
- The file may also be copied from a computer that has it, because it is the same for both games. It belongs into four folders. These are
  `mod/override` and `mod_tsl/override` in `equipment/weapons`, and the two folders of the same names in `equipment/masks`.
- The file is made from a picture of the game, so it stays out of the repository, as all files of the weapons do.

`finish.py` also finishes the rows of weapons, masks and grenades. All rows of one call share one run of Studio, so name as many as
possible in one call. The program takes its own place in the queue, so it is started without `$Q`.

1. `$PY finish.py w_blstrpstl_001 w_blstrpstl_002` takes the pictures and writes `numbers.json` and `sheet.png` for each row. The name of a
   kind stands for all its rows. The kinds are `hilt`, `blaster`, `melee`, `mask` and `grenade`.
2. Look at every sheet. `$PY finish.py w_blstrpstl_001 --verdict "words"` closes the row, and `--reject "words"` keeps it open. A verdict is
   refused when a file of the game is newer than the sheet.
3. `$PY finish.py hilt --overview out.png` draws one sheet with all rows of a kind.

The numbers come from the last test of `check_weapon.py` or `check_gun.py`. A row stays open when it was not tested, or when a file is newer
than its test. `--original` takes pictures of the original alone, also before there is a new model.
