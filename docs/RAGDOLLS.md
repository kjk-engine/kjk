# Ragdolls (`ragdoll`, `game::ragdolls`)

Every character's death is an active ragdoll, view-side only: the sim's
corpse (origin, hits, snapshots) never moves with it, so it need not be
deterministic and costs the sim nothing. Rapier, 120 steps a second.

## The body (`ragdoll::Template`, fitted once per body model)
- Humanoids by `humanoid::PLAN`: 14 capsules (pelvis, belly, chest, head,
  upper arms, forearms with the hand, thighs, shins, feet), each body's
  frame its node's, radii fitted to the skin (65% of its vertices inside).
  A body whose head is a model of its own (appearance model type B: the
  commoners, the Republic's soldiers, the player's bodies) has no `neck_g`
  or `head_g`: its `headhook` stands in for both (`Plan::stand_ins`), the
  head model hung there going with the head part. `kjk clips k1` counts
  how every creature's body lies when dead (ragdoll or not and why, its
  dying and dead clips, the bodies left standing): K1 1073 of 1074
  humanoids fall.
- Beasts and droids are fitted from their mesh alone (`Template::auto`).
  Every node that carries a real piece of mesh becomes a body. A flesh
  creature has at most 28 bodies, and a metal one at most 16. A flesh body
  is a capsule. A metal body is a box that covers all its vertices,
  because a capsule would let it roll.
- A node's piece is its own mesh and all the mesh that hangs below it,
  down to the next node that is a body. The largest pieces become bodies
  first. A forearm therefore comes before a tongue, and a paw with its
  claws comes before an eyelid.
- The root is the body with the most body below it. That is its own
  solid's volume plus the volume of every body below it.
- A body hangs on the nearest body above it in the skeleton. The joint is
  where its node hangs on its parent node.
- Some bodies have no body above them. Such a body hangs on the body,
  among those already hung, that its skin shares most with. Two skins
  share a vertex when the nodes of both bodies move it. The joint is at
  the middle of the shared vertices. The body that shares most with a
  hung body is hung next.
- A skin that shares no vertex with a hung body, such as a droid's rigid
  plates, hangs on the body its skin comes closest to. The joint is where
  the two skins meet. That is the middle of the hanging piece's vertices
  that lie within half its thickness of the closest point.
- A node can rest farther from its skin than its piece is long. Such a
  body hangs where its skin meets its neighbour's skin. It is drawn moved
  to that place, and not only turned about its node.
- A node that carries mesh but has no body at or above it rides on the
  body its skin shares most with (`Template::riders`). It keeps the
  place it has on that body at rest. Its skin counts as part of that
  body's piece, so a lower leg's capsule reaches down to the floor.
- A capsule's radius is at most 2 m. Only the four largest beasts have a
  part with a radius over 0.6 m. They are the krayt dragon, the rancor,
  the bantha and the firaxan shark. The largest radius is 1.98 m, on the
  krayt dragon's chest.
- The krayt dragon's skeleton is shaped like a star. Its paws, its upper
  legs, its forearms, its back and its tail all hang on one node that
  carries no mesh. When that node was the root, the dragon's paws became
  one stick, its back hung from that stick 4 m up, and its corpse folded
  into a heap (issue 558). Its root is now its chest. Each leg hangs on
  the chest, from the upper leg through the forearm to the paw, and each
  joint is at the seam of the skin. Hanging each body on the nearest
  capsule did not work. It hung the dragon's left front leg on its neck,
  because the chest's capsule does not reach its wide shoulders, and that
  leg stood propped on its paw.
- The bantha's skeleton is also a star, and its head is the only real
  tree in it. Counting vertices below each node made the head the root,
  so ten tonnes of body hung on the jaw. The head tossed about as the body
  fell, and the bodies took 23 s to come to rest.
- The bantha's skin is shared loosely between bones. A knee's vertices
  are half on each leg bone, and two vertices of the right leg are mostly
  on the left leg. Hanging on the closest skin hung its right lower leg on
  its left upper leg. Hanging on the most shared skin hangs each leg on
  its own hip.
- The bantha's horns and mane are bound to nodes that rest at its hips,
  2 m from their skin. Each horn swung on that 2 m lever. Turned about the
  hips, a horn lay on the sand as if it had been shed.
- The bantha's feet and one lower leg hang on a node that carries no mesh,
  so they had no body. They stayed where the death animation left them
  while the legs moved with the body, and the skin between them stretched
  into shards.
- Each body's inertia about any axis is at least a quarter of its inertia
  about the axis where it is largest (`world::ROUNDEST`). A long, thin
  capsule spins about its own axis far more freely than end over end. The
  krayt dragon's parts are up to 10 m long and 0.6 m across. Without this
  limit, the joint solver threw the dragon's body apart within a second of
  free fall. Changing its mass, its size or the solver's iterations did
  not help (issue 558). A limit of a sixth still let the dragon fly apart.
- A person's limb has about a sixth of its end-over-end inertia about its
  own bone. The limit of a quarter makes a person's limbs spin about their
  own bones a little less freely. The approved probes pass unchanged.
