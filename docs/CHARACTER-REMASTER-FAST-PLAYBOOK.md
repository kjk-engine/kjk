# Fast-Track Character Remaster Playbook (v4)

> **Purpose:** Streamlined, parallelized, low-token playbook for remastering any KOTOR 1 or KOTOR 2 character (or authoring modular armor, headgear, and weapons on canonical mannequins) in `kjk` to AAA next-gen quality in **~2–4 hours of active wall time** (down from 40+ hours on Bastila).
>
> **Token guardrail:** Do **NOT** read the 261 KB historical Bastila log (`CHARACTER-REMASTER.md`) or giant legacy scripts (`head_hair.py` 238 KB, `head_game_mesh.py` 157 KB) into context. Use `--help` or targeted `grep` by step label only if blocked.

---

## 1. Honest Tool Stack & Scope

| Layer | Real Tool | Exact Scope & Caveats |
|---|---|---|
| **Archive extraction** | `tools/character_remaster/extract.py` | Reads K1/TSL install read-only via `--k1 <dir> --out <dir> --model <m> ... --texture <t> ...`. Always pass `--model` explicitly (including cutscene body + supermodel chain) and `--texture`—otherwise it silently defaults to Bastila. |
| **Model, mannequin & texture compilation** | **`kjk mdl` (`unpack`, `pack`, `check`, `tex`, `mannequin`)** | Rust-native `.glb ↔ .mdl/.mdx/.tpc` compiler (**zero KotorBlender** for compile/validate/tex). `< 50 ms` model compile (`< 500 ms` with 4K TPC encoding), MikkTSpace tangents, `O(N)` adjacency, `--preserve-skeleton`, declarative `[[meshes]].reparent`, world-space curved-rim dangly baking, strict contract checking, atomic `.mdx`-before-`.mdl` writes, and **`kjk mdl mannequin <k1\|tsl> <female\|male> --out <dir>`** for unpacking canonical stock body + head `.glb` + `.kjkmdl.toml` + reference `.mdl`/`.mdx` kits. |
| **DCC / Blender 5.2** | `run_blender.py` + native `.glb` | Sculpt alignment, 4K Cycles baking, topology fitting, hair cards. **Note on KotorBlender:** `kjk mdl` removes KotorBlender from the compile/pack/tex loop, but legacy scripts (`pose_guides.py`, `game_cutscene.py`) still import original `.mdl` + textures via KotorBlender until ported (because `kjk mdl unpack` writes material names, not embedded PNGs). |
| **2D Concepts & Masks** | **GPT Image** / **Gemini Nano Banana 3** | 2000×2000 flat shadowless RGBA sheets + nearest-neighbor material label masks + photoreal face/hairline target. |
| **High-Res 3D Sculpt** | `tools/character_remaster/meshy_run.py` | **`meshy-7.5` `--geometry 4k`**: body with 4K PBR (`--texture 4k`), bald head with **`--no-texture`** when wrapping head topology (saves credits & time). `image_enhancement: false`, `pose_mode` unset, `should_remesh: false`. |
| **Live Character Preview & Asset Hot-Reload** | **`kjk-studio character <k1\|tsl> ... --watch`** | Persistent GUI or `--headless --viewer` (`KJK_EDITOR_LINK`) character stage with **4-tier live asset hot-reload** (measured on a 111,475-tri Bastila HD + 10 × 4K PBR maps: Tier 0 `models/*.toml` **~1.5 ms**, Tier 1 4K `.tpc` **~11–20 ms**, Tier 2 head-only `.mdl/.mdx` **~38 ms**, Tier 2 body/character **~44 ms**). Includes calibrated 3-point neutral studio stage + real KOTOR/TSL module stages (`--stage`), `Female`/`Male` mannequins (`--mannequin`), live equipment/hook swapping, side-by-side vanilla compare (`character compare on`), Enhanced & Classic lighting, 11 camera presets, supermodel clip browser, `.lip`/`.wav` speech coarticulation, physics impulses (`spin`/`hop`/`shake`) + wind, live skinned wireframe, x-ray bones/hooks, dangly heatmap, and PBR channel views. |
| **Shader Live-Reload** | **`cargo studio-dev` (`kjk-studio`)** | Live-reloads **WESL shaders (`crates/game_render/src/odyssey*.wesl`) and `lookdev.toml`** alongside asset `--watch`. Use release builds for final captures and timings. |
| **Final Gameplay / Motion QA** | **`kjk --profile <toml> play --headless`** | Final multi-room locomotion, cutscene cloth particle checks, and 3-party-member release frame-time verification (run N headless instances in parallel with isolated `KJK_HOME`). Use `kjk-studio character --watch` for all iterative lookdev, texture, mesh, close-up, and on-the-spot physics/speech checks. |

