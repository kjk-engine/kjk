# The files of the scene direction

This file explains every file that the production writes. CRAFT.md says what a good scene is, and BRIEFS.md says who writes which file.

1. Where everything lies
2. The facts file
3. The listening report
4. The treatment
5. The three parts of a scene
6. The scene file
7. The catalogue of movements
8. How the engine plays it

## 1. Where everything lies

The tools and the empty formats are in the repository, in `tools/scene_direction`. Everything that comes from the games is in `~/kjk-scenes`, outside the repository.

| Path in `~/kjk-scenes` | What it holds | Who writes it |
|---|---|---|
| `state.db` | The state of every job, in SQLite | A program |
| `lead_notes.md` | What the lead has to remember, at most 150 lines | The lead |
| `facts/<game>/<module>/<conversation>/<scene>.json` | Everything that is certain about a scene | A program |
| `notes/<character>.jsonl` | All notes of the writers about one character | A program |
| `facts/<game>/<module>/place.json` | The objects, doors, people, spots and distances of one area | A program |
| `sheets/characters`, `sheets/pairs`, `sheets/places`, `sheets/story` | The sheets | Agents |
| `sheets/limits.json` | What the body of a character cannot do, and from which point of the story (chapter 2) | The agents that write the sheets |
| `clips/<voice>.wav` | A recording as an ordinary sound file | A program |
| `catalogue.json` | All movements | A program, from the patches of agents |
| `jobs/<job>/` | Everything that belongs to one job (see below) | The team of the job |
| `direction/<game>/<module>/<conversation>/<scene>.json` | The finished scenes | A program |
| `pages/` | The pages for the owner | A program |

A job can hold several scenes, so everything that belongs to one scene has a folder of its own in it.

| Path in `jobs/<job>` | What it holds | Who writes it |
|---|---|---|
| `listen.mp4`, `listen.json` | The film with all recordings, and the number, the beginning and the end of each one in it. `listen.json` holds no text. | A program |
| `before.md` | The idea, the picture, the turn and the motifs of the last three finished scenes of each main character in this job | A program |
| `heard.json` | The listening report | The listener |
| `words.json` | The numbered words of each recording, without the notes, for the listener | A program |
| `briefs/` | The finished brief of each agent of this job | A program |
| `<scene>/facts.json` | The facts of this scene with all notes | A program |
| `<scene>/pitch_A.md` and so on | One pitch for each director, with the letter of the task | The directors |
| `<scene>/treatment.md` | The treatment that counts | The scene leader |
| `<scene>/body.json`, `face.json`, `camera.json` | The three parts | The specialists |
| `<scene>/scene.json`, `printed.txt`, `silent.txt` | The joined scene and its two printed forms | Programs |
| `<scene>/faults_voice.md`, `faults_acting.md`, `viewer.json` | The faults, and the answers of the silent viewer | The critics and the viewer |
| `<scene>/refused.md` | Each fault that was not repaired, with the reason | The scene leader |
| `log.md` | The time of the beginning and the end of each step, and what went wrong | The scene leader |

`<module>` is the full name of the area, such as `tar_m02aa`, and `global` for conversations that belong to no area. Do not shorten it at the underscore. Many areas of KOTOR begin with the same letters and have different conversations with the same name.

## 2. The facts file

A program writes it from the game data, and no agent changes it. `scene.example.facts.json` shows the form.

**The games are read with their mods.** The baseline is KOTOR with K1CP and KOTOR II with TSLRCM. The program has to choose each file as the engine does. `docs/VFS.md` gives the complete rules, and these are the ones that matter for conversations.

1. A conversation in the `override` folder replaces every conversation with the same name.
2. When a module has a `.mod` file, that file is the whole module. Its `.rim` files and its `_dlg.erf` file do not count.
3. TSLRCM lies in a folder of the Steam Workshop. Its files count more than those of the game. It has its own `dialog.tlk`, modules, override folder and recordings.

It holds these things for each scene.

- **The scene.** The game, the area, the conversation, the kind of staging, and a digest of the content. The digest changes when the facts change, so a program can find scenes that are out of date.
- **The cast.** Who takes part, how the engine finds this person, the body type, the limits of the body, and whether the person is always present. A companion who can be absent is `optional_companion`.
- **The spots.** Named places in the area with what one can do there, such as sit, lean, work or put something down. Also the distances between them, how much free floor there is, and how long the way around a table or a wall is. Write for each spot where the others lie, as hours of a clock with 12 straight ahead, for a person who does there what the spot is for. In a trial, a critic had to work out from three distances that a door was not behind a person but beside him.
- **The conditions.** Everything else that can differ for a player and that the conversation asks for.
- **The lines.** For each line its number, the recording, the kind of voice, the speaker, the listener, the length, the text, every word with its beginning and end, the loudness and pitch, the notes with their numbers and kinds, the replies of the player, the scripts that run, the original gestures and cameras, and every line and reply that can lead here.

