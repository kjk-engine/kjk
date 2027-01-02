# KOTOR parity fixes

This file collects the problems the owner reported while playing K1 in kjk's
Classic KOTOR mode, starting on 10 December 2026. Each report gets four parts:
1. **Reported problem.** The owner's words, and what the report's screenshot
   and data show.
2. **What we think the problem is.** The cause in kjk, with file and line
   references.
3. **How the original game does it.** The original's behaviour, checked in
   the decompilation.
4. **How kjk should do it.** The fix design, where it belongs, and the test
   that would prove it.

None of these fixes has been made yet. A fix should be made only after the
check against the original that its section gives. New reports are added to
this file the same way.

## Sources

- **The reports.** Each report is an in-game bug report, named by its zip file
  (kjk-report-20261210-HHMMSS). All of them come from one K1 session on the
  Endar Spire, started with
  `kjk play --profile profiles/classic-k1.toml --stage end_m01aa`. The build
  was 8867bbd46 with this branch's uncommitted changes. The player was kjk's
  default level-1 soldier.
- **The original's code.** The decompilation is
  [mattlgroff/swkotor1-reconstruction](https://github.com/mattlgroff/swkotor1-reconstruction)
  at commit ac462c8. It reconstructs the GOG Windows 1.03 swkotor.exe of K1.
  Every decompilation path in this file is relative to that repository's root.
  - A path that starts with `matching/` is a function rebuilt to the
    original's exact bytes. Its status file marks it MATCH, or NONMATCH while
    the rebuild is not exact yet.
  - A path that starts with `src/` is the playable reconstruction. It is
    not proven byte for byte.
  - This file gives no memory addresses of the original, as the rule in
    `AGENTS.md` asks. A function is found by its name and its path. An
    unnamed field is named by its offset in its object, because the
    decompilation gives it no other name.
- **kjk's code.** kjk paths are relative to this repository's root. The line
  numbers are from the working tree of 10 December 2026, so they will move as
  the code changes.
- **K1 only.** The decompilation covers K1. A TSL behaviour counts as
  unchecked unless its section says otherwise. The Mac TSL binary in the
  Steam install keeps its C++ symbol names, so a TSL behaviour can be checked
  in its disassembly with `objdump` or `otool`.
- **Clean room.** This file describes the original's behaviour in our own
  words. It names functions, fields, offsets and constants, but it copies no
  decompiled code, because kjk is MIT licensed and clean-room.

## Review on 10 December 2026

An outside reviewer, Gemini 4 Neon, checked every section of this file against
the decompilation and kjk's code. The reviewer made 60 findings. Three more
agents then checked each finding against the code. They confirmed 46
findings, found 13 partly right and rejected 1. This file now includes every
confirmed and partly right correction. These are the main ones.

- **R8 and R12.** The scripted blaster shots are lost because the Classic
  mode's ground movement clears the attack button that the scene sets.
  Headless runs proved this in room 3 and room 5. The put-away weapon check is
  not the cause.
- **R14 and R15.** The two sections proposed different fixes for the Enemy
  Sighted pause. R15 now has one combined fix, and R14 points to it.
- **R1.** The soles are 0.61 m below a creature's position in metres. The
  first proposal used a helper that expects Jedi Academy units.
- **R2.** K1 floats "miss" over the target for every melee blow by the
  player's character that does not hit. That includes a miss, a parry and a
  dodge.
- **R5.** The field that makes an object show the Open action marks a
  container. It does not mark every usable placeable.
- **R7.** The character says the Security line once, after arriving at the
  door. Nothing is said while the character walks there.
- **R10 and R16.** A defender loses their Dexterity bonus against an attacker
  they have not seen. They keep a negative Dexterity only against an attacker
  hidden by an invisibility or stealth effect.
- **R13.** The hover brackets also show on the selected target.
- **R15.** Pause reason 10 changes the banner to "Action added to queue". It
  is not an automatic pause.
- **R17.** The injured walk and run must be chosen before the stealth and
  rifle animations.
- **R21.** The reset at a mode switch belongs in the function that runs on
  every locomotion switch, which can reach the legs and torso.
- **Tests.** Every proposed test is now an approved test in
  `crates/approved_tests`, as `AGENTS.md` requires.

## Implementation status on 10 December 2026

The owner asked for every fix to be implemented. Six agents did the work on
10 December 2026, and nothing is committed. Each agent checked the original's
behaviour in the decompilation before it changed anything, and every game run
was headless.

| Report | Status | What is left |
|---|---|---|
| R1 | Done | Nothing. The engine reads each creature's reticle point from the `head_g` node of its posed model and gives it to view mods. The name block is measured from the soles. |
| R2 | Done | Nothing. "miss" floats as K1 floats it. The extra words are behind an option that the Classic profile leaves off. |
| R3 | Done | Nothing. A selection follows K1's 30 m rule. The pointer goes back to its place when the container screen closes, which rests on a reconstructed function. |
| R4 | Partly done | The rooms are picked on the frame of a camera cut. The cause of the 2-second freeze was not found, and no run reproduced it. |
| R5 | Done | Nothing. A friendly creature shows only its name and health bar. |
| R6 | Done | The name bar is fitted to its text in K1's floating target block. The block at the top centre is not fitted. |
| R7 | Done | Nothing. The target menu stays on the door for the whole Security attempt. |
| R8 | Done | Nothing. The scripted shots fire in the Classic mode. |
| R9 | Done | The exception for K1's special attack 10109 is not done, because the field that chooses its branch has no name in the decompilation. |
| R10 | Partly done | K1's dice, K1's order of immunity, resistance and toughness, and K1's difficulty scaling are in. A Classic K1 run starts as K1's own level-1 soldier. Damage reduction needs new engine fields. How K1 resists a weapon's extra damage types is not confirmed. TSL keeps kjk's dice. |
| R11 | Done | Nothing. Animations blend over each animation's transition time, and drawn weapons use their own walk and run. |
| R12 | Done | Nothing. |
| R13 | Done | Nothing. Hover and selection are separate. The first click selects, and the second click acts. |
| R14 | Done | Nothing. The Enemy Sighted part is done in R15. |
| R15 | Done | Nothing. The Enemy Sighted pause follows K1. The door delay is in, without K1's bug. K1's Target Changed and Menu Used pauses are added. |
| R16 | Done | Nothing. Dexterity and the dodge bonus from effects count only against an attacker the defender has seen. The dodge bonus is capped at +10. |
| R17 | Done | Nothing. A character is injured below 20% of its hit points, and the injured walk and run are used. |
| R18 | Partly done | K1's four slots and their lists are in, and grenades are in the hostile target's third column with a count. The mine slot stays empty, because kjk has no mine item. |
| R19 | Done | Nothing. |
| R20 | Done | Nothing. Each Classic blaster shot makes its sound. |
| R21 | Partly done | A mode switch resets the roll, the legs and the torso, and F7 saves the chosen mode. The cause of the upright roll stab is not proved. |
| R22 | Done | Nothing. In the Classic mode, the target columns use K1's own frames, and an empty column is drawn at 50% opacity. |
| R23 | Done | Nothing. See the one difference from the decompiled code below. |

**Checks run on 10 December 2026.** A verification agent ran every check
headless on the finished work.
- The release build passed.
- Clippy on the whole workspace found no warnings. The formatting check
  passed.
- `cargo xtask publish-check` found nothing in 2663 files.
- The approved tests passed 617 of 617 without features, and 708 of 708 with
  the `wasm` and `script-mods` features.
- All 22 golden scenarios passed, including g11 in K1 and in TSL.
- The TSL hybrid chain met all 68 routes.
- The K1 hybrid chain met 25 of 29 routes. The route unknown_world_temple
  stopped after its 25-enemy fight, because the player stuck at a wall corner
  in the Classic mode's ground movement. The three routes after it were
  skipped. A fix is in progress.
- The verification agent fixed one problem that today's work caused. The new
  target reticle took mouse clicks, so clicks on an enemy's upper body went to
  the HUD. K1's reticle is a plain label that never takes mouse input, and
  kjk's reticle now lets clicks through.

**Choices made for the open decisions.** The owner asked for everything to be
implemented. Where the owner had not chosen, the agents followed K1 wherever it
affects gameplay.
- A selected object stays selected within 30 m and in sight (R3).
- The target menu stays on the door during a Security attempt (R7).
- In co-op, the sight of any character a player controls counts for Enemy
  Sighted, and the party shares one memory (R15).
- K1's Target Changed and Menu Used pauses are added. kjk's three extra pauses
  stay, and they stay off by default (R15).
- K1's bug in the door delay is not copied (R15). `QUIRKS.md` records this as
  Q-0771.
- The extra floating words are behind an option that is off in the Classic
  profile (R2, R16).
- A Classic K1 run starts as K1's own level-1 soldier. The old soldier stays
  for developer tests (R10).
- Dexterity against an unseen attacker follows K1 (R16).
- The rooms are picked on the frame of a camera cut (R4). `QUIRKS.md` records
  this as Q-0770.
- The Enemy Sighted pause uses 30 m from the player-controlled character (R14,
  R15).
- The action slots stay where the KOTOR 2 layout puts them (R18).
- The reticle uses the `head_g` node, read through a new view call (R1).
- The gamepad soft lock, Q and E cycling, the gamepad column highlight and the
  steady hover option stay. A click on empty ground keeps the target, and
  kjk's old clearing is an option that is off by default (R13, R22, R23).
- In K1, the target columns use K1's own frame textures (R22).

**One difference from the decompiled code (R23).** For a selected target
behind the camera in the top half of the screen, the decompiled code places
the edge arrow from half the screen's height. That makes the arrow jump at the
middle of the screen. kjk uses the full height, as KOTOR 2 does. The owner
should confirm this difference.

## How sure each claim is

- **Confirmed** means that the decompiled function shows the behaviour
  directly.
- **Likely** means that the code supports the claim, but the meaning of a
  field or a detail at run time is not proven.
- A point that the decompilation does not settle is marked as open, together
  with what would settle it.
- A claim about kjk that a run proved says so. Otherwise it was read in the
  code.

## Reports

| Report | Zip | Area | Problem | State |
|---|---|---|---|---|
| R1 | kjk-report-20261210-060508 | A | The reticle and Trask's name sit far above him | Checked |
| R2 | kjk-report-20261210-060524 | C | "Miss" appears when the report button is pressed | Checked |
| R3 | kjk-report-20261210-060551 | B | The footlocker's box stays on screen after walking away | Checked |
| R4 | kjk-report-20261210-060708 | E | Carth is frozen on a black background before the hologram scene | Checked |
| R5 | kjk-report-20261210-060755 | A | Hovering Trask shows the speak icon instead of only his name | Checked |
| R6 | kjk-report-20261210-060845 | B | The name box over doors and footlockers is too tall | Checked |
| R7 | kjk-report-20261210-060921 | B | The door's box hides and comes back during a Security attempt | Checked |
| R8 | kjk-report-20261210-060952 | D | Soldiers in the first scripted scene fire no blaster bolts | Checked |
| R9 | kjk-report-20261210-061024 | E | The character slides, frozen, when running to attack | Checked |
| R10 | kjk-report-20261210-061053 | C | Sith troopers die at once, so are the dice right | Checked |
| R11 | kjk-report-20261210-061341 | E | Standing with a weapon out, then running, snaps with no blend | Checked |
| R12 | kjk-report-20261210-061501 | D | No weapon fires a blaster bolt | Checked |
| R13 | kjk-report-20261210-061708 | A, B | Selection works on hover instead of on click, and looting in combat | Checked |
| R14 | kjk-report-20261210-061801 | E | The character does not walk to the enemy although an attack is queued | Checked |
| R15 | kjk-report-20261210-061846 | F | Enemy Sighted keeps pausing the game during combat | Checked |
| R16 | kjk-report-20261210-062119 | C | Every enemy seems to miss the player | Checked |
| R17 | kjk-report-20261210-062235 | E | There is no injured run when the character is hurt | Checked |
| R18 | kjk-report-20261210-062322 | A | Grenades show in the action bar of the real-time mode | Checked |
| R19 | kjk-report-20261210-062940 | D | A woman is stunned during the end_cut04 fight | Checked |
| R20 | kjk-report-20261210-063047 | D | Blasters make no sound | Checked |
| R21 | kjk-report-20261210-063157 | G | The action mode's roll attack snaps into the combat-ready stance | Checked |
| R22 | kjk-report-20261210-063234 | A | The grenade icon over enemies has a blue outline | Checked |
| R23 | kjk-report-20261210-063323 | A | The hover jumps between enemies in a crowd | Checked |
| V1 | none | D | The Jedi of the end_cut04 duel never uses its medpac after an imported save | Checked and fixed |

V1 is not one of the owner's reports. The work on importing original saves
found it on 13 December 2026, and its section is the last one in this file.

The areas are:
- **A.** Targeting, the reticle and the HUD.
- **B.** Containers and doors.
- **C.** Combat dice and combat feedback.
- **D.** Blaster bolts, blaster sounds and scripted fights.
- **E.** Animation, movement and cutscenes.
- **F.** Automatic pauses.
- **G.** Switching between the two combat modes.

## Decisions for the owner

These points need the owner's choice before the fix is made. Each one names
the report whose section explains it.

- **How long a friendly target stays selected (R3).** K1 keeps a selected
  object, such as a footlocker, while it is within 30 m and in sight, in any
  direction. kjk's Classic mode drops a friendly object that is more than 10 m
  away, or more than 2.5 m away and outside the camera's front cone. The
  proposed fix for R3 follows kjk's rule, so the footlocker's name disappears
  as soon as it leaves the front cone. The other choice is K1's 30 m rule.
  R13 keeps a hostile target up to 30 m either way, and its rule for a
  friendly object follows this choice.
- **The door's box during a Security attempt (R7).** K1 keeps the target menu
  on the door while the character walks to it and while the 1.5-second attempt
  runs. K1 removes the menu only after the door has opened. The owner wrote
  that the box should go away during the attempt. The proposed fix keeps the
  box on the door the whole time, as K1 does. Hiding it during the attempt
  would be a deliberate kjk difference.
- **Whose sight counts for Enemy Sighted in co-op (R15).** In K1 only the
  character the player controls can trigger the pause. K1 has no co-op, so it
  does not settle the case of two players. The proposal is that any
  player-controlled character's sight counts, and that the whole party shares
  one 10-second memory. The in-combat test then uses the character who sees
  the enemy.
- **The original's two missing pauses (R15).** K1 has a Target Changed pause,
  which is on by default and fires when the player switches targets in combat.
  K1 also has a Menu Used pause, which is off by default. kjk has neither. The
  question is whether to add both.
- **kjk's three extra pauses (R15).** kjk has Target Defeated, Weapon
  Ineffective and Party Injured pauses. K1 has none of them. All three are off
  by default. The question is whether to keep them as kjk additions.
- **K1's stuck door delay (R15).** In K1, a pause that a door action delays
  can block every later Enemy Sighted and Mine Sighted pause until the player
  leaves the area, if the player character is in combat when the delay ends.
  This looks like a bug in the original. The proposal is not to copy it.
- **The floating words K1 does not have (R2, R16).** The Classic mode floats
  "Dodged", "Parried", "Immune" and "Deflected". K1's floating text has none
  of these words. It floats only "miss", and only when the player's own melee
  attack does not hit. A K1 script can show "Immune" over a creature, but only
  through the creature's name text. The proposal is to keep kjk's extra words
  behind an option that the Classic profile leaves off.
- **The starting character in Classic runs (R10).** kjk's default soldier has
  K1's abilities, hit points, base attack and saves. It also has Lightsaber
  Proficiency, Jedi Defense, grenades, a thermal detonator, medpacs and an
  energy shield, which a K1 level-1 soldier does not have. It lacks Power
  Attack, Power Blast, Heavy Weapons and the three armour proficiencies, which
  a K1 soldier has. The proposal is to build a real K1 level-1 soldier for
  Classic runs, and keep the current sheet for developer tests.
- **Dexterity against an unseen attacker (R16).** K1 counts a defender's
  Dexterity and dodge bonus only against an attacker the defender has seen.
  Against an attacker hidden by invisibility or stealth, K1 counts only a
  negative Dexterity. kjk always counts the defender's Dexterity. The change needs a new bit in the engine's combat sheet
  and changes little in play. The question is whether to make it now.
- **Rooms after a camera cut (R4).** K1 picks the visible rooms one frame late
  after a camera cut, so the first frame of a distant cut can show a gap. The
  proposal is that kjk picks the rooms for the new camera on the frame of the
  cut. This would be a deliberate difference that removes a visible error and
  changes no gameplay.
- **The Enemy Sighted distance (R14, R15).** K1 measures 30 m from the
  character the player controls. kjk measures 20 m from any party member. The
  combined fix in R15 adds a new 30 m rule for this pause, measured from the
  player-controlled character. The 20 m `sighted_cm` rule stays as it is,
  because the Classic mode's choice of target also reads it. The owner should
  confirm the 30 m distance.
- **Where the four action slots stand in Classic K1 (R18).** K1 puts its four
  personal action slots at the lower right and the party portraits at the
  lower left. kjk draws KOTOR 2's layout, which has them the other way round.
  The place does not change gameplay. The owner can keep the KOTOR 2 layout, or
  have the K1 package draw K1's own HUD layout in Classic mode.
- **How kjk finds the reticle's height (R1).** The original puts the reticle
  on the `head_g` node of each creature's model. The exact fix needs a new
  host call that gives a view mod a model node's position. The smaller fix
  measures a fixed 1.6 m from the creature's soles. The owner should choose
  between the two.
- **kjk targeting additions in Classic mode (R13, R22, R23).** Four kjk
  additions do not break the original's click-to-select flow. They are the
  gamepad soft lock, Q and E target cycling, a highlighted column for gamepad
  players, and an optional delay that keeps the last hovered object while the
  cursor stays inside it. The proposal keeps all four. A click on empty ground
  keeps the target in the original. kjk clears it today, and the proposal makes
  that clearing an option that is off by default.
- **The highlight colour in K1 (R22).** K1's highlighted column frame has a
  yellow edge. kjk can draw K1's own frame textures, or add a rule to the
  skin's recolouring that turns KOTOR 2's pale highlight into K1's yellow.
- **What F7 changes (R21). Decided by the owner on 10 December 2026.**
  - The game remembers the combat mode that the player chose. When F7
    switches the mode during play, the game also saves the new mode in the
    combat mode setting. A load or a new session then starts in the mode that
    the player used last.
  - F7 stays the key that switches the combat mode. "Go to the party leader"
    moves to the End key. That action comes from the multi-PC co-op branch
    (`feat/multi-pc-coop`), which also gave it F7 as its default key. The
    default key changes on whichever branch is merged second. End is free on
    both branches. K1's own key map also leaves End free, while it uses O for
    the Options screen.
  - A new default does not change a key that a saved settings file already
    holds. The owner's settings file binds both actions to F7, so the warp
    binding in that file must also move to End, by hand or by a one-time
    settings fix.

## Open checks before a fix

These points are not settled yet. Each one must be settled before its fix is
made. Each item names the report whose section explains it.

- **Whether the original's Dark Jedi stuns the Jedi (R19).** The original's AI
  script can pick Force Stun, but the branch a Sith Apprentice takes was not
  traced. A trace of that branch, or a few runs of the scene in the original
  game, would settle it.
- **When a scripted blow lands in K1 (R8).** kjk lands a `CutsceneAttack` blow
  half a round after the call. A comment in kjk says that the executable lands
  it at once, but that was read in TSL only. The K1 decompilation would settle
  it.
- **A bolt's flight sound (R20).** The original can play a looping sound that
  follows a bolt in flight. The field that names the sound may be the bolt's
  model, which would make the loop silent for blaster bolts. Reading where the
  client writes that field would settle it.
- **Why the door's box disappears during Security (R7).** The likely cause is
  that the target falls back to the object under the pointer when the walk to
  the door ends. A probe that records the target on every frame through the
  walk and the attempt would prove it.
- **The height of one line of the name box (R6).** K1 sizes the name box to
  its text. The height of one line comes from the font's metrics, which the
  decompilation does not hold. Reading the font's .txi file would settle it.
- **What keeps K1's player in combat mode (R15).** The list of conditions comes
  from a rebuild that does not match the original byte for byte yet. A
  byte-matching rebuild, or a trace in the running original, would confirm it.
- **When the blows of a round land (R10).** K1 delays each blow by half the
  animation time of the attacks before it. That time depends on a value,
  `g_nCombatAnimationTime`, that the matched sources do not set. kjk spreads
  the blows evenly over the first 1.5 seconds. Finding where the game sets the
  value would settle whether they match.
- **A round whose target dies (R10).** kjk ends the round at once and starts
  the next one 250 ms later. Whether K1 does the same is not found. Tracing
  `CSWSCombatRound::IncrementTimer` and the end-of-round script would settle
  it.
- **A weapon the character is not proficient with (R10).** kjk subtracts 4
  from the attack. K1's attack modifier has no such term. K1 may stop the
  character from equipping the weapon instead, which was not checked.
- **A hit reaction on a running creature (R9).** K1 queues a hit reaction only
  when the defender's current clip loops, and the walk and run rows of
  animations.2da do not loop. Two details were not traced. One is the exact
  column that the looping test reads. The other is a server field that changes
  the update path for NPCs. A breakpoint in the original game while a Sith
  shoots a running player would settle both.
- **Each clip's transition time (R11).** K1 blends every clip change over the
  clip's own transition time, which is 0.25 seconds unless the model sets
  another value. The values are in the binary model files, which the
  decompilation does not hold. Reading the animation headers of the player
  models would settle them.
- **Where the 2 seconds went at the cut (R4).** Two pipelines, the video
  effect and the dangly shadow tiles, compiled late at the cut. But in the
  performance record, the render thread's slowest time is only 54.49 ms,
  although the slowest frame took 2073.62 ms. A trace with `KJK_PERF=1` at
  this cut, or a trace that times each compile, would show where the time
  went and which compile took it.
- **The other ways a queued attack can stand still (R14).** The report fits a
  pause that stopped the run, but two other paths could also leave the
  character standing. One is the mod's walk flag, and the other is a walk goal
  left by a script. A replay of the report with a trace of the player's walk
  goal would rule them out. The replay must load the profile's mods, which
  `kjk report replay` does not do yet.
- **The ready stance in combat (R17).** K1 keeps the ready stance in combat
  and uses the injured stand only out of combat, as far as the code shows. How
  the client maps the ready stance to a row of animations.2da was not
  confirmed.
- **Where the original places a model (R1).** The fix assumes that the
  original's object position is at the creature's soles. The model data agrees,
  because the menu point of 1.75 m only fits a position at the feet. The model
  placement code was not traced.
- **The reticle point of doors, placeables and triggers (R1).** The original
  uses each object's own reticle function. The door's version reads the
  model's `lookathook` node. The placeable and trigger versions were not read.
- **The door field that enables Bash and Security (R5).** A door shows
  target actions only while a field at offset 0x108 is set. It is very likely
  the locked flag, but the decompilation does not name it. The placeable
  version, read for R3, tests a field at offset 0x118 in the same way. The
  trigger version was not read.
- **The spells.2da column for the second action slot (R18).** The second slot
  lists an item whose spell has a certain flag set. The flag very likely comes
  from the column itemtargeting. Reading the column name string in the game's
  binary would confirm the name.
- **Focus events on a column (R22).** The highlight frame shows while a
  button's flag is set. Input event 0 sets the flag and event 1 clears it.
  That these events mean the mouse entering and leaving was inferred from the
  handler's name. A render of kjk's target block with each column selected in
  turn would also confirm which frame is the blue one.
- **How the original tests a model's parts for a hit (R23).** The original
  tests the ray against each model's bounding sphere and then against its
  parts. It was not checked whether a part is tested by its triangles or by a
  box. Two fields at offsets 0x74 and 0x78, which decide when the hover
  reticle shows on the current target, are also unnamed.
- **The first entry each column shows (R22).** The original remembers the
  chosen entry of each column for each target type. Its starting value was not
  checked, so it is not known which icon a hostile's first column shows first.
- **kjk's static column lists (R22).** The Classic mod has fixed lists of
  powers and a grenade for the target columns. It was not checked when kjk
  falls back to them.
- **Why the drawn roll stab looked like the guard stance (R21).** In the
  owner's recording, the game drew the roll stab as the upright guard stance
  from 133 ms into the stab. In every fresh session the stab was drawn as a
  low thrust for at least 400 ms, even after a switch from the Classic mode.
  The investigator could not test three differences. They are a one-handed
  sword drawn during a fight in the Classic mode, a 27-minute Classic session,
  and the view's state for each character built up over that session. The
  likely place is the blend in the sim's copy of the skeleton, but this was
  read in the code and not proved. A trace of the player's head and hand
  heights during the stab, in the recording and in a fresh session, would
  find it.

## Targeting, the reticle and the HUD (R1, R5, R13, R18, R22, R23)

This section covers six reports from the owner. They are R1, R5, R13, R18, R22 and R23. Some claims rest on the game's own data files rather than on the decompilation. Those files were read with `kjk show` and `kjk texture`, and each such claim says so.

One kjk fact matters for several reports. In kjk, the position of a creature is the origin of its movement box, not its feet. `EntityState.position` and `ViewEntity.pos` both sit 24 units (0.61 m) above the creature's soles. The sources are `data/rules/movement.toml` lines 205-211, `crates/mod_abi/src/view.rs` lines 525-549 and `crates/sim/src/snapshot.rs` lines 1558-1563. In the original, the heights below are added to a position at the creature's feet. Some kjk code treats the box origin as the feet. That error explains part of R1 and part of R23.

### R1. Trask's name and reticle sit too high

#### 1. Reported problem

The owner wrote: "trask name and reticule is way too high above him." The report is in kjk-report-20261210-060508.

Trask was 1.0 m from the player (breadcrumbs.txt). The screenshot shows the friendly bracket reticle well above his head. The "Trask" name block and a speak icon sit near the top of the screen. I measured the screenshot roughly. The centre of the reticle is about 2.2 to 2.3 m above Trask's soles. That is about 0.4 to 0.5 m above the top of his head. The R5 screenshot shows the same height problem.

#### 2. What we think the problem is

Two uncommitted changes on this branch moved both elements up. An older error in the name block's height adds to the second change.

1. **The reticle.**
   - `mods/kotor-classic-rtwp/view_wasm/src/cursor_pick.rs` line 64 sets `ACTOR_RETICLE_Z_M` to 1.6. The committed value, from commit 89b7bf164, was 1.1.
   - `update_reticle` adds this height to `entity.pos` (lines 101-103, 119-123 and 157-158). `entity.pos` is the box origin, 0.61 m above the soles. The reticle centre is therefore 2.21 m above the soles.
   - The comment at lines 60-63 says the height is measured from the feet. So the change assumed that `pos` is at the feet.
   - With the old value of 1.1, the centre was 1.71 m above the soles. That is close to the original's 1.63 m (see below). R1 is therefore a regression caused by this change.
2. **The name block.** `menu_point` in `crates/game/src/target_view.rs` (lines 249-285) adds `MENU_LIFT`, 1.75 m, to `entity.position` for a creature. The position is the box origin, so the menu point is 2.36 m above the soles instead of 1.75 m. This error is old. `MENU_LIFT` came in commit b67c4d5ce.
3. **The block's gap.** This branch also changed `FLOAT_GAP` in `crates/ui/src/screens/hud.rs` line 192 from 10 to 32 pixels. This change is uncommitted. 32 pixels is the original's value, so the new value is correct. It moved the block 22 pixels higher, and that made the old 0.61 m error easier to see.

#### 3. How the original game does it

- **Reticle point.** `CSWCCreature::GetReticlePoint` (`matching/src/c/sw_c_creature_reticle_s13.cpp` lines 97-129, MATCH) looks for the node `head_g` in the creature's body model. If the body model has no such node, it looks in the head model. If neither has it, it falls back to `rootdummy` in the body model. It projects that node's world position to the screen. Confidence is high.
- **Both reticles use that point.**
  - The hover reticle is drawn by `CSWGuiMainInterface::UpdateStickyTarget` (`src/units/1580/7f3c1a5320-hud_update_sticky_target.cpp` lines 129-391).
  - The selected-target reticle is drawn by `UpdateIndicator` (`src/units/1579/190a9c112f-hud_update_indicator.cpp` lines 131-400).
  - Both call the reticle point function through virtual slot 0x13C and centre their texture on it.
  - `matching/mac_names.csv` lines 7034 and 7047 confirm the two names.
  - Confidence is medium, because both files are reconstructions.
- **Height of head_g for Trask.** This comes from game data, not from the decompilation. Trask's appearance row is 378, "Unique_Trask", in K1's appearance.2da. That row uses the body model N_RepSold and head row 68, which is the head model N_traskH. I parsed both models.
  - In the body model's rest pose, the `headhook` node is 1.55 m above the model's origin.
  - In the head model, `head_g` is 0.08 m above the head model's origin.
  - The head model hangs on `headhook`, so `head_g` is about 1.63 m above Trask's soles.
  - Animation moves it by a few centimetres.
- **Menu point.** `CSWCCreature::GetMenuPoint` (`matching/src/c/sw_c_creature_menupoint_s8.cpp` lines 90-129) returns the creature's position plus 1.75 m. For the tags zaalbar and hk47 it adds 2.0 m instead. The function is a NONMATCH by 12 instructions. All 12 concern x87 operand order, so the behaviour is reliable. Confidence is high.
- **Block placement.** `CSWGuiTargetActionMenu::PositionMenu` (`matching/src/k/sw_gui_target_action_menu_position.cpp` lines 9-117) places the block. Confidence is medium to high.
  - It centres the block across on the projected menu point and puts the block's bottom edge 32 pixels above that point (line 103).
  - When the point is less than 32 pixels below the top of the menu's bounds, the block's top sits at the top of the bounds (lines 93-95).
  - When the point is less than 32 pixels above the bottom of the bounds, the block's bottom sits 32 pixels above the bottom of the bounds (lines 97-99).
  - When the block would cross the left or right side of the bounds, it stands against that side (lines 69-92).
  - For a point behind the camera, the block stands against the left or right side of the bounds (lines 46-65). The function takes this branch when `CSWCCreature::GetMenuPoint` returns 2. It returns 2 when the point is not in front of the camera's forward plane (`matching/src/c/sw_c_creature_menupoint_s8.cpp` lines 117-120).
  - Last, the function clamps the block inside the bounds with no margin (lines 107-112).
  - For an object that is not a creature, it uses `GetReticlePoint` instead of `GetMenuPoint` (lines 38 and 41).
  - This function is a NONMATCH by 136 instructions, but its flow and its comparisons match.
  - kjk's own comment on `float_at` (`crates/ui/src/screens/hud.rs` lines 580-597) already describes this rule.
- **The original's position is at the feet.** The body model's origin is at the soles. In N_RepSold, the pelvis node `rootdummy` is 1.13 m above the origin. A height of 1.75 m for the menu point only makes sense for a position at the feet. I did not trace in the decompilation where the original places a model relative to the object's position. Reading the model placement code would settle this completely.

#### 4. How kjk should do it

**Engine.** `menu_point` in `crates/game/src/target_view.rs` should add 1.75 m (2.0 m for Zaalbar and HK-47) to the soles, not to the box origin. The soles are 0.61 m below `entity.position`. That distance is the sim's `crate::motion::SOLE_Z`, which is 24 units below the body's origin, times `UNIT`, which is 0.0254 m per unit. `menu_point` must not call `feet_at` in `crates/sim/src/target.rs` (line 1133). That function takes a position in Jedi Academy units, and `entity.position` is already in metres. `FLOAT_GAP` should stay at 32 pixels.

**Classic mod.**
- The reticle in `cursor_pick.rs` should sit on the creature's `head_g` node.
- The view module cannot read models, so this needs a new host call. That call could return a model node's world position, or the host could compute a reticle point for each entity. The engine already has the posed models for rendering.
- Until that call exists, the mod should measure the height from the soles, not from `pos`. The view ABI could export the 0.61 m offset as a constant, so the mod does not hard-code it. With the soles as the base, a height of 1.6 m is close to the original's 1.63 m.

The door height of 1.15 m and the placeable height of 0.85 m (`cursor_pick.rs` lines 66-67) are approximations. In the original, the base object's `CSWCObject::GetReticlePoint` (`matching/src/n/sw_c_object_fade.cpp` from line 319, MATCH) uses the model's `lookathook` node. Placeables and triggers have their own versions in `matching/src/k/sw_c_placeable_reticle.cpp` and `matching/src/k/sw_c_trigger_reticle.cpp`. I did not read those two files in detail.

**Test.**
- An approved test in `crates/approved_tests/tests/` should place a creature whose `pos` is the box origin. It should check that the reticle point is 1.63 m (within 0.1 m) above the soles. It should also check that the menu point is 1.75 m above the soles. `menu_point` is private, so the test reaches it through a probe in `crates/game` behind the `probes` feature, as `floaty_view::damage_probes` does.
- A golden scenario at Trask in end_m01aa (tag end_trask) should record the reticle centre and the block's bottom edge in screen pixels. It should compare the reticle centre with the projected `head_g` node. It should compare the block's bottom edge with the projected menu point minus 32 pixels.

---

### R5. A speak icon over Trask

#### 1. Reported problem

The owner wrote: "when i hover trask it shows the "speak" icon but that shouldnt show there, it should just be his name, options only show in original kotor when there is more than one thing u can do". The report is in kjk-report-20261210-060755.

Trask was 2.9 m away and in the party. The screenshot shows his name, his health bar and one action column with the speak icon (`i_dialog`). The block and the reticle are too high, as in R1.

#### 2. What we think the problem is

`crates/ui/src/screens/hud.rs` lines 1332-1336 decide when the Classic mode hides the action columns of a non-hostile target. They hide the columns only when the target has no health bar, no progress bar and exactly one action. A creature always has a health bar, because `crates/game/src/target_view.rs` lines 1275-1276 fill it from `vitality()`. So a friendly NPC keeps its single Talk column. The comment at `hud.rs` lines 1330-1331 shows that the rule was written for doors and containers, not for creatures.

#### 3. How the original game does it

- **Target types.** `CSWCCreatureTarget::GetTargetActionType` (`matching/src/c/sw_c_creature_action_menu_s4.cpp` lines 175-204) sorts the target into one of five types. It is a NONMATCH by 12 instructions, and the note names only the placement of one shared block. Confidence is high.
  - It returns 4 for a hostile creature.
  - It also returns 4 for any creature while a client field at offset 0x378 is above zero. The check is `CClientExoApp::IsUnknown378Positive` (MATCH). `DoPassiveSelection` sets that field to 1.5 seconds when the selected hostile dies while another hostile is still near (see R13).
  - It returns 1 for a door, and for a placeable whose server object has a field at offset 0x324 set. That field is very likely the has-inventory flag, because `GetDefaultActions` offers Open for such a placeable and Use for any other placeable. The matching file names the field `m_bUsable`, but the useable flag that the validity test reads is at offset 0x328 (see R3).
  - It returns 3 for any other creature and for any other placeable.
  - It returns 2 for a trigger.
- **A friendly creature has no columns.** The columns come from `CSWCCreature::GetTargetActions` (`matching/src/c/sw_c_creature_target_actions.cpp` lines 89-132, MATCH). For type 3, it adds actions only when the target is a placeable (lines 105-116). A friendly creature is type 3, so it gets no action in any of the three columns. Confidence is high.
- **An empty menu shows only the name and the bar.**
  - `CSWGuiTargetActionMenu::PopulateMenus` (`matching/src/k/sw_gui_target_action_menu.cpp` lines 312-349) fills the three lists. Its NONMATCH concerns registers only.
  - An empty list gets `SetFrame` with the empty flag (lines 282-300, MATCH). That call clears the icon and draws the frame at half opacity.
  - `PositionMenu` makes the block tall enough for the action buttons only when at least one list has actions. Otherwise the block ends at the health bar.
  - `Draw` (lines 156-174, MATCH) clips everything to the block, so the empty frames are not seen.
  - `HitCheckMouse` (lines 176-207, MATCH) ignores the columns when all three lists are empty.
  - So a friendly NPC shows its name and its health bar only. Confidence is high for the drawing and the hit test. It is medium to high for the block's height.
- **Talk is the default action, not a menu entry.**
  - `GetDefaultActions` (`src/units/0042/6443edf671-w5_default_actions.cpp` lines 238-347) returns the single action `i_dialog` for a friendly creature. Confidence is medium.
  - `CClientExoAppInternal::HandleMouseOver` (`matching/src/n/client_input_mouse_over.cpp` lines 55-90, MATCH) shows the default action's cursor only when the hovered object is the selected target. Over a selectable object that is not selected, it shows cursor 45 (lines 65-69). The cursor name table (`src/units/0064/ce27399e7b-cursor_names.inc` line 13) names cursor 45 `gui_mp_selectu`.
  - `HandleMouseClickInWorld` (`matching/src/n/client_input_mouse_click.cpp` lines 48-76, MATCH) performs the default action only when the player clicks the object that is already selected. The first click only selects it. Confidence is high.
- **Doors.** `CSWCDoor::GetTargetActions` (`matching/src/k/sw_c_door_target_actions.cpp` lines 147-185, MATCH) adds entries only while a door field at offset 0x108 is set.
  - Column 0 then gets one entry with the icon `i_attack`, which is very likely Bash.
  - Column 1 gets a Security entry when the door needs no key and the character can use the Security skill.
  - The decompilation does not name the field at 0x108. It only enables Bash and Security, so it is very likely the locked flag.
  - So a plain unlocked door very likely shows no columns either.
  - The placeable version tests a field at offset 0x118 in the same way (see R3). The trigger version was not read.
- **The owner's rule is close but not exact.** The original does not count the actions. It shows a column whenever the target has a target action, even a single one. A hostile creature always has Attack in its first column. The default action never appears in the menu. For a friendly creature, the menu is empty.

#### 4. How kjk should do it

**Engine.** In Classic mode, the engine should build the columns with the rules of `GetTargetActions`. A non-hostile creature then has no columns. The check in `hud.rs` lines 1332-1336 should test whether all three column lists are empty, not whether the target has a health bar. The block then shows the name and the health bar, and it ends at the bar.

Built with these rules, an unlocked door or container also has no columns, so Open leaves the columns. Open must then stay available as the default action of a click on the selected object, as described in R13. With empty columns, the block already ends at the health bar, which also fixes the second part of R6.

Talk stays the default action. The cursor over a selected friendly NPC becomes the talk cursor. A click on the selected NPC starts the conversation. This part needs the click-to-select flow of R13.

kjk's option that moves the target block to the top centre (`crates/ui/src/hud_layer.rs` lines 501-503) does not change gameplay, so it can stay.

**Test.** An approved test should feed a friendly creature as the target while the Classic mode is on. The creature has a health bar and one Talk choice.
- The test should check that `BTN_TARGET0..2` and `LBL_TARGET0..2` are hidden, and that `LBL_NAME` and `PB_HEALTH` are shown.
- A second case with a hostile creature should show three columns.
- A third case with an unlocked door should show no columns.

---

### R13. Hover replaces the selection

#### 1. Reported problem

The owner wrote: "the reticule to target stuff is all over the place. right now everything just seems to trigger on hover. but u should be able to click to select (which makes the four red triangle original crosshair appear) hovering away shouldnt just deselct and stuff. check the original game." The report is in kjk-report-20261210-061708. The looting question is left to another investigator.

The game was paused with "PAUSED: Enemy Sighted". The red bracket reticle (`hostilereticle`) was on a Sith soldier 21.2 m away (entity 17, tag end_cut2_sith4). At the same time, the name block showed "Remains", 4.4 m away, with no reticle on it. The queue held an attack.

#### 2. What we think the problem is

1. **Hover replaces the selection.** `crates/game/src/target_view.rs` line 1175 takes the hovered object first, then the held block, then the persistent target. The block therefore follows the mouse, and it falls back to the target when the pointer leaves. `update_reticle` in `cursor_pick.rs` (lines 75-167) also puts the reticle on a hovered object before the selected one. This explains the "Remains" block.
2. **kjk has only one reticle.** It uses only `hostilereticle` and `friendlyreticle` (`cursor_pick.rs` lines 57-58). In the original, these bracket textures mark the hovered object. kjk never draws the selected target's ring textures or the four red triangles (`combatreticle`). A search of `crates` and `mods` finds none of these names.
3. **The first click acts.** `target_view.rs` lines 1355-1362 start the walk and the action on the first click on a non-hostile object. The original's first click only selects.
4. **The cursor shows the action at once.** `icon_for` (`cursor_pick.rs` lines 174-187) shows the talk, attack, door or use cursor on hover. It uses the select cursor only for party members. The original shows the select cursor until the object is selected.
5. **A click on empty space clears the target.** `target_view.rs` lines 1124-1128 set the target to the hovered object, which is none on empty ground. The original keeps the target.
6. **The ranges differ.**
   - `sticky_valid` keeps a hostile up to 24 m.
   - It keeps a non-hostile only up to 10 m, and only inside a front cone where the dot product is above 0.35 (lines 1130-1142 and 1062).
   - `combat_fallback` takes the nearest visible hostile within 20 m (lines 1144-1160).
   - The original keeps a target up to 30 m.

#### 3. How the original game does it

- **Hover and selection are two separate objects.** Confidence is high.
  - The hovered object is stored in the client's `m_oidHilite` (offset 0x4A4, `matching/src/n/client_input_mouse_over.cpp` line 41). It is also stored in the main interface field 0x5CAC.
  - The selected target is the client's `m_oidMouseTarget` (offset 0x2B4, same file line 40). `CClientExoAppInternal::SetLastTarget` (`matching/src/c/client_exo_app_internal_misc.cpp` lines 16-22, NONMATCH by 8) writes it.
  - The main interface also keeps the target in `m_nTargetId` (offset 0x64). `SetTargetId` (`matching/src/k/sw_gui_main_interface.cpp` lines 16-23) writes it.
- **Hover reticle.** The world pick (`src/units/0039/c00b678f72-w5_picking.cpp` lines 219-399) writes the hovered object to 0x5CAC. `UpdateStickyTarget` draws the bracket reticle (`friendlyreticle` or `hostilereticle`) on it (lines 376-383). Confidence is medium.
  - The bracket is 64 pixels wide within 5 m. Between 5 m and 30 m it shrinks linearly. At 30 m it is 16 pixels for a creature and 32 pixels for other objects (lines 226-248).
  - It is hidden when the point is behind the camera, or when it is within 32 pixels of the edges of the screen area (lines 323-372).
- **Cursor.** `HandleMouseOver` shows the select cursor (45, `gui_mp_selectu`) over a selectable object that is not the target. Over the selected target it shows the cursor of the target's default action. Everywhere else it shows the arrow (cursor 1). Confidence is high.
- **Click.** Confidence is high for the click function and medium for the mouse-down copy.
  - On mouse down, `PerformLButtonDownAction` copies the selected target to 0x2B8 (`src/units/0949/7cc1968498-client_input_frame.cpp` lines 527-536).
  - On mouse up, `HandleMouseClickInWorld` performs the default action only if the mouse-down target, the selected target and the hovered object are one and the same.
  - Otherwise it selects the hovered object with `SetLastTarget` and rebuilds the menus.
  - A click on empty ground changes nothing.
- **The selected-target reticle.** `UpdateIndicator` draws a ring on `m_nTargetId` (lines 180-237). Confidence is medium.
  - A creature counts as friendly when it is not hostile and the 0x378 field from R5 is zero. A friendly target gets `friendlyreticle2`, a blue ring.
  - A hostile target gets `combatreticle`, the four red triangles, while `CClientExoApp::GetCombatMode` (MATCH) is on. That function reads `m_bCombatMode` at offset 0x320 (`matching/include/c/client_exo_app.h` line 625).
  - After the target changes, the triangles start 64 pixels larger and shrink to their normal size over 0.5 seconds. The timer for this is at 0x5CB0.
  - A hostile target outside combat mode gets `hostilereticle2`, a red ring.
  - The ring uses the same size rule as the bracket. It is 64 pixels within 5 m. At 30 m it is 16 pixels for a creature (lines 193-206) and 32 pixels for a door, placeable or trigger (lines 271-279).
  - A target off the screen gets an arrow (`friendlyarrow` or `hostilearrow`) at the edge of the screen.
  - I checked the textures in the game data. `hostilereticle` and `friendlyreticle` are four corner brackets. The two textures ending in 2 are rings. `combatreticle` is four red triangles pointing inward.
- **Moving away keeps the selection.** Moving the pointer does not change `m_oidMouseTarget`. The block follows `m_nTargetId` only (`CSWGuiMainInterface::UpdateActions`, `matching/src/k/sw_gui_target_action_menu.cpp` lines 422-480). Confidence is high.
- **Passive selection.** `DoPassiveSelection` (`src/units/1414/8c28d7f93b-selection.cpp` lines 383-624) runs every frame. It is called from `src/units/0599/cc58741adf-composition.cpp` lines 22-24 when the input mode is 0 or 4 and no fade is running. `matching/mac_names.csv` line 5784 confirms the name. Confidence is medium.
  - It asks `CSWSCreature::GetNearestObjects` (`src/units/0115/64955b8a3c-nearest.cpp` lines 4-148) for two lists within 30 m. `mac_names.csv` line 3072 confirms that name.
  - The first list contains the objects inside a front cone, nearest first. The cone has a cosine of 0.866 and is measured from a point 4 m behind the player.
  - The second list contains every object within 30 m, sorted by angle.
  - It keeps the current target while it is in the 30 m list and visible (lines 521-541).
  - It keeps a target that has gone out of sight for up to 1.0 second (lines 542-549).
  - In combat mode, when the selected hostile has died or is incapacitated, and another hostile creature is still in the 30 m list, it keeps that target for 1.5 seconds (lines 432-460). When no other hostile is left, it does not keep the dead target. The 30 m list skips dead and incapacitated creatures (`nearest.cpp` lines 80-83), so the other hostile must be a living one. During those 1.5 seconds the 0x378 field is above zero, so the dead creature still counts as hostile.
  - When a hostile creature first comes into sight, it selects that creature. If the player's auto-pause option for this is on and combat mode is off, it also pauses the game (lines 486-494). This is very likely the "Enemy Sighted" pause.
  - When it needs a new target in combat mode, it takes the nearest visible hostile in the cone. If no hostile is in the cone, it takes any visible hostile. If there is none, it takes the nearest object in the cone (lines 553-594).
  - Outside combat mode, it takes the nearest visible object in the cone (lines 596-611).
  - It clears the target when nothing qualifies (lines 617-620).
- **Keyboard.** Input event 0xEF performs the selected target's first default action (`client_input_frame.cpp` lines 458-473). Confidence is medium.

#### 4. How kjk should do it

The fix belongs in the engine (`target_view.rs`) and in the Classic mod's reticle (`cursor_pick.rs`).

1. **Separate hover from selection.** Line 1175 should not let a hovered object replace the persistent target. Only a click, passive selection or Q/E cycling should change `classic_target`. The block and its columns should follow the selected target only. With this change `float_held` has no purpose left, so it should be removed from line 1175. The hover freeze then only stops the block from moving, as K1's `PositionMenu` does (`sw_gui_target_action_menu_position.cpp` lines 28-31). R3's change to `float_held` is a stopgap until then.
2. **Click flow.** The first click on an unselected object should select it and do nothing else. A second click on the selected object should perform its default action. A click on empty ground should keep the target. The clearing at lines 1124-1128 can stay only as a kjk option.
3. **Cursor.** The cursor should be `gui_mp_selectu` over an unselected selectable object. Over the selected object it should be the cursor of the default action.
4. **Two reticles.**
   - The brackets go on the hovered object.
   - The selected target gets the blue or red ring. A hostile target in combat mode gets `combatreticle` instead, with the 0.5 second zoom.
   - Both reticles use the size rule of 64 pixels shrinking to 16 or 32 pixels at 30 m.
   - A target off the screen gets the edge arrows.
   - The brackets also show on the selected target. A direct hit on the selected target puts the brackets on it (`w5_picking.cpp` line 337), and so does a pointer over the target block (line 228). Only the scan that picks the head nearest the pointer, which runs when the ray hits no usable object, leaves the selected target without brackets. That scan shows them on the selected target only while the main interface field at 0x78 is above zero and the field at 0x74 is set (lines 385-392). Neither field is named. Confidence is medium, because the pick is a reconstruction.
5. **Ranges.** A hostile target should be kept up to 30 m. For a friendly object, the range is the owner's choice described under R3. K1 keeps a friendly object up to 30 m in any direction. kjk's Classic mode drops it beyond 10 m, and beyond 2.5 m when it is outside the camera's front cone. A target should be kept for 1 second after it goes out of sight. A dead hostile target should keep the selection for 1.5 seconds in combat mode, but only while another living hostile is still within 30 m.
6. **Passive selection.** It should pick a target when the player has none, with the cone and the order described above.

kjk's gamepad soft-lock and its Q/E cycling are kjk additions that do not break this flow. They can stay.

**Test.** An approved test with a scripted cursor should run these steps:

- The player hovers object A while object B is selected. The target stays B, and the brackets are on A.
- The player clicks A. The target becomes A, and no action starts.
- The player clicks A again. A's default action starts.
- The player clicks the ground. The target stays A.

A golden scenario in the end_m01aa bridge fight should record `reticle_icon` and its source for a selected hostile in combat mode. The expected icon is `combatreticle`.

---

### R18. Grenades in the lower left bar

#### 1. Reported problem

The owner wrote: "grenades are showing in the lower left action bar but thats wrong. thats just a realtime thing". The report is in kjk-report-20261210-062322.

The game is K1 on the Endar Spire (end_m01aa). The Classic mode was on, and the player was out of combat. The screenshot shows a bar of six slots at the lower left. A medpac (count 1) is in the second slot, and a grenade (count 2) is in the fifth slot. The party portraits and four small buttons are at the lower right.

#### 2. What we think the problem is

- **Which element this is.** kjk draws KOTOR 2's HUD layout, `mipc28x6_p`, in both games through its skin.
  - The skin is described in `crates/ui/src/skin.rs` lines 1-7 and 45-54.
  - The HUD names its layout in `crates/ui/src/screens/hud.rs` lines 1-5 and 74. `crates/ui/src/hud_layer.rs` lines 466-478 read it.
  - In KOTOR 2's layout, `BTN_ACTION0` to `BTN_ACTION5` stand at the lower left. For example, `BTN_ACTION0` is at x 12, y 532 in the 800 by 600 layout. The portraits stand at the lower right.
  - That is the bar in the screenshot.
- **Why it shows in Classic mode.** The HUD does not hide the action slots in Classic mode. It fills them from a separate Classic bar instead.
  - `crates/ui/src/screens/hud.rs` lines 2673-2720 draw `hud.classic_bar` into `BTN_ACTION#` and `LBL_ACTION#`. Lines 2105-2118 draw the counts.
  - `crates/game/src/hud.rs` lines 1432-1441 build that bar with `build_classic_bar` (lines 1046-1165) whenever the Classic mode is active.
  - `build_classic_bar` always builds six slots (lines 1053 and 1147-1164). Slot 0 lists the self Force powers. Slots 1 to 4 list the medpacs, stims, shields and grenades in the leader's inventory (lines 1089-1116). Slot 5 lists KOTOR 2's Forms. Slot 4, the grenades, is what the owner sees.
  - `crates/ui/src/hud_layer.rs` lines 504-507 skip only kjk's extra slots (`bar_extra`) in Classic mode. All six slots of the layout stay.
- **The mod's own bindings never show.**
  - The Classic K1 layout patch (`mods/kotor-classic-rtwp-k1/ui/mipc28x6.toml` lines 74-104) binds `BTN_ACTION0..3` and `LBL_ACTION#` to the mod's `action_slot#` icons.
  - However, `hud.rs` lines 2697-2714 use `classic_bar` whenever it is not empty, and in Classic mode it is never empty.
  - The mod's static lists (`mods/kotor-classic-rtwp/view_wasm/src/controls.rs` lines 100-205) therefore never show.
  - The patch also does not hide slots 4 and 5.
- **A text error.** The K1 package's description says the HUD shows a 3-slot action bar (`mods/kotor-classic-rtwp-k1/mod.toml` line 19). `hud_vm.rs` lines 158-159 use 4 slots for K1, which is the original's number.

#### 3. How the original game does it

- **K1's layout.** This part comes from game data. I read K1's own `mipc28x6.gui` with `kjk show k1 mipc28x6.gui`. It has 108 controls. Confidence is high.
  - Four personal action slots, `BTN_ACTION0` to `BTN_ACTION3`, stand at the lower right. They are at x 615, 663, 710 and 758, all at y 537.
  - Each slot is a 37 by 60 frame (`lbl_mibox00`) with a 33 by 33 icon (`LBL_ACTION#`) and up and down arrows (`lbl_miarr_1`).
  - `LBL_ACTIONDESC` stands above the slots at y 512.
  - K1's layout has no `BTN_ACTION4` and no `BTN_ACTION5`.
  - The lower left has the leader's portrait `LBL_CHAR1` (x 6, y 536, 57 by 57) and the companions `LBL_CHAR3` (x 80) and `LBL_CHAR2` (x 128), both at y 562.
  - Above the portraits stand `TB_PAUSE` (x 6, y 465), `TB_SOLO` (x 6, y 500) and `TB_STEALTH` (x 37, y 500).
  - The minimap (`LBL_MAPBORDER` and `LBL_MAPVIEW`) is at the top left.
  - The eight menu buttons are at the top right, from `BTN_EQU` at x 547 to `BTN_OPT` at x 764, at y 4.
- **The controls.** The main interface's constructor loads `mipc28x6` and creates six personal action controls (`matching/src/k/sw_gui_main_interface_ctor.cpp` lines 363 and 367-369). `CSWGuiMainInterfaceAction::Initialize` (`matching/src/k/sw_gui_main_interface_action_init.cpp` lines 8-34, MATCH) binds slot i to `BTN_ACTION{i}`, `LBL_ACTION{i}`, `BTN_ACTIONUP{i}` and `BTN_ACTIONDOWN{i}`. Slots 4 and 5 find no control in K1's layout.
- **What fills the slots.** Confidence is high for this whole part.
  - `CSWGuiMainInterface::UpdateActions` (`matching/src/k/sw_gui_target_action_menu.cpp` lines 422-480) asks `GetPersonalActions` for lists 0 to 5. It sets icons on slots 0 to 3 only (line 456). Its NONMATCH concerns registers and frame slots only.
  - A slot with no entries gets an empty frame at half opacity. The arrows show only when a list has more than one entry.
  - `CSWCCreature::GetPersonalActions` (`matching/src/c/sw_c_creature_personal_actions.cpp` lines 21-38, MATCH) fills only lists 0 to 3.
  - Slot 0 lists the Force powers the character can use on itself. They come from `GetSelfForcePowers` (`matching/src/c/sw_c_creature_action_menu.cpp` lines 425-447, MATCH).
  - Slot 1 lists medical items. `GetUsableItems` (lines 551-581) walks the character's three equipped usable items and then the inventory. `CanUseItemInMenu` (lines 583-701) accepts base item categories 45, 47 and 26 for this slot (lines 640-651). In K1's baseitems.2da (column itemtype), these are Medical_Equipment (the medpacs), Squad_Recovery_kit and Droid_Repair_Equipment. Both functions are NONMATCH in registers only.
  - Slot 2 lists stims and similar items. `CanUseItemInMenu` accepts base item category 25 (lines 652-661), which is Adrenaline and Combat_Shots. It also accepts an item whose Cast Spell property (property 10) names a spell whose flag at spell offset 0x194 equals 1 (lines 674-698).
  - Slot 3 lists mines. `CanUseItemInMenu` accepts base item category 28 (Trap_Kit) when the character can use skill 1, Demolitions (lines 662-673).
  - The keyboard events are 0xE8 for slot 0, 0xEA for slot 1, 0xEE for slot 2 and 0xEC for slot 3 (`sw_gui_main_interface_action_init.cpp` lines 77-93).
- **The spell flag for slot 2.**
  - The spells.2da loader writes the flag at offset 0x194 from a column whose name has 13 letters (`src/units/0623/bed6887d6b-spell_array.cpp` lines 436-439).
  - The matching source calls the field `m_nUsableFromItem` (`sw_c_creature_action_menu.cpp` line 210).
  - The decompilation names the column only by the address of its name string.
  - In K1's spells.2da, the 13-letter column itemtargeting fits the data. Its value is 1 for the energy shields, the two disguises and the droid shields. It is empty for the nine grenade spells.
  - So slot 2 very likely lists stims and shields, and it certainly lists no grenades through the base item rule.
  - Reading that string in the game's binary would settle the column's name.
- **Grenades appear only in the target menu.** `GetTargetActions` (`matching/src/c/sw_c_creature_target_actions.cpp` lines 117-129, MATCH) fills three columns for a hostile creature (type 4). Confidence is high.
  - Column 0 lists up to three combat feats from `GetCombatFeatsSkills` (`sw_c_creature_action_menu.cpp` lines 326-359, MATCH). Attack from `GetCreatureTargetActions` (lines 361-379, MATCH) comes after them.
  - Column 1 lists the hostile Force powers from `GetHostileForcePowers` (lines 449-492, NONMATCH in registers only).
  - Column 2 lists the hostile items from `GetHostileItems` (`matching/src/c/sw_c_creature_r6.cpp` lines 806-814, MATCH).
  - `AddHostileItem` (`sw_c_creature_action_menu.cpp` lines 381-400) adds an inventory item only when its base item category is 6. It is a NONMATCH by 9 instructions of load order.
  - In K1, category 6 is the ten grenade base items, rows 25 to 34 of baseitems.2da. They are the fragmentation, stun, poison, flash, sonic, adhesive, cryoban, fire and ion grenades and the thermal detonator.
  - Each entry targets the hostile and shows the stack size.
- **Result.** In the original, a K1 player throws a grenade by selecting a hostile creature and using the third column of its floating menu. The personal slots never list grenades.

#### 4. How kjk should do it

These changes belong in the engine, in `crates/game/src/hud.rs` and `crates/ui/src/screens/hud.rs`. They apply to K1 with the Classic mode on.

- **Hide** kjk's slots 4 and 5. That covers `BTN_ACTION4`, `BTN_ACTION5`, their labels, their arrows and their counts.
- **Fill slots 0 to 3** with the original's lists. Slot 0 lists the self Force powers. Slot 1 lists medpacs, repair kits and squad recovery kits. Slot 2 lists stims and shields. Slot 3 lists mines, with the Demolitions check. kjk has no mine slot today.
- **Remove the grenades** from `build_classic_bar` (lines 1089-1096) for K1.
- **Tell the bar which game it is.** `build_classic_bar` (`crates/game/src/hud.rs` lines 1046-1052) does not know the game today. It must take the level's game (`Level::game`, `crates/sim/src/world/level.rs` line 594), so that K1 gets four slots and KOTOR 2 keeps its six.
- **Arrows and empty slots.** Show the up and down arrows only when a list has more than one entry. Draw an empty slot's frame at half opacity.
- **Offer grenades in the target menu.** They belong in the third column of a hostile's menu, with their stack count. The engine already builds that column in `build_classic_hostile_actions` (`crates/game/src/target_view.rs` lines 765-794), but the column does not include the stack count. `TargetAction` (`crates/ui/src/vm.rs` lines 1026-1033) has no count field, so a count field must be added, and `target_state` must draw it. Today `target_state` sets the text of `LBL_TARGET#` to an empty string (`crates/ui/src/screens/hud.rs` line 1398). The middle column for Force powers should stay in place even when it is empty (see R22).
- **Placement is a design choice.** K1 puts the four slots at the lower right and the portraits at the lower left. The KOTOR 2 skin puts the slots at the lower left and the portraits at the lower right. Where the slots stand does not change gameplay, so kjk can keep the skin's placement. If the owner wants K1's look in Classic mode, the K1 package could draw K1's own HUD layout. `skin::own` (`crates/ui/src/skin.rs` lines 30-40) already does this for the galaxy map and the loading screen.
- **KOTOR 2.** R18 concerns K1. KOTOR 2's own six slots and its Form slot are outside this report.
- **Fix the K1 package's description.** It should say 4 slots.

**Test.** An approved test should run K1 with the Classic mode on. The party leader has medpacs, stims, a shield, a mine and grenades in the inventory.
- The test should check that the Classic bar has four slots with the expected lists.
- It should check that `BTN_ACTION4` and `BTN_ACTION5` are hidden, and that no slot lists a grenade.
- A second case selects a hostile target and checks that the third column lists the grenades with their stack count.

---

### R22. A blue outline around the grenade icon

#### 1. Reported problem

The owner wrote: "another ui issue, but the grenade icon has a blue outline on enemies." The report is in kjk-report-20261210-063234.

The Classic mode was on, and the game was paused with "Enemy Sighted". The target was a Sith Soldier (tag sithsoldier) 8.7 m away. The block shows the name in red, a red health bar and two columns. The first column has the attack icon inside a grey frame. The second column has the grenade icon inside a bright blue frame.

#### 2. What we think the problem is

- **Both frames are KOTOR 2's art.** kjk's skin draws KOTOR 2's layout. There, `BTN_TARGET0..2` use `lbl_miscroll_f` as the normal frame and `lbl_miscroll_hi` as the highlight frame. I read this with `kjk show tsl mipc28x6_p.gui`.
- **The colours come from the skin's recolouring.** kjk recolours every texture of KOTOR 2's own art with `skin::recolour_pixels` (`crates/ui/src/skin.rs` lines 176-183). `crates/ui/src/assets.rs` lines 2358-2362 call it. That function applies `recolour` (lines 96-108) to each pixel. Both textures were measured with a small script that reads each pixel's hue and saturation.
  - KOTOR 2's `lbl_miscroll_f` has a green-teal edge, with a hue of about 160 degrees and a saturation of about 0.9. `recolour` turns hues from 75 to 200 degrees into a strong blue. That is the bright blue frame.
  - KOTOR 2's `lbl_miscroll_hi` has a pale beige edge, with a hue of about 50 degrees and a saturation of about 0.2. `recolour` turns hues from 10 to 75 degrees into blue metal at 75% of the saturation and 85% of the brightness. The result has a saturation of about 0.15, so it looks grey. That is the grey frame.
  - `recolour` has no rule that produces K1's yellow.
- **kjk marks one column as selected.**
  - `target_state` (`crates/ui/src/screens/hud.rs` lines 1382-1390) marks the `BTN_TARGET` whose index equals `target.selected` as selected.
  - The painter draws a selected control with its highlight art (`crates/ui/src/paint.rs` lines 1209-1212).
  - `target.selected` goes back to 0 when the target changes (`crates/game/src/target_view.rs` line 1196). The mouse wheel moves it (lines 1374-1378), and so does a chosen action (lines 1379-1381).
- **What the screenshot shows.**
  - The attack column has index 0. It is selected, so kjk draws it with the grey highlight frame.
  - The grenade column has index 1. It is not selected, so kjk draws it with the normal frame, recoloured to blue.
  - The blue outline is therefore kjk's normal frame. The two columns differ because kjk keeps one column selected all the time.
  - I am confident in this reading, but I did not render it. A render of the target block with `selected` set to 0 and then to 1 would confirm it.
- **Why the grenade is in the second column.** `build_classic_hostile_actions` (`crates/game/src/target_view.rs` lines 672-819) builds three lists. It then drops every empty list (lines 808-817). The player character knew no hostile Force powers, so the power column vanished and the grenade column moved into the second place. The original keeps three columns.

#### 3. How the original game does it

- **All three columns use the same frame.** This comes from game data, and confidence is high.
  - In K1's `mipc28x6.gui`, `BTN_TARGET0`, `BTN_TARGET1` and `BTN_TARGET2` all have the border texture `lbl_miscroll_f` and the highlight texture `lbl_miscroll_hi`.
  - They are 35 by 59 frames at x 43, 83 and 122, all at y 35.
  - The icons `LBL_TARGET0..2` are 32 by 32 and have no frame texture of their own.
  - The kind of column (attack, powers or items) does not change the frame.
- **K1's frame textures.** I extracted them with `kjk texture k1` and measured them. `lbl_miscroll_f` is a dark rounded frame with a blue edge (hue about 225 degrees). `lbl_miscroll_hi` is the same frame with a yellow edge (hue about 50 degrees, full saturation).
- **When the highlight shows.**
  - `CSWGuiButton::Draw` (`matching/src/d/gui_control_draw.cpp` lines 168-177, MATCH) draws the highlight texture while the button's flag `m_bFlag0` is set. Otherwise it draws the border texture.
  - `CSWGuiControl::HandleInputEvent` (`matching/src/d/gui_control.cpp` lines 173-187, NONMATCH by 6) sets that flag on input event 0 and clears it on event 1.
  - `CSWGuiMainInterfaceAction::Initialize` (`matching/src/k/sw_gui_main_interface_action_init.cpp` lines 48-58) registers the column's focus handler, `OnTargetActionFocus`, on event 0 for both the frame and the icon. Event 0 is therefore the focus event, which happens when the mouse moves onto the control.
  - So a column's frame turns yellow only while the mouse is over it. A mouse player never sees a column that stays highlighted.
  - Confidence is high for the drawing and the flag. It is medium for event 0 meaning the mouse entering and event 1 meaning it leaving. I inferred that from the handler's name.
- **Opacity.**
  - `CSWGuiMainInterfaceAction::SetFrame` (`matching/src/k/sw_gui_target_action_menu.cpp` lines 282-300, MATCH) draws the frame at full opacity for a column with actions. For an empty column it draws the frame at half opacity and clears the icon.
  - `SetIcon` (lines 56-70, MATCH) draws the icon at full opacity when the action can be used, and at 25% opacity when it cannot.
  - The arrows show only when the column has more than one action (`PopulateMenus`, lines 326-346).
- **Choosing inside a column.**
  - `m_anSelected` remembers which entry of each column is chosen, for each target type.
  - The column's arrows and the mouse wheel events 0x1F4 and 0x1F5 change it through `SelectNextAction` and `SelectPrevAction` (lines 209-273).
  - This changes the icon that the column shows, not its frame.
  - When the remembered entry is not in the list, the column shows its first entry (lines 337-341).
- **Summary.** A hostile's menu in the original shows three frames with blue edges. The frame under the mouse has a yellow edge. An empty Force power column is a frame at half opacity with no icon. The grenade column looks exactly like the attack column.

#### 4. How kjk should do it

These changes belong in the engine, in `target_state` in `crates/ui/src/screens/hud.rs` and in `build_classic_hostile_actions`.

- **Mouse play.** With a mouse, no column should be marked as selected. A frame should show its highlight only while the pointer is over it.
- **Gamepad play.** With a gamepad (`vm.pad_playing`), kjk's selected column is a kjk addition and can stay. It should use the same highlight art as the mouse hover.
- **Highlight colour.** In K1, the highlight frame should have K1's yellow edge. There are two ways to do this.
  - One way is to draw K1's own `lbl_miscroll_f` and `lbl_miscroll_hi` for these three frames.
  - Another way is to add a rule to `recolour_pixels` that maps KOTOR 2's pale highlight beige to K1's yellow.
  - kjk already maps KOTOR 2's highlight colour to K1's yellow for layout colours (`recolour_palette_with`, `skin.rs` lines 155-173). It does not do this for texture pixels.
- **Three columns.** A hostile should always get three columns. An empty column should be drawn at half opacity with no icon. `build_classic_hostile_actions` should keep empty columns in their place instead of dropping them.

**Test.** A probe in `crates/ui_probes/src/probes/hud.rs`, called from an approved test in `crates/approved_tests/tests/`, should render the target block of a hostile with three columns and no pointer over it.
- It should check that the three frames use the same texture and the same tint.
- A second case puts the pointer on column 1. It checks that only column 1 uses the highlight texture.
- A third case has an empty power column. It checks that column 1 is drawn at half opacity and that column 2 shows the grenade.

---

### R23. The hover jumps between enemies in a group

#### 1. Reported problem

The owner wrote: "in this cluster of enemies and stuff, the hover is going all over the place, making it hard to select the right enemy". The report is in kjk-report-20261210-063323.

The Classic mode was on, and the game was paused with "Enemy Sighted". The report's target was a Republic Soldier (tag end_bridgerep1) 22.4 m away. The screenshot shows a "Republic Soldier" block in friendly blue with a Talk column. At the same time, the red bracket reticle sits on a Sith soldier in the group at the back. rtwp.json names that Sith Soldier as the sticky target (entity 6, 8.7 m). About six soldiers stand close together on the bridge.

#### 2. What we think the problem is

- **The shape kjk tests.**
  - The Classic mod asks the engine for a pick with `host::pick_world` (`cursor_pick.rs` lines 36-53), with a range of 40 m (line 16).
  - The engine tests each object as an upright cylinder (`crates/session/src/view_rig.rs` lines 785-800, and `cylinder_hit` from line 814).
  - Every character gets the same cylinder, whatever its model. It has a radius of 0.4 m and a height of 1.8 m (`crates/game/src/view_mods.rs` lines 1157-1165).
  - A door is 1.6 m by 2.8 m, a placeable 0.5 m by 1.2 m, and a trigger 0.75 m by 0.3 m.
- **The cylinder stands too high.**
  - The cylinder's base is the entity's interpolated position (`view_mods.rs` lines 1335-1342 and 1385).
  - For a creature that is the box origin, 0.61 m above the soles. A character's pick volume therefore runs from 0.61 m to 2.41 m above its soles.
  - The player cannot pick a character by its lower legs. The empty space above the character's head does pick it.
- **How kjk orders hits.** `pick_world` (`view_rig.rs` lines 852-898) first takes the level's surface along the ray (`view_mods.rs` lines 1613-1621). It then takes the nearest cylinder whose entry point is closer than that surface. It does not prefer hostiles, the current target or the last hovered object. Nothing keeps the result steady from one frame to the next.
- **Why a group makes it worse.**
  - The cylinders are 0.8 m wide, which is wider than a soldier's body. For comparison, K1's appearance.2da sets a hitradius of 0.25 m in Trask's appearance row.
  - In a group the cylinders overlap on the screen more than the models do, so a small mouse move switches between soldiers.
  - When the soldiers move, their interpolated positions change every frame. The nearest cylinder can then change even when the mouse is still.
  - In this report the game was paused, so the switching came from the mouse moving.
- **Hover replaces the selection (R13).** The block and the reticle (`cursor_pick.rs` lines 84-129) jump to every hovered object. That is why the block shows the Republic soldier while the reticle stays on the Sith soldier.

#### 3. How the original game does it

- **It tests the models.**
  - The world pick (`src/units/0039/c00b678f72-w5_picking.cpp` lines 219-399) calls the scene's hit check at the mouse's pixel (line 244). Confidence is medium for this caller.
  - `Scene::HitCheck` (`matching/src/h/scene.cpp` lines 260-300) tests the room geometry first and then the models. It is a NONMATCH by 7 instructions of store order only.
  - The models are tested by `Scene::HitCheckGob` (`matching/src/g/scene_hit.cpp` lines 78-124). It is a NONMATCH by 6 instructions of the same kind.
  - `HitCheckGob` walks every model in the scene. It skips hidden models, models marked as not hit-checkable and models on the ignore list. After each hit it shortens the ray to that hit, so the nearest model surface along the ray wins.
  - A model's own test first checks the ray against the model's bounding sphere. It then tests the model's tree of parts (`Gob::IntersectLine`, `matching/src/g/gob_hit.cpp` lines 70-104, and `Gob::HitCheckPart`, lines 34-68).
  - I did not read the parts' own intersection code. So I cannot say whether each part is tested by its triangles or by a box. Reading the part intersection functions, including the trimesh and skin versions, would settle this.
  - Confidence is high for the order of the tests and for the sphere test.
- **The ignore list.** Before the test, the pick empties the ignore list and adds the player (`w5_picking.cpp` lines 239-240). `SetHitcheckIgnoreList` (lines 111-164) then adds the model of every ignored object. For a creature it also adds the head model and the equipped weapons. So the player's own body never blocks the pick.
- **What a hit means.**
  - A hit on a creature's model picks that creature (lines 249-251).
  - A hit on an item's model, such as a weapon in a hand, picks the creature that has the item equipped (lines 252-254 and 309-311).
  - A trigger, a placeable and a door count only under extra checks (lines 255-286). Otherwise the pick goes on to the fallback below.
  - A placeable whose 2DA row has the ignore flag is added to the ignore list, and the test runs again, so the pick goes through it (lines 262-277).
  - A dead or incapacitated creature goes to the fallback when the area reports it as a corpse (lines 298-305). The reconstruction names that check `CSWCArea::GetIsObjectCorpse`. The symbol list does not confirm the name.
  - On a direct hit, the pick always records the object as the hovered object, through `HandleMouseOver` (line 338). It puts the hover brackets on the object only when the object is within 30 m of the player, measured across the ground, and within 90 degrees of the direction from the camera to the player, seen from above (lines 331-337). Otherwise it clears the brackets.
- **The fallback.** When the ray finds no usable object, the pick scans the list of selectable objects that passive selection builds (lines 341-399). It considers only objects the player can see. Confidence is medium.
  - For each object, it projects the reticle point to the screen. For a creature this is `head_g`. It measures the squared distance in pixels from that point to the cursor.
  - It takes the object with the smallest distance. The object must be in front of the camera and within 30 m of the player.
  - The distance must be within a reach that the object returns from virtual slot 0x144. That function is `CSWCObject::GetStickyMouseThreshhold` (`matching/src/n/sw_c_object_fade.cpp` lines 87-93, MATCH). The slot is confirmed in `matching/include/n/sw_c_object.h` line 478.
  - The reconstruction's object tables use the same function for every object class (for example `src/units/1453/fc94ae4bc7-m15e_tables.cpp` lines 256 and 348).
  - The reach is a circle whose radius is 10% of the screen's diagonal. That is 100 pixels at 800 by 600 and about 220 pixels at 1920 by 1080. Confidence is high for the reach.
- **Hover does not move the selection.**
  - The hovered object sets only `m_oidHilite` and the hover reticle field 0x5CAC.
  - The selection changes on a click (see R13) or through passive selection.
  - When the fallback finds the current target, the pick draws the hover reticle only under a condition on two main interface fields at 0x74 and 0x78 (lines 385-392). The decompilation does not name those fields.
- **There is no special steadying.** The pick has no hysteresis. It does not prefer hostiles or the current target. The hover is steadier for three reasons.
  - The original tests the real models, which overlap on the screen much less than kjk's cylinders.
  - The fallback picks the head nearest the cursor. That choice changes only when the cursor crosses the midpoint between two heads.
  - The selection is kept apart from the hover, so a jumping hover never moves the target block.

#### 4. How kjk should do it

These changes belong in the engine, in `crates/game/src/view_mods.rs` and `crates/session/src/view_rig.rs`.

1. **Stand the cylinder on the soles.** Each creature's pick cylinder should start at its soles, which are 0.61 m below the position. This is a small change to the `PickTarget` built at `view_mods.rs` lines 1374-1388.
2. **Test the drawn model.** The renderer already has the posed meshes. kjk can keep the cylinder as a first test, and then test the ray against the candidate model's triangles or against per-bone boxes. A weapon in a hand should count as its holder. A smaller step is to size each cylinder from the model's bounding box. Either is better than 0.4 m by 1.8 m for every character.
3. **Add the fallback.** When the ray hits no object, the pick should take the visible selectable object whose head is nearest the cursor on the screen. The head must be within 10% of the screen's diagonal of the cursor, and the object must be within 30 m.
4. **Separate hover from selection (R13).** This change alone stops the block from jumping.
5. **Optional hysteresis.** As a kjk improvement, the pick can keep the last hovered object while the cursor is still inside its volume. This does not change gameplay.

**Test.**
- An approved test in `crates/approved_tests/tests/` should call `pick_world` (`crates/session/src/view_rig.rs` line 852, which is public) with two characters 0.6 m apart at the same depth. A ray through the gap between their models should hit neither of them, and the fallback should pick the nearest head. A ray through a character's shin should hit that character.
- An approved test should sweep the cursor across a fixed group of soldiers on the end_m01aa bridge and count how often the pick changes. The pick should change only at the models' edges.

---

### Other targeting and HUD differences from the original (not reported)

None of these were reported. Each is a place where kjk's targeting or HUD differs from the original.

- kjk never draws the arrows (`friendlyarrow` and `hostilearrow`) that the original draws at the screen's edge for a selected target off the screen. The source is `UpdateIndicator`. No file in `crates` or `mods` uses those textures.
- kjk's reticle is a fixed 64 by 64 label (`mods/kotor-classic-rtwp-k1/ui/mipc28x6.toml` lines 134-143). The original's reticle is 64 pixels within 5 m. At 30 m it shrinks to 16 pixels for a creature or 32 pixels for other objects.
- Out of combat, kjk does not select a target by itself. When the player has no target, the original's `DoPassiveSelection` selects the nearest visible object in front of the player every frame.
- kjk's first hostile column puts Attack first, then the known feat lines (`target_view.rs` lines 682-726). The original lists the feats first and Attack last (`sw_c_creature_target_actions.cpp` lines 119-122). The original shows the remembered entry, or else the first entry. I did not check what the remembered entry starts as, so I cannot say which icon the original shows first.
- For a melee weapon, kjk lists four feat lines, including Shield Breaker (`target_view.rs` lines 703-708). The original's `GetCombatFeatsSkills` checks three feat chains for each weapon type (`sw_c_creature_action_menu.cpp` lines 345-357).
- The Classic mod's static column lists (`mods/kotor-classic-rtwp/view_wasm/src/controls.rs` lines 44-97) name fixed powers and a grenade. They do not depend on what the character knows or has in the inventory. The original always builds its lists from the character's feats, powers and inventory. I did not check when kjk falls back to these static lists.
- kjk's doors and placeables get their reticle at fixed heights of 1.15 m and 0.85 m. The original uses each object's own reticle function, which reads the model's `lookathook` node or the object's own point.
- The original draws a door's hover reticle in red when two door fields at 0x110 and 0x114 are set (`hud_update_sticky_target.cpp` lines 254-264). The decompilation does not name the fields. kjk sets the hostile pick flag only from a fighter's faction (`view_mods.rs` lines 1421-1452), so it draws every door's reticle as friendly.

## Containers and doors (R3, R6, R7 and the looting part of R13)

These terms are used below:
- The "target block" is kjk's floating box over the current target. It has a name bar (LBL_NAME drawn on LBL_NAMEBG), a health bar (PB_HEALTH on LBL_HEALTHBG) and up to three action buttons (BTN_TARGET0 to BTN_TARGET2).
- K1's version of the same box is the target action menu, CSWGuiTargetActionMenu.
- The "hover freeze" is kjk's `FloatHold`. While the pointer is over the block, and for 0.5 seconds after the pointer leaves it, the block stops following its target (crates/ui/src/screens/hud.rs:653-697).
- The "remembered target" is kjk's Classic `ClassicTarget`. A left-click on an object in the world sets it.

### R3. The footlocker block stays on screen after walking away

**Reported problem.**
The owner wrote "when i loot a foot locker and then walk away the footlocker ui is still showing on my screen" (kjk-report-20261210-060551).
- The screenshot shows a name bar reading "Footlocker (Empty)" near the middle of the screen, just above the player character.
- The box has no action buttons and no health bar. No container screen is open.
- The breadcrumbs name the target as "Footlocker (Empty)", tag end_locker01, 5.4 m away.
- The file rtwp.json records no cursor pick and no remembered target.
- The player stands at (15.30, 18.97). The camera is at (12.15, 19.50) and faces a yaw of -9.4 degrees.
- The module's GIT places the footlocker (footlker001) at (10.80, 21.87), which is behind the camera.

So the "footlocker UI" is kjk's target block showing only the name. It is not the container screen and not the reticle.

**What we think the problem is.**
- In Classic mode, kjk picks the target in this order. First comes the object under the pointer. Second comes `float_held`. Third comes the remembered target (crates/game/src/target_view.rs:1175).
- The footlocker cannot be the remembered target. A friendly object stays remembered only within 10 m and in sight. When it is more than 2.5 m away, it must also be inside a front cone of the camera (target_view.rs:1056-1066 and 1130-1142). The footlocker is 5.4 m away and behind the camera, so this check drops it.
- The footlocker cannot be under the pointer either, because it is behind the camera.
- That leaves `float_held` (target_view.rs:1169-1173). It keeps the last target while the pointer is over the block or within 0.5 seconds of leaving it (crates/game/src/ui_view.rs:154-156). It only checks that the object is still a candidate and is not an open door. It does not check distance, sight or the front cone.
- The place of the block confirms this. For an object behind the camera, `float_at` puts the block against the left or right side of the screen (hud.rs:612-627). The block in the screenshot is near the middle. Only the hover freeze leaves a block where it was (hud.rs:730-731).
- The hover freeze and `float_held` then keep each other going.
  - While the pointer rests on the name bar, the block does not move, so the pointer stays over it (hud.rs:684-692 and 702-715).
  - While the pointer is over the block, `float_held` keeps the footlocker as the target.
  - The player walked away with the keyboard and did not move the mouse, so nothing broke the loop.
- How the pointer came to rest on the block is not proven. No kjk code moves the pointer when the container screen opens or closes. So the pointer stays where the player last clicked in that screen. The block can also slide under a resting pointer while the camera turns.
- The flight replay of this report diverged from the recording by tick 60, so I could not step through the frames. This conclusion rests on the code, the screenshot and the camera geometry.

**How the original game does it.**
- K1 does not choose the target from the pointer. Passive selection chooses it every frame (src/units/1414/8c28d7f93b-selection.cpp, lines 383-624, CClientExoAppInternal::DoPassiveSelection). Confidence is medium, because the function is a reconstruction in src/units that is not proven byte for byte.
  - It gathers the objects within 30 m (line 392).
  - It keeps the current target while that target is in the list and the player character can see it (lines 430 and 521-541).
  - It keeps the target for 1 more second after sight is lost (lines 542-548).
  - Otherwise it picks a new object (lines 553-611) or clears the target (lines 617-620).
- An empty footlocker stays a valid target. For a placeable, the validity test checks only the useable flag at offset 0x328 (src/units/0115/64955b8a3c-nearest.cpp, lines 91-97, CSWSCreature::ValidNearestObjectType). Nothing checks whether the placeable still has items. Confidence is medium, because the function is a reconstruction in src/units that is not proven byte for byte.
- So K1 also keeps the footlocker's name on screen after the player walks 5 m away, as long as the footlocker is within 30 m and in sight. Walking away does not clear the target by itself. This follows from the two functions above, so it has the same medium confidence. I did not run the game.
- K1's hover freezes only the place of the menu, never the target. PositionMenu returns without moving the menu while the pointer is over it or while a highlight timer runs (matching/src/k/sw_gui_target_action_menu_position.cpp, lines 28-31, CSWGuiTargetActionMenu::PositionMenu). For a target behind the camera, it puts the menu against the left or right side of the screen (lines 46-65). Confirmed.
- An unlocked footlocker very likely has no action columns in K1, so its menu shows only the name. Both placeable columns, Bash and Security, need a placeable field at offset 0x118 to be set (matching/src/k/sw_c_placeable_target_actions.cpp, lines 187-244, CSWCPlaceable::GetTargetActions). The decompilation does not name that field. It enables only Bash and Security, so it is very likely the locked flag. Likely.
- The name has no "(Empty)" suffix (matching/src/k/sw_gui_target_action_menu.cpp, lines 355-399, CSWGuiTargetActionMenu::SetTarget). Confirmed. SetTarget is a NONMATCH by 57 instructions. Its note says that only frame slots and registers differ, so the behaviour is reliable.
- K1's container screen moves the pointer to the middle of its item list when it opens. It puts the pointer back where it was when it closes (src/units/1749/ce24b9330d-claude_gui_inv_container.cpp, lines 171-187, CSWGuiContainer::OnPanelAdded and OnPanelRemoved). Confidence is medium, because the function is a reconstruction in src/units that is not proven byte for byte.
- K1 clears the menu in these cases:
  - the footlocker is more than 30 m away;
  - the footlocker has been out of sight for more than 1 second;
  - the footlocker is no longer useable;
  - another object is selected.

  The footlocker being empty does not clear the menu. The player moving does not clear it either, as long as the footlocker stays within 30 m and in sight.

**How kjk should do it.**
- The fix belongs in the engine, in the Classic branch of crates/game/src/target_view.rs. It does not belong in the Classic mod.
- `float_held` exists so that a target chosen by hovering survives when the pointer moves from the object onto its block. It should apply the same rules as the remembered friendly target. The object must be within 10 m and in sight. When it is more than 2.5 m away, it must also be inside the front cone (the checks at target_view.rs:1139-1140).
- When that check fails, the target should drop even while the pointer rests on the block. The hover freeze then ends by itself, because it ends when there is no target (crates/ui/src/hud_layer.rs:675-678).
- kjk should also put the pointer back where it was when the container screen closes, as K1 does. This removes the most likely way the pointer ends up resting on the block.
- With this change, the footlocker in R3 disappears as soon as it leaves the camera's front cone. K1 would keep its name at the side of the screen until the footlocker is 30 m away.
- This is a deliberate kjk difference. It follows kjk's own Classic rules for friendly objects, and it matches what the owner expects. The owner should still confirm it.
- If the owner wants K1's 30 m rule instead, that change belongs with the target selection work in the reticle part of R13.
- This change is a stopgap while hover still chooses the target. When the separation of hover and selection from R13 is made, `float_held` should be removed. The block then follows the selected target only, and the hover freeze only stops the block from moving, as K1's PositionMenu does.
- The range for a friendly object is the owner's choice (see Decisions for the owner). The first test below expects kjk's 10 m rule. If the owner picks K1's 30 m rule, the test must expect the footlocker to stay selected.
- An approved test in `crates/approved_tests/tests/` would place the player beside a footlocker with the pointer resting on its block. It would then move the player 6 m away, with the footlocker behind the camera, without moving the pointer. It would check that `ui.vm.target` is `None` within 0.5 seconds.
- A second case in the same test would start with a footlocker 3 m in front of the player and move the pointer from the footlocker onto its block. It would check that the footlocker stays the target.

### R6. The name bar over doors and footlockers is too tall

**Reported problem.**
The owner wrote "there is something about the door/footlocker ui tooltip that seems wrong., its big vertically. can u compare with original game?" (kjk-report-20261210-060845). The target is the door end_door02, 1.6 m away. The screenshot is 3024 by 1718 pixels. The block shows only the word "Door". The text is small, but the dark bar behind it is about 70 pixels tall and about 570 pixels wide.

**What we think the problem is.**
- kjk draws LBL_NAME and LBL_NAMEBG at their layout size of 200 by 26 layout pixels.
  - The K1 Classic mod's layout, mods/kotor-classic-rtwp-k1/ui/mipc28x6.toml, does not change these two controls.
  - `target_state` sets only their text and tint (hud.rs:1351-1359).
  - No other code resizes them.
- At this window size, one layout pixel is about 2.86 screen pixels. 26 layout pixels are therefore about 74 screen pixels, which matches the bar in the screenshot. The font of the label, dialogfont10x10, is much shorter than the bar.
- A second difference makes the block stand too high.
  - kjk counts the height of the block down to the bottom of the first action button whenever the target has any action (hud.rs:566-573 and 727).
  - A plain unlocked door or footlocker has one action, Open, and the Classic plain card hides its button (hud.rs:1332-1336 and 1383).
  - The block still counts the hidden button. It is 94 layout pixels tall instead of 33.
  - As a result, the name stands 61 layout pixels higher above the object than it should.

**How the original game does it.**
- K1 sizes the name bar to its text. SetNameLabel sets the text, then sets the height of LBL_NAME and LBL_NAMEBG to the height of the text box (matching/src/k/sw_gui_target_action_menu.cpp, lines 135-154, CSWGuiTargetActionMenu::SetNameLabel). Confirmed.
  - It moves the health bar and its background so they start 1 pixel under the name.
  - It moves the frame (BTN_TARGETn), the icon (LBL_TARGETn) and the arrows of each action column so they start 9 pixels under the name.
- The 1 and the 9 are not fixed numbers in the code. Initialize measures them from the layout when the menu is set up (same file, lines 405-420, CSWGuiTargetActionMenu::Initialize). The 1 is the top of the health bar minus the bottom of the name (27 - 26). The 9 is the top of the first frame minus the bottom of the name (35 - 26). The frame is BTN_TARGETn (matching/src/k/sw_gui_main_interface_action_init.cpp, lines 9-25). Confirmed.
- This runs every frame. Confirmed.
  - SetTarget calls SetNameLabel (sw_gui_target_action_menu.cpp, lines 355-399).
  - PopulateMenus calls SetTarget (lines 315-349).
  - CSWGuiMainInterface::UpdateActions calls PopulateMenus (lines 427-480).
  - CSWGuiMainInterface::Draw calls UpdateActions (matching/src/k/sw_gui_main_interface.cpp, line 456).
  - PopulateMenus, SetTarget, UpdateActions and Initialize are NONMATCH. Their notes say that only registers, frame slots or load order differ, so the behaviour is reliable.
- So "Door" gets a bar one text line tall, and a long name that wraps gets a taller bar. The exact height of one line comes from the font dialogfont10x10 (K1's mipc28x6.gui) and its .txi metrics. The decompilation does not contain that number. Reading the font's .txi file would settle it.
- K1 counts the action columns in the height of the menu only when at least one column has an action. Otherwise the menu ends at the health bar (sw_gui_target_action_menu_position.cpp, lines 14-27). Confirmed.
- An unlocked door very likely has no columns. Both door columns need a door field at offset 0x108 to be set (matching/src/k/sw_c_door_target_actions.cpp, lines 148-185, CSWCDoor::GetTargetActions). Both placeable columns need a field at offset 0x118 (see R3). The decompilation does not name either field, but each enables only Bash and Security, so each is very likely the locked flag. Likely.

**How kjk should do it.**
- This is an engine change in crates/ui/src/screens/hud.rs. It applies to every mode, because the name bar is the game's own layout control.
- When the block is laid out for a target, kjk should do the following:
  - Measure the height of the name text in LBL_NAME's font, wrapped to LBL_NAME's width.
  - Set LBL_NAME and LBL_NAMEBG to that height.
  - Move LBL_HEALTHBG and PB_HEALTH so they start 1 layout pixel under the name.
  - Move BTN_TARGETn, LBL_TARGETn and the arrow buttons so they start 9 layout pixels under the name.
- The two gaps should be read from the layout, as K1 does, not hard-coded. After that, `block_height`, `float_at` and the hover freeze use the new positions without further changes.
- `floated` should also pass the plain-card rule into the block height (hud.rs:727). A block that shows no buttons then ends at the health bar, as K1's does.
- If R5's change is made, an unlocked door or footlocker has no actions, and `floated` already ends the block at the health bar. This change to `floated` is needed only while the Classic mode keeps Open as a hidden action.
- I checked only K1. I did not check TSL's layout or executable. A TSL decompilation would show whether TSL sizes its name bar the same way.
- A test would be a UI probe in crates/ui_probes/src/probes/hud.rs, called from an approved test in crates/approved_tests/tests/. The probe lays out the block for a door named "Door" with one hidden action. It would check three things:
  - LBL_NAMEBG is one text line tall.
  - PB_HEALTH starts 1 layout pixel under it.
  - The floated block ends at the health bar, with its bottom edge 32 physical pixels above the menu point. The probe passes a pixel size of 1.0, as the existing probes do, so the test expects 32 layout pixels.
- A second case with a long name would check that the bar grows to two lines and that the buttons move down with it.

### R7. The door block vanishes and comes back during a Security attempt

**Reported problem.**
The owner wrote "when i pressed to use security it hid the door tooltip for a split second during the attempt then it came back, it should go away" (kjk-report-20261210-060921). The screenshot is black, because the conversation end_room3 was running when the report was made (breadcrumbs.txt). The log in the report shows the order of events (kjk.log, lines 195-202).
- At 06:08:51.25, the player switched control to Trask (SimId 219).
- At 06:08:54.76, a character with no sound set said the line for starting Security (sound-set slot 22). The player character's sound set is pc18, so this character was Trask.
- At 06:08:56.23, 1.48 seconds later, the same character said the success line (slot 24).
- In the same instant, control switched back to the player character, the room behind the door became visible, and the battle music started.

So Trask's Security attempt took the full 1.5 seconds, succeeded, and opened the door.

**What we think the problem is.**
- The most likely cause is the end of the walk to the door.
- When the player picks Security from the block while out of reach, kjk starts a walk to the door (target_view.rs:1436-1443). While the walk runs, the walk itself keeps the door as the target (target_view.rs:1184-1186).
- While the walk runs, the block is marked busy (target_view.rs:1430 and 1568). This has three effects.
  - A busy block hides its action buttons (hud.rs:1383) and shrinks (hud.rs:727).
  - A pointer resting on the Security button no longer counts as over the block, because hidden buttons are skipped (hud.rs:703-710).
  - The hover freeze therefore ends 0.5 seconds later (hud.rs:688-690).
- When the character arrives, kjk ends the walk and starts the attempt in the same frame (target_view.rs:1451-1453). From the next frame on, nothing from the walk keeps the door. The target goes back to the pointer pick (target_view.rs:1175 and 1186-1188).
- Picking Security from the block never makes the door the remembered target. Only a left-click on the object in the world sets `ClassicTarget` (target_view.rs:1124-1128).
- A click on the block is not a world click. The HUD takes the pointer, and the view mod then gets no pick and no click (crates/game/src/view_mods.rs:2457-2468, ui_view.rs:1679-1683).
- So if the pointer is not over the door at that moment, the door stops being the target. The block disappears just as the 1.5-second attempt begins.
- The block comes back when the door passes under the pointer again. This is likely to happen while the camera settles behind Trask at the door.
- When the attempt succeeds, the door opens, and kjk drops a door that is opening (target_view.rs:1087-1098).
- The log does not show the walk, and I did not get a usable replay. So this is the likely cause, not a proven one. A probe would settle it. It would pick Security from the block 5 m from a locked door and record `ui.vm.target` on every frame through the end of the walk.

**How the original game does it.**
- Using an action from the menu does not clear the target. Confirmed for the code.
  - CSWGuiMainInterface::OnActionClicked calls RefreshTargetActions first only when a global flag is set (matching/src/k/sw_gui_main_interface.cpp, lines 555-572). The decompilation names that flag g_bClearTargetOnAction.
  - The input code, however, sets the flag from whether input event 0xDD or 0xDE is held down (src/units/0949/7cc1968498-client_input_frame.cpp, lines 431-433).
  - While that input is held, the action keys cycle through actions instead of using them (lines 437-457).
  - Module loading resets the flag to 0 (src/units/1690/348d8cc11b-claude_w1_route_bodies.cpp, line 1822).
  - So in normal play, a click on Security does not clear the target. I did not look up which key input 0xDD and 0xDE are.
- UseAction plays GUI sound 6, calls the action and makes the used button flash (sw_gui_target_action_menu.cpp, lines 487-555, CSWGuiTargetActionMenu::UseAction). It does not hide the menu. Confirmed.
- K1 shows the menu whenever there is a target (sw_gui_target_action_menu_position.cpp, lines 12-13 and 114-116). It refills the menu from the target every frame, through UpdateActions as described in R6. Nothing in this path checks whether the character is busy. Confirmed.
- UseAction and UpdateActions are NONMATCH. Their notes say that only registers and frame slots differ.
- Passive selection keeps the door as the target while the character walks and works, because the door stays within 30 m and in sight (selection.cpp, lines 430 and 521-541). Confidence is medium, because the function is a reconstruction in src/units.
- On the server, AIActionUnlockObject queues a walk to the door when the character is out of reach, and the character says nothing yet (src/units/1657/f8bf5513b7-claude_w5_object_actions.cpp, lines 719-725, CSWSObject::AIActionUnlockObject). The first time the action runs with the character in reach, the character says the line for starting Security, voice-set entry 0x17, once (lines 727-733). A creature flag at offset 0x9A4 makes sure the line plays only once. Confidence is medium, because the function is a reconstruction in src/units.
- The next run starts the 1.5-second unlock animation and sends a 1500-millisecond timing bar (lines 735-750). This fits the report's log, where the line plays 1.48 seconds before the success line. Confidence is medium, because the function is a reconstruction in src/units.
- The client reads that timing message and draws nothing (matching/src/c/sw_c_message.cpp, lines 298-314, CSWCMessage::HandleServerToPlayerGuiTimingEvent_Info). K1 shows no progress bar for Security. Confirmed.
- After the animation, the server rolls the Security check. On a success it opens the door at once (claude_w5_object_actions.cpp, lines 853-859). Confidence is medium, because the function is a reconstruction in src/units.
- During the attempt the door is still locked, so the menu still shows Bash and Security. After the success the door is no longer locked, so both columns disappear and only the name stays (sw_c_door_target_actions.cpp, lines 155-183). Likely. The decompilation does not name the client's copy of the locked flag (m_n108) for certain.
- The open door then stops being a valid target. Likely. The field name is the decompiler's guess, but the code that changes the field is clear.
  - The validity test rejects a door whose state byte at offset 0x2CC is not zero (nearest.cpp, lines 98-101).
  - That byte moves to its next value when the client's "done opening" animation event arrives (src/units/1500/f44c564da6-door_state_extension.cpp, lines 16-41).
  - So K1 drops the door when its opening animation ends.
- In short, K1 does not hide the menu when the player picks Security, while the character walks to the door, or while the attempt runs. The menu stays on the door the whole time and goes away after the door has opened.

**How kjk should do it.**
- This is an engine change in the Classic branch of crates/game/src/target_view.rs.
- When the player picks an action for an object, from the block or with a world click, kjk should make that object the remembered target. It should set `ClassicTarget`, as a world click already does. `sticky_valid` then keeps the door during the walk and during the attempt. At the door the character stands within 2.5 m, where the front-cone check does not apply.
- Under K1's 30 m rule from R13, `sticky_valid` keeps the door for the same reason, because the door stays within 30 m and in sight. Once R13 makes the block follow the selected target only, the door is already the selected target when the player picks Security from its block, and this step is no longer needed.
- Another way is to add an "acting" lock next to `walking` and `reviving` (target_view.rs:1184-1186). It would last until the sim reports the skill use as finished. For Security that is 1500 ms (data/rules/interaction.toml, lines 65-74). Setting `ClassicTarget` is simpler and closer to K1, where the menu always belongs to the selected target.
- The drop after the door opens can stay as it is. kjk drops the door when it starts to open, which is about one opening animation earlier than K1. The difference is small and does not change play.
- The owner wrote "it should go away". K1 does not hide the menu during the attempt. It removes the menu only after the door opens. If the owner wants the block hidden while the attempt runs, that would be a deliberate kjk difference, and the owner should confirm it first.
- kjk hides the action buttons during the walk (hud.rs:1383), and K1 does not. This is an existing kjk choice, and the fix above does not need to change it.
- The test would be an approved test in crates/approved_tests/tests/. It could drive the game the way the Security driver in crates/launcher/src/security_verbs.rs (lines 246-257) does, or call a new game probe behind the `probes` feature.
  - It would start 5 m from a locked door, hover the door, pick Security from the block and leave the pointer where the button was.
  - It would check that `ui.vm.target` names the door on every frame until the door opens.
  - It would check that `ui.vm.target` is `None` afterwards.

### R13, looting part. Opening containers in combat

**Reported problem.**
The owner asked "also, should it really be possible to loot stuff in combat? check original" (kjk-report-20261210-061708).
- The screenshot shows the game paused with "Enemy Sighted".
- A hostile reticle is on Sith soldiers about 21 m away.
- A small "Remains" name bar is near the middle of the screen.
- The breadcrumbs name the target as "Remains", 4.4 m away.
- The file rtwp.json says that the player is in combat.

**What we think the problem is.**
- kjk lets a player open a container in combat.
  - The sim's container step checks only three things: the player's character is alive, the character is within reach, and the container is not locked (crates/sim/src/world/containers.rs, lines 137-139 and 203-256).
  - A container offers Open, or Open and Security when it is locked. Neither choice has a combat check (crates/sim/src/target.rs, lines 756-819).
- In a game played alone, kjk stops the world while the container screen is open. The container screen is not on the list of live screens (crates/game/src/sim_host.rs, lines 3025-3041).
- In a game that others can join, nothing pauses (docs/UI.md, lines 642-645). That is a deliberate kjk rule.
- This matches K1, so the looting itself is not a bug.

**How the original game does it.**
- K1 lets the player open a container in combat. None of the four steps of opening a container checks combat. Each step was read in the decompilation. The steps that rest on files in src/units have medium confidence.
  - The left-click default action for a placeable with an inventory is Open (strref 365, icon i_openplace). The code that builds it has no combat check (src/units/0042/6443edf671-w5_default_actions.cpp, lines 290-319, CClientExoAppInternal::GetDefaultActions). An area check there removes only the Bash action.
  - The click handler for the world runs the first default action with no combat check (matching/src/n/client_input_mouse_click.cpp, lines 49-76, CClientExoAppInternal::HandleMouseClickInWorld).
  - The client's use call sends the request only when CanPerformAction allows it (matching/src/k/sw_c_placeable_door_actions.cpp, lines 16-21, CSWCPlaceable::ActionMenuUse). CanPerformAction only checks how much time has passed since the last action (matching/src/n/gui_in_game_dialog_lists.cpp, lines 176-189).
  - The server's use action fails in only two cases (claude_w5_object_actions.cpp, lines 958-1076, CSWSObject::AIActionUseObject, with the checks at lines 961-967). The first case is a user who is dead or out of action. The second case is a user who is a party member while a flag at offset 0xB4 of the in-game GUI is set.
- The flag at offset 0xB4 also blocks clicking an NPC to talk (src/units/0043/e99f65d4c0-interaction_npc.cpp, lines 20-31). It also blocks the solo-mode prompt (CGuiInGame::ShowSoloModeQuery, a reconstruction in src/units/1620, line 44). That suggests a flag for conversations or cutscenes, not for combat. Likely. The decompilation does not name the flag for certain.
- K1 pauses the game while the container screen is open (matching/src/c/gui_in_game.cpp, lines 331-357). CGuiInGame::ShowContainerGui calls SetPausedByCombat(1, 3, 0). CGuiInGame::HideContainerGui calls SetPausedByCombat(0, 0, 0). Confirmed.
- K1 has one looting rule that is not about combat. If the party leader is not the main player character, and the main player character is down, K1 marks the Open action as disabled. A placeable with a flag at offset 0x218 is exempt (w5_default_actions.cpp, lines 96-114). The same rule applies to the target menu (sw_c_placeable_target_actions.cpp, lines 205-219). The code is confirmed. The meaning of the flag at offset 0x218 is not named.
- In combat, K1's passive selection prefers a visible hostile creature when it picks a new target (selection.cpp, lines 553-595). So in combat K1 would not pick the Remains by itself. The player can still target the Remains and open them. How a click selects an object belongs to the reticle part of R13, which another investigator covers.

**How kjk should do it.**
- kjk should keep allowing looting in combat, because K1 allows it.
- In a game played alone, kjk should keep stopping the world while the container screen is open, because that matches K1's pause.
- In co-op, nothing pauses. This is a deliberate kjk difference and should stay.
- kjk does not have K1's rule that disables Open while the main player character is down and a companion leads. It could be added in the sim's container step. The case is rare. I did not check whether kjk lets a companion lead while the player character is down.
- The looting rule needs no fix. To keep the K1 behaviour in place, the sim's container probes (crates/sim/src/world/containers.rs, behind the `probes` feature) could get a case in which an Open in combat succeeds. An approved test in crates/approved_tests/tests/ would run that case.

### Other differences from the original (not reported)

- kjk adds "(Empty)" to the name of an empty container, which is how KOTOR 2 shows it (target_view.rs:206-235). K1's SetTarget shows the plain name (sw_gui_target_action_menu.cpp, lines 355-399).
- K1's menu for a locked door or container has two columns (sw_c_door_target_actions.cpp lines 148-185, sw_c_placeable_target_actions.cpp lines 187-244, w5_default_actions.cpp lines 272-319).
  - Column 0 is Bash, an attack with the i_attack icon (strref 368).
  - Column 1 is Security.
  - Open is not a column in K1. It is the left-click default action.
  - kjk lists Open, Security, Security with a spike, and Bash (target.rs:772-779 and 700-710).
- When Security unlocks a container in K1, the server queues a use of that container for the player character or the party leader. The container then opens at once (claude_w5_object_actions.cpp, lines 860-873). The decompiler names the stats flag checked there m_bIsPC. kjk leaves the container shut until the player uses it (crates/sim/src/world/locks.rs, line 35).
- K1's container screen moves the pointer to its item list when it opens. It puts the pointer back when it closes (claude_gui_inv_container.cpp, lines 171-187). kjk does neither.
- K1 drops an opened door as a target when its opening animation ends (see R7). kjk drops it when the door starts to open (target_view.rs:1087-1098).
- K1 keeps a selected friendly object while it is within 30 m, in any direction. K1 drops it after 1 second out of sight (selection.cpp, lines 392, 430 and 521-548).
- kjk's Classic mode drops a friendly object that is more than 10 m away. It also drops a friendly object that is more than 2.5 m away and outside the camera's front cone (target_view.rs:1130-1142).

## Combat dice and floating text (R2, R10, R16)

This section covers three reports from the owner's K1 run on the Endar Spire (`kjk play --profile profiles/classic-k1.toml --stage end_m01aa`). The reports are R2 (the word "Miss" in a bug report's picture), R10 (Sith troopers killed at once) and R16 (every enemy misses the player).

### Sources and limits

Each claim about the original names a confidence level.
- **High** means the function is in `matching/src`. It is either byte-matched (MATCH in `matching/status.csv`) or differs from the original only in register use (NONMATCH with a note that says so).
- **Medium** means the function comes from a hand transcription in `src/units`. Nobody has checked these byte for byte.
- **Low** means an inference that the decompilation does not show directly.

The exact dice rolls of these fights cannot be recovered from the reports.
- `kjk report replay` replays with `RuleBook::defaults()` and loads no mod (`crates/launcher/src/report_verbs.rs` lines 282–340, with the rule book at line 337). The Classic mod resolves every blow, so the replay drifts away from the recorded run at tick 60.
- The Classic mod writes a blow to the combat log only when it hits, unless the full log is switched on (`mods/kotor-classic-rtwp/wasm/src/rounds.rs` lines 427–441). The misses are therefore in no log.
- Either of two changes would make the rolls of a future report recoverable. The replay could load the profile's mods. Or the bug report could include the Classic combat log with the full log switched on.

### R2. "Miss" in the picture of a bug report

#### Reported problem

The owner wrote "also why does it say "Miss" when i press the bug report button". The report is kjk-report-20261210-060524. It was made at tick 1626 (13.0 s of game time), in the zip kjk-report-20261210-060524.zip.

The picture shows the player next to Trask in the first corridor. The white word "Miss" floats high above the far wall, a little right of the middle of the picture. In the 1600-pixel-wide copy of the picture, the word is centred at about x = 917 and y = 297. No creature stands under it.

The report's data agree that the player was not fighting.
- `rtwp.json` says the round is not in combat and the queue is empty. There is no target and no sticky target. The player's own clip is `pause2`.
- The player has 12 of 12 hit points and the weapon drawn.
- `breadcrumbs.txt` says "target none".
- The camera stood at (15.42, 16.92, 0.70). It faced 90 degrees with a pitch of -7 degrees and a field of view of 55 degrees.
- An earlier report, kjk-report-20261210-060508, was made at tick 1465 from exactly the same camera. Its picture shows no "Miss".

#### What we think the problem is

The word comes from the Classic mod's floating feedback. The mod floats "Miss" over the target of every missed blow, whoever attacked.
- The mod's `deal` function sends `feedback_kind::MISS` over the target of every miss (`mods/kotor-classic-rtwp/wasm/src/rounds.rs` lines 411–425). It does not look at who attacked.
- The engine turns that feedback into the fixed English word "Miss" in white (`crates/session/src/combat_mode.rs` line 237).
- The view floats the word over the target for 1,500 ms of game time (`crates/game/src/floaty_view.rs` line 45 and line 163). The view does not check who attacked either.

A real attack did happen, but the player did not make it. Two creatures of the module were fighting a duel about 104 m away, behind several walls.
- The first duelist is `end_jedi01`, from template `n_sithappren002`. It is a female Jedi in faction 2, with sound set 53, placed at (30.55, 119.76).
- The second duelist is `end_darkjedi01`, from template `n_sithappren001`. It is in faction 4, with sound set 61, placed at (28.99, 119.86).
- Both have 8 hit points and Min1HP set, so neither can die.
- The log records the Jedi's attack cry "sound-set line line="53/9" sound=n_jedimemf_atk1" at 06:04:41.76 (line 97 of the report's `kjk.log`). Sound set 53 belongs to `end_jedi01`, so the duel was being fought.
- I projected both duelists onto the picture from the report's camera. Bevy's field of view is vertical, so the 55 degrees span the picture's 909 rows. `end_darkjedi01` falls at about x = 915 and `end_jedi01` at about x = 928. The word is centred at about x = 917. Most likely, the word floated over `end_darkjedi01` after `end_jedi01` missed it.
- A float stays for 1.5 s of game time. The picture at tick 1465 shows no float, and the picture at tick 1626 shows one. So the miss happened between ticks 1466 and 1626, in the 1.3 s of play between the two reports.

