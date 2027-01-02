# Objects' events and action queues (`sim::script`, `world::scripts`)

What makes the games' scripts run, and what their `Action…` calls do.
Authority only; the state (queues, who did what last, trigger occupants)
travels in saves and recordings (`script::State`).

## Events (`world::scripts`)
- **Install**: on a module's first install, in KOTOR 2, the area's
  `OnEnter` for each creature placed in it (entering: that creature).
  An area that a save or a second visit brings back raises none of these.
  K1 raises them too, but kjk does not do it there (QUIRKS.md Q-0790).
  Then each creature's `ScriptSpawn` in the module's order, and right
  behind it that creature's first heartbeat, in both games. A creature
  that a script makes later runs these two as well. Then `Mod_OnModLoad`; per player by seat
  `Mod_OnClientEntr` and the area's `OnEnter` (entering: the player). What
  the left module had waiting is dropped.
- **Leaving**: as the party goes (the ready check's ask through an exit,
  or a script's `StartNewModule`), per player the area's `OnExit`, then
  `Mod_OnClientLeav` (`GetExitingObject`: the player), in the step it
  goes, while its module is still there (as xoreos leaves an area; `script::
  leaving`). An ask asked again runs them once.
- **Heartbeat** after the first one, every 6 s: area and module at the period's start, each
  object at its own moment (by id), not the dead.
- **Triggers**: any living character coming into or leaving one runs
  `ScriptOnEnter` / `ScriptOnExit`; a trigger that leads out runs no enter.
  In is over its outline (even-odd, any shape) and on its floor: of the
  walkable floors over the spot, the one nearest the outline's points'
  heights (a floor alone there is its, however high the outline floats);
  off the navigation mesh, within 2 m of the points' heights (QUIRKS.md
  Q-0023, Q-0024).