---

## 2. Hard Engine & Asset Contracts

Every rule below is checked deterministically (`kjk mdl check`, Python validators, or log greps) before any human looks at screenshots:

1. **Skeleton (`--preserve-skeleton`):** `0.000 mm` bone drift on all stock bones (fails above `0.5 mm`). Facial likeness MUST stay locked to stock `f_*` eye, lid, lip, and jaw pivot landmarks—otherwise eyelids gap and mouths shear regardless of mesh quality.
2. **Skin limits:** `<= 65,535` verts/mesh, `<= 16` bones per `SKIN` mesh, `<= 4` weights/vert normalized to `1.0`.
   - Use `--auto-split-skin` on **body/armor** meshes only.
   - **Never** `--auto-split-skin` on a **face/head** mesh: splitting computes per-part tangents and creates visible normal-map seams across skin. Keep face meshes strictly `<= 16` bones and let `pack` fail loudly if exceeded.
3. **Textures & `_rm` alpha channel (critical):**
   - `.tpc`/`.tga` only (no `.dds`). `DXT1` opaque diffuse, `DXT5` alpha diffuse / `_n` (`--normal-map`, renormalized mips) / `_rm`.
   - `_rm` channels: **R** = roughness, **G** = metalness, **B** = cavity (keep `>= 0.5` on skin—never black smudges), **A** = **inverse skin mask** (`1.0 - rm.a` drives `skin_sss`, `skin_sheen`, and `clear_coat` under Enhanced lighting). An opaque `_rm` (`A = 255`) disables skin shading completely!
   - Inline `--txi` splits on `;` or newlines (`--txi "skin_sss 0.24; skin_sheen 0.58"` or `--txi-file`).
   - Cycles bakes metals black in diffuse—inject metallic albedo explicitly. Flood-fill UV island gutters with edge colors.
4. **One body sheet & cutscene variants:** `appearance.2da` binds one texture to all meshes on a body model. Always inspect and remaster **all** appearance rows for the character (normal body, cutscene body e.g. `CUTSCN`, special outfits e.g. `SLAVE`). Keep cutscene robe cloth sheets light (`~250–300` particles; never `2,000+` particles, which stalls frames).
5. **Dangly physics & Blender glTF export:**
   - A mesh cannot be both `SKIN` and `DANGLYMESH`. Global `kjk` sway cap is `131,072` vertices (`kjk mdl check` enforces it; also grep runtime logs for `"sway list is full"`).
   - **Pin exact Blender 5.2 glTF export kwargs** so custom constraints are never dropped:
     ```python
     bpy.ops.export_scene.gltf(
         filepath=str(out_glb),
         export_format="GLB",
         export_yup=True,
         export_apply=False,
         export_skins=True,
         export_all_influences=False,
         export_tangents=False,
         export_attributes=True,
         export_vertex_color="ACTIVE",
     )
     ```
   - `kjk mdl pack` **fails by default** if any `DANGLYMESH` without `dangly_curved_rim` has missing `_KOTOR_CONSTRAINT`/`COLOR_0` attributes (`dangly_fallback_vertices > 0`), preventing silently frozen flaps. Override only intentionally with `--allow-dangly-fallback`.
   - **Reparenting under `--preserve-skeleton`:** Declare `reparent = "<parent_node>"` on `[[meshes]]` in `.kjkmdl.toml`. `kjk mdl pack` moves the node while preserving its exact world rest transform (`0.0000 mm` drift) and automatically verifies the parent in post-pack `check`.
   - **Global `--backface-offset`:** Never pass `--backface-offset` globally on the CLI (it doubles every mesh). Set `backface_offset = 0.00005` per-mesh in `.kjkmdl.toml` on single-sided hair cards/strips only.
