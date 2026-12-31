# Building the remade equipment

This page is the contract between the people and helpers who remake the equipment of KOTOR 1 and KOTOR 2. `EQUIPMENT-PLAN.md` explains the methods and the budgets. `CLOTHES.md` describes the clothes files that existed before.

## Places

| Thing | Place |
|---|---|
| Code and tools | The worktree `~/kjk-equipment`, branch `feat/equipment-remake` |
| Data | `tools/mpfb_mannequin/work_mpfb` in the same worktree. Git ignores it. Below, `$W` stands for it. |
| Equipment data | `$W/equipment`. It holds the sources, the painted pictures, the test results, the list and the sheets. |
| Weapon scripts | `$W/equipment/weapons`. They describe designs of the games, so they stay outside of the repository. |
| Python | `~/kjk/tools/mpfb_mannequin/work_mpfb/head_sources/venv/Scripts/python.exe`, with `PYTHONUTF8=1` |

Nobody writes into `~/kjk` or `~/kjk-body`. Other agents work there.

## Names

A design is a letter of the original body models, such as `h` for heavy armor of class 9. An outfit is a design for one gender. It is named `kotor_<letter>_<m or f>`, for example `kotor_h_m`.

A look is one original texture on a design. It is named after the game and the number of the original texture, for example `k1_01` or `tsl_03`. When both games have the same picture, the look has the name from KOTOR 1.

All looks of a design share the mesh, the texture layout and the normal map.

## New fields in `<outfit>.kjkgear`

The version stays 1, because old files do not have these fields and old programs may ignore them. The array type `f4` is a 32-bit number with a decimal point.

### `looks`

A list. The first look is the usual one.

| Key | Meaning |
|---|---|
| `name`, `label` | The name of the look, and the name that people see. |
| `textures` | For each material of the outfit, the name of its texture. The companion maps have the usual endings `_n` and `_rm`. |

### `joints`

A list of the helper joints of the outfit. An outfit without helper joints does not have this key. A helper joint is one more bone of the outfit's model. It carries a stiff plate that lies over a joint of the body, such as a knee guard. A plate that hangs on the thigh alone stands off when the knee bends far, and a usual mix of the thigh and the shin would shrink it.

| Key | Meaning |
|---|---|
| `node` | The name of the node in the models of the outfit, for example `joint_kotorhm_1`. All three detail levels have it. The node hangs on the bone with the largest share. |
| `part` | The name of the plate, for example `knee_frame_l`. |
| `bones` | The bones that the joint follows, each with its share. The largest share comes first, and all shares together are 1. |
| `at` | A fixed place on the plate, on the base body in metres. X goes to the character's left, Y up and Z to the front. |

No animation moves a helper joint. The game and Studio work out its place in each frame, after all other bones have theirs. `M` is the mix of what the bones do to the body at rest, with the shares as weights. `R` is the pure rotation that lies nearest to `M`, and `c` is the place `at`. The joint moves a point `x` to `R (x - c) + M(c)`. The plate therefore keeps its size, and it goes where the skin below its middle goes. The shares decide how far it turns. With equal shares of the thigh and the shin, it turns half as far as the knee bends. `tools/equipment/joints.py` has the same rule for the tools. The place `c` does not move with the sliders of a person. A character that Studio writes as plain model files has no helper joints, because such files have no place for them. Its plates hang on the bone with the largest share.

### `arms_out`

A number of degrees, such as 4. The upper arms are turned outward by this angle while the outfit is worn. An outfit without this key leaves the arms where the animations have them. The clips of the games were made for thin clothes, so in thick ones a hand or a forearm goes into the belt, the tunic or the hip while a person stands and walks.

The rule has no upper limit. The present garments use 4, 6 and 8 degrees. When a person wears several outfits with this key, the largest number counts.

The turn goes about the axis that points out of the chest to the front, so it only moves an arm to the side. It becomes smaller in four cases, and it never jumps.

- **A raised arm.** The turn is whole while the upper arm is at most 30 degrees away from hanging down along the chest. It is gone at 60 degrees.
- **Hands that come together.** The turn is whole while the wrists are at least 45 cm apart. It is gone at 33 cm. Two hands on one weapon therefore stay on it.
- **An arm with a task.** An arm that follows a blade or aims a gun gives the turn up within 0.2 seconds.
- **A body that falls.** A body that dies, or that an explosion throws, gives the turn up within 0.2 seconds.

`arms_out` in the file of the outfit in `tools/equipment/outfits` sets the number, and `to_game.py` writes it into the `.kjkgear` file. The rule is in `character_gen::arms_out`. `tools/equipment/arms_out.py` has the same rule for the tests. It compares its bones with those of the Rust program when it runs without a name. Run it after a change of either file.

### `cloth`

A list with one entry for each part that hangs loose. The simulation moves a simple sheet, the guide. The fine meshes that the player sees follow the guide.

| Key | Meaning |
|---|---|
| `name` | For example `skirt`, `tails`, `cape`, `sleeve_l`. |
| `kind` | `skirt`, `cape` or `sleeve`. A coat that hangs over a skirt is a `cape`. A coat and a skirt that share one guide are a `skirt`. When all of its held points lie more than 10 cm below the shoulder joints, the arms can never get below it, so the engine moves it by the rules of a skirt. |
| `points` | `f4`, points x 3. The guide on the base body, in metres and in the axes of our bodies. |
| `triangles` | `u4`, triangles x 3. The front faces away from the body. |
| `held` | `f4`, one number for each point. 1 means that the point always stays where the body carries it. 0 means that it is free. The bones pull a point with 0.5 or more firmly to its place. They pull a point with less than 0.5 only weakly, with at most 5 m/s² times `held` in motion and 20 m/s² times `held` on a body that stands still. |
| `bones` | The names of the bones that `joints` counts. A bone that carries a point must be a bone of the packed body model. The weight of any other bone, such as a twist bone, goes to its parent. |
| `joints`, `weights` | `u4` and `f4`, points x 4. How the body would carry each point without a simulation. |
| `channels`, `moves` | The names of the slider channels, and `f4`, channels x points x 3. How each slider moves each point. |
| `thickness` | Half of the thickness of the cloth, in metres. |
| `fold` | How firmly the cloth keeps itself flat, a number from 0 to 1. A file may leave it out, and the cloth is then soft wool with 0.06. Leather needs more. The skirt of armor M crumpled on the raised heel of a kneeling body with 0.06, and it lies flat there with 0.5. |
| `test_gap` | The distance between two test points of the cloth, in metres, from 0.03 to 0.12. A file may leave it out. The distance is then 0.052, and 0.070 for a coat over a skirt. Fewer test points save time, about 0.33 ms per frame for each 100 at 30 frames per second, but the body comes through the cloth sooner. Try it with `cloth-check` first. |
| `arm` | `true` makes the arms obstacles like any other for a skirt that a flip or a fall has turned over the waist. An arm presses a skirt that hangs against the body. It would press a turned skirt into the wrong side of itself. The line through the arm also counts for a turned skirt, so a panel that folds over a hand does not go through it. |
| `crease` | `true` moves the drawn cloth all the way out of the crease between two parts of the body that meet, such as the calf and the seat of a kneeling character. Without it the cloth ends in the middle between the two parts, and both can show in front of it. |
| `hilt` | `true` lets a skirt that falls down over a hilt or a blade lie on it like a tent. The drawn cloth is level for 5 mm on both sides of the middle of the weapon, because its flat triangles would cut into the round weapon otherwise. Without it the solver pushes the cloth through the weapon to the body. |
| `spread` | `true` keeps a skirt open where a leg would gather it below the belt, as in the robes I and the man's armors M and M2. Without it, a soft skirt with a few wide columns of guide points folds shut there and comes through itself, and the player sees dark holes. Skirts under a coat and skirts of stiff leather can get worse with it, because it can hold them on the wrong side of a leg. Try it with `cloth-check` first. |
| `web` | `true` puts a skin between the two legs for this part, from thigh to thigh and from shin to shin. Cloth that hangs in front of the legs at rest cannot get behind them through it, and cloth behind them cannot get in front. The front flaps of an open coat blow back between the legs of a running character without it, and a leg then comes down on their outer side. Cloth that came to the wrong side around the outside of a leg goes home freely. |
| `lap` | `true` brings the drawn cloth of a skirt out of the belly and the hips when the thighs come up to the chest, as in a flip. The robes I have it. The surface of the body is raised for it there, so a skirt that lies close to the body takes more time. The woman's armor M needs 7% more in `kneel` with it. Try it with `cloth-check` first. |
| `meshes` | The meshes of the full model with a point that follows this guide or lies on top of its cloth. A mesh that only has points on top, such as one with nothing but the belt, stands after the others. `to_game.py` stops with an error when a point with a `share` other than 0 would be missing here. |

