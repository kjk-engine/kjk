# Animations of a mod

This guide is for mods that add animations to characters. A mod can use them for a move of two
characters (`interactions.md`), and for the pose in the seat of a vehicle. A seat can also have
animations of entering and leaving.

An animation is a record of the kind `anim` in a file `records/*.rec.toml`. The mod needs
`records = true` under `[capabilities]`. No module and no script is needed for the animation
itself.

There are two ways to make one.

- The record has the keys of each bone. This needs only a text editor.
- The record names an animation in a model. This is for animations from a modelling program.

`samples/mods/stealth-takedown/records/moves.rec.toml` has two finished animations.

## An animation with keys

```toml
schema = 1

[[records]]
record = "my-mod:anim/salute"
[records.fields]
length_s = 1.5
fade_s = 0.2

[records.fields.bones]
rbicep_g = [
    { at_s = 0.0, points = [0.3, 0.1, -0.9] },
    { at_s = 0.4, points = [0.9, 0.3, 0.1] },
]
rforearm_g = [
    { at_s = 0.0, points = [0.1, 0.4, -0.9] },
    { at_s = 0.4, points = [-0.8, 0.1, 0.6] },
]
head_g = [
    { at_s = 0.0, turn_deg = [0, 0, 0] },
    { at_s = 0.4, turn_deg = [5, 0, 10] },
]
```

| Field | Meaning |
|---|---|
| `length_s` | How long the movement is, in seconds. The most is 600. An animation with keys needs this field. |
| `loops` | With `true` the animation starts again at its end. With `false`, the default, the character stays in the last pose until the move ends or until they leave the seat. |
| `fade_s` | How long the character needs to go from their pose into the animation, and out of it again. The default is 0.25 seconds. The most is 5 seconds. |
| `bones` | The bones that move, by their names. Each has a list of 1 to 1,024 keys in the order of their times. Two keys of a bone cannot have the same time. An animation can move up to 128 bones. |

All other bones keep the pose that the character has. A character with a salute like the one above
keeps standing or walking with their legs.

A key says where the bone is at one moment. Between two keys the bone moves evenly from one to the
other. Before the first key it stays where the first key puts it, and after the last key it stays
where the last key puts it.

| Field of a key | Meaning |
|---|---|
| `at_s` | The moment, in seconds from the start of the animation. It is needed, and it cannot be later than `length_s`. |
| `points` | The direction from the joint of this bone to the next joint. At least one of the three numbers is different from 0. |
| `turn_deg` | How far the bone turns away from its rest pose, in degrees. |
| `move_m` | How far the bone moves away from its rest pose, in metres. Each number is from -10 to 10. |

A key needs at least one of `points`, `turn_deg` and `move_m`. All keys of one bone use either
`points` or `turn_deg`.

The three numbers in each field always have the same order. The first is to the right of the
character, the second is forward, and the third is up.

### `points` for arms and legs

`points = [0, 1, 0]` on `rbicep_g` holds the right upper arm straight forward. The direction counts
from the body of the character and not from the bone above. So the arm still points forward while
the character leans to one side. Only the direction counts, so `[0, 2, 0]` does the same.

Use `points` for arms and legs. In the models of KOTOR the arms point down and out to the sides in
the rest pose, and the exact angle is different from model to model. `points` gives the same pose
on every body.

### `turn_deg` for the body and the head

`turn_deg` turns the bone around the axis to the right, then around the axis forward, and then
around the axis up. The turns of the bones above it come on top. So a head with a turn of 20 degrees
to the left still leans forward when the body leans forward.

| Turn | What a body that stands upright does |
|---|---|
| `[20, 0, 0]` | It leans 20 degrees back. |
| `[-20, 0, 0]` | It leans 20 degrees forward. |
| `[0, 20, 0]` | It leans 20 degrees to the right. |
| `[0, 0, 20]` | It turns 20 degrees to the left. |

Each number is from -360 to 360. From 0 to 360 the bone goes the whole way around.

