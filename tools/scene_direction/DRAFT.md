# The draft of a scene

You write one file for each scene, `<scene>/draft.json`. A program makes the finished scene from it. It takes the recording, the words, the length, the sounds, the stressed words, the kinds of the notes and everything else that is already known from the facts and the listening report. **Leave out every key that has nothing to say.** A line that nobody has to direct may be missing.

## The whole scene

Write these keys first, because they are your plan.

| Key | What it holds |
|---|---|
| `idea` | What the scene is about, in one or two sentences, at most 400 characters |
| `image` | The one picture that people remember, at most 300 characters |
| `floor` | Where everybody is at the start and at the end, what they lean on, sit on or work at, and in which line that changes |
| `turn` | The line on which the scene turns, such as `"E12"` |
| `beats` | A list of `{"from": "E0", "leads": "tara", "does": {"tara": "keeps the visitor at a distance"}}`. `leads` is null when nobody has the power. Each `does` has at most 120 characters. |
| `cast` | For each person `wants`, `hides`, `begins` and `rest` |
| `props` | Each object that somebody holds, uses or looks at |
| `new_moves` | Movements that the catalogue does not have |
| `lines` | An object with the number of each line as the key |

- `begins` is `{"spot": "winch", "posture": "bent_over", "faces": "winch", "holds": {"right": "spanner"}, "activity": "tightens_bolt"}`. The postures are stand, lean, crouch, kneel, sit_chair, sit_floor, prone, bent_over and float. `posture` stand, empty hands and no activity are the usual values. `activity` is a movement that goes on, and a person who leans, sits or works needs one.
- `rest` is the movement that goes on while the player reads the replies. It counts for every such line. It has to fit the posture of this person in these lines. Use `waits` in a line where something else is true.
- A prop is `{"kind": "tool", "label": "A heavy spanner.", "source": "scene_prop", "starts_at": {"held_by": "tara", "hand": "right"}}`. `starts_at` can also be `{"spot": "winch"}` or `{"stowed_on": "tara"}`. The kinds are tool, cloth, container, datapad, weapon, headgear, medical, garment, food, token, console, furniture, door, fixture, misc, hologram, screen, light and vehicle. `source` is scene_prop, area_object (with `area_tag`), equipped_weapon or equipped_headgear. A weapon that a script gives to somebody is a prop too.

## Short forms

| What | How you write it |
|---|---|
| A person, a prop, a spot or a direction | `"player.face"`, `"tara.right_hand"`, `"spanner"`, `"winch"`, `"aside"`. The directions are down, away, aside, up and ahead. The parts of a body are body, face, eyes, hands, left_hand, right_hand, chest, feet and weapon. |
| A moment | `7` is the beginning of word 7, and the first word is 0. `"start"` and `"end"` are the ends of the line. `"h1"` is a sound of the listening report. `"40%"` is a share of the length, only for lines without numbered words. |
| Who does it | Leave out `who` when it is the speaker of the line |
| Something of the player | The program adds `optional` by itself |

## A line

