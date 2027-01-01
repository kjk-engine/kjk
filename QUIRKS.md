# Quirks

Behaviour of a reference (OpenJK, reone, xoreos or the original games) that
looks like a bug, but that kjk reproduces on purpose. The rule is in
`ROADMAP.md` under "Reference parity": by default we keep a quirk, and we fix one
only when the owner approves it.

This file lists quirks in our own words. It never quotes reference code.

## Entry format

```markdown
### Q-0001 — short name

- Reference:  which one (OpenJK, reone, xoreos, K1, TSL, JA)
- Behaviour:  what the reference does, in our words
- Expected:   what a "correct" implementation would do instead
- Status:     kept | fixed (approved YYYY-MM-DD)
- Ours:       the crate and module that reproduces it
- Evidence:   the differential probe or run that proved parity
```

Numbers are never reused. A quirk that turns out not to be one is marked
`withdrawn` with a reason; it is not deleted.

## Entries

### Q-0001 — PK3 load order folds letters to upper case

- Reference:  OpenJK (JA filesystem, both single player and multiplayer)
- Behaviour:  `base/*.pk3` are sorted by comparing names byte by byte after
  folding `a`–`z` to upper case and reading `\` and `:` as `/`. So `_`
  (after `Z`) sorts after every letter: `z.pk3` loads before `_x.pk3`, and
  `_x.pk3` wins.
- Expected:   a lower-case fold (as most case-insensitive sorts do) would put
  `_x.pk3` before `a.pk3`.
- Status:     kept
- Ours:       `vfs::ja::pak_order`
- Evidence:   archives we built ourselves load in the order
  `a < assets0 < B < bad < z < _x`

### Q-0002 — Saber blade axis: single player and multiplayer agree

- Reference:  OpenJK (JA cgame, game and Ghoul2)
- Behaviour:  both read the blade's direction from the hilt's `*blade1` bolt.
  Single player takes the bolt's negative X axis, with a note that the GLM
  exporter turned the tag. Multiplayer asks for its negative Y axis, but
  multiplayer's `G2API_GetBoltMatrix` (the server's and the renderer's)
  turns the axes it returns a quarter unless `G2API_BoltMatrixSPMethod` was
  called, which the game and cgame never do: multiplayer's −Y is the raw
  bolt's −X, single player's axis. On `saber_1.glm` that axis runs up the
  hilt.
- Expected:   one axis for both, the one that runs along the hilt.
- Status:     not a divergence (this entry once said multiplayer's axis
  pointed sideways, from reading the axis name without the bolt query's
  turn; kept here so the number stays taken).
- Ours:       `game::viewer_ja::hilt` (the raw bolt's −X);
  `sim::skeleton` (the bolt query's turn, then −Y), docs/SKELETON-SIM.md
- Evidence:   `kjk sim skeleton`: the sim's blade, turned as
  multiplayer's query turns it, agrees with Ghoul2's method in `f64` within
  0.2°.

### Q-0003 — Backward animation sequences start one frame past their range

- Reference:  OpenJK (JA cgame and Ghoul2, single player and multiplayer)
- Behaviour:  a sequence with a negative rate in `animation.cfg` is handed to
  Ghoul2 as running from `first + count` down to `first`, and Ghoul2 shows
  frames from the start down to one above the end. So it opens on the frame
  just after its range (the first frame of the next sequence in the GLA) and
  never shows its own first frame. Forward sequences show `first` to
  `first + count − 1`. Frame times are `ceil(1000 / fps)` ms, or `floor` for
  a negative rate, so a 132 fps sequence runs at 8 ms a frame.
- Expected:   a backward sequence shows the same frames as the forward one,
  last to first.
- Status:     reproduced only on request (`asset_ja::g2::Player::quirks`,
  `kjk rig --quirks`, `kjk play --quirks`).
  The stray frame is the first of the next sequence, and running from it
  into the sequence's own last frame can swing a bone half a turn in one
  frame: in the medium style's `BOTH_T2_BR_TR` the right thigh turns 150°
  in 34 ms. Multiplayer's cgame blends every change over 100 ms, which only
  softens it; single player does not blend backward sequences at all. By
  default a backward sequence shows its own frames, last to first (the
  owner's no-jank rule, 2026-09-30). `asset_ja::playback` still lists the
  game's frames.
- Ours:       `asset_ja::playback`, `asset_ja::g2::Player`
- Evidence:   `BOTH_T2_BR_TR`, 7 frames at −30 fps in the medium-style
  combo

### Q-0004 — Ghoul2 weighs the captured blend pose's two frames the wrong way round

- Reference:  OpenJK (Ghoul2's bone animation setting and bone transform)
- Behaviour:  when a new animation blends in, the bone keeps the frame its
  old animation was on (say 10.3) and the next one (11.3). The frozen pose
  mixes the two whole frames with the fraction (0.3) on the first and the
  rest (0.7) on the second, so it sits nearer frame 11 than frame 10.
- Expected:   0.7 on frame 10 and 0.3 on frame 11.
- Status:     reproduced only on request (`asset_ja::g2::Player::quirks`,
  `kjk rig --quirks`, `kjk play --quirks`).
  Caught exactly on a frame, the frozen pose is the next frame, a whole
  frame ahead of where the body was, so every blend starting on a frame
  boundary jolts (3300 m/s² at the left hand when a swing starts on the
  run, 1300 without). By default the weights are the right way round.
- Ours:       `asset_ja::g2::Player::pose`

### Q-0005 — A saber lights and goes out at a speed that depends on frame rate

- Reference:  OpenJK (JA multiplayer's gradual blade length, run once per
  client frame)
- Behaviour:  each frame the blade grows (or shrinks) by 0.01 × the
  milliseconds since it started moving, at least 0.2 units, after a first
  one-unit step. The step is per frame, not per millisecond, so a faster
  client lights its saber sooner (a 40-unit blade takes about 0.37 s at
  60 fps).
- Expected:   the same speed at any frame rate.
- Status:     kept, evaluated at 60 fps so every machine and every shot sees
  the same blade
- Ours:       `asset_ja::blade_lengths`

### Q-0006 — The staff's leaping attacks leave the ground before their animations do

- Reference:  OpenJK (JA multiplayer's movement-driven attack choice and the
  back-flip attack start the move; the saber-move command logic drives
  it)
- Behaviour:  the butterflies set the player flying at once (190 units/s
  sideways; right 350 up, left 250) and the back-flip attack at 500 up,
  while their animations still stand and wind up. The body floats through
  the wind-up (the right butterfly about 1.9 m up), lands, and the
  butterflies hop again for the spin they animate (250 or 350 up, only if
  standing within a stretch of the legs timer). Landing does not interrupt
  them (special jumps).
- Expected:   the leap timed to the animation, as the dual attack and the
  forward staff attack wait for theirs.
- Status:     kept
- Ours:       `game::rig_timeline` (`Builder::driven`), `game::rig_ground`
  hops

### Q-0007 — A thrown saber jumps back when it turns for home

- Reference:  OpenJK (JA multiplayer's thrown-saber first-throw and touch
  handling)
- Behaviour:  on the way out the saber's worked-out origin is refreshed
  only when it thinks, every 100 ms. When it turns back, its trajectory
  restarts from that origin, where it was at its previous think, and stays
  there for one more think: it jumps back up to 50 units (about 1.3 m at
  500 units/s) and hangs for 100 ms before flying home.
- Expected:   turning back from where it is.
- Status:     fixed (approved 2026-10-03, the owner's saber combat quirks
  review): by default it turns back from where it is and flies home at once,
  with no hang; `quirks` keeps JA's jump back and hang. (The sim's thrown
  saber, `sim::combat::saber::throw`, always turned home at once.)
- Ours:       `game::saber_flight`

### Q-0008 — A sped-up transition's move timer is not its played length

- Reference:  OpenJK (JA multiplayer's saber transition-animation start and final
  animation setting)
- Behaviour:  the fast style plays transitions at 1.5× and the strong
  style at 0.75×. The move timer adds `hold − hold × speed` to the hold,
  i.e. scales it by `2 − speed`, not `1 / speed`: a fast transition hands
  over to the next move after half its hold while it takes two thirds of it
  to play (cut three quarters of the way through); a strong one after 1.25
  of it while it takes 1.33.
- Expected:   the hold divided by the speed.
- Status:     kept (it is the fast and strong styles' rhythm)
- Ours:       `asset_ja::move_hold_ms`, `game::rig_timeline`

### Q-0009 — Deaths start without a blend

- Reference:  OpenJK (JA multiplayer cgame's animation blending and its
  in-a-death-animation test)
- Behaviour:  every other animation change blends in (100 ms, 200 for
  flips); into or out of a death the blend is dropped, so the body snaps
  from whatever it was doing to the death's first frame (26 000 m/s² at the
  left hand going from the ready stance into `BOTH_DEATH1`).
- Expected:   a blend like any other change.
- Status:     reproduced only on request (`asset_ja::blend_ms`'s `quirks`,
  and a steered bake's `g2::Look::quirks`: `kjk rig --quirks`); by default
  deaths blend in over 100 ms
- Ours:       `asset_ja::blend_ms`

### Q-0010 — A backward sequence's blend starts from a whole frame

- Reference:  OpenJK (Ghoul2's bone animation setting)
- Behaviour:  when a new animation blends in over one playing backward, the
  pose it starts from is the whole frame below where the old one was, not
  the pose it showed: the body jumps up to a frame ahead at the switch (15
  cm at the hand when the fast style's attack cuts into `BOTH_T1_BL_T_`,
  which plays backward at 1.5×).
- Expected:   the pose the bone was showing.
- Status:     reproduced only on request (`asset_ja::g2::Player::quirks`,
  with Q-0003 and Q-0004; `kjk rig --quirks`, `kjk play --quirks`); by
  default the shown pose
- Ours:       `asset_ja::g2::Player::set`

### Q-0011 — The spine turns only 90% of the way to the view

- Reference:  OpenJK (JA multiplayer's client spine and neck angles)
- Behaviour:  the yaw between the legs and the view is shared up the spine
  as 45% (lower lumbar), 35% (upper lumbar) and 20% (thoracic), which the
  code says must add up to the whole. The neck's share is then averaged
  into the thoracic's: with no look target the neck adds nothing to the
  yaw, so the average halves the thoracic's 20% to 10%, and the upper body
  stops 10% short of the view (6° while strafing, the legs 60° off).
- Expected:   the whole yaw up the spine.
- Status:     kept (smooth, and small)
- Ours:       `asset_ja::angles::player_angles`

### Q-0012 — Running backward diagonally, the legs turn by the keys, not the travel

- Reference:  OpenJK (JA multiplayer's player angles)
- Behaviour:  the legs turn toward the line the velocity runs along, and
  for the backward diagonals (`movementDir` 3 and 5, from the keys) the
  other way, so their back faces the travel. The flip follows the keys at
  once while the angle follows the velocity, which takes a fifth of a
  second to come round: pressing back-right while running ahead-left turns
  the legs 90° the wrong way and back again.
- Expected:   the flip once the velocity points behind.
- Status:     reproduced only on request (`angles::Moment::quirks`,
  `kjk rig --quirks`); by default the legs flip while the keys hold
  backward (directions 3 to 5) and the velocity points behind
- Ours:       `asset_ja::angles`
- Evidence:   the rig's `look` timeline, back right from ahead left

### Q-0013 — Legs whose aim jumps past 90° snap

- Reference:  OpenJK (JA multiplayer's swing angles for the legs' yaw)
- Behaviour:  the legs swing toward their aim at 1.3°/ms but are never left
  more than 89° behind it. Their aim jumps 120° when a strafe reverses (60°
  one side of the view to 60° the other, as the velocity passes zero), so
  the legs snap 31° in one frame, then swing the rest.
- Expected:   the swing the whole way.
- Status:     reproduced only on request (`angles::Moment::quirks`,
  `kjk rig --quirks`: 9 700 m/s² at the right foot in `look`'s strafe
  reversal, 2 000 without)
- Ours:       `asset_ja::angles`

### Q-0014 — The spine's motion correction switches on and off at once

- Reference:  OpenJK (JA multiplayer's client spine angles)
- Behaviour:  while legs and torso play different animations, the spine is
  turned back by the torso animation's `Motion` bolt (the legs' pelvis
  against the one the torso animation was made on). The test is on the
  animations' names, so the correction vanishes in the frame the two
  become the same, while the pelvis still blends: the lower lumbar snaps
  16° when a swing on the run ends in the ready stance (9 100 m/s² at the
  right hand).
- Expected:   the correction easing out as the animations blend.
- Status:     reproduced only on request (`angles::Moment::quirks`,
  `kjk rig --quirks`); by default it eases in and out over 100 ms (the
  cgame's blend), the last correction held while it eases out
- Ours:       `asset_ja::angles`
- Evidence:   the rig's `showcase` timeline at 4 020 ms

### Q-0015 — Multiplayer's lightning never branches

- Reference:  OpenJK (JA multiplayer renderer's electricity surface and its
  bolt segments)
- Behaviour:  an electricity primitive flagged to branch (`usePhysics` in an
  effect file, as the force lightning's are) forks off side bolts only
  while a budget of forks lasts. Single player's renderer fills the budget
  (three) for each bolt; multiplayer's never sets it, so its lightning
  never forks.
- Expected:   the forks the effect files ask for.
- Status:     fixed (approved 2026-10-03, the owner): a branching bolt
  gets single player's budget of three forks; multiplayer's other rules
  (its 20-unit steps, the 0.94 draw, the width left) decide where they
  fall (docs/FX-SPEC.md, "Lightning").
- Ours:       `asset_ja::fx::bolt` (`Walk::wander`)
- Evidence:   `kjk rig a --moves force`, the lightning before and after
  the fix

### Q-0016 — The third-person camera is pulled into the player under a low ceiling

- Reference:  OpenJK (JA multiplayer cgame's third-person view offset and
  its damping)
- Behaviour:  the camera's place is found by backing off from where its aim
  point would be with nothing in the way (16 units above the eye), and the
  trace from the aim point as it is (stopped under the ceiling) to that
  place runs into the ceiling. Crouching into a tunnel lower than the aim
  point brings the camera into the player's back for as long as the
  tunnel lasts, and the camera shows the inside of the body.
- Expected:   the camera backing off below the ceiling.
- Status:     reproduced only on request (`kjk play --quirks`); by default
  the camera backs off from the aim point as far as the ceiling lets it
  rise, level with it and then up or down (a ceiling stops the rise, not
  the way back)
- Ours:       `game::play_view` (`View::third_person`)
- Evidence:   the `course` stage's tunnel, 6 to 7.5 s

### Q-0017 — A blend set while another is under way pops

- Reference:  OpenJK (Ghoul2's bone animation setting)
- Behaviour:  a new animation blends in from the frame the bone's previous
  animation is on, even while that animation is itself still blending in:
  the pose on screen (mostly the animation before) is dropped for a frame
  of the one barely started. The torso follows the legs a movement step
  later, so landing from a fall while running (the torso plays the landing
  for one 8 ms step, then the run) pops the arms: 68 cm at the left hand in
  10 ms.
- Expected:   the blend starting from the pose shown.
- Status:     reproduced only on request (`g2::Player::quirks`,
  `kjk play --quirks`, `kjk rig --quirks`); by default a blend set mid-blend starts from the
  pose shown
- Ours:       `asset_ja::g2::Player::set`; the sim's skeleton blends from the
  pose shown too (Q-0081)
- Evidence:   the `course` stage's 1.7 m drop, 4 390 ms

### Q-0018 — The slope stances step one level, then jump to the rest

- Reference:  OpenJK (JA multiplayer's stand-animation slope adjustment)
- Behaviour:  standing on uneven ground picks a stance with one foot up by
  4 to 20 units. Changing stance was meant to step a level at a time, one
  level per 100 ms; but a move that is not yet due to step sets the stance
  wanted outright, so the stepping lasts one step. Counting runs through
  the list, so a change of side first steps the wrong way for that step.
- Expected:   a level every 100 ms, toward the stance wanted.
- Status:     kept (each change blends over 100 ms: no jolt)
- Ours:       `sim::motion` (`Move::stand_on_slope`)
- Evidence:   turning on the `course` stage's 30° ramp

### Q-0019 — A capsule meets a brush's edges square

- Reference:  OpenJK (JA multiplayer collision model, a capsule's position
  test in a brush; Quake 3 sweeps the same way, see Q-0022)
- Behaviour:  each of a brush's planes is pushed out by the capsule's
  radius, and the tested point moved to the capsule's nearer sphere.
  Against a face that is exact; at an edge or corner the pushed planes
  meet square, so a capsule stops at a box's vertical edge exactly where
  the box it replaces would.
- Expected:   a round body would roll closer round the edge (by up to
  √2 − 1 of its radius running at it diagonally).
- Status:     kept
- Ours:       `collision::brush` (`Swept::Capsule`), through `Level::sweep`
- Evidence:   `kjk collision probes`, `capsule edge` (and `capsule slope`
  for the faces)

### Q-0020 — A trace that stops short of a brush's bounds is not pulled back

- Reference:  OpenJK (JA multiplayer collision model, traces through
  brushes)
- Behaviour:  a brush is skipped unless the box the trace sweeps overlaps
  the brush's bounds. So a trace that ends in front of a face, closer than
  the clip epsilon (0.125 units) but not touching it, goes the whole way;
  a player can end up nearer a wall than the epsilon, and a shallow move
  just under a ceiling is not cut short.
- Expected:   Quake 3's rule, which the epsilon exists for: any trace
  ending within the epsilon of a face stops the epsilon short of it.
- Status:     reproduced in every collision world (`BoxWorld`,
  `BrushWorld`, `Level`: `collision::reaches`); decided 2026-09-30
- Ours:       `collision::boxes`, `collision::level`
- Evidence:   `jadiff` (OpenJK's own trace code run over our
  brushes): 4 to 6 in 20 000 random traces through boxes, 1 to 2 in 3 000
  through the Endar Spire

### Q-0021 — A trace stops looking once it has nowhere to go

- Reference:  OpenJK (JA collision model, both games)
- Behaviour:  brushes are tried one by one, and the first that leaves the
  trace no distance at all (fraction 0) ends the search. A later brush the
  trace starts inside is never tried, so `startsolid` and `allsolid`
  depend on the order the map's leaf lists brushes in.
- Expected:   every brush tried; start solid whenever the trace starts
  inside any brush.
- Status:     not reproduced: every brush is tried. KOTOR levels have no
  map brush order to match; decided 2026-09-30
- Ours:       `collision::boxes`, `collision::level`
- Evidence:   `jadiff`: 4 to 49 in 20 000 random box traces,
  2 in 3 000 through the Endar Spire

### Q-0022 — Multiplayer sweeps a capsule through brushes as its box

- Reference:  OpenJK (JA multiplayer collision model)
- Behaviour:  a capsule trace honours the capsule only when it tests a
  position (start equals end); swept through a brush it clips exactly as
  the box it was made from. Single player has no capsule traces at all.
- Expected:   the capsule the trace asked for (Quake 3 sweeps it, pushing
  the planes out by the radius from the nearer sphere).
- Status:     not reproduced: `Level::sweep` sweeps the capsule, as the
  position test and Quake 3 do; JA's game code never traces the world
  with a capsule. Decided 2026-09-30
- Ours:       `collision::brush` (`Swept::Capsule`)
- Evidence:   `jadiff`: OpenJK's capsule answers as our box in
  19 938 to 19 995 of 20 000 random traces, 2 979 of 3 000 through the
  Endar Spire

### Q-0023 — A trigger fires whatever the height

- Reference:  reone (KOTOR triggers: entering, leaving, module transitions)
- Behaviour:  a creature is in a trigger when its position, seen from
  above, is inside the trigger's outline; the height is never looked at.
  A trigger on one floor also fires for a player on the floor above or
  below it.
- Expected:   the outline as a prism of the trigger's height (or at least
  within a step or two of its points' heights).
- Status:     fixed (approved 2026-10-03, the owner): a trigger counts a
  character over its outline and on its floor there: of the walkable
  floors over the spot (the navigation mesh), the one nearest the outline's
  points' heights; the character's is the highest at or under its soles (a
  step's slack). A floor alone over a spot is the trigger's however high
  the outline floats (the Dantooine ruins' star map, 7.5 m over its floor)
  or far the ground dips under it (Tatooine's dunes, 5 m): a plain prism of
  the points' heights would have lost those. Off the mesh, the prism, 2 m
  (`TRIGGER_REACH_M`) under and over the points.
- Ours:       `sim::module::ObjectData::contains` (through
  `sim::Level::in_trigger`): `sim` `interact`, the scripts' enter and exit,
  arrivals (`install`), `kjk playthrough`
- Evidence:   every trigger of K1's and TSL's entry areas against the
  walkable floor under it (991 and 794 triggers): none has a
  second floor under its outline, so none changes by height; a plain 2 m
  prism would have lost the star map's trigger whole and parts of 13
  more. Floors made there: 12 of 12, the floor above
  and below left out. `kjk sweep all --skip render,audit` before and after
  differs in 9 of 199 modules, all by the outline (Q-0024; the same with the
  height test off).

### Q-0024 — A trigger's outline is a fan from its centre

- Reference:  reone
- Behaviour:  the outline is cut into triangles from the average of its
  points, and a point is inside when it is in one of them. For an outline
  that is convex, or that its centre sees whole, that is the outline; for
  any other concave outline some of it is missed and some outside is
  counted.
- Expected:   the polygon itself (an even-odd or winding test).
- Status:     fixed (approved 2026-10-03, the owner): the outline is the
  polygon itself, an even-odd test (`sim::module::inside_outline`, which
  the containment audit's exits use too).
- Ours:       `sim::module::inside_outline`, `ObjectData::contains`
- Evidence:   the fan is never smaller than the polygon on shipped outlines; it
  counts more of 44 of K1's 991 triggers and 20 of TSL's 794
  (Tatooine's dune edges most, 208 000 of 274 000
  spots outside). The sweep loses 1 to 10 script runs in 9 modules,
  each a creature placed outside a concave outline but
  inside its fan entering at once (the Endar
  Spire's `end_cut2_soldier1` in `end_reinfrc`, TSL's Vaklu and Talia in
  `tr_end_riiken`, …); the Endar Spire route still meets 57 of 57 goals,
  its fights shorter by that start.

### Q-0025 — A door always opens the same way

- Reference:  reone and xoreos (xoreos marks it as not done)
- Behaviour:  opening a door always plays its first opening and takes its
  first open state (`opening1`, the `<model>1.dwk` walkmesh), from
  whichever side it is opened.
- Expected:   the door opens away from whoever opens it (its second way
  from the other side), as the two open walkmeshes suggest.
- Status:     fixed (approved 2026-10-03, the owner): a door opens away
  from its opener (a player's use, a walker running into it, a key or
  Security, a script's action with its creature): state 2 when the opener
  stands on the side its first way swings to, else 1. A door opens both
  ways when its open walkmeshes (`<model>1.dwk`, `<model>2.dwk`) stand on
  opposite sides of its closed one, each its middle 0.25 m or more off it,
  and its model has `opening2`; any other door, and one a script opens
  with no opener, takes 1. The view plays a way's clip, or the first where
  the model lacks it. Saves need no change (the snapshot's door state was
  already a byte holding 0, 1 or 2; the module digest names a door's ways
  only when it has two). No door model of K1 or TSL opens both ways (114
  models: each slides or vanishes in place; three slide their second
  opening a different length, none to another side), so every
  shipped door still takes 1.
- Ours:       `sim::module::ObjectData::opening` (`Ways`), `session::doors`
  (from the walkmeshes and clips), `sim` `interact`, `uses::use_object`,
  `world::locks`, the scripts' door changes; `game::lifecycle_view`
  (`doors`)
- Evidence:   the proving ground's door made two-way, opened from each side by a use,
  takes 1 and 2 as it should, one-way 1 from both, each state the same
  through a snapshot's bytes (6 of 6); every K1 and TSL
  door model's walkmeshes and clips (0 of 114 open both ways). `kjk sim determinism` keeps its pinned hash.

### Q-0026 — reone never loads a module's stores

- Reference:  reone (area loading)
- Behaviour:  the GIT's store list is never read, so a module's stores do
  not exist in the area (xoreos reads it).
- Expected:   stores exist like the other instances.
- Status:     not reproduced: stores are entities like every other GIT
  instance (the Endar Spire has none).
- Ours:       `sim::module` (`ObjectKind::Store`), `session`
- Evidence:   read, not run.

### Q-0027 — reone takes a door's and a trigger's tag from the template

- Reference:  reone (door and trigger loading)
- Behaviour:  the tag comes from the blueprint (UTD, UTT) and the GIT
  instance's own `Tag` is ignored; xoreos loads the blueprint and then the
  instance over it, so the instance's tag wins.
- Expected:   the instance's tag (its GIT struct is the instance).
- Status:     not reproduced: the instance's tag, else the template's
  (xoreos). A transition arriving by tag finds the door the GIT names.
- Ours:       `asset_odyssey::module` (`ModuleIr::build`)
- Evidence:   read, not run; `end_m01aa`'s transition door is
  tagged `end_door10` in both

### Q-0028 — A backward loop's first wrap starts a frame lower than the rest

- Reference:  OpenJK (Ghoul2's frame timing model)
- Behaviour:  a looping animation playing backward shows, as it runs off
  the end of its range for the first time, a mix from the range's end
  bound toward its start frame; every later wrap mixes from one frame above
  the bound. With the reference's backward range (Q-0003) the bound is the
  sequence's own first frame, so only the first wrap ever shows it.
- Expected:   every wrap alike.
- Status:     reproduced only on request (`asset_ja::g2::Player::quirks`,
  with Q-0003's range; `kjk rig --quirks`, `kjk play --quirks`). By default
  a backward sequence runs over its own frames, one lower than the
  reference's, where the bound is the neighbour sequence's frame: every wrap
  mixes from the sequence's own first frame. Before 2026-09-30 the first
  wrap took the neighbour frame without quirks too (13 601 m/s² at the right
  hand at each wrap of `BOTH_WALKBACK_STAFF`, 463 since)
- Ours:       `asset_ja::g2::BoneAnim::timing` (docs/G2-SPEC.md)
- Evidence:   `kjk rig a --moves
  BOTH_WALKBACK_STAFF,BOTH_WALKBACK_STAFF,BOTH_WALKBACK_STAFF` and the timing
  probe against the earlier code

### Q-0029 — A legs restart can pick up the torso's frame, then the torso restarts

- Reference:  OpenJK (multiplayer cgame's animation blending)
- Behaviour:  when the legs and torso play the same animation and the legs
  restart it (a new flip, or a restart flag), the legs pick up the frame
  the torso's bone shows, because the test meant for a speed change
  compares the new rate (frames per 50 ms, scaled) with the last set's bare
  multiplier: they differ for any sequence not at 20 frames a second, or
  scaled by a style. The torso's own restart is never picked up (its test
  cancels it), so it starts over from its first frame: the legs carry on
  mid-animation while the torso starts again, the "wobbly spine" the rule
  was written to prevent.
- Expected:   a restart starts both parts over (or picks up only on a real
  change of speed).
- Status:     reproduced only on request (`asset_ja::g2::Player::quirks`:
  `kjk rig --quirks`, `kjk play --quirks`); by default a restart starts
  over, as the torso's does. Found by the macOS fix pass's review
  (2026-09-30).
- Ours:       `asset_ja::g2::Player::set_part` (`restart_picks_up`)
- Evidence:   read in the reference; no differential probe yet.

### Q-0030 — The front of the torso's middle is "no location"

- Reference:  OpenJK (the hit location, the box method)
- Behaviour:  a hit whose direction from the body's centre lands in the
  middle band of the torso, in front and within ±0.3 to either side, falls
  through every case and reports no location; it deals × 1, as the chest
  does, but a death there picks among all the deaths at random
  (`BOTH_DEATH1` to `BOTH_DEATH25`). Ours picks among the nineteen the
  location rules use (`BOTH_DEATH1` to `BOTH_DEATH19`); the other six join
  when the sim's `Anim` gains them.
- Expected:   the chest.
- Status:     fixed (approved 2026-10-03, the owner's saber combat quirks
  review): the front of the torso's middle is the chest, so a death there
  picks by the chest's rules. A hit with no point (a power's, a blast's) or
  at the body's very centre still has no location.
- Ours:       `sim::combat::location::locate`
- Evidence:   read in the reference; no
  differential probe yet.

### Q-0031 — A hit that harms nothing still pushes

- Reference:  OpenJK (damage dealing, multiplayer)
- Behaviour:  the knockback is worked out from the damage and added to the
  target's velocity before the checks that can stop the damage (a teammate
  with friendly fire off, a god-moded or protected target): a blocked hit
  pushes as hard as a harmful one.
- Expected:   the damage that cannot land to push nothing either (arguably;
  Quake 3, which JA inherits it from, says it is on purpose).
- Status:     fixed (approved 2026-10-03, the owner): a hit the share
  refuses (friendly fire off, a plot target, the party's on a neutral
  outsider) pushes nothing; one that may harm pushes by its damage before
  the share, as before.
- Ours:       `sim::combat::damage::assess` (the push from the located
  damage, only with a share)
- Evidence:   read in the reference (the pipeline's
  order); `kjk combat force k1`: 20 JA points shove a hostile, not the
  party's neutral outsider.

### Q-0032 — Lightning and drain leave from the feet's side of the body

- Reference:  OpenJK (the lightning and drain powers, multiplayer)
- Behaviour:  levels 1 and 2 trace their line from the caster's origin (the
  middle of its movement box), not its eye, along the view; the cone of
  level 3 is measured from the origin too. Aimed at a head from close by,
  the line leaves from the waist and can pass under a ledge the eye sees
  over.
- Expected:   from the eye, as aimed shots and the other powers are.
- Status:     fixed (approved 2026-10-03, the owner): levels 1 and 2 trace
  from the eye along the view, and level 3's cone (its reach and its
  front) is measured from the eye; the bolts are drawn from the hand as
  before.
- Ours:       `sim::world::powers` (`Cast::caught`, `Scene::around_from`)
- Evidence:   read in the reference;
  `kjk combat force k1` strikes a standing target 20 times a second,
  and, with Force Lightning (level 2), strikes one aimed at the shins
  from 100 units (from the waist the line meets the floor first).

### Q-0033 — Protect stops everything above its cap for nothing

- Reference:  OpenJK (damage dealing, Force Protect)
- Behaviour:  protect counts a hit only up to its level's cap (100, 200,
  400) for its share and its FP cost, then prevents the whole rest of the
  hit as well: a hit far above the cap is stopped almost entirely, paid as
  if it were the cap.
- Expected:   the share and the cost of the whole hit, or the rest let
  through.
- Status:     fixed (approved 2026-10-03, the owner): the share and the
  cost of the hit up to the cap, the rest let through.
- Ours:       `sim::combat::force::protect`
- Evidence:   read in the reference;
  `kjk combat force k1` checks 150 points on level 1: 40 prevented
  (JA: 90).

### Q-0034 — A timesynced roll never reaches its top

- Reference:  OpenJK (the time-synced random roll)
- Behaviour:  a roll between a and b is the floor of a + r × (b − a) with r below 1, so b itself never comes up; JA's random draw there also changes the command's server time as it draws.
- Expected:   every value from a to b.
- Status:     fixed (approved 2026-10-03, the owner's saber combat quirks
  review): a synced roll comes up anywhere from a to b, both included; the
  server-time change is still not ours.
- Ours:       `sim::motion::saber` (the move step), `sim::combat::saber`
- Evidence:   read in the reference; `kjk combat
  saber` exercises the moves around it (299 checks).

### Q-0035 — Readying from a pure attack returns the wrong way

- Reference:  OpenJK (the saber transition animations)
- Behaviour:  the transition to READY from a move that is a pure attack picks S_R2L whatever the attack's quadrant.
- Expected:   the return for the attack's own quadrant.
- Status:     fixed (approved 2026-10-03, the owner's saber combat quirks
  review): readying from a pure attack takes that attack's own return.
- Ours:       `sim::motion::saber` (the move step), `sim::combat::saber`
- Evidence:   read in the reference; `kjk combat
  saber` exercises the moves around it (299 checks).

### Q-0036 — Only the fast style counts as both parts playing

- Reference:  OpenJK (setting the saber move)
- Behaviour:  the check whether the legs play the same move, and the restart check, compare the move's unshifted animation with the playing one, which is shifted by style, so they match only for the fast style.
- Expected:   the style-shifted animation compared.
- Status:     kept (parity).
- Ours:       `sim::motion::saber` (the move step), `sim::combat::saber`
- Evidence:   read in the reference; `kjk combat
  saber` exercises the moves around it (299 checks).

### Q-0037 — A bounce never re-rolls to bottom left

- Reference:  OpenJK (the bounce chosen for an attack)
- Behaviour:  the random quadrant a bounce picks for the next attack comes from a range that stops one short, so the bottom-left quadrant is never chosen.
- Expected:   any quadrant.
- Status:     fixed (approved 2026-10-03, the owner's saber combat quirks
  review): the re-roll covers bottom right to bottom left, bottom left
  included (with Q-0034's roll).
- Ours:       `sim::motion::saber` (the move step), `sim::combat::saber`
- Evidence:   read in the reference; `kjk combat
  saber` exercises the moves around it (299 checks).

### Q-0038 — Footsteps override a pain on the legs

- Reference:  OpenJK (the footsteps and pain handling in player movement)
- Behaviour:  the footstep code sets the legs' run or stand animation over a pain animation that is still playing on them.
- Expected:   the pain to play out.
- Status:     fixed (approved 2026-10-03, the owner's saber combat quirks
  review): a pain on the legs plays out under a stand, a walk or a crouch;
  only running sets the run over it.
- Ours:       `sim::motion::saber` (the move step), `sim::combat::saber`
- Evidence:   read in the reference; `kjk combat
  saber` exercises the moves around it (299 checks).

### Q-0039 — A bounce with no transition ends the move

- Reference:  OpenJK (the movement-driven attack choice and bounce handling)
- Behaviour:  an attack bounce whose table transition is none sets the move to LS_NONE instead of a ready or return move.
- Expected:   a return to ready.
- Status:     fixed (approved 2026-10-03, the owner's saber combat quirks
  review): an attack bounce with no transition to the new quadrant returns
  from where it was, to ready.
- Ours:       `sim::motion::saber` (the move step), `sim::combat::saber`
- Evidence:   read in the reference; `kjk combat
  saber` exercises the moves around it (299 checks).

### Q-0040 — Reacting to a block cancels a weapon change

- Reference:  OpenJK (the react-to-block path)
- Behaviour:  reacting to a block sets the weapon state to ready, which cancels a weapon being dropped.
- Expected:   the change to go on.
- Status:     fixed (approved 2026-10-03, the owner's saber combat quirks
  review): reacting to a block leaves a weapon change under way alone.
- Ours:       `sim::motion::saber` (the move step), `sim::combat::saber`
- Evidence:   read in the reference; `kjk combat
  saber` exercises the moves around it (299 checks).

### Q-0041 — The staff's back-flip attack is free

- Reference:  OpenJK (the staff back-flip special)
- Behaviour:  the special costs no force points, where the other specials of its kind do.
- Expected:   its share of the pool.
- Status:     fixed (approved 2026-10-03, the owner's saber combat quirks
  review): it costs the forward and back specials' quarter of the pool, and
  needs it to start.
- Ours:       `sim::motion::saber` (the move step), `sim::combat::saber`
- Evidence:   read in the reference; `kjk combat
  saber` exercises the moves around it (299 checks).

### Q-0042 — The dual jump attack starts in the air

- Reference:  OpenJK (the dual jump attack)
- Behaviour:  it starts while a jump is already under way, without waiting for the ground.
- Expected:   from the ground.
- Status:     kept (parity).
- Ours:       `sim::motion::saber` (the move step), `sim::combat::saber`
- Evidence:   read in the reference; `kjk combat
  saber` exercises the moves around it (299 checks).

### Q-0043 — A level-2 jump getup never happens after lying

- Reference:  OpenJK (the get-up checks in player movement)
- Behaviour:  after the 4 s lie time a getup with jump held and jump level 2 or more is checked, but holding jump already got the fighter up before that.
- Expected:   reachable.
- Status:     fixed (approved 2026-10-03, the owner's saber combat quirks
  review): after the down time, jump with jump level 2 or more gets up with
  the acrobatic get-up (`BOTH_FORCE_GETUP_B3`, 300 units/s up); jump below
  that the force get-up, as before.
- Ours:       `sim::motion::saber` (the move step), `sim::combat::saber`
- Evidence:   read in the reference; `kjk combat
  saber` exercises the moves around it (299 checks).

### Q-0044 — A raging character cannot be killed by another

- Reference:  OpenJK (damage dealing, Force Rage, multiplayer)
- Behaviour:  a hit on a raging client from another client is halved, then
  divided by the rage level plus one, and cannot take its health below 1
  while rage runs: only rage's own cost (which stops at 1 and ends the
  rage) and world damage remain. The two stacked factors look unintended.
- Expected:   one reduction, and death by damage as ever.
- Status:     fixed (approved 2026-10-03, the owner): a character's hit
  on a raging one, player or creature, is divided by the rage level plus
  one (not halved first) and can kill. Rage's own cost still stops at 1
  HP and ends the rage; scripts' damage (`Source::Script`, no attacker)
  is not reduced.
- Ours:       `sim::world` (`hurt`), `sim::combat::force::ForceState::raging`
- Evidence:   read in the reference;
  `kjk combat force k1` runs rage (its speed, cost and recovery), and
  the saber kills a target raging at level 1 with 1 HP (JA: its blows
  land for nothing).

### Q-0045 — A blade's extrapolated trace overshoots, and stays off for the frame

- Reference:  OpenJK (the server's saber sweep)
- Behaviour:  when a blade's sweep is extended past its old point, the extra trace reaches a fixed 16 units from the old point rather than just past the new one, and once the extension switches off it stays off for every later step and chunk of that frame.
- Expected:   an extension measured from the new point, decided per step.
- Status:     fixed (approved 2026-10-03, the owner's saber combat quirks
  review, chosen over an extension past the new point after the
  before/after video): every trace of a sweep runs from its point's old
  place to its new one, all the way, so a cut lands only where the blade
  went.
- Ours:       `sim::combat::saber::sweep`, the step's `sim::world::sabers`
- Evidence:   read in the reference; `kjk combat
  duel` exercises it among its 38 checks.

### Q-0046 — A sweep is cut by the size of its angle, not its direction

- Reference:  OpenJK (the server's saber sweep, the arc's chunks)
- Behaviour:  how finely a blade's arc between two frames is cut into traces is taken from the absolute cosine between the blade's old and new directions, so a swing past a right angle is cut as coarsely as a small one.
- Expected:   the signed angle, cutting a wide swing finer.
- Status:     fixed (approved 2026-10-03, the owner's saber combat quirks
  review): a turn is cut into chunks when the directions' dot is below 0.67,
  signed, so a swing past a right angle is cut finer.
- Ours:       `sim::combat::saber::sweep`, the step's `sim::world::sabers`
- Evidence:   read in the reference; `kjk combat
  duel` exercises it among its 38 checks.

### Q-0047 — Bolt defence falls to a level that reflects

- Reference:  OpenJK (bolt blocking)
- Behaviour:  level-1 bolt defence drops to level 0 while rising or backpedalling, and level 0 reflects a bolt straight back at the shooter, whether it met the holder's body (a block by state) or its blade; so a defence-0 lightsaber reflects every bolt that strikes it, and a level-1 defender jumping or backing off reflects perfectly. (An earlier version of this entry said a level raised past the top by a deflection property wraps to 0; JA has no such property, and ours caps it at 3: `defence::bolt_level`.)
- Expected:   level 0 never turning a bolt.
- Status:     fixed (approved 2026-10-01, the owner): level 0 turns nothing by state (a defence-0 holder, or level 1 rising or backing off, takes the bolt on the body), and a bolt that strikes the blade itself at level 0 is deflected along the holder's view (as level 2), not reflected; reflecting at the shooter is level 3's.
- Ours:       `sim::combat::saber::defence` (`bolt_level_now`, `bolt`), `sim::world::sabers::bolt_block`
- Evidence:   `kjk combat duel --only bolts,blade_bolts`: level 0 backing off
  blocks none by state; a defence-0 saber's blade deflects 18 of 18 aimed
  at it, none back at the shooter, where defence 3 reflects them.

### Q-0048 — Half the clash tree is dead in practice

- Reference:  OpenJK (the saber clash decision)
- Behaviour:  the branches of the clash decision that need an attacking blade's power below 3 never run, because an attacking blade's power is always 3 or more.
- Expected:   reachable branches for weak attacks.
- Status:     fixed (approved 2026-10-03, the owner's saber combat quirks
  review): the dead branch (A deflecting off D's blade below power 3, which
  needs a true clash, always at power 3 or more) is gone. The weak-attack
  knockaway roll stays: a blow held for a lagging player's grace and
  blocked late reaches the tree after the attack ended.
- Ours:       `sim::combat::saber::clash`, the step's `sim::world::sabers`
- Evidence:   read in the reference; `kjk combat
  duel` exercises it among its 38 checks.

### Q-0049 — When both attack, a tie knocks the swinger away

- Reference:  OpenJK (the saber clash decision, both attacking)
- Behaviour:  two attacking blades compare their power; a tie knocks the swinging side away, and the outcomes where one or both bounce can never be reached.
- Expected:   a tie bouncing both blades.
- Status:     kept (parity).
- Ours:       `sim::combat::saber::clash`, the step's `sim::world::sabers`
- Evidence:   read in the reference; `kjk combat
  duel` exercises it among its 38 checks.

### Q-0050 — The deflection routine's quadrant arithmetic

- Reference:  OpenJK (the saber deflection routine)
- Behaviour:  picking the quadrant a deflected blade goes to measures the first quadrant difference without mirroring it, its wrap for negative values does nothing, and it wraps below 0 with 7 (not 8) and not at all above 7; a result past the bottom plays move 0.
- Expected:   a symmetric difference wrapping with 8 both ways.
- Status:     fixed (approved 2026-10-03, the owner's saber combat quirks
  review): the deflection's quadrants are measured the short way round both
  ways (D's end seen from A's side for both differences) and wrap with 8, so
  it never falls past the bottom.
- Ours:       `sim::combat::saber::clash`, the step's `sim::world::sabers`
- Evidence:   read in the reference; `kjk combat
  duel` exercises it among its 38 checks.

### Q-0051 — A saber lock's delay before pushing is cleared at once

- Reference:  OpenJK (saber locks)
- Behaviour:  a lock sets a one-to-three-second delay before either side may push, then clears it in the same step.
- Expected:   the delay holding.
- Status:     kept (parity).
- Ours:       `sim::combat::saber::lock`, the step's `sim::world::sabers`
- Evidence:   read in the reference; `kjk combat
  duel` exercises it among its 38 checks.

### Q-0052 — A no-winner top-lock break knocks down one side

- Reference:  OpenJK (saber locks)
- Behaviour:  when a top lock breaks with no winner, the side in the BF1 role plays a knockdown animation all the same.
- Expected:   both sides parting evenly.
- Status:     fixed (approved 2026-10-03, the owner's saber combat quirks
  review): a top lock breaking with no winner plays the break on both sides;
  neither is knocked down.
- Ours:       `sim::combat::saber::lock`, the step's `sim::world::sabers`
- Evidence:   read in the reference; `kjk combat
  duel` exercises it among its 38 checks.

### Q-0053 — The lock-loss disarm is almost unreachable

- Reference:  OpenJK (saber locks)
- Behaviour:  the loser of a lock is disarmed only if it cannot be knocked down, which ordinary fighters always can.
- Expected:   a disarm chance for every loser.
- Status:     kept (parity).
- Ours:       `sim::combat::saber::lock`, the step's `sim::world::sabers`
- Evidence:   read in the reference; `kjk combat
  duel` exercises it among its 38 checks.

### Q-0054 — A circle lock's loser forgets it was blocked

- Reference:  OpenJK (saber locks, the circle locks)
- Behaviour:  when a circle lock ends, the loser's blocked state is cleared along with the lock, so it recovers as if nothing had held its blade.
- Expected:   the loser kept blocked for its recovery.
- Status:     fixed (approved 2026-10-03, the owner's saber combat quirks
  review): a circle lock's loser does nothing (its weapon timer held) until
  its broken move has played.
- Ours:       `sim::combat::saber::lock`, the step's `sim::world::sabers`
- Evidence:   read in the reference; `kjk combat
  duel` exercises it among its 38 checks.

### Q-0055 — Air kicks all guess forward, and the spin kick's names disagree

- Reference:  OpenJK (kicks)
- Behaviour:  a kick in the air takes its direction as forward whatever the movement keys say, and the spin kick's labels and the turns it makes do not match.
- Expected:   air kicks by the keys; matching labels.
- Status:     fixed (approved 2026-10-03, the owner's saber combat quirks
  review): air kicks go the way their animation (picked from the keys) goes;
  the spin kick turns clockwise 45° a slice, round the compass.
- Ours:       `sim::combat::saber::kick`, the step's `sim::world::sabers`
- Evidence:   read in the reference; `kjk combat
  duel` exercises it among its 38 checks.

### Q-0060 — A block by state is crushed by any stronger attack

- Reference:  OpenJK (the legacy block feeding the clash tree)
- Behaviour:  when a defender turns a blow by state (not attacking, facing it), the tree's blocking branch smashes its parry at once whenever the attacker's animation power and offence beat the defender's style and defence; the swing goes on and lands through the broken parry. Below defence 3 nearly every block against a proficient attacker is a broken parry: an idle defence-1 or defence-2 defender facing 13 strong medium swings took 10 hits, the block reading on screen as a hit.
- Expected:   a block holding the blow it meets.
- Status:     fixed (approved 2026-10-01, updated 2026-12, the owner): a block by state holds ordinary swings; the crush applies when blades truly met (a clash), to a special, or on the first hit of a strong-style swing when the attacker's animation power plus offence exceeds the defender's style plus defence by at least `sabers.clash.state_crush_margin`. A second blow while the parry still plays still breaks it (the tree's fifth branch, JA's "a parry stops one hit").
- Ours:       `sim::combat::saber::clash::resolve`
- Evidence:   `kjk combat duel --only blocks` (the check "holds every blow no clash crushed" at defence 2 and 3: blows after a true clash in the same swing may land).

### Q-0070 — A player's own bolt shows only when the server's snapshot has it

- Reference:  JA (OpenJK multiplayer cgame)
- Behaviour:  the client predicts its own fire event (the muzzle flash and
  the sound play at once), but the bolt is a server entity: it is drawn
  only once a snapshot carries it, a round trip after the shot. With
  kjk's lag-compensation fast-forward the host's bolt is also already a view lag
  along its way when it first shows (about 350 units at 150 ms), and a
  target nearer than that is hit before any bolt is drawn.
- Expected:   the bolt leaving the gun when the trigger is pulled.
- Status:     fixed (owner policy on net feel, 2026-10-01)
- Ours:       `game::shots` (the own bolts from the predictions, their
  handover to the host's copy, their end on a body or wall), drawn by
  `game_effects::combat_fx`; the sim is unchanged.
- Evidence:   the same scene before and after at
  80, 150 and 250 ms round trip, and the joined player's counts (own bolts
  drawn, handed over, met, unfired).

### Q-0071 — A player's own Force effects wait for the server

- Reference:  JA (OpenJK multiplayer)
- Behaviour:  a power is started by the server's game code, not by the
  movement code the client predicts, so the client's own player shows the
  power's effects (lightning from the hand, push's distortion, grip's
  puffs) only once a snapshot carries the power, a round trip after the
  key; the hand comes up late with them.
- Expected:   the effect at the key, as the cast's animation is.
- Status:     fixed (owner policy on net feel, 2026-10-01)
- Ours:       `game_effects::force_view`, from the own character's predictions
  (`shots::OwnFire::own`); its effect on others stays the authority's.
- Evidence:   push and lightning from the joined
  player's own view at 80, 150 and 250 ms round trip, and on main (none
  drawn).

### Q-0072 — A player's own block or hit starts late, from its first frame

- Reference:  JA (OpenJK multiplayer)
- Behaviour:  the server decides blocks, bounces and hits; the client's
  own player shows them when a snapshot carries the new animation, and
  starts it then from its first frame, a round trip after the server did,
  so the pose plays the verdict late and out of step with it.
- Expected:   the verdict's animation where the server has it.
- Status:     fixed (owner policy on net feel, 2026-10-01)
- Ours:       `cast::Figure::adopt` (Q-0083): the own figure plays its
  predictions' skeleton, whose parts start where the host started them,
  so a verdict a rewind brings shows as far in as the host has it.
  `game::play_view` counts the rewrites (`play.own_rewrites`). The
  ~100 ms the wrong animation was shown stays: the client predicts no
  verdict.
- Evidence:   the duel at 150 ms before, with an earlier own start-in,
  and after (`kjk join --trace`, the own
  body's jerk p95 0.184, 0.180 and 0.123 m; at most 0.905, 0.821 and
  0.446).

### Q-0080 — The server's skeleton shrinks a bone turned far between keys

- Reference:  OpenJK (Ghoul2's bone transform on the server)
- Behaviour:  a bone's two frames, and a blend's two poses, are mixed by
  lerping their 3×4 matrices value by value. A bone turned far between them
  shrinks (to nothing at half a turn) and its axes whip round; the hand's
  tag, built from three vertices skinned by the shrunken chain, then points
  the blade almost anywhere. Against the renderer's arcs the blade's tip is
  up to 30 units off between frames and 114 in a blend (162° apart), so the
  blade that cuts is not the one drawn.
- Expected:   bones turned along arcs at full size, as the renderer draws
  them.
- Status:     fixed (owner policy 2026-10-01, CHARACTER-LOOK): the sim turns
  frames and blends as `asset_ja::g2` does, with `sim::math`'s trigonometry.
  Each joint stays on its parent as the lerped matrix keeps it (2026-10-29):
  its place is lerped and the translation taken from the arc's turn; a
  translation lerped alone tore the dual set's left arm to 1.2 m mid-step.
- Ours:       `sim::skeleton::turn`, docs/SKELETON-SIM.md
- Evidence:   `kjk sim skeleton`: the sim is the renderer within 0.0005
  units on frames, between frames and blending (before: 30 and 114);
  CHARACTER-LOOK journal, `probe-skeleton.txt`.

### Q-0081 — The server's skeleton pops on a change mid-blend too

- Reference:  OpenJK (Ghoul2's bone animation setting on the server)
- Behaviour:  as Q-0017, on the skeleton the server finds the blades with:
  a torso animation played for one tick (a jump's flip replaced by an
  attack) makes the next blend start from that animation's own frames, and
  the blade swings about 114° in one frame and back over 150 ms.
- Expected:   the blend starting from the pose shown.
- Status:     fixed (owner policy 2026-10-01): a blend set
  mid-blend keeps the blend it began in (`skeleton::Under`), one level deep
  (a third change within the blend falls back to the frames).
- Ours:       `sim::skeleton::Playback::set`, `sim::skeleton::turn`
- Evidence:   `kjk sim skeleton`'s "blending from a blend": 2.3
  units mean, 5.6 at most from the renderer, which keeps the whole pose.

### Q-0082 — The server's head looks at the player's position

- Reference:  OpenJK (the player angles, multiplayer game)
- Behaviour:  with no look target the server hands the player-angles routine the
  player's origin (a position) as the head's look angles. Clamped, a tenth
  of that "yaw" and roll is averaged into the thoracic's turn, so the arms,
  and the blades the server cuts with, turn by up to about 3° depending on
  where the player stands on the map.
- Expected:   the head looking level, as the cgame has it.
- Status:     fixed (owner policy 2026-10-01).
- Ours:       `sim::combat::saber::look`
- Evidence:   read in the reference; the look's spine and neck shares are
  the cgame's (`asset_ja::angles`, docs/LOOK-SPEC.md).

### Q-0083 — The blade drawn is not the blade that cuts

- Reference:  OpenJK (multiplayer cgame against the server)
- Behaviour:  the client animates every player its own way (blends of 100
  ms from the pose shown, the legs swinging after the view) while the
  server finds the blades on its own skeleton (150 ms blends, the legs at
  once): a hit can land where the drawn blade is not, and a drawn blade
  pass through a body without harm.
- Expected:   the drawn blade where the blade that cuts is.
- Status:     fixed (owner policy 2026-10-01, CHARACTER-LOOK): `kjk play`
  plays each living fighter's parts as the sim set them (`cast::Figure`,
  `g2::Player::adopt`) and turns its gripping hand onto the sim's blade (a
  reach of the upper arm and forearm, at most 30 cm at the wrist,
  `asset_ja::rig::Reach`) while its saber move cuts. Elsewhere (a start, a
  return, a transition, a flip, a run), which cut nothing, the arm keeps
  JA's pose and only the blade's direction follows the sim's: the reach
  there pulled the longer KOTOR arm up to 30 cm off JA's every frame and
  the elbow flipped (owner, 2026-10-29). With
  `--quirks` the view keeps the cgame's way.
- Ours:       `game::cast`, `game::sim_blades`, `asset_ja::rig`
- Evidence:   `kjk play --sim-blades`: the drawn blade within 1 unit of the
  sim's on average and 0° apart (duel, solo), within 4 on the module's
  saber creatures; CHARACTER-LOOK journal. 2026-10-29, the arena's nine
  medium attacks: the tips 5.5 cm apart in the swings (median; 90% within
  16.7 cm, as before), up to 31 cm (median) in the starts; elbow steps
  that outrun the hand (over 12 cm and 1.5 times the hand's, a 1/60 s
  frame) 47 → 1.

### Q-0084 — A block by state judges where the blade met a box

- Reference:  OpenJK (the saber can-block test from the saber damage check)
- Behaviour:  the block arc is judged at the hit point: in JA the point on
  the Ghoul2 model the blade's sweep met first (a per-polygon trace). The
  sim has no model to trace, only the player box (±15 units, about twice
  the body's width), so its hit point is where the sweep entered the box.
  With the blades posed where the server poses them (Q-0082), a medium
  top-down swing at arm's length reaches past the defender's middle and
  enters the box through a side face: behind the defender's middle when it
  faces the attacker (the blow lands, 5 of 11 at defence 2), ahead of it
  when it has turned away (a blow from behind blocked, 1 to 3).
- Expected:   a defender blocking the blows of those it faces, never one
  from behind.
- Status:     fixed (owner's delegation 2026-10-01, refined 2026-12; owner policy:
  defence readable over faithful): a swinging blade's arc uses a hybrid torso-cylinder check (`defence::blade_arc_check`): an attacker behind `sabers.defence.rear_floor` is never blocked even if the blade tip pokes out front, while horizontal swings intersect a torso cylinder (`sabers.defence.torso_radius`) and average that entry angle with the attacker's direction so dead-front swings stay blockable while side swings angled around the flank wrap past a guard. Vertical swings fall back to the attacker's position. The hit point still picks the parry and places the contact; bolts and thrown sabers keep their points.
- Ours:       `sim::combat::saber::defence` (`blade_arc_check`), `sim::world::sabers` (`contacts`, `turns`, `graces`)
- Evidence:   `kjk combat duel --only blocks`: from behind none blocked at
  any level; facing, defence 2 and 3 hold every blow no clash crushed.

### Q-0075 — A shot is heard three times over

- Reference:  OpenJK (JA multiplayer cgame's weapon firing and player weapon drawing, the effects' `sound` primitive)
- Behaviour:  a shot plays its weapon's fire sound in the weapon slot, and its
  muzzle flash effect is played on every client frame up to 30 ms after the
  shot; each flash plays the effect's own copy of the fire sound, nobody's,
  in no slot. At 60 frames a second a shot is heard three times at once
  (more at higher frame rates).
- Expected:   one fire sound a shot.
- Status:     fixed (approved 2026-10-03, the owner): a shot plays its
  muzzle flash once, at the shot, and its weapon's fire sound once, in the
  shooter's weapon slot; the flash's own sound primitive (its copy of the
  fire sound) is left out. The one sound plays at gain 1.4
  (`combat_fx::FIRE_GAIN`), as loud as JA's stack at 60 frames a second,
  at any frame rate.
- Ours:       `game_effects::combat_fx` (`flash`, `place_flashes`); shots found
  by `shots::shots` (`game::shot_fx` draws the ends and beams)
- Evidence:   the player's Bryar fired five times on the course, recorded at 60 and 120
  frames a second: `sound.asked` 15 fire sounds for 5
  shots before, 5 after, at both rates. Loudness of
  the 150 ms after each shot: before RMS 0.170 at 60 and
  0.223 at 120 (the stack grew with the rate), after RMS 0.125 at gain 1,
  0.176 at gain 1.4 at both rates.

### Q-0076 — Effect particles marked `usePhysics` fly through walls

- Reference:  OpenJK (JA multiplayer client effects: particle movement and the template flag parsing)
- Behaviour:  a particle collides with the level and bounces only when its
  template also says `expensivePhysics` (or `ghoul2Collision`); `usePhysics`
  alone does nothing, so the saber's blood sparks (`saber/blood_sparks_mp`,
  `usePhysics` with gravity) fall through the floor for their whole life.
- Expected:   `usePhysics` particles bounce off the level.
- Status:     fixed (approved 2026-10-03, the owner): a particle, oriented
  particle or tail with `usePhysics` (or `expensivePhysics`) collides with
  the level: each 60 Hz client frame's move is one point trace through the
  collision level (`Level`'s BVH, doors as they stand), done lazily as the
  particle is drawn and kept as legs of free flight, so its path is the
  same at any frame rate and under held time. Meeting a face it bounces,
  its velocity mirrored in the face and scaled by its own `bounce`
  (`elasticity`; blood sparks 0.3 to 0.5); leaving a floor slower than 10
  units a second it rests. A trace was chosen over a depth-buffer test: the
  level's traces are already at hand in the view, cost about a microsecond,
  and need no render readback. Bodies are not collided with.
- Ours:       `asset_ja::fx` (`Spawned::collide`, `Path`), called by
  `game_effects::combat_fx` (`draw`, its impacts)
- Evidence:   a `kjk combat duel --only blocks` bout (saber defence 0) drawn back from
  a low camera, the same moment before and after (the sparks gone
  under the floor before, lying and hopping on it after). Cost, the bout's 4 hits each forced to the heaviest blood
  (`saber/blood_sparks_mp` three times, 90 to 150 particles a hit):
  28 806 traces, at most 358 in a frame, the slowest frame's traces
  0.10 ms at 60 frames a second, 0.25 ms at 120 (the same 28 806 traces
  at both rates); the bout as played (its own sparks): 2 510 traces, at
  most 30 a frame, 0.04 ms.

### Q-0085 — A bolt leaves the shooter's eye, not its gun

- Reference:  OpenJK (the muzzle point, the cgame's missile drawing, the
  weapon ready and attack animation tables)
- Behaviour:  a shot starts at the muzzle point, a few units ahead of the
  eye along the view, and the cgame draws the bolt where it is; JA's own
  player model holds its gun up by the eye, so the two look the same. A
  KOTOR body holds the gun out at arm's length: drawn from that point, a
  bolt leaves from about the shooter's wrist, behind the gun. JA's one
  rifle pose, retargeted, holds KOTOR's longer rifles across the chest,
  tilted up and off the line of fire, the second hand short of the barrel;
  and the torso holds that pose while KOTOR has the gun put away.
- Expected:   the bolt leaving the barrel along it; a rifle held in both
  hands and aimed; no ready pose round a gun not shown.
- Status:     fixed (owner, 2026-10-01): each bolt is drawn leaving the
  gun's muzzle as drawn (the KOTOR model's `bullethook`), off its way by
  the difference and flying straight to its way 256 units out, where the
  barrel is aimed; the muzzle flash plays there too. A gun out is turned
  to that aim and kept upright, the other hand under it at the foregrip,
  each shot kicking as its blaster does; with it put away the torso
  plays the legs' part. Where bolts fly and hit is the sim's, unchanged.
- Ours:       `game_effects::combat_fx` (`Path::launch`), `cast::Guns`,
  `cast::gun_aim`, `weapons::GunShape`, `asset_ja::rig::Aim`
- Evidence:   hold fire from the side, before
  and after, at quarter speed;
  every rifle held and fired, moving, close.

### Q-0120 — The games name scripts they do not ship, and nothing runs

- Reference:  TSL (the shipped data), reone and xoreos (how a missing script
  is run)
- Behaviour:  TSL's objects and areas name event scripts that are in no
  layer of the install, the module's own archives included
  (`k_def_calospn` on Nar Shaddaa, `k_def_spawn_01`, the Dxun heartbeats
  `k_401_heart` and `k_402_heart`, `k_403_oh`). Asked to run one, both
  references find no compiled script and run nothing: reone's runner
  returns at once, xoreos's fails to open it, warns, and goes on. The same
  holds for `ExecuteScript` naming one.
- Expected:   a game that ships every script it names.
- Status:     kept: a missing script runs nothing, costs the step no run,
  and is no fault. It is counted apart (the script report's `missing`, the
  sweep's "scripts named but missing"), as a gap is to a player. A
  conversation's condition that is missing does not hold (xoreos; reone
  holds it), as before.
- Ours:       `sim::script` (`Report::program`, `Step::run_as`,
  `Engine::execute`)
- Evidence:   `kjk sweep tsl --only 30 --skip render,audit` (and `--only 35`,
  `--only 40`): no faults; the names under "Scripts named but missing".

### Q-0124 — An arrival stands on the floor drawn, not on the walkmesh under it

- Reference:  reone (landing an object, testing elevation),
  xoreos (the party leader's height from the walkmesh)
- Behaviour:  an arriving party member is set on the topmost walkable
  walkmesh face under its x and y, looked for from far above; the entry's
  own height is not used, and drawn meshes do not collide. K1's swoop
  track (`tat_m17mg`) puts its entry on a walkmesh that lies half a metre
  under the track drawn over it.
- Expected:   the same, where the level is the walkmesh only.
- Status:     not reproduced: our level is solid where the rooms are drawn,
  so a player standing on that walkmesh would start inside the
  drawn floor. The arrival's drop starts a step above the spot, and where
  no spot near it leaves room, from a step higher, up to four steps
  (1.8 m): the player stands on the floor drawn above the entry. A drop
  from far above is not taken, as it would land on roofs.
- Ours:       `sim::install` (`spots`)
- Evidence:   `kjk sweep k1 --only
  tat_m17mg` before (`no room to stand near (88.69, 286.44, 0.00)`) and
  after (installed); `kjk collision trace k1 tat_m17mg` shows the
  walkmesh at z 0 and the drawn floor at z 0.5 there.

### Q-0140 — No one leaves the walkmesh, not even by jumping

- Reference:  K1, TSL (reone, xoreos)
- Behaviour:  a character only ever steps to a point whose topmost
  walkmesh face is walkable; the outline of the walkable faces stops
  everyone, whatever is drawn beyond it. KOTOR has no jumping, so that is
  also where its world ends.
- Expected:   a JA player jumping onto furniture, ledges and terrain off
  the walkmesh where it is safe to stand.
- Status:     kept (owner, 2026-10-02): walls along the walkmesh's open
  edges reach to the sky (or a walkable floor overhead), so neither
  walking nor jumping gets past them. Known follow-up: open the world up
  for jumps (lower walls, or jump-only openings, with clip files where a
  jump would leave the level).
- Ours:       `collision_odyssey::edges` (`Contents::WALK_CLIP`, which only
  walkers' moves meet: the camera, shots and sight lines pass)
- Evidence:   the sweep's audits before and after; a walk along
  `danm14ac`'s river, and the camera on its bank.

### Q-0136 — Droids built with `pause1` stand frozen as creature models

- Reference:  reone (the pause animation lookup)
  and xoreos (the default animations)
- Behaviour:  a creature model (`appearance.2da` model type S or L) is asked
  only for its `c…` clips: `cpause1`, `cwalk`, `crun`, `cdie`. TSL's tank
  droid (`c_tankdroid`, S), construction boss droid (`c_condrdboss`, L)
  and large mine droid (`c_drdminelg`) ship their idle only as `pause1`
  and `pause2`, beside `c…` motion clips, so both references hold them in
  their rest pose. The game's own models would not carry an idle it never
  plays.
- Expected:   those droids idle.
- Status:     fixed (divergence, for the owner to confirm): a creature
  model whose supermodel chain lacks the `c…` clip plays the shared name
  (`pause1`, `walk`, …). Every other creature model of both games is
  unchanged: none carries both names. A model with neither (the turrets
  `c_turret01`…`03`, `stuntsaberr`) has no idle; it stands at rest and is
  noted, not reported as a missing clip.
- Ours:       `game::viewer` (`creature_clip`), `launcher::clips`

### Q-0137 — A unique appearance row draws nobody in armour

- Reference:  reone (the body model name) and xoreos
  (the part models)
- Behaviour:  a character row (model type B) gives its body as
  `model<letter>`, the letter from the armour's body variation; an empty
  cell is an empty model name and nothing is drawn. TSL's unique rows fill
  only `modela`/`texa`: Gerevick (row 628, 602dan, heavy armour `g`) would
  be invisible, though the game shows him; a Malachor dark Jedi template
  (`g_darkjedi006`, row 564, robe `n`) is the same case.
- Expected:   drawn in the row's one body.
- Status:     fixed (divergence, for the owner to confirm): an empty
  `model<letter>` uses the row's `a` columns, model and texture (with the
  armour's texture variation, falling back to `01` as before). In both
  rows `race` names the same model, so `race` would draw the same body.
- Ours:       `asset_odyssey::creature` (`resolve`)

### Q-0132 — xoreos puts on a body texture the game does not have

- Reference:  xoreos (KOTOR and TSL creatures), against reone
- Behaviour:  a creature's body texture (`appearance.2da` `racetex`, or
  `tex<v>` and its variation) replaces every body mesh's own texture,
  whether or not the install has it. TSL names `n_talia` and `n_gand`, K1
  `n_comm_low_f1`, which neither game ships: every body mesh then has no
  texture that loads and is not drawn, leaving a head or weapon floating.
  reone puts the body texture on only once it loads; otherwise the model
  keeps its own (`N_taliaA`, `N_gand_D`).
- Expected:   the body drawn with its model's own textures, as reone does
  (Talia and the Gand are seen in the games).
- Status:     not reproduced: reone's rule.
- Ours:       `asset_odyssey::creature::resolve` (`missing_body_texture`),
  `game::viewer::module_scene`
- Evidence:   read, not run; TSL 506ond's Talia
  and 352nar's Gand before and after.

### Q-0133 — reone does not draw a mesh whose diffuse is missing

- Reference:  reone (mesh drawing), against xoreos
- Behaviour:  a mesh whose diffuse texture does not load is skipped, even
  when its lightmap loads. xoreos draws whatever of the two loads, so such
  a mesh shows its lightmap alone; both skip a mesh none of whose textures
  load. TSL room and placeable models name K1 textures TSL does not ship
  (`lda_wall02`, `lta_blast03`, `dantflag`, `mal_rk01aa`), on lightmapped
  meshes: reone leaves holes there.
- Expected:   the surface shown, lit, rather than a hole in a wall.
- Status:     not reproduced: xoreos's rule (`game::scene`, `mesh`).
- Ours:       `game::scene` (`Spawner::mesh`), `game::viewer::stand_in`
- Evidence:   read, not run; the sweep's missing
  textures list says what is drawn in each one's place.

### Q-0090 — A loud moment clips

- Reference:  JA (its mixer adds every channel and clamps the sum), and
  ours before the fix
- Behaviour:  sounds that add up past full scale are cut flat: the Endar
  Spire's fight clipped 255 samples in 18 s with no music, over 1,000 in
  30 s once the battle music played under it.
- Expected:   loud moments held down, not distorted.
- Status:     fixed (owner policy 2026-10-01, objectively bad): the mix
  goes through a fast limiter (−3 dB, 20:1, 0.1 ms attack, 150 ms
  release) after its volume; the same fight peaks at −0.07 dB, none
  clipped.
- Ours:       `audio::mixer` (`Mixer::new`)
- Evidence:   the fight's `audio.wav` measured before and after

### Q-0091 — xoreos takes a generic door's sounds from the wrong row

- Reference:  xoreos (KOTOR doors)
- Behaviour:  a door's `SoundAppType` is read from `genericdoors.2da` at
  the row of its appearance, not of its generic type; KOTOR's doors have
  appearance 0, so every generic door sounds like row 0.
- Expected:   the row of its generic type, the row its model comes from.
- Status:     not reproduced: the generic type's row (owner policy
  2026-10-01); `doortypes.2da` by a non-zero appearance as xoreos.
- Ours:       `asset_odyssey::sound::area`
- Evidence:   read, not run; the Endar Spire's door plays
  `dr_lhr01_open`.

### Q-0092 — xoreos plays the night ambience at full volume

- Reference:  xoreos (KOTOR areas)
- Behaviour:  the night ambience's volume is read from a field the GIT
  does not have (`AmbientSndNightVol`; the GIT's is `AmbientSndNitVol`),
  so it is always the default, 127.
- Expected:   the GIT's `AmbientSndNitVol`.
- Status:     not reproduced: the GIT's field.
- Ours:       `asset_odyssey::sound::area`
- Evidence:   read, not run.

### Q-0093 — Footsteps follow the gait, not the animation's events

- Reference:  KOTOR (reone reads it, unwired; xoreos has none)
- Behaviour:  a footstep is an event of the walk and run animations
  (`snd_footstep` at its time in the clip).
- Expected:   a step where a foot lands.
- Status:     different by design: our characters move and are drawn by
  JA's gait (`move_body`), not KOTOR's clips, so a step is when its footstep
  cycle passes a quarter (Quake's footstep rule), 3 a second running,
  1.5 walking. The sound is KOTOR's: `footstepsounds.2da` by appearance
  and floor.
- Ours:       `game::ambience` (`footsteps`)
- Evidence:   a recorded walk on Taris.

### Q-0086 — The turret's loss hands every fighter but the first 2000 HP

- Reference:  K1's own `k_pebo_hawkhit` (`m12ab`, the hull's `OnDamage`)
- Behaviour:  once the hull falls below 2000 it sets the fighters' hit
  points with `SWMG_SetFollowerHitPoints(SWMG_GetEnemy(n), 2000)` for `n`
  from 1 to `SWMG_GetEnemyCount()`: the first fighter (`n` 0) is left as it
  is, and the last call names no fighter.
- Expected:   every fighter set, so none dies during the game-over fade.
- Status:     kept (the game's script runs as it is)
- Ours:       `script::minigame` (`GetEnemy` past the last is no object)
- Evidence:   the script as the game ships it

### Q-0087 — The swoop's wind and reflux sounds are never heard

- Reference:  K1's swoop scripts (`heartbeat`, `reflux`, all three tracks)
- Behaviour:  they set the volume of, and play, the sound objects tagged
  "Wind" and "Reflux", which no swoop module's GIT places: the calls act on
  no object.
- Expected:   a wind louder with speed, a reflux on a boost.
- Status:     kept
- Ours:       the scripts' sound routines (no object, nothing played)
- Evidence:   the modules' GIT files, dumped

### Q-0141 — reone's animated camera never takes a line's field of view

- Reference:  reone (the animated camera's field of view)
- Behaviour:  the setter returns early when the new field of view differs
  from the current one, so the animated camera keeps its default, 55
  degrees, whatever a line's `CamFieldOfView` says (the Endar Spire's
  opening asks 34.5).
- Expected:   the line's `CamFieldOfView`, 55 when it is 0.
- Status:     not reproduced: the line's (owner, 2026-10-04).
- Ours:       `game::play_view::animated_shot`
- Evidence:   read, not run.

### Q-0142 — A mine laid in combat with a badly failed check is laid anyway

- Reference:  K1's executable, its set-trap action (read for behaviour)
- Behaviour:  laying a trap kit is d20 (take 20 out of combat) +
  Demolitions (+2 with five ranks) against the row's `setdc`. A failure
  makes no mine, except in combat when the sum falls more than 10 short:
  then the mine is made all the same, with DCs from that low sum.
- Expected:   a failure makes no mine (or springs it, as a failure on an
  object does).
- Status:     kept
- Ours:       `traps::lay`
- Evidence:   read, not run

### Q-0155 — Garouk's pazaak lesson ends with no word from him

- Reference:  K1's Upper City cantina (`tar_m02ae`): Garouk's lesson's end
  script `k_ptar_garouktlk`
- Behaviour:  it starts his conversation again through the object tagged
  "Garouk21", but he is "Garouk021": no object answers, and the lesson
  ends in silence.
- Expected:   Garouk speaking once the lesson is over.
- Status:     kept
- Ours:       the scripts' `GetObjectByTag` (no object, nothing started)
- Evidence:   the route's transcript

### Q-0156 — The Lower City cantina's pazaak names a missing end script

- Reference:  K1's Lower City cantina (`tar_m03ae`): `k_ptar_pazup`
- Behaviour:  its `PlayPazaak` names the end script `k_ptar_nikpazend`,
  which only the Upper City cantina's module has: nothing runs after that
  match (the wager is still settled).
- Expected:   the opponent reacting to the result.
- Status:     kept
- Ours:       `script::pazaak` queues the end script; the library counts it
  missing
- Evidence:   `kjk ls k1 '*pazend*' --module tar_m03ae`

### Q-0157 — The commoners' AI loops for good on a hostile beyond 20 m

- Reference:  K1's `k_ai_master`, its commoner path (Korriban's Dreshdae,
  `korr33_citizen3` while `kor33b_murderer` fights the player 24 m off)
- Behaviour:  it walks the creatures it holds neutral, nearest first; one of
  a hostile faction within 20 m makes it flee, but one beyond 20 m never
  moves the walk on, so the loop never ends. KOTOR's script machine stops a
  run past 131,071 instructions, and the game goes on.
- Expected:   the walk moving on to the next creature.
- Status:     kept
- Ours:       `script_ncs::vm`'s instruction limit (KOTOR's), the run listed
  among `Report::runaways`, not faults
- Evidence:   the K1 chain's `korriban` route (`runaways 1`)

### Q-0158 — A weapon's slay-race on-hit takes another property's chance

- Reference:  K1's and TSL's executables, the on-hit handler (item property
  32, `iprp_onhit.2da` row 8 Slay Racial Group)
- Behaviour:  a hit's on-hit chance starts at none and is set only by a
  property of a timed kind (sleep to slow, `iprp_onhitdur.2da`); a slay of
  a race reads whatever chance such a property before it on the weapon
  left on this hit, so alone it never fires.
- Expected:   its own chance.
- Status:     kept
- Ours:       `combat::gear::on_hits`

### Q-0159 — Improved Saving Throws against an element reads it as a save

- Reference:  K1's and TSL's executables, item property 26
  (`ImprovedSavingThrows`, its subtype an `iprp_saveelement.2da` row)
- Behaviour:  its subtype is taken as a save (1 Fortitude, 2 Reflex, 3 Will,
  else every save), as property 27's is: a bonus against acid (row 1) is a
  Fortitude bonus, one against the Force (row 15) a bonus to every save.
- Expected:   a bonus to saves against that element only.
- Status:     kept
- Ours:       `session::items::read_property` (`Property::Save`)

### Q-0160 — A Jedi mind's sidestep reads its enemy's side off its own angles

- Reference:  OpenJK (the Jedi AI's attack decision)
- Behaviour:  attacking and not strafing, 1 think in 4 it steps aside for
  that think, away from the side its enemy is on, that side read as the dot
  of its right with the enemy's origin less its own angles (pitch, yaw,
  roll taken for a point), not less its own origin: the side comes out by
  where the enemy stands in the world and which way it faces, not where
  the enemy is from it.
- Expected:   the enemy's origin less its own origin.
- Status:     kept
- Ours:       `world::minds::fight` (`from_foe`), `combat::pace::Pace::finish`
- Evidence:   `kjk combat duel`, the pace probes

### Q-0230 — reone's dialogue camera ignores a line's CameraAngle

- Reference:  reone (the dialog camera); K1's executable, its
  dialog camera (read for behaviour)
- Behaviour:  reone reads the DLG's `CameraAngle` and never uses it: every
  shot of a line without a placed or animated camera is picked at random
  (close, far or both) between the `talkdummy` nodes, and the eye is
  pulled in to the first wall on its sight line.
- Expected:   the executable's meanings: 0 the conversation's default
  sequence (walked from the DLG name's hash, its first entry and first
  reply set 2), 1 the close-up of the speaker, 2 over the listener's
  shoulder, 3 the wide two-shot (3 after 3 keeps the shot), 4 no shot of
  its own, 5 the shot kept, 6 the placed camera; each pair filmed from one
  side of the line between them, and a wall on the sight line dropping
  the line to the close-up. A line of a DLG with a camera model and no clip
  of its own takes these shots too (reone holds the last clip's frame).
- Status:     not reproduced: the executable's camera, its own
  quirk too: a line of angle 6 whose `CameraID` the area lacks is filmed
  from the area's origin at 55 degrees [likely], looking straight down,
  its orientation unturned and no pitch [verify]. A script's cut to a
  camera the area lacks leaves the line to the dialog camera [verify]. A
  line of angle 5 or 4 after an animated or a placed line keeps our last
  dialog shot before it, where the executable likely has the previous
  line's pair face each other again [verify].
- Ours:       `sim::script::dialogue` (`Conversation::angle`, `angle_walk`),
  `game::play_view::talk_camera` (`DialogShot`, `Sides::side`,
  `dialog_shot`)
- Evidence:   the
  scene probes' `default_angles` and the `dialog camera` probes
  (`kjk sim probes`).

### Q-0231 — reone hangs no visual effect on a creature

- Reference:  reone (applying a visual effect does nothing)
- Behaviour:  an `EffectVisualEffect` draws nothing.
- Expected:   the row's models on the creature's `impact`, `headconjure`
  and `handconjure` nodes (the K1 executable's names for its attach points).
- Status:     not reproduced: the models hang from those nodes.
- Ours:       `game::script_fx` (`Node::name`, `body_node`)

### Q-0232 — TSL adds a joining creature's own components at every join

- Reference:  TSL's executable (`CSWPartyTable::TransferInventory`, called
  by every way a creature joins the party)
- Behaviour:  the components and chemicals a creature outside the party
  holds of its own (what was made on it or given it) are added to the
  party's as it joins, and its own count is left as it was (the party's
  is read while it is a member). It adds them again the next time it
  joins.
- Expected:   moved to the party once.
- Status:     reproduced: `State::takes_in` adds `State::hoards` at each
  join and keeps it. The gold the routine moves the same way is not moved
  in ours (a creature's purse stays its own) [verify K1's].
- Ours:       `sim::script::workbench` (`takes_in`, `pool_carried`)
- Evidence:   the workbench probe
  "it joins" (`kjk sim probes --only workbench`).

### Q-0237 — TSL's PlayMovieQueue keeps its nAllowSkips and never reads it

- Reference:  TSL's executable (`PlayMovieQueue`, its movie player's
  `PlayMoviesAsync` and `CancelMovie`; read for behaviour)
- Behaviour:  `PlayMovieQueue(nAllowSkips)` stores the flag in the player
  and nothing reads it: whether a movie of the queue may be skipped is its
  own `QueueMovie` flag alone, and a skip of a skippable one drops the rest
  of the queue. The endings' `PlayMovieQueue(FALSE)` (904MAL) are
  skippable, each movie queued `TRUE`.
- Expected:   `nwscript.nss` documents `nAllowSkips` as allowing skips for
  the queue.
- Status:     reproduced: the queue's flag is ignored
  (`script::presentation::play_movie_queue`).
- Ours:       `sim::script::presentation`, `game::movie_view::Queued`
- Evidence:   the presentation probes' `movie_queue` (`kjk sim probes`).

### Q-0238 — RoundsToSeconds counts a round as 3 seconds

- Reference:  both games' executables (`TimeConversions`; read for
  behaviour)
- Behaviour:  `RoundsToSeconds(n)` is `n` × 3.0 and `TurnsToSeconds(n)` `n`
  × 30.0, in K1 and TSL alike.
- Expected:   `nwscript.nss` says "a round is always 6.0 seconds" (NWN's);
  reone divides by 6.
- Status:     reproduced: the executables' 3.0 (`k_sp1_generic`'s 10-round
  buffs last 30 s, `k_trp_generic`'s 3-round effects 9 s).
- Ours:       `sim::script::presentation` (`seconds`)
- Evidence:   the presentation probes' `time_and_angles`.

### Q-0239 — ShowTutorialWindow takes its row as a byte

- Reference:  TSL's executable (`ShowTutorialWindow`, `TutorialReasonWillShowWindow`)
- Behaviour:  the row is cut to its low byte (`tutorial.2da` rows past 255
  wrap), and a window refused (a conversation running, the option off) is
  not marked shown: a later call may show it.
- Expected:   the row as given.
- Status:     reproduced (the row a byte; with the option off our sim marks
  it shown all the same, the option being each player's view's: owner's
  call).
- Ours:       `sim::script::presentation` (`tutorial`), `script::party::Tutorials`
- Evidence:   the presentation probes' `tutorial_window`.

### Q-0242 — A vitality regeneration modifier doubles healing whatever its percent

- Reference:  TSL's executable, its natural healing (`CSWSCreature`'s
  hit point regeneration, read for behaviour)
- Behaviour:  each `EffectVPRegenModifier` on a party member doubles its
  healing rate; the effect's percentage is fetched and thrown away, so
  Battle Meditation's 50 % doubles, and two overlapping ones quadruple.
- Expected:   the rate raised by the percentage (+50 %).
- Status:     kept
- Ours:       `world::powers::regenerate` (`Effects::healing_doubled`)
- Evidence:   the
  `tsl effects` probe `healing_doubled`.

### Q-0243 — Scramble Droid and Droid Trick describe each other's effect

- Reference:  TSL's `spells.2da` and `k_inc_force` (rows 201 and 269)
- Behaviour:  row 201 (`FORCE_POWER_DROID_TRICK`) is named Scramble Droid
  and described as turning the droid to fight for the caster, but its
  script gives the distracting `EffectDroidScramble`; row 269
  (`FORCE_POWER_DROID_CONFUSION`) is named Droid Trick and described as a
  distraction, but its script changes the droid's faction.
- Expected:   each power's description matching what it does.
- Status:     kept (the scripts decide; the descriptions are the game's)
- Ours:       the powers' impact scripts (`EffectDroidScramble`,
  `EffectFactionModifier`)
- Evidence:   the descriptions, TLK 49070, 108458, 114571 and 114572.

### Q-0244 — True Seeing's end marks the wrong bit while another runs

- Reference:  TSL's executable, its true seeing effect's removal (read for
  behaviour)
- Behaviour:  taking a true seeing off clears its bearer's true seeing bit
  (0x4) and, when another true seeing is left, sets bit 0x2 instead of
  keeping 0x4: the one left no longer sees as true seeing does.
- Expected:   the bit kept while any true seeing runs.
- Status:     not reproduced: no invisibility or darkness here for the bit
  to see through; `EffectTrueSeeing` is kept and walked only (no shipped
  script applies one, Q-0245).
- Ours:       `combat::effects::Modifies::TrueSeeing`

### Q-0245 — Enhanced Senses makes True Seeing and never applies it

- Reference:  TSL's `k_inc_force` (Juhani's `SPECIAL_ABILITY_ENHANCED_SENSES`,
  row 59)
- Behaviour:  the ability makes an `EffectTrueSeeing` and links only a
  defence penalty and Awareness (twice) into what it applies: the true
  seeing is never on her.
- Expected:   the true seeing linked in.
- Status:     kept (the game's script)
- Ours:       the script as it runs

### Q-0246 — Body Fuel takes no vitality for its refills

- Reference:  TSL's executable (Body Fuel's effect and the combat round's
  end); TSL's talk table for the ability
- Behaviour:  while Body Fuel runs its bearer's Force points are set full at
  each of its combat rounds' ends, for nothing: the description's
  "takes Vitality damage equal to the Force Point cost" has no code.
- Expected:   the hit points paid for the Force points.
- Status:     kept
- Ours:       `combat::effects::regenerate` (`Modifies::BodyFuel`)

### Q-0247 — TSL tells a lowered bonus by the bonus left

- Reference:  TSL's executable (`ExecuteCommandSetBonusForcePoints`,
  `CGuiInGame::UpdateStatus`, `CSWGuiStatusSummary::AddMaxFPLost`)
- Behaviour:  a set that lowers a player's bonus Force points tells the
  status summary the new value, not the change: `AddMaxFPLost` adds it to
  the lost count, and the summary shows "Maximum Force Points Decreased"
  only while that count is not 0, so a bonus set down to 0 is never told.
  An add tells its own amount (`AddBonusForcePoints(0)` tells nothing).
- Expected:   the change told.
- Status:     reproduced: `StatusKind::MaxForcePoints` carries what the
  executable passes; the summary adds it up as KOTOR 2's does.
- Ours:       `sim::script::force` (`AddBonusForcePoints`,
  `SetBonusForcePoints`), `game::progress` (`Summary`)
- Evidence:   the `tsl force`
  probes' `bonus_force_points`.

### Q-0248 — TSL's room Force rating outside every room reads before its table

- Reference:  TSL's executable (`CSWSArea::GetRoomForceRating`,
  `GetRoomIndex`)
- Behaviour:  a place under no room's walkable floor gets room index −1,
  which the rating lookup uses as is: the byte before its table.
- Expected:   no room's rating: 0.
- Status:     not reproduced (an undefined read): 0.
- Ours:       `sim::module::ForceRules::rating`
- Evidence:   the `tsl
  force` probes' `room_ratings`.

### Q-0249 — TSL's GetRandomDestination divides by its range

- Reference:  TSL's executable (`ExecuteCommandGetRandomDestination`)
- Behaviour:  each offset is `rand() % (2 × range) − range`: a range of 0
  divides by zero (the game faults), a negative one picks from a mirrored
  span.
- Expected:   the creature's own place.
- Status:     not reproduced: a range of 0 or less is the creature's place.
- Ours:       `sim::script::random_destination`
- Evidence:   the `tsl force`
  probes' `random_destination`.

### Q-0250 — TSL's AdjustCreatureAttributes wraps the score

- Reference:  TSL's executable (`ExecuteCommandAdjustCreatureAttributes`,
  `CSWSCreatureStats::SetSTRBase` …)
- Behaviour:  the base score moves as an unsigned byte: 3 lowered by 5 is
  254.
- Expected:   the score held within its range.
- Status:     reproduced (no shipped script lowers a score past 0).
- Ours:       `sim::script::force` (`AdjustCreatureAttributes`)

### Q-0251 — TSL's AdjustCreatureSkills keeps a signed rank

- Reference:  TSL's executable (`ExecuteCommandAdjustCreatureSkills`,
  `CSWSCreatureStats::SetSkillRank`)
- Behaviour:  the rank is a signed byte: lowered past 0 it is negative,
  raised past 127 it turns negative.
- Expected:   a rank of 0 to 127.
- Status:     not reproduced: the sheet's ranks are unsigned, held within 0
  and 127 (no shipped script lowers one: `a_adjust_skill`, `a_hk_skill`
  add).
- Ours:       `sim::script::force` (`AdjustCreatureSkills`)

### Q-0257 — SWMG_SetPlayerInvincibility stops the script that calls it

- Reference:  K1's and TSL's executables, the handlers of routines 642
  (`SWMG_GetPlayerInvincibility`) and 648 (`SWMG_SetPlayerInvincibility`)
- Behaviour:  both are handled as a follower's float (the routines that
  take a follower first): the handler pops an object the prototype never
  pushed, the typed stack refuses it, the handler fails and the script
  machine stops the script there. TSL's mine script (`mine.ncs`, all three
  races) calls it just before `SWMG_StartInvulnerability` on the player,
  which therefore never runs: a mine leaves the swoop open to the next.
- Expected:   the player's invulnerable period set, the script going on.
- Status:     kept
- Ours:       `script::minigame::aborts`, `script::engine` (`Host::action`),
  `script::finish` (no fault)
- Evidence:   the probe
  `minigame tsl` `routines`

### Q-0258 — SWMG_AdjustFollowerHitPoints never reads its third argument

- Reference:  K1's and TSL's executables, the handler of routines 590 and
  604
- Behaviour:  it pops the follower and the change only: `nAbsolute` stays
  on the stack (where the script's drop of the int the prototype returns,
  which the handler never pushes, takes it off again). The change is always
  added, through the follower's damage hook.
- Expected:   the hit points set to the number when `nAbsolute` is true.
- Status:     kept (the stack's balance needs nothing here: ours pops by
  the prototype)
- Ours:       `script::minigame` (`AdjustFollowerHitPoints`),
  `minigame::Course::adjust_hp`
- Evidence:   the probe
  `minigame tsl` `hit_points`

### Q-0259 — SWMG_SetFollowerPosition puts the player at its start

- Reference:  TSL's executable, the handler of routine 790
- Behaviour:  it makes no use of its vector: whatever it is given, the player
  goes back to the start of its track (its clip at 0), its offset and
  drift none; declared to return a vector, it returns nothing. Only dead
  code in the races' crash script calls it.
- Expected:   the follower at the given position.
- Status:     kept
- Ours:       `minigame::Course::restart`

### Q-0260 — A bump pushes the swoop by the world's axes on its track's

- Reference:  TSL's executable, the player's follower hit check (its bumps)
- Behaviour:  the push out of a bumped enemy is worked out between the two
  models' places in the world, then added to the player's offset, which
  turns with its track: on a track not running up +y the push goes another
  way than away from the enemy. The direction of the plane the minigame's
  `Bump_Plane` names is worked out first and thrown away.
- Expected:   the push turned into the track's frame (or kept to the bump
  plane).
- Status:     kept
- Ours:       `minigame::Course::bump`
- Evidence:   the probe
  `minigame tsl` `bump`

### Q-0261 — A save forgets which encounter made a creature

- Reference:  K1's and TSL's executables, `CSWSEncounter` and its save
  (read for behaviour)
- Behaviour:  a creature an encounter made keeps a link to it (what
  `GetIsEncounterCreature` reads, and the flag that counts its death once),
  but neither game's save writes that link (no field for it in either
  executable). After a load those creatures are ordinary:
  `GetIsEncounterCreature` answers 0 for them, and their deaths no longer
  count against the encounter's `NumberSpawned`, which the save does keep.
  An encounter whose creatures were alive at the save never exhausts and
  never resets.
- Expected:   the link kept across a save.
- Status:     kept (the owner's call, 2026-10-19: follow the executables)
- Ours:       `script::State::encounter_creatures` (not encoded),
  `spawner::Spawn::number_spawned` (encoded)
- Evidence:   the probe
  `ute encounters` `save_keeps_the_list_not_the_links`.

### Q-0262 — TSL piles an encounter's creatures on its second spawn point

- Reference:  TSL's executable, `CSWSEncounter::SpawnCreatureFromSpawnList`
  (read for behaviour)
- Behaviour:  TSL deals an encounter's creatures round its spawn points,
  `list count / point count` (whole) to each. With more points than
  creatures that share is 0: the first creature moves the round to the
  second point and every later one stays there (506ond's `ls_vaklu_enc`
  and `ls_va_sith_enc`: four creatures, six points, all at the second, each
  pushed off the one before by the safe-place search). The round is not
  saved and carries over a reset. Whoever last entered gone (not a
  creature here), the point is the world's origin facing +X, the round
  moving on all the same; K1 likewise for its farthest point.
- Expected:   the creatures spread over the points.
- Status:     kept (the owner's call, 2026-10-19)
- Ours:       `world::spawners::point`, `spawner::Cursor`
- Evidence:   the probe
  `ute encounters` `tsl_points_outnumber_the_list`.

### Q-0263 — An encounter's "out of the players' sight" test sees no player

- Reference:  K1's and TSL's executables, `CSWSArea::CountVisibleToPlayers`
  (read for behaviour; K1's twin read too)
- Behaviour:  placing a creature at the encounter's own place (no spawn
  point, or none safe), the engine means to pick a spot no player sees.
  Its count of the players who see a spot asks the server for the client
  of the area's own id, not the creature's, finds none, and counts 0 for
  every spot: the encounter's place itself if free, else the first safe
  spot of the rings round it within 30 m with a clear line from it, in
  view or not. K1's executable makes the same call with the same id, so
  both games behave alike [verify by a test in each].
- Expected:   a spot out of the players' sight (creatures within 30 m with
  a clear line at 1.5 m over the floor).
- Status:     kept in both games
- Ours:       `spawner::Ground::out_of_sight`
- Evidence:   K1's twin of
  `ComputeNonVisibleLocation` and its count read 2026-10-19 (the call
  passes the area's id in both).

### Q-0264 — K1's budget pick reads a float from before its creature list

- Reference:  K1's executable, `CSWSEncounter::BuildInitialSpawnList`
  (read for behaviour)
- Behaviour:  before drawing from a run of creatures sharing a challenge
  rating, it compares the remaining budget with a float read 16 bytes
  before the creature array (the heap's header), not with a creature's
  points. In practice that reads as a tiny or negative number and the run
  is drawn from [verify].
- Expected:   the run's points.
- Status:     taken as passing (the owner's call, 2026-10-19)
- Ours:       `spawner::k1_initial`

### Q-0265 — K1's encounter budget grows with every list it builds

- Reference:  K1's executable, `CSWSEncounter::ComputeSpawnPool`,
  `SpawnCreatureFromSpawnList` (read for behaviour)
- Behaviour:  each list built adds the party's budget to the encounter's
  pool, and making a creature spends the spawn list entry's points, which
  the list never fills in (0): nothing is spent. An encounter activated
  again by a script after exhausting builds against the old pool and the
  new budget together; only a reset (after its list is built) and a pool
  under the cheapest creature's points empty it. The pool is not saved.
- Expected:   the pool spent by the creatures made.
- Status:     kept
- Ours:       `spawner::Spawn::pool`, `spawner::spawn_if_appropriate`,
  `world::spawners::reset`

### Q-0266 — Bao-Dur "cannot equip" a sonic grenade

- Reference:  TSL's executable, `CSWSItem::AddCNPCRequirements` (read for
  behaviour)
- Behaviour:  once Bao-Dur's influence is set, an item whose base item is
  35 to 37, 97 to 99 or 102 begins its description with "Cannot Equip:"
  and "Bao-Dur". The middle range takes base item 97, Sonic Grenade Type
  2, besides the armoured flight suit (98) and the restrictive robe (99),
  so that grenade says Bao-Dur cannot equip it.
- Expected:   the Jedi robes and the armour he cannot wear only.
- Status:     kept
- Ours:       `sim::cannot_equip::BASE_ITEMS`, `game::character::described`
- Evidence:   the range
  test reads the item's base item (`CSWItem::GetBaseItem` reads the same
  field).

### Q-0267 — the player pushes no one aside

- Reference:  K1's executable, the bump routine and its "can bump" test
  (read for behaviour)
- Behaviour:  a walker running into an idle creature that is not hostile
  to it pushes it aside onto a free spot beside its way. The client's own
  move of the party leader asks the same routine when the player runs into
  a creature, but the test refuses a leader as the one bumping: its only
  path for a leader returns the bumped creature's flag that an earlier
  check has already required to be clear. The player is stopped and slides
  along the creature; nobody is ever pushed by the player.
- Expected:   unclear: the client asking the routine suggests the player
  was meant to push idle creatures as walkers do.
- Status:     kept
- Ours:       `world::move_actors` (`walk::Met::push` only for a creature
  walking), `walk::Walker::meet`; the player's slide along a body it
  touches, `world::met_as` and `Inside::hold_off`, held no nearer than
  their two `perspace`s, round the other's middle (the boxes' corners
  shut nooks K1's circles leave open); nobody pushes the player either:
  a companion's step into a player's body is taken back, and a companion
  a script moves meets the players (`world::movement`,
  `sim_probes::push_probes`)

### Q-0279 — a fountain's births follow the frame rate

- Reference:  K1 (the executable's fountain update, read for behaviour)
- Behaviour:  a fountain waits until a clock reaches one birth's interval,
  then bears the whole part of clock × rate (wrapped by the rate's whole
  part plus one) and starts the clock again, dropping the rest. A step
  longer than one interval bears several, a shorter one exactly one, so a
  fast fountain bears about one particle a frame: 100 a second gives some
  60 at 60 frames a second, 90 at 30.
- Expected:   births a second at the birth rate, whatever the frame rate.
- Status:     not reproduced (divergence, for the owner to confirm): births
  are owed by the second and the fraction kept, so the rate holds at any
  frame rate. Kept from the same routine: no births under a rate of one a
  second, whatever the random birth rate, and the random birth rate moving
  the rate up or down by a whole number below it.
- Ours:       `game::model_fx::Particles::fountain_births`

### Q-0280 — a saber's burn mark goes at once

- Reference:  JA (OpenJK's saber mark creation and mark drawing; the
  install's `shaders/marks.shader`)
- Behaviour:  the burn a blade leaves along a wall is a mark that fades
  its vertex alpha over its last second (`alphaFade`), but its shader
  (`gfx/damage/rivetmark`, `blendFunc GL_DST_COLOR GL_SRC_COLOR`, no
  `rgbGen` or `alphaGen`) reads neither the vertex colour nor its alpha:
  the burn stays whole for ten seconds and then goes at once.
- Expected:   the burn fading out over its last second, as the glow does.
- Status:     reproduced
- Ours:       `game_effects::saber_marks::Marks::draw`

### Q-0305 — a room the VIS leaves out is not drawn, even in plain sight

- Reference:  K1 (the executable's VIS rooms and its clear colour)
- Behaviour:  only the rooms the VIS file links with the viewer's room
  (either way round) are drawn; the rest of the screen keeps the clear
  colour, which is the area's fog colour. Where the designers counted on
  something hiding a room and it does not (the Taris cantinas' hub: four
  quadrant rooms round the bar, each leaving out the archway rooms across
  it), the archway shows flat fog colour, with the room's people drawn
  against it, until the viewer reaches a room whose VIS lists it.
- Expected:   the room past the archway drawn, as far as the fog lets it be
  seen.
- Status:     fixed (divergence, approved by the owner 2026-10-24): a room
  the VIS leaves out is drawn too while some part of it is nearer the
  camera than the area's fog end (`SunFogFar`), where the fog does not yet
  hide it all. In an area without fog, the VIS alone decides which rooms
  are drawn. This changed on 2026-11-11. Before, every room was drawn in
  an area without fog, and the rooms behind walls paid a full shading of
  each fragment they covered. A room that is only seen is always drawn.
  Such a room has no floor, and no VIS lists it. Skies and backdrops are
  such rooms, like the Ebon Hawk's space outside its cockpit. The people
  and objects in a room left out were never left out themselves.
  Since 2026-11-16, occlusion queries on the GPU leave out the rooms
  hidden behind walls and closed doors, among the rooms the VIS and the
  fog pick (issue 464). Each room's box is tested against the depth of
  the opaque surfaces, so glass and other see-through surfaces never hide
  a room. The room the camera is in, any room whose box holds the camera,
  and the rooms that are only seen are never tested. `KJK_ROOM_QUERIES=off`
  turns the queries off.
- Ours:       `game::scene::Culling::room_visible`, `game::scene::cull_rooms`,
  `game::room_queries`
- Evidence:   before and after at the same poses, a walk, and the frame
  cost in six areas. For the occlusion queries, pictures with the queries
  on and off at 41,248 spots in 145 areas, and the frame cost at the Black
  Vulkar base's garage elevator (tar_m10aa).

### Q-0323 — a line's speaker search keeps a plain distance as its bar

- Reference:  K1 and TSL (the executables' dialogue speaker search, a
  nearest-object-by-tag search from the conversation's owner)
- Behaviour:  looking for the object a line's `Speaker` names, the search
  walks the owner's area in its order, keeping a bar that starts as the
  search radius squared and against which each match's squared distance is
  tested; but a match taken stores its plain distance as the new bar. After
  the first match, a later one is taken only when its squared distance is
  within the first's plain distance: past a metre the nearer of two bodies
  sharing a tag can lose, under a metre the farther can win. (TSL also
  takes a match failing the test when a flag of the object is set; the
  flag is not identified, not reproduced [verify].)
- Expected:   the nearest object with that tag.
- Status:     reproduced
- Ours:       `sim::script::dialogue::Step::speaker_for`
- Evidence:   the
  probe `speaker_search_keeps_its_first_bar` (`kjk sim probes --only
  speakers`).

### Q-0324 — A routine's argument of the wrong type ends the script's run

- Reference:  TSL (the executable's script machine: its routines pop their
  arguments by type, an engine structure's pop refusing a cell of another
  type, and the machine ends the run when a routine reports the refusal)
- Behaviour:  a script that hands a routine an argument of another type
  stops there; nothing after it in that run happens. TSL's floating mines
  (`k_fm_die_custom`, HK-50's on Peragus's administration level) break out
  of their blast loop when the blast reaches HK-50, and the compiled
  `break` leaves the loop's local on the stack: `ApplyEffectAtLocation`
  then gets an object where its location is, and the mine's run ends
  before it destroys itself, so it goes off again on its next heartbeat.
- Expected:   the mine's blast drawn at its place and the mine gone.
- Status:     reproduced. It is no fault of ours: such runs are counted
  apart (the script report's `aborted`, the playthrough's "aborted").
- Ours:       `script_ncs::vm::Fault::Argument`, `sim::script::finish`
- Evidence:   `kjk script dis tsl k_fm_die_custom --module 101per` (the
  two exits to the blast's end, one a local deeper); the probe "an
  argument of the wrong type" (`kjk script probes`); the
  `peragus_harbinger` route (15 runs aborted, no faults).

### Q-0330 — The player cannot close an open door

- Reference:  K1 and TSL (the executables' default action and action menu
  for a door: `CClientExoAppInternal::GetDefaultActions` offers Open only
  while the door is shut, `CSWCDoor::GetTargetActions` nothing on an open
  one; no close-door icon in either game); reone (an open door is not
  selectable)
- Behaviour:  a door the player opened stays open; only scripts close
  doors (`ActionCloseDoor`, `DoDoorAction`). Taris's sewer doors, once
  opened, cannot be shut behind the party.
- Expected:   the owner's report (2026-10-30): "same sewer doors can't be
  closed once opened".
- Status:     fixed (approved 2026-10-30, the owner): an open door offers
  Close (K1's word, 1582; the open-door icon) before Use, where the player
  could open it again itself: not locked, not a door only scripts open, not
  broken open, not leading out. It is closed from the same range as it is
  opened (its action point, below), not on anyone standing in its doorway,
  and runs its `OnClosed`; its closing clip and its closed collision
  follow. The host refuses a Close on any other door.
- Ours:       `sim::world::uses::closable`, `sim::target::choices`,
  `game::target_view`
- Evidence:   the probes `target_close_offered` (approved test `use_actions`)
  and `door_closed_by_choice` (`use_walk`).

### Q-0330a — a door a player closed does not run its OnOpen script when a player reopens it

- Reference:  K1 and TSL (the executables run a door's `OnOpen` on every
  open, and no player can close a door, so no player opens one twice).
- Behaviour:  since a player can close a door (Q-0330), a player who
  closes a door and opens it again runs its `OnOpen` a second time. This
  matters in Taris's Sith base. The script of `ptar_trapdoor2` starts a
  dialog that locks `ptar_trapdoor` and brings a shield droid, and only
  the droid's death unlocks the door again. When the trap springs a second
  time, it can lock the other door with no droid left to unlock it
  (https://github.com/kjk-engine/kjk/issues/635, "Stuck in Taris Sith
  Base").
- Expected:   the original never runs the script twice for one player. A
  door remembers that a player closed it, and the memory is saved with the
  door. When any player opens the door again, it opens without running its
  `OnOpen`, and the memory ends. A companion who follows the party through
  the door opens it in the same way. The memory also ends when a script or
  a character outside the party opens the door, when a key opens it, and
  when a blow breaks it open. Each of those runs `OnOpen` as before. A script locking
  or unlocking the door does not end the memory. A door no player closed
  behaves as before.
- Status:     fixed (approved 2026-12-04 by David (Superd22), pending the
  maintainer's confirmation)
- Ours:       `sim::world::uses::use_object`, `ObjectState::player_closed`
- Evidence:   the probe `door_reopened_quietly` (`use_walk`).

### Q-0335 — out of combat a failed skill use floats "Skill Too Low", even one that sets the mine off

- Reference:  K1 (the executable's disarm, recover and open-lock actions
  send the check's result with a code the client floats by; the client's
  feedback handler)
- Behaviour:  out of combat, where the check takes 20, any failure is sent
  as "skill too low" before the code for a mine going off is asked, so a
  mine that a bad failure sets off still floats `*Skill Too Low*` over its
  disarmer (in combat such a failure floats nothing). A lock of DC 60 or
  more floats `*Impossible*` instead. In combat a failure floats
  `*failure*`; a mine's success `*success*`; Security's success nothing.
- Expected:   the float telling what happened (the mine went off).
- Status:     reproduced.
- Ours:       `sim::locks::floats`
- Evidence:   the probe `skill_floats` (`traps_lifecycle`).

### Q-0336 — the float over a skill's user drops the skill's name past 20 characters

- Reference:  K1 (the client's feedback handler: `"%s *%s*"`, and
  `"*%s*"` when the first is 21 characters or more)
- Behaviour:  "Disable Mine *success*" and "Recover Mine *Skill Too Low*" are
  too long, so the mines' floats are the outcome alone; only Security's
  in-combat failure keeps its name ("Security *failure*").
- Expected:   one form for every skill.
- Status:     partly: ours floats the outcome alone for every skill (the
  float rides the scripts' feedback line, which carries one strref), so
  Security's in-combat failure reads `*failure*` [verify against K1].
- Ours:       `game::floaty_view` (`STARRED`), `sim::locks::floats`

### Q-0337 — AdjustReputation between two NPC factions reads one way and writes the other

- Reference:  K1 and TSL (both executables alike; TSL's Mac build names it
  `CSWSCreature::AdjustReputation`)
- Behaviour:  the change reads how the source's faction regards the
  target's, adds the change, holds it to the scale, and writes it as how
  the target's faction regards the source's. With the player the two are
  one standing (the table has no player column), so every K1 script's
  call (Tatooine's Sand People, Kashyyyk's Xor) behaves as written; only
  between two of the table's factions, where the ways can differ, does it
  show: the written way takes the read way's value, moved.
- Expected:   one way read and written (NWScript's "how the source's
  faction feels about the target").
- Status:     kept.
- Ours:       `sim::module::adjust`
- Evidence:   the probe `reputation_target_regards_source` (`kjk sim probes
  --only reputation`): 80 one way, 20 the other, a change of 5 leaves 25
  and 20.

### Q-0360 — the 29th cutscene camera clip of each run is the 39th

- Reference:  K1 and TSL (`CGuiInGame::GetCameraAnimationName` vs `CSWCAnimBase::GetAnimationName`)
- Behaviour:  `CGuiInGame::GetCameraAnimationName` maps 1028, 1228, 1428 and
  1628 to `cut039`, `cut039w`, `cut039l` and `cut039wl` (the same clips as
  1038–1638), whereas creature/body animations go through
  `CSWCAnimBase::GetAnimationName` (`cut%03d%s` -> `cut029` / `cut029l`, used
  e.g. for TSL `304nar` `visenter.dlg` collapsing and `s_male01.mdl`).
- Expected:   `cut039*` only for camera animations (`CameraAnimation`); `cut029*`
  for creature `AnimList` animations.
- Status:     fixed (`camera_cut_clip` keeps `29 => 39` for camera clips;
  `cut_clip` returns `cut029*` for creature/stunt clips).
- Ours:       `fmt_odyssey::dlg::cut_clip`, `fmt_odyssey::dlg::camera_cut_clip`

### Q-0361 — Multiplayer roots the fast kata and the spin attacks

- Reference:  OpenJK (JA multiplayer's movement for the spin attacks and
  the katas; single player's command clamps and footsteps)
- Behaviour:  multiplayer clears the keys and holds the view while the
  pair's and the staff's spin attacks (crouch, forward and attack) and the
  fast kata (both attacks) play. Single player leaves the keys alone: the
  walk or run takes the legs (its footsteps override `BOTH_SPINATTACK6`/`7`,
  "just spinning the saber", and the fast kata's legs timer is cleared once
  keys are held), and the arms play on. The pair's kata is rooted in both.
- Expected:   single player's: a playtester (2026-11-06) walked through
  both in JA and found them rooted here.
- Status:     fixed: the keys stay free and the gait takes the legs. Every
  other special kjk roots or drives is held in single player too (its
  flips, back attacks and stab-downs keep their full-body clips).
- Ours:       `sim::motion::weapon` (`special_move_keys`, `kata_keys`,
  `gait_overrides`), `Move::footsteps`
- Evidence:   `kjk combat saber`, "fast kata: walks on", "dual spin: walks
  on", "staff spin: walks on", "dual kata: stands"

### Q-0362 — Sound sets that say another set's lines

- Reference:  K1 and TSL (BioWare's data; both executables play it as it is)
- Behaviour:  a creature's sound set (its SSF) lists talk-table strrefs,
  and the executable plays the sound of each strref as it is (TSL's Mac
  executable: the line's slot in the SSF, its strref, the talk table's
  sound, nothing checked). Some SSFs point at the wrong strrefs. K1's
  assassin droid set (`c_drdassassin`, row 3) says a brith's battle cry,
  an astromech's attack grunt, and a bantha's pain grunt and death. K1's
  Vulkar sentries and patrol droids use that set, so they grunt and die
  like a bantha. K1's Mark IV droid set dies with the Mark I's death cry.
  TSL's astromech set attacks with the assassin droid's grunt. Each of
  these droids has its own recordings in the talk table, which no set
  plays.
  Some creature templates also name a whole set recorded for another
  kind of body. K1's executable plays that set as it is and never
  compares it with the body. TSL's executable was not checked. K1's insane
  Selkath in the Hrakert Station (`man28_inssel` and its copies) name the
  war droid's set (`c_drdwar`), so they shout, grunt and die like war
  droids. A player reported this on Discord on 17 December 2026. K1's
  generic war droids and Taris's rakghouls name the bantha's set. TSL's
  astromechs on Peragus, the Harbinger, Telos and Nar Shaddaa name the
  assassin droid's set. In all, 113 of K1's templates and 24 of TSL's do
  this.
- Expected:   each set says its own recordings, and each creature speaks
  with the set recorded for its own body.
- Status:     fixed (divergence, which the owner confirmed on 2026-11-12;
  the owner reported the Vulkar droids in GitHub issue 332): a set says
  each line in its own voice. The voice is the name its recordings share
  before their last `_`, the one most of its lines are in, leaving out a
  voice named as another set's file. A set with no line left has the
  voice of the recordings whose name spells the set's file name's letters
  in order. A line in another voice plays the recording of the same kind
  in the set's voice, where the talk table has one. Every other set of
  both games is unchanged.
  The template part is a second divergence, proposed on 2026-12-18 and
  waiting on the owner's confirmation. A set is recorded for the bodies
  whose model (`appearance.2da` `race` or `modela`) is its file's name.
  A body's kinds are the `soundapptype` cells of every `appearance.2da`
  row drawn with its models (humanoid, droid of each size, beast, and so
  on). When a template's set is recorded for bodies of other kinds only,
  the creature speaks with the set named after its own model, if that set
  says any line. A set named after no body, a set recorded for a body of
  the same kind (a human with another human's voice, a Mandalorian with a
  dark Jedi's), a body with no set of its own (K1's Wookiees, Gizka and
  turrets) and an own set with no line keep the template's set.
- Ours:       `asset_odyssey::creature` (`own_line`, `sound_set_line`,
  `body_sound_set`)
- Evidence:   `kjk sim probes --only "sound sets"`: on K1's data sound set
  3 says `c_drdasasin_bat1`, `_atk1`, `_hit1` and `_dead`, and no line of
  any set of either game plays a recording in another set's voice. K1's
  `g_wardroid01` speaks with `c_drdwar`, `g_kinrath02` with `c_kinrath`
  and `n_selkath` keeps `n_selkath`. TSL's `g_combatdroid01` speaks with
  `c_drdsentry`. The approved test `creatures_speak_with_their_own_bodys_set`
  checks K1's insane Selkath (`n_selkath`, pain grunts `n_selkath_hit1`
  and `_hit2`, death cry `n_selkath_dead`), the war droid `man28_pdroid`
  (`c_drdwar`) and TSL's Kelborn (keeps `n_darkjedim`).

### Q-0363 — KOTOR 2's dark body column for letter N

- Reference:  TSL (`SetAppearanceAlignment` in the Mac executable)
- Behaviour:  at an alignment of 40 or lower, a character wearing armour
  takes its dark body texture from the column that matches the body's
  letter: B from `texbevil`, I from `texievil`, L from `texlevil` and N
  from `texmevil`. TSL's `appearance.2da` has a `texnevil` column and no
  `texmevil` column, so a body with letter N never turns dark.
- Expected:   a letter N body would turn dark like the others.
- Status:     kept (faithful): kjk reads `texmevil` for letter N, as the
  executable does, so these bodies stay light.
- Ours:       `asset_odyssey::creature` (`align`)
- Evidence:   `kjk::probes::alignment_looks` (GitHub issue 330).

### Q-0386 — KOTOR 1 reads body letters only up to J

- Reference:  K1 and TSL (the base item loader in each Mac executable)
- Behaviour:  each game reads a base item's `bodyvar` cell in
  `baseitems.2da` as the body letter of the armour made from it. The cell
  counts only when it is one capital letter. KOTOR 1 takes A to J and
  KOTOR 2 takes A to Z. Any other cell, a small letter included, gives A.
  KOTOR 2's armour uses K to N, and its `appearance.2da` has model columns
  up to N. KOTOR 1's table stops at J.
- Expected:   the same in both games.
- Status:     divergence (for the owner to confirm): kjk reads A to Z in
  both games, as KOTOR 2 does. In KOTOR 1 a letter from K to Z finds no
  model column, and kjk then draws the row's A body (Q-0137), which is the
  body KOTOR 1 draws. The two differ only for a KOTOR 1 mod that adds
  model columns past J to `appearance.2da`. kjk would draw those columns
  and KOTOR 1 would not.
- Ours:       `asset_odyssey::creature` (`body_letter`)
- Evidence:   approved test `tsl_armour_body_letters` (proposed; GitHub
  issue 368), and `armour_body_from_base_item` for KOTOR 1.

### Q-0470 — Switching to a party member deletes the creature now played

- Reference:  TSL (`SwitchPlayerCharacter` in the Mac executable)
- Behaviour:  when a script switches the player to a companion, KOTOR 2
  first picks the companion's body. If its creature is in the area, that
  creature is used where it stands. Otherwise one is made from the party
  table at the player's place. Then the switch sends every party member to
  base: each leaves the party, the table keeps it as it stood, and its
  creature is deleted. The executable does not leave out the companion just
  switched to. So when that companion was in the party, the creature the
  player now controls is deleted with the rest. Goto's yacht runs into this
  when the player sends a companion who came aboard in the party (#401).
- Expected:   the companion switched to stays alive and is played.
- Status:     divergence (approved by the owner 2026-11-14). kjk sends the whole
  party to base first, the companion switched to included. That companion
  is then made anew from the party table beside the player, as one that was
  not in the area is made. On Goto's yacht this puts it at the docking bay,
  where the scene puts the rescue party. The executable's own outcome is a
  deleted player creature, which kjk cannot play.
- Ours:       `sim::script::engine` (`switched_to`, `party_to_base`)
- Evidence:   probe `tsl_switch_sends_party_to_base` (`kjk sim probes
  --only switch`).

### Q-0545 — Text in a window wider than 16:9 grows with the width

- Reference:  TSL (Aspyr's KOTOR 2)
- Behaviour:  KOTOR 2 picks its text size and its "a" or "b" font sheets
  by the window's width alone. Text is drawn at its own size up to 2045
  pixels wide and grows by half its size for each further 1024 pixels. A
  3440 × 1440 window therefore draws text twice its size, and a 2560 ×
  1440 window draws it 1.5 times its size. Both windows are as tall, so
  the larger text in the wider window cramps the menus, and more so with
  kjk's "Up to 16:9" menu width, which keeps the menus as wide as in the
  16:9 window.
- Expected:   the screens look the same in every window of one height,
  from 4:3 to 32:9.
- Status:     divergence (asked for by the owner 2026-11-14, after a player's
  report from a 3440 × 1440 screen; approved by the owner 2026-11-15). kjk picks
  the text size and the font sheets by the width of a 16:9 window of the
  same height whenever the window is wider than 16:9. A window of 16:9 or
  narrower is sized as KOTOR 2 sizes it.
- Ours:       `ui::draw` (`sized_width`, `text_size`, `Sizing::physical`)
- Evidence:   probe `text_size_past_16x9` (`kjk gui probes`, approved
  test `gui_layouts`), and screenshots of the inventory at 3440 × 1440 and
  2560 × 1440.

### Q-0565 — A model node of no known type is a plain node

- Reference:  TSL (Aspyr's KOTOR 2, the code that loads a binary model)
- Behaviour:  The game reads a node by its whole flag word. It knows twelve
  words: a plain node (0x001), a light (0x003), an emitter (0x005), a
  camera (0x009), a reference (0x011), a mesh (0x021), a skin (0x061), an
  animated mesh (0x0a1), a dangly mesh (0x121), a walkmesh (0x221), a
  trigger (0x401) and a lightsaber blade (0x821). A node with any other
  word is kept as a plain node. The game reads its header and nothing
  else. It does not read the node's children, its controllers or the
  headers of a light, an emitter or a mesh. The model loads, and the node
  draws nothing. Its list of children is left as the file wrote it, so
  the game would follow a wrong address if anything walked that list.
- Expected:   the bits read one by one, or the model refused.
- Status:     reproduced, except for the list of children. kjk reads such
  a node with no children. kjk used to refuse the model, and with it the
  area that needs it. A player's `l_drdprot` model, in the areas of the
  droid planet M4-78 that a mod adds, has a node with the word 0x6310
  (issue 451).
- Ours:       `fmt_odyssey::mdl` (`NODE_TYPES`, `Cursor::node`)
- Evidence:   approved test `unknown_model_nodes_read_plain`. `kjk formats
  k1` and `kjk formats tsl` count such nodes as "node of no known type".

### Q-0570 — A room laid over the area's own rooms stops nobody

- Reference:  TSL with TSLRCM (KOTOR 2's walker, reone, xoreos)
- Behaviour:  TSLRCM's rebuilt Jedi Enclave (650dan) adds three rooms of
  the Ebon Hawk for the scene of the companions aboard. It places them at
  the Hawk's own coordinates, so they lie in the same space as the
  Enclave's rooms. The Enclave's visibility file never names them, so the
  game draws them only to a camera inside them. KOTOR 2 moves characters
  on walkmeshes only, so the Hawk's hull stops nobody walking through the
  Enclave, and the Hawk's floor keeps the scene's actors where they stand.
- Expected:   a mod would place a second set at coordinates of its own,
  away from the area's rooms.
- Status:     kept. kjk meets the drawn rooms as solid, so the Hawk's hull
  stood across the corridor door of the council chamber as a wall nobody
  saw (bug report of 2026-11-15). Now a room's drawn triangles are left
  out when the visibility file cuts it off from every other room, it has
  walkable floor of its own, and some of its triangles stand within a
  standing body's height over another room's walkable floor. Its walkmesh
  is kept. In 650dan this leaves out the Hawk's room 003ebof, 9715
  triangles. No room of an unmodded module of either game meets the rule.
- Ours:       `collision_odyssey` (`laid_over`, `out_of_sight`,
  `stands_in`)
- Evidence:   probe `rooms_out_of_sight` (`kjk collision probes`), the
  walk from the reporter's save to the exit (`kjk playthrough tsl
  @council 'to Trans006EBO'`), and `kjk collision build` over every module
  of both games.

### Q-0660 — Tatooine's Sand People stay at peace after the disguise is taken off in Anchorhead

- Reference:  K1 (Tatooine's scripts; the executable's AdjustReputation as
  TSL's Mac build shows it, which K1's matches for every other case, Q-0337)
- Behaviour:  The Dune Sea, the Sand People's territory and their enclave
  each run the same heartbeat. When every human member of the party wears
  the Sand People disguise, it raises the player's standing with the Sand
  People by 50 (from hostile to neutral) and sets the global
  `tat_TuskenSuit`. When a human member no longer wears it, it lowers the
  standing by 50 and clears the global. The source of both changes is a
  placeable of the Sand People's faction, `tat18_tuskanfac`, which only
  those three areas have. Anchorhead's enter script also lowers the
  standing by 50 and clears the global when the global is set, but it
  names the same placeable, which Anchorhead does not have. The
  executable changes nothing when the source is no object, so the global
  is cleared and the standing stays raised. A player who walks into
  Anchorhead wearing the disguise is then at peace with every Sand Person
  for good, with or without the disguise. The guards and warriors only
  turn hostile through their conversations, the Dune Sea's ambushes do
  not start (their triggers need the player to be the Sand People's
  enemy), and the territory's turrets, also of the Sand People's
  faction, never fire. A player of the original game describes the same
  state: the robes taken off, the Sand People still let the party in.
- Expected:   Anchorhead's script would lower the standing by a member of
  the faction that exists everywhere, or the heartbeat would lower it
  whenever the standing is raised and someone is not disguised.
- Status:     kept (bug report of 2026-11-15 on Discord, v0.18.3 or older)
- Ours:       `sim::script::engine` (`AdjustReputation` with no source
  faction), `sim::module::adjust`
- Evidence:   probe `reputation_missing_source_changes_nothing` (`kjk sim
  probes reputation`). A headless run from the chain's `dune_sea`
  checkpoint: the disguise on in the Dune Sea (`AdjustReputation(PC,
  tat18_tuskanfac, 50)`), out to Anchorhead (`AdjustReputation(PC,
  nothing, -50)`, `tat_TuskenSuit` cleared), plain clothes on, back in
  the Dune Sea: the ambush triggers read `GetIsEnemy(PC,
  tat18_tuskanfac) = 0`, the territory's turrets perceive the party and
  never fight, and nobody at the enclave's gate attacks. The same walk
  with the disguise taken off inside the territory lowers the standing
  again, and the guards and turrets fight.
  The TSL Mac program's `ExecuteCommandAdjustReputation` was read again on
  2026-11-17. It changes nothing unless the target is a creature and the
  source object has a faction. The standings are saved in the game's
  `REPUTE.fac` when a module is left (`SaveModuleFAC`) and loaded when the
  next one starts (`LoadModuleStart`), so the raised standing follows the
  player out of Anchorhead. A second headless run (2026-11-17, unmodded)
  walked the Dune Sea's five ambush triggers. All five ambushed a party
  without the disguise. The fourth trigger did not fire with the disguise
  on, and the third and fourth did not fire after the trip to Anchorhead. With the K1 Community Patch, whose Dune Sea heartbeat
  sets the standing from the disguise every 6 seconds, the same trip ends
  with the next trigger's ambush.

### Q-0661 — A conversation line's gestures start with the line, not with its words

- Reference:  K1 and TSL (conversation lines, `AnimList` and LIP files)
- Behaviour:  A conversation line can give each of its participants an
  animation, such as a laugh, a nod or a shrug. The line holds no time for
  it. The game starts the animation when the line starts and plays it for
  the line's whole length. The line's LIP file moves only the speaker's
  mouth, and it never moves the body. So a gesture meant for one word plays
  from the line's first word. A long line can show a laugh or a shrug
  several seconds before the speaker gets to it. For example, in Taris
  Upper City South (`tar_m02ac`) Carth says "Wait a minute, let me get
  this straight. You *lost* your lightsaber? Ha-ha! I mean, isn't that a
  violation of some kind of Jedi code or something?" This is entry 89 of
  `banter.dlg`. Its `AnimList` gives Carth row 41 of
  `dialoganimations.2da`, the looping `Talk_Laughing`. The line has no
  `Delay`. Carth starts laughing on "Wait a minute", a full sentence
  before his "Ha-ha".
- Expected:   each gesture would start on the words it goes with.
- Status:     kept (https://github.com/kjk-engine/kjk/issues/414, a bug
  report on v0.18.1). The original game shows Carth's early laugh too.
- Ours:       `sim::script::dialogue::lines` (`gestures`)
- Evidence:   the report's scene played in the original game, with
  `kjk report original <report zip> --party p_carth --party p_bastilla`,
  and in kjk, with `kjk dialogue run k1 tar_m02ac --party p_carth --party
  p_bastilla --talk Carth --dialog banter`.

### Q-0720 — A conversation's music plays through once and outlasts the conversation

- Reference:  TSL (the DLG's `AmbientTrack`); K1 reads the same field
- Behaviour:  When a conversation that names a track in `AmbientTrack`
  begins, TSL's executable starts that track from `streammusic`. It plays
  it in priority group 4 of `prioritygroups.2da` and never turns looping on
  for it, so the track plays through once. The end of the conversation does
  not stop it. The track stops only when it reaches its end, when the next
  conversation begins (that conversation's own track, or none, replaces
  it), when the area is unloaded, or when a movie or the credits play. The
  area's own music plays on beside it. Atton's comlink calls in the Peragus
  mining tunnels (`102atton.dlg`) name `mus_s_misc`, a track of 15.4
  seconds. A short call ends before the track does, so the track goes on
  for the rest of its 15.4 seconds after the call has ended.
- Expected:   the conversation's track would stop when the conversation ends.
- Status:     kept. kjk looped the track until the next conversation or the
  next load, which a player reported from the Peragus tunnels on
  2026-11-17 (music looping forever after Atton's call). It now plays
  through once as in TSL.
- Ours:       `kjk_game::ambience::TalkMusic`
- Evidence:   `kjk sim probes --only "conversation music"`, and the
  `peragus_tunnels` route's recording replayed with `kjk --headless play
  --replay`, whose log shows `mus_s_misc` stopping after one play.

### Q-0721 — TSLRCM's docks ambush locks the party in Mira's apartment

- Reference:  TSL with TSLRCM (Steam Workshop item 485537937); the script
  `k_303_zattack` exists only in TSLRCM's `303nar.mod`
- Behaviour:  After T3-M4's warehouse mission, the Zhug and Gand ambush
  in the Nar Shaddaa docks runs `k_303_zattack`. The script closes every
  open door in the area, except the doors tagged `door_stayopen` and the
  flophouse door to Mira's apartment (`Flophouse_Secret`). It then locks
  every door, those included. The flophouse door is the apartment's only
  way out. The ambush starts while the party is still inside the
  apartment, in the original game and in kjk. If the flophouse door is
  closed at that moment, the party is locked in and can never reach the
  ambushers. A player reported this on
  https://github.com/kjk-engine/kjk/issues/555. TSLRCM players have
  reported getting stuck at the docks' locked doors in this scene four
  times between 2015 and 2026.
- Expected:   the ambush would leave the party a way out of the apartment.
- Status:     fixed (approved 2026-11-18, by the owner on
  https://github.com/kjk-engine/kjk/issues/555). In kjk, `k_303_zattack`
  never locks the flophouse door. It still locks every other door, and
  other scripts still lock the flophouse door.
- Ours:       `data/encounters/tsl/303nar.encounter` (`spare_lock`), read
  by `session::encounters`; `SetLocked` in `sim::script::engine` obeys
  `ObjectData::spared_locks`
- Evidence:   `use_scripts`'s `spared_lock_holds_against_its_script` check
  and `encounters_count_drivers`'s `spare_lock_reaches_the_door` check.
  The scene was played headless with `kjk playthrough tsl 303nar`. The
  party starts at the waypoint inside the apartment, and the scripts
  `a_unlock_sctdoor` and `k_303_zattack` run first. The party is no longer
  shut in by the flophouse door. The player's save from the report, played headless with
  `kjk playthrough tsl @now.kjkv` and a `fight 60` goal, has no fight with
  the door locked. With the door unlocked, the party leaves the apartment
  and kills all the ambushers.

### Q-0722 — A forced move to a mark where an unpushable body stands finishes beside it

- Reference:  KOTOR 1 & TSL (`CSWSCreature::WalkUpdateLocationDistance`,
  `ActionForceMoveToObject`, `ActionForceMoveToLocation`)
- Behaviour:  When a scripted move's destination is occupied by a body that
  cannot be pushed aside (such as the player's character or an active party
  member), a normal move (`ActionMoveTo*`) bumps up to six times and ends
  short of the mark so the queue continues, whereas a forced move
  (`ActionForceMoveTo*`) retries until `fTimeout` (30 seconds by default)
  and then teleports onto the mark. In scenes where the player stands on an
  NPC's staging waypoint, a forced move freezes or circles against the
  player for up to 30 seconds before popping onto them.
- Expected:   a character reaching an occupied non-trigger mark would stop
  beside the occupant and let the scene continue without stalling for the
  timeout, while still entering any `OnEnter` trigger polygon around an exit
  mark.
- Status:     fixed. When an unpushable body stands within passing room of a
  goal that is not inside an unentered `OnEnter` trigger, and the walker
  stops on contact within `walking.walker.arrive_beside_m` (1.2 m) of the
  goal, both normal and forced moves finish at once as `ArrivedBeside`.
  Trigger goals still require entering the trigger's outline first, then end
  inside the trigger rather than walking into the occupant.
- Ours:       `sim::walk::kotor_step`, `sim::script::State` (`ArrivedBeside`)
- Evidence:   `cantina_4_two_walkers_one_mark`,
  `cantina_5a_player_on_nontrigger_mark`, and
  `cantina_6_forced_move_occupied_mark` in `kjk sim probes --only cantina`.

### Q-0730 — Force Jump costs a share of the Jedi's whole pool

- Reference:  JA (Jedi Academy's Force jump, whose pool is always 100
  points)
- Behaviour:  While a Force jump rises, Jedi Academy takes a number of its
  Force points every 0.2 or 0.3 seconds, more the faster the jumper rises,
  divided by the jump's rank. Every Jedi Academy pool holds 100 points, so
  these numbers are a percentage of the pool. kjk charged them as a
  percentage of the Jedi's maximum Force points, so one full jump took 28% to
  40% of any pool. A Jedi with 200 Force points paid about 80 points for one
  jump, four times what Force Wave costs.
- Expected:   a jump would cost the same small number of Force points
  whatever the size of the pool.
- Status:     fixed (the Force rebalance design, 2026-11-29). Each payment
  is a flat number of hundredths of a Force point, divided by 1 at rank 1,
  2 at rank 2 and 5 at rank 3 (`[jump.cost_divisor]`). A rank 3 jump rises
  twice as high as a rank 2 jump, so dividing by the rank alone would make
  it cost more than a rank 2 jump. A full held jump costs 7 Force points at
  rank 1, 4.9 at rank 2 and 3.4 at rank 3. A short hop that never rises past a normal jump's height is
  still free.
- Ours:       `sim::motion::force_jump`, `[jump.cost_points]` and
  `[jump.cost_divisor]` in `data/rules/force.toml`
- Evidence:   `kjk sim probes --only flat_jump_cost`

### Q-0731 — Heal needs no free hand and shows no gesture

- Reference:  kjk's own stand-in for KOTOR's Cure, Heal and Master Heal
  (Jedi Academy's team heal)
- Behaviour:  The heal powers went off the moment the key was pressed, with
  no hand held out. A player could use Heal in the middle of a lightsaber
  swing, and again on the next frame.
- Expected:   KOTOR plays a cast for every Force power, Heal included.
- Status:     fixed (the Force rebalance design, 2026-11-29). Cure, Heal and
  Master Heal need a free hand, as every other KOTOR power does, and the
  Jedi holds the hand out for the cast time (`[casting.hand_ms]`). No
  delay is added after the cast.
- Ours:       `sim::world::powers::Cast::heal`
- Evidence:   `kjk sim probes --only heal_needs_a_hand`

### Q-0732 — Force Pull costs the Jedi's best push power

- Reference:  kjk's own Force Pull (JA's pull; KOTOR has no pull row)
- Behaviour:  Force Pull has no `spells.2da` row. It is cast at the rank of
  the best push power the Jedi knows, and it was charged that power's
  cost. A Jedi who knew Force Wave paid 20 Force points for a pull.
- Expected:   Force Pull uses Force Push's row for its icon and its text, so
  it would cost what Force Push costs.
- Status:     fixed (the Force rebalance design, 2026-11-29). Force Pull
  costs what Force Push costs, 10 Force points in both games. It is still
  thrown at the rank of the best push the Jedi knows.
- Ours:       `sim::combat::force::selected`
- Evidence:   `kjk sim probes --only pull_costs_push`

### Q-0733 — Absorbing a power gives a share of the absorber's own pool

- Reference:  JA (Force Absorb)
- Behaviour:  A Jedi Academy character under Force Absorb regains 6 Force
  points when it is pushed or pulled, twice that at the second rank, and 1
  point for each strike of lightning or drain. Every Jedi Academy pool
  holds 100 points. kjk gave those numbers as a percentage of the
  absorbing Jedi's maximum Force points, so a Jedi with a large pool
  gained far more than the power had cost its caster.
- Expected:   the gain would depend on the power absorbed, not on the
  absorber's pool.
- Status:     fixed (the Force rebalance design, 2026-11-29). A character
  under Force Resistance or Force Immunity gains half of the Force points
  the caster paid for a throw, and half of what the caster pays for each
  strike of a held lightning or drain power.
- Ours:       `sim::world::powers::Cast::feed`, `[absorb.throw_gain]` and
  `[absorb.tick_gain]` in `data/rules/force.toml`
- Evidence:   `kjk sim probes --only absorb_gains_half_the_cost`

### Q-0734 — A Force throw always throws its target

- Reference:  JA (the throw), K1 and TSL (`k_sp1_generic`'s Force Push,
  Force Whirlwind and Force Wave)
- Behaviour:  kjk throws with Jedi Academy's delivery and lets KOTOR's
  impact script decide the rest. The script rolls Force Resistance and a
  Reflex save before it stuns and harms its target. The delivery rolled
  nothing, so a target that resisted or saved was still thrown across the
  room, and Force Wave knocked it down at close range.
- Expected:   KOTOR's own rolls would decide whether the target is thrown.
- Status:     fixed (the Force rebalance design, 2026-11-29). Before Force
  Push, Force Whirlwind, Force Wave or Force Pull throws a target, the
  target rolls against Force Resistance. A target that resists is not
  thrown, not knocked down, and is left out of the impact script. Otherwise
  the target rolls a Reflex save against the Jedi's power DC. A target that
  saves is thrown at half the speed and is not knocked down. The impact
  script's own `ResistForce`, `ReflexSave` and `GetReflexAdjustedDamage`
  on that target answer with the same rolls, so no target rolls twice
  against one throw. Without a script, Force Whirlwind's stun uses the same
  rolls. This is about real-time combat. In Classic combat the impact script
  alone decides who is pushed back, and it rolls for itself. A target that
  saves against Force Push or Force Wave is pushed back all the same in K1,
  and is not pushed back in TSL, as each game's own script says (changed on
  2026-12-23).
- Ours:       `sim::world::powers::Cast::push_pull`, `sim::script::Cast::rolled`,
  `ResistForce` and `ReflexSave` in `sim::script::engine`
- Evidence:   `kjk sim probes --only throw_allows_a_save` and
  `kjk sim probes --only script_shares_the_rolls`

### Q-0735 — A second throw strikes a target that is still down

- Reference:  kjk's delivery of KOTOR's throws
- Behaviour:  KOTOR's Force Wave stuns its target for 6 seconds and deals
  one and a half times the caster's level in damage. Force Push and Force
  Wave can be used again after 1.1 seconds. Each new Force Wave on enemies
  who were still stunned by the last one dealt its damage again.
- Expected:   a throw would not strike a target that the last throw still
  holds down.
- Status:     fixed (the Force rebalance design, 2026-11-29). A target that
  is knocked down, held by Force Whirlwind, or held by a state that the
  script of Force Push, Force Whirlwind or Force Wave applied is not thrown
  by another of these powers. It is left out of the impact script, so it
  takes no damage. The Jedi still pays for the power. Force Repulsion has
  no throw of its own in kjk, so it is not one of these powers. In Classic
  combat a target that is still down is pushed and hurt again, as in both
  original games, whose push does not look at that.
- Ours:       `sim::world::powers::Cast::thrown_down`
- Evidence:   `kjk sim probes --only no_second_wave_while_knocked_down`,
  `no_second_wave_while_whirled` and `no_second_wave_while_stunned`

### Q-0740 — KOTOR 1's Force points regenerate at a flat rate in combat

- Reference:  K1 (kjk's own regeneration, after Jedi Academy's 20-second
  refill for a full pool)
- Behaviour:  Before this change, a character's Force points in K1 refilled
  from empty in 20 seconds whatever the size of the pool, in combat and out
  of it. A level 20 Jedi with 200 Force points regained 10 points per
  second in the middle of a fight.
- Expected:   a Jedi would run short of Force points in a long fight, as in
  KOTOR, where Force points barely return during combat.
- Status:     changed (the Force rebalance, owner's decision of
  2026-11-29, updated 2026-11-30). Out of combat, the pool refills in 15
  seconds (Q-0760). In combat, a character with Force points regains 1 point
  per second plus 0.5 points per second for each point of its Wisdom
  modifier, and never less than 1 point per second. Effects that raise Force
  point regeneration add their percentage to this rate. Enemies follow the
  same rule. A character without the Force refills its Stamina in 15
  seconds, in combat and out of it. Stages that run no game scripts keep the
  15-second refill in combat too. TSL keeps its own regeneration in combat
  and uses the 15-second base refill out of combat (Q-0760).
- Ours:       `sim::combat::force::combat_rate`,
  `sim::combat::force::regenerate_fighting`, the regeneration step in
  `sim::world::powers`; `force.pool.combat_rate` and
  `force.pool.wisdom_rate` in `data/rules/force.toml`
- Evidence:   `kjk sim probes --only "force points"`: the checks
  `padawan_in_combat`, `master_in_combat`, `low_wisdom_in_combat`,
  `refills_out_of_combat` and `stamina_unchanged`.

### Q-0741 — Toggled powers, Force Jump, and post-cast pause stop Force regeneration

- Reference:  Jedi Academy (its powers stop regeneration while they run)
- Behaviour:  PR #947 temporarily allowed Force points to regenerate while
  Force Speed, Force Armor, Force Immunity, Affect Mind, Fury, Force Sight,
  and Force Jump were active, pausing only for 1 second after a power was
  paid for.
- Expected:   toggled powers and Force Jump should pause Force point
  regeneration while active, as previously in kjk, in addition to the
  1-second post-cast pause after a power is paid for.
- Status:     reverted (owner's decision of 2026-12-05). Toggled powers
  (Force Speed, Force Armor, Force Immunity, Affect Mind, Fury, Force Sight)
  and Force Jump pause Force point regeneration while active. Every Force
  power that costs Force points also stops regeneration for 1 second after
  it is paid for. A thrown lightsaber counts as such a power. Lightning and
  a grip still stop regeneration while they run, and a drain power still
  pauses it with each strike.
- Ours:       `ForceState::cast_pause_until` and `ForceState::pausing` in
  `sim::combat::force`, `Cast::pay` in `sim::world::powers`;
  `force.pool.cast_pause_ms` in `data/rules/force.toml`
- Evidence:   `kjk sim probes --only "force points"`: the checks
  `pause_after_power` and `toggles_pause_regeneration`.

### Q-0742 — A party member's alignment changes power costs in KOTOR 1

- Reference:  K1 (`forceadjust.2da`, `CSWSpell::GetAdjustedForcePoints`, `CSWSCreatureStats::UnReadySpell`, `GetSpellUsesLeft`)
- Behaviour:  In K1, `CSWSpell::GetAdjustedForcePoints` multiplies `spells.2da`'s `forcepoints` by `forceadjust.2da` (row = alignment / 10, `goodcost` / `evilcost`, `1.0` for universal) and truncates, with no Charisma discount, no minimum-1 floor, no room Force rating, and no Force forms. `UnReadySpell` and `GetSpellUsesLeft` apply the table to party members only.
- Expected:   K1 party members pay the truncated `forceadjust.2da` product without TSL's Charisma discount or minimum-1 floor; non-party casters pay the listed cost.
- Status:     matched (Phase G, F4). K1 loads `forceadjust.2da` and applies it to party members only, truncates, and uses `world.force_costs.charisma_ease_k1` and `world.force_costs.least_k1` without TSL's Charisma ease, room rating, or Form multipliers.
- Ours:       `fill` and `force_rules` in `session::sheets`, `ForceRules::cost_with_rules` in `sim::module`
- Evidence:   `crates/approved_tests/tests/suite/phase5_9g_force_rules.rs` (K1 and TSL alignment-cost rows).

### Q-0743 — A Jedi's lightsaber specials are charged as if the pool were at most 40 points

- Reference:  Jedi Academy (a special costs a percentage of the Force pool)
- Behaviour:  Under Jedi Academy's rules a kata costs half of the
  character's maximum Force points. A Jedi with 200 Force points paid 100
  of them for one kata.
- Expected:   a special would cost a Jedi about what it costs in Jedi
  Academy, where pools are about 100 points.
- Status:     changed (the Force rebalance design of 2026-11-29, waiting for
  the owner's approval). For a character with Force points, a pool larger
  than 40 points counts as 40 when the cost of a lightsaber special is
  worked out. A kata then costs at most 20 Force points, a forward or back
  special 10, and a side special 4. A character without the Force is
  charged from the whole Stamina bar as before. Feat attacks already cost a
  Force user nothing.
- Ours:       `Kit::charged_pool` in `sim::combat::saber`;
  `saber_moves.costs.force_pool_cap` in `data/rules/saber_moves.toml`
- Evidence:   `kjk sim probes --only "force points"`: the check
  `kata_cost`.

### Q-0750 — A scripted lightning or drain power strikes on a balanced interval while held

- Reference:  JA (a held lightning or drain power runs as long as its key is
  held); KOTOR (each power is one cast with one cost)
- Behaviour:  In Jedi Academy, a lightning or drain power of rank 2 or 3
  keeps going while the key is held, and its cost is charged again for
  every second it continues. kjk used to run the power's KOTOR impact
  script again every second the key was held and to charge the cost every
  second. PR #947 then cut every scripted use off after 0.5 seconds so
  held rank 2–3 powers stopped channeling altogether.
- Expected:   rank 2 and 3 lightning and drain powers stay continuously
  channeled while their key is held (matching JA's channeling feel),
  while pacing scripted damage and Force point drain to match KOTOR's
  Force rebalance.
- Status:     changed (restored continuous channeling with Force rebalance
  pacing). Rank 1 (`Shock`, `Drain Force`) remains a 0.5 s single-strike
  use. At ranks 2 and 3 (`Force Lightning`, `Force Storm`, `Drain Life`,
  `Death Field`, `Improved Drain Force`, `Master Drain Force`), where
  the power's script runs, holding the key keeps the channel going past
  its first 0.5 s: it strikes immediately on start (retrying every
  50 ms if no target is yet caught) and then once every
  `force.channel.impact_every_ms` (2 seconds), paying its listed cost
  once for the first 0.5 seconds and the same amount again over each
  `impact_every_ms` it continues. Each strike's script rolls once, and
  the target's guards reduce its damage once. What is left is dealt in
  equal parts, one every `force.channel.stream_every_ms` (250 ms), over
  the next 2 seconds, so the beam hurts its target continuously. Drain
  Life's and Death Field's healing and the drain powers' Force points are
  dealt out the same way. Where no script runs, the power keeps Jedi
  Academy's per-second held drain and 50 ms strikes.
- Ours:       `sim::world::powers::Cast::run`, `sim::combat::force::channel_cost`,
  `sim::world::harm::hurt`, `sim::combat::force::ForceState::stream`
- Evidence:   `kjk sim probes --only "tsl force"`, the
  `lightning_and_drain_strike_once` and
  `lightning_and_drain_strikes_streamed` checks.

### Q-0751 — A scripted grip is charged once

- Reference:  JA (a grip is charged again for every second it is held);
  KOTOR (Wound, Choke, Kill and Force Crush are one cast with one cost)
- Behaviour:  kjk charged a grip whose KOTOR script runs once when the grip
  took hold, and then again every second while the script's deferred damage
  was still waiting. A Choke that lasts 6 seconds therefore cost about six
  times its listed Force points.
- Expected:   the grip would cost its listed Force points once, as in KOTOR.
- Status:     fixed (the Force rebalance, 2026-11-29). Where the power's
  script runs, the Jedi is charged the listed cost once, when the grip
  takes hold, and nothing while the grip lasts. Where no script runs, the
  grip keeps Jedi Academy's charge per second.
- Ours:       `sim::world::powers::Cast::start`, `sim::combat::force::channel_cost`
- Evidence:   `kjk sim probes --only "tsl force"`, the
  `scripted_grip_charged_once` check.

### Q-0752 — An extra attack adds half a weapon hit

- Reference:  KOTOR (an extra attack per round is a whole extra attack)
- Behaviour:  kjk has no rounds, so it turns extra attacks into damage. Each
  extra attack per round used to add the full damage of a hit to every
  weapon hit. Master Speed, with 2 extra attacks, tripled weapon damage.
- Expected:   KOTOR's extra attack is one more attack roll per round, which
  can miss.
- Status:     changed (the Force rebalance, owner's decision of
  2026-11-29). Each extra attack adds 50% of the hit's damage. Knight Speed
  multiplies weapon damage by 1.5 and Master Speed by 2. The same rule
  applies to the extra attacks of TSL's lightsaber forms and of scripts.
- Ours:       `sim::combat::effects::extra_attack_damage`, called from
  `sim::world::harm`
- Evidence:   `kjk sim probes --only "tsl force"`, the
  `speed_extra_attack_damage` check.

### Q-0753 — A scripted Force Armor prevents no damage

- Reference:  KOTOR (Force Aura, Force Shield and Force Armor add +2, +4 and
  +6 to Defense and saving throws); JA (the protection powers stop 40%, 60%
  and 80% of incoming damage and charge Force points for it)
- Behaviour:  kjk used to apply Jedi Academy's damage prevention on top of
  the bonuses that the power's KOTOR script applied.
- Expected:   the power would do what its KOTOR description says.
- Status:     changed (the Force rebalance, owner's decision of
  2026-11-29). Where the power's script applied its own bonuses, a hit
  deals its full damage and takes no Force points. Jedi Academy's damage
  prevention applies only where no script runs.
- Ours:       `sim::world::harm` (the `force::protect` call)
- Evidence:   `kjk sim probes --only "tsl force"`, the `scripted_force_armor`
  check.

### Q-0754 — Force powers reach 15 meters, cones and grips 10 meters

- Reference:  JA (Force Push 13 meters, Force Whirlwind and Force Wave 26
  meters, lightning and drain 52 meters in a line, Force Storm 7.6 meters,
  Death Field 13 meters, grips 6.5 meters); kjk's stuns, fears, droid
  powers, Slow, Force Suppression and Force Breach reached 26 meters
- Behaviour:  The ranges came from Jedi Academy's multiplayer maps and
  differed by a factor of eight between powers.
- Expected:   KOTOR's fights take place in rooms, and a power is used on an
  enemy the Jedi can see.
- Status:     changed (the Force rebalance, owner's decision of
  2026-11-29). Force Push, Force Pull, Force Wave, lightning and drain in a
  line, stuns, fears, droid powers, Slow, Force Suppression, Force Breach
  and TSL's aimed powers with a personal range reach 15 meters. Force
  Whirlwind, Force Storm, Death Field, Wound, Choke, Kill and Force Crush
  reach 10 meters. Heal, Valor and Affect Mind keep their ranges. The
  enemy AI casts a push no farther away than the push reaches.
- Ours:       `data/rules/force.toml` (`push.aimed_reach`, `push.area_reach`,
  `channel.line_range`, `crowd.reach`, `lightning.radius`, `drain.radius`,
  `grip.range`), `sim::combat::force::push_pull_reach`,
  `sim::combat::ai::power_reach`
- Evidence:   `kjk sim probes --only "tsl force"`, the `power_ranges`
  check.

### Q-0760 — Out-of-combat Force points refill in 15 seconds in both games

- Reference:  JA (an empty Force pool refills in 20 seconds); TSL
  (`regeneration.2da` sets `fpregentime` to 90 seconds and `outofcombat` to
  1.0, refilling an unmodified pool in 90 seconds)
- Behaviour:  Between fights, waiting 20 seconds in KOTOR 1 or up to 90
  seconds in KOTOR 2 for Force points to recover created dead time before
  the next encounter.
- Expected:   out-of-combat recovery between fights should be brisk without
  making in-combat Force pools bottomless.
- Status:     changed (the Force rebalance, owner's decision of
  2026-11-30). `force.pool.refill_ms` is 15,000 ms. In KOTOR 1 an empty pool
  refills in 15 seconds out of combat, 1 point at a time. In KOTOR 2 an
  unmodified pool also refills in 15 seconds out of combat (`regenerate_tsl`
  scales the out-of-combat base rate to `table.time / 15` when that exceeds
  `table.out_of_combat`), while feats, forms, items and room Force ratings
  still add on top and in-combat regeneration is unchanged.
- Ours:       `data/rules/force.toml` (`pool.refill_ms`),
  `sim::combat::force::regen_every`, `sim::combat::force::regenerate_tsl`
- Evidence:   `kjk sim probes --only "force points"` (`refills_out_of_combat`)
  and `kjk sim probes --only "tsl force"` (`party_regenerates`).

### Q-0761 — Party combat state governs Force regeneration and Force Speed

- Reference:  KOTOR (`party::in_combat`, hostile creatures fighting within
  `PartyCombat`); JA (`combat_until`, an 8-second timer after dealing or
  taking a blow)
- Behaviour:  Party Force regeneration and `Force Speed`'s movement
  multiplier checked each fighter's 8-second `combat_until` hit timer.
  Running away from a boss for 8 seconds without exchanging blows switched on
  out-of-combat Force regeneration and doubled `Master Speed` to 2.0x in the
  middle of the fight, while killing the last enemy kept slow in-combat
  regeneration running until the 8-second timer expired.
- Expected:   a party member remains in combat for as long as a hostile foe
  is fighting near the party, and leaves combat as soon as the last fighting
  foe falls.
- Status:     fixed (the Force rebalance, owner's decision of 2026-11-30).
  In a module, party Force regeneration in `sim::world::powers` and party
  combat movement in `sim::world::movement` use `Res<InCombat>`
  (`party::in_combat`). Non-party creatures also stay on in-combat Force
  regeneration while targeting, engaging or chasing a foe.
- Ours:       `sim::world::powers::Cast::upkeep`,
  `sim::world::movement::move_actors`
- Evidence:   `kjk sim probes --only "force points"`, the
  `party_combat_state_gates_refill` check.

### Q-0762 — Cure, Heal and Master Heal use their listed spells.2da Force costs

- Reference:  KOTOR (`spells.2da` lists 25 Force points for Cure and Heal in
  K1. TSL's `spells.2da` lists 30 Force points for Cure, 30 for Heal, and 25
  for Master Heal, before alignment and room adjustments. An earlier note here
  listed 15, 25 and 30 for K1 and 15, 20 and 25 for TSL, which did not match
  either game's table.)
- Behaviour:  PR #947 set `force.heal.cost_times = 2.0`, doubling the base
  cost of healing powers before K1's `forceadjust.2da` alignment penalty,
  which pushed a dark-side Cure from 44 Force points to ~70–87 Force points.
- Expected:   Cure, Heal and Master Heal should charge their listed
  `spells.2da` cost before alignment and room adjustments.
- Status:     reverted (owner's decision of 2026-12-05). `force.heal.cost_times`
  is `1.0`, so `ModuleData::power_cost` uses the listed `spells.2da` cost
  before alignment and room adjustments apply.
- Ours:       `data/rules/force.toml` (`heal.cost_times`),
  `sim::module::ModuleData::power_cost_with_rules`
- Evidence:   `kjk sim probes --only "force points"`, the `heal_uses_listed_cost`
  check, and `kjk sim probes --only "force fixes"`, the `heal_needs_a_hand` check.

### Q-0763 — AI Jedi and Sith use Force Pull and guided Throw Lightsaber

- Reference:  KOTOR (enemies can cast `Throw Lightsaber`, and KOTOR has no
  separate `Force Pull`); JA (computer-controlled Jedi pull fleeing targets
  and throw their sabers)
- Behaviour:  `combat::ai` filtered out `force::PULL`, and `Cast::Press`
  released `Throw Lightsaber` after one tick so a thrown saber turned back
  after 0.5 seconds instead of flying to its target.
- Expected:   melee bosses and Jedi pursue fleeing targets with `Force Pull`
  and `Throw Lightsaber` when out of sword reach.
- Status:     changed (the Force rebalance, owner's decision of
  2026-11-30). Melee AI fighters who know a Force Push rank can choose
  `Force Pull` against a standing target outside melee reach, and AI
  fighters holding a lit lightsaber who know `Throw Lightsaber` or `Advanced
  Throw Lightsaber` hold and aim the throw through its outbound flight.
- Ours:       `sim::combat::ai::power_cast`, `sim::combat::choose::score`,
  `sim::world::minds::choices::Chooser::powers`, `sim::world::minds`
- Evidence:   `kjk sim probes --only "enemy choices"`, the `pulls_fleeing_foe`
  and `throws_saber_at_range` checks.

### Q-0764 — The Sandral and Matale quarrel can end after its "[Success]" line

- Reference:  K1 (BioWare's data in `modules/danm14ad_s.rim`, conversation
  `dan14_cutscene`). The executable plays that data as it is.
- Behaviour:  in the quarrel between Nurik Sandral and Ahlan Matale, the
  persuade reply "Children grow up and leave eventually." links first to
  the entry "[Success] My little Rahasia..." with no condition. Its second
  link goes to the entry "[Failure] Not with a Matale she won't!". Because
  the first link has no condition, the player always sees "[Success]".
  The silent reply after that entry has one link, to Rahasia's entry
  "Father...". That link holds only when the script `k_con_perseasy` passes.
  The script makes a new persuade roll each time it runs. When the roll
  fails, no link holds and the conversation ends right after "[Success]".
  The scene that ends the quest (`k_pman_scene09`, journal `dan_romance`)
  then never plays, and the quest stays open. The roll can only fail when
  the main character's Persuade rank, divided by their level plus 5, is
  between 0.5 and 0.75. In that range it fails 25% of the time. The other
  persuade replies of this file put the roll on the link to their success
  entry and give the failure entry as the next link.
- Expected:   the roll decides between the "[Success]" and the "[Failure]"
  entries, as in the other persuade replies of the file. A failed roll then
  shows "[Failure]" and the conversation goes on.
- Status:     fixed (approved 2026-12-03 by David (Superd22), pending the
  maintainer's confirmation). kjk moves the `k_con_perseasy` condition from
  the silent reply's link onto the persuade reply's link to the "[Success]"
  entry. The silent reply's link is then unconditional. The change is made
  only on a conversation named `dan14_cutscene` whose persuade reply,
  silent reply and three entries have the talk-table lines and links
  described above. A mod that ships a different file under that name keeps
  its own links. The K1 Community Patch does not fix this conversation.
- Ours:       `sim::script::dialogue::fixes` (`persuade_on_success_link`),
  applied by `Library::with_dialogues`
- Evidence:   `kjk sim probes --only "persuade roll"`, GitHub issue
  https://github.com/kjk-engine/kjk/issues/960. With the roll set to fail,
  `dan14_cutscene` shows "[Failure]" and goes on. The same conversation
  under another name ends after "[Success]". With the roll set to pass,
  both show "[Success]" and then "Father...".

### Q-0765 — Dendis Dobo plays his first-meeting lines after Samhan is jailed

- Reference:  TSL (Obsidian's data in `modules/202tel_dlg.erf`, conversation
  `dendis.dlg`). The retail executable plays that data as shipped.
- Behaviour:  if the player arrests Samhan Dobo (`202TEL_Samhan_Gone = 1`)
  before speaking to Dendis Dobo, Dendis first plays entry 11 and entry 12
  (`c_local_set(30)`), which clear `LocalBoolean[30]` via `a_local_reset(30)`
  but never call `a_talktrue` (`LocalBoolean[10]` stays `0`). On the next
  visit, `StartingList[2]` (entry 10, the post-arrest greeting without Samhan)
  checks `c_talkedto` (`Not = 0`) AND `c_glob_bool_set("202TEL_Samhan_Gone")`
  with `Not2 = 1`, which inverts `202TEL_Samhan_Gone = 1` to false. The
  conversation falls through to `StartingList[3]` (entry 6, the first-meeting
  greeting warning about Samhan), which runs `a_talktrue` and advances to
  entry 7 where Samhan speaks his interjection line from jail
  (`wp_samhan_jail`).
- Expected:   `StartingList[2]` should require `202TEL_Samhan_Gone = 1`
  (`Not2 = 0`), and entry 11/12 should mark Dendis as spoken to via
  `a_talktrue`. TSLRCM fixes `Not2` on `StartingList[2]` (and adds
  `a_stockstore_01` to entries 10 and 11).
- Status:     kept (owner's decision of 2026-12-04). kjk evaluates the
  vanilla `dendis.dlg` conditions and scripts as authored.
- Ours:       `sim::script::dialogue::lines`, `sim::script::dialogue::start`
- Evidence:   GitHub issue https://github.com/kjk-engine/kjk/issues/1021.
  The reporter's `202tel` save preserved `LocalNumber[31] = 10` (Samhan's
  discount), `LocalBoolean[30] = 0`, `LocalBoolean[10] = 0`, and
  `202TEL_Samhan_Gone = 1`; running `dendis.dlg` under vanilla data matches
  the retail fallback to entry 6 and entry 7, while `KJK_WORKSHOP=on`
  (TSLRCM) routes to entry 10.

### Q-0766 — Accel pads boost a swoop anywhere over their drawn width

- Reference:  K1 and TSL (the swoop races' follower hit check). The check
  uses two spheres, one on the main character's swoop and one on the pad.
  Each sphere's radius is the area file's `Sphere_Radius`.
- Behaviour:  A pad gives its boost only when the swoop's sphere and the
  pad's sphere touch. Both spheres sit on the tracks' hooks, and the main
  character's hook rides above the pad's. On Telos the swoop rides 3.8 m
  above the pads and the two spheres reach 4 m, so the swoop must pass
  within about 1.25 m of a pad's centre line. The pad is drawn 8.16 m
  wide. A swoop that crosses the drawn pad 1.5 to 4 m off its middle gets
  no boost. On Nar Shaddaa and Onderon the swoop must pass within about
  3.1 to 3.8 m. One Onderon pad sits 4.6 m below the swoop's track and
  cannot be met at all. On Taris, Tatooine and Manaan the main
  character's sphere is 3 m, so the two spheres already reach past the
  pad's edge. A Nexus mod widens the pads because of the narrow reach
  (https://nexusmods.com/kotor/mods/1196).
- Expected:   a swoop whose middle crosses any part of the drawn pad gets
  the boost.
- Status:     fixed (approved 2026-12-05 by David). Each accel pad gets a
  reach. The accel pads are the models `mgf_accelpad01` in K1 and
  `mgf_acpad` in TSL. The reach is the hypotenuse of the pad's drawn half
  width and of the height at which the main character's track passes over
  the pad. The half width is 4.08 m in both games. The pad is met when the
  main character's middle comes within the reach, or within the two
  spheres when they reach further. So the swoop meets the pad anywhere
  over its width at its normal height. This changes the pads of Telos, Nar
  Shaddaa and Onderon. The pads of Taris, Tatooine and Manaan stay as they
  were, because the main character's sphere already reaches past the pad's
  edge there. On Taris the two spheres reach 5.66 m to the side. A pad
  farther across the ground from the main character's track than 50 m
  keeps the original reach. Tatooine's and Manaan's unused pads, parked
  1.6 km and more away, are such pads. A jump high over a pad still misses
  it. Mines, other followers and obstacles are unchanged. A script that
  sets a pad's sphere (`SWMG_SetSphereRadius`), even to the radius it
  already had, turns that pad's reach off, and the two spheres alone
  decide the hit again. No script of the games' races calls it. The reach
  is a sphere, so it also reaches 4.08 m along the track from the pad's
  middle at the swoop's normal height. The pads are drawn 18 m (K1) and 20
  m (TSL) long, so that stays on the drawn pad. This reach was chosen over
  a new test against the pad's footprint on the ground. It keeps the
  original swept two-sphere test, its timing and its fall-off with height,
  and changes only one number per pad, taken from the pad's model and the
  track. A footprint test would need the pad's turn and a new height limit
  of our own making.
- Ours:       `session::minigame::accel_reach` and `PAD_NEAR`,
  `sim::minigame::Follower::reach`, `sim::minigame::Mover::reach`,
  `sim::minigame::Course::pad_reach`, and `SWMG_SetSphereRadius` in
  `sim::script::minigame`.
- Evidence:   `kjk sim probes --only "minigame swoop"`
  (`accel_pad_met_over_its_width`, `accel_pad_sphere_set_by_script` and
  `accel_pad_old_snapshot`). The reporter's Telos flight of
  https://github.com/kjk-engine/kjk/issues/1052 met 14 of 23 pads. Along
  the same flight, 20 of the 23 pads fall within the new reach. The other
  three still miss. The swoop jumped 6.2 m over one of them, passed 4.5 m
  off the middle of another, just past its drawn edge, and passed 9.5 m
  off the third.

### Q-0767 — Orphaned unlocked `SetGlobalFadeOut` lifts when story work ends

- Reference:  K1 and TSL (scripted fades via `SetGlobalFadeOut` /
  `SetGlobalFadeIn` and dialogue exit).
- Behaviour:  When a conversation ends, the retail executables lift only
  fades set by a conversation node (`fade.conversation`). An unlocked
  script fade (`SetGlobalFadeOut` without `SetFadeUntilScript`) stays
  solid black forever if the script that was meant to call
  `SetGlobalFadeIn` is missing (for example under mods) or if its caller
  was destroyed before a delayed `SetGlobalFadeIn` fired, stranding the
  player on an unrecoverable black screen.
- Expected:   An unlocked covering fade (`fade.out && !fade.locked`)
  should not strand play on a permanent black screen once the
  conversation has ended (or a destroyed caller has dropped a non-AI
  delayed command) and no further non-AI story work, conversation,
  module transition, or `WorldFadeIn::AtDialog` hold remains.
- Status:     fixed (approved 2026-12-07). When `world_fade_in == Done`,
  no conversation is active or asked, no module transition or party loss
  is pending, and `Step::story_work_pending()` is false (ignoring
  `ai: true` ambient actions), `Step::finish` (when a node actually
  played) and the due-delayed loop (when a destroyed caller drops a
  non-AI delayed command) lift any unlocked covering fade via
  `Fade::lifted`. Locked fades (`SetFadeUntilScript`), `AtDialog` holds,
  and fades with pending non-AI delayed/queued work are left untouched.
- Ours:       `sim::script::dialogue::Step::finish`,
  `sim::script::Step::story_work_pending`, and the due-delayed loop in
  `sim::script::step`.
- Evidence:   GitHub issue https://github.com/kjk-engine/kjk/issues/1112
  (Leviathan `lev_m40aa` Mission switch left an unlocked
  `SetGlobalFadeOut` covering the screen for +24.5 s with empty
  conversation/pending/delayed queues and only patrolling guard
  `k_ai_master` `ai: true` actions remaining). Verified by
  `kjk sim probes --only "scene"` (`orphaned_fade_lifts_on_end`,
  `delayed_story_work_holds_fade_on_end`,
  `dropped_delayed_lifts_orphaned_fade`, `empty_talk_lifts_held_fade`).

### Q-0768 — Co-op guest companion passes through host during its private-conversation scripted walk

- Reference:  kjk co-op extension over Q-0267 (no retail co-op
  equivalent).
- Behaviour:  In single-player (Q-0267), a companion moved by a script
  outside a held conversation meets the player rather than walking
  through them. In co-op, when a guest (`Seat(1+)`) initiates a
  non-cutscene conversation (`party: false`, so the world is not held)
  whose script walks the party through a narrow doorway (such as Taris
  Undercity's gate rescue `tar04_outwom043` / `k_ptar_opengate`), the
  guest's companion could be body-blocked by the host standing in the
  doorway while the host walked straight through.
- Expected:   A guest-driven companion following a scripted move goal
  during its own active private conversation uses KOTOR's walker and
  passes through the host's body (`outside`) so narrow doorways cannot
  deadlock the scene, while single-player and free-play co-op keep
  Q-0267 intact.
- Status:     fixed (approved 2026-12-07). Scoped strictly to co-op
  guest seats (`players.len() > 1`, `avatar != LEADER_SEAT`) executing a
  scripted move during their own active conversation (`in_talk_move`),
  paired with `driven` and `Talk::held_by` resume fallback.
- Ours:       `sim::world::minds::think`, `sim::world::movement::move_actors`,
  `sim::world::interaction::use_objects`, and
  `sim::script::dialogue::Talk::held_by`.
- Evidence:   Discord `#bug-reports` thread `1578487899375280269` (Taris
  Undercity gate rescue in co-op). Verified by
  `kjk sim probes --only "drivers"` (`guest_private_scene_walks_and_resumes`)
  and `kjk sim probes --only "push"` (all 3 Q-0267 checks unchanged).

