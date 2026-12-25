# Motion of the new bodies

The new female and male bodies must move, fight and hold weapons without visible faults, in Studio and in the game. This page holds the plan, the limits, the measurements of every clip group and the list of exceptions. The command that writes the table is in the section "How to measure".

## Stages

| Stage | What it holds | State |
|---|---|---|
| 1. Tests | A measuring tool for every humanoid clip of KOTOR 1, KOTOR 2 and Jedi Academy on both bodies (`crates/motion_audit`) | The tool works. All 7,732 pairs of a clip and a body were measured once before any change. `kjk anim audit --bodies` is meant to run the same code, but nobody has tested that command yet. |
| 2. Joints | Extra bones for hips, shoulders, armpits, elbows, wrists, knees and the ends of the fingers | Done in the exporter, in Studio and in the game. A raised shoulder still pushes skin over the strap of the bra. The exporter has a repair for it that nobody has seen in a picture yet. |
| 3. Hands | A fitted grip for each weapon type | Every weapon type has one. Some fast swings still put a finger or the second hand too deep into the grip. |
| 4. Feet and movement | No sliding, no floating, right height over the floor | Every running clip passes. Of the 158 measurements of walking and standing clips, 6 are open. Falls and rolls of Jedi Academy still float or sink by up to 6 cm for a moment. |
| 5. Modern clips | `kjk anim retarget`, at least 30 clips | 52 clips from 9 sources were turned into KOTOR clips and measured on both bodies. Of these 104 pairs, 86 pass, 8 are listed with a cause and 10 are open. No converted clip was played in the game yet. |
| 6. Game | The corrections run in Studio and in the game | They run in both. Seven weapon types were filmed in fights with an earlier build, from one side only. The approved tests were not run on the present state. |

The last measurement of all clips is of 23 December 2026. It covers 7,836 pairs of a clip and a body, with 104 pairs of modern clips. 5,631 pairs pass, 757 are listed with a cause, and 1,448 are open. The code changed after that, and the whole measurement was not repeated.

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
- clothes that hang 15 mm off the skin, where they lie within 5 mm of it at rest.

## Rules of the measurement

These rules decide what the tool does not count, or lists with a cause.

- **Clips in the air.** Flips, wall runs, swimming, riding and jumps play without a floor. Their feet are not checked against it. Their behaviour in the game must be checked by eye.
- **Joint jumps.** A thigh may turn as fast as the shin of the original. While the original holds a weapon with both hands, each joint of an arm may turn as fast as the fastest joint of the original's arms.
- **Causes in the clip.** A finding is listed with a cause and not open when the clip itself moves the weapon in the hand by more than 1 cm or 25°, turns an arm joint by more than 30° in 1/60 second, twists the wrist by more than 100°, or slides its own foot past the limit. The numbers stand in `crates/motion_audit/src/facts.rs`.
- **Clips for another skeleton.** A clip that changes the length of an arm or a leg by more than 10% was made for a creature. All of its findings are listed with that cause.
- **Bent knees.** A scanned leg loses 11% of its width at a bend of 100° and 29% at 147°. The limit for the knee follows these values, plus 3%.
- **Blades.** The distance between the drawn blade and the blade that hits is judged during cuts.

## How the correction works

A clip was made for one body: a retail body of KOTOR, Kyle of Jedi Academy, or a mannequin. The crate `crates/body_motion` corrects the finished pose of a new body in every frame. It runs after all clips were laid over each other, so it serves every kind of clip. It changes only what is drawn. Damage, hit timing and the rules of a fight never see it.

