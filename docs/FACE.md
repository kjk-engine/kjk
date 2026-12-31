# Faces with a face file

A KOTOR head has about 20 bones in its face. The games' clips, lip sync and
head look move those bones. A modern face needs more of them, but no clip
would move the new ones.

A **face file** solves this. The skin of the new head hangs on bones of its
own, named `fx_00`, `fx_01` and so on. The file `models/<head>.kjkface` says
how these bones follow the old ones. The engine computes them in every frame,
so every clip of the games moves the new face.

A head without a face file works as before.

The code is in `game::face_rig`. The numbers of a loaded file are in
`asset_odyssey::face`.

## Words

- A **driver** is one of the old face bones, such as `f_jaw_g`. Clips move it.
- A **face bone** is one of the new bones, `fx_00` to `fx_NN`. The engine
  moves it.
- A **control** is a named movement of the face with a strength from 0 to 1,
  such as `lip_corner_puller_l`. The names are the 68 names of OpenXR face
  tracking (`face_rig::file::CONTROLS`). `_l` and `_r` are the left and the
  right side of the character's own face.

## The file

The file is JSON. It lies beside `models/<head>.toml`, in the mod that brings
the head's `.mdl`. The models for a distance (`<head>_lod1`, `<head>_lod2`)
use the file of the head when they have none of their own.

| Key | What it holds |
|---|---|
| `version` | 1. |
| `drivers` | The names of the drivers. |
| `limits` | One entry for each driver: the 6 lowest and the 6 highest values of its numbers. This key may be left out. |
| `bones` | The names of the face bones. |
| `follow` | 6 rows for each face bone. Each row has 6 numbers for each driver. |
| `controls` | The names of the controls. The engine reads `jaw_open` as `jaw_drop`. |
| `control` | 6 rows for each face bone. Each row has one number for each control. |
| `visemes` | 16 rows, one for each mouth shape of a `.lip` file. Each row has one strength for each control. This key may be left out. |
| `blink` | `{"left": …, "right": …}`, the controls that close the left and the right eye. This key may be left out. |
| `larger` | By which part of its size the head is larger than the plain hero head, such as 0.08 for 8%. A smaller head has a number below 0. Masks get the same size (`docs/EQUIPMENT-BUILD.md`). This key may be left out, and it is 0 then. |
| `meet` | `{movement: muscle, …}`, how the lids of a closed eye still meet while a muscle moves the skin around it. Each `movement` is a control of its own, for example `lids_meet_cheek_raiser_l` for the muscle `cheek_raiser_l`. It puts the lids back in their place. The engine sets its strength itself: how far the eye is closed times the strength of the muscle. The names of the muscles end in `_l` or `_r`, which tells the engine the eye. `tools/hero_human/lids_meet.py` makes these movements. This key may be left out. |
| `tuck` | `{"toward": [A, B], "jaw": J, "suck": S, "lift": [C, D]}`, how the lower lip of this head reaches its upper teeth for F and V. The jaw opens to `J` at most, `lips_toward` gets `A + B * jaw`, `lip_suck` gets `S`, and `upper_lip_raiser` gets `C + D * jaw`, so that 1.5 mm of the upper teeth shows. The lower lip rolls in so far that about a fifth of its red goes out of sight. The chin stays down, because a raised chin pushes the lower lip over the teeth. Without `lift`, the upper lip rises by 0.2. `tools/hero_human/lip_tuck.py` measures these numbers. This key may be left out. |
| `opens` | `{"control": [...], "follow": [...]}`, how far in metres the middle of the lips comes apart for one unit of each control and of each number of the drivers. The skin shader makes the teeth darker while the lips are close together, as in films of real people. This key may be left out. The teeth then always get the full light. |

Six numbers describe how a bone moved from its rest. The first three are its
position minus its rest position, in metres. The last three are the rotation
vector of `rest^-1 * now`, in radians. Both are in the space of the bone's
parent, as the `.mdl` stores them. In a head model +Z is up, +Y is the way the
face looks, and -X is the character's left.

The engine works out each face bone in five steps.

1. It holds the six numbers of every driver within `limits`. Some clips of the
   games throw a bone of the face far out of place.
2. It multiplies `follow` by the six numbers of every driver.
3. It adds `control` multiplied by the strength of every control.
4. It limits the result. A face bone moves at most 0.08 metres and turns at
   most 1.4 radians.
5. It places the bone at `rest position + offset`, turned by
   `rest rotation * exp(rotation)`.

A file with a wrong size, a number that is not finite, or a name that appears
twice is not used. The log says why. A control whose name is not an OpenXR
name works, and the log mentions it.

## Speech

When the file has `visemes`, the head speaks with its controls. The engine
mixes the 16 mouth shapes as it does for `[speech] coarticulation = true`
(`speech::weights`), and scales them by the loudness of the voice.

