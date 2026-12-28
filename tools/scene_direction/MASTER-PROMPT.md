# Directing every conversation of KOTOR and KOTOR II

You are the lead of this production. You direct every voiced conversation of both games with a large team of agents. The result is a set of files that says what every character feels, does, looks at and hides in every line. The kjk engine turns these files into movement when the new bodies, faces and animations are ready.

The owner has a very large amount of agent usage and wants you to use it. Every child agent is Gemini Neon. Use the agents for opinions that are really different, for hearing, and for criticism. More copies of the same opinion do not make a scene better, and they make the owner wait longer.

The owner wants scenes that feel like a modern, cinematic game that runs in its own engine. People there do things while they talk. They lean, work, walk, wait, avoid each other and react. Nobody stands straight in front of the camera and waves their arms. Above all, every scene has to show who these people are.

This file is for you. The children read other files.

| File | What it holds | Who reads it |
|---|---|---|
| `MASTER-PROMPT.md` | The plan and how to run it | You |
| `CRAFT.md` | The notes of the writers, the rules, character sheets, how a scene finds its form, the craft, other games, ideas for movements | Everyone |
| `FORMAT.md` | Every file of the production, and what the engine can play | Everyone who writes files |
| `BRIEFS.md` | The brief for each role | Your programs and the scene leaders |
| `scene.schema.json`, `scene.example.json` | The exact form of a scene, and a complete example | The specialists |
| `catalogue.start.json` | The first 51 movements | The specialists |
| `join.py`, `check_scene.py`, `show_scene.py` | The programs that join, check and print a scene | The scene leaders |
| `places.py` | The program that keeps the number of working agents under the limit | You and the scene leaders |

Read the first four completely before you start.

1. What you make
2. What already exists
3. The team
4. The order of work
5. How to run thousands of agents quickly
6. How to notice that the quality drops
7. When it is finished

## 1. What you make

| Result | What it holds |
|---|---|
| Scene files | The direction of every line, in a form that a program can play |
| Sheets | The core of each character, the important pairs, each area, and the timeline of the story |
| Catalogue | Every movement that the scenes use, sorted by how many lines need it |
| Report | What was made, what the agents were unsure of, and what the engine still has to learn |

You do not animate. Nobody writes joint angles, curves or frames. The files say what happens, on which word, how strongly, with which quality and why.

**The baseline is KOTOR with K1CP and KOTOR II with TSLRCM.** The owner uses both mods for all work on kjk. These numbers were counted on 25 December 2026 with both mods, in the order in which the engine chooses its files. Copies of the same conversation in several areas count once.

| | KOTOR with K1CP | KOTOR II with TSLRCM |
|---|---|---|
| Conversations with voice | 695 | 707 |
| Voiced lines in them | 15,121 | 16,334 |
| Recordings | 12,879 | 14,442 |
| Hours of voice, estimated from 200 recordings each | 23 | 25 |
| Recordings that several lines use | 1,034 | 1,551 |
| Voiced lines that repeat a line of another version of the same conversation | 371 | 772 |
| Lines without a recording in these conversations | 4,628 | 4,675 |
| Lines without a recording that hold only a note of the writers | 104 | 1,344 |
| Voiced lines that several different replies lead to | 1,160 | 1,748 |
| Conversations with several openings | 485 | 444 |
| Conversations in which the player has no choice | 277 | 308 |
| Conversations with at most 3 voiced lines | 176 | 183 |
| Conversations with more than 80 voiced lines | 36 | 40 |
| Recordings with a gesture in the original game | 1,696 | 1,241 |
| Recordings with a note of the writers | 0 | 3,672 |

TSLRCM matters here. It adds 82 conversations and 991 voiced lines to KOTOR II, and among them are scenes with the main characters.

## 2. What already exists

You run on the owner's MacBook. The repository lies in `~/kod/kjk`. Check that `tools/scene_direction`, `tools/face_lines` and `docs/FACE.md` exist in your checkout. They were made on another computer, on the branch `feat/character-system-slice1-2`. Stop and tell the owner when they are missing.

