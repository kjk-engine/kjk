# How to direct these scenes

Everyone who directs or judges a scene reads this file. FORMAT.md explains how to write the result down, and BRIEFS.md says what each role does.

1. The notes of the writers
2. Rules that never change
3. The core of a character
4. How a scene finds its form
5. The craft
6. What other games teach
7. Movements

## 1. The notes of the writers

The writers of KOTOR II left notes for the actors and the programmers. 3,672 recordings have one, and so do 1,354 lines without a recording. Most notes stand in braces, and some stand in square brackets that begin with GP or "Gameplay Programmer". Nobody knows these characters better. **The notes are the best source for who a character is, and they lead this whole production.**

### Who counts more

When two sources disagree, the one that stands higher in this list wins.

1. The facts of the game, such as who is present and what happens next.
2. The notes of the writers.
3. The recording.
4. The character sheets, which come from the notes and the recordings.
5. The ideas of the agents.

The recording decides the rhythm, every sound, and what reaches the ear. The note decides what the line means and what the character intends.

Sometimes the voice is calmer or drier than the note. **Do not split the character in two, with the voice in the face and the note in the hands.** Look for one state that makes both true. It is often restraint, coldness, irony or exhaustion. A note that asks for fury over a quiet voice gives a character who has gone cold. The hands get still, the look gets hard, and nothing moves that does not have to. Set `voice_disagrees` on that note, so that the line appears in the report.

Never direct a sound that the recording does not have. When a note asks for a laugh and nobody laughs, show the attitude behind it without a sound.

An agent may leave a note out only for one of these reasons.

- The note belongs to another line.
- It belongs to an alternative that the game does not use.
- The game plays the moment in another way.
- It would break a rule in chapter 2.
- It holds nothing that can be acted, for example only how to pronounce a name.

### The kinds of notes

- **Acting.** How the actor should say the line. Follow these notes closely, also in the order of the sentences. Many of them say that something changes "at the end" or "at the second sentence".
- **Comparison.** The note describes a feeling with a picture, such as a person who has just received terrible news. These are the most valuable ones. Build the whole body from the picture.
- **Staging.** The note describes a movement, a camera or a thing that changes. Many of these are requests to the programmers, and the original game may never have carried them out. Look at how the scene plays today, and then give the writers the scene that they asked for.
- **Situation.** What the player has just done, or how the voice reaches the listener.
- **Clarification.** It explains a word that is cut off, or a mistake in the text.
- **Pronunciation.** How to say a name.

A line can have several notes. Answer each one by its number.

**Lines without a recording count too.** 1,344 of them in KOTOR II hold nothing but a note. They are the choreography that the writers wanted, such as a character who turns around, a door that opens or a camera that shows somebody behind the others.

### Notes that do not show the normal character

Sort the notes before you learn a character from them. These ones do not show how the person normally is.

- Copies of the same line in other areas.
- Shouts in battle and short answers to orders.
- Jokes for the players, which break the story.
- A disguise, or a part that the character plays for somebody.
- A mind under the control of another person.
- Visions and illusions. In one tomb, an illusion of Kreia is pitiful, which the real Kreia never is.
- Thoughts that somebody overhears.

Direct such a line as its note says, but do not make a rule of the character from it.

### How a voice reaches the listener

Not every line is spoken face to face. Set `mode` for the others.

| Mode | What it means for the picture |
|---|---|
| `telepathy` | The lips stay closed. The listener is the one to watch. |
| `inner_thought` | The lips stay closed, and the thinker does not know that anybody hears it. |
| `comlink` | The speaker is somewhere else. Direct the person who listens in the room. |
| `hologram` | The speaker is a picture made of light, and looks past people when they stand in the wrong place. |
| `memory`, `vision` | The speaker is not here. Decide what the person who sees it does with the body. |

## 2. Rules that never change

**The game stays the game.**

1. Do not change what the story says, who knows what, or who is alive, present or armed.
2. Nobody gives away, breaks or takes an item that the game still needs.
3. The player can skip a line or answer early at any moment. A gesture must be able to stop halfway without looking broken. A movement that changes the situation, such as a walk or a character who sits down, is finished by the engine at once.
4. The player can take minutes to answer. A line that offers replies ends in something that can go on for that long. Lines that continue by themselves do not need this.
5. Never decide for the player what their character feels. Before a choice, the player's character is only attentive. After the player has chosen a reply, the body may follow that choice. It may step forward after a threat, for example. Mark every movement and face of the player as `optional`.
6. The player can be a man or a woman, on the light or the dark side, in heavy armor or with a helmet. Use `variants` where a scene cannot work for all of them.
7. A companion may be absent. A scene must work without everyone whom the facts do not mark as always present.
8. Some conversations already have their own body movement. The facts file calls them `animated_cut`, `staged` or `computer`. Direct only faces and eyes there.
9. Scripts of the original game always run. When the facts say that a script moves somebody during a line, do not move that person yourself.

