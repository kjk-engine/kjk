# A photoreal face mesh for Bastila, built by an LLM in Blender

Date: 2026-12-19.

David wants a photoreal hero head for Bastila Shan from KOTOR 1. It is one fixed, hand-made asset with authored maps. It keeps KOTOR's 16 head bones, so the facial animations and the lip sync still work. David judges the likeness himself, by eye, on side by sides rendered in kjk next to her KOTOR head.

This note answers one question. How do we get a face mesh that is both photoreal and faithful to her KOTOR head, with as much of the work as possible done by an LLM such as Claude driving Blender? Neural reconstruction models appear here only as tools that the LLM calls. The character designer is out of scope for Bastila. This note borrows its fits, measures and comparison catalog only where they help check the hero head.

The outside survey in `2026-12-19-bastila-ai-tools-survey.md` (the first Bastila note) already covers photoreal reference pictures, general image-to-3D generators, hair, skin shading and triangle budgets. This note does not repeat it.

## How the sources were checked

Four research agents searched the web and wrote notes with a link beside each claim. One of them ran every Blender step in this note headless, on toy meshes, in the Blender 5.3.0 installed on the Mac. It also ran trimesh, libigl and pymeshlab in a scratch Python environment. I ran Butterfly subdivision on Bastila's own face mesh myself. Claims taken only from a search summary, an abstract or a single video are marked "secondary". Claims nobody could check are marked "unverified". The section "What could not be checked" lists them.

## Summary

1. **The shape comes from code, not from the LLM's hand.** The 2026 head benchmark BlenderFaceBench found that frontier models, Claude Opus 5.5 among them, improve a mean face only a little, edit the wrong regions, and damage the head when they keep editing. So the low-frequency shape of the hero head must be set and guarded by registration and filtering code that Claude writes and runs. Claude's own modelling is kept for orchestration, local detail and repairs flagged by measures.
2. **"KOTOR's shape" gets an exact, testable definition.** We define it as the Butterfly subdivision of her KOTOR face mesh. Butterfly subdivision passes through every original vertex. On her mesh it turns 408 vertices and 784 triangles into 6,336 vertices and 12,544 triangles, and every one of the 408 vertices stays exactly where it was. The hero head must match this surface at every scale longer than about two KOTOR edges. Her KOTOR edges are about 11 mm long at the median, so that is wavelengths over about 20 mm. Detail shorter than that is free.
3. **The detail comes from three sources, in this order.** First, a real head topology wrapped onto that surface brings an anatomical ear, eyelids, nostrils and lip edges. Second, normals predicted from the photoreal reference pictures add the creases the pictures show. Third, scripted strokes and procedural pores add what neither of the first two holds.
4. **A low-frequency anchor guarantees the shape.** After every detail step, a smoothing filter separates the hero head into a low part and a high part. The low part is pulled back onto KOTOR's surface and the high part is kept. This is Sorkine's "coating transfer" and the anchor term of ECON's normal integration. It makes drift impossible by construction, outside the zones we free on purpose.
5. **Claude works through headless Blender scripts, judged by numbers first and pictures second.** Each step is one script run with `blender -b`. Each run saves the .blend file, a JSON file of measures and one tiled picture. The official Blender Lab MCP server is optional, for David to watch a live window.
6. **Drift is checked in code before David looks.** The checks are the low-pass deviation from KOTOR's surface per region, and the designer's proven readings run on the hero head. Two of those readings, 126 and 128, were proven on Bastila's two known faults, the lower lip and the notch at the nose root.
7. **David looks three times.** He picks the photoreal reference pictures. He judges the shape in kjk, in clay and with the baked normals, next to KOTOR's head. He judges the head animated, with eyes, teeth and lashes, in kjk.

## 1. What her KOTOR head contains

Her model is `p_bastilah` (KOTOR 1). These numbers were measured on `~/.claude/tools/likeness-fit-data/kotor-heads/k1/obj/p_bastilah.obj` and agree with `docs/research/2026-11-18-kotor-head-meshes.md` on main.

| Part | Vertices | Triangles | Notes |
|---|---|---|---|
| `head` (the face and skull) | 554, or 408 once the texture seams are merged | 784 | Edges about 11 mm at the median. The 10th percentile is about 5 mm and the 90th about 29 mm. |
| `eyela`, `eyera` (eyeballs) | 17 each | 28 each | 29.7 mm wide, 32.0 mm tall and 24.2 mm deep. The ball is oversized sideways and upward, where the lids hide it. |
| `eyellid`, `eyerlid` (lids) | 52 each | 28 each | Moved by the lid bones. |
| `teethu`, `teethl` | 10 each | 8 each | Picture strips. The upper strip is 46.4 by 19.8 by 10.7 mm. The lower strip is 39.4 by 16.9 by 9.0 mm. |
| `tongue` | 22 | 30 | Skinned to `f_tonguetip_g` and `f_jaw_g`. |
| `hair`, `hairbangs` | 362 and 120 | 374 and 102 | Out of scope here. |

