# Motion of the new bodies

The new female and male bodies must move, fight and hold weapons without visible faults, in Studio and in the game. This page holds the plan, the limits, the measurements of every clip group and the list of exceptions. The command that writes the table is in the section "How to measure".

## Stages

| Stage | What it holds | State |
|---|---|---|
| 1. Tests | A measuring tool for every humanoid clip of KOTOR 1, KOTOR 2 and Jedi Academy on both bodies (`crates/motion_audit`) | Done. All 7,732 pairs of a clip and a body were measured once before any change. `kjk anim audit --bodies` runs the same code and was tested with 14 clips. |
| 2. Joints | Extra bones for hips, shoulders, armpits, elbows, wrists, knees and the ends of the fingers | Done in the exporter, in Studio and in the game. The strap of the bra stays over the skin when a shoulder is raised. No clip shows skin through the clothes. |
| 3. Hands | A fitted grip for each weapon type | Every weapon type has one. The owner found hands on 25 December 2026 that touched a hilt with the back of the fingers or held air beside it. Those hands were repaired, and two new checks find such hands. In 813 of the 2,938 pairs that hold a weapon, a hand opens by more than 1.5 cm for a moment. The clip takes, leaves, throws or turns the weapon in each of these moments. In some pairs a hilt that the clip turns still passes through the left hand for one to four frames. A rule of 28 December 2026 moves the left hand out of its way. In the Jedi Academy clips concerned it brought the values past the limit from 69 down to 45. |
| 4. Feet and movement | No sliding, no floating, right height over the floor | Done. All 46 pairs of running clips of the three games pass. Of the 158 pairs of walking and standing clips, 147 pass and 11 are listed with a reason. In the 28 pairs of falls and rolls, the body floats or sinks by at most 1.02 cm. |
| 5. Modern clips | `kjk anim retarget`, at least 30 clips | 52 clips from 9 sources were turned into KOTOR clips and measured on both bodies. Of these 104 pairs, 87 pass and 17 are listed with a reason. A walk, a run and a stance with folded arms were also played by both bodies in the game. |
| 6. Game | The new bodies in real fights | Done. The same corrections run in Studio and in the game. One fight for each of eleven weapon types was filmed on 28 December 2026 from the front, the side and the back, and all 33 films were looked at. The weapon types are one, two and double-bladed lightsabers, one pistol, two pistols, a blaster rifle in two stances, a heavy blaster, a vibrosword, a stun baton and fists. In the cuts of these fights the drawn hilt of one lightsaber is at most 5.7 cm away from the hilt that hits, and with two lightsabers at most 4.9 cm. A blade of the double-bladed lightsaber is at most 6.9 cm to the side of the blade that hits. The drawn blade is 7 cm longer at the end of the hilt, so it starts up to 13.9 cm nearer to the hand. A bolt that hits a character turns the chest and the arms by up to 6° for 0.3 seconds. When that happened during a cut, the tip of a blade was up to 15.1 cm away from the blade that hits. The fitted hands do not take that turn back. A new body therefore does not turn from a bolt while its blade cuts (`steady_share` in `crates/game/src/cast.rs`). A test with a bolt every 0.4 second measured 16.5 cm without this rule and 4.9 cm with it, for two lightsabers. The pain clip and the flash still show the hit, and between two cuts the body turns as before. The bodies of KOTOR still turn. `foot_planting`, `firing_motion` and `saber_styles` pass. An attack shows on the body after 22 ms, a jump after 12 ms and a dodge after 8 ms. |

The last measurement of all clips is from 28 December 2026. It holds 7,826 pairs of a clip and a body. Of these, 6,137 pass every limit, 1,689 are on the list of exceptions with a reason, and none is open. The tool found the reason of 1,288 pairs on its own. The other 401 pairs were looked at in pictures.

The code changed again after this measurement, in the afternoon of 28 December 2026. The changed code repaired these visible faults:

- In `s_male01/f2d2c` of KOTOR 2 the left forearm went through the thigh. The hand held the hilt 0.07 seconds too long. It now lets go in time, and the forearm stays out of the thigh.
- In `m3g2` the forearm lay 6.1 cm deep in the body. It is 1.4 cm now.
- In the cutscene clip `m45ad_c01_char02/cut006w` the woman's right hand passed through her hip, and in `m45ad_c01_char02/cut005w` the man's left hand did. Both hands now go round the outer side of the hip. The woman's arm in `cut005w` now goes 3.4 cm into the body, which is 0.4 cm past the limit. Nobody has looked at that in pictures yet.
- In the converted clip `joh_combo` the right elbow swung out and back once. It no longer does that on the normal body or on the shortest, tallest, thinnest and heaviest body.

**The changed code was not measured over all clips.** The clips of Jedi Academy and the modern clips were measured with it. The clips of KOTOR 1 and KOTOR 2 were not, apart from single clips. In Jedi Academy 2,047 of the 2,814 pairs pass, 635 have a reason that the tool found, 94 have a reason written by hand, and 38 are open. The section "What is still open" lists them. The table below is from the measurement before the change.

| Game | Body | Pass | Listed by the tool | Listed after a look at pictures |
|---|---|---|---|---|
| KOTOR 1 | woman | 1,339 | 148 | 69 |
| KOTOR 1 | man | 1,366 | 105 | 84 |
| KOTOR 2 | woman | 648 | 212 | 39 |
| KOTOR 2 | man | 648 | 181 | 69 |
| Jedi Academy | woman | 1,042 | 310 | 55 |
| Jedi Academy | man | 1,007 | 322 | 78 |
| Modern clips | woman | 44 | 5 | 3 |
| Modern clips | man | 43 | 5 | 4 |

130 important moves were also drawn as film strips from the front, the side and the back, and every strip was looked at. None shows a visible fault.

## What is still open

The rule `kept` in `crates/body_motion/src/arms.rs` lets an arm stay on the way out of the body that it has begun. Since the afternoon of 28 December 2026 it also acts while the clip moves the arm quickly (`STEADY`). In a trial with 190 Jedi Academy clips this helped more clips than it harmed. In `BOTH_A3_SPECIAL` the man's arm went 8.9 cm into the body without the rule and goes 1.1 cm with it. The rule harms these clips:

| Clip | Body | Check | Without the rule | With the rule |
|---|---|---|---|---|
| `BOTH_R3_TL_S1` | man | Upper arm in the head | 2.0 cm | 6.0 cm |
| `BOTH_KYLE_PA_3` | man | Left hand jerks | 2.4 cm | 11.0 cm |
| `BOTH_CHOKE1` | woman | Jump where the clip repeats, and the left hand stands beside the face and not at the throat | 2° | 18° |
| `BOTH_CCWCIRCLEBREAK` | man | Second hand away from the hilt | 1.0 cm | 7.8 cm |
| `BOTH_SIT2TOSTAND5` | woman | Left elbow jerks | 7.4 cm | 10.9 cm |
| `BOTH_DEATH17` | man | Upper arm in the torso | 2.6 cm | 4.9 cm |
| `BOTH_ROSH_HEAL` | man | Arms in each other | 0.8 cm | 2.8 cm |
| `BOTH_SLEEP6START` | man | Arms in each other | 1.8 cm | 3.2 cm |

Three other forms of the rule were tried, and none is better as a whole.

- A moving arm keeps its way only when the new way points against the old one. This repairs all eight clips, but it loses the gain in the others. The man's arm in `BOTH_A3_SPECIAL` then goes 8.8 cm into the body again.
- A moving arm keeps its way only when the old way is no deeper in the body than the new one. This helps `BOTH_DEATH17` (3.3 cm) and `BOTH_SIT2TOSTAND5` (7.4 cm) and leaves the other six as they are.
- `STEADY` has another value between 0 and 0.3. A value of 0.3 repairs `BOTH_SIT2TOSTAND5` (2.8 cm) and brings new faults in other clips.

These clips have a value past a limit too, and nobody has looked at them in pictures yet:

- Arm in the body: `BOTH_FLIP_L` (man, 4.1 cm), `BOTH_SABERKILLER1` (man, 3.2 cm), `BOTH_GETUP_BROLL_B` (man, 3.2 cm).
- Second hand away from the hilt: `BOTH_T7_BR_TL` (man, 7.8 cm).
- Jerks: `BOTH_LK_S_DL_S_B_1_L` (man, 16.6 cm), `BOTH_LK_S_DL_S_SB_1_L` (woman, 12.1 cm), `BOTH_PULL_IMPALE_SWING` (man, 11.5 cm), `BOTH_VS_MOUNTTHROW` (woman, 8.7 cm), `BOTH_VS_LAND_SR` (man, 8.2 cm), `BOTH_A2_SPECIAL` (man, 7.2 cm, and woman, 5.1 cm), `BOTH_JUMPATTACK7` (man, 7.2 cm) and `BOTH_FLIP_BACK3` (man, 5.1 cm). The left hand of the woman in the modern clip `kay_slice` jerks by 5.1 cm, which is 0.1 cm past the limit.

The next steps are these:

1. Repair or accept the clips above.
2. Measure all clips again with `motion_audit run`, and look at each value that is new or larger.
3. Take the reasons that begin with KNOWN SMALL FAULT out of `crates/motion_audit/src/looked.tsv` when their clips pass.
4. Play the fights in the game again. The films of the eleven weapon types are from the code before the change.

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
- **Reasons written by hand.** Some findings have a reason that the tool cannot see. They were looked at in pictures from the front, the side and the back. None showed a visible fault, except for the two clips with a hand in the hip that are named above. Their reasons begin with the words KNOWN SMALL FAULT, and the code of the afternoon of 28 December 2026 repaired both. All reasons that were written by hand are in `crates/motion_audit/src/looked.tsv`, each with the largest value that was looked at. It holds 473 values of 401 pairs. A larger value counts as open again. The list of exceptions marks them with the words "looked at in pictures".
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

The correction runs on the processor. The game spreads the bodies of a crowd over several processor cores. The cost of one body was measured on 18 lightsaber clips, which are the most expensive kind, while other programs were also running. The mean cost for each body and frame was 1.82 ms with the ordinary release build. Two changes brought it down to 1.30 ms. A finger that lies well is no longer closed anew in every frame, and the search for a free elbow stops as soon as a way is worse than the best one. With the build that players get, the mean was 1.05 ms on 27 December 2026. The final code of 28 December costs a little more, because it also watches how fast each arm moves. Both versions were run in turn on a computer that other programs kept full. The mean was 1.19 ms for the final code and 1.07 ms for the one before it. Half of all frames took less than 0.94 ms, and 90% took less than 2.4 ms. `KJK_SETTLE_TIMES=1` writes the times of a running game into its log.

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

`$A armoury` closes both bodies' hands round every weapon model that `baseitems.2da` names, 107 in KOTOR 1 and 134 in KOTOR 2. Six more models in each game have no shape. The check uses the body at rest.

