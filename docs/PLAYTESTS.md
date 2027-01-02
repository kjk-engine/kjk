# Playtests: a module played headless, end to end

`kjk playthrough` drives one player through modules goal by goal, with the
games' own scripts running everything else. It answers one question: *does
the engine let the game play as designed?* Each goal not met is a
**blocker**, with a report of what held it. This page is the working
method; the verb's flags and output are in `RUN.md`. Routes live in
`data/routes/<game>/` (`k1/endar_spire.route`, the bunks to Taris, then
`k1/taris_*.route`, `k1/dantooine.route`, `k1/tatooine.route`,
`k1/kashyyyk.route`, `k1/manaan.route`, `k1/korriban.route`,
`k1/leviathan.route`, `k1/unknown_world*.route`, `k1/star_forge*.route`,
`tsl/prologue.route` (the Ebon Hawk to Peragus, one marked stand-in),
`tsl/planets.route` (each later planet's first module, cold: stand-ins
throughout), and the branches, each from the checkpoint its header names).

## Before the first run (minutes that save hours)

1. **Read a walkthrough of the area.** It tells you the intended way:
   which doors are optional, where the spikes are, which terminal opens
   what. Most dead ends come from guessing the route.
   - IGN's K1 walkthrough wiki (one page per area in play order; the
     maintainer keeps an offline copy). Its author plays a male **Scout, default
     build, Dark Side**: its picks, XP and rewards follow that path. The
     text is IGN's: read it, never copy it into routes or docs.
   - Cross-check another source for what IGN's path skips: GameBanshee's
     locations pages (numbered maps, every container, the alternatives,
     e.g. `gamebanshee.com/starwarskotor/locations/starboardsection.php`),
     or any other complete walkthrough.
   - **Other playstyles are the game too.** Where the area offers a choice,
     note each way: light and dark answers, Security vs. a terminal vs. a
     droid, a class's skills (a Soldier has no spikes where a Scoundrel
     does), a fight avoided by talking. Play one way first; then give each
     choice point a route of its own (`data/routes/<game>/<area>_<variant>.route`,
     e.g. `k1/korriban_both.route`), so
     every way is shown to work, not only IGN's.
2. **Check the area's navigation before its story.** These find the places
   where the navigation mesh and the collision disagree, which would
   otherwise surface one at a time, deep in a run:
   ```bash
   kjk collision walk k1 end_m01ab --routes 300   # walks through move_body: how many arrive
   kjk collision nav k1 end_m01ab                 # routes checked leg by leg
   ```
   Fix what they show first (engine rules, see below). Every walk gains.
3. **Look at the area.** A screenshot from a spot takes seconds:
   `kjk play --stage end_m01ab --arrive end_wp_carth01 --headless --cmds 'wait world; wait 2s; screenshot room; quit'`.

## Writing the route

