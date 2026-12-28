# Navigation (`collision::nav`, `sim::walk`)

**The mesh.** The session bakes one per planned module from the area's
walkable walkmesh faces and doorways' floors, cut along placeables'
footprints
(`collision_odyssey::AreaCollision::nav_faces`), leaving out faces steeper
than move_body walks (normal z below 0.7) that rise more than a step (18
units; a lower one is stepped over: dropped, it cut the Taris sewers'
rancor lair into three islands). Corners
within a millimetre weld; faces sharing an edge are neighbours; room seams
(boundary edges along each other) become portals over their overlap. A
face a door or placeable stands on (its closed or in-place brushes, with
a body's box), or three of four points of it over a placeable's footprint
(its flat non-walkable faces), carries that entity; one with the level's own solid over its
middle, from a step up to a body's height (a table's top, a prop drawn
without a walkmesh), is `covered`. A face longer than 2 m is looked over
across its area, at points 0.5 m apart, and at most 128 parts along an
edge, so a face longer than 64 m is looked over more coarsely: the swoop
races' floors have faces up to 4.6 km long, and points 0.5 m apart over
them never let the race's module finish loading (probe
`track_face_nav_marked`). A sliver, narrower than the
10 cm column looked over each point with (its points lie on its edges, so
the column meets a wall along one), is open where two faces it joins are:
a body only crosses it (TSL's Peragus mining tunnels, where a 6 mm sliver
along the hallway's wall past the damaged droid was the one way into the
cave, and shut a third of the routes). It is kept with the area's
collision in the store (`area-v7`), in the mesh's own format 7. A mesh
stored in an older format does not read, and the area is built again. `sim::Level::nav` carries it; its digest joins the level's and the
transition announcement's (`Mismatch::Nav`).

