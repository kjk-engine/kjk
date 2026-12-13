# Skeleton: JA animation on KOTOR characters

Decision 2 (`ROADMAP.md`): the hybrid. KOTOR bodies, heads, hilts and proportions
stay; JA's movement and combat clips are retargeted onto them; KOTOR clips
serve idles, dialogue and cutscenes; the weapon is hidden out of combat.

## Pipeline (`asset_ja`)
- `g2::Player` plays `animation.cfg` sequences as Ghoul2 does (timing,
  frame lerp, blends from the captured pose, body on `model_root`, torso on
  `lower_lumbar`); `g2::bake` samples a cue list every 5 ms into a clip with
  one track per GLA bone. `chain` times moves by the game's hold.
- Blends follow JA multiplayer's cgame: 100 ms on every change, 200 into
  or out of a flip (`asset_ja::blend_ms`; deaths snap only with quirks,
  Q-0009). The fast and strong styles play transitions at 1.5× and 0.75×,
  held by the move timer's `2 − speed` (`saber_anim_speed`,
  `move_hold_ms`, Q-0008). Frames slerp along
  Ghoul2's arc; blends turn on the side that was the shorter when they
  began (so a pose swinging past half a turn does not flip), at the lerped
  matrix's pace, evened out as the gap nears half a turn (where Ghoul2's
  bone shrinks to nothing and ours would whip). A key turns its bone about
  the model's origin, so each mix lerps the joint's place and derives the
  translation from the mixed turn (`g2::joint`): the joint stays on its
  parent, as Ghoul2's lerped matrix keeps it. A translation lerped apart
  from a slerped turn pulled joints off by the chord: the dual set's left
  shoulder a metre from the chest, its upper arm 1.2 m long, for JA's
  hilts and blade overlay (the drawn body takes rotations only and never
  showed it), and the sim's blades, whose skeleton (`sim::skeleton::turn`)
  mixes the same way.
- Legs mid-blend go by position (`Player::limbs_blended`): knee and ankle
  move straight from the captured pose's places to the new animation's,
  measured from the hip in the pelvis's frame; thigh and shin turn by the
  knee's bend plane (`bend_frame`), each keeping its roll off that plane
  taken the short way from the old pose's to the new one's, and the foot
  turns the short way. Bone by bone, a thigh half a turn of twist from its old pose carried
  the bent knee round with it: the medium combo's blend into
  `BOTH_T2_BR_TR` looped the right foot 1.9 m (40 cm out, 30 cm up) at
  23 m/s in 100 ms and spun the shin 347° about its own line; now 0.25 m
  at 2.6 m/s and 20°, on JA's skeleton and every body (JA's own femur bone
  still rolls; K1's thigh takes its roll from JA's shin). Ghoul2's lerped matrices fold the shin through the middle there
  instead. View only: the sim's skeleton mixes its own way.
- `kjk play --trace` writes JA's shoulders, elbows and wrists
  (`rig::JA_ARMS`, `ja_*` columns) beside the drawn arm nodes, in the same
  world frame.
- `Player::quirks` (off) reproduces Q-0003 (stray backward frame),
  Q-0004 (inverted captured weights), Q-0010, Q-0017 and Q-0028; all jolt
  visibly. Timing and blends: `G2-SPEC.md`.
- `rig::retarget_with` turns a baked JA clip into a KOTOR clip: mapped nodes
  (`HUMANOID`) take their JA bone's model-space turn from an aligned rest;
  thighs aim at JA's knee and roll with the shin (`HINGED`, JA's femur twist
  is noise); the root takes scaled pelvis travel, then the supporting foot
  is held at KOTOR ankle height plus JA's lift from standing (JA's base
  pose stands 3.1 units up: `Options::ja_sole`) plus the jump's height,
  soft-minimum over both feet; JA clips put the floor 24 units under the
  origin (`ORIGIN_HEIGHT`).