A route is a text file of goals, one per line, `#` comments (the goals:
`launcher::playthrough`'s module notes, `RUN.md`). Rules that keep it working:

- **Name objects, not places.** `to wp_player01`, `use end_pod`, not
  `at 31 140`. Walks are planned on the current navigation mesh each time, so
  a route of tags survives walkmesh changes; coordinates do not.
- **Wait for outcomes, not time.** `until END_TRASK_DLG=2`, `module
  tar_m02af`, `talk`, `gone hendarsfate` (what a script checks is gone),
  `gather` (the companions caught up), a door opening. Avoid `wait Ns`
  except as a pacing choice the route's comment names.
- **Answer conversations with `pick`** before the goal that starts them
  (`pick 2,3` then `use end_comp02`). A pick is used up by every offer,
  including a lone "continue". Without picks an offer takes the first
  reply not yet taken in that conversation, else its last: hubs of
  questions are asked through and left, which shows most of a tree but
  can pick a fight (a guard's "you can't keep me out if you're dead"):
  read the tree (`kjk dialogue show`) and pick where it matters.
  `say WORDS` asks for a reply by what it says: the next offer with a
  reply holding those words takes it, offers before it answer as without
  (sturdier than a count of offers through a hub).
- **One comment per goal, saying why** (what the game expects there).
- Take what the game gives: `use` a container empties it; `equip` wears it.

## Running

```bash
kjk playthrough k1 end_m01aa route.txt --god --mighty --skill security=2
```

- `--god`: the player never drops below 1 HP. Always use it for these runs:
  without it fights decide timing, and every engine change makes the run
  flake. Balance is tested separately.
- `--skill NAME=RANK`, `--class`: a build the route needs, no more than a
  real character could have at that level (a level-up checks it).
- `--mighty`: the player's blows count ten times over, so fights end
  quickly. In KOTOR 2 each blow also counts with the greatest chance to
  hit, whatever the foe's scaled Defense. The k1 routes are written for it and Security 2 (`kjk chain`
  adds both, from `data/routes/k1/chain.flags`).
- **Checkpoints.** `save NAME` in a route writes the world as it stands
  (`kjk-artifacts/checkpoints/GAME/NAME.kjkv`, or the folder `--save-to`
  names); a run given `@NAME` (or `@PATH.kjkv`) for its module starts
  there. Save at the end of each part and before anything
  that took work to reach, and iterate on a segment from its checkpoint: it
  reruns in seconds. A save after a goal not met is refused. A save holds
  the level's digest: after an engine change to the plan, the collision or
  the save format, rerun the routes in order to remake them (the Endar
  Spire in about 40 s of wall time, Taris's in minutes).
- `--arrive TAG` and `--global NAME=N` start a module cold, for a quick
  look; the story's state is the checkpoint's.
- A run ends at its first blocked goal. `--keep-going` tries each goal
  after it too, and each blocked one spends `--goal-seconds` (90 s of
  play; a `fight` its own 900): Manaan with 30 blocked took ten minutes,
  where the whole of Taris met takes two.
- Each run also watches every scripted move (`launcher::motion`):
  `motion.txt` (and `facts.json`'s `motion`) lists a body crossing the
  floor without a moving clip (a slide), turning back and forth or
  stopping and starting (a jitter), or treading in place, with
  `KJK_MOTION_TRACE=TAG,…` writing those bodies' every step. `kjk
  dialogue motion k1 [MODULE…]` does the same over the dialogue sweep's
  runs.
- Exit 0 means every goal was met. The run folder has `facts.json` (each
  goal's play time and its wall time, `wall_ms`, so a goal's cost can be
  measured), `transcript.txt` (lines, notices, XP, Security rolls),
  `trace.txt` and `inputs.kjkr`.

## The chain

Each route starts from the checkpoint another saves, so the routes make a
tree: the main way from the Endar Spire to the Star Forge, and the
branches off it (the Sand People's war, Juhani slain, the dark ending).
`kjk chain` plays it (`RUN.md`): each route a playthrough with the
game's chain flags (`data/routes/k1/chain.flags`: `--mighty --skill
security=2`) and its header's, started as soon as the route before it has
saved its checkpoint, the branches beside the main way.

```bash
kjk chain k1                           # the whole tree, only when the owner asks
kjk chain k1 manaan                    # Manaan and all after it
kjk chain k1 manaan --alone            # Manaan alone, from its kept checkpoint
kjk chain k1 --quick                   # every route alone at once: a signal in minutes
kjk chain k1 manaan --dry-run          # each route's command, and what the cache holds
```

A route met costs seconds to a few minutes of wall time; it is the
blocked goals, the reruns and the rebuilds that cost hours. So:

- **While working on something, replay the route it touches** from its
  checkpoint (`kjk chain k1 ROUTE --alone`), not the chain.
- **Run the chain only when the owner asks for it.** A merge or a release
  is not a reason to start one. If a change can reach what every route
  meets, say in the report that it may need the chain, and from which
  route. That is a change to the sim (minds, combat, movement, scripts'
  routines), the harness (`playthrough.rs`), saves or the plan. Say so
  also when the sim hash is unchanged. The hash's run has no fights'
  minds in it (PR 92's "eyes, not chests" kept the hash and moved the
  sewers' fight).
- `--quick` proves less than the chain. Each route starts from the
  checkpoint kept from the last run that met the route before it, which
  may be an older build's.

### How a chain run works

- **It stops at the first block.** Each route ends at its first blocked
  goal and no route starts after one (`skipped` in the table: the chain
  stopped). Routes already playing finish. `--keep-going` plays every
  goal and every route whose checkpoint was saved.
- **It is its own.** The run folder (`kjk-artifacts/runs/...`) holds a
  copy of the binary every route runs (a rebuild meanwhile changes
  nothing), the routes as they were when it began, the kept checkpoints
  it starts from (`starts/`) and those its routes save (`checkpoints/`).
  A route waiting on another starts once that one's checkpoint is in this
  run's folder, as soon as it is written (a save is written whole), not
  when the route before ends; one saved in a `while` or twice waits for
  that route's end.
- **Checkpoints are kept per route met.** When a route meets all its
  goals, the checkpoints it saved replace the kept ones
  (`kjk-artifacts/checkpoints/k1`), where `--alone`, `--quick` and a
  bare `kjk playthrough k1 @NAME` start. A blocked route's checkpoints
  are not kept: they stay in the run folder (`checkpoints/`), for playing
  on from the last one before the block (`kjk playthrough k1
  @kjk-artifacts/runs/RUN/checkpoints/NAME.kjkv ...`). Per route, not per
  chain, so a fix replays the blocked route from the checkpoint the run
  just made before it.
- **Identical reruns come from the cache.** A route's outcome hangs only
  on the binary, the game's data, its start checkpoint's bytes, the
  route and its flags (an audit found
  every rerun byte-identical). The chain hashes them, keeps each route
  met or blocked with its checkpoints (`kjk-artifacts/chain-cache/k1`,
  the last three binaries'), and answers an identical rerun from there:
  `(cached)` in the table. A route edited reruns that route, and the
  routes after it only if its checkpoints came out different.
  `--no-cache` plays everything.
- A blocked route's log is in the run folder beside `facts.json`.

### Loading a phase in the window

Each game's `saves.list` (`data/routes/k1/saves.list`,
`data/routes/tsl/saves.list`) names the checkpoints that start its
phases, in story order, each with a title. After every chain run in the
main checkout, `kjk chain` writes the kept ones into the game's saves
folder as `k1-01`, `k1-02`, … and `tsl-01`, … (titled `K1-03 Taris: the
Undercity`), so a phase is one Load away:

```bash
kjk chain k1                 # plays (or takes from the cache) and writes k1-01 … k1-19
kjk --load k1-11             # the window, opened on Tatooine
```

They sit beside the owner's own saves (numbered ids, untouched) on the
Load screen. A number whose checkpoint the chain has not kept (its route
never met) keeps the save it had. A run in a worktree writes none, as its
binary is not the one the owner plays, unless given `--saves`. A save
made with other level data than the build's loads re-stamped with the
build's (a `save-migrate` line in the log); a checkpoint the chain itself
loads is still refused unless `--stale`: run the chain again on the new
build. TSL's `cold` saves come from `tsl/planets.route`, whose
`goto`s stand in for the story between Peragus and each planet: the
area plays, its story's earlier state is missing.

### Running the chain (rules for agents)

- **Start a chain only when the owner asks for one.** The rule is in
  `AGENTS.md`, "Chains". It covers the chain from one route onwards,
  `--quick` and `--coop` too. The rest of this list is for a chain that
  the owner has asked for.
- **Never rerun a blocked route or chain on an unchanged build.** It
  blocks the same way, byte for byte. Fix the rule, rebuild, then replay
  that route from its checkpoint (`kjk chain k1 ROUTE --alone`). Once it
  meets, report it, and ask the owner before the chain goes on from it
  (`kjk chain k1 ROUTE`).
- **Run long chains in the background** and wait for the completion
  notice: no `sleep`/poll loops, and no foreground command with a timeout
  over 10 minutes (the Bash tool's cap kills it, whatever is asked).
- **Never two chains on one machine at once**, across worktrees too: each
  costs the other up to 30% of its wall time.
- Use the chain's defaults (stop at the first block, the chain flags, the
  cache); they need no remembering.

## Reading a BLOCKED goal

The report says what held it. Sort it into one of these:

| looks like | is | where to look |
|---|---|---|
| a conversation paused, a queue with work in it (`#219 … is on Move …`) | a scene waiting on someone | that creature's queue line: its mind, walker, route |
| `no way there … on the straight way: Door … locked, DC 28` | a door the route did not open | the walkthrough; `unlock TAG [SPIKE]`, `bash TAG`, a terminal, a script |
| `stalled N times`, the player high off the floor | navigation: the mesh sends a body where collision stops it | `kjk collision trace` (below) |
| `no object tagged …` after a module change | the route's goal is for the last module | the route |
| gaps, faults, missing scripts in the summary | an engine routine not bound or failing | `SCRIPTS.md`, `kjk script coverage` |
| `the crosshair picks TAG neither from (x, y, z) nor from any floor round it: a player cannot click it` | the object can be used, but a player's crosshair lands on it neither from where the walk stood nor from any floor within 8 m a way leads to (`playthrough/aim.rs`), so in the window E does nothing (Peragus' consoles, 2026-11-05) | `sim::target::pick`: its pick volume (`candidates`, `hung`) and line of sight (`seen`) |

Tools for the second look:

- `kjk dialogue show k1 MODULE DLG`: the tree, its scripts and conditions.
- `kjk script dis k1 SCRIPT --module MODULE`: what a script calls.
- `kjk collision trace k1 MODULE x,y,z x,y,z [--shape point]`: a box
  starting `START SOLID` is a body that does not fit there. A grid of these
  maps a stuck spot in a minute; a downward point trace gives the floor's
  material (`Nonwalk`, `Metal`).
- `trace.txt` holds the scripts' first 4000 lines and their last 100 000
  (`TRACE_LINES`, `TRACE_TAIL`). For a moment deep in a route, play a
  copy of the route that ends just after it, from the checkpoint before.
- **Bisect** with a worktree per commit (`git worktree add --detach`, its
  build folder seeded), the routes played in order from the Endar Spire
  (a commit before `kjk chain` has none). Each commit's chain makes its
  own checkpoints; never mix checkpoints and binaries across commits
  when judging which one broke.
- A recording made in a module is not drawn yet (`kjk play --replay`); use
  `--stage --arrive` screenshots instead.

## Fixing what it finds

- **An engine rule for every module, never module code** (the owner's rule).
  A fix that names a tag, a module or a scene is wrong.
- Match the reference or the game's data. Mark what is a guess `[verify]`.
- Navigation and collision fixes: compare `kjk collision walk` (300 walks)
  on several modules before and after, from a clean build of the base
  (`git worktree add`, its build folder seeded as `BUILD.md` says). No
  module may lose.
- Gate before committing: fmt, clippy, approved tests against the pinned
  `bumps/SIM_HASH` (`TESTS.md`). The sim hash moves only for a change on purpose.
- Log every blocker and its fate.

## Keeping the chain robust

A route is played anew by every build, and any change to the sim shifts
its fights by seconds: who falls first, where a blow throws a body, which
step a goal ends on. A chain that holds only for one timing breaks at the
next merge. Every block since the chain first ran to both endings came
from a rule that held for one timing and not the next:

| blocked | the timing that met it | the rule fixed |
|---|---|---|
| sewers, `to tar04_gamraidleader@2` | the leader fell before the player reached it, and the other after | a `to` whose target fell walks to where it lay, and re-plans when that place moves (`playthrough`) |
| Manaan, `use man27_flowA` | a walk's use key, pressed for a pressure door, met the flow button beside it; the goal's own press then used the button again, sending the water on twice | a held use acts once, a click with it the same use (`motion_flags::USE_SPENT`, `world::interact`); the harness's key is pressed only for what it would act on (below) |
| Manaan after the holster merge, `use man27_h2o02` | the walk to the flow room's button pressed for a pressure door, and the key met the next room's button (`man27_button04`, beside it), not the goal's: the water went on twice. The guard of the row above covered only the goal's own target | every press of the harness's use key, a walk's for a door or a goal's own, is made only where the sim's own pick (`SimWorld::key_use`, the step's `interact` uses the same) names what it is pressed for; else the key is not pressed (a goal's click still uses its target) |
| Dantooine's ruins, `use man15_door03` | the guard droids, not met during the death seal's door this time, came at the player after it; the fight back walked to where a strafing droid had been, planned again only 3.5 m on, and the blade never came within reach | every chase of a foe plans again as the fight goal's does, a blade's 1 m on (`chase_replan_m`) |
| Manaan's Hrakert station, `use ComputerPanel` | with the chase planned again 1 m on (the row above), the walk up to the heavy sentry droid never stalled against its wide body, 1.7 m off; a blade struck within 1.6 m of a foe's middle only | a blade's reach is measured to the foe's body: `STRIKE_M` plus however much wider than a humanoid's its `appearance.2da` personal space is (`strike_m`) |
| Tatooine, the Sand People's territory | a goal met at a run beside the map's edge; the slide carried the party out | the exit guard brakes a body whose slide ends in an exit it is not to take (`exit_ahead`) |
| Korriban, `use k39_plc_pillcomp` (no final test: one prestige short) | the valley's beasts, spawned during the door console, reached Mekel while the route stood waiting for his word, and killed him | the route fights them first, as a player defends the student the story needs (`fight 25`) |
| the Unknown World's dark way, `exit unk44_tpllckdoor` | the summit's exit trigger began its conversation as the player reached the computer; the computer's, asked by its use script, was refused ("already talking"), yet the use counted | a use is answered by its own conversation (its owner's, or its dialog), not one that plays meanwhile; one refused is pressed again (`playthrough`) |
| the Unknown World's temple, `fight 30` with Bastila | Jolee and Juhani stood within 4 m of the player as her round began; her AI, three foes grouped, chose a power for herself each round, which her 1 FP (her template's) never paid for: she stood all round, parried, and never lost the hit points that end the duel | `GetHasSpell` is a power known and paid for, as K1's exe has it (`script::engine`), so the AI passes over one it cannot cast and fights |
| the Star Forge's dark way, `exit sta45a_west_45b` | the party fought deck one's droids before reaching the dark Jedi's scene; a companion's silent shout ("I was attacked") reached the light Jedi 80 m off, who ran to help; the scene's light Jedi were not there to fall, and its conversation stayed paused | a line is heard within the listener's own hearing (`ranges.2da` `secondaryrange`), as K1's exe hears one only from a speaker its perception has heard (`script::engine::speak`); talk 1000, shout 250, whisper 3, silent talk 35, silent shout 1000 m besides |
| the Star Forge's dark way, `use k45_door_bast1` | the three Dark Jedi holding deck three's door, told to attack, came at a player still fighting troopers; one lost sight of the player behind a railing, and its attack, closing in, ran out after four rounds: it stood idle, and the door it held stayed shut | a script's attack lasts until it reaches its target, as KOTOR's walks to it (reone's), unless its walk can come no nearer (`script::advance`), and its mind keeps that target out of sight (`world::minds`) |
| Dantooine's ruins, `use man15_door03`, `use RakataDoor1@1`, `use dan15_compb` (a third of all first blocks) | the guard droids, strafing with repeaters, came at the player during the seals' scenes; the fight back walked to where a way ended short of a droid and stood there, or swung from 3 m, out of a blade's reach, while the droid held the party in combat for good | every fight, a `fight`'s and any goal's fight back, goes by one rule (`Chase`): a blade swings within the sim's own swing and steps in to its reach (`mind::STRIKE`, `mind::REACH`), a walk arrived short of a foe, or with no way to where it ends, goes on straight; probe `harness_chase` |
| the Star Forge's dark ending, `credits` | a blow threw Malak off the ledge as his drain's run began; the run was judged from the air and dropped | a scripted move's way is judged once its mover lands (`script::advance`) |
| the Star Forge, `exit sta45b_sta45c` (2026-10-17, after `EffectDisguise` became real and Manaan's suit shifted every timing after it) | the party had killed all of deck two's turrets on its way to the exit; two left off the path kept the door to the command centre shut ("cannot be opened while the turrets are active") | the route fights them first (`fight 40`), as a player told so by the door does |
| the Sand People's war, `to tat18_bantha1\|tat18_bantha2\|tat18_bantha3` (Komad's herd) | the herd grazed down the canyon's far side; the walk to it cut across the dune edge, a band of trigger whose warning jumps the player back inside, and was planned the same way again (53 warnings in 900 s). The rule for a herd behind the edge noted only a trigger that owned its conversation (this one's is a placeable its script picks) and judged by the straight line | a trigger the player stood in while a conversation held it and was then jumped out of turned it back: the goal's walks plan round the mesh's faces under it where a way round leads, else through (`TurnedBack`, `sim::walk::faces_under`), and a herd's alternatives are judged by that way; probe group `harness walls` |
| Tatooine, `exit TatooineTransition@1` (Anchorhead to the docking bay) | the walk stalled where a planter's drawn rim overhangs its walkmesh; one timing of the stall's sidestep and backing off climbed the rim and walked off the mesh on its top; the walk approached afresh there found no way from anywhere, so it made for the door itself, which no way leads into, and kept it once back on the mesh | a walk's approach is judged from where it sets out over the mesh: off it, the spot it steps back on to (`Here::approach`, `sim::walk::back_on`); probe `approach_off_the_mesh_from_where_it_steps_back_on` in `harness walls` |
| the Leviathan, `module lev_m40ac` (2026-10-20, after script-made creatures came to stand apart by the safe-location search) | the hangar lift's console answered "You must gather your party" twice: its conversation's `k_plev_chkprox` refuses while either companion stands more than 15 m from the console, and a trooper a trigger spawned as the player walked back fought Carth 27 m off; the route's one retry met the second refusal | a use waits on a companion's fight: while a foe keeping the party in combat fights a companion more than `STRAY_M` (10 m) from the player, the use is not pressed until that fight is fought (as an exit refused in a fight fights its foes first), once a goal (`straggling`); probe group `harness straggle` |
| Manaan's Sith base, `use man27_button03` (2026-10-25, after placeables' footprints came to collide) | two troopers stood 17.6 m from the player, as far as each other; the fight back took the nearer afresh each step, and they took turns; each turn planned the walk to them anew, its stalls forgotten before the third, whose sidestep goes the free way, and the player stood pressed against a door's jamb for 90 s | a fight keeps the foe it fights while that one still fits, as a player keeps their target, a `fight`'s and any goal's fight back (`Chase::pick`); probes `pick_*` in `harness chase` |
| Kashyyyk, `exit KashyyykDoor2` (2026-10-25, after the row above shifted the throne room's fight) | the fight ended with the player at a slanting wall and Freyyr come up beside it; his box's corner pinched against the wall on either side of the player, a pocket no walk, side step or backing off got out of (Freyyr idle for good) | a seat's player meets a body it only touches as one it stands inside, and slides along it while that takes it no nearer the body's middle, as K1's player slides along a creature (`world::met_as`, Q-0267); probe `body_overlap_not_buried` (scene) |
| Tatooine, `exit TatooineTransition@1` (2026-10-27, after companions came to keep formation close behind the player) | the walk stalled at the docking bay door between a mechanic standing idle and a footlocker, its box touching the mechanic's off his box's corner; every step and side step was weighed by how near it took the player to the mechanic's middle, and from his corner each led nearer, so all were taken back and the player stood held for good (with the companions farther back, the walk had come there a moment later and one side step had got out) | a body a seat's player touches or stands inside is weighed by the face of its box it overlaps least, as a trace stopped by the box slides along it: a move keeps its part along that face and is taken back only when it goes deeper across it (`Inside::hold_off`); probe `body_overlap_not_buried` (scene), off a box's corner |
| the Unknown World's south beach, `exit RakataDoor2` (2026-10-25, once placeables collided in every look) | no way led to the Elders' gate: a fence of defence pillars and invisible barriers (`plc_blockage`, placed in their closed look) and the pillars' ring before the gate, which had never collided in that look, so the route had walked through them and never met the Elders' hologram | the route meets the hologram first (`to talktrig`, `talk`): its "you may enter" destroys the ring's barriers (`unk41_holo03`), as a player is let in; the scene the game asks for, which a missing collision had let the route skip |
| TSL's prologue, `unlock med_bin` (2026-10-26, since a body standing inside another stopped being nudged out, 2026-10-21) | the medical bay's floor beside the bed is narrower than T3-M4's box (0.66 m to 0.76 m, the room's sloped wall foot); the walk stalled there, planned again across the bed, and its steps let T3 up onto the top, a nav island of its own, into the Exile lying there. The nudge out of the Exile's body had dropped T3 back on the floor | a walk standing on an island of the mesh its goal is not on steps down onto the goal's island at once, on the goal's side (`sim::walk::down_to`), as one off the mesh steps back on (`playthrough`) |
| Korriban's academy, `to kor35_torturer` (2026-10-26) | an edge wall ran 9,860 km across the academy's corridors from a sliver face's corner (three corners in a line, its outline turning straight back: `tan(pi / 2)` is -2.3e7 in f32, the wall's end set back by it); the walk's way crossed it wherever it went (one such wall in K1, one in TSL) | a turn straight back counts as past a right angle, its set back the most (`edges::half_turn`); every other corner as before; probe `edge_walls_turn_back` |
| the Unknown World's Elders, `fight 30` (2026-10-27) | the Elders and their guards fell one after another (`--mighty`: one blow each), the last 1.3 s before the goal's time was up; each died before it was seen to lose hit points, so no fall held the goal's clock | a foe seen at hand that has fallen since is progress too, as a foe losing hit points is (`playthrough`) |
| Peragus, `bash MedBayDoor`, `bash SecLoc`, `use Hatch_105PERDoor`, `use 102PERDoor` (2026-10-28) | the plasma torch (a stun baton's row) never struck: only bare fists punched, and no blade swings a baton; a hit would have done nothing besides, the door's Hardness 100 turning it whole, so its `OnMeleeAttacked` never ran. The vibroblade's swings passed through the locker between lockers (no brushes), and the walk to pick its lock stops up to 2 m off. The sealed hatches' fail-to-open hint is a conversation of one line, begun and over within a step, never seen playing | a stun baton punches as fists do, a blow of the baton (`world::strikes`); Door Cutting takes all of a door's hit points, and a weapon's blow its hardness turns raises `OnMeleeAttacked` still (`world::objects`); a blade meets a brushless placeable's pick volume (`Step::bash`); a `bash` with a blade or baton steps in while it swings (`playthrough`); a use is answered by its target's own one-line conversation said since the press (`playthrough`); probes `baton_bashes`, `door_cutting_breaks`, `hardness_turned_still_attacked` (`bash_doors`) |
| Peragus's dormitories, after "[Destroy the console]" (2026-10-28) | the reply's script has the Exile attack the shift console's invisible twin (`a_bash_console`: `ActionAttack` on `ShftInvis`), whose `OnMeleeAttacked` opens the dormitory door; a script's attack on the player was dropped (its seat fights), and one on an object did nothing for anyone | a script's attack of a door or placeable is KOTOR's attack of an object: a blow a round within reach, locked or not; a player's waits at the front of its queue until the player stands within reach (`SimWorld::assigned_strike`), and the harness walks there whatever the goal; probes `script_attacks_an_object`, `player_strikes_what_it_was_told_to` (`bash_doors`) |
| Peragus's dormitories, "[Destroy the console]" (playtester, 2026-11-08) | sometimes nothing broke and the door stayed shut, a reload and a second try fine: the console's conversation begins from up to 4 m (`CONVERSATION_RANGE`), but the player's strike on its invisible twin waited for 2 m (`DOOR_REACH`), and nothing walks a player in; one who had talked from farther stood with the attack queued for good | a player's script attack of an object strikes within a conversation's range (`Action::Attack` on an object); probe `player_strikes_from_where_it_talked` (`bash_doors`) |
| TSL's Peragus mining tunnels, `at -1.4 15.8` and `use Shftcom` (2026-10-28) | no way led from the first fuel pump to the cave: the hallway past the damaged droid (`TDROID`) meets the cave's floor only through a sliver face 6 mm wide lying along the hallway's wall; the furniture check's 10 cm column over its points met that wall, so it was `covered`; the dead end's door the route made for (`PeragusDoor1`), which a player cannot go past either, has no floor through it | a face narrower than the column has no floor of its own and is open where two faces it joins are (`collision::nav::NavMesh::mark`, `Face::sliver`); probe `sliver_nav_open` (`surface_probes`) |
| Peragus' escape, `turrets` in 107per (2026-10-28) | Atton, poisoned walking the hangar bay's gas leak, fell to its last dose as his `106percut` began; a knocked-out party member counted as dead, and its conversation ended cut short before `a_106per_movie` set the turret going. Once it ran, the trooper last to board stood on the hangar's render mesh for a minute, past the goal's 90 s, and Atton's `turend` that ends the turret was never answered: the minigame parked the player's whole command, its answer too | a party member knocked out does not end its conversation (`Thing::dead_for_good`); a minigame parks what moves the player, not its answer (`world::minigame::steer`); a global the minigame's scripts set changing holds a `race`'s or `turrets`' clock (`playthrough`); probes `owner_knocked_out_talks_on`, `owner_dead_talks_on` (`talk ends`; since Nar Shaddaa's `miraend`, a dead owner talks on), `talk_answered_while_playing` (`minigame tsl`) |
| Kashyyyk's Upper Shadowlands, `use kas24_forcefield` (2026-10-31, after bodies came to move round across) | two tach fled the party through the narrow pass the player was walking; the player, inside one tach's space, slid along it into the pass's slanting wall. The slide was weighed as JA's square box, whose corner already stood in that wall, so it was weighed by the bodies alone and taken; buried in the wall, each step's way out of it (`move_body`'s nudge, toward the tach) was taken back as deeper into the tach, and the player stood held for 95 s | a step along a body is weighed as the body moves, round across (`world::movement::standing_clear`, `slides_clear`); probe `body_slides_by_its_round` (`body`) |
| TSL's prologue, `fight 15` (2026-10-31, after beasts and droids came to be met where their models are drawn) | the sensor ball T3-M4 shoots in the cargo hold floats 1.33 m to 1.66 m over its soles (`c_senball`); the harness aimed every foe 0.3 m over its origin, 0.9 m over its soles, which JA's box had met and the ball's own box does not: no bolt hit it in 170 s | the harness aims and looks where the sim's minds aim (`Here::chest`, `mind::chest_of`: a body met where its model is drawn at that box's middle); probe `chase_shoots_a_hovering_droid_where_it_is_drawn` (`harness chase`) |
| Peragus' escape, `to G_T_SONIC02_EMER1` (2026-10-31, after the row above moved every timing after the prologue) | the walk to the stash beside the fuel-line charge the route walks into next set it off on the way; the charge, taken away as it went off, was not there for the `to`, which counted only a target seen during its own goal as gone once entered | a `to` a trap placed in the module and gone, set off or disarmed, is met (`sprung`); probe `to_a_mine_set_off_is_met` (`harness chase`) |
| Dantooine's Khoonda plaza, `use npc_zherron` (2026-10-31) | a citizen stood 0.4 m from the route's corner round a wall's end; the stalled walk passed over that corner and went round her, but the floor under one edge of a body beside her stood 9 mm over the navigation mesh's, so her near sides and the far one south did not fit at the mesh's height, and the walk went round by the side behind the wall; from there its way led back past her, round by the other side, and back again, for 92 s | a side to go round a body by fits put down a little over the mesh's floor (`Level::fits_put_down`, `walking.walker.floor_give`, 1 unit); probe `side_fits_over_a_rising_corner` (`scene`) |
| Peragus' dormitories, `talk` at the log console (2026-10-31, after the row above) | the refresher holding the mine foreman's hololog was used from where the dormitory's fight left the player, where the sim refuses the open (the line to it meets something); the harness sent the open and the take all together and counted the use met at the next step, so the take all was refused ("not open"), the log stayed inside and the console had none to play | a container's use is met once it holds nothing after an open, opens again a press's time on while it still holds something (closing after three), and an open refused from where the player stands walks to a stand it is seen from, as a press does (`loot_step`, `sighted_stand`); probes `loot_*` (`harness chase`) |
| Nar Shaddaa's landing pad, `use Duros` (2026-10-31) | the walkmesh runs on 1.3 m under a slanting wall west of the docks; the funnel's corner, stepped off the mesh's edge, lay under it, where no body fits, and the leg there slid the player along the wall's face into a lamp post on its foot, 2 m short of the corner (past a stall's skip); the sidesteps went back into it for 96 s | a route's corner a body does not fit at moves to the nearest spot it fits within 64 units (from 24), only where a straight leg over the mesh leads from the corner, never across a gap to another floor (`walk::clear`, `NavMesh::keeps_to`); probe `corner_cleared_out_from_under_a_wall` (`scene`) |
| Dxun's turret ramp, `fight 40` after `to tr_wave2` (2026-10-31) | a boma, wandering (random walk, never fighting), stood inside a drawn rock past a wall where the floor runs on under it; the nav mesh led there, the eye never saw it, and the fight walked at it for 98 s | a foe the walk to stalled on and on (`lost`) is given up while unseen, a `fight`'s and a fight back's, as a player leaves a beast hidden where they cannot get; seen again, it is fought (`Chase::given_up`); probe `chase_gives_up_a_hidden_lost_foe` (`harness chase`) |
| Onderon's throne room, `to tr_kavar_enter` (2026-10-31) | the fight before it walked the player into the trigger: Kavar's entrance and both of Vaklu's conversations played within the fight; the `to` then walked back for the trigger across `tr_end_riiken`, which after the battle jumps the player back and has Riiken say "stay here" on every entry (TSL's own script, no once-guard: the keeper of the hall), 1051 times in 900 s. A rule timing a conversation against a step into a trigger met Telos's `to tr_czerka_escape` at once, the salvager's thanks begun by HIS entry | what a trigger's `OnEnter`, run for the body entering it, sets going (its deferred and assigned code, the conversations they start) carries that trigger and body (`script::Cue`), and a conversation begun so is reported with them (`Line::Cued`); a `to` a trigger whose own scene the player's body set off during a goal before is met, and the `talk` after it takes that scene (`Scenes`); probes `cue_names_trigger_and_comer` (`scene`), `to_a_trigger_whose_scene_played_is_met` (`harness chase`) |
| Malachor's surface, `fight 40` after `to Console@1` (2026-10-31) | the fight kept the storm beast it had gone for, 17 m off, while another stood at 0.8 m clawing at the player; the walk stalled against the near one and never struck either for 116 s | a foe that fits within a blade's swing of the player is taken before one kept out of it, as a player turns on what claws at them; the one fought is still kept against others as near or nearer (`Chase::pick`); probes `pick_takes_one_at_hand_before_the_foe_fought`, `pick_keeps_the_foe_fought_at_hand` (`harness chase`) |
| Nar Shaddaa's vent tunnels, `use HighSecurityDoorInterior` (2026-11-03, after party members came to put their blades away in talk) | the Exile, sheathing during Visquis's opening scene, reached the sealed door 0.3 s later; its own conversation (`305han2`, which hands the player to Mira in the pit) began with the player within reach and not yet pressed, where a talk before any press counted as another's. From farther off the same talk had answered the use | a use is answered by its target speaking, a creature or a sealed door, near or far, pressed or not (`use_met`); probe `use_met_by_its_target_speaking_unpressed` (`harness chase`) |
| The Star Forge's dark way, `use k45_plc_mk2droid` (2026-11-02) | at Jorak Uln's fight on Korriban, a foe 0.7 m off with no way to its floor counted as a far shot; the player drew a pistol and kept it to the end of the game. With it the fight before the generators' use never saw quiet, as the generators make droids until each is shut down, and the goal blocked after 900 s | a far shot is only past a blade's swing (`shot_far`), a gun taken up for one is put down as its goal ends, and a use goes to its target after `USE_FIGHT_MS` of fighting, whatever still stands (an exit still waits: the party may not leave in a fight); probes `gun_only_past_a_blades_swing`, `use_stops_waiting_for_quiet` (`harness chase`) |
| Telos's Ithorian compound, `use info_term` (2026-11-03) | after Chodo's thanks Moza stood where he had followed the player, in the gap between a wall and two planters the way out of Chodo's office runs through; the walk went round him, planned again from his side and back through him, round and round for 91 s, never stalled long enough to back off | a body a goal's walks go round twice standing where it stood has the navigation mesh's faces under it walled for the goal, so the way is planned past it, as KOTOR's planner tests each line for creatures on it (`PathPointDFSGenerateSuccessors` calls `NoCreaturesOnLine`); with no way round them the walls are not used (`TurnedBack::went_round`, `sim::walk::faces_under_body`); probe `walk_walls_a_body_gone_round_twice_where_it_stands` (`harness walls`) |
| Malachor's surface as Bao-Dur's remote, `use Console@2` (2026-11-03, after the Telos row above) | a storm beast stood by the south buried ship on the remote's way; gone round twice, its floor was walled and the walk planned another way, along a drawn rock that wedged the remote 2 m short of a corner for 100 s | a body gone round twice is walled only when it is not hostile to the player, as KOTOR's walker runs a hostile blocker's scripts rather than plotting round it (`PlotPathAroundCreature`, rep <= 10; `TurnedBack::went_round`); probe `walk_walls_a_body_gone_round_twice_where_it_stands` (`harness walls`) |
| Telos's citadel siege, `use d_tsfstation` (2026-11-03) | the wounded Onderon soldier the Exile patched up follows the party; he stood on the TSF station door's point, the use's walk never arrived, and the player stood 0.9 m off, within the door's reach, never pressing, for 99 s | a use within its reach is pressed while another living body, not its own target, stands where its walk ends (`goal_taken`), as a player clicks past one in a doorway (its target counted too, Dantooine's pazaak players were pressed from afar and began no match); probe `use_presses_past_a_body_where_its_walk_ends` (`harness chase`) |
| Telos's restoration zone, `fight 40` after the mercenaries' talk (2026-11-03, after talents came to start a combat round) | the fight ended near the landing pad's ramp, with the two mercenaries by the mined entrance 23 m up it, unseen; the walk to them wedged at a step, making for one corner then another, and its stalls began afresh at each, never enough to give them up, for 100 s | a chase that gains no ground on its foe for 30 s, out of a blade's swing, is lost as one whose walk stalled on and on: given up while unseen, shot from where the player is when seen (`gaining`, `Chase::gain`); probe `chase_lost_gaining_no_ground` (`harness chase`) |
| Telos's old military base, `leader 1` after the hall's `fight 30` (2026-11-03) | Bao-Dur had been knocked out in the fight; the switch to him, asked once as the goal began, was passed straight back (a downed leader passes the lead on), and the goal waited 90 s | a `leader` goal asks again on each press until the member leads, as a player clicks the portrait again once the member is up (`lead_to`); no probe: the goal loop's own asking |
| Dantooine's Khoonda plains, `use g_merc_pat` after Bao-Dur's sensor talk (2026-11-03, after cinematic talks came to start from 10 m) | the walk to the mercenary patrol climbed the sensor boxes beside the player and wedged there; the patrol moved on every few seconds and each move planned the walk anew, its stall count from nothing, so it never stepped aside, for 90 s | a use's walk planned again for a target that moved keeps its stalls (`Walker::stalls`), so a wedged walk still steps aside and backs off; no probe: the goal loop's own replan |
| Nar Shaddaa's refugee landing, `to SerrocoLeader` then `talk` (2026-11-03) | the walk to the Serroco thugs passed their leader, who spoke up then; the thugs' `talk` took his conversation with theirs, and the `talk` after `to SerrocoLeader` waited for good | a creature whose own conversation with the player began during an earlier goal of this module visit answers a `to` it that a `talk` follows, as a trigger's scene does (`Scenes::talked`); probe `to_a_creature_whose_talk_played_is_met` (`harness chase`) |
| Onderon's Merchant Quarter, `exit To_501` in the escape (2026-11-03) | two Iziz wall turrets, 3 m up on the wall over the ramp, kept the party in combat while the player stood 1.8 m from the nearer, under the wall: the wall's top hid each from the other, no way led to their floor, so the fight never counted them and the exit waited for good after `fight 40` met with no foe | a foe unseen with no way to its floor, seen from a floor round the player that a way leads to within a gun's range, is gettable: the fight walks there and shoots it from there, as KOTOR's attack walks on until its line is clear (`AIActionPhysicalAttacks` asks `ClearLineOfSight`) (`sight_spot`, `Reach::spot`, `Chase::sighted`); probe `chase_sees_a_hidden_foe_from_a_spot` (`harness chase`). In the next chain the gun taken up for them was a rifle limited to two feats the Exile lacks, refused by the sim: a weapon whose use limits name feats is drawn only by one with one of them, as the sim weighs it (`feat_limits_met`); probe `draw_passes_over_a_gun_of_feats_not_trained` (`harness draw`) |
| Dantooine's battle of Khoonda, `module 602dan` after `exit To_602` (2026-11-06) | back on the landing pad from the salvagers' camp (601DAN's arrival from 605DAN), the walk to Khoonda stalled on the slope and its backing off, driven north, slid west across the corner of the other way to 605DAN; the guard judged only the way the command drove, and the player was sent back to 605DAN. Any change of module counted the `exit` met, so the route blocked a goal later | the exit guard judges the body's slide whether driven or let go (`exit_ahead`); a goal's walks plan round the triggers leading out of the module that its own way out does not take (`TurnedBack::keep_off_exits`, `takes`); and an `exit` taken out by another way than its own blocks there, saying which (`astray`); probes `walk_keeps_off_the_ways_out_it_is_not_to_take`, `exit_guard_holds_a_slide_across_a_way_out` (`harness walls`) |
| Peragus' turret fired, `turrets` in 107per (2026-11-07, the owner's report; the chain met) | once the turret's bolts reached the troopers, all 25 fell and Atton's `turend` began, but the owner's screen stayed on the turret's view, its gun and crosshair, with the conversation's replies over it: the minigame's view took the camera every frame, conversation or not, and its gun still turned and fired on the seat's command. The chain met, as the harness draws no view | a conversation holding a seat takes the minigame's screen and controls until it ends, the minigame playing on behind it (`game::takes_view`, `Course::hold`), as TSL's executable hands the dialog the camera and the input; the `race` and `turrets` goals are blocked when a conversation holds the player while the minigame keeps its view, turns its gun or fires (`playthrough::given_up`; Atton's `106percut` as the turret begins checks it on every run); probe `turret_held_by_talk` (`minigame`) |
| Malachor's surface, `to Console@2` after `fight 40` (2026-11-10, after storm beasts came to stand where KOTOR's walker leaves them, #277) | the fight ended by the south buried ship, and the walk west made for a corner past a drawn rock the navigation mesh runs on under; the box stopped against it 1 m short, stepped back to the corner twice, backed off and planned the same way again, its stalls counted afresh each time, for 106 s | a walk that stepped back to its corner twice and wedged again with nothing in its way walls the floor 1.5 m on towards its corner, as a body gone round twice is walled, so the way is planned past what holds it (`TurnedBack::wedged`); probe `walk_walls_the_floor_where_it_wedged` (`harness walls`) |
| Dxun, Mandalore's shuttle scene, `talk` after his hub (2026-11-10, after the walk's unwedging moved the camp's object numbers, and with them his heartbeat's moment) | his last reply's script jumps him to the shuttle and starts `mand_cs1` half a second later; his heartbeat came in that half second, and its patrol of the camp (`k_mandalore_ud`, on once the hub ends) was queued before the conversation, which began only 174 s later, after the whole patrol | a conversation with the party queued behind a creature's other actions coming nearer as they are done holds a `talk`'s clock (`talk_behind`); probes `talk_nearer_…` (`harness quiet`) |
| the Unknown World's Elders, `fight 30` (2026-11-12, after the environment suits batch moved the timings before it) | the fight's last kill left the player south of a bench in the Elders' compound, in a gap between the bench and a wall that is narrower than a body. The navigation mesh runs on through that gap. The breeders and workers still standing were hostile but stood beyond walls and never saw the player. For 113 s the chase walked back into the gap, backed off and planned the same way again. The bench counted as a body in the way, from which a walk only backs off, and a fight's chase never planned round the floor the goal had walled | a walk wedged with a placeable in its way, and no creature, walls the floor it wedged at straight away, because a placeable never steps aside (`walls_wedge`); every walk the harness steers, a fight's chase too, plans round the floor the goal walled where a way round it leads (`Here::step`); probes `walk_walls_a_wedge_against_a_placeable_at_once`, `walk_steps_round_the_floor_walled` (`harness walls`) |
| Manaan's Hrakert station, `fight 30` with Darth Bandon on the poison branch (2026-11-12, after the environment suits batch moved the timings on Manaan's sea floor) | Bandon's Force Choke held the player for 5.5 s. A rank 2 grip lifts its target at 30 units a second, so the player rose 4.2 m, through a gap between the pipes that run 3 m over the floor under the ceiling. Let go, it came down on one of the pipes. The nearest floor on the navigation mesh lay past the wall over the door beside it, and the harness walked the player straight at that wall for 17 s, until the goal was given up. The gap it had risen through lay 1 m to its side | a player off the navigation mesh that cannot walk straight over to the nearest floor and drop onto it walks to the nearest spot round it, in rings 0.5 m apart, that it can walk to at its own height and drop onto the mesh from, as a player walks off a ledge's open edge (`back_down`, `Level::falls_to`, `Level::passes_lifted`); the fight's chase steps back on the same way; probe `stranded_player_walks_off_an_open_edge` (`harness walls`) |
| Telos's Czerka site, `fight 40` after the base camp's talk (2026-11-12, after the companion push moved the fights before it) | the base camp's fight ended with the player on the landing pad, chasing the two mercenaries by the mined entrance, 24 m and 25 m off and never seen. In the batch before, Bao-Dur had run on ahead and killed them. The navigation mesh's only way off the pad towards them runs through a corner where the player's box sticks against the pad's edge. The chase backed off from it again and again, planned the same way and went back into it, and its own back offs never walled that floor as a walk goal's do. Small gains of more than 0.5 m while it backed off and came back kept the 30 s rule for a chase gaining no ground from giving the foe up. Once one mercenary was lost, the chase took the other, and the first was fought again as soon as the second was lost, for 90 s | a fight's chase backing off from a wedge counts as a step back from it, so after its second back off the goal walls the floor it wedged at (`Chase::backs_off`, `walls_wedge`). When the chase's box sticks on the level itself, with nothing in its way, and no way round the walled floor leads to its foe, that foe is lost at once (`Here::leads_round`, `wedge_loses_foe`). Every foe lost stays given up while unseen, not only the last one lost (`Chase::lost`). Probes `chase_wedged_twice_walls_the_floor`, `chase_gives_up_a_hidden_lost_foe` (`harness chase`), `chase_finds_no_way_round_a_wedge_across_its_way` (`harness walls`) |
| Taris's Lower City, `use SithPatrol031` (2026-11-12, after the Czerka site row above) | the walk to the Sith patrol fought two Sith on the way, and the chase wedged against a junk pile. The pile's floor was walled at once, as before, and no way round it led anywhere from where the player stood. The new rule took that as the foes being out of reach and gave both up at once. The walk on then stood pressed against the pile for 106 s, and the `talk` and the exit after it blocked too | a wedge against a placeable never loses the chase's foe; only one on the level itself does (`wedge_loses_foe`). The fight goes on as it did before the row above, and the foes it still has to meet are met; probe `chase_finds_no_way_round_a_wedge_across_its_way` (`harness walls`) |
| the Star Forge, `exit sta45b_sta45c` (2026-11-13, after the merges of 13 November moved deck one's fights) | the route's `fight 40` meets at once on deck two, because the turrets stand more than 40 m from where the player arrives. The turrets are fought on the way to `sta45b_medium4` instead. This time that use went to its target after `USE_FIGHT_MS` with two turrets still standing, 42 m and 43 m from the door to the command centre. The door stayed locked ("cannot be opened while the turrets are active"), and the exit's fight looked for foes only within 25 m (`EXIT_FIGHT_M`), so it never went back for them | an exit or a use whose way a door stayed shut on looks for foes past 25 m, out to the nearest foe the player can get at that has been in a fight in the area, as a player told by the door goes back for the turrets that fired on them. Foes that never fought are still looked for only within 25 m (`shut_fight_m`); probe `door_shut_fights_far_foes_that_fought` (`harness chase`) |
| Dxun's jungle, `use item:phasepulseps` (2026-11-15, after random walks came to pick their points as TSL's executable does) | the cannoks wandered elsewhere, so the party came to the walk west from Zuka's relay in another order. The way turned at a corner beside a steep bank, and the player's box rode up the bank and stuck. Main wedges at the same corner for 22 s too, but there the companions stood 2 m off and the second back off freed the player. Here Mira and Bao-Dur stood a metre behind the player, so neither back off moved the player more than 30 cm. A walk that backs off because it is lost, stalled 8 times with nothing in its way, never counted as stepping back, so the way was planned through the same corner for 90 s | a lost walk that backs off a second time within 1.5 m of its first back off has stepped back from the wedge twice, so it walls the floor 1.5 m on towards its corner (`LostBackOffs`, `walls_wedge`); probe `lost_walk_backed_off_twice_walls_the_floor` (`harness chase`) |
| Dxun's jungle, `talk` after `to tr_zakkeg_cv` (2026-11-17, on main after the merges of 16 and 17 November) | a maalraas fought Bao-Dur 120 m behind the player when the route's `fight 20` at the young boma began. The fight's reach grew to that maalraas, and the fight took the nearest hostile within that reach each time, not the maalraas. It went from beast to beast for 80 s, south through the jungle, and walked into the zakkeg's trigger. The zakkeg's scene played then, and the route's own `talk` at the trigger waited for it in vain | a `fight` takes a foe past its own radius only if that foe keeps the party in combat, as a player crosses the area to help a companion and passes the beasts between (`fight_foes`); probes `fight_takes_a_far_foe_keeping_the_party_in_combat`, `fight_leaves_a_far_foe_keeping_no_one_in_combat` (`harness chase`) |
| Dxun's camp, `module 501ond` (2026-11-22, on main after the merges of 21 November) | four Sith assassins of the camp's scene fought Mandalorians at the north end of the camp, 60 m from where the route's `fight 80` began. Each keeps 1 vitality until the Exile comes within reach (`k_sithcs_ud`), so the Mandalorians never kill them. The fight chased the nearer assassins of the lower camp 35 m south first. From there the four stood 93 m off, outside the 80 m measured from the player, and they kept no one of the party in combat. The fight ended without them, and the camp's script (`k_403_hb`), which waits for the last assassin to fall, never sent the party to Iziz | a `fight` takes a foe within its radius of the player or of where the player stood when the fight began, so a chase that leads the player away drops no foe the goal began with (`fight_foes`, `fight_from`); probe `fight_takes_a_foe_near_where_it_began` (`harness chase`) |
| Taris's Lower City, `use SithPatrol031` (2026-11-19, after enemies came to choose their own items) | the fight with three Vulkars outside the Hidden Bek base ended with the player beside the rubble pile at the street's north wall. From there the route west turned at two corners over the pile's footprint, in the floor between the pile and the wall. The mesh has floor there, and the pile's own faces do not cover it. The player ran into the pile, backed off and ran into it again for 90 s | a route that turns where a placeable leaves a standing body no room (`Level::in_placeable`: over its footprint, or inside it) is planned again without the faces round that corner, up to `walking.searches.placeable_tries` times (`walk::route_round`); the probe `route_turns_clear_of_placeable` |
| The Star Forge's deck 1, `exit sta45a_west_45b` on the dark side's way (2026-11-19, after enemies came to choose their own powers) | three Dark Jedi fight three Jedi there, and the conversation `k_sta_jedidark` waits for the first Jedi to die once its script lets that Jedi die. The six fighters' scripts set them to `NPC_AISTYLE_MELEE_ATTACK`, and their combat script attacks the nearest enemy each round. A Dark Jedi chose Force Choke, the choke moved its Jedi, and its script then attacked a nearer Jedi who could not die yet. Nobody attacked the first Jedi and the conversation waited for good | a creature its scripts set to attack with its weapon only chooses no power, item or grenade of its own (`world::minds::think`), as its own combat script gives it none; the probe case `weapon_only_dark_jedi_casts_nothing` |
| Korriban's Valley of the Dark Lords, `exit kor36_kor38b` (2026-12-24, from the Classic combat chains of 23 December) | a tuk'ata with 32 vitality at the mouth of the Shyrack cave attacked as the player came out of the cave. The Classic mode moved the player into the cave's trigger during the fight. The way out is refused in combat, and it opened in the step in which the tuk'ata fell, so the party was back in the cave. The `exit` blocked, and so did 48 goals after it | when a fight during an `exit` ends on another way out, the player goes back in by the nearest way and tries the goal once more. The run prints `strayed` and its facts name the goal. A second time blocks the goal, and so does a wrong way out without a fight; probe `way_back_leads_to_the_module_left` (`harness walls`) |
| Telos's old military base, `gone Salvage` (2026-12-24, from the same chains) | Salvage walks to a point within 2 m of the player every 6 s, and he leaves only when he enters `tr_czerka_escape` himself. The goal before had walked the player to that trigger. A Classic fight then led the player 20 m away, and the player stayed there with Salvage beside them | after a fight during a `gone`, the player walks back to where they stood when the goal began |
| Dantooine's Enclave sublevel, `to tr_gere_talk` (2026-12-24, from the Classic combat chain of 24 December) | the player left the dead salvager by the ramp between the dung heaps and met Bao-Dur on it. The player slid round him onto the raised edge of a heap, from which no way leads anywhere. The step down off a raised floor took the floor nearest the goal, which was a pocket that the heaps shut in on every side. The player stood there until the goal was given up, and 21 goals after it blocked | the step down takes floor from which a way leads to the goal, when there is some within reach (`walk::down_to_leading`, `walk::leading_to`); probe `steps_down_where_a_way_leads_on` (`sim probes`, step down) |
| Vogga's dance on Nar Shaddaa, `talk` after `to REAttack` (2026-12-24, from the same chain) | aboard the Ebon Hawk the player turned to the next slaver in the fight, and the way to him crossed the ramp's trigger (`tr_leave_ehawk`). Its script takes the party out of the ship, in a fight too. The `talk` with the captain then blocked, and so did 16 goals after it | the route fights the slavers in the corridor first (`fight 40`), as `nar_shaddaa_exchange` has done since the same thing happened there. In real-time combat that fight itself crosses the trigger, so the route goes back aboard when it finds the player outside, and finishes the fight. With both steps the route meets every goal in both combat modes |

