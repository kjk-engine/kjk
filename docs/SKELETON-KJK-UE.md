# The kjk-UE skeleton

The kjk-UE skeleton is the skeleton of Track B in the plan for the next-gen Bastila.
Its purpose is to let kjk play animations made for the Unreal Engine 5 mannequin on a kjk character.
kjk plays such an animation by copying the local rotation of each bone from the animation to the character.
No one retargets the animation by hand.

This sheet lists every bone of the skeleton.
For each bone, it gives the name, the parent, the direction of the bone's local X axis, the bone's direction in the reference pose, and the bone's position on a reference body.
It also records where each fact came from.
The sources are listed in section 10.

The sheet is a draft until the owner checks it in Unreal Engine 5.
The plan calls this check decision D4.
Section 9 describes the check.

The script `tools/character_remaster/ue_reference_body.py` holds the same bone list.
It computes the positions and angles in section 6.
With `--json`, it writes the same data for the Blender scripts of step B2.

## 1. What has to match the mannequin

Unreal shares an animation between two skeletons when their bone names and their hierarchy match [S1].
Unreal's Compatible Skeletons feature lets a skeleton use the animations of another skeleton in this way [S1, S24].
The feature gives access to the other skeleton's animations, but it does not retarget them [S23].
The animation's rotation of a bone is copied to the target bone unchanged [S3].

An animation made for the mannequin therefore looks right on the kjk-UE skeleton only when four things match the mannequin.
- Every bone that the animations drive has exactly the same name, with the same letter case [S1, S3].
- Every such bone has the same parent as on the mannequin [S1].
- Every such bone has the same local axes at rest as on the mannequin [S3].
- The reference pose is the same, which follows from the first three points.

The kjk-UE skeleton may have bones that the mannequin lacks.
An animation leaves such bones alone [S1].
A mannequin bone that the kjk-UE skeleton lacks simply loses its animation data [S1].

The bone lengths may differ from the mannequin's.
Unreal handles the difference with a translation mode per bone [S3].
Epic recommends taking the root's and the IK bones' translation from the animation [S3].
Epic recommends scaling the pelvis's translation by the ratio of the two skeletons' bone lengths [S3].
Every other bone keeps the translation of its own rest pose [S3].
kjk follows the same rules.
It scales the movement of the root by the ratio of the two leg lengths, and its foot IK keeps the feet on the ground.

## 2. Spaces and units

This sheet uses two spaces.

**Unreal space** is the space of the mannequin's mesh asset in Unreal.
It is left-handed, with Z up [S7].
Its unit is the centimetre [S8].
The mannequin faces +Y, and +X is the character's own left side [S11, S27].
The root bone sits at the origin, and the feet stand on Z = 0 [S11, S27].

**kjk space** is the space of KOTOR's models, which kjk also uses.
It is right-handed, with Z up.
Its unit is the metre.
A character faces +Y, and +X is the character's own right side.

A point converts from Unreal space to kjk space by negating X and dividing by 100.
In formulas, x_kjk = -x_ue / 100, y_kjk = y_ue / 100 and z_kjk = z_ue / 100.

A rotation R converts from Unreal space to kjk space as M R M, where M is the mirror matrix diag(-1, 1, 1).
A quaternion (w, x, y, z) therefore becomes (w, x, -y, -z).
This rule holds for rest rotations, for an animation's local rotations and for world rotations alike.
A translation t converts as M t / 100, both for positions and for an animation's local translations.
With these two rules, kjk can convert an Unreal animation key by key.

One consequence of the mirror is that every bone's local X axis points the opposite way in kjk space.
For example, the left upper arm's local X axis points toward the elbow in Unreal space and toward the shoulder in kjk space.
The local Y and Z axes keep their directions.
Step B3 must test this conversion with a real clip before kjk relies on it.

## 3. The reference body

The positions in section 6 sit on a reference body with the size of KOTOR's female body.
The reference body is Epic's mannequin Quinn, scaled by 0.94.

Quinn's joint positions come from Epic's "UE to Rigify" template `female_mannequin_UE5` [S11].
That template is MIT-licensed, with copyright held by Epic Games.
It is the only openly licensed source of the mannequin's joint positions that was found.
The positions were read from the template's text and converted to Unreal space.
The research behind this sheet checked the same method against Manny, and Manny's positions matched a second source to 0.01 cm [S11, S27].
Quinn's positions have no second source, so they have medium confidence.

The scale 0.94 is the mean of five ratios measured between Bastila's KOTOR body and Quinn.
- Hip to knee is 41.8 cm on Bastila and 45.75 cm on Quinn, a ratio of 0.914.
- Knee to ankle is 40.7 cm on Bastila and 41.7 cm on Quinn, a ratio of 0.976.
- Shoulder to elbow is 26.4 cm on Bastila and 27.1 cm on Quinn, a ratio of 0.975.
- Elbow to wrist is 24.4 cm on Bastila and 26.1 cm on Quinn, a ratio of 0.935.
- The height from the hip joints to the shoulder joints is 42.5 cm on Bastila and 47.4 cm on Quinn, a ratio of 0.897.

A uniform scale changes no angle, so the reference body keeps Quinn's reference pose exactly.
Step B2 fits every joint to Bastila's own mesh, so the reference body only sets the starting size.

One difference between the two skeletons matters for step B4.
KOTOR's `pelvis_g` sits at the waist, about 13 cm above the hip joints.
The mannequin's `pelvis` sits about 3 cm above the hip joints [S11].
The kjk-UE skeleton puts its `pelvis` where the mannequin does.

## 4. The reference pose

The mannequin's reference pose is an A-pose [S11, S27].
Unreal does not ship a T-pose for the UE5 mannequin [S32].
The kjk-UE skeleton uses Quinn's A-pose.
The angles below were computed from Quinn's joint positions [S11].
The script recomputes the first four and finds the same values.