**Finding a face.** The mesh finds the faces under a point through a grid
of 2 m cells, seen from above (`collision::nav::cells`). A face is kept in
every cell that its box touches. The grid is kept flat: the cells that
have faces in ascending order, each as one 64-bit number, where each
cell's list of faces starts, and all the lists one after the other. A
look at a cell is a binary search. A face whose box touches more than
1,024 cells (64 m by 64 m) is
kept in a separate list of large faces instead, with the cells its box
spans. A look at a cell meets the faces of the cell's list and the large
faces whose span holds the cell, merged in ascending order. Those are the
same faces, in the same order, as one grid holding every face in its
cells would return. The floor of K1's turret area after Taris (`m12ab`)
is two faces 3.9 km across. In one grid they filled 3.9 million cells
(7.8 million entries, one for each face in each cell). Now they are two
entries in the list of large faces (probes `turret_face_nav_grid` and
`nav_grid_levels`). A look at a cell checks every large face, so the
limit keeps the list short. In the 199 areas of K1 and TSL, 173 faces in
14 areas are large, at most 50 in one area (TSL's `211tel`). With a limit
of 256 cells there were 878 in 33 areas, and a look in TSL's `371nar`,
with 147 of them, took a fifth longer than with the grid before.

**Finding an edge.** The bake steps the portals' ends off the walls, joins
the seams between rooms and measures each face's clearance to the walls.
Each of these finds the edges near a point through a grid of 2 m cells
too. An edge is kept only in the cells within the distance that its
search looks (`cells::near_segment`), not in every cell of its box. A
diagonal edge 5.5 km long then touches about 3 cells for each of its
1,950 columns, where its box held 3.8 million cells, and the bake filled
such a box nine times (probe `diagonal_edge_nav`). A search still meets
every edge that can change its answer, so the mesh is the same.

**Measured once.** An area's bake measures the walk corners and the
clearance of the mesh once, after it marks what stands on it
(`NavMesh::build_unmeasured` and `NavMesh::mark_measured`). The build and
the marking each measured it before, and the next step threw that
away.

**A route.** A* over faces (whole-millimetre costs, ties to the lower
face), over faces whose entity the caller lets by and not covered (the
start's and the goal's always: one stands in a doorway, or walks up to a
guard standing in one), then the funnel. Every leg must keep to the mesh
as a walker would: walked from face to face, seen from above, it must
leave each face by a portal into the next (round a corner many faces
share, into the one it goes on over), with the floor there within a metre
under it and half a metre over it, and end over a face at its height. A
leg over a hole, or straight from a platform down a ramp and up again, is
no way; a rounded corner over its fan's faces is. It costs a face crossed,
no sampling. The corners are rounded less, by quarters, down to the bare
ends' line; where even that leaves the mesh (from the Star Forge's viewing
platform to the floor under it, across the walkmesh's edge, which move_body's
walk-clip walls stop), the corners before that leg are kept and the way
goes on to the middle of the farthest portal along the corridor, out of a
face that leg crossed, that a straight leg reaches, and is pulled on from
there. A corner where a standing
body (lifted a step) would be inside the level's solid, a pillar drawn
over walkable floor or the foot of a wall leaning out over it, moves to
the nearest spot within 64 units where it fits and a straight leg over
the mesh leads from the corner (`NavMesh::keeps_to`: not across a gap to
another floor) (`sim::walk::route`, `clear`; Nar Shaddaa's landing pad,
whose floor runs 1.3 m under a slanting wall west of the docks).
Corners on the mesh's edge are stepped off the walls there by
`sim::walk::CLEARANCE` (20 units: JA's half-width and a hand, since
KOTOR's walkmeshes run on under the walls' feet); a corner inside the mesh
nearer a wall than that (a floor's vertex beside a wall's corner) is
stepped straight away from the nearest wall until it clears it. A portal
whose stepped ends pass each other (a passage narrower than a body, or a
short edge both of whose ends step the same way off one wall) is crossed
between the stepped ends. At every apex (the start, and each corner
the funnel turns at), a portal next on from it that the apex stands past
already, judged on the stepped gate (on its far side as it is walked, and
between its stepped ends seen across it), while the apex stands within a
body's width of the bare portal, drops each stepped end at an inside
corner of the floor: one round which the floor lies within nominally
191.25° (a way bends round it by 11.25° at most; `NavMesh::inside_corner`
counts 64 looks round it at 2 cm, which quantize that to about 186° to
197°). Such an end can lie past a walker standing that near the portal,
and taken as the funnel's side it turned the way back round it (Malak, a
step from the Leviathan hangar's doorway, whose frame meets the wall
beyond it at about 190°, walked 2 s away from it first). So are both ends
of a gate whose corners the apex stands beside neither of (farther from
each than the end is stepped off its walls): between two blocks' corners
the stepped gate lies aslant the bare portal, and a walker on the portal
past it was sent back round one stepped end and then the other (TSL's
Peragus hangar bay, 106PER, the start room's way to the lower door: the
walk turned back and forth between two ways). Otherwise an end at an
outside corner still bounds its side, so a walker beside a block's corner,
clear of it, or in a doorway between two blocks' corners still turns round
them stepped off their walls; a portal whose stepped ends pass each other
(crossed between them) is never passed over, even with that middle behind
the apex.
`sim::walk::passable`: a door that is open or opens by use, one that
leads out too (its link is a player's click or use, reone's
`Module::onDoorClick`; a walker opens it as any other: K1's cantinas put
the NPCs' way out, `p_exit` and the trigger that takes them out of play,
past their door to the street), not a locked door or a placeable.

