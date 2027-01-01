# Hero characters

This plan describes the new character system. It turns the current mannequins into customizable, photorealistic characters that work with KOTOR, Jedi Academy and Unreal animations.

Read these documents with it.
- `docs/CHARACTER-CREATION-CHECKLIST.md` lists the known pitfalls. Every part of this plan must close the items that belong to it, and an item is ticked only after it was checked in code, geometry or pictures.
- `docs/CHARACTER-SYSTEM-PLAN.md` holds the hard rules. The most important ones are no MetaHuman or other Unreal EULA assets, KOTOR bone names, and at most 4 bones per vertex.
- `docs/CHARACTER-REMASTER-FAST-PLAYBOOK.md` on the branch `docs/character-remaster-playbook-and-tools` holds lessons from the first Bastila remaster.

## Goal

- The heads and bodies look like real people, close up and at a distance.
- Every slider changes one clear thing, never tears the mesh, never stretches a texture, and never leaves the range of real people.
- Faces talk, blink and show emotion in every KOTOR clip, in Jedi Academy clips and through standard face controls.
- Clothes, armor and hair fit every body and head.
- Bastila and other KOTOR characters can be made with the system, and each stays recognizable as the original character.
- A finished character can be used in the game, in Studio, and in other programs through `.glb`.

## Decisions

1. **New heads.** The head is built on Google's GNM Head v4 (Apache 2.0). It is a statistical model of real scanned heads with 253 identity controls and 383 expression controls. It has eyeballs, eyelids, teeth, gums, a tongue and the inside of the mouth. The old MHR heads had none of those.
2. **Kept bodies.** The sculpted MHR bodies stay, because the owner approved them. Only their sliders are rebuilt.
3. **The head stays a separate model.** KOTOR already hangs a head model on the body's `headhook` node. The new head uses the same slot, and its lowest ring of points is identical to the body's neck ring.
4. **Shapes come from statistics.** A slider is a direction in the space of real scans, not a hand-placed bump.
5. **The face moves with bones only.** Shadows, ray tracing and the shared skinning pass ignore morphs. Every face movement therefore runs on bones, and morphs are used only for the shape of the character.
6. **Shape changes are baked for the game.** Studio changes shapes live. The game loads a finished `.mdl`, so a custom character costs nothing extra while playing.

## Names and files

`<p>` is the character prefix. The two base characters are `mpfbf` (female, body `p_bastilaba`, head `p_bastilah`) and `mpfbm` (male, body `p_carthba`, head `p_carthh`). Texture names have at most 16 characters.

### Meshes in the head model

| Node | Content | Texture |
|---|---|---|
| `hd_face` (split parts `hd_face_p1`, `hd_face_p2` and so on) | Skin of the face, ears, scalp and neck, with the nostrils and the inside of the mouth | `<p>_face`, `_n`, `_rm` |
| `hd_eyes` | Both eyeballs as one closed surface each, with the bulge of the cornea | `<p>_eye`, `_n`, `_rm` |
| `hd_eyewet` | The wet line along the lids and the soft shadow under the upper lid | `<p>_wet` |
| `hd_teeth` | Teeth, gums and tongue | `<p>_teeth`, `_n`, `_rm` |
| `hd_lash` | Upper and lower lashes | `<p>_lash` |
| `hd_brow` | Eyebrow hair | `<p>_brow` |
| `hd_hair` and more parts | Head hair | `<p>_hr`, `_n`, `_rm` |
| `hd_beard`, `hd_beardl` | Beard and its loose strands | `<p>_br`, `<p>_brl`, `_n`, `_rm` |

### Eyeball texture layout

The eyeball texture is centred on the pupil. A point of the eyeball that lies at the angle `theta` from the optical axis has the distance `r = 0.5 * (theta / pi)^0.7` from the texture's centre (0.5, 0.5). The direction around the centre is the direction around the optical axis, with the texture's top toward the brow. Both eyes share the texture. The iris edge lies at `theta = 0.514`, which is `r = 0.141`.

### Material keys

Material settings live in the TXI text of the `_rm` texture, like the existing `skin_sss`. These keys are new.

| Key | Meaning |
|---|---|
| `eye_shader 1` | Draws the surface as an eye, with a refracting cornea, iris depth, a dark ring around the iris and a wet highlight |
| `eye_iris_r` | Radius of the iris in the texture, normally 0.141 |
| `eye_pupil` | Pupil size as a share of the iris radius, normally 0.33 |
| `hair_shader 1` | Draws the surface as hair, with two shifted highlights along the strands and light passing through |
| `wet_shader 1` | Draws the surface as a thin film of water |

### Face bones

