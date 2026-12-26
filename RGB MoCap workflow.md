# RGB MoCap Capture & Retargeting Guide

### 1. Hardware Strategy: Use Only the iPhone (Skip Dual-Phone / MAMMA)

- **Use the later iPhone, skip the Android phone.** A single clean iPhone clip solved with **FlowHMR** will beat a dual-phone **MAMMA** capture in a home room (and avoids MAMMA's ~30-minute solves, mismatched lenses/frame rates, and small-room calibration issues).
- **Use your RTX 4070 Ti SUPER (16 GB VRAM) at full quality:** You have enough VRAM to run **FlowHMR** with **Finger refinement ON** without needing Low Memory mode.

---

### 2. No-Tripod Rock-Solid Mounting (Crucial for Clean Foot Locks)

RGB MoCap's **`Static camera: ON`** + **`Flat ground`** + **`Foot locks`** pipeline is what eliminates sliding feet and drifting roots—it only works if the phone does not move a single millimeter during the take.

- **DIY mount:** Stack heavy books on a table, counter, or chair back until the lens sits at **waist-to-chest height (~1.0–1.2 m)**, then wedge the iPhone upright between two heavy books or lean it firmly against a heavy mug/bookend with a small folded cloth or rubber band underneath so it can't slip.
- **Keep the phone level** (parallel to the floor, not tilted steeply down or up). A level horizon gives the **Flat ground** solver a much cleaner floor plane.
- **Hands-free start/stop:** Use the **3s/10s timer** or **"Hey Siri, start recording"** (or trim the first/last few seconds of walking to the phone before opening the video in RGB MoCap).

---

### 3. iPhone Camera Settings

Set these once before filming so the neural pose solver gets clean, distortion-free frames:

| Setting | Recommended Value | Why |
| --- | --- | --- |
| **Lens** | **1x main camera** (never 0.5x ultrawide) | Ultrawide barrel distortion warps leg lengths and breaks flat-ground foot contact. |
| **Resolution / FPS** | **1080p @ 60 fps** | 60 fps sharply freezes fast hands/combat swings and gives exact foot-plant frames; 4K adds decode overhead without helping the pose estimator. |
| **Exposure / Focus** | **Tap & hold → `AE/AF LOCK`** | Prevents exposure pumping or focus hunting as you move across the room. |
| **Modes to turn OFF** | **HDR Video, Cinematic, Action Mode, Auto-FPS** | Keep standard SDR H.264/HEVC with locked 60 fps timing; stabilization crops/warps the camera frame and tricks `Static camera: ON`. |
| **Orientation** | **Landscape** for locomotion/combat; **Portrait** for stationary dialogue/idle | Landscape gives lateral room to walk/swing; Portrait maximizes pixel resolution on fingers/torso when standing in place. |

---

### 4. Room, Lighting, Clothing & Framing Checklist

These free setup choices have a bigger impact on final quality than any software tweak:

1. **Full body + 15% safety margin:** Stand back far enough that your **head and feet stay completely inside the frame** even with arms raised or stepping forward. Never clip your feet at the bottom edge.
2. **Stand at a 20°–35° three-quarter angle** (not dead-on 0° or flat 90° profile) for actions with forward/back depth (walking, punches, weapon swings, pointing). Monocular 3D solvers estimate depth much more accurately at 3/4 view and suffer far fewer arm/leg occlusions.
3. **Bright, even light — no window behind you:** More light lets the iPhone run a faster shutter speed (less motion blur on hands). Avoid bright windows behind you (backlit silhouettes confuse left vs. right limbs).
4. **High-contrast, fitted clothes:**
   - Wear **fitted** sleeves and pants (no baggy hoodies, robes, or loose sweatpants that hide elbows, knees, and hips).
   - Contrast your shirt, pants, and socks/shoes against the wall and floor (e.g., dark pants against a light wall/floor; don't wear black pants in front of a dark couch).
   - Keep wrists/hands bare for cleaner finger tracking.
5. **Uncluttered floor & no mirrors/TVs:** Clear chairs/tables between you and the phone so your feet and floor stay unobstructed, and keep mirrors or active TV screens out of frame (they confuse **Find Person**).
6. **Clean take discipline:**
   - Start with **1–2 seconds standing still in a neutral A-pose/T-pose**, perform the move clearly, and pause 1 second at the end.
   - Keep takes **5–20 seconds** each, **one continuous shot with zero hard cuts**.

---

### 5. Recommended RGB MoCap Settings

1. Trim the walk-to/from-phone ends of your iPhone clip first, then drop the clean clip into RGB MoCap.
2. Click **Find Person**.
3. Pick the solver:
   - **FlowHMR** *(default for ~90% of clips)*: Best human weight, natural motion, and best hand depth/fingers (idles, dialogue gestures, walks, stances, combat).
   - **ExMR**: Fast previews, or very whippy arm/sword swings if FlowHMR softens fast motion.
   - **GVHMR**: Only for airborne/acrobatic moves (flips, diving rolls, big jumps)—strictly single-cut clips.
4. Capture options:
   - **Static camera:** `ON`
   - **Smooth motion:** `ON`
   - **Motion correction:** **`Flat ground`** + **`Foot locks: ON`**
   - **Finger refinement:** `ON` (with FlowHMR)
   - **Track face:** `OFF` for body clips *(see MetaHuman/KOTOR note below)*
5. Click **Reconstruct 3D**, then **manually inspect and trim the orange/green foot-lock spans** in the timeline on every planted-foot phase before exporting. This 60-second step is what separates "AI mocap" from game-ready animation.

---

### 6. Exporting Once → Retargeting to All Three Targets

Export **two clean outputs** from each finished take (takes ~10 seconds):

- **Export A (for Blender → MakeHuman/MPFB2 & KOTOR/`kjk`):** Raw RGB MoCap skeleton **FBX** (or `.blend`).
- **Export B (for Unreal → MetaHuman):** Retarget inside RGB MoCap to **Mixamo Y Bot (T-pose FBX with skin)** → **Export character** as **FBX** with **Include the character mesh** ON and **Rest Pose = T-pose** (matching the Y Bot you downloaded).

#### A. MakeHuman / MPFB2 (Blender)

1. Load your MPFB2 character (with `game_engine_with_breast` or your chosen rig) in Blender.
2. Import **Export A** (the RGB MoCap skeleton FBX).
3. Use **Bulletproof Retarget** (`N`-panel → set **Source** = RGB MoCap skeleton, **Target** = MPFB2 armature → **Retarget Animation**).
4. Bake keys to 30 fps (or 60 fps for cinematics) and do any quick hand/shoulder offset touch-up on an additive NLA layer.

#### B. Original KOTOR Models & Our `kjk` MPFB2 Characters

Because our MPFB2 characters share KOTOR's exact supermodel skeleton (`s_male02` / `s_female03` / `p_carthbb` / `p_bastilabb`), **one retarget onto a KOTOR supermodel drives both original KOTOR characters and our MPFB2 characters**:

1. Unpack a KOTOR supermodel to `.glb`: `kjk mdl unpack s_male02.mdl --out <dir>` (or `s_female03.mdl`) and import it into Blender.
2. Retarget **Export A** onto that unpacked KOTOR armature with **Bulletproof Retarget** (mapping pelvis, spine, clavicles/arms/20 digits, legs/feet).
3. **Two critical KOTOR rules before baking:**
   - **Keep translation keyframes ONLY on the pelvis/root driver (`torso_g` / `pelvis_g`); keep all other joints rotation-only.** That preserves KOTOR's `anim_scale` so one clip works cleanly on tall, short, male, and female skeletons without stretching limbs.
   - **Bake at 30 fps** with feet grounded at `Z = 0` (Blender) / `Y = 0` (glTF), and for loops (`walk`, `run`, `pause1`), match the first and last frames cleanly.
4. Export back to `.glb`, pack with `kjk mdl pack --preserve-skeleton`, and preview live in `kjk-studio --watch`.

#### C. MetaHuman (Unreal Engine 5)

1. Import **Export B** (the Mixamo Y Bot FBX with mesh included) into Unreal Engine 5.
2. Use UE5's built-in **IK Rig + IK Retargeter** (`Mixamo` → `MetaHuman` / `SK_Mannequin` → `MetaHuman_Base_Skeleton`) so Unreal automatically handles MetaHuman's bone proportions, forearm/thigh twist bones, and IK foot locking.
3. **Facial animation bonus for MetaHuman:** Skip RGB MoCap's `Track face` for MetaHumans—your later iPhone has TrueDepth/ARKit, so Unreal's free **Live Link Face** app captures far cleaner 52-blendshape MetaHuman facial performances that you can layer directly onto your RGB MoCap body animation. *(For KOTOR/`kjk`, our engine's `.lip` speech coarticulation + eyelid rig handles facial talk/blinks automatically on top of body clips.)*
