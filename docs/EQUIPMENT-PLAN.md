# Equipment remake

This plan describes how all armor, robes, masks, lightsabers and other weapons of KOTOR 1 and KOTOR 2 are remade for the new characters. It was written on 22 December 2026.

Read these documents with it.

- `docs/HERO-CHARACTERS-PLAN.md` describes the new heads and bodies.
- `docs/CHARACTER-SYSTEM-PLAN.md` holds the hard rules and the budgets.
- `docs/CHARACTER-CREATION-CHECKLIST.md` lists the known pitfalls.
- `tools/hero_human/fitting/README.md` describes the tool that fits a garment to our bodies. This plan calls it the fitter.
- `docs/CLOTHES.md` describes how the engine puts clothes on a character while the game runs. On the day of writing, this document existed only on the branch `h12-clothes-in-engine`.

Every statement in this plan has one of three sources. "Tested" means that the author ran it and looked at the pictures. "Read" means that it comes from a web page, a document or the source code. "Estimate" means that it is a guess with a stated reason.

## Short answers

**How is the equipment made?** Each kind of item has its own route.

| Kind | Route |
|---|---|
| Lightsaber hilts, blades, blasters, grenades, masks | A script builds the mesh from measured pictures of the original. |
| Armor | A script refines the original mesh, lifts the hard plates off the suit and gives them thickness and rounded edges. |
| Robes and clothing | A script refines the original mesh, and a cloth simulation lays it in folds. |
| Textures of all garments | Nano Banana paints over pictures of our own finished mesh. A script then projects the painted pictures back onto the mesh. |

**Do we have to wait until the bodies are locked?** No. Weapons, masks, reference pictures and the source meshes of all garments do not depend on the final body. Only the last step of a garment depends on it, and that step is automatic. Three tools must be finished before many garments are made. They are the clothes file, a field for loose cloth in it, and a new rule for stiff armor plates.

**In what order do we work?** First come the weapons and the missing tools. Then three pilot garments are made and the owner approves them. After that, the robes, the clothing and the armor follow, one design at a time.

**Will we hit the limits of Nano Banana?** Yes, with the subscription. The quota on this computer ran out once on 22 December 2026. The whole project needs about 2,400 pictures. The paid interface of Google allows 1,000 pictures a day at the lowest paid level, and the whole project would cost about 125 dollars at 2K.

## What there is to remake

These numbers were counted from the data files of both games. Two meshes count as the same one when all their points agree within 1 millimetre. The scripts are `inventory.py`, `count_items.py`, `count_models.py`, `unique_meshes.py` and `texture_twins.py` in the study folder.

### Clothing and armor

Both games together have 97 different looks of armor and clothing. A look is one design with one texture. The 97 looks use only 13 designs.

| Letter in the model name | What it is | Looks |
|---|---|---|
| B | Clothing | 11 |
| C | Light armor of class 4, and the miner uniform | 9 |
| D | Light armor of class 5 | 10 |
| E | Medium armor of class 6 | 10 |
| F | Medium armor of class 7 | 8 |
| G | Heavy armor of class 8 | 7 |
| H | Heavy armor of class 9 | 8 |
| I | Jedi robes, and the robes of Jedi Knights and Masters in KOTOR 1 | 9 |
| J | Darth Revan's robes in KOTOR 1 | 2 |
| K | Armored flight suit in KOTOR 2 | 2 |
| L | Dancer's outfit in KOTOR 2, for women only | 1 |
| M | Zeison Sha armor in KOTOR 2 | 5 |
| N | Robes of Jedi Knights and Masters in KOTOR 2 | 15 |

Each design exists for men and for women, except for the dancer's outfit. That makes 25 body designs. The games store 66 different meshes for them, because each design comes in a small, a medium and a large size. Our body sliders replace these sizes, so 25 meshes are enough.

### Weapons and masks

| Kind | Different meshes | Different looks |
|---|---|---|
| Lightsaber hilts | 6 | 28 |
| Swords, vibroblades, staffs and other melee weapons | about 16 | about 41 |
| Blasters, rifles and heavy weapons | about 28 | about 72 |
| Grenades | 1 | not counted |
| Masks and visors | 16 | 14 |

Belts, gauntlets, forearm bands, implants, stealth units and shields have items in the games, but the original games never draw them on a character.

### What the player sees most

| Rank | KOTOR 1 | KOTOR 2 |
|---|---|---|
| Clothing on placed characters | Clothing (about 155 characters), light armor C1 (15), Jedi robe I4 (11) | Heavy armor G1 (29), clothing B9, B7 and B6 (about 25 each), armor F8 (20), robe N6 (12) |
| Weapons on placed characters | Blaster pistol 1 (100), lightsaber 2 (58), blaster pistol 6 (50), blaster rifle 1 (46), short sword 1 (43), vibrosword 1 (39) | Blaster pistol 1 (113), blaster carbine 1 (83), quarterstaff 1 (82), blaster rifle 3 (70), lightsaber 2 (62), blaster rifle 1 (58) |
| Masks on placed characters | Mask 3 (13) | Mask 6 (53) |

