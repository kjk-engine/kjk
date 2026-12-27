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
  as far; `Falloff::Far` eight. A sound heard alike everywhere
  (`Falloff::Everywhere`: a sound object that is not `Positional`, thunder, an
  area's script sound, a bark from nobody, the player's own craft in a
  minigame) is 0.5 in each ear, whatever place it is given. Placed again every
  frame; one following its character moves with it; one gone silent stops (not
  a voice).
- **Brought and hushed.** A view may bring clips it read itself
  (`sound::Added`, a conversation's voiced lines) into the bank before the
  frame's cues, and silence a character's slot at once (`sound::Hush`,
  `Mixer::stop`: what plays there and what waits to).
- **Loops** are held afresh every frame, each holder with its falloff, gain
  and speed. **Each holder has a sound of its own** (`Mixer::keep_loops`), so
  two sabers' hums are heard on their own sides. Of the loops that several
  hold, the 16 loudest holders have one. A loop's others play as one sound,
  each ear summed (at most full), at the first one's speed. A holder gives its
  sound up to one that is a quarter louder, over 100 ms. Each sound begins
  0.618 of the clip after the last: in step they were one sound with a ring to
  it. All of one name are together no louder in an ear than one at full
  volume. A loop with one holder plays as it did before. JA adds all of them
  up in one sound.
- **Who holds a loop** (`game::sound::walls`): whoever `Hold::who` says, and
  else the one of that name that was nearest a frame ago, within 2 m.
- **A lit saber hums** from the middle of its drawn blades
  (`scene::DrawnBlades`), and from its bearer's place where none is drawn. JA
  has it at the bearer's place. The player's own stays at the camera.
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
- **Rooms echo** (`audio::room`, "Room echo" below): the world's sounds and
  voices, never the interface, music, the ambience or a movie.
- **Walls and distance** ("Walls and distance" below): a wall or a shut door
  makes a sound dull and quieter, and a far sound loses some of its high
  sounds.
- **Doorways** ("Doorways" below): a sound behind a wall is heard from the open
  doorway that leads to it.
- **Headphones** ("Headphones" below): a second way to place a sound.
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

Both games say what kind of room each room is: `EnvAudio`, a row of
`soundeax.2da`, 0 (`GENERIC`) to 23 (`NOREVERB`), in each entry of the ARE's
`Rooms` and in the GIT's `AreaProperties` for the area. Their sound cards made
the echo of it (EAX). kjk makes its own.

- **Which kind** (`asset_odyssey::module::room_acoustics`, kept on
  `RoomIr::acoustics` and `LoadedScene::acoustics`): the room's own number,
  else the area's, else 0. A number the table does not have counts as none.
  K1 has rooms of 40 to 88 (`m02ab`, `m26ae`) and areas of up to 92.
  `[verify]` what the executables do with one.
- **Which room** (`game::sound::HeardRoom`): the one whose floor the camera is
  over, looked for again when the camera has moved 0.1 m. Over no floor it
  stays the last one. `[verify]` whether the executables go by the camera or
  by the controlled character. A sound echoes as the listener's room does,
  wherever it was made.
- **The echo** (`audio::room::KINDS`): each kind has a size, a decay (the
  seconds to fall by 60 dB), how much sooner its high sounds die, a gap before
  the echo begins and a level. The numbers are kjk's own. No other
  program's table was read. It is a feedback delay
  network of 16 lines behind 4 short smears. It is stereo, and takes about
  0.4% of one core. A listener who goes into another room leaves two echoes
  for a while: the last room's rings out, and takes no new sound.
- **What echoes** (`mixer::ECHOING`): the world's effects in full, a voice at
  half, since a conversation's speaker is heard close by. The interface, the
  music, the ambience (its files have their own rooms in them) and movies stay
  dry. Each sound gives its own share (`audio::through::Feed`), after its
  options' slider, so a silent slider silences its echo. The echo falls with
  the root of the sound's volume over distance, and a far sound echoes more
  next to itself than a near one, at most 4 times.
- **The setting** (`sound.room_echo`, Options, Sound, Advanced Sound, "EAX" in
  the games): `off`, `low` (0.5, the default), `medium` (1, as the kind says)
  and `high` (1.6). While it is off no sound gives anything to the echo, and
  the mix is the same to the bit as without it.

A dump's `sound` has `echo`, how loud it is, and `room`: the heard room's
index, its kind and the kind's name. `kjk sim probes` checks all of this in
the group "room echo". kjk Studio shows and changes each room's kind
([its guide](modding-sdk/studio/GUIDE.md#room-echo)).

## Walls and distance

What a sound loses on its way beside its volume over distance ("Placing").
Only sounds with a place in the world lose it (`spatial::placed`): not the
player's own, a conversation's voice, sounds heard alike everywhere, the
interface, music or the ambience. The numbers are kjk's own. `[verify]`
whether the original games did anything about walls.

- **How much a wall hides** (`game::sound::walls`): five lines go from the
  camera to each sound, one to the sound and four to places 1 m round it, and
  the share that is blocked is the share that is hidden. The four are turned
  by 27 degrees, so no two lines lie over each other or at one height. Past a
  corner they are then blocked one after another. A place that would lie
  behind a wall beside the sound is moved to that wall. What lies within 20 cm
  of the sound does not count. A character's sound is looked for at its chest.
- **What blocks**: what stops a shot (`Contents::SOLID`), with the doors as
  they stand. A room's window, grate or light beam that is drawn see-through
  does not, and neither does a placeable. A thin door hides as much as rock.
- **When**: before a sound begins, and again when it, the camera or a door has
  moved (15 cm). At most 8 sounds already playing are looked at in a frame,
  the one that waited longest first. What is hidden changes over 300 ms.
  A loop stays the same one from frame to frame ("Loops"), so a hum that moves
  fades as well. A saber's hum is looked for at its bearer's chest, because a
  blade can stick into a wall.
- **What it does** (`audio::through`): a fully hidden sound plays at 0.4 of its
  volume, with 0.15 of its high sounds (from about 400 Hz up). That is about
  as loud as a quarter of the whole sound. A sound at the end of its range has
  half of its high sounds (from about 3 kHz up). Between that the numbers go in
  a straight line. Close by and in the clear a sound stays the same to the bit.
- **Loops that play as one sound** ("Loops") share one filter: the mean of what
  each holder's would be, by how loud it is.
- **The cost**: the filters run inside each sound and not on a track of its
  own. 32 sounds at once took 2.9% of a core, 2.4% without the filters and
  4.0% with a track for each. A line takes 2 to 6 microseconds. On a walk
  through `152har` the sound system took 0.22 ms of a frame on average, and
  0.18 ms with one line and no filters.

A dump's `sound.walls` has each loop held with its volume, how much of it is
hidden, what is left of its high sounds and where it is heard from if it comes
round ("Doorways"), and the same two of each sound that plays once. `walls_drawn_most` is the most sounds looked at in one
frame, `walls_waited_most` the most frames one waited. `kjk sim probes` checks
all of this in the group "walls and distance". kjk Studio puts a listener into
a level and shows the same lines
([its guide](modding-sdk/studio/GUIDE.md#hearing-a-sound-from-a-place)).

## Doorways

`game::sound::round`. A sound that a wall hides can still come round it,
through an open doorway. It is then heard from the doorway, as far off as its
way is long, and less dull than through the wall. The numbers are kjk's own.

- **The way** is looked for over the floor where characters can walk
  (`collision::nav::NavMesh::ways`), past placeables and through every door
  that is not shut. One search from the listener finds the ways to all sounds
  within 60 m. It is made in a frame in which a hidden sound is looked at
  ("Walls and distance"), and a way turns tight round its corners.
- **A sound off the floor** is on the way when it is seen from 1.5 m over the
  floor under it, or from the way's last corner. The floor is looked for up to
  8 m under it and 2 m beside it. A sound with no way is heard through the wall.
- **Where it is heard from**: the way's next corner that is more than half a
  metre off. A sound that is half hidden is heard from half way between its own
  place and that corner.
- **How dull it is**: a quarter of what the wall would do, and all of it once
  the way has turned by 270 degrees. One open door between two rooms is about
  100 degrees, which leaves a bit over half.
- **Round or through**: the louder of the two is heard, and the one heard now
  keeps its place until the other is a tenth louder. A sound close behind the
  wall and far from the door comes through the wall.
- **Changes** take 300 ms for how dull it is. For where it is heard from it is
  two thirds of the way in 100 ms, first turned and then moved off, so that a
  sound that changes sides does not pass through the listener.
- **What is forgotten**: a voice is kept while its speaker is out of earshot.
  It then loses the doorway it was heard from, and is at its speaker's place
  again. When the player takes over a character, that character's voice loses
  its wall as well.
- **What it does not know**: a gap that nobody can walk through, such as a
  balcony or a window that is solid to shots. The straight lines alone see
  through those that are open.
- **The cost**: the search from the listener takes 0.01 to 0.04 ms and a way
  1 to 5 microseconds. With 29 sounds round a listener who walks, all of it
  adds 0.05 ms to a frame.

`kjk sim probes` checks this in the group "doorways". kjk Studio draws the way
and a map of how loud a sound is on the floor
([its guide](modding-sdk/studio/GUIDE.md#hearing-a-sound-from-a-place)).

## Headphones

`audio::ears`. Speakers stand in a room, and the room brings a sound from the
left to the right ear too. Headphones do not, so "Placing" leaves a sound at
the side in one ear alone, and one ahead sounds as one behind. With
headphones each sound of the world is filtered for each ear by where it comes
from: right or left, ahead or behind, above or below (`spatial::from`).

- **What is filtered**: every sound with a place in the world. Not the
  player's own, a conversation's voice, sounds heard alike everywhere, the
  interface, music, the ambience or a movie. Those stay the same to the bit.
  Of a loop's sounds the one that several holders share is placed as for
  speakers.
- **The head** is a ball of 8.75 cm, after published formulas. The far ear
  hears a sound up to 0.65 ms later (Woodworth) and duller (Brown and Duda,
  one pole and one zero). The ears sit at 95 degrees.
- **The outer ear** is kjk's own, and simple. A sound ahead is up to 4 dB
  louder round 4 kHz. One behind is 3 dB louder round 1 kHz, and three
  quarters of what lies above 1.7 kHz are gone. A gap round 8 kHz, 12 dB deep
  for a sound ahead, moves up by 50 Hz for each degree that the sound is
  higher. From about 30 degrees up a rise of 7 dB round 8 kHz takes its place.
- **Why not measured ears**: recordings from a dummy head (MIT's KEMAR) were
  tried by ear next to this. They cost more, and their front and back were
  harder to tell apart.
- **Moving**: a sound turns two thirds of the way to its new direction in
  12 ms, and every number of the filter moves in a straight line meanwhile.
- **Near**: within half a metre of the camera a sound moves to the middle of
  the head. There it is as it was made, as the player's own hum is.
- **Where it runs**: inside each sound, after the wall and the distance
  (`audio::through`). The room's echo gets the sound from before it, because an
  echo comes from everywhere.
- **The setting** (`sound.headphones`, Options, Sound, Advanced Sound, in the
  place of "Force Software"; `game::sound::Headphones`): `off` (the default),
  `on`, or `auto`. Auto is on while the sound device says that it is
  headphones (`Mixer::on_headphones`; Windows and PipeWire say so). It is a
  hint only: headphones in the socket of a sound card count as speakers. It
  stays off for a device of more than two channels, which makes the two for
  the ears itself.
- **The cost**: 32 sounds at once, all moving, took 4.9% of a core, and 3.1%
  placed for speakers. With 16 holders of a loop besides, it was 7.7% and 4.6%.

Everyone's ears differ, so some players hear a sound ahead behind them. Seeing
what makes it and turning the camera help.

A dump's `sound.headphones` has the setting, what the device says, and whether
it is on. `kjk sim probes` checks this in the group "headphones", and the
holders' own sounds in the group "own loops". In kjk Studio a listener in a
level can hear both ways
([its guide](modding-sdk/studio/GUIDE.md#hearing-a-sound-from-a-place)).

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
