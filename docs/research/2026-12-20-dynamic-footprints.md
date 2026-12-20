# Dynamic footprints in the ground

Written on 2026-12-20 by the footprints conversation, before any code. It answers David's request of the same day. Characters leave footprints in the ground as they walk. The static boot prints baked along the worn track go away. The static animal prints, crumbs, pebbles, leaves and twigs stay.

Nothing is built yet. The note ends with five questions for David.

## Terms

- **A print.** One boot print pressed into the floor. It is a stamp of the kind "print" (`crates/game/src/ground_stamps.rs`), drawn from one of the boot pictures of the area's stamp pictures.
- **A static print.** A print that a trail rule of the stamps file places when the area loads. Today's boot prints and animal prints are static.
- **A dynamic print.** A print that a character leaves while the game runs.
- **The print list.** The dynamic prints of the loaded area, kept in memory and on the graphics card.
- **The canvas.** The floor's relief seen from above around the camera (`docs/research/2026-12-17-ground-canvas.md`). The floor's parallax and the relief's shadows read it.
- **A tile.** A square of 32 by 32 texels of one level of the canvas. It is the unit the canvas's update pass draws.

## The design in short

1. A character's foot leaves a print at the moment the foot comes down, at the place and heading of the foot itself.
2. A dynamic print is an ordinary print stamp. The floor shader and the canvas draw it with the code that draws the static prints today, so it looks the same, holds water the same way and catches the light the same way.
3. The dynamic prints live in a list of fixed size on the graphics card. A new print writes 32 bytes for itself and at most 128 bytes into an index. It then asks the canvas to draw again only the tiles it touches.
4. Where prints overlap, the print pressed deepest at each point decides the floor there. The result is one dent.
5. The list holds 16,384 prints for an area, and at most 16 prints in any half-metre square. It takes about 1 MB.

## 1. Where a step comes from

Three sources were compared.

| Source | What it knows | What it lacks |
|---|---|---|
| KOTOR's footstep events in the animations (`snd_Footstep`, `clip_events.rs`) | The moment of a step. | Which foot stepped, and where it is. Many clips have no such event, and the JA-rigged poses have none. |
| The simulation's footstep cycle (`footstep_cycle`) | A regular beat while a character walks or runs. | It is a clock. It does not follow the drawn legs, so a print would not sit under the boot. |
| The posed foot bones (`lfoot_g` and `rfoot_g`, `foot_plant.rs`) | Which foot, where it is, which way it points, and when it comes down. | It exists only for characters posed this frame. |

**Chosen: the posed foot bones, with the walk itself as the fallback.**

- **Near the camera.** kjk poses the 16 characters nearest the camera within 30 m on every frame, and the camera's own character is always among them (`cast.rs`, `POSED` and `POSE_RANGE`). For each of them, kjk already measures how high each foot is lifted, as a share of the leg's length, to time the footstep sounds (`ambience.rs`, `FootTracker`). A foot leaves a print when it has been lifted by more than 5.5% of the leg's length and then comes down to 1.2% or less. These are the footstep sound's own thresholds, so a print appears on the frame its step is heard. The print lies under the middle of the sole and points the way the foot points. This works for every clip a humanoid plays: a walk, a run, a sidestep, a lunge in a fight, a turn on the spot.
- **Farther away.** A character that is not posed on every frame leaves prints from its walk alone. It leaves one print for each half stride it covers on the ground, left then right, 9 cm to each side of its path, pointing along its path. The half stride is 0.38 m at a walk and 0.75 m at a run for a human, scaled with the leg's length. These prints are seen only from far away, or later, when the camera comes to them.
- **A landing.** A character that lands from a jump leaves both feet's prints at once, at full depth.
- **Standing still.** A standing character's feet do not lift by 5.5% of the leg's length, so an idle character leaves no new print.

## 2. Who leaves prints, and which print

- **Who.** Every humanoid: the main character, the party and every other character whose body has two legs of thigh, shin and foot (`foot_plant::Legs`). Droids and beasts have no such legs, so they leave no print. This is the "creatures are deferred" of David's answer.
- **Which picture.** The stamp pictures hold three boot soles (a, b and c), each in two variants, plus a heel print and a toe print. A character keeps one sole for the whole area, chosen from its identity, so one character's trail reads as one person's. Each step picks one of the sole's two variants. The left foot's print is mirrored, as the static trails do today. A running step uses the toe print one time in four.
- **Size.** A boot picture covers a square of 0.40 m on the ground, and the sole in it is 30 cm long and 11 cm wide. The square is scaled by the character's leg length against a human's, between 0.8 and 1.3. A tall alien leaves a larger print than a short one.
- **Depth.** At full depth a boot picture presses the mud down by 17 mm and pushes a rim up by 4 mm around it. The static trails use 45% to 81% of that. A dynamic print uses the same range. A walking step starts at 60%, and a running step or a landing at 80%. The share is then multiplied by how soft the floor is at the foot (section 3). A step whose share falls under 25% leaves no print.
- **Age.** A print stamp has an age from 0 to 1. An older print is drawn softer and holds more water. A dynamic print gets its age once, when it is made, from how wet the floor is there: 0.15 on plain soil, and up to 0.6 on the wettest mud. The age never changes afterwards, so a print never fades.