- At ordinary loudness the mouth takes the shapes that the file gives.
- Controls whose names start with `jaw_` move slower than the others.
- Shape 11 (B, M and P) always gets its full strength, so the lips close in a
  whisper too. Shape 8 (F and V) gets at least 90%.
- While the character speaks, the seven mouth drivers do not move the face
  bones. The engine takes the mouth over from the clip in 0.06 seconds and
  gives it back in 0.25 seconds. The seven mouth drivers are `f_jaw_g`,
  `f_um_g`, `f_lmc_g`, `f_rmc_g`, `f_llm_g`, `f_rlm_g` and `f_tonguetip_g`.

The driver bones themselves stay where the clip has them. A mesh that hangs on
`f_jaw_g` directly, such as the lower teeth of a stock head, therefore does not
move with speech. Hang the teeth and the tongue on face bones.

## Acted lines

A mod can bring an acted performance for a voice line. The file is
`lines/<voice>.kjkline` in the mod, where `<voice>` is the name of the voice
recording. When the character speaks that line, the head plays the performance
in place of the mouth shapes of the `.lip` file. Every other line speaks as the
chapter above says.

A **take** is a finished performance. It holds the strength of every control,
the turn of the head and the eyes, and the lids, 60 times a second. The crate
`face_act` makes a take from a line file. The same line file always gives the
same take, on every head.

### The line file

The file is JSON.

| Key | What it holds |
|---|---|
| `text` | The words, for the reader. |
| `length` | How long the recording is, in seconds. |
| `sounds` | Each sound with the second at which it begins, such as `["AH", 0.02]`. The names are those of the ARPAbet, and `SIL` is a pause. |
| `words` | Each word with its beginning and its end, in seconds. |
| `rate` | How many values `loudness` and `pitch` have a second. |
| `loudness` | How loud the voice is, in decibels below or above its loud syllables. |
| `pitch` | How high the voice is, in semitones below or above its middle. |
| `lead` | How long before the recording the performance begins. It is 0.6 seconds when the file does not say it. |
| `effort` | How much further the mouth opens than in an ordinary voice. It is 1 when the file does not say it. |
| `acting` | What the actor does at which word. |
| `moods` | How the parts of the line are meant. The program writes the script from these when `acting` is empty. |
| `laughs` | Where the character laughs in the recording. See "Laughs in a line". |

The sounds, the loudness, the pitch and the laughs are measured in the voice
recording.
Only `acting` is written by hand, or `moods` in its place. Each entry of
`acting` belongs to one word.
Everything in it stays until a later entry changes it.

| Key | What it does |
|---|---|
| `at` | The word, as it is written. `truth#2` is the second "truth" of the line. An empty text is the start of the line, `.` is its end, and `@2.5` is 2.5 seconds after the start. |
| `early` | How long before the word it happens. It is 0.12 seconds when the entry does not say it. |
| `over` | How long the change takes. It is 0.4 seconds when the entry does not say it. |
| `feel` | The feelings and their strengths, such as `{"sad": 0.7, "afraid": 0.2}`. The names are those of the 14 expressions. |
| `hold` | Single controls and their strengths, such as `{"inner_brow_raiser": 0.3}`. A name without `_l` or `_r` moves both sides. |
| `look` | Where the eyes look. It is `you`, `down`, `away`, `aside`, `up`, or two numbers, which are the degrees to the left and up. |
| `head` | How the head is held, in degrees to the left, up, and tilted to the left. |
| `stress` | How much the head and the brows stress this word. 1 is an ordinary stress, and 0 takes away the stress that the voice would give the word. |
| `speak` | How large the mouth moves. 1 is ordinary speech. |
| `lively` | How much the head follows the voice. 1 is ordinary. |
| `sways` | How far the head moves at all, on its own and with the voice. 1 is ordinary, and a character on duty has 0.5. |
| `blink` | `true` blinks at this word. `false` keeps the eyes open near it. |
| `breath` | Takes a breath that ends here, as deep as this number. |
| `parts` | How far the lips stay apart in the pauses, as a share of the distance between the pupils. A character who cries or pants needs 0.1 to 0.25. |
| `shake` | Shakes the head by this many degrees. A number below 0 nods. |

This is an example.

```json
"acting": [
  {"at": "", "feel": {"sad": 0.5}, "look": "down", "breath": 0.8},
  {"at": "father", "feel": {"sad": 0.8}, "look": "you", "stress": 1.4},
  {"at": ".", "look": "away", "head": [4, -3, 2]}
]
```

### Lines without a handwritten script

The two games have more than 26,000 recorded lines. Nobody writes a script for
each of them. `moods` says how the line is meant, and the program makes the
script from it (`face_act::direct`). Each entry has up to three keys.