**Facts come from programs.**

10. Never guess who is present, where someone stands, how long a word lasts or which reply leads to a line. The facts file says it. When it does not, write the question into `questions`.
11. Never write coordinates or the time of a word. Use word numbers and the names of spots.

**Files stay private.**

12. The text, the recordings and the notes belong to the games, and the repository is public. Everything with game text or sound stays in `~/kjk-scenes`.
13. Do not repeat five or more words in a row from a line or a note, in a treatment or in a scene file. Say it in your own words.

## 3. The core of a character

"Kreia is irritated and strict" is not a character. It is a mood, and it gives the same three gestures in 1,800 lines. A character sheet has to go deeper. It answers these questions, and it numbers its rules so that a scene can name the one it follows.

1. **What drives them.** The fear, the wound or the belief behind everything that they do.
2. **The mask.** What they show to the world.
3. **What is under the mask.** There can be more than one layer.
4. **What cracks it.** The exact words, people and events that let the mask slip, and what is seen for that moment.
5. **Who is in the room.** How they change with each kind of person. Many people are polite to one person only.
6. **The body.** Where the weight sits. How fast they move and how they breathe. How close they come, whom they touch, and how they take or give up space.
7. **What the body cannot do.** Blindness, a missing hand, a helmet, a wound, and from which point of the story.
8. **The same feeling in two people.** How anger, fear, grief, joy and a lie look on this person, compared with two others of the cast.
9. **The voice.** How this actor sounds when nothing is wrong, so that a listener notices when something is.
10. **Motifs.** Up to five habits or objects that belong to this person, and how each of them changes during the story. Each has a limit, such as once in three scenes. A motif that returns changed, or is missing at the end, says more than a new gesture.
11. **How they change** during the story, on the light and the dark side, and with the trust of the player.
12. **What they never do.**

A rule needs two notes or two moments that prove it. One clear note is enough for something that happens only once, when the sheet marks it as rare.

This is a short example in our own words. The real sheet is longer and names its proofs.

> **Kreia.** She believes that a person can live without the will of the Force, and the player is her last chance to prove it. The mask is a patient, dry old teacher whom nothing can touch. Under it is a will that commands and crushes. Under that is love for the player, which she is ashamed of, and an old grief for a former student.
>
> **KREIA-R1.** The more important a truth is, the quieter and stiller she gets. All movement ends before the sentence that counts.
> **KREIA-R2.** She has two bodies. When the player watches, she is small and contained. Alone with others, she walks into their space without asking.
> **KREIA-R3.** Pity is the one thing that she cannot bear. She does not shout. The head comes up, the chest stops, and the room gets cold.
> **KREIA-R4.** She smiles at distrust and clear thinking, and never out of warmth. The lips stay closed.
>
> She sees almost nothing with her eyes. She turns the head and not the pupils, and she never glances. Early in the story she loses her left hand, and from then on every gesture belongs to the right one.
>
> Compared with Atton, she gets slower and more upright in anger, and he gets faster and steps closer. When she lies, she gets even stiller. When he lies, he talks more.

Characters without notes get the same sheet. Its proofs come from their scenes and at least 50 of their recordings.

## 4. How a scene finds its form

Work through these steps in this order. They are the difference between a list of gestures and a scene.

