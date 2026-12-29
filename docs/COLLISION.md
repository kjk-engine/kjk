# Collision (`collision`, `collision_odyssey`)

JA's traces through KOTOR's levels, in the sim's space (KOTOR world, metres,
+Z up; JA units convert with `collision::UNIT`, an inch).

## The contract and `Level`
- `CollisionWorld`: `trace` (a box; JA's `trace_t`, surface = walkmesh
  material), `sweep` (box or JA's `Capsule`), `point_contents`. `BoxWorld`
  is the boxes-only stand-in; `Level` answers as it does on boxes, bit for
  bit (one shared clip, `TRACE-SPEC.md`), and holds any convex brush: JA's
  bevels (axial, edge × axis), stop `CONTACT_GAP` short. A triangle is
  a slab 1 cm deep behind its face (a flat brush has no inside to clip).
- A bounding-volume tree built from the brushes in order (median splits,
  ties by index), walked nearest child first; of equal hits the lowest
  brush wins, so no answer depends on the tree (`trace_every_brush` checks
  it), but for one case: a brush whose near-level face stands in for its
  +Z bevel can report a hit before the path enters its grown bounds, and
  whether the tree clips it depends on its visiting order. `digest()`
  names the built level. Capsules are square at brush edges (Q-0019).
  Where OpenJK's own traces differ: Q-0020 to Q-0022.
- `DropIndex` (`drop_index`, `trace_down`): the brushes by columns of an
  XY grid, for one box falling straight down. It gives the tree's answer
  (it clips every brush the tree would, by each one's highest reach, and
  falls back to the tree where a near-level face could decide it) without
  walking the tree; the audit's falls go through it.
- Door and placeable brushes are solid in some of their entity's states.
  A level holds a state per entity (`set_state`, for the verbs); the sim
  keeps its own in snapshots and traces `level.with_states(&states)`, an
  overlay on the shared level (nothing is rebuilt when a door moves).
  `CollisionWorld::level()` finds the built level behind a world.

## KOTOR areas (`collision_odyssey`)
- Rooms: every drawn triangle of the room models (LYT place, node rest
  transforms) and every walkmesh face (`.wok`, world space). A drawn
  triangle on a walkmesh face takes its material; the rest have 0.
- A damaged model or walkmesh file. A triangle with a corner more than
  100 km out, or with a corner that is no number, makes no brush
  (`LevelBuilder::triangle`, `collision::plausible`). The furthest corner of
  the games' own models is 10 km out. A room's or a placeable's mesh with
  one such corner is left out whole (`skipped N: damaged mesh`), because its
  other corners are as wrong. The room's walkmesh and the walls along its
  edges still keep bodies in. Before this rule, 4 KB of wrong bytes in the
  mesh file of one room of the Taris sewers made a solid that covered the
  whole area, and a party that came in could not move.
- Floor clutter (`floor_clutter`) is left out: a drawn triangle on no
  walkmesh face with some part over walkable floor and no part more than
  a step (18 units) from the walkmesh right under it or, over a hole in
  the walkmesh (under a console), more than a step over that floor.
  KOTOR's walker walks the walkmesh through it; solid, the player's box
  rode up onto the Ebon Hawk's floor pipes, was shoved up the sloped
  skirts of its consoles and stuck on the slanted tops of their sides
  (TSL 003ebo, playtest of 2026-11-07). The walkmesh is what bodies meet
  there instead, and the edge walls keep them off the floor's edge.
  Floor drawn flat at the floor's height stays, as does anything higher
  than a step (consoles' tops, crates, walls), so jumps still reach the
  perches they did. `kjk collision build` counts them (`skipped N: floor
  clutter`: 1771 in TSL 003ebo, 1768 in K1's Ebon Hawk). Shots and
  marks meet the floor under them, a few centimetres down.
- A room laid over the area's own rooms (`laid_over`) keeps only its
  walkmesh. Three things make a room laid over. The area's visibility
  file lists rooms for some room, lists none but itself for this one, and
  names it under no other room (`out_of_sight`). The room has walkable
  floor of its own, so the renderer never draws it from another room (a
  room with no walkable floor is a sky or a backdrop, drawn from every
  room, and stays solid). And some of its drawn triangles stand over
  another room's walkable floor, no higher above it than a standing body's
  top (`stands_in`). TSLRCM's rebuilt Jedi Enclave (TSL 650dan) places
  three rooms of the Ebon Hawk at the Hawk's own coordinates, for the
  scene of the companions aboard. They lie in the same space as the
  Enclave's rooms. The Hawk's hull, solid, stood across the door between
  the council chamber's corridor and the Enclave's hub, and no player saw
  it there (bug report of 2026-11-15, Q-0570). KOTOR meets walkmeshes
  only. The room's walkmesh still has its floor and the walls along its
  open edges, which keep the scene's actors in. `kjk collision build`
  counts the triangles (`skipped N: room laid over another`: 9715 in
  650dan with TSLRCM, the Hawk's room 003ebof). Its other two rooms lie
  under the Enclave's floors and stay solid. Thirteen rooms of unmodded
  modules are cut off by their visibility files and have walkable floor
  of their own (K1 m02ae_07a; TSL 101perza, 101perzb, 102perz3,
  105perr15, 106per_22, 231telf, 301narm, 305nar_67, 504ondj, 511onde,
  512ondi and 950cork). All but 950cork have floors that join no other
  room's floor. Each of those is a stage of its own, which a character
  reaches only when a script puts it there.
  No triangle of any of the thirteen stands over another room's floor
  within a body's height, so none is laid over, and all stay solid.
- Doors: `<model>0/1/2.dwk` in states 0 (closed), 1, 2 (open), less open
  ones that are a sheet edge-on in the doorway or made only of vertical
  faces with no horizontal projection (like `dor_nar071.dwk`), which
  KOTOR's point walker never meets (`placeholder`). Placeables: `<model>.pwk`, state 0.
- Placeables' footprints (`footprints.rs`): KOTOR's walker never steps
  onto a non-walkable face of a placeable's walkmesh, and every K1
  placeable walkmesh with faces is only that, a footprint flat on the
  floor (a swoop bike's, a footlocker's, a cage's ring: 98 models, 1664
  instances, by `kjk collision build k1 all`'s census), which a JA box
  walked over. The outline of a walkmesh's non-walkable faces that face
  up gets `WALK_CLIP` walls owned by the placeable (solid in state 0),
  set back into it by the player's half width, so the box's centre stops
  at the outline as KOTOR's point does; corners meet as the outline set
  back meets, a corner sharper than a right angle (a bike's nose) gets a
  wall down its middle to the set back short of its point, and a
  footprint too small for any wall a post at its middle. Up from under
  the footprint to past any jump or a walkable floor overhead, as the
  edge walls. The sim gives a placeable state 0 in every look it takes
  (open, on, an animloop: KOTOR's walkmesh does not change with the
  look); only one gone from play lets bodies by. The navigation mesh is
  baked from the floor cut along the walled footprints' faces
  (`footprints::cut`, in `AreaCollision::nav_faces`), and marks a face
  mostly over a footprint (three of `nav::mark`'s four points), so
  routes go round the footprint and past it: uncut, a street's face a
  junked swoop stood on in part on Taris was shut whole, and a route on
  Manaan ran straight over a broken droid's footprint into its walls.
  These walls now stand only round a placeable with no drawn shape (the
  next entry).
- Placeables (`placeable_shape`; playtest of 2026-11-11 in the Sith base
  on Taris, K1 tar_m09aa: a cylinder, a footlocker and environment suits
  no jump could get onto, a cage whose base could not be walked onto,
  and two piles of parts the player stuck on). Three rules.
  - A placeable is solid to walkers where its model is drawn, at rest,
    owned by the placeable and solid in state 0 as its walkmesh is. The
    drawn triangles are `SHAPE | NONWALK`, and `PLAYER_SOLID` holds
    `SHAPE`. Shots, sight lines and the camera trace `SOLID` and pass
    through a placeable as they did before it had a shape. A mesh drawn translucent by
    its alpha, or whose texture blends additively, is left out as it is
    for rooms. A transparency hint leaves a placeable's mesh out only from
    2 up, because the renderer blends a mesh only from 2 up. The cages'
    base and posts carry hint 1. Their force fields carry 2 or alpha 0.35.
  - A placeable with a drawn shape keeps only the upper part of the
    walls round its footprint for every walker. The upper part starts
    2.44 m (a standing player and a plain jump's rise, `edges::SLOT`) over
    its highest drawn point. The lower part is `FOOTPRINT_CLIP`, which only
    a body walking a planned route meets (the next rule). A placeable whose
    model has nothing drawn (`plc_invis`) keeps its walls whole, as
    `WALK_CLIP`.
  - Routes go round the shapes, and a body walking one does not meet
    them. Three rules hold this together.
    - The navigation mesh is cut along the footprints as before. Its
      marking tags a face as a placeable's when three of the face's four
      sample points lie under that placeable's drawn shape, between a step
      and a body's height (`nav::NavMesh::mark`). A swoop bike on
      Tatooine's Anchorhead stands out past its footprint, and the K1
      chain's walk to the town's exit stalled against it. The parts
      counted are the non-walkable ones from 0.1 m over the floor
      (`nav::UNDER_SHAPE`), so a pot lower than a step counts, and a
      walkable base or a footprint flat on the floor does not. Counting a
      body's width round each point instead, as for doors, the chairs round
      Javyyar's cantina tables on Taris shut the floor between them. A
      cut along each tall part's outline split the Sith base's floor from
      4013 faces into 10 387, with a convex hull, and into 6 islands, with
      a rectangle.
    - A body walking a planned route (a walk to use or talk, a companion,
      an enemy) traces `ROUTED_SOLID`, which is `PLAYER_SOLID` with
      `FOOTPRINT_CLIP` in place of `SHAPE` (`collision::Masked::routed`,
      `sim::motion::walker_world`). It passes through a placeable's drawn
      shape and is stopped by the walls round the placeable's footprint,
      as KOTOR's walker meets only the walkmesh. The route keeps it off
      the footprints. The walls stop it when something else moves it, such
      as a Force push that throws it or a fight that has it close in
      straight at a foe. Before the walls, enemies walked and were pushed
      through the swoop bikes on Tatooine's Anchorhead (K1 tat_m17aa, bug
      report of 2026-11-17). The player moving by their own keys still
      meets every shape and no `FOOTPRINT_CLIP`. So does the playthrough
      harness's player, which is steered by key commands. The rule is
      checked by the sim probes `prop_shape_passed_by_a_route`,
      `bike_footprint_stops_a_route` and
      `bike_footprint_stops_a_pushed_route`. `kjk collision trace
      --routed` traces what such a body meets.
    - The harness's walk treats a drawn shape as a placeable in its way
      (`shape_holds` in the playthrough harness). A walk that has stalled
      with a shape within 0.1 m of the player's box, while the box itself
      stands clear of every shape (`sim::Level::beside_shape`), walls the
      floor 1.5 m on towards its corner at once and backs off, as it does
      when a placeable's origin stands within a body's reach
      (`walls_wedge`). The way is then planned round that floor. The rule
      is checked by the sim probe `prop_shape_beside_a_box`.
    - A body moved by its own keys whose box already stands in a shape
      (`motion::in_shape`) passes shapes too, so it walks out on the floor
      rather than being lifted out onto the top.
    - A ragdoll falls against placeables' drawn shapes as it does against
      the level (`ragdolls::gather` takes in `SOLID` and `SHAPE`), so a
      body thrown dead into a swoop bike does not fall through it.
  - Chains, measured on 2026-11-12. Before the harness rule above, two
    routes blocked, and both passed with `KJK_PLACEABLE_SHAPES=off`.
    - In K1's `tatooine` and `tatooine_sand_war` (tat_m17aa), the swoop
      bike's shape pushed the player off the route line, east of the
      route's corner at (130.42, 101.32). From the spot it was pushed to,
      at (130.8, 101.0), the route ran straight north past the corner of
      a room's walkmesh, and the room blocked the player's box there. The
      bike's shape stood on the player's west side. The walk stalled
      there for 133 s.
    - In TSL's `telos_rescue` (204tel), a potted plant's leaves stopped
      the player at a route corner beside the pot. The walk stepped aside
      onto floor from which the route doubled back through a corner it
      had just left. The walk then went back and forth between two
      corners for 105 s. Each corner reached counted as headway, so the
      walk never counted a stall. The navigation mesh is the same with the
      shapes on and off; only the player's path differs.
    - With the harness rule, both routes pass. The K1 chain then blocked
      in `taris_sith_base`, at `fight 40` in tar_m09aa. No shape stood
      near. The shapes had made an earlier walk in tar_m02aa 27 s
      quicker, so the fight began at another moment. A medical droid
      ended up with its chest point, 1.6 m over the floor, under a ledge
      that hid it from every side. The harness aimed only at a foe's
      chest, so it never saw the droid and never shot it. The player
      walked into the droid and backed off for 134 s. From the same
      checkpoint, the route passed with `KJK_PLACEABLE_SHAPES=off` and
      with the base commit's binary. The harness now aims at a lower point
      of a foe's body when its chest is hidden: halfway to its origin,
      then its origin (`Here::seen_at`).
    - On the final build, the K1 chain met all 29 routes and the TSL chain
      all 68, with the shapes on. This covers the two blocks seen earlier
      with the shapes off on an older build (the Unknown World Elders'
      `fight 30` and `onderon_kavar`), and `leviathan`, which blocks on
      the base commit.
  - Triangles that touch are a part. A triangle is low when it rises no
    more than a step over the walkable floor under its lowest corner. Low
    triangles that touch, and whose up-facing ones span the player's box
    (0.76 m) along both of the placeable's axes, are a base. A base is
    plain solid, so a walker steps onto it and off it. The ring at a
    cage's foot is one. It is 0.25 m high, and the cage's posts rise from
    it. A part no higher than two steps (0.91 m) that covers less than
    half of the player's box from above (0.29 m²) is left out, as floor
    clutter is. Each piece of a pile of parts is such a part. The tallest
    stands 0.63 m and the largest covers 0.15 m². Every other part is
    solid and `NONWALK`.
  - The sim refuses more steps. A walking step that would set the body
    down on a placeable's drawn shape (`Contents::SHAPE`), non-walkable
    and higher than where the step started, is refused wherever under the box the top is
    (`sim::motion`'s `set_down`, and the audit's walk). The footlocker is
    0.40 m high, lower than a step. Before this rule a box stepped up onto
    it from its edge while the box's middle was still over the floor. A
    jump still lands on top. A character on the ground meets a placeable's
    non-walkable shape as an upright wall, however gently the shape rises
    (`sim::motion`'s `slide`, `flank`). It slides along the shape's foot,
    as along a level's wall, and a knockback is turned there, not stopped.
    A rise that crosses onto the shape without meeting a face of it, from
    a steeper base, is met as the same wall. So is a step up that would set
    the box down over it. A character standing on the shape walks on it as
    before. That is a character whose middle stands on the shape, on a top
    it jumped onto, and also one that landed on the shape's rim with its
    middle out over the drop. The shape is a wall only to a character at
    its foot, whose middle stands on other ground within a step: the floor
    or the shape's low base (`at_flank_foot`). A creature that jumped onto
    a crate and landed on its rim once stood there, pressing towards its
    target, for the rest of the fight (2026-11-26, sim probe
    `stays_on_the_crate_it_jumped_onto`). A dung heap in TSL's
    salvagers' camp (605dan) rises gently from its low base, and the player
    walked up its flank onto its top and stuck between the heap and the
    rocks behind it (2026-11-20, approved test `heap_flank_stops_a_walker`).
    The room's own furniture keeps the old rule,
    in which the box's middle decides.
  - `KJK_PLACEABLE_SHAPES=off` builds the `kjk collision` verbs' levels
    with placeables as their walkmeshes and footprint walls alone, to
    compare. `kjk collision build` counts each placeable's drawn
    triangles and those left out.
  - In the Sith base, the cylinder's top is 0.82 m up, the footlocker's
    0.40 m and the suits' 0.81 to 1.09 m. A point dropped on each rests
    there. A box walking at each is stopped. A box 1.2 m up passes over
    each. A box lifted a step crosses a cage's base. A box walks through
    both piles of parts.
  - Measured on 2026-11-12 with `kjk sweep <game> --skip scripts,render`,
    with `KJK_PLACEABLE_SHAPES=off` and without. No module of either game
    has more leaks at any reach. Escapes grow in 47 module and reach
    pairs of K1's 117 modules and in 46 pairs of TSL's 82. The new
    escapes are spots more than 2.5 m over the floor, reached by jumping
    from a placeable's top onto roofs and tall structures. The owner
    accepted them on 2026-11-12, because no module gained a leak.
  - These modules went from no escapes to some at a reach. In K1,
    danm15 (first Force jump, 0 to 25), ebo_m46ab (each Force jump, 0 to
    2), korr_m33aa (plain jump, 0 to 1), manm28ad (plain jump, 0 to 1),
    sta_m45ab (first Force jump, 0 to 1), tat_m17ac (third Force jump, 0
    to 11), tat_m17ad (second Force jump, 0 to 9), unk_m43aa (plain jump,
    0 to 5) and unk_m44ac (plain jump, 0 to 1). In TSL, 203tel (plain
    jump, 0 to 2), 220tel (plain jump, 0 to 5), 232tel (each Force jump, 0
    to 1) and 501ond (plain jump, 0 to 4).
  - A level takes a little longer to build. Each module was built three
    times with the commit before this change and three times with it,
    taking each module's fastest build (`kjk collision build <game>
    all`). The machine was never idle, so the figures compare the two
    builds with each other. K1's modules take 132 ms on average where they
    took 123 ms, the slowest (lev_m40ab) 311 ms where it took 308 ms.
    TSL's take 223 ms on average where they took 218 ms. The slowest takes
    753 ms (152har), where the slowest before took 553 ms (851nih).
  - What it does not cover:
    - placeables made during play (`MadeWalls` in `sim::walk`). They are
      not in the built level and keep their walls. A character meets a
      made placeable as boxes along the edge of its walkmesh
      (`world::made_bodies`). A character moving round across meets each
      box as a box, as it meets the level's brushes, and only a living
      character's body round across. Met round, each box was smaller than
      the box the mover's own test for standing inside the placeable used,
      so a player counted as inside before touching it and walked through
      it. The swoop bikes and speeders that the dune sea's scripts make on
      Tatooine (K1 tat_m18aa) were walked through this way (bug report of
      2026-11-23). The synthetic collision probe `upright meets a cell as a
      box` checks the rule;
    - an animated placeable's other looks. The shape is the model at
      rest, so a footlocker's open lid is not solid;
    - a broken droid (`plc_brokndrd`). It is all small, low parts, so a
      character walks through it, as through the piles of parts.
- Edge walls (`edges.rs`; the owner's pick of 2026-10-02, section 6 of the
  whole-game sweep): KOTOR's walker only steps to a point
  whose walkmesh face is walkable (reone, xoreos), so every edge of a
  walkable face that no walkable face continues (looked for 2 and 15 cm
  past it, from 0.5 m above to 1 m below) gets an upright slab 0.1 m
  thick of `WALK_CLIP` (in `PLAYER_SOLID`: only walkers' moves meet it;
  the camera, shots and sight lines pass), set back the player's half width (15 units) so the
  box's centre reaches the edge as KOTOR's point does. It runs on past
  corners the walkable faces turn away from and stops short of corners
  they wrap round, where the outline set back meets the next edge's, so
  no wall's end reaches into floor a centre may stand on; from 0.1 m below the edge
  to 100 m above it, or up to a walkable floor overhead (more than 0.5 m above the edge
  where it stands, nearer is the floor past it that continues it). What makes an edge open, and how its walls meet (each rule
  closed real gaps the whole-game sweep found, in both games; the probes
  `edge_walls_slight_bend` and `edge_walls_wide_turn` in
  `collision_odyssey::probes`, run by the approved test `surface_probes`,
  hold the third):
  - inside the floor is an edge with walkable faces on both sides of it;
    two on one side overlap (a sliver over a larger face: K1 danm14aa),
    and the side beyond is open;
  - a walkable face with no area (two corners on one vertex) is no
    floor: its doubled edge had read as continued (K1 tar_m04aa);
  - at a corner the wall runs on or stops short by the set back times the
    tangent of half the turn to the outline's next edge (the half width
    at a right angle, centimetres at a slight bend), and half a thickness
    on so the walls touch; a flat half width had stopped both walls of a
    slight bend half a box short, leaving a gap a player walked through
    (TSL 601dan, 710kor, 701kor), and run on into the floor of a wide
    turn would stick walks (TSL 710kor). Where the outline is not one
    edge on (a vertex several meet at), or goes on along an edge with no
    wall (a step down to a lower floor, K1 manm26aa), the floor just past
    the end decides, by the half width, as before;
  - a walkable floor overhead lowers only the stretch of wall under it
    (half a metre at a time), not the wall's whole run: a ramp over the
    end of an edge had lowered the whole wall to a metre, which a plain
    jump clears (TSL 002ebo, 262tel); and a floor is overhead from half a
    metre up, looked for over the edge where each stretch stands: from a
    metre, a lower floor's wall had risen through the first stretch of a
    ramp beside it, a slot by the ramp's own wall that stranded T3 in the
    TSL prologue (002ebo). `KJK_EDGE_WALLS=off` (or a height in metres) builds the
  `kjk collision` verbs' levels without them (or that high), to compare.
  Reaching the sky, they end jumping off the walkmesh too (ledges, and
  everything out of doors).
- Furniture indoors (`edges::furniture_top`, playtest of 2026-11-11: the
  Sith base's table and crates on Taris, K1 tar_m09aa, which no jump
  reached). A table or a stack of crates stands in a hole of the walkmesh,
  so an edge wall stood in front of it to the sky. KOTOR keeps the
  walkmesh's edge about 0.4 m clear of furniture, which is where the wall
  stands, so the wall is inside the furniture or against its side. The
  wall now ends 1 cm under the furniture's top, is open above it for
  2.44 m (a standing player's height and a plain jump's rise,
  `edges::SLOT`), and goes on from there to its full height. A walker is
  stopped as before. A jump meets the furniture as it is drawn. A Force
  jump from the floor still meets the wall higher up.
  - The room must be indoors: 90% or more of its walkable floor is under
    a roof (a point over a face's middle cannot rise 10 m, the audit's
    measure). The enclave's courtyard on Dantooine has eaves over a
    plinth in one corner, with open ground beside it, and a jump from
    the plinth left the level.
  - The furniture is the rooms' solid (drawn triangles and walkmesh
    faces, no doors or placeables) at the wall's middle line, or a
    wall's thickness behind it. The probe is a column 0.1 m square, as
    tall as a standing player. The solid must be all of:
    - more than a step and 5 cm over the edge, with a rise of more than
      a step at once somewhere between the edge and the wall. The wall
      is then still higher than a step, and a walker meets it from the
      floor. The sloped foot of a room's wall has no such rise: a walker
      walks up it, and its wall stays whole;
    - level on top (its normal's Z 0.9 or more). The feet of the Sith
      base's corridor walls slope 43 degrees, which JA still walks on. A
      body let onto one is shoved against the wall above it (the known
      issue below). With only JA's limit, 469 m of that module's 1204 m
      of walls ended at one;
    - no more than 4 m over the edge, under room for a standing player.
      The top is the lowest height with that room, so a duct close over
      a crate is part of what the wall stands in;
    - under a roof (the probe cannot rise 10 m);
    - without a drop behind it: half a body's width on from the top
      there is more solid, or solid under it no lower than a metre under
      the edge. A parapet over a pit keeps its wall;
    - closed behind, straight back and 45 degrees to either side. Within
      4 m the probe comes over walkable floor again, or is stopped both
      at the top's height and just under the roof (a room's wall). Floor
      to both sides is enough: a table 4 m long is met from its end. A
      rock under a tree on Dantooine has a roof and open ground behind
      it.
  - A stretch of wall (half a metre at most) is lowered when both its
    ends find such a top, to the higher of the two. It is also lowered
    to a top at one end when solid stands as high at the other (a taller
    stack, a tilted crate), and across a gap of one sample between
    furniture and furniture or such solid. The player's box, 0.76 m
    wide, rests on what stands either side of the gap.
  - Furniture lower than a step (`edges::low_top`, issue 442). Two rows
    of benches 0.36 m high in TSL's 202tel on Telos stand on a strip of
    non-walkable floor 1.25 m wide, with walkable floor on both sides.
    The walls round the strip rose to the sky, so no jump crossed it. The
    wall now ends just over a step above the edge (0.51 m), with the same
    open room above it, when all of these hold. Solid stands on the
    wall's line higher than 0.1 m but no higher than a step. It is under
    a roof. Straight back, walkable floor comes again within 1.5 m at
    about the edge's height, with solid under the whole way. A walker is
    still stopped, and a plain jump crosses the strip. Under the sky,
    before a room's wall, over a drop, or on a strip with nothing on it,
    the wall stays whole. In 202tel no reach has more escapes or leaks
    (`kjk collision audit tsl 202tel`). Probe `edge_walls_low_benches`.
  - Islands in the open (`edges::islands`, issue 863). In K1's Taris
    undercity (tar_m04aa), room m04aa_04r, a hook-shaped bump of
    non-walkable rock stands in the grass around (231, 182), 10 m long.
    It rises from the west grass at 1.5 m to the east grass at 2.25 m.
    Walkable floor goes all round it. The undercity's dome is far above 10
    m, so none of its 13 rooms is indoors, no wall may end low, and every
    wall round the bump went to the sky. No jump crossed a bump that a
    plain jump clears. KOTOR's own walker cannot cross it either (its
    surface is non-walkable), but it walks round it, and it has no jump.
    The wall of an island now ends a step and 0.1 m over the highest rest
    of the player's box on the floor side of the wall. A plain jump from the
    floor crosses it. A walker is stopped. All of these must hold, and an
    island that fails any of them keeps every wall whole:
    - The room is not indoors. Indoors the furniture rules decide, as
      before.
    - The edge is on a loop of the floor's outline that goes round a hole
      (`edges::holes`). Such a loop is closed, has two outline edges at
      every vertex, and has the floor on its left. A loop at a seam between
      rooms is not counted.
    - All the floor round the loop belongs to one room.
    - The hole is filled with non-walkable faces and nothing else. On a
      grid of 0.2 m over its inside, the topmost face of the walkmesh is
      non-walkable at every point, and the rooms', doors' and placeables'
      solid is there, no higher than a plain jump reaches over the loop's
      highest vertex (1.27 m). A hole with no walkmesh face in it (a drop,
      or furniture standing in a gap of the walkmesh) is not an island. An
      island over 12 m across, or with a body-high solid or a roof over a
      point of it, is not either.
    - At the stretch of wall, the player's box is rested at every 5 cm from
      1 m before the edge up to the box centred on the edge, and along the
      stretch's own length. The wall ends a step and 0.1 m over the highest
      of those rests, and only when that is no more than a jump's rise
      (0.81 m) over the edge. Solid beside the wall includes the placeables.
      Three metal boxes 2.4 m high stand against the bump's west edge in
      tar_m04aa, so the wall there stays whole. Where the island's slope
      rises steeply from the floor, the wall stays whole too.
    The wall keeps its upper part from the room a jump takes
    (`edges::SLOT`) to the sky, as with furniture, so a Force jump from
    the island is stopped as it was from the floor. The walls at the
    level's open edges, drops, cliffs, steps up to other floors and roofs
    are not islands' walls, and are not touched. The rule sits behind the
    same switch as the furniture rules. `walls whole` in a clip file, and
    `KJK_FURNITURE_TOPS=off`, keep every wall whole.
    - Why walls go to 100 m in open rooms. Drawn terrain often rises over
      the walkmesh, and a wall only as high as a jump would be buried under
      a hill a player climbs and then jumps from. Walls to the sky took
      the whole-game sweep of 2026-10-18 from 53 to 21 escapable modules in
      TSL, and from 72 to 25 in K1, and the leaks from 495 000 to 7 800 in
      TSL and from 391 000 to none in K1. Each later lowering needed a
      matching upper wall: Force jumps of rank 2 and 3 crossed furniture
      and the room's wall behind it (K1 tar_m09aa had no leak and then
      25 610), reached door frames and wall tops (K1 tat_m17ab, manm26aa,
      pull request 718), and left the level (K1 tat_m17ac with 729 leaks,
      unk_m42aa with 16 182).
    - Why low tops and furniture stay indoors or in hole loops. A rock
      under a tree on Dantooine has a roof and open ground behind it, and
      was a way out of the level. Taller tops were one in K1's stunt_07,
      stunt_16, stunt_34 and stunt_35. Without the roof and the closed
      back, hole furniture leaked in 6 K1 and 3 TSL modules.
    - Why the island rule reopens none of these. It lowers a wall only
      where walkable floor of one room goes all round the island in the
      same loop, so nothing off the walkmesh, no drop, no cliff and no
      other floor lies behind the wall. A body that crosses it stands on
      the island, and the only way on is back to floor of the same room.
      The room's own walls and the roofs are not touched. The upper part
      stops Force jumps. An island with any solid higher than a plain jump
      over it keeps its whole wall, so no top that only a Force jump
      reaches is opened. Probes `edge_walls_island_jump` and, in tar_m04aa,
      `island arm in tar_m04aa` (`kjk collision probes k1 tar_m04aa`).
    - Measured on 2026-11-29 with `kjk collision audit`, against the
      branch before the roof and drawn shape rules, in the 9 modules where
      the rule lowers a wall (6 of K1's 117 modules and 3 of TSL's 82). The
      rule lowers the walls of 19 islands, 13 in K1 and 6 in TSL. Six of the
      K1 islands are in tar_m04aa. In all 9 modules the leaks, and the
      escapes by walking, by a plain jump and by Force jumps of rank 1, 2
      and 3, are the same as before. The escapes over the 9 modules total 0,
      27, 192, 375 and 499. The modules are K1 danm14ab, danm14ad,
      korr_m36aa, tar_m04aa, unk_m41ad and unk_m44aa, and TSL 201tel,
      601dan and 603dan.
    - Why the audit counts a spot over a lowered island as inside
      (`collision::Island`). The audit calls a spot outside when no
      walkable face lies within 2.5 m under any part of the player's box.
      That is true of the middle of an island, which the player can now
      reach. The island is a hole in the floor of the level, with walkable
      floor of one room all round it, so it is inside the level whatever
      its surface is. A spot counts as inside only when it lies over an
      island whose walls the rule lowered, within a box's width of its
      outline, no lower than a metre under its lowest corner and no
      higher than a metre over its solid. Every other spot is judged as
      before.
  - `walls whole` in a module's clip file keeps every wall whole there:
    the module's rooms are open somewhere above their furniture, or it has
    nothing worth standing on. Three modules have it. In Tatooine's
    tat_m17ac a plain jump from one piece left the level and Force jumps
    of rank 2 and 3 fell out of the world (729 leaks). In the unknown
    world's unk_m42aa Force jumps of rank 1 to 3 did (16 182 leaks). In
    the Taris lower sewers, tar_m05ab, a leap came to rest on a catwalk's
    rail (playtest of 2026-12-21).
  - Measured (2026-11-12, `kjk sweep <game> --skip scripts,render` with
    `KJK_FURNITURE_TOPS=off` and without; the switch builds the verbs'
    levels with every wall whole). No module of K1's 117 or TSL's 82 has
    more escapes or more leaks at any of the five reaches, once those
    two keep their walls whole. Walls change in 59 K1 modules and 62 TSL
    modules. The pieces of wall go from 36 167 to 45 819 in K1 and from
    39 708 to 52 338 in TSL. A level takes about a quarter longer to
    build (the rooms' solid is built once more for the probes): K1's
    modules 292 ms on average where they took 232 ms, the slowest 791 ms
    where it took 523 ms; TSL's 356 ms where they took 284 ms, the
    slowest 767 ms where it took 653 ms (`kjk collision build <game>
    all`, a Ryzen 7 3700X). Without the wall's upper part the Sith base
    went from no leak to 25 610: Force jumps of rank 2 and 3 crossed the
    furniture and the room's own wall behind it. In that module a plain
    jump now reaches 35 perches where it reached 32 (cells of 0.25 m).
    A jump onto furniture 1.05 m high lands as it does with no wall
    there (`kjk trace m1`, a crate with the lowered wall in it and
    without). Probe `edge_walls_furniture_tops`.
  - Three more rules came from the playtest of 2026-11-13 in the same
    module. A plain jump reaches a top up to 1.27 m over the edge (a step
    and the jump's rise, `edges::PLAIN_REACH`). Two of the rules apply only
    to such tops.
    - Furniture in a hole of the floor (`edges::holes`). The reception
      desk in the entrance hall has walkable floor on every side. Its
      room is not indoors, because the hall has no ceiling over most of
      its floor. A loop of the floor's outline that goes round a hole
      (closed, two outline edges at each vertex, turning clockwise with
      the floor on its left) has walls up to the sky past the top. A Force
      jump from the top stays inside them. So the walls of such a loop
      end at furniture as in an indoor room. The top still needs a roof
      over it and must be closed behind.
    - Furniture behind a strip. Where no solid stands over a step at the
      wall's line or a wall's thickness behind it, the furniture is looked
      for up to 0.8 m behind the line (`edges::STRIP`), with two more
      columns past a bevel at its edge. Its front is then less than a
      box's width behind the wall's back face, so no box drops into the
      gap. The barracks table stands 0.81 m behind its edge, past a strip
      of floor lights and benches lower than a step. The wall stays at its
      own line and ends at the table's top. A box can stand on the wall's
      top there, 0.1 m wide, as on the table's edge. Only for a top a
      plain jump reaches. On K1's cutscene modules stunt_07, stunt_16,
      stunt_34 and stunt_35, a top 2.7 m up behind such a strip let Force
      jumps fall out of the world.
    - A shelf behind. A way behind the furniture with neither floor nor a
      wall to the roof counts as closed when solid stands under it all the
      way (`Behind::Shelf`): a column let down from just over the top
      stops no lower than a metre under the edge, every 0.25 m for 4 m.
      The panel across a corridor of the Sith base stands before a console
      that runs on along the corridor's wall. Only for a top a plain jump
      reaches. Let down from higher, the column hit a sloped roof over a
      drop of 10 m behind a rail on Peragus (TSL 105per), and a jump over
      the rail fell to the ground below.
    - Measured (2026-11-13, `kjk sweep <game> --skip scripts,render` on the
      commit before and after). No module of K1's 117 or TSL's 82 has more
      leaks at any reach. Walls change in 72 K1 modules and 69 TSL
      modules. The pieces of wall go from 45 819 to 48 385 in K1 and from
      52 338 to 57 663 in TSL. Escapes grow in six modules, each by one or
      two regions, at a plain jump or more. In K1 tar_m02ae and tar_m03ae
      a top 0.5 to 0.8 m high in a hole of the
      floor is reached and lies under no roof the audit counts. Dantooine's
      danm14ab has one more escape region at each Force jump's reach. In TSL
      501ond, 506ond and 512ond two furniture tops 1 m high are
      reached by a plain jump, with no roof over their far ends. None is a
      fall out of the world.
    - Rules tried and dropped, each measured with the sweep against the
      same baseline.
      - Furniture in a hole without the roof and closed checks. Leaks
        appeared in 6 K1 modules and 3 TSL modules.
      - Closed behind with any one of the three ways open. Leaks appeared
        in K1 stunt_07 and stunt_34.
      - The strip rule for tops of any height. Leaks appeared in 4 K1
        modules and in TSL 602dan.
      - Furniture with no roof, closed by walls up to the top of the
        slot. Leaks appeared in K1 tar_m09aa and manm28ab and in TSL 303nar
        and 851nih.
      - A rise steeper than 52 degrees between two columns counted as a
        rise. A walker left the level up a staircase on K1 stunt_06.
      - Leaving out the walkmesh's steep non-walkable faces (normal's Z
        under 0.5). Leaks appeared in 10 K1 modules and 7 TSL modules.
    - Probe `edge_walls_furniture_rules`, awaiting the owner's approval.
  - What it does not cover:
    - furniture with no roof over its top that is not in a hole of the
      floor. The counter 1.83 m high in the Sith base's west corridor
      (report 114813) is also closed by the drawn room itself. A drawn
      panel slants from the counter's front edge, 1.96 m up, out over the
      floor to the corridor's ceiling at 2.9 m, and the walkmesh has a
      matching face. The gap between the counter's top and the panel is
      0.15 m, and a body on the floor there can rise to its soles at
      1.27 m at most. No body reaches the counter, whatever the wall, so
      the owner's request for this spot was left undone;
    - a steep non-walkable face of the walkmesh that the drawn room does
      not have, in general. In the Sith base's east corridor one rises
      6.8 m from the floor's corner at (16.26, 1.75) and cut diagonally
      across the console in the corner (report 114918). The module's clip
      file now leaves it out with a `leave` box (below). Leaving out every
      such face in every module let jumps fall out of the world in 17
      modules;
    - furniture in a room open to the sky (a courtyard's crates);
    - placeables, which have their own rules ("Placeables" below);
    - a walker already off the walkmesh. In the Sith base's two barracks
      a ramp at the table's foot leads a walker up to 1.05 m, as before.
      He now walks on over the table (494 spots off the walkmesh on foot
      where there were 177, cells of 0.25 m).
- Walls round high tops (`roofs.rs`): the edge walls keep a body inside
  the walkmesh's outline, but the tops of tall things inside it (wall
  tops overhanging the floor, door frames, a mast, the Ebon Hawk's hull)
  were reached by Force jumps, and a player ran along the walls of
  Tatooine's docking bay (K1 tat_m17ab, Discord report of 2026-11-23).
  The area is looked down on in columns half a metre wide. In each, the
  player's box is let down from 12.5 m over the highest walkmesh face
  under it (higher than a rank 3 Force jump carries a body) to what it
  rests on. Under each part of the box's footprint, the look goes down
  through walkmesh faces that are not walkable to the first walkable one,
  else the lowest. The column is a high top when that face is more than
  2.5 m down (the audit's perch height, `collision::PERCH`) somewhere
  under the footprint and nowhere within it. A box on the floor, on a crate
  or on a console is no high top. Nor is a column with a walkable floor
  within a half width of its sides, from 2.5 m under the top to 0.35 m
  over it (a catwalk past a ledge), since a box on that floor reaches over
  the column's side. Each side of a high top's column gets a `WALK_CLIP`
  wall from just under the top: up to the sky, or to just under a walkable
  floor found over a band a half width either side of the side, beside a
  column that is no high top; up to the higher top beside one more than a
  step higher; and none beside one about as high. Sides along a line make
  one wall while their feet, and their tops, stay within 0.25 m of each
  other, so a wall along a slope never drifts far below its sides. No wall
  comes lower than 2.15 m over the walkmesh, so walking is untouched: the audit reaches the same spots on foot as
  without them in every module tried. In the docking bay the audit's
  escapes went from 29, 40 and 47 regions (Force jump ranks 1, 2 and 3) to
  none, and on Manaan (K1 manm26aa) 22 087 leaks out of the grid went to
  none. `KJK_ROOF_WALLS=off` builds the verbs' levels without them.
- Non-walkable walkmesh faces (`surfacemat.2da`'s walk 0: non-walk,
  obscuring, lava, deep water), and drawn triangles taking their material,
  are `SOLID | NONWALK`. KOTOR's walker, a point, never stands on one;
  move_body's step up does not land with the box's middle over one (a body at
  a table's edge stepped onto its lip, then its top, within the half
  width the edge walls stand back); the box may overhang one (a sill).
  Drawn surfaces no walkmesh face covers (material 0) are plain solid.
- Clip brushes: `data/clip/<game>/<module>.clip`, built in (`clip_file.rs`).
  A `leave` box leaves out of the module's level each steep non-walkable
  walkmesh face (its normal's Z under a half) with all three corners in
  the box (`left_out`, probe `clip_leave_steep_faces`, awaiting the owner's
  approval). The Sith base on Taris (K1 tar_m09aa) has one. It leaves out
  the two triangles of the face across the console in the east corridor's
  corner, and a body on the ledge now runs round the corner along the
  console. Audited from every walkable spot, the module has the same
  escapes (0, 0, 5, 77 and 98 at the five reaches), the same perch regions
  and no leak, before and after. A plain jump reaches 12 more spots of
  0.25 m, the corner's console.
- `build_module` (entry area + built-in clip file), `set_doors`; in kjk,
  `collision_verbs::module_level(resolver, game, module)` gives the level
  with its openable doors open (the verbs'); `session::plan` builds it for
  the sim, doors as the snapshot has them (`docs/LIFECYCLE.md`).
  Built at load, about 0.3 s in release (0.8 s at most, every K1 and TSL
  module, with the furniture's probes); a session keeps each area's level with its navigation mesh in
  the store (`session::Bakes`, `area-v6`; `NAV.md`), the verbs build
  afresh; not in snapshots: entity states are sim state.

## Containment audit (`collision::audit`)
Floods from where the game puts players (entry, waypoints; `--seeds
walkmesh`: every walkable spot) by walking (18-unit steps) and jumping per
reach level (plain, force 1 to 3: `forceJumpHeight` plus step and crouch
lift), tracing every move. Spots reached off the walkmesh are perches
(inside the level: under a roof, the player's box unable to rise 10 m, or
low over the walkable walkmesh, a walkable face within 2.5 m below some
part of the box: a rock or a crate in a roofless yard, a rim the box
overhangs at the floor's edge, a plain jump's ledge over ground that
falls away) or escapes
(outside, or a fall out of the world), which get clip brushes. Static and
transition doors stay shut. What the audit measures is what play does:
- a start is where KOTOR lands a creature: on the walkable face under the
  place, else under one of four places a metre away; a waypoint over a
  roof or beyond a railing never starts the flood up there (TSL 301nar's
  waypoints beside its landing pads had flooded 12 000 leaks);
- a walking step is refused as `sim::motion` refuses it, settling with the
  box's middle over a `NONWALK` surface; jumps may land there;
- each level's regions join only the spots it and the levels below reach
  (a walk's perch by a wall is not one region with the ground a force
  jump reaches beyond it), and count only their leaks;
- a minigame's area (a swoop track, a turret: every seat parked while it
  plays) is never walked; the sweep draws it and does not audit it
  (`kjk collision audit` still does, and says so).
Each region printed names where the flood left the walkmesh for it and
its first spot outside, with the spot that reached it: where to look for
the gap. Higher than 2.5 m over the floor is outside even over it: the
edge walls leave the sky open over doorways and seams, so the Endar
Spire's hull, reached over a door frame from a roofless airlock, lies
over the decks' floor and is still an escape (`data/clip/k1/end_m01ab.clip`
closes it; with `--no-clip --doors all` the audit finds it).

Measured on the whole-game sweep (`kjk sweep <game> --skip
scripts,render`, 2026-10-18), no module worse in any count: TSL from 53
escapable modules (251 regions on foot, 1386 by a plain jump, 495 000
leaks into the void) to 21 (0, 125, 7 800); K1 from 72 (392, 2205,
391 000 leaks) to 25 (0, 236, none). What is left is climbing, with no
leak: chains of jumps over drawn furniture inside the walls up onto roofs
and tall structures more than 2.5 m over the floor (TSL 901mal 29
regions, 902mal 20, 301nar 12; K1 manm26aa 54, tar_m04aa 34); the leaks
left come by force jumps (TSL 650dan, 302nar). Those counts are from
before the walls round high tops, which close most of that climbing. It writes `facts.json`, `audit.png` and `escape-*.png` maps
(edge walls light blue). Two checks of what walking keeps: the column
centres on walkable walkmesh (the topmost face under the feet) reached on
foot, and those reached only by jumping though the walkmesh joins them to
a start (a navigation-mesh island a start is on: a KOTOR walker gets
there, so should we); and each door or trigger leading out, whether a
player reaches it on foot.

Cost: about a second for a room-sized module, half a minute at most (on
12 cores). Threads scan the columns and make the flood's moves ahead of
it; the flood takes their traces in its own order, so the report is the
same on any number of threads. A grid of more than 4 194 304 columns
(`Config::columns`) gets the smallest multiple of the cell that fits:
TSL 421dxn is audited at 3.5 m, K1 m12ab at 2 m, TSL 510ond, 231tel and
501ond and K1 manm26mg at 1 m (`facts.json` names the cell).

## Jedi Academy levels (`asset_ja::level_collision`)

A Jedi Academy level (`fmt_ja::bsp`) keeps its own collision, so nothing is
worked out from what is drawn, as it is for a KOTOR area.

- **Brushes.** The level stores each solid as the planes that bound it.
  The level builder takes a solid as corners, faces and edges, so each
  brush is worked back into them. A brush whose shader is solid is level
  geometry. A brush whose shader is the player clip blocks players and
  creatures only. Brushes of water, fog and triggers are left out.
- **Curved surfaces.** The level stores no brush for a curved surface.
  Each triangle the surface is drawn with becomes a thin solid.
- **Doors** (`asset_ja::movers`). A door's brushes belong to the door,
  as a KOTOR door's walkmesh does. They are solid where the door is
  closed while it is closed, and solid where it has moved to once it is
  open. In play a door is a module's door: a character opens it with the
  use key, from within reach, and it stays open. Doors of one `team` move
  as one. Jedi Academy's own doors open by themselves as a character
  comes near, which kjk's door rules have no way to do.
- **Lifts and other moving parts** are solid where they rest. kjk's
  movement has no ground that moves, so a lift does not carry anyone.
- **The floor.** The navigation mesh is baked from the world's drawn flat
  and curved surfaces that face up. The level's compiler has already cut
  those where walls stand on them. Two steps of a stair meet as edges
  along one line, which the mesh joins up to a step's height apart
  (`NavMesh::build_stepped`).
- **Terrain drawn as loose triangles.** Some shaders tell the level's
  compiler to draw a surface as triangles of any shape. Hoth's
  snow and rock are drawn so, and their collision is the brushes they
  were made from. Such a triangle that faces up is floor where a solid
  brush lies within 10 cm under or over its middle. A model the compiler
  put into the level has no brush under its top, so it stays out. On Hoth
  2 this put 499 of its 532 waypoints on the mesh, up from 169, and 200 in
  one piece, up from 31. t1_sour and kor1 did not change.
- **The ground underfoot.** The level's compiler keeps the material that
  each shader names as a number in its surface flags, and kjk's
  footsteps sound by it (`level_collision::ground_of`). Hoth's snow is
  14, its rock 23, solid metal 3 and hollow metal 4. A brush takes the
  ground of its side that faces up the most. A shader with no material,
  as most are, steps as stone.
- **Floors that meet without sharing an edge** (`NavMesh::bridge`). The
  compiler does not cut a floor where a detail brush, such as a stair,
  stands on it. So a stair's lowest edge lies on the floor, and the floor
  runs on under it. A level also draws some places twice, such as a
  step's tread with a slope over it, and the two share their edges on the
  same side. The mesh joins an edge that rests on another face, and two
  edges that lie side by side up to 30 cm apart, each at most a step apart
  in height, where a standing body steps across. An edge counts as open
  when no face lies on its other side. KOTOR's meshes are baked as before.

`kjk play --stage ja:t1_sour` walks a level, and `--at X,Y,Z,FACING`
arrives elsewhere in it. `kjk collision ja t1_sour` tests the collision and
floor against the level's own start points and waypoints, which its makers
put where characters stand. For one level it also says where the mesh's
pieces come close, and how each piece that holds waypoints sits against
the main one: within a step, above or below it, or further away, with any
lift or door beside. It writes `mesh.json` beside `facts.json`, which
`tools/nav-picture.py` draws as seen from above, each piece in its own
colour:

```bash
kjk collision ja t1_sour
python tools/nav-picture.py kjk-artifacts/runs/<run>/mesh.json nav.png --box 94,-96,108,-70
```

In `t1_sour` 410 of the 456 waypoints are in one piece of the mesh. In
`kor1` it is 74 of 255, and in `vjun2` 77 of 274. The pieces left are
joined in the game by lifts, elevators that scripts move, and jumps, which
the mesh does not join.

## Commands
```bash
kjk collision build k1 end_m01aa        # what went in; `all`: every module
kjk collision ja t1_sour                # a Jedi Academy level's collision and floor, tested against its starts and waypoints; `all`: every level
kjk collision probes [k1 end_m01aa]     # known answers, differentials, cost (collision::probes, collision_odyssey::probes)
kjk collision trace k1 end_m01aa 15,20,0 15,30,0 [--shape capsule]
    [--doors openable|closed|all] [--repeat dx,dy,dz,N] [--no-clip|--clip F]
kjk [--profile FILE] collision audit k1 end_m01aa [--cell 0.25] [--seeds walkmesh] [--zoom x,y,r]
```

Passing `--profile FILE` to `kjk collision audit` opens the install through the profile's mod layers, including collision boxes, solid props, and solid panels from `areas/<module>.toml` and new maps from `maps/<module>.toml`. kjk Studio's Audit button invokes `kjk --profile <temp-profile> collision audit` this way.

## Render-mesh slopes at wall feet (the low ones left out)
The floor clutter rule (above) now leaves out the trims, skirts and
console bases no higher than a step over the floor; what follows still
holds for those that rise higher. KOTOR's own movement walks the
walkmesh only, so its rooms are full of trims, skirts and console bases
that nothing ever collided with. JA's movement meets them as real
surfaces:
- anything flatter than 45.6° (normal z above 0.7) is walkable to JA, so the
  player steps onto a 40° trim (render mesh, material 0) at a wall's foot;
- the steeper face above it then turns the push into an upward shove in
  the slide move: backing into a wall on the Endar Spire (`kjk move run
  --stage end_m01aa`, 18.56 s) pops the player 3 units up, then jitters in
  0.1-unit hops of 30–40 ms.

Considered and deferred by the owner (2026-09-30): colliding near the floor
with the walkmesh's boundary as vertical walls, and the room meshes only
higher up. It would remove the snags but restrict mobility (fewer perches;
consoles and furniture unreachable unless walkmeshed), so it is not done
lightly. Revisit if these snags keep showing up in play; smaller options
are clip brushes over the worst spots (`data/clip`) or treating
render-only surfaces near a walkmesh as unwalkable.