- `Material`: density, how far joints give (flesh 45° swing 30° twist,
  metal 12° and 5°), friction, bounce, and joint friction (a limp joint
  loses a share of its spin each step and holds fast below a speed; metal's
  servos lock where they stop).
- Ball joints swing in a cone centred on the limb's reach and twist within a
  limit (Rapier's up to 40° cones; ours, about the bone's own axis, beyond:
  Rapier's pushes about the parent's axis and fights a wide cone); elbows
  and knees are one-way hinges. Limbs touch other limbs, never the core.
- A ball joint whose bodies start outside its limits is eased
  (`world::eased`). Its cone is turned toward the bone by the amount the
  bodies are past the limit, and the middle of its twist is turned the
  same way. The starting pose then lies at the limits and never beyond
  them. The krayt dragon's dead clip bends its paws 60° to 100° from their
  rest on its forearms. When the solver snapped them back, it threw a leg
  8 m into the air (issue 558).
- The level: the sim's brushes around the body, solid as the snapshot's
  doors are when first taken in (`collision::Level::faces_in`; a door that
  opens later stays as it was), taken in again as it travels.
- Each body starts at its parent's joint (`world::joined`). A dead clip
  can move a node that has no body, and that left the bodies below it
  metres away from the rest (the krayt dragon's, issue 558).
- A body whose death animation still plays when its ragdoll starts can
  have its root under a floor. The whole body is then lifted until the
  root's solid rests on the highest floor between the root and the
  highest part (`World::lifted`). Only faces that point up count as a
  floor. A body met already dead is never lifted (see below).
- A part that would start behind a level face, seen from the root's
  middle, starts in front of it instead, a radius short of the face
  (`World::kept_near`). A KOTOR wall is a single face, and the sim's body
  is narrower than the arms. A creature killed against a wall can
  therefore have a hand through it. Started there, the part was held
  behind the face and the body stayed stuck in the wall (issue 416). A
  body met already dead is not moved this way either.
- The level's faces are taken in around the pelvis, in a box that
  reaches 6 m below it and 3 m above it (`game::ragdolls::GATHER`). To
  each side, the box reaches as far as the body's solids do plus 2.5 m,
  and at least 5 m. The faces are taken in again once the pelvis has
  moved 2.5 m from where they were last taken in (`REGATHER`).

## The death
- On the death frame the bodies start in the drawn pose, moving as the sim
  moved it (capped: JA flings its dead at its knockback's speed), struck by
  the killing hit at its location's part from the striker's side.
- The death animation (a humanoid's JA death, a creature's KOTOR dying clip)
  stays the target. `hold` pulls each body toward its place, less their
  sum: it shapes the body and turns it upright, never carries it, so the
  centre of mass is the animation's velocity once (the blow's push kept),
  then momentum and gravity alone. `tone`, the
  muscles, turns each body toward its pose on its parent (450 N·m at most).
  Hold goes by 60% of the animation; tone tires to 30% by its end, gone
  0.7 s after.
- A dead body is posed every frame until its death has played. That is
  10 s after the view first had it dead, or at once for a body met dead.
  It is posed
  wherever the camera is, and from its last snapshot once the sim has
  taken it away (`Cast::draw`): it lies on as its death left it, never in
  the pose it had when it went.
- A body can already be dead when the view first meets it, after a load
  or when a player joins. Its death is then taken as played. The
  snapshots do not say when it died, so it is taken to have died 10 s
  before it was met. Its bodies start limp in its dead pose
  (`World::spawn`, `settled`). They are neither lifted nor kept out of
  the level's faces. A part that starts in the ground is held there, and
  the rest of the body sags onto the floor.
- A humanoid's JA death clip is timed from that death, so a body met dead
  is drawn at the clip's last frame, lying down. A creature's dead clip
  is timed from its death in the same way. When the clip was started at
  the moment the body was met, its first frame drew the body standing. A
  Gamorrean's ragdoll began there, with its feet held in the floor, and
  sagged into a squat.
- A body let go that lies still (1 cm, 3° in 0.4 s), or has been all but
  down for 1.5 s (a cut limb's joint, held at its limit against the floor,
  can roll it on for ever), sleeps; asleep, it is neither posed nor placed
  until something wakes it. A body let go sleeps after 6 s in any case.
  Light parts hung on much heavier ones (the plates under a Czerka defense
  turret's base on Kashyyyk) can shake on the floor for ever, and each such
  body cost a physics step every frame while its wreck lay there.
- A sleeping body wakes when an awake body touches it. Two banthas that
  died on each other were each put to sleep in turn, and they woke each
  other for 20 s. Now, when a body is put to sleep, a body touching it is
  put to sleep with it when three things are true. Its muscles are fully
  let go, with no hold and no tone. It is all but down. It has been all
  but down for at least 0.5 s (`world::SLOW_FOR_TOGETHER`). The bodies
  touching those go to sleep too, and so on.
- Rapier puts bodies to sleep only together with every body they touch.
  A body that `sleep` marked before that was still moved each step, but
  without its contact with the floor, so it sank into the floor or fell out
  of the level. `lie_still` now puts such a body back where it was laid
  until Rapier puts it to sleep (the `still_asleep` probe).
- The death clips of some droids and turrets hide a part by throwing its
  node 30 m to 10 km away (`AnimationIr::thrown`: a node keyed more than
  20 m from its rest place). The ragdoll takes such a node at its rest
  place, so the body falls where the droid stood.
- A body that is still dying can stand still for a moment while its
  muscles hold it up. A sleeping body is no longer driven, and only a
  driven body with some hold wakes. Put to sleep beside a corpse, a dying
  body therefore stood for ever.
- A character alive again has its fall let go (`Ragdolls::rise`): its
  bodies leave the world and it is posed as the living are. The sim raises
  only the downed (`EffectResurrection`, `FALLING.md`), who never fall as
  ragdolls, so none does yet.
- Drawn: each part's node turned as its body is (placed too where it does
  not hang below its ragdoll parent: KOTOR's thighs); other nodes keep the
  animation's turn. Dumps: `characters.ragdolls`, `ragdoll_ms`, `falls`.

## Dismemberment (`ragdoll::cut`, `game_effects::severing`)
- A blade's killing blow cuts a part off about one time in three, as JA's
  saber cuts (our numbers): a lightsaber's, or (the owner's addition) an
  edged melee weapon's, one that slashes or pierces (a sword, a vibroblade;
  never a staff or a baton). It cuts the head, the waist (the body in half), an arm, the
  right hand (the forearm) or a leg, by the hit's location; on a body fitted
  without a plan, the part nearest where the hit landed. Which deaths cut,
  and how, is a number of the character and its killing hit's tick, so
  every client draws the same cut and the sim never knows. A hit older than
  the view's history (350 ms: a body first seen dead by a player joining)
  cuts nothing.