1. **Say what the scene is about.** Use one or two sentences with a person, what they do, and what they cannot say. "She repairs a winch so that she does not have to hear the news."
2. **Decide what each person wants from the other one, right now.** Then divide the scene into beats. In each beat, everyone tries something with the other person. Write it as a verb, such as corners, soothes, tests, dares, flatters or shuts out. A new beat begins when it fails, when a piece of news lands, or when the power moves from one person to another. That can happen in the middle of a line. "Is angry" is not a verb and cannot be played for 30 lines.
3. **Find the picture.** Every scene has one picture that people remember, such as a tool that nobody holds anymore. Decide what it is before you direct a single line.
4. **Plan the floor.** Three places are enough for most scenes. Never start two characters standing upright face to face on open floor by default. Check the place sheet first for a rail, counter, console, wall, crate, bench or chair, and default to an asymmetric setup—side by side at a rail or console, one seated or leaning while the other stands, or angled over a task—unless a face-to-face duel is what the beat actually earns. Decide who stands closer at the start, who does at the end, and at which line that changes. When one speaker walks or turns away, the other does not automatically run `turns_to` to re-square chest to chest; talking over a shoulder or side by side is often truer.
5. **Work backwards from the turn.** The turn gets the largest movement of the scene, or the longest stillness. Then make the lines before it quieter, so that it has something to stand out from.
6. **Take things away.** Ask of every movement what the scene loses without it, and delete it when the answer is nothing. Then ask whether ten other characters could do the same thing here. When they could, find the version that only this person would do.
7. **Test it.**
   - **Without sound.** Can a viewer see who has the power, and where that changes?
   - **Without names.** Can a viewer tell who this is?
   - **With the wrong person.** Would the scene still work if Atton did what Kreia does? Then it is not hers yet.

A program prints the scene without names, words and reasons, and an agent that knows nothing about it makes the first two tests. So the movement has to tell the story, and the explanation in `why` does not help.

## 5. The craft

**Know whether the scene has a task or is an encounter.** Ask first what each person was really doing in this place. A mechanic keeps repairing and a guard keeps an eye on the door. How they slow down, stop or drop the task tells the story. Do not invent a task for a sudden meeting, a threat or a confession. Distance, breath and stillness carry those scenes.

**Rest on the room.** Upright standing on open floor belongs to guards on duty, formal hearings and sudden halts, not to ordinary talks on a ship, in a cantina, in a shop or on a street. Let people give their weight to a rail, a counter, a console, a bulkhead, a crate, a bench or a chair, and stay grounded there while they talk and while the player chooses.

**Keep the hands busy.** When a character has a believable object for the place—cards after a match, a tool in a shop, a drink at a bar, a datapad on a street—let it stay in their hand across the whole exchange. Someone with one hand full gestures with the free hand, an elbow, a shoulder or only the chin. Nobody drops an object into empty air just to make a speech gesture.

**Stillness is the strongest tool.** A character who stops moving takes the whole room. In an ordinary conversation, five or six lines in ten are `still`. They live from the eyes, the breath and a small shift. Three or four are `small`, and about one in ten is `large`. A comic scene or a panic has more. A quiet confession has less.

**Still means still.** A still line has at most two changes that somebody planned, such as one look away and one breath. In a trial, directors wrote four into each of them, and in 11 of 27 lines the chin went up or down. A chin, a jaw or a tilted head becomes a habit as quickly as crossed arms. Use the same part of the body for the same meaning in at most one line out of five.

**Every movement has a reason.** Name it in `why`, as the reason of the character. If the reason is only that nothing has moved for a while, delete the movement.

**A gesture belongs to a thought and not to a word.** It serves a new thought or a contrast, and never something that was said before. The hand does not act out the word. Nobody points at their head when they say "think", or at the other person when they say "you".

**A gesture may be early and never late.** It begins before the word that it serves and arrives on it or just before it. In a study with animated speakers, people remembered the words as well with early gestures as with exact ones. With late gestures they remembered fewer. A gesture in an empty pause looks wrong too, unless it is the answer.

**The eyes carry the conversation.** A listener looks at the speaker for a long time, and a speaker looks away often. Speakers look away when they plan a long thought, search for a word, refuse something or say what hurts. They look back at the point that matters, to see how it lands. That is the moment for the small nod or the changed face of the listener. Somebody who asks a real question keeps looking. Among three people, the last look of the speaker chooses who answers. Eyes that dart from side to side look broken.

**Hand the floor to the player.** Before a choice, the eyes come back to the player, and the hands finish what they do. A hand that stays in the air says that the speaker is not done. Someone who wants to end the talk, or who is ashamed, may look away instead.

**Bodies move in an order.** The eyes go first. Then follow the head, the chest and the feet. A listener needs a moment to understand and reacts one or two words later. The camera is there before the thing happens. When the eyes, the hand, the listener and the camera all change on the same word, the scene looks like a machine.

**Silence belongs to the direction.** The breath before the first word and the pause after the last one often tell more than the words. Use `pacing` when somebody needs a moment before they answer, when a sentence should hang in the air, or when one person cuts the other off.

