# Motion of the new bodies

The new female and male bodies must move, fight and hold weapons without visible faults, in Studio and in the game. This page holds the plan, the limits, the measurements of every clip group and the list of exceptions. The command that writes the table is in the section "How to measure".

## For the next person

The work stopped on 29 December 2026 at a finished state. The owner froze the motion code, the bodies and the measuring tool on that day, and decided that the remaining faults are listed and not repaired. Ask the owner before you change one of the three.

The motion code was frozen in commit `80787b7d5`, and the reasons written by hand are complete since `28e4eac17`. The frozen files are `crates/body_motion`, `crates/body_fit`, `crates/motion_audit` and `crates/game/src/settled.rs`. The numbers on this page are valid as long as these files, the bodies and the clips stay the same. `git diff 28e4eac17 -- crates/body_motion crates/body_fit crates/motion_audit crates/game/src/settled.rs` shows whether they have changed.

### What to measure again

| When this changes | Do this |
|---|---|
| A clip, for example a remastered swing | Measure that clip on both bodies with `only=<clip>=`. A value more than 8% above the one in `crates/motion_audit/src/looked.tsv` counts as open again. Remove the lines of faults that are gone. |
| The model of a weapon | Run `motion_audit armoury` for that game. When its lines are the same as before, the results of the clips stay valid. |
| The shape or the skin weights of a body | Run the checks of the sliders in `HANDOVER-CHARACTER-BODIES.md`, then measure all clips. |
| The motion code | Measure all clips, and compare pictures of the clips that changed. Then film the fights. |

### Where to begin when the faults may be repaired

1. **Teach the tool what the game adds.** The most visible fault in play is the woman's upper arm in her breast while she aims a rifle at a near, lower target. The tool cannot find it, because it does not turn the chest toward a target. It also has no value for the left hand on a gun in the clips of Jedi Academy. Add both first. Without them, nobody can tell whether a repair worked in all clips.
2. **Repair the arm behind the back.** The faults of `cut004w` and `BOTH_SABERKILLEE1` come from the correction itself. It takes the wrong way out of the body when an arm is behind the back.
3. **Look for the cause of the four faults without one.** These are the bulge at the neck, the square left shoulder of the man, the spots of skin at the guard of the short sword, and single points at a raised shoulder.

Most of the other faults come from clips that lead an arm close past the head or the body. New clips can remove them, so wait for the remastered swings before you spend time on them.

### Traps that cost time

- **Good numbers are not enough.** With the sword `w_vbroswrd_006` every value was within its limit while the guard ran between the fingers. Nine arms in the body had been accepted because of their number, and pictures showed that they were visible faults.
- **Film guns from close by.** Still frames from 3 metres did not show the arm in the breast or the bulge at the neck. Films from 1.5 metres did. `KJK_SIDE_CAM` sets the distance.
- **Compare with the game's own body first.** Many faults in the fight films come from the game or from the clip. Film the same fight with the old body before you look for the cause in the new one. `kjk play --audit-log <file>` writes the clips and the joints of each frame.
- **Mods change the results.** Measure with a KOTOR 1 whose `Override` folder is empty, and set `KJK_KOTOR1` to it.
- **Do not measure time on a busy computer.** The cost of a frame then reads far too high or far too low, and a film may start after the fight is over.
- **GitHub does not test the motion on real clips.** The approved tests that need the installed games run only on a computer that has them. The most important ones are `foot_planting`, `firing_motion` and `saber_styles`.
- **Do not try the rejected rule again.** The section "A rule that was rejected" describes it.

The films, the pictures, the results of each clip and the scripts are in the private repository of the owner, on the branch `feat/character-bodies`. Its `README.md` tells how to use them.

## Stages

| Stage | What it holds | State |
|---|---|---|
| 1. Tests | A measuring tool for every humanoid clip of KOTOR 1, KOTOR 2 and Jedi Academy on both bodies (`crates/motion_audit`) | Done. All 7,732 pairs of a clip and a body were measured once before any change. `kjk anim audit --bodies` runs the same code and was tested with 14 clips. |
| 2. Joints | Extra bones for hips, shoulders, armpits, elbows, wrists, knees and the ends of the fingers | Done in the exporter, in Studio and in the game. The strap of the bra stays over the skin when a shoulder is raised. One clip shows a little skin beside a strap (`p_juhani/pause2` on the woman), and no other clip shows skin through the clothes. |
| 3. Hands | A fitted grip for each weapon type | Every weapon type has one. The owner found hands on 25 December 2026 that touched a hilt with the back of the fingers or held air beside it. Those hands were repaired, and two new checks find such hands. In 629 of the 2,566 pairs that hold a weapon outside of cutscenes, a hand opens by more than 1.5 cm for a moment. The clip takes, leaves, throws or turns the weapon in each of these moments. In some pairs a hilt that the clip turns still passes through the left hand for one to four frames. |
| 4. Feet and movement | No sliding, no floating, right height over the floor | Done. All 46 pairs of running clips of the three games pass. Of the 158 pairs of walking and standing clips, 147 pass and 11 are listed with a reason. In the 28 pairs of falls and rolls, the body floats or sinks by at most 1.03 cm. |
| 5. Modern clips | `kjk anim retarget`, at least 30 clips | 52 clips from 9 sources were turned into KOTOR clips and measured on both bodies. Of these 104 pairs, 85 pass and 19 are listed with a reason. A walk, a run and a stance with folded arms were also played by both bodies in the game. |
| 6. Game | The new bodies in real fights | Done. The same corrections run in Studio and in the game. One fight for each of eleven weapon types was filmed again on 29 December 2026 with the final code, from the front, the side and the back, and all 33 films were looked at. Gemini Neon checked all 33 films and reported 133 findings. Each finding was then compared with the frames, with the clips or with the same fights of the game's own bodies. Three faults were confirmed: a bulge at the neck of both bodies, a left hand that does not touch a rifle or a heavy blaster, and an angular shoulder of the man in `BOTH_A2__R__L`. Closer films of the blasters then showed a fourth fault, the woman's left arm in her breast while she aims a rifle at a near target. All four are in the section "Faults that can be seen". The other things that look wrong in the films are in the section "Faults of the game in the fight films". In some of the films from the side and the back a wall of the room hides the last seconds. The weapon types are one, two and double-bladed lightsabers, one pistol, two pistols, a blaster rifle in two stances, a heavy blaster, a vibrosword, a stun baton and fists. In the cuts of these fights the drawn blade of one lightsaber is at most 6.9 cm to the side of the blade that hits. With two lightsabers it is at most 4.7 cm, and with the double-bladed lightsaber 6.1 cm. The drawn blade is 7 cm longer at the end of the hilt. A bolt that hits a character turns the chest and the arms by up to 6° for 0.3 seconds. When that happened during a cut, the tip of a blade was up to 15.1 cm away from the blade that hits. The fitted hands do not take that turn back. A new body therefore does not turn from a bolt while its blade cuts (`steady_share` in `crates/game/src/cast.rs`). A test with a bolt every 0.4 second measured 16.5 cm without this rule and 4.9 cm with it, for two lightsabers. The pain clip and the flash still show the hit, and between two cuts the body turns as before. The bodies of KOTOR still turn. `foot_planting`, `firing_motion` and `saber_styles` pass. An attack shows on the body after 22 ms, a jump after 12 ms and a dodge after 8 ms. |

The motion code, the bodies and the measuring tool are frozen since 29 December 2026. The last measurement of all clips was made with them on the same day. It holds 7,826 pairs of a clip and a body. Of these, 6,100 pass every limit, and 1,726 are on the list of exceptions with a reason. None is open. The tool found the reason of 1,309 pairs on its own. The other 417 pairs were looked at in pictures.

| Game | Body | Pass | Listed by the tool | Listed after a look at pictures | Open |
|---|---|---|---|---|---|
| KOTOR 1 | woman | 1,332 | 146 | 78 | 0 |
| KOTOR 1 | man | 1,360 | 101 | 94 | 0 |
| KOTOR 2 | woman | 651 | 207 | 41 | 0 |
| KOTOR 2 | man | 645 | 187 | 66 | 0 |
| Jedi Academy | woman | 1,033 | 323 | 51 | 0 |
| Jedi Academy | man | 994 | 333 | 80 | 0 |
| Modern clips | woman | 43 | 5 | 4 | 0 |
| Modern clips | man | 42 | 7 | 3 | 0 |

More arms are on the list now than after the measurement of 28 December 2026. The bodies did not get worse in all of these clips. The tool read the depth of an arm in the body 1 to 4 cm too small before 29 December 2026, because it left out a part of the upper arm. That mistake is repaired.

130 important moves were also drawn as film strips from the front, the side and the back on 28 December 2026, and every strip was looked at. None shows a visible fault.

## Remaining faults

The owner decided on 29 December 2026 that these faults are listed and not repaired. Another collaborator remasters the swings of the clips, so the clips concerned must be measured again when the new ones arrive.

### Faults that can be seen

Each row of this table shows a fault in pictures. The first five are the most visible ones.

The measuring tool does not find the first fault. It measures every clip as it is, but the game also turns the chest toward the target while a character aims a gun. The tool also has no value for the left hand on a gun in the clips of Jedi Academy. These two things can therefore be judged only in films of the game.

| Clip | Body | What can be seen | Value | Reason |
|---|---|---|---|---|
| `BOTH_ATTACK3` and `TORSO_WEAPONREADY3` with a rifle, while the target is near and lower | woman | The left upper arm sinks into the left breast for about 1 second. The man does not show it with a rifle or a heavy blaster, and the woman does not show it with one or two pistols. | not measured | The game turns the chest toward the target, and the left arm on the rifle then lies across the breast, which is fuller than the original's. The fault is there without the correction too, and the correction does not free the arm. |
| `m45ad_c01_char01/cut004w`, a cutscene of KOTOR 1 | man | The right arm swings across the back and partly through it, from 0.55 to 1.3 seconds. | 10.0 cm deeper than in the original | The clip moves both hands behind the back and crosses them there. The correction looks for a way out of the body and takes the wrong one. |
| `crushdamage` of KOTOR 2 | man | The arms fold into the shoulders, and the right upper arm goes into the chest, from 1.6 to 2.1 seconds. | 6.0 cm deeper than in the original | The clip bends the arms that far. The arm of KOTOR's own body is already 4.3 cm deep in the chest there, and the new body is fuller. |
| `BOTH_T7__L_TR` | man | The left upper arm goes into the head, from 0.48 to 0.55 seconds. The shoulder looks stretched. | 6.5 cm deeper than in the original | The clip swings the left arm close over the head. The correction brings the arm lower, back to the hilt, and the new arm is thicker than the original's. |
| `BOTH_SABERKILLEE1` | man | The left hand jumps from the hilt to the other side of the right forearm, at 1.25 seconds. On the woman it moves by 7.0 cm. | 22.2 cm farther than allowed | Both arms are behind the back. The correction changes its way out of the body there. |
| `BOTH_TUSKENATTACK1` | both | The left forearm goes through the right thigh, from 0.50 to 0.60 seconds. | 6.4 cm deeper than in the original on the man, 5.2 cm on the woman | The rifle swings past the outer side of the thigh, and the correction still keeps the left hand on it. |
| `BOTH_SABERKILLER1` | both | The left forearm goes into the belly, from 0.08 to 0.15 seconds. | 6.3 cm deeper than in the original on the man, 4.7 cm on the woman | The clip swings the arm close past the body to the hilt. |
| `BOTH_T7_BR__L`, `BOTH_T7_TL__R` | both | The left upper arm touches the head for about three frames. | up to 6.1 cm deeper than in the original | The clip swings the staff over the head, with the arm close to the face. |
| 59 other clips of Jedi Academy, almost all of them swings over the head, such as `BOTH_S2_S1_TL`, `BOTH_S3_S1_BL`, `BOTH_S3_S1__L`, `BOTH_R3_TL_S1`, `BOTH_T3_BR_TL` and `BOTH_T5_TL_TR` | both | A forearm or an upper arm touches the head for less than 0.1 seconds. | up to 6.9 cm deeper than in the original | The clip leads the arm close past the head, and the new arms are thicker than the original's. |
| `c2d3` and `c2p3` of Darth Malak and Darth Nihilus | man | The left hand arrives at the hilt two or three frames late. | 8.0 cm away | The clip moves the hand by about 8 cm in each frame. |
| Several swings, such as the converted clip `joh_slash` | both | A hilt that the clip turns passes through the left hand or touches the hip for one to four frames. | up to 3.6 cm deeper than in the original | The clip turns the weapon in the hand while the other hand is near it. |
| `p_juhani/pausetrd` | woman | The right elbow turns fast in the first 0.1 second, while the arm is stretched to the side. | 10.6 cm farther than allowed | The clip starts with an arm that is twisted for the skeleton of Juhani, and the correction moves the elbow to its place there. |
| `p_juhani/pause2` | woman | A little skin shows beside one strap at the neck. | 9.3 mm | The clip pulls the neck and the shoulders of Juhani's own skeleton far forward. |
| Every clip with the short sword `w_shortswrd_001` | man | The thumb comes through the thin guard, and a spot of skin shows on the other side. It is about 2 cm wide in the right hand of KOTOR 2. | 5.1 mm deep | The hand is closed close under the guard, and the man's thumb has no room there. The cause was not examined further. |
| `BOTH_P1_S1_TR` and `BOTH_P1_S1_TL`, parries over the head, on the woman. `BOTH_A2_T__B_` and the start of `BOTH_R2_B__S1`, a swing down to a deep crouch, on the man | both | A bulge at the back or the side of the neck, above the strap of the bra on the woman. The man's is a small step. | not measured | The head bends far against the trunk there, and the skin at the base of the neck is pushed out. The cause was not examined further. |
| `BOTH_ATTACK3` and `TORSO_WEAPONREADY3` with a rifle or a heavy blaster | both | The left hand is open or a loose fist under the weapon, with a gap of a few centimetres. On the carbine `w_blstrcrbn_001`, one or two fingers go through the block on its side. | not measured | The clip has one pose for all long guns. The left hand of the game's own body is at the same place. |
| `BOTH_A2__R__L`, the first swing with one blade | man | The left shoulder has a square corner when it is seen from behind, for about 0.1 seconds. | | The left arm lies across the chest there, and the skin of the shoulder does not follow it smoothly. The cause was not examined further. |
| `n_wookief/pause2` | man | One finger goes through the edge of the neck, at 1.5 seconds. | | The hand strokes the chin, and the original's hand reaches into the neck there too. The clip belongs to the Wookiee model. |