| Key | What it holds |
|---|---|
| `at` | The number of the word with which this part begins. The first word is 0. |
| `feel` | The feelings and their strengths, as in `acting`. An empty list is a calm face. |
| `way` | In which way the character says it: `recalls`, `hesitates`, `orders`, `threatens`, `confides`, `mocks` or `formal`. An entry does not need one. |

This is an example.

```json
"moods": [
  {"at": 0, "feel": {"sad": 0.4}, "way": "recalls"},
  {"at": 14, "feel": {"angry": 0.5}}
]
```

The program follows these rules. Dice decide between them, and the same line
always throws the same dice.

- The eyes begin with the listener, except for a character who is sad, afraid or
  shy, or who remembers something or hesitates. Such a character looks a little
  to the side at the start, and the eyes come to the listener within one second.
- The eyes may leave the listener where a new thought begins. They do so two
  thirds as often in a phrase that follows without a pause. They stay with the
  listener when the word that counts comes in the first half second of the
  phrase. They come back with the word
  that the voice stresses, or with the next phrase when the character remembers
  something or speaks about their own feelings. A sad or shy character looks
  down, and one who remembers something looks up and to the side. A character
  who gives an order or a threat does not look away.
- The brows go up for a question that wants a yes or a no. They come down a
  little for a question that begins with a word such as "who" or "why".
- A smirk and scorn lift one side of the mouth. That looks like a caricature when
  it happens all the time. So only about a third of the lines that call for it
  have it, and of the lines that mock someone 60%. It comes once, in a pause or
  after the last word, and it is gone after about a second. In the rest of the
  time a smirk is a small smile with both corners, and scorn is a cold look. In a
  trial of 722 lines, 9% have a one-sided mouth, for half a second.
- A character who mocks narrows the eyes.
- The way `formal` is for a character who stays serious, as most guards and
  officers do on duty. It belongs to a line and not to a profession. A guard who
  is friendly for some reason has a smile in that line and not this way. A
  character with this way does not smile, even if the notes say `polite`. They
  look away a third as often as others, and the head moves half as much.
- A line that begins neutrally already shows 45% of its first feeling.
- The head shakes on some of the words such as "no" and "never", and it nods on
  some of the words such as "yes". It does this at most once in 4 seconds.
- A line begins with the head turned a little to one side and tilted.
- The head is held lower in sadness and anger, and it tilts in warm lines. It
  takes a new pose in every phrase, and it turns a little with eyes that leave
  the listener.
- A sad, shy or frightened character bows the head and looks down on about half
  of the words that count.
- The eyes of a sad, shy or frightened character go down after the last word. Half
  of the characters who feel scorn look away then. Everyone else keeps looking at
  the listener.
- At an audible sigh a character who feels scorn or anger rolls the eyes, and
  everyone else looks down. This happens once in a line at most.
- A third of the last feeling stays when the next one begins, and also when the
  line ends. A face that drops a feeling at once looks like a switch.
- A smile grows by a quarter after the last word, because the lips are free
  again. The inner brows of a sad or frightened character stay raised then.
- The stress of an order, a threat or a sentence with `!` is stronger, and the
  character does not blink on it.

`cargo run -p face_act -- --script LINE.json SCRIPT.json` writes the script that
the program made, so that somebody can improve it by hand.

The tools in [tools/face_lines](../tools/face_lines/README.md) make the line
files for all recordings of a game. One process handles about 65 recordings a
minute, and 728 finished lines need 2.8 MB. They list the recordings, listen to them,
prepare the questions for the agents, check every performance and pack the
result into a mod.

### What the engine adds

A script stays short because the program does the rest.

- **Lips.** Every sound has a target for the opening, the width and the
  rounding of the mouth, a strength, and a time that it needs to come and go.
  The neighbours of a sound pull at it, so the lips are already round in the S
  of "sue". A louder syllable opens the mouth more. The lips meet on every B, M
  and P, and the lower lip meets the upper teeth on every F and V. The lips
  part again for each vowel and between two such sounds, also when the feeling
  pulls them together. In films of speakers they come apart by about a tenth of
  the distance between the eyes even when the two sounds follow each other
  within 0.15 seconds, as in "you make me".
  A smiling speaker rounds the lips less and keeps the smile.
- **Head.** The head follows the pitch and the loudness of the voice slowly. It
  nods only on the strongest word of each phrase. However high or loud the voice
  gets, the movement has a limit. In a sentence of up to 3 seconds the voice and
  the stresses together nod the head by at most 6 degrees, and the voice tilts it
  to the side by at most 2.5 degrees. From 5.5 seconds on these limits are 16 and
  8 degrees. Actors who say one short sentence hold the head rather still, but
  people who tell something do not. In 8 filmed conversations the head nods over
  8 degrees in 2 seconds and over 18 degrees in 8 seconds. A small, slow movement
  goes on in the pauses, so the head never stands still.
