# Room acoustics and 3D sound plan

**Date:** 2026-12-26
**Code checked:** `origin/main` at `93948d613`. Every file and line below refers to that commit.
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

**Built on 2026-12-27, waiting to be judged by ear.** `docs/SOUND.md`, "Walls and distance", describes it as it is. It differs from the text below in these points:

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

### In the game

1. **A hum for each lightsaber.** The nearest holders of a loop play as sounds of their own. Each then has a wall of its own too (step 2). The rest are added up as today. Each hum starts at its own point in the clip, because two copies in step sound like one hum with a metallic ring.
2. **Headphones.** A setting for how sound is placed: speakers (today's rules) or headphones. The headphone mode filters each sound for each ear by its direction, so front, back and height can be told apart.
3. **The player's own sounds** stay in the middle, as today.

The headphone mode needs measurements of a head (HRTF data). The crate `hrtf` 0.10.0 is MIT, but the data is separate, and its licence must allow kjk to ship it. No data set is confirmed yet. A simpler mode of our own, with only the delay and the shadow of the head, needs no data. It places left and right well, and front and back less well.

Steam Audio could do this and more. It is left out because it adds a native library for each platform to the build.

### In kjk Studio

- "Listen from here": the level's sounds play as they are heard at the listener's place.

### Checks

- Probes on captured sound: a sound in front and one behind give different results in the headphone mode, and the speaker mode equals today's.
- The cost of the mixing thread with 32 voices in the headphone mode.
- By ear, with headphones: two lightsabers that circle the player, and a shot from the far end of a hall.

## Step 4: doorways

**Branch:** `dansan96/sound-doorways`, on top of step 2. It does not need step 3.

### In the game

1. When the straight line is blocked, a route is searched on the navigation mesh (`NavMesh::route`, `crates/collision/src/nav.rs:1915`), through open doors only.
2. With a route, the sound comes from the last corner before the listener, at the distance of the whole route. Without one, it comes through the wall, muffled, as in step 2.
3. The routes are kept until the listener, the sound or a door moves, with a limit for how many are searched in one frame.

The navigation mesh only knows where a character can walk. Windows, grates, force fields and balconies let sound through too. The straight line handles those it can see through. The rest stay muffled in this step.

### In kjk Studio

- The route a sound takes, drawn through the doors.
- A map of the volume on the floor for a selected sound. Doors can be opened and closed to see the change.

### Checks

- Probes on a level of our own: a sound behind an open door comes from the door, and behind a closed door from the wall.
- The cost for each frame in a busy area.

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

## Risks

- **Taste.** The probes can prove that an echo is there, not that it sounds good. Someone has to listen after each step.
- **Several areas at once.** Up to 16 areas can now be loaded together (#1357). The sound code asks one level about walls and doors (`crates/game/src/sound.rs:925`). Step 1 has to take the room from the area the camera is in.
- **Mods.** A modded area can have any number in `EnvAudio`. The fallback of step 1 covers it.
