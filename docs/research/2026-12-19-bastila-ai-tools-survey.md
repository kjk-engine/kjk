# Remastering Bastila's head with AI, the state of the art in December 2026

This note was written on 2026-12-19. It covers the outside tools, papers and licences that matter for remastering Bastila Shan's head from KOTOR 1 into a photoreal hero head for kjk. A hero head here means one fixed, hand-finished asset. Every map of it (albedo, normal, roughness, cavity, ambient occlusion, thickness) is authored offline. It is not made with the character designer's sliders.

Each claim carries a link to its source. Licences were read from the LICENSE file or the vendor's own terms where those pages could be opened. The section "What could not be checked" at the end lists the pages that refused automated access.

This note does not cover the body, the outfit, or cloth and leather shading. A separate conversation covers those.

## What the new head must keep

These facts come from kjk's own research notes, not from the web. They decide which tools are usable.

- Bastila's head model is `p_bastilah`. Its face mesh has 784 triangles. It is skinned to 16 bones and to all six mouth bones ([docs/research/2026-11-18-kotor-head-meshes.md](docs/research/2026-11-18-kotor-head-meshes.md)).
- Her hair is two dangly meshes, `hair` and `hairbangs`. A dangly mesh is not skinned. It hangs from one node and kjk simulates its sway ([docs/research/2026-11-16-head-body-rig-contract.md](docs/research/2026-11-16-head-body-rig-contract.md)).
- Her face texture is 256 × 256 pixels, like every KOTOR 1 player head that was checked ([docs/research/2026-11-16-likeness-recreation.md](docs/research/2026-11-16-likeness-recreation.md)).
- Her head carries its own clips. These are `pause1`, `talk`, `pause2`, `tlknorm` and `listen` ([docs/research/2026-11-16-head-body-rig-contract.md](docs/research/2026-11-16-head-body-rig-contract.md)).
- The `talk` clip keys 7 nodes. These are the upper lip, the two mouth corners, the jaw, the two halves of the lower lip and the tongue tip. The body clips key all 13 face bones, the neck, the skull, both eyes and both lids (same note).
- Position keys are offsets that the engine adds to each bone's rest position. A bone that moves at rest therefore moves every mouth shape with it. The new head must keep KOTOR's bone rest positions (same note).
- A vertex follows at most 4 bones. The face skin hangs directly under the model root (same note).

The steps that protect lip sync and facial animation follow from these facts. The new head must keep the 16 bone names and their rest positions. Its skin weights must be built from KOTOR's own weights, and each vertex must be capped at 4 bones. Its mouth must open where KOTOR's mouth bones sit.

## Licences, for reference only

On 2026-12-19 David decided that licences are not a filter for this work, which is personal and non-commercial. No tool below is ruled out by its licence. The table is kept only as a record of what each licence says, and its last column is superseded by that decision.