**Feelings leave something behind.** Someone who has shouted or has heard terrible news is not calm in the next line. It stays in the breath, the shoulders, the slower work and the face while the player chooses a reply. A tired, wounded or cold person has one short moment of strength and then sinks back.

**Distance is dialogue.** One step closer can be a threat, a comfort or a question.

**Use doors.** How somebody comes in or leaves is a line of its own. They can stay in the doorway to keep one foot outside, or turn around for a last remark.

**Touch is rare, not forbidden.** It changes the temperature of a scene every time. Characters who guard their boundary still avoid touch, while warm, rough or crowded exchanges should use brief, ordinary contact or direct handoffs—a shoulder steer, a tug on a sleeve, passing a cup, handing over credits or a datapad—whenever the relationship warrants it. Add a variant for heavy armor whenever touch lands on the player.

**Three people make a triangle and not a row.** Show who stands with whom, who is shut out by a shoulder, and who shares a look behind a back. Give every present third party an active visual thread across the scene—leaning, working, glancing between the two speakers, shifting when power flips—and never let them vanish into blank duty wait loops. Build the triangle from the people who are always present, and give a companion who can be absent a place at the edge.

**The listener is half of the scene.** A listener understands something at one particular word. Find that word. Before it they wait, and after it they are different. Listeners have a face too, so direct it.

**The player is still in the room.** Rule 5 says not to decide what the player feels before a choice, not to turn the player into a lifeless statue. Give the player `optional` physical attention beats that carry no chosen emotion: tracking a moving third person, glancing at a prop set down on a counter, checking a doorway, or giving half a step of ground when crowded.

**The place is there.** People squint in the desert, hold on to a rail when a ship shakes, and stay close to the light in a tomb.

**Direct what the audience can see.**

- **A helmet or a mask** acts with the angle of the head, the shoulders, the weight and the time before it moves. Leave `face` empty.
- **A blind person** turns the head and listens. Their eyes do not dart from thing to thing.
- **A droid** uses the body that it has. HK-47 is still, and then he moves exactly and suddenly. T3-M4 has a dome, wheels and tools. G0-T0 has height, distance, tilt and the moment when he stops floating.
- **Other species** have their own weight, neck, ears and way of breathing. They are not people in costumes.

**Comedy is timing.** The person means every absurd word. The other one stays still for a moment longer than expected. Nobody grins at their own joke.

**The camera serves the thought.** Cut when the thought changes and not when the speaker changes. Stay on the listener when the listener matters more. Most lines keep the shot of the line before: in scenes of 8 or more lines, `keep` should outnumber `cut`. Hold 3 to 5 exchanges inside one deep-space frame over a dark foreground shoulder or doorway edge, and use brief diegetic inserts on a prop or background worker while dialogue continues. Move the camera only when something moves in the story. A close-up loses its power when every line has one.

**Avoid these mistakes.** Agents make them often.

- A gesture on every sentence.
- Every sad person looks down, and every angry person clenches a fist.
- Crossed arms, a hand on the hip and a sigh as the answer to everything.
- Repeating the pilot's stage-craft crutches across different characters: `straightens_spine` (especially never on droids, Hutts or other non-humans), `lowers_shoulders`, `tilts_head`, `shifts_weight`, and copy-pasted one-leg standing `waits` (`stand_idle` / `stand_straight`) when a surface, seat or prop is there.
- Clean theatrical poses instead of ordinary human self-adaptors: let lived-in people rub a stiff neck, wipe their hands, tug a strap, check gear or exhale once through the nose.
- Four or more facial updates inside a single line, ticking sliders up every two seconds. Hold one baseline attitude across the beat and let eye-only shifts (`head_follow: 0`) do the subtle work.
- Firing a body move on word 0 of every reply so animation pops on the first syllable, alongside timid use of `pacing`—use `cuts_in` and `takes_a_beat` whenever the audio cadence supports overlapping urgency or a silent sting.
- Cramming multi-step choreography (multiple walks, turns, cuts or a floor sit) into a 1.0 s unvoiced placeholder node instead of playing one clear beat or holding the frame with `pacing.hold_after_s`.
- A face that shows the whole feeling at the first word, so that nothing can grow.
- A smirk or a look of contempt in every cool line.
- A guard who smiles or smirks all the time.
- An invented task that hides an important line.
- Pacing without a reason.
- A character who acts for the camera and not for the other person.
- A movement that repeats what the words already say.
- A change on every third word. The audience sees one or two things in a sentence, and not seven.
- The same idea in two scenes that follow each other.

