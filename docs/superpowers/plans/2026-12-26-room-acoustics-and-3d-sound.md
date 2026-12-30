# Room acoustics and 3D sound plan

**Date:** 2026-12-26
**Code checked:** `origin/main` at `93948d613`. Every file and line below refers to that commit. The work was moved onto `5530d711e` on 2026-12-27, so some lines have moved since.
**Changed in review:** the echo follows the controlled character's room, and the camera's only in conversations. The walls before a sound follow the character in the same way. The area's `EnvAudio` is not used. `docs/SOUND.md` describes the current behavior.
**Versions:** kira 0.12.5.

## Goal

A player should hear what kind of room they are in and where a sound comes from. Today every room sounds the same, and a sound is only placed to the left or the right.

The work comes in four steps, each its own pull request into `main`:

1. **Rooms.** Each room has the echo that the games' own data gives it.
2. **Walls and distance.** Walls muffle a sound instead of only lowering its volume.
3. **3D positions.** Every lightsaber has its own hum, and headphones can place a sound in front, behind, above and below.
4. **Doorways.** A sound round a corner comes from the open door it passes through.

Each step comes with a view in kjk Studio that shows what the step does. The view calls the same functions as the game, so it can't show something the game does not play.

Blaster bolts stay silent in flight. The shot and the impact are placed in 3D, and nothing plays in between.

## What the games' data says

Both games keep an acoustics number for every room: `EnvAudio` in each entry of the ARE's `Rooms` list. The GIT's `AreaProperties` has an `EnvAudio` for the whole area too. Both games also ship `soundeax.2da`, with the same 24 rows, which names the numbers:

| Row | Name | Row | Name | Row | Name |
|---|---|---|---|---|---|
| 0 | GENERIC | 8 | CAVE | 16 | CITY |
| 1 | PADDEDCELL | 9 | ARENA | 17 | MOUNTAINS |
| 2 | ROOM | 10 | HANGAR | 18 | QUARRY |
| 3 | BATHROOM | 11 | CARPETTEDHALLWAY | 19 | PLAIN |
| 4 | LIVINGROOM | 12 | HALLWAY | 20 | PARKINGLOT |
| 5 | STONEROOM | 13 | STONECORRIDOR | 21 | SEWERPIPE |
| 6 | AUDITORIUM | 14 | ALLEY | 22 | UNDERWATER |
| 7 | CONCERTHALL | 15 | FOREST | 23 | NOREVERB |

A survey of every module in both installs (2026-12-26):

| | KOTOR | KOTOR 2 |
|---|---|---|
| Areas | 106 | 74 |
| Rooms | 1207 | 1142 |
| Rooms with a number other than 0 | 1065 | 986 |
| Areas whose rooms have different numbers | 62 | 55 |

- The numbers fit the places. The sea floor on Manaan is UNDERWATER, and the sewers of Taris are SEWERPIPE.
- A few KOTOR rooms have a number that the table does not have (40, 60, 68, 72 and 88, in `m26ae` and `m02ab`). Some KOTOR areas do too, up to 92.
- The table has only names. It does not say how each kind of room sounds, so kjk needs numbers of its own.

`main` reads neither `EnvAudio` nor `soundeax.2da`.

## What the code does today

- **Placing a sound** (`crates/audio/src/spatial.rs:114`, `gains`). The two ears' volumes come from the distance and from how far the sound lies to the camera's right. Front and back sound the same, and height has no effect. These are Jedi Academy's rules on purpose.
- **Distance.** A normal sound is at full volume to 256 units (6.5 m) and silent at about 38 m. KOTOR's own sound objects and sound groups have ranges of their own (`Falloff::Range`).
- **Walls** (`crates/game/src/sound.rs:135`, `occluded`). One line is traced from the camera to the sound. A blocked sound plays at 25% (`MUFFLED`). A loop is checked again as things move. A sound that plays once is checked only when it starts.
- **Loops** (`crates/audio/src/mixer.rs`, `keep_loops`). Loops are held by name. Two lightsabers with the same hum are one sound, with both ears' volumes added up.
- **Tracks.** Voices, effects, music and movies each have a track. The sounds of menus play on the effects track.
- **Output.** The mix is stereo from start to end, because kira's frames are stereo. A device with more channels gets silence in the others (`docs/SOUND.md`, "Window and headless").
- **The simulation hears nothing** (`docs/SOUND.md`). Nothing in this plan changes the sim hash, saves, replays or co-op.