A raised shoulder has single points that stand out of the skin by up to 9 mm. This can be seen only from close by.

### Faults of the game in the fight films

The bodies of the game show the same in the same fights, or the game's own skeleton makes the same move. The new bodies do not cause these faults, and nothing was changed.

| What can be seen | When | How it was checked |
|---|---|---|
| The whole body turns to the target in one frame. | At the start of an attack from the standing pose, and while the player runs past the target with a blaster | In a log of the same fights, the hands of the game's own bodies jump by 38 to 102 cm in these frames. |
| The legs move by 20 to 30 cm to another pose and back within 0.2 seconds. | At the start of `BOTH_R2_B__S1`, the return from a swing from top to bottom | The game's own skeleton makes the move, in 6 of 8 repeated fights with one lightsaber. |
| Both arms jump back to the aiming pose in one frame. | At the landing after a somersault with a blaster | The hands of the game's own bodies jump by 32 to 42 cm there, with a rifle and with a heavy blaster. Pistols were not compared. |
| The weapon goes through the tucked body for up to 0.3 seconds. | In the somersault `BOTH_FLIP_F` with any weapon | Films of the game's own bodies show the same with one lightsaber, the vibrosword, the stun baton, the rifle and the heavy blaster. The other weapons were not compared. The measurement of this clip has no weapon in the hand, so the table of results does not hold this case. |
| The blade passes the hip so closely that it seems to go through it. | In the spin at the start of a fight, while a lightsaber, a vibrosword or a stun baton is drawn | Films of the game's own bodies from the side show the same with all three weapons. |
| A foot sinks into the floor up to the ankle. | Where a raised plate lies on the floor of the test room | The boots of the trooper sink into the same plate. The plate that is drawn lies above the floor on which the game lets characters walk. |
| The right arm points straight back and past the middle of the back, for about 0.2 seconds. | At the change from `BOTH_R6_BR_S6` to the stance with two lightsabers | The blade that hits is there too, at most 4.5 cm from the drawn blade, so the hand has to be there. |
| The right foot moves over the floor during a swing. | In the first swing with one blade, `BOTH_S2_S1__R` | The foot of the game's own skeleton makes the same move. The difference is at most 2 cm in each frame. |

### Reasons that the tool found

The clip itself causes these values. A pair can have several reasons, so the numbers add up to more than 1,309.

| Reason | Pairs |
|---|---|
| The clip moves, turns, takes or throws the weapon in the hand | 615 |
| The left hand takes or leaves the weapon in this moment | 247 |
| The clip slides, turns or twists the standing foot, or its own foot hangs over the floor | 388 |
| The clip swings an arm, a blade or a weapon past the body, and it touches the body for less than 0.1 second | 203 |
| The clip turns a joint of an arm by more than 30° in 1/60 second, or a foot as fast | 198 |
| The clip twists a wrist, a hand or an upper arm farther than a real arm can, or bends an elbow to the side | 166 |
| The clip is for a creature and changes the length of a limb | 13 |
| A scanned leg gets as thin at a strongly bent knee | 5 |

### Reasons from a look at the pictures

| Reason | Pairs | Largest value |
|---|---|---|
| An arm touches the body. The body lies on its arm, a hand rests on a thigh or on the chest, or the hands are behind the back and the upper arm lies against the wide muscle there | 77 | 10.0 cm |
| The hands or the forearms touch each other. The character folds the arms, holds the hands together or holds a hilt with both hands | 112 | 3.6 cm |
| A hand or an elbow moves farther in 0.1 second than the check allows. Apart from the faults above, the move is smooth in the pictures | 63 | 22.2 cm |
| A thumb, a finger or the heel of a hand goes deeper into the hilt for a moment, in all but one of these pairs by less than 5 mm | 56 | 13.9 mm |
| The body lies on a bed, on a table or on the floor or gets up from it, and its lowest part is lower or higher than that of the original in this moment | 58 | 9.9 cm |
| A foot slips a little farther than the original's foot while the weight moves off it, or it carries no weight | 39 | 3.7 cm |
| The left hand arrives at the hilt two or three frames late, because the clip moves it there by about 8 cm in each frame | 9 | 8.0 cm |
| A forearm or an upper arm gets thinner where the clip twists it | 18 | 37% |
| A joint turns faster than in the original for one frame, or at the place where the clip starts again | 17 | 24° |
| The palm or the fingertips are a little off the grip, or the palm is turned away from it, while the clip turns the hilt in the hand | 17 | 3.7 cm, 68° |
| A blade or a hilt touches the body in a deep lunge or beside a fuller leg | 5 | 3.8 cm |
| A wrist is bent a little more than 75° on a weapon | 3 | 76° |
| A little skin shows at the edge of a strap | 1 | 9.3 mm |

`motion_audit exceptions` writes the full list, with the clip, the body, the check, the value and the reason of each finding. The section "How to measure" has the command.

### A rule that was rejected

A trial rule let the left hand go of the hilt when its arm would otherwise go through the body. The measurement of 151 clips of Jedi Academy showed fewer arms in the body (41 instead of 49) and more left hands away from the hilt (91 instead of 84). In 27 clips of KOTOR the arms improved from 14 to 10, but the hands away from the hilt went from 24 to 44. Pictures of 15 clips were compared on 29 December 2026. The rule looked better in 4 clips, worse in 7 and equal in 4, so it is not in the code.

## Limits

The owner set these limits. They count for both bodies and for the shortest, tallest, thinnest and heaviest slider settings.

| Check | Limit |
|---|---|
| A planted foot slides | at most 2 cm for each step |
| Its sole is over or under the floor | at most 1 cm |
| The palm is off the grip | at most 1 cm |
| The second hand is off the weapon while the clip holds the weapon with two hands | at most 2 cm |
| A finger goes into the grip | at most 3 mm |
| The drawn blade is away from the blade that hits | at most 10 cm |
| A blade, a hand or an arm goes into the body | at most 3 cm deeper than in the original clip |
| The body reacts to an attack, a jump or a dodge | within 50 ms |
| Joint jumps, collapsed limbs, skin through clothes | none in a picture |

The tool needs a number for the last row. It reports these things, and each report still needs a look at the picture:

- a joint that turns 15° more in 1/60 second than in the original clip,
- a limb that loses 25% of its width,
- skin that comes 2 mm out of the clothes, where one of six cameras sees at least 1 cm² of it,
- clothes that hang 15 mm off the skin, where they lie within 5 mm of it at rest,
- a hand on a weapon whose last three fingertips are more than 1.5 cm off the grip on average,
- a hand on a weapon whose palm is turned more than 60° away from it,
- a wrist that is bent by more than 75° on a weapon,
- a hilt or a gun that goes 3 cm deeper into the body than in the original clip,
- hands or forearms that are more than 1 cm in each other for at least 0.05 second, or more than 3 cm at any moment. This check counts the last 20 cm of each forearm, and only while the wrists are nearer to each other than 45 cm,
- a hand or an elbow that twitches. The tool looks at how far a hand or an elbow moves against the chest within 0.1 second. It compares this way with the farthest way that the clip moves any hand or elbow of the two arms in the same 0.1 second or in the 0.1 second before it. It reports a move that is more than 5 cm longer than twice that way. This check exists since 28 December 2026.

The check for a finger in the grip also counts the palm, the heel and the back of the hand and the 6 cm of the forearm next to the wrist.

The check for an arm in the body counts the other arm, down to its wrist, as a part of the body.

## Rules of the measurement

These rules decide what the tool does not count, or lists with a cause.

- **Clips in the air.** Flips, wall runs, swimming, riding and jumps play without a floor. Their feet are not checked against it. Their behaviour in the game must be checked by eye.
- **Falls, rolls and lying bodies.** A part of the body counts as sunk into the floor, or as floating over it, once that lasts for 0.1 second. Without this rule, 20 of 134 falls of Jedi Academy sank by up to 3.6 cm and 39 floated by up to 4.8 cm, all of them for less than 0.1 second. The first measurement of 22 December 2026 did not have this rule yet.
- **Staged cutscenes.** 92 models of KOTOR 1 hold 2,074 clips for the actors of staged cutscenes, counted on both bodies. The floor of such a scene is not at the model's root: the first scene on the Endar Spire has it about 1 metre lower. Such a clip is therefore measured against KOTOR's own body in the same pose. A foot may slide at most 2 cm farther than the original's foot, and its sole may be at most 1 cm higher or lower than the original's sole.
- **Feet that lie.** A foot whose ball is more than 45° above its heel, or more than 75° below it, belongs to a body on its back or on its belly. It does not have to stand on the floor. The lowest part of the whole body is still measured.
- **Loops.** A clip that repeats is measured after one whole run, because the correction carries a part of the pose from one frame to the next.
- **Feet that hang.** In some clips the original's own foot is more than 1.5 cm over the floor. The new foot may then stay over the floor too, but never higher than the original's. Such a clip is listed with that cause.
- **Jedi Academy's soles.** The clips of Jedi Academy are compared with the soles of Kyle, the body they were made for. Kyle has no toe bone, so his foot stays stiff.
- **Joint jumps.** A thigh may turn as fast as the shin of the original. While the original holds a weapon with both hands, each joint of an arm may turn as fast as the fastest joint of the original's arms.
- **Two hands on a double-bladed lightsaber.** The clip holds it with both hands when the fists are at most 48 cm apart along the hilt. For other weapons that distance is 20 cm.
- **Causes in the clip.** The tool lists a finding with a cause, and does not call it open, when the clip itself does one of the things below within 0.1 second of the finding. The numbers stand in `crates/motion_audit/src/facts.rs`.
    - It moves the weapon in the hand by more than 1 cm. It turns the weapon by more than 25° away from its usual place or from its place in the ready stance.
    - It turns an arm joint by more than 30° in 1/60 second.
    - It twists the wrist by more than 100°, the hand against the upper arm by more than 150°, or the upper arm by more than 120°.
    - It bends the elbow more than 60° to the side of its hinge.
    - It twists the foot by more than 40° against the shin.
    - It slides its own standing foot past the limit, or turns it by more than 10°.
    - Its left hand is just taking the weapon or leaving it, and is at most 6 cm away.
    - It swings an arm, a blade, a hilt or a gun past the body, turning the arm by more than 5° in 1/60 second, and that touches the body for less than 0.1 second.
    - It turns a weapon that both hands hold by more than 5° in 1/60 second, which takes the second arm along.
- **Reasons written by hand.** Some findings have a reason that the tool cannot see. They were looked at in pictures from the front, the side and the back. The reasons of the visible faults begin with the words KNOWN SMALL FAULT or KNOWN VISIBLE FAULT. All reasons that were written by hand are in `crates/motion_audit/src/looked.tsv`, each with the largest value that was looked at. It holds 483 values of 417 pairs. A larger value counts as open again. The list of exceptions marks them with the words "looked at in pictures".
- **Clips for another skeleton.** A clip that changes the length of an arm or a leg by more than 10% was made for a creature. All of its findings are listed with that cause.
- **Bent knees.** A scanned leg loses 11% of its width at a bend of 100° and 29% at 147°. The limit for the knee follows these values, plus 3%.
- **Blades.** The distance between the drawn blade and the blade that hits is judged during cuts.

## How the correction works

A clip was made for one body: a retail body of KOTOR, Kyle of Jedi Academy, or a mannequin. The crate `crates/body_motion` corrects the finished pose of a new body in every frame. It runs after all clips were laid over each other, so it serves every kind of clip. A body that is more than 20 metres away from the camera stays as the clip has it. It changes only what is drawn. Damage, hit timing and the rules of a fight never see it.

1. **Feet.** A sole that stands still in the clip stands still on the ground. The body is raised or lowered so that the soles meet the floor.
   In a staged cutscene each foot goes to the place where KOTOR's own body has it. A standing body moves with its feet, and a sitting body stays on its seat. An actor who kneels has the knees where the original has them, and the shins turn about the knees.
   Where a clip bends a knee a little the wrong way, the knee is brought forward.
   A foot behind a knee on the floor turns about that knee and rolls on its toes, so it does not slide while the character kneels down or stands up.
2. **Hands.** The hands are fitted to each weapon once, when the character draws it. The first hand closes after a quick fit, and the exact fit follows. Both run in the background, for about a second on a computer that has nothing else to do.
   The weapon moves in the hand until the palm touches it. It may also slide along its handle. The vibrosword `w_vbroswrd_006` has its hilt 3 cm beside its origin and its cross-guard almost 4 cm nearer to it than the other vibroswords. The hand goes to the real middle of such a hilt and stays under the guard, while the sword stays where it is. In a hand that is strongly bent, a hilt lies slanted across the palm, as it does in a real hand. Then each finger bends until every part of it lies on the grip. Where a bent wrist meets the hilt, the hand gives way by at most 12 mm. A weapon that does not hit anything turns back by at most 46° when the wrist would bend more than 72°. A left hand that holds the right hand's weapon turns back by at most 28° when its wrist would bend more than 74°. The weapon stays where it is, and the fingers close round it again. The hand that waits for a thrown weapon stays open. The end of the thumb of a hand on a hilt goes at least 50° round the hilt. Before this rule, the thumb stayed behind wide hilts. The thumb of a hand on a gun goes round the other side of the grip than the fingers and stays out of the gun. When the end of the thumb would reach less than 12 mm round the grip, the gun is tried again up to 11 mm farther out of the palm and up to 18 mm nearer to the ends of the fingers. The bones of each finger stay at least 2 mm outside of the weapon, so no finger goes through a thin grip. No finger curls up beside the grip. A hand that holds nothing follows the fingers of Jedi Academy's body in a clip of that game. Where that clip does not move the fingers, the hand is at ease. The fingers of every empty hand bend about the natural hinges of their joints. Where one of them would still go into the body after the arm has moved, it bends or spreads out of it. The first pose of a clip is worked out several times before it is shown, because the hands have no pose before it to start from. In the frames after that, a finger that still lies well on the grip stays as it is, and one finger in turn closes anew in each frame. This saves time and changes no value by more than about 1 mm.