Each entry of `meshes` has these keys.

| Key | Meaning |
|---|---|
| `mesh` | The name of the mesh in the packed model. |
| `points` | How many points the mesh has. |
| `links`, `weights` | `u4` and `f4`, points x 4. The guide points that carry each point of the mesh, and how much. The weights change smoothly from point to point, so no edge of the guide shows. |
| `share` | `f4`, one number for each point. 0 means that the bones alone carry the point, and 1 means that the guide alone carries it. The cloth is laid on top of the points with 0. A point that lies on top of the cloth, such as a belt, has -1. The bones alone carry it too, and the cloth does not collide with it. A mesh can have two guides, such as a skirt and a coat. Each of them then has its own number for the point. A belt that lies on top of the skirt and below the coat has -1 for the skirt and 0 for the coat. |

A point of a fine mesh that follows the guide lies at the sum of `weight x (place of the guide point + turn of the guide point x offset)`. The offset is its distance from the guide point at rest on the same body shape. The turn of a guide point is the turn of the cloth around it since rest.

All guides of one outfit together have at most 250 points. All points of a smaller model are also points of the full model, so a smaller model finds its links by place.

## Cloth in the engine

The engine moves the guides of the worn outfits, and the fine meshes follow them. Studio, the game and the test program build the cloth with the same three calls.

```rust
use character_gen::cloth::{self, WornGuide};
use loose_wear::dressed::BodySurface;

// Once, after `dressing::add_outfit` and BEFORE `dressing::hide`.
// `worn` has the file of each outfit, its full model, and the places of its meshes in `ir`.
let mut guides: Vec<WornGuide> = cloth::worn_guides(&ir, &[(&file, &full_model, at.clone())])?;
let surface = BodySurface::of(&ir, &[at.clone()], &guides)?;

// After each change of the sliders. `ir` has the sliders in it. `weight` gives the weight of a slider channel.
cloth::shape_guides(&mut guides, |channel| weight(channel));
let model: Option<loose_wear::Model> = loose_wear::Model::dressed(&ir, &guides, &surface);
```

| Part | Meaning |
|---|---|
| `ir` | The dressed `ModelIr`. `hide` takes only triangles away, so its points still belong to `surface` afterwards. |
| `WornGuide` | One entry of `cloth` with its points after the sliders, in the space of the body's meshes, and the meshes of `ir` that follow it. A smaller model finds its links by place. |
| `BodySurface` | What the cloth collides with. It is the skin with the triangles that clothes hide, and the garments that lie below the cloth. It also keeps everything that does not depend on the sliders, so that the last call is quick. A hero body ends at the collar, so `of` adds a smooth neck and skull of the usual size at the bone `headhook`. It does so only when loose cloth can come near them: a hood, a collar, or a skirt that is long enough to reach the head when a flip or a fall turns it over the waist. Hoods and collars lie on them. `BodySurface::with_head(&ir, skull, &worn, &guides)` takes the size from `Skull::of(&head)` in place of the usual one. |
| `Model::dressed` | Returns `None` when no worn outfit has a guide. |

A `loose_wear::Wearing` made from the model is stepped as before, with `step`, `reset`, `blow` and `rise`. `Wearing::drape()` gives the points and the normals of the fine meshes in the world after the step.

These functions change a model or its cloth later.

| Function | Use |
|---|---|
| `Wearing::ticks(seconds)`, `Wearing::pose_between(ago, model, nodes, local)` | Call them before `step` when the pose of the body is known between two frames. The cloth moves in steps of 1/120 s. `ticks` lists the steps that a frame of this length has, each as the time from the step to the end of the frame. `pose_between` gives the cloth the pose of one of these times. Without them, the cloth uses a mix of the poses of the two frames. |
| `Wearing::watch()`, `Wearing::spent()` | Measures how long the parts of a step take, in milliseconds. |
| `Wearing::reshape(&model)` | Gives cloth in motion the pattern of a new body shape. The cloth goes on from where it is. |
| `Wearing::set_props(&props)` | Tells the cloth which stiff objects hang on the body or lie in its hands. Each one is a capsule on a node. |
| `Wearing::set_weight(weight)` | Call it before `step`. At 0 the next step shows the shape that the bones alone give the clothes, and at 1 it shows the cloth. A body that appears in the game starts at 1, so its cloth hangs already in the first frame. A body that was seen without simulated cloth takes 0.25 seconds from 0 to 1. This happens when a character comes closer than 25 metres, or when the player turns on the option Cloth Physics. |
| `Wearing::go_along()` | Call it before `step`. Each point of the cloth then moves and turns with its bones in that step and gets no speed from them, so the cloth does not swing. The game calls it in the first 0.25 seconds of a body, because a character that appears is turned at once to where it has to look. |
| `Model::compacted(kept, &ir)` | Changes the numbers of the points after the hidden points were taken out of the body. |
| `Model::with_level(&full, level, &ir)` | Lets a smaller model show the same cloth. Each of its points shows the point of the full model at the same place, up to 2.5 mm away. |
| `Garments::meshes`, `Garments::smaller` | Tell which points of which meshes the cloth moves. All other points stay with the bones. |

`Model::dressed` and `Wearing::reshape` are meant for each frame in which a slider moves. The two together take 23 to 39 ms on the owner's PC. `BodySurface::of` takes 100 to 470 ms there, so it runs only when the clothes change.

### What a good guide looks like

- The points lie 6 to 12 cm apart. A sleeve needs at least 8 points around the arm.
- The first row is held. The other rows are free, with `held` 0. A stiff skirt that must keep its width at rest, such as the leather of armor M, can have a weak hold in the lower rows, with numbers below 0.5 that grow towards the hem. It also needs a larger `fold`.
- The weights of `links` change evenly between the guide points. A point halfway between two guide points has half of its weight on each one. Weights that change in jumps show as edges, and weights that favour the nearest guide point show as bumps.
- The held row lies on a part of the body that keeps its length. Where the bones pull the held points apart by more than about 20%, the free row below them cannot keep its length. `cloth-check` writes the largest growth of a held row to the numbers as `held_stretch`.
- `share` goes from 0 to 1 over 3 to 5 cm at the seam. A point in between lies between the place that the bones give it and the place that the guide gives it.
- The guide lies in the middle of the cloth. The lining and the outer side follow the same guide points with the same weights, so they keep their distance.
- The guide has its folds only as width. Small folds belong into the fine mesh.
- The edges of the fine mesh are at most about 35 mm long. A flat triangle with an edge of 10 cm goes up to 1 cm deep into a knee or the seat, although all of its corners lie outside. The light meshes of the robes B and I have no longer edges, see `even.py`. `to_game.py` cuts the long edges of all other moving cloth, see `shorter.py`.
- A point with a `share` of 0 needs no links. If its links are missing, the engine takes those of the nearest loose point of the same mesh, so that the seam stays closed.

### How the cloth finds the body