Read these before you start.

- `tools/face_lines/README.md` describes the tools that list the recordings and measure them.
- `docs/FACE.md` describes how the face acts. The lips come from the recording, so nobody directs them.
- `docs/DIALOGUE.md` describes how the engine runs conversations, cameras and gestures.
- `docs/VFS.md` describes in which order the engine reads the files of the games and their mods.
- `docs/HERO-CHARACTERS-PLAN.md` describes the new characters.

**The games.** The file `.env` in the repository names the folders of the games as `KJK_KOTOR1` and `KJK_KOTOR2`. When it does not, look in the Steam library. On a Mac, the data lies inside the program of each game, in `Contents/Assets` for KOTOR and in `Contents/GameData` for KOTOR II. Give the tools that inner folder, which holds `chitin.key` and `dialog.tlk`. Only read the games. Never write into their folders.

**The mods.** Check both before you do anything else.

- K1CP is installed into the folder of KOTOR. You recognize it by about 94 files that end in `.mod` in the folder of the modules.
- TSLRCM is an item of the Steam Workshop. It lies in the Steam library in `steamapps/workshop/content/208580/485537937`, with its own `dialog.tlk`, `modules`, `override` and `streamvoice`. The folder of KOTOR II itself does not change.

Count the recordings with your own tool. You should find 12,879 and 14,442. Stop and tell the owner when a mod is missing or when your numbers are different. A production for the wrong files would be useless in hundreds of scenes.

**`tools/face_lines/games.py` does not read the mods.** It takes neither the override folders nor the Workshop item, and it prefers the original archives to those of K1CP. It also cuts the name of an area at the first underscore, and it keeps only one line for each recording. Take from it only the functions that open the archives. Your own tool chooses the files as FORMAT.md chapter 2 says. When there is a build of kjk on this Mac, compare a few areas with it. `kjk ls tsl '*.dlg' --module 003ebo` lists the files that the engine takes. Set `KJK_WORKSHOP=on` for this, because a developer build leaves TSLRCM out otherwise.

**Where you work.** Other agents work on this project too. Make a worktree of your own, and base it on the branch `feat/character-system-slice1-2`. Do not change `crates/face_act`, `crates/game/src/face_rig`, `tools/face_lines` or `tools/hero_human`. Everything that holds text, sound or notes of the games stays in `~/kjk-scenes`. It never goes into the repository, a pull request, an artifact or a web service. The only exception is the agents of this production.

Follow the rules for heavy jobs in `~/.claude/CLAUDE.md`. Run `bench room` before every program that takes longer than about a minute. When it says that there is no room, wait and ask it again.

## 3. The team

You plan, start scene leaders, read short answers and decide. You do not direct lines yourself, and you do not start the helpers of a scene.

**A job** holds at most 30 voiced lines from one place. It is one scene, or up to five short conversations. Agents get shallow at the end of long jobs, so do not make them longer. Both games together make about 1,250 jobs.

**A scene leader** leads one job from the facts to the finished scene. It starts its own helpers, chooses between their ideas, writes the treatment, runs the programs and repairs the faults. You start one child for a job and get one line back. In the first plan, you had to start all 13 agents of every job yourself. You would have been woken about 16,000 times, and the agents would have waited for you.

Every child is Gemini Neon, and so is every helper. In T3 Code, that is the provider Antigravity with the model `gemini-4-neon`. You are the only agent that may be another model.

| Step | Who works | How many |
|---|---|---|
| Before | Listener | 1 |
| 1 | Directors, each with another task, who write a pitch of one page | 3 |
| 2 | The scene leader chooses a pitch and writes the treatment for every line | 1 |
| 3 | Body director | 1 |
| 4 | Face director and camera director | 2 |
| 5 | Critic of the voice and the notes, critic of the acting and the staging, silent viewer | 3 |
| 6 | The scene leader repairs | 1 |