- The ragdoll lets the part go (`World::sever`): its joint goes, it and all
  that hangs on it go limp and touch what they were cut from. Thrown across
  the striker's line and up (thrown along it, from behind the striker, a
  limb hides behind its own body until it clears it), the way the blade went
  through it, tumbling about the blade's line; a piece over 5 kg as much
  slower as it is heavier (a head flies, half a body slumps off).
- A piece cut off near the floor is raised until none of it is under the
  floor (`clear_floor`). The solid of such a thin piece started with its
  middle under the floor, and the piece fell out of the level (the
  `low_cut` probe).
- Where and when the blade went through: the striker's blade in the
  snapshots of the 250 ms up to the hit, nearest the joint. The sim pays a
  saber's hit when the blade has left the body, up to 80 ms later; the limb
  leaves as far on as it would be since (50 ms at most).
- The meshes (`SkinnedMesh::cut`): each triangle goes with the side its
  skin leans to, each side skinned again so nothing stretches across the
  cut (the stump's weights on the limb's bones to the joint, the limb's on
  the body's to its root). The stump's slot is the nearest node above the
  cut the skin has, or the body's bone the limb's skin blends into most (a
  neck skinned beside the chest). A mesh all the limb's goes with it whole.
- Every open loop of edges at the joint, the cut's or the model's own (a
  sleeve, an armhole; two pinched through one corner each closed), is
  closed by a cap fanned from its middle, lit as the body it is cut from. A
  lightsaber's is seared, glowing at its rim whatever the light and cooling
  over 3 s to a burn (metal: hot to scorched); its
  cut puffs JA's `saber/saber_cut` and both wounds smoulder (black smoke)
  for 0.9 s. A blade's is raw (metal: bare) and puffs nothing. A droid of
  rigid pieces needs no cutting: its pieces go with their nodes.
- A model hung on a node nearest the cut part (KOTOR's head, its own model
  at `headhook`, which hangs off the torso) goes with the part, its own
  wound closed, and is hung back when the world starts over.
- Every client cuts the same (the killing hit's tick): filmed with a host
  and two joined players at 100 ms round trip, all three dumped the same
  cut (`characters.falls[].cut`).
- The meshes are parted the frame the limb is let go, before the renderer
  takes the frame's new meshes (`AssetEventSystems`): a limb flying off
  under the whole mesh, for even a frame, stretches it. A world started
  over in the same scene puts the whole meshes back (`severing::uncut`).

### Dressed hero bodies

A hero body in remade equipment (`kjk_game::remade`) has the skin, the
underwear and the garments as layers of their own. The skin below the clothes
is not among the meshes, so a plain cut would show a hollow limb.

- The cut takes the full model, also when a smaller one was shown. The
  smaller models of a body that was cut are removed.
- The whole skin of the body is cut once more, beside the meshes
  (`severing::core_ends`). It is never drawn, but both ends of the wound take
  their shape from it. The wound is therefore closed below any clothes. Each
  end also carries the skin up to 12 cm from the cut (`severing::with_skin`),
  because loose cloth leaves a gap through which one sees the side of the limb.
- An outfit can have several meshes, and the outline of one sleeve can run
  through two of them. So each mesh is cut without an end
  (`ragdoll::slice::slice_open_garment`). The last mesh to be cut then closes the
  edges of all of them together (`ragdoll::slice::close_garments`). The bones of
  the limb move this common end.
- The common end covers everything inside the outer outline of the clothes. The
  turned-in part of a hem and the inner side of a lined sleeve leave no hole in
  it, because the limb goes through there.
- Garments leave out the cloth below a plate, because nobody sees it. The edge of
  a cut sleeve is therefore often open there. So the outline is found for all
  edges together (`crates/ragdoll/src/outline.rs`). The edges are split where they
  cross. An open end on the outside is joined to the nearest edge within 22 mm. A
  walk around the outside of all of them then gives the outline. It follows the
  outer side of the plate, and loose ends inside of it do not matter. This takes
  less than 1 ms for one cut.
- The edges can still leave an opening that is wider than 22 mm, for example at
  an open collar. Then the edge of the whole skin joins them, because the neck
  fills the collar. The head is a mesh of its own, so the open line of the skin at
  the neck is closed before that.
- Cloth can stand off from the body between two plates, and its cut edge is then a
  single line. The closed end is extended to this line when both of its ends are at
  most 85 mm away from the outline.
- The two sides of a coat overlap and leave a slit of up to 22 mm. The slit is
  closed when bare skin lies behind it.
- A gap stays when loose cloth stands off from the body and reaches neither rule.
  One then sees the inside of the cloth and the closed end of the body beside it.
- A cut through the whole body leaves loose pieces that are near to each other,
  such as the trunk and a hand that hangs beside it. Their outlines often cross.
  One end for both would stretch between them when they fall apart. So the end of
  the skin is cut with a straight line where its outline changes from one piece to
  another one, or from the trunk to a forearm or a lower leg
  (`ragdoll::slice::cut_apart`).
- No line divides a sleeve that hangs in front of the trunk. In such a cut, each
  loose piece therefore gets the ends of its own clothes and its own skin, and
  the ends of two pieces may overlap (`ragdoll::slice::piece_ends`). The edges of
  one piece are triangulated. Then every triangle that the open air reaches is
  taken away (`crates/ragdoll/src/enclosed.rs`). An edge stops the air, and so
  does a gap of up to 22 mm. The gap may be 85 mm wide where a sheet ends, because
  a plate stands off from the body. Between an arm and the trunk it is only 2 mm.
  This takes about 3 ms for one cut, on one of the threads that make the slices.
- A sheet that tears between two loose pieces is open there. A straight line
  closes both parts of it.
- An outline can touch itself. When the filling with triangles then finds no free
  corner, it takes the flattest one (`ragdoll::slice::ear_clip_2d`). A large one
  made a sheet across the open air between the arm and the hip.
- The plane also divides a mesh whose own bones are all on one side, because the
  skin inside of it is divided there too. Otherwise one half would keep both legs
  of the trousers, and the other half would have a leg without trousers.
- The ragdoll falls apart by its parts, but skin and clothes are one surface. A
  cut can leave skin on a side where none of its bones has a body, for example a
  slab of the back whose spine is on the other side. So the whole skin decides.
  It is split into the pieces that still hang together on each side, and each of
  them follows one loose piece of the ragdoll (`ragdoll::slice::skin_pieces`).
  Clothes and closed ends follow the skin below them.
- A cut through the shoulder can take the upper arm away and leave the forearm as
  a loose piece of the ragdoll, while its skin still hangs on the trunk below the
  armpit. Then the forearm stays with the trunk, in the skin and in every garment.
- One sheet of cloth can lie on the trunk and on a sleeve. It tears between them
  when more than 10 square centimetres of it belong to another loose piece. The
  piece that a closed end follows is the one with the most length of its outline.
- A piece of skin can have no bone at all on its side. It then moves with the
  nearest bone along the skeleton, and the place only decides between equal ones
  (`ragdoll::slice::Kin`). The hand often hangs nearer to a slice of the thigh
  than the joint of the hip does.
  Every mesh of a remade body can follow every bone of the ragdoll, also when none
  of its points has a weight on it (`character_gen::dressing::offer_bones`). A mesh
  of boots and gloves would otherwise only offer the hands to a slice of a boot,
  and its closed end would follow the hip.
- A stiff plate of armor follows a helper joint, which is a mix of several bones.
  The edge of its closed end follows the same bones with the same shares
  (`ragdoll::slice::Rim::rebind`). With the largest bone alone, the end came out
  through the cloth when the trunk bent.
- A dressed body has many large meshes, and slicing them is 10 to 20 ms of
  work. The frame of the blow only notes how the body hangs and chooses the
  plane. Other threads then make the slices (`severing::Slicing`), and the next
  frame puts them in place (`severing::Cuttings`). The body is drawn whole until
  then. A body that waited for 3 frames gets its slices in any case, and that
  frame helps to make them. A plain body is still cut in the frame of the blow.
- The ragdoll of a dressed body is fitted to more than 50,000 points. The thread
  that reads the character does it, before the character appears
  (`kjk_game::body_ahead`).
- A ragdoll that starts to fall collects the walls and floors around it
  (`kjk_game::ragdolls`). The physics world keeps those that it already has.
  Several threads work out the faces of the others.
- A sword cuts one limb and leaves the rest of the body whole. A plane that
  crosses the armpit or the crotch also crosses the trunk, and the end of the
  limb would then be bent. So the cut looks for the nearest plane that crosses
  only the limb on every layer (`ragdoll::slice::plane_through_limb`). It may
  move up to 12 cm down the bone, and it may turn until it lies at a right angle
  to the bone. A move of 1 cm counts as much as a turn of 10 degrees. A suit
  with a low armpit needed 7 cm in a test, and a cut through the forearm needs
  no move. The ragdoll itself is still split at the plane of the sword. A cut
  that takes the head keeps the plane of the sword too.
- Sometimes no such plane exists, for example in a robe whose skirt hangs on
  both legs. The plane that gives the most layers a flat end is used then. On
  the other layers the cut leaves the plane, and it follows the line where the
  bones of the limb stop moving the cloth more than the rest of the body does
  (`ragdoll::slice::scope_of`). Both lines go right through the triangles, so
  the border is smooth and closed.
- The end of the limb lies 0.3 mm above the common end of the clothes. The end of
  the clothes is flat. The end of the limb has a raised rim and small bumps.
- Heavy armor is no closed body, because its cloth is left out below the plates.
  A plane therefore meets 10 to 15 separate lines on it. The common end covers
  what all of these lines enclose together, so the dark end of the armor has no
  gaps between a plate and the cloth. A model that is no garment, such as an
  original suit of armor, has its lines joined to closed outlines first
  (`ragdoll::slice::common_outlines`).
- The end of a garment has its own look (`odyssey_wound.wesl`, the kinds 4 and
  5). The metal map of the outfit says for each point of the edge whether it is
  metal, and the end takes this from the nearest point. The edge of a
  lightsaber's cut glows longer on metal than on cloth.

## Filming deaths
`kjk play --aim TAG` turns the scripted player's view each tick to the
chest of the nearest creature with that tag (the living first, then the
body): scripted fights hit, and the camera stays on the fall. Approved
test: `ragdoll_physics` (docs/TESTS.md).

## Seeing the loose parts (`game::loose_view`)

`kjk view` and `kjk rig` can draw the capsules and the loose bones of a
body over it, so that a person can check them by eye. The flags are the
same in both. They draw over the first model of the scene, which is the
body.

- `--capsules` draws the 14 capsules of `Template::fit` as wire frames.
  Each capsule is fixed to its node, so it follows the animated skeleton
  every frame. The right arm is cyan, the left arm blue, the right leg
  yellow, the left leg orange, the head pink and the trunk white.
- `--ghost 0.4` draws the body's surfaces at that opacity and a little
  brighter, so that the capsules and bones can be seen through a robe.
  `--ghost 0` hides the body.
- `--marks` puts a red dot on each garment vertex that starts inside a
  capsule when the body stands at rest. The dots move with the vertices.
  A garment vertex is one that a loose bone of the finder moves most, or
  one in the
  `legs` mesh of KOTOR 1's Jedi robes (`pmbj…`, `pfbj…`), which holds the
  whole robe. The run's log and its dump (`loose_view`) give the counts
  and the depth of the deepest vertex.
- `--bones` draws the points that the loose bone finder gives the body
  (see "The loose bones" below). Each point is joined to its parent by a
  line, and the root is joined to the node it hangs from. A joint has a
  large square and a tip a small one. The colour gives the kind of
  garment. It is orange for a cape, cyan for a robe skirt, green for a
  flap, pink for a hood, violet for a sleeve and white for the rest. The
  links between neighbouring chains are thin grey lines. The run's log
  lists the trees and the links.
- `--sim` moves the body's robe skirts and capes with the robe and cape
  solver, as the game does (see "Robes and capes in play" below). It uses
  the loose bone finder, its physics values and the clips of the model's
  supermodel chain. The solver collides with the body's capsules and a
  floor at the model's feet. It follows the clip's time, so a `record`
  gives the same robe every run. The run's log names the bones it moves,
  and its dump (`loose_sim`) gives the substeps, the resets and the
  solver's milliseconds per frame.
- The camera orbits the body and follows its pelvis. The left mouse button
  turns it and the wheel zooms. `--angle` sets the first angle in degrees
  from the front, `--zoom` sets how much closer than the whole-body
  framing it starts, and a `camera` command in `--cmds` takes the camera
  from it.

`kjk rig` takes `--game tsl` for KOTOR 2 bodies and `--head none` for a
body that has a head of its own, such as Malak's. `kjk view` takes
`--clip NAME` to play one clip of the model in a loop, `--clip-from
MODEL` when another model holds the clip (a cutscene's stunt model holds
the clips of a character that another model draws), and `--slow 0.4` to
play it at 40% of its speed. A `record` command steps held time, so a slow
clip records slowly too.

The capsules are only fitted to humanoid skeletons. `--marks` and
`--capsules` do nothing for a beast or a droid, and say so in the log.

## The loose bones (`asset_ja::loose`)

A loose bone is a bone that exists only to move a garment, such as a robe
skirt, a cape, a hood, a sleeve or a flap. The robe and cape physics of
https://github.com/kjk-engine/roadmap/issues/5 moves these bones and
nothing else. `asset_ja::loose::rig` finds them in a model and turns them
into points for the solver. The approved test `loose_bones` lists them for
every model of both games.

### The rule

A node is a loose bone when the model passes the humanoid test, when the
node is not one of the nodes that the Jedi Academy retarget moves, and when
it carries garment vertices. Carrying means that a skin weights at least one
vertex 0.25 or more to it, or that the node is a rigid mesh in a chain of
rigid meshes. No mapped node may lie below it. The first mapped node above
it is its anchor. The loose bones form trees, and the anchor decides which
trees are kept.

- A tree on the trunk (the pelvis, the belly or the upper chest) needs at
  least two bones. Every garment on the trunk in both games has 2 to 27
  bones. The only bone that hangs alone from the trunk is `breastbone`,
  which moves the chest's own skin in 10 KOTOR 1 and 29 KOTOR 2 bodies.
- A tree on a collar, a bicep, a forearm, a thigh or a shin is always kept.
  These are the sleeves, Revan's robe sides, Bastila's thigh flaps and the
  Mandalorian's shoulder plates.
- A tree on the neck or the head is kept only when its root is a hood bone
  of a reviewed list (`HOODS`). The data cannot tell a hood from the face,
  because both hang from the head and move skin that the head also moves.
  The list holds Revan's `hood_g`, `hoodl_g` and `hoodr_g`, and the
  `lhood_g`, `mhood_g` and `rhood_g` of Kreia and the Handmaiden.
- A tree on a hand or a foot is never kept. The fingers and toes hang
  there.

One model is left out by name (`NOT_BODIES`). `pmbtest` is a test body
left in both games, and its `lforearm` is a second forearm bone.

The rule leaves out these parts on purpose.

- The face bones of head models, the Rodian's antennae and the Trandoshan's
  eyelids. They are body parts.
- The Jawa's `toque_g`. It is the point of the Jawa's hood, so it is a
  garment in the story, but it moves the vertices that make the Jawa's whole
  visible head. It must follow the head, so it stays out.
- The garments of skeletons that fail the humanoid test: the flaps of the
  Rakata and the Ithorian. They need a skeleton map of their own.
- A rigid mesh that hangs alone, or one that hangs from a skinned bone,
  such as Talia's `frontflappiece`. It rides on its parent.
- The KOTOR 1 Jedi robes. Their skirts are part of the legs mesh and have
  no bones.

### Kinds of garment

The kind comes from the anchor and the shape of the tree. A tree on the
head is a hood, and a tree on a forearm is a sleeve. A tree on a collar or
a bicep is "other", which is the Mandalorian's armour. A tree on a thigh or
a shin is a flap. A tree on the upper chest is a cape when its longest
chain is at least 0.5 m long, and a flap otherwise. A tree on the pelvis or
the belly is a robe skirt when the model has two or more such trees, and a
flap otherwise.

### Points and links

Each loose bone gives a point at its joint. Each last bone also gives a tip
point. A chain's tip continues the chain's last segment. The tip of a bone
that hangs alone points at the middle of the vertices it carries. The tip's
length is the distance to the farthest vertex that the bone carries with a
weight of 0.5 or more. It is longer when a vertex of weight 0.25 or more
reaches farther along the tip's direction. It is held between 5 cm and
60 cm. The skin's own inverse bind matrices are used, never the rest pose's.
The root of each tree is pinned to its animated parent.

Two strands (a strand is the path from a root to one tip) of the same kind
are linked when they share a root, when at least 10 vertices are weighted
0.2 or more to both, or when they hang close together on the same side of
the pelvis. The children of a bone with several children are also linked,
so that the branch keeps its spread. A robe skirt strand that none of these
rules links is linked to the strand next to it on each side around the
pelvis, when that strand hangs at most 150 degrees away. The front piece of
a KOTOR 2 robe shares no skin with the back chains, and its neighbours on
each side hang 113 to 129 degrees from it, so it is linked to them. A front
piece and a back piece with nothing between them, as on `pfbl` and Talia's
body, hang about 180 degrees apart, across the legs, and stay unlinked.

### Physics values

The games' bones carry no physics values. Each kind of garment has one set
of defaults (`asset_ja::loose::physics::DEFAULTS`), and the model's data
adjusts them for each point. All the numbers to tune are in that file. They
are starting values, to be tuned by watching the `robe_acrobatics` bench
scene.

A cape is the freest kind. It may swing the farthest and feels the most
of a spin or a flip. A robe skirt is a little calmer, so that its hem does
not wrap over the head in a flip. A flap and a sleeve are calmer still. A
hood is the stiffest cloth, so it stays on the head during a flip. Armour,
such as the Mandalorian's shoulder plates, barely moves. The doc comment
of `DEFAULTS` gives the reason for each value. The approved test
`loose_bones` checks that a hood is held at least 5 times tighter than a
cape.

A robe skirt's target and a cape's target do not hang in the rest pose.
Each free point's bone is turned part of the way from its rest pose toward
straight down: 60% of the way on a robe skirt and 50% on a cape. The rest
pose holds a KOTOR 2 robe's back chains 31 to 33 degrees back from straight
down, which looked like a stiff A-line. The turned target leaves them about
13 degrees back, and the legs' capsules hold the robe off the legs. In a
handstand the target then falls part of the way toward the head. A robe
skirt has a damping of 6 per second and a cape of 4, which gives both a
damping ratio of about 0.3. A swing dies out in about half a second.

The data adjusts the defaults in four ways.

- A point may stray from its target pose by the kind's share of its rest
  distance from the root along the chain, up to the kind's limit. A hem
  point strays far, and a point near the shoulder does not. A robe skirt's
  and a cape's points may stray 1.4 times that distance, so a hem can
  swing a quarter turn away from its target in a flip or a spin.
- The bending and the pull to the target are 4 times stiffer at the root
  than at the tips. They soften along the chain.
- A point that carries more skin than the mean point of its tree is
  heavier, so it moves less freely. Its freedom, which is its inverse mass,
  is held between 0.5 and 1.
- The old hand-keyed clips show how far the artists let each part move. For
  each bone, the finder takes the largest turn from the hang pose in each clip
  that keys it, and then the median over those clips. A point may stray at
  least as far as those turns move it, up to the kind's limit. The KOTOR 2
  robe bones turn 40 to 70 degrees in a typical clip, Revan's cape 19 to 29
  degrees, and the KOTOR 1 cutscene capes 5 to 15 degrees.

## Robes and capes (`loose`)

The crate `loose` moves robe skirts, capes and other loose parts, for
https://github.com/kjk-engine/roadmap/issues/5. It runs in the view only,
like the ragdolls. The game runs it on robe skirts and capes (see "Robes
and capes in play" below), and so does the viewers' `--sim` option.

- The solver moves points with XPBD. A point is the joint of a loose bone,
  or the tip after the last bone of a chain. The points form trees, not
  only chains, because KOTOR 1 Malak's cape forks. Each root is pinned to
  the animated node it hangs on.
- Its input is a `Rig`, made once per body model. Each point names its
  skeleton node, or the joint it is the tip of. Each point has its own
  values. They are its freedom (its inverse mass), its maximum distance
  from its target pose, its stretch and bend compliance, an optional pull
  toward its target, its damping, its inertia, the garment's thickness
  around it, and the nodes its skin reaches. The rig also lists links
  between points of neighbouring chains.
- The solver also takes the skeleton at rest, and the body's capsules.
  Each frame it takes the game time, the model's place in the world and
  each node's animated frame. It walks the skeleton itself and gives back
  the new turns of the loose bones.
- Each point is kept at its rest length from its parent, near its rest
  distance from its grandparent (the bend), within its tether to the
  pinned root above it, and within its maximum distance of its target. Two
  children of one point keep their rest distance, so that one turn of
  their bone can aim at both.
- The solve happens in the space of the pelvis, the skeleton's anchor. A
  point feels only a share of the pelvis's movement through the world, set
  by its inertia. Each substep limits how far that movement can move a
  point (5 cm) and turn it (15 degrees). A pelvis that moves more than 5 m
  in one frame has teleported, and every point goes back to its target
  pose. The pelvis is the anchor because a Jedi Academy move keeps the
  facing in the bones, not in the node the cast places in the world. Solved
  in that node's space, the points felt a whole spin at about 900 degrees a
  second. When a KOTOR clip took over, that node turned 160 to 165 degrees
  in one frame while the bones turned back, and the robe swung round the
  body. The pelvis turns the same way in the world in both cases.
- The solver steps by the game time it is given. A frame takes as many
  substeps as 240 a second need, at least one and at most 32, and they
  share the frame's time evenly. A frame of 1/60 s therefore takes 4
  substeps of 1/240 s. A point's speed is its move over the substep
  before, scaled to the next one's length. Two recordings of the same scene
  give the same robe. One pass over the constraints is made in each
  substep. The constraints keep no multiplier between passes, so a second
  pass would stiffen them without saying so.
- After the solve, each bone turns to point at its child's solved place,
  from the top of each tree down. A bone with several children aims at all
  of them at once. It keeps the twist the animation gave it, and its
  translation does not change.
- The body is the 14 capsules of `Template::fit`, posed every frame from
  the animated skeleton and moved evenly across the substeps. Each point
  meets every part of the body. A skirt thrown over the head in a flip
  passed through the head when the points met only the parts near the
  robe's waist.
- A point that a capsule, a backstop or the floor pushes out keeps none of
  its speed out of that surface beyond the surface's own speed. A push of
  15 cm in one substep would otherwise leave it a false speed of 36 m/s.
  Its speed along the surface, against the surface's own, loses at most
  0.3 times the depth of the push in a substep, so a moving leg carries
  the cloth that rests on it. The friction does not depend on the rate of
  the substeps. A point that the first pass over its capsules moved goes
  over them a second time, so that a point pushed from one leg into the
  other comes out of both. The damping is exponential in the substep's
  length.
- Each point keeps from a capsule's axis the capsule's radius plus the
  garment's thickness, or its rest distance from the axis less 0.5 cm,
  whichever is smaller. A point that starts inside a capsule therefore
  stays where it started.
- The bones between the points meet the same capsules, each with a radius
  found the same way from its rest place. Without this, two points can
  stay outside a leg while the bone between them cuts through it. In the
  probes, a cape that wrapped round the trunk in a flip stayed locked with
  one bone stretched to twice its length. Neither end of a bone moves
  farther than the depth of the contact. A contact next to a pinned root
  once threw the free end by the depth divided by its tiny share of the
  bone, up to 130 m in one substep. Such a contact is now only partly
  cleared, and the free point's own capsule test does the rest.
- A point that hangs from a pinned root ends each substep at its bone's
  length from the root, so a push from a capsule only turns its bone. It is
  pushed out and put back at its length up to three more times, so it ends
  outside a capsule next to the root.
- Each free point keeps at least half its rest distance from the bones of
  every other tree of its garment. The trees of a garment are those that
  links join, directly or through other trees. A point keeps away only from
  the bones beside it, at most 1.5 times as far at rest as that tree's
  nearest bone. Without this, two chains of a robe passed through each
  other, and an upside down robe gathered its hem into one point. The test
  is made once a frame, in the frame's last substep. Two chains cannot pass
  through each other in one frame, and in every substep the test doubled
  the solver's time on a robe of 10 chains.
- The pelvis, the belly and the chest are a backstop. A point more than
  half a radius deep in one of them, on the far side from its target, is
  put back on its target's side. A point that a fast move took into the
  body is therefore never pushed out through the wrong side. A backstop
  that kept every point on its target's side of the trunk held an upside
  down cape up against the body, so the backstop acts only on points deep
  inside.
- The floor is a plane at a height in the world. Walls are not tested.
- A free point moves at most 8 cm in one substep. This stops it passing
  through a thin capsule in a fast kick. The tethers and the maximum
  distance come after this limit, so a point outside either comes back at
  once. When the limit came last, a point that was outside crawled back at
  8 cm a substep and held a panel of the robe out for seconds.

The approved test `loose_parts` runs the solver through a spin, a flip,
hanging upside down, a hard stop and a teleport, on a chain and on a tree,
and checks kicks and swings through capsules. Four more probes hold the
faults that once left a robe flared or bunched in play. A capsule over a
pinned root must not throw the point below it. A point outside its maximum
distance must come back within one substep. A turn of the placed node that
the bones undo must not swing the points. A spin of the trunk inside a
still skeleton must be felt only by the inertia share. A probe checks that
a target with a hang of 1 hangs straight down under a leaning body. Three
probes hang a skirt of eight linked chains around the legs while a leg
kicks through it, while the body hangs upside down and while it flips. No
two points of different chains may come nearer than 35% of their rest
distance. The test prints the cost of one body of 32 points.

## Robes and capes in play (`game::loose_parts`)

The game moves the robe skirts and capes of every body it poses with the
solver above. This is step L5 of
https://github.com/kjk-engine/roadmap/issues/5. Hoods, sleeves, flaps and
armour still play their clips' keys. The kinds the solver moves are listed
in one place, `SIMULATED`.

- The loose bone finder reads each body model once, when the model is
  loaded, with every clip of the model's supermodel chain. Every body that
  wears the model therefore gets the same values, in play and in the
  viewers. The finder's trees of the moved kinds become the solver's
  input, and the finder already gives each point's values in the solver's
  terms.
- The solver works on top of the models and never changes a model or a
  clip as they are read. The clips still key the moved bones. The solver
  reads each moved bone at its rest pose under its animated parent
  instead, and that pose turned part of the way toward straight down is
  the bone's target. The solver's turns are blended over the clips' turns
  by the body's weight, so a body that the solver does not move plays its
  clips as the original game does.
- A flourish is a clip that turns a hood bone 90 degrees or more from its
  rest pose. In both games these are the clips that pull a hood up or
  down: `onhood` and `offhood` of Kreia and the Handmaiden, and four
  cutscene clips of `p_kreiaevil02`. No other clip turns a hood more than
  33 degrees. The solver does not move hoods yet, so the flourishes play
  their keys.
- The cast lists the bodies it posed this frame. One system runs after
  every system that writes bone transforms and before Bevy propagates
  them. It steps the solver of each listed body by the game time of its
  pose, and writes the new turns of the loose bones. From 8 bodies on, the
  bodies are solved in parallel. The skinning and the shadows see the new
  turns in the same frame.
- A body the cast did not pose is left alone, such as a far body or a
  corpse lying still. A falling body is posed while its ragdoll falls, so
  its robe falls with it toward its rest pose. Once the body lies still,
  the robe keeps its last shape.
- A body's points go back to their target pose when the body was not
  posed the frame before, when its model changes, when it moves more than
  5 m in one frame, and when a cutscene cuts to its next staged line. A
  camera cut inside one staged line does not reset them.
- The floor is the walkmesh height last found under the body.
- `KJK_LOOSE=off` turns the solver off for the run, and the clips play
  their keys on every loose bone, as before. The bench reports the
  solver's time and work as `loose` (`docs/RUN.md`).