- The engine knows the skin and the garments below the cloth as a smooth surface through about 1200 points. Each arm and each leg is one part of it, and the trunk with the neck and the head is another part.
- This surface is fitted to the body at rest and in three other poses, with bent elbows, hips and knees and with turned and raised arms. In all of them it covers the true skin, so at rest it lies above the skin in some places. Cloth that rests on the body may lie up to 4 mm below such a place.
- A skirt with `lap` has one more pose, in which the thighs lie at the chest and the back is round. The surface of the trunk covers the true skin in it too. The body fills this raised surface when a thigh comes up to the trunk, and the drawn cloth then comes out of it. In a flip, a wedge of the trunk would show beside the belt otherwise.
- Each guide has test points about 52 mm apart. On a coat over a skirt they are 70 mm apart, because the guide of a coat has fewer points and the coat hardly touches the body. On the part of a skirt that a coat hides, they are 80 mm apart. A garment can ask for another distance with `test_gap`. The hidden part of its skirt then keeps at least 80 mm. Each test point keeps its distance from the surface, from weapons, from the floor and from the cloth below it.
- The engine works in steps of 1/120 second. The test points look for the nearest place of the body in every third step. In the two steps between, they keep the place that they found and move with it. A test point that was pulled farther than it had looked is tested a second time in the same step. This happens when the body gets faster within one step and the belt pulls the skirt after it.
- The heel and the toes of each boot have corners of their own, because a heel is narrower than the distance between two test points. Each boot remembers on which side of the cloth it stands. A boot that stood beside a flap comes under it as soon as one of its corners lies more than 10 mm below the cloth, for example when the flap swings up over the heel in a sprint.
- The engine also knows a line through the middle of each arm and each leg. A skirt remembers on which side of its cloth a leg belongs. When the leg gets to the other side, the cloth goes back past it. The leg counts as gone through only when the way from the leg to the cloth has turned round. A flap that folds over on top of a lifted thigh also shows its other side to the leg, but the way to it stays the same, so the cloth may lie there.
- The skirt of an upright body stays below a cone around the belt. The cone opens upwards by 30 degrees. A kick or a jump can therefore lift the skirt to the side, but the first rows of the cloth cannot turn over the belt and stay there.
- A skirt counts as long when its hem lies less than 35 cm above the soles at rest. The hem of a long skirt is narrower than a stride, so its pleats open. The hem of robe J is 1.4 m around, and a running leg needs about 1.8 m. A long skirt may therefore become up to 60% wider than the guide. The pleats are sewn together at the belt, and they open fully from 35 cm below it. A soft pull closes them again, so the outline at rest stays the same. The measured growth of the edges starts from the open pleats.
- A long skirt does not slide up a leg either. Each of its points keeps a distance from the point of the belt that it hangs from. The distance is at least 45% of the length of the cloth between the two. When the belt comes closer to the floor than the skirt is long, as in a kneeling body, this share goes up to 75%, and the skirt spreads out on the floor. Without this rule, a run gathered the whole skirt above the knees.
- A shorter skirt with `spread` does not gather below the belt, for example when a thigh comes up in a kneeling body. Each of its points keeps a distance of at least 80% of the length of the cloth close to the belt, and of at least 70% from 35 cm below the belt on. This rule ends when a thigh comes up to the trunk, as in a flip, because the skirt then lies folded in the lap.
- A skirt with `spread` does not fold shut. Two triangles of a guide that lie flat on each other come through each other in the drawing, and the inner side of the cloth shows as a dark hole. The angle between two triangles with a common edge therefore stays above about 74 degrees behind, and above about 53 degrees in front, where the skirt lies in the lap. A coat and a cape have no such rule, because a coat must fold sharply over a leg that comes up.
- A coat and the skirt below it can also share one guide (`front` in the guide of the coat, see `Shared` in `coat.py`). The guide then follows the coat at the sides and behind, and the skirt in the open front of the coat. A skirt that is open in front needs `slit` there, so that the guide is open at the same place. The two layers move together, so the skirt cannot come through the coat, and the time is about a third less than with two guides. The skirt behind the coat is hidden, so `unseen` in the skirt can leave it out of the game.
- A coat keeps a distance of 9 mm and half of its own thickness from the middle of the skirt below it. A coat over a skirt leaves this room for the skirt below it, and the skirt leaves the same room for the coat when an arm presses on both.
- The drawing puts a skirt below the coat that hangs over it. The test points of the two sheets keep their distance, but below a hand the drawing pushes each sheet on its own, and the skirt could then come through the coat between two test points. A drawn point of the skirt that lies less than 10 mm below the coat goes down to that depth. Near an open edge of the coat it goes down only 2 mm, and only as far as the body leaves room, because the player may look below the coat there.
- An arm that hangs partly in the hip, or a pistol on the thigh, presses the skirt only towards the skin of the body and never upwards. Cloth that is pressed between two things slides without friction there. The arm may push a test point only so far that none of the guide points around it goes into the body. Without these three rules, each swing of an arm pulled the skirt of a wide body a little higher. The drawing takes an arm in a wide sleeve as thick as it is with the sleeve, up to 95 mm from its middle, because the elbow of a wide sleeve is far thicker than a bare one. A sleeve is wide when it stands more than 10 mm off the bare arm of the same body somewhere below the shoulder. The sliders for the body count, because the bare arm of a heavy or strong body is as thick as a sleeve on a slim one. Any other arm and each hand count as at most 65 mm thick. A bare arm would get the thickness of its shoulder otherwise, and it would press a skirt that a dive threw onto the shoulder right through it.
- A gust or a roll can fold a skirt up in spite of this. A point of the skirt counts as folded when two things are true. It lies higher than the bones or the floor would put it, by at least 50% of the length of the cloth between it and the belt. It is also closer to the belt than 70% of that length. When more than 5% of the points have been folded for 0.5 seconds, the skirt glides back to its pose at up to 1.5 metres per second, for at most 0.6 seconds. If a part of it folds again within 0.5 seconds after that, the pose itself folds it, as in a deep lunge. The next try then waits four times as long. The cloth of a body that stands perfectly still, as in a paused clip, is not moved again once it has nearly come to rest.
- No edge of a guide grows by more than 4.5% in a step. Where the cloth has no room at all, for example between a kneeling thigh and the belly, the edges keep their length and the cloth goes a little into the body.
- Some rolls and landings put the body a few centimetres below the floor. The cloth follows the body there. The drawing presses the part of the cloth that lies below the floor into a thin layer on the floor, in which all sheets keep their order. A skirt lies on the body and would go into a trunk that lies below the floor. So the layer of a skirt lies no higher than the lowest point of the trunk. When the body lies 10 to 20 cm below the floor, as in some jumps of Jedi Academy, the layer goes away.
- Only some of the drawn points are compared with the body. They lie at most about 14 mm apart, or 20 mm on a coat over a skirt and 28 mm on a skirt behind a coat. The points between them follow with fixed weights. The inner side of the cloth has no weights of its own. Each of its points follows the nearest point of the outer side and lies straight below the drawn triangles there, so it cannot come through them in a tight fold.
- The drawn points of the fine mesh come out of the skin once more, by a few millimetres, and their normals turn a little towards the way out. A point that lies beside the skin of a limb and not above it stays as it is. At the seat, the skin of the thighs ends below the trunk and faces down. Without this rule, the cloth there turned its light downwards and showed a dark spot.

### Cloth in Studio

The character creator moves the cloth of worn clothes in its window and in pictures. A script controls it with these commands.

| Command | Effect |
|---|---|
| `character cloth live` | The cloth moves with the time of the window. This is the usual state. |
| `character cloth freeze` | The cloth keeps its shape and follows the bones. |
| `character cloth step <seconds>` | The cloth moves for this time, up to 10 seconds, and is frozen afterwards. The body goes evenly from its pose at the last step to its present pose in this time. |
| `character cloth reset` | The cloth is laid out for the present pose and comes to rest. |
| `character cloth off`, `character cloth on` | The bones alone carry the cloth, or the simulation carries it. |
| `character cloth guide on`, `character cloth guide off` | Shows or hides the guide. An edge turns from blue to red when it is stretched by up to 5%, and held points are orange. |
| `character cloth status` | Tells the state, the number of points, the largest stretch and the time of the last frame. |

A picture of a paused clip always shows cloth at rest. To make pictures of a movement, give the clip a time with `clip <name> <seconds>` and then move the cloth with `character cloth step`. Steps of 1/30 s or less between two poses show the same movement as the window.

### The test program

`cloth-check` plays clips on a dressed hero body without a window and measures the cloth in every frame against the posed triangles of the body. The upper arms are turned by the number `arms_out` of the outfit, and the helper joints follow their bones, in the same way as in the game. The hands keep their direction, because the body holds a lightsaber. A dying body gets no turn. The game takes the turn away in some parts of an attack, and the test program does not do that.