- **Pauses.** After the last sound of a phrase the mouth keeps its shape and
  closes softly. After 0.1 seconds it is about 45% as open as in the widest
  vowels, and after 0.3 seconds the lips are shut. A quarter of 977 filmed
  speakers close their mouth that fast, and half of them do not close it within
  half a second. A mouth on a computer-made face that stays open that long looks
  as if it had stopped, so ours always closes. The mouth gets ready for the next
  sound about a third of a second before the voice. In a pause of more than a
  quarter of a second, the lips come softly together and part again before the
  next word.
- **Opposed muscles.** Speech never uses muscles strongly together that pull the
  lips opposite ways, such as the pucker and the stretcher. The muscle that pulls
  the lower lip down also gives way while the lips are round.
- **Wide open mouth.** The mouth opens freely up to a quarter of the distance
  between the eyes. Above that each further step gets smaller, and the opening
  stays below 0.36 of that distance.
- **Silent faces around the words.** The expression of a feeling takes over
  before the first word and after the last one. Only a third of its open jaw and
  of its pushed-up chin is used there, so a character does not end a line with a
  hanging mouth or a pout. Laughter keeps all of it.
- **Speaking faces.** A feeling looks different on a face that speaks. The
  filmed actors keep their eyes open while they say something sad, and a glad
  speaker's cheeks stay up during the words. An angry speaker frowns harder on
  the stressed words. `spoken` in `act.rs` holds these values. The control that
  raises the inner ends of the brows may go up to 1.3 for grief.
- **Corners of the mouth.** They rise a little with every open sound and more
  with a wide one. A sad, angry or frightened speaker loses most of that rise,
  so a word such as "dead" does not get a smile.
- **Round sounds.** Two muscles push the lips forward in a round sound. One of
  them draws the corners in, and the other one turns the lips out. `PURSES` in
  `lips.rs` says how strongly each of them works in each sound. The numbers are
  higher than the average of the filmed speakers. With the average, blind judges
  said that the lips of our faces stay flat on "who", "do" and "you".
- **W.** The lips come close in every W, however loud the voice is. A small hole
  stays between them. In half of 739 filmed W sounds, the lips were only 0.015
  eye distances apart. With that value, blind judges said that our faces pinch the
  lips shut, so `NEARS_IN_W` in `lips.rs` keeps about 0.05.
- **Round vowels.** The mouth stays open in a round vowel. There the filmed lips
  were 0.1 eye distances apart. Closed lips are never narrow, because that is a
  pout. An R, SH, CH, J or Y is round only when a round vowel is near, so "shoe"
  and "she" begin with different lips. An R at the end of a syllable, as in
  "door", keeps most of the shape of the vowel. The smile of a glad speaker does
  not go away in a round vowel. The filmed glad speakers kept the mouth about 0.1
  eye distances wider there than the same people without a feeling.
- **The vowel of "talk".** The sounds of "talk", "all" and "thought" have the same
  name as the one of "door" (`AO`). Only the R makes the mouth small and round. In
  the films, the lips were 0.18 eye distances apart in "almost" and 0.03 in "for".
  Without an R, the program opens the mouth like in "father" with 45% of the round
  vowel, and the corners come in as far as in the round vowel. An R before the
  vowel, as in "strong" and "across", also keeps it round.
- A smiling speaker moves the corners and the upper lip only a quarter as far with
  the sounds. In the "door" of 48 filmed glad sentences only the width of the mouth
  got smaller, and the corners, the cheeks and the sides of the nose stayed up.
- A smile that shows the teeth after the last word goes on without closing first.
- A grieving speaker widens the lips only half as much in sounds like "ee", and the
  corners of the mouth do not go up. Otherwise the sound looks like a smile.
- **Uneven mouths.** One side of the mouth moves a little further than the other
  one. A smirk or a scornful corner gets weaker as the lips open, because an open
  mouth that is pulled to one side looks like a slanted hole.
- **Wide sounds.** The corners of the mouth move apart for the vowels of "see",
  "say", "sit" and "bed", and half as far for S, Z, F and V.
- **Flat vowels.** An "ee" is wide and only a little open, and the teeth nearly
  touch. The search in `muscles.rs` opens every mouth with the jaw, because the
  jaw needs little effort. The teeth of an "ee" were then 6 mm apart, and the
  word "witty" looked as if it ended in "ah". So `act.rs` takes most of the open
  jaw away after the search (`FLAT_KEEPS`) and lets the muscles at the sides of
  the mouth draw the corners apart (`FLAT_DRAWS`). `FLATS` in `lips.rs` says how
  flat each vowel is. The tongue makes a T, D, N, L, S or K, so the lips keep the
  flat shape through these sounds. A round sound, closed lips or the vowels of
  "father" and "cat" end it. In a full smile and in grief the muscles do less.
- **S and Z.** The teeth are together, and the lips part far enough to show them.
  The mouth is a little wide, except beside a round vowel.