| Measurement | Quinn's reference pose |
|---|---|
| Upper arm angle below the horizontal | 52.9 degrees |
| Upper arm swing forward from the side | 2.6 degrees |
| Elbow bend (the angle between the upper arm and the forearm) | 36.7 degrees |
| Knee bend (the angle between the thigh and the shin) | 1.1 degrees |
| Thigh splay outward from the vertical | 2.7 degrees |
| Foot pitch below the horizontal (from `foot` to `ball`) | 27.4 degrees |

The forearms swing forward, so the hands sit in front of the body.
The hand joint sits 14.4 cm in front of the root on Quinn [S11].
The fingers are gently curled.

KOTOR's bind pose is also close to an A-pose, but its elbows are almost straight.
On Bastila's KOTOR body, the upper arm points 57.0 degrees below the horizontal.
Her elbow is bent by 6.3 degrees, and her forearm swings forward by less than 1 degree.
Her knee is bent by 6.2 degrees.
Step B2 therefore has to bend her elbows by about 30 degrees and swing her forearms forward before it binds her mesh to the kjk-UE skeleton.

## 5. Axis conventions

### 5.1 What the sources say

Epic's skeleton editor says that a bone's primary direction is typically its X axis [S9].
Every source that describes the mannequin's axes agrees that local X runs along the bone [S22, S25, S27, S39].
Whether +X points toward the child or toward the parent depends on the body part and the side.

| Body part | Left side | Right side | Confidence | Sources |
|---|---|---|---|---|
| Pelvis | +X points straight up | (centre bone) | medium | S25 |
| Spine, neck and head | +X points up the chain, toward the child | (centre bones) | medium | S27 |
| Clavicle, upper arm, lower arm and hand | +X points toward the child | +X points toward the parent | high | S22, S25, S27 |
| Fingers and metacarpals | +X points toward the child | +X points toward the parent | medium | S27 |
| Thigh and calf | +X points toward the parent, which is up | +X points toward the child, which is down | medium to high | S25, S26, S27 |
| Foot | +X points straight up | +X points straight down | low to medium | S25 |
| Ball, thumb, twist, IK and helper bones | not stated by any source | not stated by any source | unknown | none |

The second axes are known only for some bones.
- On the spine, one source says that +Y points roughly forward and +Z points toward the character's right [S27].
- On the left arm, local +Y points toward the front of the elbow, which is the side the forearm folds toward [S22, S39].
- On the right arm, local +Y points toward the back of the elbow [S22, S39].

The elbow bends about local Z.
Epic's own example sets a preferred angle of +90 degrees about Z on both lower arms [S4].
The knee also bends about local Z, and a positive angle bends it [S5].
That source does not say whether it shows the UE4 or the UE5 mannequin.

The right side mirrors the left side in the "behaviour" style [S25].
In this style, the right side's axes are the mirror image of the left side's axes, with all three axes reversed.
Equal rotation values on a left bone and its right twin then produce mirror-image motion.
On the arms, the left side is the one with +X toward the child.
On the legs, the right side is the one with +X toward the child [S25, S27].

### 5.2 The draft rules for the unknown axes

No public source gives the full rest rotation of any mannequin bone.
The test skeleton for the Unreal check therefore uses the draft rules below.
Each rule follows the facts of section 5.1 where they exist.
Where no fact exists, the rule is a guess, marked as such.
The Unreal check confirms or corrects each rule.

| Bones | Local X | Local Y | Basis |
|---|---|---|---|
| `root`, `ik_foot_root`, `ik_hand_root`, `interaction`, `center_of_mass` | Unreal's +X | Unreal's +Y | guess (the root sits at the origin [S11], but its rotation is not stated) |
| `pelvis` | straight up | forward | S25 for X, S27's spine rule for Y |
| `spine_01` to `spine_05`, `neck_01`, `neck_02` | toward the child | forward, square to X | S27 |
| `head` | the same as `neck_02` | the same as `neck_02` | guess |
| Left clavicle, upper arm and lower arm | toward the child | toward the front of the arm's bend, square to X | S22, S39 |
| Right clavicle, upper arm and lower arm | toward the parent | toward the back of the arm's bend, square to X | S22, S39, S25 |
| Left hand, metacarpals and fingers | toward the child (the hand points at `middle_01`) | the lower arm's Y, made square to X | X from S27, Y a guess |
| Right hand, metacarpals and fingers | toward the parent | the lower arm's Y, made square to X | X from S27, Y a guess |
| Thumb bones | as the fingers on the same side | as the fingers on the same side | guess |
| Twist bones | the same as the segment's main bone | the same as the segment's main bone | guess |
| Left thigh and calf | toward the parent, which is up | forward, toward the front of the knee | X from S25 and S27, Y from S5 and the mirror rule |
| Right thigh and calf | toward the child, which is down | backward, toward the back of the knee | X from S25 and S27, Y from S5 and the mirror rule |
| Left foot | straight up | forward | X from S25, Y a guess |
| Right foot | straight down | backward | X from S25, Y from the mirror rule |
| Balls | as the foot on the same side | as the foot on the same side | guess |
| `ik_foot_l`, `ik_foot_r`, `ik_hand_gun`, `ik_hand_l`, `ik_hand_r` | the same as the bone each one sits on | the same as the bone each one sits on | guess |

In every row, local Z is the cross product of X and Y.
The rules for the legs make a positive rotation about Z bend both knees.
A positive rotation about Z turns local X toward local Y.
On the right calf, X points down the shin and Y points backward, so the shin swings backward.
On the left calf, X points up from the knee and Y points forward, so the shin also swings backward.

## 6. Every bone

The table lists the 119 bones in tree order, parents first.
Each column means the following.
- **Kind** groups the bones. The kinds "kjk face" and "kjk hook" are kjk's own bones (section 7). Every other kind is a mannequin bone.
- **Local X** is the direction of the bone's local X axis from section 5.1. "not known" means no source states it, and section 5.2's draft rule applies.
- **Direction** is the direction from the bone's joint to its main child's joint in the reference pose, in degrees. The first number is the elevation above the horizontal, and a negative value points down. The second number is the heading from straight ahead, and a positive value turns toward the character's own left. A twist bone shows its segment's direction. "leaf" means the bone has no child to point at.
- **Unreal space** is the joint's position on the reference body in centimetres.
- **kjk space** is the same position in metres in kjk's space.