3. **Arms.** A forearm or a hand that goes into the body is pushed out. The correction knows the body as a grid of points with a distance of 2 cm. Each point follows the same bones as the skin next to it, so the depth is also right at a bent hip and at the edge of the chest under a raised arm. It differs from the real skin by 5 mm on average. The elbow and the wrist share the way. The upper half of the upper arm may stay in the flank by a few centimetres, because no turn of the elbow takes it away. The hand and the forearm are pushed out in that case too. A hand that would go into the head is kept in front of the face or beside the head. The arms look a short time ahead in the clip, so they start to move before the forearm meets the body. The correction turns an arm by at most 7 radians in a second, and an arm whose hand is on the other hand's weapon by at most 12.
   An elbow may swing out by up to 74° so that the wrist bends less. It is not raised over the shoulder for that.
   A hilt or a gun that goes into the body is moved out of it together with the hand, by at most 10 cm. While the weapon hits, that is at most 4 cm.
   Both hands and forearms stay out of each other. The left one goes round the right one, by at most 12 cm. A left hand with a weapon of its own moves by at most 5 cm.
   When both hands are empty, the right hand can give way too. It does so when the left one would have to go more than 5 cm, when its own way is at least 3 cm shorter, and when both were so for 0.1 second. In the clip `BOTH_CHOKE1` both hands clutch the throat, and the left hand has no room between the right one and the throat. Before this rule the left hand stood beside the face.
   Folded arms need more than that. The left forearm goes out to the front of the chest. The right hand, which the clip lays on the left upper arm, then comes out of that arm by at most 5 cm, and the left hand goes along with it.
   A hand that rests on a hip or behind the back goes round the hip and not through the pelvis. A hand that has crossed the front of the body goes round the front instead. A hand that lets go of a hilt also goes round the body. A hand or a forearm in a thigh leaves it on the side of its own shoulder.
   A hand that the clip moves past the hips goes round their outer side, from the back to the front, even where the clip moves it through them.
   In a quiet pose the nearest way out of the body can change from one frame to the next. Before 28 December 2026 an arm then jumped by up to 25 cm, for example with folded arms or with a hand behind the back. The correction now watches how fast the clip moves each arm. While an arm is quiet, it keeps the way that it has, unless another way is much shorter, and it moves the hand by at most about 3 cm in 0.1 second. A clip that moves the arm faster than 1.5 metres in a second has no such limit.
   An arm that the clip moves by at least 0.4 metres in a second takes the best way out of the body in every frame. When that way has just changed by more than 9 cm, the arm prefers its present way for the next 0.4 seconds. It therefore does not swing to and fro between two ways that are almost equally good.
   The search for the way out counts the deepest point of the upper arm and also 30% of the average depth of all its points. The deepest point often lies in the muscles of the shoulder, where no turn of the arm changes it. The average shows whether the rest of the arm is in the head. An average depth of more than 1.2 cm counts three times on top of that, because so much of the arm is then out of sight. Without this rule the man's right upper arm went through his back in `BOTH_SABERKILLEE1`, where the clip has both arms behind the back.
   The upper arm of the man lies against the wide muscle of his back. No move of the hand takes it out of there completely. The hand therefore moves far only when that frees the arm. Before this rule, a hand behind the back stood 13 cm away from the body.
   A left hand that the clip has between the back and the right hand comes out of the back by at most 8 cm, and the right hand gives way.
   An elbow does not go through the head. When an arm is more than 3 cm deep in the body, getting it out counts three times as much as a straight wrist.
   A gun stays fully outside of the skin. A hilt may press up to 8 mm into it, as it does into real flesh. The bowcaster had its stock in the chest before this rule.
   In the game the body also turned its legs up to 180° against its chest when the look direction jumped. The engine now stops that turn at 75° for every character (`WAIST` in `crates/asset_ja/src/angles.rs`, Q-0013 in `QUIRKS.md`). Only the drawn body changes. The fight still counts with the old value.
4. **Second hand.** While the clip has the left hand near the weapon, the left hand takes hold of it. The clips of KOTOR for double-bladed weapons put the left hand up to 15 cm past the end of a double-bladed lightsaber's hilt, on the blade. That hand is brought back onto the hilt. For Jedi Academy, Kyle's own hands say whether he holds the hilt with both.
   The left hand takes more room beside the right hand when the two would be in each other. That is up to 4.5 cm. When the left arm is too short, the chest turns by up to 20°, and both hands move together by up to 4 cm.
   A clip sometimes turns the left hand round on the hilt. The hand then goes round the hilt and not through it. While it is on its way, its fingers and its thumb bend or spread out of the way of the hilt.
5. **Guns that look down.** In the game a gun points where the character looks. A gun that points down came back toward the body, so the hands went into the belly. The grip now stays ahead of the middle between the shoulders: 12 cm for a ready pistol in one hand, 27 cm for a pistol in both hands and 16 cm for a gun with a stock. These distances are for a body with arms of the player's length, and they grow and shrink with the length of the arms. KOTOR's own bodies hold their guns in the same way (`before_belly` in `crates/game/src/fp_hands.rs`).
   A drawn gun that nobody aims is also seen from outside. Its barrel points at most 55° down and 65° up.
6. **Hands on the floor.** A free hand near the floor opens, and its palm turns to the floor.
7. **Extra bones.** Bones that no clip knows spread the twist along the arms and legs and take half of the bend of each joint. The skin is fitted to them in `tools/mpfb_mannequin/joint_skin.py`. The fit has two stages. The first stage fits each point of the skin on its own, and the second stage also compares it with its neighbours. Without that comparison, single points stood out of the moved skin by up to 14.6 mm, and the outline of a thigh or a shoulder had corners. Seven clips of KOTOR 1 show the difference. The woman had 92 points that stand out by more than 3 mm, and now has 29. The man had 136, and now has 25. The largest one is 9.0 mm, on the man at 0.53 s of `c2a1`. A fit with only the second stage made the man's knee thinner, so the first stage came back. When a clip turns an arm around by more than half a turn, the extra bones remember which way it went, so the skin does not snap back.

## What the correction costs

The correction runs on the processor. The game spreads the bodies of a crowd over several processor cores. The cost of one body was measured on 18 lightsaber clips, which are the most expensive kind, while other programs were also running. The mean cost for each body and frame was 1.82 ms with the ordinary release build. Two changes brought it down to 1.30 ms. A finger that lies well is no longer closed anew in every frame, and the search for a free elbow stops as soon as a way is worse than the best one. With the build that players get, the mean was 1.05 ms on 27 December 2026. The final code of 28 December costs a little more, because it also watches how fast each arm moves. Both versions were run in turn on a computer that other programs kept full. The mean was 1.19 ms for the final code and 1.07 ms for the one before it. Half of all frames took less than 0.94 ms, and 90% took less than 2.4 ms. The code of 29 December was not compared in turn with the older code. In two filmed fights on a computer that was full of other work, the log wrote means of 1.14 and 4.98 ms for each body with one lightsaber and 3.03 ms with the double-bladed lightsaber. The longest frame took 38 ms. `KJK_SETTLE_TIMES=1` writes the times of a running game into its log.

## How to measure

The tool reads the installed games and a mod folder with the new bodies. It needs no graphics card.

```bash
cargo build --release -p motion_audit
A=target/release/motion_audit.exe
$A run mod=<mod folder> out=now.json scenes       # every clip on both bodies, with the corrections
$A run mod=<mod folder> out=before.json scenes raw  # the same without the corrections
$A run mod=<mod folder> games=k1 only=run=,g2r1=  # single clips
$A film pictures 6 2.0 body mod=<mod folder> only=c2a1=  # a sheet of pictures: front, side, back, original
$A worst now.json FootSlide 20                    # the worst clips of one check
$A why FootSlide mod=<mod folder> only=c2a1=      # the worst moment, without each step of the correction
$A holes 12 mod=<mod folder> only=c2a1=           # places where a camera sees through the skin
$A armoury k1 mod=<mod folder>                    # the hands round every weapon of a game
$A corners 60 mod=<mod folder> only=walk=         # single points that stand out of the moved skin
$A run mod=<mod folder> games=none modern=<list> out=modern.json  # converted clips
$A plan before.json now.json                      # the table below
$A exceptions now.json                            # the list of exceptions, with the reason of each
```

The fit of the skin needs poses from real clips. They come from the games, so they stay out of the repository:

```bash
$A turns mod=<mod folder> games=k1 bodies=woman raw out=<work folder>/joint_poses/female_k1.json
```

## Every weapon of the games

`$A armoury` closes both bodies' hands round every weapon model that `baseitems.2da` names, 107 in KOTOR 1 and 134 in KOTOR 2. Six more models in each game have no shape. The check uses the body at rest. It was made again on 29 December 2026 with the final code.

The right hand and the left hand were both checked. No palm is more than 7.5 mm off the grip, and the limit is 1 cm. No finger of the woman is past the limit of 3 mm. These fingers of the man are past it:

| Weapon | Game | Hand | Depth |
|---|---|---|---|
| `w_shortswrd_001` | KOTOR 1 | right, left | 3.3 mm, 4.7 mm |
| `w_shortswrd_001` | KOTOR 2 | right, left | 5.1 mm, 4.7 mm |
| `w_vbroshort_001` | KOTOR 1, KOTOR 2 | right | 4.2 mm, 4.1 mm |
| `w_lngswrd_001` | KOTOR 2 | right | 3.3 mm |
| `w_lngswrd_001` | both | left | 3.5 mm |
| `w_lngswrd_004` | both | right, left | 3.1 mm, 3.8 mm |
| `w_lngswrd_005` | KOTOR 2 | right | 3.4 mm |
| `w_lngswrd_005` | both | left | 4.3 mm |
| `w_blstrpstl_009` | KOTOR 1 | left | 3.3 mm |

**One of these is a small visible fault.** The thumb of the man comes through the thin guard of the short sword `w_shortswrd_001`. On the other side of the guard a spot of skin shows. It is about 2 cm wide in the right hand of KOTOR 2 and about 1 cm wide in the left hand. In the pictures all other hands of this table look closed round the grip.

`w_blstrpstl_014` of KOTOR 2 is a deck of cards in the place of a pistol. A hand holds it like a fan of cards, and the little finger of the woman's left hand stays 28 mm away from it. No clip was made for it.

The equipment agent makes new models for the weapons. Their shapes were checked in the same way on 28 December 2026 with older code, 172 of them in KOTOR 1 and the full set of KOTOR 2. The right hand of the man goes 3.1 mm into the repeating blaster `w_rptnblstr_001`, and 3.3 mm into the short vibroblades `w_vbroshort_001` and `_002`. The left hand of the woman goes 3.5 mm and 4.0 mm into the heavy blasters `w_hvyblstr_002` and `_005`. The left hand of the man goes 3.2 to 3.3 mm into the heavy blasters `w_hvyblstr_001`, `_002`, `_004` and `_005`. The new deck of cards of KOTOR 2 is the only model with a visible fault. One fingertip pokes through a card, by 6.3 mm on the woman and 12.6 mm on the man.

## Modern clips

`kjk anim retarget` turns clips for Unreal's skeleton, for Mixamo's skeleton and from motion capture into KOTOR clips, with fingers and the movement of the root. The clips themselves are not in the repository. A list names them, with the time of each part that is used and the weapon it needs. The word `mirror` in that list swaps left and right, for a clip of a left-handed person. The clips come from these sources:

| License | Sources |
|---|---|
| CC0 | KinemIQ, Mesh2Motion, Vuena, KayKit, Kenney, johnisking |
| MIT | Microsoft Rocketbox |
| CC BY 4.0 | 100STYLE by Ian Mason, Sebastian Starke and Taku Komura |
| Terms of the CMU motion capture database | CMU. The clips may be part of a sold product, but they may not be sold on their own. |

## The shortest, tallest, thinnest and heaviest bodies

135 clips were measured on both bodies at each end of these sliders, which are 270 pairs for each end. The measurement was made again on 29 December 2026 with the final code.

The height slider of the character creator only makes the head larger or smaller. The shortest and the tallest body are therefore the normal body with a head that is 3.5% larger or smaller.

The tool finds no reason of its own for 12 pairs of the shortest body, 11 of the tallest, 13 of the thinnest and 13 of the heaviest. These are the values:

| Clip | Body | Largest value | On which bodies | Reason |
|---|---|---|---|---|
| `kneel` | woman | the left foot turns 21° where the clip starts again | all four and the normal body | The clip starts with a foot that is twisted by more than 110° against the shin. |
| `c2d1` | man | a finger goes 3.2 mm into the hilt | shortest, tallest, thinnest and the normal body | The value is 0.2 mm past the limit for one moment. No picture can show that. |
| `c3a1` | man | the hands are 1.5 cm in each other | all four and the normal body | Both hands lie side by side on the hilt, and their fingers overlap a little. |
| `BOTH_ROLL_F` | woman | the body floats 1.08 cm over the floor | shortest, tallest, thinnest and the normal body | The body rolls, and its lowest part changes in this moment. |
| `BOTH_STAND4` | man | the left upper arm goes 4.0 cm deeper into the back | only the thinnest | The character holds the hands behind the back, and the upper arm lies against the wide muscle there. It looks like an ordinary fold of skin. |
| `rbx_clap` | woman | the hands are 1.7 cm in each other | shortest, tallest, thinnest and the normal body | The character claps. |
| `mix_death` | both | the left hand moves up to 6.6 cm farther in 0.1 second than the check allows | all four and the normal body | The arm gives way to the body while the character falls. The move is smooth in every frame. |
| `kay_slice` | woman | the left hand moves up to 5.8 cm farther in 0.1 second than the check allows | all four and the normal body | The hand gives way to the turning staff. The pictures show no jump. |
| `cmu_crouch` | woman | a hand moves up to 7.5 cm farther in 0.1 second than the check allows | all four and the normal body, largest on the heaviest | The arm gives way to the raised thigh. The move is smooth in every frame. |
| `kay_dual` | man | a finger goes 3.4 mm into the hilt | all four and the normal body | The clip turns the hilt in the opening hand. |
| `sty_walk` | man | the left foot slides 2.1 cm | all four and the normal body | The recorded person slides by 1.8 cm in the same step. |
| `joh_slash` | man | the hilt goes up to 4.0 cm deeper into the body | shortest, thinnest, heaviest and the normal body | The clip swings the weapon past the body, and the hilt touches the hip for a moment. |
| `cmu_ue_run` | man | the right forearm goes 4.3 cm deeper into the thigh | only the heaviest | The arm swings past a much wider hip. |
| `m2m_combo` (5.0 mm), `BOTH_MEDITATE` (4.3 mm), `getupdead` (2.6 mm) | man | the skin of the belly lies up to 5.0 mm over the waistband | only the heaviest | The clips bend the waist far. It looks like a heavy belly that folds over a waistband. |