- The spine follows JA's by height (`rig::spans`, `Curve::turn`). K1's
  `torso_g` starts about where JA's `lower_lumbar` does (0.30 of the way
  from the hips to the neck on Carth, JA's 0.27) and `torsoupr_g` where
  `upper_lumbar` does (0.50, JA's 0.51); taking the turns of the bones
  named alike (`upper_lumbar`, `thoracic`) bent each stretch a joint too
  high, on a longer lever, and hunched every body: the hips-to-head line
  of JA's crouch (`BOTH_CROUCH1IDLE`) 41° forward on Carth where JA's is
  29°, the medium ready stance 29° to JA's 20°. Each node now takes the
  JA bones' turns over the heights it spans, weighed by overlap, swung so
  it points where JA's spine curve does over them: 32° and 23° on Carth,
  27° and 18° on `pfbam` (36° and 23° before). Without the thighs, both
  spine nodes or `neck_g`, the old pairing stands. View only, as the rest.
- K1 has two humanoid skeletons, a man's (every male body, Carth's) and a
  woman's (every female body, Bastila's); three rules fit JA's motion to
  both:
  - A collar that starts off the spine keeps its own rest under JA's base
    pose (`off_spine`). The woman's starts 7.7 cm out and slopes 35° down;
    lined up level with JA's clavicle it lifted her shoulders 3 to 7 cm
    into her neck (now within 1 cm of JA's). The man's starts on the spine,
    as JA's does, and is lined up as before.
  - The pelvis turns about the hips: KOTOR's `pelvis_g` sits 13 (a
    woman's) to 19 cm (a man's) above its hip joints, JA's at them, so the
    root moves across to keep the hips' middle where JA's travel puts the
    pelvis. Feet slide beyond JA's own 16 to 55% less on a man, 31 to 72% on
    a woman (`kjk rig` timelines).
  - With JA's hands together (`TWO_HANDED`), the left wrist keeps JA's own
    spacing from the right (`Retargeter::spaced`) before any reach.
  - Under MDA, while the torso plays a stance set's stance, walk, guard or
    parry, or JA's parry for a held block (`Figure::guarding`), the hand
    on a lone hilt or on one of two hilts reaches all the way for the
    sim's blade and turns it the sim's way, as in JA's held stances. The
    left hand on a lone hilt goes where the reach carries the hilt
    (`Reach::carries`), so both hands stay on it. Whether the left hand
    holds the hilt at all is then read from JA's own pose
    (`Retargeter::ja_hold`): JA's left hand bolt within 5 cm of the hilt's
    line (`ON_HILT`), its hilt running the same way (`ALONG_HILT`). The
    tests on the KOTOR pose let go of it in Mace Windu's and Rey's stances,
    whose left fist sits beside or above the right one. K1's hilt has no
    room above the right fist, so the left hand takes it below. The reach stops short
    where its blade would come within 0.2 m of the head's middle
    (`HEAD_CLEAR`). A double-bladed hilt keeps the old reach, because
    turned the sim's way its second blade passes through the arm. The
    reach is at most 0.3 m, so a walk whose sim blade hangs lower than
    the KOTOR arm reaches keeps a gap of about 0.1 m.
  - A woman moves as K1's women do (`Woman`, the skeleton with off-spine
    collars). K1 has no female attacks, but its women's own clips against
    its men's (`g2r1`, `walk`, `pause1`) stand the feet 8 to 10 cm nearer
    together, the elbows 3 to 5 cm nearer the body, cock the hips about 8°
    standing and swing them 16° walking (a man's 5°); JA's moves on her
    skeleton kept a man's width but for 1 to 2 cm. So:
    - The hips cock `HIP_COCK` (5°) over the foot that bears the weight
      (the one nearer under the hips and lower), about their middle, and
      fade out off the ground (`Retargeter::cocked`). Standing it is the
      cock; walking it swings the hips as the weight changes feet (13°,
      16° running). This is less than K1's 8° and 16° (the owner's call:
      K1's amount over JA's moves looked too strong).
    - The cock follows the weight over time, per body (`Hips`,
      `HIP_FOLLOWS`): it settles on a new side in about a third of a
      second and slows as the roll nears `HIP_MOST` (12°). Taken from each
      pose alone it jumped sides within 30 ms on a run and on a landing
      (1 600°/s); now the hips never turn faster than JA's own moves turn
      them (about 150°/s).
    - Each leg bends its ankle back where it was, `NARROW` (3.5 cm, at
      most a quarter of its distance out) nearer the other: the feet stand
      5 to 7 cm nearer together.
    - Each elbow turns in toward the spine about the shoulder-wrist line
      (`Retargeter::tucked`, `ELBOW_IN`), so the hands and blades stay
      where JA puts them: 1.5 to 2.5 cm in, about K1's gap to a man's.
    - Feet slide and jolts are as before (`kjk rig a --body pfbam`).