The positions of the twist bones follow a fixed share of their segment.
`lowerarm_twist_01` sits two thirds of the way from the elbow to the wrist [S27].
`lowerarm_twist_02` sits one third of the way.
`upperarm_twist_01` and `upperarm_twist_02` sit one third and two thirds of the way from the shoulder to the elbow [S10].
`thigh_twist_01` and `thigh_twist_02` sit one third and two thirds of the way from the hip to the knee.
`calf_twist_01` sits two thirds of the way from the knee to the ankle, and `calf_twist_02` sits one third of the way [S28].
Only the lower arm's numbering is confirmed for the mannequin.
The other twist positions follow MetaHumans and have low confidence [S10, S28].

The IK bones sit at the origin, at the hands and at the feet [S20, S21, S27].
`ik_hand_gun` sits at the right hand [S20, S27].
`interaction` and `center_of_mass` have no known position, so they sit at the origin.

<!-- bone table start: made by tools/character_remaster/ue_reference_body.py --update-doc -->
| # | Bone | Parent | Kind | Local X | Direction (elevation, heading) | Unreal space (cm) | kjk space (m) |
|---|---|---|---|---|---|---|---|
| 1 | `root` | (none) | spine and head | not known | not used | (0.00, 0.00, 0.00) | (0.0000, 0.0000, 0.0000) |
| 2 | `pelvis` | `root` | spine and head | +X up | +86.3, +180.0 | (0.00, 2.24, 92.77) | (0.0000, 0.0224, 0.9277) |
| 3 | `spine_01` | `pelvis` | spine and head | +X to the child | +76.3, +0.0 | (0.00, 2.09, 95.09) | (0.0000, 0.0209, 0.9509) |
| 4 | `spine_02` | `spine_01` | spine and head | +X to the child | +83.1, +0.0 | (0.00, 3.20, 99.65) | (0.0000, 0.0320, 0.9965) |
| 5 | `spine_03` | `spine_02` | spine and head | +X to the child | +86.5, +180.0 | (0.00, 4.05, 106.77) | (0.0000, 0.0405, 1.0677) |
| 6 | `spine_04` | `spine_03` | spine and head | +X to the child | +78.0, +180.0 | (0.00, 3.54, 115.07) | (0.0000, 0.0354, 1.1507) |
| 7 | `spine_05` | `spine_04` | spine and head | +X to the child | +77.8, +180.0 | (0.00, 0.12, 131.16) | (0.0000, 0.0012, 1.3116) |
| 8 | `neck_01` | `spine_05` | spine and head | +X to the child | +77.2, +0.0 | (0.00, -2.25, 142.11) | (0.0000, -0.0225, 1.4211) |
| 9 | `neck_02` | `neck_01` | spine and head | +X to the child | +77.7, +0.0 | (0.00, -1.02, 147.47) | (0.0000, -0.0102, 1.4747) |
| 10 | `head` | `neck_02` | spine and head | +X to the child | leaf | (0.00, 0.13, 152.75) | (0.0000, 0.0013, 1.5275) |
| 11 | `kjk_face_root` | `head` | kjk face | KOTOR's frame | not used | set in step B2 | set in step B2 |
| 12 | `talkdummy` | `kjk_face_root` | kjk face | KOTOR's frame | not used | set in step B2 | set in step B2 |
| 13 | `f_um_g` | `talkdummy` | kjk face | KOTOR's frame | not used | set in step B2 | set in step B2 |
| 14 | `f_lmc_g` | `talkdummy` | kjk face | KOTOR's frame | not used | set in step B2 | set in step B2 |
| 15 | `f_rmc_g` | `talkdummy` | kjk face | KOTOR's frame | not used | set in step B2 | set in step B2 |
| 16 | `f_jaw_g` | `talkdummy` | kjk face | KOTOR's frame | not used | set in step B2 | set in step B2 |
| 17 | `f_Llm_g` | `f_jaw_g` | kjk face | KOTOR's frame | not used | set in step B2 | set in step B2 |
| 18 | `f_Rlm_g` | `f_jaw_g` | kjk face | KOTOR's frame | not used | set in step B2 | set in step B2 |
| 19 | `f_tonguetip_g` | `f_jaw_g` | kjk face | KOTOR's frame | not used | set in step B2 | set in step B2 |
| 20 | `f_mdbrw_g` | `kjk_face_root` | kjk face | KOTOR's frame | not used | set in step B2 | set in step B2 |
| 21 | `f_lbrw_g` | `kjk_face_root` | kjk face | KOTOR's frame | not used | set in step B2 | set in step B2 |
| 22 | `f_rbrw_g` | `kjk_face_root` | kjk face | KOTOR's frame | not used | set in step B2 | set in step B2 |
| 23 | `f_lns_g` | `kjk_face_root` | kjk face | KOTOR's frame | not used | set in step B2 | set in step B2 |
| 24 | `f_rns_g` | `kjk_face_root` | kjk face | KOTOR's frame | not used | set in step B2 | set in step B2 |
| 25 | `f_llweye_g` | `kjk_face_root` | kjk face | KOTOR's frame | not used | set in step B2 | set in step B2 |
| 26 | `f_rlweye_g` | `kjk_face_root` | kjk face | KOTOR's frame | not used | set in step B2 | set in step B2 |
| 27 | `eyela` | `kjk_face_root` | kjk face | KOTOR's frame | not used | set in step B2 | set in step B2 |
| 28 | `eyera` | `kjk_face_root` | kjk face | KOTOR's frame | not used | set in step B2 | set in step B2 |
| 29 | `gogglehook` | `kjk_face_root` | kjk face | KOTOR's frame | not used | set in step B2 | set in step B2 |
| 30 | `lookathook` | `kjk_face_root` | kjk face | KOTOR's frame | not used | set in step B2 | set in step B2 |
| 31 | `clavicle_l` | `spine_05` | arm | +X to the child | -8.2, +91.6 | (0.87, -1.96, 136.32) | (-0.0087, -0.0196, 1.3632) |
| 32 | `upperarm_l` | `clavicle_l` | arm | +X to the child | -52.9, +87.4 | (15.10, -2.36, 134.27) | (-0.1510, -0.0236, 1.3427) |
| 33 | `lowerarm_l` | `upperarm_l` | arm | +X to the child | -37.3, +39.0 | (30.46, -1.65, 113.97) | (-0.3046, -0.0165, 1.1397) |
| 34 | `hand_l` | `lowerarm_l` | arm | +X to the child | -42.4, +34.9 | (42.74, 13.51, 99.11) | (-0.4274, 0.1351, 0.9911) |
| 35 | `index_metacarpal_l` | `hand_l` | finger | +X to the child | -41.2, +28.8 | (42.80, 16.81, 97.27) | (-0.4280, 0.1681, 0.9727) |
| 36 | `index_01_l` | `index_metacarpal_l` | finger | +X to the child | -61.1, +28.7 | (44.63, 20.13, 93.94) | (-0.4463, 0.2013, 0.9394) |
| 37 | `index_02_l` | `index_01_l` | finger | +X to the child | -71.1, +14.4 | (45.63, 21.96, 90.18) | (-0.4563, 0.2196, 0.9018) |
| 38 | `index_03_l` | `index_02_l` | finger | +X to the child | leaf | (45.82, 22.69, 87.97) | (-0.4582, 0.2269, 0.8797) |
| 39 | `middle_metacarpal_l` | `hand_l` | finger | +X to the child | -41.7, +39.9 | (43.68, 15.45, 97.10) | (-0.4368, 0.1545, 0.9710) |
| 40 | `middle_01_l` | `middle_metacarpal_l` | finger | +X to the child | -65.2, +27.4 | (46.18, 18.44, 93.62) | (-0.4618, 0.1844, 0.9362) |
| 41 | `middle_02_l` | `middle_01_l` | finger | +X to the child | -75.2, -23.8 | (47.08, 20.16, 89.42) | (-0.4708, 0.2016, 0.8942) |
| 42 | `middle_03_l` | `middle_02_l` | finger | +X to the child | leaf | (46.79, 20.80, 86.78) | (-0.4679, 0.2080, 0.8678) |
| 43 | `pinky_metacarpal_l` | `hand_l` | finger | +X to the child | -61.8, +66.0 | (44.60, 13.64, 96.34) | (-0.4460, 0.1364, 0.9634) |
| 44 | `pinky_01_l` | `pinky_metacarpal_l` | finger | +X to the child | -71.2, +47.6 | (46.52, 14.49, 92.43) | (-0.4652, 0.1449, 0.9243) |
| 45 | `pinky_02_l` | `pinky_01_l` | finger | +X to the child | -76.5, -30.3 | (47.17, 15.09, 89.85) | (-0.4717, 0.1509, 0.8985) |
| 46 | `pinky_03_l` | `pinky_02_l` | finger | +X to the child | leaf | (46.97, 15.43, 88.22) | (-0.4697, 0.1543, 0.8822) |
| 47 | `ring_metacarpal_l` | `hand_l` | finger | +X to the child | -49.4, +54.0 | (44.19, 14.57, 96.69) | (-0.4419, 0.1457, 0.9669) |
| 48 | `ring_01_l` | `ring_metacarpal_l` | finger | +X to the child | -64.9, +36.0 | (46.66, 16.37, 93.13) | (-0.4666, 0.1637, 0.9313) |
| 49 | `ring_02_l` | `ring_01_l` | finger | +X to the child | -73.0, -39.4 | (47.66, 17.74, 89.51) | (-0.4766, 0.1774, 0.8951) |
| 50 | `ring_03_l` | `ring_02_l` | finger | +X to the child | leaf | (47.09, 18.42, 86.60) | (-0.4709, 0.1842, 0.8660) |
| 51 | `thumb_01_l` | `hand_l` | finger | not known | -35.2, -16.3 | (41.20, 16.20, 97.46) | (-0.4120, 0.1620, 0.9746) |
| 52 | `thumb_02_l` | `thumb_01_l` | finger | not known | -52.2, +1.7 | (40.20, 19.61, 94.95) | (-0.4020, 0.1961, 0.9495) |
| 53 | `thumb_03_l` | `thumb_02_l` | finger | not known | leaf | (40.25, 21.17, 92.94) | (-0.4025, 0.2117, 0.9294) |
| 54 | `lowerarm_twist_01_l` | `lowerarm_l` | twist | not known | -37.3, +39.0 | (38.65, 8.45, 104.06) | (-0.3865, 0.0845, 1.0406) |
| 55 | `lowerarm_twist_02_l` | `lowerarm_l` | twist | not known | -37.3, +39.0 | (34.55, 3.40, 109.01) | (-0.3455, 0.0340, 1.0901) |
| 56 | `upperarm_twist_01_l` | `upperarm_l` | twist | not known | -52.9, +87.4 | (20.22, -2.12, 127.50) | (-0.2022, -0.0212, 1.2750) |
| 57 | `upperarm_twist_02_l` | `upperarm_l` | twist | not known | -52.9, +87.4 | (25.34, -1.89, 120.73) | (-0.2534, -0.0189, 1.2073) |
| 58 | `clavicle_r` | `spine_05` | arm | +X to the parent | -8.2, -91.6 | (-0.87, -1.96, 136.32) | (0.0087, -0.0196, 1.3632) |
| 59 | `upperarm_r` | `clavicle_r` | arm | +X to the parent | -52.9, -87.4 | (-15.10, -2.36, 134.27) | (0.1510, -0.0236, 1.3427) |
| 60 | `lowerarm_r` | `upperarm_r` | arm | +X to the parent | -37.3, -39.0 | (-30.46, -1.65, 113.97) | (0.3046, -0.0165, 1.1397) |
| 61 | `hand_r` | `lowerarm_r` | arm | +X to the parent | -42.4, -34.9 | (-42.74, 13.51, 99.11) | (0.4274, 0.1351, 0.9911) |
| 62 | `index_metacarpal_r` | `hand_r` | finger | +X to the parent | -41.2, -28.8 | (-42.80, 16.81, 97.27) | (0.4280, 0.1681, 0.9727) |
| 63 | `index_01_r` | `index_metacarpal_r` | finger | +X to the parent | -61.1, -28.7 | (-44.63, 20.13, 93.94) | (0.4463, 0.2013, 0.9394) |
| 64 | `index_02_r` | `index_01_r` | finger | +X to the parent | -71.1, -14.4 | (-45.63, 21.96, 90.18) | (0.4563, 0.2196, 0.9018) |
| 65 | `index_03_r` | `index_02_r` | finger | +X to the parent | leaf | (-45.82, 22.69, 87.97) | (0.4582, 0.2269, 0.8797) |
| 66 | `middle_metacarpal_r` | `hand_r` | finger | +X to the parent | -41.7, -39.9 | (-43.68, 15.45, 97.10) | (0.4368, 0.1545, 0.9710) |
| 67 | `middle_01_r` | `middle_metacarpal_r` | finger | +X to the parent | -65.2, -27.4 | (-46.18, 18.44, 93.62) | (0.4618, 0.1844, 0.9362) |
| 68 | `middle_02_r` | `middle_01_r` | finger | +X to the parent | -75.2, +23.8 | (-47.08, 20.16, 89.42) | (0.4708, 0.2016, 0.8942) |
| 69 | `middle_03_r` | `middle_02_r` | finger | +X to the parent | leaf | (-46.79, 20.80, 86.78) | (0.4679, 0.2080, 0.8678) |
| 70 | `pinky_metacarpal_r` | `hand_r` | finger | +X to the parent | -61.8, -66.0 | (-44.60, 13.64, 96.34) | (0.4460, 0.1364, 0.9634) |
| 71 | `pinky_01_r` | `pinky_metacarpal_r` | finger | +X to the parent | -71.2, -47.6 | (-46.52, 14.49, 92.43) | (0.4652, 0.1449, 0.9243) |
| 72 | `pinky_02_r` | `pinky_01_r` | finger | +X to the parent | -76.5, +30.3 | (-47.17, 15.09, 89.85) | (0.4717, 0.1509, 0.8985) |
| 73 | `pinky_03_r` | `pinky_02_r` | finger | +X to the parent | leaf | (-46.97, 15.43, 88.22) | (0.4697, 0.1543, 0.8822) |
| 74 | `ring_metacarpal_r` | `hand_r` | finger | +X to the parent | -49.4, -54.0 | (-44.19, 14.57, 96.69) | (0.4419, 0.1457, 0.9669) |
| 75 | `ring_01_r` | `ring_metacarpal_r` | finger | +X to the parent | -64.9, -36.0 | (-46.66, 16.37, 93.13) | (0.4666, 0.1637, 0.9313) |
| 76 | `ring_02_r` | `ring_01_r` | finger | +X to the parent | -73.0, +39.4 | (-47.66, 17.74, 89.51) | (0.4766, 0.1774, 0.8951) |
| 77 | `ring_03_r` | `ring_02_r` | finger | +X to the parent | leaf | (-47.09, 18.42, 86.60) | (0.4709, 0.1842, 0.8660) |
| 78 | `thumb_01_r` | `hand_r` | finger | not known | -35.2, +16.3 | (-41.20, 16.20, 97.46) | (0.4120, 0.1620, 0.9746) |
| 79 | `thumb_02_r` | `thumb_01_r` | finger | not known | -52.2, -1.7 | (-40.20, 19.61, 94.95) | (0.4020, 0.1961, 0.9495) |
| 80 | `thumb_03_r` | `thumb_02_r` | finger | not known | leaf | (-40.25, 21.17, 92.94) | (0.4025, 0.2117, 0.9294) |
| 81 | `lowerarm_twist_01_r` | `lowerarm_r` | twist | not known | -37.3, -39.0 | (-38.65, 8.45, 104.06) | (0.3865, 0.0845, 1.0406) |
| 82 | `lowerarm_twist_02_r` | `lowerarm_r` | twist | not known | -37.3, -39.0 | (-34.55, 3.40, 109.01) | (0.3455, 0.0340, 1.0901) |
| 83 | `upperarm_twist_01_r` | `upperarm_r` | twist | not known | -52.9, -87.4 | (-20.22, -2.12, 127.50) | (0.2022, -0.0212, 1.2750) |
| 84 | `upperarm_twist_02_r` | `upperarm_r` | twist | not known | -52.9, -87.4 | (-25.34, -1.89, 120.73) | (0.2534, -0.0189, 1.2073) |
| 85 | `thigh_l` | `pelvis` | leg | +X to the parent | -87.3, +116.4 | (10.48, 2.49, 89.74) | (-0.1048, 0.0249, 0.8974) |
| 86 | `calf_l` | `thigh_l` | leg | +X to the parent | -86.8, +135.7 | (12.28, 1.60, 46.78) | (-0.1228, 0.0160, 0.4678) |
| 87 | `foot_l` | `calf_l` | leg | +X up | -27.4, +8.4 | (13.80, 0.04, 7.64) | (-0.1380, 0.0004, 0.0764) |
| 88 | `ball_l` | `foot_l` | leg | not known | leaf | (15.63, 12.52, 1.10) | (-0.1563, 0.1252, 0.0110) |
| 89 | `calf_twist_01_l` | `calf_l` | twist | not known | -86.8, +135.7 | (13.29, 0.56, 20.69) | (-0.1329, 0.0056, 0.2069) |
| 90 | `calf_twist_02_l` | `calf_l` | twist | not known | -86.8, +135.7 | (12.78, 1.08, 33.74) | (-0.1278, 0.0108, 0.3374) |
| 91 | `thigh_twist_01_l` | `thigh_l` | twist | not known | -87.3, +116.4 | (11.08, 2.19, 75.42) | (-0.1108, 0.0219, 0.7542) |
| 92 | `thigh_twist_02_l` | `thigh_l` | twist | not known | -87.3, +116.4 | (11.68, 1.90, 61.10) | (-0.1168, 0.0190, 0.6110) |
| 93 | `thigh_r` | `pelvis` | leg | +X to the child | -87.3, -116.4 | (-10.48, 2.49, 89.74) | (0.1048, 0.0249, 0.8974) |
| 94 | `calf_r` | `thigh_r` | leg | +X to the child | -86.8, -135.7 | (-12.28, 1.60, 46.78) | (0.1228, 0.0160, 0.4678) |
| 95 | `foot_r` | `calf_r` | leg | +X down | -27.4, -8.4 | (-13.80, 0.04, 7.64) | (0.1380, 0.0004, 0.0764) |
| 96 | `ball_r` | `foot_r` | leg | not known | leaf | (-15.63, 12.52, 1.10) | (0.1563, 0.1252, 0.0110) |
| 97 | `calf_twist_01_r` | `calf_r` | twist | not known | -86.8, -135.7 | (-13.29, 0.56, 20.69) | (0.1329, 0.0056, 0.2069) |
| 98 | `calf_twist_02_r` | `calf_r` | twist | not known | -86.8, -135.7 | (-12.78, 1.08, 33.74) | (0.1278, 0.0108, 0.3374) |
| 99 | `thigh_twist_01_r` | `thigh_r` | twist | not known | -87.3, -116.4 | (-11.08, 2.19, 75.42) | (0.1108, 0.0219, 0.7542) |
| 100 | `thigh_twist_02_r` | `thigh_r` | twist | not known | -87.3, -116.4 | (-11.68, 1.90, 61.10) | (0.1168, 0.0190, 0.6110) |
| 101 | `ik_foot_root` | `root` | IK helper | not known | not used | (0.00, 0.00, 0.00) | (0.0000, 0.0000, 0.0000) |
| 102 | `ik_foot_l` | `ik_foot_root` | IK helper | not known | not used | (13.80, 0.04, 7.64) | (-0.1380, 0.0004, 0.0764) |
| 103 | `ik_foot_r` | `ik_foot_root` | IK helper | not known | not used | (-13.80, 0.04, 7.64) | (0.1380, 0.0004, 0.0764) |
| 104 | `ik_hand_root` | `root` | IK helper | not known | not used | (0.00, 0.00, 0.00) | (0.0000, 0.0000, 0.0000) |
| 105 | `ik_hand_gun` | `ik_hand_root` | IK helper | not known | not used | (-42.74, 13.51, 99.11) | (0.4274, 0.1351, 0.9911) |
| 106 | `ik_hand_l` | `ik_hand_gun` | IK helper | not known | not used | (42.74, 13.51, 99.11) | (-0.4274, 0.1351, 0.9911) |
| 107 | `ik_hand_r` | `ik_hand_gun` | IK helper | not known | not used | (-42.74, 13.51, 99.11) | (0.4274, 0.1351, 0.9911) |
| 108 | `interaction` | `root` | other helper | not known | not used | (0.00, 0.00, 0.00) | (0.0000, 0.0000, 0.0000) |
| 109 | `center_of_mass` | `root` | other helper | not known | not used | (0.00, 0.00, 0.00) | (0.0000, 0.0000, 0.0000) |
| 110 | `cutscenedummy` | `root` | kjk hook | KOTOR's frame | not used | set in step B2 | set in step B2 |
| 111 | `rootdummy` | `cutscenedummy` | kjk hook | KOTOR's frame | not used | set in step B2 | set in step B2 |
| 112 | `camerahook` | `root` | kjk hook | KOTOR's frame | not used | set in step B2 | set in step B2 |
| 113 | `headconjure` | `root` | kjk hook | KOTOR's frame | not used | set in step B2 | set in step B2 |
| 114 | `handconjure` | `root` | kjk hook | KOTOR's frame | not used | set in step B2 | set in step B2 |
| 115 | `impact` | `root` | kjk hook | KOTOR's frame | not used | set in step B2 | set in step B2 |
| 116 | `headhook` | `spine_05` | kjk hook | KOTOR's frame | not used | set in step B2 | set in step B2 |
| 117 | `rhand` | `hand_r` | kjk hook | KOTOR's frame | not used | set in step B2 | set in step B2 |
| 118 | `lhand` | `hand_l` | kjk hook | KOTOR's frame | not used | set in step B2 | set in step B2 |
| 119 | `lightsaberhook` | `hand_r` | kjk hook | KOTOR's frame | not used | set in step B2 | set in step B2 |
<!-- bone table end -->

