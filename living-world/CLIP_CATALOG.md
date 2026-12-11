# Living World — Clip Catalog & QA Tracker

Status legend: `[ ]` untested · `[~]` in progress · `[x]` verified clean on male & female K1 rigs · `[!]` needs Neon retargeting fix.

---

## 1. Real CC0 Animation Library (`clips/quaternius/AnimationLibrary_Godot_Standard.gltf`)

46 game-ready CC0 1.0 animations (Quaternius Universal Animation Library — `https://github.com/J-Ponzo/gltf-universal-animation-library`). Select any clip with `--clip-name <NAME>`:

| Status | `--clip-name` | Category | Loop | Male QA (`p_carthbb`) | Female QA (`p_bastilabb`) | Notes |
|---|---|---|---|---|---|---|
| `[x]` | `Idle_Talking_Loop` | Social / Talk | Yes | **PASS** (Neon visual check) | **PASS** (Neon visual check) | Clean hand gesturing, natural female collars, grounded feet |
| `[x]` | `Fixing_Kneeling` | Work / Tinker | Yes | **PASS** (Neon visual check) | pending | Kneeling on one knee tinkering; clean wrists & head pitch |
| `[ ]` | `Idle_Loop` | Idle | Yes | pending | pending | Relaxed standing idle |
| `[ ]` | `Interact` | Work / Console | No | pending | pending | Standing panel/console interaction |
| `[ ]` | `PickUp_Table` | Work / Prop | No | pending | pending | Reaching onto table/counter |
| `[ ]` | `Sitting_Idle_Loop` | Sit / Lounge | Yes | pending | pending | Seated idle |
| `[ ]` | `Sitting_Talking_Loop` | Sit / Social | Yes | pending | pending | Seated conversation gesturing |
| `[ ]` | `Hit_Chest` | Reactive Bump | No | pending | pending | Front torso impact recoil |
| `[ ]` | `Hit_Head` | Reactive Bump | No | pending | pending | Upper/head flinch recoil |
| `[ ]` | `Walk_Loop` | Locomotion | Yes | pending | pending | Casual walk cycle |
| `[ ]` | `Walk_Formal_Loop` | Locomotion | Yes | pending | pending | Formal/guard patrol walk |
| `[ ]` | `Crouch_Idle_Loop` | Reactive / Cower | Yes | pending | pending | Crouched idle / nearby-combat brace |
| `[ ]` | `Dance_Loop` | Cantina | Yes | pending | pending | Cantina dance loop |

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