- **"Ah".** In "father" and at the beginning of "my" and "now", the jaw is open
  and the muscle of a smile lets go of the corners. The mouth is then no wider
  than at rest, which makes it easy to tell from an "ee".
- **Eyes.** The eyes move before the head. They leave the listener now and
  then, and come back. A look away lasts at least 0.8 seconds, and the head goes
  half of the way to the side and a third of the way up or down.
- **Brows and cheeks in each phrase.** Each phrase raises or lowers the brows a
  little and makes the smile and the cheeks a little stronger or weaker. A phrase
  with a higher voice raises the brows more often. The change takes 0.6 seconds.
  A character who frowns raises only the outer ends, because raised inner ends
  look as if they beg. In 8 filmed conversations most of the movement of the
  brows was that slow, and
  a face without it looks like a mask. The brows of a speaker who is not angry
  hardly go below their resting place, because that is a glare. A stressed word
  raises the brows as well.
  They go up in about 0.15 seconds and come down in about 0.3 seconds. The voice,
  the phrases and the breath lift the brows freely only up to half of their
  range. Above that, only a third of the movement counts, unless the script asks
  for more.
- **Frowns and raised inner brows.** These two muscles work against each other. A
  face that uses both strongly looks neutral. When a feeling changes from anger to
  grief, the weaker one of the two loses up to 55% of its strength.
- **Grief.** A sad, frightened or hurting speaker keeps the inner ends of the
  brows up on every word. The outer ends do not rise with the stressed words.
- **Blinks.** The eyes blink about 26 times a minute. Most blinks come in a
  pause, at the end of a phrase, or with a large movement of the eyes. The lids
  open fast and arrive slowly. Someone who grieves blinks more slowly and with
  more time between two blinks.
- **Breath.** Before a phrase the lips part, and the head and the brows rise a
  little. The lips also part when a breath, a sigh or a gasp is loud enough to
  hear in a pause. A gasp that is as loud as the voice opens them up to 80%
  further than a sigh.
- **The end of a line.** The last blink often comes just after the last word. The
  lips close softly, also when the feeling holds them open, and the head drifts
  on until the take ends. A character whose script ends with the feeling
  `laughing` keeps an open mouth. A character
  with a strong happy feeling goes on beaming with open lips, as two thirds of
  the filmed glad speakers did. A weaker smile that showed the teeth gets smaller
  as the lips close, because a full smile on shut lips is a long slit. Filmed
  speakers who shut their lips after a glad line keep a mouth 0.04 to 0.08 eye
  distances wider than at rest.
- **Life.** The strength of a feeling goes up and down a little. A character who
  is very sad or very afraid trembles in the lips and the chin.

A line without `acting` works too. The program then moves the mouth and the
head from the sound alone and shows no feeling.

### Laughs in a line

A character who laughs in the recording does not speak the "ha ha" of the text.
The mouth would close and open with every "ha", and that looks like a machine.
The face laughs instead, as "Expressions" describes it, and the laugh follows
the recording. `laughs` in the line file says where.

```json
"laughs": [{"from": 0.4, "to": 1.7, "by": 0.7,
            "beats": [[0.42, 0.8], [0.7, 1.0], [0.95, 0.9], [1.2, 0.6], [1.45, 0.5]]}]
```

| Key | What it holds |
|---|---|
| `from`, `to` | When the laugh begins and ends, in seconds. |
| `by` | How hard the character laughs. A quiet "heh" is 0.2, and a roaring laugh is 1. |
| `beats` | When each "ha" begins, and how strong it is against the strongest one, from 0 to 1. |
| `mouth` | `open`, `parted` or `closed`. It is `open` when the file does not say it. |

- Each beat bends the trunk, lifts the shoulders, jolts the head and shakes the
  cheeks. A silence of more than 0.5 seconds between two beats is a breath, and a
  new bout begins after it.
- The laugh comes into the face 0.26 seconds before the first "ha".
- In the quietest laugh the smile has 50% of its full strength, and the open mouth
  and the movement of the body have 30%. The squint keeps 90%, because wide eyes
  do not laugh.
- The upper lids come down by 5% more than in the expression `laughing`, because a
  short laugh is over before its squint gets tight. The eyes of a bowed head look
  up at the listener, and that raises the lids. So the lids come down by another
  1.5% for each degree, up to 10 degrees.
- The mouth lets go of the laugh within 0.95 seconds at the end of a line. Before
  another word it takes the pause that the voice leaves, from 0.12 to 0.5 seconds.
  The cheeks and the eyes go on smiling for 1.3 seconds.
- The mouth `open` is the one of the expression `laughing`. With `parted` the mouth
  is relaxed and the lips are a few millimetres apart, as in a soft "heh". With
  `closed` the lips stay together and the smile is pressed together a little, as in
  a chuckle through the nose, "hm hm hm". The cheeks, the eyes, the head and the
  trunk laugh in the same way with all three.