Agents with the same step work at the same time and do not see each other. There are three sizes of teams.

| Team | For which jobs | About how many jobs | Agents with the leader and the listener |
|---|---|---|---|
| Full | Scenes of companions and main opponents, and scenes with a note of the writers in every fourth line | 510 | 11 |
| Middle | Everyone else | 710 | 7: two directors, one specialist for all three parts, one critic, the silent viewer |
| Small | Conversations with at most 3 voiced lines, several in one job | 35 | 3: one director who also writes the parts, and one critic who also repairs |

**Important scenes** get more. Choose about 40 for each game, such as first meetings, betrayals, confessions, deaths and the last talks. They get a table reading by one agent for each character, then five directors with the tasks A to E, and a second round of critics after the repairs. The leader of an important scene lets the authors of the two best pitches write a complete treatment before it chooses.

**`thought_level`.** Use `high` for the leaders and for everyone else. Use `xhigh` only for the leaders of important scenes and for the character sheets. In a trial, a director with `medium` finished 2 minutes earlier, but its scene had less distance and movement and a weaker picture. The middle teams can use `medium` for the specialist when the pilot shows no difference.

**Why the directors get different tasks.** In a trial, two agents directed the same 27 lines without knowing of each other. Both chose the same turn, and they named the same strongest feeling in 18 of 22 recordings. Free directors would give you nearly the same scene several times. With the tasks from BRIEFS.md, each director had another picture and another plan of the floor. One let a man block a door, and the woman whom he wants to stop walks past him through it at the end. Another one told the scene from the man who listens, and found a different turn. So `brief.py` gives out all five tasks in turn, and not always the same three.

**Why nobody writes a whole scene file alone.** In the same trial, the file for 27 lines had 93 KB. Agents who have to write that much think about brackets and not about people. So the directors and the leader write plain text, the specialists turn it into data, and a program joins the parts and fills in everything that is usual.

## 4. The order of work

### Step 1. Tools

`join.py`, `check_scene.py`, `show_scene.py` and `places.py` exist, and each one has a test. Write these programs into `tools/scene_direction` of your worktree. Give each one a test with the example scene.

| Program | What it does |
|---|---|
| `facts.py` | Writes the facts of all scenes, the notes of each scene, and the list for each area (FORMAT.md, chapter 2). It also cuts the conversations into jobs. |
| `notes.py` | Writes all notes of each character of KOTOR II, with the line, the line before, and the kind of the note. It marks copies, combat shouts and lines from visions. |
| `film.py` | Turns recordings into ordinary sound files, and makes one mp4 with its `listen.json` for each job. The film has the sound of every recording, a pause of a second with a short tone between two recordings, and a plain picture. The picture shows the name of the scene, the number of the line, its words with their numbers in large letters, and a running clock that begins at 0 for each recording. Take the function from `lines.py` that opens the unusual sound files of the games. |
| `state.py` | Holds the state of every job and says what to start next (chapter 5) |
| `brief.py` | Writes the briefs of a job into its folder, with all paths, the tasks of the directors and `before.md` |
| `viewer.py` | Compares the answers of the silent viewer with the scene |
| `plant.py` | Places one known mistake into the copy of a scene that the critics read, and takes its report out again (chapter 6) |
| `merge_moves.py` | Carries out the patch of the librarian and checks the changed scenes again |
| `copy_lines.py` | Copies the finished direction to the later versions of a conversation |
| `export_faces.py` | Turns the faces into line files that the engine plays today |
| `page.py` | Makes a page with the scenes, the notes and the sound for the owner |

The programs do not depend on each other, so let several children write them at the same time. Test each program yourself.

The words need their times. `lines.py` measures the recordings, and it uses only the processor on a Mac. Do not wait for all 27,321 of them. Measure those that the hearing test and the pilot need, and let the rest run beside the later steps, beginning with KOTOR II. It can start at any row with `--from` and stop after `--count`, so several processes can share the work. Ask the owner first whether the other computer has done this already. It has a graphics card and needs much less time.