The bug report button did not cause the miss. When the picture was taken, the player had no target, no queued action and no round. A float's lifetime is counted in game time. A float that is on the screen when the game pauses therefore stays on the screen for as long as the pause lasts. This makes a "Miss" from a distant fight likely to show up in a report's picture. The log does not show which input opened the second report.

#### How the original game does it

The original floats "miss" only when the player's own creature misses with a melee attack. The word floats over the target.
- `CSWSCreature::SignalMeleeDamage` checks each attack of the round. When an attack did not hit, it floats text of type 2 over the target. It does this only when the attacker is the creature the client controls (`matching/src/pilot4/a/sws_creature_signal_melee.cpp` lines 53–58). Confidence is high. The function differs from the original only in register choice.
- `CClientExoAppInternal::AddFloatyText` (MATCH) turns type 2 into GUI string 0x55D, which is strref 1373. It draws it in white at a scale of 1.5 (`matching/src/c/client_exo_app_internal_s5.cpp` lines 467–517). The English K1 `dialog.tlk` spells strref 1373 as "miss" in lower case. `GetGUIString` looks the string up by its strref (`matching/src/c/client_gui_string_list.cpp` lines 49–69). Confidence is high.
- The same function floats nothing when the player has switched floating text off in the feedback options. That option is bit 0x10 (line 471).
- The original has seven kinds of floating text:
  - the damage number (type 0)
  - the healing number (type 1)
  - "miss" (type 2)
  - the experience award (type 3)
  - the new level (type 4)
  - "Sneak Attack" (type 5, strref 1391)
  - "Spotted" (type 6, strref 42403)
