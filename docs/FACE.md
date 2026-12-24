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
rig.show(Emotion::Smile, 1.0, Fade::default());
rig.clear(0.35);
```

A `Fade` has the seconds to rise, to hold and to fall. A control always moves
on from the strength it has, so the face does not jump. The expressions are
`smile`, `happy`, `sad`, `angry`, `afraid`, `surprised`, `disgusted`,
`contempt` and `pain`. While the character speaks, an expression opens the
mouth half as much and presses the lips a quarter as much.

## Trying it in Studio

`kjk-studio character` has these commands. They also work through the agent
link, which gives what they answer in `live.json` under `messages`.

| Command | What it does |
|---|---|
| `face control NAME 0..1 [SECONDS]` | Sets a control. Without seconds it stays. |
| `face emotion NAME [0..1] [SECONDS]` | Shows an expression. |
| `face clear` | Lets go of all controls and of the expression. |
| `face life on` or `face life off` | Turns blinking and small eye movements on or off. |
| `face blink N`, `face saccades N`, `face lids N` | Scales them, in place of the settings in `models/<head>.toml`. |
| `face list` | Names the controls of this head and the expressions. |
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

The tests are `face_split` (packing) and `face_rig` (`--features rig`).