Look at the facts of five scenes yourself, next to the game data, before you go on. Every fault in the facts is repeated in a thousand scenes.

### Step 2. Tests of the agents

A model that accepts a film does not always hear it. Test Neon on this Mac before you trust it. Neon can open an mp4 with its sound alone, when it asks for the content layer `audio`. The first hearing depends on this. Tests 2 to 5 can run at the same time.

1. Start one child with a very small task. Check that it can read a file from `~/kjk-scenes` and write one.
2. Let one child start three helpers with its own tool for subagents, which is `invoke_subagent` in Antigravity. Each helper writes the time at which it begins and ends. Check that they really worked at the same time.
3. Give an agent 30 recordings without the text. It must write down what is said. At least 27 must be right.
4. Give it 20 recordings, 5 of them with a wrong text. It must find at least 4 of these, and name at most 1 good one.
5. Give it 60 recordings of KOTOR II whose notes name a feeling, and hide the notes. Give the same lines to an agent that only reads the text. `moods.py score` compares the answers with the notes. The listener must be nearer than the reader.

When a test of the hearing fails, change the form of the films and try once more. When it fails again, stop and tell the owner. When test 2 fails, start the helpers of each scene yourself, as chapter 5 says.

### Step 3. Sheets

The sheets decide how good everything else becomes. Take your time here.

- **Story and places.** Two agents for the timeline of each game, and one agent for each area. The agent for an area also writes five sentences about each speaker there who has no sheet of their own. These can start at once.
- **Characters.** One agent for each companion, each main opponent, and each other speaker with at least 60 voiced lines. A critic reads each sheet, and the first agent improves it.
- **The blind test.** For each character with at least 90 notes, keep every fifth conversation with notes away from the agent that writes the sheet. Keep whole conversations away and not single lines, because neighbours tell too much. Then let one agent guess the acting of the hidden lines from the sheet, the text and the recording, and another one from the text and the recording alone. The sheet is good when the first one comes nearer to the hidden notes. Otherwise, repair it. Add the hidden notes afterwards.
- **The line-up.** Give one agent the sheets of all main characters without their names, and ten moments, such as bad news, a lie, an insult or a gift. It writes how each one takes each moment. When two of them react alike, both sheets go back.
- **Pairs.** One sheet for each pair that shares at least three scenes.

Write `sheets/limits.json` from the sheets, and run `facts.py` again.

These characters have the most notes. The numbers count recordings.

| Character | Lines with a note | All lines |
|---|---|---|
| Kreia, also as Darth Traya | 563 | 1,809 |
| Atton | 383 | 1,140 |
| Mira | 213 | 513 |
| Handmaiden | 156 | 560 |
| Visas | 148 | 405 |
| Disciple | 139 | 471 |
| Bao-Dur | 130 | 478 |
| G0-T0 | 121 | 365 |
| Mandalore | 115 | 399 |
| HK-47 | 106 | 532 |
| Vrook | 101 | 220 |
| Atris | 97 | 236 |
| Zez-Kai Ell | 66 | 189 |
| Sion | 57 | 188 |
| Kavar | 54 | 227 |

KOTOR has no such notes. Its 1,273 comments in another field mostly explain when a line is said. Direct KOTOR II first, because it teaches the team what the writers wanted from a scene. HK-47, T3-M4, Vrook and Canderous, who is Mandalore in KOTOR II, are in both games. Use their notes for KOTOR as well, but they are five years younger there, and they have lived through less.

Read the sheets of all main characters yourself.

### Step 4. Pilot

Choose 12 scenes with about 300 lines, eight from KOTOR II and four from KOTOR. Take a quiet confession, an argument, a comic scene, a threat, a scene with three or more people, a droid, an alien without a human face, a merchant to whom the player returns after each question, a scene on the ship, a scene with a crowd, a death, and a few lines of passers-by. One of them needs a staging note that the original game does not show. One needs lines without a recording. One needs a companion who can be absent. One of them should exist only in TSLRCM.