- `AddFloatyText` has no type for a parry, a dodge, a deflection or an immunity. Scripts can still show "Resisted", "Immune" or "Saved" over a creature through `DisplayFeedBackText` (`matching/src/b/vm_commands_feedback_text.cpp`, a NONMATCH by 18 instructions). That command reads the string from rows 0, 1 and 2 of `feedbacktext.2da` and sets the creature's name text (`CSWCObject::SetNameInfo`). It is not floating text in the `AddFloatyText` sense. kjk already shows these words (`floaty_view.rs` lines 5-7).
- The only call with type 2 that I found in the decompilation is the one in `SignalMeleeDamage`. `CSWSCreature::SignalRangedDamage` makes no floating-text call (`src/units/1692/9ea2eb9d7d-claude_w1_chains_damage.cpp` lines 329–410). So a missed blaster shot floats nothing. Confidence is medium, because that file is a transcription and the decompilation may not cover every caller.
- Damage numbers follow the same rule.
  - A damage number floats over the struck creature when the player's creature dealt the damage (`src/units/1766/e0bfb48b22-claude_effects_g3_damage.cpp` lines 261–270 and 397–401).
  - A damage number also floats over the player's creature whenever it takes damage, unless the caller passed `bNoFloaty` (`CSWSCreature::DoDamage`, `matching/src/a/sws_creature_s9.cpp` lines 185–189). That function is a NONMATCH by 51 instructions, but the difference is only in register use and a repeated read, so the floating-text call is reliable.
  - kjk already follows this rule for damage numbers (`crates/game/src/floaty_view.rs` lines 28–33 and 66–97).
- The original places a float on its creature. It hides the float only while the creature is behind the camera (`CSWGuiFloatyText::Update`, `matching/src/k/sw_gui_floaty_text_init.cpp` lines 46–75). It does not test for walls. So a float seen through walls is not a difference in itself.

At tick 1626 the original would show nothing, because neither duelist is the player's creature. Confidence is high.

#### How kjk should do it

The fix belongs in the engine's view, not in the Classic mod. In co-op, each seat controls a different character, so only the view knows whose misses the viewer should see.
- `crates/game/src/floaty_view.rs` should float "miss" from the fighters' events. It should use the rule that `Damages::follow` already uses for damage numbers. An event floats "miss" when all of these are true:
  - Its result is Miss, Dodged or Parried. The original counts an attack as a hit only for results 1, 2 and 3, so it floats "miss" for every other melee result (`sws_creature_signal_melee.cpp` line 18). The Classic mod reports a melee non-hit as Miss, Dodged or Parried (`mods/kotor-classic-rtwp/wasm/src/rounds.rs` lines 406–425).
  - Its attacker (`by`) is the viewer's own character.
  - Its delivery is a blade, a stun baton or a fist, not a bolt.
  - The blow was resolved by the Classic mod (`PreResolved`). The action combat records a lightsaber block as `Outcome::Parried`, and that block must not float "miss".
  - The player has not switched off floating numbers. `floaty_view.rs` already checks this option for damage numbers (line 201).
- The sim already records every blow from the mod as a fighter event, misses included. `damage::apply` records the attacker, the result and the delivery of each blow (`crates/sim/src/combat/damage.rs` lines 1303–1314), and `harm.rs` line 1295 calls it for every blow. A blow from the mod reaches it as a `PreResolved` blow, and the mod's results 4, 8 and 9 become Parried, Miss and Dodged (`crates/sim/src/world/sim_v7.rs` lines 1592–1646).
- The Classic mod should stop sending the miss float (`mods/kotor-classic-rtwp/wasm/src/rounds.rs` lines 416–417). The other option is that the view ignores `feedback_kind::MISS` from mods. Without one of these, the player's own misses would float twice.
- The word should come from the TLK (strref 1373) instead of the fixed "Miss" in `crates/session/src/combat_mode.rs` line 237. A German or French install then shows its own word. The English install shows "miss".
- The mod also floats "Dodged", "Parried", "Immune" and "Deflected". K1's `AddFloatyText` has no such words. These words change no gameplay. If the team wants to keep them as a kjk extra, they should sit behind an option that the Classic profile leaves off.

These tests would prove the fix. Each one is a case in an approved test in `crates/approved_tests/tests/`. The test reaches the view's rule through a probe in `floaty_view.rs` behind the `probes` feature, next to `floaty_view::damage_probes` (`crates/game/src/floaty_view.rs` line 335).
- Two hostile creatures duel 20 m from the player in a scripted scene. No "miss" floats.
- The player misses a melee attack. One "miss" floats over the target.
- The target dodges or parries the player's melee attack. One "miss" floats over the target.
- In the action combat, a lightsaber blocks the player's swing. Nothing floats.
- An enemy misses the player, in melee or with a blaster. Nothing floats.
- The player misses with a blaster. Nothing floats.
- The approved tests that expect a mod miss float need to change (`crates/approved_tests/tests/suite/phase5_2_sim_abi_v7.rs` lines 817 and 966).

### R10. Sith troopers killed at once

#### Reported problem

The owner wrote "i just insta killed these sith troopers. are we sure that all dice rolls and combat is identical to the original game?". The report is kjk-report-20261210-061053. It was made at tick 14052, in the zip kjk-report-20261210-061053.zip.

The picture shows the player and Trask in the corridor after the first fight with Sith troopers. Two troopers in black armour lie dead in front of the player. The banner reads "Combat mode engaged. Press the Disengage button to cancel." The player wields a short sword (`w_shortswrd_001`) and has 12 of 12 hit points.

The log shows how short the fight was.
- The game resumed at tick 12951, at 06:10:27.85.
- The player's attack cries play at 06:10:28.09 and 06:10:30.23.
- A trooper's hurt cry `n_sithsoldr_hit1` plays at 06:10:30.73.
- So the fight lasted at most 1,101 ticks (8.8 s) before the report.

#### What we think the problem is

The speed of the kills is correct. The Endar Spire builds these troopers to lose.

The troopers are `end_sith2` and `end_sith3`. The player stood at (46.41, 31.07). The module places `end_repsol004` (tag `end_sith2`) at (46.78, 33.27) and `end_repsol005` (tag `end_sith3`) at (45.18, 32.45).
- Both troopers are level 1 soldiers. They have Strength 10, Dexterity 3, Constitution 10 and no natural armour.
- Both are armed with the "One Damage Blaster" (`end_1damblast`, base item 77, a blaster rifle). This blaster has an attack penalty of -5. It rolls no weapon dice. It adds 1 point of energy damage.
- `end_sith2` has 15 hit points. `end_sith3` has 1 hit point.
- kjk reads the same numbers. `kjk combat roster k1 end_m01aa` lists `end_sith2` with 15 HP and defence 6, and `end_sith3` with 1 HP and defence 6.

A trooper's defence is 10, minus 4 for Dexterity 3, which makes 6. Both games compute 6.

The player uses kjk's default `--class soldier` sheet (`crates/launcher/src/cli_play.rs` line 58; `Sheet::dev_soldier` in `crates/sim/src/combat/sheet.rs` lines 1258–1330).
- The sheet has Strength 16, Dexterity 14, Constitution 14, Intelligence 10, Wisdom 12 and Charisma 10.
- It is level 1, with a base attack bonus of 1 and 12 hit points.
- Once the player equips the short sword, kjk takes the weapon from the item (`crates/sim/src/inventory.rs` lines 1276–1282).
- A short sword rolls 1d6. It threatens a critical hit only on a natural 20, and a critical hit doubles its damage (`baseitems.2da` row 4).

The player's attack against a trooper works out as follows.
- The attack bonus is +14. That is 1 for base attack, 3 for Strength 16, and 10 for a melee attack against a target that wields a ranged weapon.
- kjk can add 2 more for flanking. This happens when a party member targets the same trooper within 3.5 m of it (`mods/kotor-classic-rtwp/wasm/src/d20.rs` lines 161–163; `crates/sim/src/world/sim_v7.rs` lines 796–810). The original has no flanking bonus. Against a defence of 6, this extra +2 changes nothing.
- Against a defence of 6, the player hits with every roll except a natural 1. That is a 95% chance per swing.
- A hit deals 1d6 + 3, which is 4 to 9 points and 6.5 on average. A critical hit deals 8 to 18 points.
- `end_sith3` dies to the first hit.
- `end_sith2` dies to the second hit 28% of the time, to the third hit 68% of the time, and to the fourth hit about 5% of the time. Critical hits make this slightly faster.

