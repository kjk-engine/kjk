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

## Workflow B — Module Choreography & Vision QA (Ready Now!)

### Step 0 — Dump Scene Cards on the Windows Machine (Once per Batch or All Modules)

```powershell
# Dump the 3 pilot modules first:
cargo run -p launcher -- living-world dump k1 tar_m02ae --out living-world/modules
cargo run -p launcher -- living-world dump k1 tar_m03aa --out living-world/modules
cargo run -p launcher -- living-world dump k1 danm13 --out living-world/modules

# Or dump every module in KOTOR 1 / TSL:
cargo run -p launcher -- living-world dump k1 --out living-world/modules
cargo run -p launcher -- living-world dump tsl --out living-world/modules
```

Each module folder gets `scene_dump.json`, `scene_cards.md`, and `choreography.template.json` (with exact `npc_id`s and safety locks pre-populated).

### Step 1–9 — Per-Module Loop (Repeat for Every `[ ]` Module in `QUEUE.md`)

1. Claim the module in `QUEUE.md` (`[ ]` → `[~]`).
2. Copy `living-world/modules/<module>/choreography.template.json` to `living-world/modules/<module>/choreography.json`.
3. Read `living-world/modules/<module>/scene_cards.md` **one room at a time**.
4. For each `[ELIGIBLE]` NPC, assign a preset from `BehaviorPreset` (`casual_idle_variety`, `pair_conversation`, `trio_huddle`, `work_console`, `tinker_repair`, `inspect_prop`, `merchant_attend`, `guard_watch`, `cantina_patron`, `sit_relax`, `meditate`, `injured_or_exhausted`, or `do_not_touch`), plus `tone` (`casual`, `lively`, `tense`, `subdued`, `drunk`, `focused`), `partner_ids`, `target_placeable_id`, `confidence`, and a 1-sentence `rationale`. Leave `[LOCK:*]` NPCs as `do_not_touch`.
5. Run the deterministic validator CLI:
   ```powershell
   cargo run -p launcher -- living-world validate living-world/modules/<module>
   ```
   Fix every `[ERROR]` (and resolve any `[WARN]` crowd-uniformity issues) until it prints `OK` (max 3 retries; if blocked, mark `[!]` in `QUEUE.md`).
6. Run the pre-computed `Vision QA Capture` command listed at the top of `scene_cards.md` to render room screenshots on your Windows GPU.
7. Visually inspect the rendered PNGs for backwards facing, clipping into furniture/walls, cloned neighbor poses, or tone mismatches.
8. Write `living-world/modules/<module>/PROGRESS.md` with:
   - Summary table (total NPCs, assigned, `do_not_touch`, pairs/trios formed)
   - Visual QA notes (with screenshot filenames)
   - `## Flagged for Neon` (any ambiguous or broken cases)
9. Mark the module `[x]` (or `[!]`) in `QUEUE.md`, commit your changes, and move to the next `[ ]` module.