### Q-0769 — `override/` sound replacers win over `streamsounds/` for `c_`/`p_`/`n_` sounds

- Reference:  K1 (`CExoSoundInternal::PlayOneShotSoundAt`) and TSL
  (`CExoSoundInternal::Play3DOneShotSound`).
- Behaviour:  Both retail executables route 3D `PlaySound` one-shots whose
  resref starts with `c_`, `p_`, or `n_` (and creature sound-set streams)
  straight to `streamsounds/<resref>.wav`, bypassing `CExoResMan` (`override/`
  and `sounds.bif`). Many KOTOR sound-replacer mods install to `streamsounds/`,
  while others drop replacement `.wav`/`.mp3` files into `override/`.
- Expected:   Both `override/` and `streamsounds/` sound-replacer mods should
  override the vanilla copies in `chitin.key` (`sounds.bif`), with `override/`
  (and mod overlays) checked first, then `streamsounds/`, then lower archive
  layers (`patch.erf`, RIMs, ERFs, `chitin.key`), and finally `streammusic` /
  `streamwaves` / `streamvoice`.
- Status:     intentional improvement. `Resolver::sound` now checks
  `Rank::Directory` layers (`override/` and mod overlays, WAV or MP3) first,
  then `streamsounds/`, then lower archive layers, then other stream folders
  (keeping `streammusic` below archives so TSL's `mus_s_lightshort` /
  `mus_s_darkshort` alignment-shift jingles stay intact). A stale `c_*.wav`
  in `override/` will therefore win over `streamsounds/`, matching player
  expectations for `override/` mods.