All bone names of the original heads stay: `f_jaw_g`, `f_um_g`, `f_lmc_g`, `f_rmc_g`, `f_llm_g`, `f_rlm_g`, `f_tonguetip_g`, `f_lbrw_g`, `f_rbrw_g`, `f_mdbrw_g`, `f_llweye_g`, `f_rlweye_g`, `f_lns_g`, `f_rns_g`, `eyela`, `eyera`, `eyellid`, `eyerlid`, `neck_g`, `head_g`, `necklwr_g`. The game's clips, lip sync, blinking and head look keep driving them. They are called driver bones below.

The skin is attached to extra bones named `fx_00`, `fx_01` and so on. They are children of `head_g`. No clip mentions them. The engine computes them each frame from the driver bones with the face file below.

### Face file `models/<head>.kjkface`

A JSON file next to `models/<head>.toml`.

```
{
  "version": 1,
  "drivers": ["f_jaw_g", ...],
  "bones": ["fx_00", ...],
  "follow": [row, ...],
  "controls": ["jaw_open", ...],
  "control": [row, ...],
  "visemes": [[16 rows of control weights]],
  "blink": {"left": "eyes_closed_l", "right": "eyes_closed_r"},
  "limits": [[6 lowest values, 6 highest values], ... one entry for each driver]
}
```

- A driver's state is 6 numbers: its position minus its rest position in metres, then the rotation vector of `rest^-1 * now` in radians. Both are in the node's parent space, as stored in the model file.
- `follow` has 6 rows for each bone and 6 columns for each driver. The product of `follow` and all driver states gives each bone's 6 numbers, with the same meaning. The engine sets the bone to `rest position + offset` and `rest rotation * exp(rotation)`.
- `limits` is optional. Each driver's 6 numbers are held between the lowest and the highest values before `follow` is applied. Stock clips sometimes throw a face bone far out of place, and the limits keep the face whole.
- `controls` are named face controls between 0 and 1. The names are the 68 OpenXR face tracking names. `control` has 6 rows for each bone and one column for each control. Its result is added to the result of `follow`.
- `visemes` gives the control weights of the 16 KOTOR lip shapes. When it is present, lip sync uses these weights and does not move the seven mouth driver bones.

### Slider bank `mpfb_morphs/<p>.mpfbm`, version 2

The file keeps the layout of version 1 (`MPFBM001`) up to and including the channels, with the magic `MPFBM002`. After the channels it has a JSON block: a `u32` length and UTF-8 text.

```
{
  "sliders": [
    {"id": "nose_width", "label": "Nose width", "tab": "face", "group": "Nose",
     "neg": "bipolar:nose_width:neg", "pos": "bipolar:nose_width:pos",
     "min": -1.0, "max": 1.0, "default": 0.0}
  ],
  "shapes": [
    {"id": "bastila", "label": "Bastila", "channel": "shape:bastila", "group": "KOTOR"}
  ],
  "corrections": {"<channel>": ["<channel a>", "<channel b>"], ...},
  "guards": [{"label": "The brow must not cover the eye",
              "rows": [{"base": 0.9, "of": {"<channel>": -0.4, ...}}, ...],
              "add": {"face:lid_fold:neg": 0.3, ...}}],
  "bones": {"<channel>": [["body", "l_uparm_g", dx, dy, dz], ...]},
  "bind": {"<channel>": [["body", "l_uparm_g", dx, dy, dz], ...]},
  "face": {"<channel>": [[row, control column, delta], ...]},
  "face_scale": {"<channel>": k},
  "driver_mix": [[control column, driver column, value], ...],
  "presets": [{"id": "bastila", "label": "Bastila", "values": {...}, "shapes": {"bastila": 1.0}, "look": {...}}]
}
```

- `sliders` is the full list for the Studio panel. Studio holds no list of its own for a version 2 bank. Tabs are `body`, `face`, `skin` and `style`.
- `shapes` are complete faces. Their weights can be mixed, and the sliders are added on top.
- `corrections` fix two sliders that are used together. The weight of a correction channel is the product of the weights of its two channels.
- `guards` keep sliders safe when several of them are used together. A guard has `rows` and `add`. The value of a row is its `base` plus the sum of `of[channel] * weight` over all channels. A guard acts when a row is below 0. Its strength is then the lowest row's distance below 0, and `add[channel] * strength` is added to the weight of each channel in `add`. Studio does this once after it has worked out all weights, and before it moves any points or bones. The first guard lifts the brow when it would cover the eye.
- `bones` gives how far each bone's rest position moves for a channel, in metres, in the node's parent space of the model file. The first item is `body` or `head`.
- `bind` gives the same movement in the space of the skinned mesh. The new inverse bind matrix is the old one times a move by the negative sum. `bones` and `bind` must always be applied together, or the limbs come loose from their joints.
- `face` changes the `control` matrix of the head's `.kjkface` file for a channel, so that the lids still close and the eyes still turn correctly on the changed face.
- `face_scale` is a factor minus 1 for the size of all face movements. The factors of all channels are added.
- `driver_mix` turns face controls into driver columns. After `control` has changed, `follow` is `control @ driver_mix`.
- `tools/mpfb_mannequin/body_shape/README.md` describes the body part of the bank, and `tools/hero_human/head_bank.py` writes the head part and holds a reader.