The pilot tests the whole machine. So use all three sizes of teams, and let the librarian and the audience work as well. Then make these comparisons and measurements. The first two can run beside the pilot.

- Direct four of the scenes with a full team and also with a middle team. Let the owner choose without knowing which is which. When nobody sees a difference, all jobs except the important scenes get the middle team. That saves about a quarter of the time.
- Direct one conversation of 60 to 80 lines as one job and also as three jobs. Compare the last third of both.
- Let one agent watch two of the official GTA VI videos, *Trailer 2* and *An Extended Look*, which Rockstar offers for download at <https://www.rockstargames.com/VI/media/videos>. Then it reads the printed scenes of the pilot. It names what the people there do that nobody does in our scenes, and what looks older than those videos.
- Read `log.md` of each job. Write down how long each step takes, how long the leaders wait for places, how many jobs fail, and how much space a job needs. Work out from this how long the whole production will take.

Then make one page for the owner with `page.py`. For each scene, show the idea, the printed scene beside the text and the notes, and the recordings to listen to. Show the answers of the silent viewer, the first catalogue, the sheet of Kreia or Atton, and the new estimate for the whole production. Play the faces in the engine, and put a short film of two scenes on the page, when that works on this Mac. Keep the page on this Mac.

**Stop here and wait for the owner.** This is the only planned stop. Improve all four files with what the owner says before you go on. While you wait, let the listeners hear the recordings of the next jobs, when the owner has agreed to it. Their reports do not depend on the answer.

### Step 5. All scenes

Begin with KOTOR II. Take the companions and the main story first, in the order of the story, so that the directors of later scenes know the earlier ones from `before.md`. Then take the other conversations by place. KOTOR follows in the same order. The owner can use the most important scenes after the first part, while the rest is still in work. Never let two jobs with the same main character run at the same time when one of them follows directly on the other.

**There are no waves.** When a job is finished, the next one begins. After every 40 finished jobs, do this beside the running work.

1. Let the librarian compare the new movements with the catalogue. `merge_moves.py` carries out the patch and checks the changed scenes.
2. Let the audience compare ten scenes with ten of the pilot.
3. Look at the numbers in chapter 6. When they are bad, start no new jobs until you know why. Let the running ones finish.
4. Write the new list of movements that are used too often. It counts for all jobs that start from now on.
5. Read one finished scene completely yourself, chosen by chance.
6. Tell the owner in a few plain sentences how many lines are finished, what went wrong, and which of the new scenes is the best.

### Step 6. Last review

These agents read the printed scenes and not the JSON. All of them can work at the same time.

- One agent for each main character reads all scenes of this character in the order of the story. It looks for repetitions, contradictions, motifs that lead nowhere, and a growth that is missing.
- One agent for each area reads all its scenes, so that ten passers-by do not all lean on the same wall.
- One agent reads the whole catalogue and joins the last copies.
- A program finds the 300 lines with the lowest `sure` in each game. Three agents choose the 100 of them that need it most, and a new team directs their scenes again.

## 5. How to run thousands of agents quickly

### How long it takes

**Expect about 75 hours of directing for both games**, which is about three days without a break. The number comes from two trials with the same scene of 21 lines and from a simulation of all 1,254 jobs with at most 16 agents at the same time. The first trial took 38 minutes and the second one took 34 minutes, both with a full team. The table shows how long each step took on average, until its last agent was ready.

| Step of a full team | Agents | Minutes |
|---|---|---|
| Read everything | 1 | 1.1 |
| Three pitches (only in the second trial) | 3 | 2.7 |
| Choose and write the treatment | 1 | 1.8 |
| Body | 1 | 6.3 |
| Face and camera | 2 | 6.6 |
| Join, check and print | 1 | 1.3 |
| Two critics and the silent viewer | 3 | 7.3 |
| Repair and check again | 1 | 4.7 |