### `move_m` for the whole body

`move_m` on `rootdummy` moves the whole character. In `stealth-takedown` the attacker steps up to the
enemy with it. `move_m = [0, 0, -0.3]` lowers the character by 30 centimetres, for example for a
kneeling pose. The game still knows the character at the old place, so keep these ways short.

### The names of the bones

The humans, aliens and most droids with a human shape in KOTOR and TSL have these bones. Small and
large letters make no difference.

| Bones | Where they are |
|---|---|
| `rootdummy` | The whole character. |
| `pelvis_g`, `torso_g`, `torsoupr_g` | The hips, the lower back and the chest. |
| `neck_g`, `head_g` | The neck and the head. |
| `rcollar_g`, `rbicep_g`, `rforearm_g`, `rhand_g` | The right shoulder, upper arm, forearm and hand. |
| `lcollar_g`, `lbicep_g`, `lforearm_g`, `lhand_g` | The left shoulder, upper arm, forearm and hand. |
| `rthigh_g`, `rshin_g`, `rfoot_g` | The right leg. |
| `lthigh_g`, `lshin_g`, `lfoot_g` | The left leg. |

A beast or a droid with another shape has other bones. The game leaves out the bones that a model
does not have. A character without any of the bones does not play the animation.

## An animation from a model

```toml
[[records]]
record = "my-mod:anim/dance"
[records.fields]
model = "my_dancer"
clip = "dance1"
loops = true
```

| Field | Meaning |
|---|---|
| `model` | The name of the model, without `.mdl`. It can be a model of the game or one in the `models/` folder of a mod. |
| `clip` | The name of the animation in the model. When the model does not have it, the game looks in the model whose animations it uses (`supermodel`). |
| `loops`, `fade_s` | The same as above. Without `fade_s` the time is the one of the clip. |

`models-and-pictures.md` describes how a `.glb` file with animations becomes a model. The bones in it
need the same names and the same rest pose as those of the characters.

An animation has either `bones`, or `model` and `clip`. The length of a clip comes from the model, so
leave `length_s` out.

## Where a mod uses an animation

The id of the record is the name of the animation, for example `my-mod:anim/salute`. An animation of
another mod works too, and then the list `mods` under `[requires]` in `mod.toml` needs the id of
the other mod.

- **A move of two characters.** A script names it in `actor_animation` or `target_animation` of
  `begin_paired_action`. A module names it in `animations` of `interact::begin`. When there is no
  animation with the name, the mod receives `change.refused` with the reason `animation`.
- **The seat of a vehicle.** The field `pose` of a seat has the id (`docs/VEHICLES.md`). Use an
  animation with `loops = true`, or one with a single key for each bone. The fields `enter` and
  `leave` have the ids of the animations of entering and leaving. The game moves the character to
  the seat while the animation plays, so its keys do not have to.

kjk has these animations for seats without a cabin. Every mod can name them.

| Animation | Meaning |
|---|---|
| `kjk.vehicles:anim/ride_low` | The character leans over the handles of a bike. The feet are behind the body. |
| `kjk.vehicles:anim/ride_upright` | The character sits upright with a leg on each side, as on an animal. |
| `kjk.vehicles:anim/mount` | The character swings a leg over the vehicle and sits down. It takes 0.9 s. |
| `kjk.vehicles:anim/dismount` | The character gets off. It takes 0.8 s. |

The hands and the feet only have to be close to the vehicle in these animations. The field `ik` of
the seat brings them to their places.

An animation is only drawn. It does not change where the game's rules see the arms and the head of
the character.

## Trying an animation

`kjk mod check` names the record, the bone and the number of the key for everything that is wrong.

You do not need to start the game again after a change. In a game played alone, open the console and
enter `reloadvehicles`. It reads the vehicles and the animations of all mods from their files again,
and the game goes on where it is.

Another mod can change one bone of an animation with a record of the same id. The rules for this are
the same as for all records (`tier1-spec.md`).