Keep these things in mind while you write the program.

- **Lines without a recording are lines too.** 9,303 of them are in the conversations with voice. 6,153 have words that the player reads, and 1,448 have only a note of the writers. The facts give them `voice` null, and the length for which the engine shows them. The other 1,702 are empty. Mark an empty line as `not_acted`, unless something happens in it. Short 1.0 s unvoiced placeholder nodes should receive at most a single physical action or a `pacing.hold_after_s` hold—never cram multiple walks, turns or posture changes into 0.15 s slices.
- **Alien and non-English recordings get `voice_kind: "alien"`.** When a recording comes from TSL's alien-race table, a generic alien soundbank (`n_genhutt_`, `n_genith_`, `n_grodian_`, `n_gsel2_`, `n_gmtwilek_`, `n_grakata_`, etc.), or a non-humanoid/alien-race speaker (`alien_nonhuman` / `wookiee`) whose `lines.py` alignment `fits` score is below `-1.5` (indicating non-English speech that does not match the English subtitle), `facts.py` sets `voice_kind: "alien"` and leaves `words` empty. English-speaking humanoid and vocoder-droid speakers whose short/filtered lines score `fits < -1.5` stay `voice_kind: "spoken"` (falling back to estimated word timings if `words` is empty). Directors anchor cues on alien lines with `{"frac": ...}` (spread naturally across the clip) or `{"heard": ...}` rather than forced-aligned English word numbers.
- **A recording can belong to several lines.** Each line gets its own direction. The listener hears the recording only once for each job.
- **Some conversations exist in several versions.** 171 later versions of a conversation have the same name in another area. 1,143 of their lines have the same recording and the same words as in the first version, and 57 versions have no new line at all. Mark each of these lines with `same_as` and the place of the first one. A program copies the finished direction, and the team directs only the lines that are new. When the areas have other spots, one agent moves the copied lines to them.
- **A line can have several notes.** Give each one a number, such as `n1`. When one note is of two kinds, give it the first of these that fits: staging, comparison, acting, situation, clarification, pronunciation.
- **Notes also stand in square brackets** that begin with GP or "Gameplay Programmer". Take them too.
- **Scripts move people.** Read each script that a line runs, and write what it does, such as whom it moves, turns, hides or arms. The bare name of a script helps nobody. A note often asks for a step that a script already makes, and nobody should make it twice. When a script moves somebody, write where that person is afterwards into `script_state` of the line, such as `{"kreia": {"spot": "doorway"}}`. The checking program needs it to know where everyone stands.
- **The limits of a body** come from `sheets/limits.json`, because the game files do not hold them. An entry looks like this: `{"who": "kreia", "limit": "blind", "from": "the beginning"}`. Fill in the facts again when the sheets are finished.
- **`can_wait` is true** only for a line that offers the player a real choice. A line with one empty reply goes on by itself.
- **`may_reset` is true** for the line of a conversation to which the player returns after each question, and for a second opening. Everyone may go back to their places there.
- **Letters with an accent** belong to the word. "Naïve" is one word. `tools/face_lines/speech.py` cuts it into two, so give that program the text without accents and keep the real words by their number.

Portable scenes have no fixed place, such as a talk with a companion that can happen anywhere. Their spots are only `talk_place`, `near`, `far` and `aside`, and their props are only what people carry. Talks on the ship have the spots of the ship.

**The kind of staging** says how much of a scene is ours.

| `staging_mode` | What it means | What the team directs |
|---|---|---|
| `anchored` | The people stand at a place in an area | Everything |
| `portable` | A talk that can happen anywhere | Everything, with the four spots above |
| `animated_cut`, `staged` | The original game moves the bodies and the camera | Only faces and eyes. The camera is `keep` or `original`. |
| `computer` | A screen or an intercom, and mostly nobody is seen | Only the face and the eyes of somebody who is visible |

A conversation can have several openings. When two of them share no line, they are different scenes at different moments of the story, and each one gets its own file and its own treatment.

A long conversation is cut into scenes of at most 30 voiced lines. Cut where a topic ends and not in the middle of an exchange. Every part names the scenes from which it continues, and it begins as they end.

## 3. The listening report

The listener writes one JSON file for the job, with one entry for each recording.

