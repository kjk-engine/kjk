# Hair, beards and brows

This plan describes how the hair of the new characters becomes as realistic as possible while it costs almost no frame time. It covers head hair, beards, moustaches, stubble and eyebrows. It was written on 27 December 2026.

Read these documents with it.

- `docs/HERO-CHARACTERS-PLAN.md` describes the new heads, the hair file `.kjkhair` and the material keys.
- `docs/TEXTURE-MAPS.md` describes the hair shader's texture channels and keys.
- `docs/CHARACTER-SYSTEM-PLAN.md` holds the budgets for characters.
- `docs/PREPASSES.md` describes the depth prepass, which decides most of the cost of hair.

Every statement in this plan has one of three sources. "Tested" means that the author ran it and looked at the result. "Read" means that it comes from a web page, a paper or our source code. "Estimate" means that it is a guess with a stated reason.

## Short answers

**Can we get hair like the pictures of mesh-2-hair?** Those pictures are not what the tool makes. The four pictures in its README come from an image generator, and the files carry a label from Google that says so. We ran the tool on its own two examples. The big locks look natural, but the hairline, the roots and the area around the ears are broken. Our goal is therefore the look of those pictures, but not the method of the tool.

**Is mesh-2-hair fast?** No. One head of hair has 2.0 to 4.6 million triangles and 152 to 229 MB of vertex data. Our Bastila hair has 41,274 triangles and about 3 MB.

**What do we take from it?** We take the first half of the tool. It turns a sculpted block of hair into strands that follow the sculpted locks. This solves our biggest problem of shape, because our hair lies on the head like a smooth cap. That half is under the MIT license and runs without a browser.

**How does the game draw the hair?** It draws flat strips with a picture of strands on them, which are called hair cards. We already use cards. The new cards are computed from real strands, and each point of a card stores how much hair lies between it and the light.

**What does it cost?** The target is at most 0.10 ms of graphics card time in normal play and at most 0.35 ms when a face fills the screen. These are targets for 2560x1440 on the RTX 4070 Ti SUPER. The present hair already stays within these two targets. It does not in a crowd of 40, where it takes 0.4 to 0.7 ms and the target is 0.15 ms. The section "Step 0" has the measurements.

**What comes first?** First we fix the light, because that improves all 12 hair styles and all 4 beards at once and needs no new hair. A small test showed that the light helps, but that it does not hide the cap-like shape. Then we cut the cost. Then we make Bastila's new hair as the proof, and the owner decides whether it is good enough. All other styles follow after that.

## What we found

### mesh-2-hair

All numbers in this table are tested. They come from version `7024f03` with the tool's own settings.

| | Example 1, short hair | Example 2, long hair |
|---|---|---|
| Triangles of the sculpt that goes in | 37,884 | 8,094 |
| Strands, default setting | 25,107 | 21,195 |
| Triangles, default setting | 2,008,560 | 2,204,280 |
| Triangles, setting "Natural Fibers" | 4,005,600 | 4,595,760 |
| Vertex data, default setting | 152 MB | 165 MB |
| Time to compute on our PC | 48 seconds | 31 seconds |
| Triangles when exported as cards | 36,064 with 644 cards | not measured |

| Part of the tool | Our verdict |
|---|---|
| Sculpt to strands (stages 1 to 4) | We use it. The strands follow the sculpted locks well, and the outline looks natural. |
| Roots and hairline | We do not use them. Strands start in clumps, cross each other at the parting and leave holes at the forehead and the ears. |
| Export as cards | We do not use it. The cards are thin and leave large holes. Our test picture did not include the dark cap that the tool puts under the hair, so the holes look somewhat worse there than inside the tool. |
| Shader | We do not use it. It knows one lamp and no shadows inside the hair. Our own hair shader is already better. |
| Moustache | We do not use it. The moustache in the test came out as an even strip, like a brush. |
| Movement | We do not use it. It simulates strands on the processor. Our engine has its own strand solver, which already knows the body's shape, the floor and the wind. |
| License | The hair code is MIT. The 3D editor around it, `studio-engine`, is GPL-3.0. We must not copy anything from the editor. |

The best result of the test was the sculpt itself. An image-to-3D service had made it, and its locks already look like a real haircut.

### Why our hair looks like a wig

We compared our engine pictures with the target picture of Bastila and with published work on hair in games.