6. **Ear ownership & neck seam:**
   - Choose **one** owner for ears before Step 2—either the **head** mesh/sheet (recommended for new characters so face + ears share one texture and skin shader) or the **hair** mesh/sheet (stock Bastila layout, requiring ΔE-matched skin on the hair sheet). Never both.
   - Explicitly weld/match the head's bottom neck ring to the body's collar ring in position, vertex normal, and linear albedo (`neck_join()` pattern).
7. **Target skin swatch locked upfront:** Lock a single numeric skin swatch (linear RGB albedo, roughness, SSS/sheen) at the 2D sign-off. Every baker (body hands/neck, head face/neck, ears) reads that swatch; verify cross-sheet ΔE automatically instead of circularly baking body-to-head.
8. **Git & install hygiene:** Game installs are strictly read-only. Mount overrides via `--profile <toml>`. Keep heavy working files untracked under `context/<char>-next-gen/` and reusable code under `tools/character_remaster/`.

---

## 3. Parallel 5-Stage Execution DAG (T0 → T5)

Never serialize independent lanes. Run with **1 Orchestrator** (tracks only `character.toml` + `state.json`) and up to **4 narrow workers** (2D/API, Body, Head, QA):

```text
T0  ┬ [cpu,bg]  cargo build --release -p launcher --bin kjk -p studio --bin kjk-studio
    ├ [cpu]     extract.py (normal + cutscene + head + supermodels + 2DAs)
    │           → kjk mdl unpack body, cutscene, head (--game k1|tsl --json)
    │           (or `kjk mdl mannequin <k1|tsl> <female|male> --out <dir>` for modular armor/gear)
    └ [api]     verify Meshy balance + image API keys

T1  ┬ [cpu+dcc] NULL ROUND-TRIP SMOKE TEST on stock models:
    │           unpack → Blender import/export (pinned kwargs) → pack --preserve-skeleton
    │           → kjk mdl check replacement --json → kjk-studio character --watch visual diff
    │           (catches pipeline/attribute/reparent bugs in ~2 min before any art exists!)
    ├ [dcc ×2]  pose_guides.py for body ‖ head (with stock textures, bone-pivot landmark
    │           overlay on head, and hairless skull mask for bald head sheet)
    └ [cpu]     sample stock skin swatch + left/right mirror check of guides

T2  [api fan-out] body front ‖ bald head front ‖ photoreal close-up target
      → body left/back/right ×3 ‖ bald head 3/4 + side ×2 ‖ flat material masks
      (automated gates as each lands: outline_check >=95%, label_check >=98%,
       bald-vs-target facial landmark check)

GATE 1 (Human — 2 independent approvals shown together):
    Approve Body 2D Board  ‖  Approve Head 2D Board (bald 3-view + photoreal target + skin swatch)
    (Each approval immediately unblocks its own 3D lane!)

T3  [api, parallel] Meshy body ×2–3 seeds (--texture 4k) ‖ Meshy bald head ×2 (--no-texture)
    Meanwhile [cpu]: author sidecars (.kjkmdl.toml: dangly kinds, curved_rim, reparent,
    backface_offset, [[textures]]), models/<head>.toml, profile.toml, cutscene bone-link map

GATE 2 (Human — quick check if character has flaps/hair physics):
    Approve color-coded front/back physics region debug visual before rigging flaps
    (can inspect live in `kjk-studio character --watch` via `debug dangly`)

T4  ┬ Keep one persistent `kjk-studio character <k1|tsl> --mod <override> --watch --headless --viewer`
    │ running for sub-50 ms live lookdev, close-ups, PBR channels, speech, & physics impulses!
    ├ Body lane: align sculpt → 4K Cycles bake [GPU] → pack body → derive cutscene body
    │            (light cloth ~250–300 particles) → pack cutscene → kjk mdl check
    └ Head lane: wrap head topology → project flat-lit skin + normal-only pores →
                 neck_join() → place hair cards + bridge detached ties (1 zero-alpha tri) →
                 pack head → kjk mdl check
    (Serialize only GPU Cycles bakes; overlap all CPU/packing/validation work)

T5  ┬ [persistent kjk-studio character --watch]
    │   turntable + camera presets (front/back/flank/face/eyes/mouth/nape/hips)
    │   ‖ side-by-side vanilla compare (`character compare on`) ‖ Enhanced + Classic lighting
    │   ‖ PBR channel + live skinned wireframe / x-ray bones / dangly heatmap checks
    │   ‖ real module stage lighting (`stage <module>`) ‖ `.lip`/`.wav` talking close-up
    └ [parallel release `kjk play --headless`, isolated KJK_HOME per worker]
        full locomotion walk/run/jump clips ‖ cutscene cloth particle check ‖ 3-party frame time
    → deterministic checks first → <=1024px contact strips to vision reviewer → GATE 3 Sign-off
```