```json
{
  "voice": "dock_tara_01",
  "first_hearing": "Busy, a little mocking. The voice is directed away from the listener.",
  "first_feel": {"polite": 0.2},
  "actual_words": "same as the text",
  "changes": [{"word": 4, "what": "lower and slower, as if the work needed strength"}],
  "stress": [7],
  "sounds": [{"id": "h1", "second": 1.5, "kind": "exhale", "strength": 0.3}],
  "unspoken_words": [],
  "feels": [{"at": 0, "feel": {"polite": 0.2}, "sure": 0.8}],
  "hides": "That she has expected the visitor.",
  "note_fits": "yes",
  "heard": true
}
```

`first_hearing` and `first_feel` are written before the listener has seen the text or the note. `sounds` and `unspoken_words` go into the scene as they are. The specialists use the same `id`, so that a movement can land on a sigh. `note_fits` is `yes`, `partly`, `no` or `no note`. `second` counts from the start of the recording and not from the start of the film. `heard` is false when the listener could not hear it, and then the other keys stay empty.

## 4. The pitch and the treatment

### The pitch

Each director writes a pitch, which is one page of plain text. It has the first five parts of a treatment, which are the idea, the picture, the turn, the floor and the beats. Then come these two.

- **Three moments.** The three lines that make this version different from every other one. Say what a viewer sees in each of them, at which word.
- **What it costs.** What this version gives up, and which note of the writers is hardest to follow in it.

### The treatment

The scene leader chooses a pitch and turns it into a treatment for every line. A colleague could play the scene from it. It has this form.

```markdown
# dock_tara_01

**Idea.** Tara repairs a winch so that she does not have to hear the news.
**Picture.** A spanner lies on the winch, exactly straight, and nobody holds it.
**Turn.** E2, when she lays the tool down.
**Floor.** Tara at the winch, bent over. The player at the gangway, 3 metres away, and at the crate from E1 on.
**Beats.**
- E0, Tara leads. Tara keeps the visitor at a distance. The player looks for a way to begin.
- E1, nobody leads. Tara hides what she has seen.
- E2, Tara leads. Tara forces the truth out. The player holds her look.

## E0, small
She does not look up. She breathes out with the pull on word 3.
*n1:* She stays with her work and speaks toward the bolt.

## E1, small
The board changes behind the visitor. Her eyes go there first. Then her hand stops, and her face follows last.
*n1, voice disagrees:* She understands before anyone speaks, but the voice stays light.

## Questions
- Does the script of E1 turn her to the board?
```

Every line gets an entry with one to three sentences, and a still line needs only one or two. Write what makes this scene special. The specialists know their work, so leave the small things to them. **Write the treatment once.** Do not count words and do not shorten it afterwards. In a trial, a director finished a good text in less than 4 minutes and then spent another 3 minutes on a limit of words. It says who does what at which word, where the eyes go, and what the listener does. It answers each note by its number, or it names the rule of the sheet. Name a camera only when the picture matters. In a line without words, say when something happens as a share of the line, such as "at 40%". `voice disagrees` belongs beside a note when the recording does not sound like it. Do not use words that the listeners report as unspoken.

## 5. The three parts of a scene

The treatment of the scene leader is the plan. Three specialists turn it into data, and each one writes only their own keys. `join.py` takes everything that a program can know from the facts, and fills in the usual values. **So leave out every key that has nothing to say.**

| Part | Keys |
|---|---|
| `body.json` | `idea`, `image`, `turn`, `beats`, `wants`, `hides` and `begins` of the cast, `props`, `new_moves`, and for each line `weight`, `meaning`, `rule`, `writer_notes`, `actions`, `world`, `resets`, `pacing`, `mode`, `base` and `fidget` of `waits`, `original_overrides.anim_list` and `original_overrides.why` |
| `face.json` | For each line `face`, `eyes`, `stress`, `heard`, `unspoken_words`, `looks` and `feel` of `waits` |
| `camera.json` | For each line `camera`, `original_overrides.camera` and `original_overrides.why` |

Each part is a JSON object with the key `lines`, which holds an object for each `node`. `body.json` holds the keys of the whole scene beside `lines`. All three may add `sure`, `questions` and `variants` to a line. A variant in a part overrides only the keys of that part, and in `waits` it names only the people and the keys that are different. The program takes the lowest `sure`, joins the questions and the reasons, and puts variants with the same condition together.

This command makes the scene. It refuses a key that does not belong to the part.

`python join.py facts.json body.json face.json camera.json scene.json --catalogue catalogue.json`

