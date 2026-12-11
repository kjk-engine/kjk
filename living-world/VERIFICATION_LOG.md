# Neon Verification Log

Audit trail of Neon's reviews of OpenCode batches, retargeting QA findings, and Playbook adjustments.

---

## 2026-12-11 — Pilot Batch 1 Verified (Qwen 4 Commits `b28a9a052..0f0e4ce07`)

### Verdict: **APPROVED** (3/3 modules valid, 0 errors, 0 warnings)

- **Deterministic validation against local K1 install:**
  - `OK tar_m02ae (40 assignments, 0 warnings)` — 13 active, 27 safety-locked, 2 reciprocal pairs (`c14↔c21`, `c23↔c24`), good tone diversity across cantina patrons.
  - `OK tar_m03aa (19 assignments, 0 warnings)` — 3 active (`c00` Sith checkpoint guard, `c14`/`c15` Black Vulkars with distinct `tense`/`casual` tones), 11 safety-locked + 5 turrets cleanly left `do_not_touch`.
  - `OK danm13 (22 assignments, 0 warnings)` — 8 active (`c03` Dorak ↔ `c13` Vandar consultation pair, `c01`/`c14`/`c21` meditating Jedi, `c02`/`c09` shopkeepers, `c16` Sol'aa), 9 safety-locked + 5 droids cleanly left `do_not_touch`.
- **Honest QA discipline:** OpenCode correctly flagged that its session was text-only (no vision endpoint reachable) rather than faking pixel-level sign-off, while still running headless renders + frame-diff/silhouette checks.
- **Neon pixel-level visual QA spot-check (Quaternius CC0 clips):**
  - `Idle_Loop` (`p_carthbb`): **PASS** — clean arms/wrists/boots (wide athletic stance baked into Quaternius mannequin; best used as upper-body gesture source or Mixamo replacement).
  - `Interact` (`p_carthbb`): **PASS** — clean left-hand console reach, zero wrist twist.
  - `Hit_Chest` (`p_carthbb`): **PASS** — crisp torso/head impact recoil, great candidate for hard sprint-bump / shockwave reactions.
  - `Sitting_Talking_Loop` (`p_bastilabb`): **PASS** — clean seated posture, natural female collars and hand gestures.
- **Next:** Ready to scale Qwen 4 to the full KOTOR 1 module batch (`living-world dump k1 --out living-world/modules`) while Neon wires external retargeted clips (`Hit_Chest`, `Interact`, `Sitting_Talking_Loop`, etc.) into the M2 Director!

---

## 2026-12-11 — Workspace Initialized (M1 Kickoff)

- Created `feat/living-world` branch off `origin/main`.
- Scaffolded `living-world/` Markdown coordination workspace (`MASTER_PLAN.md`, `PLAYBOOK.md`, `CLIP_CATALOG.md`, `QUEUE.md`).
- Next: Building pure-Rust `.bvh` & `.glb`/`.gltf` → KOTOR humanoid retargeter (`crates/game/src/ext_anim/`) and wiring `--clip-file` + `--head` into `kjk view`.