---

## 4. Exact Verified Commands & Sidecar Snippets

### 4.1 Per-Character Manifest (`context/<char>-next-gen/character.toml`)
Create this once at T0 so no agent ever invents `<placeholders>` by hand:
```toml
name = "<char>"
game = "k1" # or "tsl"
body_mdl = "<body_mdl>"
cutscene_mdl = "<cutscene_mdl>" # omit if none
head_mdl = "<head_mdl>"
supermodels = ["<supermodel>"]
textures = ["<body_tex>", "<head_tex>"]
ear_owner = "head" # "head" (recommended) or "hair"
skin_swatch_linear = [0.62, 0.44, 0.37] # locked at Gate 1
```

### 4.2 T0 Extract & Unpack
```powershell
python tools/character_remaster/extract.py --k1 "$env:KJK_KOTOR1" `
  --out context/<char>-next-gen/original `
  --model <body_mdl> --model <cutscene_mdl> --model <head_mdl> --model <supermodel> `
  --texture <body_tex> --texture <head_tex>

kjk mdl unpack context/<char>-next-gen/original/<body_mdl>.mdl `
  --out context/<char>-next-gen/unpacked --game <k1|tsl> --json
kjk mdl unpack context/<char>-next-gen/original/<head_mdl>.mdl `
  --out context/<char>-next-gen/unpacked --game <k1|tsl> --json
```
*(If `<cutscene_mdl>` exists, unpack it too. For modular armor, headgear, or weapon mods targeting a stock player body, unpack a ready-to-use Blender authoring kit with `kjk mdl mannequin <k1|tsl> <female|male> --out context/<mod>/mannequin --json`.)*

### 4.3 T1 Pose Guides (KotorBlender on original `.mdl` + textures)
`pose_guides.py` renders `<set>-0.png`, `<set>-45.png`, `<set>-90.png`, `<set>-180.png`, `<set>-270.png` (map `0→front`, `90→left`, `180→back`, `270→right`, `45→three-quarter`). For the head, render a hairless skull silhouette mask + stock bone-pivot landmark overlay so the bald sheet passes `outline_check.py` without painting hair volume as skull.

### 4.4 T3 Meshy 7.5 4K Runs
```powershell
# Body (4 views, 4K geometry + 4K PBR)
python tools/character_remaster/meshy_run.py run --key-file <key> --name body-75-1 `
  --out context/<char>-next-gen/sculpt/returned `
  --views <sheet>/front.png <sheet>/left.png <sheet>/back.png <sheet>/right.png `
  --model meshy-7.5 --geometry 4k --texture 4k

# Bald head (3 views, shape-only: skip wasted Meshy PBR texturing)
python tools/character_remaster/meshy_run.py run --key-file <key> --name head-bald-75-1 `
  --out context/<char>-next-gen/sculpt/head/returned `
  --views <hsheet>/head-front.png <hsheet>/head-three-quarter.png <hsheet>/head-side.png `
  --model meshy-7.5 --geometry 4k --no-texture
