# kjk Character System Plan (v2 — Audited)

> **Date:** 17 December 2026  
> **Status:** Revised after full architectural review against `origin/main` (`2278b46db`), `origin/docs/character-remaster-playbook-and-tools`, `origin/feat/character-skin-sss` (`bd58ce3f1`), Bevy render internals, and the published Meta MHR paper (`arXiv:2511.15586`).  
> **Related docs:** [`docs/bastila-next-gen/implementation.md`](bastila-next-gen/implementation.md), `docs/SKELETON-KJK-UE.md` (reference research on `origin/docs/character-remaster-playbook-and-tools`), `docs/STUDIO-CHARACTER-PREVIEW-AND-HOT-RELOAD-PLAN.md` (PR #1277), `CHARACTER-REMASTER-FAST-PLAYBOOK.md`, `docs/SKELETON.md`, `docs/TEXTURE-MAPS.md`.

---

## 1. Goals, Terminology & Hard Constraints

### Goals
1. **Fast generation of genuinely high-quality next-gen characters** — automate background human NPCs end-to-end while accelerating hero character production with reusable bases, calibrated skin shading, and deterministic QA.
2. **First-class support for older computers & Legacy Graphics** — single-source multi-tier LODs (`high`, `medium`, `low`) and load-time texture mip caps so both high-end RT rigs and Steam Deck / iGPUs run crowds smoothly.
3. **Visual, AI-native workflow in `kjk-studio`** — build on PR #1277's live Character Preview (11–44 ms hot-reload in `kjk`'s real renderer) and `KJK_EDITOR_LINK`, avoiding a separate browser/Three.js stack.
4. **Modular equipment that fits multiple body shapes** — start with fast, reliable offline fitting (headless Blender `Surface Deform` + skirt cages) before building a runtime conformer for an in-game creator.
5. **Smooth next-gen deformation, animation & lip sync without breaking KOTOR** — keep KOTOR's body bone names + additive twist/finger/face leaf bones (zero 38-file engine rewrite!), offline retargeting for external clips, and bone+sparse-morph lip sync driven by `speech.rs`.
6. **Future-proof for an in-game Character Creator (Next-Gen & Legacy Graphics)** — deferred to Phase 5, while keeping the recipe schema small, deterministic, and license-clean from day one.

### Terminology Note
- **Legacy Graphics / Low Tier** = the `classic` / `low` graphics presets (`settings.rs`), low-poly or vanilla-compatible rendering.
- **Classic Mode (RTwP)** = KOTOR's original real-time-with-pause combat ruleset. This plan never conflates the two.

### Hard Constraints (Locked)
- **Simulation stays on JA's skeleton**; rendered bodies follow it (`docs/SKELETON.md`). Because hilt/blade positions come from the sim, limb-length proportions are clamped (`0%` on Track A `.mdl`; at most `±3–5%` on the additive modern rig).
- **Characters not remade keep their stock KOTOR bodies and `.mdl` path.**
- **No purchased animation packs**; rely on KOTOR/JA clips, open/royalty-free mocap (e.g., CMU, 100STYLE CC BY 4.0, Mixamo), or authored clips.
- **Strict license hygiene:** Never ship or bundle Unreal Engine EULA assets (Epic MetaHuman meshes, rigs, DNA, textures, MetaHuman Speech2Face, or UE Fab/Marketplace/Game Animation Sample clips).

---

## 2. Realistic Expectations: How Hands-Off Can Humans Be?

Automation excels at **background NPCs** and **deterministic technical checks** (bone drift, neck seams, skin ΔE, dangly/particle budgets), **not** unsupervised hero art direction:

| Character Type | Realistic Human Effort | Pipeline |
|---|---|---|
| **Background human NPC** (soldiers, dock workers, cantina crowds) | Minutes (batch contact-sheet approval) | Parametric recipe + shared crowd skin palette + merged LOD1/LOD2 |
| **Named secondary NPC** | 30–90 minutes (face, hair, outfit sign-off) | Parametric recipe + curated hair/outfit |
| **Party member / iconic hero** (Bastila, Carth, Kreia, Atton, Revan) | Several hours (likeness fit, bespoke hair/armor, owner art sign-off — far faster than Bastila's 40h, not zero) | Parametric base + non-rigid fit / Blender hero sculpt + custom hair cards |
| **Humanoid alien** (Twi'lek, Zabrak, Mirialan, Echani) | 1–3 hours | Human base + lekku/horns/tattoos |
| **Non-humanoid alien** (Zaalbar/Wookiees, Juhani/Cathar, Rodians, Duros, Ithorians, Trandoshans) | Full bespoke pipeline | No benefit from MHR; keep bespoke `.mdl`/`.glb` workflow |

**Two known art blockers that must be resolved before Phase 3 (not hand-waved):**
1. **Licensed real-scan skin micro-detail:** Synthetic Gaussian noise (`head_skin.py`) reads as clay. Before Phase 3, we must source/author a genuinely permissive/redistributable scanned skin micro-normal + micro-roughness tile (paid libraries like TexturingXYZ forbid redistribution).
2. **Hair-card library:** There is no automatic hair-card generator with clean licensing; budget a few hours of hand-authoring per reusable hairstyle (and explicit tucked variants for hoods/helmets).

---

## 3. Technology & License Audit (`azakhary/humanoit` & Meta MHR)

| Component | Actual License | Decision for `kjk` |
|---|---|---|
| `humanoit` default `character-5.9` pack (Epic MetaHuman body/head/rig/DNA/skin) & Speech2Face | **Unreal Engine 5.9 EULA** (`§7` "Engine Product" trap) | **DO NOT USE.** |
| `humanoit` SAFE-Hair | Non-commercial research only | **DO NOT USE.** |
| **Meta Momentum Human Rig (`facebookresearch/MHR` v1.2.2)** | **Apache 2.0** *(verify asset license text & `NOTICE` obligations in Slice 2!)* | **Candidate parametric base — gated by Slice 2 Kill-Test.** 45 identity params, 72 facial expressions, 127 joints, 7 LODs. |
| `humanoit` MHR archive packer & solver (`src/body/`) + `Soft Porcelain v1` maps | **MIT** *(audit provenance of `regions.js`, `parameters.js`, and Soft Porcelain maps to confirm zero MetaHuman derivation!)* | **Selective port/reference only** after provenance check. |
| `humanoit` full Three.js web app & Companion | MIT | **DO NOT EMBED OR PORT.** Keep everything native in `kjk-studio`. |
| `humanoit` MCP UX (`mcp/SKILL.md`: triptych capture + guarded slider batches) | MIT | **Adopt pattern** in `KJK_EDITOR_LINK`. |

### Critical MHR Facts & Unverified Items (`arXiv:2511.15586`)
- **Published whole-body vertex counts across MHR's 7 LODs:** `73,639` (LOD0), `18,439` (LOD1), `10,661` (LOD2), `4,899` (LOD3), `2,461` (LOD4), `971` (LOD5), `595` (LOD6).
  - **Consequence:** LOD5 (971 total verts → ~100–200 face verts) is far too coarse for dialogue close-ups (a stock 2003 KOTOR head alone is ~1.5k–2.5k tris!). Never use LOD5/6 for heads — on Low/Old-PC, either allocate tris disproportionately to the head (e.g., LOD3/4 head + low body) or **fall back to the stock KOTOR model**.
- **Pose correctives do not transfer:** MHR's learned non-linear pose correctives run on MHR's 127-joint rig, not KOTOR bones. In motion, shoulder/elbow quality depends entirely on our own skin weights + additive twist bones.
- **Must verify during Slice 2 download (before committing):**
  1. Exact license file coverage for `.npz` mesh/rig assets (and include Meta's Apache-2.0 `NOTICE` in `kjk` releases and `kjk char gen` outputs).
  2. Whether MHR includes eyeballs, teeth, tongue, and a closed inner mouth cavity (if missing, author once on the canonical base).
  3. Whether LODs share one UV layout (if not, textures must either share a unified remap or bake per LOD).
  4. Whether facial expression blendshapes exist and look clean at dialogue distance.
- **Topology freeze:** Once any `.kjkchar` or `.kjkequip` ships, freeze MHR v1.2.2 topology permanently and version all binary/TOML formats.

---

## 4. Architecture & Hard Technical Contracts

### 4.1 Multi-Tier LODs, VRAM Caps & Crowd Performance
Right now, Bastila HD is **111,475 tris + 10 × 4K PBR maps (~180 MB VRAM)**, and `kjk` has no texture-quality or mip-cap setting.

| Tier | Target Hardware / Preset | Tri Budget (Head + Body) | Textures & Maps | Est. VRAM / Char |
|---|---|---:|---|---:|
| **High (`LOD0`)** | Modern GPU / `high` & `ultra` | 25k–60k (up to ~100k hero) | 2K–4K diffuse + `_n`, `_rm`, `_h`, `_e` (shared skin sets for crowds; unique sets for named characters only) | ~60–180 MB (named) / shared (crowds) |
| **Medium (`LOD1`)** | Mid GPU / Steam Deck / `medium` | 8k–15k (merged single mesh + atlas) | 1K–2K diffuse + 1K `_n`, `_rm` (no `_h`; note 1× 2K DXT5 w/ mips = ~5.6 MB) | ~18–30 MB |
| **Low (`LOD2`)** | Old PC / iGPU / `low` & `classic` graphics | Head-biased ~2k–3.5k (merged single mesh) **or stock KOTOR fallback** | 512–1024px diffuse w/ baked AO, **no** companion maps, **no** morphs, **no** CPU cloth | **~2–4 MB** |

**Concrete implementation rules:**
- **Use `meshoptimizer` crate (not a hand-rolled QEM decimator)** in `crates/odyssey_mdl` for `kjk mdl pack --lods`: supports attribute-preserving simplification and per-vertex/border locking (locking `headhook` neck seam, eyelid loops, and lip rings) while enforcing `<= 16` bones/mesh for `.mdl`.
- **Load-time texture mip clamping (`crates/game/src/viewer.rs` + `settings.rs`):** Add `display.character_detail` (`low | medium | high`) tied to graphics presets, load `_lod1`/`_lod2` variants when present, and drop top mip levels on load for `low`/`medium` (instant 4×–16× VRAM savings on *every* existing 4K mod with zero re-export!).
- **Crowd scaling (15–30 NPCs in a cantina):**
  - **Merge modular parts at LOD1 & LOD2** into 1 skinned mesh + 1 texture atlas per finished character (avoiding 12 parts × 5 passes = 1,250–2,100 draw calls and ~2,700 Bevy joint entities).
  - **Shared crowd skin palette:** Background NPCs select from a small shared pool of skin texture sets tinted per recipe rather than allocating unique 4K maps per NPC (avoids 1.8–5.4 GB VRAM blowup for 30 NPCs).
  - **Offline NPC baking:** Bake all NPC meshes & textures offline; only player + co-op seats generate at runtime (cached by recipe hash).
  - **Global `loose_wear` cloth cap:** Enforce a global cap of **N active CPU cloth-simulated characters** chosen by distance + camera focus; all other characters fall back cleanly to `dangly` sway (and respect `<= 300–350` cutscene cloth particles + `131,072`-vert global sway cap).

---

### 4.2 Skin, Eye & Hair Shading (Upgrading `origin/feat/character-skin-sss`)

Direct audit of `origin/feat/character-skin-sss` (`bd58ce3f1`, 122 lines across `material_maps.rs`, `odyssey.wesl`, `odyssey_brdf.wesl`, `odyssey_fitted_lights.wesl`) + `head_skin.py` showed it is a clean foundation (per-texel `1 - rm.a` mask, softened diffuse normal `mix(geom_normal, shade_normal, 0.35)`, RGB wrapped diffuse, SSR suppression on skin), with **four specific bugs/gaps** causing the "clay / heavy makeup" look:

1. **Synthetic Gaussian blur noise (`head_skin.py`) baked into 4K DXT5 (`~9.6 texels/mm`):** DXT5 4×4 blocks + TAA smear 0.1–0.2 mm ridges into smooth foundation, and Gaussian noise lacks real anisotropic skin micro-creases (Langer's lines) and polygonal micro-tiles (sulci cutis).
2. **Powdery `skin_sheen` on smooth `geom_normal` (`odyssey.wesl`):** Evaluating `pow(1 - dot(geom_normal, V), 3.4) * lit_est` (including flat ambient) puts a dusty setting-powder halo around every edge.
3. **Car-paint specular coat (`COAT_F0 = 0.04`) boosted `2.45×`:** Reusing `coat_spec` with `clear_coat 0.90; clear_coat_roughness 0.19; clear_coat_highlight 2.45` creates a broad waxy doll sheen instead of `F0 = 0.028` skin specular.
4. **Uniform SSS without curvature scaling & zero probe-lit SSS:** Thick flat cheeks get the same scatter/translucency as thin ears/nostrils/eyelids, and KOTOR's predominantly probe-lit interiors skip `skin_diffuse_weight` completely.

**Surgical upgrades on top of `bd58ce3f1` (`odyssey_skin.wesl`, tuned live in `cargo studio-dev`):**
1. **Tiled 15–25× real-scan micro-pore detail normal + micro-roughness** sampled in the fragment shader (distance-faded past ~2.5 m; plus BC5/RG8 option for character `_n`).
2. **True `F0 = 0.028` dual-lobe skin specular** (broader base ~0.48–0.62 + zoned T-zone oil lobe ~0.25–0.35 broken up by tiled micro-normal; retire the `2.45×` car-paint coat).
3. **Fix `skin_sheen`:** Perturb with `shade_normal` (including micro-normal) and attenuate in deep ambient shadow.
4. **Free screen-space curvature SSS** (`length(fwidth(geom_normal)) / max(length(fwidth(world_pos)), 1e-4)`) focusing warm scatter on thin high-curvature features (ears, nostrils, lips, eyelids) + warm probe-fill wrap for KOTOR interiors.
5. **Eye & hair polish:** Wet eye cornea specular + subtle iris depth; anisotropic dual highlight on hair cards (`blending punchthrough`, per-mesh `backface_offset = 0.00005`, detached ties bridged by 1 zero-alpha tri).

**Hard texture & mesh art rules (carried from `CHARACTER-REMASTER-FAST-PLAYBOOK.md`):**
- Always keep **ear ownership on the head mesh/sheet** (never split onto hair).
- Lock one numeric **`skin_swatch_linear`** per character with automated cross-sheet ΔE checks (hands ↔ face/neck ↔ ears) + explicit **`neck_join()`** (matching position, vertex normal, linear albedo).
- Normal-only micro-pores (`B >= 0.5` cavity on skin; never dark diffuse/cavity dots), full-perimeter upper + outer-bottom lashes, ~1.5 mm visible upper-teeth edge during speech, wispy forehead/temple hair cards.
- **Track A `.mdl` face meshes keep at most 16 bones, unless the head has a face file.** `--auto-split-skin` splits a face without a seam now (`docs/FACE.md`). Track **all** appearance rows (standard, `CUTSCN`, special outfits like `SLAVE`) in one `character.toml`.

---

### 4.3 Skeleton & Animation: KOTOR Body Bones + Additive Leaf Bones (Cutting the `kjk-UE` Rewrite!)

**Why we cut the separate `kjk-UE` second skeleton + 3-way runtime retargeter:**
- **38 files** across `crates/` (18 in `game`: `foot_plant`, `head_look`, `gait`, `loose_parts/drape.rs`, `comb.rs`, `dismemberment.rs`, ragdoll) hardcode KOTOR bone names, and `crates/asset_ja/src/rig.rs` is **4,398 lines** of KOTOR-specific retargeting logic.
- Almost **zero licensable content** plays 1:1 on the UE5 mannequin anyway (UE Fab/Marketplace/Game Animation Sample = UE EULA; Mixamo = `mixamorig:`; CMU/100STYLE = needs retargeting regardless).

**The leaner, higher-leverage architecture:**
- **Native `.glb` / `.kjkchar` loader (Phase 4)** keeps **KOTOR's canonical body bone names** (`pelvis_g`, `torso_g`, `torsoupr_g`, `neck_g`, `head_g`, `rhand`, `lhand`, `headhook`, `gogglehook`, etc.) and adds **additive leaf bones** only:
  - Procedural **forearm, upper-arm, and thigh twist bones** (driven automatically from limb roll — eliminates candy-wrapper pinching with zero animation changes!).
  - **5-finger hand bones** (driven by a small pose library: relaxed, fist, grip saber, Force cast).
  - **Clean facial bone set** (jaw, eyelids, eyeballs, tongue) without the `.mdl` 16-bone split limit.
- **Result:** All 38 existing engine files (`rig.rs`, `dismemberment.rs`, `loose_wear`, `foot_plant`, `ragdoll`, all KOTOR cutscenes) keep working with **zero rewrite**!
- **External animations (Mixamo, CMU, 100STYLE CC BY 4.0, user-supplied clips):** Retargeted **offline** into KOTOR-named clips via a `kjk anim retarget` CLI tool. *(Verify `skin_once.rs` and shadow-tile passes handle bone counts > KOTOR's stock skeleton before enabling additive bones!)*

---

### 4.4 Facial Animation & Lip Sync (Avoiding Bevy's Dense Morph VRAM Bomb)

Checking Bevy and `kjk` internals revealed two critical constraints:
- **Bevy morph storage is dense** (`36 B/vert/target` in an `R32Float` 3D texture, `third_party/bevy_render/src/mesh/morph.rs`): 72 targets on an 18,439-vert body = **47.8 MB per unique mesh** (~550+ MB for 20 NPCs!).
- **`skin_once.rs` (Ultra shadow tiles & RT BLAS), shadow-tile skinning, `extract_gates.rs:407`, `material.rs:3717`, and `warmup.rs:412-450` currently ignore morphs** — meaning RT shadows would show a neutral face and first morph appearance would hitch-compile pipelines mid-play on macOS!
- **`speech.rs:86` (`weights(lip, at, jaw) -> [f32; 16]`) is already decoupled** from bone writes.

**Design rules for next-gen faces:**
1. **Keep jaw, eyelids, eyeballs, and tongue on BONES** — every pass (`skin_once`, RT shadows, dismemberment, `face.rs`, `speech.rs`) already sees bones cleanly.
2. **If using morph targets (High tier only, Phase 4):**
   - Split the face into its own **`<= 6,000`-vert head mesh** (never attach morphs to the whole body!).
   - Author **16 clean viseme poses + ~6–12 expression targets** (~20–30 targets total → **~4–6.5 MB** per unique head, NOT 47.8 MB, and NOT a 1,152-number hand-tuned `16 × 72` matrix!).
   - Add morph stand-ins to `warmup.rs` (zero mid-play compile hitch) and disable morphs on Medium and Low tiers.
3. **Track A `.mdl` heads** continue driving KOTOR's 7 speech bones via `speech.rs` + `models/<head>.toml` with zero engine changes.

---

### 4.5 Modular Equipment, Dismemberment & Modding Compatibility

**Practical Fitting Pipeline (Offline First, Runtime Only in Phase 5):**
- **Socketed / rigid gear** (helmets, masks, visors, weapons, pauldrons, bracers, belt buckles): Attached to skeleton sockets (`gogglehook`, `rhand`, `lhand`, etc.) with uniform landmark scaling.
- **Conforming cloth & armor** (tunics, robes, pants, gloves, boots):
  - **Phases 2–4 (authored content):** Fit **offline via headless Blender `Surface Deform`**, with **separate male and female base garments**, a dedicated **cylinder skirt cage** for long robes/skirts (preventing inter-leg splitting), an outer-layer push pass for stacked layers, and ±5% hand/foot proportion clamps.
  - **Phase 5 (in-game creator only):** Port the lightweight Rust runtime cage conformer once in-game dynamic body sliders actually require it.
- **Track A `.mdl` vs. Native `.kjkchar`:** Track A `.mdl` compiles finished body+outfit combinations into standard `.mdl` files (no runtime `.mdl` part assembler); modular runtime assembly lives strictly in the native `.kjkchar` path.

**Dismemberment Contract (`dismemberment.rs`, `ragdoll/src/slice.rs`, PR #1252):**
- Culling hidden body skin under armor leaves hollow limbs when sliced unless handled explicitly. Every modular equipment layer must register for the same planar slice + wound-cap closure as the body mesh, tested explicitly in the dismemberment gate.

**Modding Ecosystem Contracts:**
- **Never key manifests by `appearance.2da` row index** (TSLPatcher shifts row indices) — resolve by UTC/template resref, tag, or `appearance.2da` row label.
- **Override head precedence:** A user-installed override head mod (`heads.2da` / loose `.mdl`) takes precedence over generated heads unless explicitly disabled.
- **Vanilla armor retextures (e.g., `PFBJ05.tga`) & unmapped items:** Since an item resolves to `(body_letter, TextureVar)` (`creature.rs:1051-1056`), define both **(a)** a graceful fallback to the stock/modded `.mdl` when an equipped item has no `.kjkequip` mapping, and **(b)** an optional offline/load-time closest-point UV transfer tool for community armor retextures.
- **KotorBlender / MDLEdit modders:** Plain `.mdl` remains a first-class, permanently supported path.

---

### 4.6 Physics: Hair, Capes, Robes & Dangly Flaps
- **Full cloth & hair sim (`crates/loose_wear`):** Flows capes, robe skirts, and long hair against 14 auto-fitted body capsules (`ragdoll::Template::fit`), bounded by a **global active-character cap** (closest + camera-focused; everyone else falls back to `dangly` sway).
- **Proxy sim cage for high-poly cloth/hair:** High-poly capes/hair cards ride a **150–400-vert sim proxy** (respecting `<= 300–350` cutscene cloth particles, `131,072`-vert global sway cap, and `dangly_fallback_vertices == 0`).
- **Lightweight secondary motion (`DANGLYMESH` + `dangly_curved_rim`):** Short bangs, hip flaps, sashes, lekku.
- **Hair under hoods/helmets:** Explicit `hair_mode = "full" | "under_hood" | "hidden"` swapping to authored tucked variants.

---

## 5. Re-Ordered Execution Plan (2 High-Leverage Slices + Go/No-Go Gate)

Do **not** build Phases 3–5 until Slice 1 ships immediate Old-PC & skin wins and Slice 2 passes a hard visual **Kill-Test** on one MHR face.

### Phase 0 — Baseline *(Completed)*
- [x] `kjk mdl` Rust compiler & validator (PR #1266, #1272).
- [x] `speech.rs` coarticulation & `models/<head>.toml` (PR #1272).
- [x] `kjk-studio` Character Preview, 4-tier hot-reload, `kjk mdl mannequin` (PR #1277, `2278b46db`).
- [x] Initial `skin_sss` / `skin_sheen` shader foundation (`origin/feat/character-skin-sss`, `bd58ce3f1`).

---

### Slice 1 (1–2 Weeks) — Old-PC Support + Skin Shader Fix *(Immediate Win)*
*Delivers immediate value to Bastila HD and every existing 4K mod with zero risky bets.*
1. **Old-PC LOD & VRAM Controls (`crates/odyssey_mdl`, `crates/game`, `crates/kjk_studio`):**
   - Add `display.character_detail` (`low | medium | high`) tied to graphics presets.
   - Load `_lod1` / `_lod2` model variants when present (falling back cleanly to base `.mdl`).
   - Implement load-time **texture mip-level capping** on `low`/`medium` (instant VRAM drop across all existing 4K mods).
   - Add `kjk mdl pack --lods` backed by the **`meshoptimizer`** crate (attribute-preserving + locked neck/lip/eyelid borders; head-biased Low LOD or stock-KOTOR fallback), and run it on Bastila HD.
   - Add `lod high|med|low`, `lighting enhanced|classic`, and `shot triptych` (`front | 3/4 | profile`) to `kjk-studio` & `KJK_EDITOR_LINK`.
2. **Skin Shader Fix (Direct Upgrade on `origin/feat/character-skin-sss`):**
   - Source/verify a clean licensed **real-scan tiled micro-pore normal + micro-roughness** texture.
   - Upgrade `bd58ce3f1`: `F0 = 0.028` dual-lobe skin specular, micro-normal-perturbed `skin_sheen`, screen-space curvature SSS + warm probe fill, and 15–25× tiled micro-pore sampling.
   - Verify live on Bastila HD in `cargo studio-dev` + `kjk-studio character --watch`.
3. **Slice 1 Gate:** 20–30 character cantina crowd benchmark on Steam Deck / iGPU (frame time + VRAM) + shader warm-up check (zero mid-play compile hitches).

---

### Slice 2 (2–3 Weeks) — Single-Face MHR Kill-Test *(Go / No-Go Gate)*
*Answers the biggest unknown before committing months to a parametric pipeline.*
1. **MHR v1.2.2 Audit:** Download `facebookresearch/MHR` and verify:
   - Exact asset license text & Apache-2.0 `NOTICE` requirements (plus provenance of any Humanoit MIT files if referenced).
   - Eyeballs, teeth, tongue, and closed inner mouth cavity presence/quality.
   - UV sharing across LOD1–LOD4 and facial expression quality at close-up dialogue distance.
2. **Single-Face End-to-End Test:**
   - Take MHR LOD1 head → fit to one target face → bind to KOTOR's head bones (Track A, `<= 16` bones, ears on head, `neck_join()`).
   - Drive through existing `speech.rs` + Slice 1 upgraded skin shader + verified real-scan micro-detail + 1 hand-crafted hair card set.
   - Render side-by-side in `kjk-studio` against Bastila HD across 3 lighting stages (neutral studio + 2 real KOTOR modules), Enhanced & Legacy Graphics, and talking close-up video.
3. **GO / NO-GO OWNER ART SIGN-OFF GATE:**
   - **GO:** If the owner judges the MHR face clearly better than (or equal with far less effort to) Bastila HD, green-light Phases 3–4.
   - **NO-GO / PIVOT:** If MHR faces/mouths fall short at dialogue distance, pivot the face base *now* before building equipment fitting or loaders around it.

---

### Phase 3 — Parametric Generator, Offline Equipment Fitting & Starter Kit *(Only After Slice 2 Passes)*
1. Build `crates/character_gen` (pure-Rust MHR identity/shape evaluator over frozen v1.2.2 topology + `kjk char gen <recipe.char.toml>` + shared crowd skin texture palette + offline baked merged LOD1/LOD2 + Apache-2.0 `NOTICE` emission).
2. **Equipment Proof Slice First:** Fit **one Jedi robe + armor** offline via headless Blender `Surface Deform` (separate male/female bases, cylinder skirt cage, `loose_wear` proxy sim cage) across 5 body shapes, and verify **dismemberment slicing** + **K1CP/TSLRCM/retexture/TSLPatcher mod-compat** before scaling to a full wardrobe.
3. Build `.kjkequip.toml` manifest + `kjk equip bind` + starter modular Star Wars kit (hand-crafted hair cards w/ under-hood variants, brows, lashes, beards, base robes/tunics/boots/headgear) + global `loose_wear` active-character cap.
4. Expose `KJK_EDITOR_LINK` builder commands (`char controls`, guarded `char set`, `equip`, `char export`) for AI agents; keep Studio egui slider UI deferred until human artists specifically request it.

---

### Phase 4 — Native `.kjkchar`/`.glb` Loader, Additive Leaf Bones & Head-Only Morphs
1. Add native `.kjkchar` / `.glb` character loader alongside `.mdl` using **KOTOR body bone names + additive leaf bones** (procedural twist bones, 5-finger pose library, clean facial bone set — zero 38-file engine rewrite; audit `skin_once.rs` and shadow-tile passes for higher bone counts).
2. Add offline `kjk anim retarget` CLI (Mixamo / CMU / 100STYLE / user clips → KOTOR-named clips).
3. Wire optional **High-tier head-only morphs** (`<= 6,000`-vert head mesh, 16 authored viseme poses + ~10 expression targets, jaw/eyelids/eyes kept on bones) into `speech.rs::weights` + `warmup.rs` morph stand-ins (zero mid-play compile hitches; disabled on Medium/Low).

---

### Phase 5 (Deferred) — In-Game Character Creator (Next-Gen & Legacy Graphics)
1. Port runtime Rust cage conformer into `crates/character_gen` (only needed once players sculpt bodies dynamically in-game).
2. Wire `crates/character_gen` into Bevy's `chargen` UI beside KOTOR's stock preset picker.
3. Persist ~1–2 KB `CharacterRecipe` (with vanilla fallback portrait/appearance ID) in saves & co-op sync, cache generated player assets by recipe hash, capture 2D HUD portraits offscreen via `gui_scene.rs`, and render each player at their own `display.character_detail` / lighting tier.
4. *(Optional)* Offline `kjk lip gen` CLI for custom `kjk` games/mods without `.lip` files.

---

## 6. Mandatory Release & Verification Gates

Every phase must pass these deterministic and human gates before promotion:

| Gate | What It Verifies |
|---|---|
| **1. Null Round-Trip & Contract Gate** | `kjk mdl check replacement` (`0.000 mm` bone drift, `dangly_fallback_vertices == 0`, `--expect-parent`, `<= 16` bones on Track A faces, `<= 350` cutscene cloth particles, zero `"sway list is full"`, cross-sheet skin ΔE). |
| **2. Crowd & Old-PC Perf Gate** | 20–30 character cantina scene benchmarked on Steam Deck and an iGPU (frame time, draw calls, VRAM within tier budget, global `loose_wear` cap active). |
| **3. Shader Warm-Up Gate** | Zero mid-play pipeline compiles on macOS/Windows when a skin-SSS or morph-target head first enters the camera (`warmup.rs` stand-ins verified). |
| **4. Mod-Compatibility Gate** | Load K1CP or TSLRCM + 1 vanilla armor retexture + 1 `heads.2da` override head mod + 1 TSLPatcher `appearance.2da` mod with next-gen characters enabled. |
| **5. Dismemberment Gate** | Slice a limb on a character wearing modular equipment (`dismemberment.rs` / `ragdoll/src/slice.rs`) — zero hollow interiors or floating unsliced armor layers. |
| **6. Owner Art Sign-Off Gate** | Explicit human approval on `<= 1024 px` contact strips + speaking/motion video for every named character (AI vision checks catch defects, never replace human taste). |
| **7. License & Provenance Gate** | Third-party `NOTICE` files (Apache-2.0 MHR, MIT notices, Meshy plan record) verified in release builds and `kjk char gen` outputs; zero UE-EULA or unverified assets. |