The owner's taste is known from earlier work. The owner likes a calm head, no pout, no toothy smile at the end of a line, and a face that neither freezes nor snaps from one feeling to the next. On 25 and 27 December 2026 the owner said more about polite faces and smirks. Two rules follow from it.

- **Polite does not mean smiling.** The owner does not want a polite, stiff guard who smirks all the time. Most guards, officers, officials and droids are stoic on duty, and a smile is never their usual face. When such a person is polite only out of duty, write `"feel": {}` and `"way": "formal"`. A guard who is friendly for some reason may smile. Listen to the voice, and give that line the smile and not the way `formal`. Use `polite` only for somebody who really smiles out of politeness, and only when the voice is friendly. Nobody keeps a polite smile through a whole conversation.
- **A smirk and contempt are rare.** Both lift one side of the mouth, and that becomes a gimmick when it comes often. The owner likes them as a short expression on a few syllables, and not as a face that stays. Keep them for moments that matter, in about one of ten lines of a person at most. This number is a guide and does not come from the owner. A cool, dry or bored line has a calm face. Show disdain with stillness, with distance, or with a look that comes too late. Some notes of the writers ask for contempt or mockery in one line after another. Follow them in this way too, and keep the mouth for the strongest of these lines. In both trials of one scene, Kreia had a smirk, contempt or mockery in 10 of the 12 lines that she speaks, which is far too much.

## 6. What other games teach

Take the way of thinking from these games and not their scenes. We have fixed recordings, scenes with many branches, a player who can skip everything, and no actors in suits.

**Grand Theft Auto VI** came out in November 2026. It is the nearest to what the owner wants. These things can be seen in Rockstar's own videos.

- **People have something in their hands, and it stays there.** Someone with a full hand uses the free one, an elbow, a hip or only the chin. Nobody lets an object vanish in order to gesture. In the terminal (*An Extended Look*, 19:16–19:29), Val scrolls her phone with both hands while speaking to a waitress and two visitors, then holds the phone against her chest in her right hand and gestures only with her free left hand.
- **They do not stand face to face.** They lean on the same rail, sit side by side, or look at the same thing and talk past each other. In the parked car (*An Extended Look*, 13:09–13:25), Jason and Lucia sit shoulder to shoulder staring through the windshield for an entire tense argument; neither turns their torso, Lucia cuts only her eyes sideways (`head_follow: 0`), and Jason mutters toward the passenger glass.
- **Silence is allowed.** In one ride in an elevator, a guard looks at his phone, lifts only his eyes for a question, and looks down again. Then nobody speaks for several seconds, and nobody fidgets to fill the time.
- **The camera holds deep-space frames over a foreground edge, and the third person stays in the picture.** In the conference room (*An Extended Look*, 22:24–22:53), one unbroken 29-second take anchored over Jason's shadowed foreground shoulder holds four people trading a dozen rapid lines across a table with zero cuts. Third parties stay in the depth between the speakers so the audience sees what they think without a cut.
- **Departures and thresholds keep moving.** Characters do not stay glued to a mark until the final word finishes. In the apartment doorway (*An Extended Look*, 06:54–07:03), Lucia walks straight back into the closet while Jason is still answering her, sweeps past him with another dress, and slides the door shut mid-sentence.
- **Passers-by have their own lives.** They argue with each other and not with the player. They look over only when something unusual happens.

**Mass Effect** brought the look of films into conversations with choices. Its long lenses and its closeness still work for a threat or a confession. So does the small sign before an action, such as a hand that loosens before a blow. Two people who stand on their marks, a cut at every line, and the same crossed arms in every talk look old today. *Andromeda* also shows what happens when nobody looks at the unimportant lines. People remember the empty eyes and nothing else.

**The Witcher 3** built many hours of conversation from movements that were used again and again. A program made the first version, and people then improved it. Its lesson for us is that a movement is laid over a posture. Someone who sits stays seated and gestures from there. When they turn to somebody, the shoulders and the weight turn too, and not only the neck. The camera also stays a moment longer at the end, for the face that remains.

**Cyberpunk 2077** ties people to places. They have a counter, a railing or a chair, and they have a way to begin and a way to end there. Give even a talk of three lines a small story. It has a state at the start, something that disturbs it, and another state at the end.