The player makes one swing per 3-second round, and Trask shoots at the same troopers. Killing both troopers in under 9 seconds is therefore the expected result.

kjk does one thing that makes the fight a little faster than a strict 3-second round. When the target of a round dies, kjk ends the round at once and starts the next one 250 ms later (`mods/kotor-classic-rtwp/wasm/src/rounds.rs` lines 199–211). The two attack cries are 2.1 s apart, which fits this. I did not find out whether the original also ends a round early when its target dies (see the table below).

The troopers attack the player at −8. That is 1 for base attack, −4 for Dexterity 3, and −5 for the blaster's penalty. Beyond close range they hit the player only on a natural 20, and each hit deals 1 point of damage. R16 covers this side of the fight.

#### How the original game does it

The original's rules produce the same quick kills. Confidence is high for the attack roll and the numbers. It is medium for the list of modifiers.
- `CSWSCreature::ResolveAttackRoll` rolls d20 and adds the attack modifier from `GetAttackModifierVersus`. It compares the total with the target's `GetArmorClassVersus`. A natural 1 always misses and a natural 20 always hits (the `CSWSCreature::ResolveAttackRoll` source in `matching/src/pilot4/b/`, lines 111–213). The function differs from the original only in register use.
- `CSWSCreatureStats::GetAttackModifierVersus` adds 10 for a melee attack when the target's main-hand weapon is a ranged weapon (`src/units/1671/666d6bf959-claude_combat_attack_attackstats.cpp` lines 362–372). The function has no flanking term (lines 269–414). The word "flank" appears nowhere in `matching/src`.
- In `CSWSCreatureStats::GetArmorClassVersus` (same file, lines 419–593), the defender's Dexterity and dodge bonus count only against an attacker the defender has seen. Against an attacker hidden by an invisibility or stealth effect, only a negative Dexterity counts. Against an attacker that is not hidden but that the defender has not yet seen, Dexterity does not count at all (lines 463–497). The test for a hidden attacker is `CSWSCreature::GetInvisible` (line 463). Confidence is medium, because this file is a transcription. A trooper that has seen the player therefore has a defence of 6.
- `CSWSItemPropertyHandler::ApplyAttackPenalty` (MATCH) turns the blaster's attack penalty into an attack-decrease effect of 5. The 5 comes from row 5 of `iprp_neg5cost.2da`, whose value is −5 (`matching/src/a/item_property_handler.cpp` lines 723–750).
- `CSWSCombatRound::StartCombatRound` (MATCH) sets every round to 3,000 ms (`matching/src/a/sws_combat_round.cpp` line 128).
- `CSWSCombatRound::CalculateOnHandAttacks` counts the main-hand attacks of a round (same file, lines 164–174). `CalculateOnHandAttacks` is a NONMATCH by 12 instructions, and the difference is only in register choice (line 163).
  - It starts from one attack. That count comes from `GetNumberOfAttacks`, which is a function that always returns 1 (listed as `ReturnTrue` in `status.csv`).
  - It adds the extra attacks from effects. `OnApply9A4` caps those at 2 (`matching/src/a/effect_list_handler3.cpp` lines 112–127, MATCH).
  - It adds one more for any rank of Flurry or Rapid Shot.
- The hit points are the values in the creature templates, 15 and 1.

The original's level 1 soldier matches kjk's sheet on abilities, hit points, base attack and saves. It does not match on feats.
- `classes.2da` row 0 (Soldier) has a hit die of 10. It recommends Strength 16, Dexterity 14, Constitution 14, Wisdom 12, Intelligence 10 and Charisma 10. With Constitution 14, a level 1 soldier has 10 + 2 = 12 hit points.
- In `cls_atk_1.2da`, level 1 has a base attack bonus of 1. In `cls_st_soldier.2da`, level 1 has saves of 2 (Fortitude), 0 (Reflex) and 0 (Will).
- The `sol_granted` column of `feat.2da` grants these feats to a level 1 soldier:
  - Armour Proficiency Light, Medium and Heavy (rows 4 to 6)
  - Power Attack (28) and Power Blast (29)
  - Weapon Proficiency Blaster (39), Blaster Rifle (40), Heavy Weapons (42) and Melee Weapons (44)
- `dev_soldier` has Weapon Proficiency Blaster, Blaster Rifle and Melee, plus Lightsaber Proficiency and Jedi Defense. It lacks Power Attack, Power Blast, Heavy Weapons and the three armour proficiencies.
- `feat.2da` does not grant a soldier Lightsaber Proficiency (row 43) or Jedi Defense (row 55). Both rows have `sol_granted` set to −1.
- `dev_soldier` also starts with three fragmentation grenades, a thermal detonator, two medpacs and an energy shield. The original's player starts with none of these.
- On the Endar Spire, the first footlocker (`end_locker01`) contains two medpacs, Clothing and a short sword. The second footlocker contains a Combat Suit, a long sword, a short sword and two fragmentation grenades.

The table compares every dice rule I audited. "Same" means the two games compute the same result. The table uses short file names, listed here.
- `ResolveAttackRoll` is the `CSWSCreature::ResolveAttackRoll` source in `matching/src/pilot4/b/`.
- `attackstats.cpp` is `src/units/1671/666d6bf959-claude_combat_attack_attackstats.cpp`.
- `damagestats.cpp` is `src/units/1672/ee06a4c5a3-claude_combat_attack_damagestats.cpp`.
- `rolls.cpp` is `src/units/1673/a7c3037992-claude_combat_attack_rolls.cpp`.
- `sws_combat_round.cpp` is `matching/src/a/sws_combat_round.cpp`.
- `sws_creature_signal_melee.cpp` is `matching/src/pilot4/a/sws_creature_signal_melee.cpp`.
- `sws_creature_s9.cpp` is `matching/src/a/sws_creature_s9.cpp`.
- `d20.rs`, `feats.rs` and `rounds.rs` are in `mods/kotor-classic-rtwp/wasm/src/`.
- `sheet.rs` is `crates/sim/src/combat/sheet.rs`.
- `passive.rs` is `crates/sim/src/combat/passive.rs`.

| Rule | Original K1 | kjk Classic mod | Result |
|---|---|---|---|
| Attack roll | d20 + attack modifier against defence (`ResolveAttackRoll` 111–213) | The same (`d20.rs` 581–592) | Same |
| Natural 1 and 20 | A natural 1 always misses. A natural 20 always hits. | The same (`d20.rs` 592) | Same |
| Automatic hit | An automatic-hit flag hits before the natural 1 test. | `ASSURED_HIT` hits on any roll (`d20.rs` 584, 592). | Same |
| Base attack bonus | From the class tables | From the sheet, built from the same tables | Same |
| Ability on attack, melee | Strength. With a lightsaber, the higher of Strength and Dexterity (`attackstats.cpp` 374–387). | The same in K1 (`feats.rs` 286–303) | Same |
| Ability on attack, ranged | Dexterity with no armour cap. A stunned or dying creature counts a positive Dexterity as 0 (`attackstats.cpp` 375–376, a transcription with medium confidence). The armour cap of `GetDEXMod` applies only to defence. | Dexterity with no armour cap (`feats.rs` 294–296) | Same |
| Weapon Focus | +1 | +1 (`d20.rs` 134–136) | Same |
| Not proficient | No term in `GetAttackModifierVersus` | −4 (`d20.rs` 140–142) | Differs. I did not check whether the original blocks the equip instead. |
| Dueling | +1, +2 or +3 with a one-handed blade or a pistol (`weaponwield` 2 or 4) in the right hand and nothing in the left. The same rule applies to the attack roll and to defence (`GetTotalACFeatMod`, `matching/src/f/stats_getters.cpp` 1268–1286, MATCH). | The attack roll gets +1, +2 or +3 with a one-handed weapon that is not ranged, which includes the stun baton (`d20.rs` 147–151). Defence gets the bonus with any one-handed weapon, including the stun baton and pistols (`passive.rs` 247–258). | **Differs**. kjk denies the attack bonus with a pistol. kjk allows the attack and defence bonus with a stun baton, which the original does not. |
| Two-weapon fighting | Off-hand and main-hand penalties, reduced by the two-weapon feats (`attackstats.cpp` 269–414) | `feats::two_weapon_mod` tables | Not compared in detail |
| Melee against a ranged wielder | +10 (`attackstats.cpp` 362–372) | +10 in K1 (`d20.rs` 155–157, `feats.rs` 331–337) | Same |
| Ranged at close range | +10 when the 3D distance is at most 5 m (`attackstats.cpp` 348–361). The constant is 25.0, which is 5 m squared. | +10 when the distance is at most 10 m (`d20.rs` 62 and 158–160) | **Differs** |
| Flanking | None | +2 per flanking ally, at most +4, for melee (`d20.rs` 161–163) | **Differs** |
| Item and effect attack modifiers | Applied as effects. The One Damage Blaster is −5. | Effects plus the weapon's attack bonus, capped at ±20 in K1 (`d20.rs` 168–169) | Same for these troopers. I did not check whether the original caps the total. |
| Power Attack, Power Blast | −3 to attack. +5, +8 or +10 damage by rank (`damagestats.cpp` 224–238). | The same (`feats.rs` feat table) | Same |
| Flurry, Rapid Shot | −4, −2 or −1 to attack by rank, and +1 attack at every rank (`sws_combat_round.cpp` 164–174). Rows 26 and 53 are Master Rapid Shot and Master Flurry. | The same values and +1 attack (`d20.rs` 186–219) | Same |
| Attacks per round | 1, plus up to 2 extra attacks from effects, plus 1 for Flurry or Rapid Shot. +1 off-hand attack with two weapons or a double weapon (`sws_combat_round.cpp` 164–198). | The same, with at most 4 main-hand attacks in K1 (`d20.rs` 197–219) | Same. kjk also has a rule that Force Speed adds no attack during Power Blast or Sniper Shot (`d20.rs` 192–193, 206–212). That rule is not in `CalculateOnHandAttacks`. I did not find whether the original has it elsewhere. |
| Round length | 3,000 ms (`sws_combat_round.cpp` 128) | `round_ms`, 3,000 ms (`rounds.rs` 196, 577) | Same |
| Timing of blows in a round | Each damage event waits half the animation time of each attack before it (`sws_creature_signal_melee.cpp` line 59). An attack action's animation time is (`g_nCombatAnimationTime` + 3,000) ÷ 2 (`sws_combat_round.cpp` line 536). | Blows spread evenly over the first 1.5 s (`d20.rs` 384–449, `SWING_MS` at line 400) | Not settled. The value of `g_nCombatAnimationTime` is not in the matched sources. Finding where the game sets it would settle this. |
| A round whose target dies | Not found | The round ends at once and the next starts 250 ms later (`rounds.rs` 199–211). | Not settled. Tracing `CSWSCombatRound::IncrementTimer` and the end-of-round script would settle this. |
| Critical threat range | 21 − the threat width. The width is the weapon's threat, doubled by Keen, plus one more weapon threat per rank of Critical Strike or Sniper Shot (`GetCriticalHitRoll`, `matching/src/f/stats_getters.cpp` 1636–1675). | The same width, clamped to 1 to 19 (`d20.rs` 616–629) | Same in practice |
| Critical confirmation | d20 + attack modifier against defence. A 20 does not confirm automatically and a 1 does not fail automatically (`ResolveAttackRoll` 111–213). | A 20 always confirms and a 1 always fails (`d20.rs` 631–634). | **Differs** |
| Target immune to criticals | The threat and the confirmation are rolled. A confirmed critical becomes a normal hit with combat message 0x7E. | No threat is rolled (`d20.rs` 628–629). | Same damage. Different feedback. |
| Critical multiplier | The base item's multiplier, 2 by default (`GetCriticalHitMultiplier`) | The same (`d20.rs` 643–647) | Same |
| Damage dice on a critical | The weapon dice are rolled once per multiplier (`damagestats.cpp` 310–523). | The dice are rolled once and the sum is multiplied (`d20.rs` 733–805). | **Differs** in spread, not in range |
| Strength on damage | The full Strength modifier for any melee attack. No half for the off hand and no 1.5 times for a double weapon (`damagestats.cpp` 248–305). | Half for the off hand and 1.5 times for a double weapon in K1 (`d20.rs` 809–824) | **Differs** |
| Weapon Specialization | +2 | +2 | Same |
| Minimum damage | At least 1 before the target's defences (`damagestats.cpp` 503–508) | At least 1 before the multiplier | Same |
| Sneak attack dice | d6 per rank, added once and not multiplied (`damagestats.cpp` 416–430) | The same | Same |
| Sneak attack conditions | The target is stunned or dying, or has not seen the attacker, or the attacker is more than 45 degrees off the target's facing. A ranged sneak attack must be within 10 m, except against a stunned or dying target, where there is no range limit. A target immune to sneak attacks or critical hits is protected only in the first two cases, and the attacker then sees combat message 0x86. The facing case has no immunity test (`ResolveSneakAttack`, `matching/src/f/combat_ai.cpp` 1229–1274, NONMATCH by 73 instructions in register use only). | The target is helpless or unaware, or the attacker is in stealth or makes an opening leap, or the attacker is in the target's rear 90 degrees while the target fights someone else. A ranged attack must be within 10 m (`d20.rs` 706–728). | **Differs** |
| Damage immunity, resistance, reduction | Steps in order: immunity percent, the single strongest resistance effect (energy shields included), Improved Toughness −2 and Wookiee Endurance −2 on every damage type, damage reduction (`src/units/1679/1d724b70bc-claude_0963_bodies_damage.cpp` 81–304) | Steps in order: immunity percent, the energy shield, Improved Toughness on physical damage only, Wookiee Toughness, the highest flat resistance, the difficulty percent (`d20.rs` 281–335) | **Differs** |
| Difficulty | Difficulty options 3 and 4 shift the dice rolls (`CSWRules::GetWeightedDamageAmount`, `damagestats.cpp` 125–145). Damage that party members take is multiplied by 0.5, 1.0 or 1.5 (`DoDamage`, `sws_creature_s9.cpp` 131–148). | A percent setting for each side (`d20.rs` 333–334). No criticals against the party on Easy (`rounds.rs` 954–963). | **Differs**. I did not find the Easy rule in `ResolveAttackRoll`. |
| Defence | 10 + armour + natural armour + Dexterity (capped by armour) + dodge + deflection + Dueling. A helpless defender loses its positive Dexterity and takes −4 (`attackstats.cpp` 419–593). | 10 + Dexterity (capped by armour) + the sheet's defence + Dueling. The same helpless rule (`sheet.rs` 1183–1194; `d20.rs` 177–184). | Same, except for the next row |
| Dexterity against an unseen attacker | The defender's Dexterity and dodge bonus count only against an attacker the defender has seen. Against an attacker hidden by an invisibility or stealth effect, only a negative Dexterity counts. Against an attacker that is not hidden but that the defender has not yet seen, Dexterity does not count at all (`GetArmorClassVersus`, `attackstats.cpp` 463–497, a transcription with medium confidence). | Always counts | **Differs** |
| Blaster bolt deflection | d20 + 6 (Master Jedi Defense, row 24) or + 3 (Advanced Jedi Defense, row 1), plus base attack and skill and effect bonuses, against the attack total. Needs Jedi Defense (row 55), Advanced or Master Jedi Defense, and a lightsaber (`rolls.cpp` 419–577). | Needs a lightsaber (`d20.rs` 512–531). | Not compared in detail |
| Saving throws | Not audited | A natural 1 fails and a natural 20 succeeds (`d20.rs` 461–471). | Not audited |

#### How kjk should do it

The kill speed needs no change. The dice fixes below belong in the Classic mod, in `mods/kotor-classic-rtwp/wasm/src/d20.rs` and `feats.rs`, because the mod resolves Classic combat.
- Remove the K1 flanking bonus (`d20.rs` lines 161–163). Keep the TSL Dual Strike line (lines 164–166) for TSL. Whether TSL has a general flanking bonus is outside this audit.
- Split `CLOSE_CM` (line 62) into two constants. Ranged sneak attack keeps 10 m, which matches the 10.0 in `ResolveSneakAttack`. The +10 close-range bonus for ranged attacks uses 5 m, measured in 3D like the original.
- Fix the other rows marked "Differs" in the table. Each one is a local change in `d20.rs` or `feats.rs`.
- Starting the next round early after a kill is a kjk choice. It should stay only if the original turns out to do the same. Otherwise it should go behind an option.

The player's sheet is an engine question.
- `dev_soldier` is a fair match on abilities, hit points, base attack and saves.
- For Classic runs, `player_sheet` (`crates/launcher/src/cli_play.rs` lines 493–569) should build a level 1 soldier from `classes.2da` and the feats in the `sol_granted` column of `feat.2da`, with no starting items. `dev_soldier` can stay for developer tests.

These tests would prove the fixes. The first three are cases in an approved test in `crates/approved_tests/tests/`. The test calls a probe in the sim, behind the `probes` feature, that runs the Classic mod's attack roll on fixed sheets.
- In K1, a melee attack with two allies next to the target has the same attack bonus as one without them.
- In K1, a ranged attack at 6 m gets no +10, and one at 4.9 m gets +10.
- A confirmation roll of 1 confirms when 1 + the attack bonus reaches the defence.
- A golden scenario with a fixed seed puts the player against `end_sith2` and `end_sith3`. It checks that the player hits 95% of the time over many rounds.

### R16. Every enemy misses the player

#### Reported problem

The owner wrote "everyone just misses me it seems?". The report is kjk-report-20261210-062119. It was made at tick 22148, in the zip kjk-report-20261210-062119.zip.

The picture is paused. Five Sith soldiers stand 10 to 15 m ahead in a wide corridor. Two "Miss" words, one above the other, float just above the player's head. The target is `end_cut2_sith4`, a Sith Soldier 10.78 m away, with a full health bar.

The report's data show that the player took no damage.
- In `rtwp.json`, the player has 12 of 12 hit points and a drawn short sword. The sim's combat flag is set.
- The player's clip is `g2d1` (exchange 12). The target's clip is `b7a2`.
- The battle music starts at 06:18:23.67, which is about tick 21385.
- The reinforcements `end_reinforce3` and `end_reinforce4` appear at tick 21664.
- So the fight had run for about 763 ticks (6.1 s of game time) when the report was made. The owner paused often in that time.

#### What we think the problem is

There are two separate things here. The many misses are what the original's numbers produce. The two "Miss" words over the player's head are a display that only kjk shows.

**The misses match the original's numbers.**
- The soldiers from the cutscene group are `end_cut2_sith1` to `end_cut2_sith5`. For example, `end_cut2_sith4` comes from template `end_repsol009`. They are level 1 soldiers with Dexterity 3 and the One Damage Blaster. Their attack bonus is 1 − 4 − 5 = −8.
- The reinforcements are level 1 Minions (class 8). They have base attack 1 from `cls_atk_1.2da`, Dexterity 12, 12 hit points and the One Damage Blaster. Their attack bonus is 1 + 1 − 5 = −3.
- kjk computes the player's defence as 10, plus 2 for Dexterity 14, plus the armour's bonus (`crates/sim/src/combat/sheet.rs` lines 1183–1194; `crates/sim/src/inventory.rs` lines 1283–1294).
- With the Clothing from the first footlocker, the armour bonus is 0 and the defence is 12.
- With the Combat Suit from the second footlocker (base item 38, armour 4, Dexterity limit 5), the defence is 16.
- The R10 and R16 pictures show the player in a different outfit from the start of the game. The report does not say which armour it is. The save `now.kjkv` would settle it, but `kjk save inspect --json` prints only a summary.

This table shows each shot's chance to hit the player.

| Shooter | Attack bonus | Against defence 12 | Against defence 16 |
|---|---|---|---|
| Cutscene soldier, beyond close range | −8 | 5% (natural 20 only) | 5% (natural 20 only) |
| Cutscene soldier, within close range | +2 | 55% (10 or more) | 35% (14 or more) |
| Reinforcement, beyond close range | −3 | 30% (15 or more) | 10% (19 or more) |
| Reinforcement, within close range | +7 | 80% (5 or more) | 60% (9 or more) |

- Close range is 5 m in the original and 10 m in kjk.
- Most soldiers in the picture stand 10 m or more from the player. The targeted soldier stands at 10.78 m, just beyond kjk's close range.
- Each hit deals 1 point of damage.
- In 6.1 s, each soldier fires about twice. Some of those shots go at Trask or at the Republic soldiers. Zero hits on the player is a likely result, not a sign of a bug.
- Between 5 and 10 m, kjk's 10 m close range makes the soldiers more accurate than in the original, not less.

kjk adds no extra defence in Classic mode.
- The Classic mod reads the sheet's defence (`read_combat_sheet`, `crates/sim/src/world/sim_v7.rs` lines 698–889). That defence is 10 + Dexterity (capped by armour) + the sheet's defence + Dueling.
- `dev_soldier` has Jedi Defense, but kjk's bolt deflection needs a lightsaber (`mods/kotor-classic-rtwp/wasm/src/d20.rs` lines 512–531). With a short sword, Jedi Defense does nothing.
- The rule for helpless defenders is the same as the original's (`d20.rs` lines 177–184).
- kjk has no penalty for range and no penalty for shooting into melee. The original has neither.

**The two "Miss" words over the player come from kjk only.** The cause is the same as in R2. The Classic mod floats "Miss" over the target of every missed blow (`mods/kotor-classic-rtwp/wasm/src/rounds.rs` lines 411–425), and here the target was the player. The original floats nothing when an enemy misses the player. kjk therefore shows every enemy miss as a word over the player's head. That makes a normal Endar Spire fight look broken.

The exact rolls cannot be recovered (see "Sources and limits").

#### How the original game does it

- The attack roll and the attack modifier are the ones described in R10 (the `CSWSCreature::ResolveAttackRoll` source in `matching/src/pilot4/b/`, lines 111–213; `src/units/1671/666d6bf959-claude_combat_attack_attackstats.cpp` lines 269–414). Confidence is high for the roll and medium for the modifiers.
- A ranged attack gets +10 only when the squared 3D distance between attacker and target is at most 25.0, which is 5 m (same file, lines 348–361). The constant is at line 79. Confidence is medium.
- `GetAttackModifierVersus` has no penalty for range and no penalty for shooting into melee (lines 269–414). Confidence is medium.
- In `GetArmorClassVersus`, the defender's Dexterity and dodge bonus count only against an attacker the defender has seen, which means the attacker is in the defender's list of seen creatures with bit 1 set. Against an attacker hidden by an invisibility or stealth effect, only a negative Dexterity counts. Against an attacker that is not hidden but that the defender has not yet seen, Dexterity does not count at all (lines 463–497). Dexterity is capped by the armour's Dexterity limit (lines 191–206 and 419–593). Confidence is medium, because this file is a transcription.
- A helpless defender loses its positive Dexterity and takes −4 (lines 588–591). Confidence is medium.
- An energy shield works as damage resistance with a pool of points, not as defence (`CSWSObject::DoDamageResistance`, `src/units/1679/1d724b70bc-claude_0963_bodies_damage.cpp` lines 192–304). Confidence is medium.
- When an enemy misses the player, nothing floats. Only the player's own melee misses float "miss" (see R2). Confidence is high.
- Damage that a party member takes is multiplied by the difficulty's multiplier. The multiplier is 0.5 on Easy, 1.0 on Normal and 1.5 on Difficult (`CSWSCreature::DoDamage`, `matching/src/a/sws_creature_s9.cpp` lines 131–148; `difficultyopt.2da`). Confidence is high.

So in the original, the same soldiers would miss the player just as often. Between 5 and 10 m they would miss more often. The player would see the bolts fly past, but no floating word.

#### How kjk should do it

- Apply the floating-text fix from R2 in `crates/game/src/floaty_view.rs`. Enemy misses then float nothing.
- Apply the 5 m close range from R10 in the Classic mod (`mods/kotor-classic-rtwp/wasm/src/d20.rs` lines 62 and 158–160).
- Optionally, count the defender's Dexterity and dodge bonus only against attackers the defender has seen, with the rule for hidden attackers given above. This needs two changes. The engine must add a "has seen the attacker" bit to the combat sheet view it builds (`read_combat_sheet`). The mod must then use that bit in `defense_against`. The effect on gameplay is small.
- Keep everything else. The misses are correct.

These tests would prove the fixes.
- An approved test in `crates/approved_tests/tests/` calls a probe in the sim that runs the Classic mod's attack roll and round count on fixed sheets. It puts a K1 trooper sheet with an attack bonus of −8 against defence 12 at 7 m. Only a natural 20 hits. At 4 m, a roll of 10 or more hits.
- A golden scenario at the Endar Spire's cutscene fight runs with a fixed seed. It counts what fraction of the shots at the player hit over many rounds, and checks that fraction against the table above.
- A bug report from that scenario shows no "Miss" over the player.

To check the next report of this kind roll by roll, the report needs the Classic combat log with misses included. The other way is for `kjk report replay` to load the profile's mods.

### Other differences noticed

The owner reported none of the items below. Each one is also in the R10 table, with citations.
1. Not reported. In kjk, a critical confirmation roll of 20 always succeeds and a roll of 1 always fails. The original has no automatic result on the confirmation roll.
2. Not reported. kjk rolls a critical hit's dice once and multiplies the sum. The original rolls the dice once per multiplier. The range is the same, but kjk's critical damage varies more.
3. Not reported. In K1 mode, kjk halves Strength on the off hand and multiplies it by 1.5 for a double weapon. The original adds the full Strength modifier to every melee attack.
4. Not reported. kjk stacks the energy shield with a flat resistance. The original applies only the single strongest resistance effect, and an energy shield counts as one of them.
5. Not reported. In K1 mode, kjk applies Improved Toughness only to physical damage. The original subtracts 2 from every damage type.
6. Not reported. I did not find a damage-reduction step in kjk's `Mitigation::mitigate`. The original runs one after resistance.
7. Not reported. kjk subtracts 4 from the attack of a character that is not proficient with its weapon. The original has no such term in its attack modifier.
8. Not reported. kjk counts the defender's Dexterity against every attacker. The original counts it only against attackers the defender has seen. Against a hidden attacker, the original counts only a negative Dexterity.
9. Not reported. kjk denies the Dueling attack bonus with a pistol, and it allows the Dueling attack and defence bonus with a stun baton. The original grants Dueling with a one-handed blade or a pistol in the right hand and nothing in the left.
10. Not reported. In kjk, a flanking sneak attack needs the attacker in the target's rear 90 degrees and the target fighting someone else. The original needs only that the attacker is more than 45 degrees off the target's facing.
11. Not reported. kjk handles difficulty with a damage percent for each side, and turns off critical hits against the party on Easy. The original shifts the dice rolls and multiplies the damage that party members take. I did not find the Easy rule in the original's attack roll.
12. Not reported. kjk floats "Dodged", "Parried", "Immune" and "Deflected". K1's floating text has none of these words. A K1 script can show "Immune" over a creature only through `DisplayFeedBackText`, which sets the creature's name text.
13. Not reported. kjk floats the fixed English word "Miss". The original reads strref 1373 from the TLK, which is "miss" in lower case in English.
14. Not reported. kjk's default `--class soldier` sheet has Lightsaber Proficiency, Jedi Defense, grenades, a thermal detonator, medpacs and an energy shield. K1 does not grant any of these to a level 1 soldier. The sheet lacks Power Attack, Power Blast, Heavy Weapons and the armour proficiencies that a K1 soldier has.

## Blaster bolts, blaster sounds and the stunned Jedi on the Endar Spire (R8, R12, R19, R20)

This section covers four reports. R8 and R12 are about blaster bolts that are not drawn in scripted scenes. R19 is about a Jedi who stands stunned in the middle of a scripted duel. R20 is about blaster shots that make no sound.

All four reports come from one session. The build was kjk v0.25.0-rc.3, commit 8867bbd46 with uncommitted changes. The owner played with `--profile profiles/classic-k1.toml --stage end_m01aa`, so the Classic mode (`kjk.kotor.classic_rtwp`) was on in every report.

**What was checked.** I read the kjk code and the decompilation. I also took apart the game's own scripts, and read its 2DA tables and templates, with `kjk show` and `kjk script dis`. A later check ran the scenes of R8 and R12 without a window, once in the Classic mode and once in the default action combat. Those runs proved the cause of R8 and R12, and the two sections say so. R19 and R20 were not run. Each point that only a run can settle is marked as unconfirmed, and the test that would settle it is given.

Where this section says "the original", it means K1's swkotor.exe as rebuilt in the decompilation at commit ac462c8. Paths into the decompilation start at its root folder.

---

### R8. No bolts in the first scripted fight

#### 1. Reported problem

The owner wrote: "in first scripted scene no of the soldiers are actually shooting blaster bolts, they just shoot and nothing happens".

The screenshot shows a cutscene with black bars above and below. Two Sith soldiers stand with rifles raised. A Republic soldier stands in front of them, and bodies lie on the floor. No bolt is visible.

The report data says the following.
- The tick is 12177 and the module is end_m01aa.
- The conversation is `end_room3`, at entry 1.
- The Classic mode's state (`rtwp.json`) says `in_combat` is false. The player has 12 hit points.
- The camera is at 45.59 34.79 0.38. It looks at yaw -78.1 and pitch -11.2.

Entry 1 of `end_room3.dlg` runs the script `k_pend_cut1_1`. The next two entries run `k_pend_cut1_2` and `k_pend_cut1_3`. All three scripts play a fight with `CutsceneAttack`. Each call names a target, an `animations.2da` row, an attack result and a damage amount.

`k_pend_cut1_2` and `k_pend_cut1_3` add more `b7a1` attacks with result 4 (a miss) and 0 damage. They also add one more hit for 40 damage.

`k_pend_cut1_1` makes three scripted attacks. Every one uses animation 239 (`b7a1`, a rifle burst) and result 1 (a hit).
- The Republic soldier `end_soldier2` shoots the Sith `end_sith2` at once, for 0 damage.
- The Sith `end_sith3` shoots `end_soldier2` after 0.5 seconds, for 0 damage.
- The Sith `end_sith2` shoots `end_soldier2` after 1.0 second, for 40 damage. This kills him.

The table `weapondischarge.2da` comes from `patch.erf`. Its row 239 has 3 shots and 2 hits. The shots fire 200 ms, 633 ms and 1200 ms after the clip starts. So each scripted `b7a1` attack should show three bolts.

#### 2. What we think the problem is

The scripted shots are lost because of the Classic ground movement. While the Classic mode's ground movement is on, `move_actors` clears the ATTACK button of every body before the firing step reads it. A run proved this.

How a scripted shot reaches kjk's combat:
1. The script calls `CutsceneAttack`. kjk queues a passive `Action::Attack` for the attacker. It also pushes an `effects::Strike` record with the target, the result and the damage (`crates/sim/src/script/engine.rs` 3312-3385). The strike is due half a round later (line 3374).
2. A conversation keeps the world held during the scene (`held.world`, `crates/sim/src/world/scene.rs` 93-121). While it does, kjk turns the Classic mode's combat off and runs the engine's own fire stage instead (`crates/sim/src/world/modes.rs` 153-198, and `crates/sim/src/world/stages.rs` 100-205). The comment there states the reason. A cutscene's fight belongs to its script, and without the engine's combat nobody would fight a duel that the cutscene waits for.
3. The held world does not turn off the Classic ground movement. `ground_nav()` does not look at `held` (`modes.rs` 196-198), so the ground movement stays on during the scene.
4. `minds` reads the attack that the script queued. It sets the attacker's target and combat timer from it (`crates/sim/src/world/minds.rs` 1111-1167).
5. The attacker's AI presses ATTACK in `minds::scene_attack` (`minds.rs` 3135-3201, the button at lines 3194-3199). It presses on only one step for each shot (line 3151). That step is the one whose time falls between the shot time and one step later. A shot that the script marks as a hit is aimed at the target's chest. The other shots are aimed past the shoulder (lines 3170-3191). `minds` stores the command at line 2279.
6. `move_actors` reads that command back (`crates/sim/src/world/movement.rs` 784-796, and `crates/sim/src/world.rs` 1821-1837). When the ground movement is on, it calls `sanitize_ground_nav_command` on the command (`movement.rs` 828-830). That function clears ATTACK, ALT_ATTACK and SABER_STYLE, and the BLOCK, KICK, GRAB and FEAT flags (`crates/sim/src/world/ground_nav.rs` 655-659). `move_actors` is its only caller. The cleared command is stored at `movement.rs` 910.
7. The firing step (`crates/sim/src/world/firing.rs`) fires only when ATTACK is pressed in that stored command (lines 443 and 458). It has no check of its own on the combat mode. So it never sees the press, and it spawns no `Missile`. A scene attacker would otherwise fire whether or not its gun's own refire time has passed (lines 432-442).
8. If a missile were spawned, the view would draw it, as it draws every missile in the snapshot that comes from a blaster (`crates/game_effects/src/combat_fx.rs` 939-986).

The check for a put-away gun (`firing.rs` 386-390) is not the cause. `weapon_away` is true only when the fighter has no target and its combat timer has run out (`crates/sim/src/combat/fighter.rs` 862-873). In a scene, `minds` already sets each shooter's target and combat timer from its queued attack (step 4), so `weapon_away` is false.

Scene melee does not use the ATTACK button. For a melee fight between two creatures outside the party, `minds` clears ATTACK and begins a KOTOR combat round instead (`minds.rs` 1713-1743). So the ground movement does not stop a scripted melee fight.

**What the runs showed.** Each run played `end_m01aa` without a window, started the conversation `end_room3` with Trask, wrote 25 dumps 500 ms apart and then quit. One run used `profiles/classic-k1.toml` with the Classic combat mode on. Its dumps show `rtwp.mode = kjk.kotor.classic_rtwp` and the ground movement (`GroundNav`). The other run used the default action combat. The dump fact `combat_fx.flashes_others` counts every muzzle flash the view drew for a shot by a character other than the viewer (`combat_fx.rs` line 1435). The fact `sim.census.live.bolt` counts the bolts in flight.
- In the action combat, the count of other characters' muzzle flashes rose from 1 to 17 over 13.5 seconds. Bolts were in flight in many dumps.
- In the Classic mode, the count stayed at 0 in all 25 dumps, and no bolt was ever in flight. `end_soldier2`, `end_sith2` and `end_sith3` each had a target and a combat timer in the future. They played their firing clips. The script `k_pend_cut1_1` ran.
- In both runs `end_soldier2` died at about 6.2 seconds.
- The duel between `end_darkjedi01` and `end_jedi01` in the same room was the same in both runs. Its blade hits came at 1.7, 2.8, 4.5 and 7.4 seconds, and the Jedi's hit points fell from 8 to 1 in both.

**Is the problem only in the Classic mode, only in scripted attacks, or everywhere?**
- The problem is only in the Classic mode. The default action combat fires the scripted shots.
- It affects only scripted shots in a scene that keeps the world held. Outside a scene, the Classic mode replaces the engine's fire stage, and R20 shows that bolts are drawn in ordinary Classic combat. The Classic mode draws them from its own records of each exchange of blows (`combat_fx.rs` 1021-1132). The owner did not report missing bolts there. The owner reported missing sounds.
- Scripted melee is not affected, because it does not use the ATTACK button.

#### 3. How the original game does it

In the original, the server creates each bolt and sends it to the client. The client draws the bolt and moves it. I am sure of the order of these steps, and each one is cited below.

**How a scripted attack is set up.**
- `CutsceneAttack` adds a cutscene attack action to the attacker's combat round. `CSWSCombatRound::AddCutsceneAttackAction` marks the action as a cutscene's. It stores the script's animation, result and damage (`matching/src/a/sws_combat_round.cpp` 493-505).
- When the attack is resolved, `CSWSCreature::ResolveAttackRoll` receives an override flag and an override result. When the flag is set, the attack takes the script's result and no dice are rolled (the `CSWSCreature::ResolveAttackRoll` source in `matching/src/pilot4/b/`, lines 111-137).

**How one attack becomes several bolts.**
- `CSWSCreature::ResolveRangedAttack` reads the animation's `Shots` count from `weapondischarge.2da` (`src/units/1675/caad44fa58-claude_combat_attack_anim.cpp` 561-649, with the read at line 580).
- It makes one sub-attack for each shot (lines 587-642).
- For each shot, it picks at random whether that shot is one of the round's rolled attacks (lines 593-612). A rolled shot carries the attack's result.
- The function also reads the `Hits` column, but it never uses the value (line 582).
- A shot that hits goes through `ResolveRangedHit`. A shot that misses goes through `ResolveRangedMiss` (lines 623-636).
- Each shot's fire time and firing hand come from the discharge row, through `GetWeaponDischargeTime` and `GetWeaponDischargeHand` (lines 637-639).

**Where a bolt flies, and how fast.**
- `ResolveRangedHit` aims the bolt at the target's position. It sets the flight time to the distance in metres times 23.809524 ms (`matching/src/f/creature_misc.cpp` 228-240). That is a speed of 42 metres per second.
- `ResolveRangedMiss` aims the bolt at a miss point and uses the same speed (`creature_misc.cpp` 242-250).
- `ResolveProjectileMissLocation` finds that miss point (`claude_combat_attack_anim.cpp` 376-378).
  - It first picks a point beside the target. How far beside depends on the target's size.
  - It then extends the line of fire 1000 units through that point.
  - The miss point is where the line meets the first thing in its way.
- `ResolveProjectileMissImpact` plays visual effect 4032 (`VFX_COM_BLASTER_IMPACT_GROUND`) where a missed bolt ends (`src/units/1692/9ea2eb9d7d-claude_w1_chains_damage.cpp` 268-282).

**How the bolt reaches the client.**
- When a sub-attack's time comes, three functions run in turn. They are `SignalDamage`, `SignalRangedDamage` and `ResolveSafeProjectile` (`claude_w1_chains_damage.cpp` 306-333 and 485).
- `ResolveSafeProjectile` sends the bolt to the client (lines 308-325). The message contains the following.
  - The shooter and the target.
  - The shooter's position and the bolt's end point.
  - The flight time and the result.
  - The gun's ammunition type, and a flag for a Power Blast.
- A shot that is not a rolled attack is always sent with result 4, which is a miss (line 315).
- On the client, `HandleServerToPlayerSafeProjectileProjectile` builds the bolt (`src/units/1743/01c9498fc7-claude_s2p_small_proj.cpp` 419-627).
  - The bolt leaves from the shooter's own model when that model has the hand's node, `rbullet` for the right hand or `lbullet` for the left. Otherwise it leaves from the `bullethook` node of the weapon in that hand, slot 0x10 for the right hand and slot 0x20 for the left (lines 442-492). This file is a transcription, so confidence in this point is medium.
  - The bolt's model comes from the `Model0` column of `ammunitiontypes.2da`. A Power Blast uses `Model1` (lines 508-512).
  - A hit flies to the target's `impact` node (lines 542-550).
  - A miss flies to the miss point (lines 599-606).
  - A deflected bolt first flies to the target's `impact_bolt` node (lines 552-559). What happens next depends on the result (lines 560-596). With result 8 the bolt flies on to a deflect point (path mode 14). With result 9 it flies back to the shooter (mode 15). With result 10 it bends around the target's Force shield (mode 16).
  - The muzzle flash is the model in the row's `MuzzleFlash` column (lines 610-618).
- No animation event spawns a bolt in the original. Bolts come only from these sub-attacks.

**How sure I am.** I am sure of the steps, the speed, the nodes and how each result is handled. One point I have not traced is how the original lines up a bolt's fire time with the frames of the `b7a1` clip. The discharge times decide when each sub-attack fires, and the clip starts with the attack. Comparing the two frame by frame in the original would settle whether they match exactly.

