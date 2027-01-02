# Sound

The `audio` crate mixes the view's sounds with kira. The sim hears nothing:
views ask for sounds from the presented snapshots (`sound::Cues`, loops
`sound::Loops`, beds `sound::Beds`) at a moment of the view's clock (ms);
the mixer starts each then. What plays when: the fight's in `COMBAT.md`,
"Sounds"; the world's below ("What plays when"); movies at the end.

- **Files** through `vfs`, decoded once at load; nothing is copied out.
  Names are JA's code's; one missing as a WAV is read as the MP3 of that
  name, as JA does (most of JA's sounds are MP3s). KOTOR's are `k1/<resref>`
  (`sound::kotor_file`, `Resolver::sound`: `override/` and mod overlays
  first — WAV or MP3 — then `streamsounds/`, then the lower archive layers,
  then `streammusic` and `streamwaves`/`streamvoice`, each stream folder
  accepting a WAV or an MP3 of the name (a mod's new tracks, TSLRCM's);
  one that does not read is warned of once, as is a music row
  `ambientmusic.2da` lacks; `audio::Clip::kotor`: bytes before a `RIFF`
  passed over (the ambience's whole MP3 frame, `FF F3 60 C4`), an MP3
  behind an empty `data` chunk taken out while a plain empty-data PCM WAV
  decodes as silence, IMA ADPCM decoded block by block by
  `fmt_odyssey::wav::Ima`).
- **Beds are streamed** (`audio::Stream`): music, ambience and a movie's
  sound are kept as their coded bytes (MP3, IMA ADPCM, PCM) and decoded as
  they play, through the same decoder a clip is decoded whole with (an
  area's tracks decoded whole held 70 MB on `end_m01aa`, coded 5 MB). A
  window's bed is decoded ahead on a thread of its own (a second and more;
  behind, it waits silent). The capture decodes in the render call, on the
  game's clock: its `audio.wav` has every frame, the same ones a bed
  decoded whole played.
- **Placing** (JA's mixer; Quake units). The listener is the camera, its
  right, the player's character. The player's own sounds are not placed:
  both ears 0.75. Others: full volume to 256 units, then 0.0008 less a unit;
  each ear `0.5 ± 0.5 × side` (`side`: the cosine of the camera's right and
  the way to the sound) times that, in 1/255ths. Voices: full three times
  as far; `Falloff::Far` eight. Non-positional sounds (`Falloff::Everywhere`)
  play at 0.5 in each ear and ignore their position. These are sound objects
  without `Positional`, thunder, an area's script sounds, barks without a speaker
  and the player's own craft in a minigame. Placed again every frame; one
  following its character moves with it; one gone silent stops (not a voice).
- **Brought and hushed.** A view may bring clips it read itself
  (`sound::Added`, a conversation's voiced lines) into the bank before the
  frame's cues, and silence a character's slot at once (`sound::Hush`,
  `Mixer::stop`: what plays there and what waits to).
- **Loops** are held again every frame. Each holder has its own falloff, gain
  and speed, and plays its own instance of the loop (`Mixer::keep_loops`), so two
  saber hums are heard from two directions.
  - Of all holders that share a loop with others, the 16 loudest get their own
    instance. The rest of each loop play as one sound, summed per ear up to full
    volume, at the speed of the first.
  - A holder keeps its instance until another one is 25% louder. The change takes
    100 ms.
  - Each further instance starts 61.8% of the clip later. Instances that run in
    sync sound metallic.
  - All instances of a loop together are never louder than one at full volume.
  - JA sums all holders into one sound.
- **Loop identity** (`game::sound::walls`): `Hold::who` identifies the holder.
  Without it, the nearest loop of the same name in the last frame is used, up to
  2 m away.
- **Saber hums** play from the middle of the drawn blades
  (`scene::DrawnBlades`), or from the bearer's position if none is drawn. JA
  always uses the bearer's position. The player's own hum stays at the camera, and
  walls don't affect it (`Hold::own`).
- **Beds** (music, ambience, a movie's sound) are held every frame too,
  heard alike in both ears at a gain: one begun fades in, one let go fades
  out, a new gain is glided to, each over its fade; one played to its end
  stays silent while held (`Sounding` says which beds sound).
- **KOTOR's range** (`Falloff::Range`, a sound object's): full within its
  near distance, falling by normalized inverse-distance rolloff
  (`near / d` tapered to silence at `far`) to nothing at its far one;
  placed, or in both ears alike.
- **Slots.** A character's sound in a slot (`Channel::Weapon`, …) cuts off
  its last there; `Auto` adds. 32 at once; past that the oldest gives way,
  never the player's own for another's. The mix at 0.5 (`s_volume`), then
  a fast limiter (−3 dB, 20:1): a fight over its music no longer clips
  (Q-0090).
- **Volumes** (`audio::Bus`): four tracks into the mix, the options'
  sound sliders (`sound.music`, `sound.voice`, `sound.effects`,
  `sound.movie`; `game::sound::Volumes`), each at the slider squared
  (half way is −12 dB; full, the default, as mixed). The music, battle
  music, stingers and the menu's and credits' music are Music; a voice
  slot's sound (lines, barks, cries) Voice; a movie's sound Movie; the
  rest (the ambience, loops, every other cue) Effects.
- **Reverb** (`audio::room`, "Room echo" below) for effects and voices.
- **Occlusion** ("Walls and distance" below): walls and closed doors muffle
  sounds, and distant sounds lose treble.
- **Doorways** ("Doorways" below): occluded sounds play from the direction of an
  open doorway that leads to them.
- **Headphones** ("Headphones" below): an optional mode that replaces the
  panning.
- **Hulls** (`audio::HullWay`, "Ships and vehicles" below): the hull of a ship
  muffles the sounds of vehicles that come through it.
- **Keyframed** (`animevents.cfg`, `asset_ja::events`). Each 60 Hz view
  step, a figure's legs (`model_root`) and torso (`lower_lumbar`) whole
  frames are compared with the last step's: a keyframe plays if landed on,
  or, the part having moved more than a frame within one animation, gone
  over (backward animations backward, round a loop) within three frames.

## Window and headless

A window plays to the sound device (none: no sound, a warning); its menu
has a mixer of its own on real time, playing the beds the menu's views
hold (its music, movies), with nothing in its bank until a session brings
its sounds.
The mix is stereo. It is made at the device's own sample rate and laid out
for the device's channels. A device with one channel gets the average of
the two sides. A device with two or more channels gets the left side in
front left and the right side in front right, and silence in the centre,
low frequency and surround channels. On Windows a device with more than two
channels (THX Spatial Audio, Windows Sonic, Dolby Atmos for Headphones,
DTS Headphone:X, a 5.1 or 7.1 sound card) is written in 32-bit integers,
because Razer's 7.1 device garbles a float stream (issue 402). Other
devices are written in 32-bit floats. A `sound` line in the log at start-up names
the device, the format it mixes in, and the stream kjk writes to it
(`crates/audio/src/device.rs`). `audio::probes` checks the layout for
devices of 1 to 8 channels.
A headless menu is silent. A headless run captures the mix on the game's
clock to `audio.wav` in its run
folder (44.1 kHz stereo, from game time 0), so `anim` holds the sound too.
`record name from to [fps]` steps held time (solo); `clip name seconds
[fps]` screenshots the running game (a host or a joined player), each frame
stamped with the game's time shown; both end in `name.mp4` with the sound.
(`film` keeps raw frames on wall time, without sound: `RUN.md`.)

```bash
kjk play --stage end_m01aa --arrive wp_end_weld01_02 --class jedi \
  --hostile end_sith2 --hostile end_sith3 --ally end_trask --headless \
  --moves '200ms yaw 186; 300ms attack yaw 186; 1100ms w yaw 186; 300ms yaw 215; 500ms attack w yaw 215; 6s attack yaw 215' \
  --cmds 'anim 0.05; screenshot warm; record fight 0.1 6 30; dump; quit'
kjk host --stage duel --class jedi --headless --cmds 'wait 9s; clip duel 9; quit'
```

Dumps' `sound`: output, clock, voices and loops, sounds asked for by name,
the last 256 started with their moments (`cued`, ms),
started, started out of earshot (`unheard`), files not read, the listener;
`ambience`'s `streams`: the area's beds kept, by file, with their bytes.

## Room echo

Both games store a room type for every room and area: `EnvAudio`, a row of
`soundeax.2da` from 0 (`GENERIC`) to 23 (`NOREVERB`). Each entry in the ARE's
`Rooms` has one, and the GIT's `AreaProperties` has one for the area. The
original games passed it to the sound card (EAX). kjk has its own reverb.

- **Room type** (`asset_odyssey::module::room_acoustics`, stored in
  `RoomIr::acoustics` and `LoadedScene::acoustics`): the room's value, or 0 if it
  has none. Values above 23 count as 0. K1 has rooms with values from 40 to 88
  (`m02ab`, `m26ae`). The area's own value is not used. Both executables work
  this way, and K1's also treats values above 23 as 0.
- **Listener's room** (`game::sound::HeardRoom`): the room of the controlled
  character. During a conversation it is the camera's room, as in both
  executables. Minigames and viewers also use the camera. The room is checked
  again after 0.1 m of movement. If there is no floor at that place, the last
  room stays active, also as in the executables. All sounds use the reverb of the
  listener's room, wherever they are.
- **Reverb** (`audio::room::KINDS`): each room type has a size, a decay time
  (seconds to -60 dB), a shorter decay for high frequencies, a pre-delay and a
  level. All values are kjk's own, and none are taken from another program. The
  reverb is a stereo feedback delay network with 16 delay lines behind 4 all-pass
  filters. When the listener changes rooms, the old reverb rings out while the new
  one starts.
- **Small rooms with a long reverb**, such as `SEWERPIPE` and `STONECORRIDOR`,
  have short delay lines. Short lines only ring at a few frequencies, which sounds
  metallic. These rooms therefore have an all-pass filter in each line
  (`Hall::nests`), until all lines together are half as long as the decay time.
  The first reflections stay where they are. Between 400 and 4000 Hz, the spectrum
  of a sewer's reverb varies by 6.3 dB. Without the filters it varies by 14.5 dB,
  and noise by 5.7 dB.
- **Cost**: the reverb takes about 0.25% of one core, with or without the filters in
  the lines.
- **What gets reverb** (`audio::mixer`): effects at full level, and voices at
  half level, because conversation voices are played as if they were close. The
  interface, music, ambience and movies get none. The ambience files already
  contain reverb. Each sound has its own send (`audio::through::Feed`), which
  follows the volume sliders. The send falls with the square root of the
  distance volume, so distant sounds have more reverb relative to their direct
  sound, up to 4 times as much.
- **Setting** (`sound.room_echo`, under Options, Sound, Advanced Sound, where the
  games had "EAX"): `off`, `low` (0.5, the default), `medium` (1) and `high`
  (1.6). With `off`, the mix is bit-identical to a mix without the reverb.

In a dump, `sound.echo` is the reverb level, and `sound.room` has the index, the
type and the type's name of the listener's room. The probe group is "room echo"
(`kjk sim probes`). kjk Studio shows and edits the room types
([guide](modding-sdk/studio/GUIDE.md#room-echo)).

## Walls and distance

Occlusion by walls, and the treble that a sound loses over distance. This only
applies to positional sounds (`spatial::placed`). The player's own sounds,
conversation voices, non-positional sounds, the interface, music and ambience
are not affected. All values are kjk's own. `[verify]` whether the original
games had any occlusion.

- **Listener** (`game::sound::HeardBy`): the rays and the route start 1.7 m above
  the feet of the controlled character. During a conversation, in a minigame and
  in a viewer they start at the camera, like the room of the reverb. A sound is
  therefore clear as soon as the character has passed a corner, even if the camera
  is still behind it. The volume and the direction of a sound always use the
  camera.
- **Occlusion** (`game::sound::walls`): five rays go from the listener to each
  sound, one to its center and four to points 1 m around it. The occlusion is the
  share of blocked rays. The four outer points are rotated by 27 degrees, so the
  rays are blocked one after another at a corner. If an outer point would be
  behind a wall next to the sound, it is moved to that wall. Hits within 20 cm of
  the sound are ignored. For a character's sounds, the rays go to the chest.
- **Sound objects inside walls** (`walls::open_side`): many sound objects are
  inside a wall or above a ceiling, such as vents and computer panels. 799 of the
  2665 checked in both games can't be seen from any floor near them. For these the
  rays and the route go to the nearest point on the wall in front of them, so they
  are clear in their own room and muffled in others. That point is searched from
  the 40 nearest navmesh faces within 12 m and within the range of the sound. This
  happens once per sound object, and takes about 0.05 ms.
- **What blocks a ray**: everything that stops a shot (`Contents::SOLID`), with
  doors in their current state. Transparent room parts (windows, grates, light
  beams) and placeables don't block. The thickness of a wall makes no difference.
- **Updates**: the rays are traced before a sound starts, and again when the
  sound or the listener has moved 15 cm or a door has changed. At most 8 playing
  sounds are updated per frame, those waiting longest first. The occlusion
  changes over 300 ms. Loops keep their identity between frames ("Loops"), so
  moving hums change smoothly too. For a saber's hum the rays go to the bearer's
  chest, because the blade can be inside a wall.
- **Filters** (`audio::through`): a fully occluded sound plays at 40% volume and
  keeps 15% of its high frequencies (above about 400 Hz). That is about as loud
  as the unfiltered sound at 25%. A sound at the end of its range keeps 50% of
  its high frequencies (above about 3 kHz). Values in between are linear. A close
  sound without occlusion is bit-identical to the unfiltered sound.
- **Shared loops** ("Loops") have one filter for all their holders. It uses the
  average of the holders' values, weighted by loudness.
- **Cost**: the filters run inside each sound, not on separate tracks. For 32
  sounds, the mixer took 2.9% of one core. Without the filters it took 2.4%, and
  with one track per sound 4.0%. One ray takes 2 to 6 microseconds. On a walk
  through `152har`, the sound system took 0.22 ms per frame on average. With one
  ray and no filters it took 0.18 ms.

In a dump, `sound.walls` lists the volume, the occlusion, the remaining treble
and the doorway position ("Doorways") of each loop, and the occlusion and the
doorway position of each one-shot sound. `walls_drawn_most` is the highest
number of sounds updated in one frame, and `walls_waited_most` is the longest
wait for an update in frames. The probe group is "walls and distance". kjk
Studio shows the rays for a listener in the level
([guide](modding-sdk/studio/GUIDE.md#listening-to-sounds-in-a-level)).

## Doorways

`game::sound::round`. An occluded sound can still reach the listener through an
open doorway. The game then mixes what comes through the wall with what comes
through the doorway. The length of the route sets the volume of the second part,
and it is less muffled than the first. All values are kjk's own.

- **Route**: the shortest path on the walkable navmesh
  (`collision::nav::NavMesh::ways`), up to 60 m long. Placeables and doors that
  aren't closed don't block it. One search from the listener covers all sounds.
  It only runs in frames that update an occluded sound.
- **Sounds above the floor** use the floor up to 8 m below them, or up to 2 m to
  the side. The sound must be visible from 1.5 m above that floor point or from
  the last corner of the route.
- **Sounds over a separate floor**: some floors aren't connected to the rest of the
  navmesh, such as the stage in the cantina of `207tel`. The route then goes to
  the best floor point within 10 m of the sound from which it is visible. The 24
  points with the shortest routes are tried. Without a route, the sound only
  plays through the wall.
- **Direction**: from the camera to the next corner of the route that is more than
  0.5 m away. The direction moves back toward the sound's real position with
  partial occlusion, and if more of the treble comes through the wall than through
  the doorway.
- **Muffling**: a straight route has 25% of the wall's effect, and a route that
  turns by 270 degrees has 100%. A route through one doorway between two rooms
  turns by about 100 degrees, which gives a little over half.
- **Mix** (`audio::Way::and`): the powers of both parts are added, for the volume
  and for the treble. A sound right behind a wall and far from the door therefore
  still sounds like it comes through the wall.
- **Transitions**: the muffling changes over 300 ms. The direction and the
  distance change separately, with a time constant of 100 ms, so a sound that
  changes sides does not pass through the listener. While a sound returns from a
  doorway to its real position, it moves along with its source.
- **Out of earshot**: voices keep running while their speaker is out of earshot.
  They then lose the doorway position and play from the speaker again. When the
  player takes control of a character, that character's voice also loses its
  occlusion.
- **Limitation**: openings that characters can't walk through, such as balconies,
  are not used as routes. Only the rays pass through them.
- **Cost**: the search takes 0.01 to 0.04 ms, and one route takes 1 to 5
  microseconds. With 29 sounds around a walking listener, doorways add 0.05 ms
  per frame.

The probe group is "doorways". kjk Studio shows the route and a map of a sound's
volume on the floor
([guide](modding-sdk/studio/GUIDE.md#listening-to-sounds-in-a-level)).

## Sounds behind a doorway into another cell

A docked ship, and the area behind the port of a station, are cells of their own
([`NET.md`](NET.md), "People behind a doorway"). While the doorway between two cells
is there, the player hears the people of the other cell. Voices, footsteps, shots,
blades and explosions are heard. The music and the sound objects of the other cell are
not heard.

- **Lines** (`game::sound::walls`): one part of the rays goes from the listener to the
  opening, through the walls of the listener's cell. The other part goes from the
  opening to the sound, through the walls of the other cell. A sound beside the
  straight line through the opening is partly occluded. 1 m beside it, the sound is
  fully occluded.
- **Direction**: an occluded sound comes from the opening, as in "Doorways" above.
- **A shut door** (`ShutDoorways`) occludes the sound completely, as a wall does. The sound is
  quieter and more muffled then, and it comes from the door.
- **Sounds without an owner**, such as a bolt that hits a wall, do not say in which cell they
  are. The game takes the way on which less of the sound is occluded.
- **The step through the doorway** (`Mixer::move_along`): all sounds and the listener move
  into the other cell together. A sound that plays goes on, and it stays where it was
  around the listener. The reverb changes to that of the new room as it does between
  two rooms of an area. The music and the sound objects of the new cell begin as after a
  change of module.
- **Limitation**: there is no search for a route around the walls of the other cell. A sound
  behind one of its walls is muffled as if it came through that wall.

The probe is in the group "walls and distance".

## Headphones

`audio::ears`. The normal mix pans sounds between two speakers. On headphones, a
sound at the side then plays in one ear only, and front and back sound the same.
The headphone mode filters each positional sound for each ear by its direction
(`spatial::from`).

- **What is filtered**: all positional sounds. The player's own sounds,
  conversation voices, non-positional sounds, the interface, music, ambience and
  movies stay bit-identical. Shared loops are panned as for speakers.
- **Head model**: a sphere with a radius of 8.75 cm and ears at 95 degrees, after
  published formulas. The far ear hears a sound up to 0.65 ms later (Woodworth)
  and with less treble (Brown and Duda, one pole and one zero).
- **Ear filters**: simple filters of our own.
  - In front: up to +4 dB around 4 kHz.
  - Behind: up to +3 dB around 1 kHz, and 75% less above 1.7 kHz.
  - Height: a notch around 8 kHz (-12 dB in front) that moves up by 50 Hz per
    degree. Above about 30 degrees, a +7 dB peak around 8 kHz replaces it.
- **Why no measured HRTF**: we compared this with MIT's KEMAR recordings by ear.
  The recordings cost more CPU time, and front and back were harder to tell
  apart.
- **Movement**: the direction changes with a time constant of 12 ms. All filter
  values are interpolated.
- **Close sounds**: within 0.5 m of the camera, a sound moves to the center of
  the head and is no longer filtered. The player's own saber hum is an example.
- **Order**: the headphone filter runs inside each sound, after the filters for
  walls and distance (`audio::through`). The reverb gets the sound before the
  headphone filter, because it has no direction.
- **Setting** (`sound.headphones`, under Options, Sound, Advanced Sound, where
  the games had "Force Software"; `game::sound::Headphones`): `off` (the default),
  `on` or `auto`. With `auto`, the mode is on while the sound device reports that
  it is headphones (`Mixer::on_headphones`, on Windows and PipeWire). Headphones
  on a sound card's audio jack are usually reported as speakers. `auto` stays off
  for devices with more than two channels, because these do their own headphone
  processing.
- **Cost**: 32 moving sounds took 4.9% of one core, compared with 3.1% for
  speakers. With 16 more loop holders it was 7.7%, compared with 4.6%.

Ears differ from person to person, so some players will still hear sounds in
front as if they were behind.

In a dump, `sound.headphones` has the setting, what the device reports and
whether the mode is on. The probe groups are "headphones" and "own loops". kjk
Studio can play a level for a listener in both modes
([guide](modding-sdk/studio/GUIDE.md#listening-to-sounds-in-a-level)).

## Ships and vehicles

The engines, guns, hits and parts of vehicles (`game::ship_sounds`) use the same
mixer path as all other sounds of the world. `VEHICLES.md` describes under "The
sounds of vehicles" what they sound like and how far they are heard. This section
says how they work together with rooms, walls and doorways.

- **Three ways** (`audio::HullWay`). `Direct` is the way of every sound that is not
  a vehicle's. `Own` is the way of the sounds of the ship that the listener is in,
  and `Outside` is the way of all other vehicles. A sound on the last two can go
  through the hull of the listener's ship.
- **Hull filter** (`audio::hull`). `Mixer::set_passage` says how loud a way is and
  above which frequency its notes become softer (`Passage`). The filter takes 12 dB
  per octave. A change takes 250 ms. With an open passage the sound stays
  bit-identical. The setting `sound.space` and the place of the camera choose the
  passages (`ship_sounds::passages`).
- **Order**. The hull filter runs inside each sound, before the filters for walls and
  distance. The reverb therefore gets the sound as it is inside of the cabin. A sound
  that the hull keeps out completely has no reverb either. The part of the reverb
  that grows with distance is off for a sound that comes through a hull.
- **Walls and doorways** (`Mixer::meets_walls`). The sounds of the listener's own ship
  never meet the walls of the area. The sounds of other vehicles meet them only while
  the passage from outside is open, which means that the listener is not in a ship.
  On the ground a building therefore muffles a passing vehicle, and the vehicle can
  be heard through an open doorway.
- **Rooms inside of ships** are areas of their own, and their walls stand still while
  the ship moves. The game works out where everything outside is as seen from the room
  (`ship_inside`). The sounds from outside go through the hull, so no ray is traced
  to them through the walls of the room.
- **Reverb** (`ship_sounds::room_of`). Open space has none (`DRY`). A room that kjk
  builds inside of a ship has the reverb of the type `GENERIC`. An area of the games
  uses its own room types, also when it is the inside of a ship.
- **Loop identity**. The loop of an engine is identified by its craft (`Hold::who`).
  It stays the same loop at any speed, although a fast ship moves much more than 2 m
  in a frame. Ships with the same engine start at different places in its clip.
- **Cost**. At most 8 engines play at the same time, however many ships there are.
  The rays to them count for the limit of 8 updated sounds in a frame. The hull
  filter does no work while no hull is between the listener and the sound. For 8
  engines on a PC with 4 cores, the mixer took 1.6% of one core in open space and
  about 2.4% in a room with reverb. The hull filter made no difference that could
  be measured.

In a dump, `sound.ships` has the style, the two passages, the room type that the ship
sets and the engines with their crafts. The engines are also in `sound.walls`. The probe
group is "ship sounds", and "walls and distance" checks engines that pass each other.

## What scripts set (the ambience hook)

The scripts' sound routines change sim state every view reads from the
presented snapshot (`sim::snapshot::sound`):
- a sound object's `ObjectState::state` (`sound::AS_PLACED`: as its UTS
  says; `PLAYING`, `STOPPED`: a script's `SoundObjectPlay`, `…Stop`,
  `…FadeAndStop`) and `volume` (1 + 0..=127 from `SoundObjectSetVolume`;
  0 the UTS's), and `pitch` (`SoundObjectSetFixedVariance`: 1 + hundredths
  of its speed; 0 the UTS's variation); a loop plays at its first holder's
  speed;
- `Snapshot::area_sound` (`AreaSound`): the music, battle music and
  ambience, each started or stopped by `MusicBackgroundPlay`/`Stop`,
  `MusicBattlePlay`/`Stop`, `AmbientSoundPlay`/`Stop`, its day's and night's
  track (`…ChangeDay`, `…ChangeNight`, `MusicBattleChange`; `None`: the
  ARE's) and the ambience's volume (`AmbientSoundSetDayVolume`, `…Night…`).
  Reset on each install.


## What plays when

The world's own sound (`game::ambience`), from the presented snapshot
and the area's files (`asset_odyssey::sound`: the GIT's `AreaProperties`,
the ARE's `IsNight`, each sound object's UTS, each door's and placeable's
sounds, each creature's footsteps). The area's sound and every file it
plays (objects, footsteps, music day and night, battle music and its
stingers, ambience) are read (the clips decoded, the beds kept coded) with
its scene as the module
loads (`ambience::Preread`, beside the scene on the installer's thread:
about 130 ms for `end_m01aa`), so the music, the ambience and the objects
sound from the world's first frame, as KOTOR's do; a swap whose scene does
not carry them (an install with nothing to draw) reads them on a thread of
the view's:

- **Music**: `ambientmusic.2da` row `MusicDay` (`MusicNight` in an area
  that is night), column `resource`, from a stream folder. It first plays
  the area's `MusicDelay` after the player enters the area, by a module
  change or a load alike. It plays through, then again `MusicDelay` after
  it ends (`asset_odyssey::sound::Song`, issues 291 and 363). This is K1's
  executable's timing: nothing starts the music when an area loads, and the
  music's update waits `MusicDelay` (at least 1 ms) whenever the music is
  on but not playing. `MusicDelay` is 120 s in most K1 areas, 20 s in most
  TSL areas, and 0 in some areas of both games (the Star Forge's last hall
  starts its music at once). kjk keeps the area's own wait but never waits
  longer than the rule `world.area_music.wait_ms`. The
  last area's music stops at a module change: it never carries over, even
  when the next area names the same track. A script's
  `MusicBackgroundPlay` starts the music at once, during a wait too, and a
  new track (`MusicBackgroundChangeDay`) starts at once. Row 0 is none.
- **Battle music** (`game::battle_music`; neither reference plays it, the
  rule is K1's executable's, 2026-10-24): while the area's battle flag is
  up, the area's `MusicBattle` row loops, faded in over 1.5 s; the music
  fades out. The flag goes up with a script's `MusicBattlePlay`, or when a
  seat's body is stirred (`excitedduration.2da`, 10 s: an attack or power
  landing on it or by it, or on or by one of its party within
  `PercepRngDefault`, 20 m, in a fight with one hostile to it) while a
  living creature hostile to it stands within 30 m; it comes down with
  `MusicBattleStop`, or when the last stirred seat's 10 s run out (which
  ends a script's battle music too). Shots and swings at the air, a duel
  with a friend, others' fights in a cutscene play none. As the flag drops
  one of the row's stingers (`stinger1..3`, e.g. `mus_sbat_sithbs`) plays
  through, then the music begins again (unless a script stopped it, as
  the games' `k_act_cmusic_on` does). A kjk rule adds one more end (issue
  322). Battle music still playing when a conversation ends stops once the
  rule's wait (`world.battle_music.after_talk_ms`) has passed, if no seat
  has been stirred since. In KOTOR a script's battle music that no fight of the
  player's follows plays on until the area is left or a save is loaded.
  The Sith Academy's duel between a student and a prisoner
  (`kor35_duelconv`) starts it again in the conversation's last reply, so
  there it played on after a fight the player only watched.
- **Ambience**: `ambientsound.2da` row `AmbientSndDay` (or night), looped,
  at its volume (`AmbientSndDayVol`, `AmbientSndNitVol`, 0 to 127),
  straight, as the executables set a streamed sound's (below, "Gains").
- **Scripts** (`snapshot::AreaSound`) win over the area: a track stopped
  or started, its row changed (`MusicBackgroundChangeDay`, …), the
  ambience's volume. A save keeps the rows and the volume but not whether
  a script started or stopped a track, as both executables save only the
  rows and volumes (`MusicDay`, `MusicBattle`, `AmbientSndDayVol`, …). So
  after a load the music and the ambience play again and the battle music
  is off, even when a script had started it (issue 322).
- **Sound objects** (the GIT's sounds, their UTS): on as placed (`Active`)
  or as scripts switch them (`SoundObjectPlay`, `…Stop`, `…SetVolume`).
  One with a single `Looping` sound holds it where it stands, seamlessly;
  the rest play one sound at a time, the next `Interval` ± `IntervalVrtn`
  ms after one ends, picked at random (`Random`) or in order, and stop
  after the last unless `Continuous` or `Looping`; the first within its
  first interval, so objects placed together do not all sound at once (a
  sound not read yet waits its turn). Volume `Volume` ± `VolumeVrtn` in its
  group ("Placed sounds by group" below),
  speed 1 ± `PitchVariation`, `Elevation` metres up, a random spot within
  `RandomRangeX/Y` (`RandomPosition`); full within `MinDistance`, nothing
  past `MaxDistance`, placed if `Positional`, else in both ears alike.
  `Hours` and `Times` are not read (no time of day yet). A script's
  `SoundObjectPlay` starts one at once from its first sound, each time it
  is called (`ObjectState::plays`), not within its first interval. In a minigame one
  not `Positional` is heard alike everywhere, and the ARE's minigame
  `Music` is the music (`MINIGAMES.md`, "Heard").
- **Doors and containers**: `placeableobjsnds.2da` by the appearance's
  `SoundAppType` (a door's `genericdoors.2da` row by its generic type,
  `doortypes.2da` by a non-zero appearance; Q-0091): `opened` when a door's
  state leaves 0 or a container's first user opens it, `closed` back;
  `locked` when one fails to open (K1's feedback for a locked object: the
  engine's `sim::notice::LOCKED_SOUND`, a `Sound` told to every player,
  played as the object's own). `used` has no signal in the snapshot yet.
- **Scripts' sounds** (`PlaySound`): told to every player as a notice
  (`sim::notice::Sound`, the network's message 12), each played once as
  soon as its file is read (dropped if not read within 2 s): at the object
  that played it and moving with it (a ronto's bellow, a tach's cry), in
  the scripts' sounds' group ("Placed sounds by group" below); the
  module's or area's heard alike everywhere. Placed `c_`, `p_` and `n_`
  resrefs share a single global `Channel::OneShot` slot (`m_pOneShotStream`
  in both K1 and TSL): a different one-shot replaces the active one, while
  a duplicate of the same sound still playing is dropped rather than
  restarted. `dump`'s `ambience.scripted` counts them.
- **Sound-set lines** the engine has a character say (Security: begun
  "No problem.", failed "Didn't work.", done "Got it." for K1's male
  player; slots 22, 23, 24, `fmt_odyssey::ssf::slots`): a `Sound` named
  `*ssf<slot>` (`sim::notice::Sound::line`), told to every player, played
  as the scripts' sounds are, in the speaker's voice slot. The view reads
  the line when said: a creature's sound set is its template's
  `SoundSetFile`, a player's its persona's (`soundset.2da`
  `Player_<Female|Male>_W` by the portrait's sex: K1's `_B` sets have no
  recordings in the install; TSL's player has none); the SSF's strref
  there, the talk table's sound for it, all read from the module's own
  game (a log line `sound-set line` names each line's sound as it is
  read). Voice only, no subtitle or bubble.
  A set says each line in its own voice (`creature::own_line`, Q-0362).
  A voice is the name a set's recordings share before their last `_`
  (`c_drdsntry` for the sentry droid's). A set's voice is the one most of
  its lines are in. A line in a voice named as another set's file
  (`c_bantha` is the Bantha set's) does not count. A set with no line
  left has the voice of the recordings whose name spells the set's file
  name's letters in order (`c_drdasasin` for `c_drdassassin`). A line in
  another voice plays the recording of the same kind in the set's voice
  (`c_drdasasin_hit1` for `c_bantha_hit1`), where the talk table has
  one. BioWare's data has K1's assassin droid set (the Vulkar base's
  sentries and patrol droids) say a brith's battle cry, an astromech's
  attack grunt, and a bantha's pain grunt and death. K1's Mark IV droid
  dies with the Mark I's death cry. TSL's astromech set attacks with the
  assassin droid's grunt. Both games' executables play the SSF's line as
  it is. `kjk sim probes --only "sound sets"` checks every set of both
  games.
  The fight's grunts (`game::grunts`, `COMBAT.md` "Sounds") are such
  lines the view says itself, its own choice as the executable's client's.
- **A conversation's voice** (`dialogue_view`): its line's VO in the
  speaker's voice slot (a line skipped stops it), unplaced
  (`Falloff::Unplaced`: alike in both ears, wherever the speaker stands,
  as reone and xoreos play it), so a speaker far from the shot is heard
  (Taris's duel announcer, 91 m from the ring's cameras). Barks keep
  their place.
- **Barks' voices** (`game::bark_view`; the bubble: `UI.md`,
  "Barks"): each bark's once, from when it was barked: a one-liner's as
  its line would play in a conversation, a `BarkString`'s its talk-table
  entry's sound (K1's name theirs: the turret's "Incoming fighters!" is
  `nm12aacuts01001_`). From a drawn speaker, following it, in its voice's
  slot; from nobody, or in a minigame, heard alike everywhere. Barks alike
  at once are voiced once (the turret's skybox script runs for the module
  and the area both). A voice plays out past its bubble.
- **Footsteps** (Q-0093): a character's, each time its footstep cycle
  (`move_body`'s `footstep_cycle`) passes 64 or 192 while it moves (Quake's
  footsteps rule): `footstepsounds.2da`'s row for its appearance's
  `footsteptype` (players: row 0, `Soft`), column the floor's
  (`surfacemat.2da` `sound` code of the walkmesh face traced under it:
  dirt, grass, stone, wood, water, carpet, metal, leaves), one of three at
  random, at its soles, speed 1 + `pitchoffset`, in its footsteps' group
  ("Placed sounds by group" below). A rolling or floating droid holds its
  `rolling` sound while it moves, in the same group: an astromech's hum is
  heard within 8 m of it, not across the room. A character
  standing still steps where its KOTOR clip passes an `snd_Footstep` event
  (a script's clip, a cutscene's stunt: `ambience::ClipSteps`), the K1
  executable's only source of footsteps; one moving is stepped by its walk
  alone, so no step is heard twice. A humanoid (rows `Soft` and `Hard`)
  steps JA's footsteps instead (`ja_footsteps`): the floor's ground
  (`collision::Ground`, from the texture drawn on it: Tatooine's and
  Korriban's dirt is sand, Telos's polar carpet snow, Anchorhead's deck
  plates metal; `collision_odyssey::ground`), walking or running (from 180
  units a second), one of four. A soft landing is a step too. To hear
  them all: `kjk play --stage floors` lays a patch of each game's floors
  per ground, the line at the top naming the one underfoot
  (`floor_arena`).
- **Landings and rolls** (`landing_fx`, as JA sounds a landing):
  a roll starting sounds `roll1` in the body slot; a landing over force 7
  (falling speed squared over 10,000, a crouched one twice, a roll out of it
  two thirds) `land1`, over 44 `fallsplat`, a jump coming down at or above
  its start counting 8 at most. Any landing at over 300 units a second on
  dirt, sand, snow, mud or gravel plays JA's `materials/<ground>_large`
  effect where it touched: its dust and its sound (`sand_land`, …).
- **Gains** (`prioritygroups.2da`; TSL's Mac executable's
  `CExoStreamingSoundSourceInternal::SetVolume`): the executables play a
  streamed sound (music, ambience, a conversation's voice) at its volume
  over 127 × its priority group's `volume` (TSL `volume_pc`) over 127 ×
  its slider, straight into OpenAL's gain; the four sliders start alike
  (85 of 127). Here a conversation's voice is the reference, at full (an
  unplaced cue, 0.5 in each ear), and each bed is held at
  `0.5 × group / Non_Player_Chat × volume/127`: K1's music (`Streams_Music`
  64, stingers `Music_Stingers` 64) at 0.36, its ambience
  (`Looping_AreaWide_Ambients` 95) at 0.53 × its volume over 127; TSL's
  ambience 112. The menu's and credits' music, with no area's tables, as
  K1's.
- **Placed sounds by group** (`Tables::placed_level`, `ambience::placed`):
  every sound in the world that comes from KOTOR's files plays in the
  priority group the executables give it (read in TSL's Mac executable).
  The group sets how loud the sound is and how far it carries. A sound is
  at full volume within the row's `maxvolumedist` and silent past its
  `minvolumedist` (TSL's `_pc` columns), falling straight between the two
  as a sound object does. A group without distances is heard alike
  everywhere. The executables first scale a sound's volume by its
  group's (`volume × group / 127`, rounded down). A streamed sound (a
  sound object's loop, a sound-set line) then plays at that over 127
  times its slider. Any other placed sound (`Set3D`: a footstep, a door, a
  script's sound) plays at that product raised to the power 0.6. The gain
  here is that level over a conversation's voice at the same slider, so
  at 85 of 127 a small creature's footstep (K1 65) is 1.11 times a voice.
  The groups:

  | Sound | Group (row) | K1: volume, full within, silent past |
  |---|---|---|
  | A footstep or a droid's rolling or hovering loop | the player's character's `Player_Footsteps` (19); a creature of size category 1 to 3 `Medium_and_Small_Creature_Footsteps` (20); any other size `Large_Creature_Footsteps` (18) | 65, 4 m, 8 m; 65, 4 m, 8 m; 100, 25 m, 30 m |
  | A door's or a container's sound | `Single_Shot_Positional` (22) | 120, 20 m, 30 m |
  | A sound object's loop | `Looping_Positional_Ambients` (5), or `Looping_AreaWide_Ambients` (4) when not `Positional` | 100 or 95, at the object's own distances |
  | A sound object's single sounds | `Single_Shot_Positional` (22), or `Single_Shot_Global` (21) when not `Positional` | 120, at the object's own distances |
  | A script's `PlaySound` | `Scripted_PlaySound` (10) | 127, 10 m, 80 m |
  | A sound-set line (a grunt, a battle cry) | a creature of size category 4 or more `Large_Creature_Vocalizations` (16); any other `Medium_and_Small_Creature_Voclizations` (17) | 127, 30 m, 50 m; 127, 15 m, 25 m |
  | A visual effect's sound (`script_fx`) | `Normal_Spell_Effects` (13) | 127, 25 m, 40 m |

  JA's humanoid footsteps carry as far as KOTOR's steps of the same
  group but keep their gain of 0.6 (JA's own mix). JA's fight sounds
  (sabers, blasters, grunts JA plays) keep JA's placing above.
- **The menu** (before a game): K1's main menu plays `mus_theme_cult`,
  character creation `mus_theme_rep` (reone's and xoreos's), looped.
- Nothing plays while a movie is up; the music begins again after it.
- **The screens' sounds** (`game::ui_sounds`, `UI.md` "Controls'
  sounds"): each `GuiSound` the screens make, by its `guisounds.2da` row's
  label, its `soundresref` read from the screens' install as first played
  (`sound::Added`, so the menu's mixer has them too), started at once and
  alike everywhere (`sound::Now`, `Mixer::play_now`: over a break or a
  movie too). The store's purchase `gui_invadd`, sale `gui_invdrop`; the
  equip page's item worn `gui_invselect`, taken off `gui_invdrop`; a party
  member come to a level (the HUD's mark lit) `gui_level`. A dump's
  `sound.cued` lists them as started.
- **The game's own interface sounds** (`game::ui_sounds`): a quest
  moved on `gui_quest`, one ended `gui_complete` (`guisounds.2da`
  `Quest_New_Notify`, `Quest_Complete_Notify`); Security's animations
  (`unlockdr`, `unlockcntr`) `gui_lockpick`, disarming or recovering a
  mine `gui_minedisarm`, setting one `gui_minearm`, where its user is, as
  the animation begins (K1's exe picks them by the animation); pazaak's
  `mgs_drawmain` (a main-deck card), `mgs_playside` (a side card),
  `mgs_startturn` (the player's turn), `mgs_winset` / `mgs_loseset`,
  `mgs_winmatch` / `mgs_losematch`, from the table's changes
  (`pazaak_view`).

`dump` shows `ambience`: the area, what plays (`music`, `battle`,
`stinger`, `ambient`), clips read and failed, objects sounding, sounds
cued, footsteps, doors' and containers' sounds. Each track that starts or
stops is logged (`sound: plays` / `stops`), so a run's log and trace
(`KJK_PERF=1`) show them.

## Movies

KOTOR's and TSL's movies are Bink 1, revision "i". This includes the
high-resolution movies that mods ship, such as TSL movies at 1600 × 680 and
1600 × 1200. kjk decodes them itself (the `bink` crate), so a player does
not need `ffmpeg`. A thread decodes the pictures a few frames ahead of the
one shown and turns each into RGBA (`movie::player`). The whole sound
track is decoded when the movie starts, which takes less than a second
for the 6-minute credits, and it plays as a 16-bit WAV. Nothing goes into
the store. The decoder's output matches `ffmpeg`'s exactly on every frame
of all 123 movies of both games, and its sound is within 0.00002 of
`ffmpeg`'s. `kjk movie compare k1` (or `tsl`, with movie names or
`--frames N` to compare less) runs that comparison on the install's
movies. It needs `ffmpeg`.

A movie that is not Bink 1 revision "i" (a Bink 2 movie, say) still goes
through `ffmpeg` (with `ffprobe`, from the `PATH`), which makes it ours
once (`movie`, `kjk movie import`): its frames as JPEGs (`-q:v 6`, about
370 KB a second at 640 wide) and its sound as one MP3 (FLAC where `ffmpeg`
has no MP3 encoder), in the store, keyed by the movie's bytes
(`import/<game>/movies`). Without `ffmpeg`, such a movie is skipped, with a
warning.

- **What plays them**: `PlayMovie` and `StartNewModule`'s `sMovie1..6`
  (which play over the load), and TSL's `PlayMovieQueue` (the movies
  `QueueMovie` kept, in order, one run: the galaxy map's takeoff,
  hyperspace and landing, the endings), sent to every seat as a script
  screen (`notice::Screen::Movie`); the console's `ui script movie 01a`; a
  menu opens with K1's logos, `leclogo`, `biologo`, `legal` (xoreos's
  order; a headless menu, a check, opens on the menu unless
  `KJK_MOVIES=1`). The Endar Spire's: `01a` (the opening crawl, its
  area's `OnEnter`), `01c` (the escape pod, into `STUNT_00`).
- **How** (`game::movie_view`): one after another, over everything,
  black to the window's edges from the first movie to the end of the last
  one queued (the menu under the logos never shows between two of them,
  and its music waits for the last), the picture as large as the window
  allows, keeping its shape (on an ultrawide window, a wide movie fills
  the width), its sound a bed at full gain. Escape, Space, Enter or a click
  skips it, unless it was queued unskippable (`QueueMovie`'s flag; a skip
  of a skippable queued one drops the rest of its run, as TSL's player
  drops the rest of its list: QUIRKS Q-0237) (a press, taken: the conversation and screens under it get no
  keys or pointer while it is up). Play reads none of a player's input
  while one is up, the host's and a guest's alike (`sim_host::PlayerInput`:
  no keys, buttons or mouse turning; the host plays it for everyone). A headless run skips every movie (its
  checks and captures would film the crawl) unless `KJK_MOVIES=1`;
  `KJK_MOVIES=0` skips them in a window too (as xoreos can skip videos).
- **The world waits** (the owner's rule, 2026-10-02, as KOTOR freezes it):
  the host steps no ticks while its movie is up or a break holds (so in
  co-op the host's skip decides when play goes on; a guest's skip ends only
  its own picture)
  (`PARTY.md`), and every sound but the
  movie's is paused where it was (a voiced line, a saber's hum), the
  sounds waiting for their time waiting the pause out (`Mixer::hush`).
  What is heard, and the movie, run on the game's time plus the time the
  world has waited (`sim_host::Waited`: real time in a window, the held
  animation time's under `anim` and `record`), so a recording's frames
  and its `audio.wav` keep in step and its world waits too.
- `dump` shows `movie` (the one up: its frame and time) and `movies` (those
  played and queued). Subtitles (`*.bik.*sub.txt`, other languages) are
  not read; the English ones are in the pictures.
