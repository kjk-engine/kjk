# Scripts (`script_ncs`, `fmt_odyssey::ncs`, `sim::script`)

KOTOR's logic is NWScript compiled to NCS, run by the engine's VM. We run
the games' own compiled scripts; nothing of them is in the repo.

## Bytecode and routines
- `fmt_odyssey::ncs`: `NCS V1.0`, `0x42`, length, then big-endian
  instructions (45 opcodes) as typed `Op`s; written back byte for byte.
  Every `.ncs` of every layer: K1 12 893, TSL 5 120.
- `script_ncs::catalog`: routines (numbered as `ACTION` names them),
  constants and engine structures from the install's `nwscript.nss`
  (K1 772 routines, TSL 877; K1 spells one prototype `INT`/`OBJECT_ID`).
  Some calls pass fewer arguments than the prototype (older prototypes:
  K1 `ActionStartConversation` 11 of 12) or more.

## The VM (`script_ncs::vm`)
- Typed cells (shared strings; a vector is three floats), a base pointer
  at the globals' end, a return stack. `ACTION` pops the prototype's
  arguments (first on top), fills missing ones from defaults (OBJECT_SELF:
  the caller), drops extras. `STORE_STATE` saves globals, top locals and the
  resume point (16 bytes on) for an `action` argument; `resume` runs it.
- Strings compare without case (`EQUALSS`, `NEQUALSS`): K1's scripts
  test tags both ways (`GetTag(o) == "t3m4"` in the party include, the
  data's "T3M4"; `!= "Bastilla03"`), so the game's compare must ignore it
  [verify in the game]. `GetTag` gives the data's capitals, an object's
  and an item's alike (`ItemFacts::cased_tag`; the store's templates
  keep it, `templates-v9`).
- Faults end the run: underflow, wrong type, bad jump, division by zero,
  more than 131 071 instructions. About 13 ns an instruction.
- 131 071 is KOTOR's own limit (its machine stops a run at the next
  instruction), and it stops the games' endless loops: k_ai_master's
  commoner search never steps past a hostile-faction creature its
  commoner regards as neutral beyond 20 m (a Dreshdae citizen while the
  medallion's murderer fights the player 24 m off). Such a stop is the
  game's, so the reports list it apart from the faults, as a runaway
  (the sweeps among them). KOTOR counts a run and those it starts
  (`ExecuteScript`) together; here each counts its own.
- A routine handed an argument of another type than its prototype's ends
  the run too, as KOTOR's machine ends it (Q-0324: TSL's floating mines,
  whose compiled `break` leaves a local on the stack). That is the game's
  error, so the reports list it apart as well, as aborted (not in the
  sweeps' faults).

## The compiler (`script_ncs::compile`)
- `compile(name, source, read, catalog)` turns a script's `.nss` into
  NCS against a game's `nwscript.nss` (`read` gives an include's source by
  name). The program is `main` or `StartingConditional` and what they
  call; an include with neither has nothing to compile (`has_entry`). A
  mistake comes back with its file and line.
- It writes what BioWare's compiler writes, measured against the
  installs by `kjk script compile <game>`: of the scripts with a body
  whose source the install keeps, K1 compiles 1 571 of 1 737 to the
  game's bytes and TSL 585 of 612. `kjk script compile <game> SCRIPT`
  shows where one parts from the game's, and with
  `KJK_NSS_LISTING=FOLDER` writes both whole listings there.
- The rest are not the compiler's: their shipped source is not the
  source BioWare compiled. K1's 165 are these. 50 call
  `ActionStartConversation` with 11 arguments (3 of them with 5), because
  the `nwscript.nss` of the day had no `bUseLeader`. 24 lack globals the
  shipped includes declare (`k_inc_utility`'s six `SW_CONSTANT_…_HIT_…`
  in 20 of them). 44 call older include code (`k_inc_utility` with debug
  lines, a longer `k_inc_treasure`). 47 had their own body edited
  afterwards. The decompiler proves it: all 165 read back from the
  game's bytes compile to those bytes again.
- BioWare's layout, as the games' scripts show it: the entry calls the
  script's function and returns (`StartingConditional` reserves its int
  first); globals are set by a function of their own around that call;
  functions are written depth first in the order they are first called,
  and only those called. A call's arguments are written before it, so in
  `f(g())` `g` is written before `f`. A local is reserved where it is declared and its
  value copied down onto it. A call pushes its arguments last first with
  every default written out; an `action` argument is `STORESTATE` (the
  globals, and the function's locals, parameters and result), a jump over
  its code, the code and `RETN`. `return` copies its value down, pops
  everything and jumps to the function's end. Numbers are never folded
  (`-6` is `6` negated). `a || b` tests `a` twice. A field is read by
  copying the whole struct up and destroying the rest.
- BioWare's compiler pops nothing for a `continue` or for a `break` out
  of a `switch`. The locals of the blocks they leave stay on the stack,
  and every later place of the function is off (the floating mines' fault
  above). 12 of the two games' 13 914 different compiled scripts hold
  this. Ours has two ways to write these jumps (`compile::Leaving`).
  A script compiled to run pops those locals, so a local in a loop's body with a `continue` works as
  its source reads (`compile`). The compiler copies BioWare's fault only
  to compare with the games' bytes: for `kjk script compile` and for the
  proof of a decompiled script (`compile_as_bioware`). One of those 12
  scripts compiled to run is compiled the first way, so its bytes differ
  from the game's and it no longer faults there.
- The compiler and the decompiler each stop at a depth, so that no source
  and no compiled script can run the program's own stack out. Windows gives
  the main thread 1 MB of it. The compiler takes statements 128 deep (an
  `if` with its block counts as two, so 63 of those in each other),
  expressions 32 deep in brackets, signs and arguments, and 128 operators
  in a row. The decompiler takes blocks 64 deep, which is deeper than the
  compiler writes, and 64 steps (`++`, `--`) in a row. No script of either
  game comes near any of these. Past a limit the mistake is named.
- kjk has routines of its own for vehicles (`script_ncs::kjk`). Their
  prototypes, constants and explanations are in
  `crates/script_ncs/src/kjk_vehicles.nss`, which is built into the
  compiler. A script gets them with `#include "kjk_vehicles"`, and `read`
  is not asked for that name. Their numbers begin at 0xE000, above the
  routines of both games. A compiled script holds these numbers, so a
  routine never changes its place, its parameters or its result, and a new
  one comes at the end of the file. The decompiler writes the include when
  a script calls one of them. `sim::script::vehicles` carries them out,
  and `world::craft_facts` gives them what they read. What they change goes
  through the same queue as the requests of mods (`Change::Craft`).
  [`modding-sdk/vehicle-scripts.md`](modding-sdk/vehicle-scripts.md)
  explains them to modders.
- Mod folders keep script sources in `override/*.nss` (compiled when the
  profile loads; no `.ncs` files are stored in a mod folder). kjk Studio
  compiles a project's scripts to check for errors and writes debug notes
  to `.kjk-studio/debug/<script>.ndb` (`docs/modding-sdk/studio/GUIDE.md`).
- `kjk [--profile FILE] try-script <game> <module> SCRIPT [--on TAG]
  [--seconds N] [--all]` (in a build from source and in the `kjk` inside
  the kjk Studio package via the `editor_tools` feature, not in the
  player's release package) runs one compiled script once in the module
  installed headless, for the object tagged TAG (else the player), then
  steps on N seconds (2 by default). The script is read through the
  profile's mod layers (folders and `.kjkmod` archives, compiling
  `override/*.nss` at load) and the install's layers. It is added to
  the module's library (`Library::with_script`), so it runs where nothing
  names it yet. It prints the script's own trace from the run on:
  its runs, the code it deferred, and the scripts it started with
  `ExecuteScript`. The module's other scripts go on running while the
  world is stepped, and one line says how many lines of theirs were left
  out. `--all` prints the whole trace. It also prints conversation lines,
  faults and the scripts named but missing, and fails when the script did
  not run or faulted (`launcher::script_try`). kjk Studio's Scripts
  workspace runs it with a temporary `--profile`.
- `--debug FILE.ndb` records the run line by line as well: a stop at each
  source line the script starts, with its function, the calls that led
  there, its locals and the script's globals (at most 2 000 stops). The
  notes it reads are the compiler's (`compile_debug`,
  `script_ncs::compile::Debug`, stored by kjk Studio under
  `.kjk-studio/debug/<script>.ndb`): where each line's code starts, each
  function's code, each local's place on the stack while it lives, and
  each global's, written as text (`kjk-ndb 1`). The VM shows a run to a
  watcher (`vm::observe`, per thread, set only by a debugger: a run
  without one pays nothing for it), each instruction with the stack and
  the calls made and not returned.