- **Doors**: `OnOpen` when a player, a creature or a script opens one,
  `OnFailToOpen` for a locked one used, a container too (locked as
  placed, or as `SetLocked` left it: `ObjectState::lock`, which
  `GetLocked` reads and routes go by); the opener is `GetLastOpenedBy`'s.
  `OnUnlock` when a key, Security (`WORLD-STATE.md`, Locks) or a script's
  `ActionUnlockObject` unlocks a door or placeable (`GetLastUnlocked`),
  `OnLock` for `ActionLockObject` (`GetLastLocked`).
  A creature opens a door by running into it only while walking a route
  (its path goes through), never while fighting in place; it is the
  opener. A shut door it runs into runs its `ScriptOnBlocked`
  (`GetBlockingDoor`: K1's `k_ai_master` opens it, or bashes a locked one,
  and signals user event 1009): once as the door opens for it, every
  second while it stays shut [verify the executable's retry]; a party
  member's not while the world is held.
- **Scripted blows** (`CutsceneAttack`): the attacker stands facing its
  target for the round, playing the `animations.2da` row the script names
  as given (K1's executable plays any row, `runds` too), its target the
  table's answer to it (`combatanimations.2da`); a hit's damage lands half
  a round in [verify: the executable lands it at once], so what the scene
  sets meanwhile (`SetMinOneHP` off) holds when it lands. A gunner fires each blow as one shot timed to
  meet the target just before then: at the chest for a hit, whose bolt
  carries the damage (the hit shows its gun's impact and the body falls
  the way it was shot), past the shoulder for a miss, which lands nothing.
  A script's bolt is the script's: no blade turns it, it harms no one else,
  and a blow its bolt did not bring (a wall in the way) lands when due all
  the same. A save carries them (KJKV 15, the result KJKV 35); a module
  change drops them.
- **Assured blows** (`EffectAssuredHit`): not parried while it lasts; an
  attack or talent a script asked for lands as a scripted blow (its
  weapon's average damage, at the swing's `hit1`; a gun's half a round
  on) once its target is in reach
  (3 m for a blade), unless the attacker's own swing struck it meanwhile:
  KOTOR's round decides the hit, and here bodies may not close (a gunner
  backing off a blade, the Lower City's gang scene). It is the round's one
  attack: once it struck its target the attack shoots no more before its
  round ends (Taris's duel: Gerlon's one shot leaves Duncan in the dead
  pose his surrender plays; probe `scene` `assured_shot_once_a_round`).
  It plays as the round's attack, as K1's executable picks it
  (`sim::combat::rounds`, COMBAT.md "Rounds between creatures"): its feat's
  swing or its round's set by both sides' weapons (a gun its first shot
  clip), its target answering the hit with `combatanimations.2da`'s clip
  (the Lower City's gang scene: the baton Vulkar's Power Attack `g1a1`, the
  blades' `c2a*`; probes `scene` `assured_blow_answered`,
  `round_clips_by_wield`).
- **Damage** `ScriptDamaged` at most every 500 ms, **death**
  `ScriptDeath`; the attacker is `GetLastDamager`'s / `GetLastKiller`'s.
  A dead creature not of the party is taken away after its appearance's
  `destroyobjectdelay` (`items.remains.destroy_ms` where blank), unless
  `SetIsDestroyable(FALSE)` keeps it (read when it is due): TSL's
  executable's destroy event takes it out of its area then, and its body
  fading over its `fadedelayondeath` (`items.remains.fade_ms` where blank)
  is the client's. Both executables run the death script before they
  post that destroy event, so code the death script defers to the same
  moment runs while the body is still there, and the body goes a
  millisecond later (TSL's `a_gbl_react`: a companion comments 3 s after
  the Exile kills an innocent). Gone, it is no
  longer valid to scripts (Telos' shuttle trigger `tr_shuttle` waits for
  the tank droid's; Taris's Mission waits for the rakghoul's;
  `GetNearestCreature` passes it over: Tatooine's bantha waits for no foe
  near; `GetIsDead` still holds it dead, as Aurora's does any invalid
  object: Korriban's tomb opens on Yuthura's death if Uthar's, faded, is
  dead). One that held what drops or gold leaves its remains where it
  lay once the fade is over: a placeable with no tag, "Remains", holding
  them (`WORLD-STATE.md`, "Remains").
- **Players in scenes.** A script's move on a player held in a
  conversation (a cinematic: Hendar's gate) walks it as a creature
  (`world::Driven`); outside one, a player's legs are its seat's. A move
  fails for want of a way only after half a second (a gate the scene opens
  in the same step is open by then). While a companion leads, the
  player's own character answers to no seat. A script's move, attack,
  random walk or follow then runs for it as for any party member, in a
  conversation or not (issue 334: Hendar's gate moves party member 1,
  which is the player's own character while Carth leads, and the gate's
  strip waits for that character to cross).
- **Items**: an item the party (its inventory, what its members wear)
  comes to hold runs `Mod_OnAcquirItem` (`GetModuleItemAcquired`), one
  gone from it `Mod_OnUnAqreItem` (`GetModuleItemLost`).
- **User-defined**: `SignalEvent(o, EventUserDefined(n))` queues o's
  user-defined hook with `n`, run after the current script.
- **Perception** `ScriptOnNotice`, at KOTOR's cadence: each living
  creature every 300 to 699 ms (drawn each time) while its AI is active,
  every 4 s while a conversation holds it, against every other character.
  Within its hearing range (`ranges.2da` `secondaryrange`, by its UTC's
  `PerceptionRange`; K1's default row: 20 m) it hears; within its sight
  range (`primaryrange`), with nothing solid between its eye and the
  other's chest (doors as they stand), it sees, whichever way it faces
  (xoreos; reone's 120° field of view left the Upper City's interrogation
  commander, facing his prisoner, blind to the party behind him, so his
  AI never fought back: T15) [verify in the game]. A stealthed character
  is heard only past the listen check and seen only past the spot check
  (Awareness against Stealth with rolls held 20 s, `sim::stealth`). Each one newly heard or seen, or no longer, runs the
  hook: `GetLastPerceived`, `GetLastPerceptionSeen` (`…Vanished`,
  `…Heard`, `…Inaudible`). Who it sees and hears now answers
  `GetObjectSeen`, `GetObjectHeard` and `GetNearestCreature`'s perception
  criterion (whether the *target* perceives the creature, as NWScript
  says; reone asks the reverse).
- **Attacked** `ScriptAttacked`: a character hit, at most every 500 ms
  per attacker, before its damaged event (`GetLastAttacker`).
- **Spell cast at** `ScriptSpellAt`: a power that reached the
  object (struck, caught, healed or blessed by it; signalled before its
  resistance and save, as KOTOR's impact script does), at most every
  500 ms per caster: `GetLastSpellCaster`, `GetLastSpell` (the
  `spells.2da` row), `GetLastSpellHarmful`.
- **End of round** `ScriptEndRound`: a creature in combat
  (`GetIsInCombat`: 8 s after its last hit or attack), every 3 s from
  when it entered it. K1's `k_def_combend01` asks `k_ai_master` for the
  round. A script's attack with a blade or fists on a target in its
  reach is an attack every step, blow or none (reone runs a round for
  it), as a gun's every shot is: a duel no blow lands in for a while (the
  Endar Spire's two Jedi, a scene holding them apart, then each Feared by
  the other) still has its rounds, and its AI attacks again. A feat a
  script uses on another creature in that reach is such an attack too.
  Without it, a Dark Jedi whose AI script used a feat on the player in the
  arena, and whose one swing missed, dropped the player when the feat
  ended. Its end of round never ran, so it stood idle and put its
  lightsaber away. One taking
  part in a conversation (its owner, its player, the one speaking) keeps
  its rounds but hears no end of them, as KOTOR's dialogue holds its
  creatures out of combat (Korriban's Jorak Uln, in combat from his own
  questions' punishment, would run `k_ai_master`'s round, whose
  `ClearAllActions` takes the resume his scene queued): a script's attack
  still ends with its round, so a conversation's owner told to spar while
  its line pauses comes back to the resume queued behind it (a mod's
  restored `dan13_cort`, Garrum on Tar'eelok; probe
  `resume_behind_an_attack`).
- **Shouts** (`SetListening`, `SetListenPattern`, `SpeakString`): each
  listener within the volume's reach (whisper 3 m, talk 20 m, shouts the
  area) whose pattern fits (exact, `**` any run) runs `ScriptDialogue`
  with `GetListenPatternNumber` and `GetLastSpeaker`: allies answer "I was
  attacked", "I am dead" (`k_def_dialogue01`).
- Conversations: `DIALOGUE.md`; a player's use runs a creature's
  `ScriptDialogue` with pattern −1, a placeable's `OnUsed`. The pattern
  is kept on the creature (`last::PATTERN`): its `OnUserDefined`, which
  `k_ai_master` signals with 1004 for one whose spawn asked for it, reads
  it too, not the event's number (Tanis Venn's droids begin their
  conversations only for −1, `k_ptat_tandrduse`).
- Which field each holder names its script under, per event (UTC, UTD,
  UTP, UTT, UTE, UTM, ARE, IFO): `script::hooks::Hook::label`.

## Action queues (`script::actions`)
- `Action…` appends to the caller's queue (not while `SetCommandable`
  FALSE); `ClearAllActions` empties it (pending `DelayCommand`s stay);
  `AssignCommand` runs its code for the target after the running script,
  with the tick's deferred code; what a conversation's reply assigns runs
  before the next line's script (a reply opening a door by the door's own
  `ActionOpenDoor` puts the opening in its queue before the next line
  queues its pause behind it, issue 278), and what a last reply assigns
  runs once the conversation is over (a conversation it starts is not
  refused as begun during the one ending).
  This order was checked against the KOTOR 2 Mac executable. AssignCommand
  adds an event with no delay, and every due event runs before any
  creature works through its action list. So a jump that a script queues
  and then clears with a later ClearAllActions never happens.