| Key | What it holds |
|---|---|
| `weight` | `small` or `large`. `still` is the usual value. |
| `meaning` | What the line means, in your own words, in at most 250 characters. Write it for `small` and `large` lines. |
| `rule` | The rule of the character sheet, such as `KREIA-R1`. A `small` or `large` line without a note needs it. |
| `writer_notes` | `{"n1": "How the audience sees it."}`. Every note needs an answer. When you leave one out, write `{"n1": {"status": "omitted", "how": "…", "omit_reason": "wrong_line"}}`. The reasons are wrong_line, unused_alternative, game_plays_differently, breaks_a_rule and nothing_to_act. Add `"voice_disagrees": true` when the recording does not sound like the note. |
| `face` | A list of `{"at": 3, "feel": {"angry": 0.25}, "way": "orders", "nuance": "The jaw is firm."}`. `feel` has at most two of smile, polite, shy, smirk, happy, grin, laughing, sad, angry, afraid, surprised, disgusted, contempt and pain, each from 0.1 to 1. `{}` is a calm face. A face stays until the next entry, also into the next line. So begin each spoken line with an entry at `"start"` for the speaker. `way` is only for the speaker: recalls, hesitates, orders, threatens, confides, mocks or formal. `formal` cannot stand with a smile. |
| `eyes` | A list of `{"at": 4, "to": "spanner", "style": "avert", "head_follow": 0.3}`. `style` is hold, glance or avert. A glance needs `return_to`. `head_follow` says how much the head turns with the eyes, from 0 to 1. |
| `actions` | A list of movements, see below |
| `world` | A list of `{"at": 2, "prop": "door", "does": "opens"}`. It can do turns_on, turns_off, flickers, changes_picture, turns, stops, opens, closes, floats, falls, shakes and moves_to. |
| `camera` | A list of `{"at": "start", "shot": "medium", "on": "tara", "over": "winch", "why": "…"}`. Without it, the picture stays. Except in wide and full shots, only the people in `on`, `second` and `over` can be seen, so do not direct a look or a movement of anybody else. The shots are wide, full, medium, close, detail, over_shoulder and two. `second` is the other person or thing in the picture. You may add `height` (low, eye, high), `lens` (wide, normal, long), `focus` (deep, subject, shifts_to_second), `move` (static, push_in, pull_out, pan, track) and `side` (keep_line, left, right, front, profile, behind). `{"mode": "original"}` uses the camera of the original game. |
| `pacing` | `{"entry": "takes_a_beat", "hold_after_s": 1.0}`. `entry` can also be `cuts_in`. |
| `mode` | telepathy, inner_thought, comlink, hologram, memory or vision |
| `waits` | Only for a line marked WAIT, and only for what differs from `rest`: `{"tara": {"base": "stand_tense", "looks": ["player.eyes"], "feel": {"afraid": 0.3}}}`. Never a smirk or contempt. |
| `resets` | Only for a line marked RESET: `{"tara": {…like begins…}}`. The camera has to cut at the start of this line. |
| `variants` | A list of `{"when": {"came_from": "E2->R3"}, "why": "…", "override": {"drop_action_ids": ["touch"], "add_actions": [], "face": [], "eyes": [], "camera": [], "waits": {}}}`. The conditions are came_from with a way, actor_absent, actor_present, wearing_helmet, wearing_heavy_armor and holding_weapon with a person such as `{"wearing_heavy_armor": "player"}`, player_gender (female, male), player_alignment (light, neutral, dark), `{"actor_at_spot": {"actor": "player", "spot": "winch"}}`, fact_condition, all and any with a list, and not. |
| `stress`, `heard`, `unspoken_words` | Leave them out, because the program takes them from the listening report |
| `sure` | From 0 to 1. Write it for each line that you are not sure of, because the lowest ones are directed again. |
| `questions` | A list of texts, for what the facts do not say |

## A movement

`{"move": "puts_down", "lands_on": 1, "side": "right", "size": 0.3, "quality": ["tense"], "target": "winch", "state": {"put_down": {"hand": "right", "at_spot": "winch"}}, "why": "She wants to have both hands empty."}`

- `lands_on` is for a gesture, and the program starts it earlier by itself. `hold_s` or `hold_until` keeps it. A walk or a change of posture has `from` and `to` instead.
- `why` is the reason of the character and is always needed.
- `side` is left, right or both. A movement whose layers name `active_arm` needs it.
- `size` runs from 0.1 to 1, and most lie between 0.2 and 0.5. `quality` has up to three of heavy, light, sudden, sustained, tense, loose, direct, wandering, hesitant, sure, tired and jerky. `pace` is slow, normal or fast.
- `blend` is `layer` by itself. `replace` takes over the whole body, and `pause_active` interrupts a task.
- `state` says what is different afterwards: `spot`, `posture`, `faces`, `activity`, `pick_up`, `put_down`, `stow` or `give`. **Without it, nothing has changed.** Only movements marked COMMIT in the catalogue can have it. Somebody who sits down, leans or stands up needs the new `posture` and the new `activity`.
- Give a movement an `id` only when a variant takes it out.
- A new movement stands in `new_moves` in this short form: `{"name": "tightens_bolt", "does": "Leans over the work and turns a tool in short pulls.", "layers": ["torso", "active_arm"], "goes_on": true, "posture": ["bent_over"], "holds": ["tool"], "spot": ["work_surface"]}`. `name`, `does` and `layers` are always needed. The layers are legs, hips, torso, left_arm, right_arm, active_arm, head, eyes and face. Write the other keys only when they say something:
  - `goes_on` is true for something that continues, and `commit` is true for something that changes the situation with `state`.
  - `seconds` is how long a single movement takes. 1 is the usual value.
  - `empty_hands` is active, left, right or both. `holds` has kinds of props. `spot` has things that one can do at a spot, such as lean_wall. `posture` has the postures in which it works.
  - `partner_within_m` is for a touch, with `touches` for the part of the body: head, chin, shoulder, elbow, forearm, hand, collar, chest or back. The action then needs `"with": "player"`.

## What the program checks

It follows every way through the conversation, also in circles, and refuses what cannot be played: hands that do two things, walks that take longer than the line, objects from nowhere, touches from too far away, and five or more words in a row from a line or a note. A warning is about craft. Repair a warning unless you have a good reason to keep it.