- Ours:       `vfs::resolver::Resolver::sound`
- Evidence:   Discord `#feedback` thread `1577333364372013148` (Kashyyyk Tach
  sound-replacer mods ignored because `chitin.key`/`sounds.bif` shadowed
  `streamsounds/`). Verified by `kjk sim probes --only "vfs"` and
  `kjk sim probes --only "sound"`.

### Q-0770 — the rooms of a new camera view show one frame late after a cut

- Reference:  K1 (the executable picks the rooms to draw from where the
  camera stood when the frame began).
- Behaviour:  When a conversation or a cutscene cuts the camera to a new
  view, the first frame of the new view is drawn with the rooms of the old
  view. The rooms around the new view are missing on that frame, and the
  clear colour shows where they belong. kjk did the same. Its room culling
  ran before the conversation placed the camera for the frame. On the
  Endar Spire's bridge (m01aa), the first frame of Carth's line before the
  security camera's shot showed him against a black background.
- Expected:   the rooms of the new view drawn on the frame of the cut.
- Status:     fixed (divergence, approved by the owner 2026-12-10). After
  the camera is placed for the frame, kjk checks whether it moved more
  than 1 metre or turned more than 0.18 radians since the rooms were last
  picked. When it did, kjk picks the rooms again from the new place before
  the frame is drawn. The occlusion queries hide no room on the frame of a
  cut, so every room the VIS and the fog pick is drawn on that frame. A
  smaller move is picked up by the next frame's culling, as before. The
  lights the materials read and the grass still follow the camera one
  frame later.