1. **The hair has no shadow inside itself.** The game leaves out a character's own shadow, so the hair does not darken itself or the face below it. Only a painted value for each strand and a weak shadow from the screen's depth darken it. Epic calls this shadow "vital" and MachineGames calls it "absolutely critical".
2. **The shape is a cap.** Our styles start from finished hair meshes of MakeHuman. The cards lie side by side at the same height, so there are no real locks, no gaps and no overlaps.
3. **The ends of the cards show.** On blond hair, small steps and rectangles are visible where one card ends on top of another.
4. **The hairline is a hard edge.** Short hairs stand along the edge, but the hair behind them starts at full thickness at once.
5. **Every strand has nearly the same color.** Real hair has lighter tips, darker roots and single strands in other tones.
6. **Beards end like a cut brush.** The lower edge is blunt, the upper edge on the cheek is a clear line, and no skin shows between the hairs.
7. **Brows look like make-up.** They are painted pictures with a smooth edge.

### Where our frame time goes

These facts are read from our code, except for the counts, which are measured from our files.

- **There is no hair for the distance.** Each style has 28,080 to 42,718 triangles, and the game draws all of them at 1 metre and at 50 metres. Only the graphics setting Medium or Low picks a smaller model, and even Low still draws 6,664 to 11,600 triangles.
- **Cards lie many layers deep.** We counted the cards behind each hair pixel for six styles, seen from the front at an angle of 35 degrees. The mean is 10 to 14 cards for full hair and 6 for the buzz cut. After the cut-out, 6 to 8 of them still hold a strand at that pixel, and 2 on the buzz cut. In the worst 1% of the pixels, 24 to 44 cards lie on top of each other. The count includes the hair on the far side of the head.
- **The thin loose strands are drawn separately.** They are blended, so the game has to sort them, and they have no motion data. This makes them smear with DLSS and TAA. On Bastila they are 11,914 triangles.
- **Beards are drawn in 9 to 20 pieces.** A mesh in the original file format can follow 16 bones at most, so our tool splits each beard.
- **The buzz cut is one of the most expensive styles.** It has 56,160 points for hair that is a few millimetres long.
- **One style needs about 54.5 MB of graphics memory.** Each style has its own set of pictures at 4096x4096.

### Two faults, found and repaired

Both faults were real. Both are repaired on the branch `feat/hair`.

1. **Hair was drawn in the wrong order with MSAA.** The hair shader leaves the depth to the depth prepass. With MSAA, which is the default, the game empties that prepass while the graphics card is not busy. Then nothing stored the depth of the hair, and cards at the back covered cards at the front. On Bastila, large parts of the hair above the forehead looked as if they were missing. Hair now stays in the prepass at all times (`NeedsDepthPrepass` in `crates/game/src/prepasses.rs`).
2. **The strand solver grabbed the new hair.** It took every skinned mesh whose name contains "hair" and that also follows the neck. On Bastila it turned 42 cards into simulated strands, which it moved apart from the cards around them. The solver now moves only the ponytails and the strands that hang free, which are a mesh of their own (`hd_tress`). It moves all cards of a ponytail as one strand (`Lock::bundle` in `crates/loose/src/tress.rs`).

### A first test of the light inside the hair

The method below stores 4 numbers in each point of the hair, which say how much hair lies toward each side. We tested this on the present Bastila hair. The test is a small picture program of our own that copies the main parts of our hair shader. It is not the game, and it says nothing about the frame time. The picture is small, with 240 pixels for a whole head.

- **The 4 numbers are exact enough.** We computed them from 64 directions and checked them on 64 other directions, for 3,000 random points. They explain 78% of the differences in the light. One number for each point, which is close to what we store today, explains 10%.
- **The sides gain the most.** The hair in front of the ear and behind the ear was much too bright. It becomes darker and warmer, and the ear gets a soft shadow.
- **The top of the head and the forehead hardly change.** Bastila's hair is combed back, so nothing stands between the lamp and her forehead.
- **The hair still looks like a cap.** The light alone does not make it real. It also needs the new shape from step 3.

The picture is `light_test_bastila.png` in the folder `hair_work/plan` on the branch `feat/hair` of the private repository `kjk-engine/remaster`. The left half shows the present light and the right half shows the new light. The scripts lie beside it. They are not in this repository, because the pictures show models of the original game.

## The method

### Strands are the master, cards are the copy

Every style is made of 40,000 to 60,000 real strands on the computer of the artist. For comparison, Epic's MetaHuman uses 50,000 strands at its highest level. The game never loads these strands. They serve three purposes.

1. The cards and their pictures are computed from them.
2. The light inside the hair is computed from them.
3. Blender renders them slowly and exactly. This gives us a reference picture with the same head, camera and lamps, so we can always compare the game with the truth.

The strands also stay useful later. If graphics cards become fast enough, the game can draw them directly.

### From an idea to strands