The heaviest woman also has **a small visible fault** without a value past a limit. The leg edge of the briefs looks ragged in the fold of the hip for a moment, in `BOTH_WALL_RUN_RIGHT` at 0.12 seconds and in `ue_roll` at 0.70 seconds. The underwear is fitted to the skin of the normal body.

## Slits in deep folds

`$A holes` looks for places where a camera sees through the skin. In clips for humans the largest ones lie in deep folds: up to 6.4 cm² in the groin of the man in flips, 4.2 cm² in a bent elbow, and 3 to 4 cm² in an armpit. They are thin dark red lines in the pictures of the tool. None was seen in the films of the game.

## Steep slopes

The engine draws every body lower on a slope than the box that the fight counts with. On a slope of 33° that is up to 40 cm, and an arm can only make up for 30 cm. A new body is therefore raised by the rest, and its feet reach down to the floor. The slope stances of Jedi Academy lower the hips for the slope as well. A new body does not take both, so it no longer squats on the ground. On this slope the drawn hilt is at most 5.2 cm away from the hilt that hits in a cut. In the ready stance the drawn blade sways with the breath of the character, which moves its tip by up to 15 cm. The bodies of KOTOR are drawn as before. Their hilt is up to 36 cm away in a cut there.

## Measurements of every clip group

Each row gives the worst value in the group. A value past its limit is bold, with the number of clips that are past it. "before" is the measurement of the bodies of version 9 without any correction, of 22 December 2026. "now" is the last measurement of all clips, of 29 December 2026.