#### 4. How kjk should do it

The fix belongs in the engine, in `move_actors` (`crates/sim/src/world/movement.rs` 828-830).

**The design.**
- While a conversation keeps the world held (`held.world`), `move_actors` should leave the ATTACK button alone on any body that no seat plays. Outside a scene nothing changes, because the Classic mode replaces the engine's fire stage there.
- No change in `engine.rs` is needed. `minds` already sets the target and the combat timer of a scene attacker (`minds.rs` 1111-1167).
- A scripted attack with a gun should fire one bolt for each discharge shot of its clip. For `b7a1` that is 3 bolts. The shot that carries the script's result should go where the result says. The other shots should miss.
- A missed bolt should fly to a point beside the target and stop at the first wall, as in the original. kjk now sends it past the shoulder.

**The test.**
- Add an approved test in `crates/approved_tests/tests/` that plays room 3 (entries 1 to 3 of `end_room3`) with the Classic profile and again with no profile. It should check that the troopers fire bolts in both modes. The R12 section adds room 5 to the same test.
- Once a scripted attack fires one bolt for each discharge shot, the test should also check that the number of missiles equals the number of discharge shots of the scripted attacks. Entry 1 of `end_room3` should then fire 9 bolts.
- It should also check that each scripted hit strikes its target and that each scripted miss strikes no one.

**What kjk keeps, and where it differs on purpose.**
- kjk keeps the script's result and damage exactly.
- kjk keeps its own bolt drawing (`blaster_view`), which already uses the original's models.
- kjk may keep its half-round delay before a scripted blow lands (`engine.rs` 3323-3325). The comment there says the executable lands the blow at once, and that this was read in TSL only. This should be checked in K1 before it is changed.

---

### R12. No bolts in the second scripted fight

#### 1. Reported problem

The owner wrote: "no weapons are emitting any blaster bolts here aswell".

The screenshot shows Republic soldiers aiming their blasters at Sith soldiers in a room. No bolt is visible.

The report data says the following.
- The tick is 19912 and the module is end_m01aa.
- The conversation is `end_room5`, at entry 4.
- The camera is at 38.80 81.45 0.23. It looks at yaw -168.5 and pitch -10.8.

Entry 3 of `end_room5.dlg` runs `k_pend_cut2_1`, and entry 4 runs `k_pend_cut2_2`. The fighters are the Sith `end_cut2_sith3` and `end_cut2_sith5` and the Republic soldiers `end_cut2_soldier1` to `end_cut2_soldier4`.

`k_pend_cut2_1` does three things.
- It kills one character with `EffectDeath`.
- It removes another character's protection against dying, with `SetMinOneHP`.
- It makes two `CutsceneAttack` calls with animation 156 (`f3a3`). One is a miss, and one is a hit for 140 damage.

`k_pend_cut2_2` waits 0.4 seconds. It then makes three `CutsceneAttack` calls, 0.1 seconds apart.
- The first is a hit for 40 damage, with animation 239 (`b7a1`).
- The second is a miss, with animation 239.
- The third is a miss, with animation 164 (`g3a2`).



#### 2. What we think the problem is

Room 5 has the same cause as R8. `sanitize_ground_nav_command` clears the shooters' ATTACK button while the Classic ground movement is on (`crates/sim/src/world/movement.rs` 828-830). A run proved this.
- A conversation keeps the world held, so the engine's fire stage runs the shots.
- `minds::scene_attack` presses ATTACK on one step for each discharge shot.
- `move_actors` clears that press before the firing step reads it, as R8 explains.
- The shooters in the screenshot are Republic soldiers. They are not in the party, and no player controls them. So the fix in R8, which applies to bodies that no seat plays, covers them.

**What the runs showed.** The runs repeated the R8 runs and also ran the scripts `k_pend_cut2_1` and `k_pend_cut2_2`.
- In the Classic mode, `end_cut2_soldier1`, `end_cut2_soldier2` and `end_cut2_soldier3` had blasters equipped, had `end_cut2_sith5` as their target and had combat timers in the future. They played their firing clip `b7a1`. The count of other characters' muzzle flashes stayed at 0, and no bolt flew. `end_cut2_sith5` and `end_cut2_soldier4` died anyway.
- In the default action combat, the count of other characters' muzzle flashes rose from 3 to 23, with bolts in flight.

#### 3. How the original game does it

It works the same way as in R8.
- `CutsceneAttack` adds a cutscene attack action with a fixed result (`matching/src/a/sws_combat_round.cpp` 493-505, and the `CSWSCreature::ResolveAttackRoll` source in `matching/src/pilot4/b/`, lines 111-137).
- `ResolveRangedAttack` then makes one bolt for each discharge shot of the animation (`src/units/1675/caad44fa58-claude_combat_attack_anim.cpp` 561-649).

Each animation has its own discharge row.
- Row 239 (`b7a1`) has 3 shots, at 200 ms, 633 ms and 1200 ms.
- The row `3_239` has shots at 200 ms, 467 ms and 733 ms.
- I did not read the discharge rows for 156 (`f3a3`) and 164 (`g3a2`). `kjk show k1 weapondischarge.2da` lists them.

#### 4. How kjk should do it

Room 5 has the same cause as R8, so the fix in R8 Part 4 also restores the bolts in room 5. The approved test for R8 should also play room 5 (entries 3 and 4 of `end_room5`, which run `k_pend_cut2_1` and `k_pend_cut2_2`) in both modes.

---

### R19. The Jedi stunned in the middle of her duel

#### 1. Reported problem

The owner wrote: "i dont think she should be stunned in combat. something is very wrong".

The screenshot shows the cutscene in which a Jedi fights a Dark Jedi. Trask's subtitle reads "It's a dark Jedi! This fight is too much for us - we better stay back. All we'd do is get in the way."
- "She" is the Jedi with the blue lightsaber, on the left. She stands upright and still. Her lightsaber is held low and points sideways. Pale, see-through rings circle her upper body.
- The Dark Jedi, with the red lightsaber, stands in front of her in a fighting stance.
- Trask and the player stand in the next room.

The report data says the following.
- The tick is 30894 and the module is end_m01aa.
- The conversation is `end_cut04`, at entry 0.
- The Classic mode's state says `in_combat` is false for the player. The player plays the clip `pause2`.
- The report's zip file is `kjk-report-20261210-062940.zip`.

**The game's data for this scene.**
- The conversation is started by the trigger script `k_pend_cut04`. It makes a scene object start the conversation with the player after 0.1 seconds.
- Entry 0 of `end_cut04.dlg` is Trask's line (strref 39449). It has no animation list. Its script, `k_pend_cut31`, does nothing to the Jedi. It moves party members to the waypoints `wp_end_room5_1` and `wp_end_room5_2`, then revives and heals them.
- Entry 1 runs `k_pend_cut18`. It waits 2 seconds and sets off two explosions, at `wp_cutblast01` and `wp_cutblast02`. Then the conversation goes on.
- Entry 2 runs `k_pend_cut19`. It waits 3 seconds and calls `SetMinOneHP` on the Dark Jedi.
- Entry 3 runs `k_pend_cut20`. It waits 2 seconds and kills the Jedi with `EffectDeath`. It also sets off an explosion at `wp_cutblast03`.
- Entry 4 is Trask's line "That was one of the Jedi accompanying Bastila." Its script, `k_pend_reinfrc03`, creates the Sith reinforcements `end_reinforce1` and `end_reinforce2`.

No entry and no script of this conversation asks for a stun, a paralysis, a knockdown or any animation on the Jedi.

**The two fighters' templates.**
- The Jedi is `n_sithappren002`. Her tag is `end_jedi01`, her name is "Jedi", her appearance is 30 and her faction is 2.
- The Dark Jedi is `n_sithappren001`. His tag is `end_darkjedi01`, his name is "Sith Apprentice", his appearance is 41 and his faction is 4.
- Both are level 4 Jedi Guardians with 8 hit points and 24 Force points.
- Both are set so that they cannot drop below 1 hit point.
- Both know the same four Force powers. These are Fear (row 16), Shock (row 43), Force Stun (row 46) and Wound (row 50).
- Both use the game's generic AI scripts. Their end-of-round script, `k_def_combend01`, runs `k_ai_master`.

#### 2. What we think the problem is

The Dark Jedi stuns the Jedi with Force Stun. kjk's own power chooser picks that power, not the game's AI script. I am fairly sure of this cause, but I did not watch it happen in a run.

**The evidence.**
- The rings around the Jedi match kjk's stun visual. kjk shows visual effect 2002 (`VFX_DUR_STUN`) for a stun, a mind trick and a droid's scramble (`crates/sim/src/combat/effects.rs` 375-384).
- Row 2002 of `visualeffects.2da` puts the model `v_stun_imp` on the body.
- Of those three states, only a stun can come from the powers the Dark Jedi knows.
- A stun holds its victim still and unable to act (`effects.rs` 362-367). This matches her pose.

**How kjk comes to cast Force Stun here.**
1. A conversation holds the world during `end_cut04`. So kjk runs the duel with the engine's own combat, even though the Classic mode is on (`crates/sim/src/world/modes.rs` 165-184). The comment there names this very duel as the reason.
2. While the world is held, the scripts treat the combat AI as not replaced (`crates/sim/src/world/scripts.rs` 1157).
3. With the combat AI not replaced, kjk ignores the Force powers that the generic AI script queues for a creature outside the party. It lets its own chooser pick a power instead (`crates/sim/src/script/engine.rs` 1939-1972, and `crates/sim/src/world/minds.rs` 1899-1909).
4. kjk's own chooser gives a disabling power aimed at an enemy a fixed score, `disable` (`crates/sim/src/combat/choose.rs` 348-376). So the Dark Jedi casts Force Stun on the Jedi.

Outside a conversation the Classic mode works differently. There the combat AI counts as replaced, and the script's own choice of power is kept (`engine.rs` 1942-1944). So the same duel would follow `k_ai_master` if no conversation held the world.

#### 3. How the original game does it

**What the original shows for a stun is settled.**
- The original's `CSWSEffectListHandler::OnApplySetStateInternal` handles state 4, which is the stun (`matching/src/a/effect_list_handler7.cpp` 730-766).
- It clears the creature's actions and its combat round's actions.
- It applies visual effect 0x7D2, which is 2002 (`VFX_DUR_STUN`).
- It then updates the creature's idle animation.
- So a stunned creature in the original wears the same visual as in kjk.

**Whether the original's Dark Jedi casts Force Stun here is not settled.**
- The original runs the AI script `k_ai_master` from `global.rim`. This is game data, not engine code.
- That script has a routine that returns the first disabling power the creature knows. It checks rows 44, 29 and 46, in that order, and returns -1 if the creature knows none of them. This routine starts at offset 0x119C9 of the script. It checks for Force Stun at offset 0x11A49.
- Another routine, at offset 0xF311, checks whether the creature has Force Stun.
- The routine that picks a disabling power is called from two branches of a larger routine at offset 0xFFFB. The calls are at offsets 0x102DB and 0x10577.
- The larger routine chooses between several power routines by a number stored on the creature. I did not trace which branch a Sith Apprentice takes.

So the original can also stun the Jedi, if its script takes that branch. Either of two checks would settle it.
- Trace the number that the routine at 0xFFFB reads for `n_sithappren001`.
- Run `kjk report original` on `kjk-report-20261210-062940.zip`. This starts the original game at this conversation. Watching the duel a few times shows whether the original's Dark Jedi ever uses Force Stun in it.

#### 4. How kjk should do it

The fix belongs in the engine, where kjk decides whether the script or kjk's own chooser picks a power. It does not belong in the Classic mode's own code.

**The design.**
- In a scene that a conversation holds, the fighters should cast what their own AI script queues. That is what the original does, because it always runs `k_ai_master`.
- The simplest change is in `leaves_talent_to_chooser` (`engine.rs` 1939-1972). While a conversation holds the world, it should not hand the script's power over to kjk's chooser. At the very least, it should not do so when a mode replaces the combat AI. Outside the scene, such a mode already keeps the script's choice.
- This change applies in both combat modes. In the action combat kjk's chooser picks the powers of every creature outside the party today, in a scene too, so the change also alters the action combat's scenes. That is intended, because the original runs `k_ai_master` in every scene.
- If the trace or the run of the original shows that she is never stunned there, nothing more is needed.
- If it shows that the original sometimes stuns her, a stun in kjk is correct too, as long as the script is the one that picks it.

**The test.**
- Add an approved test that plays `end_cut04` from entry 0 to entry 4. Run it with the Classic profile and again with no profile.
- The test should check that every Force power the two fighters use was queued by their script. kjk's choice log already records whether a power was queued by the script or left to the chooser (`engine.rs` 1974-1980).
- It should also check that the conversation reaches entry 4, and that the Jedi dies from the `EffectDeath` in `k_pend_cut20`.

**What kjk keeps.** kjk keeps the stun's visual (row 2002) and the way a stun holds the body still. Both match the original.

---

### R20. No blaster sounds

#### 1. Reported problem

The owner wrote: "there is no blaster sound effects it seems?"

The screenshot shows the player crouched to fight with a short sword, just after a fight. The game is paused. A dead Sith soldier lies on the floor, with the floating text "XP 75" above him. Yellow sparks fly around the player. Trask stands in the room behind.

The report data says the following.
- The tick is 34539 and the module is end_m01aa. No conversation is running.
- The Classic mode's state says the game is paused. The player has 8 hit points and plays the clip `c2a2` of exchange 6.
- The settings set the sound effects volume to 0.33. Music and voices play in the same session, so sound in general works.

The log shows who shot.
- At 06:30:11 the game made `end_reinforce2` and `end_reinforce1`, at tick 32814. These two Sith soldiers are created by `k_pend_reinfrc03`, the script of entry 4 of `end_cut04`.
- Both carry `end_1damblast`, a blaster named "One Damage Blaster". Its base item is 77.
- Row 77 of `baseitems.2da` has ammunition type 1.
- Row 1 of `ammunitiontypes.2da` is "Blaster". Its shot sound is `cb_sh_blast1`, its impact sound is `cb_ht_blastleth1`, and its bolt model is `w_laserfire_r`. Both sound files exist in `global.rim`.

The log has no "not played" warning for any `cb_` sound. The log writes that warning when a sound that was asked for cannot be found. So either no blaster sound was asked for, or every one that was asked for played. Given the owner's report, the first is far more likely.

So this was an ordinary fight in the Classic mode, not a scripted scene.

#### 2. What we think the problem is

In the Classic mode, a blaster shot is drawn from the Classic mode's record of the exchange of blows, and that code never asks for the shot sound. I am sure of this, because the code shows it plainly.

**How kjk plays blaster sounds.**
- The shot sound is asked for in one place only, the function `flash` (`crates/game_effects/src/combat_fx.rs` 1409-1436).
  - It plays the weapon's `shotsound0` on the weapon sound channel. A Power Blast uses `shotsound1`.
  - It also queues the muzzle flash.
- `flash` is called in two places.
  - It is called for the player's own shots (line 787).
  - It is called for shots that `shots::shots` finds in the snapshots (lines 811-812). `shots::shots` finds a shot when a creature's shot counter changes, or when its upper body starts an attack animation (`crates/game/src/shots.rs` 67-140). That only happens when the engine's firing step fires.
- In the Classic mode outside a scene, the engine's firing step does not run (`crates/sim/src/world/modes.rs` 153-157 and 220-229).
  - Instead, the Classic mode works out the whole round itself and sends one exchange command for the round (`mods/kotor-classic-rtwp/wasm/src/rounds.rs` 997-1004).
  - kjk records it as a `BlasterFire` or `BlasterDeflect` exchange (`crates/sim/src/world/sim_v7.rs` 1733-1772, and `crates/sim/src/world/ground_nav.rs` 394-411).
- The view draws these exchanges in `combat_fx.rs` 1021-1132.
  - When the shot's time comes, it adds the shot straight to the list of muzzle flashes (lines 1072-1093). It does not call `flash`.
  - So the muzzle flash shows, but the shot sound is never asked for.

**The impact sound takes a separate path.**
- A bolt's impact sound plays in `bolt_hit` (`combat_fx.rs` 1612-1624). It plays when a hit with a blaster arrives in the snapshot's list of hits (lines 1677-1713).
- So a hit in the Classic mode can still make an impact sound, if the Classic mode's blow reaches the engine as such a hit. I did not confirm that it does.
- A miss makes no sound in kjk. `crates/game/src/weapon_sounds.rs` 24-31 says that KOTOR's misses meet nothing. Section 3 shows that the original does play a sound for a miss.
- A deflected bolt plays `cb_pa_blast1` (`weapon_sounds.rs` 30-31, and `combat_fx.rs` 1780-1798).

So in a Classic fight with blasters, no shot makes a sound. Misses make no sound either. At most, hits make their impact sound.

Scripted scenes in the Classic mode lose their shot sounds too, for the reason given in R8. The Classic ground movement clears the scene attackers' ATTACK button, so no missile is fired. Then `shots::shots` finds no shot, and no shot sound plays.

#### 3. How the original game does it

The original takes all of a bolt's sounds from the gun's row in `ammunitiontypes.2da`. The base item's `ammunitiontype` column picks that row. I am sure of the following points.

- **The shot sound** is in the row's `ShotSound0` column, or `ShotSound1` for a Power Blast.
  - It plays once, as a 3D sound at the bolt's starting point, when the client builds the bolt (`src/units/1743/01c9498fc7-claude_s2p_small_proj.cpp` 619-624, in `HandleServerToPlayerSafeProjectileProjectile`).
  - The client builds the bolt at the sub-attack's discharge time, so each discharge shot plays its own shot sound.
- **The impact sound** is in the row's `ImpactSound0` column, or `ImpactSound1` for a Power Blast.
  - The client stores it on the bolt when it builds the bolt (`claude_s2p_small_proj.cpp` 533-539).
  - This happens before the code splits into hits, misses and deflections, so every bolt gets an impact sound.
- **The bolt plays its impact sound** as a 3D sound where it is when its flight time runs out (`src/units/1526/a5013b9472-object_projectile_ai.cpp` 267-289, in `CSWCProjectile::AIUpdate`).
  - This happens for every bolt.
  - A hit plays the sound at the body. A miss plays it where the bolt stops at the miss point.
- **The Power Blast flag**, which picks the second sound column, is set for attack kinds 0x12, 0x1D and 0x52 (`src/units/1692/9ea2eb9d7d-claude_w1_chains_damage.cpp` 319-321).
- **`weaponsounds.2da` plays no part** in a bolt's sounds. It holds the melee sounds, such as swings, parries and the sound of a blade striking armour.

**A flight sound is not settled.**
- A bolt can also play a looping 3D sound that follows it in flight (`object_projectile_ai.cpp` 222-243).
- The bolt's field at offset 0x130 names this sound. The decompilation's header calls that field the bolt's model (`matching/include/l/sw_c_projectile.h` 403).
- If the header is right, the loop needs a sound file named like the model. K1 has no `w_laserfire_r.wav`, so the loop would be silent for blaster bolts.
- Reading where the client writes offset 0x130 would settle this.

**Deflections.** In the original, a deflected bolt also makes the target play a deflect animation. It picks 10300 or 10301 at random, once 110 ms or less of the bolt's flight are left (`object_projectile_ai.cpp` 245-262). The parry sound at that moment comes from the animation's own sound events. I did not trace those.

#### 4. How kjk should do it

The fix belongs in the engine's view, in `combat_fx`, because that is where the Classic mode's exchanges are drawn.

**The design.**
- In the exchange path (`combat_fx.rs` 1072-1093), call `flash` instead of adding the shot straight to the list of muzzle flashes. `flash` already asks for the right shot sound and queues the same muzzle flash. This one change brings the shot sound back in the Classic mode.
- Play the bolt's impact sound when its flight ends, at the point where it stops. Do this for misses as well as hits. Update the note at `weapon_sounds.rs` 27-28 to match.
- Give each discharge shot of a round its own bolt, muzzle flash and shot sound, at the times in the discharge row.
  - The Classic mode now sends one exchange for a whole round. So one round of `b7a1` shows one bolt and would play one shot sound, where the original plays three.
  - For this, the exchange needs to carry the round's shot times, or the view needs to read them from the attacker's animation.

**The test.**
- Add a probe to `combat_fx` behind the `probes` feature, in the same way as `floaty_view::damage_probes`. Call it from an approved test in `crates/approved_tests/tests/`. The probe passes the view a `BlasterFire` exchange fired by another character. The test checks that `cb_sh_blast1` is asked for on the weapon sound channel at the exchange's fire time.
- Add a check to the Classic test of a sample fight (`crates/approved_tests/tests/suite/phase5_5_classic_rtwp_slice.rs`). A round of ranged attacks should ask for as many shot sounds as the attacker's discharge row has shots.

**What kjk keeps, and where it differs on purpose.**
- kjk keeps the small random changes it makes to the pitch and loudness of each shot (`FIRE_RATE`, `FIRE_GAIN`, `FIRE_SHARE`).
- kjk keeps its impact sounds that depend on the surface a bolt hits, such as metal, wood or stone (`weapon_sounds.rs` 27-30). This is a deliberate addition. The original plays the plain impact sound everywhere.

---

### Other differences I noticed

None of these were reported.

- **One bolt per round in the Classic mode (not reported).** The Classic mode draws one bolt for each round of shooting (`combat_fx.rs` 1030-1110). The original fires one bolt for each discharge shot of the attack animation, which is 3 bolts for `b7a1` (`claude_combat_attack_anim.cpp` 580-642).
- **Bolt speed in the Classic mode (not reported).** The Classic mode's bolts fly at 36 metres per second, and their flight is kept between 60 ms and 450 ms (`combat_fx.rs` 1054-1059). The original's bolts fly at 42 metres per second, with no such limits (`creature_misc.cpp` 239 and 249).
- **Bolt aim in the Classic mode (not reported).** The Classic mode aims a bolt at a point 42 units above the defender's feet (`combat_fx.rs` 1048). The original aims a hit at the target's `impact` node (`claude_s2p_small_proj.cpp` 542-550).
- **Deflected bolts (not reported).** The Classic mode always sends a deflected bolt straight back to the shooter (`combat_fx.rs` 1111-1131). In the original only result 9 does that (`claude_s2p_small_proj.cpp` 552-596). With result 8 the bolt flies away to a deflect point. With result 10 it bends around a Force shield.
- **No impact for a miss (not reported).** Where a missed bolt ends, the original shows visual effect 4032 (`VFX_COM_BLASTER_IMPACT_GROUND`) and plays the impact sound (`claude_w1_chains_damage.cpp` 268-282). kjk does neither for a miss.
- **Scripted misses (not reported).** kjk sends a scripted miss past the target's shoulder (`minds.rs` 3170-3191). The original sends it to a point beside the target, extended to the first wall (`claude_combat_attack_anim.cpp` 376-378).
- **The Hits column (not reported).** The original reads the `Hits` column of `weapondischarge.2da` and then never uses the value (`claude_combat_attack_anim.cpp` 582). It picks at random which shots carry a rolled attack instead (lines 593-612).
- **When a scripted blow lands (not reported, needs checking).** kjk lands a `CutsceneAttack` blow half a round after the script's call (`engine.rs` 3323-3325 and 3374). The comment there says the executable lands it at once, and that this was read in TSL only. The K1 decompilation would settle it.

## Animation, movement and cutscenes (R4, R9, R11, R14, R17)

This section covers five reports from the owner. They are R9, R11, R4, R14 and R17. Each section has four parts.

### R9. The player slides in a frozen pose while running to attack

Report kjk-report-20261210-061024.

#### 1. Reported problem

The owner wrote: "when i run to attack a sith trooper by character just sliders over there looking completely frozen".

The game was paused when the report was made, at tick 12948. The player was 5.09 m from a Sith Soldier with the tag end_sith3. The action queue had one attack in it. The player had a short sword (w_shortswrd_001) drawn and 12 hit points. The player's own clip was g2d1, which is not a looping clip. It came from combat exchange 3, which started at 102552 ms of game time. The Sith's clip in the same exchange was b7a2, a blaster attack. The screenshot shows the player standing stiffly with the sword up while Trask runs beside him.

#### 2. What we think the problem is

We think a Sith shot at the player while the player was running, and kjk then drew the player's hit reaction over the run at full strength. The body kept moving across the ground in that still pose.

- In K1's animations.2da, g2d1 is row 124. It is the damage clip (the hit reaction) for a character with one melee weapon. Its columns mark it as stationary, fire-and-forget and not looping.
- The Classic mod sends a combat exchange on every attack round (`mods/kotor-classic-rtwp/wasm/src/rounds.rs` lines 966 to 1004). Each exchange lasts 1500 ms (`mods/kotor-classic-rtwp/wasm/src/cmd.rs` lines 77 to 97). When a Sith shoots the player, the player is the defender.
- For a blaster attack, the OdysseyNative driver picks the defender clip g{stance}d1 (here g2d1), then cdamages, pauseinj or pause1. If the defender parries, it picks g{stance}g1 instead (`crates/session/src/odyssey_anim.rs` lines 1101 to 1127). Nothing in that choice checks whether the defender is moving.
- The driver puts the exchange first, before the base clip (`resolve_actor_clip`, `odyssey_anim.rs` lines 1694 to 1732). So while the exchange lasts, the player's chosen clip is g2d1, not run.
- `paired_clip` returns the exchange clip (`crates/game/src/cast.rs` lines 5040 to 5052). `place` then lays it over the gait at full strength, with no fade in and no fade out (`cast.rs` lines 6418 to 6426). The run clip underneath is covered completely.
- If g2d1 is shorter than the 1.5 s exchange, it stops on its last frame until the exchange ends, because clip sampling clamps to the last key (`crates/asset_odyssey/src/anim.rs` lines 280 to 302).
- Meanwhile GroundNav keeps moving the body at run speed (`crates/sim/src/world/ground_nav.rs` lines 1141 to 1267). The result is a still pose that slides across the floor.
- The sim also sets the defender's acting clip to GUARD or HURT for the length of the exchange (`crates/sim/src/world/sim_v7.rs` lines 1649 to 1773, in `exec_play_combat_exchange`). A walk does not clear it, because the walk keeps the clips of blows (`crates/sim/src/world/movement.rs` lines 1636 to 1651).

R14 shows the same pose (g2d1 during a run toward a Sith), so the same fault appears there.

#### 3. How the original game does it

These findings come from a helper agent that read the client animation code. I checked the central functions myself (`AddFireForgetAnimation` lines 664 to 723, `AnimationUpdate`, and the animations.2da rows).

- The server picks the defender's reaction in `ResolveMeleeAnimations` and `ResolveRangedAnimations` (`matching/src/f/creature_misc.cpp` lines 192 to 224 and 255 to 284). The reaction is a hit, a parry or a dodge. These functions do not check whether the defender is moving either.
- The client plays the attack in `CSWCCreature::AddFireForgetAnimation` (`src/units/1473/24af6f5b4e-m15e_anim.cpp` lines 644 to 761, reconstructed). For an ordinary attack, it queues the defender's reaction only if the defender's current clip is a looping clip (lines 702 to 717). For one special attack id, 10109, the game checks a field of the attack data at offset 0x20. When that field is zero, it clears the defender's one-shot clip and plays the reaction whatever the defender is doing (lines 693 to 700). When the field is set, it makes the same looping-clip test as for an ordinary attack (lines 686 to 692). The field is unnamed in the decompilation. The server uses id 10109 when the combat round marks the target as choreographed (`src/units/1669/bb1644ce9e-claude_combat_attack.cpp` lines 457 and 458, reconstructed). The name "choreographed" is the reconstruction's own and is not byte-verified.
- In K1's animations.2da, walk (row 0), run (row 2), walkinj (row 1), runinj (row 4) and the weapon walks and runs (rows 3, 338 to 343 and 345) all have 0 in the looping column. The stand clips pause1 (row 6) and pauseinj (row 8) and the ready stance g2r1 (row 133) have 1.
- So a creature that is walking or running when it is shot does not get a hit, parry or dodge reaction. It keeps its walk or run clip. Only a creature that is standing reacts.
- `CSWCCreature::AnimationUpdate` moves the creature and sets its looping walk or run clip again on every tick while the creature moves (`matching/src/c/sw_c_creature_s7.cpp` lines 578 to 620, matched).
- If a reaction is queued and the creature then starts to move, `CSWCObject::SetAnimation` clears the queue of one-shot clips, so the reaction is dropped (`src/units/1473/24af6f5b4e-m15e_anim.cpp` lines 830 to 1093).
- When a reaction does play, it fades in over the clip's transition time from the model file, and it fades out over half that time (`src/units/0677/f91ea45a7d-anim_hierarchy.cpp` lines 396 to 680, in `Gob::Animate`).

We are sure that the original checks for a looping clip before it queues a reaction, and that walk and run are not looping clips in the 2DA. We are fairly sure of the end result on screen, because two details were not traced. One is the exact column that `AnimationLooping` reads. The other is a server field at offset 0xA8C that changes the update path for NPCs. A breakpoint in the original game's code that queues the hit reaction while a Sith shoots a running player would settle both.

#### 4. How kjk should do it

The fix belongs in the engine, in the OdysseyNative driver and in the sim. The Classic mod can go on sending the exchange as it does now.

1. In `select_paired_exchange_clips` (`crates/session/src/odyssey_anim.rs` lines 1101 to 1127), return no defender clip when the defender is moving. The driver already knows the defender's speed (`from_snapshot_entity`, lines 429 to 476). The rule should match the original. A defender reacts only if its current base clip is a looping clip in animations.2da, which means a stand or ready stance. The attacker's clip still plays.
2. In `exec_play_combat_exchange` (`crates/sim/src/world/sim_v7.rs` lines 1693 to 1712), do not set the GUARD or HURT acting clip on a defender that is moving. The damage and the combat log stay as they are.
3. Fade every exchange clip in over its transition time and out over half that time, as the original does. kjk already reads each clip's transition time (`Animator::transition`, `crates/game/src/scene.rs` lines 4931 to 4937) and uses it for scripted clips (`crates/game/src/acting.rs`, for example line 336). The R11 section describes the same change for base clips.
4. Add an approved test in `crates/approved_tests/tests/`. It builds an exchange in which the defender runs at 4 m/s and checks that the defender's chosen clip is run, not g2d1. A second case with the defender standing still checks that g2d1 is chosen.
5. Add an approved test in `crates/approved_tests/tests/` for `paired_clip`, through a probe function in `crates/game` behind the `probes` feature if `paired_clip` is not public. It checks that a running defender has no paired clip during an exchange, so the gait's run clip is drawn.

### R11. No blend from the ready stance into a run

Report kjk-report-20261210-061341.

#### 1. Reported problem

The owner wrote: "when i have my weapon out and stand still and then start running, there is no blend of animations and my char just snaps into some walking animation it looks bad".

The report was made at tick 16001, with the game running. The player was running toward the door end_door05 with a weapon drawn. The player's own clip was "run", a looping clip. The rig was not in a cross-fade (the `fading` field was false).

#### 2. What we think the problem is

We think the ready stance is drawn by one path and the run by another, and kjk switches from the first to the second in one frame.

- When the player stands still with a weapon drawn, `select_base_clip` picks the ready stance for the weapon, for example g2r1 for one melee weapon (`crates/session/src/odyssey_anim.rs` lines 654 to 673 and 877 to 888).
- `paired_clip` returns g2r1 as a paired clip, because it is not on its list of movement clips (`crates/game/src/cast.rs` lines 5053 to 5074). `place` lays a paired clip over the gait at full strength (`cast.rs` lines 6418 to 6426). The gait's own pause1 is still underneath, but it cannot be seen.
- When the player starts running, `select_base_clip` picks "run" (`odyssey_anim.rs` lines 827 to 838). "run" is on the list of movement clips, so `paired_clip` now returns nothing (`cast.rs` lines 5057 to 5064). The g2r1 pose disappears on that frame, with no fade out.
- The gait eases between its three clips, pause1, walk and run, over 0.25 s (`crates/game/src/gait.rs` lines 39, 47 and 206 to 209). So the owner sees the stance snap to pause1 at once, and then pause1 blend into walk and run. That matches "snaps into some walking animation".
- GroundNav has no acceleration. The body goes from standing to the run speed of 4.0 m/s in one step (`crates/sim/src/world/ground_nav.rs` lines 29 to 35 and 1141 to 1267). The gait therefore passes through walk on its way to run.
- The only cross-fade in the OdysseyNative path runs when the rig mode changes (`odyssey_anim.rs` line 35, `CROSS_FADE_DURATION_S` = 0.15 s, used in `cast.rs` lines 4416 to 4443). A change of clip inside the OdysseyNative mode has no fade.
- kjk already knows each clip's own transition time from the model (`Animator::transition`, `crates/game/src/scene.rs` lines 4931 to 4937, 0.25 s when the model has none). Scripted clips fade with it (`crates/game/src/acting.rs` line 336). The OdysseyNative base clips do not.
- With a melee weapon drawn, kjk runs with the plain run clip. It has no choice for a sword-specific run (`odyssey_anim.rs` lines 827 to 838). Only rifles get runrf and walkrf.

#### 3. How the original game does it

These findings come from a helper agent. I checked the blend code (`matching/src/e/anim.cpp` lines 336 to 353) and the clip table (`matching/src/k/sw_c_anim_base_anim_map.cpp` lines 15 to 81 and 186 to 191) myself.

- Every clip change of a creature goes through `CSWCObject::SetAnimation` (`src/units/1473/24af6f5b4e-m15e_anim.cpp` lines 830 to 1093, reconstructed). It starts the new clip at the same point of its cycle as the old one. The start time is the old clip's time divided by the old clip's length, times the new clip's length.
- `Gob::PlayAnimation` starts a new clip at strength 0. It then blends the clip in over the clip's own transition time, which is read from the model file (`matching/src/e/anim.cpp` lines 343 to 348). This function does not match the original byte for byte. It differs by 107 instructions, and the file does not say why. The two lines that set the strength and the transition time are simple, and the reconstructed `Gob::Animate` agrees with them, so we are fairly sure of the rule. Only clips marked "play out of place" skip the blend.
- The transition time is 0.25 s unless the model sets another value (`matching/src/e/animation.cpp` lines 87 to 96, in the `Animation` constructor). The `Animation` constructor does not match byte for byte either. It differs by 14 instructions. Text models call this field "transtime" (the model text parser, `matching/src/h/modelparse.cpp` line 233).
- `Gob::Animate` raises the new clip's strength by the frame time divided by the transition time on each frame (`src/units/0677/f91ea45a7d-anim_hierarchy.cpp` lines 396 to 680, reconstructed).
- A creature in combat state stands in the ready stance, id 10001 (`CSWCCreature::GetBlockedAnimation`, `matching/src/c/sw_c_creature_r6.cpp` lines 1204 to 1218, and `CSWCCreature::AnimationUpdate`, `matching/src/c/sw_c_creature_s7.cpp` lines 600 to 607). When it starts to run, the run clip blends in over its transition time, and the ready stance fades out in the same time.
- The original picks a run and a walk for each weapon stance (`CSWCAnimBase::MapAnimation`, `matching/src/k/sw_c_anim_base_anim_map.cpp` lines 15 to 81, matched). The weapon must be powered, which happens when the creature enters combat state (`CSWCCreature::SetCombatState`, `matching/src/c/sw_c_creature_combat_state_s11.cpp` lines 67 to 100).
  - One melee weapon (stance 2) walks with walkSS (row 338) and runs with runSS (row 345).
  - A character with a one-handed melee weapon in the off hand (weapon class 4) walks with walkDS (row 339) and runs with runds (row 3). In practice this is a character with two melee weapons.
  - A character with a pistol in the off hand (weapon class 6), such as one with two blaster pistols, uses walk (row 0) and run (row 2). `MapAnimation` has no case for class 6.
  - A two-handed melee weapon (stance 3) walks with walkST (row 341) and runs with runST (row 343).
  - A rifle or heavy weapon (stance 7 or 9) walks with walkRF (row 340) and runs with runRF (row 342), powered or not.
  - Everything else, including pistols, uses walk (row 0) and run (row 2).
- The weapon stance comes from the right-hand weapon's wield type in baseitems.2da (`UpdateWeaponClass`, `src/derived/0816-m15a-creature/6362de96f81ad935_m15a_creature.cpp` lines 648 to 692). A short sword has wield type 2, so it uses stance 2. When the character has an item in each hand, the function looks at the left-hand item (lines 676 to 685). If that item has wield type 2, the weapon class is 4. If it has wield type 4 (a pistol), the weapon class is 6. Otherwise the class stays 0.
- The player who moves with the keyboard runs when the forward speed is above 0.6 times the run rate of the creature's appearance, and walks otherwise. The clip's playback speed is matched to the ground speed (`CSWCCreature::DriveAnimationUpdate`, `src/units/1476/56e80822a0-creature_anim.cpp` lines 434 to 526).

We are sure that the original blends every change between stand, walk and run clips over the model's transition time. We are sure of the clip rows. The exact transition time of each clip is in the binary model files, which the decompilation does not include. Reading the animation headers of the player models would settle it.

#### 4. How kjk should do it

The fix belongs in the engine, in the OdysseyNative drawing path in `crates/game`. The Classic mod does not need to change.

1. Draw every looping base clip that `select_base_clip` picks through one blended path. Today the gait draws pause1, walk and run, and everything else is a paired clip at full strength. A simpler design is to let the gait draw whichever stand, walk and run clips the driver picks. In combat with a short sword these would be g2r1, walkSS and runSS. When the character is injured they would be pauseinj, walkinj and runinj (see R17). The gait loads only `gait::NAMES` today (`crates/game/src/play.rs` line 1507 and `cast.rs` line 3694), so it would need to load these clips on demand.
2. When the chosen clip changes, fade the old clip out and the new clip in over the new clip's transition time from `Animator::transition`. Start the new clip at the same point of its cycle, as the original does.
3. Keep paired clips for one-shot clips only (attacks, reactions, Force powers, knockdowns). Fade them in over their transition time and out over half of it, as the original does.
4. Add the weapon walk and run rows to `select_base_clip` in `odyssey_anim.rs` lines 827 to 847. They are walkSS and runSS for one melee weapon, walkDS and runds for a one-handed melee weapon in the off hand (weapon class 4), and walkST and runST for a two-handed weapon. A character with a pistol in the off hand (weapon class 6), such as one with two blaster pistols, keeps walk and run. The weapon rows should apply when the weapon is drawn, and fall back to walk and run when the model has no such clip.
5. kjk's gait mixes walk and run by the body's speed, while the original switches between them. This is a kjk improvement that does not change gameplay, and kjk should keep it.
6. Add an approved test in `crates/approved_tests/tests/` for the gait, through a probe function in `crates/game` behind the `probes` feature. A character with a drawn sword stands still, then starts to run at 4 m/s. One frame (16 ms) later the ready stance must still be drawn at more than 90% strength. After 0.25 s the run clip must be at full strength.
7. Add an approved test in `crates/approved_tests/tests/`. A running character in combat with a drawn short sword must get runSS when the catalog has it, and run when it does not.

### R4. Carth frozen on a black background before the security camera shot

Report kjk-report-20261210-060708.

#### 1. Reported problem

The owner wrote: "carth was bugged for a second in a black background and frozen before cutting to the hologram scene".

The report comes from the opening of K1, on the Endar Spire (module end_m01aa). Its breadcrumbs name the conversation end_trask01, node 32, at tick 7161. The camera stood at (34.91, 160.15, 1.10). The screenshot shows Carth with a blue security-camera tint and the subtitle "This is Carth Onasi…".

#### 2. What we think the problem is

We think one frame was drawn with the camera already on the bridge but with the rooms of the previous camera position. The game then stopped for about 2 s. At the end of the stop, two pipelines that the warm-up had not compiled were logged as compiled.