The face is skinned to 16 bones, with at most 4 per vertex. Among them are the six mouth bones (`f_um_g`, `f_jaw_g`, `f_lmc_g`, `f_rmc_g`, `f_llm_g`, `f_rlm_g`) and the three brow bones (`f_lbrw_g`, `f_rbrw_g`, `f_mdbrw_g`).

At 11 mm per edge, the mesh cannot hold the lip ridge, the eyelid fold, the groove beside the nostril, or the folds of the ear. KOTOR paints all of these into its 256 by 256 texture as darker and lighter patches. The prior art shows the risk of rebuilding the head by hand. The TCS Bastila V7.1 mod subdivided her head to 12,544 triangles and reshaped it. Its face sits 1.77 mm from KOTOR's on average and 7.88 mm at most (`docs/research/2026-11-18-kotor-head-mods.md` on main).

## 2. Keeping KOTOR's shape while adding detail

### What "keep the shape exactly" means in practice

A 784-triangle mesh does not define a smooth face. It defines 408 points and some flat facets between them. The facets are an artefact of the budget, not part of the design. The authored information is the position of each vertex.

The right reference is therefore a smooth surface that passes through every KOTOR vertex. Butterfly subdivision is the standard interpolating scheme. Loop and Catmull-Clark subdivision approximate instead. They move the original vertices inward, which shrinks the head. HeadCraft uses Butterfly subdivision on FLAME for the same reason ([HeadCraft, arXiv 2312.14140](https://arxiv.org/abs/2312.14140)). pymeshlab provides it as `meshing_surface_subdivision_butterfly`. I ran it on her face. After the duplicate vertices along the texture seams were merged, 2 iterations gave 6,336 vertices and 12,544 triangles, and the largest offset of any original vertex was exactly 0. Butterfly subdivision can ripple near irregular vertices on a coarse mesh, so the reference surface itself must pass a check for turned triangles and creases before it is used, like the readings in section 11 of the registry (readings 93 to 98).

We call this surface **R**, the reference surface. The hero head H keeps KOTOR's shape when a low-pass filter of H equals a low-pass filter of R. The filter's length is set by KOTOR's sampling. With edges of about 11 mm, features shorter than about 20 mm cannot exist in KOTOR's mesh, so they are free. Features longer than that must match.

Some zones are wrong in KOTOR by construction, and must be freed on purpose. They are:

- the ears, which are flat blobs;
- the slit between the lips and the inside of the lips;
- the nostrils;
- the eyelid margins, where the skin meets the eyeball;
- the skull under the modelled hair. Here the reference is the bald reference the designer already built for her, in `top_face_v4_inputs/bald/ref`.

In these zones the hero head takes its shape from the template's anatomy. It is placed by KOTOR's landmarks and checked by the feature readings of section 4.

### Option A. Subdivide KOTOR's own mesh and add detail on it

The hero head is R itself, sculpted.

- It keeps the shape exactly by construction.
- The skin weights carry over exactly. Every new vertex is a fixed mix of old vertices, so the same mix of their weights is exact. The first Bastila note says the same.
- It has no edge loops round the eyes or the mouth, and its triangles follow KOTOR's, not the anatomy. The ears, nostrils and lid margins must be built from nothing.
- Blender's multires modifier works best on quads. A triangle cage gets Catmull-Clark subdivision, which shrinks the shape again. A script can correct that with `multires_reshape` (see section 3).

### Option B. Wrap a real head topology onto R, then add detail

A template with good topology is fitted onto R by non-rigid registration. The candidates are these.

| Template | Size | What it brings | Fit for this head |
|---|---|---|---|
| Bastila's free fit on the designer's MakeHuman head | 4,794 vertices, 9,498 triangles | Already fitted to her, with MakeHuman's UVs, ears, lids and lip edges. It already carries weights for KOTOR's face bones (for example `kotor-heads/blink_v5_makehuman_weights.json`). The designer's readings run on its vertex order. | Best start. Its two known faults, the notch at the nose root and the lower lip that sits too far forward, must be fixed by a tighter refit. |
| ICT FaceKit, the light model | 26,719 vertices, 100 identity modes, 53 expressions | The best edge loops and a full set of eye and mouth parts that match it ([ICT FaceKit](https://github.com/ICT-VGL/ICT-FaceKit), MIT). | Strong second choice. The readings would need a projection to the MakeHuman order. |
| FLAME (2020 or 2023) | 5,023 vertices | The topology most face tools use. | Coarser than MakeHuman's face. Only worth it if FLAME-based detail models are used. |

The fitting tool is trimesh's `nricp_amberg` or `nricp_sumner` ([trimesh.registration](https://github.com/mikedh/trimesh/blob/main/trimesh/registration.py), MIT). They match against the target's triangles, not its vertices, so a coarse target works. In the agent's test, a 20,480-triangle template fitted onto a 1,280-triangle target in 9 seconds with Sumner's method and 30 seconds with Amberg's. The catch is that a free fit copies the target's flat facets. The fix is to fit against R rather than against KOTOR's raw mesh, and to keep the stiffness high enough that the template's anatomy survives in the freed zones. The designer's `scan/wrap.py` (a Laplacian wrap with landmarks and a stiffness schedule) and `scan/ict_transfer.py` already do "wrap, then sample the surface at each vertex", but they match against vertices, so R must be sampled densely first.

**Recommendation.** Option B on the MakeHuman free fit, refitted tightly to R. Option A is kept as a fallback and as the definition of the target. Option B gives real anatomy in the freed zones and lets every designer reading run. Option A's only advantage, exact weights, is covered by the existing MakeHuman weights or by a careful transfer (section 3).

### Adding detail from statistical models

No published model takes a fixed coarse mesh and adds face detail to it directly. Every detail layer found sits on its own base topology, so it would need a registration step first.

- **DECA and EMOCA** add a 256 by 256 displacement map on FLAME, with values in about ±1 cm and a 128-number detail code ([DECA](https://github.com/yfeng95/DECA)). The DECA paper says its detail slightly worsens the measured error on NoW (1.09 mm median). The map is too coarse for the vermilion border or the eyelid crease.
- **HRN** adds a 64 by 64 map of mid-frequency offsets and a 256 by 256 displacement map on the Basel topology ([HRN](https://github.com/youngLBW/HRN), Apache 2.0). Its README warns that the exported detailed meshes look worse than its renders. On the REALY benchmark it scores 1.537 mm (front) against DECA's 2.210 mm.
- **FaceScape** stores each of its scans as a base mesh plus a 4K displacement map ([FaceScape](https://github.com/zhuhao-nju/facescape), [paper](https://arxiv.org/abs/2003.13989)). Its data is licensed for non-commercial research. DNPM trains a StyleGAN2 on about 7,000 of these maps at 1024 by 1024 ([arXiv 2405.19688](https://arxiv.org/abs/2405.19688)). No code was found for it.
- **HeadCraft** trains a StyleGAN2 on 256 by 256 displacement maps over FLAME subdivided to about 100,000 vertices, from 6,975 NPHM scans ([repo](https://github.com/seva100/headcraft)). Whether its weights can be downloaded is unverified.
- **NPHM, MonoNPHM and ImFace++** are neural fields. They cannot hold a given mesh, so they do not fit this task.
- **MakeHuman's targets** carry no fine detail. They are useful only for the shape of the template.

These models give real anatomy, but the detail is not Bastila's. A registered scan displacement (FaceScape through a one-time registration) is the strongest of them for pores and fine wrinkles. It is a candidate for the micro-detail layer, not for the creases that make her face.

### Adding detail from the photoreal pictures

The photoreal reference pictures are edits of kjk renders of her KOTOR head. Their cameras are therefore known exactly. This is a large advantage over reconstruction from photos, because every pixel can be traced back to a point on R.

**Reconstruction methods give little detail beyond their template.** SMIRK, MICA (NoW 0.90 mm median), TEMPEH and VGGTFace output FLAME's 5,023 vertices or about that ([VGGTFace](https://github.com/grignarder/vggtface)). Pixel3DMM outputs only FLAME parameters (NoW 0.87 mm median). Its 512 by 512 normal maps hold detail that the fitted mesh drops ([Pixel3DMM](https://github.com/SimonGiebenhain/pixel3dmm), CC BY-NC). FaceLift, Avat3r, LAM, SynShot, GaussianAvatars and Arc2Avatar output 3D Gaussians, not meshes. Skullptor (CVPR 2026) is the only method found that recovers high-frequency geometry from predicted normals, and it needs 3 to 10 real, calibrated views ([arXiv 2602.21100](https://arxiv.org/abs/2602.21100)). Its repository was not found.

**Normal estimators are the useful part.** These are the estimators known to work on faces, ranked by the face benchmark in the Skullptor paper (mean angular error, lower is better).

| Estimator | Output | Face error |
|---|---|---|
| Sapiens 2B (Meta) | 1024 by 768 | 6.86° on NPHM, 9.23° on Multiface ([Sapiens](https://github.com/facebookresearch/sapiens), CC BY-NC) |
| Sapiens2 (2026) | Native 1K, variants up to 4K | Claims 45.6% lower angular error than Sapiens ([arXiv 2604.21681](https://arxiv.org/abs/2604.21681), [weights](https://huggingface.co/facebook/sapiens2-normal-1b)) |
| Skullptor's own estimator | Not stated | 7.29° on NPHM, 9.13° on Multiface. Sharpest detail by normal gradient error. |
| DAViD (Microsoft, ICCV 2025) | Not stated | 7.86° on NPHM, 9.16° on Multiface ([DAViD](https://microsoft.github.io/DAViD)) |
| Pixel3DMM | 512 by 512 | Reports normal similarity 0.931 against Sapiens 2B's 0.913 |

Scene estimators such as DSINE, StableNormal, Lotus, Marigold and GeoWizard have no face benchmark. Sapiens2 is the first one to try, because it has the highest resolution and the best reported accuracy.

**Turning the normals into geometry.** Nehab et al. (2005) combine positions and normals in one least-squares solve. Each vertex moves along the base normal by one height. The low frequencies come from the positions, and the high frequencies come from the normals ([Nehab et al. 2005](https://pixl.cs.princeton.edu/pubs/Nehab_2005_ECP/), Python package [normal-position-combination](https://pypi.org/project/normal-position-combination)). ECON's d-BiNI adds a weight that pulls the low frequencies back to a coarse body ([ECON, arXiv 2212.07422](https://arxiv.org/abs/2212.07422)). That weight is the knob. Too low, and the surface drifts from the coarse shape. Too high, and the normal detail is smoothed away. In this pipeline, R plays the role of ECON's coarse body.

### Making the views agree with each other and with the mesh

Image editors do not keep geometry consistent from one view to the next. They can also move a feature, for example raise the lip line by a millimetre or two. The multi-view methods (Skullptor, VGGTFace) assume real cameras looking at one surface, so they would likely misbehave on edited pictures. Reconstructing a head from the pictures and registering it to R gives a FLAME-resolution mesh, which holds less detail than the normals do. The better route works per view, on the fixed mesh.

1. **Check the picture against its render first.** Run MediaPipe's 478 landmarks (the designer's `detect.py`) on the kjk render and on the edited picture. If a landmark moved more than a set fraction of the distance between the pupils, warp the picture back onto the render's landmarks, or reject it. The threshold is a choice to make on the first pictures. This is my proposal, not a published method.
2. **Predict normals per view.** Run Sapiens2 on each picture.
3. **Keep only the difference from R.** Render R's own normals from the same camera. The detail is the rotation between the predicted normal and R's normal at each pixel. This cancels the estimator's own bias at low frequencies.
4. **Bring each view onto the mesh.** Back-project the differences onto the hero mesh through the known camera. Weight each view by the square of the cosine between the view and the surface normal.
5. **Reject disagreement.** Where two views disagree by more than a set angle, drop that texel. Two views disagreeing means the editor invented the detail differently each time.
6. **Integrate.** Solve the heights with the Nehab or d-BiNI solve, anchored to R.
7. **High-pass the result.** Apply the low-frequency anchor below, so that no long-wavelength change survives.

A FLAME fit of each picture (Pixel3DMM or MICA) stays useful as a check, not a source. If the fit of a photoreal picture differs from the fit of its kjk render, the editor drifted the face, and the picture should be rejected.

### The low-frequency anchor

Every detail step ends with the same filter. Let S be the current hero surface and L a smoothing operator at the KOTOR scale (Laplacian or heat smoothing over about 10 mm). Let P(S) be the closest point on R for each vertex of S. The correction is C = L(P(S) − S), and the head becomes S + C. Two or three rounds converge. In the freed zones, the correction is faded out with a mask.

This is the "coating transfer" of Sorkine et al. (Laplacian surface editing, [SGP 2004](https://diglib.eg.org/handle/10.2312/SGP.SGP04.179-188)), written as a correction field. Manifold harmonics (Vallet and Lévy 2008) would separate the frequencies more sharply, but they need an eigen-solve on a dense mesh, and the smoothing version is enough. The designer's `head_readings` crate already has a Laplacian smoother (in `r128_nose_bumps`). By the project's rule, heavy work on millions of vertices goes in Rust. The first version can be NumPy with SciPy's sparse matrices.

## 3. What Claude can do in Blender

### Driving Blender

| Route | How it works | Fit for this work |
|---|---|---|
| Headless scripts, no MCP | Claude writes one script per step and runs `blender -b head.blend --python step.py`. The script saves the .blend file, a JSON file of measures and a tiled PNG, which Claude reads back. | Best. Steps can be replayed and rolled back, and no dialog can hang the session. BlenderFaceBench and 3DCodeBench run agents this way. |
| Official Blender Lab MCP server | 26 tools ([lab/blender_mcp](https://projects.blender.org/lab/blender_mcp)). `execute_blender_code` runs in a live Blender. `execute_blender_code_for_cli` opens a .blend file in a background Blender and runs code there ([source](https://projects.blender.org/lab/blender_mcp/raw/branch/main/mcp/blmcp/tools/execute_blender_code.py)). Screenshots exist only for the live window, so headless pictures must be renders saved to a file. Needs Blender 5.1 or newer (secondary). It is the server behind Anthropic's Blender connector ([announcement](https://www.anthropic.com/news/claude-for-creative-work)). | Good for David to watch a live window. Not needed for the work itself. |
| MCP for Blender (formerly blender-mcp, by ahujasid) | An add-on inside a running Blender listens on localhost:9876 with no authentication ([repo](https://github.com/ahujasid/blender-mcp)). It waits 180 s for an answer. Its `look` tool returns a viewport, camera or multi-angle view, 768 pixels by default. It also calls 3D generators and asset stores. A code-injection flaw is tracked as CVE-2026-10688. | Not needed. Both MCP servers use port 9876, so they cannot run together. |

One public test ran the same scene prompt both ways. The MCP run took 44 minutes and the headless run 51 minutes, at about $11 each ([video](https://www.youtube.com/watch?v=lcY8ck-QAvo), secondary, one run).

### What the Blender Python API lets Claude do, tested headless in Blender 5.3

- **Multires.** Subdivide, reshape and rebuild subdivisions all worked. Python cannot write multires displacements directly. The working method is to build a copy of the top level with the same vertex count and order, edit it with NumPy, and call `multires_reshape`, which matched it exactly in the test. `multires_rebuild_subdiv` brought a 15,362-vertex mesh back to its 320-face base with 3 levels. Two known bugs apply. Wire edges block the rebuild ([issue 107674](https://projects.blender.org/blender/blender/issues/107674)), and the rebuilt shape can shrink ([issue 76302](https://projects.blender.org/blender/blender/issues/76302)).
- **Sculpt operators.** They run headless, with two tricks. `sculpt.mesh_filter` and `sculpt.mask_from_cavity` crash Blender 5.3 in background mode unless the script calls `bpy.ops.ed.undo_push()` once after entering Sculpt Mode. `sculpt.brush_stroke` refuses to run without a 3D view, and runs inside `bpy.context.temp_override(window, area, region)`. Each stroke point takes a position in view pixels, so the script must aim the view first. One stroke on a level-4 multires moved 3,289 of 15,362 vertices. Two separate projects report that sculpt brushes "cannot be scripted reliably" (secondary). **NumPy displacement through `multires_reshape` is the dependable route. Brush strokes are a second choice for local creases.**
- **Modifiers and shape keys.** Shrinkwrap, Surface Deform, Data Transfer of vertex groups, Displace from a NumPy-made image through the UVs, and shape keys all worked.
- **UVs.** Smart UV Project, Pack Islands and unwrapping from bmesh seams all worked. The MakeHuman template brings its own UVs (`export_mh.py`), so the hero head need not be unwrapped at all.
- **Remeshing.** QuadriFlow and voxel remesh worked, but both throw away UVs and weights, and give no loops round the eyes or mouth. Automatic quad retopology (QuadriFlow, Instant Meshes, QuadWild) is the wrong tool for a face that must animate. A fixed template is the right one.
- **Baking.** Cycles "selected to active" baked normal, AO and emission maps, on the CPU and on the Metal GPU. For the GPU, the script must set the device itself, because `--factory-startup` resets it. "Bake from Multires" baked normal and displacement maps.
- **Curvature and cavity.** Cycles has no curvature pass, and Geometry Nodes in 5.3 has no mesh curvature node. Two methods work. The first computes curvature with libigl's `principal_curvature`, stores it as a colour attribute and bakes it as emission (not run in the test). The second is pymeshlab's `compute_scalar_by_discrete_curvature_per_vertex` followed by `transfer_attributes_to_texture_per_vertex`, outside Blender. A cavity map is an AO bake with a short ray distance.
- **Skin weights.** Blender's Data Transfer ran headless, but nothing in it stops weights leaking across the lip slit or the eyelids. It must run per region (upper lip, lower lip, each lid, the rest). The better tool is Robust Skin Weights Transfer via Weight Inpainting ([project](https://www.dgp.toronto.edu/~rinat/projects/RobustSkinWeightsTransfer/index.html), [code](https://github.com/rin-23/RobustSkinWeightsTransferCode), MIT). Afterwards each vertex keeps its 4 largest weights, renormalised, as kotorblender does on export.

### What the published results say about LLMs modelling heads

- **BlenderFaceBench** (November 2026, [arXiv 2611.36353](https://arxiv.org/pdf/2611.36353)) is the closest published match. Agents rebuild 130 heads in Blender Python from one 512 by 512 frontal clay render, in 60 minutes, in Blender 5.2.1 in background mode. The scores below come from the research agent's reading of the paper. Starting from a mean face that scores 0.229 (strict F-score), Claude Opus 5.5 reached 0.297 and GPT-6 Astra 0.321. A classical face-model fit also scored 0.297. Agents that started from an empty scene beat a random other head in only 3 of 200 runs. The paper says "correctly identifying a difference does not guarantee sufficient modification", and that agents "edited the wrong regions despite receiving the correct visual diagnosis". It also says "iterative editing can thus exacerbate local damage". In one run the score peaked at 0.250 and then fell to 0.064. Some heads ended with holes and folds near the mouth.
- **3DHarnessBench** ([arXiv 2609.06535](https://arxiv.org/html/2609.06535)) ran Opus 5 through Claude Code with the official MCP server. Every model improved with more access to the target. Opus 5 on objects went from 0.725 with one view to 0.927 with full Blender access, where it could measure geometry by script.
- **BlenderGym** (CVPR 2025, [arXiv 2504.01786](https://arxiv.org/abs/2504.01786)) found models far below humans on shape-key edits. Models missed subtle differences or invented them, and scripts over about 80 lines drifted off target.
- **LL3M** ([arXiv 2508.08228](https://arxiv.org/abs/2508.08228)) used Claude 3.7 Sonnet with a critic that looked at 5 views. The authors say vision models "struggle to accurately identify spatial artifacts". It showed only cartoon humanoids.
- **Demos of Claude on heads.** Opus 5.5 rigged a generated head through Blender MCP in 1 hour 52 minutes, for about $60. It worked by measuring, casting rays until no part was buried in the face ([video](https://www.youtube.com/watch?v=-85_TsUUfzo), sponsored, secondary). A tester of Anthropic's connector judged organic human forms "not there yet" (secondary). In the Lauder project, an agent-built head passed 62 technical tests but its skull was about 7 cm too short ([issue 142](https://github.com/RonildoBraga/lauder/issues/142)).

The lesson is consistent. LLMs do well when they measure and badly when they judge shape from pictures. They do well from a good starting mesh and badly from nothing. They damage what they keep editing. The pipeline below follows from that. The shape comes from registration and the anchor. Numbers decide each step. The best state so far is always kept.

### How Claude sees its own work

- **Numbers first.** After every step the script measures, per region, the low-pass deviation from R (section 4), the distance to R, the landmark errors, and counts of folds, flipped normals, self-intersections and holes. A step that makes any of them worse is rolled back.
- **One picture sheet per step.** The script renders 5 fixed views. They are the front, the profile, both three-quarters and one from below. Front and profile use orthographic cameras. The hero head and R sit side by side, in clay and in normal shading, with a heat map of the deviation. All views are tiled into one picture of 768 to 1,024 pixels, so a long session does not fill its context. A study of defect judging found six views as good as fourteen ([3D-DefectBench](https://arxiv.org/html/2607.10826v1), secondary).
- **Pictures are a second check, never the judge.** Claude uses the sheet to see where a number points, and to catch what no reading covers yet.
- **David's pictures are rendered in kjk.** Claude's own sheets come from Blender. Everything David judges comes from kjk, next to KOTOR's head, by the project's rule.

### What still needs judgement, and who gives it

The first research agent listed these as artist work. In this pipeline Claude does them by script, and David's look catches what goes wrong.

- **The ear.** KOTOR has no ear folds. They come from the template's ear, placed and scaled to KOTOR's ear.
- **The eyelid crease and lid thickness.** They come from the template and from the pictures' normals.
- **The lip line and the philtrum.** On KOTOR they are paint. The sculpted edge must line up with the painted edge, which a reading of the lip outline from the front (reading 148) can check.
- **Folds and asymmetry.** A stroke list can draw a nasolabial fold, but how deep it goes is a judgement. It is left to the pictures' normals first, and to David's look.
- **Repairs** of pinches and collapsed folds after the wrap.

If one of these resists two scripted approaches, it is the place where a human sculptor would help most.

## 4. Checking in code that the face did not drift

### The direct check

The low-pass deviation is the distance between L(H) and L(R), per region, in millimetres. It is the same quantity the anchor drives to zero, so it is the first number of every step. The report gives its 95th percentile and its maximum, per region, with the freed zones left out. A mark has to be chosen once the first head exists. For scale, the catalog's "M" mark is 1.2 mm, and the TCS mod drifted 1.77 mm on average. A mark of about 0.5 mm outside the freed zones is my proposal.

### The designer's readings

The designer's proven readings compare a head with KOTOR's mesh. Most of them are Rust binaries in `crates/character_customisation/head/head_readings` that read a "build dir" of positions in the MakeHuman vertex order. They read KOTOR's side from `catalog/_kotor/`. If the hero head starts from the MakeHuman free fit, its cage is already in that order. The script then projects each cage vertex onto the hero's top-level surface and writes the result as a build dir.

The readings that matter most for this head are these, from `docs/research/2026-11-27-head-measures-registry.md`.

| Reading | What it catches |
|---|---|
| 105, side outline | The forehead, brow, nose, mouth, chin and neck in profile, and the face's place. |
| 106, three-quarter outline | The skull's turn to the back. |
| 124, coronal sections | Seven vertical cuts parallel to the face, from the mouth's corners to the ears. |
| 125, bend of the lower cheek | A cheek outline that bulges where KOTOR's curves in. |
| 4, lower-face proportions | A lower face too long or too short for the eyes. It was proven on Bastila. |
| 126, the lower lip's forward reach | Her known fault. The lower lip stands as far forward as the upper lip. |
| 128, nose bumps | Her known fault. The notch at the root of her nose. |
| 148, the lips' outline from the front | The sculpted lips drifting from KOTOR's painted lips. |
| 119 and 131, iris and eye height | Eyes that look crossed or sit at the wrong height. |
| 93 to 98, turned triangles and creases | Folds, creases and turned skin anywhere on the face. |

Two traps from the registry apply. The head frame is turned about 1.5 degrees round the vertical against the world, which gives 2 to 3 mm of false asymmetry. A reading of an outline must include its bend, not only its distance, because a bend of the wrong sign hides under a small millimetre gap.

### Checking the pictures before using them

Each photoreal picture is checked against its kjk render with MediaPipe landmarks (section 2). A FLAME fit of the picture is compared with a FLAME fit of the render. A picture that fails is not used for detail.

## 5. Eyes, teeth, tongue and lashes

The project's notes on the iris, MPFB's eyes, the lids and the lash rendering cover a stylized head. A photoreal head also needs refraction through the cornea, a wet tear line, real teeth and a mouth socket.

### Eyes

- **The mesh.** One eyeball with a modelled cornea bulge and a front-projected UV. The iris refraction is done in the shader. This is the method of Activision ([Jimenez and von der Pahlen, GDC 2013](https://www.iryoku.com/downloads/Next-Generation-Character-Rendering-v6.pptx), slides 192 to 260) and of Unreal's eye shader ([UE 4.26 photoreal character](https://web.archive.org/web/2021/https://docs.unrealengine.com/4.26/en-US/Resources/Showcases/PhotorealisticCharacter/)). The shader refracts the view ray at the cornea, then shifts the iris texture by the depth of the chamber in front of the iris, 3.23 mm at the centre.
- **The extra pieces.** An occlusion and blur shell, a tear-line strip and a blend mesh for the inner corner (caruncle). The shading adds a wet normal map, reflection occlusion, wrapped diffuse on the sclera, and eyeballs left out of the shadow maps.
- **Starting geometry.** ICT FaceKit's eye parts (MIT). Per eye, they are an eyeball of 770 sclera vertices and 800 iris vertices, a tear strip of 204 vertices, an occlusion shell of 152 vertices and a corner blend of 24 vertices. ICT's and MakeHuman's eyeballs have a radius of about 15 mm, about 1.25 times a real eye, so they are scaled to 12 to 12.5 mm.
- **Fitting to KOTOR.** Keep the nodes `eyela`, `eyera`, `eyellid` and `eyerlid` and their pivots. KOTOR's pivot becomes the new ball's centre of rotation, which in a real eye lies about 13 to 15 mm behind the front of the cornea (secondary). The ball's geometric centre is about 12 mm behind the front, so it sits 1 to 3 mm ahead of the pivot along the gaze. The skin's lid vertices are then moved along their normals onto the ball, as Wood et al. did ([arXiv 1505.05916](https://arxiv.org/pdf/1505.05916)). The designer's iris reading (119) checks the result.

### Teeth

- **The mesh.** A set of 32 separate teeth with gums. MakeHuman's set is CC0, with 3,868 vertices (32 teeth of 63 vertices each and gums of 1,852 vertices) and a 2,048 by 2,048 texture. ICT's set has 4,412 vertices.
- **Fitting to KOTOR.** A similarity transform puts the biting edges on the edge of KOTOR's strip, the front of the incisors on the strip's front, and matches the width at the strip's ends. The upper teeth stay rigid on the head bone and the lower teeth on `f_jaw_g`.
- **Shading.** A front-to-back gradient darkens the teeth and lowers their specular toward the back, as Reallusion's teeth shader does ([CC4 manual](https://manual.reallusion.com/Character-Creator-4/Content/ENU/4.0/15_Digital_Human_Shader/Teeth/Teeth_Gums_Setting.htm)). Subsurface scattering should not bleed the lips onto the teeth. ICT's mouth socket (2,046 vertices) is optional.

### Tongue

MakeHuman's `tongue01` (226 vertices, with a texture) or ICT's tongue, which is joined to its gums. It is skinned to `f_tonguetip_g` and `f_jaw_g` the way KOTOR's tongue is, and shaded with the same front-to-back gradient as the teeth.

### Lashes

Layered cards, as the existing lash note describes. ICT uses 6 strips of 114 vertices per eye. The upper lash cards, the top edge of the occlusion shell and the upper tear strip take the same lid-bone weights as the lid-edge vertex each one sits on. The lower ones stay on the head bone. This was checked on ICT. In its left-blink shape, all 684 lash vertices, all 152 occlusion vertices and all 204 tear-strip vertices move with the lid, and the eyeball does not.

## 6. The pipeline an LLM in Blender would follow

Every step is a headless Blender or Python script. Each run saves the .blend file, the measures and a picture sheet. The best state so far is kept. The renders David looks at come from kjk and go through machine-pool, like every other kjk run.

1. **Gather the inputs.** Export her KOTOR face, eyes, lids, teeth, tongue, bones, skin weights and animation clips with `kotor-export`. Take her MakeHuman free fit, her bald skull reference, and the KOTOR side of the readings from `catalog/_kotor/`.
2. **Build the reference surface R.** Merge the texture seams, apply Butterfly subdivision 2 to 3 times, and check R for folds. Paint the masks of the freed zones: the ears, the lip slit, the nostrils, the lid margins and the skull under the hair.
3. **Make the photoreal reference pictures** with the method of the first Bastila note, from kjk renders with known cameras. Claude checks each picture's landmarks and FLAME fit against its render.
   **David looks (1).** He picks the pictures that look like Bastila.
4. **Prove the method on the nose and the mouth first.** Steps 5 to 7 run on her nose and mouth only, the zones of her two known faults. Readings 126 and 128 and the low-pass deviation must pass. This is the project's prototype gate before a full build.
5. **Refit the template.** Refit the MakeHuman free fit onto R with trimesh's non-rigid ICP. Use landmarks on the nose root, the lip line, the eye corners and the ears, with high stiffness in the freed zones. Run the low-frequency anchor.
6. **Subdivide.** Add multires levels up to about 2.4 million faces (4 levels on the 9,498-triangle cage). Project the top level onto R outside the freed zones, then run the anchor again.
7. **Add the detail.** First, keep the template's anatomy in the freed zones. Second, fuse the normals predicted from the pictures, as in section 2, and write the result through `multires_reshape`. Third, add scripted crease strokes only where the pictures' normals stay weak. Fourth, add pores and micro-detail from a procedural layer or a registered scan displacement. Run the anchor after each one.
8. **Check.** Run the low-pass deviation per region, the readings of section 4 and the fold guard. Claude reads its own picture sheet. A failure goes back to the step that caused it.
   **David looks (2), the main likeness gate.** In kjk, next to KOTOR's head, he sees the hero head in clay and with the baked normal map, from the catalog's fixed views.
9. **Make the game mesh and bake.** Multires level 1 of the cage, about 38,000 triangles, is the game mesh. Its UVs are the template's. Bake the normal, cavity, curvature, AO and displacement maps from the top level.
10. **Skin it.** Start from the MakeHuman base's weights for KOTOR's bones, or use the robust weight transfer from KOTOR's face, per region. Keep 4 weights per vertex.
11. **Fit the eyes, teeth, tongue and lashes** as in section 5.
12. **Export to kjk and play** the `talk`, `tlknorm`, `pause1` and `listen` clips, the blinks and a lip-sync line on the hero head and on KOTOR's.
    **David looks (3).** He judges the head in motion, with its eyes and teeth, next to KOTOR's.

The colour, roughness and other maps come after step 12, as the first Bastila note describes.

## What could not be checked

- The scores of BlenderFaceBench. The paper exists and its task matches the description above, but the scores come from the research agent's reading of the paper, not from mine.
- The release dates of the official Blender Lab MCP server and its Blender 5.1 requirement come from blogs, because the blender.org page sits behind a bot check. No image size limit for its screenshots was found.
- What changed in FLAME 2023's eye region. Its site says only "revised eye region".
- Whether HeadCraft's weights can be downloaded. Code for DNPM, Skullptor, GPHM, Avat3r, SynShot and Arc2Avatar was not found.
- Whether the robust weight transfer's Blender add-on runs headless.
- The curvature bake through a colour attribute was not run.
- Where KOTOR's eye pivot lies against Bastila's eyeball. That needs the node positions from the MDL file, not the OBJ.
- How Butterfly subdivision behaves round her lip slit and eye openings. The check in this note only proves that the original vertices stay in place.
- The landmark threshold for rejecting a picture, the mark for the low-pass deviation, and the smoothing length of the anchor are proposals. Each needs a test on the first head.
- How the hero head gets into kjk (MDL export through kotorblender, or the remaster file path). This note does not answer it.
