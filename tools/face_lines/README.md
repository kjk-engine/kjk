# Faces for every voiced line

These tools give the recorded lines of KOTOR and KOTOR II a performance: the
mouth, the head, the eyes and the feeling. Nobody has to write a script for a
line. [docs/FACE.md](../../docs/FACE.md) describes the line files that they
make, and the crate `face_act` turns a line file into movement while the game
runs.

The output holds text and timings of the game's recordings. It belongs into a
mod for your own copy of the game and never into this repository.

## The steps

| Step | Tool | What it does |
|---|---|---|
| 1 | `games.py` | Lists every recording that a conversation uses, with its speaker, its text, the line before it and the direction that the writer left. KOTOR has 12,556 of them, and KOTOR II has 14,117. |
| 2 | `lines.py` | Listens to each recording and writes a line file: the sounds and words with their times, the loudness, the pitch and the laughs. |
| 3 | `moods.py ask` | Writes batches of about 120 lines and a task text for agents. |
| 4 | Agents | Read a batch each and say how every part of a line is meant. |
| 5 | `moods.py read` | Checks the answers and puts them into the line files. |
| 6 | `check.py` | Performs every line without a picture and lists the ones that lie outside the limits. |
| 7 | `pack.py` | Writes the finished lines into a mod. |

This is a whole run for one game.

```
cargo build -p face_act
python games.py "C:/Games/swkotor" k1.jsonl
python lines.py k1.jsonl lines
python moods.py ask k1.jsonl lines room
    (agents answer each room/batch_NN.txt with room/answer_NN.txt, as room/task.md says)
python moods.py read lines room
python check.py lines --out report.json
python pack.py lines my_mod
```

`python laughs.py k1.jsonl lines` finds only the laughs again, in line files that
exist already.

A step can be repeated. `lines.py` keeps the `moods` and the `acting` of a line
that has a file already, so a line with a script written by hand stays as it is.

## Words and their sounds

`words.py` turns the text of a line into the words that the actor says, and each
word into sounds.

- It takes the notes of the writer out, and also noises such as `*sigh*`.
- It reads numbers aloud. "3000" is "three thousand", and "HK-47" is two words.
  When a number can be said in several ways, it gives all of them.
- A stammer is the beginning of the word that follows, so "N-nothing" begins with
  an N. "One-on-one" and "Ha-ha" are no stammer.
- `words.txt` has the sounds of about 630 names and noises that the dictionary
  does not know. Two actors often say the same name differently, so a word can have
  several ways there. `speech.py` keeps the one that fits the recording best.

`python words.py "the text"` prints the words of a text with their sounds. Add a
new name to `words.txt` when a line fits its text badly. `fits` in the line file
says how well it fits, and 0 is perfect.

Every number counts as a word. When a rule for words changes, the numbers of the
words in a line can change too. `lines.py` then moves the `moods` of the line to
the new numbers. The directed scenes have numbers of their own, and
[renumber.py](../scene_direction/renumber.py) moves those.

## What the agents get

An agent cannot hear the recording. The batch tells it for each phrase how loud,
how high and how quick the phrase is, compared with the other lines of the same
speaker. It also has the text, the line before it, and the direction of the
writer. Many lines of KOTOR II have such a direction, for example "[angry]".

`moods.py score` tests the answers. Make the batches with `--hide`, which leaves
out the directions, and compare the answers with the directions afterwards. Two
rooms with answers of different agents also show how often the agents agree.

## What it needs

`requirements.txt` lists the Python packages. `ffmpeg` has to be on the path,
because many recordings of the games are MP3 files. The first run of `lines.py`
downloads the speech network
[charsiu](https://github.com/lingjzhu/charsiu) (MIT license, about 720 MB) and
the sound network
[Audio Spectrogram Transformer](https://github.com/YuanGongND/ast) (BSD license,
about 350 MB), which hears the laughs. Both run on the processor, and a graphics
card makes them faster.