- `JumpToObject` and `JumpToLocation` put their jump at the front of the
  caller's queue in both games. kjk makes the jump at the end of the step,
  and a clear of that queue later in the same step calls it off
  (`Change::Jump`).
- An event that a script signals (`SignalEvent`) waits in the same queue as
  the assigned code. It runs after the code that was assigned before it, and
  before the code assigned after it (`Pending::after`).
- Saedhe on Dantooine (601DAN) shows all of these rules together. The area's
  `k_enter_dan` assigns Saedhe a jump to the place where they stand later in
  the story, whoever enters. Saedhe's first heartbeat signals them user event
  1001. The script of that event calls `PlayAnimation`, which clears the jump
  before Saedhe makes it. So Saedhe stays at the crash site until the player
  has talked to them there.
- Each step the front action runs and the next starts once it is done
  (16 a step at most): code (`ActionDoCommand`) runs; waits (`ActionWait`,
  `ActionPlayAnimation`'s time, the object playing it meanwhile: SKELETON.md,
  Idles) time out. An animation's time is KOTOR's script semantics,
  everywhere, a conversation holding the world or not: a looping one
  given a duration lasts exactly that; any other one plays its clip once at
  its speed (`Library::clip_ms`, the clip's length on the body's model, ÷
  |speed|; 1 s where the model has no length for it); a looping one of the
  low range (`ANIMATION_…` 0–32) given −1 plays at once, outside the queue
  (as a queued one would be taken: not while uncommandable), and loops on
  until something else plays, a move it starts included (the Endar Spire's
  Dark Jedi scene); one of 30 s or more drops the same one queued after it
  (KOTOR compares the clip and its speed, the queue its clip and time
  [verify]). `PlayAnimation` plays at once, its lengths the same, a −1
  looping until stopped [verify]. With a duration of 0 or more it first
  clears its caller's queue, if the caller is commandable, as both
  executables do. With −1 it leaves the queue alone. A move queued after an animation waits
  for it; moves (`ActionMoveTo…`, forced:
  a jump after the timeout) end within range across the floor, meanwhile
  the object's mind routes there (`world::minds`, walking unless run); a
  move that is not forced fails as it starts when no way leads there
  through the doors as they stand (a locked one), judged from where its
  walker would step back on to the walkmesh when it stands off it
  (`walk::leads`: the Sith officer `sithtalk` in Taris's Upper City), and the
  queue goes on [verify against the game]; each move is a walk of its own,
  its bumps and stalls counted afresh (`Walker::begin_anew`; a forced
  move's walk taken up again counts only its bumps afresh);
  jumps put it there; doors (`ActionOpenDoor`, `…Close`) and locks
  (`ActionUnlockObject`, `ActionLockObject`: both reject `KeyRequired`
  locks, otherwise no check — the scripts decide) within 2 m. A creature's
  `ActionOpenDoor` on a shut, locked door fails unless the creature has
  the door's key. A party member may also use a key in the party's
  inventory. On a failure the door stays shut, and its `OnFailToOpen` runs with the creature as its
  last opener. With the key, the door is unlocked and opens, and the key
  is used up when the lock says so. An object that is not a creature
  (the door itself, a placeable, a trigger) opens a locked door, as both
  games' executables do (issue 1108);
  `ActionStartConversation` brings the speaker within 4 m first.
- `ActionRandomWalk`: random points within 5 m, one after another (a new
  one after 8 s if not reached), until cleared.
- TSL's `ActionFollowOwner(range)`, a puppet's (the executable's follow
  action): held while its owner stands within the range, or it has none;
  farther, a run to where the owner stands and the follow again go behind
  what waits; until cleared.
- `ActionForceFollowObject(object, distance)`: the same follow of any
  object, at the distance asked (no less than a puppet's least), until
  cleared; gone with the object.
- `ActionPickUpItem(item)`, `ActionPutDownItem(item)`: a walk to within
  1.1 m (3D) of an item on the floor, the reach-low animation for 1.5 s,
  then the item is its holder's (the module's acquire runs as for any
  item gained); put down, it lies at the feet after the same animation.
  An item someone holds is not picked up, one not held not put down.
- An unbound `Action…` routine still takes its place, completing at once.
- Walks of objects: `GetFirst/NextObjectInArea`, `…InPersistentObject`
  (who stands in a trigger), `…InShape` (sphere, cube, cylinder, cone;
  line of sight not tested yet), `GetNearestObject`; type filters are
  `OBJECT_TYPE_*` bits.
- A player's moves are dropped (a seat's legs are its own).
- `ActionAttack(target, passive)` (the script chooses what, the
  mind how): to the end of the creature's round, the mind fights that
  target while it lives, stays hostile and is in reach (else its own
  choice); a passive one faces it without swinging. Fighting beats a
  script's move. A blade's or fists' attack keeps the creature in combat
  while the target stands within 3 m (from its second step: the mind
  first meets the target as a foe newly spotted); a gun's keeps it so by
  its shots.
- Talents: a power (`spells.2da` row) or feat. `GetCreatureTalent…`
  return those it has and can use now (a power it knows and has the FP
  for) whose category code lies within the asked one (`code & mask ==
  code`: the AI's masks, `0xf8ff` the buffs, `0x1104` the melee feats),
  the best the highest `maxcr` within the cap. `ActionUseTalentOnObject`
  lasts to the end of the round; the mind uses it once within the power's
  reach (`ai::power_reach`): a power pressed (grip, lightning and drain
  held), a ranged feat as the gun's special, a melee feat as its saber
  style. Classes (`GetLevelByClass`, `GetClassByPosition`, the class
  criterion) come from the template's `ClassList`.

## What scripts read of characters
Faction (`GetStandardFaction`; `GetIsEnemy`, `…Friend`, `…Neutral` by
`repute.2da`), race, hit dice, powers known (`GetHasSpell`), party
(`IsObjectPartyMember`), whom it fights (`GetAttackTarget`,
`GetAttemptedAttackTarget`), and `GetNearestCreature` by race, player,
class, reputation, life, perception and effects had or lacked.

```bash
kjk script coverage k1 tar_m02aa --seconds 30     # Taris: 190 moves walked
kjk script coverage k1 tar_m02aa --seconds 24 --walk 130.7,95.4 --frames DIR
                                                  # who perceives whom, 200 ms
kjk lifecycle cycle k1 tar_m02aa tar_m02ab        # run, replay, save: same
```

## Where dialogue meets this
- `ScriptDialogue` is raised by shouts, with `GetListenPatternNumber`
  the pattern's number and `GetLastSpeaker` the speaker
  (`script::engine::Engine::speak`), and by a player's use with −1
  (KOTOR's "clicked", no pattern).
- `ActionStartConversation` brings the speaker within 4 m
  (`script::engine::CONVERSATION_RANGE`), then asks for the conversation
  (`script::dialogue`); `GetIsInConversation` and
  `GetIsConversationActive` read the conversations under way.
- `kjk script sweep k1` measures what the whole game's scripts still call
  unbound; `kjk script coverage <game> <module> --trace` shows one module's
  calls in order.