## The decompiler (`script_ncs::decompile`)
- `decompile(ncs, catalog)` reads a compiled script back into source.
  It keeps the stack the compiler kept and takes each pattern the
  compiler writes for the statement that wrote it, into the compiler's
  own tree (`compile::parse`), which is then printed.
- `decompile_checked(name, ncs, catalog)` hands the source out only when
  it compiles to the bytes it came from. `kjk script decompile <game>
  SCRIPT [--module M] [--out FOLDER]` prints or writes one script that
  way. `kjk script decompile <game>` reads back every `.ncs` of every
  layer and module: K1 10 004 of 10 010 different scripts, TSL 4 770 of
  4 779.
- A compiled script keeps no names. Variables are named by type and
  order (`nLocal1`, `oParam2`, `sGlobal3`), functions `sub1`, `sub2` in
  the order written, a structure by its cells (`Cells10_1`, fields `f1`,
  `f2`). A `const` is the number it stood for. A negative number has no
  literal in the language, so it is a `#define` (`INT_MINUS_1`). A `for`
  without a `continue` reads as the `while` it compiles the same as.
- A script that calls a routine with fewer arguments than `nwscript.nss`
  gives it parameters was compiled against an older `nwscript.nss`.
  `Decompiled::routines` names each such routine and its argument count,
  the source says so in a comment at its top, and it compiles to the same
  bytes against `Catalog::cut` of them. K1 has 634 such scripts, TSL 30.
- Not read back. A routine called with more arguments than its prototype,
  or with another type (`AddPartyMember` taking an object in K1's
  `tar_m02aa`), since the older prototype is not known: 5 in K1. K1's
  `k_pman_arrest11`, which compiles to other bytes. Scripts another
  compiler wrote (mods in `override`), whose layout is not BioWare's. The
  `?:` choice, which no script of either game uses.

## In the sim (`sim::script`, `world::scripts`)
- A module's plan carries a `Library` (`Level::with_scripts`, in its
  digest): the scripts its module, area and objects hook, and those they
  name in strings (`ExecuteScript`), with the catalog.
- A resref a script names (the template `CreateObject` or
  `CreateItemOnObject` makes, the script `ExecuteScript` runs, the
  conversation `ActionStartConversation` starts) is cut to its first 16
  characters, as the games' resrefs hold 16 and their archives keep a
  longer name so cut (`script::resref`). A mod's start script makes
  `jfts_trask_remains`, which its installer put in the module as
  `jfts_trask_remai`.
- Authority only, last in the step; randomness from the authority stream.
  `State` (globals, objects' indexed locals, events waiting, deferred
  code) is not in snapshots: a save carries it; an install carries it on
  and drops what the module left waiting.