| Step | Who or what does it | Result |
|---|---|---|
| 1. Sculpt | The owner runs Meshy with a picture of the hairstyle on our own head. The skin is bright green, so the tool can tell hair from skin. | One block of hair with natural locks |
| 2. Guides | A script runs stages 1 to 4 of mesh-2-hair without a browser. | About 20,000 raw strands |
| 3. Clean guides | Our tool keeps 300 to 1,000 good strands and throws away those that cross, break or start inside the ear. | One guide for each lock |
| 4. Roots | Our tool places new roots evenly on our own scalp. The density falls to zero across the last 8 to 15 millimetres of the hairline. | Natural parting, temples and nape |
| 5. Growth | Each root grows a new strand out of the scalp, which then joins the nearest guide. | 40,000 to 60,000 strands without holes |
| 6. Detail | The tool gathers strands into locks, small locks and pairs. It then adds waves, strands that leave their lock, short baby hairs and loose hairs above the outline. | The finished groom |

Steps 2 to 6 are scripts. A new hairstyle therefore needs one sculpt and one settings file. For tied hair, braids and very curly hair, our present scripts already make usable curves. They can feed step 3 directly, without a sculpt.

We do not use Hair20k, USC-HairSalon, DiffLocks, HAAR or CT2Hair. Their licenses do not allow use in a released game.

### From strands to cards

1. The tool groups the strands of a style into 250 to 600 bundles that run the same way.
2. Each bundle becomes one card. Its middle line is the mean of the strands. Its width and its turn follow the bundle's real cross-section.
3. Thick bundles get a second card that crosses the first one. Without it, a lock looks like paper from the side.
4. A dark, closed cap under the cards hides the scalp. It is drawn without holes, so it also hides everything behind it cheaply.
5. The tool picks the 32 bundles that represent all others best and draws their strands into the shared picture.

A paper from 2025 by Zheng and others uses the same order of steps. In its tests, 512 cards took 0.8 ms in Unreal, and about 50,000 strands took 2.4 ms. We found no published code for it, so we write our own version. Our version does not need the paper's slow optimization of 46 to 60 minutes for each style at first.

### Shared pictures

Styles of the same kind of hair share one set of pictures. There are four sets: straight, wavy, curly, and short. The short set serves beards, brows, buzz cuts and hairlines.

Each set has 2048x2048 pixels and holds 32 cards of 256x512 pixels. A strand gets as many pixels across as today, because a card is narrower than our present ones. It gets fewer pixels along its length, where hair hardly changes.

| | Today | Plan |
|---|---|---|
| Pictures for one style | about 54.5 MB | 16.8 MB, shared with all styles of its kind |
| Pictures for a room with 12 different styles | about 650 MB | at most 67 MB for all four sets |

The channels stay the same as today, so the shader can read old and new hair.

### Light inside the hair

This change improves every present style at once.

A tool sends rays from each point of a card in all directions and counts how many layers of hair lie in the way. The result is stored as 4 numbers for each point. One number says how deep the point lies. The other three say on which side the hair is thinner.

The shader uses these numbers for every lamp.

1. It works out how many layers of hair the light has passed. This takes one multiplication for each lamp and needs no shadow map.
2. It weakens the light by that number. Dark hair swallows more light, and blond hair lets more of it through.
3. Light that has passed several strands takes on the color of the hair. This gives blond and red hair its glow.
4. The highlights fade inside the hair, so only the outer strands shine.
5. The light of the room uses the same numbers, because most of KOTOR's rooms are lit by it.

The points of the face and the neck get the same 4 numbers. The hair then throws a soft shadow on the forehead, the temples, the ears and the neck.

The numbers need no new memory on the graphics card. Every point already has a color of 16 bytes, which is always white on hair. The 4 numbers take its place. This also matters for the Mac, where no further vertex buffer fits.

MachineGames used this idea in "Indiana Jones and the Great Circle" and called it "essentially free" for any number of lamps. Its limit is strong movement of long hair, because the numbers belong to the hair at rest. The three direction numbers turn with the bone that carries the hair, so a turning head stays correct.

### Color

A style no longer gets its color from a painted tint alone. The hair color is described by the amount of dark pigment, the amount of red pigment, the share of grey strands and the amount of bleached tips. The shader already knows the number of each strand and the place along it, so this costs nothing extra. The character creator shows these four as sliders. Free colors for dyed hair stay possible.

### Drawing it cheaply