- The character does not blink from 0.3 seconds before a laugh until 0.35 seconds
  after it.
- The feelings of `acting` and `moods` go on under the laugh. The brows keep 40%
  of them, so someone who laughs bitterly goes on frowning. A note `laughing` in
  `moods` counts as `happy`, because the recording says where the laugh is.

The take of such a line also holds the turn of the trunk (`trunk`) and the height
of the shoulders (`shoulders`), and the game moves the body with them.

`tools/face_lines/laughs.py` finds the laughs. It reads the text ("Ha ha!",
"Heh.") and the notes of the writer (`*chuckle*`), and a network that knows 527
kinds of sound looks for laughs that nobody wrote down. The words "he... he" are
a stammer in both games and never a laugh. In a test with 502 lines it found a
laugh in 211 of the 214 lines whose text spells one, and none in the 256 lines
without a word or a note about a laugh. Of 32 lines that have only a note, it
found a laugh in 12. Most of the others have no laugh that can be heard.

A written laugh has a place in the text, but its sound can lie elsewhere.

- The nearest sound belongs to a written laugh when it is at most 0.15 seconds
  away from the word.
- A written laugh that gets less than 0.1 seconds has the wrong place. It moves to
  the stretch within 2 seconds that sounds most like a laugh. When there is none
  and its own place is silent, the actor did not say it, and the line has no laugh
  there.
- Someone who laughs once in a line often laughs again. So the tool is less strict
  with a second laugh, when it has at least two "ha".
- The writer can note another noise beside a laugh, such as a cough. The laugh then
  begins at most 0.1 seconds before its word and ends at most 0.45 seconds after
  it, so nobody laughs with the sound of a cough.

The tool also decides how far the mouth is open. A voice that comes through the
nose is dark and has no hiss. So the tool compares the part of the voice between
1300 and 3500 Hz and the hiss between 3500 and 7000 Hz with the part between 100
and 700 Hz, and takes the mean of the two.

- The mouth is `closed` when this mean is below -22 dB and the laugh is also darker
  than the vowels of the same speaker. The second condition keeps the lips of a
  masked speaker apart. A single puff of air shorter than 0.25 seconds is never
  `closed`.
- It is `parted` between -22 and -18 dB.
- It is `open` above -18 dB.

The limits come from 15 laughs that were judged by ear, and the tool agrees with
all of them. Of 238 laughs from both games, 20 are `closed`, 30 are `parted` and
188 are `open`.

A character often gasps after a laugh. The network that names the sounds has no
name for a gasp and counts it as a part of the next word. The mouth would then
stand wide open until the second sound of that word. But there is a short silence
between a gasp and a voice. `speech.py` looks for that silence, and the word begins
after it. It does the same for every other breath before a word. There it also
checks that nothing before the silence is as loud as a voice below 700 Hz, because
"Oh ho" has a silence inside it too.

### Making a take by hand

```
cargo run -p face_act -- LINE.json TAKE.json
```

`face take TAKE.json` shows it in Studio, and `face take off` ends it. The agent
link's `film JOB.json` films it with its sound. Both read files of the agent
link's folder.

### Where the speech table comes from

`crates/face_act/src/speech.json` holds the targets and times of the sounds.
They were fitted to how the lips of filmed people move. The table holds no
film, no picture and no data of a single person. It uses two collections.

