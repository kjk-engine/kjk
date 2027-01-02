# Movement and the third-person camera (`sim::motion`, `kjk play`)

Players move as JA multiplayer's `Pmove` moves them, in the sim (8 ms
steps), on any `collision::CollisionWorld` (specified: `MOVEMENT-SPEC.md`,
`GROUND-SPEC.md`); the view draws a KOTOR body in JA's animations and camera.
## In the sim (`sim::motion`, `sim::math`)
- A pure function of (`MotionState`, `Command`, msec, time, level):
  friction, acceleration, air control, gravity, the slide and step-slide
  moves (18-unit steps, `g_stepSlideFix` on), slopes to `WALKABLE_NORMAL_Z`
  0.7 (45.6°), crouching (box top 40 → 16; standing needs room), jumps
  (225 units/s), landings and their timers, rolls (crouch at 200+ units/s,
  or land crouched), slope stances, and the legs' and torso's animations
  (as JA's footstep and animation-set rules do), with a lit saber's stances and gaits.
  With the character's fight (`motion::Arms`) it also runs JA's weapon
  step: weapon changes, knockdowns and the saber's moves, which change the
  command and the speed before the move (docs/COMBAT.md). Force jumps
  (`motion::force_jump`): a character with a jump level that keeps
  jump held while rising is lifted toward its level's height (96 / 192 /
  384 units). Not yet: water.
- Bodies (`world::move_actors`): a body's own moves use JA's box; what
  others meet of a creature is narrowed to its `perspace`. A box standing
  inside another body (not the level) is not held by it (`world::clear_of`):
  its moves pass through that body while they take it no deeper across the
  face of the other's box it overlaps least (`Inside::hold_off`, the side a
  trace stopped by the box would slide along), so nothing nudges or moves
  it, and it walks out of the other or along it, never into it. A
  seat's player meets a body it only touches so too (`world::met_as`): it
  slides along it, as K1's player slides along a creature (Q-0267), rather
  than being held by its box's corner against a slanting wall. A
  creature walking a route that runs into a body meets it as KOTOR's walker
  does (`walk::Walker::meet`), on move_body or on KOTOR's
  walker alike: an idle creature not hostile to it (nothing queued, no walk,
  no animation playing now, out of fights and conversations; never a player or the
  party's) is pushed aside onto a free spot beside its way
  (`walk::pushed_aside`: the two personal spaces and 0.1 m out) and the
  walk goes on; any other is a bump, gone round at once (`Walker::bump`:
  given up on the 6th, on the same body from the same spot, or with no side
  free). The player pushes no one and is pushed by no one (Q-0267).
  Only KOTOR 2 pushes. KOTOR 1's executable has no step that moves a
  creature out of a walker's way, so in a KOTOR 1 module every body a walk
  meets is a bump (`movement::pushes_aside`). The Ebon Hawk's wandering
  gizkas pushed the crew off their places before (issue 393).
- Every living character is solid to every other: the player, the
  companions and everyone else, as KOTOR's party is (issue 280). Before,
  the party's members passed through each other with friendly fire off.
  From v0.12.0 the companions keep a walking leader's pace, so they walked
  through the player all the time. One exception remains, so that no scene
  waits for ever. With friendly fire off, a party member that a
  conversation holds (scene mode) still passes through the party's other
  members. KOTOR's walker would give its walk up on a body it cannot go
  round. A party member that a script has ordered to move passes through
  the other companions, but not through a player. The players here are the
  bodies the seats' players move: each seat's own character, a guest's
  companion, and the companion leading the party.
- A companion never pushes a player aside, as KOTOR's walker never pushes
  one (Q-0267). A companion nobody plays whose step runs into a player's
  body, other than a step away from it, stands where it was for that step
  instead of sliding along the player. A companion's walk that has stalled
  goes round the players in its way as well as the other characters.
  Before, a companion that a script had ordered to move walked straight
  through a player, and one sliding along a player that was running turned
  the player off its way again and again (the Discord report of
  11 November, "like bumper cars"). A companion that keeps running into a
  player still walks through it by the rule below.
- Getting unstuck (`world::jams`, the rulebook's `walking.jam`): a
  character that keeps running into another character for
  `walking.jam.stuck_ms` walks through that one until the two have parted
  (`walking.jam.parted_m` between their boxes), and then they are solid to
  each other again. It is running into it while its command moves it,
  move_body touches the other and it moves slower than
  `walking.jam.crawl_mps`, or while KOTOR's walker bumps into the other;
  a free step or someone else starts the count again. Two characters
  hostile to each other, or two of the party in a duel (friendly fire on),
  never walk through each other. The count and the pairs live in each
  body's `MotionState::jam` (up to two at a time, the older made solid
  for a third), so the snapshot carries them and a client predicts them
  in sim steps, never in wall time.
- While a conversation holds the world (scene mode,
  `DIALOGUE.md`), a body walking a route, and at any time a script's move
  of a body no seat drives out of a fight, moves on KOTOR's
  walker instead (`walk::kotor_step`): toward its walker's corner (on
  reaching one short of the goal, the step plans the next itself from the
  level and the doors, so a client predicting it goes on round the route as
  the authority does) at its `creaturespeed.2da` walk or run (a seat's
  body's the table's `PLAYER` row, a guest's companion or the companion
  leading too; a creature's its `module::Body` rates, the `DEFAULT` row
  where they read as nothing; `walk::rates`), times its speed multiplier
  (`run_speed` over move_body's, clamped to 0.125–1.5; a walk under 0.1 m/s is
  none, a run at least 1 m/s). Its soles are held an eighth of a unit over
  the navigation mesh's height (no collision traced), its yaw snaps to the
  step, its velocity is the step over the time and its legs play
  `BOTH_WALK1` or `BOTH_RUN1`, `BOTH_STAND1` once it arrives. It meets