```
Pick winners blind via `sculpt_views.py` + `choice_sheets.py` + `turn_camera.py`.

### 4.5 T4 Head Topology: Zero-Bootstrap Default vs Optional Library
- **Immediate path (works today, zero prerequisites):** Subdivide and wrap the character's own stock KOTOR head mesh onto the bald sculpt (preserving stock facial bone weights, eyelids, tear ducts, mouth bag, tongue, teeth, and `<= 16` bones). Add full-perimeter upper & **outer-bottom** lashes/mascara, adjust upper teeth visibility slightly (`~1.5 mm` front edge if hidden during speech), project flat-lit skin from approved 2D views, add normal-only micro-pores (`_n` + subtle `_rm` roughness breakup—**never** dark diffuse/cavity dots), run `neck_join()`, and author character hair cards with wispy forehead/temple transition cards.
- **Optional one-time Shared Asset Bootstrap (if remastering 5+ characters):** Build a CC0/licensed reusable quad base head, 4K tileable normal-only pore kit, and modular 4K hair-card atlas once, then reuse across characters. *(These libraries are not yet committed in-repo; do not assume they exist until bootstrapped.)*

### 4.6 T4 Declarative Flap Physics & Sidecar Compilation
In `context/<char>-next-gen/unpacked/<body_mdl>.kjkmdl.toml`, configure flaps declaratively—`kjk mdl pack` reparents under `--preserve-skeleton`, bakes world-space welded curved-rim C² constraints (pinning `< 20`-vert strap clips at `0.0`), defaults `tightness = 3.0, period = 8.0`, and verifies parent hierarchy automatically:
```toml
[[meshes]]
node = "<thigh_flap_mesh>"
kind = "dangly"
reparent = "pelvis_g"
bitmap = "<body_tex>"
tangentspace = true
dangly = { displacement = 0.03, tightness = 3.0, period = 8.0 }
dangly_curved_rim = { width_axis = "y", pin_rim_m = 0.012, ramp_frac = 0.25, max_freedom = 0.94 }
```
*(Use `width_axis = "x"` for front/back flaps, `ramp_frac = 0.40` over curved glutes, and `backface_offset = 0.00005` on single-sided hair strips.)*

Compile & validate models and textures (exact verified `kjk mdl` flags):
```powershell
# Compile body (use --auto-split-skin ONLY if a body mesh exceeds 16 bones)
kjk mdl pack context/<char>-next-gen/body-final.glb `
  --meta context/<char>-next-gen/unpacked/<body_mdl>.kjkmdl.toml `
  --reference context/<char>-next-gen/original/<body_mdl>.mdl `
  --preserve-skeleton --out <override> --game <k1|tsl> --json

# Compile head (NO --auto-split-skin on faces!)
kjk mdl pack context/<char>-next-gen/head-final.glb `
  --meta context/<char>-next-gen/unpacked/<head_mdl>.kjkmdl.toml `
  --reference context/<char>-next-gen/original/<head_mdl>.mdl `
  --preserve-skeleton --out <override> --game <k1|tsl> --json

# Explicit contract verification (textures + reparented flap hierarchy)
kjk mdl check replacement <override>/<body_mdl>.mdl `
  --reference context/<char>-next-gen/original/<body_mdl>.mdl `
  --texture <body_tex> --expect-parent <thigh_flap_mesh>=pelvis_g --json

# Compile textures (exact flags: --out and --format; ; or --txi-file for multi-key TXI)
kjk mdl tex <head_tex>.png    --out <override>/<head_tex>.tpc    --format dxt1 --txi "clamp 3" --json
kjk mdl tex <head_tex>_n.png  --out <override>/<head_tex>_n.tpc  --format dxt5 --normal-map --json
kjk mdl tex <head_tex>_rm.png --out <override>/<head_tex>_rm.tpc --format dxt5 `
  --txi "skin_sss 0.24; skin_sheen 0.58; clear_coat 0.90; clear_coat_roughness 0.19; paint_roughen 0.04; clear_coat_highlight 2.45" --json
```
*(Ensure `<head_tex>_rm.png` alpha is `< 255` on skin pixels and `255` on non-skin pixels; tune TXI floats per character.)*