The dialogue data says what should happen at this line.

- Entry 32 of end_trask01 is Carth's line. It uses CameraAngle 6, which is a placed camera, with CameraID 1. It has CamVidEffect 0 and FadeType 0.
- Placed camera 1 in m01aa.git stands at (34.91, 160.15), 1.1 m up, with a pitch of 106.2 and a field of view of 55. Carth stands at (35.16, 161.43), on the bridge. The bridge room M01aa_07a is at (34.13, 146.73) in m01aa.lyt. The player stood near (25.19, 20.46), about 140 m away.
- Row 0 of videoeffects.2da is the security camera effect. It sets the saturation to 0.15, the colour modulation to 1, 1.4 and 2, and turns on scan noise. This blue picture is the "hologram scene" the owner saw. `docs/DIALOGUE.md` lines 421 to 433 already describe this rule for entries 32 and 33.

The log and the performance record show what happened at the cut.

- At 06:06:37.447 the log shows the room set for the old camera position ("room m01aa_01a: 5 of 15 rooms visible", `kjk.log` line 177).
- At 06:06:39.533 the log shows the room set for the bridge ("room m01aa_07a: 12 of 15 rooms visible", `kjk.log` line 180). That is the camera cut to Carth. Lining the log up with the run transcript puts the cut at the start of Carth's line, at 53.42 s of game time.
- At 06:06:41.606, 2.07 s after the cut, two pipelines finished compiling after the warm-up (`kjk.log` lines 181 and 182). One is "video_effect", the pass that draws the security camera effect. The other is "shadow_tiles" with the DANGLY variant, which draws shadows for meshes that sway, such as hair and cloth.
- `performance.txt` says that the slowest frame in the last 5.8 s took 2073.62 ms. That matches the 2.07 s between the cut and the end of the two compiles.

The kjk code explains why both things happened at once.

- `cull_rooms` picks the visible rooms in the Update schedule, from the camera's transform (`crates/game/src/scene.rs` lines 452, 4243 and 4267 to 4273). The dialogue camera is moved later, in PostUpdate, by `place_camera` (`crates/game/src/play_view.rs` lines 663 to 729 and 4677 to 4741). So on the frame of a cut, the rooms are still the ones for the previous frame's camera. The bridge room is hidden on that frame, and Carth, who is not culled by rooms, is drawn against black.
- A placed camera line cuts to its camera at once (`play_view.rs` lines 3405 to 3442 and 4659 to 4671). The video effect turns on with the line (`crates/game/src/video_effect.rs` lines 112 to 161). So the first frame of the cut is also the first frame that needs the video effect pipeline.
- Carth is now the character nearest the camera, so his dangly mesh enters the shadow tiles (`crates/game_render/src/shadow_tiles.rs` lines 1 to 40 and line 1640). That needs the DANGLY pipeline.
- On macOS, Bevy compiles a missing pipeline on the render thread, and the picture stops while it does (`crates/game_render/src/warmup.rs` lines 1 to 7). The warm-up did not include these two pipelines, so the log names them with the `LATE_PIPELINE` message (`warmup.rs` line 111 and lines 991 to 1060).
- The next frame drew the bridge with the right rooms and the effect.

Two other causes are ruled out. The room occlusion queries already reset on a camera cut (`crates/game/src/room_queries.rs` lines 1 to 37 and 75 to 80). Before the cut, Carth was about 141 m from the camera. That is inside the 150 m range in which kjk poses characters (`crates/game/src/cast.rs` lines 106 to 133), so his pose is updated.

We are sure of the timing from the log and the performance record. We cannot prove which of the two compiles took most of the 2 s, or which exact frame was on screen during the stop. A frame capture at this cut, or a trace that times each pipeline compile, would settle both.

The performance record does not show where the 2 s were spent. The slowest frame took 2073.62 ms. The main thread's slowest time was 37.26 ms, and the render thread's slowest time was 54.49 ms. kjk times the render thread over the whole render schedule, from the ExtractCommands set to the PostCleanup set (`crates/console/src/lib.rs` lines 257 and 270, `crates/console/src/vitals.rs` lines 112 to 121 and 215 to 231). On macOS Bevy compiles a pipeline inside that schedule (`third_party/bevy_render/src/lib.rs` line 469, and `third_party/bevy_render/src/render_resource/pipeline_cache.rs` lines 1211 to 1224). A 2-second compile on the render thread should therefore have shown as a render-thread time of about 2 s. The late compiles are still the most likely cause, because both warnings are stamped at the end of the gap. A trace with `KJK_PERF=1` at this cut would show where the time went.

#### 3. How the original game does it

These findings come from a helper agent that read the dialogue and camera code. I checked the frame order myself (`src/units/1398/e07c5d8b45-frame_mainloop_ingame.cpp` lines 136 to 202). Most of these files are reconstructed.

- **Fade.** The line is a direct cut with no fade, no black screen and no wait. `CGuiInGame::HandleDialogEntry` skips the letterbox fade when FadeType is 0 (`src/units/1684/048dcdee20-claude_dialogue_client.cpp` lines 832 to 915, the fade at lines 890 to 895). The loader `CSWSDialog::LoadDialogBase` already sets the fade delay, length and colour to zero for FadeType 0 (`matching/src/f/dialog_server.cpp` lines 928 to 935).
- **Camera.** For CameraAngle 6, `CGuiInGame::UpdateShotCamera` looks up the placed camera by CameraID. It sets the position (with the camera height added to z), the turn and the field of view at once (`src/units/1681/f71c703125-claude_dialogue_camera2.cpp` lines 216 to 254). The camera object moves on the next frame, before that frame is drawn. That move is done by `CSWBehaviorCameraDialog::Control` (same file lines 260 to 304), which `Gob::Animate` runs (`src/units/0677/f91ea45a7d-anim_hierarchy.cpp` lines 447 to 451).
- **Video effect.** `UpdateShotCamera` calls `EnableVideoEffect` right after it sets the shot (`claude_dialogue_camera2.cpp` lines 246 and 252 to 253). `EnableVideoEffect` reads the row of videoeffects.2da and turns the scan noise and saturation on (`matching/src/c/client_exo_app_internal_s1.cpp` lines 591 to 620). The effect has no ramp. It is on from the first frame of the shot.
- **Rooms.** The original also picks the rooms one frame late. In the world tick of `CClientExoAppInternal::MainLoop`, the client draws the frame first, inside `UpdateState` (`frame_mainloop_ingame.cpp` line 177). It then finds the room under the camera (lines 186 to 201). During a conversation the camera position comes from `GetDialogCameraPosition` (`src/units/1396/8363b98bab-dialog_camera.cpp` lines 13 to 51). So the first frame after a cut uses the new view with the old room list, and the next frame uses the bridge's room list. The list of active rooms is built by `CollectActiveRooms` (`matching/src/h/scenebsp.cpp` lines 500 to 515) and used by `ManageSceneBSP` (`src/units/0692/193c114106-bsp_scene.cpp` lines 693 to 860). Whether that first frame shows a gap depends on the room visibility data of end_m01aa, which the agent did not read. At 30 to 60 frames a second, that frame is on screen for 17 to 33 ms.
- **Far characters.** A creature that is out of view does not animate at all (`Gob::Animate`, `anim_hierarchy.cpp` lines 498 to 507). `CGuiInGame::SetDialogAnimations` marks the speaker as being in a cutscene and starts his talk animation (id 10038, or the injured talk 10154) when the line starts (`claude_dialogue_client.cpp` lines 709 to 830). So Carth starts talking on the frame of the cut.
- **Loading.** Nothing is loaded for the speaker when the line starts. In `SendDialogEntryNode`, the models must already exist, or the line waits and is sent again (`src/units/1685/51247f29ff-claude_dialogue_server.cpp` lines 1140 to 1152). The voice starts after the text. `CSWCCreature::LipSync` reads the lip file when the voice starts playing (`matching/src/c/sw_c_creature_s7.cpp` lines 1010 to 1044).

We are sure that the line is a direct cut and that the effect starts with the shot. We are fairly sure that the original's room list is one frame late. The decompilation does not say how long the original's renderer took for its first frame with the effect. It has no shader compile step that we know of.

#### 4. How kjk should do it

The fix belongs in the engine, in `crates/game`. The Classic mod does not need to change.

1. Compile the video effect pipeline and the DANGLY shadow tile pipeline during the warm-up. The warm-up already compiles scene pipelines such as `shadow_tiles` (`warmup.rs` lines 833 and 935). It should also compile the DANGLY variant when any creature in the area has a dangly mesh. It should compile the video effect pass always, because it is a single full-screen pass, or at least when a conversation of the module uses a video effect. The warm-up's store of learned pipelines (`learn` and `prewarm`) should record both.
2. Pick the rooms for the camera's new position on the frame of a cut. One way is to run `cull_rooms` after `place_camera` in PostUpdate. Another is to let `place_camera` recompute the rooms when it moves the camera more than 1 m or turns it more than 0.18 rad, the same cut rule that `room_queries.rs` uses. The original is one frame late here. kjk would deliberately differ, because the change removes a visible error and does not change gameplay.
3. Add an approved test in `crates/approved_tests/tests/` that loads end_m01aa and checks that the warm-up list contains the video effect pipeline and the DANGLY shadow tile pipeline.
4. Add an approved test in `crates/approved_tests/tests/`, or a probe function in `crates/game` that an approved test calls. It moves the camera 140 m in PostUpdate and checks that the frame drawn after the move uses the rooms under the new position, here M01aa_07a.
5. As a whole check, add a golden scenario in `data/golden/` that plays end_trask01 to entry 32. It checks that the log has no `LATE_PIPELINE` warning and no frame longer than 100 ms.

### R14. The player stops short of a queued attack

Report kjk-report-20261210-061801.

#### 1. Reported problem

The owner wrote: "my character just froze and is not advancing toward the enemy even though attack is queued".

The game was paused when the report was made, at tick 21348. The pause banner said "PAUSED: Enemy Sighted". The action queue had one attack in it (`i_attack`), and the cursor was over nothing. The player's target was a Sith Soldier with the tag end_cut2_sith4. That Sith was 20.01 m away and in line of sight. The player had 12 hit points and a short sword in hand. The player's own clip was g2d1, the hit reaction for a character with one melee weapon. It came from combat exchange 4, which began on the report tick. The screenshot shows the player standing with the sword raised and three Sith far away.

#### 2. What we think the problem is

We think the character did run toward the Sith. The game's Enemy Sighted pause stopped it again about a quarter of a second after the owner resumed. A hit reaction clip was frozen on the running body at the same time, so the short run looked like a freeze.

The evidence is in this report and in the owner's other reports from the same pause.

- The owner made report 061708 (kjk-report-20261210-061708) at tick 21312, during the same pause. At that tick the player stood at (40.32, 80.16), and the same Sith was 21.22 m away.
- At tick 21348, in this report, the player stood at (39.12, 80.26), and the Sith was 20.01 m away. The player had run 1.2 m toward the target.
- The log shows the game paused at tick 21311 at 06:15:31 ("calls: break by player 1 at tick 21311", `kjk.log` line 273). The game then stayed paused for two minutes. During that time the owner made two other reports and issued seven commands. Each command ran as a single step (the net "Resumed" lines for ticks 21312 to 21318, `kjk.log` lines 278 to 284).
- The game resumed at tick 21321 at 06:17:38.199 (`kjk.log` line 285). It paused again at tick 21348 at 06:17:38.456 (`kjk.log` line 286). The game ran for 27 ticks, and the two log lines are 0.26 s apart.
- We think the second pause came when end_cut2_sith4 came within 20 m of a party member. The banner names Enemy Sighted, and the Sith was 20.01 m from the player when the report was taken. Another party member, such as Trask, may have been a little closer to it.

The mod raises the Enemy Sighted pause in a way that fires again and again during a fight.

- The mod checks each hostile character on its own. The first time a hostile character is within 20 m of any party member and in line of sight, the mod sets that character's SIGHTED flag and raises the pause (`mods/kotor-classic-rtwp/wasm/src/rounds.rs` lines 138 to 145, `mods/kotor-classic-rtwp/wasm/src/ai_bridge.rs` lines 143 to 175).
- The 20 m distance is the `sighted_cm` rule, whose default is 2000 cm (`mods/kotor-classic-rtwp/wasm/src/lib.rs` line 54).
- Nothing in that check looks at whether the party is already fighting. So every Sith in a group raises its own pause as it comes within 20 m.
- The first pause, at tick 21311, was most likely raised by another Sith of the same group. We cannot tell which one from the report.
- The owner's later report 061846 (kjk-report-20261210-061846, tick 21931) describes the same fault in words: "enemy sighted keep triggering while in combat, it should only trigger out of combat".

The frozen pose comes from the same fault as R9. While the player ran, a Sith fired at the player. Each Sith attack round makes the player the defender in a combat exchange that lasts 1.5 s (`mods/kotor-classic-rtwp/wasm/src/rounds.rs` lines 966 to 1004, `mods/kotor-classic-rtwp/wasm/src/cmd.rs` lines 77 to 97). kjk draws the defender clip g2d1 at full strength over the run (`crates/game/src/cast.rs` lines 5040 to 5052 and 6418 to 6426). The R9 section explains this in full.

The mod's approach code did its job in this case.

- When the target is farther away than the weapon's reach plus 25 cm, or out of sight, `attack_round` orders a run to the target with `cmd::chase` (`mods/kotor-classic-rtwp/wasm/src/rounds.rs` lines 865 to 902).
- A melee weapon reaches 2.0 m in kjk (`crates/sim/src/world/sim_v7.rs` lines 83 to 86 and 1310 to 1327). So the run stops at 1.8 m, which is 0.9 times the reach (`rounds.rs` line 894).
- `attack_round` runs on every step once the character is not in a round and the time has reached `next_round_ms` (`rounds.rs` lines 196 to 217).

Two other paths in the approach code could also leave a character standing. The report does not show either of them, but it cannot rule them out.

- While the mod's NAV flag is set, `attack_round` orders no new run (`rounds.rs` line 872). `follow_nav` clears the flag once the character has moved and stopped, or after 10 steps in which the character never started moving (`mods/kotor-classic-rtwp/wasm/src/queue.rs` lines 101 to 122). If something else removed the walk goal, the character would stand for up to 10 steps before the mod orders a new run.
- A walk goal set by a script takes precedence over the mod's goal (`crates/sim/src/world/minds.rs` lines 726 to 780). The save does not show whether the cutscene before this fight (the tags end_cut2_* belong to it) left a goal behind. A replay of `flight-1.kjkf` from this report, with a trace of the player's walk goal, would settle it.

#### 3. How the original game does it

**The Enemy Sighted pause.** The client looks for enemies on every frame in `CClientExoAppInternal::DoPassiveSelection` (`src/units/1414/8c28d7f93b-selection.cpp` lines 383 to 511). This is a reconstructed file. We are sure of the logic and fairly sure of the exact numbers.

- The function lists the objects within 30 m of the player's creature. It calls `CSWSCreature::GetNearestObjects` with a range of 30 m (`selection.cpp` line 392). That function is in `src/units/0115/64955b8a3c-nearest.cpp` line 114.
- For each hostile creature in that list that the player's creature can see, the function checks the client's enemy-sighted flag. This flag is `m_bEnemySighted`, at offset 0x324 of `CClientExoAppInternal` (`matching/include/c/client_exo_app.h` line 626).
- If that flag is clear, the function shows tutorial window 21 and selects the creature as the target. It raises the auto-pause only if the player has the Enemy Sighted option on and the client's combat-mode flag is clear (`selection.cpp` lines 486 to 495). The combat-mode flag is `m_bCombatMode`, at offset 0x320 (`client_exo_app.h` line 625).
- The enemy-sighted flag stays set as long as any hostile creature is in sight. It clears 10 s after the last hostile creature leaves sight (`selection.cpp` lines 503 to 511).
- The combat-mode flag is the combat bit of the player's creature. The client creature sets that bit and passes it to the client for the player's own creature (`matching/src/c/sw_c_creature_target_state.cpp` lines 26 to 36, matched).
- Starting a conversation clears the enemy-sighted flag (`matching/src/i/sws_object_start_dialog.cpp` line 126, which calls `ClearEnemySighted`).

So the original raises Enemy Sighted once for each encounter, not once for each enemy. It also never raises it while the player's creature is in combat. In the scene of this report, the party was already fighting and other Sith were in sight. The original would not have paused at tick 21311 or at tick 21348.

**The approach to a queued attack.** These findings come from a helper agent that read the attack code. I checked the central lines myself (`claude_combat_attack.cpp` lines 540 to 639 and the whole of `sws_creature_max_attack_range.cpp`).

- A click on an enemy, the script command ActionAttack, and the AI all add the attack through `CSWSCreature::AddAttackActions` (`matching/src/a/sws_creature_attack_actions_s10.cpp` lines 22 to 100). The attack then runs as `CSWSCreature::AIActionPhysicalAttacks` (`src/units/1669/bb1644ce9e-claude_combat_attack.cpp` lines 414 to 703). The player's creature and AI creatures go through the same function.
- The creature attacks without moving when four things are true. The target is in the same area. The target is within the maximum attack range. The creature has line of sight. The creature is not too close, or it is a party member (`claude_combat_attack.cpp` lines 546 to 555).
- Otherwise the function puts four actions at the front of the queue. They are a run to the target's position, a turn to face the target, a range check, and the attack again (`claude_combat_attack.cpp` lines 557 to 639). The run is always a run, never a walk (line 610).
- The maximum attack range is computed by `CSWSCreature::MaxAttackRange` (`matching/src/pilot4/a/sws_creature_max_attack_range.cpp` lines 4 to 19, byte-matched). For a ranged weapon it is the weapon's own range, or 30 m if the weapon has none. With the "ranged only" flag it is 20 m. For a melee weapon it is the desired attack range plus 0.5 m.
- The desired attack range is computed by `CSWSCreature::DesiredAttackRange` (`matching/src/a/sws_creature_s7.cpp` lines 33 to 62, nearly matched). When both creatures wield melee weapons, it is the two creatures' CREPERSPACE values from appearance.2da plus 0.7 m. In every other case it is the two creatures' HITRADIUS values plus 1.6 m.
- In K1's appearance.2da, the human player rows (for example rows 91 to 101) and the Sith Soldier rows (28, 44 and 261) all have a HITRADIUS of 0.25 m and a CREPERSPACE of 0.4 m. So a player with a sword stops 2.1 m from a Sith Soldier armed with a blaster, and attacks from up to 2.6 m. Two sword fighters stop 1.5 m apart and attack from up to 2.0 m.
- In K1's baseitems.2da, the maxattackrange column is 23 m for a blaster pistol and 25 to 28 m for rifles (rows 12 to 24). The helper agent read the weapon's range from offset 0x34 of the base item and matched it to this column by the length of the column name. That match is an inference.
- A melee run stops at the desired attack range. A ranged run stops at the maximum attack range. It also stops as soon as the creature is within the range plus 0.1 m and has line of sight. The range check is `CSWSCreature::AIActionCheckMoveToObjectRadius` (`src/units/1656/131d670f91-claude_w5_movement_actions.cpp` lines 316 to 355). The run is `CSWSCreature::AIActionMoveToPoint`, which checks the same thing on every tick (`src/units/1664/e79efada2c-claude_w5_pathfind_walk.cpp` lines 337 to 349).
- So a ranged attacker that already sees its target within range does not move at all.
- If the target moves more than 2 m, or more than 0.4 times the current distance, the run heads for the target's new position (`AIActionMoveToPoint`, `claude_w5_pathfind_walk.cpp` lines 280 to 336).
- If no path is found, the run ends and the creature stands still (`AIActionMoveToPoint`, `claude_w5_pathfind_walk.cpp` lines 520 to 533). The range check then queues a new run after a wait of 0.1 s for the player and 0.3 s for others (`AddPathfindingWaitActionToFront`, `claude_w5_movement_actions.cpp` lines 825 to 831). There is no time limit, so the creature keeps trying.
- For the player only, if line of sight still fails and the creature has not moved, the game shows a feedback message. It then switches to the nearest enemy, or abandons the attack (`AIActionPhysicalAttacks`, `claude_combat_attack.cpp` lines 492 to 510).
- Being hit does not stop the run. The move action sets the run animation again on every tick (`AIActionMoveToPoint`, `claude_w5_pathfind_walk.cpp` lines 477 to 485).

We are sure of this logic. The exact numbers rest on reconstructed files and on the 2DA tables, so we are fairly sure of them.

#### 4. How kjk should do it

The pause fix belongs in the Classic mod. The fix for the frozen pose belongs in the engine (see R9).

1. Fix the Enemy Sighted pause with the one combined fix in R15 Part 4, which covers this report too.
2. Fix the frozen hit reaction pose as described in R9.
3. Add an approved test in `crates/approved_tests/tests/suite/phase5_5_classic_rtwp_slice.rs`, or in a new test file next to it. It queues an attack on a Sith 21 m away, runs for 1 s with the pause rules on, and asserts that the player's distance to the target fell by at least 3 m. kjk's run speed is 4.0 m/s (`crates/sim/src/world/ground_nav.rs` lines 29 to 35). The tests of the Enemy Sighted pause are part of the test in R15 Part 4.
4. To rule out the two other paths, replay this report's flight recording with a trace of the player's walk goal and the mod's NAV flag.

kjk's own melee distances differ from the original by a few tenths of a metre. That difference is listed at the end of this section and is not part of this fix.

### R17. No injured run when the player is badly hurt

Report kjk-report-20261210-062235.

#### 1. Reported problem

The owner wrote: "when hurt I think there should be like a hurt running animation".

The report was made at tick 27184, with the game running and the party out of combat. The player had 1 hit point and was running. The rtwp.json file names the player's own clip as "runinj", a looping clip. The screenshot shows an ordinary run.

#### 2. What we think the problem is

kjk chooses KOTOR's injured clips, but it never draws the injured walk or the injured run. The rtwp.json file reports the clip that kjk chose, not the clip it drew, so it shows "runinj" while the screen shows the plain run.

- `select_base_clip` treats a character as injured when its hit points are below 25% of its maximum (`crates/session/src/odyssey_anim.rs` line 49, `INJURED_HP_RATIO` = 0.25, and line 818).
- An injured character that runs gets runinj, then run, walkinj and walk as fallbacks (`odyssey_anim.rs` line 835). An injured character that walks gets walkinj (line 844). An injured character that stands out of combat with no weapon drawn gets pauseinj (line 893).
- `paired_clip` treats runinj and walkinj as movement clips and returns nothing for them (`crates/game/src/cast.rs` lines 5057 to 5064). The gait is then supposed to draw them.
- The gait draws only pause1, walk and run (`crates/game/src/gait.rs` line 47). Only those three clips are loaded for it (`crates/game/src/play.rs` line 1507 and `cast.rs` line 3694). The gait picks among them by the body's legs state and speed (`gait.rs` lines 83 to 100), and it never looks at the injured state.
- So an injured character that walks or runs is drawn with the plain walk or run.
- pauseinj is not on the list of movement clips, so `paired_clip` returns it as a paired clip at full strength. An injured character that stands still out of combat with its weapon away does get the injured stand. It snaps into it with no blend, for the reason given in R11.
- The rtwp.json field comes from the runtime's chosen clip (`crates/game/src/rtwp_debug.rs` lines 466 to 486). It does not report what `place` drew.

#### 3. How the original game does it

I checked every function in this part myself. Most of them are in matched files.

- **The threshold.** A creature is injured when its current hit points divided by its maximum hit points are below 0.2 (`CSWSCreature::GetIsInjured`, `matching/src/a/sws_creature.cpp` lines 234 to 244). That is below 20%, not 25%.
- **The opt-out.** The check is skipped when the creature's appearance has 1 in the DisableInjuredAnim column of appearance.2da. `CSWSCreature::UpdateAppearanceDependantInfo` reads that column into the flag that `GetIsInjured` tests (`matching/src/a/sws_creature_s7.cpp` lines 243 to 246). In K1 only the three Darth Malak rows (21, 368 and 369) have 1.
- **Who is affected.** The rule applies to the player, to companions and to enemies alike. `CSWSCreature::SetAnimation` turns walk (10002) into the injured walk (10093) and run (10004) into the injured run (10094) for any creature (`matching/src/a/sws_creature_animation.cpp` lines 42 to 56).
- **One exception.** The party leader keeps the normal clips while the free-look camera is on. Free-look is camera mode 5, which `CSWCModule::SetFreeLookCamera` sets (`matching/src/m/sw_c_module_camera_modes.cpp` line 50). The exception is in `CSWSCreature::SetAnimation` (`sws_creature_animation.cpp` lines 43 to 50).
- **Injured beats stealth.** The injured check comes before the stealth walk (`sws_creature_animation.cpp` lines 43 to 56).
- **Standing.** The client's stand choice returns the combat ready stance (10001) in combat state. Otherwise it returns the injured stand (10092) when the creature is injured, and the normal stand (10000) when it is not. The decompilation names this function `CSWCCreature::GetBlockedAnimation` (`matching/src/c/sw_c_creature_r6.cpp` lines 1204 to 1218). It is nearly matched. Its 8 differing instructions are register choice only (line 1205). On every tick, `CSWCCreature::AnimationUpdate` also replaces a stand clip with the injured stand when the creature is injured (`matching/src/c/sw_c_creature_s7.cpp` lines 608 to 619). In combat that same function first switches a stand clip to the ready stance (lines 603 to 607). The ready stance g2r1 has 0 in the pause column of animations.2da, so we think the ready stance stays in combat. We did not confirm how `AnimationPause` maps 10001 to a 2DA row.
- **The clips.** For a humanoid, `MapAnimation` maps the injured stand to row 8 (pauseinj), the injured walk to row 1 (walkinj) and the injured run to row 4 (runinj) (`matching/src/k/sw_c_anim_base_anim_map.cpp` lines 186 to 197). The server can mark a creature's run as unsuitable with a flag in the creature update message. For such a creature the injured run becomes walkinj. Injured clips replace the weapon walk and run clips (walkSS, runSS and the others), because `MapAnimation` maps the injured walk and run ids with no weapon case. Non-humanoid creatures use cwalkinj (row 254) for the injured walk. Their injured run maps to the same clip as their run (lines 514 to 520), and they have no injured stand of their own.
- **The blend.** Nothing special happens. The switch goes through the same `SetAnimation` and `PlayAnimation` path as any other clip change. The new clip blends in over the clip's transition time from the model, 0.25 s by default, and starts at the same point of its cycle (`matching/src/e/anim.cpp` lines 343 to 348, see R11).

We are sure of the threshold, the opt-out, the clips and the rule that the injured clips apply to everyone. We are fairly sure of the stand rule in combat, as explained above.

#### 4. How kjk should do it

The fix belongs in the engine, in the OdysseyNative driver and the gait. The Classic mod does not need to change.

1. Set `INJURED_HP_RATIO` to 0.2 (`odyssey_anim.rs` line 49). Keep the strict "below" test that line 818 already uses.
2. Read the DisableInjuredAnim column of appearance.2da into the character's state, and skip the injured clips for an appearance that has 1 there.
3. Let the gait draw pauseinj, walkinj and runinj when the driver picks them. This is the same change as step 1 of R11. The gait should blend into them over the clips' transition time. The injured walk and run should replace the weapon walk and run, as in the original.
4. In `select_base_clip` (`crates/session/src/odyssey_anim.rs` lines 820 to 847), test the injured state before stealth and before the rifle grip. Today the stealth branch (line 821), the creature branches (lines 828 and 839) and the rifle branches (lines 830 and 841) come first, so the driver never picks walkinj or runinj for those characters. An injured humanoid that walks gets walkinj and an injured humanoid that runs gets runinj, whether it is stealthed or has a rifle or any other weapon drawn. An injured non-humanoid creature that walks gets cwalkinj, and one that runs keeps its run.
5. Keep the ready stance in combat, and use pauseinj only out of combat. `select_base_clip` already does this (`odyssey_anim.rs` lines 877 to 898).
6. If kjk has a free-look or first-person camera, skip the injured clips for the party leader while it is on, as the original does.
7. Make the rtwp.json anim block report the clip that `place` drew, next to the chosen clip. Then a report like this one shows the gap at once.
8. Add approved tests in `crates/approved_tests/tests/`. A running humanoid at 19% of its hit points gets runinj, and one at 21% gets run. A humanoid with the opt-out gets run at 19%. An injured humanoid that is stealthed, or that runs with a rifle drawn, still gets runinj.
9. Add an approved test in `crates/approved_tests/tests/`, through a probe function in `crates/game` behind the `probes` feature, that an injured running character has runinj at full strength 0.25 s after it becomes injured.

### Other differences from the original that nobody reported

These came up during the research. Nobody reported them, and each one needs its own check before a fix.

- **Weapon walks and runs.** The original walks and runs with walkSS and runSS for one melee weapon, walkDS and runds for a one-handed melee weapon in the off hand (weapon class 4), and walkST and runST for a two-handed weapon. A character with a pistol in the off hand (weapon class 6) uses walk and run (`CSWCAnimBase::MapAnimation`, `matching/src/k/sw_c_anim_base_anim_map.cpp` lines 15 to 81). kjk has only the rifle clips runrf and walkrf (`crates/session/src/odyssey_anim.rs` lines 827 to 847). This is part of the R11 fix.
- **Other movement clips with no blend.** runrf, walkrf, crun, cwalk and walkstlh are not on the movement list in `paired_clip` (`crates/game/src/cast.rs` lines 5057 to 5064). So kjk draws them as paired clips at full strength and switches into and out of them in one frame. The R11 fix covers these too.
- **Attack and reaction clips with no fade.** The original fades a one-shot clip in over its transition time and out over half that time (`Gob::Animate`, `src/units/0677/f91ea45a7d-anim_hierarchy.cpp` lines 396 to 680). kjk lays exchange clips at full strength with no fade (`cast.rs` lines 6418 to 6426).
- **Injured threshold and opt-out.** kjk uses below 25% of maximum hit points, and the original uses below 20% (`CSWSCreature::GetIsInjured`, `matching/src/a/sws_creature.cpp` lines 234 to 244). kjk ignores the DisableInjuredAnim column, which K1 sets for the three Darth Malak appearances. This is part of the R17 fix.
- **Two run thresholds.** The OdysseyNative driver counts a character as running from 2.4 m/s (`crates/session/src/odyssey_anim.rs` line 45). The gait switches to its run clip above 2.2 m/s (`crates/game/src/gait.rs` lines 88 and 96). Between 2.2 and 2.4 m/s the two disagree. The original's player runs above 0.6 times the run rate of its appearance (`CSWCCreature::DriveAnimationUpdate`, `src/units/1476/56e80822a0-creature_anim.cpp` lines 434 to 526).
- **Melee attack distances.** In kjk every melee weapon has a reach of 2.0 m. A kjk character attacks from up to 2.25 m and stops its run at 1.8 m (`crates/sim/src/world/sim_v7.rs` lines 83 to 86, `mods/kotor-classic-rtwp/wasm/src/rounds.rs` lines 869 and 894). The original stops at 2.1 m and attacks from up to 2.6 m against a creature with a ranged weapon. Against a creature with a melee weapon it stops at 1.5 m and attacks from up to 2.0 m. These numbers are for human-sized creatures (see R14).
- **Ranged attack distances.** kjk runs a ranged attacker to 0.9 times its weapon's range (`rounds.rs` line 894). The original stops at the full range, or earlier as soon as the attacker has line of sight within the range plus 0.1 m. kjk uses 20 m for a ranged weapon with no range in baseitems.2da, and the original uses 30 m (`crates/sim/src/world/sim_v7.rs` line 86, `CSWSCreature::MaxAttackRange` in `matching/src/pilot4/a/sws_creature_max_attack_range.cpp` lines 13 to 15).
- **Enemy Sighted range.** kjk measures 20 m from any party member. The original measures 30 m from the player's creature (`DoPassiveSelection`, `src/units/1414/8c28d7f93b-selection.cpp` line 392). This is part of the combined fix in R15, which adds a new 30 m rule for the pause and leaves `sighted_cm` at 20 m.
- **Rooms one frame late after every distant cut.** The R4 problem happens on every camera cut of more than a few metres, not only on this line. Without a late shader compile it lasts one frame. The original has the same one-frame delay, as R4 explains.
- **What rtwp.json reports.** The anim block names the clip the driver chose, not the clip kjk drew (`crates/game/src/rtwp_debug.rs` lines 466 to 486). In R17 this hid the bug.

## Automatic pauses (R15)

### R15. Enemy Sighted pause during combat

#### 1. Reported problem

The owner wrote: "enemy sighted keep triggering while in combat, it should only trigger out of combat".
The report folder is kjk-report-20261210-061846.
The report was taken at tick 21931 in module `end_m01aa`, which is the Endar Spire.
The selected target is a Sith Soldier with the tag `end_cut2_sith4`, 10.8 m from the player.
At that moment the game was paused, and the banner read "PAUSED".
The player character had 12 hit points, had a short sword drawn, and the engine counted the player as in combat.
The screenshot shows about five Sith soldiers in the corridor ahead, bodies on the floor, and "Miss Miss" floating over the target.
The settings file has no Classic mode keys, so every Classic autopause setting was at its default.
With those defaults, the Enemy Sighted, Party Down and Mine Sighted pauses are on, and the other four kjk pauses are off (`mods/kotor-classic-rtwp/wasm/src/autopause.rs` lines 89-100).

##### How often the pause fired in this session

kjk does not log the reason for an automatic pause.
It does log "party: calls: break by player 1" for every change of the party's pause owner, and a mod's pause request changes that owner (`crates/game/src/party_calls.rs` lines 299-308, `crates/sim/src/world/sim_v7.rs` lines 2446-2503).
The log has 11 such pauses. They started at ticks 12819, 12948, 16297, 16469, 21311, 21348, 21377, 21792, 21794, 21849 and 21931.
The first four came during earlier fights. They are spread out and they look like ordinary pauses.
The last seven all came during the final corridor fight. That fight lasted 620 ticks, which is 5.0 seconds of game time at 125 ticks per second.

The owner filed two other reports during that fight, and they name the reason.
- Report `kjk-report-20261210-061708` was taken at tick 21312, one tick after the pause at 21311. Its round banner reads "PAUSED: Enemy Sighted". The engine counted the party as in combat, and the player had an attack queued. Its target `end_cut2_sith4` was 21.2 m away, which is outside the 20 m sighting distance. So a different soldier caused that pause.
- Report `kjk-report-20261210-061801` was taken at tick 21348, at the start of the pause at 21348. Its round banner also reads "PAUSED: Enemy Sighted". The party was in combat with an attack queued. Its target `end_cut2_sith4` was exactly 20.0 m away, which is the sighting distance.

The other pauses in the fight fit the same cause.
- The game spawned two reinforcements, `end_reinforce3` and `end_reinforce4`, at tick 21664. The pause at tick 21792 came 128 ticks (1.0 s) later.
- The pause at tick 21794 started 1 tick of game time and about 60 ms of real time after the player resumed from the pause at 21792. A person cannot pause that fast by hand, so this pause was automatic.
- The pause at tick 21377 started 0.23 s after a resume, and the pause at 21849 started 0.44 s after a resume. Both are most likely automatic.
- The pause at tick 21931, where this report was taken, shows the plain "PAUSED" banner. The data does not show whether the owner paused by hand or whether it was an automatic pause whose reason the screen lost (see the list of other differences).

So at least 2 Enemy Sighted pauses, and most likely 5, fired in 5 seconds of a fight that was already under way.
I could not count the pauses from the recording. The command `kjk report replay --headless` on this report stopped with DIVERGED at tick 60.

#### 2. What we think the problem is

kjk checks Enemy Sighted once for every hostile character, not once for the party.
The check is in `mods/kotor-classic-rtwp/wasm/src/rounds.rs` lines 138-145, and it runs for every combatant in every tick (`mods/kotor-classic-rtwp/wasm/src/lib.rs` lines 166-181).
Each hostile character has its own SIGHTED flag (`mods/kotor-classic-rtwp/wasm/src/state.rs` lines 42-44).
When a hostile character without that flag is spotted, kjk sets the flag and requests the Enemy Sighted pause.
A hostile character counts as spotted when any living, standing party member is within 20 m of it and the hostile character has line of sight to that member (`rounds.rs` lines 598-602, `mods/kotor-classic-rtwp/wasm/src/ai_bridge.rs` lines 143-175).
The 20 m comes from `enemy_sighted_m = 20` in `mods/kotor-classic-rtwp/rules/rtwp.toml` lines 15-17, read into `sighted_cm` at `lib.rs` line 88.

The check never looks at whether the party or the player is already fighting.
kjk has the party's combat state at hand in `cx.in_combat` (`lib.rs` line 160), but trigger 1 does not use it.
So in a fight with a group of soldiers, every soldier who walks into the 20 m range, or steps out from behind cover, pauses the game once.
Reinforcements pause it again.
This matches the owner's report and the two reports that name Enemy Sighted.

The mod's own text describes this behaviour on purpose.
The setting's description in `mods/kotor-classic-rtwp/mod.toml` lines 230-234 says the pause fires "when a hostile character first comes within sight of the party".
The design spec in `docs/rtwp-cleanroom-spec.md` line 386 says it "fires once per newly spotted hostile group/creature".
The approved test `all_seven_autopause_triggers_and_view_banners` in `crates/approved_tests/tests/suite/phase5_6_k1_tsl_parity.rs` lines 1399-1419 runs its Enemy Sighted case with the party in combat (line 1417) and expects the pause. So the test locks the bug in.

I am highly confident in this cause. The code path is short, the two named reports show the pause in combat, and the pause timing in the log matches soldiers arriving.

#### 3. How the original game does it


**Where the check runs.**
In K1, Enemy Sighted is checked on the client in `CClientExoAppInternal::DoPassiveSelection`, in `src/units/1414/8c28d7f93b-selection.cpp` lines 383-624.
The client main loop calls this function every frame while normal input is active and the screen is not fading (`src/units/0599/cc58741adf-composition.cpp` lines 22-23).
I am highly confident of this.

**Whose sight counts.**
Only the character the player controls counts.
The function takes party slot 0 from `CSWParty::GetPlayerCharacter` (`matching/src/n/sw_party_lookup.cpp` lines 39-48, MATCH).
`CSWParty::SetLeader` moves the chosen party leader into slot 0 (`src/units/1412/b232d58bbf-membership.cpp` lines 182-224).
A companion who sees an enemy does not cause the pause.
I am highly confident of this.

**Which enemies count, and how far.**
The function asks `CSWSCreature::GetNearestObjects` for objects within 30 m (`selection.cpp` lines 387-392, function body in `src/units/0115/64955b8a3c-nearest.cpp` lines 22-113).
The distance test is strictly less than 30 m (`src/units/0130/d4f715d653-w1_x87.cpp` lines 642-666).
A creature only enters that list if it is not dead.
It must also already be seen by the player character, which means it is in that character's visibility list with the seen bit set, or it passes a spot check (`nearest.cpp` lines 76-113, seen bit in `matching/include/b/sws_creature.h` lines 213-220).
The function then walks the list and takes the first object that is hostile and that the player character can see (`selection.cpp` lines 462-501).
Hostile means the object's reputation toward the player is 2 (`CSWCCreature::IsHostile`, `matching/src/c/sw_c_object_virtual_leaves.cpp` lines 140-144).
The sight test is `CSWCCreature::CanSeeObject` (`matching/src/c/sw_c_creature_los_s8.cpp` lines 115-175, NONMATCH). It traces a line from 1.5 m above the player character's position to the target's eye height. A closed door blocks the line. Open doors and placeables do not.
I am highly confident of the 30 m distance and the hostile test. I am moderately confident of the exact sight trace, because that function does not match byte for byte yet.