Most characters in both games wear a body of their own that no player can equip. There are 169 different meshes of this kind. The most common ones are the Sith soldier of KOTOR 1 (130 characters), the Sith commandos of KOTOR 2 (89) and the Dark Jedi of KOTOR 2 (80). These bodies are not equipment, so they form a separate last step of this plan.

## Reference pictures

The owner's idea of a script that takes pictures of the original characters is right, and it works. A prototype exists and was run for 9 items: heavy armor, the male and the female Jedi robe, Bastila, a Jedi Master's robe from KOTOR 2, a hilt, a blaster, a mask and a vibrosword.

The prototype is `scripts/reference_pictures.py`. It reads the model from the game, opens it in Blender and writes one folder for each item. The pictures use these settings.

| Setting | Choice | Reason |
|---|---|---|
| Camera | No perspective | A length in the picture is a length on the mesh, so a script can measure it. |
| Views of a body | Front, back, left, right, and two views from an angle | Image-to-3D programs need the four sides. The two views from an angle show the depth of the plates. |
| Views of a weapon | Both sides, top, far end, and one from an angle | The weapon is turned so that it lies straight in the picture. |
| Pose | The pose that the model was made in, with the arms at an angle | The original armor and our new bodies both use such a pose already. |
| Light | A soft studio light that turns with the camera | Every view is lit in the same way. |
| Size | 2,048 pixels for bodies, 1,536 pixels for weapons | The original textures have only 300 to 424 pixels for a metre, so a larger picture adds nothing. |
| Background | Transparent | No program has to cut the item out. |

Six kinds of pictures are made of the same view. The sheet `reference/passes_all_six.png` shows all of them for the heavy armor.

1. The lit picture shows how the item looks.
2. The color picture shows the texture without light.
3. The normal picture shows the direction of every surface.
4. The parts picture gives each mesh its own color.
5. The islands picture gives each piece of the texture layout its own color. On the heavy armor, this separates the chest plate, the thighs, the knees and the shins, so it is a good first list of parts.
6. The shine picture shows where the original texture is shiny. In KOTOR this is mostly metal and hard plate, so the picture separates plates from cloth.

The prototype does not make close pictures yet. Close pictures of the chest, the belt, the hands and the boots should be added before the pilot, because Nano Banana sees the small details better in them.

Pictures with a slight perspective of 20 degrees are made as well, because the image-to-3D program Pixal3D needs them.

One property of the originals matters for painting. Between 59% and 98% of the used texture area belongs to two or more places of the mesh, for example to the left and the right arm. This was measured on all 9 items. A picture that is painted onto the original texture layout would therefore show up mirrored on the other side. Every remade garment needs a texture layout of its own.

## How the meshes are made

### What was tested

The sheet `route_tests.png` in the study folder shows every result beside its original, in the same light.

| Test | Result | Time | Verdict |
|---|---|---|---|
| Lightsaber hilt built by a script | The proportions, the flared emitter, the ribs, the buttons, the teal ring and the stepped end are all there. It looks like a modern model, also close up. Four detail levels come from the same script. A measurement of the side pictures showed that it is too thick by 3.1 millimetres on each side, on average. | One script, written by Claude | The best route for hard things |
| Heavy armor refined from the original mesh | The outline is the same as the original. The script made 14 plates with thickness and rounded edges, and gaps at the joints. The old texture is still blurry, the red undersuit shows at a few seams, and some gaps have white edges. | 12 seconds of computer time | A very good base for armor |
| Jedi robe refined from the original mesh and laid in folds by a cloth simulation | The overlap of the coat, the cuffs and the knees have believable folds. The collar, belt, boots and shoulder pads stay clean. The coat tails came out lumpy. | 106 seconds of computer time | A very good base for cloth |
| Jedi robe made by Pixal3D from four pictures of the original | It copied the original exactly, including its flat, low-polygon faces. About 34,000 edges of the 193,000 triangles are open, so the surface is full of small holes. | 324 seconds, and 15.4 GB of the 16 GB of graphics memory were in use | Not useful with pictures of the originals |

The first cloth simulation failed. The cloth was too thin, it had 5.5% more length than it needed, and the faces were drawn flat, so the robe looked like crumpled paper. Stiffer cloth, 3.5% more length and smooth faces solved it. These numbers are in `scripts/robe_drape.py`.

The hilt shows why every item needs a measured test and not only a look. Its script used thicknesses that were read from the picture by eye. The final scripts must take every thickness from the reference pictures by measurement.

### What was not tested

- **Nano Banana on equipment.** The author was told to start no other helpers, and this computer reaches Nano Banana only through another helper. The author asked for permission and had no answer when this plan was finished. The method itself is proven here, because the face skins of the new heads were made in the same way.
- **Pixal3D or Meshy with detailed pictures.** Such a program copies what it sees. It can only add detail when Nano Banana has drawn detailed pictures first. The first remaster of Bastila was made in this way with Meshy 7.5, and the owner approved her body on 15 December 2026.
- **Heavy armor and hilts in Pixal3D.** The runs were stopped because the computer had almost no memory left.
- **The robe on our own bodies, and all female versions.** Only the heavy armor for men was put on our body.
- **Remade equipment inside the running game.** All pictures come from Blender and from the fitter.