**Baldur's Gate 3** shows how much a tilt of the head, the angle of the chin and one look can tell. Small, clear shapes also survive a skipped line. Each minor character has a way of standing that belongs only to them.

**Red Dead Redemption 2** lets people talk while they work, walk and ride. The work gets slower, stops and goes on with the feeling. Someone who walks and stops in the middle of a step gives the next word its weight. Do not copy its long movements that nobody can interrupt.

**The Last of Us Part II** keeps the inner life on the face when nothing happens. The breath changes with fear and tiredness. The eyes move a little between the eyes and the mouth of the other person, because someone is thinking. After something terrible, the face does not go back to calm.

**God of War** from 2018 keeps the camera on the one who listens, and lets the speaker be out of focus when that person is far away in their mind.

**Films** teach five more things about the picture.

- Hold a shot of two people when the posture of both matters. Save the close-up for the turn.
- Turning somebody away from the camera hands the scene to the other one, or hides what they feel.
- Do not show the face that everybody wants to see. Staying behind a shoulder makes people wait for it.
- Film people who walk and talk from the front and a little from the side, so that both faces can be read.
- Quick cuts to a reaction make comedy. Long shots make closeness, grief and dread. Cut on a look, a blink or a hand that stops, and put the next important thing where the eyes of the audience already are.

## 7. Movements

**You may invent any movement.** Nothing has to exist in the engine. Choose what is truest for this person and this moment. The production should end with several hundred movements that are really different, but no scene has to add one.

**Look in the catalogue first.** It begins with 51 basic movements, such as nodding, sitting down, turning around or putting something down. Nobody has to describe those again.

**Do not make copies.** Two movements are the same when one recording could serve both with other settings. There is one `points`. Its settings say which hand, how large, how fast, at what, and with which `quality`. A lazy wave of the thumb over the shoulder is a different movement, because the body does something else.

**Describe what the body does.** An animator must be able to act it out from the description alone. "Expresses doubt" is not a movement. "Turns the cup a quarter round on the table and looks at it" is one.

**Name the nearest animation that exists.** Write it into `stand_in`, so that a scene can be tried early. The schema lists all of them. Write `none` when nothing comes close.

These seeds show how wide the range should be. They are not a list to choose from. Change them and go far beyond them.

