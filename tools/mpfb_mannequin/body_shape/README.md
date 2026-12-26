# Body sliders

This folder makes the body sliders of the MHR characters. The exporter `../export_mhr_to_kjk_studio.py` reads the result and writes it into the slider bank of the mod.

## How the shapes are made

`shape_space.py` fits Google's GNM Body v4 onto our two base bodies, and carries its 100 body modes over to them. It adds the 20 body modes of MHR v1.2.2. Together they describe how real scanned people differ from each other.

`measures.py` measures a body with about 38 tape lines and points, for example the waist, the calf and the shoulder width.

`sliders.py` asks for a goal, for example "9 cm more waist". It then finds the most ordinary real change of shape that reaches the goal while the other measures stay the same. The change is limited to its own region with soft edges. The base bodies do not change.

`cloth.py` moves the underwear with the skin and keeps the distance between them.

`bank.py` holds the list of sliders with their names and groups.

## Commands

Run them with the Python of `../work_mpfb/head_sources/venv`, from this folder. Set `PYTHONUTF8=1`.

| Command | What it does |
|---|---|
| `python shape_space.py` | Makes the shape space. It is needed once, or after a base body changes. |
| `python sliders.py [female or male]` | Makes the sliders, the underwear and the neck ring file for one or both genders. |
| `python checks.py female 200` | Checks every slider end, five stacks and 200 random bodies in the bind pose. |
| `python posed.py female <mod folder> 200` | Checks the same bodies in 13 poses from the game's own clips. |
| `python check_bank.py female <mod folder>` | Checks the joint tables of a version 2 bank against the exported model. |
| `python ranges.py female 20000` | Compares every slider end with 20,000 bodies sampled from the shape space. |
| `python stretch_map.py female out.npz` | Writes the stretch of the skin as colours. `clay.py` draws them. |
| `python posed_clay.py female <mod folder> out.npz` | Writes the stacked sliders in 6 poses with moved joints and corrections. `clay.py` draws them. |
| `python pictures.py <work folder> female stacks` | Takes Studio pictures. The other sets are `ends` and `poses`. |

The exporter writes version 1 of the bank by default. Set `MHR_BANK_VERSION=2` for version 2.

## Reading a version 2 bank

The file has the layout of version 1 up to the end of the channels. After that come a `u32` length and a JSON text.

- `sliders`: Every slider runs from -1 to 1 and starts at 0. A negative value uses the channel in `neg` with the weight `-value`. A positive value uses the channel in `pos` with the weight `value`. The body type slider has only one end, so its range is 0 to 1 for the female and -1 to 0 for the male.
- `corrections`: Each entry names a channel and the two channels that it belongs to. Its weight is the product of the weights of those two channels. These channels stop two sliders from filling the same place twice. A reader that leaves them out still works, but stacked sliders look swollen.
- `bones`: For each channel, `[model, node, x, y, z]` is the change of the node's translation in metres, in the space of its parent. Multiply it by the weight of the channel and add it to the resting translation. Do the same in every pose. Children follow their parent, so they are listed only if they move differently.
- `bind`: For each channel, `[model, node, x, y, z]` is how far the bone moves in the space of the mesh. The vertices have already moved with the channel, so the skin needs this as well. The new inverse bind matrix is the old one times a translation by minus the sum of these movements.

A reader must use `bones` and `bind` together. With only one of them the arms and legs come loose from their joints.

Limb lengths never change, so the feet and hands stay where the clips put them. Height is a uniform scale of the whole character, as before. The height channels only make the head 3.5 percent smaller on the tallest body and 3.5 percent larger on the shortest one.

## The neck ring

`../work_mpfb/hero/body_ring_<gender>.npz` holds the movement of every point of the body for every channel, in metres along the MHR axes.

- `channels`: the names of the channels, with the corrections.
- `move`: channels x 18439 points x 3.
- `base`: the points of the base body.
- `ring`: the 44 points of the neck ring, in the numbering of `base`.
- `joints` and `joint_move`: how far the lower neck, the upper neck and the head joint move for each channel.