A new body gets the poses that the game draws. The program plays each clip once in steps of 1/60 second, and `body_motion` corrects every pose before the arms are turned. The feet then stand on the floor, and the arms stay out of the body. As in the game, the body is measured on its whole skin and on the shoes of its outfit, so it stands on the soles of its boots. The floor is level and the hands count as empty, as in `check.py`. The program still draws a lightsaber at the node of the right hand. In the game, the hilt lies a little differently in the hand, and the left hand also takes hold of it in some clips.

The program is a crate of its own, `crates/cloth_check`. The game uses `loose_wear` and must not depend on `body_motion`.

```bash
cargo build --release -p cloth_check --bin cloth-check
target/release/cloth-check.exe --mod <mod folder> --body female --outfit <name> \
    --clips tools/equipment/cloth_clips.json --fps 30,60,144 --slider weight=1 --json numbers.json --pictures <folder>
```

| Option | Meaning |
|---|---|
| `--clips <file>` | Plays the clips in this file. `cloth_clips.json` has the clip `pause1`, in which a character stands, and the 20 clips of `clips.json`, which `check.py` plays. |
| `--clip walk`, `--clip ja:BOTH_FLIP_F` | Plays single clips in place of the list. |
| `--slider weight=1` | Sets a slider. `--sliders` lists the names. |
| `--pictures <folder>` | Draws the worst frames of each clip from four sides. |
| `--frames 6` | Also draws six frames of each clip, evenly over its time. |
| `--span 1.0,1.5` | Takes these frames only from this part of the clip, in seconds. |
| `--size 420` | Sets the height of a picture in pixels. |
| `--arms 4` | Turns the upper arms outward by this many degrees, in place of the number in the files of the outfits. |
| `--rest 3` | Sets how long the last pose is held after the clip, in seconds. |
| `--head <file.mdl>` | Gives the head the shape of this model. |
| `--bare` | Leaves out the weapons. Without it, the body holds a lit lightsaber in the right hand and has a hilt on the left side of its belt. The hilt hangs and swings with the code of the game, and it lies on the skirt and on the floor as in the game. |
| `--hilt double:0.594:0.0258` | Hangs another hilt on the belt. The text holds the kind, the length and the radius in metres. The kind is `single`, `short`, `double` or `crossguard`. Without this option, the hilt is 24 cm long and has a radius of 2.2 cm. |
| `--back <file>`, `--carry dblswrd` | Puts a staff or a sword on the back, in place of the hilt on the belt. The game writes the file with the ways of the weapons when `KJK_STOW_TRACKS=<file>` is set for `kjk stow-check --cloth`. `--carry` is a part of the weapon's name. The file has one body and the clips of that run. |
| `--mix` | Gives the cloth only the poses of the frames, as the game does. Without it, each step of the cloth gets the pose of its own time. |
| `--swap` | Changes the weapons every 0.7 seconds, from the hand to the belt and back. It does not work together with `--bare`. |
| `--then g6r1` | After each clip, the body goes to the first pose of this clip within 0.25 seconds and stays there. The game goes from an attack to a stance in this way. |
| `--gust 0,0,60` | Lets a wind blow from 0.3 to 0.7 seconds after the start of each clip. The three numbers are its speed to the right, to the front and up, in metres per second. |
| `--yaw 130` | Turns the character by this angle from the front of the model, in degrees. |
| `--quick` | Finds only how the skirts hang, which takes a tenth of the time. The columns `waist%` to the second `mean` have their numbers, and the others are 0. |
| `--wool damping=2` | Tries another value of the cloth. |
| `--no-time` | Leaves out the time of the simulation, so the numbers come sooner. |
| `--time` | Measures only the time of the simulation, without other work beside it. |
| `--alone` | Measures the time on one processor core that the program takes for itself. Without it, other programs on the same core make the numbers larger. |
| `--runs 5` | How many times each clip runs to measure its time. |
| `--record <file>` | Plays a record of the game on the dressed body in place of the clips. The game writes a record when the variable `KJK_LOOSE_RECORD` holds the name of a file. The program prints one line for each frame with the highest point of the guide, the speed of the fastest point and the stretch of the longest edge. The last three numbers of a line tell how many points of the skirt are more than 2 cm above the waist, how many are folded up, and how much higher the skirt lies than the bones alone would put it. A record of the game holds all characters near the player. The program takes the one with the most steps, and it uses the wind of the record. |
| `--until 2` | How many seconds of the record the program plays. |
| `--weapon rhand:0,0,0,0,0.9,0,0.02` | Adds a weapon to a record, because a record does not contain them. The text holds a bone, both ends of the weapon in the space of that bone, and its radius in metres. |
| `--jobs 4` | How many clips play at once. The times in the table are higher with several clips at once. |

The table has these columns.

| Column | Meaning |
|---|---|
| `long%`, `for s` | The worst fault that lasts 0.1 seconds or longer, and how long it lasts. A fault lasts as long as the frames in a row in which more than 0.1% of the garment's picture shows something from below. The limit is 0.1%, so a garment that passes has a 0 here. |
| `brief%` | The worst fault that lasts less than 0.1 seconds. The limit is 0.4%. The project owner accepted larger faults of a few garments in single clips. `cloth_accepted.json` lists them, each with its own limit. The field `ms` is the longest time for a picture that the owner accepted for a garment. `cloth_check.py`, `rebuild.py` and `finish.py` read this list. |
| `seen%`, `mean` | What a player sees of a fault. The program draws each frame from the front, the back and both sides, from the four directions between them, and from two raised places. Each picture is about 256 dots high and has the triangles that the game draws, the floor and the weapons. A dot has a fault when something from below shows through the cloth there. `seen%` is the share of these dots in the garment's pictures in the worst frame. The program works it out for all ten pictures and for the six without the directions between, and it takes the larger number. `mean` is the mean of all frames. These numbers also count the places where the body overlaps itself, and they do not decide. |
| `cm2` | The largest connected spot with a fault, in square centimetres. |
| `over%`, second `for s` | The share of the frames in which `seen%` is above 0.1%, and the longest time without a frame below it, in seconds. |
| `guide%`, `99.9` | The largest growth of an edge of the guide, and the growth that 99.9% of all edges in all frames stay below. |
| `fine%`, `99.9` | The same for the edges of the fine meshes. These edges are only a few millimetres long, so a sharp bend gives large numbers. |
| `body`, `share%`, `worst%` | The deepest point inside the body in millimetres, the share of points that lie more than 1 mm inside, and this share in the worst frame. |
| `lower`, `share%` | The same for the garments below the cloth. If trousers and boots are in the same mesh as the cloth, their triangles with a `share` of 0 count as garments below. A body that lies on the ground gives large numbers in `body` and `lower`, because the cloth between the body and the floor has no room. |
| `floor` | The deepest point below the floor in millimetres. |
| `limb%` | The share of frames in which the line through the bones of an arm or a leg goes through the cloth. Only cloth that moves counts. |
| `waist%` | The share of frames in which a loose point of a skirt lies more than 2 cm above the waist. Only frames with an upright body count. |
| `end%` | The share of the loose points of the skirt that still lie there in the last frame. |
| `up` | How much higher the skirt lies than the bones alone would put it, as a mean of all frames in millimetres. |
| `high`, second `mean` | How much higher the skirt lies in the last frame than cloth that is put on fresh in the same pose. `high` is the largest difference and `mean` is the mean of all points, in millimetres. |
| `rest`, `shake` | The time until the cloth rests after the clip, in seconds, and the movement that is left then, in millimetres. |
| `differ`, `most` | The mean and the largest difference to the highest frame rate of the run, in millimetres. |
| `ms`, `p99` | The mean time of a frame, and the time that 99% of the frames stay below. |
| `cape`, `share%`, `worst%` | The points of a skirt that lie outside of the cape above it. A cape that is twisted gives large numbers here without a fault. |
| `inner%`, `mean`, `any%` | The share of the garment's picture in which the inner side of a sheet of cloth lies outside of its own outer side. `inner%` and `mean` count only the dots that a player can see. In such a dot the outer side is turned around, or the inner side lies more than 2 mm outside, so that it throws a shadow. The game does not draw a triangle from behind. An inner side that lies less than 2 mm outside of a proper outer side is therefore not seen. `any%` counts these dots too. |
| `sheet%`, `mean` | The share of the picture in which one sheet of cloth comes through another one, such as the skirt through the coat. |
| `all%`, second `over%` | The faults of `seen%`, `inner%` and `sheet%` together in the worst frame, and the share of the frames in which they are above the limit of 0.1%. |

