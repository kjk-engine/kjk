# Character reel

These tools film our characters and their equipment in Studio, and cut the films into a reel with sound. Two reels came out of them. The equipment reel shows each design in the original and remade. The character reel shows faces, bodies, clothes, speech, weapons and a fight.

This branch is only for reels. It changes two things in Studio that the game and the normal Studio do not need, so do not merge it into another branch as it is.

- The floor of the plain stage is a dark round pool that fades out, without a grid.
- A head of its own, such as Bastila's, can wear the remade clothes. The plain head of the mod stands in for it.

## Before the first film

1. Build Studio in this checkout with `cargo studio-dev`.
2. Write `places.json` beside this file. Git ignores it. A file in another place works too when `KJK_REEL_PLACES` names it.
3. Use a Python that has `numpy`, `scipy`, `opencv-python` and `pillow`. `ffmpeg` has to be on the path. The titles use the Windows font Bahnschrift.

| Name in `places.json` | What it is |
| --- | --- |
| `work` | Folder for takes, sections and sound. Without it, `kjk-artifacts/character-reel` is used. |
| `equipment` | Data folder of the remade equipment, with `mod_remade`, `masks` and `list.json`. |
| `head` | Mod folder with Bastila's own head. |
| `canderous` | Folder with the finished head of Canderous. Only the equipment reel needs it. |
| `speech` | Folder with the films of the spoken lines, `calm_near.mp4`, `angry.mp4` and `man/proud.mp4`. |
| `studio` | The Studio program, when it is not the one that this checkout builds. |
| `queue` | Optional. The start of a command line that waits for room on the computer, as a list of words. `{gb}` and `{ram}` stand for the memory that a job needs. |

The films contain files, music or voices of the game. They and the data stay out of this repository.

## The character reel

```
python try_people.py f                                 # pictures of the people before the filming
python run.py film women men body_f body_m bastila     # films the shots
python edit.py list                                    # the sections with their times
python run.py edit "opening faces" "bodies speech"     # renders sections beside each other
python edit.py join OUT.mp4                            # makes the sound and joins all sections
```

`edit.py join` keeps an existing `sound.wav` in the work folder. Delete that file after a change of the times.

The sections `wardrobe`, `headgear`, `robes`, `weapons` and `fight` use the takes of the equipment reel.

## The equipment reel

```
python armor.py new old                                # the turning armor
python run.py parts walk robes masks weapons hilt      # the other shots
python run.py parts wallw wallg finale                 # the two walls of pictures, and the fight
python equipment_reel.py part 0 20 20 40 40 58 58 76 76 92 92 104 104 112 112 120 120 142
python equipment_reel.py join OUT.mp4
```

The weapon shots need a prepared mod in `mods/weapons` of the work folder. The script that makes it stays with the private weapon data.

## What each file does

| File | What it does |
| --- | --- |
| `people.py` | The people of the slider shots, with their sliders, looks and clothes. |
| `film.py` | The shots of the character reel. |
| `edit.py` | The order, lengths, titles and sound of the character reel. |
| `plan.py` | The times and designs of the equipment reel. |
| `armor.py`, `parts.py`, `shotlib.py` | The shots of the equipment reel. |
| `equipment_reel.py` | The edit of the equipment reel. |
| `mods.py` | Puts mod folders together from links, so the original data is never changed. |
| `cut.py` | Reads takes, changes between shots, writes titles and saves films. |
| `music.py` | Makes the music and the sounds from numbers. |
| `studio.py`, `lights.json` | Drives Studio without a window, and the light of the reel. |
| `run.py` | Runs several jobs beside each other. |
| `look.py` | One picture of each film on a sheet. |

## Things to know

- KOTOR's walk has few poses for each step and a small jump where it starts again. It looks uneven when the camera hardly moves, so let people stand in long shots, or move the camera and cut often.
- `repro` without `character` answers with the line of the person that Studio shows, with all sliders.
- `face control eyes_closed_l` and `eyes_closed_r` do not close the eyes while a `repro` line comes in every picture. The opening still needs another way.
- Height, weight and muscle look mild at the ends of their normal range. Show the two ends beside each other when the difference has to be clear.
