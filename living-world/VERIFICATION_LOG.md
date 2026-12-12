# Neon Verification Log

Audit trail of Neon's reviews of OpenCode batches, retargeting QA findings, and Playbook adjustments.

---

## 2026-12-12 — Batch 3 Full KOTOR II (TSL) Sweep Verified (Qwen 4 Commits `a197aa042..91b80e980`)

### Verdict: **APPROVED** (136/136 K1 + TSL modules valid, 0 errors, 0 warnings)

- **Coverage & validation against local K1 + TSL installs:**
  - `kjk living-world dump tsl --out living-world/modules`: all TSL modules dumped cleanly, 0 failed.
  - `kjk living-world validate living-world/modules`: **136 valid, 0 failed, 0 warnings** (84 K1 + 52 TSL = **100% of playable K1 & TSL modules with eligible humanoid NPCs**, 0 missed).
  - **Batch 3 TSL totals:** 1,483 NPC assignments (**718 active**, **765 `do_not_touch`**), including 37 `pair_conversation` pairs (74 NPCs), 12 `trio_huddle` trios (36 NPCs), 448 `guard_watch`, 54 `casual_idle_variety`, 42 `cantina_patron`, 20 `merchant_attend`, 16 `injured_or_exhausted`, 10 `meditate`, 9 `work_console`, 5 `inspect_prop`, 3 `sit_relax`, 1 `tinker_repair`.
  - **Combined K1 + TSL totals:** **136 modules**, **2,970 NPC assignments** (**1,201 active**, **1,769 `do_not_touch`**).
- **Spot-check & judgment-call highlights:**
  - Spot-checked `304nar` (Nar Shaddaa — Jekk'Jekk Tarr): strong contextual reads (Gand `trio_huddle`, tense Aqualish/Twi'lek `pair_conversation`, Twi'lek spa attendants on `merchant_attend` with varied tones).
  - Correctly left deactivated droids/corpses (`106per`, `152har`, `209tel`, `232tel`) and mobile non-humanoids (`204tel`) as `do_not_touch` even when tagged `[ELIGIBLE]`.
  - Honestly flagged subtle edge cases for future visual review (`154har` Darth Sion `{cut scene}`, `222tel` bridge officers in room-geometry chairs, `261tel` Bao-Dur `{Fake}`, `262tel` Handmaiden Sisters).
- **Next:** Both KOTOR 1 and KOTOR II choreography sweeps are 100% complete! Next major focus is on Neon's engine side: wiring verified CC0/Mixamo retargeted clips + upper-body blending into the M2 Director, and optionally smoothing/replacing Bioware's `k_ptar_ambcom_sp` random-flipping ambient scripts.

---

## 2026-12-11 — Batch 2 Full KOTOR 1 Sweep Verified (Qwen 4 Commits `f204ab254..ecac46878`)

### Verdict: **APPROVED** (84/84 K1 modules valid, 0 errors, 0 warnings)

- **Coverage & validation against local K1 install:**
  - `kjk living-world dump k1 --out living-world/modules`: 117 K1 modules dumped, 0 failed.
  - `kjk living-world validate living-world/modules`: **84 valid, 0 failed, 0 warnings** (3 pilot + 81 Batch 2 modules; **100% of K1 modules with eligible NPCs**).
  - `cargo xtask publish-check`: **2,862 files in index, 0 findings** (zero copyrighted game text or ignored dumps committed).
  - **Totals:** 1,487 NPC assignments (**483 active**, **1,004 `do_not_touch`**), including 31 `pair_conversation` pairs (62 NPCs), 6 `trio_huddle` trios (18 NPCs), 212 `guard_watch`, 107 `casual_idle_variety`, 28 `merchant_attend`, 19 `cantina_patron`, 12 `meditate`, 10 `inspect_prop`, 9 `work_console`, 5 `injured_or_exhausted`, 1 `sit_relax`.
- **Spot-check & judgment-call highlights:**
  - Spot-checked `tat_m17aa` (Anchorhead): strong contextual reads (Sharina Fizark `injured_or_exhausted`, Gate Guard Billan `guard_watch`, Duros/tradesman & Czerka officer/tradesman reciprocal pairs, scripted mechanic left `do_not_touch`).
  - Correctly overrode `[ELIGIBLE]` on humanoid corpses (`danm14ae`, `danm15`, `manm28aa`) and left them `do_not_touch`.
  - Honestly flagged subtle edge cases for Neon's future visual pass: stationary non-humanoid shopkeepers/judges given `casual_idle_variety` (`kas_m22aa`, `manm26aa`, `manm26ab`), astromech tagged humanoid (`korr_m33ab`), posed duel standoff (`end_m01aa`), and Darth Malak (`sta_m45aa`/`ab`/`ac`).
  - Note: 14 `stunt_*` cutscene modules were included; safe because `Director` yields instantly during cutscenes/dialogue, though TSL Batch 3 can skip `stunt_*` if desired to focus purely on playable areas.
- **Next:** Ready for **Batch 3 (KOTOR II / TSL full sweep)** on Qwen 4 while Neon wires verified CC0 retargeted clips + upper-body blending into the M2 Director.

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