1. **Everything is cut out and nothing is blended.** The thin loose strands move into the same mesh as the rest. The game no longer sorts them, and DLSS and TAA receive their motion.
2. **The depth comes first.** The game first writes the depth of the hair, and then lights only the strand that is in front. With MSAA, the hair writes its depth in a small pass of its own.
3. **Strands never get thinner than a pixel.** Farther away, a strand is drawn wider and covers a smaller share of the pixel's samples. Hair then neither flickers nor thins out with distance.
4. **One draw for each head.** Hair and loose strands are one mesh. All pieces of a beard become one mesh when the game loads it, because the limit of 16 bones belongs to the file and not to the graphics card. We still have to confirm this for the Mac.
5. **Screen-space shadow is off for hair.** `docs/LIGHTING-PLAN.md` says that it draws dark streaks on hair cards. The 4 numbers do that job better.

### Levels of detail

The game picks a level by the height of the head on the screen. It does not use the distance, because a conversation camera zooms in. The new bodies already work this way (`crates/game_render/src/body_levels.rs`), so hair copies their code. The heads themselves still have no levels for the distance.

| Level | Height of the head on the screen | Head hair | Beard | Brows | Typical case |
|---|---|---|---|---|---|
| 0 | over 350 pixels | 12,000 to 15,000 triangles | 5,000 to 6,000 | 1,000 | Conversations and photo mode |
| 1 | 90 to 350 pixels | 4,000 | 1,500 | 300 | The player's own character in the usual camera |
| 2 | 30 to 90 pixels | 1,000 | 400 | painted on the skin | People across a room |
| 3 | under 30 pixels | 300, closed and without holes | painted on the skin | painted on the skin | Crowds |

These numbers are estimates based on Epic's table for MetaHuman and on the size of a head at 1440p. With a field of view of 60 degrees, a head is about 100 pixels high at 3 metres and 30 pixels at 10 metres.

- Shadows and ray tracing always use level 2.
- The setting Medium starts at level 1, and Low starts at level 2.
- A smaller level is only shown where its faults are smaller than about half a pixel, as with the bodies. The change then needs no fade, and a fade would cost time.
- We do not thin out the present cards by hand. The tool computes the cards of each level again from the strands, with a fixed number of triangles. That is the retopology of the hair.
- The teeth, gums and tongue of a head need levels too. On the finished Bastila they have 49,960 triangles, more than her hair with 39,098, and they are drawn even when her mouth is closed.

### Movement

- **Short hair** follows the head and does not move on its own. That costs nothing.
- **Long hair, ponytails, braids and long beards** get 1 to 4 chains of 3 to 5 bones each. Our strand solver moves the chains, and the cards follow them like skin. Shadows, ray tracing and motion data then work without further code.
- One mesh never gets more than 15 chain bones, so it stays within the limit of the file format.
- The present solver would move every free point of the mesh on the processor. With chains it moves at most 20 points for a whole head.
- The game already limits how many bodies move at once to 4, 6 or 12. Hair chains follow the same limit.

## Beards, moustaches and brows

### Four lengths of facial hair

| Length | How it is made | Extra cost |
|---|---|---|
| Stubble under 1 mm | Only in the skin pictures. Each hair is a dark dot with a small shadow, a bump and a rougher spot. | None |
| 1 to 4 mm | The skin pictures, and short cards only along the outline of the jaw and the lip. | About 1,500 triangles close up |
| 4 to 20 mm | A full groom as cards over the stubble pictures. | 6,000 to 8,000 triangles close up |
| Over 20 mm | The same, with one or two bone chains for the free part. | The same, and at most 10 moving points |

The buzz cut works the same way. Its hair is painted on the scalp, and cards stand only along the outline. It then needs about 4,000 triangles instead of 28,080.

### What makes a beard look real

1. The skin under every beard has stubble, so skin and hair blend into each other.
2. The density falls toward the cheek and the neck across 10 to 20 millimetres. No line is visible.
3. Hairs in one place differ in length by up to 40%, and the lower edge gets thin points in place of a straight cut.
4. Beard hairs are thicker than head hairs and bend irregularly.
5. The hair grows in the directions that real beards have: down on the cheek, forward under the chin, and outward from the middle of the upper lip.
6. A moustache has several rows. The top row is short. The lowest row reaches 1 to 3 millimetres over the edge of the upper lip.
7. 3 to 10% of the hairs have another tone. An older man gets grey first at the chin.
8. Skin shows between the hairs at the corners of the mouth and under the lower lip.

Every root is tied to a point of the face, as today. The beard therefore follows speech, smiles and all face sliders.

### Eyebrows

Each brow is groomed as 300 to 500 single hairs in three directions: upward at the inner end, sideways in the middle and downward at the outer end.

- Close up, two thin layers of cards lie on the skin, and 40 to 60 single hairs stand out at the upper edge and at the inner end.
- The skin below gets the roots and a soft shadow.
- Farther away, the brow is only painted on the skin.
- Brows become cut out, so they move without smearing. Today they are blended.
- The creator gets sliders for thickness, density, length and shape.