## 7. kjk's own bones

kjk adds 30 bones to the 89 mannequin bones.
The animations from Unreal never key them, so they do not disturb the mannequin's animations [S1].

### 7.1 The face

KOTOR's lip sync and facial clips move 13 face bones and the tongue bone.
kjk keeps these 14 bones under the head, with KOTOR's names, so that those clips keep working.
The face bones are `f_um_g`, `f_lmc_g`, `f_rmc_g`, `f_jaw_g`, `f_Llm_g`, `f_Rlm_g`, `f_mdbrw_g`, `f_lbrw_g`, `f_rbrw_g`, `f_lns_g`, `f_rns_g`, `f_llweye_g` and `f_rlweye_g`.
The tongue bone is `f_tonguetip_g`.
They keep KOTOR's hierarchy.
`f_um_g`, `f_lmc_g`, `f_rmc_g` and `f_jaw_g` hang under `talkdummy`.
`f_Llm_g`, `f_Rlm_g` and `f_tonguetip_g` hang under `f_jaw_g`.
The brow, nose and lower eyelid bones hang directly under the face root.

The face root, `kjk_face_root`, is one more bone that the plan's list does not name.
It hangs under `head` and never moves.
Its rest rotation is the rest rotation of KOTOR's `head_g`.
KOTOR's facial clips store the face bones' positions and rotations relative to `head_g`.
The mannequin's `head` bone has different axes, with X pointing up the neck chain.
The face root sits where Bastila's KOTOR head has `head_g`.
It gives the face bones the frame that KOTOR's clips expect, so the clips play unchanged.
It has its own name on purpose.
kjk's head look holds and turns a bone named `head_g` on its own.
If the face root had that name, head look could move it and tear the face away from the skull.