## 3. Which floors take prints

A step leaves a print only if both checks pass at the foot's place.

1. **The ground draws soil there.** The area's ground file has layers (in 402dxn: the packed mud of the track, the moss, the plain soil and the mossy mud). A new table in the stamps file names the layers that take prints and how soft each is:

   ```toml
   [footprints]
   tags = ["boot"]
   depth = [0.45, 0.81]
   # How soft each layer of the ground file is. A layer left out takes no print.
   soft = { track = 1.0, soil = 0.8, mossy-mud = 0.6 }
   ```

   The softness at the foot is the layers' weights there, each multiplied by its softness. The weights come from the ground's mask, which kjk already keeps in memory for the area. Moss takes no print in this example, so a trail thins out and stops as it walks from the mud onto the moss. A floor that the ground does not draw at all (a rock ledge, a ramp of the Ebon Hawk) takes no print.

2. **The walkmesh agrees.** kjk traces straight down from the foot to the walkmesh, as the footstep sounds do, and reads the floor's kind (`collision::Ground`). Stone, metal, wood, carpet and water take no print. Dirt and mud take prints.

One case needs David's word (question 1). Parts of 402dxn's corridor are marked as grass in KOTOR's walkmesh, although the remaster draws mud there. The stamps file's own comments record this. If only dirt and mud counted, the prints would stop on those stretches. The proposal is that a walkmesh face marked grass takes prints wherever the ground's soil layers make up at least half of the floor there.

No print is made where the floor shape bake's pool is deeper than 2 cm. The level water there covers the bed, so a print under it would not be seen.

## 4. How a print reaches the floor

### Why a list and not a print map

David asked for a design where a new print does not redraw the canvas broadly. The brief's example was a persistent picture of the prints seen from above, which each step writes into with a small splat.

A picture of the whole area cannot hold the look David likes. The boot pictures have a texel of 1.6 mm, and the sole's tread reads because the floor shader draws each print from its own picture at that sharpness. An area's floor is 100 m across or more. A print map of such an area at 1.6 mm a texel would need more than 60,000 texels a side. A print map at an affordable size, for example 4 cm a texel, would turn every print into a soft dent with no tread.

A list keeps every print at its picture's full sharpness for 32 bytes. It gives the same benefit the example asked for: a step changes a few bytes and a few tiles, and nothing else.

### The list on the graphics card

The static stamps already go to the graphics card as one buffer of 32-bit words (`StampSet::buffer`, binding 74). The dynamic prints are a block of fixed size appended to that buffer. No new binding is needed, and the floor's material does not change. The block holds two parts.

- **The prints.** 16,384 places of 8 words each, in the layout of a static stamp: the centre, the turn, the picture's square, the depth and the age.
- **The index.** A grid of half-metre cells seen from above, kept as a table of 16,384 rows. A cell finds its row by a hash of its two coordinates. Each row holds up to 16 print numbers of 16 bits. The part of a print's square where its picture moves the mud is 13 cm by 33 cm for a human, and 17 cm by 42 cm for the largest character, so a print touches at most four cells.

A new print writes its own 32 bytes and writes again the one to four rows it touches, which are 32 bytes each. That is 160 bytes at most. The render world writes these bytes into the buffer in place, as it already writes the canvas's places (`ground_canvas.rs`). The buffer is never uploaded whole for a step.

### What the shaders do

`stamps_at` in `ground_stamps.wesl` is the one function that reads the stamps at a point. Both the floor shader and the canvas's update pass call it. It gains a second loop: after the static stamps of the point's cell, it reads the dynamic prints of the point's half-metre cell and treats each exactly as a static print. Because the code is shared, the floor's colour, tilt, pressed-smooth mud, pooled water and reflection, and the canvas's relief for the parallax and the shadows, all see the new print without further work.

A pixel in a cell with no prints reads 8 words and stops. A pixel in the most trodden cell tests 16 prints with a few multiplications each, and reads the pictures only of the prints that cover it. Today's static stamps already allow 32 stamps in a cell.

### What the canvas draws again