Then `check_scene.py` checks the result. Run it when all three parts exist, because a scene without its face and its camera cannot pass.

## 6. The scene file

`scene.schema.json` is the exact definition. `scene.example.json` is a complete scene that passes the check. Read both before you write a part. `python show_scene.py scene.json facts.json catalogue.json` prints a scene so that people can read it.

### Moments

A moment is one of these.

| Form | Meaning |
|---|---|
| `7` | The beginning of word 7. The first word is 0. As the end of a movement, it is the end of the word. |
| `"start"`, `"end"` | The beginning and the end of the line |
| `{"heard": "h1"}` | A sound from `heard`, such as a sigh |
| `{"frac": 0.4}` | A share of the length. It is only for lines without usable English word timings, such as `silent`, `droid`, and `alien` lines (non-English recordings or `fits < -1.5`). Distribute `frac` anchors naturally across the clip rather than piling onto one repeated timestamp, or anchor to real vocal pauses with `{"heard": ...}`. |

### Keys of a line

| Key | Rule |
|---|---|
| `weight` | `still`, `small` or `large` |
| `writer_notes` | One entry for each note of the facts, with `status` `used` or `omitted`. `how` says in your own words how the audience sees it. `voice_disagrees` is true when the recording does not sound like the note. |
| `rule` | The rule of the character sheet, such as `KREIA-R1`. A line without a note needs it when it is `small` or `large`. Do not invent a rule for a still line. |
| `mode` | How the voice reaches the listener. CRAFT.md explains the modes. |
| `pacing` | `entry` is `takes_a_beat` when the speaker hesitates, and `cuts_in` when they interrupt. `hold_after_s` holds the picture after the last word, for at most 6 seconds. On 1.0 s unvoiced placeholder nodes, use a single action or extend the beat with `hold_after_s` rather than cramming multi-step choreography into fractions of a second. |
| `face` | Who feels what, from which moment. `feel` holds at most two of these with a strength from 0.1 to 1: smile, polite, shy, smirk, happy, grin, laughing, sad, angry, afraid, surprised, disgusted, contempt, pain. `{}` is a calm face. `polite` is a smile out of politeness, with the mouth alone. `smirk` and `contempt` lift one side of the mouth, and the engine shows that at most once in a line and only for a moment. Do not use these two in `waits`, because the player can wait for minutes. |
| `way` | Only for the speaker, and only where it fits: recalls, hesitates, orders, threatens, confides, mocks or formal. `formal` is for somebody who stays serious, as most people on duty do. They look away less, and the head moves less. It cannot stand together with any kind of smile. A guard who is friendly in a line has the smile there and not `formal`. Each entry has its own `way`, so write `formal` again when the feeling changes and the person stays serious. |
| `nuance` | Everything that the fixed names cannot say. The face has no name for tired, curious, proud or numb. Use a calm face or a weak feeling, and describe the rest here. |
| `stress` | At most three words that the actor really stresses |
| `heard` | Sounds that are not words, with the second at which they begin |
| `eyes` | Who looks at what. `glance` needs `return_to`. `avert` means that somebody looks away so as not to be read. `head_follow` says how much the head turns with the eyes, from 0 to 1. |
| `actions` | Movements from the catalogue or from `new_moves` |
| `world` | Things that change by themselves, such as doors, lights and holograms |
| `camera` | `keep` leaves the shot as it is, `original` uses the camera of the original game, and `cut` begins a new shot. `over` may be added on any `cut` shot to frame over a dark foreground shoulder, doorway edge or prop, and `detail` may cut briefly to a diegetic prop or background worker while audio continues. |
| `waits` | What everyone does while the player reads the replies. It is `null` when `can_wait` is false. Match `base` to each actor's active posture, lean, seat or held prop instead of snapping back to `stand_idle` or `stand_straight`. |
| `resets` | Where people stand again after a reset. The camera has to cut on that line. |
| `variants` | What changes under a condition. An action needs an `id` so that a variant can take it out. |
| `sure` | From 0 to 1. Be honest, because the lowest ones are directed again. |

### Movements in a line

- `lands_on` is for a gesture. It names the moment when the gesture arrives, and the program starts it earlier by itself. `from` and `to` are for something that goes on for a while, such as a walk.
- `size` runs from 0.1, hardly visible, to 1, as large as the body can. Most movements lie between 0.2 and 0.5.
- `quality` holds up to three of these words: heavy, light, sudden, sustained, tense, loose, direct, wandering, hesitant, sure, tired, jerky. The same nod is another nod when it is sudden and tense.
- `blend` is `layer` when the rest of the body goes on, `replace` when the movement takes over, and `pause_active` when it interrupts a task.
- `state` says what is different afterwards, such as another spot, another posture, or an object in the hand. The program works out where everybody is at the end of each line, so nobody writes that down. **Without `state`, nothing has changed.** Someone who walks away without it stands in the old place in the next line. A hand on a table is also gone at the end of the line. When it should stay there, use an `activity` that can go on.
- `optional` is true for everything that the player's character does. The scene must also work without it.
- `why` is the reason of the character. "To make the scene more alive" is not a reason.