Step B2 places the face bones at the positions of Bastila's KOTOR head, fitted to her new head.

### 7.2 The hooks

kjk's systems look up 15 hook names on a character's model.
The kjk-UE skeleton has a bone with each name.
None of these bones moves any vertex.

| Hook | Parent | What kjk uses it for |
|---|---|---|
| `cutscenedummy` | `root` | where an animated cutscene puts its actor |
| `rootdummy` | `cutscenedummy` | the root that kjk's bounds and target marker fall back on |
| `camerahook` | `root` | a camera's eye in dialogues and on the menus' stages |
| `headconjure` | `root` | where a visual effect starts over the head |
| `handconjure` | `root` | where a Force power's effect starts at the hand |
| `impact` | `root` | where a visual effect hits the body |
| `headhook` | `spine_05` | where KOTOR hangs a head model on a body, which kjk's recoil and JA rig code also read |
| `rhand` | `hand_r` | where the right hand holds a weapon |
| `lhand` | `hand_l` | where the left hand holds a weapon |
| `lightsaberhook` | `hand_r` | where a saber's sparks come from |
| `talkdummy` | `kjk_face_root` | the mouth, which conversations look at and effects hit |
| `gogglehook` | `kjk_face_root` | where a mask or a visor hangs |
| `lookathook` | `kjk_face_root` | what KOTOR 2 floats the target marker over |
| `eyela` | `kjk_face_root` | the left eye |
| `eyera` | `kjk_face_root` | the right eye |