The canvas draws a tile again only when the camera's movement brings it into a level. It gains a second reason: a print was written over it. For each new print, the main world sends the print's box on the ground to the canvas's update pass. The pass adds, for each level whose square holds the box, the tiles the box touches.

| Level | Texel | A tile's side | Tiles a human's print touches | The largest character's, at most |
|---:|---:|---:|---:|---:|
| 0 | 2 mm | 6.4 cm | 20 | 36 |
| 1 | 4 mm | 12.8 cm | 8 | 12 |
| 2 | 8 mm | 25.6 cm | 4 | 6 |
| 3 | 16 mm | 51.2 cm | 2 | 4 |

A print therefore draws about 34 tiles again, which is 35,000 texels, and never more than 58 tiles, which is 60,000 texels. The pass tests each tile against the print's turned box, so the tiles its corners miss are not drawn. For comparison, a camera running at 10 m a second already draws about 200,000 texels of level 0 on every frame, and a full redraw of the canvas is 16.8 million texels. A party of three running at KOTOR's 5.4 m a second makes about 20 prints a second, which is one print every three frames at 60 frames a second.

A print outside the canvas's reach draws no tile. When the camera comes to it later, the canvas draws that floor for the first time anyway and reads the print from the list.

The print's bytes and its tiles are written in the same frame, before the floor draws. The floor never shows a print's colour without its relief.

### Far away and the lower presets

The floor shader reads the prints directly at every distance, so a print's colour, tread and water show wherever the floor is drawn. Its parallax and its relief shadow show only where the canvas covers the floor, which is within about 16 m of the camera at Ultra. David's answer 6 accepts this. On Medium and Low, which have no canvas, the prints show without parallax, as the static prints do today.

## 5. The merge rule

Today two overlapping static prints add their depths. Where two soles cross, the floor is pressed twice as deep, and one print reads as lying on top of the other.

**The new rule.** At each point, every print that covers the point proposes a height: how far it would press the mud down there, or how far its rim would push it up.

- Where at least one print presses the mud down, the deepest proposal wins. Proposals within 1 mm of the deepest are blended with it, so the line where two soles meet is a soft crease and not a hard edge.
- Where no print presses down, the highest rim counts once. Rims do not add up.
- The winning print also gives the tread's tilt at that point. The tread of the deeper sole therefore shows through the shallower one, as in real mud.
- How smooth the mud is pressed, and how much water the dent holds, already take the highest value among the prints. That stays.

The rule gives the same result whatever the order of the prints, so the floor shader and the canvas always agree, and no print needs to know which came first.

The rule applies to every print, static or dynamic. A boot that steps on an animal print merges with it. Two static animal prints that overlap also become one dent instead of a double-deep one (question 4).

A second, simpler merge happens in the list. A new print whose centre lies within 4 cm of an existing print of the same sole, and whose heading differs by less than 15 degrees, is not added. The existing print takes the deeper of the two depths. This covers a character that shifts its weight on the spot.

A whole leaf, a twig or a pebble under a boot stays as it is in this first version. It lies across the dent and is not pressed in or broken.

## 6. Persistence and the cap

Prints never fade and never disappear while the area stays loaded. Loading a save, or leaving the module and coming back, starts with no dynamic prints. Prints are not written into save games.

Two limits bound the memory and the cost.

- **16 prints in a half-metre cell.** When a step lands in a cell that already holds 16 prints, it replaces the oldest print of that cell. A cell with 16 prints has its whole surface trodden, so the oldest print is almost entirely covered by newer ones, and its removal changes little on screen. This limit also stops a character that walks the same patrol for an hour from using up the whole list. A patrol of 40 m can hold about 900 prints and no more.
- **16,384 prints in an area.** When the list is full, the oldest print of the area goes. The list prefers an old print that lies outside the canvas's reach, so the removal is not seen.

A human leaves about 2.6 prints for each metre walked and about 1.3 for each metre run. A party of three that runs the length of a 150 m corridor leaves about 600 prints. The list is full after about 27 such crossings on fresh ground, and later when the party treads the same path again.

| What | Size |
|---|---:|
| The prints on the graphics card, 16,384 of 32 bytes | 512 KB |
| The index on the graphics card, 16,384 rows of 32 bytes | 512 KB |
| The same on the processor, with each print's time and owner | about 1.2 MB |
| Bytes written to the graphics card for a new print | at most 160 |
| Canvas texels drawn again for a new print | about 35,000, at most 60,000 |

The canvas itself takes 64 MB at Ultra. The prints add under 2% to it. The numbers of this section are counts worked out from the design, not measurements.

## 7. Co-op

In co-op the host runs the world and each guest's machine draws it from the host's snapshots (`docs/COOP.md`). The feet's poses exist only on each machine's screen side, not in the world the host runs.