- `rig::Grip`: the hilt hangs at KOTOR's `rhand` as K1 hangs weapons (blade
  +Z) and the hand turns so the blade points as JA's; fingers take KOTOR's
  `g2r1` pose (`Options::hold`). Where JA's tag bone carries the hilt off
  its hand (the victory toss, `BOTH_A6_SABERPROTECT`'s orbit, the taunts and
  show-offs; past `DEPART`, 12 to 35 cm, so the 5 to 15 cm JA's swings shift
  it stay in hand), the weapon node goes with it, scaled (`Posed::weapons`,
  keyed as the root is), and the hand goes back to JA's arm: the dual
  protect's hilts came 2 m from JA's, now 0.4. A staff (`Grip::staff`) is
  held by its middle; K1's is shorter than JA's (blade starts 0.37 m apart,
  JA's 0.58), so where JA's hands hold its staff 35 to 43 cm apart
  (`STAFF_HANDS`) the left hand takes K1's beside the right fist, short of
  the far blade (`staff_hold`, `STAFF_SPAN`). `rig::rebind` is probe (b),
  kept.
- `rig::Reach` (`kjk play`): the gripping hand turns onto the sim's blade
  and the upper arm and forearm carry the wrist up to `REACH` (0.3 m)
  toward it (`game::cast`'s share). One solver (`rig::bend`): the arm's own
  plane turned with the line from the shoulder, a nearly straight arm's
  elbow fading toward hanging down, so the elbow never picks between
  answers. The share is 1 only while the saber move cuts (an attack, a
  special, a parry), eased in and out over `REACH_EASE_S` (0.08 s); in a
  held stance `STANCE_REACH`, eased in over `STANCE_EASE_S` (0.3 s); 0
  otherwise (a start, a return, a transition, a flip, a run: nothing is
  cut; JA's arm is the truth): KOTOR's longer arm, pulled toward a blade
  JA's shorter arm placed, flipped its elbow there.
  A saber lock counts as a cut too, under both sets of saber rules, and
  the wrist then moves up to `LOCK_REACH` (0.6 m). JA's new locks (any
  lock with two sabers or a staff on a side) leave KOTOR's hilts up to
  half a metre from the sim's, the double-bladed hilt the most, so the
  blades that meet in the sim passed by each other as drawn.
- `blade_lengths` (ignition, 60 fps), `saber_trail_ms` (trail life per move,
  from JA's saber move table: style moves, defensive moves, special trails).

## Looking and strafing (`asset_ja::angles`)
- `angles::player_angles` is multiplayer's player-angles rule, a pure
  function of (`State`, `Moment`: view angles, velocity, `movementDir`,
  ground, what legs and torso play, the `Motion` bolt; ms): the legs' yaw
  (toward the line of travel, at most 60°, swung at 1.3°/ms), the torso's
  aim (for effects), and angle overrides for `lower_lumbar`,
  `upper_lumbar`, `thoracic`, `cervical` and `cranium`. The player
  controller feeds it real input.
- `g2::bake_steered` runs it every sample before the skeleton is built, as
  the cgame does: the model turns to the legs' yaw about its origin
  (bone 0), the overrides apply as Ghoul2's `BONE_ANGLES_POSTMULT` in each
  bone's base-pose frame (`Player::turn`), and `Player::bolt_angles` reads
  the `Motion` bolt as `G2API_GetBoltMatrix_NoRecNoRot` does. Retargeting
  then carries it all onto KOTOR bodies.
- JA multiplayer has no strafing or turning animations: strafes and
  diagonals run `BOTH_RUN2` with the legs turned, backward runs
  `BOTH_RUNBACK2` (JA's footsteps rule; the builder's `press`, `release`).
- Quirks: Q-0011 kept; Q-0012 to Q-0014 jolt and are reproduced only with
  `--quirks`.

## Force effects (`asset_ja::fx`, `game::force_fx`, `scene_fx`)
- `fmt_ja::efx` reads effect files (GenericParser2 text), `fmt_ja::md3`
  MD3 meshes. `fx::effect` turns an effect into primitive templates (the
  `Particle` and `Electricity` kinds; everything else is listed as
  unsupported in the notes), `fx::play` spawns them as the FX scheduler
  does (counts, ranges, origins on the axis, `org2fromTrace`), and
  `Spawned::shown` evaluates one in a client frame (size, colour and alpha
  transitions, motion, rotation); `fx::sprite` and `fx::bolt` lay out the
  renderer's sprite and electricity (seeded path, bends, taper, growth).
- `force_fx::effects` is the cgame's side, every 60 fps client frame from
  the left hand (KOTOR's `lhand`): lightning (`lightning.efx` at levels 1-2,
  `lightningwide.efx` at 3, along the torso's aim from `angles`), grip's
  red puffs, push and pull's distortion
  (`testboom.md3` showing a copy of the screen), and
  the right hand's glow while a thrown saber flies.
- `scene_fx` draws them each frame around the camera, one mesh per shader
  blended as its first stage says (`Surface::AddOne`, `Surface::BlendVertex`),
  the distortion through Bevy's view transmission texture
  (`RefractionMaterial`). Timelines record their powers (`Power`).
- Quirks: Q-0015 (multiplayer's lightning never branches), fixed: bolts
  fork as single player's do.

## Idles (`sim::combat::idle`, `game::acting`)
- JA's: after 5 s at rest (multiplayer's idle check: standing,
  pressing nothing, view within 10°, unhurt, timers out), anyone in
  `BOTH_STAND1` or `BOTH_STAND2` plays its idle (`STAND2` picks one of two),
  held; the next comes 0 to 2 s after. Fists never idle; anything that
  ends the rest breaks one off. In the sim, so blades in an idle cut.
- KOTOR's: a script's `ActionPlayAnimation` puts `Acting` on the
  character, for as long as the sim's queue times it (`EVENTS.md`, action
  queues); a creature's humanoid body draws its own clip (reone's names,
  which `animations.2da` also lists; K1's bodies lack `pausesh` and
  `pausebrd`; the constants reone leaves out are named after the table's
  rows: SCRIPTS.md, "Animations") over the JA pose, blended over the clip's transition, its
  facing moved to the body's root. Moving, fighting, dying, a
  `ClearAllActions` or a new animation ends it, fading; meanwhile the JA
  idle waits. Seats' bodies draw none. A character a script makes and
  animates in the same step (TSL's medbay body, made lying dead) has the
  animation from its first snapshot.
- Every posed body starts each frame from its model's rest pose
  (`cast::at_rest`), then takes the JA pose and the clips over it, but for
  the nodes its standing clip (`pause1`) does not key (`cast::held_nodes`).
  KOTOR writes only the nodes the playing clip keys (reone, xoreos): a
  node the standing clip keys is set again whenever the body stands, any
  other keeps what the last clip keying it left. So a node the JA pose
  does not turn (`rootdummy`, which KOTOR's lying clips lay down) stands
  at rest once no clip keys it; before, it kept what the last clip left:
  Taris's duel ring loser (`k_ptar_dueler_ud`: `ANIMATION_LOOPING_DEAD`,
  then `ANIMATION_LOOPING_PAUSE` for 0.1 s and a jump to the lobby) stood
  46° aslant. And a robe's hood thrown back stays back: TSL's Handmaiden
  at Atris's academy (`handmaiden.dlg`'s welcome, `Hood_Off`: `offhood`
  keys `P_HandmaidenBB`'s hood, `pause1` does not) put it up again the
  moment the clip ended while every node was posed from rest. Probe `up
  again` (`kjk sim probes --only "up again"`: K1's body and clips, TSL's
  robe).
- In every conversation the line's pair turn their heads toward each
  other (`DIALOGUE.md`, "Lines"). While a conversation holds the world
  (scene mode), and only then:
  - a scripted clip is broken off only by dying, the rest being the
    queue's to end;
  - a droid or a beast (`cast::Clips`) draws its scripted clips over its
    own, a creature model's `c…` name first (HK-47's `ctaunt`;
    `creature::creature_model`; a retargeted humanoid of a creature model
    type, a gammorean, plays its `c…` clips too: its `cdie`), and its walk and run advance by the
    distance covered, a cycle a stride (`appearance.2da`'s `walkdist`,
    `rundist`), as the gait's do;
  - a humanoid wholly on KOTOR's clips (the JA pose's share left under
    them at most 0.001, nothing gripped or aimed) is drawn as the clips
    alone: its JA pose is not made, which makes it cost what a droid
    costs.
- Out of a conversation too, a living humanoid wholly on KOTOR's clips is
  drawn as the clips alone. Two bodies keep their JA pose: the camera's
  own player, whose trace and animation audit read it, and a body a blast
  is throwing, whose ragdoll starts from it. Posing one humanoid standing
  or walking on its gait (below) then takes about 40% of the time it did,
  measured as 13 µs before and 5 µs after on a Mac.

## Gait (`game::gait`)
- Out of a fight a player's body, and a humanoid creature's, moves as
  KOTOR's characters do (the
  owner's call, 2026-10-05: JA's male stance and walk looked wrong on
  K1's female bodies): alive, its weapons away,
  its legs in JA's plain standing, its idle, walking or running
  (forwards or sideways), its own clip of the same (`pause1`, `walk`, `run`, through its supermodel chain,
  so a woman's are the female ones; a creature's read with its look,
  `CreatureClips`) is laid over the JA pose, underneath any scripted clip
  or conversation talk (`acting::Shows`). Anything
  else (a fight, a jump, a roll, a Force move) is JA's.
- Facing (the owner's call): moving, the body turns to the way it goes,
  720° a second, as KOTOR's characters do (KOTOR has no strafing): a
  strafe runs sideways facing its way, not crabbing at JA's 60° leg turn.
  Going backwards is JA's own backpedal (`BOTH_WALKBACK1`,
  `BOTH_RUNBACK1`): KOTOR has none, and its walk or run played in
  reverse looks wrong. Standing or talking, it turns smoothly toward JA's
  `legs_yaw` (`catching_up` holds root-yaw ownership after gait weights
  reach zero until caught up, avoiding single-frame root snaps).
- Each clip's weight eases in or out over 0.25 s, laid over the JA pose as
  one weighted mean, so standing to walking cross-fades the clips and the
  gait fades back into JA's pose; swapped scripted/talk clips
  (`acting::Shows::shown_since`) also cross-fade from when they begin
  showing rather than popping to weight 1. Standing plays at its own pace; walking
  and running by distance, a cycle per stride (`appearance.2da`'s
  `walkdist`, `rundist`), so the feet keep to the floor.
- The view only: the sim's skeleton (JA's) still decides what a blade
  cuts. `dump`'s `characters.roster[].clip.gait` gives each clip's weight.