bodies by its own rule only: the box rule that holds a move_body move off a
body it stands inside (`world::clear_of`) is not laid over its step (a
walker going round a body it overlapped stopped and started step by step). `motion::carry`
  runs the rest of move_body's step for it: the command's angles and saber
  moves, the timers, the weapon. Where the mesh has no floor ahead (too
  steep for move_body), that step is move_body's. A body it carried
  (`motion_flags::CARRIED`) that no longer walks starts its next step still:
  KOTOR's bodies carry no momentum. A walk the conversation outlasts carries
  on through move_body from where it is, at its velocity. Out of a
  conversation, a script's move of a body no seat drives, out of a fight,
  steps on KOTOR's walker the same way from the moment it stalls on move_body
  to its next corner (`docs/NAV.md`, "Walking"); a door on that stretch is
  met as its state stands (no held party then).
- A body its walk carries on (a route its mind walks, moving more than
  0.1 m/s) plays its walk or run: a script's or a line's animation still
  playing on it ends (`world::move_actors`), as KOTOR's movement replaces
  the animation and reone's creature plays no other while it moves; a
  death's clip and a scene's blow play on (Trask's forceful talk carried
  to the door in the Endar Spire's last stand).
- Out of a fight a body moves through move_body at KOTOR's pace (`walk::paced`,
  in `world::move_actors`): its step's base speed set so move_body's speed for
  its keys is its `creaturespeed.2da` walk or run (faster than JA's run
  where KOTOR's is: the krayt's 10 m/s), its own base speed kept
  (`walk::rates`, `kotor_speed`: a seat's body's the `PLAYER` row, K1 3.20 /
  5.40 m/s, TSL 1.70 / 5.40; a creature's its own row, 1.70 / 5.40 for
  most). A disguised body, a seat's too, takes its disguise's row instead:
  the `creaturespeed.2da` row its `appearance.2da` row's `moverate` names
  (`Library::appearance_rates`, `world::disguise_rates`), as both
  executables' disguise resets a creature's movement rate from its new
  appearance, the player's character's as well. Manaan's
  envirosuit and K1's space suit are `VSLOW` (0.75 / 1.50 m/s); Taris's
  Sith armour is `NORM` (1.70 / 5.40), so a script's walk of a player in
  it goes at 1.70, not 3.20. The restricted party (the suit sections,
  `world::restrict_seats`) keeps KOTOR's pace when attacked too. A seat's
  body its player walks, and any body in stealth mode,
  walks at its appearance's (or its disguise's) `driveanimwalk` instead (K1's men 1.813, women
  1.6; `Library::drive_walk`), as K1's executable caps the walk of the
  creature its player drives and of one sneaking; a script's walk of it
  (a cutscene's `ActionMoveToLocation`, `ActionForceMoveToLocation`) keeps
  the row's walk, as K1's executable walks every creature a script moves
  [verify TSL's]. A companion following its leader keeps pace with it
  (`minds::leader_pace`, K1's executable): with the leader walking (moving
  under 0.6 of the `PLAYER` row's run) or standing, one within
  `minds.tasks.follow_pace` (4 m) of its place beside it walks there at the
  leader's walk; farther off, or with the leader running, it runs. It holds
  for a script's move of a body no seat drives while it
  engages no foe (walkways, `ActionRandomWalk`, `ActionMoveTo*`, a follow
  run; known to a client by `Mind::moving`, which the authority sets), and
  for a seat's body and a companion following one while neither it is in a
  fight (its weapons out: `Fighter::weapon_away`) nor the party is
  (`InCombat`); in a fight they keep JA's speeds. Leaving one, the pace
  eases from JA's to KOTOR's over `walk::PACE_EASE_MS` (500 ms). A paced
  body (`motion_flags::PACED`) walks or runs as its move says (the walking
  button), however long its keys, and gathers speed as at JA's stop speed
  (100 units/s) at least, so a walk slower than that gets going: JA's ground
  friction holds back any wish under about 60 units/s, and the whole-unit
  velocity snap stalls a slow diagonal one. `kjk move pace k1|tsl` measures
  every module's creatures against KOTOR's speeds; `kjk sim probes pace` the
  player's.
- A creature (not a player) in the air with no floor at all within 100 m
  below it does not move (`world::FLOOR_SEARCH_M`): KOTOR has no falling,
  and a creature placed over a room the game gives no walkable face (the
  cutscene modules' soldiers) stands where it was placed instead of
  falling forever.
- A creature (not a player) standing still out of a fight whose box is
  buried in the level, where KOTOR's walker (a point a body high) has room
  over a floor within a step, stands there as the walker holds it
  (`world::movement::tucked`), not unburied by move_body: TSL's Jedi
  Council, put at their chairs to sit, had been lifted a step and out
  onto the seats (#277). `kjk sim probes tucked`.
- A body that is stuck in the level walks out on the walkmesh alone
  (`world::ground_nav::step_stuck_actor`). A body is stuck when its box is
  all in solid and move_body finds no free spot for it (`motion::stuck`).
  KOTOR's walker must also have room and a floor there (`tucked`). The keys
  move it at KOTOR's walk and run speeds. Shut doors and placeables still
  stop it. As soon as its box is free, move_body moves it again. In KOTOR a
  party can walk away from every place it arrives at, because its walker
  meets only the walkmesh. This rule makes sure of the same here, whatever
  is drawn round the place. It also frees a character in a save that was
  made while they were stuck. `kjk sim probes --only arrivals`.
- Units: JA's inches and seconds, JA's numbers. `Move::trace` converts at
  the collision boundary (× `collision::UNIT`, the fraction back, the stop
  recomputed in units); snapshots show metres. Velocity snaps to whole
  units each step, halves to even (OpenJK's Windows build rounds them away
  from zero; the original and OpenJK elsewhere to even).
- `Command::angles` are absolute view angles (JA shorts); `view_offset`
  hold the sim's corrections only (the ±16000 pitch clamp).
- Animation lengths come from JA's `animation.cfg` (`AnimTable`, loaded by
  the host: `stage::anim_table`; a stand-in for the placeholder world).
  Slope stances trace under the talus bones of the animation's first
  frame (JA reads the foot tags off the live skeleton).
- Trig: `sin_cos_deg` from `+ - * /` (quarter turns, Taylor to x⁹), within
  1.1e-7 of `f64` over all 65 536 command angles (`kjk move trig`); it is
  `collision::trig`, which the level's build uses too.

## In the view (`play_view`: presented snapshots only)
- Every tick's legs and torso change starts in `asset_ja::g2::Player` at
  its tick's time with the cgame's blend; `asset_ja::angles` turns legs and
  spine; `asset_ja::rig::Retargeter` poses the KOTOR body each frame.
- Camera as JA's third-person view offset: range 80, aim 16 over the eye,
  target damp 0.5, camera damp 0.3 per 50 ms, a 4-unit box traced.
- The camera options (`camera_tune`, Options → Gameplay → Camera) move
  those: range 45 to 185 (no farther: `Command::aim` carries a camera's
  line at most 63 units off JA's, 20° of lagging pitch at 185), aim point
  −24 to 56 over the eye, a shoulder 40 units either side, field of view
  60° to 110° in either camera (JA's `cg_fov`, across 4:3), follow Loose
  (JA's damping) / Tight / Locked, and the own body fading when the camera is pressed within 28 units of the eye (by a wall;
  not in headless runs that keep JA's camera).
  Each slider's default is JA's number; presets set the four sliders:
  Jedi Academy, Over the Shoulder, KOTOR (`camerastyle.2da`'s 3.2 m and
  55°), Close. They stand in a window, or headless with `KJK_SETTINGS`;
  other headless runs keep JA's camera.
- The defaults are the camera overhaul's (#942): Camera Glide on Steady,
  Camera Sway off, Camera Follow on Tight, and Interaction Stepping on
  (UI.md). Always Face Forward is the exception and stays on, as in
  v0.25.0. v0.25.0's camera remains available as options: Camera Glide
  Quick, Camera Sway on, and Camera Follow Loose. Quick has v0.25.0's
  speeds, but it keeps the weapon's camera during a weapon swap, a grenade,
  an item in use, a lock and a mine. A settings file saved
  under older defaults migrates once on load: each value matching the
  defaults of the version that saved it is dropped so today's defaults
  stand, and the file is saved with `camera.revision = 2`
  (`camera_tune::retire_old_defaults`).
- Camera Sway (`camera.sway`, off by default) turns the camera with the
  view at once. After a wall has pulled the camera in, it then eases back
  out instead of jumping back (`kept_out`). With Camera Sway on, it keeps
  v0.25.0's turn: the camera's place chases the view's, so the camera
  trails a turn and swings round after it, as far as Camera Follow lets
  it. While locked on, the camera always eases back out.
- There are three cameras: the default camera, the melee camera and the
  guns' camera. The default camera is used while the watched character's
  weapons are put away. The melee camera is used while a lightsaber, a
  vibroblade, a stun baton or the fists are readied for a fight
  (`weapons::armed`, not only carried). The guns' camera is used while a
  blaster is readied. Each camera has its own page with four sliders and
  the same presets (`camera.*`, `camera.melee.*`, `camera.gun.*`).
- The melee and guns' cameras each have a "Use Default Camera Settings"
  button (`camera.melee.same`, `camera.gun.same`). While it is on, that
  camera uses the default camera's framing, and its sliders and preset are
  grayed. The melee camera uses the default camera's settings by default.
  The guns' camera has its own settings by default, over the shoulder.
- Each camera's page has an "Always Face Forward" button
  (`camera.face_forward`, `camera.melee.face_forward`,
  `camera.gun.face_forward`, each on by default). "Use Default Camera
  Settings" leaves the weapon cameras' own. While it is on for the camera
  in use, the character always turns with the camera, as in JA and
  v0.25.0. While it is off and the watched character stands still, the
  mouse (a pad's
  right stick, a run's `ui look`) turns the camera around the character,
  not the character, so the player can look at it from any side. The
  camera stays where it is turned. As the character moves, it turns to face
  the way the movement keys or the left stick point from where the camera
  looks, and runs forward that way: never backward or aside (back runs
  toward the camera, left runs to the camera's left). It stops facing the
  way it ran. A walk to a target turns the character toward the target,
  and the camera stays where it is. A movement key pressed during the walk,
  or as it ends, turns the character to face the way the key points from
  where the camera looks, as it does from a stand. The camera keeps its
  tilt through the walk.
  The camera stays put throughout, turning only with the mouse: it holds
  its heading while the view it follows catches up with each turn
  (`View::pay_owed`), so it neither flicks back for a frame nor drags.
  The camera picks what to use (a door, a creature, a container) along its
  own line, wherever it is turned. Locked on, the character always faces
  the enemy. A swing, a shot, Block or Aim held, a Force power or the wrist
  launcher in use, or a grenade readied turns it to face where the camera
  looks, whatever the camera's option says (`camera_tune::Orbit::facing`).
  Block does so only for a character that can block with what it has in
  hand (`sim_host::InHand::blocks`). On a walk to a target only an attack
  does, as it ends the walk. After an attack button is let go it keeps
  facing there for 0.6 s (`ATTACK_FACING`), so the swing or the shot ends
  where it was aimed. An instant Force power keeps it facing there for about
  1 second, as long as the power counts as in use. Moving and jumping alone still turn it
  the way it goes, and a run after any of these goes where the camera
  looks. The
  crosshair follows the Reticle page (UI.md) in either setting.
- Each camera's page has a "First/Third Person" box with arrows
  (`camera.enter`, `camera.melee.enter`, `camera.gun.enter`): the view the
  camera starts in as it comes into use. Keep Current View (`keep`, the
  default) stays in the view of the moment, as v0.25.0 did, and the game
  starts in it again (`play_view::keep_view`). Remember
  starts in the view that camera was last in, kept for each camera apart
  (`camera.view`, `camera.melee.view`, `camera.gun.view`); First Person
  and Third Person always start there. The view key and the zoom still
  switch views at any time. "Use Default Camera Settings" leaves the
  weapon cameras' own. First/Third Person Glide on the camera page
  (`camera.view_glide`, off by default, as v0.25.0 cut) glides every change
  of view, the key's, the zoom's and a camera's start alike, over 0.3
  seconds (`play_view::ViewGlide`); off, the view cuts. The view turns where
  the camera passes the back of the head (0.3 m from the eyes), so the
  camera never stands in a head that is drawn. A glide waits while a screen
  or the console is open. The view cuts on a break, while a combat
  mode's camera rig or a mod's camera places the camera, for a character
  without a head, and into first person on a walk to a target. A glide in turns
  the character to face where the camera looks, also while the orbit key is
  held, and the camera waits at the head until the character has turned.
  The `camera_frame` fact's `view_glide` shows a glide under way. A headless
  run keeps JA's behaviour unless it names a settings file. `dump` writes an
  `orbit` fact (its turn, `held`, `may_stand`, `standing`, `running`,
  `walking`, `attacking`, the seconds left in which the character keeps
  facing where the camera looks, and `facing`, whether it does) and the camera's heading, what it still
  owes and its blend in `play` (`camera_looking`, `camera_owed`,
  `camera_armed`, `camera_gun`) and its framing in `camera_frame` (with the
  camera in use, `in_use`, the one its view was last set for, `entered`,
  `stands_free`, `locked` and `first_person`), whether the crosshair looks
  and shows in `crosshair`,
  and a run holds the movement keys with `ui key hold forward`
  (`backward`, `left`, `right`).
- The Camera Glide button on the camera page (`camera.glide`,
  `camera_tune::Glide`) has three choices: Steady (`steady`, the
  default), Quick (`true`) and Off (`false`).
- With Camera Glide Quick, the camera glides at v0.25.0's speeds. When the
  watched character readies a weapon whose camera has its own settings, the
  camera glides to that camera's framing over 0.3 seconds. When the weapon
  is put away, the camera glides back to the default camera over 1.2
  seconds. Whenever Steady counts a weapon as still out, Quick keeps the
  camera where it is: during a swap between two weapons, and while a weapon
  is only tucked away for a grenade, an item in use, Security on a lock or a
  mine. Quick also keeps the camera there through a shot of the wrist
  launcher. v0.25.0 glided back to the default camera in each of these
  cases, and out again afterwards. Steady and Off also go to the melee camera for
  a grenade readied with the weapons away. Quick does not. A swap between a melee weapon and
  a blaster, both with cameras of their own, glides the framing over 0.3
  seconds toward the guns' camera and over 1.2 seconds toward the melee
  camera. The steady glide below still decides the crosshair and the
  character's facing.
- The rest of this list is Camera Glide Steady (the default), the camera
  overhaul's glide. When the watched character readies a weapon whose camera has its own
  settings, the camera glides to that camera's framing over 0.5 seconds.
  When the weapon is put away, the camera glides back to the default
  camera over the time of a single-bladed lightsaber's put-away
  animation, read from the animation table the simulation uses (0.5
  seconds if the table lacks it). This holds for every weapon: lightsabers,
  vibroblades, stun batons, the fists and blasters. A single-bladed
  lightsaber's glide starts as its put-away animation starts and ends as
  it ends. A double-bladed lightsaber's and a pair of lightsabers' glides
  start as their own longer put-away animations start, and take the
  single-bladed lightsaber's time.
- A grenade in hand takes a weapon's camera. Readied over a drawn weapon,
  it puts the weapon away until the throw, and the camera keeps that
  weapon's camera, melee or guns, from readying through the throw until
  the weapon is out again (`Pack::redraw`). Readied with the weapons away,
  it takes the melee camera, kept while the throw plays out
  (`GRENADE_THROW_MS`). A medpac or a stim in use changes no camera: the
  one in use stays, and so does standing or facing forward. Nor does a
  clip that hides the weapons while it plays: Security on a lock, or
  setting, disarming or recovering a mine (`acting::hides_items`). After the use
  the weapon's camera stays until the weapon counts as readied again
  (`ITEM_KEEP_MS`), so the camera does not move at all.
- When the watched character swaps a melee weapon for a blaster, or a
  blaster for a melee weapon, without putting its weapons away, the camera
  glides straight from one camera's framing to the other's over 0.5
  seconds. It does not pass through the default camera, even while a
  lightsaber plays its put-away animation during the swap. When the two
  cameras have the same settings, the camera does not move at all. The
  glide is eased in and out (smootherstep)
  and the camera stays damped as ever, so neither end snaps. The zoom
  moves the range of the camera in use.
- With Camera Glide Off, the camera jumps to where each steady glide
  would end, at the moment the glide would start. A lightsaber's
  put-away, for example, moves the camera back to the default camera as
  the animation starts.
  The swap key (the middle mouse button) puts the shoulder on the other
  side, in either camera.
- The shoulder moves the camera across its own line after the chase, traced
  from the aim point (a wall stops it short), so it neither goes through
  walls nor feeds back into the damping (JA's `cg_thirdPersonHorzOffset`
  does both; Movie Duels traces it the same way). Its crosshair line stays
  parallel to the view: `Command::aim` carries the offset, so shots land
  on the crosshair.
- Zoom (`=` / `-`; the wheel while the orbit key is held; a pad's right
  stick pushed up or down while the orbit's chord is held) steps the range 10 units; one
  step in at the nearest goes into the own eyes, one out of them comes back
  at the nearest.
- Orbit (held Left Alt; a pad has no chord for it by default; only while
  the third-person camera has the view): the mouse or the stick turns the
  camera around the character (pitch ±60° over the view), not the
  character, which keeps facing and moving as before; no crosshair, the
  command's aim on JA's line. Let go, the camera swings back behind in
  about a sixth of a second (Movie Duels' meditation orbit). Where a
  player binds Saber style to the orbit's chord, that chord tapped
  without turning is Saber style, on its release. Saber style and the
  orbit lost the right stick's click to Lock-On in key layout 10.
- Lock-On (the middle mouse button; a pad's right stick click;
  `lock_on`): the camera locks onto the enemy nearest the middle of the
  screen, up to 25 metres away and in sight, and follows it with some
  give. The mouse and the right stick do not turn the camera while
  locked on. The character always faces forward, whatever Always Face
  Forward says. Swap to previous and next interaction step to the next
  enemy left or right. The mouse wheel does not. A flick of the right
  stick steps to the enemy that way on the screen. A creature 2.6 metres
  tall or taller has four lock points (head, torso, both legs), each
  stepped to on its own. The lock lets go when the enemy dies or cannot
  be targeted, stands more than 30 metres away, or stays out of sight
  for 1.5 seconds. A blaster in hand cannot lock on and lets go. Pressed
  with no enemy to lock onto, the camera comes back behind the
  character, level. `ui camera orbit YAW
  PITCH` / `ui camera orbit off` / `ui camera zoom N` do the same from a
  run's commands, `ui set camera.KEY VALUE` sets an option.
- Smoothed by default, `--quirks` to see them: Q-0016 (camera pulled into
  the player under low ceilings), Q-0017 (Ghoul2 re-blending from a frame,
  not the pose shown). Kept: Q-0018. The body snaps up steps as in JA's
  third person; the camera's damping smooths the view.

## Tools
```bash
kjk move measure   # speeds, jumps, steps, slopes, roll, drops, tunnel (sim_probes::measure)
kjk move run --stage course --moves course   # the course walk's track
kjk move pace k1 --only tar_m02 --seconds 30  # creatures' speeds out of a fight against KOTOR's
kjk play [--stage course|end_m01aa [--arrive TAG]] [--body p_carthbb,p_bastilabb|ja] [--camera third|first|side|arc|flank]
kjk play --moves course --headless --trace n.csv --cmds 'anim 4.2; screenshot x; quit'
```
Keys: mouse, WASD, space, C/Ctrl (roll at a run), Shift (walk), E (the
target's chosen action, `docs/UI.md` "Targeting and use"), F1 (the
player's own eyes and back, `first_person`; the settings keep the choice),
Escape (the menu). Keys rebind in the options (`settings.rs`).
`--moves`: `2s w; 400ms w jump; 1s w turn 90; 800ms s walk; 500ms use; …`
(`sim::moves`). A module stage is installed as a game would
(`docs/LIFECYCLE.md`): its doors start closed, and one that leads out
loads the next module, where the walk goes on. After such a teleport the
commands' yaw turns from where the player arrives facing (JA's
`view_offset`).