- The dead act on nothing (as reone's object update does): a dead character's
  queue does not move (it waits, should the character rise), a scene's
  round not yet begun goes with its attacker's or its target's death, and
  no scripted animation (queued, at once, a DLG gesture, a scene shot's
  reaction) takes the place of its death's clip, nor do K1's
  self-queuing idle loops (the Taris drunks' `k_ptar_drunk_ud`) or the
  Endar Spire's bridge and duel rounds.
- Location, effect and spell event values (`EventSpellCastAt`) are
  handles into tables in `State`, so deferred code and a save keep them.
  Once a table holds over 1024, the step's scripts start by dropping the
  values no deferred code holds (before any runs: a running script's
  stack holds values too).
- Effects (`script::effects`): every `Effect…` makes a value the scripts
  keep (a link its parts; one the sim does not carry out yet names its
  routine). Applied, they wait for the next step's damage pipeline: at
  once damage (script hits, never filtered), death, heals and FP; lasting
  modifiers (abilities, defence, saves, attack, damage, resistance and
  immunity by type, immunities, speed, extra attacks, skills, Force
  resistance) in 24 slots on the character (`combat::effects::
  Lasting`, read by `sheet_now`); holds (stun, paralysis, fear, sleep,
  choke, droid stun, whirlwind) held 3 s at most, then a second immune, unless an immunity keeps them
  off; visual effects change nothing. `GetFirst/NextEffect`,
  `GetEffectType`, `…Creator`, `…SpellId`, `RemoveEffect`,
  `ClearAllEffects` (in the scripts' order), `GetHasSpellEffect`;
  `SetEffectIcon` keeps the effect (the icon is the views'). An effect
  applied in a power's impact, or in code the impact deferred, carries its
  spell row (the deferred code runs as the impact: a save carries the cast
  with it, KJKV 8). `kjk script effects k1`: 8 checks.
- KOTOR's states (TSL's executable's `SETSTATE` effect,
  `combat::effects::state`): `EffectCutSceneParalyze`, `…Stunned`,
  `…Horrified` (the plain state with its cutscene flag: no immunity but
  sleep's keeps it off, no 3 s cap, no immune second), `EffectCrush`
  (15), `EffectDroidConfused` (16), `EffectMindTrick` (18) and
  `EffectDroidScramble` (19) last in a slot (`Modifies::State`). Refused
  by their link's immunities (`gameeffects.2da`'s row for the state: a
  mind trick by mind, stun or dazed immunity, a scramble by stun or dazed)
  and their own (a mind trick's mind immunity, a droid's confusion's 33),
  never a cutscene's. The highest running state holds (`ForceState::state`,
  settled each step, `world::settle_effects`): its taking hold clears its
  bearer's actions and shows its visual for its time (stun, mind trick,
  scramble: 2002; a droid's stun 1007), its end runs the end-of-round
  script (states 1, 3 to 10, 14 to 19); all but confusion and fright hold
  it still. A mind trick or scramble breaks on any damage, another's attack
  reaching it, and a hostile it perceives within √10 m not in stealth.
  `GetEffectType` reads the executable's table (24, 25, 35, 29, 27, 30, 79,
  80, 81; 0 for choke, horror, whirlwind, crush), `GetIsLinkImmune` a
  state's link. The plain holds keep that 3 s cap (their K1 and TSL callers'
  timings stand; [verify] moving them onto the state with the chains);
  each shows its state's visual while it lasts as the state does
  (`Hold::state`, drawn by `script_fx::new_holds`): a stun 2002 (its
  `v_imp_stun`), a droid's stun 1007, a paralysis, horror, sleep,
  whirlwind or choke nothing (so `k_ptar_dueldlg`'s second of paralysis,
  which holds the player while Taris's duel announcer begins, is silent).
  No immunity keeps a whirlwind or a choke (`EffectChoke`, the gas traps')
  off, and no Force Immunity feat keeps a whirlwind off. The executable
  makes a whirlwind state 10, and that state's link has no immunities. A
  Sentinel with Force Immunity: Stun is therefore lifted and hurt by Force
  Whirlwind. Each
  state plays its clip as both executables have it, whether a weapon is
  out or not (`acting::of_state`, `cast::held_clip`;
  `CSWSCreature::RecomputeAmbientAnimationState`): a stun, a mind trick and
  a droid's scramble `pausepsn` (a creature model has none and keeps its
  idle), a droid's stun `disabled`, a paralysis `paralyzed` (a still pose of
  its own: nothing stops its time), a sleep `sleep`, a horror `horror`, a
  choke `choke`, looped while the choke holds (`animations.2da` row 72;
  `ANIMATION_LOOPING_CHOKE` shares 116 with the fire-and-forget one: the
  Taris rancor clutches its throat as the grenade bursts from its jaws,
  `k_ptar_rancorcs2`), a whirlwind `whirlwind`, TSL's Force Crush
  `crushdamage`. A confusion and a fright have none. A cutscene's states
  play the same.
- A scripted clip takes over as `Gob::Animate` has it (`acting::shown`,
  `acting::blended_in`): from its start, each node moved each frame by a
  weight toward the clip, the weight growing by the frame's share of the
  clip's transition time, so the pose before is mostly gone within about a
  quarter of a second. The pose before is the clip it replaces, which stays
  whole under the new one until that one has blended in (`Shows::shown`), so
  the body under the clips (JA's stance) never shows between two of them.
  A loop is whole for its time and fades over its transition time after
  it; the same loop played again as its time runs out (a conversation's
  lines, TSL's `101awake` afloat line after line) carries on rather than
  beginning anew (`Shows::follow`, `CARRIED_MS`). A clip played once holds
  its last frame while its action lasts (the Exile's sink lies at the
  tank's floor for the rest of its line), then fades in half its
  transition time. reone's rule (`kTransitionLength`, skipping to a quarter
  second before the transition time) is not the executables'. [verify] the
  frame rate the blend is reckoned at (60 here), and a looping clip's
  start: the executable carries over the phase of the clip before, here it
  starts at 0.
- TSL's other effects: `EffectBlind` (it neither sees nor hears: its
  perception skipped; the 50 % miss chance and visual 5002 not kept
  [verify: who rolls it]), `EffectTrueSeeing` (sees through invisibility)
  and `EffectPsychicStatic` (kept only: inert in the executable),
  `EffectInvisibility` (normal, darkness or improved, else no effect: its
  bearer unseen but by true seeing; one it attacks unseen loses its DEX
  bonus to Defense; a normal one ends as its bearer attacks),
  `EffectDamageReduction` (the highest amount off a weapon's physical hit
  below its power; a limit drained by each whole blow, the last taking off
  only what was left, `harm::reduced`), `EffectDamageShield` (each one
  strikes back at a melee attacker whose blow landed: its points and bonus,
  1 to 5 flat or 1d4 to 2d6, of its type; no `EFFECT_TYPE_…` names it),
  `EffectFury` (its bearer's weapon kills counted from 0, each +1 damage
  up to 6, `Effects::fury`), `EffectForceSight` and Fury's video rows on
  the controlled player's view (4; 7 to 9 by spell row,
  `Snapshot::video_effect_for`), `EffectForceBody` (a cast pays 50 / 40 /
  30 % of its cost from FP and as much from HP, castable only with more
  than one HP left after, `combat::effects::pay`), `EffectBodyFuel` (FP
  full each combat round's end, timed from its start [verify]),
  `EffectFactionModifier` (its bearer, never a player, of an NPC faction
  while it lasts, actions cleared; back as it ends, Force, Beast and Droid
  Confusion's globals set to 0), `EffectVPRegenModifier` (natural healing
  doubled per one, QUIRKS.md Q-0242), `EffectFPRegenModifier` (kept for
  TSL's FP regeneration, not yet kept), `EffectRegenerate` (its HP every
  interval from its start; the interval within 32.7 s). `RemoveEffectByExactMatch`
  takes off the first lasting effect of the kind and first two numbers
  given, nothing else compared; `GetIsImmune` reads immunity effects and
  worn items alone (an immunity to all counts; no feats, no mind umbrella;
  types 1 to 33).
- TSL's Mind Trick, Confusion and Fury, where their impact scripts run,
  are their scripts' (TSL's rules over JA's toggles, the owner's call): the
  one aimed at (`world::powers`, the crowd control's reach) or the caster
  takes the cast; JA's mind trick and rage stand in for K1's rows and a
  stage without scripts. Force Sight keeps JA's sight.
- Visual effects (`EffectVisualEffect`, `EffectBeam`) applied to a
  character become events on its fighter (`Outcome::Visual`,
  `combat::fighter::Visual`: the `visualeffects.2da` row, how long, a
  beam's source in `by` and body part), for the views; `ApplyEffectAtLocation`'s at their place
  (`Event::at`), on the caller's character (a module's or area's own at a
  place: not yet).
- Minigames' routines (`SWMG_*`) go to `script::minigame::call` first
  (`MINIGAMES.md`: the 25 K1 calls and their families, TSL's own
  (`SetJumpSpeed`, `PlayerApplyForce`, `DestroyMiniGameObject`,
  `GetSwoopUpgrade`, `GetTrackPosition`, `SetFollowerPosition`), the
  course's hooks as events); routed by name, they are not in the bound
  count below. `SWMG_SetPlayerInvincibility` and
  `SWMG_GetPlayerInvincibility` stop their script, as the executables do
  (QUIRKS.md Q-0257): no fault. The game's clock: `GetTimeHour`, `…Minute`, `…Second`,
  `…Millisecond` from sim time and the IFO's `Mod_MinPerHour` (2 where
  unsaid; the day from hour 0 [verify]); `EndGame` loses the game with its
  death screen, else ends it (`WORLD-STATE.md`, "The game's end");
  `FloatToString` with no decimals keeps its point ("4.": the swoop's
  heartbeat cuts it off) [verify in the game]. `CutsceneAttack`: the
  attacker faces its target for the round, a hit's damage applied so; a
  gunner fires it (`EVENTS.md`, scripted blows), at a door or placeable
  too, aimed 0.6 m above where it stands [verify] (the Endar Spire's
  room 5: a Sith shoots the fuel cylinder its script then blows up).
  `EffectForcePushed` and `EffectForcePushTargeted` push their target away
  from the location given, else from whoever applied it.
  - Outside a cast's impact script (a scene's blast, a story's shove) the
    effect always pushes its target.
  - Inside an impact script it depends on who delivered the cast, which the
    cast itself says (`script::CastDelivery`). In real-time combat the
    power's or the grenade's own delivery has already moved the targets, and
    the effect does nothing more. Classic combat has no such delivery, so the
    effect pushes its target. The script decides whom to push, as in the
    original games. It rolls Force Resistance and the Reflex save itself. This
    is also so for a cast in a conversation that began in Classic combat.
  - Under real-time movement a pushed character is knocked down and thrown at
    JA's first-level push strength (`world::pushed`).
  - Under Classic movement it slides straight back along the floor, as both
    original games move it (`world::slide`, `force.push.classic` in
    `data/rules/force.toml`). The first thing in its way stops it. That can
    be a wall, a closed door, an object, another character or the edge of the
    walkable floor. The slide goes up a step that a walk goes up. The height
    of the place that the push comes from does not matter. The character
    stays down for as long as the script's effect lasts and for `rise_ms`
    more, and it cannot act or walk before it stands. A script's walk goes on
    after that. A character that is already down slides too. A dead one does
    not. A script that moves the character elsewhere ends its slide.
  - Under Classic movement a creature that never moves, such as a turret,
    neither slides nor falls (`world::immobile`).
  - `EffectForcePushTargeted`'s second argument tells the original games to
    skip the look along the way. kjk ignores it and always looks.

  `GetFirstObjectInShape` and `GetNextObjectInShape` follow the same mark. In
  real-time combat an impact script gets the characters that the delivery
  caught. In Classic combat it gets every object of the asked type in the
  shape that the script names, from the least X coordinate up
  (`script::shapes`). A Classic grenade's script does the same, from the floor
  below the place where the grenade bursts. A character who is away from the
  area is not found. A cone with no length contains nobody. Neither original
  game looks at the line of sight argument, and the dead and the caster are in
  the list, because the scripts leave them out themselves.

  `GetFirstObjectInArea` and `GetNextObjectInArea` go through the area from the
  least X coordinate up. KOTOR keeps one place in the area's list for these two
  and for the shape routines (read in K1's program). A script may therefore
  begin with `GetFirstObjectInArea` and go on with `GetNextObjectInShape`,
  which takes up the list after that object and gives the ones in its own
  shape. KOTOR 2's repaired protocol droids blow up with such a script
  (`k_fab_prot_user`). kjk keeps the place for each caller. A search of a shape
  that runs inside a walk of the area does not move the walk's place, as it
  would in KOTOR.

  While a conversation holds the world, a party member's attacks, powers and
  throws are its `CutsceneAttack`'s alone (scene mode, `scene::ROLLS`: KOTOR
  rolls no party attack in a conversation; that this takes in powers and
  throws is [verify]).
- Items, inventories, equipment and gold (`script::items`):
  `WORLD-STATE.md`.
- Names (the whole-game sweep's most reached gaps): a plan reads the
  install's talk table (`dialog.tlk`, `vfs::resolver::TalkTable`, read
  once a base). K1's `GetModuleName` is the IFO's `Mod_Name` as the game
  shows it (K1's own text, `end_m01aa`). TSL's is the module's file name,
  which TSL's scripts compare (`101per`). TSL's own IFOs mostly read the
  same as the file name (`101PER`), but a mod's module may reuse another
  module's IFO, as Edge of Darkness's 091EBO does with 003EBO's. kjk's
  `GetName` of the module is its `Mod_Name` in both games. `GetName` of
  anything else is the object's own name (a creature's first and last
  names, another's `LocName` or `LocalizedName`), the area's `Name`, an
  item's; a player's character has none yet. `GetStringByStrRef` reads
  the talk table. The library's digest holds the lines its levels may
  read: its conversations' lines, its items' names, and every integer its
  scripts hold. A line of only spaces, a line with no text and an empty
  line all read as no line. A script gets an empty string for each, the
  library's digest holds each as no line, and a conversation times each as
  the shortest line. Aspyr's Mac K1 table and the Windows one differ in 47
  lines. One is the anti-aliasing option's description, which only the
  options screen shows. The other 46 hold one to five spaces on Windows
  and no text on the Mac. Conversations in the Endar Spire, on Taris, on
  the Leviathan, on the Unknown World and in some cutscene modules read
  some of these 46 lines, and both tables make the same levels there.
  Co-op compares no `dialog.tlk` file
  (`vfs::fingerprint::world_group`): the host's scripts decide, and a
  player reads its own lines.
- A global must be declared in `globalcat.2da`, with its kind. A script
  that sets one the table does not declare changes nothing, and a read of
  it gives 0, as both executables do (K1's logs "Script var BOOLEAN '…'
  not in catalogue!"). The game's log names, once a module, the globals
  its scripts set that the table does not declare
  (`Level::undeclared_globals`). The games' own scripts set a few
  (K1's Taris modules set `BenBount`, `Tar_JanicInv` and `ZelkaTk`). A
  mod's names there mean its `globalcat.2da` changes were not installed:
  K1 Restoration's swoop race then never starts, because its end script
  checks `K1R_SWOOPCHECK`, and the screen stays black, as it would in the
  original game.
- KOTOR 2 reads `globalcat.2da` from its first row to its last, and the
  first row of a name decides that global's kind. Its executable skips a
  row whose name an earlier row declared, in any case. It also skips a
  name of more than 21 letters, and a row of a kind that is full. It holds
  900 booleans, 1000 numbers, 100 locations and 5 strings. kjk reads
  KOTOR 2's table the same way (`session::sheets::globals`). KOTOR 1's
  executable has not been checked for these limits, so its table is read
  without them.
- TSL's number globals hold a signed byte: `IncrementGlobalNumber` and
  `DecrementGlobalNumber` past −128 or 127 leave the global as it was
  (the game warns). `RemoveHeartbeat` takes an object's heartbeat away
  (kept in the scripts' state, KJKV 12). `GetObjectPersonalSpace` is a
  creature's `appearance.2da` `perspace`.
- Locals (`Get/SetLocalBoolean`, `…Number`) are each object's; the
  module's and the area's are each module's own (their ids are one across
  modules). `ResetDialogState` keeps nothing.
- `ChangeToStandardFaction` sets the fighter's faction;
  `ChangeFactionByFaction` moves every non-party character of one
  faction to another (Korriban's academy turning on a spy);
  `AdjustReputation` makes the target's faction regard the source's as
  the source's regards the target's, moved and held to the scale as it is
  kept (`world.factions.highest`), as both executables do (`module::adjust`; with the player it is
  one standing both ways; a dead source, or one of the player's faction
  or the target's, changes nothing; a door's or placeable's own `Faction`
  counts as the source: Tatooine's "Sandperson Faction" placeable); `GetIsDead` of no object is TRUE, as Aurora's; `CancelCombat`
  leaves it with no one to fight and out of combat; `SurrenderToEnemies`
  makes the caller neutral and cancels its combat (Calo Nord's surrender
  before his detonator scene); `SetMinOneHP` sets the
  sheet's flag (the sheet rides in the snapshot from then on).
  `SetLightsaberPowered(who, override, powered, transition)` lights the
  character's blade when both `override` and `powered` are set and puts it
  out otherwise (the game then decides again, and out of a fight that is
  unlit); one act, not a hold (`COMBAT.md`'s **Lit**); a lit blade shows the saber in hand outside a fight
  (`weapons::armed`), growing as any blade does (Darth Bandon, unarmed
  until `ActionEquipItem` takes the double-bladed saber from his pack,
  half a second later lit, in the Endar Spire's last stand).
  Alignment is the sheet's too (the template's `GoodEvil`, 0 dark to 100
  light; a made character 50): `GetGoodEvilValue`, `GetAlignmentGoodEvil`
  (light from 70, dark to 30), `SetGoodEvilValue`, and `AdjustAlignment`
  (toward a side, or toward 50 and no further; TSL's party others move
  with the player's character unless its fourth argument is TRUE).
  `GetLastHostileActor` is the last to attack the object or cast a harmful
  power at it, never a dead or destroyed one. A character out of combat
  has none. TSL's executable clears it when a creature's combat state
  ends, which `CancelCombat` and a surrender also do. K1's is taken to do
  the same [verify], since its duelists talk after a stun duel. `GetPartyLeader` is
  party member 0: the companion made leader, else the first seat's
  character (`WORLD-STATE.md`: each seat still moves its own body); `GetUserActionsPending` is
  always false (a seat's commands act at once, never queued).
- Skills: both games' `GetSkillRank` is the rank as their executables read
  it (`CSWSCreatureStats::GetSkillRank` without its base-only flag,
  `stealth::rank`). It is the stored rank with what effects, worn items and
  feats add, plus the key ability's modifier (`skills.2da`'s `keyability`).
  It is 0 for a skill only the trained may use that the character has no
  ranks in, 0 for a skill it has no row for, and −1 for anything not a
  character. In TSL, Stealth counts one rank with Force Camouflage known;
  K1's executable has no such rule. TSL's `GetSkillRankBase` is the stored
  rank alone. The stored rank is what a level buys and what a save keeps.
  Items, effects and feats are never added into it, so a skill's cap at
  level-up (the level + 3, half that for a cross-class skill, TSL's
  `CSWCLevelUpStats::IncreaseSkillRank`) counts only the ranks bought.
  `GetHasSkill` a rank above 0 (reone, xoreos).
  Computer terminals: the games' own scripts price and take spikes
  (`DIALOGUE.md`, "Computers").
- Movies and module changes: `PlayMovie` and `StartNewModule`'s
  `sMovie1..6` are told to every seat as a screen (`SOUND.md`, "Movies");
  `StartNewModule` asks for the module change as a door's link would (the
  first seat asking, for everyone), arriving at the tagged waypoint.
- Fades: `SetGlobalFadeOut` and `SetGlobalFadeIn` (wait, length, colour)
  set the screen's fade everyone sees (`snapshot::Fade`, KJKS 34): from
  the call the screen holds as covered as it was for the wait, then
  ramps from there to the colour (out) or from there to clear (in) over
  the length, and stays so: a fade in over one already lifting goes on
  from where the screen is, never back to black (xoreos restarts it from
  the colour: a flash the owner saw at the Dantooine council's end, where
  `k_pdan_vandar01`'s deferred fade in follows the montage's first
  line's). The game's HUD hides while a fade covers any of the screen
  (`ui_view`), as it does in a conversation. The engine lifts a covering fade (an out) of its
  own accord, fading in from where the screen is over 1 s [verify the
  length]: a module loads under black (the "LevelLoad fade") and, once
  its arrival's scripts have run, that or their own fade out is lifted
  (`snapshot::WorldFadeIn`; `end_m01aa`'s own fade in, a 3 s hold, stands;
  `tar_m03af`'s `k_ptar_postswoop` cut to black after a race is lifted);
  `HoldWorldFadeInForDialog` there defers it to a conversation's start
  (`ebo_m41aa`: black until Carth speaks). Any conversation started lets
  go of that hold, even a bark, a one-liner or one with no entry to start
  from. The Ebon Hawk's vision talk after the last Star Map
  (`ebo_bast_vision`) has no line left to say, and the area fades in all
  the same (issue 645). A conversation starting (not a bark or a
  one-liner) lifts any covering fade too (`k_ptar_postrace`'s fade to
  black before Brejik's scene). A loaded game's area fades in, its hold
  gone, as the games keep neither the fade nor the hold in a save
  (`Snapshot::fade_in_as_loaded`). TSL's `SetFadeUntilScript` locks the
  fade standing: only `SetGlobalFadeIn` lifts it. [verify in the game]
  the moments: after the arrival's scripts, at a conversation's start.
  DLG nodes' own fades (`FadeType`): `DIALOGUE.md`, "Fades"; scripts and
  nodes set one fade, the last set wins. The game draws it over the scene, under the HUD and
  the conversation's bars, darkening as the game's blend on
  gamma-encoded values does (`fade_view`).
- Video effects: `EnableVideoEffect` (both games) keeps a
  `videoeffects.2da` row on everyone's screen until `DisableVideoEffect`
  or a conversation's end (TSL's `CGuiInGame::CloseDialog` disables it)
  (`Snapshot::video_effect`, KJKS 59; kept across modules, as the
  routine's "apply indefinitely" reads [verify]). A loaded game shows no
  video effect (`Save::world`). TSL's executable writes no save field for
  one: the only video field it names is `CamVidEffect`, which conversation
  files carry. A save made while a script's effect is on therefore loads
  untinted, as do this build's older saves that kept one. Neither reone
  nor xoreos implements them; the columns are read by name and by TSL's executable,
  which names `filmnoisetex` and carries the grey's channel weights
  (0.3086, 0.6094, 0.0820). `enablesaturation` pulls each pixel toward its
  grey by `saturation` and multiplies by `modulationred`/`green`/`blue`
  (TSL's `_pc` columns), K1's security camera and T3-M4's and HK-47's
  freelooks blue or red; `enablescannoise` adds the procedural film noise
  (`filmnoisetex.txi`: random channels scaled to 0.02). The launcher
  grades the last world camera's frame in its stored values, the fade's while
  it draws, before the screens (`video_effect`); the noise's scale on the screen and
  its order after the grade are [verify]. TSL's Force views
  (`enableclairvoyance`, `enableforcesight`, `enableclairvoyancefull`,
  `enablefury`) are carried but not drawn. TSL's prologue (`001ebo`)
  turns on T3-M4's freelook (row 1) as it opens.
- Animations (`asset_odyssey::creature::SCRIPTED_CLIPS`): the scripts'
  `ANIMATION_*` numbers are the same in both games (K1's stop at 32 and
  120), so one table names their clips; a body without the clip plays
  none. reone names most; the rest come from `animations.2da`'s rows
  whose name or description match, checked against the humanoid
  supermodels' clips (`s_male02`, `s_female02`…): `DEAD_PRONE` (30)
  `dead3`, the dead loop added with `KNEEL_TALK_ANGRY` and `_SAD` (31, 32:
  `kdtlkangry`, `kdtlksad`, rows 373–385 [verify]; TSL's medbay body lies
  on its bed in it); `SIT_AND_MEDITATE` (35) `meditatesit`;
  `MEDITATE_STAND` (46) `meditatestand`; `CHOKE_WORKING` (45) `choke`
  (TSL's looping choke, 116 being the fire-and-forget one too);
  `PAUSE_SCRATCH_HEAD`, `PAUSE_BORED` (102, 103) `pausesh`, `pausebrd`;
  `DIVE_ROLL` (123) `diveroll`. [verify]: `RAGE` (41)
  `forcerage` (a fire-and-forget row), `THROW_HIGH`/`LOW` (117, 118)
  `throwgren`/`throwgren1`, `FORCE_CAST` (121) `castout1`, `GET_LOW` and
  `GET_MID` (10, 11) the pick-ups `getfromgnd` and `getfromtbl` (rows 40,
  41), `PAUSE_DRUNK` (13) `pausepsn` (row 15 `Idle_Poisoned`, NWN's name
  for it). `READY` (19) is the body's wield's ready stance (`g<wield>r1`,
  a creature model's `creadyr`, as reone; drawn by the view,
  `game::acting::stance_of`). Where no row matches, both executables'
  `PlayAnimation` (read off the Mac builds) still picks one: `WORSHIP`
  (4) meditates, `VICTORY2`/`3` (109, 110) are `VICTORY`, and `CUSTOM01`
  (119) plays row 346's `usecomp`, which only the Taris rancor's model
  holds (it eats from the bone pile so); `DEACTIVATE` (20) the droid's
  looping `disabled` (row 270), not row 349's one-off `deactivate`; TSL's
  chair sits, `SIT_CHAIR`, `_DRINK`, `_PAZAK`, `_COMP1` and `_COMP2` (36
  to 40), the loops `animloop01` to `05` (rows 316 to 320, held by the
  humanoid models: Atton at the Ebon Hawk's helm); `CHECK_BODY` (33)
  `disablemine`; `SCREAM` (124) `forcerage`. The
  `kdtlk*` clips are in no model of either install. A creature model
  (`appearance.2da` `modeltype` S or L) is asked for each clip by its
  creature name first (`cpause1`, `cdie`, `cdead`, `cvictory`), as reone's
  `getFirstIfCreatureModel` asks, then by the shared name where its chain
  lacks that (Q-0136; `asset_odyssey::creature::creature_model`).
- Locks (`script::locks`): `GetLocked`, `SetLocked` (doors and
  placeables), `GetLockKeyRequired`, `GetLockLockable`, `GetLockUnlockDC`,
  `GetLockLockDC`, `GetLastUnlocked`, `GetLastLocked`, `ActionUnlockObject`,
  `ActionLockObject`, `GetIsDoorActionPossible` and `DoDoorAction` (open,
  unlock where the caller's Security reaches, and bash what blows may
  break; knock not yet): `WORLD-STATE.md`, Locks. `SetLocked` holds at
  once: the same step's scripts read the lock as they set it
  (`Out::locked`; Taris's Sith base cell panels flip, then read back all
  five).
- The combat AI's (`k_ai_master`, `k_inc_generic`; the playtests' most
  reached gaps): `GetLastAttackAction` is `ACTION_ATTACKOBJECT` for a
  creature's last attack (a blow, a combat feat's too) and
  `ACTION_CASTSPELL` for a Force power, noted as the queued attack or
  talent begins (`ACTION_INVALID` before any); `GetLastForcePowerUsed`,
  `GetLastCombatFeatUsed` their rows (−1 for none, a plain blow none).
  `GetTotalDamageDealt` is the hit points the caller's last damaged event
  took. `GetSpellTarget` is whom the creature's power under way is for,
  else whom its last power reached (companions turn on the leader's).
  `ActionMoveAwayFromObject` queues a run to a place `fMoveAwayRange` from
  what it flees, picked as it is asked for: straight away, else turned
  30° at a time, else half as far, the first a way leads to; nothing when
  it is that far already. `ActionFollowLeader` runs a companion back to
  its following distance of the leader (its mind follows on); others
  stay. `ActionEquipMostDamagingMelee`, `…Ranged` equip at once the
  weapon with the best average blow (dice and damage bonus) of that kind
  the caller wears or carries, else of the other kind, of those it has
  the feats to equip (`passive::may_equip`, as the equip screen): Brejik
  carries Bastila's lightsaber on Taris and keeps his own blade.
  `EffectAssuredHit`: `EVENTS.md`. `kjk script fighting k1`: 9 checks
  (`unk_m42aa`: an elder passes over the dark Jedi's saber it is
  untrained for). `PlaySound` is heard
  at the caller by every player (`SOUND.md`, "Scripts' sounds").
- TSL's own (the 2026-10-17 sweep): `GetIsXBox` is false (the PC build:
  TSL's tutorials pick their mouse-and-keyboard lines by it), the rumble
  routines do nothing, `SetForceAlwaysUpdate` and the AI levels change
  nothing (every object and mind is stepped every tick here),
  `EnableRendering` hides or shows a creature, door or placeable (and
  `WillNotRender` on a creature template starts it hidden), `RemoveEffectByID` takes off the lasting visuals of that
  `visualeffects.2da` row (`k_fab_fade_sp`'s fade-in shimmer; [verify]
  other effects' IDs), `EffectDisguise` lasts as a `Modifies::Disguise`
  (drawn as that appearance, read by `GetAppearanceType`),
  `HasLineOfSight` traces sight between the two places as given (the
  executable adds no height: scripts pass feet), 0.1 m clear of the floor
  they stand on, through the doors as they stand (`View::sees`; [verify]
  that its walkmesh and rooms' line-of-sight faces block as our solid
  geometry does), and `GetRandomDestination` picks as the executable does
  (`script::random_destination`): whole metres off along each axis within
  the range, on the floor there; while a body cannot walk straight to it
  (`View::walks`, `walk::straight`), three quarters as far, and under
  2.5 m turned a quarter either way or back at the first length (one in
  three each), 22 lines at most, given up under 1 m: the creature's place;
  (0, 0, 0) for one not a creature (QUIRKS.md Q-0249: a range of 0).
  `SetHealTarget` and `GetHealTarget` are a creature's only.
- TSL's party routines (`script::party`, read from TSL's exe): influence
  (`GetInfluence`, `SetInfluence`, `ModifyInfluence`) is one per
  companion of 12, set or moved within 0 to 100. It starts at
  `influence.2da`'s base (50) when the companion is made available
  (Kreia's -1 until set). It drives the companions' alignment, and TSL's
  `AdjustAlignment` moves only the one named (`WORLD-STATE.md`, "The party
  table"). Puppets
  (`AddAvailablePUPByTemplate`, `…ByObject`, `AssignPUP`,
  `SpawnAvailablePUP`, `AddPartyPuppet`, `GetPUPOwner`, `GetIsPuppet`,
  `SavePUPByObject`, `ActionFollowOwner`) are made available, given to a
  companion, made and joined, and a puppet follows its owner until its
  queue is cleared (`Action::FollowOwner`, `EVENTS.md`); `SetForfeitConditions`
  rules are broken by equips, item uses and a player's Force powers
  (`WORLD-STATE.md`, "Forfeit conditions"); `CancelPostDialogCharacterSwitch`
  has nothing to cancel (a companion's player speaks through it; TSL's
  hand-over to the player's own character for an object whose
  `PartyInteract` is off is not made here [verify]); `DisableHealthRegen` holds off the party's
  natural healing (`world::powers`: each `regeneration.2da` `TimePerHP`,
  the out-of-combat or in-combat base, the Constitution and Treat Injury
  (a droid's Repair) bonuses, more with the Regenerate feat);
  `SetOrientOnClick` false keeps a creature from turning to a player who
  uses it to start a conversation, and true lets it turn again, even one
  whose creature file says `NotReorienting` (it still turns at the start of
  each line, `DIALOGUE.md`); `IsMeditating` is false (only the meditative stance, which no
  action here takes, sets it).
- TSL's `ActionSwitchWeapons` (the party AI's `GN_CheckRangedPreferred`
  in `k_inc_generic`, compiled into 63 scripts: in Ranged Support it
  swaps to the second set's blaster when not hit by melee lately, to its
  blade when it is): queued, and when it comes to the front the caller's
  whole queue is cleared (what was queued after it too), its weapon sets
  exchanged at once (`WORLD-STATE.md`, "The second weapon set") and, in
  combat with a target, an attack on that target queued again, as the
  executable's `AIActionSwitchWeapons` does; no animation, no wait. A
  companion a seat drives takes no swap from its own AI. `GetItemInSlot`
  reads slots 18 and 19 (`INVENTORY_SLOT_RIGHTWEAPON2`, `…LEFTWEAPON2`).
  `kjk sim probes --only "weapon sets"`.
- Casts, skills and surrenders (TSL's executable, both games' scripts):
  `ActionCastSpellAtObject`, `…AtLocation`, `ActionCastFakeSpellAtObject`
  and `…AtLocation` queue a cast (`Action::Cast`; a row past `spells.2da`
  or a path type past 4 queues nothing; a fake one needs its caller
  commandable no more than knowing the power): the caster turns to its
  target and holds its hand out for the row's `conjtime` + `casttime`;
  then a real one is paid (Force Body's split, at its adjusted cost, what
  it lacks by then forgiven; none for `bCheat`) and its
  impact script runs at the target, a fake one does nothing more. A real
  one by a player, by one not commandable, or of a power it cannot cast
  (but a cheat's), does nothing. The row's own animations, visuals and
  projectile are not drawn [verify]. `ActionSurrenderToEnemies` queues the
  surrender `SurrenderToEnemies` makes, when it is reached; neither does
  anything for a player's character (the executable). `ActionUseSkill`
  acts at once, as the executable's: Stealth turns stealth mode off, or on
  where the player's stealth key would (ranks, a stealth unit, out of
  combat); the other skills are a counted gap. `FaceObjectAwayFromObject`
  turns its facer at once. `GetLastWeaponUsed` is the item its last attack
  that reached its target struck with (its right hand's, else its own
  weapons', else its gloves'; [verify] an off-hand blow), kept as the
  attacked event is raised; a door or placeable struck runs its
  `OnMeleeAttacked` first (the Peragus medbay door's plasma check).
  `GetBlockingDoor` is the shut door a creature's walk ran into, as its
  `OnBlocked` runs (`EVENTS.md`); `GetBlockingCreature` and
  `GetFoundEnemyCreature` are none: the walker steps round bodies itself,
  so `k_def_pathfail01` never runs. `GetInventoryDisturbItem` is the
  item last put into the container (one taken out is not kept).
- TSL's combat and Force routines (`script::force`, `script::traps`; its
  executable's commands): the
  spell book (`GetSpellBaseForcePointCost`, the row's `forcepoints`;
  `GetSpellFormMask`; `GetSpellAcquired`, known whatever it costs, where
  `GetHasSpell` asks it be paid for at its adjusted cost; `GrantSpell`,
  known from now), the Forms (`IsFormActive`, a lightsaber Form only with a
  lightsaber in the right hand; `SetCurrentForm`, a power it knows;
  `COMBAT.md`, "TSL's Forms"), `IsInTotalDefense` (no stance is ever taken
  here: false), bonus Force points (`AddBonusForcePoints`,
  `SetBonusForcePoints`, `GetBonusForcePoints`: the sheet's
  `BonusForcePoints`, added to a Force user's most FP, told to a player's
  character in the status summary as its executable does, QUIRKS.md
  Q-0247), the story's stat changes on the stored sheet
  (`AdjustCreatureAttributes`: the score a byte that wraps, Q-0250, a
  Constitution change moving the most and the current hit points by the
  modifier's change a level; a Force user's most FP follows Wisdom by
  itself, `Sheet::force_points`;
  `AdjustCreatureSkills`, none below 0, Q-0251;
  `Modify…SavingThrowBase`: the sheet's `fortbonus`, `refbonus`,
  `willbonus`, read from templates too), `GetSkillRankBase`,
  `GetRacialSubType` (−1 for an object not a creature, 0 for none),
  `IsRunning`, `GetCombatActionsPending` (anything in its queue), fake
  combat (`SetFakeCombatState`: out of a real fight, held until let go;
  weapon out, no combat round, in combat to `GetIsInCombat` unless its
  second argument asks for real combat; `Fighter::fake_until`),
  `CreatureFlourishWeapon` (once a second: the blade lit, fake combat for
  8 s), `ForceHeartbeat` (its heartbeat script at once, its period from
  then: `State::beats`), mines (`GetOwnerDemolitionsSkill`, the
  Demolitions its setter had; `SpawnMine`, a mine of a `traps.2da` row at
  a place, its DCs the row's and those given, the creator's or hostile,
  seen by no one; `DetonateMine`, taken away, the blast its caller's
  script's) and `EffectFPRegenModifier` (`COMBAT.md`).
- Presentation and flow (`script::presentation`, from TSL's
  executable and K1's where it has the routine): `RoundsToSeconds` is `n`
  × 3.0 (not the nss's 6.0: QUIRKS Q-0238), `TurnsToSeconds` ten rounds,
  `HoursToSeconds` the IFO's minutes; `AngleToVector` the unit vector of
  degrees; `GetGameDifficulty` 1 (Normal) until a difficulty option
  exists; `IsMoviePlaying` 0 (the games' movies hold the script). TSL's
  `QueueMovie` keeps the movie and its own skip in a queue no module
  change or save touches (the client application's), queueing `MalMov12`
  or `MalMov14` raises `GBL_GAME_COMPLETE` by one; `PlayMovieQueue` tells
  every player the queue in order as one run and empties it (its
  `nAllowSkips` never read: Q-0237; `SOUND.md`, "Movies"). `NoClicksFor`
  holds off a click on a placeable and a click to talk (doors not) until
  its game time is up (`world::uses`; not saved). `ActionBarkString`
  queues the caller's bark (`Action::Bark`), refused while a conversation
  holds the world; `BarkString` is dropped then too (both games'
  executables). A conversation beginning takes its owner and listener out
  of stealth (both games) unless TSL's `SetKeepStealthInDialog` holds (not
  saved). `DisplayFeedBackText` floats its `feedbacktext.2da` line over the
  object for 5 s (`Progress::feedback`). `ShowTutorialWindow` shows a
  `tutorial.2da` row's window once (`Party::tutorials`, the exe's
  `PT_TUT_WND_SHOWN`; Q-0239), not while a conversation holds the world,
  not where `Message_PC0` is blank; each player's "Tutorial Popups" option
  (`feedback.tutorials`, on) keeps it off its screen. TSL's `DisableMap`
  jams the map (`Party::no_map`, saved), `SetDisableTransit` sets the
  area's `DisableTransit` (saved, else the ARE's), `SetReturnStrref` the
  map page's return button (`k_sup_guiopen`, which the host runs each
  time a seat opens an in-game screen, `Action::ScreenOpened`, sets it
  anew; KOTOR does not save it, ours does, as the snapshot carries all
  three: `Screens`). K1's `ShowTutorialWindow` takes a window number, 0 to
  2, for its rows 9, 40 and 42 (its executable's table). `ChangeObjectAppearance`
  gives a creature not in a disguise an appearance for good and stands it
  where its body fits; `DuplicateHeadAppearance` the head of the other's
  appearance (`appearance.2da` `normalhead`); both ride the fighter
  (`combat::Look`) and `GetAppearanceType` reads the first.
  `PlayOverlayAnimation` plays only 123, the dive roll (`animations.2da`
  `diveroll`, the exe's overlay id 10509 mapped), at once.
  `YavinHackDoorClose` shuts a door at once, no event; TSL's
  `SoundObjectSetPosition` moves a sound object, `SoundObjectGetPitchVariance`
  reads its UTS's `PitchVariation`; `DisplayDatapad` shows the item's
  `DescIdentified` in a message box to every player and sets its local
  boolean 94 (no pause). `SetInputClass`, `UnlockAllSongs`, `PauseGame`,
  `EnableRain` and `ShowDemoScreen` change nothing (a pause is a player's
  own here: the co-op break is never a script's).
- The UTE encounters' routines, both games (`COMBAT.md`, "UTE
  encounters"): `GetEncounterActive`/`SetEncounterActive` (made active, it
  spawns at once if a qualifying creature already stands in it; not
  un-started), `Get/SetEncounterSpawnsMax` (`Respawns`),
  `Get/SetEncounterSpawnsCurrent` (resets done),
  `SetEncounterDifficulty` (`encdifficulty.2da`'s value for the row; no
  table 0, a row past it no change) and `GetEncounterDifficulty` (the
  value); an object that is no encounter reads 0 and takes nothing.
  `GetIsEncounterCreature` is 1 for a creature an encounter made while its
  link stands (not across a save, QUIRKS.md Q-0261); `GetEnteringObject`
  in an encounter's script its last to come in; `GetFirst/NextInPersistentObject`
  on an encounter the area's objects of the type over its outline.
  `kjk sim probes --only "ute encounters"`.
- `SetItemNonEquippable`: a player's equip of the item refused; one worn
  stays worn [verify]. `YavinHackCloseDoor`: the door shut at once, no walk
  to it.
- K1's own scripts' last (`script::rare`), each as both executables run
  it: `GetHasInventory` (creatures and stores; a placeable by its
  `HasInventory`; no item, as no base item of either game is a container);
  `GetInventoryDisturbType` (a container's item taken `REMOVED`, put in
  `ADDED`, `world::scripts`); `GetItemActivated` and `GetItemActivator`
  invalid (only `EventActivateItem`'s event sets them, and no script builds
  one); `ChangeItemCost` (a base item's multiplier on every item of it,
  stores and `GetGoldPieceValue` included, the fraction cut off; not saved,
  as the executables keep it on the base item); `AddToParty`,
  `RemoveFromParty` nothing (NWN's player parties: no companion is a
  player character); `SetAvailableNPCId` (slot 0 to 11's creature);
  `PlayVisualAreaEffect` (an instant visual at the place); the blaster
  deflection effects kept and walked, changing no deflection, of no effect
  type; `GetDamageDealtByType` (a creature's last damage: its total after
  resistances for a type it had, else -1; 0 for no single type);
  `GetMetaMagicFeat` (255 before a cast, 0 after); `GetSubScreenID` (the
  page a seat shows, `Action::SubScreen`, which runs `k_pend_screenchg` as
  both executables' in-game GUI does); `SetButtonMashCheck` and
  `GetButtonMashCheck` (a number kept, not saved); `SetMusicVolume` (the
  host's music, clamped to 0 to 1, until the settings set it); `GetCheatCode`
  0 (K1's console cheat `dancedancemalak` is not here). `kjk sim probes
  --only "mod routines"`.
- What runs them, and the action queues: `EVENTS.md`. The routines bound
  (`script::engine`'s `bound!` table; `kjk script coverage` counts each
  game's) are (globals, locals, objects by tag, party, positions, locations, HP,
  deferral, events, actions, perception, factions and characters, the
  combat AI's, effects, items, sounds, movies, fades, module changes,
  conversations, locks, random and dice, strings, names); every other
  routine is a gap: its type's empty value, counted.

```bash
kjk script check k1                     # every script decodes, writes back
kjk script dis k1 k_pend_door02 --module end_m01aa
kjk script run k1                       # all of them on stand-in routines
kjk script probes                       # the VM's probes (test script_vm)
kjk script coverage k1 end_m01aa --seconds 20 [--trace]
kjk script impacts k1                   # k_sp1_generic per power, recorded
kjk script sweep k1 [--seconds 10]      # every module: gaps ranked, faults
kjk script effects k1                   # the effects engine end to end
kjk script items k1                     # items end to end (WORLD-STATE.md)
kjk script equip k1                     # taking and equipping end to end
kjk script stores k1                    # stores end to end
kjk script traps k1 [module]            # mines, Awareness, Demolitions end to end
kjk script party k1                     # the party table end to end
kjk script security k1 [module]         # locks and Security end to end
kjk script journal k1                   # the journal end to end
kjk script xp k1                        # experience end to end
kjk script levels k1                    # levels end to end
kjk script routines tsl 101per          # the sweep's most reached, end to end
kjk script fighting k1                  # the combat AI's routines, end to end
```

### Power and feat rows in scripts

The sim names every `spells.2da` and `feat.2da` row by its canonical
number (`rules::rows`, `docs/VFS.md`). A script of the game or of a mod
names the install's row numbers, because a patcher compiles a mod's
scripts with the numbers of the rows it appended. KOTOR 2's impact scripts
lent to a KOTOR 1 install name KOTOR 2's numbers, which are the canonical
ones. The resolver tells a lent script by the layer it is read from
(`vfs::lent::lent_script`).

When a script that names install rows calls a routine, each argument that
is a row is made canonical before the routine runs, and a row the routine
returns is made an install row again (`sim::script::rows`). The routines
that take a row are GetHasSpell, GetHasSpellEffect, GetSpellAcquired,
GrantSpell, TalentSpell, EventSpellCastAt, EffectSpellImmunity,
GetSpellBaseForcePointCost, GetSpellFormMask, the four ActionCastSpell and
ActionCastFakeSpell routines, IsFormActive and SetCurrentForm (KOTOR 2's
forms are `spells.2da` rows), GetHasFeat, GetFeatAcquired,
GetHasFeatEffect, GrantFeat, TalentFeat, ActionUseFeat, and
GetCreatureTalentBest's excluded row. The routines that return a row are
GetSpellId, GetLastSpell, GetEffectSpellId, GetLastForcePowerUsed,
GetLastCombatFeatUsed, GetMetaMagicFeat and GetIdFromTalent. A number past
the install's table, such as -1, passes unchanged. On an install without a
mod's rows the numbers are the same, and nothing is translated.

### The routines left unbound

K1 binds 641 of its 772 routines, TSL 742 of its 877 (`sim::script::bound`:
the `bound!` table and the minigames' routines `script::minigame` answers).
No script shipped with either game calls an unbound routine, and neither
does TSLRCM (TSL's Steam Workshop item 485537937): PRs 167 and 169 bound
the last it called.

Mods that add Force powers write impact scripts of their own, and those
may call routines the games' own scripts never do. These are bound for
them:

- `EffectConfused` and `EffectFrightened` give KOTOR's confused and
  frightened states (`combat::effects::state`), which immunities refuse as
  the executables do.
- `EffectForceResistanceDecrease` lowers the Force resistance a target has
  from effects.
- `EffectSeeInvisible` is KOTOR's true seeing.
- `MagicalEffect`, `SupernaturalEffect` and `ExtraordinaryEffect` return the
  effect with that subtype. Every effect starts as a magical one, and a link
  made with `EffectLinkEffects` is magical again. All the parts of an effect
  have its subtype when it is applied (`Lasting::subtype`). The subtype
  changes nothing about what an effect does.
- `VersusAlignmentEffect` and `VersusRacialTypeEffect` return the effect they
  are given. The restriction to an alignment or a race is not kept.
- `GetEffectSubType` answers the effect's subtype, for an effect on a
  character and for one that is not applied yet. Mods use it to find their own
  effect and remove it before they apply it again.
  `GetEffectDurationType` answers permanent for an effect that runs until
  it is removed, and temporary for one that runs for a time.
- `TouchAttackMelee` and `TouchAttackRanged` roll a d20 plus the attacker's
  base attack bonus, its attack effects and its STR modifier (DEX for a
  ranged one) against the target's defence. A 1 misses and a 20 is a
  critical hit. They answer 0 for a miss, 1 for a hit and 2 for a critical
  hit.
- `SetForcePowerUnsuccessful` marks the creature's last power as not
  successful, so `GetWasForcePowerSuccessful` answers false. The feedback
  line it names is not shown.
- `GetHasFeatEffect`, `GetAreaOfEffectCreator` and `GetSpellCastItem` are
  bound as documented no-ops. No effect here comes from a feat, nothing
  places an area of effect, and a power's impact never runs from an item.
  They answer false or no object.

A script that calls a routine still unbound goes on running. The call
returns its type's empty value, and an action call still takes its place in
the queue. An effect whose routine is unbound is applied as nothing. The
first such call of each routine prints one warning on the standard error,
naming the routine and the script that called it (`script::unbound`).

What is left, read off each game's `nwscript.nss` and `sim::script::bound`,
are mostly NWN's leftovers. K1's 128, grouped; TSL leaves the same 128 and
4 of its own:

- Debug and logging (6): `PrintFloat`, `PrintInteger`, `PrintObject`, `PrintVector`, `WriteTimestampedLogEntry`, `ExportAllCharacters`.
- NWN's clock and units (7): `SetTime`, `GetIsDay`, `GetIsNight`, `GetIsDawn`, `GetIsDusk`, `FeetToMeters`, `YardsToMeters`.
- NWN's effects (6): `EffectAreaOfEffect`, `EffectHitPointChangeWhenDying`, `EffectDispelMagicAll`, `EffectDispelMagicBest`, `EffectTimeStop`, `EffectSpellLevelAbsorption`. A script gets an effect from each, and the effect does nothing.
- Combat (10): `GetGoingToBeAttackedBy`, `GetLastAttackType`, `GetLastAttackMode`, `GetIsWeaponEffective`, `GetWeaponRanged`, `GetItemACValue`, `GetMovementRate`, `GetDifficultyModifier`, `GetFirstAttacker`, `GetNextAttacker`.
- Faction statistics (11): `GetFactionWeakestMember`, `GetFactionStrongestMember`, `GetFactionMostDamagedMember`, `GetFactionLeastDamagedMember`, `GetFactionGold`, `GetFactionAverageGoodEvilAlignment`, `GetFactionAverageLevel`, `GetFactionAverageXP`, `GetFactionMostFrequentClass`, `GetFactionWorstAC`, `GetFactionBestAC`.
- Strings, maths and places (8): `TestStringAgainstPattern`, `GetMatchedSubstring`, `GetMatchedSubstringsCount`, `RandomName`, `GetDistanceBetweenLocations2D`, `GetNearestCreatureToLocation`, `GetNearestObjectToLocation`, `GetStartingLocation`.
- Objects and items (14): `GetLastItemEquipped`, `GetTransitionTarget`, `SetAreaTransitionBMP`, `GetModuleItemAcquiredFrom`, `GetModuleItemLostBy`, `GetIsPlayableRacialType`, `GetLockKeyTag`, `EventActivateItem`, `GetItemActivatedTargetLocation`, `GetItemActivatedTarget`, `GetPlaceableIllumination`, `SetPlaceableIllumination`, `GetIsPlaceableObjectActionPossible`, `DoPlaceableObjectAction`.
- NWN's players and associates (6): `GetLastAssociateCommand`, `SetAssociateListenPatterns`, `GetLastPlayerDying`, `GetLastRespawnButtonPresser`, `GetPCLevellingUp`, `SetFormation`.
- Actions and conversations (6): `ActionSpeakStringByStrRef`, `ActionMoveAwayFromLocation`, `EventConversation`, `CutsceneMove`, `GetLastConversation`, `GetStrRefSoundDuration`.
- Camera, screens and sound (9): `SetCameraFacing`, `SetCameraMode`, `PopUpGUIPanel`, `SetTutorialWindowsEnabled`, `MusicBackgroundSetDelay`, `SoundObjectGetFixedVariance`, `SoundObjectSetPitchVariance`, `SetAreaFogColor`, `SuppressStatusSummaryEntry`.
- The journal's world entries (6): `AddJournalWorldEntry`, `AddJournalWorldEntryStrref`, `DeleteJournalWorldAllEntries`, `DeleteJournalWorldEntry`, `DeleteJournalWorldEntryStrref`, `SetJournalQuestEntryPicture`.
- Minigames (`SWMG_`, none answered by `script::minigame`) (39): `GetLastEvent`, `GetLastEventModelName`, `GetObjectByName`, `GetLastBulletFiredDamage`, `GetLastBulletFiredTarget`, `GetGunBankCount`, `GetGunBankBulletModel`, `GetGunBankGunModel`, `GetGunBankDamage`, `GetGunBankTimeBetweenShots`, `GetGunBankLifespan`, `GetGunBankSpeed`, `GetGunBankTarget`, `SetGunBankBulletModel`, `SetGunBankGunModel`, `SetGunBankDamage`, `SetGunBankTimeBetweenShots`, `SetGunBankLifespan`, `SetGunBankSpeed`, `SetGunBankTarget`, `GetLastBulletHitPart`, `IsGunBankTargetting`, `SetPlayerOrigin`, `GetGunBankHorizontalSpread`, `GetGunBankVerticalSpread`, `GetGunBankSensingRadius`, `GetGunBankInaccuracy`, `SetGunBankHorizontalSpread`, `SetGunBankVerticalSpread`, `SetGunBankSensingRadius`, `SetGunBankInaccuracy`, `GetSoundFrequency`, `SetSoundFrequency`, `GetSoundFrequencyIsRandom`, `SetSoundFrequencyIsRandom`, `GetSoundVolume`, `SetSoundVolume`, `GetPlayerTunnelInfinite`, `SetPlayerTunnelInfinite`.
- TSL's alone (4): `GetItemComponent`, `GetItemComponentPieceValue`, `GetChemicals`, `GetChemicalPieceValue`.

```bash
kjk script check k1 --unbound           # the count, then every unbound routine
kjk script check tsl --unbound
```

### Mod bugs kjk patches

kjk patches a bug in a mod's script only when the owner agrees to it, and
each patch is a quirk fixed in `QUIRKS.md`. A patch is our own data, never
code that names a module, a script or a tag. It is a line in the module's
encounter file (`data/encounters/<game>/<module>.encounter`,
`session::encounters`), which changes the module's objects when the module
is planned. The engine's rules stay the same for every module.

A `spare_lock <tag> <script>` line names a door or placeable and a script.
That script's `SetLocked` never locks the object
(`ObjectData::spared_locks`). Other scripts still lock it, and the script
still locks every other object.

- TSLRCM's ambush in the Nar Shaddaa docks (`k_303_zattack`, Q-0721)
  locks every door in the area, including the flophouse door to Mira's
  apartment. That door is the apartment's only way out. A party inside the
  apartment with that door closed could never leave.
  `data/encounters/tsl/303nar.encounter` spares the flophouse door from
  that script.