Lashes keep their present form, because they need no strands. They only get fewer triangles at a distance.

## Budgets and how we measure

| Situation at 2560x1440 on the RTX 4070 Ti SUPER | Most graphics card time for all hair |
|---|---|
| Normal play with the player and 3 companions | 0.10 ms |
| A conversation with one face in half of the picture's height | 0.20 ms |
| A close-up where the head fills the picture | 0.35 ms |
| A crowd of 40 new characters | 0.15 ms |

| Other limits | |
|---|---|
| Processor time for all hair in a frame | 0.05 ms |
| Pictures on the graphics card, all kinds of hair together | 67 MB |
| Vertex data for one head of hair, all levels together | 3 MB |
| Draws for one head in each pass | 1 for the hair and 1 for the beard |

These limits are targets. The closest published test is from 2023. A hair of 34,000 triangles took 0.458 ms when it covered 600x600 pixels, and 0.081 ms when it covered 150x150 pixels. That test ran on an RTX 3080 and used a costly way to blend the strands, which we avoid.

`kjk bench --gpu` measures the time for each pass and not for each material. We therefore run each scene twice, with and without hair, and take the difference. A new switch `KJK_HAIR=off` hides all hair for this purpose.

### How we judge the look

1. Studio and Blender render the same head with the same camera and lamps. The strands in Blender are the reference.
2. The tests use black, brown, blond, red and white hair, because blond and white hair show faults that dark hair hides.
3. Each style is shown from the front, from the side, from behind, at the temple, at the parting and against the light, both at rest and while it moves.
4. Two judges who do not know which picture is new compare the old hair, the new hair and the reference. Astra and Neon do this, as in earlier work.
5. The owner has the last word on Bastila.

## Order of work

Each step ends with something that can be seen or measured. Steps 1 and 2 improve everything that exists, even if we stop there.

### Step 0. Measure and repair

1. Add the switch `KJK_HAIR=off` and a test scene with 1, 4 and 40 new characters.
2. Measure the present hair with MSAA, TAA and DLSS.
3. Test the two faults from the section "Two faults to check first" and repair them.

This step is done when a table shows the cost of the present hair in all four situations.

**Result of 2026-12-27.** Both faults are repaired. The table shows how much graphics card time all hair takes with the finished Bastila, after the repairs, at 2560x1440 on the RTX 4070 Ti SUPER. Her hair has 39,098 triangles, with the loose strands.

| Situation | MSAA 4x (default) | TAA | DLSS Quality | Target |
|---|---|---|---|---|
| Close-up, the head fills most of the picture | 0.07 ms | 0.09 ms | 0.06 ms | 0.35 ms |
| Conversation, the head has 40% of the picture's height | 0.06 ms | 0.04 ms | 0.04 ms | 0.20 ms |
| Four characters in front of the player | 0.07 ms | not usable | 0.04 ms | 0.10 ms |
| 40 characters, 4 to 10 metres away | 0.7 ms | not usable | 0.4 ms | 0.15 ms |

- The PC was busy with other work, so the small numbers are only exact to about 0.03 ms. The two rows marked "not usable" had too much noise.
- The graphics card changes its clock speed. The first three rows are scaled to its full speed with the help of two passes that always do the same work. The script is `kjk-hair-work/cost.py` on the branch `feat/hair` of `kjk-engine/remaster`. The crowd ran at full speed and needed no correction.
- The shadow of the hair is not in these numbers. The switch hides it only when the game starts with `KJK_HAIR=off`.
- The crowd takes about 4.1 ms on the graphics card with hair and 3.4 ms without it. The whole frame took about 13 ms, because the processor was the slower part. Hair is not the reason for that.

### Step 1. Light inside the hair

1. Write the tool that computes the 4 numbers for each point, for hair, beards, faces and necks.
2. Store them in `.kjkhair` version 2 and in the finished model.
3. Change the hair shader and the skin shader so that they use the numbers.
4. Compute the numbers for all 12 styles and 4 beards.

This step is done when three things are true. The hair around Bastila's ears is no longer too bright. A style with hair over the forehead, such as the bob, throws a soft shadow on the skin. The cost in a close-up has not risen by more than 0.02 ms.

### Step 2. Lower cost

1. Move the loose strands into the main hair mesh and stop blending them.
2. Join the pieces of the beards when the game loads them.
3. Build levels 1 to 3 for all present styles and add the switch by screen height.
4. Use level 2 for shadows and ray tracing.

This step is done when all four situations stay within the budget.

### Step 3. Bastila as the proof