**Proposed.** Each machine makes the prints itself, by the same rule, from the same characters. Both players then see every character's trail in the same place. One print can lie a few centimetres apart on the two machines, because each machine poses the legs itself. A character that is near one player's camera and far from the other's leaves foot-accurate prints on the first machine and walk-rule prints on the second. They lie along the same path.

This has one limit. A guest who joins late does not see the prints made before it loaded the area. For that guest it is the same as a module reload.

**The strict alternative.** The host keeps the print list and sends it to the guests. Every print is then identical on every machine, and a late guest gets the list. This is a larger change. The world the host runs would have to pose every character's legs, or accept walk-rule prints only, and the snapshot format would gain the list. It is not proposed for the first version (question 2).

## 8. Removing the static boot prints

- The rule `[[trail]] name = "boots"` is taken out of `remaster/ground/402dxn.stamps.toml` and `remaster/ground/401dxn.stamps.toml` in the test bed. The `[footprints]` table of section 3 is added to both. The animal trail, the crumbs, the bits, the grit, the pebbles, the leaves and the twigs are not touched.
- Each file is backed up first. `401dxn.stamps.toml` gets the backup `401dxn.stamps.toml.bak-2026-12-20`. A file named `402dxn.stamps.toml.bak-2026-12-20` already exists from an earlier conversation and holds an older version, so 402dxn's backup is named `402dxn.stamps.toml.bak-2026-12-20-footprints` and the existing backup is left alone.
- The ground conversation (astra-ground) keeps its own copies of both stamps files and installs them into the test bed after its rounds. The HQ needs to tell it to drop the boots rule from its copies too. Otherwise its next install brings the static boot prints back.
- The engine keeps the trail rule, because the animal prints use it. "No static boot prints" is a rule about the content. The boot pictures stay in the stamp pictures, because the dynamic prints draw from them.
- A static trail gave the track boot prints before anyone walked on it. After this change a fresh area has only animal prints until characters walk. The other characters of the area will tread their own paths over time. If the first view of an area looks too untouched, a later option is to walk a few invisible characters along the track when the area loads, through the same code. It is not part of this work.

## 9. Where the code goes

Another conversation works on the foot of the walls and may change the ground's shaders. The new code therefore stays in files of its own where it can.

| File | Change |
|---|---|
| `crates/game/src/footprints.rs` (new) | The print list, the rule for a step, the floor checks, the two limits, and what is sent to the render world. |
| `crates/game_render/src/footprints.rs` (new) | The in-place writes into the stamps buffer. |
| `crates/game/src/foot_plant.rs` | One function that gives each posed foot's place and heading. |
| `crates/game/src/cast.rs` | About 15 lines that hand each posed character's feet to the new module, next to where the foot lifts are handed to the footstep sounds. |
| `crates/game/src/ground_stamps.rs` | The `[footprints]` table, and room for the dynamic block at the end of the buffer. |
| `crates/game_render/src/ground_stamps.wesl` | The second loop of `stamps_at` and the merge rule. |
| `crates/game_render/src/ground_canvas.rs` | The tiles touched by new prints join the tile list. |

`odyssey_ground.wesl` and `ground_canvas.wesl` do not change. They keep reading the same values from `stamps_at`.

## 10. How each round is shown

- A film of the main character and the party walking through the mud of 402dxn's corridor, then the camera coming back over the prints.
- The same on the soil of 401dxn's meadow.
- Close stills of two prints that overlap, and of prints holding water.
- A still with the existing debug view that paints prints red (`KJK_GROUND_STAMPS_DEBUG=1`), labelled as a debug picture, to check where prints were made and where the floor checks refused them.

All pictures are taken in the game's own light. Each round goes to `footprints/posts/r<n>/` in the test bed with a `body.md`.

## Questions for David

1. **Grass in the walkmesh.** Parts of 402dxn's corridor are grass in KOTOR's walkmesh but mud in the remaster. May a face marked grass take prints where the ground's soil layers make up at least half of the floor? The alternative is dirt and mud only, and the trails then stop on those stretches.
2. **Co-op.** Is it enough that each machine makes the prints by the same rule, with prints a few centimetres apart between machines and none of the earlier prints for a late guest? The alternative is a list kept by the host, which is a larger change to the world and the snapshots.
3. **The cap.** Are 16,384 prints an area and 16 prints a half-metre cell the right numbers? Doubling the area's number costs 1 MB more.
4. **The merge rule on static prints.** May the "deepest wins" rule also apply where two static animal prints overlap? Their overlaps become one dent instead of a double-deep one.
5. **Water over time.** A print's water is fixed when the print is made. Should a print instead fill slowly while it rains? It would be a later addition, and it changes old prints over time, which is close to the fading David ruled out.
