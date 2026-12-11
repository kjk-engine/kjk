# Living World — Clip Catalog & QA Tracker

Status legend: `[ ]` untested · `[~]` in progress · `[x]` verified clean on male & female K1 rigs · `[!]` needs Neon retargeting fix.

---

## 1. Prototype External Clips (M1 — `.bvh` / `.glb` / `.gltf`)

| Status | Clip File | Category | Loop | Source / License | Male QA (`p_carthbb`) | Female QA (`p_bastilabb`) | Notes |
|---|---|---|---|---|---|---|---|
| `[ ]` | `samples/casual_idle_look.bvh` | Idle / Look | Yes | Synthetic CC0 (Neon M1 test) | pending | pending | Weight shift + left/right head look + relaxed arm sway |
| `[ ]` | `samples/shoulder_bump_left.bvh` | Reactive Bump | No | Synthetic CC0 (Neon M1 test) | pending | pending | Left-shoulder impact recoil, torso twist, step-right recovery |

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