`long%` and `brief%` decide whether a run passes. They leave out the places where the body of the clip overlaps itself. The clip alone moves the skin and the garments that the body carries, and in a roll it puts the chest into the lap. A coat between them lies on the thigh and goes through the chest, and it has no other place. The program tells such a place in this way:

1. A spot is a group of connected dots with a fault. At its edge, the cloth and the body cross each other.
2. An overlap is a line where two triangles of the dressed body go through each other. They lie more than 5 cm apart at rest, and their outer sides face each other. So the hem of a tunic that slides over the trousers is no overlap.
3. The spot does not count when at least three quarters of its places of crossing lie at most 15 mm from an overlap. In a roll, the outer side of a coat between the chest and the thigh lies 6 to 14 mm above the thigh.

Two legs that touch each other are no overlap, because the cloth can lie around both. A weapon, the floor and other cloth always count. In the pictures, the last view of each clip has the dots that count in red and the spots of an overlap in white.

The end of a row names what shows in the worst fault of each kind and when it starts. It also gives `seen%` without the skin below the floor. In some landings the clip puts the belly or the back of the body itself below the floor, while the cloth lies on the floor. The floor hides this skin in the game. The columns count it, and the numbers `worst_above_floor`, `frames_above_floor` and `longest_above_floor_s` of the file from `--json` leave it out. That file has the two faults that decide as `long` and `brief` under `seen`.

Three more numbers do not decide whether a run passes. The program only prints them, and the file from `--json` has them under `seen`. The first one stands with `seen%` at the end of the row, and the other two stand there as "not counted" when they are above 0.1%.

- `second` is `seen%` without the skin below the floor, but the body above the upper edge of a skirt counts as an arm does. It may lie in front of the skirt. In a roll, the chest presses on the lap from outside, and `seen%` counts all of this chest as a fault.
- `belt` is the largest share of cloth that lies below a belt at rest and is seen in front of it. A skirt that bulges beside the belt counts here too.
- `folds` is the largest share of dots where the cloth comes through itself. A fold then shows the inner side of the cloth as a dark hole with a torn edge. A dot counts when a player sees an inner side there, an outer side that faces the player lies at most 3 cm behind it, and the spot ends at a line where the two sides cross. A hem that is turned over does not count. `folds_time` is the time of the worst frame, and `folds_longest_s` is the longest time without a frame below 0.1%.

Each row ends with `torn`, the largest distance between two copies of one point of the cloth, and its time. The file from `--json` has them as `torn_mm` and `torn_time`. The game draws a garment as several meshes, and a point at the border of two meshes comes once in each of them. When the copies are drawn at different places, the cloth is torn there, and no other number finds this. Two points count as copies when they lie at the same place at rest and the same points of the guide carry them in the same way. So a slit that is closed at rest may open. This number decides nothing yet.

The lines at the end tell the time of a frame for each frame rate. `pose` is the movement of the bones and the free fall of the cloth. `skin` is the movement of the body's surface. `contacts` is the search for everything that the cloth touches. `passes` is the work on the lengths and the contacts, and `drawing` is the fine mesh. The program also prints the time on the processor, which does not contain the pauses that other programs cause. It names the slowest clip, its usual frame and its slowest frame, as the middle of all runs. In the file from `--json` these are `cpu_median` and `cpu_most`.

`tools/equipment/cloth_test.py` makes two plain test outfits, a robe with cape and sleeves and a coat with tails.

## The table of items

`mpfb_gear/equipment.json` tells which outfit stands for which item of a game.

```json
{"version": 1, "outfits": [
  {"game": "k1", "letter": "h", "gender": "male", "texture": 1, "outfit": "kotor_h_m", "look": "k1_01"}
]}
```

`letter` is `bodyvar` of the item in `baseitems.2da`. `texture` is the texture variation of the item.

A second letter `s`, `m` or `l` stands for the class of a player. In KOTOR 1, the item with the letter `b` and the texture 1 has another cut on each class: `bs` on a scoundrel, `bm` on a scout and `bl` on a soldier. The game knows the class by the name of the body without armour, for example `pmbas`, `pmbam` or `pmbal`. An outfit for the class goes before an outfit with the letter `b` alone, and other characters never get an outfit for a class. KOTOR has one texture for each class and shows it for the items with the letter `b` and any other texture too. The outfit for a class with the texture 1 therefore counts for all of them. Any other second character, as in `i2`, only tells two designs with the same letter apart.

## The table of people

`mpfb_gear/people.json` tells which characters of a game wear a hero body.

```json
{"version": 1, "people": [
  {"game": "k1", "body": "p_bastilaba", "gender": "female", "head": "p_bastilah", "character": "bastila"}
]}
```

`body` is the name in the column `modela` of the character's row in `appearance.2da`. `gender` picks the hero body. `head` and `character` are optional. `character` names a file `characters/<id>.json` with the sliders of the person. The sliders fit only the plain hero head. When `head` names the head of one person, such as the finished head of Bastila, the game leaves that head as it is and writes a warning.

`head` names the plain hero head that the character wears. The sliders of the person move this head too. A head that already has the shape of the person, such as one that Studio baked, must not stand here, because the game would then apply the sliders twice.

A character in this table always gets its body from `character_gen::person`. Without armour it wears its underwear. The file of a hero body also has the bare skin, and the game does not show it.

Several mods can have the two tables. The game reads the table of the latest mod in the load order first. The first entry that fits counts. The texture number of an item must be the same as in the table. An item that no table has keeps the body that the game builds today, and the log says so once.

## Colours of a person

The game takes three things from `characters/<id>.json` besides the sliders.

| Key | What it does |
|---|---|
| `skin.tone` | Three numbers that multiply the colour of the packed skin of the head and the body. `[1, 1, 1]` keeps the packed colour. |
| `look.underwear` | The colour of the underwear: `charcoal`, `navy`, `burgundy`, `olive` or `sand`. An empty text and `charcoal` are the packed colour. |
| `look.skin_keys` and `look.body_keys` | A `skin_tone` in one of them takes the place of the packed one, which is `1 0.98 0.965`. The one in `look.body_keys` counts for the body alone and is used as it is. |

People share the textures of the skin, so the game gives the tone to the material and not to the texture. Two people with another tone therefore need no other texture. All colours of the underwear use the normal map and the roughness map of the packed underwear.

A body or a head that Studio baked has textures of its own. They are painted in the tone of the person already, so the game does not apply the tone a second time.

When the texture of the named underwear is missing, the person wears the packed colour, and the log says so.

## Tests

`tools/equipment/clips.json` lists the 20 clips. Every garment is tested in every frame of all of them.

| Test | Limit |
|---|---|
| Covered skin that shows through | 0.1% on the base body, at every slider end, on 7 heavy bodies, on 200 random bodies, and in every frame of the 20 clips |
| Growth of a plate along one of its axes | 25%. A plate never bends. |
| Something that shows through simulated cloth | 0.1% of the garment's picture when it lasts 0.1 seconds or longer, and 0.4% when it is shorter. The owner approved the second number on 2026-12-31. Places where the clip puts the body into itself do not count. |
| Stretch of simulated cloth | 5% |
| Time until simulated cloth rests | 2 seconds, without shaking |
| Difference between 30, 60 and 144 pictures per second | None that can be seen |
| Points of cloth for one body | 250 |
| Time for the cloth of one body | 1.2 ms for each picture |
| Outline of a weapon | 2 mm from the original |

No limit is ever loosened. A fault is repaired in the shared tools and not on a single item.

### The poses of the tests

`check.py` looks at each frame as the game draws it. `tools/equipment/arms_out.py` gives it the poses. They come from the program `posedump.exe`, which uses the program code of the game. It plays a clip from its start in steps of 1/60 second, on a level floor and with empty hands. In each step, `body_motion::Settle` corrects the feet and the arms as it does in the game. The head keeps still, as in play without a target. After that, `arms_out.py` turns the upper arms outward by the number in `arms_out`. A body that dies gives this turn up within 0.2 seconds.