### Comparison of the routes

| Route | Looks | True to the original | Mesh for movement | Seams between views | Automatic |
|---|---|---|---|---|---|
| A. Nano Banana pictures, then image-to-3D | Very good | Good. Every picture can change the design a little. | Bad. The mesh has no clean lines and must be rebuilt. | Differences between the views become bumps. | Partly. Each result must be chosen by a person. |
| B. A script written by Claude from measured pictures | Very good for hard things, poor for cloth | Very good | Good | None | Yes, after the first script of a kind |
| C. The original mesh, refined | Good to very good after new textures | The best, because it is the original | Good. The skin weights come from the original. | None | Yes |
| D. A set of shared parts | Very good for hilts and blasters | Good | Good | None | Yes |
| E. Finished garments with a free licence | Good | Poor. They are other designs. | Good | None | Yes |

Routes B, C and D were tested in this study. Route A was tested only with pictures of the originals. The words about its looks come from the first remaster of Bastila. Route E was not tested, and its row is an estimate.

### Recommended route for each kind

**Hard things that do not bend** use routes B and D together. These are hilts, blades, blasters, grenades and masks. Claude measures the pictures and writes a script. Rings, grips, screws, vents and buttons come from one shared set of parts. Materials such as brushed metal and rubber come from the script as well. Nano Banana is needed only for labels, scratches and patterns.

**Armor** uses route C. The script refines the original mesh, finds the plates by the color of the original texture, and gives them thickness. The shine picture and the islands picture can make this step more exact. Plates that look too soft are replaced with parts from route B. Nano Banana then paints the texture.

**Robes and clothing** use route C with the cloth simulation. The belt, boots, gloves and collar are held still during the simulation. Everything that the game simulates later stays flat, because it gets its folds while the game runs.

**Route A** stays as a reserve. It is useful when a design needs rich sculpted detail that the refined mesh does not have. The sculpted detail is then baked into the normal map of the route C mesh, and the generated mesh itself is thrown away.

### How the textures are made

1. The garment gets a new texture layout in which no two places share the same area. Parts that are truly the same on the left and on the right may share it, but the chest, the back and everything with writing may not.
2. A script takes pictures of the finished mesh from 6 to 8 sides, with the original colors on it. It writes down where each camera stood.
3. Nano Banana gets each picture together with the reference pictures of the original. It paints the same picture again with real materials, such as brushed steel, worn leather and woven wool. The outline must stay the same.
4. A script measures how well the outlines agree and moves the painted picture back into place. It then projects the pictures onto the mesh and blends them where they meet.
5. The folds and scratches go into the normal map. The light that Nano Banana painted is removed from the color.
6. The metal and roughness maps come from the parts list, so all steel plates look alike.

Steps 2 to 4 exist already for faces, in `tools/hero_human/textures/make_guides.py` and `align_and_project.py`. They reach 82 to 86 pixels for a centimetre of skin with clean seams.

The other looks of a design use the same mesh and the same normal map. Only the color and the roughness are painted again. This is why a further look needs 4 pictures and not 7.

## How the equipment fits every body

### What MetaHuman does and what we have

MetaHuman was read about on the pages of Epic Games on 22 December 2026. No code and no file of it was used.

| Step | MetaHuman | Our tools |
|---|---|---|
| Starting point | The artist makes the garment on a source body. Several sizes can be made, and the program picks the nearest one. | The garment is made on the original KOTOR body or on our body. One size is enough. |
| Moving it to another body | The clothes are bent by the difference between the source body and the target body. | The fitter does the same with about 1,500 points of the body. |
| Hard parts | They bend with the rest unless the artist makes another size. | The fitter moves, turns and sizes each hard part as one piece. This works for buckles and flat plates, but not yet for closed arm plates. |
| Skin under the clothes | A painted picture hides skin that is covered. | The fitter looks at the skin from 18 directions in 13 poses and hides what nobody can see. |
| When the body changes | The fit runs in the editor only, not in the running game. | Each garment stores how it moves with each slider, so it follows while the game runs. |
| Movement | Cloth simulation for loose parts, and bones for the rest | The same, once the field for loose cloth exists |

For robes and clothing, the owner's wish is already largely built. The fitter of helper H7 makes clothes follow every body, and helper H12 brings them into the running game. Stiff armor still needs one more rule, which is described below.

The fitter was checked on the original outfit of Bastila before this study. No skin showed through on the base body, on 7 heavy bodies and on 200 random bodies. At the ends of the sliders, at most 0.03% of the covered skin showed through. In 13 poses it was 0.016%.

### What the fitter cannot do yet

This study put the refined heavy armor through the same fitter. This was the riskiest point of the plan, and the test showed a real problem.