## Step 1: rooms

**Branch:** `dansan96/room-acoustics` (this one).

**Built and judged by ear.** The levels were kept on 2026-12-27. `docs/SOUND.md`, "Room echo", describes it as it is. It differs from the text below in these points:

- The numbers are read with the module's rooms (`asset_odyssey::module::RoomIr::acoustics`), not by `sound::area`, because Studio needs them without the area's sounds.
- The echo is kjk's own effect and not kira's reverb, because a room needs a size and a gap before the echo.
- A change of room does not glide. The last room rings out while the new one takes the new sounds.
- Conversations' voices echo at half strength (open point 4), and the echo is on at a low level (open point 1).

### In the game

1. **Read the numbers.** `asset_odyssey::sound::area` (`crates/asset_odyssey/src/sound.rs:566`) already opens the area's GIT and ARE when the module loads. It also gives each room's number by room name, and the area's. The result is not kept in the store, so no format version changes.
2. **Settle the number.** A room's number from 0 to 23 counts. Any other number falls back to the area's, and then to GENERIC. `[verify]` what the executables do with a number the table does not have.
3. **Find the room.** The listener's room is the one under the camera (`room_at_z`, `crates/game/src/scene.rs:2338`), as the weather already does for rooms that stay dry (`crates/game_render/src/weather.rs:448`). While the camera is over no floor, the last room counts. `[verify]` whether the executables take the camera's room or the character's.
4. **Play the echo.** A new `crates/audio/src/room.rs` holds the 24 kinds of room. The mixer gets a send track with kira's reverb. A change of room glides over about half a second.
5. **Keep the rest dry.** The effects track is split in two: the world's sounds, which echo, and the menus' sounds, which do not. Music, ambience and movies do not echo either.
6. **Setting.** `sound.room_echo`: off, low, medium or high. Off gives the same mix as today, sample for sample. The setting goes on the games' own Advanced Sound page (`optsoundadv`; KOTOR 2: `optsoundadv_p`). KOTOR's page has an EAX row there with a left and a right arrow (`BTN_EAX`), which fits it. kjk does not open that page yet: its button on the sound page is greyed (`crates/ui/src/screens/options.rs:1434`).

The 24 kinds are our own numbers, set by ear. No table is copied from another project: the usual list of these presets is in OpenAL Soft, which is LGPL.

kira's reverb has a decay, a damping and a width, but no size of the room and no delay before the echo. If a closet and a hangar sound too alike with it, the step writes its own reverb on kira's public `Effect` trait. This is decided by listening, before the settings and Studio work.

### In kjk Studio

- A change `AreaChange::RoomAcoustics(room, number)`. It follows `AreaChange::DryRoom` everywhere that one is handled (`crates/studio_core/src/settings.rs:54` and `199`, `crates/studio_core/src/editor.rs:2181`, `crates/kjk_studio/src/details.rs:1566`, `crates/kjk_studio/src/state/scripts.rs:1013`). It works for installed areas and new maps, with undo.
- A list of the rooms with their kind of room, by name, in the level's settings.
- An overlay that colours each room's floor by its kind, with a legend. It is built like the collision overlay (`crates/kjk_studio/src/state/scene_build.rs:677`).
- "Preview sound" plays with the echo of the room the sound stands in.

### Checks

- Probes on captured sound: a click has a tail in HANGAR and none in NOREVERB, a menu's sound has no tail anywhere, and the mix with the echo off equals today's.
- A probe on the installs: every room of both games settles on a kind.
- By ear: the Endar Spire, the Taris sewers, a Dantooine field, Manaan's sea floor and a Telos hangar, each with the echo on and off.

## Step 2: walls and distance

**Branch:** `dansan96/sound-walls`, on top of step 1. Until step 1 is committed, both stand together in the checkout of `dansan96/room-acoustics`.

**Built and judged by ear.** The numbers were kept on 2026-12-27. `docs/SOUND.md`, "Walls and distance", describes it as it is. It differs from the text below in these points:

- A loop is told apart by its name and its place a frame ago (within 2 m), not by an owner. `sound::Hold` stays as it was, so no view that holds loops had to change, and loops of mods fade too.
- The four outer lines of a sound that lies just inside a wall start at the near side of that wall. Many sound objects stand like that, and up to two of their five lines were blocked for no reason.
- Studio draws a sound's range as rings over the view, as it draws a light's reach, and not with Bevy's `Gizmos`.
- Studio's level had its doors open, not closed. The listener takes them as the level starts, and "Doors open" opens them.
- The switch for a line to every sound in range is called "All sounds".

Line numbers in this section are those of the branch with step 1 in it. The measurements were made with small test programs outside the repository.

### What is wrong today

- A wall only turns a sound down, to 25% (−12 dB). A shot behind a wall is as bright as one in the open.
- One line decides. A sound goes from clear to hidden in a single step round a corner. On the Endar Spire (`end_m01aa`), the line to a sound changed and changed back within 0.3 s about nine times a minute.
- A sound that plays once keeps the wall it started with. A long grunt or explosion does not change when the player walks round the corner.
- The 0.3 s ramp of a loop is lost when the loop moves. `HoldOcclusion::key` names a loop by its place to 10 cm, so a walking droid's or saber holder's loop is a new one every 10 cm, and a new one starts at its end value.
- `docs/SOUND.md` does not mention walls at all.

### How a sound will be changed

Each sound gets two numbers from the game: how much of it a wall hides (`wall`, 0 to 1) and how loud its distance leaves it (`volume`, 0 to 1, as the games have it).

| | Clear and near | Fully behind a wall | At the edge of hearing |
|---|---|---|---|
| Volume | as today | × 0.4 | as today |
| High sounds, on top of that | as today | × 0.15, from about 400 Hz up | × 0.5, from about 3 kHz up |
| Echo, against the sound itself | as in step 1 | as in step 1 | louder: 1 / √`volume`, at most 4 times |

Between the columns the numbers go in a straight line, except the echo.

- The wall's numbers keep the loudness of today. A spoken line, a footstep, a blaster shot and a grenade came out 10 to 14 dB quieter behind a wall, where today all are 12 dB quieter. Only the tone changes.
- The echo falls more slowly with distance than the sound itself, as in a real room. With step 1 alone, both fall together.
- Not changed: the player's own sounds, conversations' voices, sounds heard alike everywhere, the interface, music, ambience and movies.

The numbers are a first proposal, to be settled by ear.

### 1. The filter (`crates/audio`)

New file `crates/audio/src/through.rs`:

- `Through` wraps a kira `Sound`. It runs the wrapped sound, then a filter for the wall and one for the distance, then adds the sound's share to the echo. Each filter is one line of arithmetic: `y = x·h + low(x)·(1 − h)`, with `h` how much of the high sounds is left.
- The game sets its numbers through atomics, as step 1's `Told` does. They glide over 10 ms, as kira's own volumes do.
- At `h` = 1 the filter leaves each sample alone, so a near sound in the clear stays the same to the bit.

**Why not a track for each sound,** as this plan first said: it costs far more. A mix of looping sounds, as a share of one core:

| Sounds | Today | A track each, kira's filter | A track each, own filter | `Through`, both filters and echo |
|---|---|---|---|---|
| 8 | 0.61% | 1.40% | 1.01% | 0.74% |
| 32 | 2.42% | 5.57% | 4.00% | 2.91% |
| 64 | 4.81% | 11.07% | 7.98% | 5.84% |

`crates/audio/src/mixer.rs`:

- Every sound of the world is started wrapped (`start`, `keep_loops`, and a bed with `echoes`).
- The two echoing tracks of step 1 (`rooms`, `world`) go away. Each sound gives its own share to the echo (`ECHOING` × the slider × the distance's factor) through a buffer that only the sound thread uses. kira mixes all tracks before the echo's track, so the buffer is full when the echo reads it.
- `set_echo` then no longer restarts the loops, and a sound that is already playing gets the echo too.
- New: a list of the sounds that a wall can hide, with their places, and `set_wall(sound, wall)`.
- Loops of one name still play as one sound, so they share one filter. It takes the average of its holders, weighted by how loud each is. A hum for each saber, each with its own wall, comes with step 3.

`crates/audio/src/spatial.rs`: `gains` is split, so the volume over distance can be asked for alone. Its results stay the same.

### 2. The walls (`crates/game`)

New file `crates/game/src/sound/walls.rs`. It takes the place of `occluded`, `HoldOcclusion` and `occlusion_target_m` in `sound.rs`.

- **Five lines for each sound.** One goes to the sound. Four go to points 1 m around it, turned by 27° so that no two lie above each other or at the same height. `wall` is the share of the five that is blocked.
- A point that would lie behind a wall next to the sound is pulled back to that wall by a short line from the sound. Otherwise every sound close to a wall would be half hidden.
- The rest stays as it is: a hit within 20 cm of the sound does not count, a character's sound is traced to chest height, and closed doors block.
- `wall` moves by at most its full range in 300 ms, for loops and for sounds that play once.
- A loop is known by who holds it, not by where it is. `sound::Hold` gets an owner, set in `blade_fx.rs`, `ambience.rs`, `power_fx.rs`, `script_fx.rs`, `minigame_view.rs` and `view_mods.rs`.

**Why five, turned.** A listener walked 27 to 70 minutes past random sounds in each of eight modules (`end_m01aa`, `tar_m02aa`, `danm13`, `unk_m44aa`, `152har`, `303nar`, `201tel`, `851nih`):

| Lines | Jumps of half or more in one frame, a minute | From clear to hidden, middle value |
|---|---|---|
| 1 (today) | 4.8 to 19.5 | 8 cm (one frame) |
| 5, straight up, down and to the sides | 4.1 to 8.8 | 0.45 to 2.6 m |
| **5, turned** | **1.1 to 1.5** | **0.45 to 2.6 m** |
| 9 | 1.1 to 1.5 | 0.45 to 3.2 m |

Straight lines help little, because the point itself and the ones above and below it all pass a corner at once.

**Cost.** A line took 1.6 to 6.2 µs, and a short one up to 3 µs. The limits:

- A new sound is always checked before it starts.
- Of the sounds already playing, at most 8 are checked in one frame, the longest unchecked first. That is up to about 0.4 ms in the most expensive module and about 0.1 ms in most. With 40 sounds, each is checked every fifth frame, well within the ramp.
- A sound is skipped when neither it nor the camera has moved 15 cm and no door has changed, or when it is out of earshot.

**What lets sound through.** The lines meet what shots and sight meet (`Contents::SOLID`). A room's window, grate or light beam that the game draws see-through is not solid there, and neither is a crate or other object that is not part of the room's own model. Sound passes them unchanged. A closed door counts as a full wall.

### 3. In kjk Studio

- **Range.** A selected sound object shows its near and far distance as two spheres, drawn with Bevy's `Gizmos` as in `crates/kjk_studio/src/character.rs`.
- **Listener.** A tool "Listen" next to "Measure" (`crates/kjk_studio/src/viewport.rs:304`). A click puts the listener 1.7 m above the floor there, and dragging moves it. It is part of the view and not of the level, so it is not saved and has no undo.
- **Lines.** The five lines from the listener to the selected sound, green where they get through and red where they are blocked. A label shows the distance, the volume, how many lines are blocked and how much of the high sounds is left. A switch shows the middle line for every sound in range.
- **Doors.** A switch "Doors open", because Studio's level has them closed.
- **Preview.** While the listener is set, "Preview sound" plays with the volume, wall and distance heard there. Left and right come with step 3.
- Commands `edit listener <x> <y> <z>`, `edit listener here`, `edit listener off` and `edit listener doors <open|closed>`, and the numbers in a dump, so that an AI and the checks can read them.
- The walls come from `EditorState::collision`, which already builds the level's collision and keeps it until the next edit. Studio calls the functions of `walls.rs` and `spatial.rs`, so it shows what the game plays.

### 4. Documents

- `docs/SOUND.md`: a section "Walls and distance", and the change to "Room echo" (each sound gives its own share).
- `docs/modding-sdk/studio/GUIDE.md` and `AGENT.md`: the listener and its commands.
- `QUIRKS.md`: only if the maintainers want an entry (question 2). What the original games do about walls is not known. `[verify]`

### Order of work

1. `spatial.rs` and `through.rs`, with probes on captured sound.
2. The mixer: wrapped sounds and the echo's buffer. All 13 probes of step 1 must still pass.
3. `walls.rs`, the owners of loops, and the checks while a sound plays.
4. Clips from the game and a round of listening, before the Studio work.
5. The Studio view, then the documents.

### Checks

- **Unchanged where nothing should change:** with the echo off, a near sound in the clear is the same to the bit as before the step.
- **Tone:** noise behind a wall loses 6 to 10 dB below 200 Hz and more than 20 dB above 4 kHz.
- **Corner:** in a made-up level, a walk round a corner changes `wall` in steps of at most 0.2, and no 10 ms of the sound is more than 3 dB louder or quieter than the 10 ms before.
- **While it plays:** a door that shuts muffles a sound that has already begun, within 0.4 s.
- **Moving loops:** a loop that walks behind a wall fades over 300 ms. This fails today.
- **Echo:** at the far end of a hall, the echo is louder against the sound than close by.
- **Limits:** with 40 sounds and a running listener, no frame traces more than 8 of them, and none waits longer than 6 frames.
- **Cost:** the sound thread with 32 sounds and the frame time in `152har`, before and after.
- **Studio:** the numbers for one sound and one listener equal those of the game at the same places.
- **Existing tests:** `occlusion_walls_doors_and_ramp` tests the old functions and has to move to the new ones. It keeps its three cases: a shut door, an open door and a wall beside the way.

### Known limits

- A wall is a wall: a thin door and a metre of rock muffle alike.
- Glass that is drawn see-through does not muffle.
- A sound round the corner still comes from its own place and not from the doorway. That is step 4.
- With several areas loaded, the lines are traced only in the area the player is in, as today.

## Step 3: 3D positions

**Branch:** `dansan96/sound-3d`, on top of step 2.

**Built and judged by ear.** The headphone mode was kept on 2026-12-27. `docs/SOUND.md`, "Loops" and "Headphones", describes it as it is. It differs from the text below in these points:

- **Our own model of a head was built**, not a measured one. In the comparison by ear, front and back were harder to tell apart with MIT's head. So there is no data to ship, nothing to convert and no licence to settle.
- **Only loops that several hold share the 16 places.** A loop with one holder always has its own sound. That keeps such a mix the same to the bit as before the step.
- **All sounds of one loop are together no louder in an ear than one at full volume**, as before. Without that, a crowd of sabers got louder.
- **A sound begins 0.618 of the clip after the last one of its loop**, counted by the sounds playing and not by the holder's number.
- **A saber's hum is looked for behind walls at its bearer's chest**, because a blade can stick into a wall.
- **The turn to a new direction takes 12 ms**, not 10. The game gives a direction each frame, and shorter steps could be heard in a steady tone.
- **The cost** is higher than the test program's: 4.9% of a core for 32 sounds, all moving, against 3.1% for speakers.
- **In Studio the listener turns with the view** unless their facing is set. `ambience::emit` stays private, and `ambience::ObjectSounds` plays the objects with it. Headphones are a box of Studio's own, because Studio does not read the game's settings.
- **The echo with headphones** is the same as with speakers for a sound ahead. For one at the side it is 3 dB quieter, as the sound itself is: speakers play a sound at the side louder.

Line numbers in this section are those of the checkout with steps 1 and 2 in it. The measurements were made with small test programs outside the repository.

### What is wrong today

- **Front and back sound the same.** Only the direction to the left or right counts (`crates/audio/src/spatial.rs`, `gains`). A shot 3 m ahead and one 3 m behind come out exactly alike. Height does not count at all.
- **A sound at the side is in one ear alone.** A sound straight to the left is silent in the right ear. With headphones that never happens in a real room.
- **All sabers with one hum are one sound** (`crates/audio/src/mixer.rs:699`, `keep_loops`). Two sabers left and right of the player are a hum in the middle. They share one speed and one wall.
- **A hum comes from the body** and not from the blade (`crates/game/src/blade_fx.rs`, `sound`).

### 1. A sound for each holder of a loop

This works with speakers and headphones, and has no setting.

- `Mixer::loops` is kept by name and holder instead of by name alone. `Holder` gets a number for who it is. `walls.rs` already knows that from frame to frame (`HeldLoop`).
- **At most 16 loops play as sounds of their own**, the loudest first. Holders past that are added up in one sound for each name, as today. A holder keeps its place until another is louder by a quarter, and moves over in 100 ms, so two of them do not take turns.
- **Each starts at its own point in the clip:** its number times 0.618 of the length. Copies in step sound like one hum with a metallic ring.
- **Each has its own speed, wall, distance and echo.** The averages of step 2 (`Told::set_mean`) stay only for the added-up rest.
- **A lit saber hums from the middle of its blade**, as drawn (`DrawnBlades`, which the same system already reads). Without a drawn blade it hums from the body, as today. The player's own hum stays in the middle.
- **Loudness:** two hums that were in step added up to twice one hum. Two that are not add up to 1.4 times. A crowd of sabers gets a little quieter. In a mix of two sabers at 2 and 2.5 m, today's limit of full volume for each name made both ways about as loud (0.12 against 0.13).

### 2. Headphones

A second way to place a sound, for headphones only. Speakers keep today's rules.

- **What it does.** Each sound is filtered for each ear by its direction from the camera: when it arrives, how the head shades it, and how the outer ear colours it. The volume over distance and the walls stay as they are.
- **Where.** In `Through` (`crates/audio/src/through.rs`), after the wall and the distance. The sound goes in as one channel and comes out as two. The echo gets the sound from before this, because the room's echo comes from everywhere.
- **The listener** gets an upward direction beside its right (`spatial::Listener`), from the camera (`eye_of_with_origin` already gives it).
- **Moving.** The direction is worked out again every frame. The filters move to it within 10 ms, so a turn of the camera does not click.
- **Very near.** Within 0.5 m of the camera a sound moves to the middle of the head.
- **Not changed:** the player's own sounds, conversations' voices, sounds heard alike everywhere, the interface, music, ambience and movies.

**Two ways to get the filters:**

| | A model of our own | A measured head |
|---|---|---|
| What it is | A ball for a head, after published formulas, plus a few filters for the outer ear | Short recordings made in the ears of a dummy head, one for each direction |
| Left and right | good | good |
| Front and back, height | weak: a guess at the outer ear | better, though every ear differs |
| Data to ship | none | about 200 KB |
| 32 sounds, share of one core (2.7% with step 2) | 4.0% | 5.8% while everything moves, with 64 samples for each ear (8.0% with 128) |

**The proposal is the measured head**, if it wins a comparison by ear. The code around it is the same for both, so the model can stand in until the data is settled.

**Which data.** Terms as the owners' own pages state them, read on 2026-12-27:

| Data | Terms | Fit |
|---|---|---|
| [MIT KEMAR](https://sound.media.mit.edu/resources/KEMAR.html), compact set | copyright 1994 MIT Media Laboratory; no restrictions on use if the authors (Gardner and Martin) are cited; no named licence | first choice: 368 directions, 128 samples for each ear at 44.1 kHz. Tried on 2026-12-27, see below |
| [SADIE II](https://www.york.ac.uk/sadie-project/database.html), heads D1 and D2 | Apache License 2.0; must be referenced | second choice: a licence `deny.toml` already accepts, but thousands of directions to cut down |
| [FABIAN](https://depositonce.tu-berlin.de/items/3b423df7-a764-4ce1-9065-4e6034bba759), [HUTUBS](https://doi.org/10.14279/depositonce-8487) | CC BY 4.0 | possible |
| [TH Köln KU100](https://zenodo.org/records/3928297) | CC BY 3.0 | possible |
| CIPIC | its page is gone (HTTP 410) | no |

- The files go into one small table that `cargo xtask` makes, with the source and the terms in `NOTICE`. The game holds the table in the program.
- When a table loads, the delay before each recording is taken off and kept as a number. Between two directions the delay and the recording are then blended apart. Blending the raw recordings makes a hollow sound.
- The recordings are converted to the rate of the sound device.
- **Tried with KEMAR on 2026-12-27**, in a test program outside the repository:
  - 64 samples for each ear are enough. Against all 128, no third-octave band from 250 Hz to 12.5 kHz differs by more than 1.0 dB in any direction.
  - The mean colour of all directions is taken off, because headphones are made to have it already. Under 150 Hz the filters are flat, and the recording blends in up to 400 Hz.
  - The delay has to be fitted in what lies under 1.5 kHz. Fitted over the whole sound it was 0.83 ms at the side, where the recording has 0.70 ms. Fitted so, it is 0.70 ms.
  - Left and right come out as the plan asks. Ahead against behind differs by 3.9 dB at 4 kHz and 6.2 dB at 10 kHz (our own model: 7.2 and 4.2 dB). Which of the two one can tell apart is for the ear to judge.
  - A 500 Hz tone that goes round the head once in a second makes no step larger than 1.01 times its own.
  - **First listener (2026-12-27, everyday headphones):** front and back are harder to tell apart with KEMAR than with our own model. Sounds that pass ahead seemed to pass behind. From 3 to 6 kHz, ahead is 4 to 7 dB louder than behind in our model, and -1 to 4 dB in KEMAR.
- The crate `hrtf` is not needed. The filter is small, and it has to run inside each sound (`Through`).

**The setting.** `sound.headphones`: off, on or automatic.

- **Automatic** turns it on when the sound device says that it is headphones or a headset. cpal 0.18.2 tells that on Windows and with PipeWire (`DeviceType::Headphones`, `Headset`). It is a hint and no more: headphones in a sound card's speaker socket count as speakers. The player can always choose.
- **Off at first.** Automatic can become the default once the mode has been judged by ear (question 6).
- **Its place** is the games' Advanced Sound page, in a row like Room Echo's. The row "Force Software" (`CB_FORCESOFTWARE`) is greyed today and has no use in kjk, so it gives way.
- **The help** says to turn off other headphone surround, such as Windows Sonic or Dolby Atmos for Headphones, because two of them at once blur the sound. With a device of more than two channels, automatic stays off, because such a device does its own.

### 3. In kjk Studio

- **A listener who faces a way.** The listener of step 2 gets a facing, shown as an arrow and turned in the Details panel or by `edit listener facing <degrees>`.
- **Listen from here.** A switch that plays every sound object of the level as the listener hears it, with left and right, walls, distance and the echo of the listener's room. Studio plays the objects by the game's own code (`ambience::emit`, which becomes public for that).
- **The mixer takes Studio's listener.** A resource like step 1's `HeldRoom` gives the game's sound system the ear, the facing and the walls in place of the camera's.
- **Preview sound** comes from its direction too, while there is a listener.
- **Headphones.** The same setting, as a switch beside "Listen from here".

### 4. Documents

- `docs/SOUND.md`: "Placing", "Loops", and a section "Headphones". `docs/modding-sdk/studio/GUIDE.md` and `AGENT.md`: the facing, "Listen from here" and their commands. `NOTICE`: the source of the data.
- `QUIRKS.md`: a loop for each holder and the headphone mode are not what Jedi Academy does. Entries only as the maintainers want (question 2).

### Order of work

1. A comparison by ear: today, the model, and a measured head, with the same sounds. This settled which filters are built: our own model, on 2026-12-27.
2. A sound for each holder of a loop, with probes. It is useful alone, and can be a pull request of its own.
3. The headphone mode and its setting.
4. Clips from the game with headphones, and a round of listening.
5. Studio, then the documents.

### Checks

- **Speakers unchanged:** without headphones, and with one holder for each loop, the mix is the same to the bit as before the step.
- **Own hums:** a hum on the left and the same hum on the right are both heard, each in its ear. Today they are one sound in the middle.
- **Places:** with 40 holders, 16 play on their own. One that moves past another in loudness changes over without a click.
- **Front and back:** noise ahead and behind differ by at least 3 dB around 4 kHz with headphones, and by nothing with speakers.
- **Left and right:** a click at the left reaches the right ear 0.6 to 0.7 ms later, and quieter in its high sounds.
- **Turning:** the camera turns once round in a second while a steady tone plays. No step from sample to sample is larger than 1.3 times the tone's own.
- **As loud:** with headphones a scene is within 2 dB of the same scene with speakers.
- **Cost:** the sound thread with 32 sounds and 16 loops, all moving, before and after.
- **Studio:** a sound object heard from a place in Studio has the volumes that the game gives it there.

### Known limits

- Everyone's ears differ. With a head that is not one's own, front and back can swap for some players. Turning the camera helps.
- A swing or a shot of someone's stays at the place it began or at the body, as today. Only the hum moves to the blade.
- A sound round a corner still comes through the wall. That is step 4.

## Step 4: doorways

**Branch:** `dansan96/sound-doorways`, on top of step 3.

**Built on 2026-12-27, to be judged by ear.** `docs/SOUND.md`, "Doorways", describes it as it is. In short:

- **In the game.** A sound that a wall hides is looked for over the floor where characters can walk, through every door that is not shut. If a way leads to it, it is heard from the way's next corner, as far off as the way is long. If the wall lets more of it through than the way does, it comes through the wall as in step 2.
- **How dull it is** goes by how much the way turns: a quarter of what the wall would do at the least, and all of it from 270 degrees on.
- **One search for all sounds.** The outline searched a route for each sound (`NavMesh::route`). The build has a search of its own (`NavMesh::ways`), which finds the ways from the listener to every place within 60 m at once. So nothing has to wait for its turn beyond the 8 sounds a frame of step 2.
- **In Studio.** The way is drawn from the listener to the selected sound. "Sound map" colours the floor by how loud the selected sound is there, with the doors as the level starts or open. The floor is cut into squares of half a metre to a metre. The sound is heard at each corner, and the five colours blend from one corner to the next. At first each triangle of the floor had one colour, which made jagged edges, and 13% of a small sound's map was in the wrong step. It is 4% now. Such layers are drawn before the triggers' areas (`asset_odyssey::texture::ON_THE_FLOOR`), which hid parts of the map.

### What was measured

In 14 levels, between places within 30 m of each other, with a small test program outside the repository:

| | |
|---|---|
| Pairs with a wall between them | 12% to 91%, by level |
| Of those, with a way round, doors as the level starts | 3% to 21% in nine levels, 45% to 96% in the five most open ones |
| The same with every door open | 23% to 96% |
| How much longer the way is than the straight line | 2% to 17% in the middle of the pairs |
| One search | 0.01 to 0.04 ms, 0.12 ms at the most |
| One way | 1 to 5 microseconds |

Game and Studio gave the same values for the 17 loops compared in 3 levels, two of them heard round a corner.

### Known limits

- The way goes where a character can walk. A sound does not come over a balcony, through a window that is solid to shots, or through a vent.
- A listener with no floor within 4 m below or 2 m beside hears every hidden sound through the wall, such as a camera far out over a drop. At the edge of that, one sound in `231tel` came round in the game and not in Studio.
- Two ways that are as long as each other, such as round both sides of a pillar, are heard as one. The sound moves from one side to the other within a few tenths of a second.
- The echo stays that of the listener's room. A sound from a hangar next door does not bring the hangar's echo with it.

## A fix on the way: sounds heard everywhere

**Built on 2026-12-27.** Some sounds are equally loud everywhere: sound objects that are not `Positional` (alarms, a ship's rumbling), thunder, an area's script sounds, barks from nobody, and the player's own craft in a minigame. kjk still panned them to the side of the place they were given, so one straight to the right was in the right ear alone. Several of them have no place and were given the level's zero point. They are now in both ears alike (`crates/audio/src/spatial.rs`, `gains`), as `docs/SOUND.md` already said of the sound objects.

This was so before step 1, and it does not need any of the steps. It can be a small pull request of its own.

## Not in this plan

- **Surround output (5.1 and 7.1).** kira mixes in stereo, so this means a mixer of our own. It is worth a plan of its own after step 3.
- **Echo worked out from the shape of the level.** The games' own numbers come first.
- **A sound for bolts in flight.**

## Questions for the maintainers

1. **Echo on or off at first?** The proposal is on, at a low level, because it is the games' own data.
2. **Placing sounds differently from Jedi Academy** (steps 2 and 3) is a divergence. Which parts need an entry in `QUIRKS.md`, and which numbers do they get?
3. **Where do the 24 kinds of room live:** in the code of `crates/audio`, or in the rulebook?
4. **Conversations.** Their voices are not placed today, on purpose. The proposal is to give them a little of the room's echo and to leave them unplaced.
5. **Approved tests.** Which of the probes above should become approved tests?
6. **Headphones** (step 3). Off at first, or automatic?

## Risks

- **Taste.** The probes can prove that an echo is there, not that it sounds good. Someone has to listen after each step.
- **Several areas at once.** Up to 16 areas can now be loaded together (#1357). The sound code asks one level about walls and doors (`crates/game/src/sound.rs:925`). Step 1 has to take the room from the area the camera is in.
- **Mods.** A modded area can have any number in `EnvAudio`. The fallback of step 1 covers it.