### What the check finds

`check_scene.py` follows every way through the conversation, also in circles. It refuses unknown names, words that do not exist, missing lines, unanswered notes, hands that do two things, walks that take longer than the line, objects that appear from nowhere, touches from too far away, and repeated text of the game. It also refuses movements and cuts in scenes where the original game moves the people.

Non-blocking warnings flag craft smells without failing the check: more than three things changing on one word, more than one line in five marked `large`, a `still` line with too many changes, one movement repeated in more than one line in five, a voice note whose speaker's face is never shown, an arm gesture mid-walk or two actors moving on the same word, `cuts` outnumbering `stays` in scenes of 8 or more lines, an actor with 4 or more `face` updates in one line, more than 25% of body actions firing on `start` or word `0` (in scenes with 8+ actions), more than 60% of `waits` using `stand_idle` or `stand_straight` when props or furniture spots exist (in scenes with 4+ wait entries), and `straightens_spine` assigned to a droid, Hutt, non-humanoid or anatomy-limited actor.

It cannot see whether a scene is good.

## 7. The catalogue of movements

`catalogue.start.json` holds the 51 movements with which everyone begins. Each entry says what the body does, which parts of the body it uses, how long it takes, what it needs, for which bodies it fits, and which settings it has.

- **New movements** stand in `new_moves` of the scene. After every 40 finished jobs, an agent compares them with the catalogue and writes a patch. `merge_moves.py` carries it out. It adds the entries, changes the names in the scenes, takes the movements out of `new_moves`, and checks each changed scene again. Agents never write into the catalogue themselves. A patch looks like this.

```json
{
  "add": ["wipes_the_blade"],
  "join": [{"old": "strokes_the_sword", "into": "wipes_the_blade"}],
  "improve": [{"name": "leans_on_rail", "does": "A better description."}]
}
```

- **Two scenes can invent the same name** for different movements while they are made at the same time. The program then gives the second one a number, and the agent decides whether they are the same.
- **An old name stays valid.** `aliases` leads from it to the new one.
- **`timing`** gives the seconds until the movement arrives, the length of its strongest moment, how long it can hold, and how long it takes to settle.
- **`interruptible`** is `commit_state` for everything that changes the situation. The engine carries out the change at once when the player skips the line. Everything else is `blend_out`.
- **`requires.free_hands`** is `active` when the hand that moves has to be empty.
- **`stand_in`** is the nearest animation that the games have. The schema lists the names.

At the end, the catalogue is the shopping list for animators and motion capture. It is sorted by how many lines need each movement.

## 8. How the engine plays it

A program can play every key, except the ones that the schema marks as "For people". This list says what the engine cannot do on 25 December 2026. It does not stop the production, because the files do not depend on it.

| What the scene file asks for | What the engine does today |
|---|---|
| A direction for each line | It loads a face by the name of the recording. Several lines that share a recording also share the face. |
| Faces and eyes of the listeners | Only the speaker acts. `FaceRig::show` and `look_at` could show the others. |
| A face while the player chooses a reply | The face becomes calm when the recording ends. |
| Where people look and stand | The engine turns both people to each other at each line. A directed scene has to switch that off. |
| Walks, postures, objects and touch | None of it exists in conversations. A walk needs the paths of the area, and an object needs a place in the hand. |
| Gestures over a task | A speaker plays one animation for the whole body. |
| Shots by name | It has the original camera angles and the cameras placed by hand. |
| `pacing` | The next line begins when the recording ends. |
| `variants` | The conditions exist in the game state, but nothing asks them for a scene. |

The first step that can be seen is the face. Write `export_faces.py`, which turns `face` of the speaker into the `moods` of the line files (docs/FACE.md, "Lines without a handwritten script"). `moods` knows only word numbers, so a feeling at a sound begins at the next word. It has no place for `stress`, because the program finds the stress in the voice. Then the owner can see the pilot in the game with its new faces before any body moves.

The order for the engine is this. First come faces and eyes for everyone, then cameras, then gestures that use stand-ins, then walks and postures, and last objects and touch.