The game does this in the same order. `Settle` first moves an arm out of the naked body, and the turn of `arms_out` then comes on top. The two turns add up.

`build.py`, `bind.py` and `light.py` read a set of their own, which comes from the program in `equipment/pose_kit`. On a body with helper bones, both sets are the same. `new_body.py` then copies the program from `pose_play` into `pose_kit`, because the older program does not know the helper bones. So the bones of a plate are chosen with the corrected feet and arms too, and new poses can change them. Only on a body without helper bones do these three steps read the poses as the clip has them.

| Poses | Program | File in `equipment/fitting/cache` | Read by |
|---|---|---|---|
| For the test | `equipment/pose_play/bin/posedump.exe` | `play_<number of the clips>_<commit>/motion_<gender>.npz` | `check.py` |
| For the shape | `equipment/pose_kit/bin/posedump.exe` | `clips_<number of the clips>/motion_<gender>.npz` | `build.py`, `bind.py`, `light.py` |
| A few for the fitter | `bin/posedump.exe` in the agent kit | `motion_<gender>.npz` | the fitter, and all steps for the names of the bones |

`equipment/pose_play/engine.json` names the commit that the program was built from. The commit is also a part of the name of the folder `play_…`, so it is always known which state was tested.

**The other two sets do not have the commit in their names.** A new `posedump.exe` alone does not renew them. The shape of a garment would then come from the old motion and its test from the new one, and nothing would report this. The steps below throw these files away for that reason.

The poses have to come from the same state of `body_motion` and `asset_ja` as the game that players get. To renew them after a change of these crates, do the following.

1. Build the program from a clean checkout of the branch that the game is built from, with `cargo build --release -p motion_audit --example posedump`. The result is `target/release/examples/posedump.exe`.
2. Copy it to `equipment/pose_play/bin`, and write the full number of the commit into `equipment/pose_play/engine.json`.
3. Delete `clips_*/motion_*.npz` and `motion_*.npz` in `equipment/fitting/cache`, and run `new_body.py poses`. It puts the new program into the other two folders and makes all three sets for both bodies. This takes a few minutes and works only on Windows. The other machines need the finished pose files and `engine.json`.
4. Look at the dates of the files in `clips_*`. Both have to be new before a garment is built.
5. Build every garment again with `rebuild.py`. All steps that read the poses are due, from `build` to `check`.

When a new body comes at the same time, do steps 1 and 2 first and then follow the next section. `rebuild.py --body` throws away the poses of each body that has changed. The files of a body that has not changed stay old, so do step 4 there too.

### A new body

Every garment is cut and bound on the two bodies, so a change of a body makes all garments due. One command takes the new body over and builds them again:

```
$PY rebuild.py --body <body folder> --mod <character mod> --show      # only tells which files are new
$PY rebuild.py --body <body folder> --mod <character mod>             # copies the body and builds everything that it changes
```

`--body` names the work folder of the body tools (`tools/mpfb_mannequin/work_mpfb` of another checkout), or one exported body in it, such as `motion/mod16`. In the second case, the parts of the body lie beside it in
`motion/mod16_tmp`. `--mod` names the character mod with the same body. Both folders are only read.

The command works in this order:

1. It compares all files of the body with ours. It stops when the models are new and no character mod is named.
2. It asks whether the sliders belong to the body (`new_body.py fits`). It stops before it copies anything when they were made for another shape. The body tools then have to make the sliders again
   (`shape_space.py` and `sliders.py`).
3. It stops when the character mod has files that `mod_remade` does not know, and lists them. `--add` takes them as well.
4. It puts the new files in the place of the old ones. It never writes over a file in its place, because several mods can share one file on the disk.
5. It throws away the stored poses and gloves of each body that has changed, and makes the shared files again (`new_body.py`). These are the slots for hilts and bags, the poses of the test clips, the files of the bare body in
   `mpfb_gear`, and the heads that the masks are built on. This takes about 3.5 minutes.
6. It builds every garment again. The weapons and the masks are finished and keep their files. When the heads have changed, `--weapons` builds the masks again too. Weapons and hilts do not depend on the body.

The newer bodies have more than 40 helper bones with names that begin with `hlp_`. The skin of the arms and legs hangs on them. No clip moves them, so `posedump.exe` has to work them out. `new_body.py` puts the program
that knows them into the folders of the poses, and it stops when no helper bone moves.

A stiff plate or buckle hangs on one bone, and the outfit file names an ordinary bone for it. On a body with helper bones, `bind.py` compares this bone with the helper bones that carry the skin below the plate
(`best_bone`). It takes the bone whose movement stays closest to that skin over all test clips. A body without helper bones keeps the bone of the outfit file.

## Keys of a dressed body

The engine puts a dressed body together while the game runs. It starts with the hero body, moves it to the sliders of the person, adds the meshes of the outfit and takes the covered skin out. `character_gen::person` does this.

Two people can wear bodies that come from the same file and still have different meshes. A cache that used the name of the file would then give one person the parts of the other. The name of a dressed body therefore has a key behind a `#`, for example `p_bastilaba_lod1#b3e41670893c0353`. The key stands for the sliders, the outfit, the look and the textures of the skin. The name in front of it tells the detail levels apart. Two models with the same name are always the same model.

| Need | Use |
|---|---|
| A key for a cache of things that were made from a body | `ModelIr::name` as it is |
| The name of the file, for example for `models/<name>.toml` or for the profile of a robe | `asset_odyssey::model::file_name(&ir.name)` |

A head that no slider moves keeps the name of its file.

## A dressed body in the game

`kjk_game::remade` makes the dressed bodies. It runs on the threads that load a character, and it keeps the last 24 bodies. Ten soldiers in the same armour therefore wait for one body and share it. A body that a character still wears is found again even after it has left the list. The meshes on the graphics card are shared in the same way, through `SharedImages::body_meshes` and `SharedImages::body_shadows` in `kjk_game::scene`.