**The owner's wishes of 2026-12-27 and 2026-12-28.** Bastila has two ponytails, one on each side of the nape, as in the original game. The single ponytail of the first version and the two braids of the second version were both wrong. The hair must move visibly in the wind. The metal bands and the hair above them must move too, but less than the ponytails, because a band that stands still looks fake. Films for the owner show the head on the new body and in the owner's own light settings, never on the classic body. The hair must not look flat beside the classic hair, which has clear shine and volume. Comparisons for the owner show how a character looked before the hair work started beside how it looks now, and not single repairs. The lock that swept over her forehead is gone, because it looked like a headband and came close to the diagonal lock that the owner rejected on 2026-12-15. On 2026-12-29 the owner chose the final form. A broad upper strand crosses the hairline as in the original game, no hairs of the hairline show under it, and a thin lower strand lies on the forehead.

On 2026-12-28 the owner judged the second film. The hair whipped too fast in the wind. The ponytails went into her upper back, and the hair at the sides went into her cheek and jaw. The hair also had too much volume. "Flat" had meant the look of the surface and not the volume. Later versions answered these points, and on 2026-12-29 the owner said yes to the look. That version has 34,804 triangles and is the reference for everything after it.

**Fewer triangles.** The tool `tools/hero_human/hair/fewer.py` makes level 0 from the approved hair. It takes about 50 seconds and works in five steps.

1. It cuts off the ends and sides of the strips that no direction of view shows.
2. It keeps only the points that a strip needs for its bends. The error stays below 0.4 mm, and close to metal below 0.1 mm.
3. It removes whole strips in nine rounds. Each round looks at the hair from many directions and takes the strips that the picture misses least. Strips that cover skin cost much more, because bare skin shows at once.
4. It looks for spots where skin came to light and puts back the strips that cover them best.
5. It stops with an error when too much skin still shows. The style then needs more triangles or a better lowest layer.

The closed lowest layer always stays, because it covers the scalp from every direction.

About a third of the triangles were never visible or smaller than a pixel. Straighter strips alone would have saved only 8 percent. The result has 15,000 triangles, and 1,890 of them are metal. The owner said yes to this version on 2026-12-30, also on Bastila's new face. The levels for distance and a new measurement of the cost come next.

**The metal bands and the scalp.** On 2026-12-30 the owner found hair that came through the metal bands, and bare skin at the parting above the neck. Both had several causes, and each cause can return in any other hairstyle.

| Fault | Cause | Repair |
|---|---|---|
| Hair came through a band at rest. | The hair was wider than the band. | `tails.cinch` ties the hair tightly at each band. |
| Hair came through a band in the wind. | The band moves as one stiff piece, and each point of the hair moved on its own. | All hair inside a band now moves exactly as the band does (`Grip` in `crates/loose/src/tress.rs`). |
| Skin came through the hair at the parting when she bent her head. | The skin of the nape follows the lower neck by half, and the hair followed only the head. | Hair that lies on the skin follows the same bones as that skin (`hair_fit.bone_shares`). |
| A strip of skin beside the parting had no painted hair. | The painter treated the parting as an edge of the hair. | The scalp is dark on both sides of a parting, with a thin lighter line in the middle (`scalp.grow`). |
| The reduction opened a gap beside the ponytail. | It looked for bare skin only under hair that never moves. | It judges skin in each view, counts the hair above a tie as cover, and always keeps the closed lowest layer. |

The tool `tools/hero_human/hair/check.py` looks for all of these faults in a finished head. It bends and turns the head in eight ways and measures the scalp that shows. It also counts the hair that cuts a metal band, and it finds holes in the painted hair of the scalp. The finished head has 15,000 triangles, no cuts and no visible scalp in any of the eight poses.

The first plan for this step had four parts.

1. The owner makes the sculpt of her hair with Meshy. Her target picture and our own head with green skin are the input.
2. Build the groom tool and the card tool with this one hairstyle.
3. Render the reference in Blender and compare.
4. Give her new brows, because the face is judged as a whole.

**The owner decides here.** If the new hair does not clearly beat the present hair, we stop making new styles. We keep steps 1 and 2 and look for the reason first.

### Step 4. Beards and moustaches

1. Build the four lengths of facial hair with the short beard as the pilot.
2. Test it on a light face and on a dark face, with speech, a wide open mouth and a smile.
3. Redo the goatee, the long beard and the horseshoe moustache. Add a plain moustache and three strengths of stubble.

### Step 5. Movement

1. Add the bone chains for long hair, ponytail, braid and long beard.
2. Test running, jumping, falling, lying on the ground as a ragdoll, and the poses of conversations.

### Step 6. All styles

