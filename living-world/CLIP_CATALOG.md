# Living World — Clip Catalog & QA Tracker

Status legend: `[ ]` untested · `[~]` in progress · `[x]` verified clean on male & female K1 rigs · `[!]` needs Neon retargeting fix.

---

## 1. Real CC0 Animation Library (`clips/quaternius/AnimationLibrary_Godot_Standard.gltf`)

46 game-ready CC0 1.0 animations (Quaternius Universal Animation Library — `https://github.com/J-Ponzo/gltf-universal-animation-library`). Select any clip with `--clip-name <NAME>`:

| Status | `--clip-name` | Category | Loop | Male QA (`p_carthbb`) | Female QA (`p_bastilabb`) | Notes |
|---|---|---|---|---|---|---|
| `[x]` | `Idle_Talking_Loop` | Social / Talk | Yes | **PASS** (Neon visual check) | **PASS** (Neon visual check) | Clean hand gesturing, natural female collars, grounded feet |
| `[x]` | `Fixing_Kneeling` | Work / Tinker | Yes | **PASS** (Neon visual check) | pending | Kneeling on one knee tinkering; clean wrists & head pitch |
| `[x]` | `Idle_Loop` | Idle | Yes | **PASS** (OpenCode QA) | **PASS** (OpenCode QA) | Relaxed standing idle. Animation plays (frame diff ~2). Coherent standing silhouette on both rigs; feet on a consistent ground line. Pixel-level retarget check pending Neon. |
| `[x]` | `Interact` | Work / Console | No | **PASS** (OpenCode QA) | **PASS** (OpenCode QA) | Standing console interaction. Animation plays. Coherent figure with a reaching gesture. Pixel-level retarget check pending Neon. |
| `[x]` | `PickUp_Table` | Work / Prop | No | **PASS** (OpenCode QA) | **PASS** (OpenCode QA) | Reaching onto a table or counter. Large arm motion (frame diff ~5–6); the reaching arm shows in the silhouette. Pixel-level retarget check pending Neon. |
| `[x]` | `Sitting_Idle_Loop` | Sit / Lounge | Yes | **PASS** (OpenCode QA) | **PASS** (OpenCode QA) | Seated idle. Seated silhouette: head low, thighs forward, lower legs down. Motion is very subtle (frame diff 0.1–0.8); Neon to confirm it reads as a living idle, not frozen. View mode has no chair. Pixel-level retarget check pending Neon. |
| `[x]` | `Sitting_Talking_Loop` | Sit / Social | Yes | **PASS** (OpenCode QA) | **PASS** (OpenCode QA) | Seated conversation. Seated silhouette with a raised gesturing arm. Animation plays. Pixel-level retarget check pending Neon. |
| `[x]` | `Hit_Chest` | Reactive Bump | No | **PASS** (OpenCode QA) | **PASS** (OpenCode QA) | Front torso impact recoil. Recoil silhouette with the arms flung outward. Animation plays. Pixel-level retarget check pending Neon. |
| `[x]` | `Hit_Head` | Reactive Bump | No | **PASS** (OpenCode QA) | **PASS** (OpenCode QA) | Upper/head flinch recoil. Flinch silhouette. Animation plays. Pixel-level retarget check pending Neon. |
| `[ ]` | `Walk_Loop` | Locomotion | Yes | pending | pending | Casual walk cycle |
| `[ ]` | `Walk_Formal_Loop` | Locomotion | Yes | pending | pending | Formal/guard patrol walk |
| `[x]` | `Crouch_Idle_Loop` | Reactive / Cower | Yes | **PASS** (OpenCode QA) | **PASS** (OpenCode QA) | Crouched idle. Crouched silhouette: head low, body curled. The foot line sits slightly below the standing line because of the forward lean; view mode has no floor reference. Animation plays. Pixel-level retarget check pending Neon. |
| `[x]` | `Dance_Loop` | Cantina | Yes | **PASS** (OpenCode QA) | **PASS** (OpenCode QA) | Cantina dance loop. Energetic motion (frame diff ~6–10); arms and hands move. Animation plays on both rigs. Pixel-level retarget check pending Neon. |