| Part | Where | What it does |
|---|---|---|
| Tables, files and bodies in memory | `kjk_game::remade` | `dressed` gives the body for a character and its item, `head` the head, and `of` finds the body of a model by its name. |
| Detail levels | `game_render::body_levels` | The full model is shown up to about 6 metres, the first smaller one up to about 25 metres, and the last one beyond that. These distances are for a picture with a height of 1080 pixels. All levels hang on one skeleton. |
| Appearing during play | `kjk_game::arrival` | The thread that loads a character also builds its meshes, fits its ragdoll and measures its hips for a hilt on the belt. It also finds the bones that each of the character's animations moves (`kjk_game::clips_ahead`), because a humanoid has more than 300 of them. The frames after that hand the meshes and textures to the graphics card in portions of 8 MB. The character appears once all of them are there, and one frame shows one new character at most. When another character brought the same texture before, another thread frees the second copy. |
| Loose cloth | `kjk_game::remade::loose` | It gives the solver of the outfit's cloth together with the solver of the hair. The cloth keeps off the weapons in the hands, on the thighs and on the back (`Wielded::weapon_capsules`). A skirt does not feel a lightsaber on the belt, because the hilt lies on the skirt. The same is true for the part of a coat that hangs around the hips. Sleeves and capes keep off it. A rod stands for each sword and each staff, and it reaches from one end of the weapon's model to the other. |
| Bones that only clothes use | `character_gen::dressing::add_outfit` | A garment is tied to the places that the bones have in its own file. When no skin of the body hangs on a bone, the bone takes its place at rest from the first outfit that uses it. On the woman's body, this is the bone `neck_g` in the collar, which rests 6 cm away from the neck of the hero head in the file of the body. The sliders then move the bone from its new place. When two outfits have such a bone more than 0.1 mm apart, the second one cannot be put on, and the message names the bone. A bone that the skin of the body uses always stays at its place. |
| Helper joints of stiff plates | `character_gen::helper_joints`, `game_render::helper_joints` | They are worked out after the animation, the face and the look-at movement have moved the bones, and before the shadows and the skins are drawn. All detail levels share them. On a cut limb, a helper joint belongs to the limb of the bone with the largest share. When the limb does not have all bones of the joint, the plate keeps the place on that bone that it had at the moment of the cut. A `dump` tells in `facts.helper_joints` how many bodies have joints, how many joints there are, how many milliseconds the last frame worked on them (`ms`), and how far a plate was from its place when the frame was drawn (`off_mm`). In Studio, `character clothes check` measures the same distance. |
| Arms out of thick clothes | `character_gen::arms_out`, `kjk_game::arms_out` | The upper arms are turned outward by the number in `arms_out`. This happens after the animations have moved the bones, and before the loose cloth is worked out. Only what is drawn changes, and the hits of a fight stay the same. A `dump` tells in `facts.arms_out` how far each arm is turned. |
| Boots on the floor | `character_gen::undressed` | The code of `docs/BODY-MOTION-PLAN.md` puts the feet on the floor and the hands on a weapon. It measures the soles, the trunk, the arms and the palms on the skin, and a dressed body has no skin below its clothes. The body is therefore measured on its complete skin, without the clothes but with its shoes. The shoes are the triangles whose three corners are carried by the foot by more than half. A person in boots stands on the soles of the boots, and their hips are higher by the thickness of the soles. The character creator in Studio does the same. |
| Soft movement | `character_gen::swing`, `game_render::soft_movement` | The chest and the buttocks have four bones of their own. The points take their share from `soft_<gender>.kjkphys` and `<outfit>.kjkphys`. |
| A lightsaber on the belt | `kjk_game::hilt_stow` | The hilt hangs from the belt of the outfit, wherever that belt is on this body. It swings, and it stays clear of the hips and the legs. A thigh that comes up, for example in a roll, can still bring a plate of the armor to the hilt. The hilt then moves straight out from the hip until it is clear of the clothes, by up to 7 cm (`stow_fit::StandOff`). When loose cloth below the hilt spreads, the hilt turns outward about its loop until it lies on the cloth, and it falls back with the cloth. Cloth that bulges out beside the loop moves the loop outward by up to 13 cm. The hilt of such a body also stays above the floor. The program `cloth_check` uses the same code (`loose_wear::hilt`). |
| A pistol on the thigh, a rifle or a blade on the back | `kjk_game::stow_fit` | The outer surface of the dressed body is measured once, in its rest pose. The weapon is moved in or out and tilted by up to 14 degrees until it lies on that surface. It may sink into it by 2 mm. For a pistol the body is also measured with both legs straight down, because the clothes at the hip stand out farther over the thigh of a person who stands. The pistol then lies on the outer one of the two surfaces. The hips move against the upper back as a person moves. In each frame, a weapon on the back therefore rests on two points of the clothes, as a strap would pull it against the back (`stow_fit::Follow`). These points can also lie on the thighs, the lower legs and the feet, because a sword meets the thighs of a person who sits, and a staff meets the feet of a person who kneels. The lower end turns by up to 12 degrees toward the body and by up to 25 degrees away from it. A body that is not dressed carries these weapons at the places that KOTOR's bodies have. |
| Colours of a person | `character_gen::person::Figure` | The tone of the skin and the colour of the underwear come from the file of the person. The section "Colours of a person" describes them. |
| Cuts | `game_effects::severing` | Every layer gets an end of its own. RAGDOLLS.md describes them. |

In KOTOR 1, `kjk play --body p_bastilabh --head p_bastilah` shows the player as Bastila in the first texture of the item with the letter `h`. The last letter of the body's name is the letter of the item, and `p_bastilaba` is the body in underwear.

Some characters have clothing of their own. When Bastila, Carth or another companion wears common clothing, the original game shows a body model that belongs to this character alone, such as `p_bastilabb`. The table `appearance.2da` names that model. These characters keep it, and the remade clothing goes only on bodies that show the common clothing in the original game (`character_gen::people::is_common`). The common models are `pmbb` and `pfbb` with the letter of a size in KOTOR 1, and `n_commm` and `n_commf` in KOTOR 2. All bodies that the player can choose show these models, so they get the remade clothing. The same rule holds for every other letter.

A `dump` lists all dressed bodies in `facts.dressed`, the nearest one first. Each entry has the name of the body, its distance from the camera in metres, the detail level that is shown, and whether the camera sees it. `facts.characters.frame_ms` lists the times of the last 240 frames in milliseconds, the newest one last.

Three commands measure equipment without a window. All of them need a build with the feature `probes`.

| Command | What it prints |
|---|---|
| `kjk --profile <file> stow-check p_carthbh pmbam:h` | How deep a hilt, a pistol, a rifle, a sword and a staff lie in the clothes of each body, in millimetres, while it stands, walks, runs, sits, kneels and rolls. It also prints how far each weapon stands off, and how far the half of it stands off that is farther away. For the body of a player, the letter of the item stands behind a colon. `--clips` names other animations. `--fixed` leaves the weapons at the places of KOTOR's bodies, for a comparison. `--cloth` adds a second table for the weapons on the back. In it, the loose cloth moves as in the game. The first line of each weapon shows cloth that does not know the weapon, and the second line shows cloth that keeps off it. |
| `kjk --profile <file> weapon-starts w_lghtsbr_001` | Where the blades or the shots of a weapon start, in the model of the game, and how many millimetres the model of the mod moves each of these points. The model of the game comes from the game's archives, so weapons in the Override folder do not change the numbers. |
| `kjk --profile <file> equipment-check --list <file> --out <file>` | Whether every finished item of the list works in the game. The section "The check of every item" describes it. |

`KJK_BODY_LEVEL=0`, `1` or `2` shows one detail level at every distance. `KJK_SOFT_BODY=off` stops the soft movement. Both are for comparisons.

Only the full model has the bones for the soft movement, so the movement ends at the distance where the first smaller model takes over. A `dump` tells in `facts.soft_movement` how many bodies have the bones, how many of them show the full model, and how far each part moved at most since the last dump. These are the measured values for Bastila on 2026-12-23.

| What she wears | Standing still | Running with two jumps |
|---|---|---|
| Underwear with the form `supported` | chest 0.3 mm, buttocks 0.5 mm | chest 3.9 mm, buttocks 7.0 mm |
| Underwear with the form `natural` | chest 2.2 mm, buttocks 0.5 mm | chest 12.7 mm, buttocks 7.3 mm |
| `female_elegantsuit01` | chest 0.3 mm, buttocks 0.4 mm | chest 3.6 mm, buttocks 7.2 mm |

## Smaller models of weapons

Each remade weapon has three models with textures of their own. The full model keeps the name of the original. The settings file of the weapon names the other two, in the same table that heads and bodies use.

```toml
# models/w_lghtsbr_001.toml
[lod]
lod1 = "lghtsbr001m"
lod2 = "lghtsbr001l"
```

The game shows one of the three models at a time, in the hand, on the belt, on the floor and in flight. The size of a pixel at the weapon chooses the model. In a picture 1080 pixels high with a field of view of 55 degrees, the second model takes over at about 2.8 metres and the third one at about 8 metres. A larger model comes back a little nearer than it went, so that a weapon at the limit does not change all the time. `game_render::weapon_levels` makes the choice, and it uses the same rule as `game_render::body_levels`.

What the models of a weapon must have in common:

1. All three models have the same nodes with the same names, parents and places. The meshes of the smaller models hang on the nodes of the full model. The clips of the full model then move them. The game refuses a smaller model with other nodes, writes a warning, and keeps the model before it.
2. The blade, the muzzle, the place in the hand and the place on the belt always come from the full model, so they cannot move when the model changes.
3. A smaller lightsaber may keep its blade planes. The game takes them out when it loads the model, because only the blade of the full model is drawn.

A weapon without a settings file has only its one model, and nothing changes for it. `kjk_game::weapon_levels` reads the names and loads the models together with the full one.

`KJK_WEAPON_LEVEL=0`, `1` or `2` shows one model at every distance. The checks are in the group `weapon levels` of `kjk sim probes`.

A mask has three models in the same way. Its settings file is `models/i_mask_001.toml`, for example.

## A mask on the head of a hero

A mask hangs at the node `gogglehook` of the head. The faces of two heroes differ by up to a centimetre at the same distance from this node, and their hair can reach farther out than the mask. `kjk_game::mask_fit` takes care of both when the game loads a character.

**The distance to the face.** The settings file of a mask can say how near the mask comes to the skin.