**Walking.** `sim::walk::Walker` (fixed-size): keeps to a waypoint until it
reaches it (or stands on the way on from it: within reach of the stretch
to the next corner, past it; a route planned from beside a corner may
turn back round it first), then plans again from where it stands; after a
second with no progress it plans again passing over the corner, stepping
aside every other time, right and left by turns (KOTOR's walkers never
jump; jumping put bodies on props and creatures). After a stall, a body
standing in its way (`Walker::around`, the others' origins) is gone
round: it makes for the side a body fits on (`Level::fits`) that is nearer
its corner. A walker off the mesh where the mesh lies under it (within
`REACHED` of its spot: a floor beside a wall the bake left out) plans from
that spot on the mesh as from where it stands; stepping back on to its own
spot planned it nowhere, and it turned on the spot step after step (Taris's
raid, the Twi'lek against the South Apartments' wall). The mesh knows only the level, not who stands on it. Planning every
step instead let two near-equal ways take turns (walkers dithered in
place). A corner it only stands beside, short of the way on, is still
gone round (skipping it walked a player into the Endar Spire bridge's
rail).

A script's move of a body no seat drives, out of a fight, goes on KOTOR's
walker, a conversation holding the world or not (`world::move_actors`).
KOTOR's walker is a point on the walkmesh that meets nothing drawn, and
bumps bodies and goes round them. On move_body two walkers met box to box
and shoved along each other at a crawl, their legs walking, and never bumped
(Dantooine's enclave droid and Jedi); a tent's guy rope at waist height
across the Outcast village's walkway (Taris, `tar_m04aa`) held each
outcast's box until its walkway's forced move jumped it on, 30 s a leg.
It never waits for a body to clear: TSL's
`CSWSCreature::WalkUpdateLocationDistance` stays put that tick, counts a
bump, plots round the body and gives up on the 6th. A side to go round by
fits on a slope too (`Level::fits_put_down`, lifted by how far the mesh's
floor rises under the box), where a level box cuts the floor on every side.
Where the mesh has no floor ahead move_body steps it, and a step that went
nowhere against a placeable it touched or the level's own solid on the way
ahead (`walk::way_clear`; no body in it, nor a door) is a stall at once, not
a second later.

While a conversation holds the world (scene mode) the walk is
KOTOR's (`walk::kotor_step`, `docs/MOVEMENT.md`): a walk KOTOR's walker
carried on last step never steps aside, and keeps its headway as it gets
nearer its corner (`Walker::keep_headway`), so it does not plan again
short of one; a walk going nowhere stalls and gives up as before, whatever
moves it (move_body's steps where the mesh has no floor ahead, or the walker
held still). A walk with no
route stands and looks again after KOTOR's pathfinding wait, 2 s and
(rand() % 100) / 50 s more (TSL's `CSWSCreature::AIActionMoveToPoint`
puts `AddPathfindingWaitActionToFront` before the move when `PlotPath`
fails; its `HandlePathfindError` only logs, so it never gives the move
up): a scene that opens a door a moment after sending a walker through
it (`a_903kreia`, d_entrance 4 s on) has it walk through once it opens.
The script's move that started the walk decides whether it waits. A move
to a place with no way there fails after `scripts.moves.grace_ms`, as
TSL's `ActionMoveToLocation` queues the move alone, and the move is dropped
when no path is found. A move to an object does not fail. TSL's
`ActionMoveToObject` queues a check behind the move, and the check queues
the move again after each pathfinding wait until the mover is in range. A
walk to an object with no way past the doors as they stand plans through
the doors that will not open for it (`walk::ThroughShut`): it walks up to
the first such door, stands before its panel with its stalls not counted,
never passes it, and walks through once a script opens it. With no way
even through those doors, it stands and looks again after each pathfinding
wait. TSLRCM sends
Atris into her meditation chamber at the Telos academy this way, 15 s
before the scene unlocks its door (`a_262walkatris3`). A
new walk (no corner yet) is not stalled: planned as one, it passed over a
goal within a skip of it, and a scripted step of a metre or so was given
up at once (`Walker::command_round`). A body whose box its step would enter (not one at the walk's
goal, nor the one it is going round) stops it: a bump. It goes round by
the side `around` would take (`beside`), and gives the walk up on its 6th
bump (`STUCK_STALLS`), with no side to take, or on bumping into the same
body where it met it last (`Walker::bumps`, `bumped`, counted afresh for
each move), unless that body walks on (`Met::walks`). A walk given up is
`Walker::stuck`, which ends the scripts' move; a forced move
(`ActionForceMove*`) takes it up afresh instead and tries on until its
timeout jumps it there, as the NWN Lexicon has `ActionForceMoveToObject`.
A move to a place with no floor over or under it (a waypoint past the end
of a ramp) goes to the nearest point of the mesh instead, and ends there
(`walk::safe_spot`, the script's `View::spot`), as TSL's executable moves
a path's end point off the walkmesh to a safe spot near it. The point lies
within `walking.searches.safe_spot_m` of the place seen from above, on a
floor at the place's height (within the searches' `floor_below_m` and
`floor_above_m`, so never the storey below a balcony's edge), on the
mover's own island of the mesh when it stands on one. With no such point
the walk finds no way. Sasha and Lur Arka leave the Ebon Hawk so: their
exit waypoint lies past the end of the ramp's floor (#394). A move to a
place arrives on
it (KOTOR's range 0, to the queue's 0.1 m floor); a jump goes where the
K1 and TSL executables' safe-location search puts it
(`install::jump_place`): each place tried stands on the walkmesh under its
x and y at the walkmesh's height (the mark's own height only chooses among
floors over one another), free when a column 2 cm wide and a body high
has room over a walkable floor, clear of the other living bodies by the
two bodies' personal spaces (`perspace`, 0.7 m for two humanoids: K1's own
marks stand 0.81 m apart). The room is looked for on the walkmesh alone,
as the executables look for it. Its non-walkable faces, the walls along
its open edges and the bodies stop a place. A chair or a desk drawn over
the walkmesh's floor does not (Atton in the Ebon Hawk's pilot chair,
#479), and neither does a placeable's drawn shape, nor a slope steeper
than a walker climbs (TSLRCM's seated characters, #824 and #808). The
floor is the walkmesh's height. Unlike the executables, which test no drawn
floor, a place needs some of the level drawn round the walkmesh (without the
placeables' shapes) within two steps under the walkmesh's height or a step
over it, so no body stands under a floor drawn over the walkmesh or over
nothing (K1's swoop track draws its floor half a metre above its
walkmesh). The party's and the arena's places also need room for the whole
body, so they stand on that drawn floor where it lies a little over the
walkmesh. Any other body stands on a drawn top over its place too, with
two exceptions. It stays at the walkmesh's height when its place is inside
a placeable's drawn shape. It also stays there when the top is part of the
room, the top is narrower than a body, and the walkmesh's height has room
for the walker's column. A top counts as narrower than a body unless it
also lies under at least three of the body's four edges, 0.38 m out along
x and along y (`install::wide_top`). A chair's seat is narrower than a
body, so a character seated in a chair drawn as part of the room stays at
the walkmesh's height, and its sitting animation puts it on the seat (the
bridge crew of the Republic cruiser in 222tel). A level with no walkmesh has its floor looked for in the level
drawn round it. A creature that stands still out of a fight keeps the place
the level gave it (`world::movement::tucked`) when its box is inside drawn
geometry, as long as the walkmesh has a floor within a step of its soles and
room for the walker's column: the executables set a creature's height from
the walkmesh on every update and push no body out of drawn geometry
(TSLRCM's card table, #824). The place is the mark itself when it is free, else the first
free place of square rings about it, 1 m out each way and each next ring
wider by the jumper's personal space, out to 20 m, each ring's edge tried
every personal space along it (its rows across by x, then its sides), a
ring's place needing a straight walk to the mark when the mark is on the
walkmesh; none found, the jump fails and the jumper stays. The same rule
whether or not a conversation holds the world. A module's creatures are
stood so as the area loads, one after another (`install::settle`: a GIT
place that finds none keeps its place as written), so two the GIT puts on
one spot stand apart. A creature a script makes (`CreateObject`,
`SpawnAvailableNPC`) is stood so too, clear of the living bodies and those
made before it in its step, keeping its place where none is found (stunt_07's
Bastila and Carth, both made at one waypoint, stand 1.41 m apart, the first
ring's corner). The party's companions arriving in a module stand by the
same search within 10 m of the arrival with no walk back to it
(`install::PARTY`), clear of the seats, the area's creatures and each
other [verify the 10 m and the missing walk-back in K1's executable]. A
shut door's doorway (its faces of the mesh, the door closed) stops
the step short of the panel, and the mover runs into the door as a move_body
walker does: a creature opens it and walks on; one that will not open
for it (locked, scenery, the held party's) gives the walk up. An open door is nobody's
concern (one asked the Elders' gate on the Unknown World to take the
player out mid-scene). A party member opens nothing while the world is
held (scene mode), so its walks route round a closed door, or have no way and end.

**Navigation links.** A mod's area file (`areas/<module>.toml`) can add
off-mesh `Jump` and `Drop` links to a module's `NavMesh` (`NavMesh::add_links`,
`session::area_additions::apply_nav_links`). Each endpoint snaps to its
walkable face and is checked against the area's solid geometry by
`collision::jumps::link_lands` (up to `PLAIN_JUMP_RISE`, 1.27 m, with no
crouch-lift; drops allow any downward distance and up to a step up). Each
accepted link keeps its forward and optional reverse minimum running speed
(`min_speed_fwd_mps`, `min_speed_rev_mps`) and whether a `JaBox` body fits at
both ends (`ja_valid`). A mesh with no links encodes bit-identically to a mesh
built without link support, keeps the same digest, and short-circuits every
link check in planning, arrival, and movement.

Unified A* (`NavMesh::route_profile_with_links`) searches walkable portals and
links in one graph, adding `walking.links.jump_penalty_mm` (default 3000 mm)
for a jump and `walking.links.drop_penalty_mm` (default 1500 mm) for a drop so
same-island shortcuts are chosen only when they beat walking round by more than
the penalty. Each route passes the actor's `LinkCaps` (`can_jump`, `can_drop`,
`max_run_mps`) and an optional landing predicate (`link_ok`, used in combat so
duel fighters never jump or drop out of a duel ring). Actors with `NOMOVE`
speeds or running `ActionRandomWalk` (`wandering`) get `LinkCaps::NONE`;
legless droids, `WALK_ONLY` gear, and stealth-walking characters get
`can_jump = false` and `can_drop = true`; every other actor's `max_run_mps` is
its real effective run speed from `creaturespeed.2da`, disguises, and active
effects.

When a route includes a link, `Walker` tracks it through three explicit phases
in `LinkCrossing`: `Approach` walks up to the take-off point without skipping
it on a nearby stall; `AlignAndRunUp` (used for `Jump` links in `JaDefault`
only) turns toward the landing, accelerates to `walking.links.run_up` times the
actor's real effective run speed, and presses jump within
`walking.links.take_off` (walking scripted moves temporarily run for a jump
link and keep walk speed for a drop); and `InTransit` monitors landing within
`walking.links.land_radius`, pit-falls below the landing storey, and dedicated
phase timeouts (`align_timeout_ms`, `jump_timeout_ms`, `drop_timeout_ms`).
Leaving `Approach` resets walker escalation so a prior stuck stage never
deadlocks a crossing. When a mesh has links, arrival and corner checks also
verify vertical storey (`on_floor_of`) so stacked floors never satisfy a goal
on another storey. The same holds in the rooms of a ship, where the bridge can
be over a corridor. In combat (`minds::fight`), an active crossing forces
`hunting = true` so rolls, evades, and sidesteps never bypass ledge or ring
guards.

Active crossings are mirrored in `ActiveLinkCrossings` and serialized in
`Snapshot::link_crossings` (left out of `Snapshot::first_party_hash()` so
zero-link recordings stay bit-exact). `world::move_actors` checks active
crossings before `kotor_step_at_with_rules` so KOTOR's walkmesh walker never
runs on a crossing tick. In `GroundNav` mode, routed actors cross via
`ground_nav::step_link_arc`, a deterministic swept `Shape::Upright` parabolic
jump arc (clearing the higher endpoint by `walking.links.arc_lip_m`) or
gravity-descent drop arc that drops cleanly to walkable floor on a mid-arc wall
hit; manual WASD stays clamped to the walkmesh, while clicking or using a
target across a link in `target_view` sends a validated `Action::CrossLink`.
Switching locomotion modes (`GroundNav` and `JaDefault`) mid-crossing clears
`ActiveLinkCrossings` and recovers the actor onto walkable floor with no stuck
movement flags.

```bash
kjk collision nav k1 end_m01aa     # the bake twice, 500 routes checked leg by leg
kjk collision walk k1 end_m01aa    # 50 walks through move_body, doors opened by use
```

## Where walks still differ from the original

TSL's executable was read on 2026-11-22 to check how a scripted walk meets a
closed or locked door. kjk matches it for a walk to an object behind a
locked door: the walker goes up to the door and waits, and walks through
once the door opens. Four differences are left. Each one changes many
scenes in both games, so each needs its own change and a run of every
route in both games.

1. **A walk to a place, blocked only by a door.** In the original, a walk
   to a place plans through any door that is not Static, walks up to the
   door, runs the walker's OnBlocked script there, and ends as done. In
   kjk the walk ends after `scripts.moves.grace_ms` and the walker stays
   where it stood. Only when no route exists at all, through a Static door
   or off the walkmesh, does the original stand still, wait 2 to 4 s and
   drop the move, as kjk does.
2. **Doors in path planning.** The original plans through every door that
   is not Static, closed, open or locked alike. It never checks the lock or
   whether the walker could open the door, and it does not prefer a way
   round through an open door. kjk plans round a door that will not open
   for the walker, and plans through one only when no other route exists.
3. **Who opens a door.** In the original the engine never opens a door for
   a walker. The walker stops about one body width short of the closed
   door and runs its OnBlocked script. The default script
   (`k_def_blocked01`, which runs `k_ai_master` with event 1009) opens an
   unlocked door, or bashes it if it can be bashed. A creature with no such
   script, or a character the player controls, stands at an unlocked door.
   In kjk the walker opens the door itself. This difference has to change
   together with difference 2.
4. **Walking part of the way.** When the original finds no route, and the
   straight line to the goal stays on the walkmesh but an object blocks
   it, the walker walks along that line to the farthest clear point. kjk
   does not walk part of the way.

The suggested order is 1, then 2 and 3 together, then 4. Before changing
difference 1, log every walk to a place that ends with no route, and run
every route in both games, to list the scenes it changes.

The walk test plans its module without scripts (`Level::without_scripts`):
a scene's trigger held the walker in its conversation where it stood (the
North Apartments' interrogation and Sarna's party took 147 of
`tar_m02ad`'s 159 failures). 2026-10-03, 300 walks, with the scenes and
without: end_m01aa 223 → 296, end_m01ab 297 → 300, tar_m02aa 287 → 300,
tar_m02ad 141 → 285, tar_m03aa 167 → 300, danm13 116 → 293. Of
`tar_m02ad`'s 15 left, all end at Sarna's party room's furniture: the
walker's box ends against a `NONWALK` face by the corner it makes for.

2026-10-03, 300 walks, main and after covered faces and on-mesh legs:
end_m01aa 225 → 223, end_m01ab 297, tar_m02aa 287, tar_m02ad 140 → 141,
tar_m03aa 167, danm13 116.

2026-10-02, 300 walks each, before and after the clearance, sidestep,
way-on and going-round rules (and the edge walls' short ends,
`COLLISION.md`): end_m01aa 190 → 225, end_m01ab 285 → 297, tar_m02aa 287
→ 287, danm13 101 → 116 arrive.

2026-10-01, 50 walks each: end_m01aa 50, end_m01ab 44, tar_m02aa 50,
danm13 45, ebo_m12aa 48 arrive, at 0.98–1.04× the route's length at a run
(median). The rest stall where the render geometry and the walkmesh
disagree: a lip or sill under a low overhang, terrain steeper than its
walkmesh face (Dantooine), a body pushed inside a prop.