### 4.7 Live Character Preview & Hot-Reload (`kjk-studio character --watch`)
Instead of cold-booting `kjk` on every texture, mesh, or `models/<head>.toml` edit, keep one persistent `kjk-studio character` session open while iterating:
```powershell
# Interactive GUI preview with live file watching (human artist / co-editing with AI)
$env:KJK_EDITOR_LINK = "char"
target\release\kjk-studio.exe character <k1|tsl> `
  --appearance <row> --mod <override> --watch

# Or headless agent-driven preview (or modular mannequin preview)
$env:KJK_HOME = "context/<char>-next-gen/studio-home"
$env:KJK_EDITOR_LINK = "char"
target\release\kjk-studio.exe character <k1|tsl> `
  --mannequin female --mod <override> --watch --headless --viewer --size 1280x960
```
Over `<KJK_HOME>/studio/editor-link-char/inbox.txt` (write `inbox.tmp` and atomically rename to `inbox.txt`), Studio accepts:
- `reload` (waits for remount + hot-reload before any `shot view` in the same batch; reports `reload_generation`, `last_reload_ms`, `last_reload_tier`, `reload_error` in `live.json`)
- `camera preset front|back|flank|left|right|face|eyes|mouth|nape|hips|full`
- `lighting enhanced|classic|baked`, `light_yaw <deg>`, `stage neutral|<module> [x y z yaw]`
- `character mannequin female|male`, `character compare on|off`, `character armor|body|body_tex|head|head_tex|headgear|rhand|lhand <val|none>`, `character hook <node> <mdl|none>`
- `clip <name> [time_s]`, `clip play|pause|speed <f>|rest`, `talk <vo_resref> [time_s]`, `talk off`, `eyelids <gain> <max_turn_deg>`
- `physics impulse spin|hop|shake`, `physics wind <x>`, `physics reset`
- `debug off|wireframe|bones|dangly|capsules|channel <albedo|normal|roughness|metalness|cavity|coat>`
- `shot view <name.png>`

### 4.8 T5 Full QA Gate (Studio + Release `kjk`, Parallelized)
Use `kjk-studio character --watch` for fast turntables, 3× zoomed face/eye/mouth/nape close-ups, Enhanced vs Classic lighting, side-by-side vanilla compare, and diagnostic overlays. For final gameplay/motion sign-off, always pass `--kjk target/release/kjk.exe` to `pictures.py` (never let it silently pick a stale binary) and put `--cmds` **after** `play`:
1. **Deterministic checks (0 image tokens):**
   - `kjk mdl check replacement` PASS on body, cutscene body, and head (`0.000 mm` bone drift, `dangly_fallback_vertices == 0`, `--expect-parent` PASS).
   - Cross-sheet skin ΔE check across body hands, head face/neck, and ears.
   - Runtime log contains zero `"sway list is full"` warnings.
   - Cutscene cloth sheet `<= 350` particles.
   - Party frame-time check (release build, 3 party members) has no regression vs stock.
2. **Visual contact strips (`<= 1024 px`, sent to vision reviewer):**
   - Before/after comparison sheets (`character compare on` in Studio or `compare_sheets.py`) under **both Enhanced and Classic lighting**.
   - 3× zoomed face/eyes/mouth/hairline/neck-seam close-ups (`camera preset face|eyes|mouth|nape` in `kjk-studio character`, or `kjk --profile <toml> view`).
   - 6.5 s walk/run/jump clips (`--camera flank` & `--camera third`): zero top flap seam, zero clipping, asymmetric kinetic hair braids/ties.
   - 5 s close-up talking clip: smooth coarticulation (`models/<head>.toml`), clean teeth reveal & blink closure.

---

## 5. Token-Spend Rules (Keep Sessions Cheap & Resumable)

