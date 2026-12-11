# OpenCode Playbook — Living World Execution SOP

> **Audience:** OpenCode running the local multimodal model on the Windows 16 GB VRAM machine.
> **Goal:** Execute bounded, high-volume tasks cleanly, verify every output with deterministic tools + vision inspection, and leave clear Markdown logs for Neon to audit.

---

## Golden Rules

1. **Keep context small:** Process **one clip** or **one room/module** at a time. Never load more than one module's scene cards into a single turn.
2. **Never edit engine Rust code (`crates/`)** unless a task explicitly says so. If you hit a retargeting twist, missing bone, or engine bug, document it under `## Flagged for Neon` in `PROGRESS.md` with the exact screenshot path and move on.
3. **Never invent IDs or clip names:** Only use NPC IDs, placeable IDs, and clip/preset names present in `scene_cards.md` and `CLIP_CATALOG.md`.
4. **Always run deterministic validation before marking anything done.**
5. **Respect script-flagged NPCs:** Any NPC marked `script_animated: true` or `hostile: true` must be set to `do_not_touch` unless explicitly whitelisted.

---

## Workflow A — M1 Clip Retargeting Visual QA (Available Now!)

Whenever Neon adds new `.bvh` / `.glb` / `.gltf` clips to `living-world/samples/` or `living-world/clips/`:

1. Pick an unchecked clip from `CLIP_CATALOG.md`.
2. Render headless screenshots on **both** a K1 male (`p_carthbb` + `p_carthh`) and a K1 female (`p_bastilabb` + `p_bastilah`) body at multiple frames:
   ```powershell
   kjk view k1 p_carthbb --head p_carthh --clip-file living-world/samples/<clip>.bvh --headless --cmds "wait 5f; screenshot <clip>_male_01; wait 30f; screenshot <clip>_male_02; wait 30f; screenshot <clip>_male_03; quit"
   kjk view k1 p_bastilabb --head p_bastilah --clip-file living-world/samples/<clip>.bvh --headless --cmds "wait 5f; screenshot <clip>_female_01; wait 30f; screenshot <clip>_female_02; wait 30f; screenshot <clip>_female_03; quit"
   ```
3. Inspect the rendered PNGs using your **vision** capability. Check specifically for:
   - **Shoulders / collars:** Are female shoulders lifted into the neck or hunched unnaturally?
   - **Knees / elbows:** Any backwards bend or extreme limb twist?
   - **Feet:** Floating above the floor or sunk below the ankles?
   - **Head / neck:** Head detached, twisted 180°, or frozen stiff while torso moves?
   - **Hands / wrists:** Folded inward or clipping through the thighs/chest?
4. Record your pass/fail verdict, screenshot paths, and concrete observations in `CLIP_CATALOG.md` (mark `[x]` if clean, or `[!needs-neon-review]` with exact defect notes).

---

## Workflow B — Module Choreography & Vision QA (Unlocks at M3)

For each unchecked `[ ]` module in `QUEUE.md`:

1. Claim the module in `QUEUE.md` (`[ ]` → `[~]`).
2. Read `living-world/modules/<module>/scene_cards.md` room by room.
3. For each NPC, infer their role & context from: area name, NPC name/appearance, opening `.dlg` lines, nearby placeables (within 4m), and nearby NPCs (within 3.5m).
4. Write `living-world/modules/<module>/choreography.json` using only approved presets from `CLIP_CATALOG.md`.
5. Run the deterministic validator CLI. If it fails, fix the reported errors and re-run (max 3 retries; if still failing, mark `[!needs-neon-review]`).
6. Render room screenshots via `kjk module k1 <module> --headless --cmds ...` into `living-world/modules/<module>/screenshots/`.
7. Visually inspect each screenshot for:
   - Backwards facing away from props or conversation partners
   - Visible limb/body clipping into furniture, consoles, or walls
   - Cloned crowd poses (3+ adjacent NPCs doing the exact same motion)
   - Tone mismatch (e.g., wounded/prisoner NPC looking cheerful)
8. Write `living-world/modules/<module>/PROGRESS.md` with:
   - Summary table (total NPCs, assigned, `do_not_touch`, pairs formed)
   - Visual QA notes (with relative screenshot links)
   - `## Flagged for Neon` (any ambiguous or broken cases)
9. Mark the module `[x]` (or `[!needs-neon-review]`) in `QUEUE.md`, commit your changes, and move to the next `[ ]` module.