Every style is first made fairly well, and small wishes go on a list for later. The order is the list of KOTOR characters whose faces come next, and after that the general styles of the character creator.

Hair under hats, hoods and masks is rebuilt at the end of this step, because it is cut from the finished styles. The Equipment agent needs to know the date, since masks and straps are fitted to the hair.

### Step 7. Into the game

1. Bake finished characters with all four levels.
2. Add tests for the triangle counts, the number of draws, the file version and the memory.
3. Update `docs/HERO-CHARACTERS-PLAN.md`, `docs/TEXTURE-MAPS.md` and `tools/hero_human/README.md`.

## How we make the other styles quickly

Bastila's hair took four days. The owner made 17 remarks about it, and most of them could have been avoided.

| Kind of remark | Number | What prevents it now |
|---|---|---|
| The style was not the one of the original game. | 5 | A design sheet that the owner approves before anybody models |
| The hair moved wrongly or not at all. | 4 | The movement test |
| Hair went through skin, clothes or metal, or bare skin showed. | 4 | `check.py` and the clipping test |
| The surface looked flat, or the hair had too much volume. | 2 | The hair shader, which all styles share |
| The film showed the wrong body or compared the wrong versions. | 2 | One fixed film scene for every style |

### The steps for one style

1. **Design sheet.** It shows the original character's hair from four sides. A short list beside it names the parting, the ties, the metal, the loose locks and the hairline. The owner says yes or corrects the list. Nobody models before that.
2. **Draft.** The recipe of the style puts shared parts together: the closed lowest layer, the parting, the ties and bands, the ponytails, the loose locks, the hairline and the painted scalp. `look.py` draws six views without the game in about 5 seconds. A draft and its pictures take about half a minute, so many tries fit into an hour.
3. **Finished style.** One command reduces the style to 15,000 triangles, checks it and draws it. That takes about two minutes, and three styles run at the same time.
4. **Checks.** The owner sees nothing before every check passes.
5. **Game.** The head goes into the fixed film scene, which shows it standing in the wind, running and from all sides. This scene exists for Bastila. The men's styles need the same scene with Carth, which is still to be made.
6. **Approval.** The owner gets one page for each style with the original beside the new hair.

### Checks for every style

| Fault | Check |
|---|---|
| Bare scalp, at rest or when the head bends | `check.py`, in eight poses and 26 directions |
| Hair that cuts a metal band | `check.py` |
| Holes in the painted scalp | `check.py` |
| Too many triangles | `check.py`, at most 15,000 |
| Blunt starts of locks that come to light | `fewer.py` puts the hair above them back |
| Hair inside the skin | `build.py` stops with an error |
| Whipping, trembling or stiff hair | The movement test, which measures the speed of the tips while she stands and runs |
| Hair that goes into the clothes | The movement test, which measures how deep and how often |

Each new fault that the owner finds first becomes a check. Then it is repaired in the shared code, so that all styles get the repair. Only after that is the single style changed. After every change of shared code all styles are built again.

### A trial with all eleven other styles

On 2026-12-30 all other styles went through the new steps as they are, without any change to their shape. The quick pictures show no clear difference between the full and the reduced versions.

| Style | Triangles before | Triangles after | Result |
|---|---|---|---|
| Carth | 33,788 | 15,000 | All checks pass. |
| Short cut | 36,416 | 15,000 | All checks pass. |
| Bob | 32,320 | 14,958 | All checks pass. |
| Long hair | 41,600 | 14,986 | All checks pass. |
| Afro, male | 42,260 | 14,999 | All checks pass. |
| Afro, female | 42,718 | 14,999 | All checks pass. |
| Ponytail | 35,292 | 14,990 | Up to 32 mm² of scalp showed at the front hairline. Repaired on 2026-12-31. |
| Braid | 41,170 | 14,999 | Up to 67 mm² of scalp showed at the front hairline. Repaired on 2026-12-31. |
| Short and swept back | 40,888 | 15,000 | Up to 27 mm² of scalp showed at the nape. Repaired on 2026-12-31. |
| Buzz cut, male | 28,080 | 14,798 | All checks pass since the repair of 2026-12-31. |
| Buzz cut, female | 31,072 | 14,864 | All checks pass since the repair of 2026-12-31. |

The five repairs were these.

- **Ponytail and braid.** The thin pieces along the hairline were among the first ones that the reduction took out. They now count nine times as much. Above each ear a closed layer is new on the skin. The hair stands up to 17 mm away from the head there to clear the ear, and one looks in under it from behind when the head bends down.
- **Short and swept back.** Its closed lowest layer ended 7 mm before the nape line. It now ends 2 mm before it.
- **Both buzz cuts.** They have fewer strips, which stand farther apart and are wider. The painted scalp shows the density, so the pictures look the same.

