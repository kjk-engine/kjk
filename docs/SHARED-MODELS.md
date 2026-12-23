# Shared models

A shared model is one file that many rooms show. A remastered ship or house is made once, and each room says where it stands. A change to the file then reaches every room. The code is `crates/game/src/shared_model.rs` and `crates/game/src/replacement.rs`. Parts of a shared model may move by themselves, such as a turning head or a blinking lamp. That code is `crates/game/src/moving_parts.rs`.

## The files of a mod

| File | What it is |
|---|---|
| `shared/<name>.glb` | The model. |
| `shared/<name>.toml` | How parts of the model move (see "Moving parts"). It is read only from the mod that the model comes from. |
| `rooms/<room>.toml` | Where models stand in a room. It follows the rules of the room's own file, `rooms/<room>.glb`, and is read after it. |
| `rooms/<room>/<part>.toml` | The same as a part of the room. It follows the rules of `rooms/<room>/<part>.glb`. |
| `rooms/light/<light>.klm` and `<light>.dir.png` | The baked light picture of one placement (see below). |

For each file, the last mod in the load order that has one wins. The model and the room's file may come from two mods. A mod for both KOTOR games says `game = ["k1", "tsl"]` in its `mod.toml`.

## Placing a model

```toml
# rooms/m17ab_00c.toml
hide = [0, 1, 2]             # the room's own meshes that are not drawn

[[place]]
model = "ebon-hawk"          # shared/ebon-hawk.glb
at = [0.48, -5.10, 0.27]     # metres, in the room's own space
turn = -123.5                # degrees about the vertical axis, counterclockwise from above
light = "m17ab_00c_lm0"      # the light picture of this placement
```

| Key | What it does |
|---|---|
| `hide` | The numbers of the room's own meshes to leave out. `kjk export-room` gives each mesh's number as `kjk_index`. |
| `model` | The name of the shared file. |
| `at` | Where the model's origin stands, in metres in the room's own space. This is the space that `kjk export-room` writes. |
| `turn` | How far the model is turned, in degrees. 0 when it is left out. |
| `size` | How large the model is here, times its own size. One number for all directions, from 0.05 to 20, and 1 when it is left out. |
| `hide` | The names of the model's meshes that this copy does not have, such as `["cloth"]`. Their lighter versions go with them. The light bake does not see them either, so they leave no shadow. |
| `still` | `true` for a broken machine. None of the model's parts moves here, and its blinking lamps are dark. |
| `moves` | What is changed of the model's movements here (see "Moving parts"). |
| `light` | The name of the light picture that the model's lit meshes show here. |
| `light_rect` | The placement's rectangle of its light picture: left, top, width and height, from 0 to 1. Several placements can then share one picture. The whole picture when it is left out. |
| `alpha` | How opaque meshes of the model are here, by their names, from 0 to 1, such as `{ glass = 0.6 }`. A mesh that is not named is opaque. |
| `solid` | At the top of the file. The same as `kjk_solid` in a `.glb`: the file is drawn without a bake too, without its new light pictures. |
| `unbaked` | At the top of the file. The same as `kjk_unbaked` in a `.glb`: the file is drawn only without a bake. |

A room can have any number of `[[place]]` tables. All of a file's placements together may hold at most 2,000,000 triangles.

## The model's file

- Its points are in the model's own space, in metres, with Z up.
- A mesh that takes baked light has a material named `texture|light`, and its second texture coordinates are its light layout. Each placement puts the name of its own light picture in place of the word after the bar. A mesh whose material is named `texture|` takes no light picture.
- Lighter versions for the distance are meshes with `kjk_lod`, as in a room's `.glb`. Every placement gets them.
- A mesh needs no `kjk_add` and no `template`. A shared model takes no settings from the room's own meshes. It hangs under the room's first node, so it never moves with an animation.
- A `kjk_index` is refused, because only a room's file can replace one of the room's meshes.

## The size

`size` makes the whole model larger or smaller about its origin, which stands at `at`.

- **The light picture.** The placement uses the model's own light layout and a picture of its own, as every placement does. `kjk detail-bake` picks the number of pixels of a new light picture from the real size of its surfaces, so the light of a larger copy is as fine as that of the others. A light picture of the original room, or a `light_rect`, keeps its pixels. They are stretched over the larger model.
- **Lighter versions.** The `error_m` of each lighter version grows with the size. A copy of twice the size therefore changes to its lighter version at twice the distance, and the change stays as hard to see.
- **Textures.** The model's own texture grows with it. The close-up layers of a built material (`[[built]]`) lie along the world's axes, so they keep their real size.
- **Moving parts.** Pivots and slides grow with the size. Angles, and the time that a movement takes, stay the same.
- **Cloth.** Cloth that moves in the wind moves further by the same factor.

## Moving parts

`shared/<name>.toml` stands beside `shared/<name>.glb` in the same mod. It holds one `[[move]]` table for each part that moves.