1. **Feet.** A sole that stands still in the clip stands still on the ground. The body is raised or lowered so that the soles meet the floor.
2. **Hands.** The weapon moves in the hand until the palm touches it. Then each finger bends until every part of it lies on the grip.
3. **Arms.** A forearm or a hand that goes into the body is pushed out. The elbow and the wrist share the way.
4. **Second hand.** While the clip has the left hand near the weapon, the left hand takes hold of it.
5. **Hands on the floor.** A free hand near the floor opens, and its palm turns to the floor.
6. **Extra bones.** Bones that no clip knows spread the twist along the arms and legs and take half of the bend of each joint. The skin is fitted to them in `tools/mpfb_mannequin/joint_skin.py`.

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
$A run mod=<mod folder> games=none modern=<list> out=modern.json  # converted clips
$A plan before.json now.json                      # the table below
```

The fit of the skin needs poses from real clips. They come from the games, so they stay out of the repository:

```bash
$A turns mod=<mod folder> games=k1 bodies=woman raw out=<work folder>/joint_poses/female_k1.json
```

## Modern clips

`kjk anim retarget` turns clips for Unreal's skeleton, for Mixamo's skeleton and from motion capture into KOTOR clips, with fingers and the movement of the root. The clips themselves are not in the repository. They come from these sources:

| License | Sources |
|---|---|
| CC0 | KinemIQ, Mesh2Motion, Vuena, KayKit, Kenney, johnisking |
| MIT | Microsoft Rocketbox |
| CC BY 4.0 | 100STYLE by Ian Mason, Sebastian Starke and Taku Komura |
| Terms of the CMU motion capture database | CMU. The clips may be part of a sold product, but they may not be sold on their own. |

## Measurements of every clip group

Each row gives the worst value in the group. A value past its limit is bold, with the number of clips that are past it. "before" is the measurement of the bodies of version 9 without any correction, of 22 December 2026. "now" is the last measurement of all clips, of 23 December 2026.

| Game | Clip group | When | Clips on both bodies | Pass | Listed | Open | Foot slides | Sole over, under the floor | Body under, over the floor | Palm, finger off the grip | Finger in the grip | Second hand off, in the weapon | Arm, blade in the body | Joint jumps, loop jumps | Limb collapses | Skin through clothes, clothes off the skin |
|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|
| Jedi Academy | blaster | before | 46 | 2 | 0 | 44 | **7.4 cm** (10, open 10) | 0.0 cm, **3.1 cm** (30, open 30) | **4.2 cm** (40, open 40) | 0.0 cm, 0.7 cm | **15.0 mm** (38, open 38) |  | **7.0 cm** (12, open 12) | **19°** (2, open 2), 0° | **49%** (15, open 15) | **14.9 mm** (8, open 8) |
| Jedi Academy | blaster | now | 46 | 37 | 6 | 3 | **2.9 cm** (3, open 0) | 0.8 cm, 0.3 cm | 0.1 cm, 0.1 cm | 0.1 cm, 0.0 cm | 2.1 mm |  | **7.4 cm** (3, open 3) | **15°** (2, open 0), 0° | **31%** (6, open 0) | 0.9 mm, 2.2 mm |
| Jedi Academy | block | before | 150 | 0 | 0 | 150 | **9.6 cm** (52, open 52) | 0.6 cm, **7.8 cm** (76, open 76) | **6.1 cm** (123, open 123) | 0.2 cm, 0.2 cm | **17.4 mm** (148, open 148) | **6.9 cm** (2, open 2), **14.3 mm** (12, open 12) | **6.7 cm** (17, open 17), **7.6 cm** (2, open 2) | **153°** (21, open 21) | **71%** (58, open 58) | **15.0 mm** (61, open 61) |
| Jedi Academy | block | now | 150 | 89 | 16 | 45 | **9.6 cm** (13, open 2) | 0.0 cm, 0.3 cm | 0.4 cm, 0.8 cm | **2.5 cm** (10, open 0), **3.5 cm** (5, open 0) | **19.0 mm** (16, open 5) | 0.9 cm, **4.2 mm** (6, open 4) | **5.7 cm** (4, open 4), **3.5 cm** (1, open 1) | **17°** (4, open 3) | **36%** (14, open 11) | **5.1 mm** (22, open 22), 3.9 mm |
| Jedi Academy | climb | before | 10 | 5 | 0 | 5 |  |  | **3.9 cm** (5, open 5) | 0.0 cm, 0.0 cm | **14.5 mm** (2, open 2) |  | 0.0 cm | **15°** (1, open 1) | 23% | 1.4 mm |
| Jedi Academy | climb | now | 10 | 10 | 0 | 0 |  |  |  | 0.5 cm, 0.0 cm | 2.6 mm |  | 0.0 cm | 11° | 20% | 0.0 mm, 2.6 mm |
| Jedi Academy | crouch | before | 26 | 0 | 0 | 26 | **8.6 cm** (6, open 6) | 0.2 cm, **10.4 cm** (12, open 12) | **6.9 cm** (26, open 26) | 0.0 cm, 0.0 cm | **14.5 mm** (2, open 2) | **4.7 cm** (2, open 2), **14.3 mm** (2, open 2) | **7.5 cm** (4, open 4) | **17°** (1, open 1), 3° | **46%** (11, open 11) | **14.9 mm** (11, open 11) |
| Jedi Academy | crouch | now | 26 | 17 | 1 | 8 | **9.6 cm** (3, open 1) | **1.7 cm** (2, open 2), **2.3 cm** (5, open 5) | 0.6 cm, 0.5 cm | **1.2 cm** (2, open 0), 0.0 cm | **3.9 mm** (1, open 0) | 0.7 cm, **7.6 mm** (2, open 0) | **5.2 cm** (1, open 1) | 9°, 8° | **31%** (3, open 0) | **3.5 mm** (1, open 1), 2.2 mm |
| Jedi Academy | death | before | 100 | 1 | 0 | 99 | **18.0 cm** (31, open 31) | 0.0 cm, **12.1 cm** (64, open 64) | **28.1 cm** (97, open 97) |  |  |  | **7.0 cm** (23, open 23) | **23°** (2, open 2), 0° | **46%** (34, open 34) | **15.0 mm** (43, open 43) |
| Jedi Academy | death | now | 100 | 52 | 4 | 44 | **13.7 cm** (11, open 1) | **2.3 cm** (10, open 10), **1.8 cm** (6, open 6) | **2.4 cm** (12, open 12), **4.1 cm** (14, open 14) |  |  |  | **7.6 cm** (15, open 15) | 13°, 8° | **26%** (1, open 0) | **4.7 mm** (11, open 11), 3.5 mm |
| Jedi Academy | dodge | before | 24 | 2 | 0 | 22 |  |  | **2.5 cm** (19, open 19) |  |  |  | **4.3 cm** (1, open 1) | 6° | 18% | **6.7 mm** (8, open 8) |
| Jedi Academy | dodge | now | 24 | 24 | 0 | 0 |  |  | 0.3 cm, 0.0 cm |  |  |  | 0.1 cm | 8° | 15% | 0.0 mm, 1.8 mm |
| Jedi Academy | fall | before | 16 | 9 | 0 | 7 |  |  | **1.4 cm** (2, open 2) |  |  |  | 0.0 cm | 0° | **27%** (3, open 3) | **2.5 mm** (2, open 2) |
| Jedi Academy | fall | now | 16 | 16 | 0 | 0 |  |  |  |  |  |  | 0.0 cm | 4° | 22% | 0.0 mm, 1.7 mm |
| Jedi Academy | fists | before | 4 | 0 | 0 | 4 | **2.0 cm** (1, open 1) | 0.0 cm, **3.5 cm** (4, open 4) | **1.3 cm** (4, open 4) |  |  |  | 2.1 cm | 4° | 15% | 0.0 mm |
| Jedi Academy | fists | now | 4 | 4 | 0 | 0 | 0.7 cm | 0.0 cm, 0.3 cm | 0.0 cm, 0.0 cm |  |  |  | 0.0 cm | 7° | 11% | 0.0 mm, 2.0 mm |
| Jedi Academy | flip | before | 100 | 2 | 0 | 98 | **5.6 cm** (2, open 2) | **1.3 cm** (1, open 1), **4.6 cm** (8, open 8) | **19.0 cm** (64, open 64) | 0.0 cm, 0.0 cm | **17.4 mm** (20, open 20) |  | **5.9 cm** (15, open 15), 2.8 cm | **19°** (7, open 7) | **77%** (73, open 73) | **15.0 mm** (48, open 48) |
| Jedi Academy | flip | now | 100 | 54 | 9 | 37 | 0.6 cm | 0.8 cm, 0.8 cm | 0.6 cm, **3.0 cm** (2, open 2) | **1.9 cm** (2, open 0), 0.1 cm | **18.9 mm** (2, open 0) |  | **4.7 cm** (8, open 8), **4.2 cm** (1, open 1) | 13° | **31%** (20, open 10) | **7.1 mm** (23, open 23), 4.6 mm |
| Jedi Academy | force | before | 84 | 0 | 0 | 84 | **15.1 cm** (28, open 28) | 0.5 cm, **11.0 cm** (74, open 74) | **9.8 cm** (74, open 74) | 0.0 cm, 0.0 cm | **14.5 mm** (2, open 2) | **4.4 cm** (2, open 2), **15.4 mm** (2, open 2) | **5.4 cm** (23, open 23) | **27°** (4, open 4), 0° | **60%** (15, open 15) | **15.0 mm** (17, open 17) |
| Jedi Academy | force | now | 84 | 55 | 8 | 21 | **7.8 cm** (14, open 0) | **12.7 cm** (2, open 2), **1.7 cm** (4, open 4) | 0.3 cm, 0.4 cm | 0.9 cm, 0.0 cm | **3.2 mm** (1, open 0) | **10.3 cm** (2, open 2), **9.5 mm** (1, open 0) | **6.2 cm** (11, open 11) | 11°, 1° | **35%** (3, open 2) | **2.5 mm** (3, open 3), 3.3 mm |
| Jedi Academy | get up | before | 46 | 0 | 0 | 46 | **5.0 cm** (6, open 6) | 0.0 cm, **5.9 cm** (14, open 14) | **12.2 cm** (45, open 45) |  |  |  | **6.0 cm** (13, open 13) | **22°** (5, open 5) | **63%** (29, open 29) | **15.0 mm** (21, open 21) |
| Jedi Academy | get up | now | 46 | 19 | 1 | 26 | **4.0 cm** (2, open 0) | **1.2 cm** (1, open 1), 0.8 cm | **4.3 cm** (5, open 5), **4.1 cm** (13, open 13) |  |  |  | **6.1 cm** (14, open 14) | 14° | **33%** (9, open 9) | **4.0 mm** (9, open 9), 3.6 mm |
| Jedi Academy | grenade | before | 4 | 0 | 0 | 4 | **3.1 cm** (2, open 2) | 0.0 cm, **2.8 cm** (4, open 4) | **1.3 cm** (2, open 2) |  |  |  | 1.3 cm | 12° | **31%** (4, open 4) | **6.4 mm** (2, open 2) |
| Jedi Academy | grenade | now | 4 | 4 | 0 | 0 | 1.6 cm | 0.0 cm, 0.3 cm | 0.0 cm, 0.0 cm |  |  |  | 0.7 cm | 4° | 21% | 0.0 mm, 1.6 mm |
| Jedi Academy | hit | before | 72 | 0 | 0 | 72 | **11.6 cm** (22, open 22) | 0.1 cm, **13.7 cm** (53, open 53) | **8.3 cm** (58, open 58) |  |  |  | **6.6 cm** (16, open 16) | 13°, 4° | **66%** (9, open 9) | **15.0 mm** (16, open 16) |
| Jedi Academy | hit | now | 72 | 57 | 0 | 15 | **9.4 cm** (5, open 3) | **1.0 cm** (1, open 1), **1.3 cm** (1, open 1) | **3.8 cm** (5, open 5), **1.6 cm** (3, open 3) |  |  |  | **5.9 cm** (3, open 3) | 12°, 8° | 24% | **4.4 mm** (4, open 4), 2.8 mm |
| Jedi Academy | jump | before | 42 | 2 | 0 | 40 | **4.0 cm** (3, open 3) | 0.0 cm, **2.2 cm** (4, open 4) | **3.6 cm** (38, open 38) |  |  |  | **4.3 cm** (2, open 2) | 13° | **34%** (6, open 6) | **15.0 mm** (10, open 10) |
| Jedi Academy | jump | now | 42 | 41 | 0 | 1 | 0.5 cm | 0.0 cm, 0.1 cm | 0.3 cm, 0.1 cm |  |  |  | 2.7 cm | 7° | 21% | **2.5 mm** (1, open 1), 2.7 mm |
| Jedi Academy | kick | before | 24 | 0 | 0 | 24 | **11.8 cm** (6, open 6) | 0.0 cm, **8.4 cm** (10, open 10) | **5.9 cm** (16, open 16) | 0.0 cm, 0.0 cm | **17.4 mm** (24, open 24) |  | 2.6 cm | **19°** (4, open 4) | **60%** (15, open 15) | **15.0 mm** (15, open 15) |
| Jedi Academy | kick | now | 24 | 12 | 2 | 10 | **4.1 cm** (2, open 0) | 0.3 cm, 0.4 cm | 0.5 cm, 0.1 cm | 0.3 cm, 0.1 cm | 2.7 mm |  | 2.8 cm | 9° | **36%** (3, open 2) | **5.8 mm** (9, open 9), 3.8 mm |
| Jedi Academy | lock | before | 252 | 3 | 0 | 249 | **25.4 cm** (119, open 119) | 0.5 cm, **8.3 cm** (217, open 217) | **16.0 cm** (183, open 183) | **100.0 cm** (16, open 16), **100.0 cm** (16, open 16) | **17.9 mm** (212, open 212) | **9.1 cm** (28, open 28), **19.1 mm** (65, open 65) | **9.3 cm** (74, open 74), **4.2 cm** (3, open 3) | **166°** (51, open 51) | **63%** (93, open 93) | **15.0 mm** (88, open 88) |
| Jedi Academy | lock | now | 252 | 117 | 47 | 88 | **13.2 cm** (29, open 0) | 0.4 cm, 0.4 cm | **2.5 cm** (3, open 3), **4.1 cm** (4, open 4) | **100.0 cm** (23, open 0), **100.0 cm** (20, open 0) | **15.1 mm** (17, open 2) | **5.7 cm** (15, open 2), **14.3 mm** (29, open 12) | **5.9 cm** (11, open 11), **3.7 cm** (2, open 2) | **44°** (29, open 21) | **31%** (16, open 9) | **6.1 mm** (48, open 48), 3.5 mm |
| Jedi Academy | lying | before | 66 | 3 | 0 | 63 | **12.3 cm** (2, open 2) | 0.0 cm, **8.5 cm** (6, open 6) | **24.5 cm** (59, open 59) |  |  |  | **7.6 cm** (4, open 4) | 13° | **43%** (9, open 9) | **14.9 mm** (16, open 16) |
| Jedi Academy | lying | now | 66 | 62 | 2 | 2 | **5.5 cm** (2, open 0) | **2.0 cm** (1, open 1), 0.6 cm | 0.3 cm, **1.1 cm** (1, open 1) |  |  |  | **3.3 cm** (1, open 1) | 12° | 20% | 0.5 mm, 2.4 mm |
| Jedi Academy | other | before | 40 | 0 | 0 | 40 | **6.9 cm** (8, open 8) | 0.0 cm, **7.1 cm** (18, open 18) | **11.1 cm** (40, open 40) | 0.0 cm, 0.0 cm | **14.5 mm** (4, open 4) | **5.7 cm** (2, open 2), **14.5 mm** (2, open 2) | **6.7 cm** (21, open 21), **3.1 cm** (1, open 1) | 13° | **77%** (24, open 24) | **15.0 mm** (2, open 2) |
| Jedi Academy | other | now | 40 | 22 | 3 | 15 | **4.9 cm** (4, open 0) | 0.0 cm, 0.5 cm | 0.3 cm, 0.1 cm | 0.4 cm, 0.0 cm | 2.5 mm | 1.3 cm, 2.9 mm | **4.1 cm** (2, open 2), **3.1 cm** (1, open 1) | **45°** (2, open 2) | **35%** (13, open 13) | **3.3 mm** (1, open 1), 2.9 mm |
| Jedi Academy | ride | before | 136 | 39 | 0 | 97 | **5.3 cm** (11, open 11) | 0.0 cm, **118.3 cm** (51, open 51) | **23.7 cm** (50, open 50) |  |  |  | **4.6 cm** (11, open 11) | **19°** (5, open 5), 0° | **48%** (23, open 23) | **15.0 mm** (51, open 51) |
| Jedi Academy | ride | now | 136 | 123 | 2 | 11 |  |  |  |  |  |  | **4.7 cm** (2, open 2) | 9°, 1° | **34%** (6, open 3) | **4.1 mm** (6, open 6), 3.7 mm |
| Jedi Academy | roll | before | 10 | 0 | 0 | 10 |  |  | **8.5 cm** (10, open 10) | 0.0 cm, 0.0 cm | **14.5 mm** (2, open 2) |  | 1.4 cm | **21°** (1, open 1) | **44%** (7, open 7) | **15.0 mm** (5, open 5) |
| Jedi Academy | roll | now | 10 | 4 | 0 | 6 |  |  | 0.6 cm, **1.7 cm** (4, open 4) | 0.4 cm, 0.0 cm | 2.6 mm |  | 1.7 cm | 9° | 24% | **2.6 mm** (3, open 3), 2.0 mm |
| Jedi Academy | run | before | 22 | 0 | 0 | 22 | **2.2 cm** (2, open 2) | 0.0 cm, **2.4 cm** (12, open 12) | **3.1 cm** (22, open 22) | 0.2 cm, 0.3 cm | **17.4 mm** (14, open 14) |  | 0.9 cm | 14°, 7° | **26%** (2, open 2) | **14.1 mm** (2, open 2) |
| Jedi Academy | run | now | 22 | 22 | 0 | 0 | 0.6 cm | 0.0 cm, 0.2 cm | 0.4 cm, 0.7 cm | 0.6 cm, 0.0 cm | 3.0 mm |  | 0.0 cm | 10°, 14° | 21% | 0.7 mm, 1.6 mm |
| Jedi Academy | saber | before | 1268 | 2 | 0 | 1266 | **30.8 cm** (370, open 370) | **1.1 cm** (2, open 2), **11.1 cm** (587, open 587) | **11.7 cm** (1012, open 1012) | **100.0 cm** (30, open 30), **100.0 cm** (27, open 27) | **18.9 mm** (1164, open 1164) | **13.0 cm** (120, open 120), **19.1 mm** (434, open 434) | **10.9 cm** (363, open 363), **8.8 cm** (18, open 18) | **178°** (182, open 182), 0° | **74%** (553, open 553) | **15.0 mm** (406, open 406) |
| Jedi Academy | saber | now | 1268 | 726 | 216 | 326 | **12.0 cm** (59, open 10) | 0.3 cm, **2.3 cm** (5, open 5) | 0.7 cm, 0.6 cm | **100.0 cm** (147, open 6), **100.0 cm** (71, open 0) | **19.1 mm** (283, open 71) | **18.4 cm** (55, open 0), **19.0 mm** (133, open 23) | **7.7 cm** (73, open 73), **6.1 cm** (4, open 4) | **43°** (47, open 22), 2° | **43%** (90, open 73) | **5.5 mm** (139, open 139), 5.1 mm |
| Jedi Academy | sit | before | 44 | 2 | 0 | 42 | **9.6 cm** (14, open 14) | 0.5 cm, **6.8 cm** (37, open 37) | **10.4 cm** (36, open 36) |  |  |  | **6.3 cm** (10, open 10) | 11°, 0° | **37%** (13, open 13) | **14.9 mm** (6, open 6) |
| Jedi Academy | sit | now | 44 | 33 | 5 | 6 | **7.1 cm** (5, open 0) | **8.5 cm** (4, open 4), 0.5 cm | **1.7 cm** (1, open 1), 0.2 cm |  |  |  | **6.5 cm** (4, open 4) | 13°, 0° | **28%** (3, open 0) | **5.1 mm** (3, open 3), 2.4 mm |
| Jedi Academy | stand | before | 54 | 5 | 0 | 49 | **11.4 cm** (12, open 12) | 0.4 cm, **36.9 cm** (40, open 40) | **8.7 cm** (32, open 32) | 0.0 cm, 0.0 cm | **14.5 mm** (8, open 8) | 0.9 cm, **14.4 mm** (4, open 4) | **6.0 cm** (16, open 16) | 11°, 0° | **48%** (9, open 9) | 0.4 mm |
| Jedi Academy | stand | now | 54 | 51 | 2 | 1 | 2.0 cm | 0.4 cm, 0.1 cm | 0.4 cm, **1.5 cm** (1, open 1) | **1.8 cm** (2, open 0), 0.4 cm | **15.6 mm** (2, open 0) | 0.6 cm, 3.0 mm | 1.9 cm | 11°, 2° | 24% | 0.0 mm, 2.3 mm |
| Jedi Academy | swim | before | 4 | 0 | 0 | 4 | **2.4 cm** (4, open 4) | 0.0 cm, **12.9 cm** (4, open 4) | **4.2 cm** (4, open 4) |  |  |  | 0.0 cm | 3°, 1° | 18% | 0.0 mm |
| Jedi Academy | swim | now | 4 | 4 | 0 | 0 |  |  |  |  |  |  | 0.0 cm | 1°, 4° | 11% | 0.0 mm, 1.2 mm |
| Jedi Academy | talk | before | 76 | 6 | 0 | 70 | **4.9 cm** (20, open 20) | **1.8 cm** (2, open 2), **3.4 cm** (60, open 60) | **7.8 cm** (62, open 62) | **100.0 cm** (14, open 14), **100.0 cm** (14, open 14) | **19.1 mm** (26, open 26) | **4.8 cm** (4, open 4), **18.9 mm** (14, open 14) | **6.6 cm** (15, open 15), **5.5 cm** (1, open 1) | **33°** (17, open 17), 0° | **66%** (23, open 23) | **15.0 mm** (8, open 8) |
| Jedi Academy | talk | now | 76 | 54 | 6 | 16 | **3.1 cm** (3, open 0) | 0.6 cm, 0.3 cm | 0.2 cm, 0.0 cm | **100.0 cm** (18, open 2), **100.0 cm** (15, open 2) | **19.1 mm** (18, open 6) | **6.3 cm** (11, open 2), **18.7 mm** (7, open 1) | **5.6 cm** (6, open 6), 0.9 cm | 14°, 1° | **31%** (2, open 2) | **4.4 mm** (2, open 2), 3.0 mm |
| Jedi Academy | turn | before | 24 | 0 | 0 | 24 | **6.6 cm** (4, open 4) | 0.5 cm, **2.4 cm** (24, open 24) | **1.5 cm** (12, open 12) |  |  |  | **3.1 cm** (1, open 1) | 9°, 5° | 22% | **2.5 mm** (4, open 4) |
| Jedi Academy | turn | now | 24 | 23 | 1 | 0 | **2.1 cm** (1, open 0) | 0.0 cm, 0.2 cm | 0.2 cm, 0.0 cm |  |  |  | 0.8 cm | 5°, 6° | 18% | 0.0 mm, 1.6 mm |
| Jedi Academy | use | before | 42 | 0 | 0 | 42 | **2.9 cm** (4, open 4) | 0.0 cm, **2.4 cm** (42, open 42) | **1.5 cm** (32, open 32) |  |  |  | **3.8 cm** (1, open 1) | 5°, 0° | **43%** (8, open 8) | **3.7 mm** (2, open 2) |
| Jedi Academy | use | now | 42 | 42 | 0 | 0 | 0.1 cm | 0.0 cm, 0.1 cm | 0.0 cm, 0.0 cm |  |  |  | 1.2 cm | 7°, 0° | 23% | 0.0 mm, 1.7 mm |
| Jedi Academy | walk | before | 28 | 0 | 0 | 28 | **6.2 cm** (22, open 22) | **1.1 cm** (1, open 1), **3.3 cm** (24, open 24) | **2.6 cm** (26, open 26) | 0.2 cm, 0.0 cm | **17.4 mm** (12, open 12) | 0.9 cm, **14.5 mm** (2, open 2) | **5.7 cm** (3, open 3), 2.8 cm | 5°, 8° | **28%** (2, open 2) | **15.0 mm** (1, open 1) |
| Jedi Academy | walk | now | 28 | 22 | 4 | 2 | **4.1 cm** (4, open 0) | 0.6 cm, 0.3 cm | 0.7 cm, 0.1 cm | 0.6 cm, 0.0 cm | 2.4 mm | 0.6 cm, 2.5 mm | 0.4 cm | **15°** (1, open 1), **18°** (1, open 1) | 14% | 0.0 mm, 1.6 mm |
| KOTOR 1 | blaster | before | 33 | 0 | 0 | 33 | **2.9 cm** (3, open 3) | **1.2 cm** (2, open 2), **3.3 cm** (24, open 24) | **1.6 cm** (2, open 2) | 0.4 cm, **3.2 cm** (3, open 3) | **16.6 mm** (33, open 33) | **5.9 cm** (14, open 14), **34.0 mm** (19, open 19) | **4.5 cm** (5, open 5) | 0° | **30%** (2, open 2) | **13.0 mm** (4, open 4) |
| KOTOR 1 | blaster | now | 33 | 19 | 1 | 13 | 0.3 cm | 0.0 cm, 0.3 cm | 0.0 cm, 0.0 cm | 0.8 cm, 0.1 cm | **3.8 mm** (7, open 7) | 0.8 cm, **5.5 mm** (8, open 7) | 2.9 cm | 9° | 21% | 0.0 mm, 2.0 mm |
| KOTOR 1 | block | before | 66 | 0 | 0 | 66 | **6.0 cm** (36, open 36) | **4.1 cm** (20, open 20), **5.9 cm** (35, open 35) | **2.1 cm** (10, open 10) | **2.2 cm** (8, open 8), 0.9 cm | **18.3 mm** (66, open 66) | **8.4 cm** (31, open 31), **19.1 mm** (39, open 39) | **5.4 cm** (8, open 8), **4.3 cm** (1, open 1) | 0° | **33%** (9, open 9) | **14.9 mm** (18, open 18) |
| KOTOR 1 | block | now | 66 | 31 | 18 | 17 | **3.2 cm** (8, open 1) | 0.7 cm, **1.1 cm** (3, open 3) | 0.3 cm, 0.4 cm | **2.7 cm** (8, open 0), **3.8 cm** (3, open 0) | **15.6 mm** (11, open 1) | **14.0 cm** (13, open 2), **13.2 mm** (17, open 9) | **5.1 cm** (1, open 1), **4.3 cm** (2, open 2) | 14° | **27%** (1, open 0) | 0.0 mm, 2.8 mm |
| KOTOR 1 | cutscene | before | 2592 | 1575 | 0 | 1017 | **76.0 cm** (248, open 248) | **6.6 cm** (65, open 65), **205.3 cm** (443, open 443) | **9.4 cm** (177, open 177) | **1.4 cm** (11, open 11), **2.3 cm** (13, open 13) | **18.2 mm** (98, open 98) | **11.4 cm** (27, open 27), **15.4 mm** (30, open 30) | **8.7 cm** (237, open 237), **7.2 cm** (1, open 1) | 0°, 0° | **86%** (152, open 152) | **15.0 mm** (315, open 315) |
| KOTOR 1 | cutscene | now | 2592 | 2369 | 74 | 149 | **60.0 cm** (95, open 12) | **14.4 cm** (45, open 45), **3.5 cm** (26, open 26) | 0.7 cm, **13.9 cm** (10, open 10) | **2.8 cm** (20, open 0), **4.2 cm** (5, open 0) | **15.6 mm** (27, open 0) | **15.7 cm** (28, open 8), **14.0 mm** (28, open 3) | **7.8 cm** (48, open 48), **5.8 cm** (1, open 1) | **24°** (8, open 7), **15°** (1, open 1) | **93%** (25, open 19) | **5.8 mm** (18, open 18), **22.7 mm** (3, open 3) |
| KOTOR 1 | death | before | 6 | 0 | 0 | 6 | **3.1 cm** (2, open 2) | 0.0 cm, **16.1 cm** (5, open 5) | **8.3 cm** (6, open 6) |  |  |  | **3.4 cm** (1, open 1) | 0° | **33%** (3, open 3) | **15.0 mm** (1, open 1) |
| KOTOR 1 | death | now | 6 | 3 | 0 | 3 | **3.8 cm** (2, open 2) | 0.9 cm, 0.5 cm | 0.0 cm, **2.6 cm** (1, open 1) |  |  |  | 2.8 cm | 15° | **26%** (1, open 0) | 0.0 mm, 1.6 mm |
| KOTOR 1 | dodge | before | 30 | 0 | 0 | 30 | **3.7 cm** (17, open 17) | **3.5 cm** (12, open 12), **10.6 cm** (25, open 25) | **5.9 cm** (16, open 16) | 1.0 cm, **2.8 cm** (2, open 2) | **18.4 mm** (28, open 28) | **3.8 cm** (11, open 11), **33.0 mm** (16, open 16) | **5.6 cm** (4, open 4), 2.4 cm | 0° | **26%** (5, open 5) | **14.8 mm** (12, open 12) |
| KOTOR 1 | dodge | now | 30 | 12 | 4 | 14 | **3.1 cm** (6, open 3) | **1.5 cm** (2, open 2), **1.5 cm** (5, open 5) | 0.9 cm, 0.2 cm | 0.5 cm, 0.0 cm | **3.6 mm** (3, open 3) | **10.5 cm** (7, open 6), **8.4 mm** (8, open 3) | 2.1 cm, 1.2 cm | 9° | 24% | 0.0 mm, 2.6 mm |
| KOTOR 1 | draw | before | 22 | 0 | 0 | 22 | **4.9 cm** (7, open 7) | **1.5 cm** (3, open 3), **2.5 cm** (14, open 14) | **1.2 cm** (2, open 2) | **1.8 cm** (4, open 4), **4.0 cm** (10, open 10) | **18.3 mm** (22, open 22) | **6.9 cm** (9, open 9), **34.0 mm** (14, open 14) | **6.4 cm** (9, open 9), **5.9 cm** (4, open 4) | 0° | 21% | **5.8 mm** (5, open 5) |
| KOTOR 1 | draw | now | 22 | 4 | 8 | 10 | 0.9 cm | 0.0 cm, 0.3 cm | 0.3 cm, 0.0 cm | **2.8 cm** (12, open 1), **3.7 cm** (6, open 0) | **19.0 mm** (13, open 3) | **12.3 cm** (13, open 2), **3.7 mm** (4, open 1) | **4.8 cm** (2, open 2), **6.1 cm** (4, open 4) | 10° | 22% | 0.0 mm, 1.7 mm |
| KOTOR 1 | fists | before | 4 | 0 | 0 | 4 | **5.3 cm** (4, open 4) | **1.5 cm** (1, open 1), **4.8 cm** (4, open 4) | **1.3 cm** (1, open 1) |  |  |  | 0.1 cm | 0° | **27%** (1, open 1) | **13.4 mm** (2, open 2) |
| KOTOR 1 | fists | now | 4 | 3 | 0 | 1 | **2.9 cm** (1, open 1) | 0.0 cm, 1.0 cm | 0.5 cm, 0.0 cm |  |  |  | 0.0 cm | 8° | 21% | 0.0 mm, 1.8 mm |
| KOTOR 1 | force | before | 26 | 2 | 0 | 24 | **3.3 cm** (5, open 5) | **1.2 cm** (1, open 1), **7.7 cm** (19, open 19) | 0.9 cm | 0.0 cm, 0.0 cm | **14.5 mm** (6, open 6) |  | **5.0 cm** (2, open 2), 0.0 cm | 0°, 0° | 22% | **11.6 mm** (7, open 7) |
| KOTOR 1 | force | now | 26 | 21 | 0 | 5 | 0.7 cm | 0.0 cm, 0.3 cm | 0.2 cm, 0.0 cm | 0.3 cm, 0.0 cm | **4.3 mm** (5, open 5) |  | 1.5 cm, 0.0 cm | 8°, 0° | 17% | 0.0 mm, 2.8 mm |
| KOTOR 1 | get up | before | 6 | 0 | 0 | 6 | **6.4 cm** (3, open 3) | **1.3 cm** (1, open 1), **15.9 cm** (4, open 4) | **10.1 cm** (4, open 4) |  |  |  | **3.6 cm** (1, open 1) | 0° | **32%** (3, open 3) | **14.7 mm** (5, open 5) |
| KOTOR 1 | get up | now | 6 | 4 | 0 | 2 | **4.4 cm** (2, open 0) | 0.9 cm, **1.6 cm** (2, open 2) | 0.3 cm, 0.3 cm |  |  |  | **4.0 cm** (1, open 1) | 10° | 23% | 0.1 mm, 3.0 mm |
| KOTOR 1 | grenade | before | 4 | 0 | 0 | 4 | **3.3 cm** (4, open 4) | 0.4 cm, **5.4 cm** (4, open 4) | **3.7 cm** (3, open 3) |  |  |  | 1.4 cm | 0° | 19% | **13.5 mm** (2, open 2) |
| KOTOR 1 | grenade | now | 4 | 4 | 0 | 0 | 0.9 cm | 0.0 cm, 0.6 cm | 0.0 cm, 0.0 cm |  |  |  | 1.1 cm | 8° | 12% | 0.0 mm, 2.2 mm |
| KOTOR 1 | hit | before | 88 | 2 | 0 | 86 | **7.3 cm** (49, open 49) | **3.2 cm** (28, open 28), **7.3 cm** (56, open 56) | **2.2 cm** (16, open 16) | **2.2 cm** (10, open 10), 0.9 cm | **18.4 mm** (82, open 82) | **8.5 cm** (39, open 39), **19.2 mm** (45, open 45) | **6.5 cm** (7, open 7), **4.3 cm** (3, open 3) | 0° | **40%** (13, open 13) | **14.9 mm** (28, open 28) |
| KOTOR 1 | hit | now | 88 | 37 | 26 | 25 | **5.0 cm** (13, open 3) | 0.8 cm, **1.4 cm** (4, open 4) | 0.4 cm, 0.3 cm | **2.7 cm** (10, open 0), **4.7 cm** (6, open 0) | **15.6 mm** (12, open 1) | **14.6 cm** (20, open 3), **14.2 mm** (25, open 15) | **4.0 cm** (1, open 1), **4.3 cm** (2, open 2) | 14° | **27%** (1, open 0) | **2.3 mm** (1, open 1), 2.7 mm |
| KOTOR 1 | lying | before | 10 | 3 | 0 | 7 | 1.4 cm | 0.0 cm, **13.7 cm** (2, open 2) | **7.7 cm** (6, open 6) |  |  |  | 0.9 cm | 0°, 0° | **27%** (1, open 1) | 0.0 mm |
| KOTOR 1 | lying | now | 10 | 10 | 0 | 0 | 0.8 cm | 0.1 cm, 0.3 cm | 0.0 cm, 0.0 cm |  |  |  | 0.0 cm | 2°, 3° | 15% | 0.0 mm, 1.5 mm |
| KOTOR 1 | melee | before | 10 | 0 | 0 | 10 | **4.9 cm** (7, open 7) | 0.5 cm, **18.0 cm** (8, open 8) | **12.6 cm** (8, open 8) | 0.0 cm, 0.0 cm | **16.0 mm** (10, open 10) |  | **9.1 cm** (1, open 1) | 0° | **28%** (4, open 4) | **15.0 mm** (3, open 3) |
| KOTOR 1 | melee | now | 10 | 4 | 1 | 5 | **2.6 cm** (1, open 0) | 0.7 cm, **1.6 cm** (1, open 1) | 0.4 cm, **1.7 cm** (1, open 1) | 0.1 cm, 0.0 cm | 2.6 mm |  | **4.4 cm** (1, open 1) | 14° | 23% | **2.7 mm** (2, open 2), 2.3 mm |
| KOTOR 1 | ready | before | 18 | 1 | 0 | 17 | 0.8 cm | **2.0 cm** (4, open 4), **2.1 cm** (9, open 9) | **1.0 cm** (1, open 1) | 1.0 cm, 0.9 cm | **17.7 mm** (16, open 16) | 1.0 cm, **24.6 mm** (8, open 8) | 1.7 cm | 0°, 0° | 22% | **6.0 mm** (2, open 2) |
| KOTOR 1 | ready | now | 18 | 17 | 0 | 1 | 0.1 cm | 0.0 cm, 0.5 cm | 0.5 cm, 0.0 cm | 0.5 cm, 0.0 cm | 2.7 mm | 0.7 cm, **3.0 mm** (1, open 1) | 0.0 cm, 0.0 cm | 6°, 1° | 21% | 0.0 mm, 1.5 mm |
| KOTOR 1 | run | before | 12 | 1 | 0 | 11 |  |  | **3.9 cm** (7, open 7) | 0.7 cm, 0.5 cm | **17.7 mm** (8, open 8) | 0.4 cm, **10.9 mm** (2, open 2) | 2.4 cm | 0°, 0° | 20% | 1.8 mm |
| KOTOR 1 | run | now | 12 | 12 | 0 | 0 |  |  | 0.3 cm, 0.1 cm | 0.4 cm, 0.0 cm | 2.4 mm | 0.0 cm, 2.3 mm | 2.0 cm | 11°, 4° | 17% | 0.0 mm, 1.2 mm |
| KOTOR 1 | saber | before | 84 | 0 | 0 | 84 | **5.6 cm** (44, open 44) | **5.4 cm** (26, open 26), **10.8 cm** (47, open 47) | **7.6 cm** (37, open 37) | **2.2 cm** (19, open 19), **2.8 cm** (2, open 2) | **18.3 mm** (84, open 84) | **12.3 cm** (49, open 49), **19.2 mm** (56, open 56) | **4.5 cm** (9, open 9), **5.1 cm** (1, open 1) | 0° | **36%** (31, open 31) | **15.0 mm** (34, open 34) |
| KOTOR 1 | saber | now | 84 | 15 | 43 | 26 | **3.6 cm** (15, open 3) | **1.0 cm** (1, open 1), **2.3 cm** (2, open 2) | 0.5 cm, 0.3 cm | **2.8 cm** (32, open 1), **3.5 cm** (12, open 0) | **19.1 mm** (39, open 6) | **64.9 cm** (36, open 4), **17.6 mm** (40, open 11) | **3.1 cm** (1, open 1), **5.7 cm** (3, open 3) | **16°** (2, open 0) | **30%** (2, open 0) | 1.5 mm, 3.3 mm |
| KOTOR 1 | sit | before | 4 | 0 | 0 | 4 | **4.2 cm** (2, open 2) | **1.4 cm** (2, open 2), **4.9 cm** (4, open 4) | **5.3 cm** (4, open 4) |  |  |  | **4.5 cm** (1, open 1) | 0°, 0° | **32%** (1, open 1) | **14.7 mm** (1, open 1) |
| KOTOR 1 | sit | now | 4 | 4 | 0 | 0 | 1.2 cm | 0.0 cm, 0.4 cm | 0.3 cm, 0.0 cm |  |  |  | 1.7 cm | 10°, 4° | 24% | 0.0 mm, 1.6 mm |
| KOTOR 1 | stand | before | 20 | 9 | 0 | 11 | **5.8 cm** (4, open 4) | **1.9 cm** (5, open 5), **11.0 cm** (3, open 3) | **4.6 cm** (3, open 3) |  |  |  | **5.6 cm** (3, open 3) | 0°, 0° | **35%** (3, open 3) | 1.7 mm |
| KOTOR 1 | stand | now | 20 | 18 | 1 | 1 | **3.7 cm** (2, open 0) | 0.3 cm, 0.3 cm | 0.3 cm, 0.1 cm |  |  |  | **3.3 cm** (1, open 1) | 4°, 6° | 24% | 0.0 mm, 1.5 mm |
| KOTOR 1 | talk | before | 44 | 20 | 0 | 24 | **4.9 cm** (7, open 7) | **1.8 cm** (9, open 9), **4.1 cm** (11, open 11) | **6.0 cm** (4, open 4) |  |  |  | **5.3 cm** (9, open 9) | 0°, 0° | **27%** (2, open 2) | **14.7 mm** (4, open 4) |
| KOTOR 1 | talk | now | 44 | 44 | 0 | 0 | 1.3 cm | 0.2 cm, 0.4 cm | 0.4 cm, 0.0 cm |  |  |  | 2.8 cm | 7°, 5° | 17% | 0.6 mm, 2.3 mm |
| KOTOR 1 | turn | before | 4 | 0 | 0 | 4 | **9.1 cm** (4, open 4) | **1.5 cm** (1, open 1), **3.0 cm** (4, open 4) | **3.1 cm** (2, open 2) |  |  |  | 1.8 cm | 0° | 10% | 0.0 mm |
| KOTOR 1 | turn | now | 4 | 0 | 4 | 0 | **6.1 cm** (4, open 0) | 0.1 cm, 0.4 cm | 0.3 cm, 0.0 cm |  |  |  | 0.0 cm | 5° | 8% | 0.0 mm, 1.2 mm |
| KOTOR 1 | use | before | 26 | 5 | 0 | 21 | **7.7 cm** (7, open 7) | **1.6 cm** (1, open 1), **12.5 cm** (13, open 13) | **8.6 cm** (10, open 10) |  |  |  | **3.8 cm** (4, open 4) | 0°, 0° | **31%** (6, open 6) | **14.9 mm** (4, open 4) |
| KOTOR 1 | use | now | 26 | 17 | 0 | 9 | **5.0 cm** (6, open 3) | **1.3 cm** (2, open 2), **2.4 cm** (7, open 7) | 0.6 cm, 0.0 cm |  |  |  | **4.2 cm** (1, open 1) | 6°, 0° | 23% | 0.0 mm, 1.7 mm |
| KOTOR 1 | walk | before | 12 | 0 | 0 | 12 | **6.5 cm** (1, open 1) | **1.4 cm** (6, open 6), **3.2 cm** (12, open 12) | **3.4 cm** (12, open 12) | 0.8 cm, **1.6 cm** (2, open 2) | **17.7 mm** (8, open 8) | **2.7 cm** (1, open 1), **10.9 mm** (2, open 2) | 1.6 cm | 0°, 0° | **38%** (1, open 1) | 0.0 mm |
| KOTOR 1 | walk | now | 12 | 12 | 0 | 0 | 1.4 cm | 0.0 cm, 0.6 cm | 0.4 cm, 0.5 cm | 0.3 cm, 0.0 cm | 2.6 mm | 0.0 cm, 1.7 mm | 1.0 cm | 9°, 3° | 21% | 0.0 mm, 1.0 mm |
| KOTOR 2 | blaster | before | 41 | 0 | 0 | 41 | **3.5 cm** (6, open 6) | **3.1 cm** (8, open 8), **5.3 cm** (26, open 26) | **5.2 cm** (4, open 4) | **2.5 cm** (4, open 4), **5.6 cm** (7, open 7) | **16.6 mm** (33, open 33) | **5.7 cm** (12, open 12), **33.5 mm** (18, open 18) | **4.5 cm** (5, open 5) | 0° | **30%** (2, open 2) | **13.0 mm** (5, open 5) |
| KOTOR 2 | blaster | now | 41 | 26 | 2 | 13 | 0.6 cm | 0.3 cm, 0.3 cm | 0.1 cm, 0.0 cm | 0.9 cm, 0.1 cm | **8.9 mm** (8, open 7) | 0.9 cm, **5.5 mm** (6, open 5) | **3.4 cm** (2, open 2) | 10° | 21% | 0.0 mm, 2.3 mm |
| KOTOR 2 | block | before | 132 | 4 | 0 | 128 | **7.9 cm** (79, open 79) | **4.1 cm** (31, open 31), **12.3 cm** (82, open 82) | **8.8 cm** (43, open 43) | **2.2 cm** (9, open 9), 0.9 cm | **18.3 mm** (100, open 100) | **10.3 cm** (44, open 44), **19.1 mm** (59, open 59) | **6.3 cm** (19, open 19), **4.3 cm** (2, open 2) | 0° | **39%** (22, open 22) | **15.0 mm** (42, open 42) |
| KOTOR 2 | block | now | 132 | 60 | 29 | 43 | **7.9 cm** (16, open 3) | 0.7 cm, **2.6 cm** (6, open 6) | **1.8 cm** (2, open 2), **5.1 cm** (1, open 1) | **2.6 cm** (8, open 0), **3.8 cm** (4, open 0) | **18.1 mm** (13, open 2) | **16.0 cm** (23, open 6), **18.2 mm** (26, open 17) | **5.1 cm** (7, open 7), **4.3 cm** (4, open 4) | 14° | **27%** (1, open 0) | **3.2 mm** (4, open 4), 4.8 mm |
| KOTOR 2 | cutscene | before | 936 | 158 | 0 | 778 | **15.6 cm** (345, open 345) | **4.9 cm** (147, open 147), **83.8 cm** (507, open 507) | **11.0 cm** (279, open 279) | **1.4 cm** (30, open 30), **2.3 cm** (20, open 20) | **18.7 mm** (274, open 274) | **11.4 cm** (130, open 130), **21.9 mm** (131, open 131) | **7.8 cm** (148, open 148), **7.2 cm** (2, open 2) | 0°, 0° | **41%** (123, open 123) | **15.0 mm** (172, open 172) |
| KOTOR 2 | cutscene | now | 936 | 632 | 87 | 217 | **14.1 cm** (104, open 26) | **14.4 cm** (22, open 22), **3.5 cm** (89, open 89) | **2.6 cm** (8, open 8), **13.9 cm** (12, open 12) | **2.8 cm** (56, open 0), **4.2 cm** (14, open 0) | **15.6 mm** (77, open 0) | **26.8 cm** (102, open 45), **14.3 mm** (109, open 28) | **8.6 cm** (37, open 37), **5.8 cm** (2, open 2) | **26°** (28, open 19), **55°** (6, open 6) | **32%** (12, open 8) | **4.3 mm** (22, open 22), **22.7 mm** (3, open 3) |
| KOTOR 2 | death | before | 8 | 0 | 0 | 8 | **3.1 cm** (2, open 2) | 0.0 cm, **16.1 cm** (7, open 7) | **8.3 cm** (8, open 8) |  |  |  | **3.4 cm** (3, open 3) | 0° | **34%** (5, open 5) | **15.0 mm** (2, open 2) |
| KOTOR 2 | death | now | 8 | 5 | 0 | 3 | **3.8 cm** (2, open 2) | 0.9 cm, 0.5 cm | 0.0 cm, **2.6 cm** (1, open 1) |  |  |  | 2.8 cm | 15° | **26%** (1, open 0) | 0.0 mm, 1.6 mm |
| KOTOR 2 | dodge | before | 38 | 0 | 0 | 38 | **3.7 cm** (23, open 23) | **3.5 cm** (14, open 14), **10.6 cm** (31, open 31) | **5.9 cm** (19, open 19) | 1.0 cm, **2.6 cm** (2, open 2) | **18.4 mm** (28, open 28) | **3.9 cm** (11, open 11), **32.8 mm** (16, open 16) | **5.6 cm** (4, open 4), 2.4 cm | 0° | **26%** (5, open 5) | **15.0 mm** (16, open 16) |
| KOTOR 2 | dodge | now | 38 | 13 | 5 | 20 | **3.2 cm** (11, open 7) | **1.5 cm** (2, open 2), **1.5 cm** (6, open 6) | 0.9 cm, 0.2 cm | 0.6 cm, 0.0 cm | **4.5 mm** (4, open 4) | **10.5 cm** (7, open 6), **7.7 mm** (8, open 3) | 2.1 cm, 1.2 cm | 9° | 24% | 0.2 mm, 5.9 mm |
| KOTOR 2 | draw | before | 34 | 0 | 0 | 34 | **5.6 cm** (11, open 11) | **2.1 cm** (5, open 5), **2.8 cm** (16, open 16) | **2.6 cm** (3, open 3) | **6.8 cm** (8, open 8), **7.6 cm** (14, open 14) | **18.3 mm** (30, open 30) | **6.5 cm** (16, open 16), **33.9 mm** (18, open 18) | **6.4 cm** (15, open 15), **5.9 cm** (4, open 4) | 0° | **34%** (3, open 3) | **14.9 mm** (10, open 10) |
| KOTOR 2 | draw | now | 34 | 9 | 8 | 17 | 1.2 cm | 0.0 cm, 0.3 cm | 0.3 cm, 0.0 cm | **6.2 cm** (12, open 1), **6.0 cm** (8, open 0) | **19.0 mm** (16, open 8) | **12.5 cm** (17, open 4), **33.5 mm** (11, open 5) | **4.8 cm** (3, open 3), **6.1 cm** (4, open 4) | **21°** (1, open 1) | **31%** (2, open 2) | 0.5 mm, 2.4 mm |
| KOTOR 2 | fists | before | 46 | 0 | 0 | 46 | **7.2 cm** (37, open 37) | **2.4 cm** (3, open 3), **7.4 cm** (45, open 45) | **7.8 cm** (33, open 33) |  |  |  | **4.5 cm** (11, open 11) | 0° | **33%** (6, open 6) | **15.0 mm** (30, open 30) |
| KOTOR 2 | fists | now | 46 | 29 | 4 | 13 | **5.7 cm** (10, open 3) | 0.2 cm, **1.3 cm** (2, open 2) | 0.5 cm, 0.2 cm |  |  |  | **3.8 cm** (5, open 5) | 12° | **26%** (2, open 2) | **2.3 mm** (2, open 2), 3.6 mm |
| KOTOR 2 | force | before | 30 | 3 | 0 | 27 | **3.3 cm** (7, open 7) | **1.8 cm** (2, open 2), **7.7 cm** (21, open 21) | **1.0 cm** (1, open 1) | 0.0 cm, 0.0 cm | **14.4 mm** (6, open 6) |  | **5.0 cm** (2, open 2), 0.0 cm | 0°, 0° | **28%** (1, open 1) | **15.0 mm** (9, open 9) |
| KOTOR 2 | force | now | 30 | 27 | 0 | 3 | 0.8 cm | 0.0 cm, 0.3 cm | 0.2 cm, 0.0 cm | 0.3 cm, 0.0 cm | **5.2 mm** (3, open 3) |  | 1.5 cm, 0.0 cm | 8°, 0° | 17% | 0.4 mm, 2.8 mm |
| KOTOR 2 | get up | before | 8 | 0 | 0 | 8 | **6.4 cm** (5, open 5) | **1.9 cm** (2, open 2), **15.9 cm** (6, open 6) | **10.1 cm** (5, open 5) |  |  |  | **3.6 cm** (1, open 1) | 0° | **32%** (4, open 4) | **14.9 mm** (6, open 6) |
| KOTOR 2 | get up | now | 8 | 5 | 0 | 3 | **4.4 cm** (2, open 0) | 0.9 cm, **1.6 cm** (2, open 2) | 0.3 cm, 0.3 cm |  |  |  | **4.0 cm** (1, open 1) | 12° | 25% | **2.7 mm** (1, open 1), 3.0 mm |
| KOTOR 2 | grenade | before | 4 | 0 | 0 | 4 | **3.3 cm** (4, open 4) | 0.4 cm, **5.4 cm** (4, open 4) | **3.7 cm** (3, open 3) |  |  |  | 1.4 cm | 0° | 19% | **13.5 mm** (2, open 2) |
| KOTOR 2 | grenade | now | 4 | 4 | 0 | 0 | 0.9 cm | 0.0 cm, 0.6 cm | 0.0 cm, 0.0 cm |  |  |  | 1.1 cm | 8° | 12% | 0.0 mm, 2.2 mm |
| KOTOR 2 | hit | before | 166 | 5 | 0 | 161 | **7.3 cm** (94, open 94) | **3.7 cm** (44, open 44), **7.7 cm** (111, open 111) | **6.7 cm** (47, open 47) | **2.2 cm** (12, open 12), **1.1 cm** (1, open 1) | **18.4 mm** (118, open 118) | **10.3 cm** (57, open 57), **19.2 mm** (65, open 65) | **8.6 cm** (25, open 25), **4.3 cm** (5, open 5) | 0° | **41%** (23, open 23) | **15.0 mm** (59, open 59) |
| KOTOR 2 | hit | now | 166 | 70 | 39 | 57 | **6.5 cm** (25, open 5) | **1.1 cm** (4, open 4), **2.6 cm** (9, open 9) | 0.4 cm, 0.3 cm | **2.7 cm** (10, open 0), **4.7 cm** (6, open 0) | **15.6 mm** (15, open 2) | **14.6 cm** (32, open 5), **18.2 mm** (35, open 23) | **5.1 cm** (9, open 9), **4.3 cm** (5, open 5) | **16°** (1, open 1) | **51%** (3, open 2) | **4.5 mm** (5, open 5), 4.8 mm |
| KOTOR 2 | lying | before | 14 | 3 | 0 | 11 | 1.4 cm | 0.0 cm, **13.7 cm** (6, open 6) | **7.7 cm** (8, open 8) |  |  |  | 0.9 cm | 0°, 0° | **27%** (2, open 2) | 0.7 mm |
| KOTOR 2 | lying | now | 14 | 14 | 0 | 0 | 0.8 cm | 1.0 cm, 0.3 cm | 0.0 cm, 0.0 cm |  |  |  | 0.0 cm | 3°, 3° | 15% | 0.0 mm, 1.7 mm |
| KOTOR 2 | melee | before | 10 | 0 | 0 | 10 | **4.9 cm** (7, open 7) | 0.5 cm, **18.0 cm** (8, open 8) | **12.6 cm** (8, open 8) | 0.0 cm, 0.0 cm | **16.0 mm** (10, open 10) |  | **9.1 cm** (1, open 1) | 0° | **28%** (4, open 4) | **15.0 mm** (3, open 3) |
| KOTOR 2 | melee | now | 10 | 4 | 1 | 5 | **2.6 cm** (1, open 0) | 0.7 cm, **1.6 cm** (1, open 1) | 0.4 cm, **1.7 cm** (1, open 1) | 0.1 cm, 0.0 cm | 2.7 mm |  | **4.4 cm** (1, open 1) | 14° | 23% | **2.7 mm** (2, open 2), 2.3 mm |
| KOTOR 2 | ready | before | 22 | 1 | 0 | 21 | 0.8 cm | **2.0 cm** (6, open 6), **2.1 cm** (11, open 11) | **1.0 cm** (1, open 1) | **1.9 cm** (1, open 1), **4.5 cm** (2, open 2) | **17.7 mm** (16, open 16) | 1.4 cm, **24.6 mm** (8, open 8) | 1.7 cm | 0°, 0° | 22% | **6.0 mm** (3, open 3) |
| KOTOR 2 | ready | now | 22 | 20 | 0 | 2 | 0.1 cm | 0.0 cm, 0.5 cm | 0.5 cm, 0.0 cm | 0.6 cm, 0.0 cm | **4.4 mm** (1, open 1) | 0.6 cm, **3.0 mm** (1, open 1) | 0.0 cm, 0.0 cm | 6°, 1° | 21% | 0.0 mm, 1.7 mm |
| KOTOR 2 | roll | before | 2 | 0 | 0 | 2 |  |  | **7.5 cm** (2, open 2) |  |  |  | **5.2 cm** (2, open 2) | 0° | **27%** (1, open 1) | **15.0 mm** (2, open 2) |
| KOTOR 2 | roll | now | 2 | 0 | 0 | 2 |  |  | **3.4 cm** (1, open 1), **1.7 cm** (2, open 2) |  |  |  | **3.7 cm** (1, open 1) | **18°** (1, open 1) | 22% | 0.0 mm, 2.5 mm |
| KOTOR 2 | run | before | 12 | 0 | 0 | 12 |  |  | **8.2 cm** (12, open 12) | 0.2 cm, 0.8 cm | **17.8 mm** (8, open 8) | **2.1 cm** (1, open 1), **20.5 mm** (2, open 2) | 2.4 cm | 0°, 0° | 20% | **14.5 mm** (5, open 5) |
| KOTOR 2 | run | now | 12 | 12 | 0 | 0 |  |  | 0.4 cm, 0.1 cm | 0.2 cm, 0.0 cm | 2.9 mm | 0.1 cm, 1.8 mm | 0.6 cm | 11°, 2° | 20% | 0.0 mm, 1.7 mm |
| KOTOR 2 | saber | before | 138 | 0 | 0 | 138 | **6.3 cm** (71, open 71) | **5.4 cm** (39, open 39), **11.5 cm** (77, open 77) | **9.9 cm** (78, open 78) | **3.4 cm** (23, open 23), **4.7 cm** (6, open 6) | **18.3 mm** (138, open 138) | **12.3 cm** (81, open 81), **19.2 mm** (92, open 92) | **6.7 cm** (23, open 23), 2.8 cm | 0° | **39%** (55, open 55) | **15.0 mm** (58, open 58) |
| KOTOR 2 | saber | now | 138 | 27 | 56 | 55 | **3.9 cm** (20, open 5) | **1.0 cm** (1, open 1), **2.3 cm** (4, open 4) | **1.6 cm** (4, open 4), 0.4 cm | **2.8 cm** (43, open 2), **4.6 cm** (19, open 0) | **19.1 mm** (53, open 10) | **65.7 cm** (58, open 7), **18.1 mm** (71, open 24) | **3.1 cm** (1, open 1), **3.5 cm** (2, open 2) | **24°** (5, open 3) | **30%** (2, open 0) | **4.6 mm** (8, open 8), 3.6 mm |
| KOTOR 2 | sit | before | 10 | 0 | 0 | 10 | **4.2 cm** (2, open 2) | **1.8 cm** (5, open 5), **4.9 cm** (5, open 5) | **6.0 cm** (7, open 7) |  |  |  | **4.5 cm** (3, open 3) | 0°, 0° | **32%** (3, open 3) | **15.0 mm** (3, open 3) |
| KOTOR 2 | sit | now | 10 | 7 | 1 | 2 | 1.2 cm | **1.9 cm** (1, open 1), 0.4 cm | 0.4 cm, 0.4 cm |  |  |  | 1.7 cm | 10°, 4° | **26%** (1, open 0) | **2.4 mm** (1, open 1), 2.0 mm |
| KOTOR 2 | stand | before | 30 | 16 | 0 | 14 | **5.8 cm** (4, open 4) | **1.9 cm** (5, open 5), **11.0 cm** (3, open 3) | **4.6 cm** (3, open 3) |  |  |  | **6.9 cm** (5, open 5) | 0°, 0° | **35%** (3, open 3) | **15.0 mm** (2, open 2) |
| KOTOR 2 | stand | now | 30 | 27 | 1 | 2 | **3.7 cm** (2, open 0) | 0.3 cm, 0.3 cm | 0.3 cm, 0.1 cm |  |  |  | **3.3 cm** (1, open 1) | 4°, 6° | 24% | **5.7 mm** (1, open 1), 1.7 mm |
| KOTOR 2 | talk | before | 68 | 40 | 0 | 28 | **4.9 cm** (7, open 7) | **1.8 cm** (9, open 9), **4.1 cm** (14, open 14) | **6.0 cm** (6, open 6) |  |  |  | **5.3 cm** (9, open 9) | 0°, 0° | **27%** (2, open 2) | **14.8 mm** (5, open 5) |
| KOTOR 2 | talk | now | 68 | 67 | 0 | 1 | 1.3 cm | 0.2 cm, 0.4 cm | 0.4 cm, 0.0 cm |  |  |  | 2.8 cm | 12°, 5° | 17% | **2.5 mm** (1, open 1), 2.3 mm |
| KOTOR 2 | turn | before | 4 | 0 | 0 | 4 | **9.1 cm** (4, open 4) | **1.5 cm** (1, open 1), **3.0 cm** (4, open 4) | **3.1 cm** (2, open 2) |  |  |  | 1.8 cm | 0° | 10% | 0.0 mm |
| KOTOR 2 | turn | now | 4 | 0 | 4 | 0 | **6.1 cm** (4, open 0) | 0.1 cm, 0.4 cm | 0.3 cm, 0.0 cm |  |  |  | 0.0 cm | 5° | 8% | 0.0 mm, 1.2 mm |
| KOTOR 2 | use | before | 30 | 6 | 0 | 24 | **7.7 cm** (8, open 8) | **1.6 cm** (2, open 2), **12.5 cm** (15, open 15) | **8.6 cm** (10, open 10) |  |  |  | **3.8 cm** (4, open 4) | 0°, 0° | **31%** (6, open 6) | **14.9 mm** (4, open 4) |
| KOTOR 2 | use | now | 30 | 21 | 0 | 9 | **5.0 cm** (6, open 3) | **1.3 cm** (2, open 2), **2.4 cm** (7, open 7) | 0.6 cm, 0.0 cm |  |  |  | **4.2 cm** (1, open 1) | 12°, 0° | 23% | 0.0 mm, 1.7 mm |
| KOTOR 2 | walk | before | 14 | 0 | 0 | 14 | **6.5 cm** (6, open 6) | **1.5 cm** (3, open 3), **7.2 cm** (14, open 14) | **8.4 cm** (14, open 14) | 0.6 cm, **1.7 cm** (1, open 1) | **18.1 mm** (8, open 8) | **3.1 cm** (1, open 1), **19.1 mm** (1, open 1) | 2.7 cm | 0°, 0° | 20% | 1.3 mm |
| KOTOR 2 | walk | now | 14 | 14 | 0 | 0 | 1.7 cm | 0.5 cm, 0.4 cm | 0.4 cm, 0.7 cm | 0.2 cm, 0.0 cm | 2.3 mm | 0.1 cm, 1.7 mm | 1.9 cm | 11°, 2° | 24% | 0.0 mm, 3.1 mm |