Every recipe now makes at most 15,000 triangles by itself. `build.py --count 0` keeps all of them.

The checks do not judge the shape. Several of these styles still lie on the head like a cap, and none of them has moving parts yet. That is the real work on each style.

### Order

1. The five styles with a fault are repaired, and all styles have at most 15,000 triangles. This was done on 2026-12-31.
2. The styles follow in the order of the characters who wear them. Carth comes first.
3. The styles of the character creator come after that, and the beards with them.

## Which files change

| Part | Files |
|---|---|
| Groom tool and card tool | New files `groom.py`, `guides.py`, `cards.py` and `light.py` in `tools/hero_human/hair/` |
| Running mesh-2-hair | A small script in `tools/hero_human/hair/mesh2hair/` that downloads a fixed version and runs it. We do not copy its code into the repository. |
| Hair file | `tools/hero_human/hair_bank.py`, `crates/kjk_studio/src/creator/hair.rs` |
| Finished model | `crates/odyssey_mdl` writes the 4 numbers into the second set of texture coordinates, which hair does not use. `crates/game/src/scene.rs` moves them into the point's color. |
| Shader | `crates/game_render/src/odyssey_hair.wesl`, `odyssey_hair_cut.wesl` and `odyssey_skin.wesl` |
| Depth and levels | `crates/game_render/src/material.rs`, `spawn.rs`, and a new small module for the choice of the level |
| Movement | `crates/loose_wear/src/hair.rs` |

The work belongs on a new worktree from the newest commit of `origin/feat/character-system-slice1-2`. The main checkout is 228 commits behind it and holds unfinished changes of other work.

## What we decided against

| Idea | Reason |
|---|---|
| Drawing real strands in the game | Published games need 1.6 to 4 ms for it. That is at least 4 times our whole budget. |
| Drawing the output of mesh-2-hair | It has 2.0 to 4.6 million triangles for one head. |
| Generating strands on the graphics card from a coarse hair mesh | It is the fastest known way to draw strands. It needs mesh shaders, which are still experimental in our graphics library wgpu. |
| Sorting transparent strands exactly | It costs more than the lighting itself. DLSS, TAA and MSAA already soften the cut edges. |
| Shadow maps for the hair | They have to be drawn again for each lamp. The 4 numbers work for all lamps at once. |
| Finished hair from MetaHuman | The rules of the project forbid assets under the Unreal license. |

## Risks

| Risk | What we do |
|---|---|
| Cards lose the fine look of the strands. | The reference picture in Blender shows how much is lost. If it is too much, level 0 may use up to 30,000 triangles, because it is only drawn in close-ups. |
| The sculpt from Meshy has a wrong hairline. | We only use its locks. Our own tool makes the roots and the hairline. |
| The stored light is wrong when long hair moves far from its place. | The strength of the shadow fades with the distance that a chain has moved. |
| Very curly hair does not work as cards. The paper names the same limit. | The afro styles keep their present form and only receive the light, the levels and the shared pictures. |
| A change of level shows as a jump. | Each level is checked in a film with a slow zoom. |
| A change to the hair breaks masks and hoods. | The Equipment agent gets each finished style before it replaces the old one. |

## Sources

- mesh-2-hair: https://github.com/vibegameengine/mesh-2-hair
- Light inside the hair, Indiana Jones and the Great Circle, 2025: https://www.advances.realtimerendering.com/s2025/content/Strand%20Hair%20in%20IJGC%20-%20Final%20Slides%20(Post-Conference).pdf
- Hair shading in Unreal, Karis, 2016: https://blog.selfshadow.com/publications/s2016-shading-course/karis/s2016_pbs_epic_hair.pptx
- Cost of hair made of triangles, Gerard, 2023: https://arxiv.org/abs/2302.06468
- Cards from strands, Zheng and others, 2025: https://arxiv.org/abs/2505.18805
- Levels of detail of MetaHuman: https://dev.epicgames.com/documentation/metahuman/platform-support-and-lod-specifications-for-metahumans
- Hashed alpha testing, 2017: https://cwyman.org/papers/i3d17_hashedAlpha.pdf
- Hair meshes, Bhokare and others, 2024: https://www.cemyuksel.com/research/hairmesh_rendering/Real-Time_Hair_Rendering_with_Hair_Meshes-SIGGRAPH24.pdf
- Strand hair in Dragon Age: The Veilguard: https://www.ea.com/technology//news/strand-hair-dragon-age-the-veilguard
- Follicle pictures for stubble in Unreal: https://dev.epicgames.com/documentation/unreal-engine/generating-groom-textures-in-unreal-engine