| What changes | Hours |
|---|---|
| As planned, with about 510 full teams | 75 |
| Full teams for every scene except the small ones | 89 |
| Full teams only for the most important scenes | 65 |
| Neon answers 30% slower than in the trials | 96 |
| At most 12 agents at the same time | 99 |
| At most 24 agents at the same time | 49 |

- **The number leaves out a lot.** It does not contain the tools, the films, the times of the words, the character sheets, the pilot, the review by the owner, repeated jobs and the last review.
- **It rests on one scene.** With 21 lines, this scene is about as long as the average job. A middle team has not been tried yet. The simulation gives its specialist 12.5 minutes for all three parts, and the total would be 70 hours with 8 minutes and 77 hours with 17 minutes. Nobody has run 16 agents at the same time yet, and nobody knows where the limits of the account are. Work the number out again from the `log.md` files of the pilot, and tell the owner the new one before the full run begins.
- **A faster computer hardly helps the agents.** In the second trial, a leader and its helpers used 14 seconds of processor time in 15 minutes. The rest was waiting for the servers of the model. The processor and the graphics card only matter for the films and for the times of the words.

### What makes it quick

- **Nothing waits for everything.** A job moves on as soon as its next step can begin, and no job waits for the end of a wave.
- **The hearing runs ahead.** Listeners need nothing but the films, so their reports are always ready before a job begins. Start one listening leader for about 12 jobs.
- **Agents read at the same time and write once.** In a trial, reading took 23 of 267 seconds, and thinking and writing took nearly all of the rest. So a brief that asks for less text saves time, and faster files do not. A limit of words costs time, because an agent then shortens its text three or four times.
- **Programs do what programs can do.** Nobody writes a value that `join.py` fills in, and nobody directs a line of a copied conversation again.
- **The most important scenes come first.** The owner gets something useful long before the end.

### The places

**No more than 16 agents may work at the same time**, because the owner uses this computer and the same account for other agents too. A scene leader who waits for its helpers does not count. `places.py` keeps the limit. Each leader asks for its places before each step. The same command gives back the places of the step before. `places.py` lets the oldest request go first.

- Start with 2 scene leaders. Add 2 after every 6 jobs without a fault, up to 10. In the simulation, 12 leaders saved only one more hour.
- Look at `places.py state.db list` from time to time. When nobody waits for places and fewer than 14 are taken, start one more leader. When three or more leaders wait, you have too many.
- `places.py state.db cap 8` lowers the limit at once. Use it when the memory gets short, when the provider reports too many requests, or when the owner needs the computer.
- The MacBook has 12 processor cores and 24 GB of memory. In the trial, the helpers worked inside the process of their leader, which then used about 0.4 GB. On a Mac, free memory says little. Look at `memory_pressure` and at `sysctl vm.swapusage`, and lower the limit when the swap grows.

### The state

**The state lies in a program and not in your memory.** `state.py` keeps one row for each job in SQLite. A row holds the state (`waiting`, `ready`, `running`, `done`, `failed`), the size of the team, the step from `log.md`, the number of the child, the time of the start, a digest of the inputs, and the number of tries. `state.py next 5` gives you the next five jobs with the paths of their briefs. `state.py finish <job>` checks the files of the job and sets the state. When a sheet or a fact changes later, the program names the finished scenes that used it, and you decide whether they need new work.

- **Starting a scene leader.** In T3 Code, call `orchestrator_capabilities` once, because it shows the name of the provider on this Mac. Then start each leader with `delegate_task`, `mode: "async"`, the provider Antigravity, the model `gemini-4-neon` and the `thought_level`. The task is one sentence with the path of its brief. Write the number of the child into the state at once. When you run in Antigravity yourself, use its own subagents with the same model.
- **Waiting.** Do not ask the leaders how they are. T3 Code wakes you when one finishes. Then run `state.py finish`, and start the next job.
- **When a leader cannot start helpers.** Start the helpers yourself, step by step, with the same briefs. This is slower, so tell the owner.
- **Never accept a result because its child says `done`.** `state.py finish` looks for every file of the job, runs the checking program on every scene, and compares the number of lines with the facts.