```toml
# shared/vaporator.toml
[[move]]
name = "head"
meshes = ["head", "head-rim"]
kind = "turn"
pivot = [0.0, 0.0, 2.1]
axis = [0.0, 0.0, 1.0]
speed = 12.0

[[move]]
name = "vane"
meshes = ["vane"]
on = "head"
kind = "swing"
pivot = [0.3, 0.0, 2.2]
axis = [0.0, 1.0, 0.0]
from = -15.0
to = 25.0
speed = 8.0
pause = 1.5

[[move]]
name = "piston"
meshes = ["piston"]
kind = "slide"
from = [0.0, 0.0, 0.0]
to = [0.0, 0.0, 0.25]
speed = 0.1

[[move]]
name = "lamp"
meshes = ["lamp-lit"]
kind = "blink"
lit = 0.4
dark = 2.0
```

| Key | Used by | What it does |
|---|---|---|
| `name` | all | The movement's name. Placements and `on` use it. |
| `meshes` | all | The meshes of the `.glb` that move together, by their names. A mesh belongs to one movement only. Its lighter versions follow it and are not named. |
| `kind` | all | `turn` goes round and round. `swing` goes back and forth between two angles. `slide` goes back and forth between two places. `blink` shows and hides a lamp. |
| `on` | all | The name of the movement that carries this part. The vane above rides on the head. |
| `pivot` | turn, swing | A point on the axis, in metres in the model's own space. |
| `axis` | turn, swing | The direction of the axis. Its length does not matter. |
| `from`, `to` | swing, slide | The two ends, counted from the place where the part rests in the `.glb`. A swing takes degrees. A slide takes `[x, y, z]` in metres. |
| `speed` | turn, swing, slide | Degrees a second, or metres a second for a slide. A turn runs counterclockwise when its axis points at the viewer, and a speed under 0 turns it the other way. A swing and a slide start and stop softly, and `speed` is their average. |
| `step` | turn | The part stops each time it has turned by this many degrees, and it starts and stops softly. It never stops when `step` is left out. |
| `pause` | turn, swing, slide | How many seconds the part stands at each end, or after each `step`. 0 when it is left out. |
| `offset` | all | How many seconds this movement is ahead of the model's other movements. 0 when it is left out. |
| `lit`, `dark` | blink | How many seconds the lamp is on, and how many seconds it is off. |

A `blink` hides its meshes while the lamp is dark. The mesh is therefore the glowing part alone, such as a shell a millimetre over a dark lamp that belongs to the body.

A placement can change the movements by their names:

```toml
[[place]]
model = "vaporator"
at = [4.0, 1.0, 0.0]
[place.moves.head]
speed = 0.5      # times the model's speed, pauses included
offset = 3.0     # more seconds ahead

[[place]]
model = "vaporator"
at = [9.0, 1.0, 0.0]
still = true     # nothing of this one moves
```

`off = true` in such a table stops that one movement. The part then stays where it rests in the `.glb`, but it still rides on the movement that carries it. A lamp whose blinking is off is dark.

**Copies never move in step.** Each placement is ahead of the clock by up to 1,024 seconds, which the game works out from `at`. The movements of one placement keep their time to each other.

**The light.** A moving mesh with the material `texture|light` keeps the baked light of its resting place, and that light turns with the part. A moving mesh with the material `texture|` takes the light that characters get, which stays where it is while the part turns. Use `texture|` for a part that turns or swings out in the open.

**Shadows.** The light bake sees a moving part where it rests. The shadow that it bakes on the ground does not move. A moving part casts no traced shadow. Choose parts where neither shows, such as a round head.

**Drawing only.** The simulation, the collision and saved games do not know of the movement. In a co-op game the parts of the same machine may stand differently on two computers.

**Cost.** Once a frame, one system works out where each part stands and writes it in a short list for the graphics card, 96 bytes for each moving mesh. The vertex shader moves the part. It also writes the part's movement for temporal anti-aliasing and the upscalers. An area where nothing moves runs none of this. At most 512 moving meshes move at once, and any more stand still.

## The light picture

A name that no mesh of the original room has is a new light picture. `kjk detail-bake` bakes one for each such name, with the model standing in its place. As in every room file, a new light picture needs a bake: without one, the room's own file is left out and the room is drawn as KOTOR's. A placement that takes over a light picture of the original room, as in the example above, is drawn under plain Enhanced lighting as well.

The bake's folder (`bakes/<module>/`) counts whole, from the last mod that has one. A mod that adds a model to an area whose bake belongs to another mod therefore holds its own light pictures in `rooms/light/`. Under any bake of the area, a picture there comes before the bake's picture of the same name.

## When a file is missing or changes

If a shared file is missing or does not read, or if a movement names a mesh that the model does not have, the whole room file is left out, its `hide` list too. The room's original meshes are then drawn, and the log says which file is missing. A key that kjk does not know has the same effect.

The shared files, the room files and the light pictures are watched together with the room replacements. When one of them is saved while an area is open in kjk Studio, the area is drawn again.

## Limits

- A placement turns only about the vertical axis.
- Each placement has its own copy of the points in graphics memory. kjk merges the still meshes of a room by their material and keeps their points in the room's space. Textures are shared.
- A shared model is drawn only. What the player walks on and bumps into comes from the area's own files (`areas/<module>.toml`).