## Feet on the floor (`game::foot_plant`)
- A humanoid's feet (a retargeted body's, and a biped creature's that
  does not lean with the floor) stand on the floor under each ankle, not
  only under the body's middle (`ground_lean::on_slope`): on a slope or a
  step the body is lowered by the lowest foot's offset (25 cm at most, 15
  cm with a weapon out, half that crouched), each leg bent to its foot by
  two bones (`asset_ja::rig::two_bone`, the knee forward when the leg is
  straight) and each foot turned toward its floor's up (30° at most, less
  as the clip lifts it). Everything eases with a time constant of 0.12 s.
- The floor is the rooms' drawn floor (`game::drawn_floor`) where it lies
  within 25 cm of the collision's, else the collision's: the walkmesh is
  coarser than the drawn ground (the Dune Sea), and the collision leaves
  out drawn floor within a step of it. A foot over a drop of more than 35
  cm keeps the ground's height, so a body on a ledge's edge stays on it.
- The drop is read before the body is posed, so a hand's reach for the
  sim's blade and a gun's aim, found from where the body stands, make up
  for it. Planting lets go (eased) in the air, rolling, knocked down,
  dead, in a grapple, under any clip but a standing one (sitting, held by
  the Force, a cutscene's own clip) and 20 to 25 m from the camera.
- The view only. `KJK_FOOT_PLANT=off` leaves it out, `collision` plants
  on the collision alone. `dump`'s `characters.roster[].feet` gives the
  drop, each foot's offset and tilt. Probes: `kjk sim probes --only "foot
  plant"`.

## The head's look (`game::head_look`)
- One owner of a head's and neck's turns (`Head::turn`): the level hold
  over a leaning spine, the look, a rifle's cheek weld and a raised gun's
  sight, so none of them fights another or adds up from frame to frame.
- In a conversation (not an animated cut nor a staged one, nor a body on
  the head-follow lock list) a line's speaker and listener look at each
  other's heads in 3D: about the up within the looker's `head_arc_h` (the
  rest of the turn is the sim's, `sim::script::dialogue::lines::turn`),
  and up or down within its `head_arc_v` (25° where its row gives none,
  and for a player). The head turns at 180° a second at most, easing in as
  it arrives (0.06 s), so a speaker's change does not snap it round.
- Out of a conversation and of a fight, a party member glances at a
  player passing within 4 m (and a friendly or neutral NPC within 1.5 m)
  in its front 150°, in sight (a trace between their heads, again every
  0.25 s) and not hidden or in stealth: 120° a second, within 55° and
  25° of its arcs, for 3 s, then none for 12 s.
- A hung head's neck (`neck_g`) takes 35% of a look's turn, the head's
  turning node (`hturn_g`) the rest; the neck turns above the lower neck
  that alone moves the ring joined to the body's collar, so the seam stays
  shut (`recoil`'s measure: 0 mm off on Carth and on a player woman). A
  head of the body's own model turns at its own node.
- A raised gun takes the look away as far as it is raised. The player in
  free play and a body looked through are not turned.
- The games' human heads have no eyeballs of their own (`eyela`, `eyera`
  carry no vertex, the lower lids a few of the face's): the eyes turn with
  the head.
- The view only. `dump`'s `characters.roster[].head_yaw` and `head_pitch`
  give the turn. Probes: `kjk sim probes --only "head look"`.

## Locomotion weight and inertia (`game::loco_weight`)
- View-side spring dynamics layered on humanoid movement: forward acceleration
  pitch and steady sprint drive, braking pitch-back with a weighted pelvis
  micro-settle, centripetal turn banking (roll into turns and strafes), damped
  upper-body yaw lag on sharp turns, terrain slope posture lean (forward climb
  uphill, backward brace downhill, subtle cross-slope uphill balance), and
  spring-damped landing compression fed through `foot_plant` so both knees bend
  while the feet stay planted on the floor.
- Start/stop stride warping (`FootAdjust::stride_scale`) shortens fore-aft leg
  swing amplitude smoothly whenever ground speed is below a walk/run clip's
  natural pace; standing turns drive alternating procedural turn-in-place pivot
  steps (`FootAdjust::steps`) that keep planted boots anchored up to 16° before
  lifting and stepping each foot cleanly in turn, all solved inside
  `foot_plant::Feet::plant`'s single two-bone IK pass.
- The spine lean splits across `torso_g` and `torsoupr_g` after `head_look`
  (and before rifle `reaim`/`regrip`), then counter-rotates the head node
  (`hturn_g`/`head_g`, above the collar seam) to keep eyes level and tracking
  into turns, restored before `head_look::Head::undo` on the next frame.
- Smoothly eases out during cutscenes, conversations, first person, rolls,
  flips, knockdowns, ragdolls and active saber cuts/locks; tightens upper-body
  lean while aiming down sights.
- The view only. `KJK_LOCO_WEIGHT=off` or `KJK_AUDIT_OFF=loco_weight` leaves
  it out. `dump`'s `characters.roster[].loco_weight` gives pitch, roll, twist,
  squash drop, slope pitch, stride scale, turn-step lifts/yaws and gate share.
  Probes: `kjk sim probes --only "loco weight"`.

## Clean-room glTF directional locomotion (`game::gltf_anim`, `game::dir_loco`)
- Zero-dependency glTF 2.0 (`.glb` and `.gltf`) importer and universal humanoid
  retargeter mapping Mixamo, UE5, Blender Rigify, Unity/VRM and KOTOR bone
  names onto KOTOR's male and female skeletons (handling Y-up→Z-up conversion,
  multi-bone spine collapse, limb rest-axis alignment and female off-spine
  collar preservation) into standard `AnimationIr` clips.
- Opt-in via `KJK_LOCO_PACK=<path.glb|dir|clean_room>`: replaces KOTOR's
  turn-to-travel gait with a view-facing, phase-locked 8-way (or 4-way
  fallback) directional blendspace (`idle`, `walk_*`, `run_*`, plus optional
  `start_f`/`stop_f` transitions), composing cleanly underneath `foot_plant`,
  `head_look`, and `loco_weight`.
- The view only. `dump`'s `characters.roster[].clip.dir_loco` reports active
  weights, phase, relative direction and directional slots. Probes:
  `kjk sim probes --only "dir loco"`.

## Stance sets (`game::stance_sets`, `sim::skeleton::stance`)
- Movie Duels keeps each character look as a skeleton of its own beside
  `_humanoid` (`models/players/_humanoid_kotor/`, `_humanoid_maul/`, and so
  on). Each has its own `_humanoid.gla` and `animation.cfg`, with JA's
  sequence names played its way (`docs/SABER-RULES.md` section 11).
- With Movie Duels installed, a run reads every skeleton it offers (all
  `models/players/_humanoid_*/_humanoid.gla` of the stack, but the droids'
  and creatures' `_bdroid`, `_sbd`, `_deka` and `_jabba`). Each gives one
  stance set: the stances, walks, standing guards, guards while moving,
  parries and perfect parries the sim plays in place of JA's. One more set
  comes for each row of `data/duel_stances.toml` with sequences of its
  own. The frames of every set are lent after the skeleton's own frames,
  set after set and place after place, to the sim's skeleton and to the
  view's at the same numbers. `KJK_STANCE_SETS=off` loads none.
- The sets play only under MDA. Under JA's rules every fighter stands in
  no set, and the sim is the same as without Movie Duels. Under MDA a
  fighter with a lit blade stands, walks and holds a block in its set's
  sequences. After a perfect block its torso plays the set's perfect
  parry over the ready move (`docs/SABER-RULES.md` 3.1). A swing, a jump
  and every other move stays JA's. The view
  draws the sim's playback as it is. So the blade the player sees is the
  blade that meets bolts and other blades.
- Each fighter starts in the set its row of the table gives it. Rows go by
  template or tag (`p_bastilla*`), the player's own character, and a
  default. The rows follow Movie Duels' own models: KOTOR's Jedi and Sith
  as `_humanoid_kotor`, Sion and Nihilus as `_humanoid_md`, Vandar as
  `_humanoid_yoda`.
- Picks: the character page's Stance shows the set the member stands in,
  or the one it waits for. Under MDA in a level with sets, a press steps
  the member's pick through its row's set and every skeleton offered. The
  pick is kept in the player's settings as `saber.stance.<who>` = the
  folder. `who` is `seat0` for a seat's own character, else the
  creature's tag. The game sends a pick to the host as
  `Action::PickStance` (`stance_sets::wishes`), once for each set, and
  again only after the character's set changed. A seat picks for its own
  character. The host's player also picks for the companions. A picked
  set waits until the character holds a lit blade.
- A held block (`Duel::block_held`) plays its set's standing guard
  (`BOTH_STAND_BLOCKING_ON`, `_DUAL`, `_STAFF`). While moving, it plays the
  guard toward the move (`BOTH_STAND_BLOCKING_ON_FORWARD`, `_BACK`,
  `_LEFT`, `_RIGHT`) over the torso, and the legs keep walking or running.
  With attack held it plays the parry toward where its holder aims
  (`BOTH_P1_S1_T_` and its quadrants; `P6_S6` for two blades, `P7_S7` for
  a staff). A staff held standing still with attack held plays the
  standing staff guard, because JA's top parry for the staff holds the
  staff through a KOTOR body's face. A fighter without a set plays JA's
  own parry.
- A guard for two blades or the staff that plays the one-blade guard's
  frames counts as missing. Galen Marek's standing staff guard is such a
  copy. When a weapon's standing guard is a copy, all its guards are
  dropped, standing and moving, and the default row's set lends its own.
- Under a held block over a walk, the view turns the spine back by how far
  the walk turns the hips from where the guard's own frame has them, as
  JA's client turns it by the `Motion` bone when legs and torso play
  different sequences. The chest then stands to the hips as the guard has
  it standing, instead of turning side-on with JA's staff and two-blade
  walks.
- A reverse grip: Galen Marek's stances, walks and guards turn JA's tag
  bone half a turn in JA's hand, about a line across the blade, and leave
  the hand on the arm as it was. Under the duel rules the hilt then turns
  in the KOTOR fist (`rig::Grip::fist`). The hand stays where JA's arm
  carries it and the weapon node takes the turn, from 60 degrees between
  the blade and where the hand would carry it, wholly by 120 (`REVERSED`).
  The rule applies by the share of a set's pose in the torso's pose
  (`Figure::duel_share`), so it comes and goes with the blend.
- `Level::digest` and `AnimTable::digest` never cover the sets. A
  session's credentials, a save and a recording name the sets by name and
  digest (`StanceSets::digest`, `played_ids`). `kjk sim probes --only
  "stance sets"` checks the sim's rules, and the group "stance sets table"
  the loader and the picks. `kjk gui probes` checks the character page's
  Stance (`character_stance`).

## Tools (`kjk rig a|b|c`)
- `--moves` a timeline (`showcase`, `acrobatics`, `specials`, `defense`,
  `force`, `staff`, `dual`, `reactions`, `melee`, `styles`, `gestures`,
  `look`; `game::rig_timeline`)
  or comma-separated sequences (`NAME:blend_ms`; `--saber none` holds
  nothing, as unarmed); `--body/--head` (default
  Carth), `--hilt kotor|ja`, `--color red,green` (the K1 hilt model per
  hand: K1 makes one per colour; the blades take JA's shaders and trail
  colour for it), `--trace out.csv`. A timeline's style picks
  the sabers (single, staff, two, none) and the fingers from the ready
  stance of KOTOR's matching weapon group (`g2r1`, `g3r1`, `g4r1`,
  unarmed `g8r1`). Every timeline is steered (`g2::bake_steered`), the
  view held ahead unless it says otherwise (`look` scripts it as a mouse
  would move it); `--quirks` reproduces the jolting quirks (playback's,
  deaths' Q-0009, the throw's Q-0007, the look's).
- Ground motion is the sim's own movement: `game::rig_ground` runs
  `sim::motion` on a flat `collision::BoxWorld` floor in 8 ms steps, fed
  commands (the forward key toward a wished velocity at its speed, the
  movement keys as the view points them for `press`, up for a jump), rolls
  set on the legs for move_body to drive, and the velocity sets move_body does not
  make yet: the saber specials' launches, the hops JA's saber-move command
  gives the dual and staff attacks while standing (`Builder::driven`), and
  held force jumps. So speeds, air time and landings are JA's steps (a
  225 jump: 33.7 units up, 600 ms in the air, `kjk move measure`); the
  scene has a checked floor at z 0. The staff's butterflies and back flip
  leap during their wind-up, as in JA (Q-0006).
- Cues follow JA's final animation set: a part already playing an animation keeps
  playing it unless the set restarts it (a combo repeating a move).
- `force` ends with a saber throw: `game::saber_flight` flies the hilt
  as JA's saber code does (out along the view, back to the hand) on the
  retargeted hand; a second copy of the hilt follows the path (`Shown::path`)
  while the hand's is hidden, and the load runs twice so the torso's return
  to ready (`BOTH_SABERPULL` held till then) falls on the flown catch.
- Facts: `creature_notes` (natural speeds, foot slide, top jolts, the
  sharpest steps of the look's angles per sample, ground track; jolt peaks
  off cues and landings are bugs, and an angle step past the legs' swing
  of 6.5° a sample is a snap), `blade_ends` (to aim close-ups). `kjk view ja <glm> --clip A,B --saber single_1` is JA itself.

## Checking a change
Compare b (JA exact) or JA with c at the same times; film c with a camera
following the ground track and look at every frame; hilt close-ups; re-read
the measures; try Bastila and `pmbam`/`pmha01`, `pfbam`/`pfha01`: every
change on a man's body and a woman's, the two skeletons K1 has. `--trace`
carries the hips and spine (`pelvis_g`, `torso_g`, the thighs) for foot
slide and hands in the body.
