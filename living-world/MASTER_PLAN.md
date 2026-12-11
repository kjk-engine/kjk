# Living World & Reactive Animation Overhaul — Master Plan

> **Branch:** `feat/living-world`
> **Coordination:** Frontier (Neon) builds core engine tech, retargeting math, validators, and playbooks; OpenCode + local multimodal model (Windows 16 GB VRAM) executes wide module choreography, deterministic validation, and Vision QA via Markdown files in this folder.

---

## Core Invariants

1. **View-Only & Co-op Deterministic:** All ambient choreography, reactive bumps, head look-at, and shockwave flinches run strictly in the presentation layer (`crates/game`). Never mutate sim positions, AI, collision, or script state. Ambient timing is seeded deterministically from `(area_id, npc_id, sim_tick)`.
2. **Instant Yield:** The moment an NPC enters combat, dialogue, cutscene, movement, or a scripted `ActionPlayAnimation` (`Acting`), Living World animations blend out over ~0.25s and yield completely.
3. **Never Clobber Scripted NPCs:** NPCs whose spawn/heartbeat `.ncs` scripts already drive `ActionPlayAnimation` or `WalkWayPoints` default to `do_not_touch` unless explicitly reviewed.
4. **Hybrid Packaging:**
   - **Engine capability** (retargeted external clip playback, bump/look-at/shockwave reactions, Ambient Director) lives in `crates/game` and is inert unless a Living World pack is enabled.
   - **Content pack** (`living-world/` choreography JSONs + retargeted clips) ships as an opt-in, toggleable pack.

---

## Milestones

| Milestone | Owner | Goal | Status |
|---|---|---|---|
| **M1: Retargeter & Clip Gallery** | Neon | Pure-Rust `.bvh` & `.glb`/`.gltf` → KOTOR humanoid (`AnimationIr`) retargeter in `crates/game/src/ext_anim/`, wired into `kjk view --clip-file --head` for live & headless visual checks | **Prototype Ready** |
| **M2: Reactive World + Ambient Director Slice** | Neon | View-side bump recoil (using `ragdoll` capsules), procedural head look-at, saber/combat startle, and Ambient Director tested in Taris Cantina (`tar_m02af`) | **Next** |
| **M3: Scene Dumper + Validator + Pilot Pack** | Neon | `kjk living-world dump` (`fmt_odyssey` + `script_ncs` script safety scanner + Vision QA camera shots) and `kjk living-world validate` CLI | **Done** |
| **M4: OpenCode Multimodal Pilot (3–5 Modules)** | OpenCode → Neon verifies | Run local model on `tar_m02af`, `tar_m03aa`, `danm13` with Vision QA screenshots; Neon audits & tunes rules | Pending |
| **M5: Full K1 + TSL Overnight Scale-Up** | OpenCode → Neon verifies | Process all ~100+ K1/TSL modules in batches via `QUEUE.md` | Pending |

---

## Workspace Map

- `MASTER_PLAN.md` — This file (architecture, invariants, milestones).
- `PLAYBOOK.md` — Exact SOP for OpenCode + local multimodal model.
- `CLIP_CATALOG.md` — Native KOTOR clips + retargeted Mixamo/CC0 clip catalog & QA status.
- `QUEUE.md` — Master module checklist (`[ ]`, `[~]`, `[x]`, `[!needs-neon-review]`).
- `VERIFICATION_LOG.md` — Neon's batch audit findings & playbook updates.
- `samples/` — Prototype `.bvh` / `.glb` clips for testing M1 retargeting.
- `modules/<module>/` — Per-module `scene_cards.md`, `choreography.json`, `screenshots/`, and `PROGRESS.md`.