The right hand and the left hand were both checked. These hands are past the limit of 3 mm:

| Weapons | Game | Body and hand | Depth |
|---|---|---|---|
| `w_vbroshort_001` | KOTOR 1 | man, right | 3.5 mm |
| `w_vbroswrd_001` | KOTOR 1 | man, right | 3.2 mm |
| `w_shortswrd_001` | both | man, left | 3.2 mm |
| `w_warblade_001` | both | man, left | 3.1 mm |
| `w_blstrpstl_010` | KOTOR 2 | woman, left | 3.2 mm |

`w_blstrpstl_014` of KOTOR 2 is a deck of cards in the place of a pistol. A hand holds it like a fan of cards, and one finger of the left hand stays 19 mm away from it. No clip was made for it.

In the pictures all of these hands look closed round the grip, and no finger can be seen to go into it.

The equipment agent makes new models for the weapons. Their shapes were checked in the same way, 172 of them in KOTOR 1 and the full set of KOTOR 2. The right hand of the man goes 3.1 mm into the repeating blaster `w_rptnblstr_001`, and 3.3 mm into the short vibroblades `w_vbroshort_001` and `_002`. The left hand of the woman goes 3.5 mm and 4.0 mm into the heavy blasters `w_hvyblstr_002` and `_005`. The left hand of the man goes 3.2 to 3.3 mm into the heavy blasters `w_hvyblstr_001`, `_002`, `_004` and `_005`. The new deck of cards of KOTOR 2 is the only model with a visible fault. One fingertip pokes through a card, by 6.3 mm on the woman and 12.6 mm on the man.

## Modern clips

`kjk anim retarget` turns clips for Unreal's skeleton, for Mixamo's skeleton and from motion capture into KOTOR clips, with fingers and the movement of the root. The clips themselves are not in the repository. A list names them, with the time of each part that is used and the weapon it needs. The word `mirror` in that list swaps left and right, for a clip of a left-handed person. The clips come from these sources:

| License | Sources |
|---|---|
| CC0 | KinemIQ, Mesh2Motion, Vuena, KayKit, Kenney, johnisking |
| MIT | Microsoft Rocketbox |
| CC BY 4.0 | 100STYLE by Ian Mason, Sebastian Starke and Taku Komura |
| Terms of the CMU motion capture database | CMU. The clips may be part of a sold product, but they may not be sold on their own. |

## The shortest, tallest, thinnest and heaviest bodies

135 clips were measured on both bodies at each end of these sliders, which are 270 pairs for each end.

The height slider of the character creator only makes the head larger or smaller. The shortest and the tallest body are therefore the normal body with a head that is 3.5% larger or smaller.

These values are past a limit on the shortest, the tallest or the thinnest body. Unless the last column says something else, the normal body has the same value with the same reason.

| Clip | Body | Value | Reason |
|---|---|---|---|
| `kneel` | woman | the left foot turns 21° where the clip starts again | The clip starts with a foot that is twisted by more than 110° against the shin. |
| `c3a1` | man | the hands are 1.5 cm in each other | Both hands lie side by side on the hilt, and their fingers overlap a little. |
| `BOTH_A3__R__L` | man | the hands are 1.1 cm in each other | Both hands lie side by side on the hilt, and their fingers overlap a little. |
| `BOTH_ROLL_F` | woman | the body floats 1.08 cm over the floor | The body rolls, and its lowest part changes in this moment. |
| `rbx_clap` | woman | the hands are 1.7 cm in each other | The character claps. |
| `mix_death` | both | the left hand moves up to 6.9 cm farther in 0.1 second than the check allows | The arm gives way to the body while the character falls. The move is smooth in every frame. |
| `cmu_crouch`, `m2m_turn` | woman, man | a hand moves up to 6.4 cm farther in 0.1 second than the check allows | The arm gives way to the raised thigh in the first clip and to the body in the second. The move is smooth in every frame. |
| `sty_walk` | man | the left foot slides 2.2 cm | The recorded person slides by 1.8 cm in the same step. |
| `BOTH_STAND4` | man | the left upper arm of the thinnest body goes 5.0 cm deeper into the back | Only on the thinnest and the heaviest body. The character holds the hands behind the back, and the upper arm lies against the wide muscle there. It looks like an ordinary fold of skin. |
| `joh_combo` | man | the right elbow moves 9.8 cm farther in 0.1 second on the thinnest body than the check allows, and 6.9 cm on the others | **A small visible fault on the thinnest body.** The elbow swings out and back once while the clip changes from a still arm to a fast swing. |

The heaviest body has the values above and these:

| Clip | Body | Value | What it looks like |
|---|---|---|---|
| 11 clips that bend the waist or raise a leg, such as `m2m_roundhouse` (9.4 mm), `m2m_combo` (5.5 mm) and `BOTH_MEDITATE` (4.3 mm) | man | the skin of the belly lies 2 to 9 mm over the waistband | It looks like a heavy belly that folds over a waistband. |
| `BOTH_WALL_RUN_RIGHT` at 0.12 s, `ue_roll` at 0.70 s | woman | no value past a limit any more, 9.9 mm and 5.9 mm in the measurement before | **A small visible fault.** The edge of the briefs still looks ragged in the fold of the hip for a moment. The underwear is fitted to the skin of the normal body. |
| `joh_combo` | both | the right elbow moves 11.2 cm (man) and 9.5 cm (woman) farther in 0.1 second than the check allows | **A small visible fault.** It is the same swing of the elbow as on the thinnest body. |
| `cmu_ue_run` | man | the right forearm goes 4.5 cm deeper into the thigh | The arm swings past a much wider hip. |
| `joh_slash` | man | the hilt goes 3.7 cm deeper into the body | The hilt swings past a much wider hip. |
| `c2a3` | woman | the hands are 1.2 cm in each other | The hands of the heaviest body are thicker. |
| `f2a1` | woman | the palm goes 3.1 mm into the hilt | The clip turns the weapon in the hand. |

## Slits in deep folds

`$A holes` looks for places where a camera sees through the skin. In clips for humans the largest ones lie in deep folds: up to 6.4 cm² in the groin of the man in flips, 4.2 cm² in a bent elbow, and 3 to 4 cm² in an armpit. They are thin dark red lines in the pictures of the tool. None was seen in the films of the game.

## Steep slopes

The engine draws every body lower on a slope than the box that the fight counts with. On a slope of 33° that is up to 40 cm, and an arm can only make up for 30 cm. A new body is therefore raised by the rest, and its feet reach down to the floor. The slope stances of Jedi Academy lower the hips for the slope as well. A new body does not take both, so it no longer squats on the ground. On this slope the drawn hilt is at most 5.2 cm away from the hilt that hits in a cut. In the ready stance the drawn blade sways with the breath of the character, which moves its tip by up to 15 cm. The bodies of KOTOR are drawn as before. Their hilt is up to 36 cm away in a cut there.

## Measurements of every clip group

Each row gives the worst value in the group. A value past its limit is bold, with the number of clips that are past it. "before" is the measurement of the bodies of version 9 without any correction, of 22 December 2026. "now" is the last measurement of all clips, of 28 December 2026.