The parents follow Bastila's KOTOR body and head where they have the same hook.
KOTOR's body has `cutscenedummy` above `rootdummy`, so the kjk-UE skeleton keeps that order.
KOTOR's body hangs `headhook` under `torsoUpr_g`, the upper chest, and `spine_05` is the mannequin's upper chest.
Step B2 places each hook where Bastila's KOTOR model has it.

### 7.3 KOTOR bone names that kjk reads

Some kjk systems read KOTOR's body bones by name.
These names are `head_g`, `neck_g`, `hturn_g`, `torso_g`, `torsoupr_g` and `pelvis_g`.
The kjk-UE skeleton does not have these bones.
Head look, recoil, the target marker and the body's bounds read them.
Step B4's name table maps each of them to a kjk-UE bone, and the engine tasks teach those systems the kjk-UE names.

## 8. What the skeleton leaves out

The full mannequin meshes have about 70 more bones, which correct the shape of the shoulders, elbows, hips and knees [S16, S18, S27].
Epic's post-process animation blueprint drives them, and that blueprint is part of Unreal [S16, S18].
kjk does not run it, so the kjk-UE skeleton leaves those bones out.
They can be added later, because extra bones do not disturb other animations [S1].

The bones `weapon_l` and `weapon_r` exist in Epic's skeletons, under the hands [S27, S29, S30].
They are not in the 89-bone list of the Simple meshes [S13].
The kjk-UE skeleton leaves them out and uses `rhand`, `lhand` and `lightsaberhook` instead.