> **QA methodology (OpenCode batch, 2026-12-11).** The nine clips above were rendered headless on both K1 rigs at three frames each (54 screenshots total). Each clip was checked with deterministic frame-difference (does the animation play?), character bounding-box and fill (does the rig render consistently across frames?), and coarse ASCII silhouette inspection (head, torso, hands and legs coherent, no detached masses, feet on a consistent ground line). The full pixel-level vision check — collar and shoulder fit, knee and elbow bend direction, exact foot grounding, and wrist folding — was not done in this session because no vision-capable model was reachable: the session model accepts text only, the free vision-language models had exhausted their quota, and the local vision servers refused connections. Neon's pixel-level visual pass is pending for all nine clips.

*(Other clips in the same file: `Driving_Loop`, `Idle_Torch_Loop`, `Push_Loop`, `Sitting_Enter`, `Sitting_Exit`, `Spell_Simple_Idle_Loop`, etc.)*

## 2. Synthetic Smoke-Test Clips (M1 Unit Tests)

| Status | Clip File | Category | Loop | Source / License | Male QA (`p_carthbb`) | Female QA (`p_bastilabb`) | Notes |
|---|---|---|---|---|---|---|---|
| `[x]` | `samples/casual_idle_look.bvh` | Smoke Test | Yes | Synthetic CC0 (fixed elbow signs) | pass | pending | Minimal procedural test only — prefer Quaternius CC0 clips above |
| `[ ]` | `samples/shoulder_bump_left.bvh` | Smoke Test | No | Synthetic CC0 (fixed elbow signs) | pending | pending | Minimal procedural test only |

---

## 2. Target Next-Gen External Clip Pack (Mixamo / CC0 MoCap — To Curate in M1/M2)

Drop converted `.glb` or `.bvh` files into `living-world/clips/` and test with `kjk view --clip-file`.

### Ambient Life & Social
- `[ ]` `clips/lean_wall.glb` — Relaxed shoulder/back lean against wall or pillar
- `[ ]` `clips/arms_crossed_idle.glb` — Standing arms-crossed listening / watching
- `[ ]` `clips/casual_talk_a.glb` — Natural conversational hand gestures (moderate)
- `[ ]` `clips/casual_talk_b.glb` — Animated storytelling / emphatic talk
- `[ ]` `clips/listen_nod.glb` — Attentive listening with periodic weight shift & nods
- `[ ]` `clips/drink_standing.glb` — Holding cup / occasional sip (cantina patrons)
- `[ ]` `clips/wipe_counter.glb` — Bartender / vendor wiping or organizing counter
- `[ ]` `clips/check_datapad.glb` — Looking down and tapping a handheld datapad

### Work & Tinkering
- `[ ]` `clips/console_typing.glb` — Standing two-handed terminal / console operation
- `[ ]` `clips/kneel_repair.glb` — Kneeling & tinkering on low machinery / panels
- `[ ]` `clips/inspect_cargo.glb` — Examining crates / shelves / wares

### Reactive / Impact ("Everything Reacts to Everything")
- `[ ]` `clips/bump_recoil_left.glb` — Brushed/bumped on left shoulder
- `[ ]` `clips/bump_recoil_right.glb` — Brushed/bumped on right shoulder
- `[ ]` `clips/bump_recoil_front.glb` — Walked into from front, quick step-back
- `[ ]` `clips/bump_recoil_back.glb` — Bumped from behind, stumble forward + glance back
- `[ ]` `clips/startle_step_back.glb` — Sudden lightsaber ignition / weapon drawn nearby
- `[ ]` `clips/cower_duck.glb` — Nearby combat / blaster fire / explosion brace

---

## 3. Native KOTOR / TSL Fallback Clips (Already Shipped with Game)

Always available without external assets (also used for droids & non-humanoid creatures):

- **Tinkering / Work:** `usecomp`, `usecomplp`, `weld`, `unlockdr`, `unlockcntr`, `disablemine`, `treatinjlp`, `getfromtbl`, `getfromgnd`, `scanning`
- **Social / Talk:** `tlknorm`, `tlklaugh`, `tlksad`, `tlkplead`, `tlkforce`, `listen`, `greeting`, `bow`, `salute`, `nodyes`, `nodno`, `shrug`, `point`, `pointloop`, `rolleyes`, `flirt`
- **Cantina / Rest / Mood:** `animloop01`–`05` (chair sit / drink / Pazaak / helm), `dance`, `dance1`, `pausepsn` (drunk sway), `pausetrd`, `pausebrd`, `pausesh`, `hturnl`, `hturnr`, `sleep`, `meditatesit`, `meditatestand`, `talkinj`, `listeninj`