1. **Maintain a tiny `context/<char>-next-gen/state.json`** (completed stage, winning seeds, locked skin swatch, open blockers) so compaction or handoff never rediscovers prior work.
2. **Keep stdout quiet:** redirect Blender/kjk logs to files; print one JSON summary line; always pass `--json` to `kjk mdl`.
3. **Budget image tokens ruthlessly:** never open raw `2000×2000` sheets or `4K` textures in the main orchestrator context. Let deterministic scripts gate first, and inspect only downscaled `<= 1024 px` contact strips (ideally via a dedicated QA subagent returning `<= 20` lines).
4. **Never edit this playbook mid-session** (keeps prompt cache hot).

---

## 6. Copy-Paste Starter Prompt (~10 Lines)

```text
Read docs/CHARACTER-REMASTER-FAST-PLAYBOOK.md and follow it strictly (do NOT read CHARACTER-REMASTER.md or head_hair.py).
We are remastering <CHARACTER_NAME> (game: <k1|tsl>) into context/<char>-next-gen/.
Models: body=<body_mdl>, cutscene=<cutscene_mdl_or_none>, head=<head_mdl>, supermodel=<supermodel>.

1. Create context/<char>-next-gen/character.toml and state.json, then run T0 + T1 (including the stock NULL ROUND-TRIP smoke test with pinned Blender glTF export kwargs) before generating any art.
2. Run T2 in parallel and stop at GATE 1 with body 2D board, bald head 3-view + photoreal target, and numeric target skin swatch for my approval.
3. Pause at GATE 2 with a color-coded front/back physics debug visual if the character has flaps or dangly hair.
4. Run T3–T5 using the parallel DAG, `kjk mdl` (`--preserve-skeleton`, declarative `reparent` + `dangly_curved_rim`, `--json`), a persistent `kjk-studio character --watch` session for live sub-50 ms iteration/close-ups/diagnostics, deterministic gates first, and release `kjk` QA (Enhanced + Classic, before/after sheets, motion, talking, cutscene cloth, party frame time).
```

---

## Appendix A — Bastila Shan Worked Example (Character-Specific Reference Only)

> **Do not copy these numbers blindly to other characters.** They are recorded solely as a verified worked example for `p_bastilabb` / `p_bastilabb02` / `p_bastilah` (K1):

- **Appearance rows:** standard (`p_bastilabb` / `p_bastilabb01`), `CUTSCN` row 375 (`p_bastilabb02`), `SLAVE` row 381; supermodel `s_female03`; head `p_bastilah` (`p_bastilah04`, hair sheet `p_bastilah_hr` also carried stock ears).
- **Body flap sidecar values (`p_bastilabb`):** `displacement = 0.03, tightness = 3.0, period = 8.0`, `pin_rim_m = 0.012`:
  - `LLegFlap`, `RLegFlap01`: `reparent = "pelvis_g"`, `width_axis = "y"`, `ramp_frac = 0.25`, `max_freedom = 0.94`
  - `Frntflap`: `width_axis = "x"`, `ramp_frac = 0.25`, `max_freedom = 0.94`
  - `Object06` (butt flaps): `width_axis = "x"`, `ramp_frac = 0.40`, `max_freedom = 0.94`
  - `backflaps` (`SKIN` → `DANGLYMESH`): `reparent = "torsoUpr_g"`, `width_axis = "x"`, `ramp_frac = 0.25`, `max_freedom = 0.86`
- **Head `models/p_bastilah.toml`:** `[eyelids] gain = 1.48, max_turn = 30.5`, `[speech] coarticulation = true`.
- **Head TXI presets:**
  - Skin `_rm`: `skin_sss 0.24; skin_sheen 0.58; clear_coat 0.90; clear_coat_roughness 0.19; paint_roughen 0.04; clear_coat_highlight 2.45`
  - Hair `_rm`: `skin_sss 0.34; skin_sheen 0.38; clear_coat 0.55; clear_coat_roughness 0.22; paint_roughen 0.02; clear_coat_highlight 1.35` (diffuse: `blending punchthrough`)
- **Stage used for Bastila motion QA:** `--stage manm26ab --at=-87.82,28.05,56.38,0.0 --moves "3.4s; 2.6s w walk; 2.4s w; 0.4s w jump; 1.2s"` with `--cmds "wait world; wait 3s; film 6.5s check_flank 30fps; quit"`.