| Tool or asset | Licence finding | Effect for kjk |
|---|---|---|
| Tencent Hunyuan3D 2.0, 2.1, Omni and Part | The licence says it "does not apply in the European Union, United Kingdom and South Korea". The Territory is defined as the world without those three. Use of outputs outside the Territory is "unlicensed" ([2.1 LICENSE](https://github.com/Tencent-Hunyuan/Hunyuan3D-2.1/blob/main/LICENSE), [2.0 LICENSE](https://github.com/Tencent-Hunyuan/Hunyuan3D-2/blob/main/LICENSE), [Omni LICENSE](https://github.com/Tencent-Hunyuan/Hunyuan3D-Omni/blob/main/LICENSE)) | A user in France has no licence to run the weights or to use their outputs. Leave Hunyuan3D out entirely, including Hunyuan3D-Paint and its delighting model. |
| Hunyuan3D 3.0 | Tencent launched it on 2025-09-16 as a hosted service and a Tencent Cloud API. No weights were published ([Tencent](https://www.tencent.com/en-us/articles/2202235.html)). | Hosted only. Its own service terms would apply. They were not read. |
| MetaHuman | MetaHuman is free under $1 million of yearly revenue. It "can be used with any engine or creative software". Characters used in other engines are classed as Non-Engine Products and owe no royalties. MetaHuman characters, animation curves and their rendered output may not be used to train or test AI ([MetaHuman licence FAQ](https://www.metahuman.com/license)). | Usable as a shape reference or a source mesh. The full Unreal Engine EULA was behind a bot check, so open-source redistribution of MetaHuman meshes was not confirmed. |
| Reallusion content (Character Creator, Headshot) | Content in a distributed game "must be packaged in proprietary, compiled, or encrypted formats" and must not be extractable. Redistribution to third parties and AI training are excluded. In-game character creation needs an Enterprise licence ([Reallusion Content EULA, updated 2026-11-01](https://www.reallusion.com/Content/EULA/EULA.htm)) | Not compatible with shipping loose, open asset files. |
| TexturingXYZ skin scans | The terms forbid releasing "Materials or derivative products under an Open Source License". They also forbid using the materials with artificial intelligence or machine learning ([TexturingXYZ terms](https://texturing.xyz/pages/terms-of-service)) | Not usable for kjk's shipped head. |
| Textures.com | Its images may not be released under open-source licences, even when modified ([Textures.com licence FAQ](https://www.textures.com/faq-license)) | Not usable for kjk's shipped head. |
| InsightFace pretrained models (ArcFace, antelopev2, buffalo_l) | The code is MIT. The pretrained models are "for non-commercial research purposes only" ([InsightFace README](https://github.com/deepinsight/insightface)) | Many identity tools depend on them. That includes InstantID, IP-Adapter FaceID, Arc2Face and MICA. |
| FLAME 2017 to 2023 | These versions are under the Academic Model License. It forbids commercial use and "incorporation in a commercial product" ([FLAME model licence](https://flame.is.tue.mpg.de/modellicense.html)) | Research only. |
| FLAME 2023 Open | It was released in November 2025 under CC BY 4.0, which allows commercial use with credit ([FLAME site](https://flame.is.tue.mpg.de/), [FLAME model licence](https://flame.is.tue.mpg.de/modellicense.html)) | The one FLAME version that a shipped asset could build on. |
| Meshy free plan | Free-plan models are licensed to the user under CC BY 4.0. Paid plans give private ownership ([Meshy help](https://help.meshy.ai/en/articles/9992001-can-i-use-my-generated-assets-for-commercial-projects)) | Usable with a credit line. |
| Rodin (Hyper3D) | Section 5(b) says Hyper3D "will not limit your use of such Output". Section 2 makes commercial export depend on the subscription plan ([Hyper3D terms](https://hyper3d.ai/legal/terms?lang=en)) | Usable on a paid plan. |
| Tripo | The terms page refused automated access. Search results quote a Tripo help page that says Tripo keeps the rights in free users' outputs (Section 5.2.1). This was not confirmed at the source ([Tripo terms](https://www.tripo3d.ai/terms)) | Treat the free plan as unusable until the terms are read by hand. |

Many research tools are licensed for non-commercial research only. kjk is not a research project, and its assets are published for anyone to use. This note therefore treats a non-commercial tool as usable for looking and measuring, but not for making shipped asset files. A lawyer could read this differently.

## 1. Photoreal reference images from game renders

The goal of this step is a set of photoreal images of Bastila from the front, the three-quarter view and the profile. They must keep her identity and agree with each other.

### Strongest options

| Option | Date and licence | Input | Output | How well it keeps a game character's identity |
|---|---|---|---|---|
| Nano Banana Pro (`gemini-3-pro-image`) and the newer Nano Banana 3 (`gemini-nano-banana-3`) | Hosted Google models. Both are listed on Google's model page ([Gemini models](https://aistudio.google.com/docs/models)). Google "won't claim ownership" of generated content ([Gemini API terms](https://aistudio.google.com/docs/terms)) | Text plus up to 14 input images ([Gemini 3 Pro Image](https://docs.cloud.google.com/gemini-enterprise-agent-platform/models/gemini/3-pro-image)) | Images at 1K, 2K or 4K (same page) | It reads the whole image, so it works from a low-poly render. No identity encoder sits in between. The project already drives these models through the banana skill. |
| Qwen-Image-Edit-2511 | Apache 2.0, open weights ([model card](https://huggingface.co/Qwen/Qwen-Image-Edit-2511)) | One or more images and an edit prompt | Edited images | The card says character consistency "has been significantly improved". It also says new viewpoints can be made by the base model directly, because popular LoRAs were merged in (same card). |
| FLUX.2 [klein] 4B | Apache 2.0 for the 4B models. FLUX.2 [dev] is under a non-commercial licence ([FLUX.2 repo](https://raw.githubusercontent.com/black-forest-labs/flux2/HEAD/README.md), [BFL announcement, 2025-11-25](https://bfl.ai/blog/flux-2)) | Up to 10 reference images for the FLUX.2 family (same announcement) | Images up to 4 megapixels | The announcement claims strong character consistency across references. That is the vendor's claim. |
| FLUX.1 Kontext [dev] | The model is under the FLUX.1 [dev] Non-Commercial License v1.1.1. Outputs may be used "for any purpose (including for commercial purposes)" except to train competing models ([licence](https://huggingface.co/black-forest-labs/FLUX.1-Kontext-dev/blob/main/LICENSE.md)) | Image plus edit prompt | Edited image | An in-context editor, like Qwen-Image-Edit. |

### Identity adapters built on face embeddings

These tools take a face recognition embedding from a photo and steer a diffusion model with it.

- InstantID's code is Apache 2.0, but its checkpoints are "for research purposes only". It needs InsightFace's antelopev2, which is non-commercial ([InstantID](https://github.com/InstantX-research/InstantID)). It was released on 2024-01-22.
- PuLID's code is Apache 2.0. PuLID-FLUX v0.9.1 came out on 2024-10-31 and runs on FLUX.1 [dev] ([PuLID](https://github.com/ToTheBeginning/PuLID)).
- Arc2Face is MIT. It builds on Stable Diffusion 1.5 and is driven only by an ArcFace embedding ([Arc2Face model card](https://huggingface.co/FoivosPar/Arc2Face), [project page](https://arc2face.github.io)). It only makes frontal-hemisphere poses (same card).
- InfiniteYou (Apache 2.0 code, ICCV 2025), DreamO (Apache 2.0, SIGGRAPH Asia 2025) and WithAnyone (Apache 2.0, ICLR 2026) are newer identity methods ([InfiniteYou](https://github.com/bytedance/InfiniteYou), [DreamO](https://github.com/bytedance/DreamO), [WithAnyone](https://github.com/Doby-Xu/WithAnyone)).

These adapters are a weak fit for Bastila. They were trained on photos of real people. A face recognition network gives a weak and unreliable embedding for a 784-triangle head with a 256-pixel texture. The adapter then fills the gap with a face from its training data. That pushes the result toward a real person, which section 11 warns against. Whole-image editors such as Nano Banana Pro and Qwen-Image-Edit-2511 avoid this, because they see the actual game face.

### Getting consistent views

The most reliable method found is to let kjk supply the angle. kjk renders the KOTOR head at the front, three-quarter and profile angles under flat light. The editor then makes each render photoreal, with the approved front image as a second reference. The geometry of each view comes from the same 3D head, so the views agree on proportions. The editor only adds surface detail. This is a suggestion built from the tools above, not a published method.

Pairwise identity scores between the views (section 9) show whether a view has drifted. A view that drifts gets redone.

## 2. Image or multi-view to 3D head

### Face-specific reconstruction

| Method | Date and licence | Input | Output | Topology |
|---|---|---|---|---|
| MICA | ECCV 2022. Non-commercial research licence ([LICENSE](https://github.com/Zielon/MICA/blob/master/LICENSE)). Needs FLAME 2020 and InsightFace models ([README](https://github.com/Zielon/MICA)) | One photo | FLAME shape parameters and a `.ply` mesh | FLAME's clean template |
| EMOCA v2 | CVPR 2022. Non-commercial research licence ([LICENSE](https://github.com/radekd91/emoca/blob/release/EMOCA_v2/LICENSE)) | One photo | FLAME shape and expression | FLAME |
| SMIRK | CVPR 2024. MIT code ([repo](https://github.com/georgeretsi/smirk)), but it runs on FLAME 2020, which is research only | One photo | FLAME parameters, strong on expressions | FLAME |
| Pixel3DMM | ICLR 2026. CC BY-NC 4.0 ([LICENSE](https://github.com/SimonGiebenhain/pixel3dmm/blob/master/LICENSE)). About 30 s per image on an RTX 3080 ([paper](https://arxiv.org/pdf/2505.00615)) | One photo | FLAME fit from predicted normals and UV coordinates | FLAME |
| FaceLift | ICCV 2025. Code Apache 2.0. Weights under the Adobe Research License ([repo](https://github.com/weijielyu/FaceLift)) | One photo | Six generated views at 512 × 512, then 3D Gaussians, not a mesh ([paper](https://arxiv.org/html/2412.17812v2)) | No mesh |
| Arc2Avatar | CVPR 2025. Gaussians placed on a dense FLAME mesh, animatable with FLAME blendshapes ([paper](https://arxiv.org/abs/2501.05379)). No code licence was found | One photo | Gaussian avatar | FLAME-based |
| HRN | CVPR 2023. Apache 2.0 ([repo](https://github.com/youngLBW/HRN)) | One photo | Detailed mesh with displacement | 3DMM template |
| Newer work | RealDenseFace (arXiv 2608.09238, August 2026) claims 80+ fps tracking and state-of-the-art accuracy on the NeRSemble benchmark ([abstract](https://arxiv.org/abs/2608.09238)). Any3DAvatar (April 2026, revised December 2026) makes a Gaussian head in under a second ([abstract](https://arxiv.org/abs/2604.13856)). Neither lists code. | One photo | 3DMM fit, or Gaussians | 3DMM, or none |

FLAME-based fits give clean topology, but that topology is FLAME's own, not KOTOR's. They are best used to check proportions against the reference images. They also average the face toward real human scans. The licences of all but FLAME 2023 Open rule them out for shipped files.

### General image-to-3D

| Generator | Date and licence | Input | Output | Topology |
|---|---|---|---|---|
| TRELLIS.2 | Repo created 2025-11-26. MIT ([repo](https://github.com/microsoft/TRELLIS.2)) | One image | Textured GLB with base colour, roughness, metallic and opacity. Resolutions from 512³ to 1536³. The example decimates to 1,000,000 faces (same repo) | Dense triangle soup |
| TRELLIS | CVPR 2025. MIT ([repo](https://github.com/microsoft/TRELLIS)) | One or several images, or text | Gaussians, radiance field or mesh | Dense triangle soup |
| MV-Adapter | ICCV 2025. Apache 2.0 ([repo](https://github.com/huanngzh/MV-Adapter)) | One image, or a mesh plus an image | Six views at 768 pixels on SDXL, or a textured mesh | Uses the mesh it is given |
| Rodin Gen-2.5 | Hosted, paid plans for commercial use. Gen-2.5 offers quad output and a "Smart Low-Poly" option ([Scenario's Rodin page](https://help.scenario.com/articles/6155258011-rodin-hyper3d-models-the-essentials)) | Images or text | Quad-dominant or triangle mesh with textures | Clean quads, but no facial edge loops |
| Tripo and Meshy | Hosted. Tripo has a Quad retopology step ([ComfyUI node doc](https://docs.comfy.org/built-in-nodes/TripoRetopologyNode)) | Images or text | Mesh with textures | Remeshed quads |

All of these generators give either a dense blob or a generic quad remesh. None gives the loops around the eyes and mouth that a skinned face needs. None keeps KOTOR's 16 bones. Their output must be wrapped (section 3). For a hero head, a generator is useful only as a quick blockout to sculpt over.

## 3. Wrapping onto an existing topology, and retopology

Wrapping means fitting a mesh with a chosen topology onto a detailed target shape, so that the result has the chosen topology and the target's shape.

| Tool | Date and price | What it does | Fit for kjk |
|---|---|---|---|
| Faceform Wrap (formerly R3DS) | Wrap 2025.11 shipped in December 2025. Subscriptions start at $50 a month or $360 a year ([Digital Production](https://digitalproduction.com/2025/10/03/wrap-2025-9-and-wrap4d-2025-9-faceform-updates/)) | Fits a base mesh to a scan without rigid limits. It also projects textures and transfers detail. | The industry standard for this step. It works with any topology, including a subdivided KOTOR head. |
| KeenTools FaceBuilder for Blender | 2026.3 shipped on 2026-07-21 ([KeenTools 2026.3](https://keentools.io/news/2026-3)). Freelancer plan $191.88 a year ([product page](https://keentools.io/products/facebuilder-for-blender)) | Fits its own head mesh to one or more photos with pins. It offers high, mid and low detail levels, a texture blended from the photos, and 51 ARKit blendshapes (same page) | The page says custom models are not supported and suggests wrapping the FaceBuilder mesh onto the needed topology (same page). It is good for fitting to the reference images. KeenTools does not sell a wrap tool. |
| Mesh to MetaHuman | Free under $1 million of revenue ([MetaHuman licence](https://www.metahuman.com/license)) | Conforms a scan or mesh to the MetaHuman template and rig | It gives MetaHuman's topology and 713-joint face rig, not KOTOR's 16 bones ([MetaHuman LOD specs](https://dev.epicgames.com/documentation/en-us/metahuman/platform-support-and-lod-specifications-for-metahumans)). Only the shape would be kept. |
| Reallusion Headshot 3 | $199 perpetual, needs Character Creator 5 ([Headshot page](https://www.reallusion.com/Character-Creator/headshot/)) | Photo or mesh to a rigged CC character. Its text-to-image step runs on Google Nano Banana (same page) | The content licence demands encrypted shipping (see the licence table). |
| Open alternatives | Free | trimesh has two non-rigid registration functions, `nricp_amberg` and `nricp_sumner` ([trimesh.registration](https://trimesh.org/trimesh.registration.html)). Blender has Shrinkwrap and Surface Deform. Instant Meshes and QuadriFlow make quad remeshes ([Instant Meshes](https://github.com/wjakob/instant-meshes), [QuadriFlow](https://github.com/hjwdzh/QuadriFlow)). | Enough for a careful hand pipeline. They need more manual landmarks than Wrap. |

### Moving KOTOR's skin weights to a new mesh

The new mesh will have more vertices than KOTOR's 784 triangles. Its weights must come from KOTOR's mesh, so that the 16 bones move it the way they move the original.

- Robust Skin Weights Transfer via Weight Inpainting (SIGGRAPH Asia 2023 Technical Communications, from Epic Games researchers) copies weights where the two surfaces match closely. It then fills the rest by smooth inpainting. Its sample code is MIT ([code](https://github.com/rin-23/RobustSkinWeightsTransferCode)).
- After transfer, each vertex must be cut back to its 4 largest weights and renormalised. kotorblender does the same when it exports ([skinmesh.py](https://github.com/OpenKotOR/kotorblender/blob/0aad2720519d01917f5f8c125627ea959c4abde2/io_scene_kotor/scene/modelnode/skinmesh.py#L49-L65)).
- A simpler route exists when the new mesh is KOTOR's mesh subdivided. Subdivision places each new vertex as a mix of old vertices, so the same mix of their weights is exact. The TCS Bastila V7.1 mod started this way, from the vanilla head subdivided twice into 12,544 triangles ([docs/research/2026-11-18-kotor-head-mods.md](docs/research/2026-11-18-kotor-head-mods.md)).

## 4. Textures for the face

A hero head needs these maps, all authored offline. They are albedo without lighting, a tangent-space normal map, roughness, cavity, ambient occlusion and thickness (for light through the ears and nostrils). A bent-normal map is optional.

### Delighting and albedo extraction

Delighting removes the lighting that is baked into a photo or a generated image, to leave the skin's own colour.

| Method | Date and licence | Output |
|---|---|---|
| Marigold IID Appearance and Lighting v1.1 | Released 2025-05-15. Code Apache 2.0. Models under RAIL++-M ([repo](https://github.com/prs-eth/Marigold)) | The Appearance model gives albedo, roughness and metallicity. The Lighting model gives albedo, diffuse shading and a non-diffuse residual (same repo). |
| RGB-X | SIGGRAPH 2024. Adobe Research License, which is non-commercial ([LICENSE](https://github.com/zheng95z/rgbx/blob/main/LICENSE)) | Albedo, roughness, metallicity and lighting ([repo](https://github.com/zheng95z/rgbx)) |
| IntrinsicAnything | Project Registration License v1.0, limited to research, education and personal use ([repo](https://github.com/zju3dv/IntrinsicAnything)) | Albedo and specular |
| Face-specific | DoRA (SIGGRAPH 2025) has no licence file, so all rights are reserved ([repo](https://github.com/yxuhan/DoRA)). WildCap (CVPR 2026) is GPL-3.0 and recovers facial reflectance from photos in the wild ([repo](https://github.com/yxuhan/WildCap), [paper](https://arxiv.org/html/2512.11237v1)) | Diffuse albedo, specular albedo and normals |

For Bastila the input images are generated, not photographed. The image model can be asked for an evenly lit, front-lit image in the first place. That leaves much less lighting to remove. Marigold IID then removes what is left, under a licence that allows shipped use with its use restrictions.

### Painting textures onto the mesh from several views

| Tool | Date and licence | What it does |
|---|---|---|
| StableProjectorz | AGPL-3.0 tool ([repo](https://github.com/IgorAherne/StableProjectorz)) | Projects generated images onto a mesh from chosen cameras and blends them. The AGPL covers the tool, not the textures it makes. |
| MV-Adapter texturing | Apache 2.0 ([repo](https://github.com/huanngzh/MV-Adapter)) | Text or image to texture on a given mesh, guided by its geometry |
| SyncMVD | MIT ([repo](https://github.com/LIU-Yuxin/SyncMVD)) | Text-guided texturing with views denoised together |
| MVPaint and TEXGen | CVPR 2025 and SIGGRAPH Asia 2024. No licence file in either repo ([MVPaint](https://github.com/3DTopia/MVPaint), [TEXGen](https://github.com/CVMI-Lab/TEXGen)) | Multi-view texture painting. All rights reserved by default. |
| TRELLIS.2 texturing | MIT ([repo](https://github.com/microsoft/TRELLIS.2)) | PBR textures for a given shape |

For a hero head, the most controllable path is projection. The approved 4K reference views are projected onto the finished mesh, and the seams are painted by hand. Generated multi-view texturing invents detail that nobody approved, which is a risk for likeness.

### Pores, normal and roughness detail

- MakeHuman's skins, eyes, eyebrows and eyelashes are CC0 ([MakeHuman asset packs](https://static.makehumancommunity.org/assets/assetpacks/index.html)). kjk already uses MakeHuman skin detail.
- ambientCG and Poly Haven publish CC0 materials ([ambientCG licence](https://ambientcg.com/license), [Poly Haven licence](https://polyhaven.com/license)).
- Scanned skin libraries such as TexturingXYZ give the best pore detail in the industry, but their terms forbid open-source release (licence table above). 3D Scan Store's licence for games was not found ([3D Scan Store](https://www.3dscanstore.com/studios-and-commercial-customer-information)).
- Call of Duty: WWII generated cavity maps automatically from normal maps. It used them for occlusion and indirect light inside cavities ([Chan, "Material Advances in Call of Duty: WWII", SIGGRAPH 2018 Advances](https://advances.realtimerendering.com/s2018/index.htm)). The same bake gives Bastila's cavity map from her normal map.

## 5. Hair

Bastila wears her hair tied back in buns, with two strands that frame her face. In KOTOR these are the `hair` and `hairbangs` dangly meshes.

### AI hair reconstruction

| Method | Date and licence | Input | Output |
|---|---|---|---|
| DiffLocks | CVPR 2025. Non-commercial scientific research licence ([LICENSE](https://github.com/Meshcapade/difflocks/blob/main/LICENSE)) | One image | Strands |
| Gaussian Haircut | 2024. CC BY-NC-SA 4.0 ([repo](https://github.com/eth-ait/GaussianHaircut)) | Video | Strands |
| Neural Haircut | 2023. CC BY-NC 4.0 ([repo](https://github.com/egorzakharov/NeuralHaircut)) | Video | Strands |
| HairStep | 2023. CC BY-NC 4.0 ([repo](https://github.com/GAP-LAB-CUHK-SZ/HairStep)) | One image | Strands |
| Im2Haircut | ICCV 2025. No licence file ([repo](https://github.com/Vanessik/Im2Haircut)) | One image | Strands |
| StrandHead | ICCV 2025. MIT ([repo](https://github.com/XiaokunSun/StrandHead)) | Text | Head with strands |

Every image-based method with a usable result is non-commercial. They are useful to study a shape, not to ship it.

### From strands to hair cards

- Strands2Cards (SIGGRAPH Asia 2025) clusters strands into wisps, makes a texture per wisp, and fits card strips by differentiable rendering. The authors render all 342 hairstyles of the USC-HairSalon set in real time in a game engine ([project page](https://kenji-tojo.github.io/publications/strns2cards)). The code repo has no licence file ([repo](https://github.com/kenji-tojo/strns2cards)).
- DiffHairCard (arXiv 2505.18805) also clusters strands into cards and optimises them. The authors say it beats Unreal's automatic tool and hand-made cards ([paper](https://arxiv.org/html/2505.18805v2)).
- HairDeck (arXiv 2610.40599, October 2026) makes stylized hair cards and their spring-bone chains from one image ([abstract](https://arxiv.org/abs/2610.40599)). It targets stylized hair, not photoreal hair.
- Unreal Engine has a Hair Card Generator plugin that turns a groom into cards ([Epic docs](https://dev.epicgames.com/documentation/en-us/unreal-engine/hair-card-generator-plugin-in-unreal-engine)). The page did not render for this note, so its details were not read.

For Bastila, the practical route is by hand. The buns are a sculpted mesh with a layer of short cards on top. The hairline gets small cards. The two face strands are long card strips. The strands stay dangly meshes, so kjk's existing sway simulation drives them.

### Hair card shading in a forward renderer

- Kajiya-Kay and its two-highlight form by Scheuermann (ATI, GDC 2004) are the classic hair-card shaders. The physically based reference is Marschner's model ([Marschner et al. 2003](https://graphics.stanford.edu/papers/hair/hair-sg03final.pdf)). Brian Karis described Unreal's version in "Physically Based Hair Shading in Unreal" ([SIGGRAPH 2016 course](https://blog.selfshadow.com/publications/s2016-shading-course/)). Each of these is a shader change only.
- Bevy's `AlphaMode` has an `AlphaToCoverage` mode ([bevy_material alpha.rs, v0.20.1](https://github.com/bevyengine/bevy/blob/v0.20.1/crates/bevy_material/src/alpha.rs)). It needs MSAA to be on. With TAA instead of MSAA, a dithered alpha test that TAA smooths is the usual choice.
- Weighted blended order-independent transparency avoids sorting cards ([McGuire and Bavoil, JCGT 2013](https://jcgt.org/published/0002/02/09/)). It needs extra render targets and a resolve pass.
- Strand rendering has now shipped as the only human hair solution in Indiana Jones and the Great Circle ([SIGGRAPH 2025 Advances](https://advances.realtimerendering.com/s2025/)). That would be a large engine change, which the owner does not want.

## 6. Eyes, teeth and lashes

### What real-time digital humans use

- MetaHuman gives each character separate parts named EyeLeft, EyeRight, EyeShell, LacrimalFluid, Teeth, Eyelashes and EyelashesHiLods ([Epic API reference](https://dev.epicgames.com/documentation/unreal-engine/API/Plugins/MetaHumanCharacter/EMetaHumanCharacterTeethAndEyesS-)). The eye shell is a thin mesh over the eye that darkens it near the lids. The lacrimal fluid is the wet strip along the lower lid.
- MetaHuman's eye materials let the user change the sclera, cornea, iris and pupil at runtime ([MetaHuman materials and textures](https://dev.epicgames.com/documentation/metahuman/metahuman-materials-and-textures)).
- Unity's Enemies demo added caustics on the iris, a skin attachment system for peach fuzz, and tension-driven wrinkle maps ([Unity Enemies page](https://unity.com/demos/enemies)). Its digital human code is under the Unity Companion License, which allows use only in Unity-based projects ([LICENSE](https://github.com/Unity-Technologies/com.unity.demoteam.digital-human/blob/master/LICENSE.md)).
- Jorge Jimenez's "Next-Generation Character Rendering" talk at GDC 2013 is the reference for the skin and eye shading of that era ([talk page](https://www.iryoku.com/next-generation-life/)).

### What is cheap to add in kjk

Each of these is a small mesh, a texture or a shader change. None needs a new render pass.

- An eye with a separate cornea shape and a recessed iris, with an iris normal so that light falls across it.
- An eye occlusion shell. It is a transparent mesh that multiplies the eye darker near the lids and the corners.
- A lacrimal strip along the lower lid, shaded as a wet, very smooth surface.
- A catchlight. It can be a dedicated specular-only light in the dialogue light rig.
- Lash cards with alpha, on the lid meshes so that they blink with the lids.
- Teeth and a tongue with an occlusion gradient toward the back of the mouth.
- MakeHuman's CC0 eyes, eyelashes and teeth are a legal starting point ([MakeHuman asset packs](https://static.makehumancommunity.org/assets/assetpacks/index.html)).

## 7. Skin shading and face lighting

David asked which real-time skin shading would look best for a photoreal head in kjk. kjk runs on Bevy 0.20.1, a forward renderer with prepasses, an HDR target, and TAA or DLSS. The project already knows Penner's pre-integrated skin, Jimenez's Separable SSS, Godot's skin blur and Bevy's diffuse transmission. This section covers what is newer, and what each technique needs in Bevy.

### What Bevy 0.20.1 already does

These facts come from Bevy's source at the v0.20.1 tag.

- Bevy has screen-space contact shadows. They work in forward rendering and need the depth prepass ([contact_shadows.rs](https://github.com/bevyengine/bevy/blob/v0.20.1/crates/bevy_pbr/src/contact_shadows.rs)).
- Bevy computes specular occlusion only from SSAO, with Lagarde and de Rousiers' 2014 formula. It applies it only to environment light, not to direct lights ([pbr_fragment.wesl, lines 543 to 545](https://github.com/bevyengine/bevy/blob/v0.20.1/crates/bevy_pbr/src/render/pbr_fragment.wesl)).
- The material's own occlusion texture darkens only diffuse light (same file). A cavity map therefore does nothing to specular light in Bevy today.
- `StandardMaterial` has diffuse transmission and a thickness texture ([pbr_material.rs](https://github.com/bevyengine/bevy/blob/v0.20.1/crates/bevy_pbr/src/pbr_material.rs)).
- The HDR view target is `Rgba16Float` ([bevy_render view/mod.rs](https://github.com/bevyengine/bevy/blob/v0.20.1/crates/bevy_render/src/view/mod.rs)).
- Bevy has no screen-space subsurface scattering pass. No pull request for one was found.

### The options, from cheapest to deepest

| Technique | Source | What Bevy needs | Licence of what can be copied |
|---|---|---|---|
| Two-lobe specular. Skin is lit by two GGX lobes, one soft and one tight, mixed by a weight. | Unreal's Subsurface Profile model calls them Roughness 0, Roughness 1 and Lobe Mix ([UE docs](https://dev.epicgames.com/documentation/en-us/unreal-engine/subsurface-profile-shading-model-in-unreal-engine)) | Shader only. One more GGX lobe per light, in an extended material's fragment shader. | The idea is free to use. Unreal's code is under the Unreal EULA and must not be copied. |
| Specular occlusion from the authored maps, on direct and indirect light | Lagarde and de Rousiers 2014 ([Moving Frostbite to PBR](https://seblagarde.wordpress.com/2015/07/14/siggraph-2014-moving-frostbite-to-physically-based-rendering/)). Cone-based occlusion with bent normals in GTAO ([Jimenez et al. 2016](https://www.activision.com/cdn/research/Practical_Real_Time_Strategies_for_Accurate_Indirect_Occlusion_NEW%20VERSION_COLOR.pdf)) | Shader only. A baked bent-normal map is one more texture. | Published formulas. Bevy's own line is MIT or Apache 2.0. |
| Micro-shadowing. The ambient occlusion map also darkens direct light in cavities, more strongly at grazing light. | "BRDF Micro Shadowing" in "The Technical Art of Uncharted 4" by Brinck and Maximov ([SIGGRAPH 2016 page](http://advances.realtimerendering.com/other/2016/naughty_dog/index.html)) | Shader only | Published idea. |
| Cavity maps made from the normal map | Call of Duty: WWII ([Chan, SIGGRAPH 2018](https://advances.realtimerendering.com/s2018/index.htm)) | Offline bake, then shader only | Published idea. |
| Pre-integrated skin with a lookup table computed from the Burley profile instead of a sum of Gaussians | This is a suggestion that joins Penner's method with Burley's profile ([Christensen and Burley 2015](https://graphics.pixar.com/library/ApproxBSSRDF/)) | Shader only, plus a small lookup texture | Own code. |
| Burley normalized diffusion in screen space | Burley's profile ([Burley 2015](https://blog.selfshadow.com/publications/s2015-shading-course/), [Christensen and Burley 2015](https://graphics.pixar.com/library/ApproxBSSRDF/)). Golubev's real-time version for Unity HDRP ([SIGGRAPH 2018 Advances](https://advances.realtimerendering.com/s2018/index.htm)). Unreal's Burley subsurface profile runs as a screen-space post-process and needs TAA ([UE docs](https://dev.epicgames.com/documentation/en-us/unreal-engine/subsurface-profile-shading-model-in-unreal-engine)). Unreal's newer Substrate system still uses this screen-space diffusion when a slab's "Use Subsurface Diffusion" option is on ([Hillaire in the Substrate thread](https://forums.unrealengine.com/t/substrate-feedback-thread/691314)) | A new pass and an extra render target. The skin's diffuse light must be kept apart from its specular light. A skin mask is also needed. Depth comes from the existing prepass. | Published method. Unity's code is Unity-only and Unreal's is under its EULA, so kjk writes its own. |
| Texture-space diffusion. The skin's light is rendered into its UV layout, blurred there, and read back. | d'Eon and Luebke ([GPU Gems 3, chapter 14](https://developer.nvidia.com/gpugems/gpugems3/part-iii-rendering/chapter-14-advanced-techniques-realistic-real-time-skin)) | A new pass and one UV-space render target for each hero head | Published method. |
| Ray-traced transmission through thin parts | The Callisto Protocol shipped ray-traced transmission on consoles ([Jimenez and Petersen, SIGGRAPH 2023 Advances](https://advances.realtimerendering.com/s2023/)) | Hardware ray tracing and new passes | Published method. |
| Hybrid ReSTIR path tracing for single scattering, with a diffusion profile for multiple scattering | NVIDIA, SIGGRAPH 2025 Advances ([course page](https://advances.realtimerendering.com/s2025/), [slides](https://advances.realtimerendering.com/s2025/content/sss-siggraph-2025-advances-published.pdf)) | Hardware ray tracing, a denoiser and new passes | Published method. The slides could not be read as text for this note. |

### How a Burley pass fits Bevy without rewriting the main pass

A screen-space diffusion pass needs the skin's diffuse light on its own. Bevy's main opaque pass writes one colour target. Two ways around this were found.

1. Patch the main pass so that the skin material writes its diffuse light to a second colour target. kjk already vendors `bevy_render`, so this is possible, but it touches shared code.
2. Draw the hero head twice. A small extra pass, run after the depth prepass, draws only the head's diffuse light into an offscreen target. A compute pass blurs it with the Burley profile, using depth to keep the blur on the skin. The main pass then draws the head's specular light and adds the blurred diffuse light, read at the same screen position. The extra draw costs little, because only one or two hero heads are on screen in a conversation.

The second way is a suggestion for this note. It keeps Bevy's main pass untouched.

### Which skin shading would look best

The combination that shipped digital humans use today is screen-space Burley diffusion with two-lobe specular. Unreal's MetaHumans use it ([UE docs](https://dev.epicgames.com/documentation/en-us/unreal-engine/subsurface-profile-shading-model-in-unreal-engine)), and so does Unity HDRP ([HDRP manual](https://docs.unity3d.com/Packages/com.unity.render-pipelines.high-definition@17.2/manual/skin-and-diffusive-surfaces-subsurface-scattering.html)). Ray-traced methods look better on ears and nostrils, but they need ray tracing on every target machine.

The recommended stack for Bastila in kjk is this.

1. Screen-space Burley diffusion, as a new pass, with the double-draw method above.
2. Two-lobe GGX specular, as a shader change.
3. Specular occlusion and micro-shadowing from the authored cavity and occlusion maps, on direct and indirect light, as a shader change.
4. Light through the ears and nostrils from the thickness map, with Bevy's diffuse transmission or a custom term.
5. Bevy's own contact shadows, tuned for the face. They darken the eye sockets under the lids and the skin under the nose.
6. A pre-integrated table built from the same Burley profile, as the fallback for low settings and for heads seen from far away.

Steps 2 to 6 are shader-only or already exist. Step 1 is the one new pass.

### Light around a face

The shader is only half of a photoreal face. Games that look photoreal in conversation light their characters per shot.

- The Order: 1886 built "a film-style shot lighting system" for its real-time cinematics. Its lights were tuned for each camera cut ([Phail-Liff and Andreason, SIGGRAPH 2015](https://history.siggraph.org/learning/melton-and-mustaches-the-character-art-and-shot-lighting-pipelines-of-the-order-1886)).
- BioWare's talk on cinematic character lighting in Star Wars: The Old Republic (GDC 2011) set three goals. These were meeting the artistic vision, making characters stand out, and automating good lighting in cinematics ([slide summary](https://github-wiki-see.page/m/SWTOR-Slicers/WikiPedia/wiki/GDC-2011-Cinematic-Character-Lighting-in-SWTOR)).
- Naughty Dog gave a GDC talk on the differences between in-game and cinematic lighting in The Last of Us ([GDC Vault](https://gdcvault.com/play/1020475/contactUs)).

A dialogue light rig for kjk would place a key light, a softer fill, a rim light that separates the head from the background, and a catchlight for the eyes. The rig would follow the dialogue camera. Ambient light from Bevy's light probes or environment maps keeps the shadow side of the face from going flat. These are lights and probes, not new passes.

## 8. Triangle budgets for a hero character

Studios rarely publish these numbers. The one complete primary source found is Epic's MetaHuman specification.

### MetaHuman levels of detail

Epic gives vertex counts, not triangle counts ([MetaHuman platform and LOD specifications](https://dev.epicgames.com/documentation/en-us/metahuman/platform-support-and-lod-specifications-for-metahumans)). Epic says not every MetaHuman uses exactly these numbers (same page).

| Level of detail | Face vertices | Face joints | Face blendshapes | Body vertices | Hair card vertices |
|---|---|---|---|---|---|
| 0 | 24,000 | 713 | 669 | 30,500 | 30,000 |
| 1 | 12,000 | 529 | none | 7,600 | 15,000 |
| 2 | 6,000 | 397 | none | 3,350 | 10,000 |
| 3 | 2,500 | 283 | none | 1,507 | 3,000 |
| 4 | 1,300 | 84 | none | none listed | 1,500 |

The same page lists 50,000 hair strands at level 0, and 10,000 facial hair strands with 15,000 facial hair card vertices. It gives no counts for the eyes, teeth or lashes. A closed triangle mesh has about two triangles per vertex, so a 24,000-vertex face is roughly 48,000 triangles. That ratio is an estimate, not Epic's number.

### Other numbers

- Crytek's Marius in Ryse: Son of Rome (2013) was reported as 85,000 polygons for the whole character, down from about 130 million in the sculpts. The figure comes from a GDC talk by Abdenour Bachir, as reported by a news site, not from the slides ([DualShockers](https://www.dualshockers.com/ryses-armor-compared-between-130-million-polygons-per-character-and-the-final-85000-on-xbox-one/)).
- Bastila's KOTOR face mesh has 784 triangles. The TCS Bastila V7.1 mod's face has 12,544 triangles. Its whole head model has 61,965 vertices, and most of those are in separate hair strands ([docs/research/2026-11-18-kotor-head-mods.md](docs/research/2026-11-18-kotor-head-mods.md)).

### What the numbers mean for Bastila

MetaHuman's 24,000-vertex face is driven by 713 joints and 669 blendshapes. Bastila's face is driven by 16 bones. Vertices beyond what 16 bones can bend add a smoother outline and room for the eyelid and lip edges, but no new expression. Fine detail belongs in the normal map.

A face of 10,000 to 25,000 triangles sits between MetaHuman's level 1 and level 0. That is enough for a smooth silhouette in close-up. Hair cards of 15,000 to 30,000 vertices match MetaHuman's levels 1 and 0. These ranges are suggestions drawn from the table, not measured budgets.

## 9. Measuring likeness

On 2026-12-19 David decided that he judges the likeness himself, by eye, on side by sides rendered in kjk next to her KOTOR head. The identity-embedding protocol below is kept as background and is not the test.

### How papers measure identity

- ArcFace is the standard face recognition embedding ([Deng et al., arXiv 1801.07698](https://arxiv.org/abs/1801.07698)).
- FaceLift measures identity as ArcFace distance, computed through the DeepFace library ([FaceLift paper](https://arxiv.org/html/2412.17812v2)). DeepFace is MIT, but each model it wraps keeps its own licence ([DeepFace](https://github.com/serengil/deepface)).
- PuLID reports "Face Sim.", the cosine similarity of CurricularFace embeddings. It uses a different network for evaluation than for training ([PuLID paper](https://arxiv.org/html/2404.16022v2)).
- InsightFace's ArcFace models and AdaFace's models are both non-commercial ([InsightFace](https://github.com/deepinsight/insightface), [AdaFace LICENSE](https://github.com/mk-minchul/AdaFace/blob/master/LICENSE)). Using them only to measure, without shipping them, is the use their licences are closest to.
- MediaPipe Face Landmarker gives 478 3D landmarks and 52 blendshape scores per face ([MediaPipe docs](https://developers.google.com/edge/mediapipe/solutions/vision/face_landmarker)). MediaPipe's code is Apache 2.0 ([repo](https://github.com/google-ai-edge/mediapipe)). The model bundle's own licence was not on the page.

### A protocol that fits a game character

A face recognition network was trained on photos. Its absolute score between a 2003 game render and a photoreal render will be low. A ranking works better than an absolute score.

1. Render every KOTOR human head in kjk with the same camera and flat light. kjk's head study already has 179 heads in its average set ([docs/research/2026-11-18-kotor-head-meshes.md](docs/research/2026-11-18-kotor-head-meshes.md)).
2. Render the new Bastila the same way.
3. Compute the embedding of each render. Rank all KOTOR heads by similarity to the new Bastila.
4. The new head passes when the original Bastila ranks first, at the front, three-quarter and profile views.
5. Repeat the check with landmark distances. Normalise them by the distance between the eye centres, which is the usual normalised mean error.

This protocol is a suggestion for this note. It turns "does it look like her" into a number that can be checked at every step. It still does not replace a look by David in the engine.

## 10. Prior art

### KOTOR mods

kjk's mod survey already covers the Bastila heads ([docs/research/2026-11-18-kotor-head-mods.md](docs/research/2026-11-18-kotor-head-mods.md)).

- Improved Bastila Head by Darth_Tempust aims at Bastila as painted on the game's cover. Its page says it is fully weighted for talking and facial expressions. It may not be used without the author's permission ([Deadly Stream](https://deadlystream.com/files/file/2090-improved-bastila-head/)).
- TCS Bastila V7 by TheChadSurvivor remodels Bastila. Its model files must never be reuploaded ([Nexus Mods](https://www.nexusmods.com/kotor/mods/1745)).
- Detran's UHD Bastila retextures TheChadSurvivor's model ([Nexus Mods](https://www.nexusmods.com/kotor/mods/1538)).

These mods are reference only. Nothing from them may go into kjk's asset.

### Official remasters and remakes

- BioWare rebuilt many Mass Effect Legendary Edition assets from their original high-poly sculpts. The team spent "a significant amount of time" on the skin, hair and eye shaders. Its stated goal was "staying true to the original aesthetics of the trilogy" ([Jay Ingram, 2021-04-13](https://blog.playstation.com/?p=348114)).
- Bluepoint's lead character artist on Demon's Souls (2020) said the team studied FromSoftware's 2008 concept art. It kept the characters' proportions close to the originals. He described the work as "riding that fine line of adding detail and form to characters that were ambiguous in the original" ([80.lv, 2021-06-22](https://80.lv/articles/demon-s-souls-how-to-make-a-great-remake)).
- Resident Evil 2's remake scanned real models for its heroes' faces ([Kotaku](https://kotaku.com/the-faces-behind-resident-evil-2s-remake-characters-1827440505)). kjk must not take that route, as section 11 explains.
- No primary source on how Final Fantasy VII Remake rebuilt its characters was found.

The lesson from Mass Effect and Demon's Souls is the same. Both kept the original's proportions and added detail inside them. That matches the rule that the new head keeps KOTOR's bones and their rest positions. Official art is reference only. Nothing from it may be copied into the assets.

## 11. Avoiding the likeness of a real person

The new face must be Bastila, the game character, and not any real actress or model.

- No photo of a real person goes into any step. That includes the voice actress, the cover art's model if one existed, and lookalikes.
- No real person's name goes into any prompt.
- The identity adapters of section 1 fill a weak embedding with faces from their training photos. They are the most likely way for a real face to slip in. That is one more reason to use whole-image editors on kjk's own renders.
- Every approved reference image can be run through a reverse image search by hand. A close match to a real person sends the image back.
- The EU AI Act defines a deep fake as AI-made content "that resembles existing persons" and "would falsely appear to a person to be authentic". Article 50 applies from 2026-08-02 ([Article 50](https://artificialintelligenceact.eu/article/50/)). A fictional character is not an existing person. A face that came out looking like a real actress could fall under it. This is a reading of the text, not legal advice.

## 12. Pipelines, from cheapest to deepest

All three pipelines start from the KOTOR head and kjk renders of it. All three end with a skinned head on KOTOR's own head bones. The steps that protect animation and lip sync are marked "Protects animation".

### Pipeline A. Remastered maps on a subdivided KOTOR head

This is the cheapest path. It keeps the most of the original, because it keeps the original mesh.

1. Render the KOTOR head in kjk at the front, three-quarter and profile views, under flat light.
2. Make photoreal references with Nano Banana Pro or Qwen-Image-Edit-2511, one view at a time, with the front image as a second reference (section 1).
3. Check identity between the views and against the KOTOR renders (section 9).
4. Subdivide the face mesh twice, to about 12,500 triangles. Interpolate the skin weights with the same subdivision. Protects animation, because each new vertex follows the same bones as the old vertices around it.
5. Sculpt the subdivided head toward the references. Leave the region around the mouth bones in place. Protects animation, because the bone rest positions do not change.
6. Project the references onto the new UVs. Delight them with Marigold IID. Bake cavity, ambient occlusion and thickness maps. Add pore detail from CC0 sources.
7. Rebuild the hair and hairbangs as card meshes on the same dangly nodes. Protects animation, because the dangly simulation and node names stay the same.
8. Use the shader-only skin layers (two-lobe specular, specular occlusion, micro-shadowing, transmission, contact shadows).

The limit of this path is the mesh. A subdivided low-poly head keeps some of its flat planes. The UVs may also need a new layout for 2K or 4K textures.

### Pipeline B. A new hero head on a new topology, with KOTOR's weights transferred

This is the middle path. It gives a properly modelled head while keeping the rig.

1. Steps 1 to 3 of pipeline A.
2. Build a blockout with TRELLIS.2 (MIT) from the front reference, or fit a head with FaceBuilder to the three references. Use either only as a shape guide.
3. Sculpt the final head in Blender. Place it so that KOTOR's 16 bones sit where they belong in it (lips at the mouth bones, brows at the brow bones). Protects animation.
4. Model a game topology of 10,000 to 25,000 triangles with loops around the eyes and the mouth. Wrap it onto the sculpt with Faceform Wrap or trimesh's non-rigid registration.
5. Transfer skin weights from KOTOR's face mesh with Robust Skin Weights Transfer. Cap each vertex at 4 bones. Protects animation.
6. Play `talk`, `tlknorm`, `pause1` and `listen` on the head in kjk and look at the mouth shapes and the blinks. Fix weights by hand where the lips tear or the lids clip. Protects animation.
7. Bake the normal, cavity, ambient occlusion and thickness maps from the sculpt. Project and delight the albedo from the references. Author roughness by hand.
8. Model new eyes with a cornea, an occlusion shell, a lacrimal strip and lash cards. Model teeth and a tongue on the existing tongue bones. Protects animation, because KOTOR's tongue is skinned to `f_tonguetip_g` and `f_jaw_g`.
9. Make hand-authored hair cards for the buns, the hairline and the two strands, on the dangly nodes.
10. Use the shader-only skin layers, and light the dialogue with a key, fill, rim and catchlight rig.

### Pipeline C. The hero head with full photoreal shading

This is the deepest path. It is pipeline B plus the one new render pass and the lighting work.

1. All steps of pipeline B, with 4K maps and a baked bent-normal map.
2. Add the screen-space Burley diffusion pass with the double-draw method (section 7). This is the one engine change.
3. Keep the Burley-based pre-integrated table as the fallback for low settings.
4. Add a per-camera dialogue light rig in the spirit of The Order: 1886, with light probes for the shadow side.
5. Optional later steps are wrinkle maps driven by how far the face bones move, in the spirit of Unity's Enemies, and peach fuzz.
6. Judge the result in kjk next to the original KOTOR head, and with the identity ranking of section 9.

## What could not be checked

- The full Unreal Engine EULA was behind a bot check. The MetaHuman licence FAQ was read instead.
- Tripo's terms and help pages refused automated access.
- Epic's documentation pages for the eye shading model and the Hair Card Generator plugin did not render their text.
- The slides of Golubev's SIGGRAPH 2018 talk and NVIDIA's SIGGRAPH 2025 subsurface talk could not be read as text. Only their course pages were read.
- No GDC or SIGGRAPH talk with a shipped hero character's head and hair triangle counts was found, apart from Epic's MetaHuman specification.
- No primary source on Final Fantasy VII Remake's character rebuild was found.
- The Rodin terms page shows no revision date.