So:

- **Fix the class, not the case.** The question is never "why this
  route" but "what rule let this happen": an engine rule (as the
  original behaves), or a harness rule (as a player plays). A route
  edited around a block (a longer `wait`, another goal order) hides the
  rule until the next timing finds it. A goal that does what a player
  would (fighting the beasts that come for someone the story needs) is
  the route's to add; one that only waits a timing out is not.
- **The harness plays as a KOTOR player.** One press is one use, of
  what it means: the use key is pressed only where the sim says it acts
  on that (`SimWorld::key_use`), never on a guess of the key's reach
  beside it (a guess is right for one room and wrong in the next), and no
  use counted answered by a conversation that is not its own; it never leaves a
  body sliding into a way out; a goal names what is there to the end
  (a fallen target's place, not a vanished index).
- **Ask the sim, don't copy it.** Where the harness needs to know what
  the sim will do (what a press meets, where a slide ends), it asks the
  sim's own function, or one the sim's step shares; a copy of the rule
  in the harness drifts from it. A use is answered by its conversation or
  by the use the sim heard (`SimWorld::uses_heard`) once what it set going
  has played out (`State::busy`); a click is made from within its reach
  as the target block walks up (`sim::target::Walk::near`); a blade
  strikes within the sim's swing (`mind::STRIKE`); a door is planned as
  locked once the sim heard it refuse a press and its scripts are done; a
  fallen creature's remains are waited for while the engine's corpse is
  pending (`State::corpses`); `if`, `while` and `until` read once the
  world has settled (`Settle`: the party's and the last conversation
  partner's deferred code too, as the Leviathan's lift leaves for the
  hangar a tenth of a second after its menu); a fight never goes through
  a locked door to a foe (`Here::open_way`: pressing it is a route's
  `use`, its script the story's); a goal is hopeless early only out of
  combat with nothing deferred before its time would run out, as is one
  whose target cannot answer it as it stands (an `unlock` of a thing not
  locked, a `use` of a placeable not useable: the Harbinger's route named
  the first of seven `MilLowFootLker`, a bare prop); a `while`
  leaves after `QUIET_ROUNDS` rounds in a row that changed nothing.
- **A rule the chain finds gets a probe** (`kjk sim probes`; `use_scripts`
  has `held_use_once`, `key_use_foretold`, `has_spell_paid_for`,
  `shout_heard_within_hearing` and `move_waits_to_land`;
  `fight_through_a_hold` has `attack_keeps_an_unseen_target`; `harness
  walls` has `walk_goes_round_a_trigger_that_turned_it_back`), so it
  holds without the hours of the chain.
- **The chain is green when it reaches both endings**, with its own flags
  (`data/routes/k1/chain.flags`, not `--bare`), and every route met, not
  "met but the branch skipped".

## Not yet

Drawing a module's recording.
