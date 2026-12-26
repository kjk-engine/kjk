# Creature files

A creature file tells kjk how a creature meets the ground. It is `creatures/<model>.toml` in a mod, where `<model>` is the name of the creature's model, such as `c_bantha`. Every creature in the game that uses the model follows the file.

A creature without a file leaves no prints. People in boots do not need one.

When several mods have a file for the same model, the last mod in the load order wins, with its whole file.

> This page is the design. Only the parts under "What works today" are in the game.

## What works today

These parts are written, and the krayt dragon uses them in the game:

- `weight_kg`, `[[foot]]` and `[prints]`. The prints appear only in areas whose sand has real height. They do not appear on mud or on other ground yet.
- `[step_shake]` and `[[shake]]`. The steps' own shakes have not been watched in the game yet.

These parts are not built yet. kjk reads past them:

- `[[drag]]`
- `[[track]]`

## The bantha

This is a whole file. A creature that walks on ordinary round feet needs no more than this.

```toml
# creatures/c_bantha.toml
weight_kg = 3000

[[foot]]
bones = ["btlffootplacer", "btrffootplacer", "btlbfootplacer", "btrbfootplacer"]
picture = "prints/bantha.png"
size_m = 0.5
```

## The krayt dragon

```toml
# creatures/c_kraytdragon.toml
weight_kg = 110000

[prints]
fill_minutes = 0           # the wind never fills them

[[foot]]
bones = ["kdb_f_lpaw"]
picture = "prints/krayt-front-right.png"
size_m = 3.52
offset_m = [0.41, 1.90]    # this bone lies far behind the sole
direction = "body"

[[foot]]
bones = ["kdb_f_paw"]
picture = "prints/krayt-front-left.png"
size_m = 3.52
offset_m = [0.16, 2.23]
direction = "body"

# The two hind feet follow in the same way.

# The tail, for creatures whose tail touches the ground.
[[drag]]
bones = ["kdb_btail_06", "kdb_btail_07"]
width_m = 0.6
press = 0.05               # the tail carries a twentieth of the weight
```

The weights are estimates. The soles and their places were measured on the models.

## The creature

- `weight_kg` is how much the creature weighs, in kilograms. The depth of its prints comes from it, and so does the strength with which its steps shake the ground.

## `[prints]`

The whole table is optional.

- `fill_minutes` is how long the wind takes to fill a print in open sand, in minutes. A gust fills it faster, and a print in shelter lasts longer. The sand creeps across each toe from the side the wind comes from. With 0 the wind never fills it. Without the key, a print lasts as long as a boot's print in the same area.
- `depth` multiplies the depth that the weight gives. It is 1 without the key. Use it when the calculated depth is right for the creature but does not look good.

## `[[foot]]`

Each table describes one foot, or several feet that leave the same print.

- `bones` names the bones of the model that carry the feet, one for each foot. The print is centred under the bone.
- `picture` is a grey picture of the sole, from the folder of the creature file. White presses deepest, and black does not touch the ground. The front of the foot is at the top. The picture is square. A picture with 16 bits for each pixel gives smoother prints than one with 8.
- `size_m` is the length of one side of the picture on the ground, in metres.
- `mirror = true` swaps the left and the right side of the picture. Draw one foot and mirror it for the other.
- `turn_deg` turns the print, in degrees to the left. It is 0 without the key.
- `offset_m = [right, ahead]` moves the print away from the bone, in metres, as seen from the creature. A model's foot bone often lies at the ankle and not in the middle of the sole.
- `direction` says where the front of the print points. `"bone"` follows the foot, and is the default. `"body"` follows the creature's body, which suits round feet and hooves.

You draw only the sole. kjk adds what the sand does by itself: the walls slide down until they are as steep as loose sand can stand, and the sand that is pushed out makes a rim around the print.

### When a foot lands

Nobody marks the steps. kjk watches each foot while an animation plays. A foot has landed when it stops moving over the ground and is as low as it goes. This works for any number of feet and for any animation. It also works when an animation is changed later.

### How deep it sinks

The depth follows from three things.

- The weight on the foot. A walking creature stands on half of its feet, so each of them carries the weight divided by half the number of feet. A run presses 1.5 times as hard, and a landing after a jump or a fall 2.5 times as hard.
- The area of the sole. kjk measures it from the light parts of the picture. A larger foot carries more and sinks less.
- The softness of the ground, which is the `soft` of the layer in the area's ground file. Rock and metal take no print.

These are examples on dry dune sand.

| Creature | Weight | Sole | Depth of a walking step |
|---|---|---|---|
| A person | 80 kg | 0.02 m² | about 4 cm |
| A bantha | 3,000 kg | 0.16 m² | about 8 cm |
| A krayt dragon | 110,000 kg | 1.8 m² | about 23 cm |

The walkable ground stays flat under every print.

## `[[drag]]`

A part that slides over the ground, such as a tail or the body of a Hutt. It leaves a groove wherever it touches the ground.

- `bones` names the bones along the part, in order. The groove follows the line through them.
- `width_m` is how wide the groove is, in metres.
- `press` is the share of the weight that lies on the part, from 0 to 1. A Hutt has 1.
- `picture` is optional. It is a grey picture of the groove's pattern, which repeats along the way.

## `[[track]]`

A wheel or a chain track of a droid. It leaves an unbroken band.

- `bones`, `width_m` and `picture` work as in `[[drag]]`. The picture is the tread.
- `length_m` is how much of the wheel or the track touches the ground at one time, in metres. A wheel touches with a short piece and sinks deeper than a track of the same weight.

## `[step_shake]` and `[[shake]]`

These say how strongly the creature's steps shake the ground, and which moments of its animations do, such as a roar. `docs/GROUND-SHAKES.md` describes them.

## Later parts

The file describes the creature and not only its prints. A new system gets a table of its own and leaves the others alone. Dust under the feet, the sound of a step, and water that splashes are the likely next ones.

kjk writes a line into its log for each key and each table that it does not know, so that a mistyped name is not missed. It skips only that part and uses the rest of the file. A file that was written for a later kjk therefore keeps its prints in an older one.