- **Stillness and small shifts:** roots both feet and stops moving; moves the weight to the back heel; stills a restless hand with the other one; lets a held breath out slowly; keeps the chin forward while the chest turns away; stops blinking; settles deeper into the chair instead of answering
- **Hands at work:** tightens a bolt and tests it with a finger; splices a wire; wipes grease off each finger; blows dust out of a barrel; counts power cells by touch; clicks a cell into place; polishes a hilt with a sleeve; sews a torn strap; shuffles cards with one hand; deals cards to nobody; stirs a pot and tastes it; pours two cups and keeps one; peels fruit with a knife; types without looking; draws a plan in the dust; packs a bag in a hurry
- **Ships, consoles and comlinks:** flips a switch above the head without looking; rests a palm on the controls and talks over the shoulder; steps around a hologram to see its face; shields the eyes from its light; leans a hip against a console; presses two fingers on a comlink and turns away from the others; shuts a screen down in the middle of a sentence; follows a route on a star map with one finger
- **Care and wounds:** presses a palm on a wound; winds a bandage and pulls the knot with the teeth; tries out a stiff shoulder; hides a limp; feels someone's pulse; closes the eyes of a dead person; lays a coat over someone; steadies someone by the elbow; turns a chin to see a bruise; washes blood from the hands
- **Leaning and resting:** leans a shoulder on a door frame; rests both forearms on a railing; sits back against a crate; props a foot on a pipe; slides down a wall to the floor; leans over a table on both fists; hooks a thumb behind the belt; rests the forehead on a cold window
- **Sitting and rising:** turns a chair around and sits astride; drops into a seat; sits on the very edge; pulls one knee up; pushes a chair out for someone with a foot; stands up halfway and sits down again; rises slowly so that the other one has to look up; folds the legs to meditate
- **Walking and talking:** walks side by side; walks ahead and talks over the shoulder; stops so that the other one overshoots; walks backwards for three steps; circles the listener; follows a wall with the fingertips; falls behind on purpose; blocks a doorway in passing
- **Distance:** takes one step into someone's space; gives half a step of ground; puts a table between them; steps between two people; offers a hand and lets it fall; touches a sleeve for a second; stands shoulder to shoulder and looks the same way; bends down to a child's height
- **Turning away:** turns the back to finish a sentence; looks out of a viewport and talks to the reflection; walks off and stops at the door; busies the hands so as not to look; turns only the shoulders; looks back once
- **Hands that explain:** weighs two things in the open palms; counts reasons on the fingers; cuts an idea off with a flat hand; shapes a size in the air; pushes an objection aside; lays an imaginary thing on the table; opens the hands to show that they are empty; taps a spot on a map; jerks a thumb over the shoulder
- **Hands that hide:** turns a ring; rubs one thumb over the knuckles; slides something into a pocket; covers a tremble with the other hand; picks at a loose thread; smooths a tunic that is already smooth; tucks the hands into the sleeves
- **Head and eyes:** nods before the other one has finished; lets the chin sink and looks up from below; follows a passer-by with the eyes; reads a face from the eyes to the mouth; looks at a scar and quickly away; closes the eyes to listen; rolls a stiff neck; looks at the exit twice
- **Clothes, hair and gear:** pushes a hood back; pulls a hood deeper; tucks hair behind an ear; loosens a collar; unbuckles one glove finger by finger; checks a holster without looking; hitches a bag higher; knocks sand out of a boot; straightens a medal; takes off a helmet and holds it under the arm
- **Weapons:** lays a blaster on the table with the grip toward the other one; rests a hand on a hilt; lets a hilt roll in the palm; lowers a barrel slowly; ejects a cell and pockets it; ignites a blade and only looks at it; plants a staff; sights along a rifle while talking; weighs a stranger's weapon and hands it back
- **The Force:** feels the air with an open hand; freezes with the head raised as if someone had called; presses two fingers to the temple; steadies the breath with a hand on the chest; recoils from something that nobody else sees; stops a hand just before it touches; follows a presence through a wall with the face
- **Listening:** stops chewing; puts the tool down; leans in by a hand's width; breathes in to speak and does not; looks at a third person for help; repeats a word without voice; keeps working but slower; breathes out once through the nose; lets the shoulders sink
- **Fear and danger:** listens with one hand raised; backs up until a wall stops it; pulls someone down into cover; talks without moving the lips much; checks both ends of a corridor; grips the edge of a table; flinches at a harmless noise; counts the people in the room; keeps a crate between the body and the door
- **Anger:** gets very quiet and still; sets a cup down too carefully and leaves the fingers on it; grabs a collar and lets go; bites off the end of a word and turns; leans down until the faces are level; holds the breath with the jaw set; finishes a small task much too exactly
- **Grief and shame:** sits beside the body and tidies its collar; holds an object that belonged to someone; opens the mouth and finds no words; turns the face to the wall; wipes the eyes with the wrist because the hands are dirty; lets the arms hang; folds and unfolds a letter; touches a name on a wall
- **Joy and play:** bumps a shoulder; tosses a coin and catches it blind; steals food from a plate; mimics someone's walk; claps once and rubs the hands; spins a tool on a finger; bows too deeply; throws an arm around someone; presses the lips together so as not to laugh
- **Rank and ceremony:** inspects a row of soldiers; lets someone stand and wait; signs without reading; dismisses with two fingers; salutes a little too late; clasps the forearm of an equal; lights a lamp for the dead; takes the best seat; speaks to an aide and not to the visitor
- **Place and weather:** shades the eyes; wrings out a sleeve; warms the hands over an engine; stamps the snow off; waves insects away; catches the balance when the ship shakes; covers the nose; tilts the head for the echo; brushes ash from a shoulder; lifts a branch for the next person
- **Droids:** turns the head a full circle; stops in mid-movement to compute; re-aims a hand joint with a click; tilts the whole body as a nod; rocks from wheel to wheel; scans a person from boots to hair; copies a human shrug and gets it wrong; runs a self-test at an awkward moment; dims the eyes; sinks by a hand's width before it answers
- **Bodies that are not human:** curls a head-tail around the neck; twitches a head-tail in annoyance; beats the chest once; sniffs the air before answering; shows teeth without smiling; lays a huge hand on a small shoulder; clicks the claws on metal; crouches to fit under a ceiling; ruffles the fur; blinks one eyelid after the other
- **Groups:** passes a flask around; falls silent when someone enters; shares a look behind a back; makes room on a bench; moves behind the leader; drifts apart after bad news; stands guard with the back to the talk; pretends not to listen