## 9. The Unreal check (decision D4)

The check needs Unreal Engine 5 on one of the owner's machines.
Nothing from Unreal leaves Unreal during the check.

1. The owner imports the test skeleton into Unreal as an FBX file. The test file is a stick figure on the reference body, skinned to the kjk-UE skeleton.
2. The owner adds the mannequin's skeleton to the test skeleton's list of compatible skeletons. The owner also adds the test skeleton to the mannequin's list, because the list may not work both ways [S2].
3. The owner plays several of Epic's mannequin animations on the test skeleton. A walk, a run, a jump and an idle are enough. The animations must look correct with no retarget settings.
4. The owner plays the test file's own probe animation on the mannequin and on the test skeleton side by side. The probe lasts 24 seconds. It first turns every bone of the body by 30 degrees about its local X, then Y, then Z. It then does the same for each group of bones in turn: the spine and head, each arm, each hand and each leg. A bone that moves differently on the two skeletons has a wrong axis rule in section 5.2.
5. The owner writes down each bone that looks wrong, with what it does on each skeleton. The sheet's rules are then corrected and the check runs again.

The test file and the probe animation contain nothing from Unreal and nothing from KOTOR.
They are made from the reference body in this sheet.
The Blender script `tools/character_remaster/blender/ue_skeleton_fbx.py` makes them from the JSON that `ue_reference_body.py --json` writes.
In the test file, kjk's own bones sit at their parents' joints, because their real places come from Bastila's model in step B2.

The script also checks its own file.
It imports the file into an empty Blender scene without any bone correction, so the imported bones carry the file's own frames.
It then compares every bone with this sheet.
The first build had all 119 bones with the right parents.
Every bone's frame matched the sheet to within 0.001 degrees, and every joint matched to within 0.001 cm.
The file declares Blender's own axis system (Z up, front -Y, right-handed) in centimetres.
Unreal's importer converts files to that same axis system, so Unreal applies only its usual flip of the Y axis.
This last point comes from how Unreal's importer is known to behave, and the Unreal check confirms it.

## 10. Sources

The S numbers match the research note that this sheet was written from.
Only the sources this sheet uses are listed.