### Faults

- **Faults of the provider.** A limit, a lost connection or a child that ends without an answer is not a fault of the job. Set the job back to `ready` without counting it, run `places.py state.db give JOB`, and wait longer after each one. A new leader continues with the files that are there already. When Neon reaches its limit, wait until it ends. Do not use another model for a child without asking the owner.
- **Faults of the work.** Give the job to a new leader once, with the list of what was wrong. When it fails again, write down why and go on with the next job.
- **Your own memory.** You will forget most of this talk several times. Keep `lead_notes.md` with at most 150 lines, with decisions, habits of the agents and what the owner said. After every break, read this file, `lead_notes.md` and `state.py summary`. Do not read whole scene files, except in the pilot and for the one scene after every 40 jobs.
- **The Mac.** Ask the owner to keep it on its charger with the lid open. Run `caffeinate -ims` in the background, and write down its process number so that you can end it later.
- **The drive.** Look at the free space after every 40 jobs. The Mac had about 63 GB free on 25 December 2026. T3 Code keeps a record of every child, so look at the size of its data too. Delete the films of a job when its scenes are finished. Stop and tell the owner when less than 20 GB is free. A full drive has already stopped T3 Code once on the owner's other computer.

## 6. How to notice that the quality drops

A production like this does not fail with a crash. It gets a little duller with every hundred scenes. In earlier work on this project, Neon also reported faults that were not there, and repeated one reason for many different scenes. So measure these things after every 40 jobs, and compare them with the pilot.

| What to measure | What is wrong when it changes |
|---|---|
| How many scenes pass the checking program at the first try | The briefs or the facts |
| How often two listeners name the same feeling and the same stressed words. Let a second listener hear every tenth job for this. In the trial, the strongest feeling was the same in 18 of 22 recordings. | The films or the hearing |
| How near the first hearing comes to the hidden notes, on 20 recordings of KOTOR II that no listener has heard before. Use such recordings during the work on KOTOR too. | The hearing |
| How many mistakes the critics find that you put there. Let a program place one known mistake into the copy that the critics of every tenth scene read. The silent viewer gets the scene without it. The program takes the mistake and its report out again before the leader sees the list. | The critics agree with everything |
| How many faults the leaders refuse as wrong, from `refused.md` | The critics invent faults, or the leaders do not listen |
| How often the silent viewer finds the turn, the leader and the right description | The movement does not tell the story |
| How often the audience prefers the new scenes to the pilot | Everything together |
| How many faults lie in the last quarter of a job, compared with its first quarter | The jobs are too long |
| How often the pitch from each of the five tasks is chosen | A task that never wins, or always wins, makes the scenes alike |
| The share of `still`, `small` and `large` lines | The directors do too much or too little |
| The share of lines with `smirk`, `contempt` or the way `mocks`. It should stay under one in ten. | The mouth that rises on one side becomes a gimmick, which the owner does not want |
| How many of all movements the ten most common ones make up | The scenes begin to look alike |

When a number gets clearly worse than in the pilot, start no new jobs. Find the reason in three bad scenes, repair the brief or the program, and direct one job again to see whether it helped. Tell the owner when it did not.

## 7. When it is finished

The production is finished when all of this is true.

1. Every voiced line of both games with their mods has a direction, and so has every line without a recording in which something happens. Otherwise it stands in the report with the reason.
2. The checking program accepts every scene file.
3. Every note of the writers is used, or left out with a reason that CRAFT.md allows.
4. Every scene has been through its critics, and every fault is repaired or stands in `refused.md` with a reason.
5. Every movement in the scenes stands in the catalogue, and no two entries describe the same movement.
6. The catalogue is sorted by how many lines need each movement, so that the owner knows what to record or animate first.
7. The report names the 50 best scenes, the scenes with the most doubts, the lines in which the voice and the note disagree, all open questions, and what the engine has to learn first.