- `skin_points` says where points of the head model lie in the packed head: three lists of the same length, `ids`, `mesh` (the bank's mesh number) and `vertex`. Hair files name points of the head model by these ids.
- `head_space` holds `hook`, the place of the head model's root on the body. A place `(x, y, z)` in metres on the body, with X to the character's left, Y up and Z forward, is `(-(x - hx), z - hz, y - hy)` in the space of the bank's points.

### Hair file `mpfb_hair/<style>.kjkhair`

`tools/hero_human/hair_bank.py` writes it, and `tools/hero_human/hair_fit.py` holds the same calculation in Python. The file starts with `KJKHAIR1`, a `u32` length and a JSON block. The arrays follow right after the JSON block. Each array entry in the JSON has `at` (the byte where it starts, counted from the first array), `type` (`f4`, `f2`, `u2` or `u4`) and `shape`. All places are in metres on the body.

- `id`, `label`, `gender`, `sources` describe the style. `gender` is the head the style was made on. It fits both.
- `texture` is the name of the pictures: `<texture>`, `<texture>_n`, `<texture>_rm` for the hair, the same names with an `l` before the ending for the thin loose strands, and `<texture>g` for metal fittings.
- `keys` are the style's material keys. `hair_tint` in them is its colour.
- `levels` holds the full mesh and the mesh for a distance. Each has `v`, `n`, `uv`, `f`, `swing` and the shares `bones` of `necklwr_g`, `neck_g` and `head_g`. `parts` lists the ranges of triangles for `hair`, `loose` and `gold`.
- `loose` is drawn with blending and casts no shadow. The other parts are opaque or cut out.
- A beard has `kind` with the value `beard`, and `bone_names` with the names of the head's bones. Each of its levels has `joint` and `weight` in place of `bones`. They hold four bones and their shares for each point, and `joint` counts the bones in `bone_names`. A mesh of the game follows 16 bones at most, so a beard may have more than one part of the same name. The list `joints` of a part names the bones that this part follows.

A hair point on another head is found in three steps.

1. `d[i]` is the place of head point `i` now minus its place on the style's own head. `controls` with `control_rest` and `skin` with `skin_rest` give the points that are needed.
2. `far = share * d[controls]`, and `near = bary * d[skin[tri]]`.
3. The new place is `v + far + near_share * (near - far)`. The array `near` in the file holds `near_share`.

### Packing the head

The head is packed with `kjk mdl pack` without `--preserve-skeleton`, because that option drops the new `fx_` bones. The sidecar lists the stock nodes instead, and the packer copies the stock clips when the `.glb` holds no animations.

## Work packages

| Package | Content | Owner's files |
|---|---|---|
| H1 Head | Head geometry, neck join, bones, face file, sliders, likeness fitting | `tools/hero_human/` |
| H2 Face engine | Face file at runtime, more than 16 face bones, lip sync, blinking, eye movement | `crates/odyssey_mdl`, `crates/game/src/{face_rig,speech,model_file}.rs` |
| H3 Shaders | Eye, wet line, hair and lash shaders, better skin | `crates/game_render/src/odyssey*.wesl`, `crates/game/src/material_maps.rs` |
| H4 Body sliders | Body sliders from scan statistics, bones that follow | `tools/mpfb_mannequin/export_mhr_to_kjk_studio.py` and new files beside it |
| H5 Textures | Photoreal face skin in the head's texture layout, with eyes, teeth, lashes and brows | `tools/hero_human/textures/` |
| H6 Studio | Version 2 banks, slider panel from data, presets, mixing, random faces, bake for the game | `crates/kjk_studio/src/mpfb.rs` and new files beside it |
| H7 Fitting | Clothes, armor and hair that fit every shape | `crates/character_gen/src/equip.rs` and new files beside it |
| H8 Hair | Hair for Bastila, Carth and the base characters | data and `tools/hero_human/hair/` |
| H9 Characters | Bastila, Carth and more KOTOR characters as presets | data and `tools/hero_human/characters/` |

## Checks before a part counts as done

- No flipped triangle and no opening at the neck, eyelids or lips, at every slider's end and in 200 random characters.
- No triangle of the face stretches more than 1.6 times along any direction at the end of a single slider.
- Eyelids touch when closed, for every eye direction and every slider's end.
- Lips touch on B, M and P for every slider's end.
- Teeth, tongue and eyeballs never come through the skin.
- The neck ring of the head equals the neck ring of the body for every body slider.
- Pictures from Studio were looked at from the front, from the side, from three quarters and close up on the eyes and the mouth, at rest and in motion.