- The chest plate, the belt and the hip plate fit well.
- The arm plates grew to about twice their size. They stood far away from the arms on the base body, on heavy bodies and in movement.

The reason is the rule for hard parts. The fitter pushes a hard part outward until it clears the skin everywhere, and it can only change the size of the whole part. An arm plate is a closed tube. When the skin touches it at one place, the whole tube grows.

The test ran with fewer rounds than usual, because the computer was busy. The longer runs before it were stopped before they could save a picture. They needed the same large push of about 150 millimetres on the base body.

### A new rule for plates

A second test used another rule. It is in `scripts/plate_test.py`.

1. The skin and the undersuit below a plate are hidden. Nothing can come through any more, so the plate does not have to be pushed outward.
2. Each plate follows the body with a move, a turn and one size for each of its own three axes. A shin plate can become wider without becoming longer.
3. A plate never bends.

With this rule, the same armor fits the base body, a heavy body and a slim body, and every plate keeps its form. The sheet `route_tests.png` shows it in the last row. The whole test took 63 seconds, because nothing has to be pushed.

These points are still open.

- The rule was tested in the standing pose only. Movement must be tested next.
- On the heavy body, the lower edge of the chest plate has a visible step above the belt.
- Bright patches appear at the top of the thighs, where two plates lie almost in the same place.
- On the heavy body, one axis of one plate grew by 89%. A plate that grows by more than about 25% should be split into a front and a back part.

The fitter needs this rule before the armor pilot starts. Robes and clothing do not need it.

### What makes a garment look worn and not glued on

1. It has a visible thickness at the neck, the cuffs and the hem. The fitter does not add this, so the source mesh must have it.
2. It stands away from the body. The fitter uses 1.5 to 12 millimetres, depending on the layer.
3. It spans the hollows of the body, for example between the chest muscles. The fitter does this for loose cloth.
4. It throws a soft shadow on the skin at each opening.
5. Its folds change when the body moves. For this, tight cloth gets a second normal map with folds at the elbows, knees and waist, which fades in when the joint bends. The engine does not have this yet. It is a wish for later and not needed for the pilot.
6. Plates slide over each other at the joints and do not bend.
7. Belts press into the cloth below them. The folds above and below a belt come from the cloth simulation of the robe, as the test shows.