- **S1.** Epic Games, "Skeletons in Unreal Engine". https://dev.epicgames.com/documentation/en-us/unreal-engine/skeletons-in-unreal-engine. The Compatible Skeletons feature, the rule that names and hierarchy must match, and the rule that extra or missing bones are allowed.
- **S2.** Epic Games, Python API, class `Skeleton`. https://dev.epicgames.com/documentation/en-us/unreal-engine/python-api/class/Skeleton. The `compatible_skeletons` property and its description as not bi-directional.
- **S3.** Epic Games, "Animation Retargeting in Unreal Engine". https://dev.epicgames.com/documentation/en-us/unreal-engine/animation-retargeting-in-unreal-engine. The statement that rotation always comes from the animation data, and the translation modes.
- **S4.** Epic Games, "Using Python to Create and Edit IK Rigs in Unreal Engine". https://dev.epicgames.com/documentation/en-us/unreal-engine/using-python-to-create-and-edit-ik-rigs-in-unreal-engine. The arm bone names and the preferred angle (0, 0, 90) on both lower arms.
- **S5.** Epic Games, "Control Rig Full Body IK in Unreal Engine". https://dev.epicgames.com/documentation/en-us/unreal-engine/control-rig-full-body-ik-in-unreal-engine. The knee bending about positive Z.
- **S7.** Epic Games, "Coordinate System and Spaces in Unreal Engine". https://dev.epicgames.com/documentation/en-us/unreal-engine/coordinate-system-and-spaces-in-unreal-engine. Left-handed, Z up.
- **S8.** Epic Games, "Units of Measurement in Unreal Engine". https://dev.epicgames.com/documentation/en-us/unreal-engine/units-of-measurement-in-unreal-engine. The centimetre as the unit.
- **S9.** Epic Games, "Skeleton Editing in Unreal Engine". https://dev.epicgames.com/documentation/unreal-engine/skeleton-editing-in-unreal-engine. X as a bone's usual primary direction.
- **S10.** Epic Games, "MetaHuman Stylized Character Body Rig Editing". https://dev.epicgames.com/documentation/metahuman/metahuman-stylized-character-body-rig-editing. The upper arm twist positions on MetaHumans.
- **S11.** Epic Games, "UE to Rigify" templates `male_mannequin_UE5` and `female_mannequin_UE5`, in the BlenderTools repository at `src/addons/ue2rigify/resources/rig_templates/b4_0/`, commit `470b0218`. https://github.com/poly-hammer/BlenderTools. MIT licence, copyright Epic Games, Inc. All joint positions, the reference pose angles, the mesh's facing and most bone names.
- **S13.** Cosindra, "UE5 Manny Skeleton (Mannequin): Bone List, FBX". https://cosindra.ai/guides/ue5-manny-skeleton. The 89-bone list.
- **S16.** Epic forum, "UE5 Mannequin post processing bone issues". https://forums.unrealengine.com/t/ue5-mannequin-post-processing-bone-issues-be-careful-with-how-you-make-animations/633569. The corrective bones and the blueprint that drives them.
- **S18.** Epic forum, "What is the difference between SKM_Manny and SKM_Manny_Simple?". https://forums.unrealengine.com/t/what-is-the-difference-between-skm-manny-and-skm-manny-simple/2685675. The Simple meshes' smaller bone set.
- **S20.** Epic forum, "Explanation of the mannequin IK bones". https://forums.unrealengine.com/t/explanation-of-the-mannequin-ik-bones/45166. The IK hierarchy and `ik_hand_gun` at the right hand.
- **S21.** Epic forum, "What do the mannequin's IK_foot/Ik_hand bones do?". https://forums.unrealengine.com/t/newbie-question-what-do-the-mannequins-ik-foot-ik-hand-bones-do/1155230. The IK roots at the origin under `root`.
- **S22.** Epic forum, "Modular control rig IK arms break when applied", reply of 14 December 2024. https://forums.unrealengine.com/t/modular-control-rig-ik-arms-break-when-applied/1942303. The arms' primary and secondary axes.
- **S23.** Epic forum, "Compatible Skeletons questions". https://forums.unrealengine.com/t/compatible-skeletons-questions/2657451. The fact that compatibility does not retarget.
- **S24.** Epic forum, "New Skeleton Compatibility feature in UE5". https://forums.unrealengine.com/t/new-skeleton-compatibility-feature-in-ue5-where-is-the-documentation-where-is-the-property/519774. Where the compatibility list lives.
- **S25.** Blender-For-UnrealEngine-Addons wiki, "UE Bone Structure and UE Mannequin". https://github.com/xavier150/Blender-For-UnrealEngine-Addons/wiki/UE-Bone-Structure-and-UE-Mannequin. X along the bone, the mirror rule, and the pelvis, foot and leg axes.
- **S26.** Blender community post BZcbbc, comment of 26 September 2021. https://blender.community/c/rightclickselect/BZcbbc/. The leg axes of the UE4 mannequin.
- **S27.** The research note "layouts.md" in the GitHub repository timas130/kifive. https://github.com/timas130/kifive/blob/main/docs/research/layouts.md. It has no licence, so it was used only as a cross-check and for the spine's second axes, the corrective bones and the twist position of the lower arm.
- **S28.** samchon/automovie, `AutoMovieBodyHelperBone.ts`. https://github.com/samchon/automovie. MIT licence. The twist numbering on MetaHumans.
- **S29.** RoFi13/Valkyrie, `ue_skeleton_names.py`. https://github.com/RoFi13/Valkyrie. The names `weapon_l` and `weapon_r`.
- **S30.** Unreal Rigging Pro documentation. https://superhivemarket.com/products/rig-to-unreal-engine/docs. The names `weapon_l`, `weapon_r`, `interaction` and `center_of_mass`.
- **S32.** Epic forum, "There is any Pose-T for the UE5 Mannequin?". https://forums.unrealengine.com/t/there-is-any-pose-t-for-the-ue5-mannequin/651896. No T-pose ships with the mannequin.
- **S39.** Epic forum, "How can I find the Primary and Secondary axes in the Basic IK function inside a Control Rig properly?". https://forums.unrealengine.com/t/how-can-i-find-the-primary-and-secondary-axes-in-the-basic-ik-function-inside-a-control-rig-properly/979618. The secondary axis pointing toward the bend.

## 11. Facts that are not confirmed

- No source gives the full rest rotation of any mannequin bone. The draft rules in section 5.2 fill the gaps until the Unreal check.
- The axes of the balls, the thumbs, the twist bones, the IK bones, `interaction` and `center_of_mass` are not stated by any source.
- The second axes of the legs, the feet, the hands and the fingers are not stated by any source.
- The axis that curls the fingers is not stated. It is probably Z, like the elbow, but that is a guess.
- Quinn's joint positions come from one source only [S11].
- The twist numbering and positions are confirmed only for `lowerarm_twist_01` [S27].
- The parents of `interaction` and `center_of_mass` come from one source only [S27].
- No source says whether Unreal matches bone names with or without regard to case. The kjk-UE skeleton keeps the exact case.
- The rotation conversion in section 2 has not yet been tested on a real clip. Step B3 tests it.