**When the pause fires.**
The Enemy Sighted pause fires only when all of these are true (`selection.cpp` lines 462-501, creature branch at lines 486-495):
- The game is not already paused.
- No delayed pause is waiting. The field at offset 0x398 must contain the "none" value 0xFF.
- The client's "enemy seen recently" flag (`m_bEnemySighted`, offset 0x324) is off.
- The Enemy Sighted option is on. This is bit 12 (mask 0x1000) of the client options.
- The client is not in combat mode (`m_bCombatMode`, offset 0x320).

When the "enemy seen recently" flag is off, the game also shows tutorial window 21, whether or not it pauses.
After it pauses, the game selects that enemy as the player's target.
The pause itself goes through `SetAutoPaused` (`matching/src/c/client_exo_app_internal.cpp` lines 844-877, MATCH) with reason 1.
I am highly confident of these gates.

**The 10-second memory.**
After the check, the same function updates the "enemy seen recently" flag (`selection.cpp` lines 503-519).
In every frame in which the player character sees a hostile creature, the flag is set and a timer at offset 0x394 is reset to 10 seconds.
In a frame with no hostile creature in view, the timer counts down. The flag turns off once the timer drops below zero.
So after the first pause, no new enemy causes another Enemy Sighted pause until the player character has seen no enemy for 10 seconds.
This is true even outside combat.
I am highly confident of this.

**What counts as being in combat.**
Combat mode is decided by `UpdatePartyCombatTargets`. It is transcribed in `src/units/1414/8c28d7f93b-selection.cpp` lines 127-214 and rebuilt in `matching/src/c/client_exo_app_internal_combat_s9.cpp` lines 191-300 (NONMATCH by 119 instructions).
The function runs the same test for every party member (line 203 of the rebuild).
A party member enters combat mode when its attack target is alive or the last creature that attacked it is alive.
Once in combat mode, the member stays in combat mode while any of these is true:
- For the player character only, the 1.5 s grace timer at offset 0x378 is still running.
- The member's selected target is a hostile creature. The vtable slot that this code calls at 0x138 is `IsHostile` (`matching/include/n/sw_c_object.h` line 475, and `src/units/1453/fc94ae4bc7-m15e_tables.cpp` line 253). The matching file's comment calls it `GetDead`, which is wrong.
- The selected target is a locked door or a locked placeable. Both tests read the object's lock flag (lines 230-238 of the rebuild).
- The attack target is alive.
- The last attacker is alive.
- The target the member last tried to attack is alive and is either not a creature or a hostile creature (lines 257-268 of the rebuild).

When none of these is true, the game turns that member's combat mode off.
At the same moment it sets the 10-second timer to -1 (`selection.cpp` line 176, and line 270 of the rebuild).
This happens when any party member leaves combat mode, not only the player character.
So when a fight ends, the "enemy seen recently" flag turns off on the first frame in which no hostile creature is in view, without the 10-second wait.
I am moderately confident of this list, because the rebuild does not match byte for byte.
A byte-matching rebuild of `UpdatePartyCombatTargets`, or a trace of offsets 0x320, 0x324 and 0x394 in the running original, would settle it.

**Door actions delay the pause.**
When the player uses, locks or bashes a door, the door's action menu calls `DelayNextEnemyAutoPause` (`matching/src/c/client_exo_app_internal_small.cpp` lines 3-9, MATCH).
The callers are `CSWCDoor::ActionMenuUse`, `ActionMenuLock` and `ActionMenuOpen` in `matching/src/k/sw_c_placeable_door_actions.cpp` lines 48-85.
That opens a 5-second window.
If an automatic pause arrives during the window, `SetAutoPaused` stores its reason and starts a 1-second timer instead of pausing.
When the 1-second timer runs out, the main loop fires the stored pause only if the player character is not in combat mode (`src/units/0604/de772e3acc-suffix.cpp` lines 70-79).
I am highly confident of this.

**Answer to the owner's question.**
The original fires Enemy Sighted out of combat only.
It fires once per encounter, not once per enemy.
"In combat" means the player character's own combat mode, not the party's.
Only the player character's sight counts.
The enemy must be hostile, alive, within 30 m, already perceived, and in a clear line of sight.
A new pause needs 10 seconds with no enemy in view, or the end of any party member's combat mode followed by a frame with no enemy in view.
Starting a conversation clears the "enemy seen recently" flag, but not its timer. `CSWSObject::StartDialog` (`matching/src/i/sws_object_start_dialog.cpp` line 126, NONMATCH by 62 instructions) calls `CClientExoApp::ClearEnemySighted` (MATCH, `matching/src/c/client_exo_app.cpp` lines 156-160).

The original's option text (strref 42446) says "Game will pause each time a new enemy is sighted." The code does not do that. This text is the most likely source of kjk's per-enemy design.

#### 4. How kjk should do it

This is the one combined fix for the Enemy Sighted pause. It also covers R14, whose section points here.

1. Remove the per-hostile Enemy Sighted check in `mods/kotor-classic-rtwp/wasm/src/rounds.rs` lines 138-145, the SIGHTED seeding in `switch_on` (`lib.rs` lines 232-234), and the SIGHTED flag itself. Nothing else reads that flag. Line 668 of `rounds.rs` reads the `sighted_cm` distance, not the flag, so `sighted_cm` stays as it is.
2. Run one party check per tick in `kjk_combat_tick`, after the loop over combatants and before `pause.emit()` (`mods/kotor-classic-rtwp/wasm/src/lib.rs` lines 166-182). Skip the check while the game is paused and while a conversation or cutscene runs, because the original only runs it while normal input is active.
3. Look from the player-controlled character. That is the living party member with the PARTY and PLAYER_CONTROLLED flags (`crates/sim/src/world/sim_v7.rs` lines 569-577). In single-player this is the party leader. An enemy counts as in view when it is a living, hostile, non-stealthed character less than 30 m from that character, with line of sight from that character. The search in `ai_bridge.rs` lines 143-175 already skips dead, downed and stealthed characters, but it searches from the hostile's side. The new check should search from the player character's side. Use a new 30 m rule for this pause.
4. Keep one party memory. It is an "enemy seen" flag and an "enemy seen until" time. Each tick, first decide whether to pause, then update the memory. The game pauses with reason 1 when all of these are true:
   - An enemy is in view.
   - The flag is off.
   - The Enemy Sighted setting is on.
   - The character who sees the enemy is not in combat. "In combat" means that character's IN_COMBAT combatant bit (`sim_v7.rs` lines 569-570), not the party-wide `cx.in_combat`. The engine sets that bit while the character has an attack target, or for a set time after its last hit or attack (`crates/sim/src/combat/fighter.rs` lines 474-476). `cx.in_combat` turns on when any party member is near a fighting enemy within 35 m (`crates/sim/src/world/party.rs` lines 111-148 and 242-265).

   Then, if an enemy is in view, set the flag and set the time to now plus 10 000 ms. If no enemy is in view and the time has passed, clear the flag.
5. When any party member's IN_COMBAT bit turns off, set the "enemy seen until" time to now. The flag then clears on the first tick with no enemy in view.
6. When a conversation starts, clear the flag. The time stays as it is. An enemy still in view after the conversation then pauses the game once, if the character is out of combat.
7. Store the flag and the time in a small party component that survives a save, a load and a co-op snapshot. The actor rows use a fixed encoding (`mods/kotor-classic-rtwp/wasm/src/state.rs` lines 200-225 and 348-372), so a new party component is the cleanest place. When the mode turns on, set the flag if an enemy is already in view, so that turning the mode on during a fight does not pause the game.
8. Co-op is not settled by the original, which is single-player. The suggested rule is that any player-controlled character's sight counts, that the party shares the one memory, and that the in-combat test uses the character who sees the enemy.
9. Fix the Enemy Sighted case in `crates/approved_tests/tests/suite/phase5_6_k1_tsl_parity.rs` lines 1399-1419 so that it runs out of combat. Add one table-driven approved test in `crates/approved_tests/tests/` with these cases:
   - The player character is out of combat and an enemy comes into view within 30 m. The game pauses once with reason 1.
   - The player character is in combat and a new enemy comes into view. The game does not pause.
   - A second enemy comes into view while the first is still in view. The game does not pause.
   - No enemy is in view for 10 seconds, and then a new enemy appears. The game pauses.
   - The player character leaves combat, no enemy is in view for one tick, and then a new enemy appears. The game pauses at once.
   - A companion leaves combat while no enemy is in view. The next new enemy pauses the game at once.
   - A conversation starts while an enemy is in view, and it ends with the enemy still in view. The game pauses once.
   - Only a companion can see the enemy, or a wall blocks the player character's line of sight. The game does not pause.
   - An enemy is in view at 25 m. The game pauses. An enemy at 31 m does not cause a pause.
10. Fix the setting's description in `mods/kotor-classic-rtwp/mod.toml` lines 230-234 and the spec in `docs/rtwp-cleanroom-spec.md` line 386. A suggested description is: "The game pauses when the party leader first sees an enemy while out of combat. It does not pause again for a new enemy until no enemy has been in view for 10 seconds or the fight has ended."
11. The 5-second door delay can come in a later change. Without it, an enemy behind a door can pause the game while the door is still opening.

#### Every automatic pause in the original game

The original's options screen has six automatic pause checkboxes (`CSWGuiInGameAutoPause`, `matching/src/l/sw_gui_autopause_ctor.cpp` lines 5-39).
Their defaults come from `CClientOptions::SetControlDefaults` (`matching/src/c/client_options_r10.cpp` lines 376-385).
The banner texts come from `CSWGuiInGamePause::SetPauseReason` (`matching/src/l/sw_gui_in_game_pause.cpp` lines 28-86), with the strings read from the game's dialog.tlk.
`SetPauseReason` does not match the original byte for byte. It differs by 47 instructions, and the file does not say why. The reason-to-text mapping is still likely right, because each text in dialog.tlk names its own reason.

| Pause | Original default | Original condition | kjk condition | Match |
|---|---|---|---|---|
| Enemy Sighted (reason 1, option bit 12) | On | The player character sees a hostile, living creature within 30 m with a clear line of sight. The player character must not be in combat mode, and no enemy may have been in view in the last 10 seconds. A door action delays the pause by 1 second. The banner reads "ENEMY SIGHTED!" (strref 48212). Source is `src/units/1414/8c28d7f93b-selection.cpp` lines 462-519. | Each hostile character pauses the game once, the first time any standing party member is within 20 m of it and in its line of sight. There is no combat check. Source is `rounds.rs` lines 138-145. | No. This is the reported bug. |
| Mine Sighted (reason 11, option bit 13) | On in K1, Off in TSL | The player character sees a hostile mine with a clear line of sight within 30 m in K1, or within 10 m in TSL (because a mine is never marked as a hostile creature or hostile placeable). The client only knows about a trap after the server sends it, and the mine flag is set for traps with a mine model (`matching/src/m/sw_c_message_trigger_add.cpp` lines 9-38). The player character must not be in combat mode, and no mine may have been in view in the last 10 seconds. Source is `selection.cpp` lines 477-485 and 511-519. I did not check the server's rule for when it sends a trap. | The view checks the game's Mine Sighted range across the ground (30 m in K1, 10 m in TSL) and reports each detected mine once, and `sighted::mine_sighted` also enforces the 30 m (K1) / 10 m (TSL) range (`targeting.classic.keep_other_m` / `targeting.classic.keep_other_m_tsl`). Source is `mods/kotor-classic-rtwp/view_wasm/src/cursor_pick.rs`, `controls.rs`, and `mods/kotor-classic-rtwp/wasm/src/sighted.rs`. | Range matches K1 (30 m) and TSL (10 m). |
| Party Member Down (reason 9, option bit 14) | On | A death effect is applied to a party member, and at least one party member is still not knocked out. A second Party Member Down pause within 2 seconds is skipped. The banner reads "Party Member Down" (strref 42397). Source is `CSWSEffectListHandler::OnApplyDeath`, `src/units/1767/d301e1ec60-claude_effects_g3_death.cpp` lines 356-374, and the 2-second rule in `client_exo_app_internal.cpp` lines 844-877. | A party member who becomes downed or dead pauses the game once. kjk does not check whether anyone is still standing, and it has no 2-second rule. The banner reads "PAUSED". Source is `rounds.rs` lines 87-94. | Partly. kjk also pauses when the whole party falls, and it pauses twice for two members who fall 1 second apart. |
| End of Combat Round (reason 5, option bit 11) | Off | A combat round of the player character ends normally while that character's combat-mode bit is set and the game is not already paused by combat. Companions' rounds do not count. The banner reads "End of Combat Round" (strref 42432). Source is `CSWSCombatRound::EndCombatRound`, `src/units/1670/39f7b8c395-claude_combat_attack_round.cpp` lines 461-486. | A round of a player-controlled party member ends while the party is in combat or the character's combat timer is running. The banner reads "PAUSED". Source is `rounds.rs` lines 591-595. | Yes for the condition. The banner text differs. |
| Menu Used (reason 7, option bit 15) | Off | The player scrolls the target action menu or the personal action menu up or down. There is no combat check. The banner reads "Menu Used" (strref 42482). Source is `src/units/1725/2fdfbfa706-claude_stale_bodies_client.cpp` lines 195-235. | kjk has no such pause. | No. |
| Target Changed (reason 8, option bit 16) | On | The player switches to the next or previous target while the player character is in combat mode. The banner reads "Target Changed" (strref 42481). The option text (strref 48214) is "Whenever you change targets in combat, the game will autopause." Source is `CClientExoAppInternal::HandleInputEvent`, `src/units/0949/7cc1968498-client_input_frame.cpp` lines 186-189 and 336-349. | kjk has no such pause. | No. The original turns this pause on by default. |
| Target Defeated, Weapon Ineffective, Party Injured | Not in the original | The original has no such options and no such pauses. | kjk has these three pauses. All three are off by default. Source is `rounds.rs` lines 105-136 and 274-281, and `autopause.rs` lines 96-98. | Not applicable. These are kjk additions. |

The original also pauses when the quit dialog opens (`CClientExoAppInternal::QueryExitProgram`, `matching/src/c/client_exo_app_internal_s1.cpp` lines 530-545). It stores reason 4 first and then calls `SetAutoPaused` with 0. Because the request is already stored, the game pauses with reason 4, the same reason as a manual pause. That pause has no option of its own.
The original has a banner text for reason 10, "Action added to queue." (strref 48423). It is not an automatic pause. `CSWGuiTargetActionMenu::UseAction` (`matching/src/k/sw_gui_target_action_menu.cpp` lines 513-525, NONMATCH by 46 instructions) and `CSWGuiMainInterface::DoPersonalAction` (`matching/src/k/sw_gui_main_interface.cpp` lines 334-339, MATCH) set the banner's reason to 10. They do this when the player picks an action while the player character is in combat and the game is already in an automatic pause. The call goes to `CGuiInGame::SetPaused` (`matching/src/c/gui_in_game_dialog.cpp` lines 770-801), which only changes the banner. The game was already paused. A manual pause does not count, because the pause key pauses with reason 4 and clears the automatic-pause flag (`src/units/0949/7cc1968498-client_input_frame.cpp` lines 175-179). kjk has no such banner change.

#### Other differences

- (not reported) kjk's Enemy Sighted banner uses strref 48385, which adds the line "Left-click the default action to engage" (`mods/kotor-classic-rtwp/view_wasm/src/hud_vm.rs` lines 61-68). The PC original uses strref 48212. I found no use of 48385 in the decompiled PC code.
- (not reported) kjk shows the plain "PAUSED" banner (strref 1508) for every reason other than Enemy Sighted and Mine Sighted (`hud_vm.rs` lines 222-233). The original shows "End of Combat Round", "Party Member Down", "Menu Used" and "Target Changed" for those reasons.
- (not reported) The view may lose a pause reason. `show_banner` clears the reason on any frame that is not paused (`hud_vm.rs` lines 176-218). If the reason notice arrives one frame before the paused frame, the banner reads "PAUSED". I have not confirmed this. It could explain the plain banner at tick 21931.
- (not reported) kjk does not log which automatic pause fired. The log only says "calls: break by player 1" (`crates/game/src/party_calls.rs` lines 299-308). A reason in that line would make reports like this one easy to read.
- (not reported) `kjk report replay --headless` stopped with DIVERGED at tick 60 on this report, so the recording could not be used.
- (not reported) The spec in `docs/rtwp-cleanroom-spec.md` lines 378-397 lists seven triggers that do not match the original's six options. It includes "Target Incapacitated / Killed" and "End of Combat", which the original does not have. It sets "New Target" off by default, while the original's Target Changed pause is on by default and fires only when the player switches targets in combat mode. It treats the Menu Used pause as an optional extra. It describes Enemy Sighted per creature and from any party member's sight. Its banner texts, such as "PAUSED: Enemy Sighted", are not the original's texts.
- (not reported) The original has a quirk with the door delay. If the player character is in combat when the 1-second timer runs out, the stored reason is never cleared (`src/units/0604/de772e3acc-suffix.cpp` lines 70-79). The only other place that clears it is `UnloadModule` (`matching/src/c/client_exo_app_internal.cpp` lines 800-842). While a reason is stored, the Enemy Sighted and Mine Sighted checks are skipped, so neither pause fires again until the player leaves the area. I am moderately confident of this. A trace of offset 0x398 in the running original would settle it. kjk should not copy this unless the owner wants it.

## Switching between the two combat modes (R21)

This section covers one report, R21. It is about kjk's action combat, which follows Jedi Academy and has no counterpart in K1. The K1 decompilation therefore does not apply. Part 3 gives kjk's own documented rules for action combat instead of the original's behaviour. The investigator replayed the owner's recording and ran the game to test each claim, and each claim says whether a run proved it.

### R21. No crouch roll attack after leaving the Classic mode

#### 1. Reported problem

The owner wrote: "something is very wrong with realtime mode aswell. I cant crouch roll attack. when i try to do it it just snaps into the combat ready idle stance".

The report is kjk-report-20261210-063157 (zip `kjk-report-20261210-063157.zip`). It was taken on the Endar Spire (`end_m01aa`) at sim tick 38608.

What the report's files show:
- The log shows the Classic mode on from the start of the session at 06:04:32. The owner turned it off at 06:31:10.003. The owner turned it on again at 06:31:24.90 and off again at 06:31:26.71. The report was sent at 06:31:57.
- `rtwp.json` shows no Classic mode active, the rig `JaHybrid`, locomotion `JaDefault` and the `classic` controls preset. The player has 8 hit points, a short sword (`w_shortswrd_001`) drawn, and stands at [21.28, 120.11, 0.61] facing -173.3 degrees. The diagnostic also names the player's own clip as `g2r1` (KOTOR's ready stance for a one-handed melee weapon), looping.
- The screenshot shows the player's character from behind. The character stands upright and holds the short sword straight up in front of the body. Two dead Sith lie in the corridor.
- The settings show the Classic mode as the chosen combat mode and the Advanced saber rules. The player's stance set is `_humanoid_kotor`. F7 is bound both to "switch combat mode" and to "warp to leader".

#### 2. What we think the problem is

The switch from the Classic mode does not stop the roll or the roll attack in the simulation. I proved this by replaying the owner's own recording. Three other things made the move look broken. Two of them are proved. The third one is proved as a symptom, but its cause is not found.

##### 2.1 The simulation rolls and stabs after the switch (proved by a run)

I replayed the owner's recording (`flight-1.kjkf`) in the game view with `--profile profiles/classic-k1.toml`. `kjk sim replay` with the same profile matches all 643 checkpoints, so the replay is faithful. I dumped the game every 16 ticks from tick 35800 to tick 38576. The Classic mode turned off at about tick 35955.

After that tick the owner's own key presses made four forward rolls, and each roll ended in a roll stab.

| Roll starts (`BOTH_ROLL_F`) | Roll stab starts (`BOTH_ROLL_STAB`) | Stamina points before and after |
|---|---|---|
| tick 36424 | tick 36520 | 56, then 41 |
| tick 37096 | tick 37192 | 61, then 46 |
| tick 37656 | tick 37752 | 62, then 47 |
| tick 38424 | tick 38520 | 62, then 47 |

The fourth roll stab ends at the report's own spot, [21.28, 120.11] facing -173 degrees. The report was taken 88 ticks later, while that stab was still playing.

Between the third and fourth roll the owner turned the Classic mode on for 1.8 seconds (ticks 37832 to 38040) and off again. The roll after that worked too.

I also checked by runs that the roll and the roll stab work from the report's save in three cases:
- with the Classic mode absent,
- with it loaded and off,
- with it turned on and then off with F7.

They also work on Dantooine (`danm13`) with no mod at all.

##### 2.2 Two attempts were too slow to roll (proved by a run)

Two attempts in the replay did not roll.
- At tick 36776 the player pressed crouch while starting a run at 198 units per second.
- At ticks 36920 to 36968 the player pressed crouch while running backward at 160 units per second.

A roll needs at least 200 units per second (`from_speed_squared = 40000` in `data/rules/movement.toml`, lines 374–446). In both cases the character walked while crouched instead, and the upper body showed the guard stance (`BOTH_STAND2`). This is the documented rule and has nothing to do with the switch. To the player it looks like "it just snaps into the stance".

##### 2.3 The drawn roll stab looks like the guard stance in the owner's session (proved by screenshots, cause not found)

I took screenshots during the replay.
- At tick 38440 the body is drawn tumbling in the roll.
- At tick 38520, the first tick of the stab, the body is low with both arms out.
- At ticks 38536, 38552 and 38568 (133, 267 and 400 ms into a stab of about 933 ms) the body is drawn upright with the sword held straight up in front. This is the same pose the game draws for the standing guard at tick 38100. It is also the pose in the owner's screenshot.
- The first stab of the session (ticks 36552 and 36600) is drawn the same way.

In every fresh session I tried, the game draws the stab as a low thrust that rises out of the roll for at least the first 400 ms.
- I loaded the report's save with the Classic mode never on and used the owner's short sword. The body was still low 270 ms and 400 ms into the stab. It stood up between 400 and 530 ms. The camera angle in this run was different from the replay's.
- On Dantooine with two vibroblades, I compared two sessions. One never used the Classic mode. The other started in the Classic mode and turned it off with F7 after 60 ticks. The drawn stab was the same in both, frame by frame. It stayed the same when the weapons were drawn while the Classic mode was on.

So a plain switch does not break the drawn stab, but something in the owner's 27-minute session does. I could not test three differences:
- a single one-handed sword drawn during a fight in the Classic mode,
- the length of the Classic session,
- the view's per-character state built up over that session.

The dumps rule out one candidate. During the stab the player has no scripted acting, no KOTOR clip laid over the body (`acted` is empty) and no gait clip. So the drawn pose is not a KOTOR clip left playing from the Classic mode.

The view draws the player's pose from the sim's copy of the skeleton (`Fighter::pose`).
- The view reads it in `crates/game/src/cast.rs`, lines 1710–1760.
- The sim updates it in `crates/sim/src/world/sabers.rs`, lines 518–555, through `Posed::follow_with_rules` in `crates/sim/src/combat/saber/blades.rs`, lines 154–233.
- That function puts a stance set's sequence in place of `BOTH_STAND2` and blends between sequences.

If a blend or a swapped-in sequence lasted longer than its animation, the game would draw the guard over the stab. This comes from reading the code only. I did not prove it.

##### 2.4 The report's "g2r1" clip is a stale diagnostic (proved by a run and by the code)

`crates/game/src/rtwp_debug.rs`, lines 465–473, reports the player's own clip from `OdysseyAnimRuntime::selected_clip`.
- That map is filled only while the rig is `OdysseyNative` (`crates/session/src/odyssey_anim.rs`, lines 1694–1735, and `crates/game/src/cast.rs`, lines 4691–4695).
- Nothing clears it when the rig goes back to `JaHybrid` (`odyssey_anim.rs`, lines 1638–1665).

In the replay the own clip stayed `pause2` from tick 35955 and `g2r1` from tick 38056, through every later roll and stab. The body was not drawn with that clip. Only the diagnostic kept the old name.

The diagnostic's `locomotion` is also not read from the sim. `rtwp_debug.rs`, lines 438–445, prints `GroundNav` when a mode is active and `JaDefault` otherwise.

#### 3. How kjk's action combat should behave

These rules hold for kjk's action combat when the Classic mode was never on (`docs/COMBAT.md`, lines 1218–1243, 1694 and 1757).
- A character rolls forward when the player presses crouch while running forward. Three conditions apply. The legs must be in a run, the speed must be at least 200 units per second, and there must be 64 units of room ahead (`crates/sim/src/motion/mod.rs`, lines 1640–1680 and 1756–1775).
- The roll (`BOTH_ROLL_F`) lasts 1020 ms. A character running backward rolls backward instead.
- A character who keeps attack pressed during the last 250 ms of a forward roll does a roll stab (`BOTH_ROLL_STAB`) when the roll ends (`crates/sim/src/motion/saber.rs`, lines 386–404, and `data/rules/saber_moves.toml`, lines 309–316).
- Under the Advanced rules the roll stab uses about 15 points of the stamina meter. Swords use the same tables as lightsabers.
- The game draws JA's roll stab on the body. The body comes out of the roll low and thrusts up and forward. It stands into the guard near the end of the stab.
- None of this may depend on whether the Classic mode was on earlier in the session.

#### 4. How kjk should do it

The switch should reset each side to a clean state before the other side takes over, in both directions.

From the Classic mode to action combat:
- The view should clear `OdysseyAnimRuntime::selected` and any paired clip for every actor when the rig leaves `OdysseyNative`. The code for this goes in `OdysseyAnimRuntime::set_mode` in `crates/session/src/odyssey_anim.rs`, or in the rig-change branch in `crates/game/src/cast.rs`, lines 4424–4442.
- The diagnostic should report an own clip only while the rig is `OdysseyNative`.
- The diagnostic should read `locomotion` from the sim's active modes, not from whether a mode is on.
- `on_locomotion_mode_switch` in `crates/sim/src/world/ground_nav.rs`, lines 1641–1694, should set the legs and torso to the standing or guard animation. It should also clear their timers and the rolling flag (`motion_flags::ROLLING`). The first action-combat frame then starts from a known pose. The function gets both `Player` and `Fighting`, and it runs in both directions (`crates/sim/src/world/modes.rs`, lines 340–342).
- Once the cause in section 2.3 is found, its reset should happen at the same rig change. If the cause is the sim's skeleton copy, the game should drop `Posed` when the locomotion mode changes and set it again without a blend. `Posed::drop_played` in `blades.rs`, lines 241–247, already does this for stance sets.

From action combat to the Classic mode:
- A roll or roll stab in progress should end at the switch. In the replay the Classic mode came on at tick 37832 while the legs still played `BOTH_ROLL_STAB`. They kept playing it under `GroundNav` until about tick 37880.
- `on_locomotion_mode_switch` in `crates/sim/src/world/ground_nav.rs`, lines 1641–1694, runs on this switch too. It should end a roll or roll stab in progress, set the legs and torso to stand, clear their timers, and clear `motion_flags::ROLLING`, in both directions. `drop_combat_moves` (`crates/sim/src/world/modes.rs`, lines 355–381) already drops the roll stab's saber move, but it has no access to the legs and torso.

Tests:
- Extend `data/golden/g11_live_f7_mode_switch.toml`. After F7 turns the Classic mode off, check that the diagnostic shows no own clip. This check fails today and proves the fix for section 2.4. Also run forward, roll and roll stab, and check that the legs reach `BOTH_ROLL_F` and `BOTH_ROLL_STAB`. That part passes today and guards against a regression.
- Add a case that starts a forward roll, presses F7 during the roll, and checks that the legs are standing on the first Classic tick.
- Section 2.3 has no permanent test yet. First find a short scenario, committed to the repository, that reproduces the upright pose during the roll stab. Then turn it into a golden scenario that compares the drawn head and hand heights during `BOTH_ROLL_STAB` with a fresh session. The owner's recording can be used to search for the trigger, but not in a permanent test, because it is not in the repository.

#### Other state the switch may leave behind (not reported)

- The diagnostic's own clip and locomotion stay stale after the switch (section 2.4).
- `on_locomotion_mode_switch` does not reset the legs and torso animations, their timers or the rolling flag.
- The `game.combat_mode` setting stays on the Classic mode after F7 turns it off. A load or a new session turns the Classic mode back on.
- F7 is bound both to "switch combat mode" and to "warp to leader" in the owner's settings.
- The weapon stays drawn and the fighter's target stays set when the Classic mode turns off.
- The active combat exchanges are cleared only when the combat module changes.
- The mod's stored values and components stay in the world while the mod is off.

#### Notes on these runs

- Early runs, before `KJK_HOME` pointed to a scratch folder, wrote `played.json` in the owner's own kjk saves folder. That file only records the last game played, for the main menu's figure. It was later written again by another run or session.
- The runs wrote folders under `kjk-artifacts/runs`, which git ignores.
  - The replay with screenshots is in `20261210-065506-74515`.
  - The Dantooine runs are in `20261210-070616-86384` (Classic on, then off), `20261210-070620-86412` (Classic never on) and `20261210-071023-90340` (weapons drawn in the Classic mode).
  - The run from the report's save is in `20261210-070437-83935`.

## Edge of Darkness reports (13 December 2026)

The mod author of KotOR IV: Edge of Darkness (EoD) sent two in-game bug reports from kjk v0.25.0 on Windows, in the Discord thread about the mod. Both come from module 091EBO, EoD's Ebon Hawk. EoD is a TSL mod, so both causes were checked in the Mac TSL binary, which keeps its symbol names. These two fixes are made on branch `fix/eod-hawk-dialogs-upcrystals`.

### E1. Two conversations on the Ebon Hawk never start (kjk-report-20261213-204922)

#### 1. Reported problem

The player talks to Darth Tyrus, an NPC with a Sith head, and nothing happens. His conversation `dtyrus.dlg` should start. The mod author says that a second NPC on the Hawk has the same problem.

#### 2. What we think the problem is

Darth Tyrus is placed from EoD's `dtyrus.utc`. It is a copy of Kreia's template, with tag `dtyrus`, conversation `dtyrus` and TSL's own `k_hen_kreiadlg` as its dialogue script. That script checks whether `GetModuleName()` is "003EBO" and the global `262TEL_Escape_Telos` is 0. If both are true, it starts Kreia's conversation `003Kreia`. Otherwise it starts the creature's own conversation.

EoD's module 091EBO reuses 003EBO's `module.ifo`. Its `Mod_Name` is talk table line 75791, which reads "003EBO". kjk's `GetModuleName` answered with `Mod_Name` in both games (`crates/sim/src/script/engine.rs`). So the script took the Kreia branch, and `003kreia.dlg` does not exist in 091EBO, so nothing started. EoD never sets `262TEL_Escape_Telos` before this point.

The second NPC is Titus (`titus.utc`, tag `Atton`). His dialogue script is TSL's own `k_hen_attondlg`, which has the same check and asks for `003Atton` instead.

The same cause explains the 13 December report of a player stuck on the Ravager after the Nihilus scene (TSLRCM traveled to a module the script built from `GetModuleName`).

#### 3. How the original game does it

- K1's `GetModuleName` answers with the module's localized `Mod_Name`. K1's `GetModuleFileName` answers with the module's resref.
- TSL's `GetModuleName` asks `CServerExoApp::GetModuleName`, which reads the module name kept in the server info object. `CSWSModule::LoadModuleStart` sets that name from its own argument, which is the file name the module was loaded by. So TSL's routine answers with the file name, here "091EBO", and the script starts `dtyrus.dlg`.
- TSL's script engine compares strings without regard to case (`CExoString::CompareNoCase`), as kjk's does.

#### 4. How kjk does it now

`GetModuleName` answers with the module's file name in TSL and with `Mod_Name` in K1. kjk keeps the file name in lower case, which makes no difference to a comparison. The probe `module_name_by_game` in the "mod routines" group runs a module whose IFO names another module, in each game.

### E2. The workbench lists only some of EoD's lightsaber hilts (kjk-report-20261213-205242)

#### 1. Reported problem

The player opens the workbench with DupliSaber hilts in the inventory. The mod author says that the hilt list is shorter than EoD's `upcrystals.2da` allows, as if kjk does not read the whole table.

#### 2. What we think the problem is

kjk reads all 469 rows of EoD's `upcrystals.2da`. A console in EoD's DupliSaber adds hilt items to the player's inventory. Each hilt has a row whose three columns (`shortmdlvar`, `longmdlvar`, `doublemdlvar`) all name the same lightsaber. That lightsaber may be short, regular or double-bladed.

kjk's `Catalog::recolour` (`crates/sim/src/inventory.rs`) looked for a template in the crystal's row with the same base item as the lightsaber on the bench. A hilt that makes a lightsaber of another kind never matched, so the workbench never listed it and a fit was refused.

#### 3. How the original game does it

K1 (`CSWGuiUpgrade::OnSlotSelected` and `OnUpgradeSelected` in the decompilation) and TSL (the same functions in the Mac binary) work the same way:
- The colour slot lists every colour crystal in the party's inventory that has an `upcrystals.2da` row, except the one already fitted. Neither game checks what the row's columns name.
- A fit picks the column by the bench lightsaber's base item `itemtype`. Type 39 picks `doublemdlvar`, 40 picks `shortmdlvar` and 41 picks `longmdlvar`. The game makes the item that column names and moves the upgrades across. It does not check the new item's base item.
- TSL's `CSWGuiUpgradeItemSelect::FinishUpgrading` then checks with `CSWSCreature::CanEquipItem` whether the wearer may still equip the new item in its slot. If not, the item goes into the party's inventory.

#### 4. How kjk does it now

- `ItemFacts::hilt` tells the three kinds apart by the base item's `weaponwield` and `weaponsize`, which match `itemtype` 39, 40 and 41 in both games' `baseitems.2da`. Only items with those item types count as lightsabers.
- A crystal's templates keep their column's place, with an empty string for a blank column.
- `Catalog::recolour` returns the template in the column for the lightsaber's kind, with no check of its base item. The workbench lists every carried crystal for which it returns a template other than the lightsaber's own.
- If the new lightsaber is of another base item and its wearer may no longer hold it in that hand, it goes back to the party. A new main hand lightsaber that the off hand's weapon no longer goes with sends that weapon back to the party, as an equip does. The original's own `CanEquipItem` check was not traced further, so this second part follows kjk's equip rules.
- The probes `hilt_makes_double_in_main_hand` and `hilt_double_leaves_off_hand` in the item uses group cover both hands.

## Talents that a creature uses on itself (V1)

This section covers one problem, V1. The work on importing original K1 saves
found it on 13 December 2026. The fix is made on the branch
`fix/ai-self-talent-without-target`. The line numbers in this section are
from that branch.

### V1. The Jedi of the end_cut04 duel never uses its medpac after an imported save

#### 1. Reported problem

A worker on the importer took the owner's K1 save on the Endar Spire (the
save "TEST", module end_m01aa), imported it into kjk and played the
project's Endar Spire route from the bunk room, headless. The route met 21 of
its 22 goals. It blocked at the `talk` that plays the conversation
`end_cut04`, in which a Jedi duels a Sith Apprentice. The conversation stayed
paused at entry 2 for 94 seconds, until the goal ran out of time.

The game's data for this moment:
- The Jedi is `n_sithappren002` with the tag `end_jedi01`. The Sith
  Apprentice, called the dark Jedi below, is `n_sithappren001` with the tag
  `end_darkjedi01`. Section R19 describes both templates.
- Entry 2 of `end_cut04` runs `k_pend_cut19`. That script pauses the
  conversation, waits 3 seconds, and then lets the dark Jedi drop below 1 hit
  point (`SetMinOneHP` with FALSE). It does not resume the conversation.
- The dark Jedi's death script is `k_pend_cut21`. It makes the scene object
  `end_jedicut` resume the conversation.
- So the conversation waits at entry 2 until the dark Jedi dies. The player
  and Trask stand in the next room, so only the Jedi fights the dark Jedi.

In the original save the Jedi has 1 of its 8 hit points, and the import keeps
that. In a new game the Jedi has all 8 hit points when it first decides what
to do.

#### 2. What we think the problem is

kjk leaves the Jedi's medpac to its own chooser, and the chooser never
chooses for a creature that fights no one. A run proved this (see the trace
below).

**How kjk handles the script's choice.**
- The Jedi's AI scripts are the generic ones (`k_def_combend01`,
  `k_def_attacked01`, `k_def_damage01`). At 1 hit point they pick an
  Advanced Med Pack (`spells.2da` row 65) and use it on the Jedi itself with
  `ActionUseTalentOnObject`.
- For a creature outside the party, kjk drops a Force power or an item that a
  generic combat script queues, and leaves it to kjk's own chooser
  (`leaves_talent_to_chooser`, `crates/sim/src/script/engine.rs` 1955-1989).
  This was true whatever the talent's target was.
- kjk's chooser runs only for a fighter whose mind is engaged with a target
  (`chooses`, `crates/sim/src/world/minds.rs` 2290-2294). The mind is engaged
  only while it has a fight target (`minds.rs` 1522-1527).
- A creature whose AI scripts run gets a fight target only from its scripts.
  That is an attack or a hostile talent the script queued, or the target the
  creature kept while its fight goes on (`minds.rs` 1254-1310). A talent used
  on the creature itself names no foe, so it never gives the creature a
  target.

**Why only the imported save stalls.**
- In a new game the Jedi's first decision, at 8 of 8 hit points, is an attack
  on the dark Jedi. From then on the Jedi has a fight target, and the chooser
  can use the medpac for it later.
- After the import the Jedi's first decision, at 1 of 8 hit points, is the
  medpac. kjk drops it. The Jedi does not attack, so it never gets a fight
  target, and the chooser never runs for it. Every round its scripts pick the
  medpac again. The dark Jedi never dies, and the conversation never resumes.

**The trace.** On 13 December 2026 the owner's save was imported again with
the importer of phase 4b, which has no fix, and the same route was played
headless. A temporary line in `minds.rs`, never committed, printed the
chooser's inputs for the Jedi on every look, five times a second.
- The route met 21 of its 22 goals and blocked at the same `talk`, with
  `end_cut04` paused at entry 2.
- The Jedi was looked at 936 times in 195 seconds. Each time, its mind's task
  was Idle, it had no fight target and no intent from a script, and it had 1
  hit point. The chooser never ran for it.
- The choice log (`KJK_CHOICE_LOG=1`) showed the Jedi's scripts leaving the
  Advanced Med Pack to the chooser about every 3 seconds, from
  `k_def_combend01`, `k_def_attacked01` and `k_def_damage01`. It showed no
  choice made for the Jedi.

#### 3. How the original game does it

**Confirmed.** In the original, a script's talent on an object goes straight
into the user's action queue. Nothing checks the user's combat target.
- The script command (`CSWVirtualMachineCommands::ExecuteCommandActionUseTalent`,
  `matching/src/b/vm_commands_action.cpp`) takes the talent and the target
  off the script's stack. It hands both to the creature's routine that adds
  the talent's actions (`CSWSCreature::AddUseTalentOnObjectActions`,
  `matching/src/a/sws_creature3.cpp`, NONMATCH).
- That routine checks two things only. The target must be a creature, and the
  user must take commands (the Commandable flag that the creature reads from
  its template).
- For a Force power or an item's spell, the routine first looks for an item
  in the user's own inventory that casts it. If it finds one, it uses that
  item on the target (`CSWSCreature::UseItem`,
  `matching/src/a/sws_creature_use_item_s11.cpp`, NONMATCH). Otherwise it
  adds the actions that cast the power.
- `UseItem` checks that the user can use the item, that the item's property
  casts a spell, and that the property has a use left. It then adds the
  actions that cast the item's spell at the target.
- Neither routine reads the user's attack target or whether it is in combat.