| Game | Clip group | When | Clips on both bodies | Pass | Listed | Open | Foot slides | Sole over, under the floor | Body under, over the floor | Palm, finger off the grip | Fingertips off the grip, palm turned away | Finger in the grip | Second hand off, in the weapon | Arm, blade, hilt or gun in the body | Hands in each other | Wrist bent | Joint jumps, loop jumps | Arm twitches | Limb collapses | Skin through clothes, clothes off the skin |
|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|
| Jedi Academy | blaster | before | 46 | 2 | 0 | 44 | **7.4 cm** (10, open 10) | 0.0 cm, **3.1 cm** (30, open 30) | **4.2 cm** (40, open 40) | 0.0 cm, 0.7 cm |  | **15.0 mm** (38, open 38) |  | **7.0 cm** (12, open 12) |  |  | **19°** (2, open 2), 0° |  | **49%** (15, open 15) | **14.9 mm** (8, open 8) |
| Jedi Academy | blaster | now | 46 | 33 | 13 | 0 | **2.4 cm** (2, open 0) | 0.0 cm, 0.3 cm | 0.0 cm, 0.0 cm | 0.3 cm, 0.0 cm | 0.1 cm, 41° | 2.9 mm |  | **5.6 cm** (2, open 0), **4.5 cm** (1, open 0) | 0.6 cm | 72° | **16°** (1, open 0), 0° | 2.2 cm | **31%** (9, open 0) | 0.0 mm, 2.1 mm |
| Jedi Academy | block | before | 150 | 0 | 0 | 150 | **9.6 cm** (52, open 52) | 0.6 cm, **7.8 cm** (76, open 76) | **6.1 cm** (123, open 123) | 0.2 cm, 0.2 cm |  | **17.4 mm** (148, open 148) | **6.9 cm** (2, open 2), **14.3 mm** (12, open 12) | **6.7 cm** (17, open 17), **7.6 cm** (2, open 2) |  |  | **153°** (21, open 21) |  | **71%** (58, open 58) | **15.0 mm** (61, open 61) |
| Jedi Academy | block | now | 150 | 110 | 40 | 0 | **4.1 cm** (10, open 0) | 0.0 cm, 0.3 cm | 0.3 cm, 0.0 cm | **2.8 cm** (10, open 0), **6.7 cm** (10, open 0) | **7.5 cm** (13, open 0), **96°** (6, open 0) | **15.9 mm** (11, open 0) | **2.5 cm** (1, open 0), 2.7 mm | **4.2 cm** (4, open 0), **3.4 cm** (1, open 0), **3.7 cm** (1, open 0) | **1.5 cm** (2, open 0) | 72° | 11° | **9.9 cm** (2, open 0) | **41%** (14, open 0) | 2.0 mm, 2.5 mm |
| Jedi Academy | climb | before | 10 | 5 | 0 | 5 |  |  | **3.9 cm** (5, open 5) | 0.0 cm, 0.0 cm |  | **14.5 mm** (2, open 2) |  | 0.0 cm |  |  | **15°** (1, open 1) |  | 23% | 1.4 mm |
| Jedi Academy | climb | now | 10 | 10 | 0 | 0 |  |  |  | 0.5 cm, 0.1 cm | 0.1 cm, 42° | 2.7 mm |  | 0.0 cm, 0.0 cm | 0.0 cm | 60° | 7° | 0.0 cm | 20% | 0.0 mm, 1.2 mm |
| Jedi Academy | crouch | before | 26 | 0 | 0 | 26 | **8.6 cm** (6, open 6) | 0.2 cm, **10.4 cm** (12, open 12) | **6.9 cm** (26, open 26) | 0.0 cm, 0.0 cm |  | **14.5 mm** (2, open 2) | **4.7 cm** (2, open 2), **14.3 mm** (2, open 2) | **7.5 cm** (4, open 4) |  |  | **17°** (1, open 1), 3° |  | **46%** (11, open 11) | **14.9 mm** (11, open 11) |
| Jedi Academy | crouch | now | 26 | 24 | 2 | 0 | **3.5 cm** (2, open 0) | 0.0 cm, 0.3 cm | 0.9 cm, 0.0 cm | **1.2 cm** (1, open 0), 0.2 cm | **3.4 cm** (2, open 0), 44° | 2.7 mm | 0.9 cm, **4.0 mm** (2, open 0) | **4.6 cm** (2, open 0), 0.4 cm | 0.7 cm | 60° | 11°, 9° | 1.6 cm | **36%** (2, open 0) | 0.0 mm, 2.2 mm |
| Jedi Academy | death | before | 100 | 1 | 0 | 99 | **18.0 cm** (31, open 31) | 0.0 cm, **12.1 cm** (64, open 64) | **28.1 cm** (97, open 97) |  |  |  |  | **7.0 cm** (23, open 23) |  |  | **23°** (2, open 2), 0° |  | **46%** (34, open 34) | **15.0 mm** (43, open 43) |
| Jedi Academy | death | now | 100 | 80 | 20 | 0 | **8.3 cm** (11, open 0) | **1.7 cm** (2, open 0), 0.9 cm | 0.7 cm, **1.4 cm** (2, open 0) |  |  |  |  | **5.9 cm** (10, open 0), 0.0 cm | 0.3 cm |  | 9°, 8° | 4.7 cm | 23% | 0.0 mm, 2.7 mm |
| Jedi Academy | dodge | before | 24 | 2 | 0 | 22 |  |  | **2.5 cm** (19, open 19) |  |  |  |  | **4.3 cm** (1, open 1) |  |  | 6° |  | 18% | **6.7 mm** (8, open 8) |
| Jedi Academy | dodge | now | 24 | 24 | 0 | 0 |  |  | 0.1 cm, 0.0 cm |  |  |  |  | 0.0 cm, 0.0 cm | 0.0 cm |  | 8° | 0.0 cm | 13% | 0.0 mm, 1.4 mm |
| Jedi Academy | fall | before | 16 | 9 | 0 | 7 |  |  | **1.4 cm** (2, open 2) |  |  |  |  | 0.0 cm |  |  | 0° |  | **27%** (3, open 3) | **2.5 mm** (2, open 2) |
| Jedi Academy | fall | now | 16 | 16 | 0 | 0 |  |  |  |  |  |  |  | 0.0 cm, 0.0 cm | 0.0 cm |  | 1° |  | 20% | 0.0 mm, 1.9 mm |
| Jedi Academy | fists | before | 4 | 0 | 0 | 4 | **2.0 cm** (1, open 1) | 0.0 cm, **3.5 cm** (4, open 4) | **1.3 cm** (4, open 4) |  |  |  |  | 2.1 cm |  |  | 4° |  | 15% | 0.0 mm |
| Jedi Academy | fists | now | 4 | 4 | 0 | 0 | 0.8 cm | 0.0 cm, 0.3 cm | 0.0 cm, 0.0 cm |  |  |  |  | 0.0 cm, 0.0 cm | 0.0 cm |  | 7° | 0.0 cm | 12% | 0.0 mm, 1.8 mm |
| Jedi Academy | flip | before | 100 | 2 | 0 | 98 | **5.6 cm** (2, open 2) | **1.3 cm** (1, open 1), **4.6 cm** (8, open 8) | **19.0 cm** (64, open 64) | 0.0 cm, 0.0 cm |  | **17.4 mm** (20, open 20) |  | **5.9 cm** (15, open 15), 2.8 cm |  |  | **19°** (7, open 7) |  | **77%** (73, open 73) | **15.0 mm** (48, open 48) |
| Jedi Academy | flip | now | 100 | 74 | 26 | 0 | 0.1 cm | 0.0 cm, 0.1 cm | 0.0 cm, 0.3 cm | **2.1 cm** (2, open 0), **5.7 cm** (2, open 0) | **4.9 cm** (2, open 0), **85°** (2, open 0) | **18.8 mm** (2, open 0) |  | **5.2 cm** (7, open 0), **3.6 cm** (3, open 0), **6.9 cm** (6, open 0) | **1.9 cm** (1, open 0) | 59° | 13° | **5.0 cm** (1, open 0) | **34%** (10, open 0) | 1.4 mm, 3.8 mm |
| Jedi Academy | force | before | 84 | 0 | 0 | 84 | **15.1 cm** (28, open 28) | 0.5 cm, **11.0 cm** (74, open 74) | **9.8 cm** (74, open 74) | 0.0 cm, 0.0 cm |  | **14.5 mm** (2, open 2) | **4.4 cm** (2, open 2), **15.4 mm** (2, open 2) | **5.4 cm** (23, open 23) |  |  | **27°** (4, open 4), 0° |  | **60%** (15, open 15) | **15.0 mm** (17, open 17) |
| Jedi Academy | force | now | 84 | 64 | 20 | 0 | **5.6 cm** (13, open 0) | 0.0 cm, 0.3 cm | 0.1 cm, 0.0 cm | 0.3 cm, 0.4 cm | **4.4 cm** (2, open 0), 45° | **3.1 mm** (1, open 0) | **5.0 cm** (2, open 0), 2.9 mm | **4.5 cm** (4, open 0), 0.5 cm | **1.2 cm** (2, open 0) | 57° | 14°, 1° | 2.4 cm | **35%** (4, open 0) | 0.0 mm, 2.5 mm |
| Jedi Academy | get up | before | 46 | 0 | 0 | 46 | **5.0 cm** (6, open 6) | 0.0 cm, **5.9 cm** (14, open 14) | **12.2 cm** (45, open 45) |  |  |  |  | **6.0 cm** (13, open 13) |  |  | **22°** (5, open 5) |  | **63%** (29, open 29) | **15.0 mm** (21, open 21) |
| Jedi Academy | get up | now | 46 | 31 | 15 | 0 | 0.6 cm | 0.0 cm, 0.3 cm | 0.1 cm, **1.0 cm** (1, open 0) |  |  |  |  | **6.8 cm** (9, open 0), 0.0 cm | 0.0 cm |  | 14° | 4.8 cm | **35%** (9, open 0) | 0.0 mm, 3.4 mm |
| Jedi Academy | grenade | before | 4 | 0 | 0 | 4 | **3.1 cm** (2, open 2) | 0.0 cm, **2.8 cm** (4, open 4) | **1.3 cm** (2, open 2) |  |  |  |  | 1.3 cm |  |  | 12° |  | **31%** (4, open 4) | **6.4 mm** (2, open 2) |
| Jedi Academy | grenade | now | 4 | 4 | 0 | 0 | 0.9 cm | 0.0 cm, 0.3 cm | 0.0 cm, 0.0 cm |  |  |  |  | 0.0 cm, 0.0 cm | 0.0 cm |  | 3° | 0.0 cm | 18% | 0.0 mm, 1.3 mm |
| Jedi Academy | hit | before | 72 | 0 | 0 | 72 | **11.6 cm** (22, open 22) | 0.1 cm, **13.7 cm** (53, open 53) | **8.3 cm** (58, open 58) |  |  |  |  | **6.6 cm** (16, open 16) |  |  | 13°, 4° |  | **66%** (9, open 9) | **15.0 mm** (16, open 16) |
| Jedi Academy | hit | now | 72 | 68 | 4 | 0 | **5.5 cm** (2, open 0) | 1.0 cm, 0.3 cm | 0.3 cm, 0.2 cm |  |  |  |  | **3.8 cm** (4, open 0), 0.0 cm | 0.3 cm |  | 9°, 13° | 4.7 cm | 24% | 0.0 mm, 2.2 mm |
| Jedi Academy | jump | before | 42 | 2 | 0 | 40 | **4.0 cm** (3, open 3) | 0.0 cm, **2.2 cm** (4, open 4) | **3.6 cm** (38, open 38) |  |  |  |  | **4.3 cm** (2, open 2) |  |  | 13° |  | **34%** (6, open 6) | **15.0 mm** (10, open 10) |
| Jedi Academy | jump | now | 42 | 42 | 0 | 0 | 0.5 cm | 0.0 cm, 0.1 cm | 0.0 cm, 0.0 cm |  |  |  |  | 1.6 cm, 0.0 cm | 0.0 cm |  | 6° | 0.0 cm | 21% | 0.0 mm, 2.5 mm |
| Jedi Academy | kick | before | 24 | 0 | 0 | 24 | **11.8 cm** (6, open 6) | 0.0 cm, **8.4 cm** (10, open 10) | **5.9 cm** (16, open 16) | 0.0 cm, 0.0 cm |  | **17.4 mm** (24, open 24) |  | 2.6 cm |  |  | **19°** (4, open 4) |  | **60%** (15, open 15) | **15.0 mm** (15, open 15) |
| Jedi Academy | kick | now | 24 | 19 | 5 | 0 | **3.0 cm** (2, open 0) | 0.0 cm, 0.3 cm | 0.1 cm, 0.0 cm | 0.3 cm, 0.2 cm | 0.1 cm, 36° | 2.4 mm |  | 2.8 cm, 0.0 cm | 0.0 cm | 55° | 8° | **10.8 cm** (1, open 0) | **31%** (2, open 0) | 0.6 mm, 4.6 mm |
| Jedi Academy | lock | before | 252 | 3 | 0 | 249 | **25.4 cm** (119, open 119) | 0.5 cm, **8.3 cm** (217, open 217) | **16.0 cm** (183, open 183) | **100.0 cm** (16, open 16), **100.0 cm** (16, open 16) |  | **17.9 mm** (212, open 212) | **9.1 cm** (28, open 28), **19.1 mm** (65, open 65) | **9.3 cm** (74, open 74), **4.2 cm** (3, open 3) |  |  | **166°** (51, open 51) |  | **63%** (93, open 93) | **15.0 mm** (88, open 88) |
| Jedi Academy | lock | now | 252 | 148 | 104 | 0 | **13.2 cm** (29, open 0) | 0.6 cm, 0.3 cm | **2.0 cm** (1, open 0), 0.0 cm | **100.0 cm** (23, open 0), **100.0 cm** (23, open 0) | **100.0 cm** (50, open 0), **93°** (11, open 0) | **14.4 mm** (12, open 0) | **6.9 cm** (13, open 0), **4.2 mm** (14, open 0) | **5.8 cm** (5, open 0), **3.9 cm** (2, open 0), 2.5 cm | **3.7 cm** (19, open 0) | 73° | **21°** (1, open 0) | **16.4 cm** (12, open 0) | **40%** (16, open 0) | 2.0 mm, 2.9 mm |
| Jedi Academy | lying | before | 66 | 3 | 0 | 63 | **12.3 cm** (2, open 2) | 0.0 cm, **8.5 cm** (6, open 6) | **24.5 cm** (59, open 59) |  |  |  |  | **7.6 cm** (4, open 4) |  |  | 13° |  | **43%** (9, open 9) | **14.9 mm** (16, open 16) |
| Jedi Academy | lying | now | 66 | 63 | 3 | 0 | **5.9 cm** (2, open 0) | **1.3 cm** (1, open 0), 0.3 cm | 0.2 cm, 0.9 cm |  |  |  |  | 1.5 cm, 0.0 cm | 0.9 cm |  | 8° | 3.0 cm | 22% | 0.0 mm, 2.5 mm |
| Jedi Academy | other | before | 40 | 0 | 0 | 40 | **6.9 cm** (8, open 8) | 0.0 cm, **7.1 cm** (18, open 18) | **11.1 cm** (40, open 40) | 0.0 cm, 0.0 cm |  | **14.5 mm** (4, open 4) | **5.7 cm** (2, open 2), **14.5 mm** (2, open 2) | **6.7 cm** (21, open 21), **3.1 cm** (1, open 1) |  |  | 13° |  | **77%** (24, open 24) | **15.0 mm** (2, open 2) |
| Jedi Academy | other | now | 40 | 22 | 18 | 0 | **5.7 cm** (2, open 0) | 0.0 cm, 0.1 cm | 0.1 cm, 0.0 cm | 0.2 cm, 0.4 cm | **2.3 cm** (2, open 0), 60° | 2.6 mm | 0.9 cm, 2.7 mm | **4.4 cm** (2, open 0), **3.6 cm** (1, open 0), **3.9 cm** (1, open 0) | **2.1 cm** (4, open 0) | 64° | 14° | 1.5 cm | **41%** (12, open 0) | 0.0 mm, 2.0 mm |
| Jedi Academy | ride | before | 136 | 39 | 0 | 97 | **5.3 cm** (11, open 11) | 0.0 cm, **118.3 cm** (51, open 51) | **23.7 cm** (50, open 50) |  |  |  |  | **4.6 cm** (11, open 11) |  |  | **19°** (5, open 5), 0° |  | **48%** (23, open 23) | **15.0 mm** (51, open 51) |
| Jedi Academy | ride | now | 136 | 129 | 7 | 0 |  |  |  |  |  |  |  | **4.3 cm** (3, open 0), 0.0 cm | 0.4 cm |  | 8°, 1° | **7.4 cm** (3, open 0) | **30%** (2, open 0) | 0.0 mm, 4.4 mm |
| Jedi Academy | roll | before | 10 | 0 | 0 | 10 |  |  | **8.5 cm** (10, open 10) | 0.0 cm, 0.0 cm |  | **14.5 mm** (2, open 2) |  | 1.4 cm |  |  | **21°** (1, open 1) |  | **44%** (7, open 7) | **15.0 mm** (5, open 5) |
| Jedi Academy | roll | now | 10 | 9 | 1 | 0 |  |  | 0.0 cm, **1.0 cm** (1, open 0) | 0.4 cm, 0.1 cm | 0.1 cm, 42° | 2.6 mm |  | 1.0 cm, 0.0 cm | 0.0 cm | 50° | 11° | 0.0 cm | 23% | 0.0 mm, 2.0 mm |
| Jedi Academy | run | before | 22 | 0 | 0 | 22 | **2.2 cm** (2, open 2) | 0.0 cm, **2.4 cm** (12, open 12) | **3.1 cm** (22, open 22) | 0.2 cm, 0.3 cm |  | **17.4 mm** (14, open 14) |  | 0.9 cm |  |  | 14°, 7° |  | **26%** (2, open 2) | **14.1 mm** (2, open 2) |
| Jedi Academy | run | now | 22 | 22 | 0 | 0 | 0.9 cm | 0.0 cm, 0.1 cm | 0.1 cm, 0.0 cm | 0.1 cm, 0.0 cm | 0.2 cm, 41° | 2.9 mm |  | 0.0 cm, 0.0 cm | 0.0 cm | 53° | 11°, 14° | 0.0 cm | 21% | 0.0 mm, 1.4 mm |
| Jedi Academy | saber | before | 1268 | 2 | 0 | 1266 | **30.8 cm** (370, open 370) | **1.1 cm** (2, open 2), **11.1 cm** (587, open 587) | **11.7 cm** (1012, open 1012) | **100.0 cm** (30, open 30), **100.0 cm** (27, open 27) |  | **18.9 mm** (1164, open 1164) | **13.0 cm** (120, open 120), **19.1 mm** (434, open 434) | **10.9 cm** (363, open 363), **8.8 cm** (18, open 18) |  |  | **178°** (182, open 182), 0° |  | **74%** (553, open 553) | **15.0 mm** (406, open 406) |
| Jedi Academy | saber | now | 1268 | 819 | 449 | 0 | **13.1 cm** (44, open 0) | 0.2 cm, 0.4 cm | 0.2 cm, 0.1 cm | **100.0 cm** (143, open 0), **100.0 cm** (169, open 0) | **100.0 cm** (288, open 0), **157°** (109, open 0) | **19.1 mm** (159, open 0) | **14.9 cm** (89, open 0), **18.9 mm** (50, open 0) | **6.2 cm** (61, open 0), **5.0 cm** (5, open 0), **4.5 cm** (4, open 0) | **2.8 cm** (22, open 0) | **77°** (1, open 0) | **17°** (1, open 0), 2° | **18.1 cm** (16, open 0) | **38%** (65, open 0) | 0.9 mm, 3.7 mm |
| Jedi Academy | sit | before | 44 | 2 | 0 | 42 | **9.6 cm** (14, open 14) | 0.5 cm, **6.8 cm** (37, open 37) | **10.4 cm** (36, open 36) |  |  |  |  | **6.3 cm** (10, open 10) |  |  | 11°, 0° |  | **37%** (13, open 13) | **14.9 mm** (6, open 6) |
| Jedi Academy | sit | now | 44 | 35 | 9 | 0 | **4.6 cm** (5, open 0) | 0.0 cm, 0.4 cm | 0.4 cm, 0.0 cm |  |  |  |  | **3.6 cm** (1, open 0), 0.0 cm | 0.0 cm |  | 9°, 0° | **7.4 cm** (2, open 0) | **26%** (1, open 0) | 0.0 mm, 2.3 mm |
| Jedi Academy | stand | before | 54 | 5 | 0 | 49 | **11.4 cm** (12, open 12) | 0.4 cm, **36.9 cm** (40, open 40) | **8.7 cm** (32, open 32) | 0.0 cm, 0.0 cm |  | **14.5 mm** (8, open 8) | 0.9 cm, **14.4 mm** (4, open 4) | **6.0 cm** (16, open 16) |  |  | 11°, 0° |  | **48%** (9, open 9) | 0.4 mm |
| Jedi Academy | stand | now | 54 | 52 | 2 | 0 | 1.5 cm | 0.4 cm, 0.1 cm | 0.1 cm, 0.0 cm | **2.4 cm** (2, open 0), 0.4 cm | 0.8 cm, **95°** (2, open 0) | **15.6 mm** (2, open 0) | 0.4 cm, 2.6 mm | 2.0 cm, 0.4 cm | 0.6 cm | 67° | 11°, 1° | 4.2 cm | 22% | 0.0 mm, 1.7 mm |
| Jedi Academy | swim | before | 4 | 0 | 0 | 4 | **2.4 cm** (4, open 4) | 0.0 cm, **12.9 cm** (4, open 4) | **4.2 cm** (4, open 4) |  |  |  |  | 0.0 cm |  |  | 3°, 1° |  | 18% | 0.0 mm |
| Jedi Academy | swim | now | 4 | 4 | 0 | 0 |  |  |  |  |  |  |  | 0.0 cm, 0.0 cm | 0.0 cm |  | 1°, 4° | 0.0 cm | 10% | 0.0 mm, 0.5 mm |
| Jedi Academy | talk | before | 76 | 6 | 0 | 70 | **4.9 cm** (20, open 20) | **1.8 cm** (2, open 2), **3.4 cm** (60, open 60) | **7.8 cm** (62, open 62) | **100.0 cm** (14, open 14), **100.0 cm** (14, open 14) |  | **19.1 mm** (26, open 26) | **4.8 cm** (4, open 4), **18.9 mm** (14, open 14) | **6.6 cm** (15, open 15), **5.5 cm** (1, open 1) |  |  | **33°** (17, open 17), 0° |  | **66%** (23, open 23) | **15.0 mm** (8, open 8) |
| Jedi Academy | talk | now | 76 | 56 | 20 | 0 | **2.2 cm** (4, open 0) | 0.3 cm, 0.3 cm | 0.1 cm, 0.0 cm | **100.0 cm** (18, open 0), **100.0 cm** (18, open 0) | **100.0 cm** (20, open 0), **174°** (11, open 0) | **18.2 mm** (17, open 0) | **6.1 cm** (8, open 0), **12.9 mm** (3, open 0) | **5.8 cm** (2, open 0), 0.9 cm, 2.3 cm | **1.5 cm** (2, open 0) | 72° | **17°** (2, open 0), 0° | **11.0 cm** (5, open 0) | **35%** (4, open 0) | 0.0 mm, 2.3 mm |
| Jedi Academy | turn | before | 24 | 0 | 0 | 24 | **6.6 cm** (4, open 4) | 0.5 cm, **2.4 cm** (24, open 24) | **1.5 cm** (12, open 12) |  |  |  |  | **3.1 cm** (1, open 1) |  |  | 9°, 5° |  | 22% | **2.5 mm** (4, open 4) |
| Jedi Academy | turn | now | 24 | 23 | 1 | 0 | **2.2 cm** (1, open 0) | 0.0 cm, 0.2 cm | 0.0 cm, 0.0 cm |  |  |  |  | 0.9 cm, 0.0 cm | 0.2 cm |  | 4°, 5° | 1.3 cm | 15% | 0.0 mm, 1.6 mm |
| Jedi Academy | use | before | 42 | 0 | 0 | 42 | **2.9 cm** (4, open 4) | 0.0 cm, **2.4 cm** (42, open 42) | **1.5 cm** (32, open 32) |  |  |  |  | **3.8 cm** (1, open 1) |  |  | 5°, 0° |  | **43%** (8, open 8) | **3.7 mm** (2, open 2) |
| Jedi Academy | use | now | 42 | 41 | 1 | 0 | 0.1 cm | 0.0 cm, 0.1 cm | 0.0 cm, 0.0 cm |  |  |  |  | 1.4 cm, 0.0 cm | **1.1 cm** (1, open 0) |  | 6°, 0° | 0.6 cm | 23% | 0.0 mm, 1.6 mm |
| Jedi Academy | walk | before | 28 | 0 | 0 | 28 | **6.2 cm** (22, open 22) | **1.1 cm** (1, open 1), **3.3 cm** (24, open 24) | **2.6 cm** (26, open 26) | 0.2 cm, 0.0 cm |  | **17.4 mm** (12, open 12) | 0.9 cm, **14.5 mm** (2, open 2) | **5.7 cm** (3, open 3), 2.8 cm |  |  | 5°, 8° |  | **28%** (2, open 2) | **15.0 mm** (1, open 1) |
| Jedi Academy | walk | now | 28 | 23 | 5 | 0 | **4.0 cm** (4, open 0) | 0.1 cm, 0.3 cm | 0.3 cm, 0.0 cm | 0.2 cm, 0.0 cm | 0.1 cm, 41° | 2.6 mm | 0.3 cm, 2.2 mm | 0.3 cm, 0.3 cm | 0.1 cm | 50° | 10°, **18°** (1, open 0) | 2.9 cm | 13% | 0.0 mm, 1.7 mm |
| KOTOR 1 | blaster | before | 33 | 0 | 0 | 33 | **2.9 cm** (3, open 3) | **1.2 cm** (2, open 2), **3.3 cm** (24, open 24) | **1.6 cm** (2, open 2) | 0.4 cm, **3.2 cm** (3, open 3) |  | **16.6 mm** (33, open 33) | **5.9 cm** (14, open 14), **34.0 mm** (19, open 19) | **4.5 cm** (5, open 5) |  |  | 0° |  | **30%** (2, open 2) | **13.0 mm** (4, open 4) |
| KOTOR 1 | blaster | now | 33 | 31 | 2 | 0 | 0.3 cm | 0.0 cm, 0.3 cm | 0.0 cm, 0.0 cm | 0.6 cm, 0.3 cm | **1.7 cm** (1, open 0), 43° | **3.4 mm** (1, open 0) | 0.9 cm, 2.7 mm | 0.0 cm, 2.4 cm | 0.2 cm | 74° | 11° | 2.4 cm | 20% | 0.0 mm, 1.7 mm |
| KOTOR 1 | block | before | 66 | 0 | 0 | 66 | **6.0 cm** (36, open 36) | **4.1 cm** (20, open 20), **5.9 cm** (35, open 35) | **2.1 cm** (10, open 10) | **2.2 cm** (8, open 8), 0.9 cm |  | **18.3 mm** (66, open 66) | **8.4 cm** (31, open 31), **19.1 mm** (39, open 39) | **5.4 cm** (8, open 8), **4.3 cm** (1, open 1) |  |  | 0° |  | **33%** (9, open 9) | **14.9 mm** (18, open 18) |
| KOTOR 1 | block | now | 66 | 39 | 27 | 0 | **3.0 cm** (6, open 0) | 0.7 cm, 0.3 cm | 0.1 cm, 0.0 cm | **3.2 cm** (8, open 0), **6.2 cm** (10, open 0) | **7.6 cm** (16, open 0), **128°** (4, open 0) | **15.7 mm** (8, open 0) | **4.4 cm** (4, open 0), **4.4 mm** (6, open 0) | **4.7 cm** (2, open 0), **4.4 cm** (1, open 0), 2.3 cm | **1.1 cm** (1, open 0) | 73° | 11° | 3.9 cm | **28%** (2, open 0) | 0.0 mm, 3.3 mm |
| KOTOR 1 | cutscene | before | 2592 | 1575 | 0 | 1017 | **76.0 cm** (248, open 248) | **6.6 cm** (65, open 65), **205.3 cm** (443, open 443) | **9.4 cm** (177, open 177) | **1.4 cm** (11, open 11), **2.3 cm** (13, open 13) |  | **18.2 mm** (98, open 98) | **11.4 cm** (27, open 27), **15.4 mm** (30, open 30) | **8.7 cm** (237, open 237), **7.2 cm** (1, open 1) |  |  | 0°, 0° |  | **86%** (152, open 152) | **15.0 mm** (315, open 315) |
| KOTOR 1 | cutscene | now | 2582 | 2353 | 229 | 0 | **8.7 cm** (64, open 0) | **14.4 cm** (12, open 0), **1.2 cm** (3, open 0) | **4.1 cm** (35, open 0), **13.4 cm** (29, open 0) | **3.3 cm** (20, open 0), **6.6 cm** (18, open 0) | **10.3 cm** (42, open 0), **150°** (29, open 0) | **15.9 mm** (18, open 0) | **9.5 cm** (25, open 0), **9.7 mm** (8, open 0) | **6.7 cm** (26, open 0), **6.5 cm** (1, open 0), 1.6 cm | **3.8 cm** (38, open 0) | 72° | **24°** (5, open 0), 10° | **14.4 cm** (12, open 0) | **92%** (19, open 0) | 2.0 mm, 5.8 mm |
| KOTOR 1 | death | before | 6 | 0 | 0 | 6 | **3.1 cm** (2, open 2) | 0.0 cm, **16.1 cm** (5, open 5) | **8.3 cm** (6, open 6) |  |  |  |  | **3.4 cm** (1, open 1) |  |  | 0° |  | **33%** (3, open 3) | **15.0 mm** (1, open 1) |
| KOTOR 1 | death | now | 6 | 5 | 1 | 0 | **2.1 cm** (1, open 0) | 0.0 cm, 0.3 cm | 0.0 cm, 0.0 cm |  |  |  |  | 1.1 cm, 0.0 cm | 0.0 cm |  | 14° | 0.1 cm | 22% | 0.0 mm, 1.5 mm |
| KOTOR 1 | dodge | before | 30 | 0 | 0 | 30 | **3.7 cm** (17, open 17) | **3.5 cm** (12, open 12), **10.6 cm** (25, open 25) | **5.9 cm** (16, open 16) | 1.0 cm, **2.8 cm** (2, open 2) |  | **18.4 mm** (28, open 28) | **3.8 cm** (11, open 11), **33.0 mm** (16, open 16) | **5.6 cm** (4, open 4), 2.4 cm |  |  | 0° |  | **26%** (5, open 5) | **14.8 mm** (12, open 12) |
| KOTOR 1 | dodge | now | 30 | 17 | 13 | 0 | **2.2 cm** (3, open 0) | 0.6 cm, 0.5 cm | 0.5 cm, 0.0 cm | 0.3 cm, 0.2 cm | **8.1 cm** (8, open 0), **65°** (2, open 0) | 2.9 mm | 1.7 cm, 2.9 mm | **6.1 cm** (1, open 0), 0.0 cm, **4.3 cm** (2, open 0) | 0.5 cm | 60° | 8° | **7.0 cm** (1, open 0) | 23% | 0.0 mm, 2.5 mm |
| KOTOR 1 | draw | before | 22 | 0 | 0 | 22 | **4.9 cm** (7, open 7) | **1.5 cm** (3, open 3), **2.5 cm** (14, open 14) | **1.2 cm** (2, open 2) | **1.8 cm** (4, open 4), **4.0 cm** (10, open 10) |  | **18.3 mm** (22, open 22) | **6.9 cm** (9, open 9), **34.0 mm** (14, open 14) | **6.4 cm** (9, open 9), **5.9 cm** (4, open 4) |  |  | 0° |  | 21% | **5.8 mm** (5, open 5) |
| KOTOR 1 | draw | now | 22 | 4 | 18 | 0 | 0.9 cm | 0.0 cm, 0.3 cm | 0.2 cm, 0.0 cm | **3.2 cm** (12, open 0), **7.1 cm** (12, open 0) | **7.5 cm** (17, open 0), **146°** (13, open 0) | **18.6 mm** (12, open 0) | **3.4 cm** (7, open 0), **11.3 mm** (5, open 0) | **3.7 cm** (1, open 0), **4.4 cm** (2, open 0), **3.2 cm** (1, open 0) | 0.7 cm | 72° | 10° | 2.0 cm | 21% | 0.0 mm, 1.5 mm |
| KOTOR 1 | fists | before | 4 | 0 | 0 | 4 | **5.3 cm** (4, open 4) | **1.5 cm** (1, open 1), **4.8 cm** (4, open 4) | **1.3 cm** (1, open 1) |  |  |  |  | 0.1 cm |  |  | 0° |  | **27%** (1, open 1) | **13.4 mm** (2, open 2) |
| KOTOR 1 | fists | now | 4 | 4 | 0 | 0 | 1.5 cm | 0.0 cm, 0.5 cm | 0.4 cm, 0.0 cm |  |  |  |  | 0.0 cm, 0.0 cm | 0.0 cm |  | 8° | 0.0 cm | 19% | 0.0 mm, 2.2 mm |
| KOTOR 1 | force | before | 26 | 2 | 0 | 24 | **3.3 cm** (5, open 5) | **1.2 cm** (1, open 1), **7.7 cm** (19, open 19) | 0.9 cm | 0.0 cm, 0.0 cm |  | **14.5 mm** (6, open 6) |  | **5.0 cm** (2, open 2), 0.0 cm |  |  | 0°, 0° |  | 22% | **11.6 mm** (7, open 7) |
| KOTOR 1 | force | now | 26 | 26 | 0 | 0 | 0.8 cm | 0.0 cm, 0.3 cm | 0.0 cm, 0.0 cm | 0.4 cm, 0.0 cm | 0.2 cm, 44° | 2.9 mm |  | 0.5 cm, 0.0 cm, 0.0 cm | 0.0 cm | 60° | 5°, 0° | 0.6 cm | 17% | 0.0 mm, 1.8 mm |
| KOTOR 1 | get up | before | 6 | 0 | 0 | 6 | **6.4 cm** (3, open 3) | **1.3 cm** (1, open 1), **15.9 cm** (4, open 4) | **10.1 cm** (4, open 4) |  |  |  |  | **3.6 cm** (1, open 1) |  |  | 0° |  | **32%** (3, open 3) | **14.7 mm** (5, open 5) |
| KOTOR 1 | get up | now | 6 | 4 | 2 | 0 | **3.4 cm** (2, open 0) | 0.1 cm, 0.6 cm | 0.3 cm, 0.0 cm |  |  |  |  | 2.4 cm, 0.0 cm | 0.0 cm |  | 10° | 0.0 cm | 21% | 0.0 mm, 2.7 mm |
| KOTOR 1 | grenade | before | 4 | 0 | 0 | 4 | **3.3 cm** (4, open 4) | 0.4 cm, **5.4 cm** (4, open 4) | **3.7 cm** (3, open 3) |  |  |  |  | 1.4 cm |  |  | 0° |  | 19% | **13.5 mm** (2, open 2) |
| KOTOR 1 | grenade | now | 4 | 4 | 0 | 0 | 0.9 cm | 0.0 cm, 0.6 cm | 0.0 cm, 0.0 cm |  |  |  |  | 0.7 cm, 0.0 cm | 0.0 cm |  | 8° | 0.0 cm | 12% | 0.0 mm, 1.6 mm |
| KOTOR 1 | hit | before | 88 | 2 | 0 | 86 | **7.3 cm** (49, open 49) | **3.2 cm** (28, open 28), **7.3 cm** (56, open 56) | **2.2 cm** (16, open 16) | **2.2 cm** (10, open 10), 0.9 cm |  | **18.4 mm** (82, open 82) | **8.5 cm** (39, open 39), **19.2 mm** (45, open 45) | **6.5 cm** (7, open 7), **4.3 cm** (3, open 3) |  |  | 0° |  | **40%** (13, open 13) | **14.9 mm** (28, open 28) |
| KOTOR 1 | hit | now | 88 | 48 | 40 | 0 | **3.3 cm** (10, open 0) | 0.8 cm, 0.6 cm | 0.1 cm, 0.0 cm | **3.2 cm** (11, open 0), **6.3 cm** (11, open 0) | **8.3 cm** (23, open 0), **141°** (12, open 0) | **15.7 mm** (12, open 0) | **4.4 cm** (5, open 0), **14.1 mm** (9, open 0) | 2.0 cm, **4.4 cm** (2, open 0), **3.5 cm** (1, open 0) | **1.3 cm** (1, open 0) | 72° | 12° | 3.9 cm | **28%** (3, open 0) | 0.0 mm, 3.2 mm |
| KOTOR 1 | lying | before | 10 | 3 | 0 | 7 | 1.4 cm | 0.0 cm, **13.7 cm** (2, open 2) | **7.7 cm** (6, open 6) |  |  |  |  | 0.9 cm |  |  | 0°, 0° |  | **27%** (1, open 1) | 0.0 mm |
| KOTOR 1 | lying | now | 10 | 10 | 0 | 0 | 0.8 cm | 0.0 cm, 0.3 cm | 0.0 cm, 0.0 cm |  |  |  |  | 0.0 cm, 0.0 cm | 0.0 cm |  | 3°, 1° | 0.6 cm | 14% | 0.0 mm, 1.1 mm |
| KOTOR 1 | melee | before | 10 | 0 | 0 | 10 | **4.9 cm** (7, open 7) | 0.5 cm, **18.0 cm** (8, open 8) | **12.6 cm** (8, open 8) | 0.0 cm, 0.0 cm |  | **16.0 mm** (10, open 10) |  | **9.1 cm** (1, open 1) |  |  | 0° |  | **28%** (4, open 4) | **15.0 mm** (3, open 3) |
| KOTOR 1 | melee | now | 10 | 9 | 1 | 0 | 1.4 cm | 0.4 cm, 0.4 cm | 0.0 cm, **1.4 cm** (1, open 0) | 0.1 cm, 0.0 cm | 0.0 cm, 43° | 2.2 mm |  | 0.4 cm, 1.1 cm | 0.0 cm | 52° | 8° | 0.0 cm | 21% | 0.0 mm, 2.1 mm |
| KOTOR 1 | ready | before | 18 | 1 | 0 | 17 | 0.8 cm | **2.0 cm** (4, open 4), **2.1 cm** (9, open 9) | **1.0 cm** (1, open 1) | 1.0 cm, 0.9 cm |  | **17.7 mm** (16, open 16) | 1.0 cm, **24.6 mm** (8, open 8) | 1.7 cm |  |  | 0°, 0° |  | 22% | **6.0 mm** (2, open 2) |
| KOTOR 1 | ready | now | 18 | 18 | 0 | 0 | 0.1 cm | 0.0 cm, 0.5 cm | 0.5 cm, 0.0 cm | 0.3 cm, 0.0 cm | 0.2 cm, 43° | 2.9 mm | 0.2 cm, 2.3 mm | 0.0 cm, 0.0 cm, 0.2 cm | 0.7 cm | 53° | 3°, 2° | 0.3 cm | 18% | 0.0 mm, 1.8 mm |
| KOTOR 1 | run | before | 12 | 1 | 0 | 11 |  |  | **3.9 cm** (7, open 7) | 0.7 cm, 0.5 cm |  | **17.7 mm** (8, open 8) | 0.4 cm, **10.9 mm** (2, open 2) | 2.4 cm |  |  | 0°, 0° |  | 20% | 1.8 mm |
| KOTOR 1 | run | now | 12 | 12 | 0 | 0 |  |  | 0.2 cm, 0.0 cm | 0.1 cm, 0.0 cm | 0.2 cm, 45° | 2.9 mm | 0.0 cm, 2.1 mm | 0.7 cm, 0.6 cm | 0.0 cm | 50° | 11°, 4° | 0.0 cm | 15% | 0.0 mm, 1.6 mm |
| KOTOR 1 | saber | before | 84 | 0 | 0 | 84 | **5.6 cm** (44, open 44) | **5.4 cm** (26, open 26), **10.8 cm** (47, open 47) | **7.6 cm** (37, open 37) | **2.2 cm** (19, open 19), **2.8 cm** (2, open 2) |  | **18.3 mm** (84, open 84) | **12.3 cm** (49, open 49), **19.2 mm** (56, open 56) | **4.5 cm** (9, open 9), **5.1 cm** (1, open 1) |  |  | 0° |  | **36%** (31, open 31) | **15.0 mm** (34, open 34) |
| KOTOR 1 | saber | now | 84 | 20 | 64 | 0 | **3.6 cm** (13, open 0) | **1.0 cm** (1, open 0), 0.4 cm | 0.4 cm, 0.1 cm | **3.1 cm** (33, open 0), **6.8 cm** (33, open 0) | **13.7 cm** (48, open 0), **139°** (32, open 0) | **19.0 mm** (33, open 0) | **14.1 cm** (21, open 0), **13.1 mm** (19, open 0) | **4.3 cm** (4, open 0), **4.9 cm** (2, open 0), **4.5 cm** (3, open 0) | **1.5 cm** (2, open 0) | 73° | 13° | 1.9 cm | **31%** (2, open 0) | 0.0 mm, 3.7 mm |
| KOTOR 1 | sit | before | 4 | 0 | 0 | 4 | **4.2 cm** (2, open 2) | **1.4 cm** (2, open 2), **4.9 cm** (4, open 4) | **5.3 cm** (4, open 4) |  |  |  |  | **4.5 cm** (1, open 1) |  |  | 0°, 0° |  | **32%** (1, open 1) | **14.7 mm** (1, open 1) |
| KOTOR 1 | sit | now | 4 | 3 | 1 | 0 | 1.2 cm | 0.0 cm, 0.4 cm | 0.0 cm, 0.0 cm |  |  |  |  | 1.6 cm, 0.0 cm | 0.6 cm |  | 11°, **21°** (1, open 0) | 2.1 cm | 22% | 0.0 mm, 1.2 mm |
| KOTOR 1 | stand | before | 20 | 9 | 0 | 11 | **5.8 cm** (4, open 4) | **1.9 cm** (5, open 5), **11.0 cm** (3, open 3) | **4.6 cm** (3, open 3) |  |  |  |  | **5.6 cm** (3, open 3) |  |  | 0°, 0° |  | **35%** (3, open 3) | 1.7 mm |
| KOTOR 1 | stand | now | 20 | 18 | 2 | 0 | **3.7 cm** (2, open 0) | 0.0 cm, 0.3 cm | 0.3 cm, 0.0 cm |  |  |  |  | 2.7 cm, 0.0 cm | **1.2 cm** (1, open 0) |  | 6°, 1° | 2.4 cm | 22% | 0.0 mm, 1.6 mm |
| KOTOR 1 | talk | before | 44 | 20 | 0 | 24 | **4.9 cm** (7, open 7) | **1.8 cm** (9, open 9), **4.1 cm** (11, open 11) | **6.0 cm** (4, open 4) |  |  |  |  | **5.3 cm** (9, open 9) |  |  | 0°, 0° |  | **27%** (2, open 2) | **14.7 mm** (4, open 4) |
| KOTOR 1 | talk | now | 44 | 43 | 1 | 0 | 1.3 cm | 0.2 cm, 0.4 cm | 0.3 cm, 0.0 cm |  |  |  |  | **3.5 cm** (1, open 0), 0.0 cm | 0.0 cm |  | 7°, 1° | 4.1 cm | 18% | 0.0 mm, 1.7 mm |
| KOTOR 1 | turn | before | 4 | 0 | 0 | 4 | **9.1 cm** (4, open 4) | **1.5 cm** (1, open 1), **3.0 cm** (4, open 4) | **3.1 cm** (2, open 2) |  |  |  |  | 1.8 cm |  |  | 0° |  | 10% | 0.0 mm |
| KOTOR 1 | turn | now | 4 | 0 | 4 | 0 | **6.1 cm** (4, open 0) | 0.1 cm, 0.4 cm | 0.3 cm, 0.0 cm |  |  |  |  | 0.0 cm, 0.0 cm | 0.0 cm |  | 5° | 0.0 cm | 8% | 0.0 mm, 1.0 mm |
| KOTOR 1 | use | before | 26 | 5 | 0 | 21 | **7.7 cm** (7, open 7) | **1.6 cm** (1, open 1), **12.5 cm** (13, open 13) | **8.6 cm** (10, open 10) |  |  |  |  | **3.8 cm** (4, open 4) |  |  | 0°, 0° |  | **31%** (6, open 6) | **14.9 mm** (4, open 4) |
| KOTOR 1 | use | now | 26 | 25 | 1 | 0 | **2.3 cm** (1, open 0) | 0.0 cm, 0.6 cm | 0.3 cm, 0.0 cm |  |  |  |  | 0.9 cm, 0.0 cm | 0.3 cm |  | 7°, 0° | 0.2 cm | 21% | 0.0 mm, 1.5 mm |
| KOTOR 1 | walk | before | 12 | 0 | 0 | 12 | **6.5 cm** (1, open 1) | **1.4 cm** (6, open 6), **3.2 cm** (12, open 12) | **3.4 cm** (12, open 12) | 0.8 cm, **1.6 cm** (2, open 2) |  | **17.7 mm** (8, open 8) | **2.7 cm** (1, open 1), **10.9 mm** (2, open 2) | 1.6 cm |  |  | 0°, 0° |  | **38%** (1, open 1) | 0.0 mm |
| KOTOR 1 | walk | now | 12 | 12 | 0 | 0 | 1.4 cm | 0.0 cm, 0.7 cm | 0.2 cm, 0.0 cm | 0.1 cm, 0.0 cm | 0.2 cm, 44° | 2.9 mm | 0.1 cm, 2.1 mm | 1.2 cm, 0.0 cm | 0.0 cm | 43° | 9°, 1° | 0.0 cm | 19% | 0.0 mm, 0.9 mm |
| KOTOR 2 | blaster | before | 41 | 0 | 0 | 41 | **3.5 cm** (6, open 6) | **3.1 cm** (8, open 8), **5.3 cm** (26, open 26) | **5.2 cm** (4, open 4) | **2.5 cm** (4, open 4), **5.6 cm** (7, open 7) |  | **16.6 mm** (33, open 33) | **5.7 cm** (12, open 12), **33.5 mm** (18, open 18) | **4.5 cm** (5, open 5) |  |  | 0° |  | **30%** (2, open 2) | **13.0 mm** (5, open 5) |
| KOTOR 2 | blaster | now | 41 | 40 | 1 | 0 | 0.6 cm | 0.3 cm, 0.3 cm | 0.0 cm, 0.0 cm | 0.6 cm, 0.3 cm | 1.4 cm, 43° | **3.3 mm** (1, open 0) | 0.9 cm, 2.7 mm | 0.4 cm, 2.0 cm | 0.2 cm | 74° | 11° | 2.6 cm | 20% | 0.0 mm, 1.7 mm |
| KOTOR 2 | block | before | 132 | 4 | 0 | 128 | **7.9 cm** (79, open 79) | **4.1 cm** (31, open 31), **12.3 cm** (82, open 82) | **8.8 cm** (43, open 43) | **2.2 cm** (9, open 9), 0.9 cm |  | **18.3 mm** (100, open 100) | **10.3 cm** (44, open 44), **19.1 mm** (59, open 59) | **6.3 cm** (19, open 19), **4.3 cm** (2, open 2) |  |  | 0° |  | **39%** (22, open 22) | **15.0 mm** (42, open 42) |
| KOTOR 2 | block | now | 132 | 86 | 46 | 0 | **3.1 cm** (11, open 0) | 0.7 cm, 0.4 cm | **2.5 cm** (1, open 0), 0.0 cm | **3.2 cm** (8, open 0), **6.2 cm** (10, open 0) | **7.6 cm** (19, open 0), **128°** (4, open 0) | **18.3 mm** (8, open 0) | **3.8 cm** (9, open 0), **4.4 mm** (10, open 0) | **4.7 cm** (5, open 0), **4.4 cm** (2, open 0), **3.3 cm** (1, open 0) | **1.1 cm** (1, open 0) | 74° | 12° | 3.9 cm | **28%** (2, open 0) | 1.2 mm, 3.3 mm |
| KOTOR 2 | cutscene | before | 936 | 158 | 0 | 778 | **15.6 cm** (345, open 345) | **4.9 cm** (147, open 147), **83.8 cm** (507, open 507) | **11.0 cm** (279, open 279) | **1.4 cm** (30, open 30), **2.3 cm** (20, open 20) |  | **18.7 mm** (274, open 274) | **11.4 cm** (130, open 130), **21.9 mm** (131, open 131) | **7.8 cm** (148, open 148), **7.2 cm** (2, open 2) |  |  | 0°, 0° |  | **41%** (123, open 123) | **15.0 mm** (172, open 172) |
| KOTOR 2 | cutscene | now | 936 | 708 | 228 | 0 | **17.2 cm** (76, open 0) | **14.4 cm** (14, open 0), 0.7 cm | 0.4 cm, **13.4 cm** (6, open 0) | **3.3 cm** (55, open 0), **6.6 cm** (52, open 0) | **11.7 cm** (132, open 0), **164°** (87, open 0) | **15.9 mm** (48, open 0) | **9.5 cm** (84, open 0), **12.8 mm** (33, open 0) | **5.9 cm** (8, open 0), **6.5 cm** (2, open 0), **3.1 cm** (1, open 0) | **2.1 cm** (11, open 0) | 74° | **24°** (7, open 0), 10° | **9.6 cm** (6, open 0) | **35%** (13, open 0) | 0.0 mm, 5.6 mm |
| KOTOR 2 | death | before | 8 | 0 | 0 | 8 | **3.1 cm** (2, open 2) | 0.0 cm, **16.1 cm** (7, open 7) | **8.3 cm** (8, open 8) |  |  |  |  | **3.4 cm** (3, open 3) |  |  | 0° |  | **34%** (5, open 5) | **15.0 mm** (2, open 2) |
| KOTOR 2 | death | now | 8 | 6 | 2 | 0 | **2.1 cm** (1, open 0) | 0.0 cm, 0.3 cm | 0.0 cm, 0.0 cm |  |  |  |  | 1.1 cm, 0.0 cm | **1.2 cm** (1, open 0) |  | 14° | 1.6 cm | 22% | 0.0 mm, 1.5 mm |
| KOTOR 2 | dodge | before | 38 | 0 | 0 | 38 | **3.7 cm** (23, open 23) | **3.5 cm** (14, open 14), **10.6 cm** (31, open 31) | **5.9 cm** (19, open 19) | 1.0 cm, **2.6 cm** (2, open 2) |  | **18.4 mm** (28, open 28) | **3.9 cm** (11, open 11), **32.8 mm** (16, open 16) | **5.6 cm** (4, open 4), 2.4 cm |  |  | 0° |  | **26%** (5, open 5) | **15.0 mm** (16, open 16) |
| KOTOR 2 | dodge | now | 38 | 23 | 15 | 0 | **3.2 cm** (4, open 0) | 0.6 cm, 0.5 cm | 0.5 cm, 0.0 cm | 0.3 cm, 0.2 cm | **8.1 cm** (8, open 0), **65°** (2, open 0) | 2.9 mm | 1.7 cm, 2.9 mm | **6.1 cm** (2, open 0), 0.0 cm, **4.0 cm** (2, open 0) | 0.5 cm | 64° | 10° | **7.0 cm** (1, open 0) | 23% | 0.0 mm, 2.5 mm |
| KOTOR 2 | draw | before | 34 | 0 | 0 | 34 | **5.6 cm** (11, open 11) | **2.1 cm** (5, open 5), **2.8 cm** (16, open 16) | **2.6 cm** (3, open 3) | **6.8 cm** (8, open 8), **7.6 cm** (14, open 14) |  | **18.3 mm** (30, open 30) | **6.5 cm** (16, open 16), **33.9 mm** (18, open 18) | **6.4 cm** (15, open 15), **5.9 cm** (4, open 4) |  |  | 0° |  | **34%** (3, open 3) | **14.9 mm** (10, open 10) |
| KOTOR 2 | draw | now | 34 | 8 | 26 | 0 | 1.2 cm | 0.0 cm, 0.3 cm | 0.2 cm, 0.0 cm | **5.8 cm** (14, open 0), **7.1 cm** (14, open 0) | **9.1 cm** (23, open 0), **146°** (17, open 0) | **30.7 mm** (14, open 0) | **3.9 cm** (10, open 0), **10.9 mm** (6, open 0) | **3.2 cm** (1, open 0), **4.4 cm** (2, open 0), **3.8 cm** (2, open 0) | 0.6 cm | 73° | 11° | **6.9 cm** (2, open 0) | **37%** (4, open 0) | 0.0 mm, 2.3 mm |
| KOTOR 2 | fists | before | 46 | 0 | 0 | 46 | **7.2 cm** (37, open 37) | **2.4 cm** (3, open 3), **7.4 cm** (45, open 45) | **7.8 cm** (33, open 33) |  |  |  |  | **4.5 cm** (11, open 11) |  |  | 0° |  | **33%** (6, open 6) | **15.0 mm** (30, open 30) |
| KOTOR 2 | fists | now | 46 | 39 | 7 | 0 | **5.3 cm** (6, open 0) | 0.0 cm, 0.5 cm | 0.4 cm, 0.0 cm |  |  |  |  | **3.1 cm** (1, open 0), 0.0 cm | 0.4 cm |  | 12° | 0.0 cm | **28%** (2, open 0) | 0.0 mm, 4.4 mm |
| KOTOR 2 | force | before | 30 | 3 | 0 | 27 | **3.3 cm** (7, open 7) | **1.8 cm** (2, open 2), **7.7 cm** (21, open 21) | **1.0 cm** (1, open 1) | 0.0 cm, 0.0 cm |  | **14.4 mm** (6, open 6) |  | **5.0 cm** (2, open 2), 0.0 cm |  |  | 0°, 0° |  | **28%** (1, open 1) | **15.0 mm** (9, open 9) |
| KOTOR 2 | force | now | 30 | 30 | 0 | 0 | 0.8 cm | 0.0 cm, 0.3 cm | 0.0 cm, 0.0 cm | 0.8 cm, 0.1 cm | 0.1 cm, 43° | 2.9 mm |  | 0.5 cm, 0.0 cm, 0.0 cm | 0.0 cm | 61° | 5°, 0° | 0.6 cm | 17% | 0.0 mm, 1.8 mm |
| KOTOR 2 | get up | before | 8 | 0 | 0 | 8 | **6.4 cm** (5, open 5) | **1.9 cm** (2, open 2), **15.9 cm** (6, open 6) | **10.1 cm** (5, open 5) |  |  |  |  | **3.6 cm** (1, open 1) |  |  | 0° |  | **32%** (4, open 4) | **14.9 mm** (6, open 6) |
| KOTOR 2 | get up | now | 8 | 6 | 2 | 0 | **3.4 cm** (2, open 0) | 0.1 cm, 0.6 cm | 0.3 cm, 0.0 cm |  |  |  |  | 2.4 cm, 0.0 cm | 0.0 cm |  | 12° | 0.0 cm | 22% | 0.0 mm, 2.7 mm |
| KOTOR 2 | grenade | before | 4 | 0 | 0 | 4 | **3.3 cm** (4, open 4) | 0.4 cm, **5.4 cm** (4, open 4) | **3.7 cm** (3, open 3) |  |  |  |  | 1.4 cm |  |  | 0° |  | 19% | **13.5 mm** (2, open 2) |
| KOTOR 2 | grenade | now | 4 | 4 | 0 | 0 | 0.9 cm | 0.0 cm, 0.6 cm | 0.0 cm, 0.0 cm |  |  |  |  | 0.7 cm, 0.0 cm | 0.0 cm |  | 8° | 0.0 cm | 12% | 0.0 mm, 1.6 mm |
| KOTOR 2 | hit | before | 166 | 5 | 0 | 161 | **7.3 cm** (94, open 94) | **3.7 cm** (44, open 44), **7.7 cm** (111, open 111) | **6.7 cm** (47, open 47) | **2.2 cm** (12, open 12), **1.1 cm** (1, open 1) |  | **18.4 mm** (118, open 118) | **10.3 cm** (57, open 57), **19.2 mm** (65, open 65) | **8.6 cm** (25, open 25), **4.3 cm** (5, open 5) |  |  | 0° |  | **41%** (23, open 23) | **15.0 mm** (59, open 59) |
| KOTOR 2 | hit | now | 166 | 101 | 65 | 0 | **4.2 cm** (20, open 0) | **1.1 cm** (1, open 0), 0.6 cm | 0.4 cm, 0.0 cm | **3.2 cm** (13, open 0), **6.3 cm** (11, open 0) | **8.3 cm** (26, open 0), **141°** (12, open 0) | **15.7 mm** (16, open 0) | **4.4 cm** (7, open 0), **14.1 mm** (10, open 0) | **5.8 cm** (3, open 0), **4.4 cm** (4, open 0), **3.5 cm** (1, open 0) | **1.3 cm** (2, open 0) | 74° | 12° | 3.9 cm | **51%** (5, open 0) | 1.3 mm, 3.2 mm |
| KOTOR 2 | lying | before | 14 | 3 | 0 | 11 | 1.4 cm | 0.0 cm, **13.7 cm** (6, open 6) | **7.7 cm** (8, open 8) |  |  |  |  | 0.9 cm |  |  | 0°, 0° |  | **27%** (2, open 2) | 0.7 mm |
| KOTOR 2 | lying | now | 14 | 14 | 0 | 0 | 0.8 cm | 0.0 cm, 0.3 cm | 0.0 cm, 0.0 cm |  |  |  |  | 0.0 cm, 0.0 cm | 0.0 cm |  | 4°, 2° | 0.6 cm | 14% | 0.0 mm, 1.1 mm |
| KOTOR 2 | melee | before | 10 | 0 | 0 | 10 | **4.9 cm** (7, open 7) | 0.5 cm, **18.0 cm** (8, open 8) | **12.6 cm** (8, open 8) | 0.0 cm, 0.0 cm |  | **16.0 mm** (10, open 10) |  | **9.1 cm** (1, open 1) |  |  | 0° |  | **28%** (4, open 4) | **15.0 mm** (3, open 3) |
| KOTOR 2 | melee | now | 10 | 9 | 1 | 0 | 1.4 cm | 0.4 cm, 0.4 cm | 0.0 cm, **1.4 cm** (1, open 0) | 0.1 cm, 0.0 cm | 0.0 cm, 43° | 2.2 mm |  | 0.4 cm, 1.1 cm | 0.0 cm | 54° | 8° | 0.0 cm | 21% | 0.0 mm, 2.1 mm |
| KOTOR 2 | ready | before | 22 | 1 | 0 | 21 | 0.8 cm | **2.0 cm** (6, open 6), **2.1 cm** (11, open 11) | **1.0 cm** (1, open 1) | **1.9 cm** (1, open 1), **4.5 cm** (2, open 2) |  | **17.7 mm** (16, open 16) | 1.4 cm, **24.6 mm** (8, open 8) | 1.7 cm |  |  | 0°, 0° |  | 22% | **6.0 mm** (3, open 3) |
| KOTOR 2 | ready | now | 22 | 22 | 0 | 0 | 0.1 cm | 0.0 cm, 0.5 cm | 0.5 cm, 0.0 cm | 0.3 cm, 0.0 cm | 0.2 cm, 43° | 2.9 mm | 0.2 cm, 2.4 mm | 0.0 cm, 0.0 cm, 0.1 cm | 0.7 cm | 54° | 3°, 2° | 0.6 cm | 18% | 0.0 mm, 1.8 mm |
| KOTOR 2 | roll | before | 2 | 0 | 0 | 2 |  |  | **7.5 cm** (2, open 2) |  |  |  |  | **5.2 cm** (2, open 2) |  |  | 0° |  | **27%** (1, open 1) | **15.0 mm** (2, open 2) |
| KOTOR 2 | roll | now | 2 | 0 | 2 | 0 |  |  | 0.5 cm, 0.0 cm |  |  |  |  | **3.6 cm** (1, open 0), 0.0 cm | 0.2 cm |  | **18°** (1, open 0) | 0.0 cm | 20% | 0.0 mm, 1.6 mm |
| KOTOR 2 | run | before | 12 | 0 | 0 | 12 |  |  | **8.2 cm** (12, open 12) | 0.2 cm, 0.8 cm |  | **17.8 mm** (8, open 8) | **2.1 cm** (1, open 1), **20.5 mm** (2, open 2) | 2.4 cm |  |  | 0°, 0° |  | 20% | **14.5 mm** (5, open 5) |
| KOTOR 2 | run | now | 12 | 12 | 0 | 0 |  |  | 0.1 cm, 0.0 cm | 0.1 cm, 0.0 cm | 0.2 cm, 45° | 2.9 mm | 0.1 cm, 2.1 mm | 1.5 cm, 0.2 cm | 0.0 cm | 59° | 10°, 3° | 0.3 cm | 21% | 0.0 mm, 1.4 mm |
| KOTOR 2 | saber | before | 138 | 0 | 0 | 138 | **6.3 cm** (71, open 71) | **5.4 cm** (39, open 39), **11.5 cm** (77, open 77) | **9.9 cm** (78, open 78) | **3.4 cm** (23, open 23), **4.7 cm** (6, open 6) |  | **18.3 mm** (138, open 138) | **12.3 cm** (81, open 81), **19.2 mm** (92, open 92) | **6.7 cm** (23, open 23), 2.8 cm |  |  | 0° |  | **39%** (55, open 55) | **15.0 mm** (58, open 58) |
| KOTOR 2 | saber | now | 138 | 42 | 96 | 0 | **3.9 cm** (16, open 0) | **1.0 cm** (1, open 0), 0.4 cm | 0.6 cm, 0.1 cm | **3.3 cm** (46, open 0), **6.8 cm** (45, open 0) | **13.7 cm** (70, open 0), **136°** (47, open 0) | **19.1 mm** (46, open 0) | **11.7 cm** (32, open 0), **13.7 mm** (27, open 0) | **4.0 cm** (3, open 0), **3.5 cm** (2, open 0), **4.5 cm** (4, open 0) | **1.5 cm** (4, open 0) | **81°** (2, open 0) | **24°** (1, open 0) | 3.2 cm | **32%** (3, open 0) | 2.0 mm, 3.7 mm |
| KOTOR 2 | sit | before | 10 | 0 | 0 | 10 | **4.2 cm** (2, open 2) | **1.8 cm** (5, open 5), **4.9 cm** (5, open 5) | **6.0 cm** (7, open 7) |  |  |  |  | **4.5 cm** (3, open 3) |  |  | 0°, 0° |  | **32%** (3, open 3) | **15.0 mm** (3, open 3) |
| KOTOR 2 | sit | now | 10 | 8 | 2 | 0 | 1.2 cm | **1.9 cm** (1, open 0), 0.4 cm | 0.3 cm, 0.0 cm |  |  |  |  | 1.6 cm, 0.0 cm | 0.5 cm |  | 11°, **21°** (1, open 0) | 2.2 cm | 24% | 0.0 mm, 2.3 mm |
| KOTOR 2 | stand | before | 30 | 16 | 0 | 14 | **5.8 cm** (4, open 4) | **1.9 cm** (5, open 5), **11.0 cm** (3, open 3) | **4.6 cm** (3, open 3) |  |  |  |  | **6.9 cm** (5, open 5) |  |  | 0°, 0° |  | **35%** (3, open 3) | **15.0 mm** (2, open 2) |
| KOTOR 2 | stand | now | 30 | 28 | 2 | 0 | **3.7 cm** (2, open 0) | 0.0 cm, 0.3 cm | 0.3 cm, 0.0 cm |  |  |  |  | 2.7 cm, 0.0 cm | **1.2 cm** (1, open 0) |  | 6°, 1° | 2.4 cm | 22% | 0.0 mm, 1.7 mm |
| KOTOR 2 | talk | before | 68 | 40 | 0 | 28 | **4.9 cm** (7, open 7) | **1.8 cm** (9, open 9), **4.1 cm** (14, open 14) | **6.0 cm** (6, open 6) |  |  |  |  | **5.3 cm** (9, open 9) |  |  | 0°, 0° |  | **27%** (2, open 2) | **14.8 mm** (5, open 5) |
| KOTOR 2 | talk | now | 68 | 67 | 1 | 0 | 1.3 cm | 0.2 cm, 0.4 cm | 0.3 cm, 0.0 cm |  |  |  |  | **3.5 cm** (1, open 0), 0.0 cm | 0.0 cm |  | 7°, 1° | 4.1 cm | 18% | 0.0 mm, 2.0 mm |
| KOTOR 2 | turn | before | 4 | 0 | 0 | 4 | **9.1 cm** (4, open 4) | **1.5 cm** (1, open 1), **3.0 cm** (4, open 4) | **3.1 cm** (2, open 2) |  |  |  |  | 1.8 cm |  |  | 0° |  | 10% | 0.0 mm |
| KOTOR 2 | turn | now | 4 | 0 | 4 | 0 | **6.1 cm** (4, open 0) | 0.1 cm, 0.4 cm | 0.3 cm, 0.0 cm |  |  |  |  | 0.0 cm, 0.0 cm | 0.0 cm |  | 5° | 0.0 cm | 8% | 0.0 mm, 1.0 mm |
| KOTOR 2 | use | before | 30 | 6 | 0 | 24 | **7.7 cm** (8, open 8) | **1.6 cm** (2, open 2), **12.5 cm** (15, open 15) | **8.6 cm** (10, open 10) |  |  |  |  | **3.8 cm** (4, open 4) |  |  | 0°, 0° |  | **31%** (6, open 6) | **14.9 mm** (4, open 4) |
| KOTOR 2 | use | now | 30 | 29 | 1 | 0 | **2.3 cm** (1, open 0) | 0.0 cm, 0.6 cm | 0.3 cm, 0.0 cm |  |  |  |  | 0.9 cm, 0.0 cm | 0.4 cm |  | 7°, 0° | 0.5 cm | 21% | 0.0 mm, 1.6 mm |
| KOTOR 2 | walk | before | 14 | 0 | 0 | 14 | **6.5 cm** (6, open 6) | **1.5 cm** (3, open 3), **7.2 cm** (14, open 14) | **8.4 cm** (14, open 14) | 0.6 cm, **1.7 cm** (1, open 1) |  | **18.1 mm** (8, open 8) | **3.1 cm** (1, open 1), **19.1 mm** (1, open 1) | 2.7 cm |  |  | 0°, 0° |  | 20% | 1.3 mm |
| KOTOR 2 | walk | now | 14 | 14 | 0 | 0 | 1.7 cm | 0.5 cm, 0.4 cm | 0.2 cm, 0.0 cm | 0.1 cm, 0.0 cm | 0.2 cm, 43° | 2.9 mm | 0.4 cm, 2.2 mm | 1.6 cm, 0.9 cm | 0.0 cm | 45° | 9°, 4° | 0.9 cm | 22% | 0.0 mm, 1.9 mm |