- CREMA-D by Cao, Cooper, Keutmann, Gur, Nenkova and Verma, under the Open
  Database License 1.0 (<https://github.com/CheyneyComputerScience/CREMA-D>).
- The audio-visual Lombard GRID corpus by Alghamdi, Maddock, Marxer, Barker and
  Brown, under CC BY 4.0 (<https://spandh.dcs.shef.ac.uk/avlombard/>).

## Blinking and eye movement

A head with a face file blinks, and its eyes dart from point to point. Both
depend only on the head's name, its place in the scene and the time. A picture
taken twice at the same time is the same. The simulation knows nothing of it.

- **Blinking.** The eyes blink about 14 times a minute. Some pauses are longer
  than 7 seconds, and about one blink in eight comes twice. The lids close in
  0.075 seconds, stay shut for 0.025 seconds and open in 0.17 seconds. This
  needs `blink` in the face file.
- **Clips come first.** The engine measures how far the clip has closed the
  lids, and its own blink only closes what is left. It does not blink by
  itself for 1.2 seconds after a clip's blink.
- **Small eye movements.** The eyes usually turn up to 3 degrees to the side
  and 1.5 degrees up or down. Now and then they turn up to 8 degrees. These
  movements fade out when a clip turns an eye between 2 and 8 degrees from its
  rest, so a cutscene that aims the eyes has them for itself. They also fade
  out while a clip keeps the lids between 10% and 30% closed. The games' `dead`
  clip keeps them 36% closed, so the eyes of a dead character stay still.
- **Lids follow the eyes.** If `follow` has numbers for `eyela` or `eyera`, the
  lids follow the eyeballs through them. If it has none, the engine sets the
  `eyes_look_up`, `eyes_look_down`, `eyes_look_left` and `eyes_look_right`
  controls from how far the eyeballs are turned. The lids stop following as
  the eye closes, so closed lids meet in the same place wherever the eye looks.
  When the eyes of a head with `meet` look down by less than 10 degrees, the
  lids come down by only 60% of that. From 24 degrees on they follow fully. Lids that always follow
  fully cover so much of the eye that the character looks sleepy.
- **Look controls turn the eyeballs.** A look control at full strength turns
  its eye 15 degrees up, 30 degrees down, 30 degrees toward the nose or 35
  degrees away from it. `control` must therefore not turn the eyeballs again.
  Every head with a face file has the eight look controls, also when the file
  does not name them.

`[face]` in `models/<head>.toml` scales these movements. Each key takes a
number from 0 to 4, or `true` or `false`. The number 1 is the usual amount.

```toml
[face]
blink = 1.0       # how often the eyes blink
saccades = 1.0    # how far the eyes dart
lid_follow = 1.0  # how far the lids follow the eyes
```

## Setting controls from code

`FaceRig` is a component on the root of the head's model.

```rust
rig.set_control("cheek_puff_l", 0.8, Fade::held(2.0));
rig.show(Emotion::Smile, 1.0, Emotion::Smile.fade());
rig.relax(0.35);
```

A `Fade` has the seconds to rise, to hold and to fall. A control always moves
on from the strength it has, so the face does not jump. While the character
speaks, an expression opens the mouth half as much and presses the lips a
quarter as much.

There are 14 expressions. Seven of them are smiles.

| Expression | What the face does |
|---|---|
| `smile` | Smiles warmly with closed lips. |
| `polite` | Smiles out of politeness, a little and with the mouth alone. The eyes do not take part. A guard or an officer who is polite without a smile has a calm face and the way `formal` (see "Lines without a handwritten script"). |
| `shy` | Presses the lips together to hold a smile back, and looks down. |
| `smirk` | Smiles with one side of the mouth. |
| `happy` | Smiles openly and shows the upper teeth. |
| `grin` | Smiles as widely as it can, with narrow eyes. |
| `laughing` | Laughs with an open mouth and narrow eyes, and the shoulders shake. |
| `sad`, `angry`, `afraid`, `surprised`, `disgusted`, `contempt`, `pain` | Shows that feeling. |

`Emotion::fade` gives the time that a living face takes for an expression. An
open smile rises in 0.75 seconds and fades out in 1 second. A surprised face
rises in 0.2 seconds. `relax` ends an expression in that time, and `clear`
ends it in the time that you give.

The parts of a smile do not move at the same time. The corners of the mouth
start, the cheeks and the eyes follow, and the lips part last. The smile ends
in the opposite order.

A face that holds an expression is never quite still. The expression gets up to
6% weaker and stronger again over a few seconds, and the parting of the lips up
to 14%. One side of the face shows it up to 10% weaker than the other. A face
with `saccades = 0` does none of this.

A laugh has its own movement (`face_act::laugh`), and no two bouts are alike. A
bout lasts 1.2 to 2.3 seconds, and a breath of 0.35 to 0.75 seconds follows. The
movement of the head and the trunk shows the laughter. The mouth and the eyes
keep nearly the same shape all the time.

The head swings slowly by up to 9 degrees to each side, 8 degrees up or down and
7.5 degrees in its tilt, and each of the three has its own time. The trunk goes
the same way 0.12 seconds earlier. It turns by 90% of these angles, leans by 60%
and tilts by all of it, and the head goes along with it. This slow sway of the
whole body is the largest movement of a laugh.

In a breath the trunk leans back by 3 degrees and the shoulders rise by 14
millimetres. Both sink slowly through the next bout. At its end the trunk leans
forward by 5 degrees and the shoulders hang 8 millimetres lower. The head takes
back 60% of this lean, so that the face stays with the listener.

The "ha" of a laugh comes from the chest. It bends the trunk forward by up to
1.8 degrees and lifts the shoulders by up to 13 millimetres. The shoulder on the
side that the head tilts to goes up to 25% higher, and the other one up to 25%
less. It also jolts the head by up to 3.2 degrees, and the corners of the mouth,
the cheeks and the nose shake a moment later. Most jolts are weak and a few are
strong. They come 0.18 to 0.43 seconds apart, and about one of eight stays away.
The jaw follows its own dice and moves only a little. A jaw that closes with
every "ha" looks like a machine.

The mouth springs open at the start and stays open until the laugh is over.
Every laugh has one opening of its own. The mouth is up to 25% wider at the top
of the first bout and up to 20% narrower in a breath. The lower lip shows about
3 millimetres of the lower teeth.

The eyes stay in a squint from the start of the laugh to its end. The upper lids
come down a little further at the top of each bout, but not while the head leans
back. The lower lids ease off then too, because eyes that look down at the
listener are narrow already. A laughing face does not blink, and its eyes never
shut. Eyes that open and close again look as if they had stopped laughing. The
brows go up a little as a bout begins. At the end the mouth shuts first, and the
smile fades over 4 seconds.

The game moves the trunk and the shoulders after the body's clip has posed them
(`face_rig::trunk`). A face finds the body under its head by itself. When the
frame is drawn, the nodes get the pose of the clip back.

These rules come from films of 11 laughing people. The opening of the mouth beat
by 7% of its size there. Six of the 11 people showed some lower teeth. The eyes
were typically open by two thirds of their usual height, and by a third in the
hardest laugh. Within 4 seconds the heads nodded by 18 degrees, turned by 28 and
tilted by 22. Ours do 19, 23 and 19. The shoulders of 7 people could be
measured. They swayed 91 millimetres to the side and 42 up and down, and ours do
43 and 25. The shoulders shook by 3 millimetres with a "ha", and so do ours.

A smile, a wrinkled nose and the brows move the eyelids. While an eye closes,
the engine adds the movements of `meet` for these muscles, so the lids meet
along their whole length and do not cross. A head without `meet` closes its
eyes by less while it smiles.

## Trying it in Studio

`kjk-studio character` has these commands. They also work through the agent
link, which gives what they answer in `live.json` under `messages`.

| Command | What it does |
|---|---|
| `face control NAME 0..1 [SECONDS]` | Sets a control. Without seconds it stays. |
| `face emotion NAME [0..1] [SECONDS]` | Shows an expression. It comes and goes as fast as on a living face. |
| `face clear` | Lets go of all controls and of the expression. |
| `face step SECONDS` | Moves the face's time on by this much and then holds it. Use it to film a face picture by picture. |
| `face run` | Lets the face's time go by itself again. |
| `face life on` or `face life off` | Turns blinking and small eye movements on or off. |
| `face blink N`, `face saccades N`, `face lids N` | Scales them, in place of the settings in `models/<head>.toml`. |
| `face list` | Names the controls of this head and the expressions. |
| `face look viewer`, `face look off` or `face look X Y Z` | Turns the eyes to the viewer, nowhere, or to a point. A number at the end says how much of the way the head turns. |
| `face take TAKE.json` or `face take off` | Plays a finished performance from the agent link's folder, or ends it. |
| `face status` | Shows what the face does now. The same is in `live.json` under `character.face`. |

`talk VO_RESREF [SECONDS]` lets the head speak a line. Studio reads the face
file and `models/<head>.toml` again when they change on disk, without loading
the head again. If the changed file does not read, the head keeps the one it
had.

## Packing the head

A mesh in an `.mdl` can use at most 16 bones, so the face has to be split.

```
kjk mdl pack <head>.glb --reference <stock head>.mdl --preserve-skeleton --auto-split-skin --lods --out <mod>/override
```

- The parts have no seam. Normals and tangents come from the whole face, and a
  vertex on a border has the same bits in every part. The parts are named
  after the mesh, for example `hd_face`, `hd_face_p1` and `hd_face_p2`.
- The face bones have to be nodes named `fx_…` in the `.glb`, under `head_g`.
  They are added to the stock skeleton. A head can also be packed without
  `--preserve-skeleton`, when its `.glb` and `.kjkmdl.toml` hold all bones.
  `tools/hero_human` packs its heads this way.
- A head with `fx_…` bones keeps every driver, also `eyela`, `eyera`,
  `eyellid` and `eyerlid`, when the new head replaces their meshes.
- The models for a distance keep the skin round the lips (12 mm from each mouth
  bone) and round the eyes (24 mm from the center of the eyeball) whole.
  `lock_bones = ["fx_12"]` under `[lod]` in the `.kjkmdl.toml` also keeps the
  skin of the bones it names.

`tools/face_rig/make_test_head.py` makes such a head out of a stock one, to try
the engine without a new head.

## When it runs

`face_rig::pose_faces` runs in `PostUpdate`, after `loose_parts::PosesBones`
and before the transforms are propagated. Clips, blending, lip sync, the
eyelid gain and the head's look have all been applied by then. The skin, the
shadows and the ray tracing read the result.

A head that is hidden, outside every camera's view, or smaller than 13 pixels
on the screen keeps its last pose. Speech, controls and expressions go on
meanwhile.

The tests are in `crates/approved_tests`. `face_split` tests the packing and
`face_rig` (`--features rig`) tests the head in the engine. The acted lines are
tested by `face_performance`, `face_direction`, `face_laugh` and `face_lips` in
the test file `suite`.