- Ours:       `game::scene::cull_rooms_at_cut`, `game::scene::cull_rooms`,
  `game::room_queries::is_cut`
- Evidence:   `PARITY-FIXES.md` R4. The approved test `camera_cut_rooms` in
  `crates/approved_tests/tests/suite/phase5_8_parity_render.rs` runs the cut pass
  in a headless app. A camera moved 20 metres in the frame's late update
  shows the new view's rooms on that same frame, and a move of 0.8 metres
  leaves the rooms to the next frame.

### Q-0771 — a pause held back by a door action does not block later pauses

- Reference:  K1 (the client's automatic pause after a door action).
- Behaviour:  When the player uses, locks or bashes a door, K1 holds back
  the next automatic pause that comes within 5 seconds. The held pause
  waits 1 second. It then fires only if the player's character is not in
  combat. When the character is in combat at that moment, K1 keeps the
  held pause stored and never clears it. While a pause is stored, K1 skips
  its Enemy Sighted and Mine Sighted checks. So in K1 neither pause fires
  again until the player leaves the area.
- Expected:   the 5-second delay and the 1-second wait as in K1, without
  the stored pause that blocks every later Enemy Sighted and Mine Sighted
  pause.
- Status:     divergence, approved by the owner 2026-12-10. In the Classic
  mode, a door that a player opens, unlocks or bashes holds back the next
  Enemy Sighted or Mine Sighted pause within 5 seconds. The held pause
  fires 1 second later if no character that a player controls is in
  combat. Otherwise kjk drops it, and the next enemy or mine pauses the
  game as usual. The numbers are `rtwp.pauses.door_delay_ms` and
  `rtwp.pauses.door_recheck_ms` in `data/rules/rtwp.toml`.
- Ours:       `crates/combat_rtwp/src/sighted.rs`,
  `sim::world::sim_v7::door_used` (`combat_ctx_flags::DOOR_USED`)
- Evidence:   `PARITY-FIXES.md` R15, "Door actions delay the pause" and
  "Other differences". The approved test `enemy_sighted_table` in
  `crates/approved_tests/tests/suite/phase5_8_parity_combat.rs` checks that a
  held pause fires after 1 second out of combat, that it is dropped in
  combat, and that the next enemy then pauses the game.

### Q-NNNN — The Handmaiden's surrender reply leads to the imprisonment

- Reference:  TSL (Obsidian's data in `data/dialogs.bif`, conversation
  `handmaiden.dlg`). The executable plays that data as it is. Aspyr's
  Steam release for macOS also has a corrected copy of this conversation,
  `handmaiden.DLG`, in the game's `override` folder. kjk reads that folder,
  so an install with the corrected copy never meets this block. An install
  without it, or whose `override` folder was emptied, plays the data in
  `dialogs.bif`.
- Behaviour:  when the party first enters the Telos academy (`262tel`), the
  Handmaiden says "Lay down your weapons and you shall not be harmed."
  (entry 310). One of the player's replies is "All right - we mean no
  harm." (reply 464, talk-table line 132352). That reply runs
  `a_262imprison` with its first parameter at 0, a step the script does
  nothing for, and it links to no entry. The conversation then ends. The
  two other replies that give up the weapons, "Very well. I did not come
  here to do battle." (reply 467) and "I'll play along... for now."
  (reply 470), run the script's step 1 (a fade out) and lead to entry 314.
  That entry runs step 2. Step 2 puts Atton and Kreia in their cells and
  sets the global `262TEL_Atton_Talk` to 1. Its silent reply runs step 3,
  in which Atton starts his conversation `262atton`. After reply 464 none
  of this happens. `262TEL_Atton_Talk` stays 0, so Atton's conversation
  only offers its two "[Cheat Node]" replies. Kreia's conversation in the
  prison (`262kreia`) begins only when `262TEL_Atton_Talk` is 2, and it is
  the only way to free the party (`262TEL_CNPC_Freed`). The Ebon Hawk's
  ramp refuses to take off without the party ("You'll need your companions
  to fly the ship."). The game cannot go on.
- Expected:   reply 464 imprisons the party as replies 467 and 470 do.
  In Aspyr's corrected copy, this reply calls `a_262imprison` at step 1,
  keeps its light-side point and links to entry 314. TSLRCM's copy of
  `handmaiden.dlg` does the same.
- Status:     proposed, waiting on the owner's approval. kjk copies the
  script call and the link of reply 467 onto reply 464, as Aspyr's and
  TSLRCM's copies do. The reply keeps its light-side point (`a_givelight`). The
  change is made only on a conversation named `handmaiden` whose replies
  464 and 467 and entry 314 have the talk-table lines, scripts and links
  described above. Aspyr's copy, TSLRCM's copy and any other mod's file
  under that name keep their own data.
- Ours:       `sim::script::dialogue::fixes` (`surrender_leads_to_imprisonment`),
  applied by `Library::with_dialogues`
- Evidence:   `kjk sim probes --only "academy surrender"`, and the approved
  test `academy_surrender`. In `handmaiden`, the reply leads to entry 314
  and the imprisonment runs its steps 1, 2 and 3. Under another name the
  conversation ends after the reply with step 0. Discord report
  1583052303894847599 (17 December 2026): the player's save has no
  `262TEL_Atton_Talk` and no `262TEL_CNPC_Freed` among its globals,
  Atton offers only the "[Cheat Node]" replies, and the party is empty.
  Players of the original game report the same block on the Obsidian
  forums and on Steam.

### Q-0790 — K1 areas do not hear their own creatures enter

- Reference:  K1 and TSL (executables). On the first visit to an area, both
  games raise the area's `OnEnter` for every creature that the module places
  in it, with that creature as the one entering.
- Behaviour:  Scripts that do not ask who enters run once for each creature
  before the player's own entry. TSL's `k_enter_dan` needs this. It assigns
  Saedhe a jump, and Saedhe's first heartbeat clears that jump again.
- Expected:   the same in both games.
- Status:     divergence, proposed 2026-12-28, waiting on the owner's
  approval. kjk raises these events in TSL only. Many K1 `OnEnter` scripts do
  not ask who enters, and no K1 scene is known that needs the events. Each K1
  script would have to be read before kjk raises them there. Creatures that a
  script makes later in the visit raise no `OnEnter` in either game in kjk.
- Ours:       `sim::world::scripts` (`enter_module`)
- Evidence:   `kjk sim probes --only scene`, `first_heartbeat_clears_a_jump`.
  Discord report 1587073297277784206 (28 December 2026), where Saedhe was not
  at the crash site.

### Q-0791 — a creature that lies down does not turn in a conversation

- Reference:  K1 and TSL (executables). At the start of a line the speaker and
  the listener turn to each other if they are not on the lock-orientation list
  and can walk. The original asks nothing about what a creature is playing.
- Behaviour:  In TSL's prologue the Exile lies on the Ebon Hawk's medbay bed
  (`c_medbaypc`). The body's own conversation, `dummy_pc`, has one line, which
  starts the real conversation on an invisible object.
- Expected:   the body stays as it lies.
- Status:     divergence, proposed 2026-12-28, waiting on the owner's
  approval. It is not known whether the original turns the body for that one
  line. In kjk it swung round by 166 degrees (issue 1003), so kjk keeps any
  creature still while it plays an animation in which it lies down.
- Ours:       `sim::script::dialogue::lines` (`may_turn`),
  `sim::script::Character::lying`
- Evidence:   `kjk sim probes --only scene`, `still_bodies_no_turn`

### Q-0870 — Force Enlightenment beside the powers it casts

- Reference:  TSL (`k_sp1_generic` and the executable). Force Enlightenment
  casts the best Speed, Valor and protection power that the caster knows, and
  skips a kind that the caster does not know. Its effects have its own spell
  row. The script ends them when Force Enlightenment is cast again, but not
  when Speed, Valor or Force Armor is cast by itself afterwards.
- Behaviour:  In that order the original adds the Defense, saving throw and
  attribute bonuses of both casts. A round never has more than 2 extra attacks
  from effects, and movement never exceeds 1.5 times the normal speed, so a
  second Speed adds neither.
- Expected:   the bonuses would be the same in either order of casting.
- Status:     kept. The Defense, saving throw and attribute bonuses of both
  casts add up, as in the original, within the caps of the sheet. Effects add
  at most 2 extra attacks (`lasting.attacks_most`). In a fight outside Classic
  combat, the Speed of Force Enlightenment moves a character as Force Speed
  does (`force.speed.scale`) and does not add to it.
- Ours:       `sim::combat::effects::extra_attacks`,
  `sim_world::combat::effects::Effects::scripted_speed`
- Evidence:   `kjk sim probes --only "tsl force"`, the
  `enlightenment_and_speed` check. `kjk sim probes --only "kotor2 powers"`,
  the `force enlightenment` check, casts the powers through the game's own
  script in 8 orders.

### Q-NNNN — A droid's glow is never put back

- Reference:  K1, TSL (the executables' code and the droids' models)
- Behaviour:  a clip sets the self-illumination of a creature's mesh, and the
  mesh keeps that value until another clip sets it. Nothing puts the model's
  own value back. HK-47's eyes glow at 0.88 until his first voiced line.
  After a line they stay at 0.51, or at the value of the moment the player
  skipped it. His clip `die` sets them to black. His clip `getupdead` does
  not set them, so they stay black after he gets up, until his next voiced
  line. T3-M4's `getupdead` lights his eyes again.
- Expected:   the eyes would go back to the model's own glow.
- Status:     kept
- Ours:       `game::model_fx` (`Lit::key_glow`, `Lit::blend_glow`),
  `game_render::own_fx`
- Evidence:   read in the public decompilations of both games: a mesh takes
  its own value when it is made, and only a clip's keys change it after
  that. The clips named here were read from both games' `p_hk47` and from
  T3-M4's models. The original games were not run beside kjk for this.