Sources: [parametric clothing](https://dev.epicgames.com/documentation/metahuman/getting-started-for-creating-parametric-clothing-in-metahuman), [clothing for MetaHuman](https://dev.epicgames.com/documentation/en-us/metahuman/metahuman-clothing), [Outfit Asset](https://dev.epicgames.com/documentation/en-us/unreal-engine/outfit-asset-in-unreal-engine), [an answer about resizing in the running game](https://forums.unrealengine.com/t/tutorial-chaos-cloth-outfit-asset-resizing-addendum/2647376).

## Moving parts

### What exists today

| Part | How it moves today |
|---|---|
| Capes, robe skirts and flaps | The game simulates them as a sheet of cloth. The sheet collides with 14 simple shapes of the body and with the floor, and it feels wind. |
| Hoods and loose hair | The game simulates them as strands. |
| Lightsaber hilts on the belt | The hilt hangs from a loop and swings. |
| Small hanging parts, such as pouches and straps | A spring moves them by 2.5 to 12.5 centimetres. |
| Chest and glutes | A soft body moves them. Tight clothing holds the chest almost still. |

The option Cloth Physics has the steps Off, Low, Medium and High. Low simulates at most 4 bodies, Medium 6 and High 12. A body within 12 metres of the camera gets 240 steps a second, and a body within 25 metres gets 120. Farther away, the cloth plays the movement that is stored in the animation.

### What it costs

The solver was timed on this computer with `kjk rig a --sim`, on characters that did acrobatics for 900 frames.

| Body | Points in the cloth | Time for one step | Time for one body at 60 frames a second |
|---|---|---|---|
| Jedi robe of KOTOR 1 (`pmbjm`) | 167 | 0.14 ms | 0.56 ms |
| Jedi Master's robe of KOTOR 2 (`pmbnm`) | 156 | 0.29 ms | 1.18 ms |

Other programs used the whole processor during this test, so these times are an upper limit. The game also solves two or more bodies at the same time on several processor cores. The test must be repeated on an idle computer before the budget is fixed.

### Recommendation

1. Keep the solver. It already does what the owner asks for, and it runs in the game today.
2. Give every remade robe and cape a simple sheet for the simulation, with at most 250 points for one body. The fine mesh that the player sees follows this sheet. The fine mesh can then have thousands of points at no extra cost for the solver.
3. Simulate only the parts that hang free. These are capes, coat tails, robe skirts below the belt and wide sleeves. A sleeve or a chest that lies on the body gets its folds from the mesh and the normal map.
4. Let straps, pouches and belt ends sway with the existing springs.
5. Do not simulate armor plates. They follow one bone each.

### What is missing in the engine

The game finds loose cloth in two ways today. It looks for the original robe bones of KOTOR, or it looks for a model name that starts with `pmbj` or `pfbj`. This is written in `crates/loose_wear/src/model.rs`. The new bodies have neither, and the clothes format of the branch `h12-clothes-in-engine` has no field for loose cloth. A remade robe would therefore hang stiffly from the legs. The clothes file needs a field that names the loose mesh, its kind (cape, robe skirt or flap) and the row of points where it is held.

## What must be locked first

"Locked" means that nobody changes the thing any more without raising a version number and telling all helpers.

| Thing | State on 22 December 2026 | What happens to finished equipment if it changes later |
|---|---|---|
| Skeleton with 86 bones, names and positions | Locked | Every garment needs new skin weights. The fitter makes them again without new art. |
| Pose that the body was made in | Locked | The same as above. |
| Body mesh and the order of its points | Approved by the owner, with a safety copy from 21 December 2026 | The file for hidden skin refuses to load, and every garment must be fitted again. This takes 5 to 10 minutes for each garment and needs no new art. |
| Shape of the base body | Approved by the owner | The same as above. |
| Body sliders | Rebuilt as version 2 | A new slider needs a new automatic fit. Old garments would not follow the new slider until then. |
| Ring of points at the neck | Locked | Collars must be fitted again. |
| New heads | In work | Masks must be placed again on the head. Their meshes and textures stay. |
| Clothes file (`.kjkgear`) | In work on the branch `h12-clothes-in-engine` | Every garment must be exported again. This is automatic. |
| Texture formats and the companion maps | Stable | Textures must be packed again from the stored source pictures. |
| Scale of 1 unit for 1 metre | Locked | Nothing planned. |

Three things are not ready and stop mass production. They are the clothes file, the field for loose cloth and the new rule for stiff plates. They do not stop work on weapons, masks, reference pictures, source meshes and source textures.

### How to store the work so that it never has to be redone

Each garment is stored as a source, and everything else is made from it by a command.

| Stored by hand or by a script, and never thrown away | Made again by a command at any time |
|---|---|
| The refined mesh in the shape and pose of the original KOTOR body | The garment fitted to our man or woman |
| The list of parts, which says what is plate, cloth, leather, strap and loose cloth | Skin weights, slider movements and hidden skin |
| The texture layout | The smaller detail levels |
| The painted color, roughness, metal and height pictures at 4K without compression | The packed `.tpc` textures at 2K, 1K and 512 |
| The approved Nano Banana pictures with their prompts | The game model and the clothes file |

The fitter reads the garment in the original pose and moves it to our body by itself. A later change of the body therefore costs computer time only. For 25 designs at 5 to 10 minutes each, this is about 2 to 4 hours of computer time.

## Order of work

Every step ends with a test. The next step that depends on it starts only when the test is passed.

**Step 1. Reference pictures of everything.** This can start now. Run the prototype for the 25 body designs, the 97 looks, the 51 weapons with their looks and the 16 masks. Test: one sheet for each item, looked at by a person or a helper, with no crooked weapon, no missing part and no cut-off edge.

**Step 2. Lightsaber hilts.** This can start now. Write the 6 hilts as scripts that share a set of common parts, such as rings, grips, buttons and emitters. The 28 looks are variants of these scripts. Test: the outline differs from the original by at most 2 millimetres in the side and top pictures, the hilt sits correctly in the hand and on the belt in the game, and the blade starts at the same place.

**Step 3. Engine and tools.** This can start now and runs beside the other steps. The list is in the section "What the engine and the tools need". The new rule for stiff plates and the field for loose cloth come first, because the pilot needs them. Test: each entry has a test picture or a dump that proves it.

**Step 4. Pilot.** Make three garments for the man and the woman, from the reference picture to the game. Choose the Jedi robe I1, the heavy armor H1 and the clothing B1. These three contain loose cloth, stiff plates and plain cloth, so they show every problem early. Test: the list in the section "Test for a finished garment", and the owner's approval of the look.

**Step 5. Freeze.** Write down the versions of the skeleton, the body, the sliders and the clothes file. Add one command that fits and exports all garments again. Test: the command makes the three pilot garments again, and the pictures are the same as before.

**Step 6. The remaining garments.** Work through the designs in this order: I and N (robes), B (clothing), G and H (heavy armor), C and D (light armor), E and F (medium armor), M, K, J and L. Make the mesh of a design first, and then paint its looks one after the other. Test: the same list as in the pilot, for each design and each look.

**Step 7. Blasters and melee weapons.** This does not depend on steps 4 to 6 and can run beside them. Start with the weapons from the table "What the player sees most". Test: the same as for hilts, and the shot must leave from the same point.

**Step 8. Masks.** The meshes can be made at any time. They are placed when the sliders of the new heads are finished. Test: no hair and no skin comes through on 20 random heads.

**Step 9. Characters with their own body.** Begin with the 20 most common ones, such as the Sith soldiers and the Dark Jedi. They use the same routes as the armor.

**Step 10. Things that KOTOR never showed.** Belts and gauntlets could become visible on the slots that the bodies already have. This is a new feature and only worth doing after everything else.

### Test for a finished garment

1. Beside the original, the outline, the parts and the colors are the same from the front, back, left and right.
2. No skin shows through on the base body, at the ends of all 28 sliders and on 200 random bodies. The fitter already measures this. The limit is 0.1% of the covered skin.
3. No skin shows through in the 13 test poses, and no layer lies in the wrong order.
4. No plate changes its form when the body changes or moves.
5. Every opening has a visible thickness of 3 to 10 millimetres and a dark inside.
6. The garment throws a soft shadow on the skin at each opening. This is what makes it look worn instead of glued on.
7. The three detail levels look the same at the distance where they are used.
8. The budgets in the next section are kept.
9. A cut limb is closed and not hollow.

## Detail levels and budgets

| | High | Medium | Low |
|---|---|---|---|
| Whole character, triangles (existing rule) | 25,000 to 60,000 | 8,000 to 15,000 | 2,000 to 3,500 |
| Outfit, triangles | 20,000 to 35,000 | 6,000 to 10,000 | 1,500 to 2,500 |
| Hilt or blaster, triangles | 6,000 to 10,000 | 1,000 to 2,000 | 300 to 600 |
| Mask, triangles | 4,000 to 8,000 | 1,000 to 2,000 | 300 to 500 |
| Outfit color texture | 2,048 | 1,024 | 512 |
| Outfit normal map and roughness map | 1,024 | 512 | none |
| Weapon and mask textures | 1,024 | 512 | 256 |

The outfit row, the weapon row and the mask row are estimates that fit into the existing rule for whole characters.

One outfit at High needs about 8 MB of graphics memory, because the packed textures take 1 byte for each pixel and a third more for the smaller levels. A player with two companions needs about 25 MB for clothing. Ten Sith soldiers share one mesh and one set of textures, so they need the memory only once.

The engine draws a mesh in several parts when it uses more than 16 bones. A full outfit will therefore need about 6 to 10 draw calls at High. This is an estimate. Medium and Low must be merged into one material.

The smaller levels of a garment are made by the fitter, which already writes a level with half and a level with a quarter of the triangles. For Low, this is not small enough, so one more level is needed. The levels of a scripted weapon come from the same script with fewer segments. This was tested on the hilt, which came out with 20,020, 9,732, 1,096 and 572 triangles.

Today the engine chooses the level from the graphics option Character Detail and not from the distance. A crowd at High would therefore draw every soldier at full detail. The choice by distance is on the list for the engine.

## What the engine and the tools need

| Need | Why | State |
|---|---|---|
| A new rule for stiff plates in the fitter | Closed arm plates grow to twice their size without it. | Tested as a small script in this study, not built into the fitter |
| A field for loose cloth in the clothes file | Remade robes do not move without it. | Done. The field is named `cloth` (docs/EQUIPMENT-BUILD.md), and the game moves the parts that it names. |
| Smaller models by distance | A crowd in armor costs too much without it. | Done. A dressed body changes to its second model at about 6 metres and to its third one at about 25 metres, at a picture height of 1080 pixels. Weapons have the same system. |
| Soft shine at the outline of cloth | Wool, velvet and leather look like painted plastic without it. | Done. Cloth has a soft shine at its outline in its own colour, and no sharp highlight. The key `fine_shine` sets how bright it is (docs/TEXTURE-MAPS.md, "Fine surface of cloth, leather, paint and metal"). |
| A small repeating picture of the weave | A texture of 2,048 pixels has only about 12 pixels for a centimetre of cloth. The threads must come from a second picture that repeats. | Done. The game lays threads, leather grain and scratches over every texture whose `_rm` map has the key `fine_metres`. The alpha of that map names the material of each pixel. The tools in `tools/equipment` write both. |
| Several looks for one outfit | 97 looks use 25 meshes. The clothes file knows colors for parts, but not a second set of textures. | To be decided with the helper who writes the clothes file |
| Closed ends of cut limbs for every layer | An arm in armor is hollow when it is cut off. | Done. The limb and each garment get a closed end of their own (docs/RAGDOLLS.md, "Dressed hero bodies"). |
| Hidden skin at the smaller levels | Skin comes through the clothes at a distance without it. | Written on the branch `h12-clothes-in-engine`, not checked by the author |

## Limits and prices of Nano Banana

All pages were read on 22 December 2026.

### The paid interface of Google

The current model is Nano Banana 3, and its technical name is `gemini-nano-banana-3`.

| Size | Price for one picture | Price in a batch |
|---|---|---|
| 1K | $0.0336 | $0.0168 |
| 2K | $0.0504 | half of the normal price |
| 4K | $0.113 | $0.0567 |
| 8K | $0.3402 | half of the normal price |

- A batch is a list of pictures that Google makes within 24 hours.
- One request can hold up to 14 reference pictures.
- There is no free level for this model in the paid interface.
- The lowest paid level (Tier 1) allows 100 requests a minute and 1,000 a day. Tier 2 allows 1,000 a minute and 15,000 a day, and it needs 100 dollars of payments first.
- Every picture carries an invisible watermark named SynthID. It marks the picture as made by a machine. It does not change the look.
- Google does not claim the pictures as its own. The terms say that apps for people in the European Economic Area, Switzerland and the United Kingdom must use the paid services.

Sources: [prices](https://ai.google.dev/gemini-api/docs/pricing), [limits](https://ai.google.dev/gemini-api/docs/rate-limits), [making pictures](https://ai.google.dev/gemini-api/docs/image-generation), [batch](https://ai.google.dev/gemini-api/docs/batch-api), [terms](https://ai.google.dev/gemini-api/terms).

### The subscription

The Gemini app and Antigravity do not publish a number of pictures. Both count computing time. The quota refreshes every 5 hours until a weekly limit is reached. The command `/usage` in Antigravity shows what is left. Sources: [Gemini app](https://support.google.com/gemini/answer/16275805?hl=en), [Antigravity plans](https://antigravity.google/docs/plans).

This computer reaches Nano Banana 3 through Antigravity today. Another helper measured the following on 22 December 2026. The quota ran out at about 05:27 and came back after 1 hour and 13 minutes. In the next window, the helper made 75 pictures in about 34 minutes without reaching the limit. The number of pictures in a full window and the weekly limit are not known. The author does not know which subscription the owner has.

### How many pictures the project needs

| Part | Accepted pictures |
|---|---|
| 13 designs with 7 pictures each | 91 |
| 84 further looks with 4 pictures each | 336 |
| Corrections for the female versions | about 36 |
| Lightsaber hilts | 28 |
| Melee weapons and blasters | about 158 |
| Masks | about 48 |
| Outfits of the companions | about 140 |
| The 20 most common characters with their own body | about 140 |
| **Sum** | **about 977** |

Not every picture is good at the first try. With 2.5 tries for each accepted picture, the project needs about 2,440 pictures. The number of tries is an estimate, and the pilot will show the real one.

| Way | Time | Cost |
|---|---|---|
| Paid interface at 2K | 3 days at 1,000 a day | about $123, or $62 in batches, and about $16 for the reference pictures |
| Paid interface at 4K | 3 days | about $276, or $138 in batches, and about $16 for the reference pictures |
| Antigravity with the subscription | about 15 days with two windows of 80 pictures a day | no extra cost, but the weekly limit may stop it |

The limit is therefore not a real problem. The slow part of the project is checking the pictures and the fitted garments.

## Rights and storage

| Thing | Where it is kept |
|---|---|
| Reference pictures of the originals | In `tools/mpfb_mannequin/work_mpfb/equipment_study/reference`, which git ignores. They show the property of the games' owners and must never enter the repository. |
| Generated pictures | Beside the source of each garment, outside of the repository. They are painted from KOTOR's designs. |
| Finished models and textures | In a mod folder that players install. They are not part of the program and not in the repository. |
| Scripts that refine, fit and paint | In the repository. They hold no data of the games. A script that builds a hilt from numbers describes a design of the games, so the owner should decide whether it may be public. |

| Tool or source | Licence | Can it be used? |
|---|---|---|
| Nano Banana through the paid interface | Google does not claim the pictures. | Yes |
| Meshy with a paid plan | The user owns the results and can use them commercially. The free plan puts them under CC BY 4.0. | Yes, with a paid plan |
| Pixal3D | The licence file is plain MIT. The download page carries a hidden mark that the authors do not allow it in the European Union, although the download is open. It also uses Meta's DINOv3, which has its own licence. | The owner must decide |
| TRELLIS.2 | MIT | Yes |
| TripoSG | MIT. The background remover that comes with it is for non-commercial use only. | Yes, without the background remover |
| Hunyuan3D | The licence excludes the European Union, the United Kingdom and South Korea. | No |
| MakeHuman clothes | CC0 for the ones in our list | Yes, as a base for plain shoes and shirts |
| MetaHuman clothes and other Unreal content | Bound to the Unreal licence | No |

Sources: [Pixal3D](https://huggingface.co/TencentARC/Pixal3D), [TRELLIS.2](https://github.com/microsoft/TRELLIS.2), [TripoSG](https://github.com/VAST-AI-Research/TripoSG), [Hunyuan3D licence](https://raw.githubusercontent.com/Tencent-Hunyuan/Hunyuan3D-2.1/main/LICENSE), [DINOv3 licence](https://raw.githubusercontent.com/facebookresearch/dinov3/main/LICENSE.md), [Meshy prices](https://docs.meshy.ai/en/api/pricing).

## Risks

| Risk | What to do |
|---|---|
| Nano Banana changes the design a little in every picture, and the views do not agree. | It paints over pictures of our own mesh, so the outline is fixed. A script measures the outline and rejects a picture that differs. All views of one garment are painted in one session with the same reference pictures. |
| The work goes on for weeks and the looks drift apart. | The pilot fixes one page of rules for steel, leather, wool and rubber. Every later prompt contains these rules and the approved pilot pictures. |
| Remade robes stay stiff in the game. | The field for loose cloth in the clothes file must exist before the pilot is judged. |
| The clothes file changes after many garments are made. | Nothing is lost, because all garments are exported again by one command. Mass production still waits for step 5. |
| The computer has too little memory when several helpers work. | On 22 December 2026, only 0.2 to 3 GB of 32 GB were free for most of the morning. Fits and image programs must run one after the other, or at night. |
| The disk fills up. | One look with uncompressed 4K pictures needs roughly 200 to 400 MB. This is an estimate. All 97 looks together would then need 20 to 40 GB. Store the pictures as PNG and keep only the approved ones. |
| Armor plates swell or cut through each other on heavy bodies and in movement. | Build the new rule for plates into the fitter. Test it on the 7 heavy bodies in all 13 poses before any texture is painted. |

## Additions to the pitfall checklist

These entries are proposals. They were not written into the checklist, because other helpers work on that file.

**Reference pictures**
- [ ] Weapons lie straight in the picture, also when they have a grip that sticks out
- [ ] All bodies have the same scale in the pictures
- [ ] Pictures of the original texture are drawn without light, so that no light is painted twice

**Making the mesh**
- [ ] Original texture layouts are not reused, because 59% to 98% of their area belongs to two or more places
- [ ] Image-to-3D programs get detailed pictures, because they copy the flat faces of the originals
- [ ] Meshes from image-to-3D programs are checked for holes
- [ ] Every plate is a separate piece. A block of plates that reaches over a joint cannot be fitted.
- [ ] Chest and hip armor have a front and a back plate, so that they can move apart on a heavy body
- [ ] Hard edges are removed after a cloth simulation, or every triangle becomes visible
- [ ] Coat tails and capes stay flat in the source mesh
- [ ] Every opening has a thickness and a dark inside

**Fit and movement**
- [ ] Remade robes tell the engine which mesh is loose cloth
- [ ] The simulated sheet has at most 250 points, however fine the visible mesh is
- [ ] Skin and undersuit below a plate are hidden, and the plate is not pushed outward by them
- [ ] No plate grows by more than 25% along one axis. Larger ones are split.
- [x] Pouches, holsters and hilts move out when a thicker garment is worn

**Textures**
- [ ] All looks of one design use the same mesh, the same texture layout and the same normal map
- [ ] Writing and emblems are not mirrored
- [ ] The light that Nano Banana painted is removed from the color texture
- [ ] The same material has the same metal and roughness values on every garment

**Performance**
- [ ] The smaller model is chosen by distance and not only by the graphics option
- [ ] A crowd in the same armor shares one mesh and one set of textures

These open entries of the checklist belong to this plan as well: loose cloth that spans gaps, garment shapes for every chest size, the shape of female armor, body shapes for every garment, loose clothing on large bodies, shoulder armor clear of the head, cut limbs that are not hollow, robes while sitting and kicking, plates that follow one bone, armor sizes that do not stretch, cloth outside of the body in fast attacks, and weights of loose clothing.

## Decisions for the owner

1. **How exact should the remake be?** The recommendation is to keep the outline, the parts and the colors of every original, and to add only material, thickness and small details.
2. **Should the paid interface of Google be used?** The recommendation is yes, with a limit of 200 dollars. The subscription is enough for the pilot.
3. **May Pixal3D be used?** Its licence file allows it, but its download page carries a mark against the European Union. The recommendation is to leave it out. The plan does not need it, and Meshy can take its place when a design needs sculpted detail.
4. **Which characters with their own body belong to the project?** The recommendation is the 20 most common ones, after all equipment is finished.
5. **Should belts and gauntlets become visible?** KOTOR never showed them. The recommendation is to decide this after the equipment is finished.
6. **May scripts that build KOTOR's hilts and weapons be public?** They hold no files of the games, but they describe its designs. Until the owner decides, they stay outside of the repository.

## Files of the study

All files are in `tools/mpfb_mannequin/work_mpfb/equipment_study`. Git ignores this folder.

| File | What it is |
|---|---|
| `route_tests.png` | The sheet with all route tests beside the originals |
| `reference/proto` | The reference pictures of 9 items |
| `reference/proto_all.png`, `reference/passes_all_six.png` | An overview of the items and of the six kinds of pictures |
| `scripts/reference_pictures.py`, `reference_pictures_blender.py` | The prototype of the owner's script |
| `scripts/hilt_kit.py` | The hilt as a script |
| `scripts/armor_from_original.py` | The heavy armor from the original mesh |
| `scripts/robe_mesh.py`, `scripts/robe_drape.py` | The robe from the original mesh, and its cloth simulation |
| `scripts/pixal3d_run.py` | The test of Pixal3D |
| `scripts/fit_armor.py`, `fit/armor_rigid.png` | The test of the fitter with the heavy armor |
| `scripts/plate_test.py`, `routes/plates_on_bodies` | The test of the new rule for plates |
| `scripts/uv_overlap.py` | How much of an original texture is used twice |
| `inventory` | The counted items, models and characters |
| `physics` | The timing of the cloth solver |
| `research` | The web pages that were read, saved on 22 December 2026 |