| Game | Clip group | When | Clips on both bodies | Pass | Listed | Open | Foot slides | Sole over, under the floor | Body under, over the floor | Palm, finger off the grip | Fingertips off the grip, palm turned away | Finger in the grip | Second hand off, in the weapon | Arm, blade, hilt or gun in the body | Hands in each other | Wrist bent | Joint jumps, loop jumps | Arm twitches | Limb collapses | Skin through clothes, clothes off the skin |
|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|
| Jedi Academy | blaster | before | 46 | 2 | 0 | 44 | **7.4 cm** (10, open 10) | 0.0 cm, **3.1 cm** (30, open 30) | **4.2 cm** (40, open 40) | 0.0 cm, 0.7 cm |  | **15.0 mm** (38, open 38) |  | **7.0 cm** (12, open 12) |  |  | **19°** (2, open 2), 0° |  | **49%** (15, open 15) | **14.9 mm** (8, open 8) |
| Jedi Academy | blaster | now | 46 | 34 | 12 | 0 | **2.4 cm** (2, open 0) | 0.0 cm, 0.3 cm | 0.0 cm, 0.0 cm | 0.3 cm, 0.0 cm | 0.0 cm, 32° | 2.3 mm |  | **6.4 cm** (2, open 0), **4.8 cm** (2, open 0) | 0.5 cm | 72° | 13°, 0° | 1.6 cm | **31%** (8, open 0) | 0.0 mm, 2.1 mm |
| Jedi Academy | block | before | 150 | 0 | 0 | 150 | **9.6 cm** (52, open 52) | 0.6 cm, **7.8 cm** (76, open 76) | **6.1 cm** (123, open 123) | 0.2 cm, 0.2 cm |  | **17.4 mm** (148, open 148) | **6.9 cm** (2, open 2), **14.3 mm** (12, open 12) | **6.7 cm** (17, open 17), **7.6 cm** (2, open 2) |  |  | **153°** (21, open 21) |  | **71%** (58, open 58) | **15.0 mm** (61, open 61) |
| Jedi Academy | block | now | 150 | 112 | 38 | 0 | **4.2 cm** (10, open 0) | 0.0 cm, 0.3 cm | 0.3 cm, 0.0 cm | **3.2 cm** (9, open 0), **6.7 cm** (10, open 0) | **8.0 cm** (13, open 0), **99°** (6, open 0) | **19.0 mm** (10, open 0) | **2.6 cm** (1, open 0), 2.9 mm | **5.0 cm** (2, open 0), **3.4 cm** (1, open 0), **3.8 cm** (1, open 0) | **1.3 cm** (2, open 0) | 72° | 11° | **9.1 cm** (2, open 0) | **41%** (14, open 0) | 2.0 mm, 2.6 mm |
| Jedi Academy | climb | before | 10 | 5 | 0 | 5 |  |  | **3.9 cm** (5, open 5) | 0.0 cm, 0.0 cm |  | **14.5 mm** (2, open 2) |  | 0.0 cm |  |  | **15°** (1, open 1) |  | 23% | 1.4 mm |
| Jedi Academy | climb | now | 10 | 9 | 1 | 0 |  |  |  | 0.7 cm, 0.3 cm | 0.1 cm, 33° | **3.3 mm** (1, open 0) |  | 0.0 cm, 0.0 cm | 0.0 cm | 61° | 7° | 0.0 cm | 20% | 0.0 mm, 1.7 mm |
| Jedi Academy | crouch | before | 26 | 0 | 0 | 26 | **8.6 cm** (6, open 6) | 0.2 cm, **10.4 cm** (12, open 12) | **6.9 cm** (26, open 26) | 0.0 cm, 0.0 cm |  | **14.5 mm** (2, open 2) | **4.7 cm** (2, open 2), **14.3 mm** (2, open 2) | **7.5 cm** (4, open 4) |  |  | **17°** (1, open 1), 3° |  | **46%** (11, open 11) | **14.9 mm** (11, open 11) |
| Jedi Academy | crouch | now | 26 | 24 | 2 | 0 | **3.5 cm** (2, open 0) | 0.0 cm, 0.3 cm | 0.9 cm, 0.0 cm | **1.8 cm** (1, open 0), 0.2 cm | **3.5 cm** (2, open 0), 39° | **3.3 mm** (1, open 0) | 0.3 cm, **4.4 mm** (2, open 0) | **5.6 cm** (2, open 0), 0.3 cm | 1.0 cm | 59° | 12°, 9° | 1.6 cm | **38%** (2, open 0) | 0.0 mm, 2.1 mm |
| Jedi Academy | death | before | 100 | 1 | 0 | 99 | **18.0 cm** (31, open 31) | 0.0 cm, **12.1 cm** (64, open 64) | **28.1 cm** (97, open 97) |  |  |  |  | **7.0 cm** (23, open 23) |  |  | **23°** (2, open 2), 0° |  | **46%** (34, open 34) | **15.0 mm** (43, open 43) |
| Jedi Academy | death | now | 100 | 83 | 17 | 0 | **8.2 cm** (9, open 0) | **1.7 cm** (2, open 0), 0.9 cm | 0.7 cm, **1.4 cm** (2, open 0) |  |  |  |  | **8.5 cm** (9, open 0), 0.0 cm | 0.4 cm |  | 9°, 8° | 3.4 cm | 23% | 0.0 mm, 2.7 mm |
| Jedi Academy | dodge | before | 24 | 2 | 0 | 22 |  |  | **2.5 cm** (19, open 19) |  |  |  |  | **4.3 cm** (1, open 1) |  |  | 6° |  | 18% | **6.7 mm** (8, open 8) |
| Jedi Academy | dodge | now | 24 | 24 | 0 | 0 |  |  | 0.1 cm, 0.0 cm |  |  |  |  | 0.0 cm, 0.0 cm | 0.0 cm |  | 8° | 0.0 cm | 13% | 0.0 mm, 1.4 mm |
| Jedi Academy | fall | before | 16 | 9 | 0 | 7 |  |  | **1.4 cm** (2, open 2) |  |  |  |  | 0.0 cm |  |  | 0° |  | **27%** (3, open 3) | **2.5 mm** (2, open 2) |
| Jedi Academy | fall | now | 16 | 16 | 0 | 0 |  |  |  |  |  |  |  | 0.0 cm, 0.0 cm | 0.0 cm |  | 1° |  | 20% | 0.0 mm, 1.9 mm |
| Jedi Academy | fists | before | 4 | 0 | 0 | 4 | **2.0 cm** (1, open 1) | 0.0 cm, **3.5 cm** (4, open 4) | **1.3 cm** (4, open 4) |  |  |  |  | 2.1 cm |  |  | 4° |  | 15% | 0.0 mm |
| Jedi Academy | fists | now | 4 | 4 | 0 | 0 | 0.8 cm | 0.0 cm, 0.3 cm | 0.0 cm, 0.0 cm |  |  |  |  | 0.0 cm, 0.0 cm | 0.0 cm |  | 6° | 0.0 cm | 12% | 0.0 mm, 1.3 mm |
| Jedi Academy | flip | before | 100 | 2 | 0 | 98 | **5.6 cm** (2, open 2) | **1.3 cm** (1, open 1), **4.6 cm** (8, open 8) | **19.0 cm** (64, open 64) | 0.0 cm, 0.0 cm |  | **17.4 mm** (20, open 20) |  | **5.9 cm** (15, open 15), 2.8 cm |  |  | **19°** (7, open 7) |  | **77%** (73, open 73) | **15.0 mm** (48, open 48) |
| Jedi Academy | flip | now | 100 | 77 | 23 | 0 | 0.1 cm | 0.0 cm, 0.1 cm | 0.0 cm, 0.3 cm | **2.5 cm** (2, open 0), **5.9 cm** (2, open 0) | **5.0 cm** (2, open 0), **84°** (2, open 0) | **19.3 mm** (2, open 0) |  | **5.3 cm** (6, open 0), **3.9 cm** (1, open 0), **6.6 cm** (6, open 0) | 0.0 cm | 59° | 12° | **5.0 cm** (1, open 0) | **34%** (10, open 0) | 1.4 mm, 3.8 mm |
| Jedi Academy | force | before | 84 | 0 | 0 | 84 | **15.1 cm** (28, open 28) | 0.5 cm, **11.0 cm** (74, open 74) | **9.8 cm** (74, open 74) | 0.0 cm, 0.0 cm |  | **14.5 mm** (2, open 2) | **4.4 cm** (2, open 2), **15.4 mm** (2, open 2) | **5.4 cm** (23, open 23) |  |  | **27°** (4, open 4), 0° |  | **60%** (15, open 15) | **15.0 mm** (17, open 17) |
| Jedi Academy | force | now | 84 | 64 | 20 | 0 | **5.6 cm** (13, open 0) | 0.0 cm, 0.3 cm | 0.1 cm, 0.0 cm | 0.9 cm, 0.1 cm | **4.6 cm** (2, open 0), 47° | 2.8 mm | **5.0 cm** (2, open 0), **3.2 mm** (1, open 0) | **4.6 cm** (5, open 0), 0.6 cm | **1.6 cm** (2, open 0) | 57° | 13°, 1° | 2.9 cm | **35%** (3, open 0) | 0.0 mm, 2.5 mm |
| Jedi Academy | get up | before | 46 | 0 | 0 | 46 | **5.0 cm** (6, open 6) | 0.0 cm, **5.9 cm** (14, open 14) | **12.2 cm** (45, open 45) |  |  |  |  | **6.0 cm** (13, open 13) |  |  | **22°** (5, open 5) |  | **63%** (29, open 29) | **15.0 mm** (21, open 21) |
| Jedi Academy | get up | now | 46 | 35 | 11 | 0 | 0.6 cm | 0.0 cm, 0.3 cm | 0.1 cm, **1.0 cm** (1, open 0) |  |  |  |  | **6.8 cm** (9, open 0), 0.0 cm | 0.0 cm |  | 14° | 4.1 cm | **38%** (10, open 0) | 0.0 mm, 3.4 mm |
| Jedi Academy | grenade | before | 4 | 0 | 0 | 4 | **3.1 cm** (2, open 2) | 0.0 cm, **2.8 cm** (4, open 4) | **1.3 cm** (2, open 2) |  |  |  |  | 1.3 cm |  |  | 12° |  | **31%** (4, open 4) | **6.4 mm** (2, open 2) |
| Jedi Academy | grenade | now | 4 | 4 | 0 | 0 | 1.0 cm | 0.0 cm, 0.3 cm | 0.0 cm, 0.0 cm |  |  |  |  | 0.0 cm, 0.0 cm | 0.0 cm |  | 3° | 0.0 cm | 18% | 0.0 mm, 1.4 mm |
| Jedi Academy | hit | before | 72 | 0 | 0 | 72 | **11.6 cm** (22, open 22) | 0.1 cm, **13.7 cm** (53, open 53) | **8.3 cm** (58, open 58) |  |  |  |  | **6.6 cm** (16, open 16) |  |  | 13°, 4° |  | **66%** (9, open 9) | **15.0 mm** (16, open 16) |
| Jedi Academy | hit | now | 72 | 68 | 4 | 0 | **5.5 cm** (2, open 0) | 0.9 cm, 0.3 cm | 0.3 cm, 0.2 cm |  |  |  |  | **4.8 cm** (4, open 0), 0.0 cm | 0.5 cm |  | 9°, 12° | 4.7 cm | 24% | 0.0 mm, 2.3 mm |
| Jedi Academy | jump | before | 42 | 2 | 0 | 40 | **4.0 cm** (3, open 3) | 0.0 cm, **2.2 cm** (4, open 4) | **3.6 cm** (38, open 38) |  |  |  |  | **4.3 cm** (2, open 2) |  |  | 13° |  | **34%** (6, open 6) | **15.0 mm** (10, open 10) |
| Jedi Academy | jump | now | 42 | 42 | 0 | 0 | 0.5 cm | 0.0 cm, 0.1 cm | 0.0 cm, 0.0 cm |  |  |  |  | 1.7 cm, 0.0 cm | 0.0 cm |  | 7° | 0.0 cm | 21% | 0.0 mm, 2.5 mm |
| Jedi Academy | kick | before | 24 | 0 | 0 | 24 | **11.8 cm** (6, open 6) | 0.0 cm, **8.4 cm** (10, open 10) | **5.9 cm** (16, open 16) | 0.0 cm, 0.0 cm |  | **17.4 mm** (24, open 24) |  | 2.6 cm |  |  | **19°** (4, open 4) |  | **60%** (15, open 15) | **15.0 mm** (15, open 15) |
| Jedi Academy | kick | now | 24 | 18 | 6 | 0 | **3.0 cm** (2, open 0) | 0.0 cm, 0.3 cm | 0.1 cm, 0.0 cm | 0.2 cm, 0.2 cm | 0.1 cm, 36° | 2.6 mm |  | **3.6 cm** (1, open 0), 0.0 cm | 0.0 cm | 56° | 8° | **10.8 cm** (1, open 0) | **31%** (2, open 0) | 0.3 mm, 4.6 mm |
| Jedi Academy | lock | before | 252 | 3 | 0 | 249 | **25.4 cm** (119, open 119) | 0.5 cm, **8.3 cm** (217, open 217) | **16.0 cm** (183, open 183) | **100.0 cm** (16, open 16), **100.0 cm** (16, open 16) |  | **17.9 mm** (212, open 212) | **9.1 cm** (28, open 28), **19.1 mm** (65, open 65) | **9.3 cm** (74, open 74), **4.2 cm** (3, open 3) |  |  | **166°** (51, open 51) |  | **63%** (93, open 93) | **15.0 mm** (88, open 88) |
| Jedi Academy | lock | now | 252 | 145 | 107 | 0 | **13.2 cm** (29, open 0) | 0.6 cm, 0.3 cm | **1.7 cm** (1, open 0), 0.0 cm | **100.0 cm** (26, open 0), **100.0 cm** (23, open 0) | **100.0 cm** (52, open 0), **92°** (10, open 0) | **15.9 mm** (15, open 0) | **5.4 cm** (17, open 0), **4.1 mm** (9, open 0) | **6.3 cm** (9, open 0), **3.9 cm** (2, open 0), 1.6 cm | **3.2 cm** (16, open 0) | 73° | **21°** (1, open 0) | **22.2 cm** (11, open 0) | **40%** (18, open 0) | 0.0 mm, 2.9 mm |
| Jedi Academy | lying | before | 66 | 3 | 0 | 63 | **12.3 cm** (2, open 2) | 0.0 cm, **8.5 cm** (6, open 6) | **24.5 cm** (59, open 59) |  |  |  |  | **7.6 cm** (4, open 4) |  |  | 13° |  | **43%** (9, open 9) | **14.9 mm** (16, open 16) |
| Jedi Academy | lying | now | 66 | 61 | 5 | 0 | **5.7 cm** (2, open 0) | **1.3 cm** (1, open 0), 0.3 cm | 0.2 cm, 0.9 cm |  |  |  |  | **3.8 cm** (1, open 0), 0.0 cm | **1.3 cm** (1, open 0) |  | 7° | 1.0 cm | 22% | 0.0 mm, 2.5 mm |
| Jedi Academy | other | before | 40 | 0 | 0 | 40 | **6.9 cm** (8, open 8) | 0.0 cm, **7.1 cm** (18, open 18) | **11.1 cm** (40, open 40) | 0.0 cm, 0.0 cm |  | **14.5 mm** (4, open 4) | **5.7 cm** (2, open 2), **14.5 mm** (2, open 2) | **6.7 cm** (21, open 21), **3.1 cm** (1, open 1) |  |  | 13° |  | **77%** (24, open 24) | **15.0 mm** (2, open 2) |
| Jedi Academy | other | now | 40 | 23 | 17 | 0 | **5.7 cm** (2, open 0) | 0.0 cm, 0.1 cm | 0.1 cm, 0.0 cm | 0.6 cm, 0.1 cm | **3.4 cm** (2, open 0), 58° | 2.9 mm | 1.0 cm, 2.5 mm | **5.9 cm** (3, open 0), 2.6 cm, **5.5 cm** (2, open 0) | **2.7 cm** (2, open 0) | 63° | 15° | 2.8 cm | **41%** (12, open 0) | 0.0 mm, 2.2 mm |
| Jedi Academy | ride | before | 136 | 39 | 0 | 97 | **5.3 cm** (11, open 11) | 0.0 cm, **118.3 cm** (51, open 51) | **23.7 cm** (50, open 50) |  |  |  |  | **4.6 cm** (11, open 11) |  |  | **19°** (5, open 5), 0° |  | **48%** (23, open 23) | **15.0 mm** (51, open 51) |
| Jedi Academy | ride | now | 136 | 126 | 10 | 0 |  |  |  |  |  |  |  | **4.9 cm** (6, open 0), 0.0 cm | 0.2 cm |  | 8°, 1° | **9.4 cm** (3, open 0) | **30%** (2, open 0) | 0.0 mm, 4.5 mm |
| Jedi Academy | roll | before | 10 | 0 | 0 | 10 |  |  | **8.5 cm** (10, open 10) | 0.0 cm, 0.0 cm |  | **14.5 mm** (2, open 2) |  | 1.4 cm |  |  | **21°** (1, open 1) |  | **44%** (7, open 7) | **15.0 mm** (5, open 5) |
| Jedi Academy | roll | now | 10 | 9 | 1 | 0 |  |  | 0.0 cm, **1.0 cm** (1, open 0) | 0.5 cm, 0.0 cm | 0.1 cm, 33° | 2.7 mm |  | 0.9 cm, 0.0 cm | 0.0 cm | 50° | 11° | 0.0 cm | 23% | 0.0 mm, 2.0 mm |
| Jedi Academy | run | before | 22 | 0 | 0 | 22 | **2.2 cm** (2, open 2) | 0.0 cm, **2.4 cm** (12, open 12) | **3.1 cm** (22, open 22) | 0.2 cm, 0.3 cm |  | **17.4 mm** (14, open 14) |  | 0.9 cm |  |  | 14°, 7° |  | **26%** (2, open 2) | **14.1 mm** (2, open 2) |
| Jedi Academy | run | now | 22 | 22 | 0 | 0 | 0.9 cm | 0.0 cm, 0.1 cm | 0.1 cm, 0.0 cm | 0.8 cm, 0.0 cm | 0.1 cm, 36° | 2.9 mm |  | 0.0 cm, 0.0 cm | 0.0 cm | 55° | 11°, 14° | 0.0 cm | 21% | 0.0 mm, 1.7 mm |
| Jedi Academy | saber | before | 1268 | 2 | 0 | 1266 | **30.8 cm** (370, open 370) | **1.1 cm** (2, open 2), **11.1 cm** (587, open 587) | **11.7 cm** (1012, open 1012) | **100.0 cm** (30, open 30), **100.0 cm** (27, open 27) |  | **18.9 mm** (1164, open 1164) | **13.0 cm** (120, open 120), **19.1 mm** (434, open 434) | **10.9 cm** (363, open 363), **8.8 cm** (18, open 18) |  |  | **178°** (182, open 182), 0° |  | **74%** (553, open 553) | **15.0 mm** (406, open 406) |
| Jedi Academy | saber | now | 1268 | 792 | 476 | 0 | **13.1 cm** (50, open 0) | 0.2 cm, 0.4 cm | 0.2 cm, 0.1 cm | **100.0 cm** (160, open 0), **100.0 cm** (181, open 0) | **100.0 cm** (287, open 0), **147°** (109, open 0) | **19.2 mm** (154, open 0) | **15.2 cm** (90, open 0), **19.1 mm** (32, open 0) | **6.9 cm** (94, open 0), **4.7 cm** (5, open 0), **4.2 cm** (3, open 0) | **2.9 cm** (20, open 0) | 72° | **17°** (1, open 0), 2° | **18.2 cm** (15, open 0) | **38%** (63, open 0) | 1.1 mm, 3.7 mm |
| Jedi Academy | sit | before | 44 | 2 | 0 | 42 | **9.6 cm** (14, open 14) | 0.5 cm, **6.8 cm** (37, open 37) | **10.4 cm** (36, open 36) |  |  |  |  | **6.3 cm** (10, open 10) |  |  | 11°, 0° |  | **37%** (13, open 13) | **14.9 mm** (6, open 6) |
| Jedi Academy | sit | now | 44 | 36 | 8 | 0 | **4.8 cm** (5, open 0) | 0.0 cm, 0.5 cm | 0.4 cm, 0.0 cm |  |  |  |  | **3.4 cm** (1, open 0), 0.0 cm | 0.0 cm |  | 9°, 0° | **7.7 cm** (1, open 0) | **26%** (1, open 0) | 0.0 mm, 2.3 mm |
| Jedi Academy | stand | before | 54 | 5 | 0 | 49 | **11.4 cm** (12, open 12) | 0.4 cm, **36.9 cm** (40, open 40) | **8.7 cm** (32, open 32) | 0.0 cm, 0.0 cm |  | **14.5 mm** (8, open 8) | 0.9 cm, **14.4 mm** (4, open 4) | **6.0 cm** (16, open 16) |  |  | 11°, 0° |  | **48%** (9, open 9) | 0.4 mm |
| Jedi Academy | stand | now | 54 | 52 | 2 | 0 | 1.5 cm | 0.4 cm, 0.1 cm | 0.1 cm, 0.0 cm | **2.6 cm** (2, open 0), 1.0 cm | 1.1 cm, **88°** (2, open 0) | **16.2 mm** (2, open 0) | 0.9 cm, 2.9 mm | 1.5 cm, 0.5 cm | 0.4 cm | 67° | 11°, 1° | 4.6 cm | 22% | 0.0 mm, 1.7 mm |
| Jedi Academy | swim | before | 4 | 0 | 0 | 4 | **2.4 cm** (4, open 4) | 0.0 cm, **12.9 cm** (4, open 4) | **4.2 cm** (4, open 4) |  |  |  |  | 0.0 cm |  |  | 3°, 1° |  | 18% | 0.0 mm |
| Jedi Academy | swim | now | 4 | 4 | 0 | 0 |  |  |  |  |  |  |  | 0.0 cm, 0.0 cm | 0.0 cm |  | 1°, 4° | 0.0 cm | 10% | 0.0 mm, 0.6 mm |
| Jedi Academy | talk | before | 76 | 6 | 0 | 70 | **4.9 cm** (20, open 20) | **1.8 cm** (2, open 2), **3.4 cm** (60, open 60) | **7.8 cm** (62, open 62) | **100.0 cm** (14, open 14), **100.0 cm** (14, open 14) |  | **19.1 mm** (26, open 26) | **4.8 cm** (4, open 4), **18.9 mm** (14, open 14) | **6.6 cm** (15, open 15), **5.5 cm** (1, open 1) |  |  | **33°** (17, open 17), 0° |  | **66%** (23, open 23) | **15.0 mm** (8, open 8) |
| Jedi Academy | talk | now | 76 | 56 | 20 | 0 | **2.1 cm** (4, open 0) | 0.3 cm, 0.3 cm | 0.1 cm, 0.0 cm | **100.0 cm** (18, open 0), **100.0 cm** (18, open 0) | **100.0 cm** (20, open 0), **176°** (10, open 0) | **19.0 mm** (17, open 0) | **4.8 cm** (8, open 0), **3.5 mm** (4, open 0) | **5.8 cm** (1, open 0), 1.0 cm, **4.7 cm** (1, open 0) | **1.1 cm** (1, open 0) | 72° | 14°, 0° | **7.5 cm** (3, open 0) | **35%** (3, open 0) | 0.0 mm, 2.3 mm |
| Jedi Academy | turn | before | 24 | 0 | 0 | 24 | **6.6 cm** (4, open 4) | 0.5 cm, **2.4 cm** (24, open 24) | **1.5 cm** (12, open 12) |  |  |  |  | **3.1 cm** (1, open 1) |  |  | 9°, 5° |  | 22% | **2.5 mm** (4, open 4) |
| Jedi Academy | turn | now | 24 | 23 | 1 | 0 | **2.2 cm** (1, open 0) | 0.0 cm, 0.2 cm | 0.0 cm, 0.0 cm |  |  |  |  | 0.9 cm, 0.0 cm | 0.4 cm |  | 4°, 5° | 1.3 cm | 15% | 0.0 mm, 1.2 mm |
| Jedi Academy | use | before | 42 | 0 | 0 | 42 | **2.9 cm** (4, open 4) | 0.0 cm, **2.4 cm** (42, open 42) | **1.5 cm** (32, open 32) |  |  |  |  | **3.8 cm** (1, open 1) |  |  | 5°, 0° |  | **43%** (8, open 8) | **3.7 mm** (2, open 2) |
| Jedi Academy | use | now | 42 | 41 | 1 | 0 | 0.1 cm | 0.0 cm, 0.1 cm | 0.0 cm, 0.0 cm |  |  |  |  | **3.6 cm** (1, open 0), 0.0 cm | 0.9 cm |  | 6°, 0° | 2.8 cm | 23% | 0.0 mm, 1.6 mm |
| Jedi Academy | walk | before | 28 | 0 | 0 | 28 | **6.2 cm** (22, open 22) | **1.1 cm** (1, open 1), **3.3 cm** (24, open 24) | **2.6 cm** (26, open 26) | 0.2 cm, 0.0 cm |  | **17.4 mm** (12, open 12) | 0.9 cm, **14.5 mm** (2, open 2) | **5.7 cm** (3, open 3), 2.8 cm |  |  | 5°, 8° |  | **28%** (2, open 2) | **15.0 mm** (1, open 1) |
| Jedi Academy | walk | now | 28 | 23 | 5 | 0 | **4.0 cm** (4, open 0) | 0.1 cm, 0.3 cm | 0.3 cm, 0.0 cm | 0.1 cm, 0.0 cm | 0.1 cm, 36° | 2.5 mm | 0.1 cm, 2.6 mm | 1.1 cm, 0.3 cm | 0.7 cm | 52° | 12°, **18°** (1, open 0) | 3.8 cm | 13% | 0.0 mm, 1.7 mm |
| KOTOR 1 | blaster | before | 33 | 0 | 0 | 33 | **2.9 cm** (3, open 3) | **1.2 cm** (2, open 2), **3.3 cm** (24, open 24) | **1.6 cm** (2, open 2) | 0.4 cm, **3.2 cm** (3, open 3) |  | **16.6 mm** (33, open 33) | **5.9 cm** (14, open 14), **34.0 mm** (19, open 19) | **4.5 cm** (5, open 5) |  |  | 0° |  | **30%** (2, open 2) | **13.0 mm** (4, open 4) |
| KOTOR 1 | blaster | now | 33 | 31 | 2 | 0 | 0.3 cm | 0.0 cm, 0.3 cm | 0.0 cm, 0.0 cm | 0.6 cm, 0.3 cm | 1.4 cm, 43° | **3.3 mm** (2, open 0) | 1.0 cm, 2.7 mm | 0.7 cm, 1.8 cm | 0.1 cm | 69° | 11° | 2.8 cm | 20% | 0.0 mm, 1.7 mm |
| KOTOR 1 | block | before | 66 | 0 | 0 | 66 | **6.0 cm** (36, open 36) | **4.1 cm** (20, open 20), **5.9 cm** (35, open 35) | **2.1 cm** (10, open 10) | **2.2 cm** (8, open 8), 0.9 cm |  | **18.3 mm** (66, open 66) | **8.4 cm** (31, open 31), **19.1 mm** (39, open 39) | **5.4 cm** (8, open 8), **4.3 cm** (1, open 1) |  |  | 0° |  | **33%** (9, open 9) | **14.9 mm** (18, open 18) |
| KOTOR 1 | block | now | 66 | 40 | 26 | 0 | **3.0 cm** (7, open 0) | 0.7 cm, 0.3 cm | 0.1 cm, 0.0 cm | **3.2 cm** (7, open 0), **6.1 cm** (10, open 0) | **6.3 cm** (15, open 0), **93°** (4, open 0) | **16.1 mm** (5, open 0) | **4.4 cm** (4, open 0), **4.6 mm** (4, open 0) | **4.9 cm** (1, open 0), **4.4 cm** (1, open 0), 2.5 cm | **1.2 cm** (1, open 0) | 74° | 14° | 3.6 cm | **28%** (3, open 0) | 0.0 mm, 3.3 mm |
| KOTOR 1 | cutscene | before | 2592 | 1575 | 0 | 1017 | **76.0 cm** (248, open 248) | **6.6 cm** (65, open 65), **205.3 cm** (443, open 443) | **9.4 cm** (177, open 177) | **1.4 cm** (11, open 11), **2.3 cm** (13, open 13) |  | **18.2 mm** (98, open 98) | **11.4 cm** (27, open 27), **15.4 mm** (30, open 30) | **8.7 cm** (237, open 237), **7.2 cm** (1, open 1) |  |  | 0°, 0° |  | **86%** (152, open 152) | **15.0 mm** (315, open 315) |
| KOTOR 1 | cutscene | now | 2582 | 2339 | 243 | 0 | **8.7 cm** (65, open 0) | **14.4 cm** (12, open 0), **1.2 cm** (3, open 0) | **4.9 cm** (35, open 0), **13.4 cm** (29, open 0) | **3.5 cm** (21, open 0), **6.9 cm** (18, open 0) | **8.6 cm** (38, open 0), **144°** (24, open 0) | **16.2 mm** (20, open 0) | **8.0 cm** (22, open 0), **10.1 mm** (2, open 0) | **10.0 cm** (31, open 0), **6.5 cm** (1, open 0), **3.0 cm** (1, open 0) | **3.6 cm** (47, open 0) | 74° | **24°** (5, open 0), 10° | **14.4 cm** (10, open 0) | **92%** (18, open 0) | **9.3 mm** (1, open 0), 9.9 mm |
| KOTOR 1 | death | before | 6 | 0 | 0 | 6 | **3.1 cm** (2, open 2) | 0.0 cm, **16.1 cm** (5, open 5) | **8.3 cm** (6, open 6) |  |  |  |  | **3.4 cm** (1, open 1) |  |  | 0° |  | **33%** (3, open 3) | **15.0 mm** (1, open 1) |
| KOTOR 1 | death | now | 6 | 5 | 1 | 0 | **2.1 cm** (1, open 0) | 0.2 cm, 0.1 cm | 0.0 cm, 0.0 cm |  |  |  |  | 0.8 cm, 0.0 cm | 0.0 cm |  | 14° | 0.0 cm | 22% | 0.0 mm, 1.6 mm |
| KOTOR 1 | dodge | before | 30 | 0 | 0 | 30 | **3.7 cm** (17, open 17) | **3.5 cm** (12, open 12), **10.6 cm** (25, open 25) | **5.9 cm** (16, open 16) | 1.0 cm, **2.8 cm** (2, open 2) |  | **18.4 mm** (28, open 28) | **3.8 cm** (11, open 11), **33.0 mm** (16, open 16) | **5.6 cm** (4, open 4), 2.4 cm |  |  | 0° |  | **26%** (5, open 5) | **14.8 mm** (12, open 12) |
| KOTOR 1 | dodge | now | 30 | 16 | 14 | 0 | **2.2 cm** (3, open 0) | 0.6 cm, 0.5 cm | 0.5 cm, 0.0 cm | 0.3 cm, 0.1 cm | **8.0 cm** (8, open 0), **63°** (2, open 0) | 2.9 mm | 1.2 cm, 2.9 mm | 1.5 cm, 0.0 cm, **4.2 cm** (2, open 0) | 0.4 cm | 60° | 10° | **5.3 cm** (1, open 0) | 23% | 0.0 mm, 2.5 mm |
| KOTOR 1 | draw | before | 22 | 0 | 0 | 22 | **4.9 cm** (7, open 7) | **1.5 cm** (3, open 3), **2.5 cm** (14, open 14) | **1.2 cm** (2, open 2) | **1.8 cm** (4, open 4), **4.0 cm** (10, open 10) |  | **18.3 mm** (22, open 22) | **6.9 cm** (9, open 9), **34.0 mm** (14, open 14) | **6.4 cm** (9, open 9), **5.9 cm** (4, open 4) |  |  | 0° |  | 21% | **5.8 mm** (5, open 5) |
| KOTOR 1 | draw | now | 22 | 4 | 18 | 0 | 0.9 cm | 0.0 cm, 0.3 cm | 0.2 cm, 0.0 cm | **3.3 cm** (12, open 0), **7.5 cm** (12, open 0) | **8.0 cm** (17, open 0), **102°** (12, open 0) | **19.3 mm** (12, open 0) | **3.4 cm** (3, open 0), **11.3 mm** (2, open 0) | **4.0 cm** (1, open 0), **5.4 cm** (3, open 0), **6.8 cm** (1, open 0) | 0.6 cm | 73° | 11° | **6.7 cm** (2, open 0) | 21% | 0.0 mm, 1.6 mm |
| KOTOR 1 | fists | before | 4 | 0 | 0 | 4 | **5.3 cm** (4, open 4) | **1.5 cm** (1, open 1), **4.8 cm** (4, open 4) | **1.3 cm** (1, open 1) |  |  |  |  | 0.1 cm |  |  | 0° |  | **27%** (1, open 1) | **13.4 mm** (2, open 2) |
| KOTOR 1 | fists | now | 4 | 4 | 0 | 0 | 1.5 cm | 0.0 cm, 0.5 cm | 0.4 cm, 0.0 cm |  |  |  |  | 0.0 cm, 0.0 cm | 0.0 cm |  | 8° | 0.0 cm | 19% | 0.0 mm, 2.3 mm |
| KOTOR 1 | force | before | 26 | 2 | 0 | 24 | **3.3 cm** (5, open 5) | **1.2 cm** (1, open 1), **7.7 cm** (19, open 19) | 0.9 cm | 0.0 cm, 0.0 cm |  | **14.5 mm** (6, open 6) |  | **5.0 cm** (2, open 2), 0.0 cm |  |  | 0°, 0° |  | 22% | **11.6 mm** (7, open 7) |
| KOTOR 1 | force | now | 26 | 25 | 1 | 0 | 0.8 cm | 0.0 cm, 0.3 cm | 0.0 cm, 0.0 cm | 0.9 cm, 0.1 cm | 0.0 cm, 28° | **3.1 mm** (1, open 0) |  | 0.5 cm, 0.0 cm, 0.0 cm | 0.0 cm | 60° | 5°, 0° | 0.6 cm | 16% | 0.0 mm, 2.0 mm |
| KOTOR 1 | get up | before | 6 | 0 | 0 | 6 | **6.4 cm** (3, open 3) | **1.3 cm** (1, open 1), **15.9 cm** (4, open 4) | **10.1 cm** (4, open 4) |  |  |  |  | **3.6 cm** (1, open 1) |  |  | 0° |  | **32%** (3, open 3) | **14.7 mm** (5, open 5) |
| KOTOR 1 | get up | now | 6 | 4 | 2 | 0 | **3.4 cm** (2, open 0) | 0.1 cm, 0.6 cm | 0.3 cm, 0.0 cm |  |  |  |  | 2.4 cm, 0.0 cm | 0.0 cm |  | 10° | 0.0 cm | 21% | 0.0 mm, 1.8 mm |
| KOTOR 1 | grenade | before | 4 | 0 | 0 | 4 | **3.3 cm** (4, open 4) | 0.4 cm, **5.4 cm** (4, open 4) | **3.7 cm** (3, open 3) |  |  |  |  | 1.4 cm |  |  | 0° |  | 19% | **13.5 mm** (2, open 2) |
| KOTOR 1 | grenade | now | 4 | 4 | 0 | 0 | 0.9 cm | 0.0 cm, 0.6 cm | 0.0 cm, 0.0 cm |  |  |  |  | 0.5 cm, 0.0 cm | 0.0 cm |  | 8° | 0.0 cm | 12% | 0.0 mm, 2.5 mm |
| KOTOR 1 | hit | before | 88 | 2 | 0 | 86 | **7.3 cm** (49, open 49) | **3.2 cm** (28, open 28), **7.3 cm** (56, open 56) | **2.2 cm** (16, open 16) | **2.2 cm** (10, open 10), 0.9 cm |  | **18.4 mm** (82, open 82) | **8.5 cm** (39, open 39), **19.2 mm** (45, open 45) | **6.5 cm** (7, open 7), **4.3 cm** (3, open 3) |  |  | 0° |  | **40%** (13, open 13) | **14.9 mm** (28, open 28) |
| KOTOR 1 | hit | now | 88 | 51 | 37 | 0 | **3.3 cm** (10, open 0) | 0.8 cm, 0.6 cm | 0.1 cm, 0.0 cm | **3.2 cm** (10, open 0), **6.2 cm** (11, open 0) | **6.3 cm** (22, open 0), **163°** (11, open 0) | **16.1 mm** (12, open 0) | **4.4 cm** (4, open 0), **12.6 mm** (6, open 0) | 2.1 cm, **4.4 cm** (2, open 0), **3.5 cm** (1, open 0) | **1.1 cm** (1, open 0) | 70° | 12° | 3.9 cm | **28%** (2, open 0) | 0.0 mm, 3.2 mm |
| KOTOR 1 | lying | before | 10 | 3 | 0 | 7 | 1.4 cm | 0.0 cm, **13.7 cm** (2, open 2) | **7.7 cm** (6, open 6) |  |  |  |  | 0.9 cm |  |  | 0°, 0° |  | **27%** (1, open 1) | 0.0 mm |
| KOTOR 1 | lying | now | 10 | 10 | 0 | 0 | 0.8 cm | 0.0 cm, 0.3 cm | 0.0 cm, 0.0 cm |  |  |  |  | 0.0 cm, 0.0 cm | 0.0 cm |  | 3°, 1° | 0.6 cm | 14% | 0.0 mm, 1.4 mm |
| KOTOR 1 | melee | before | 10 | 0 | 0 | 10 | **4.9 cm** (7, open 7) | 0.5 cm, **18.0 cm** (8, open 8) | **12.6 cm** (8, open 8) | 0.0 cm, 0.0 cm |  | **16.0 mm** (10, open 10) |  | **9.1 cm** (1, open 1) |  |  | 0° |  | **28%** (4, open 4) | **15.0 mm** (3, open 3) |
| KOTOR 1 | melee | now | 10 | 9 | 1 | 0 | 1.4 cm | 0.4 cm, 0.4 cm | 0.0 cm, **1.4 cm** (1, open 0) | 0.2 cm, 0.0 cm | 0.1 cm, 43° | 3.0 mm |  | 0.7 cm, 2.7 cm | 0.0 cm | 52° | 8° | 0.0 cm | 21% | 0.0 mm, 2.0 mm |
| KOTOR 1 | ready | before | 18 | 1 | 0 | 17 | 0.8 cm | **2.0 cm** (4, open 4), **2.1 cm** (9, open 9) | **1.0 cm** (1, open 1) | 1.0 cm, 0.9 cm |  | **17.7 mm** (16, open 16) | 1.0 cm, **24.6 mm** (8, open 8) | 1.7 cm |  |  | 0°, 0° |  | 22% | **6.0 mm** (2, open 2) |
| KOTOR 1 | ready | now | 18 | 18 | 0 | 0 | 0.1 cm | 0.0 cm, 0.5 cm | 0.5 cm, 0.0 cm | 0.3 cm, 0.0 cm | 0.1 cm, 43° | 2.5 mm | 0.1 cm, 2.5 mm | 0.5 cm, 0.0 cm, 0.1 cm | 0.7 cm | 54° | 3°, 2° | 0.4 cm | 18% | 0.0 mm, 1.8 mm |
| KOTOR 1 | run | before | 12 | 1 | 0 | 11 |  |  | **3.9 cm** (7, open 7) | 0.7 cm, 0.5 cm |  | **17.7 mm** (8, open 8) | 0.4 cm, **10.9 mm** (2, open 2) | 2.4 cm |  |  | 0°, 0° |  | 20% | 1.8 mm |
| KOTOR 1 | run | now | 12 | 12 | 0 | 0 |  |  | 0.2 cm, 0.0 cm | 0.2 cm, 0.0 cm | 0.0 cm, 45° | 2.4 mm | 0.1 cm, 2.1 mm | 1.4 cm, 0.6 cm | 0.0 cm | 49° | 10°, 4° | 0.0 cm | 15% | 0.0 mm, 1.6 mm |
| KOTOR 1 | saber | before | 84 | 0 | 0 | 84 | **5.6 cm** (44, open 44) | **5.4 cm** (26, open 26), **10.8 cm** (47, open 47) | **7.6 cm** (37, open 37) | **2.2 cm** (19, open 19), **2.8 cm** (2, open 2) |  | **18.3 mm** (84, open 84) | **12.3 cm** (49, open 49), **19.2 mm** (56, open 56) | **4.5 cm** (9, open 9), **5.1 cm** (1, open 1) |  |  | 0° |  | **36%** (31, open 31) | **15.0 mm** (34, open 34) |
| KOTOR 1 | saber | now | 84 | 18 | 66 | 0 | **3.6 cm** (13, open 0) | **1.0 cm** (1, open 0), 0.4 cm | 0.4 cm, 0.1 cm | **3.4 cm** (34, open 0), **7.0 cm** (33, open 0) | **16.8 cm** (45, open 0), **143°** (29, open 0) | **19.3 mm** (32, open 0) | **10.6 cm** (17, open 0), **4.9 mm** (12, open 0) | **4.8 cm** (5, open 0), **4.9 cm** (2, open 0), **4.7 cm** (2, open 0) | **1.5 cm** (1, open 0) | 73° | 13° | 1.7 cm | **31%** (2, open 0) | 0.0 mm, 3.7 mm |
| KOTOR 1 | sit | before | 4 | 0 | 0 | 4 | **4.2 cm** (2, open 2) | **1.4 cm** (2, open 2), **4.9 cm** (4, open 4) | **5.3 cm** (4, open 4) |  |  |  |  | **4.5 cm** (1, open 1) |  |  | 0°, 0° |  | **32%** (1, open 1) | **14.7 mm** (1, open 1) |
| KOTOR 1 | sit | now | 4 | 3 | 1 | 0 | 1.2 cm | 0.0 cm, 0.4 cm | 0.0 cm, 0.0 cm |  |  |  |  | 1.5 cm, 0.0 cm | 0.7 cm |  | 10°, **21°** (1, open 0) | 0.3 cm | 22% | 0.0 mm, 1.7 mm |
| KOTOR 1 | stand | before | 20 | 9 | 0 | 11 | **5.8 cm** (4, open 4) | **1.9 cm** (5, open 5), **11.0 cm** (3, open 3) | **4.6 cm** (3, open 3) |  |  |  |  | **5.6 cm** (3, open 3) |  |  | 0°, 0° |  | **35%** (3, open 3) | 1.7 mm |
| KOTOR 1 | stand | now | 20 | 18 | 2 | 0 | **3.7 cm** (2, open 0) | 0.0 cm, 0.3 cm | 0.3 cm, 0.0 cm |  |  |  |  | 2.7 cm, 0.0 cm | **2.7 cm** (1, open 0) |  | 6°, 1° | 4.6 cm | 22% | 0.0 mm, 1.7 mm |
| KOTOR 1 | talk | before | 44 | 20 | 0 | 24 | **4.9 cm** (7, open 7) | **1.8 cm** (9, open 9), **4.1 cm** (11, open 11) | **6.0 cm** (4, open 4) |  |  |  |  | **5.3 cm** (9, open 9) |  |  | 0°, 0° |  | **27%** (2, open 2) | **14.7 mm** (4, open 4) |
| KOTOR 1 | talk | now | 44 | 44 | 0 | 0 | 1.3 cm | 0.2 cm, 0.4 cm | 0.3 cm, 0.0 cm |  |  |  |  | 2.1 cm, 0.0 cm | 0.0 cm |  | 7°, 2° | 3.7 cm | 18% | 0.0 mm, 1.7 mm |
| KOTOR 1 | turn | before | 4 | 0 | 0 | 4 | **9.1 cm** (4, open 4) | **1.5 cm** (1, open 1), **3.0 cm** (4, open 4) | **3.1 cm** (2, open 2) |  |  |  |  | 1.8 cm |  |  | 0° |  | 10% | 0.0 mm |
| KOTOR 1 | turn | now | 4 | 0 | 4 | 0 | **6.2 cm** (4, open 0) | 0.1 cm, 0.4 cm | 0.3 cm, 0.0 cm |  |  |  |  | 0.0 cm, 0.0 cm | 0.0 cm |  | 5° | 0.0 cm | 8% | 0.0 mm, 1.0 mm |
| KOTOR 1 | use | before | 26 | 5 | 0 | 21 | **7.7 cm** (7, open 7) | **1.6 cm** (1, open 1), **12.5 cm** (13, open 13) | **8.6 cm** (10, open 10) |  |  |  |  | **3.8 cm** (4, open 4) |  |  | 0°, 0° |  | **31%** (6, open 6) | **14.9 mm** (4, open 4) |
| KOTOR 1 | use | now | 26 | 25 | 1 | 0 | **2.3 cm** (1, open 0) | 0.0 cm, 0.6 cm | 0.3 cm, 0.0 cm |  |  |  |  | 1.1 cm, 0.0 cm | 0.6 cm |  | 7°, 0° | 1.0 cm | 21% | 0.0 mm, 1.7 mm |
| KOTOR 1 | walk | before | 12 | 0 | 0 | 12 | **6.5 cm** (1, open 1) | **1.4 cm** (6, open 6), **3.2 cm** (12, open 12) | **3.4 cm** (12, open 12) | 0.8 cm, **1.6 cm** (2, open 2) |  | **17.7 mm** (8, open 8) | **2.7 cm** (1, open 1), **10.9 mm** (2, open 2) | 1.6 cm |  |  | 0°, 0° |  | **38%** (1, open 1) | 0.0 mm |
| KOTOR 1 | walk | now | 12 | 12 | 0 | 0 | 1.4 cm | 0.0 cm, 0.6 cm | 0.2 cm, 0.0 cm | 0.2 cm, 0.0 cm | 0.0 cm, 44° | 2.4 mm | 0.1 cm, 2.1 mm | 1.2 cm, 0.1 cm | 0.0 cm | 43° | 9°, 1° | 0.5 cm | 19% | 0.0 mm, 1.1 mm |
| KOTOR 2 | blaster | before | 41 | 0 | 0 | 41 | **3.5 cm** (6, open 6) | **3.1 cm** (8, open 8), **5.3 cm** (26, open 26) | **5.2 cm** (4, open 4) | **2.5 cm** (4, open 4), **5.6 cm** (7, open 7) |  | **16.6 mm** (33, open 33) | **5.7 cm** (12, open 12), **33.5 mm** (18, open 18) | **4.5 cm** (5, open 5) |  |  | 0° |  | **30%** (2, open 2) | **13.0 mm** (5, open 5) |
| KOTOR 2 | blaster | now | 41 | 38 | 3 | 0 | 0.6 cm | 0.4 cm, 0.3 cm | 0.0 cm, 0.0 cm | 0.6 cm, 0.2 cm | 1.4 cm, 43° | **3.2 mm** (3, open 0) | 1.0 cm, 2.8 mm | 0.7 cm, 2.0 cm | 0.1 cm | 68° | 11° | 2.9 cm | 20% | 0.0 mm, 2.3 mm |
| KOTOR 2 | block | before | 132 | 4 | 0 | 128 | **7.9 cm** (79, open 79) | **4.1 cm** (31, open 31), **12.3 cm** (82, open 82) | **8.8 cm** (43, open 43) | **2.2 cm** (9, open 9), 0.9 cm |  | **18.3 mm** (100, open 100) | **10.3 cm** (44, open 44), **19.1 mm** (59, open 59) | **6.3 cm** (19, open 19), **4.3 cm** (2, open 2) |  |  | 0° |  | **39%** (22, open 22) | **15.0 mm** (42, open 42) |
| KOTOR 2 | block | now | 132 | 86 | 46 | 0 | **3.5 cm** (13, open 0) | 0.7 cm, 0.4 cm | **2.9 cm** (1, open 0), 0.0 cm | **3.0 cm** (7, open 0), **6.1 cm** (10, open 0) | **5.8 cm** (18, open 0), **93°** (6, open 0) | **17.3 mm** (5, open 0) | **3.8 cm** (8, open 0), **4.8 mm** (9, open 0) | **4.9 cm** (4, open 0), **4.4 cm** (2, open 0), 2.5 cm | **1.6 cm** (2, open 0) | 74° | 14° | 3.6 cm | **28%** (3, open 0) | 0.0 mm, 3.3 mm |
| KOTOR 2 | cutscene | before | 936 | 158 | 0 | 778 | **15.6 cm** (345, open 345) | **4.9 cm** (147, open 147), **83.8 cm** (507, open 507) | **11.0 cm** (279, open 279) | **1.4 cm** (30, open 30), **2.3 cm** (20, open 20) |  | **18.7 mm** (274, open 274) | **11.4 cm** (130, open 130), **21.9 mm** (131, open 131) | **7.8 cm** (148, open 148), **7.2 cm** (2, open 2) |  |  | 0°, 0° |  | **41%** (123, open 123) | **15.0 mm** (172, open 172) |
| KOTOR 2 | cutscene | now | 936 | 708 | 228 | 0 | **17.2 cm** (74, open 0) | **14.4 cm** (14, open 0), 0.8 cm | 0.4 cm, **13.4 cm** (6, open 0) | **3.5 cm** (61, open 0), **6.9 cm** (52, open 0) | **12.2 cm** (130, open 0), **144°** (79, open 0) | **16.2 mm** (52, open 0) | **8.0 cm** (82, open 0), **10.1 mm** (18, open 0) | **5.1 cm** (12, open 0), **6.5 cm** (2, open 0), **3.1 cm** (3, open 0) | **1.9 cm** (8, open 0) | 74° | **24°** (7, open 0), 10° | **9.4 cm** (3, open 0) | **35%** (13, open 0) | 0.4 mm, 9.9 mm |
| KOTOR 2 | death | before | 8 | 0 | 0 | 8 | **3.1 cm** (2, open 2) | 0.0 cm, **16.1 cm** (7, open 7) | **8.3 cm** (8, open 8) |  |  |  |  | **3.4 cm** (3, open 3) |  |  | 0° |  | **34%** (5, open 5) | **15.0 mm** (2, open 2) |
| KOTOR 2 | death | now | 8 | 7 | 1 | 0 | **2.1 cm** (1, open 0) | 0.2 cm, 0.1 cm | 0.0 cm, 0.0 cm |  |  |  |  | 1.0 cm, 0.0 cm | 1.0 cm |  | 14° | 1.8 cm | 22% | 0.0 mm, 1.6 mm |
| KOTOR 2 | dodge | before | 38 | 0 | 0 | 38 | **3.7 cm** (23, open 23) | **3.5 cm** (14, open 14), **10.6 cm** (31, open 31) | **5.9 cm** (19, open 19) | 1.0 cm, **2.6 cm** (2, open 2) |  | **18.4 mm** (28, open 28) | **3.9 cm** (11, open 11), **32.8 mm** (16, open 16) | **5.6 cm** (4, open 4), 2.4 cm |  |  | 0° |  | **26%** (5, open 5) | **15.0 mm** (16, open 16) |
| KOTOR 2 | dodge | now | 38 | 21 | 17 | 0 | **3.2 cm** (4, open 0) | 0.6 cm, 0.5 cm | 0.5 cm, 0.0 cm | 0.3 cm, 0.1 cm | **8.0 cm** (8, open 0), **63°** (2, open 0) | 2.9 mm | 1.2 cm, 2.9 mm | **4.1 cm** (1, open 0), 0.0 cm, **4.1 cm** (2, open 0) | 0.4 cm | 64° | 10° | **5.1 cm** (1, open 0) | **27%** (1, open 0) | 0.1 mm, 3.7 mm |
| KOTOR 2 | draw | before | 34 | 0 | 0 | 34 | **5.6 cm** (11, open 11) | **2.1 cm** (5, open 5), **2.8 cm** (16, open 16) | **2.6 cm** (3, open 3) | **6.8 cm** (8, open 8), **7.6 cm** (14, open 14) |  | **18.3 mm** (30, open 30) | **6.5 cm** (16, open 16), **33.9 mm** (18, open 18) | **6.4 cm** (15, open 15), **5.9 cm** (4, open 4) |  |  | 0° |  | **34%** (3, open 3) | **14.9 mm** (10, open 10) |
| KOTOR 2 | draw | now | 34 | 8 | 26 | 0 | 1.2 cm | 0.0 cm, 0.3 cm | 0.2 cm, 0.0 cm | **5.8 cm** (14, open 0), **7.5 cm** (14, open 0) | **8.0 cm** (22, open 0), **102°** (18, open 0) | **31.0 mm** (14, open 0) | **4.1 cm** (6, open 0), **11.9 mm** (2, open 0) | **4.0 cm** (1, open 0), **5.4 cm** (3, open 0), **6.8 cm** (2, open 0) | 0.9 cm | 73° | 11° | **6.7 cm** (5, open 0) | **37%** (4, open 0) | 0.0 mm, 2.3 mm |
| KOTOR 2 | fists | before | 46 | 0 | 0 | 46 | **7.2 cm** (37, open 37) | **2.4 cm** (3, open 3), **7.4 cm** (45, open 45) | **7.8 cm** (33, open 33) |  |  |  |  | **4.5 cm** (11, open 11) |  |  | 0° |  | **33%** (6, open 6) | **15.0 mm** (30, open 30) |
| KOTOR 2 | fists | now | 46 | 39 | 7 | 0 | **5.4 cm** (6, open 0) | 0.0 cm, 0.5 cm | 0.4 cm, 0.0 cm |  |  |  |  | **3.6 cm** (2, open 0), 0.0 cm | 0.7 cm |  | 12° | 0.0 cm | **28%** (2, open 0) | 0.0 mm, 4.5 mm |
| KOTOR 2 | force | before | 30 | 3 | 0 | 27 | **3.3 cm** (7, open 7) | **1.8 cm** (2, open 2), **7.7 cm** (21, open 21) | **1.0 cm** (1, open 1) | 0.0 cm, 0.0 cm |  | **14.4 mm** (6, open 6) |  | **5.0 cm** (2, open 2), 0.0 cm |  |  | 0°, 0° |  | **28%** (1, open 1) | **15.0 mm** (9, open 9) |
| KOTOR 2 | force | now | 30 | 29 | 1 | 0 | 0.8 cm | 0.0 cm, 0.3 cm | 0.0 cm, 0.0 cm | **1.2 cm** (1, open 0), 0.0 cm | 0.0 cm, 28° | **3.2 mm** (1, open 0) |  | 0.5 cm, 0.0 cm, 0.0 cm | 0.0 cm | 60° | 5°, 0° | 0.6 cm | 17% | 0.0 mm, 2.0 mm |
| KOTOR 2 | get up | before | 8 | 0 | 0 | 8 | **6.4 cm** (5, open 5) | **1.9 cm** (2, open 2), **15.9 cm** (6, open 6) | **10.1 cm** (5, open 5) |  |  |  |  | **3.6 cm** (1, open 1) |  |  | 0° |  | **32%** (4, open 4) | **14.9 mm** (6, open 6) |
| KOTOR 2 | get up | now | 8 | 6 | 2 | 0 | **3.4 cm** (2, open 0) | 0.1 cm, 0.6 cm | 0.3 cm, 0.0 cm |  |  |  |  | 2.4 cm, 0.0 cm | 0.0 cm |  | 12° | 0.0 cm | 22% | 0.0 mm, 2.0 mm |
| KOTOR 2 | grenade | before | 4 | 0 | 0 | 4 | **3.3 cm** (4, open 4) | 0.4 cm, **5.4 cm** (4, open 4) | **3.7 cm** (3, open 3) |  |  |  |  | 1.4 cm |  |  | 0° |  | 19% | **13.5 mm** (2, open 2) |
| KOTOR 2 | grenade | now | 4 | 4 | 0 | 0 | 0.9 cm | 0.0 cm, 0.6 cm | 0.0 cm, 0.0 cm |  |  |  |  | 0.5 cm, 0.0 cm | 0.0 cm |  | 8° | 0.0 cm | 12% | 0.0 mm, 2.5 mm |
| KOTOR 2 | hit | before | 166 | 5 | 0 | 161 | **7.3 cm** (94, open 94) | **3.7 cm** (44, open 44), **7.7 cm** (111, open 111) | **6.7 cm** (47, open 47) | **2.2 cm** (12, open 12), **1.1 cm** (1, open 1) |  | **18.4 mm** (118, open 118) | **10.3 cm** (57, open 57), **19.2 mm** (65, open 65) | **8.6 cm** (25, open 25), **4.3 cm** (5, open 5) |  |  | 0° |  | **41%** (23, open 23) | **15.0 mm** (59, open 59) |
| KOTOR 2 | hit | now | 166 | 106 | 60 | 0 | **4.2 cm** (21, open 0) | **1.1 cm** (1, open 0), 0.6 cm | 0.4 cm, 0.0 cm | **3.2 cm** (12, open 0), **6.2 cm** (11, open 0) | **6.3 cm** (25, open 0), **163°** (11, open 0) | **16.1 mm** (16, open 0) | **7.0 cm** (6, open 0), **14.8 mm** (7, open 0) | **6.0 cm** (2, open 0), **4.5 cm** (4, open 0), **3.5 cm** (1, open 0) | **1.2 cm** (2, open 0) | 74° | 12° | 3.9 cm | **51%** (4, open 0) | 0.0 mm, 4.0 mm |
| KOTOR 2 | lying | before | 14 | 3 | 0 | 11 | 1.4 cm | 0.0 cm, **13.7 cm** (6, open 6) | **7.7 cm** (8, open 8) |  |  |  |  | 0.9 cm |  |  | 0°, 0° |  | **27%** (2, open 2) | 0.7 mm |
| KOTOR 2 | lying | now | 14 | 14 | 0 | 0 | 0.8 cm | 0.0 cm, 0.3 cm | 0.0 cm, 0.0 cm |  |  |  |  | 0.0 cm, 0.0 cm | 0.0 cm |  | 4°, 2° | 0.6 cm | 14% | 0.0 mm, 1.4 mm |
| KOTOR 2 | melee | before | 10 | 0 | 0 | 10 | **4.9 cm** (7, open 7) | 0.5 cm, **18.0 cm** (8, open 8) | **12.6 cm** (8, open 8) | 0.0 cm, 0.0 cm |  | **16.0 mm** (10, open 10) |  | **9.1 cm** (1, open 1) |  |  | 0° |  | **28%** (4, open 4) | **15.0 mm** (3, open 3) |
| KOTOR 2 | melee | now | 10 | 8 | 2 | 0 | 1.4 cm | 0.4 cm, 0.4 cm | 0.0 cm, **1.4 cm** (1, open 0) | 0.2 cm, 0.0 cm | 0.0 cm, 43° | **3.0 mm** (2, open 0) |  | 0.7 cm, 2.7 cm | 0.0 cm | 54° | 8° | 0.0 cm | 21% | 0.0 mm, 2.0 mm |
| KOTOR 2 | ready | before | 22 | 1 | 0 | 21 | 0.8 cm | **2.0 cm** (6, open 6), **2.1 cm** (11, open 11) | **1.0 cm** (1, open 1) | **1.9 cm** (1, open 1), **4.5 cm** (2, open 2) |  | **17.7 mm** (16, open 16) | 1.4 cm, **24.6 mm** (8, open 8) | 1.7 cm |  |  | 0°, 0° |  | 22% | **6.0 mm** (3, open 3) |
| KOTOR 2 | ready | now | 22 | 22 | 0 | 0 | 0.1 cm | 0.0 cm, 0.5 cm | 0.5 cm, 0.0 cm | 0.3 cm, 0.0 cm | 0.1 cm, 43° | 2.5 mm | 0.1 cm, 2.3 mm | 0.6 cm, 0.0 cm, 0.1 cm | 0.7 cm | 54° | 3°, 1° | 0.5 cm | 18% | 0.0 mm, 1.8 mm |
| KOTOR 2 | roll | before | 2 | 0 | 0 | 2 |  |  | **7.5 cm** (2, open 2) |  |  |  |  | **5.2 cm** (2, open 2) |  |  | 0° |  | **27%** (1, open 1) | **15.0 mm** (2, open 2) |
| KOTOR 2 | roll | now | 2 | 1 | 1 | 0 |  |  | 0.9 cm, 0.0 cm |  |  |  |  | 2.8 cm, 0.0 cm | 0.0 cm |  | **18°** (1, open 0) | 0.0 cm | 20% | 0.0 mm, 2.0 mm |
| KOTOR 2 | run | before | 12 | 0 | 0 | 12 |  |  | **8.2 cm** (12, open 12) | 0.2 cm, 0.8 cm |  | **17.8 mm** (8, open 8) | **2.1 cm** (1, open 1), **20.5 mm** (2, open 2) | 2.4 cm |  |  | 0°, 0° |  | 20% | **14.5 mm** (5, open 5) |
| KOTOR 2 | run | now | 12 | 12 | 0 | 0 |  |  | 0.1 cm, 0.0 cm | 0.2 cm, 0.0 cm | 0.0 cm, 44° | 2.4 mm | 0.2 cm, 2.1 mm | 1.6 cm, 0.0 cm | 0.0 cm | 58° | 10°, 3° | 0.2 cm | 21% | 0.0 mm, 1.4 mm |
| KOTOR 2 | saber | before | 138 | 0 | 0 | 138 | **6.3 cm** (71, open 71) | **5.4 cm** (39, open 39), **11.5 cm** (77, open 77) | **9.9 cm** (78, open 78) | **3.4 cm** (23, open 23), **4.7 cm** (6, open 6) |  | **18.3 mm** (138, open 138) | **12.3 cm** (81, open 81), **19.2 mm** (92, open 92) | **6.7 cm** (23, open 23), 2.8 cm |  |  | 0° |  | **39%** (55, open 55) | **15.0 mm** (58, open 58) |
| KOTOR 2 | saber | now | 138 | 40 | 98 | 0 | **3.9 cm** (17, open 0) | **1.0 cm** (1, open 0), 0.4 cm | 0.5 cm, 0.1 cm | **3.4 cm** (47, open 0), **7.1 cm** (45, open 0) | **16.8 cm** (68, open 0), **147°** (44, open 0) | **19.3 mm** (46, open 0) | **11.4 cm** (28, open 0), **13.9 mm** (24, open 0) | **4.8 cm** (6, open 0), **3.5 cm** (2, open 0), **4.7 cm** (3, open 0) | **1.5 cm** (3, open 0) | **76°** (3, open 0) | **24°** (1, open 0) | 3.3 cm | **31%** (2, open 0) | 0.0 mm, 3.7 mm |
| KOTOR 2 | sit | before | 10 | 0 | 0 | 10 | **4.2 cm** (2, open 2) | **1.8 cm** (5, open 5), **4.9 cm** (5, open 5) | **6.0 cm** (7, open 7) |  |  |  |  | **4.5 cm** (3, open 3) |  |  | 0°, 0° |  | **32%** (3, open 3) | **15.0 mm** (3, open 3) |
| KOTOR 2 | sit | now | 10 | 8 | 2 | 0 | 1.2 cm | **1.9 cm** (1, open 0), 0.4 cm | 0.3 cm, 0.0 cm |  |  |  |  | 1.6 cm, 0.0 cm | 0.7 cm |  | 10°, **21°** (1, open 0) | 0.7 cm | 24% | 0.0 mm, 2.0 mm |
| KOTOR 2 | stand | before | 30 | 16 | 0 | 14 | **5.8 cm** (4, open 4) | **1.9 cm** (5, open 5), **11.0 cm** (3, open 3) | **4.6 cm** (3, open 3) |  |  |  |  | **6.9 cm** (5, open 5) |  |  | 0°, 0° |  | **35%** (3, open 3) | **15.0 mm** (2, open 2) |
| KOTOR 2 | stand | now | 30 | 28 | 2 | 0 | **3.7 cm** (2, open 0) | 0.0 cm, 0.3 cm | 0.3 cm, 0.0 cm |  |  |  |  | 2.7 cm, 0.0 cm | **2.7 cm** (1, open 0) |  | 6°, 1° | 4.6 cm | 22% | 0.0 mm, 1.7 mm |
| KOTOR 2 | talk | before | 68 | 40 | 0 | 28 | **4.9 cm** (7, open 7) | **1.8 cm** (9, open 9), **4.1 cm** (14, open 14) | **6.0 cm** (6, open 6) |  |  |  |  | **5.3 cm** (9, open 9) |  |  | 0°, 0° |  | **27%** (2, open 2) | **14.8 mm** (5, open 5) |
| KOTOR 2 | talk | now | 68 | 68 | 0 | 0 | 1.3 cm | 0.2 cm, 0.4 cm | 0.3 cm, 0.0 cm |  |  |  |  | 2.1 cm, 0.0 cm | 0.0 cm |  | 7°, 2° | 3.7 cm | 18% | 0.0 mm, 2.1 mm |
| KOTOR 2 | turn | before | 4 | 0 | 0 | 4 | **9.1 cm** (4, open 4) | **1.5 cm** (1, open 1), **3.0 cm** (4, open 4) | **3.1 cm** (2, open 2) |  |  |  |  | 1.8 cm |  |  | 0° |  | 10% | 0.0 mm |
| KOTOR 2 | turn | now | 4 | 0 | 4 | 0 | **6.2 cm** (4, open 0) | 0.1 cm, 0.4 cm | 0.3 cm, 0.0 cm |  |  |  |  | 0.0 cm, 0.0 cm | 0.0 cm |  | 5° | 0.0 cm | 8% | 0.0 mm, 1.0 mm |
| KOTOR 2 | use | before | 30 | 6 | 0 | 24 | **7.7 cm** (8, open 8) | **1.6 cm** (2, open 2), **12.5 cm** (15, open 15) | **8.6 cm** (10, open 10) |  |  |  |  | **3.8 cm** (4, open 4) |  |  | 0°, 0° |  | **31%** (6, open 6) | **14.9 mm** (4, open 4) |
| KOTOR 2 | use | now | 30 | 29 | 1 | 0 | **2.3 cm** (1, open 0) | 0.0 cm, 0.6 cm | 0.3 cm, 0.0 cm |  |  |  |  | 1.1 cm, 0.0 cm | 0.6 cm |  | 7°, 0° | 1.0 cm | 21% | 0.0 mm, 1.7 mm |
| KOTOR 2 | walk | before | 14 | 0 | 0 | 14 | **6.5 cm** (6, open 6) | **1.5 cm** (3, open 3), **7.2 cm** (14, open 14) | **8.4 cm** (14, open 14) | 0.6 cm, **1.7 cm** (1, open 1) |  | **18.1 mm** (8, open 8) | **3.1 cm** (1, open 1), **19.1 mm** (1, open 1) | 2.7 cm |  |  | 0°, 0° |  | 20% | 1.3 mm |
| KOTOR 2 | walk | now | 14 | 14 | 0 | 0 | 1.7 cm | 0.5 cm, 0.4 cm | 0.2 cm, 0.0 cm | 0.2 cm, 0.0 cm | 0.0 cm, 43° | 2.6 mm | 0.1 cm, 1.9 mm | 1.9 cm, 1.1 cm | 0.0 cm | 42° | 9°, 2° | 0.9 cm | 22% | 0.0 mm, 2.1 mm |