So the original's Jedi uses its Advanced Med Pack on itself in the first
round. With its hit points back, its scripts then attack the dark Jedi, as
they do in a new game.

The original has no chooser of its own. Its creatures do what their AI
scripts pick. The decompilation covers K1 only, so the TSL behaviour is
unchecked. kjk applies the fix to both games.

#### 4. How kjk should do it

The fix belongs where kjk decides whether the script or its own chooser picks
a talent, `leaves_talent_to_chooser`.

**The fix (made).**
- A creature outside the party keeps a Force power or an item that its own AI
  uses on the creature itself, while the creature has no fight target. kjk
  then queues it, as K1 does (`engine.rs` 1985). The minds use a kept item
  through the item, as they already do for a boss's own talent (`minds.rs`
  2190, and `crates/sim/src/world/scripts.rs` 1353).
- "Used on the creature itself" means `ActionUseTalentOnObject` with the
  creature as its target (`engine.rs` 3089). `ActionUseTalentAtLocation` is
  not included, because kjk uses such a talent at whom the creature fights.
- A feat is not included. The chooser's feat lines are attacks, and a feat
  used on the creature itself is already turned into an attack on whom it
  fights.
- While the creature has a fight target, the chooser still chooses its powers
  and items, as before. The chooser uses a medpac for a hurt creature that
  fights someone.
- A party member is not changed. The approved test `companion_talents`
  expects a droid companion to drop the energy shield that its own AI uses on
  itself, because the engine chooses a party member's powers and items. A
  companion that fights no one also never reaches the chooser, so the same
  question applies to it. That is a decision for the owner.

**What the fix does not cover.** A generic combat script of a creature with
no fight target can also use a power on another creature, for example a heal
on an ally or a power on a foe. kjk still drops such a talent, and the
chooser still does not run for the creature. This fix does not change that,
because it is not the cause of this stall.

**The tests.** The probe group "enemy talents" (`kjk sim probes --only
"enemy talents"`, `crates/sim_probes/src/world/companion_talent_probes.rs`) has a
new case, `generic_medpac_used_without_a_target`. A hurt enemy with no fight
target runs a generic combat script that uses a medpac on the enemy itself.
The enemy carries 3 medpacs of its own and ends the case with 2. The case
`generic_medpac_dropped` now gives the enemy a fight target, the player, and
still expects the medpac to be dropped and all 3 medpacs kept.

**What changes in a new game.** A creature outside the party that fights no
one now uses the medpac or the Force power that its generic combat script
uses on itself. Before the fix it did nothing with it. This happens when the
creature's combat script runs before the creature has attacked anyone, for
example when another creature attacks or damages it first.

**Checks run on 13 December 2026.** Every run was headless.
- With the fix, the probe group "enemy talents" passed 15 of 15 probes.
- Without the fix, the new probe failed. The enemy queued no talent and kept
  all 3 of its medpacs.
- The trace in part 2 was run on the importer of phase 4b without the fix.

**Checks run on Colab on 13 December 2026.** The base was commit 396b2c1f3,
the commit the branch starts from. Every run was headless.
- The golden runs passed 25 of 25 on the branch and 25 of 25 on the base.
- On the base, the K1 hybrid chain met all 29 routes. The TSL hybrid chain
  met 65 of 68 routes. It blocked in `malachor_remote` at the exit
  `TO_902MAL`, and the 2 routes after it were skipped.
- On the branch with only the medpac fix, the K1 hybrid chain blocked in
  `taris_sith_base`. Enemies now used their medpacs, so the fights went
  differently, and the branch fought 11 fights in the Sith base where the
  base fought 10. The
  hybrid harness switches between the classic and the action mode at each
  fight, so the branch walked out of the elevator in the classic mode. That
  walk swung for good between a wall west of the elevator and its corner. The
  walk stalled against the wall and stepped to the right, reached its corner,
  and counted its stalls afresh. The side of a sidestep is read from that
  count, so the rest of the sidestep turned to the left and took the body
  0.9 m back east along the wall.
- A walk now ends its sidestep when it reaches its corner
  (`crates/sim/src/walk.rs`). The scene probe `sidestep_ends_at_the_corner`
  checks it. The probe fails without the change, with the walk stepping to
  the left at the corner.
- With both changes, the K1 hybrid chain met all 29 routes, the same as the
  base. The TSL hybrid chain met 65 of 68 routes, also the same as the base.
  It blocked in `malachor_remote`, but at an earlier goal than the base. The
  goal was a walk to (146, -95), and a storm beast kept the party in combat
  there. Replayed alone
  from the branch's own checkpoint, the route blocks at the same goal with
  both changes, with the medpac fix only, and with neither change. So the
  earlier block comes from the state the chain reaches before Malachor, not
  from the route itself.
- Without the walker change, the TSL hybrid chain also blocked in
  `nar_shaddaa_goto`. The trigger by Goto's hub starts its conversation only
  when T3-M4 or Mira stands near the Exile, and both were 13 m to 23 m behind.
  With the walker change, that route met all 144 of its goals.

## Star Forge report (15 December 2026)

The owner sent one in-game bug report, kjk-report-20261215-195410, from kjk
v0.26.0-rc.1 (commit 9686306e8) on macOS. It comes from K1's module
`sta_m45ad`, the Star Forge room where Malak drains the captive Jedi. The owner
played the Classic mode and used kjk's sandbox, which starts the module
without its creatures, so Malak was not there. With the report the owner
described three more problems from the same session. The fixes are made on
branch `fix/classic-report-2026-12-15`. Report replays on Colab diverge at
tick 0 unless the module's creatures are stripped as the sandbox does,
because Colab's K1 install has another data hash than the owner's.

### S1. The attack hits one captive Jedi and another one dies

#### 1. Reported problem

The note in the report: "when i in rtwp mode clicked attack it ran to another
captive jedi but then it didnt kill that one it killed my target on the other
side of the level?"

The owner's words later: "I went up to one captive Jedi, but it showed the
reticle on another, far, far away. I just pressed the attack button, and it
attacked the one I was close to, not the one I was targeting. The one I was
targeting, far away, was the one that died. It looked very weird."

The captive Jedi are placeables named "Captive Jedi", one in each stasis
pod. In the report's flight recording, these things happened:
- At the first tick, the Classic selection chose the pod `sta_plc_captive1`
  by itself. It was 19.6 m away and outside the player's view cone, and its
  reticle was blue, the colour of a friendly object.
- The player stood beside that pod and clicked it eight times. Nothing
  happened.
- The player walked to the pods `sta_plc_captive4` and `sta_plc_captive2` on
  the other side of the room and pressed the attack button. `sta_plc_captive1`
  was still selected. The character turned, ran 12 m back to it and struck
  it from 3.9 m away.
- On screen, the struck pod stayed as it was, and the pod
  `sta_plc_captive2` on the far side of the room slumped dead.

#### 2. What we think the problem is

- **The pods were shown one place off.** The sandbox stage
  (`Stage::without_creatures` in `crates/game/src/stage.rs`) deleted the
  module's creatures from `ModuleData::placements`. A placement's number is
  also its number in the collision level, the scene's models and the
  placeable effects. Malak is placement 0 of `sta_m45ad`, so every other
  object in the sim moved down by one. `sta_plc_captive1` (placement 30)
  became sim object 29, and the client drew sim object 29 with the model of
  placement 29, which is `sta_plc_captive2`. So the reticle of
  `sta_plc_captive1` was drawn on `sta_plc_captive2`, and the open animation
  that the attack script started on `sta_plc_captive1` played on
  `sta_plc_captive2`. The sim itself always used one target.
- **The selection chose a hostile placeable by itself.** `classic_select` in
  `crates/session/src/view_rig.rs` selected any hostile object that came
  into sight, including placeables.
- **A hostile placeable was not marked as hostile.** `build_frame_world` in
  `crates/game/src/view_mods.rs` set the hostile and targetable flags only
  for creatures. So the reticle was blue, and a click on the selected pod
  did not attack it (`handle_pointer` in
  `crates/game_rtwp_hud/src/controls.rs` checked for a creature).
- **The attack range for objects was wrong.** A melee attack on a door or a
  placeable used the weapon's reach, measured from the object's action point,
  so the character swung from 3.9 m. The approach to a door was capped at
  0.8 m to make up for it.
- **Old walk goals survived.** A cancelled, cleared or replaced Classic action
  could leave the walk flag (`flags::NAV`) set, so a new attack did not walk
  to its new target until the old walk ended.

#### 3. How the original game does it

- The attack script `k_psta_atkplace` runs on the pod that is hit. It runs
  once per pod. It makes the pod neutral, destroys the nearest
  `sta_malak_drain`, and plays the open animation on that same pod. On the
  model `PLC_EndCorps`, `close2open` switches off the stasis beam and drops
  the Jedi onto the base of the pod, and `open` shows the Jedi lying dead.
- `CClientExoAppInternal::DoPassiveSelection`
  (`src/units/1414/8c28d7f93b-selection.cpp`) selects a hostile creature that
  comes into sight, and a detected hostile mine that comes into sight. Each
  has its own 10-second timer. It never selects a placeable by itself.
- `CSWCPlaceable::GetIsHostile`
  (`matching/src/k/sw_c_placeable_door_lifecycle.cpp`) tells the client that
  a placeable is hostile. A click on the selected hostile object attacks it
  (`CClientExoAppInternal::HandleMouseClickInWorld`,
  `matching/src/n/client_input_mouse_click.cpp`).
- For a door or a placeable, `CSWSCreature::GetUseRange`
  (`src/units/1429/6476b707d3-w5_open_door.cpp`) is the attacker's personal
  space plus 0.75 m, measured to the object's nearest action point.
  `CSWSCreature::AIActionPhysicalAttacks`
  (`src/units/1669/bb1644ce9e-claude_combat_attack.cpp`) walks to that
  distance, and a standing attacker may swing from up to 0.5 m farther
  (`MaxAttackRange`). There is no other cap. The same target id drives the
  walk, the facing, the range check and the attack.
- The `preciseuse` range of 0.1 m applies to no placeable in K1 or TSL, and
  to doors only when they are locked and used, not when they are attacked.

#### 4. How kjk does it now

- `Level::without_creatures` skips the creatures when the module is
  installed (`install::anew`), and `ModuleData::placements` keeps every
  placement. Every door, placeable and trigger keeps its own number in the
  sim, the collision level, the scene and its effects. GPU pictures of the
  sandbox show that hitting `sta_plc_captive1` now drops that pod's Jedi
  dead, and that the other seven pods stay as they were.
- The Classic selection selects a hostile creature or a detected hostile mine
  that comes into sight, each with its own 10-second timer, and never a
  placeable.
- A hostile placeable has the hostile and targetable view flags. Its reticle
  is red, and a click on it while it is selected attacks it.
- A melee attack on a door or a placeable walks to the attacker's personal
  space plus 0.75 m from the nearest action point, measured from the
  attacker's soles, and a standing attacker swings from up to 0.5 m farther
  (`rtwp.rounds.object_melee_standing_extra_m`). The 0.8 m cap is gone.
- A cancelled, cleared, replaced or invalid Classic action stops the old walk
  and clears its walk and Force Jump flags.
- A walk to use an object no longer changes the Classic selection.
- Only stages without creatures (the sandbox) change. A normal module
  installs as before.

### S2. The character stays in the fighting stance after a switch to the Classic mode

#### 1. Reported problem

The owner's words: "If I go into the Jedi Academy mode, punch out of
combat, and then switch to the turn-based mode, I get stuck in combat. What
I mean is, in a combat stance, to be specific. My character is just
standing in a fighting stance, and nothing is disabling it, basically."

The report shows the same state. When F12 was pressed, the Classic round and
the sim both said that the party was out of combat. The player character
still looped `g2r1`, the lightsaber ready stance, and its lightsaber was
drawn and lit.

#### 2. What we think the problem is

The view adds the hold `sim::holds::KEEP_OUT` to every seat command, in both
modes (`crates/game/src/play_view.rs`). That hold keeps a weapon out after a
fight in the real-time mode. `strip_command` in `crates/sim/src/world/modes.rs`
strips the real-time holds while a mode replaces combat actions, but it did
not strip `KEEP_OUT` or `LOWERED`. So on every Classic step in which a
character's combat timer ran, `move_actors` changed its sheath from
`Sheath::Fight` to `Sheath::Drawn`. From then on, `Fighter::weapon_away` was
false for good. The blade stayed lit, the animation code kept the ready
stance, and the Classic mode ignores the holster key, so the player could
not end it. An ordinary Classic fight did this too, and the report's save
was in that state.

A switch into the Classic mode also left the real-time weapon timer
(`saber.out_until`), the out-of-combat attack timer from a real-time punch
or shot (`combat_until`) and the client's low-ready stance in place.

#### 3. How the original game does it

- `CSWSCreature::SetCombatState` (`matching/src/a/sws_creature_combat_state.cpp`)
  turns a creature's combat state on with an 8000 ms timer. Turning it off
  clears the attack target, the round's attacks and actions, and the
  current combat round, and tells the client.
- `CSWSCreature::AIUpdate` (`src/units/0104/70cb3c1c31-creature_ai.cpp`)
  counts the timer down and turns the combat state off at 0.
  `CSWSCreature::CancelCombat` (`matching/src/a/sws_creature_combat_utilities.cpp`)
  turns it off at once.
- `CSWCCreature::SetCombatState` (`matching/src/c/sw_c_creature_combat_state_s11.cpp`)
  powers the hand items on and off with the combat state. That is when a
  lightsaber blade lights and goes out.
- `CSWCCreature::AnimationUpdate` (`matching/src/c/sw_c_creature_s7.cpp`) and
  `CSWSCreature::GetPauseReadyAnimation` (`matching/src/a/sws_creature.cpp`)
  play the ready stance in combat and the normal pause animation out of it.
- K1 has no way to keep a weapon drawn by hand.

#### 4. How kjk does it now

- `strip_command` strips `KEEP_OUT` and `LOWERED` while a mode replaces
  combat actions, also while a cutscene fight holds the world.
- In the Classic mode, `move_actors` ignores the holster key and does not let
  Stealth Mode draw the weapon by hand. On a running Classic step outside
  the party's restrict mode, a sheath of `Drawn`, `Holstered` or `Holstering`
  goes back to `Fight`. That also mends older saves.
- A switch into the Classic mode clears `saber.out_until`, ends an
  out-of-combat attack timer, turns off the client's low-ready stance, and
  sets each living character's blade to match its combat state at once.
- The Classic mode keeps a carried-over target only if it is a valid attack
  target, and a player's cancelled target is cleared when its combat timer
  ends. The real-time mode drops a target carried over from the Classic mode
  once that creature dies.
- Headless runs on Colab checked a switch after a punch, after a lightsaber
  swing, in the middle of a fight, from the low-ready stance, a plain Classic
  fight, and the report's save. In each case the character went back to its
  pause animation with its blade off, either at the switch or when the
  8-second timer ended.

### S3. Medpacs and stims take effect at once

#### 1. Reported problem

The owner's words: "I think there might be some timing issues with using
medkits and stims. It seems to instantly apply, even though I think it should
maybe be applied at the end of the animation, maybe even at the end of the
turn. You should probably check the decomp and the original logic for how
it's timed so it's correct, but we want it to be when the medkit hits, when
the animation finishes, that moment, or when the hand hits the thigh or
whatever."

#### 2. What we think the problem is

`trigger_consumable` in `crates/combat_rtwp/src/rounds.rs` sent one
`UseConsumable` command when the round started. `exec_use_consumable` in
`crates/sim/src/world/sim_v7.rs` then used up the item, ran its impact script
and started the animation in the same tick. A use from the inventory screen
went through the same path and played the animation, which the original
does not do. The animation code also played `inject` for every item, kept the
weapons in the hands, and never started the stim effect in the Classic mode.

#### 3. How the original game does it

- `CSWSCreature::UseItem` (`matching/src/a/sws_creature_use_item_s11.cpp`)
  queues the item's spell, and `CSWSCreature::AIActionItemCastSpell`
  (`src/units/1677/1903a94415-claude_combat_spell.cpp`) runs it.
- That action does not wait for an event in the model. It chooses a fixed
  duration and a fixed moment by the item's base item type. For medpacs,
  stims and the like, the duration is 1500 ms and the moment is 750 ms. For
  energy shields, the duration is 1000 ms and the moment is 600 ms.
- At that moment it runs the spell's impact and uses up one charge of the
  item. Before it, the action fails without using the item if the user dies,
  is incapacitated or loses the item.
- `animations.2da` marks `inject` with `hideequippeditems = 1`, so the
  weapons are hidden while it plays. `activate`, `throwgren` and `throwgren1`
  keep them.
- A use from the inventory screen goes to `CSWSCreature::InstantUseItem`
  (`matching/src/a/sws_creature.cpp`). It works once per round, uses up the
  item at once and plays no animation.
- When a medpac is used on another creature, the original plays the
  animation on that target creature, not on the user.

#### 4. How kjk does it now

- The Classic mode stages an action bar item in `ActorState::pending_item`.
  It plays `inject` for 1500 ms with the weapons hidden, and it uses up the
  item and runs the script at 750 ms. An energy shield plays `activate` for
  1000 ms and takes effect at 600 ms. The times are rules in
  `data/rules/rtwp.toml`.
- A move, death, incapacitation or conversation before that moment cancels
  the use, and the item is not used up.
- A use from the inventory screen takes effect at once, once per round, with
  no animation.
- The stim effect starts at the moment of use.
- Open: kjk still plays the animation on the user when a medpac is used on
  another party member.
- Open: the real-time mode heals at 640 ms (`items.using.impact_ms`), when the
  hand touches the thigh. The Classic mode keeps the original's 750 ms.

### S4. The grenade throw animation does not play through

#### 1. Reported problem

The owner's words: "I think grenades might still be a bit bugged. I was
trying to throw a grenade, and I don't think the animation played through
properly."

#### 2. What we think the problem is

- In a build with both combat modes, `Stage::CombatBolts` ran only while the
  real-time mode's combat actions ran (`build_schedule` in
  `crates/sim/src/world/state.rs`). So in the Classic mode, a thrown grenade
  was never moved. It fell through the floor and never exploded. A build
  without the real-time mode already ran the stage in the Classic mode.
- The `throwgren` clip has a transition time of 1.0 s in its model, and the
  clip is 1.5 s long. The paired animation used that time to fade in, so the
  clip never reached full weight.
- At the release, the real-time `acting::Throw` overlay started a second
  `throwgren` on top of the first one and hid the weapons for 700 ms.
- kjk always played `throwgren`, released at 900 ms, used up the grenade when
  the throw began, and let a hit on the thrower cut the throw.

#### 3. How the original game does it

`CSWSCreature::AIActionItemCastSpell` (the same function as in S3) times a
grenade by the distance to the target.
- Closer than 10 m, it plays `throwgren1` and releases the grenade at 700 ms.
- From 10 m on, it plays `throwgren` and releases it at 800 ms.
- Both throws last 1500 ms. The grenade is used up at the release.
- `spells.2da` gives the frag grenade range `L`, which `ranges.2da` makes
  28 m.
- `CSWSObject::CalculateLastSpellProjectileTime`
  (`matching/src/i/sws_object_spell.cpp`) gives the flight time, and the
  impact script `k_sup_grenade` runs when the grenade lands.

#### 4. How kjk does it now

- `Stage::CombatBolts` runs in every combat mode, so a Classic grenade flies,
  explodes and runs its script.
- The Classic mode plays `throwgren1` with a release at 700 ms under 10 m, and
  `throwgren` with a release at 800 ms from 10 m on. The grenade is used up
  at the release and flies at the original's speed for its distance.
  Grenades have the original's 28 m range.
- A paired exchange fades in over at most 0.25 s. The real-time throw overlay
  does not run in the Odyssey animation, and the thrower's own throw or item
  use comes before a hit reaction.
- The approved test `built_schedule_matches_stages` now expects
  `combat.bolts` outside the real-time combat set.

## Doors that stay shut after they open (GitHub #1259, 18 December 2026)

A player sent one in-game bug report, kjk-report-20261216-200423, from kjk
v0.26.0-rc.1 (commit 9686306e8) on Windows. It comes from K1's module
`manm28ac`, the Hrakert Rift station under Manaan's sea. The fix is made on
branch `fix/manaan-doors`.

### M1. The underwater facility's doors block the player for seconds

#### 1. Reported problem

The note in the report: "Doors in the underwater facility on Manaan take a
few seconds to be able to walk through after opening them". The screenshot
shows the door `man28ac_door01` 1.5 m ahead of the player. It already looks
open, and its menu offers Close.

#### 2. What we think the problem is

- Since PR #1056, an opening door keeps its closed collision and line of
  sight for 75% of its `opening1` clip. That 75% was kjk's own guess, a rule
  named `interaction.using.door_clear_fraction`.
- The facility doors are generic door 13 (`genericdoors.2da`), whose model is
  `dor_lma01`. Its `opening1` clip is 4.1 s long, so the door blocked for
  about 3.1 s. The door's leaf is out of the way after about 0.7 s, so the
  player ran into an empty doorway for more than 2 s.
- A headless run of origin/main from the reporter's spot showed it. The
  player held forward 0.4 s after the open, and moved only about 3.3 s after
  the open.

#### 3. How the original game does it

- `CSWSDoor::OpenDoor` (`matching/src/f/door_s8.cpp`) calls
  `CSWSDoor::SetOpenState` with its second argument set. That sets only the
  door's next state (offset 0x2CD), not its current state (offset 0x2CC). The
  door's walkmesh and the area's door state follow the current state.
- `CSWSDoor::MoveToNextOpenState` (`matching/src/f/door_trigger.cpp`) makes
  the next state current and tells the area through
  `CSWSAreaGlue::SetDoorState`.
- The only caller is the client door's model event callback
  (`matching/src/k/sw_c_placeable_door_update.cpp`), which `CSWCDoor::LoadModel`
  registers for every event of the door's model
  (`matching/src/k/sw_c_door_model.cpp`). It acts on an event named `door`,
  or on an event named `done` followed by `opening` or `closing`, in any
  case.
- The animation code sends `done` followed by a clip's name when the clip's
  run ends (`src/units/0677/f91ea45a7d-anim_hierarchy.cpp`). Door clips play
  with no blend time, so that event comes one frame after the clip ends.
- So a door becomes passable at its opening clip's `door` event, or at the
  end of the clip when it has none. `dor_lma01`'s `door` event is at 0.9 s.
  K1 has 53 models with an `opening1` clip, and 11 of them have a `door`
  event in it.
- TSL does the same. Its Mac binary's `MoveNextDoorState` checks `door`,
  `done`, `opening` and `closing` and calls
  `CSWSDoor::MoveToNextOpenState`.

#### 4. How kjk does it now

- `session::door_open_ms` sets each door's `open_ms` to the time of its
  `opening1` clip's first `door` (or `done…opening`/`done…closing`) event, or
  to the clip's length when it has none.
- `ObjectState::blocking_opening` blocks for all of `open_ms`, and the rule
  `interaction.using.door_clear_fraction` is gone.
- The Manaan facility doors now let a body through 0.9 s after they start to
  open, as in K1. Doors with no `door` event now block for their whole
  opening clip, as in K1, instead of 75% of it. A 1 s door blocks 1.0 s
  instead of 0.75 s.
- K1 also keeps an opened door's open walkmesh while it closes, until its
  closing clip ends. kjk makes a closing door solid at once. That difference
  is not part of this fix.
- The approved tests `door_opens_at_its_door_event` and
  `manaan_facility_doors_open_at_their_door_event` and the probe
  `door_opening_blocks_until_clear` check it.

## Force powers that push their targets back (23 December 2026)

An agent that tested the Classic mode saw that Force Push hurts its target but
does not move it. The fix is made on branch `fix/classic-force-push`. This
section covers both games. K1 was read in the decompilation, and TSL was read
in the disassembly of its Mac binary. Both games do the same unless a line
says otherwise.

### P1. Force Push does not move its target, and area powers miss

#### 1. Reported problem

- In the Classic mode, Force Push deals its damage and stuns, but the target
  stays where it stands.
- Force Storm hurt neither of two troopers in one run.
- Force Whirlwind and Force Wave were suspected of the same two faults.

#### 2. What we think the problem is

There are four causes. The fourth one is only in the picture.

- **The script's push was switched off.** kjk's real-time combat pushes a
  power's targets back itself, before the power's script runs. The script
  engine therefore ignored `EffectForcePushed` inside every cast. The Classic
  mode does not push them itself, so nobody was pushed.
- **The script found only the aimed target.** For the same reason, a cast's
  script got the creatures that the real-time delivery had caught, and not
  the creatures in the shape that it asks for. A Classic cast named only the
  creature that the caster aimed at. A Jedi who casts Force Wave or Force
  Storm aims at itself, so the script found the Jedi alone and hurt nobody.
- **Classic movement dropped the push.** The Classic mode's ground movement
  puts a creature where its walk takes it and ignores any speed that a push
  adds. A push from a scene's script, outside any cast, was lost for this
  reason.
- **The fall was not drawn.** The Classic mode's animations asked for a clip
  named `kdbck` when a character is knocked down. Neither game has a clip
  with that name. A character that was knocked down therefore stood on its
  feet with its head down.

#### 3. How the original game does it

**The push.** K1's push starts in `CSWSEffectListHandler::OnApplyForcePush`
(`matching/src/a/effect_list_handler7.cpp`). The script commands are
`ExecuteCommandEffectForcePushed` and
`ExecuteCommandEffectForcePushTargeted`
(`matching/src/b/vm_commands_effect.cpp`). TSL has functions with the same
names.

- Only a creature can be pushed, and only while the effect's creator exists.
- The push starts at the creator, or at the location that
  `EffectForcePushTargeted` names. The target turns to face that place.
- The target slides 5 m straight away from it at 25 m/s, which takes 0.2
  seconds. It stays on the floor. There is no arc.
- The 5 m are measured in a straight line between the two places. When one of
  them is higher than the other, the slide along the floor is shorter.
  A target right on the place slides the whole 5 m along the area's X axis.
- The game looks along the whole way when the push begins, and again at every
  step of the slide. A blocked face of the walkmesh, a door, a placeable or
  another creature in the way shortens the slide. The target stops when it is
  within its walking radius of such a face, which is 0.35 m for a person. The
  second argument of `EffectForcePushTargeted` skips the look at the beginning.
- The look at the beginning follows the walkmesh (`CSWSArea::TestDirectLine`).
  When the way leaves the walkmesh at an edge that has no blocked face, door,
  placeable or creature beside it, the target does not slide at all. It still
  falls down. In half of the areas of both games, less than 3% of the walkmesh's
  outline is open like this. It is much more outdoors, such as 79% in K1's
  `m28ad` and 91% in TSL's `107per`.
- The scripts of the powers leave out turrets and other creatures that never
  move. K1's `k_sup_grenade` has no such check.
- When the script's effect ends, the target needs another 2.55 seconds to
  get up. It cannot act before that.
- The push does not look at immunities, or at whether the target is already
  down. A dead creature does not slide.
- The target plays the clip `g1x1` while the push lasts
  (`matching/src/k/sw_c_anim_base_anim_map.cpp`). Then it plays `g1y1`, which
  drops it to the floor, and `g1z1`, which stands it up again
  (`src/units/1473/24af6f5b4e-m15e_anim.cpp`). These two clips are 1.07 and
  1.47 seconds long, which is the time to get up. A creature model plays
  `ckdbcklp`, `ckdbck` and `cgustandb`. TSL has the same clips under the same
  names. Its client code was not read for this point.

**The search.** K1's `ExecuteCommandGetObjectInShape`
(`src/units/1720/1e5dde9fb0-claude_vm_actions_world.cpp`) does the search for
`GetFirstObjectInShape` and `GetNextObjectInShape`.

- It walks the area's objects in the order of their X coordinate and returns
  each one that has the asked type and stands in the shape.
- A sphere contains everything within its size. A cube contains everything
  within its size on each axis. `SHAPE_SPELLCYLINDER` contains everything in
  front of the caller, within its size and within 1.5 m of the line.
  `SHAPE_SPELLCONE` contains everything whose direction from the caller has a
  cosine of at least 0.866 to the aimed direction, up to its size.
- It ignores the line of sight argument. It does not leave out the caster or
  the dead. The scripts do that.

**The scripts.** Each game's own compiled scripts decide who is pushed.

| Power | Whom it reaches | Who is pushed |
|---|---|---|
| Force Push | the aimed target | A target that does not resist. K1 also pushes a target that makes its Reflex save, and it takes half the damage. TSL does not push it. |
| Force Wave | enemies within 15 m of the caster | The same rule as for Force Push, in each game. |
| Force Whirlwind | the aimed target and the enemies within 5 m of it | The other enemies, if they neither resist nor save. The aimed target is lifted and stays in place. |
| Force Storm | enemies within 12 m of the target, or of the caster | Nobody. A Will save halves the damage. |
| Thermal detonator | everyone who is not neutral within 4 m of the burst | Everyone it reaches, whether they save or not. |

#### 4. How kjk does it now

- Each cast says who finds its targets and who pushes them back
  (`script::CastDelivery`). A real-time cast is marked `RealTime`, and its
  script's push still does nothing. A Classic cast and a Classic grenade are
  marked `Script`. Their script finds the targets in the shape that it names
  (`script::shapes`), and its push moves them.
- `world::slide` slides a pushed creature under Classic movement. It looks for
  walls and doors at every step. It looks for objects, other creatures, blocked
  faces beside the way and open edges of the floor only when the push begins.
  The slide goes up every step of a stair that a run goes up. The three numbers
  are rules, `force.push.classic` in `data/rules/force.toml`.
- The slide is as long as in both games. It is 5 m on level floor, and shorter
  when one of the two stands higher than the other. A creature does not slide
  over an open edge of the floor (`slide::over_open_edge`).
- This was compared with the original's look on the walkmeshes of 15 areas,
  seven from K1 and eight from TSL, with 44,694 pushes. 90% of the slides were
  equally long, to within 0.35 m. 9% were shorter in kjk. Most of these met a
  placeable, a door or a drawn object. The comparison knew only the walkmesh.
  340 slides (0.8%) were longer in kjk. 56 of these were pushes over an open
  edge, where the original does not move the target. kjk agreed on the other 783
  pushes over an open edge.
- A Classic cast is aimed at the target's feet, as in both games. A grenade's
  script gets the floor below the place where the grenade bursts.
- A person or a creature that is knocked down in the Classic mode plays its
  three clips in the same order (`odyssey_anim::Fall`). They are timed back
  from the moment the character is up again. A hit or a stun does not take
  their place. A creature model that lacks one of the three clips, such as a
  bantha or a rancor, does not play them.
- A pushed creature lies where its slide ended. A script's walk, and the walk
  to an enemy in Classic combat, wait until the creature is up again.
- A creature that is up again no longer shows an attack for that. It raises its
  weapon again at that moment, and its drawing took this for an attack. In
  real-time combat this is still so.
- Real-time combat is not changed.
- These differences from the original games remain.
  - A slide goes down a ledge that is less than 1 m high, as a walk in kjk
    does. In K1 the edge of such a ledge is an open edge.
  - A wall or an object that is drawn, but that the walkmesh does not have,
    still stops a slide in the middle of the floor.
  - A creature that never moves, such as a turret, is neither pushed nor
    knocked down by any script. In K1 a grenade's script does not check this.
  - kjk ignores the second argument of `EffectForcePushTargeted`.
  - A creature that walks into the way of a slide after it began does not
    stop it.
  - `EffectForceJump` in a Classic cast's script does not move the caster.
- The probes `classic force`, `classic force scripts` and `knocked down clips`
  check it. The second group casts each game's own scripts. The probe
  `script_push_slides_in_classic` checks a push outside a cast. The approved
  tests are `classic_force_powers` and `classic_knockdown_clips`.

## Two TSL reports from Dantooine and the Ebon Hawk (28 December 2026)

A player sent both reports from kjk v0.26.0. The original was checked in the
KOTOR 2 Mac program and, for the parts that K1 has too, in the K1
decompilation.

### T1. Saedhe is missing from the crash site

#### 1. Reported problem

Saedhe is not at the crash site on Dantooine (601DAN), so the player cannot get
the quest for the Atmospheric Sensor. Saedhe stands by the garage door of
Khoonda instead.

#### 2. What we think the problem is

The area's `OnEnter` script assigns Saedhe a jump to the place by the garage on
the first visit. In kjk nothing cleared that jump.

#### 3. How the original game does it

- On the first visit the area's `OnEnter` runs for each placed creature.
- A creature runs its spawn script and its first heartbeat together, before the
  first event that waits for it.
- Assigned code and signalled events share one queue. The one that was added
  first runs first.
- `PlayAnimation` with a duration of 0 or more clears the actions of its
  caller.
- `JumpToObject` puts the jump at the front of the caller's actions.
- All due events run before a creature works through its actions.

Saedhe's first heartbeat signals user event 1001, whose script calls
`PlayAnimation`. This clears the jump. 57 saves from the original game have
Saedhe at the crash site after the first visit.

#### 4. How kjk does it now

kjk follows the six rules above. It raises the `OnEnter` events for placed
creatures in KOTOR 2 only (QUIRKS.md Q-0790). `docs/EVENTS.md` describes the
order. The probe is `first_heartbeat_clears_a_jump`.

### T2. Kreia, Bao-Dur and the Handmaiden do not turn to the player

#### 1. Reported problem

On the Ebon Hawk these three companions keep their backs to the player in a
conversation. Atton, T3-M4 and Visas turn.

#### 2. What we think the problem is

A script of TSLRCM calls `SetOrientOnClick` with FALSE for companions when
Visas comes aboard. kjk took that flag, and the `NotReorienting` field of a
creature file, as a stop for every turn in a conversation.

#### 3. How the original game does it

The flag is read in one place, when a player clicks a creature. If it allows
the turn, the creature turns fully to the player. At the start of each line the
speaker and the listener turn to each other whatever the flag says, if they can
walk and are not on the lock-orientation list. A computer's screen turns nobody.

#### 4. How kjk does it now

kjk follows these rules, and it also keeps a creature still that lies down
(QUIRKS.md Q-0791). `docs/DIALOGUE.md` describes the turns. The probes are
`orient_flag_turns_at_lines`, `orient_flag_gates_the_click` and
`still_bodies_no_turn`.

## Feat attacks in Classic combat (28 December 2026)

### A1. KOTOR 2's Power Attack, Critical Strike and Flurry look like a normal attack

#### 1. Reported problem

In KOTOR 2, a character who uses Power Attack, Critical Strike or Flurry in
Classic combat swings the weapon as in a normal attack.

#### 2. What we think the problem is

KOTOR 2 has one animation for each rank of these feats. Its name ends in `a`
for the first rank, `b` for the second and `c` for the third. kjk did not know
the names that end in `a`. It also told the attacks apart by names without a
letter, as in KOTOR 1. The last cause was in the drawing. It looked an
animation up by its row, but it had stored the animations under another number,
so some attacks could play an animation that has nothing to do with them.

#### 3. How the original game does it

Each rank of each feat plays its own animation. KOTOR 1 has one animation for
all three ranks of a feat.

#### 4. How kjk does it now

Each rank plays its own animation, for every kind of melee weapon and for bare
hands. If the table has no animation for a rank, the character plays the one of
the next lower rank. The rule is `rounds::Table::feat_row`, and the test is
`feat_attacks_swing_their_own_clip_in_both_games`.

## Beaten duelists and Darth Malak (28 December 2026)

### B1. Darth Malak stands up instead of dying

#### 1. Reported problem

Darth Malak kneels through his last conversation on the Star Forge. At its end
he stands up, and does not fall down dead.

#### 2. What we think the problem is

The last line of the conversation plays the animation `dead` on him. In his own
model this animation is one still pose with a length of 0 seconds. kjk left out
every animation of that length when it loaded a character, so it had nothing to
draw and he stood.

The same happened to the still pose `paralyzed`, which 16 models of creatures
have in KOTOR 1 and 27 in KOTOR 2. Examples are the kinrath, the tuk'ata and
the rancor. Such a creature went on breathing and moving under Stasis.

#### 3. How the original game does it

The model says that the animation is a pose. The character is put in it and
stays in it until something else plays.

#### 4. How kjk does it now

A still pose is loaded and drawn as any other animation. `Animator::looped`
answers where in its animation a character is, and a still pose is always at
its start. The check is `still poses of length 0 are drawn`, a part of the test
`transition_blends`.

### B2. A beaten enemy stands up instead of lying on the ground

#### 1. Reported problem

Marl does not fall down when he gives up his duel on Taris. He stands through
the announcer's words.

#### 2. What we think the problem is

The script plays the animation about three seconds before the conversation
begins. kjk stopped every script's animation on a character with a weapon in
the hand, because it read the weapon as a fight. A stopped animation did not
come back, so the character stood for the whole conversation.

There was a second cause. A character that was running when it surrendered
slides for a moment before it stops. kjk read the slide as a walk, and a walk
also stops a script's animation.

#### 3. How the original game does it

A script's animation is refused for a character that is dead or cannot act.
The weapon in the hand does not matter. A beaten duelist lies on the ground
with the sword still in the hand.

#### 4. How kjk does it now

A script's animation stops when the character walks, dies, or fights. A
character fights for eight seconds after its last attack or the last hit on it.
A surrender ends the fight at once. The rule is `acting::undisturbed`, and the
tests are `weapon_in_hand_keeps_scripted_pose` and
`fight_or_walk_breaks_scripted_pose`. A character that slides or is pushed does
not walk, so its animation goes on (`loop_survives_a_slide`, a check of the
test `scene_mode`).

## Protocol droids that blow up in the Enclave (30 December 2026)

### P1. The blast hits the player and no laigrek

#### 1. Reported problem

In the sublevel of the Jedi Enclave on Dantooine (610DAN) the player can repair
protocol droids and send them out against the laigreks. A player on v0.26.1
reports that the player character falls to 0 hit points every time one of the
droids blows up, wherever the character is and whoever is played. The companions
are never hurt, and neither are the laigreks.

The save in the report shows one hit of 500 on the player's character for each
of the three droids that blew up. The droids were 39 m away.

#### 2. What we think the problem is

The droid's script (`k_fab_prot_user`) looks for the first one to hurt with
`GetFirstObjectInArea`, and for all others with `GetNextObjectInShape` and a
sphere of 4 m. It never calls `GetFirstObjectInShape`.

- kjk went through the area in the order of its own list, in which the player's
  character is always the first.
- kjk kept the two searches apart. `GetNextObjectInShape` had no search to go on
  with, so it gave nobody and the loop ended.

#### 3. How the original game does it

This was read in the K1 decompilation. KOTOR 2's program was not read for this
point.

- The area keeps its objects in the order of their X coordinate
  (`matching/src/a/sws_area_objects.cpp`) and one place in that list
  (`matching/src/a/sws_area.cpp`).
- `GetFirstObjectInArea` puts the place at the start of the list.
  `GetNextObjectInArea` moves it on.
- `GetNextObjectInShape` goes on from the same place, and leaves it at the
  object that it returns
  (`src/units/1720/1e5dde9fb0-claude_vm_actions_world.cpp`).

So the blast reaches the creature with the least X coordinate, wherever it
stands, and then everybody within 4 m of the droid. The first of the two is a
mistake in the droid's script, and it is seldom seen, because that creature is
mostly a laigrek at the far end of the area.

#### 4. How kjk does it now

`GetFirstObjectInArea` and `GetNextObjectInArea` go through the area by X
coordinate. `GetNextObjectInShape` goes on from the caller's walk of the area
when the caller has begun no search of a shape since
(`Engine::shape_from_area`). `docs/SCRIPTS.md` describes it. The probe group is
"area walk".

In the original a search of a shape inside a walk of the area moves the walk's
place too. kjk keeps such a walk going. None of the decompiled scripts of both
games that were looked through for this has one.