```toml
# models/i_mask_001.toml
[wear]
face_gap = 0.3
```

The game then measures the front of the face and the inner side of the mask. It moves the mask forward or back until the nearest place of the mask is 0.3 mm from the skin. It moves a mask by at most 10 mm. Only skin that faces the front counts for this. Skin that falls back to the side by more than 45 degrees belongs to a temple or a cheek, and it does not push the mask forward. The lashes count too, so a visor does not touch them. A mask without this key stays where it hangs. A helmet or a hood that does not rest on the face should not have the key.

**Wide heads.** The sliders of the head can make the temples, the cheeks and the ears up to 3 cm wider than a mask. The game does this for every mask, and it needs no key. It measures the skin and the mask along 100,000 lines that go outward from the middle of the head. Where skin would come through the mask, that place of the mask moves out until it is 0.3 mm from the skin. The mask within 12 cm of this place bends along, by less the farther away it is, so nobody sees a dent. The front of a mask therefore keeps its form when only the temples are wide. A thick cushion may take the skin in, because nobody sees that. It moves only until 5 mm of it are above the skin, so the ear pieces do not stand off the head because of an ear below them. A mask moves out by at most 30 mm. The two smaller models get the same shape.

**Narrow heads.** The side pieces of a mask would float beside a narrow head. The settings file can say how near they come.

```toml
# models/i_mask_008.toml
[wear]
side_gap = 3.5
```

The game then makes the whole mask narrower until its nearest place is 3.5 mm from the skin. It makes a mask at most 20% narrower, and never wider. The key is for masks that hold on to the sides of the head. A mask that lies on the face does not need it. Take the distance that the mask has on the head for which it was made, so that nothing changes there. These are 3.5 for 008 and 009, 1.0 for 011, and 2.0 for 014.

**The band around the back of the head.** The backs of two heads differ by up to a centimetre too. The settings file can name the mesh node of a band, and how far the band lies from the skin.

```toml
# models/i_mask_008.toml
[wear]
band = "Object04"
band_gap = 0.3
```

The game measures the skin and the inner side of the band at 180 angles around the head. At each angle, it moves the band out or in until it is 0.3 mm from the skin. The band keeps its thickness and its height. It moves by at most 30 mm. From the back of the head to each side, the game measures only until the ear begins. In front of that, the band moves as far as it does just behind the ear, so it does not jump over the rim of the ear. The ends of the band should therefore lie inside the ear pieces of the mask, where nobody sees them slide.

The band of the two smaller models moves by the same distances as the band of the full model. The node of the band has to be the same one in all three models. Each head that changes the shape of a mask gives it a name of its own, such as `i_mask_008#5f0c91d2a1b3c4d5`, because characters share the meshes of models with the same name.

**The size of the head.** The slider `head_size` makes a head up to 8% larger or smaller, and the sliders of the body change the size of the head a little too. A mask gets the same size as the head. It grows around the node `gogglehook`, which moves with the face. The face file of the head carries this number as `larger`, also for a head that kjk Studio bakes.

**The hair.** Hair that would come through the mask is pressed against the head, and it then ends 1.5 mm below the inner side of the mask. The game measures the hair along lines that go outward. Above the middle of the head, these lines start at the middle. Below it, they are level and start at the upright line through the middle. A ponytail that hangs down behind a mask is therefore not below the mask, and it keeps its form. The hair beside the mask rises again from the edge of the mask. The mask has no effect on hair that is 5 cm away from it. No hair is left out, so a character with a small mask keeps all of it. The order of the strands stays the same, so an outer strand stays above an inner one. The points of a long strand can be 3 cm apart, and the strap of a mask can be 5 mm high. The game therefore cuts the triangles of the hair near the mask into smaller ones, until the hair under the mask lies nowhere more than 0.8 mm above its pressed form. Farther from the mask, more is allowed. An edge of 3 mm or less is not cut. Hair beside the mask lies 0.5 to 1.1 mm above the skin and never behind it, so an ear beside an ear piece stays covered. The game measures the skin every 1.3 mm for this, because the rim of an ear is only about 4 mm wide. It also cuts the triangles there that would go more than 1 mm below this height. Under the mask, the hair stays below the outer side of the mask, also where an ear comes close to that side. The hair of a head gets about 21% more triangles from all these cuts, and at most 43% more. The hair of the smaller models gets about 40% more, and at most 74% more. This works for the parts `hd_hair`, `hd_loose`, `hd_gold` and `hd_beard` of a head. The strands that swing start from the pressed shape too.

The heads of the original games do not have these parts, and nothing changes on them. The checks are in the group `masks` of `kjk sim probes`. The owner has not approved these checks yet.

## The check of every item

`equipment-check` goes through the list of all items for the game of the profile. It equips each item by its item file from the plain game, on the usual man and the usual woman. It makes no pictures. The owner has not approved this check yet.

```bash
E=tools/mpfb_mannequin/work_mpfb/equipment
target/dev/release/kjk.exe --profile $E/check_k1.toml equipment-check --list $E/list.json --out $E/game_check.json
target/dev/release/kjk.exe --profile $E/check_tsl.toml equipment-check --list $E/list.json --out $E/game_check.json h_01 hilt
```

Names at the end choose the rows. Each one can be a row such as `h_01`, a design such as `h`, or a kind such as `hilt`. The rows that were not chosen keep their results in the file, and so do the rows of the other game. The best use after a finished design is therefore a run with the name of the design. `--threads` says how many threads work at once, and 6 is the usual number.

| What it checks | For |
|---|---|
| The remade model is used and not the one of the original | All items |
| Every texture was found, and no side of a texture is larger than its budget | All items |
| The triangles of each detail level are within the budgets of EQUIPMENT-PLAN.md | All items |
| The end of a cut upper arm, forearm, thigh and lower leg is closed | Clothes and armor |
| The ends of six cuts of a lightsaber through the whole body are closed: from the shoulder to the hip, from the hip to the shoulder, from the head to the leg, through the waist, and down the left and the right side | Clothes and armor |
| No part of a closed end reaches from one loose piece of the body to another one, or from a forearm or a lower leg to the trunk. Otherwise it is pulled out into a sheet when the body falls apart. At most 1 square centimetre may do so. | Clothes and armor |
| Clothes and armor stay with their piece of the body after a cut. The check moves every loose piece away and turns it. At most 5 square centimetres may stay behind. Then it bends the joints of the ragdoll in each piece too, and at most 50 mm of a cut edge may leave the outline of the closed end beside it. | Clothes and armor |
| Every bone that holds a garment rests on the dressed body within 0.1 mm of its place in the file of the garment, at all three detail levels. The check also compares points 10 cm away from the bone, so it finds a bone that has the right place and a wrong turn. | Clothes and armor |
| Every point of a plate on a helper joint lies within 1 mm of its place while the person kneels and kicks. The check works out the places a second time, in another way than the game. | Clothes and armor |
| A pistol on the thigh and a hilt on the belt do not sink into these clothes | Clothes and armor |
| The part in the hand has the size of the original | Weapons |
| The weapon does not sink into the clothes on the hip, the thigh or the back while a person stands and walks. `stow-check` measures the other movements. | Weapons |
| The blade or the shot starts at the same point as in the original | Weapons |
| The front has the size of the original | Masks |

Loose cloth, such as the skirt of a robe, does not move in this check. In the game it gives way to a weapon. So the check compares a weapon only with the firm clothes. When loose cloth is the nearest thing to a weapon, the weapon does not count as one that stands off.

A pistol may lie 12 mm deep in firm clothes, because the thigh turns below the clothes at the hip while a person walks. A sword or a rifle on the back may lie 10 mm deep, a staff 13 mm, and a hilt on the belt 5 mm. The nearest point of each weapon may stand at most 30 mm off.

A run with a row of common clothing, such as `b_01`, also checks who gets the remade clothing. Each companion with clothing of their own has to keep it and still get the remade light armor. Each body that the player can choose has to get the remade clothing. The results stand under `characters` in the file.

The file with the results has the names of the rows from the list. For each row and each game it says `passed`, `failed` or `missing`, what is wrong, and the measured numbers. A row is `missing` when nobody finished its model yet. The profile has to name the folder of the remade clothes, the folder of the weapons and the folder of the masks.
