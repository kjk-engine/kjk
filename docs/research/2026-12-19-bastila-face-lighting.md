# Lighting a photoreal Bastila face

Research note, 2026-12-19. Nothing was built, run or committed for it.

David wants a photoreal hero Bastila Shan, with authored maps and a real skin shader. A photoreal face depends on the light that falls on it as much as on its shader. This note answers four questions. What light does a character receive in kjk today? How do shipped games light faces in conversations? What are the smallest changes in kjk that would light a face well? In what order should they be made?

Another research covers the skin shader itself. This note covers only the light that reaches the skin.

David decided on 2026-12-19 that Bastila ships as a mod that forces Enhanced lighting. So this note covers Enhanced lighting only. Classic lighting is out of scope, and no change below has a Classic fallback.

The code was read on `remaster/main` at commit `8f792d59d`, in the worktree `.claude/worktrees/remaster-main`. On that branch the main surface shader is `crates/game_render/src/odyssey.wesl`, not `crates/game/src/odyssey.wesl`. The paths below are relative to that worktree unless they name `head-paint`. The file `slices/remaster-main-rules.md` does not exist in that worktree. The lighting plan, `docs/LIGHTING-PLAN.md`, was read in its place. Where the plan and the code disagree, this note follows the code.

## Summary

- A face in kjk today is lit by the area's lamps with a plain Lambert term, and by an ambient term. Under Enhanced lighting the ambient is a six-sided light probe value taken at one point of the body.
- No light in kjk makes a highlight on a face, except the lights of a fight (blades, bolts and Force powers). Under Enhanced lighting the face also mirrors the environment map.
- Nothing casts a shadow on a character's own body. The nose casts no shadow on the cheek, the brow none into the eye socket, and the chin none on the neck. Other characters' shadows do fall on a face.
- The dialogue camera adds no light. It films the face from KOTOR's own positions with a 55 degree field of view. In a close-up the speaker's head is about 0.65 m from the camera and fills about 40% of the screen's height.
- Shipped games add lights for conversations. Those lights reach only the characters, and the environment keeps its own look. They also give the hero's head its own high-resolution shadow, add short screen-space shadows for the small folds of the face, and dim the shine of the skin and the eyes where the light is blocked.
- The recommended first change is a key and rim light that follow the dialogue camera and reach only the two characters it films. kjk already has a light kind that reaches characters and not the rooms' lightmapped surfaces, so this changes nothing in an area outside conversations.

## 1. What lights a character in kjk today

### The light list

- The area's lamps go to the shader in one list of at most 32 lights. When an area has more, the 32 nearest the camera win (`crates/game/src/lights.rs:32-34`).
- Each lamp has a dynamic type. A static mesh takes only the lamps meant for everything (`LIGHT_DYNAMIC_ALL`). A moving mesh, such as a character, takes every lamp in the list (`crates/game_render/src/odyssey.wesl:1654-1658`). The rooms' lightmapped surfaces never take a lamp at all, because the lamp's light is already in their lightmap (`crates/game/src/lights.rs:95-99`).
- Some KOTOR lamps are made for people only (dynamic type 2). The Taris cantinas' lamps `m02ae_09a` and `m03ae_09a` are such lamps. They light the characters and not the baked rooms (`crates/game/src/lights.rs:101-108`). This is close to the "lighting channels" of other engines, and the recommended changes below reuse it.
- Whether a lamp reaches a mesh is decided once for the whole mesh, from the mesh's origin. The lamp's light then fades out over the last tenth of its radius (`odyssey.wesl:1562` and `:1674`). A head therefore takes all of a lamp or none of it.

### The lamp term

- Each lamp adds a Lambert term: the lamp's colour, times its multiplier, times a falloff, times the cosine between the surface's normal and the direction to the lamp (`odyssey.wesl:1674-1696`). The falloff is `r² / (r + d)²`, where `r` is the lamp's radius and `d` the distance to it.
- A lamp marked "ambient only" adds its colour to the ambient sum with no direction.
- The lamp term adds no highlight. The loop adds only to the diffuse sum (`odyssey.wesl:1694`). The head-paint branch's note on the skin found the same thing on 2026-11-30: "Ordinary lamps give no highlight in any mode" (`head-paint: docs/research/2026-11-30-skin-look-in-kjk-plan.md:77`).
- The ambient sum and the diffuse sum are added on gamma-encoded values and stopped at 1 (`odyssey.wesl:1793`). So a lit cheek can never be brighter than its own texture colour before the highlight is added. A strong key light therefore flattens the lit side of the face to the texture, and the shape of the cheek is lost there.
- Under Enhanced lighting the frame is linear after this point (`crates/game/src/rolloff.rs:1-18`). The character's own light sum is still the clamped gamma-space sum.

### The ambient term

- Under Enhanced lighting a character takes the light probes' light in place of the area's flat ambient colour (`odyssey.wesl:1489-1531`, the probe part at `:1494-1506`). A probe holds six colours, one for each of the six axis directions. The shader weighs the six by the surface's normal (`crates/game/src/light_probes.rs:1-30`, `crates/game_render/src/odyssey_probes.wesl:28`). This is the only ambient that follows the face's shape.
- Probes stand 1 m above the walkable floor on a 1 m grid (`light_probes.rs:95-97`). Each frame a model takes the blend of the probes within 1.6 m of the point 1 m above its origin (`light_probes.rs:121` and `:126`). A head hung on a body takes the body's light (`docs/LIGHTING-PLAN.md`, step 5). So the whole face is lit by one six-sided value taken at chest height.
- The probe light never falls below 35% of the flat ambient (`PROBE_FLOOR`, `crates/game_render/src/odyssey_bindings.wesl:229`).
- Under the Ultra ray-traced global illumination, the probe value is mixed with a ray-traced irradiance sample taken at each pixel (`odyssey.wesl:1508-1518`). That is off by default (`display.rt_gi` is false, `crates/game/src/settings.rs:1441`).

### Shadows on a character

- The Shadows setting has four values: Off, Low, High and Ultra. High is the default (`crates/game/src/shadows.rs:626-648`, `settings.rs:1423`).
- At High, the 12 characters nearest the camera cast from their own meshes into a shadow atlas. Each gets a tile of 256 by 256 texels under each of the 3 lights that light it most (`shadows.rs:46`, `:299` and `:303`). The other characters cast from their ragdoll capsules, 15 capsules for a humanoid.
- At Ultra, one ray per pixel goes toward each light, against the characters' and placeables' own meshes (`shadows.rs:643-647`).
- A character never casts a shadow on itself, at any setting. The shader leaves the pixel's own character out of the casters it traces (`crates/game_render/src/odyssey_shadows.wesl:255-257`). The ray of Ultra rejects every hit on the pixel's own model (`crates/game_render/src/odyssey_ray_shadows.wesl:227` and `:350`). The lighting plan says this was on purpose, because a capsule is too coarse to shadow its own body (`docs/LIGHTING-PLAN.md`, step 2).
- So no part of the face shadows another part. The light of a lamp above the head reaches the eye sockets, the underside of the nose and the neck under the chin, as long as those surfaces face it.
- Lamps are not stopped by walls on their way to a character. A wall is tested only for a fight's light under Ultra (`odyssey_shadows.wesl:498-501`).

### Contact shadows and ambient occlusion

- Under Enhanced lighting there is a screen-space contact shadow, on by default (`display.contact_shadows`, `settings.rs:1434`). It marches 3 to 6 steps through the depth prepass over 0.32 to 0.65 m and fades out between 12 and 22 m from the camera (`crates/game_render/src/odyssey_contact_shadow.wesl:11-35`).
- On a character the march follows one direction: the strongest direction of the character's probe light (`room_lights`). It then darkens the whole lit colour, except the surface's own glow, by 45% to 65% of what it finds (`odyssey.wesl:2240-2252`). It does not follow any one lamp.
- The march reads the depth prepass. Under multisampling, which the default, Low and High presets use, the depth prepass is often not drawn (`docs/PREPASSES.md`). So the contact shadow is mostly seen under TAA, DLSS and kjk's upscaler.
- Screen-space ambient occlusion exists and is off by default (`display.ambient_occlusion`, `settings.rs:1432`). It runs only under Enhanced lighting with TAA, DLSS or kjk's upscaler. It darkens only the room's light (the flat ambient, the probe light and the lightmap) and never a lamp's light (`crates/game/src/ambient_occlusion.rs:1-15`).

### Shine and its occlusion

- Under Enhanced lighting with PBR on, a character mirrors the area's environment map. The reflection is scaled by how bright the surface's own light is (`env_vis`, `odyssey.wesl:2436-2457`). A dark eye socket therefore mirrors less. This is the only specular occlusion a face has today, and it comes from the light, not from the face's shape.
- The contact shadow also dims the highlights (`odyssey.wesl:2415-2419`).
- A fight's light adds a wrapped diffuse term, which keeps 30% on a surface turned away (`COMBAT_WRAP`, `crates/game_render/src/odyssey_fight_lights.wesl:68-83`), and a highlight.

### What the head-paint branch adds

- The head-paint branch compiles our head's material with `OUR_SKIN` (`head-paint: crates/game/src/material.rs:4287`).
- Under Enhanced lighting, `OUR_SKIN` replaces each lamp's cosine with a skin term that reads the face's zones from the texture bound in the lightmap's place (`skin_facing`, `head-paint: crates/game/src/odyssey.wesl:5085-5090`). It adds a warm band along the edge between light and shadow (`SKIN_BAND`, `:369-371`).
- It tints the ambient by zone: rose on the cheeks, nose and ears, mauve round the eyes, red on the lips and olive on the jaw (`skin_shadow_colour`, `:5201-5204`).
- It darkens the rim of the face as it turns away from the camera (`SKIN_RIM`, `:5207-5212`).
- With `OUR_SKIN_BUMP` it adds a highlight from each lamp (`skin_highlight`, `:5106-5110`). That is the only lamp highlight in kjk.
- The character designer's head stage, `cghead_light`, has no ambient light at all. Its light list is made with `LightList::of`, which never sets the Enhanced flag. So the designer draws without Enhanced lighting whatever the option says, and a mod that forces Enhanced lighting in areas does not force it there (`head-paint: docs/research/2026-11-30-skin-look-in-kjk-plan.md:68-70`, and `crates/game/src/gui_scene.rs:1696` on `remaster/main`). Any face lighting tied to Enhanced lighting will not show in the designer.

### How the dialogue camera frames a face

- The dialogue camera follows KOTOR's own order. A line is filmed from its camera model's clip if it has one, else from a placed camera of the area, else from KOTOR's dialog camera (`crates/game/src/play_view.rs:4599-4633`).
- The dialog camera has three shots: the close-up of the speaker, the shot over the listener's shoulder, and the wide two-shot (`play_view.rs:4557-4559`). Its vertical field of view is 55 degrees in every shot (`play_view.rs:4548`).
- In the close-up, the camera aims at a point 0.2 m in front of the speaker's head, toward the listener, and 0.04 m below it. The camera stands 0.5 m behind that point, turned 30 degrees off the line between the two (`play_view.rs:5176-5184`). The speaker's head is therefore about 0.65 m from the camera. At 55 degrees the frame is about 0.68 m tall at that distance. A head about 0.25 m tall fills about 40% of the screen's height. That is about 400 pixels at 1080p and about 800 pixels at 4K.
- A talk clip's close-up pull-back (`CU_PB_Range` in `dialoganimations.2da`) moves the camera farther back (`play_view.rs:4837-4866`).
- No light is added, moved or changed during a conversation. Nothing in `dialogue_view.rs` or `play_view.rs` touches the light list.


## 2. How shipped games light faces in conversations

A research agent read the primary decks and papers it could download. They were the Activision GDC 2013 deck with its speaker notes, the GTAO paper, the Frostbite PBR course notes, both Naughty Dog SIGGRAPH 2020 decks, the Bend Studio deck and its code, the Uncharted 4 technical art notes, the talk paper of The Order: 1886, the Unity digital human's source and Unreal's documentation. Where a line comes only from a talk's title, a modder or a forum, it says so.

No primary source on lighting was found for Mass Effect 1 to 3, Mass Effect Andromeda, Dragon Age Inquisition, Cyberpunk 2077, the two Star Wars Jedi games, God of War, Hellblade, Death Stranding or Alan Wake 2. The two Jedi games run on Unreal Engine 4, so Unreal's own tools below are the closest description of what they had. The dialogue talks of The Witcher 3 and Baldur's Gate 3 could not be watched, so what this note says of their lighting comes from modders.

### Dedicated conversation lights

- **The Last of Us Part II.** Naughty Dog keeps two lighting jobs apart. Level lighting lights the environment. Cinematic lighting "provides lighting on characters in cutscenes" (Mari Wang and Abhishek Arora, "Advances in Real-time Cinematics in TLoU2", SIGGRAPH Asia 2020, https://s3.amazonaws.com/nd.images/research/RealTimeCinematics_TLoU2.pptx). Shadowed runtime lights are "one of the more expensive features", so the lighters keep each light's radius and cone very tight. A light has attributes that choose what it touches. One makes a light skip hair, and another makes it light only hair.
- **The Order: 1886.** Its cinematics were lit with "thousands of dynamic lights", grouped into light sets. A timeline turned each set on and off at each camera cut. A rig could be copied to another shot, and each shot could keep several takes (Phail-Liff and Andreason, "Melton and Mustaches", SIGGRAPH 2015, https://history.siggraph.org/wp-content/uploads/2022/10/2015-Talks-Phail-Liff_Melton-and-Mustaches-The-Character-Art-and-Shot-Lighting-Pipelines-of-The-Order-1886.pdf). This is the clearest primary description of per-shot key, fill and rim lights in a shipped game.
- **The Witcher 3.** Piotr Tomsinski's talk covers the dialogue generator, which makes a first pass of cameras and animation from the actors, the scene's instructions and the voice (GDC 2016, https://www.gdcvault.com/play/1022988/The-Witcher-3-Wild-Hunt). Its description does not mention lighting. Modders report that each scene file carries a list of scene lights and a camera light setup of two lights, `sceneLight0` and `sceneLight1` (https://forums.cdprojektred.com/forum/en/the-witcher-series/the-witcher-3-wild-hunt/mod-discussions/10922951-what-controls-window-lights). Cutscenes also blend an environment definition of their own over the area's. A mod reports turning off a "fake backlight" in 988 scene files. So The Witcher 3 most likely adds two lights that follow the dialogue camera and blends a scene environment over the area. CD Projekt RED has not published this.
- **Baldur's Gate 3.** Jason Latino's GDC 2024 talk on Larian's cinematics was not readable past its description (https://gdcvault.com/play/1034616/Larian-Cinematics-A-Top-Down). A lighting mod describes the game's "excessively bright rim lights, harsh key lights" in dialogue, and offers a slider for the extra lights the game adds in dialogues and cutscenes (https://www.nexusmods.com/baldursgate3/mods/19337, read through a search snippet). So Baldur's Gate 3 adds key and rim lights to its dialogues too.
- **Star Wars: The Old Republic (BioWare).** Ben Cloward and Aaron Otstott's GDC 2011 talk, "Cinematic Character Lighting in Star Wars: The Old Republic", lists gradient lighting, rim lighting and "automatic camera and light positioning" (https://www.gdcvault.com/play/1014360/Cinematic-Character-Lighting-in-STAR). Its stated goal was "cinematic-quality lighting... without requiring any manual light setup". The slides could not be opened. This is the closest known source to what kjk needs, because SWTOR, like KOTOR, has thousands of generated conversations.
- **Mass Effect.** No primary source was found. A Legendary Edition mod, MELLO, says the remaster lost lighting that the first game turned on for specific conversations, and puts it back (https://www.nexusmods.com/masseffectlegendaryedition/mods/1500).
- **Unreal's lighting channels.** Unreal has 3 lighting channels, and Epic says they are "primarily intended for cinematic use" (https://dev.epicgames.com/documentation/en-us/unreal-engine/using-lighting-channels-in-unreal-engine). A light on channel 2 lights only the meshes on channel 2. Epic measured the lighting pass at 0.42 ms with channels off and 0.53 ms with them on, on a Radeon 7870 at 1080p with one directional light.

The sources show three ways of keeping an area's look while a face gets its own lights. The first is a light that reaches only the characters, through lighting channels or light attributes. The second is a light with a tight radius and a tight cone. The third is a scene environment blended over the area's, so that only some of its terms change.

### Character-only and per-character shadow maps

- **Unreal's inset and cinematic shadows.** A component with `bCastInsetShadow` renders "a per-object shadow that gives higher effective shadow resolution". `bCastCinematicShadow` does the same and is "useful for cinematic character shadowing" (https://docs.unrealengine.com/4.26/en-US/API/Runtime/Engine/FPrimitiveSceneProxy/bCastCinematicShadow/index.html). A per-object shadow is fitted to the object's bounds. A third-party wiki of Unreal's console variables gives `r.Shadow.TexelsPerPixel` as 1.27, the ratio of shadow texels to the object's screen pixels, and `r.Shadow.MaxResolution` as 2048 (https://indxzero.github.io/ue544cvarwiki/articles/r.shadow.texelsperpixel). So a head that fills the screen gets a shadow map of up to 2048 texels a side.
- **Unreal 5's virtual shadow maps.** They replace the inset shadows. Each light's map is 16,384 texels a side, in pages of 128 by 128. A directional light's finest level covers about 64 cm (https://dev.epicgames.com/documentation/en-us/unreal-engine/virtual-shadow-maps-in-unreal-engine).
- **Activision, "Next-Generation Character Rendering".** Jorge Jimenez compared hard shadows, PCF and PCSS on a face. He says a "variable penumbra (via PCSS)... is really a key ingredient for proper face self shadowing" (GDC 2013, https://www.iryoku.com/downloads/Next-Generation-Character-Rendering-v6.pptx). A fixed soft filter "almost completely remove[s] contact shadows", and a hard shadow shows the eyelashes as hard lines. The eyeballs are left out of the shadow map, so that they do not block the light that enters the eye. The demo ran at 74 fps at 1080p on a GeForce GTX 560 Ti.
- No primary source gave a resolution for Naughty Dog's or Frostbite's character shadows.

### Contact shadows and screen-space shadows

- **Bend Studio, Days Gone.** Each pixel traces toward the light's position on the screen. A 60-sample shadow, 60 pixels long, over the whole screen at 1440p on a PS5 costs 0.19 ms (Graham Aldridge, SIGGRAPH 2023, https://www.bendstudio.com/blog/inside-bend-screen-space-shadows/, deck and code on the same site). The code's defaults are 60 samples, a surface thickness of 0.005 and a shadow contrast of 4. Days Gone also writes a small depth offset of about ±8 cm per material, so that flat surfaces cast small shadows.
- **Unreal's contact shadows.** A light's contact shadow length is a share of the screen, where 1 is the whole screen. Epic's examples use 0.1. The number of samples is fixed, so a longer trace is noisier but not dearer (https://dev.epicgames.com/documentation/en-us/unreal-engine/contact-shadows-in-unreal-engine). With virtual shadow maps they are mostly not needed.
- **Unity HDRP's contact shadows.** The length is in metres, and the sample count is a setting (https://docs.unity3d.com/Packages/com.unity.render-pipelines.high-definition@17.3/manual/reference-contact-shadows-override.html). The page gives no defaults.
- **The Last of Us Part II.** Naughty Dog traces a cone through the depth buffer toward the probes' dominant light, with 4 jittered samples resolved by TAA. It is used only for the self-shadowing of moving objects. It raised the cost of the full-resolution ambient occlusion pass on a base PS4 at 1080p from about 1.15 ms to about 1.27 ms (Hawar Doghramachi, "Lighting Technology of The Last of Us Part II", SIGGRAPH 2020, https://s3.amazonaws.com/nd.images/research/2020_siggraph/LightingTechTlou2.pptx). Capsules had been tried for self-shadowing first, and gave "significant artifacts".

### Eye occlusion and eye shadow

- **Activision.** The eyelids and lashes block the eye's reflections through a baked reflection-occlusion map. The shader shifts the map's lookup a little with the view direction: `texcoord -= 0.14 * viewW.xy; texcoord -= 0.01 * normalT` (Jimenez, GDC 2013). Screen-space reflections then add the nose and the lids to the eye's reflection. Screen-space ambient occlusion "improves the situation, especially for the eyes, but it is still not enough".
- **Unity, The Heretic.** The eye's occlusion is worked out in the shader from a polygon of markers that ride on the eyelids. The default darkens the eye's colour by up to 65% (`asgModulateAlbedo` 0.65 in `Runtime/EyeRenderer.cs`, https://github.com/Unity-Technologies/com.unity.demoteam.digital-human). Unity's blog says this "removed the need for a separate baked shadow mesh" (https://unity.com/blog/technology/making-of-the-heretic-digital-human-character-gawain).
- **MetaHuman and Character Creator.** Both put a thin translucent shell over the eye that darkens it under the lids. Epic has no page that describes it, so this comes from forum posts (https://forums.unrealengine.com/t/metahuman-eye-occlusion-shader/541004). Reallusion describes its shell as "the topmost mesh layer" that "simulates the shadow cast from the eyelids to prevent over-exposure on the eyeballs" (https://manual.reallusion.com/Character-Creator-5/Content/ENU/5.0/15_Digital_Human_Shader/Eyes/Digital-Human-Eye-Occlusion-Shader.htm).

### Specular occlusion

- **Activision's faces.** The face's ambient occlusion is the smaller of a baked map and the screen-space pass. The baked map holds the long-range occlusion, and the screen-space pass handles the mouth and teeth as they move. The specular occlusion acts mostly at grazing angles: `s = saturate(-0.3 + NdotV * NdotV); return lerp(pow(AO, 8.0), 1.0, s);` (Jimenez, GDC 2013, checked in the deck's text). Bent normals baked per vertex replace the normal for the ambient light, and they "almost completely eliminate" the bright rim on the face's edge. The cavity map scales the specular reflectance, so it fades at grazing angles.
- **Activision's GTAO and GTSO.** GTAO works out ambient occlusion from horizon angles at half resolution and costs 0.5 ms on a PS4 at 1080p. GTSO, its specular occlusion, compares a cone of visibility around the bent normal with the cone of the reflection, through a lookup table (Jimenez, Wu, Pesce and Jarabo, SIGGRAPH 2016, https://www.iryoku.com/downloads/Practical-Realtime-Strategies-for-Accurate-Indirect-Occlusion.pdf). Intel's port, XeGTAO, costs about 0.56 ms at 1080p on an RTX 2060 (https://github.com/GameTechDev/XeGTAO).
- **Frostbite.** The specular occlusion is `saturate(pow(NdotV + AO, exp2(-16 * roughness - 1)) - 1 + AO)`, taken with the smaller of the baked occlusion and HBAO. The authors call it empirical (Lagarde and de Rousiers, "Moving Frostbite to PBR", SIGGRAPH 2014, section 4.10.2, https://seblagarde.wordpress.com/wp-content/uploads/2015/07/course_notes_moving_frostbite_to_pbr_v32.pdf).
- **Uncharted 4.** The ambient occlusion map is read as a cone of visibility, and a direct light outside that cone is shadowed. This gives a soft gradient at the edge between light and shadow (Brinck and Maximov, "The Technical Art of Uncharted 4", SIGGRAPH 2016, https://advances.realtimerendering.com/other/2016/naughty_dog/NaughtyDog_TechArt_Final.pdf). The formula often quoted is `saturate(NdotL + 2 * AO * AO - 1)`. The agent could not find it in the text it extracted, so it comes from memory.
- **Capsule shadows.** The Last of Us (2013) used spheres for soft shadows of moving objects under baked light (Michal Iwanicki, SIGGRAPH 2013). The Last of Us Part II uses capsules toward the probes' dominant light, with a test that keeps a capsule from shadowing its own object. Unreal's capsule shadows cost about 0.29 ms for the first character of 10 capsules and 0.05 ms for each one after it, on a Radeon 7870 at 1080p (https://dev.epicgames.com/documentation/en-us/unreal-engine/capsule-shadows-overview-in-unreal-engine). kjk's capsules (`LIGHTING-PLAN.md` step 2) are the same idea, and keep the same rule of no self-shadow.

### Light probes on characters

- **The Last of Us Part II.** Probes used to be sampled once per object. The dominant light was also taken once per object, which "still result[ed] in flat look". Since Part II the dominant light is taken per pixel, after the half of the probe that faces away from the normal is masked out. Naughty Dog says that without it "Ellie has a kind of flat, 'game-like' look" (Doghramachi, SIGGRAPH 2020, checked in the deck's text). The probes are sampled per pixel from a 3D texture.
- **Unreal's volumetric lightmap.** It stores third-order spherical harmonics in bricks of 4 by 4 by 4 samples, and is sampled per pixel. A third-person character costs about 0.02 ms on a PS4 (https://dev.epicgames.com/documentation/en-us/unreal-engine/volumetric-lightmaps-in-unreal-engine).
- **Unity's light probes.** Each probe stores 9 coefficients per colour channel, and a moving object blends the probes of the tetrahedron it stands in (https://docs.unity3d.com/Manual/LightProbes-TechnicalInformation.html).
- **Unreal's Digital Humans sample.** It used short-range dynamic light to lift the dark corners around the nose and in the eye sockets (https://docs.unrealengine.com/4.26/Resources/Showcases/DigitalHumans, read through a search snippet).
- kjk's six-sided probe value at chest height is the same as the "once per object" sampling that Naughty Dog moved away from.

## 3. The smallest changes that would light a face well

Each change below says what it touches in kjk, and whether it changes how an area looks. Every change is for Enhanced lighting, which the Bastila mod forces. "The hero head" means Bastila's head material, or any head material given the same flag.

The ranking in the last section is by quality. Licences played no part in it.

### A. An unclamped, linear light sum and a lamp highlight on the hero head

- Today a character's light is summed on gamma-encoded values and stopped at 1 (`odyssey.wesl:1793`). Lamps give no highlight (`odyssey.wesl:1694`).
- The change sums the hero head's light in linear values with no stop at 1, as the shader's "hybrid" probe path already does (`odyssey.wesl:1720-1785`). It adds a highlight from every lamp of the list. The head-paint branch's `skin_highlight` (`head-paint: crates/game/src/odyssey.wesl:5106-5110`) is a start, and the skin shader research will give the final highlight.
- What it touches: the non-room branch of `shade` in `crates/game_render/src/odyssey.wesl`, behind the hero head's flag.
- It changes no area. Only the hero head looks different.
- It comes first because every other change adds light. Without it a key light would flatten the lit side of the face to the texture colour, and a rim light would have no highlight to show.

### B. A key light and a rim light that follow the dialogue camera

- While a dialog shot plays, two lights are placed from the shot's own geometry. The key light stands about 30 to 45 degrees to the side of the camera and about 30 degrees above the speaker's eyes. The rim light stands behind the speaker, on the far side from the camera. A fill light is optional, because the probe light already fills. The Witcher 3's two camera lights (as modders describe them) are the model.
- `line_shot` already knows the camera's eye, its target, the pair it films and both heads (`crates/game/src/play_view.rs:4649-4720`). It is the natural place to work the lights out.
- The lights go into the light list the way carried lights do (`CarriedLights`, `crates/game/src/scene.rs:916`). The list keeps the 32 lights nearest the camera, so lights placed beside the camera always win a place (`lights.rs:32-34`).
- The lights take the kind of KOTOR's people-only lamps, `lamp_kind(false, 2)` (`lights.rs:95-108`). Such a light never reaches a room's lightmapped surface or a static mesh. So the floor, the walls and the props do not change.
- A moving placeable or a third character within the lights' radius would still take them. Two fixes are possible. The cheaper one is a tight radius of about 1.5 m round each head, which is Naughty Dog's advice too. The exact one is a field in `GpuLight` that names the models allowed to take the light, which the lamp loop tests against `mesh_owner`.
- The light probes take the area's own lamps out of their light from above (`LAMP_SHARE`, `light_probes.rs:229`). A carried light is not counted there (`docs/LIGHTING-PLAN.md` step 5). The conversation lights must be marked the same way.
- The shadow tiles go to the 3 lights that light a character most (`shadows.rs:303`). A strong key light would take one of those places. The listener's tile would then throw the listener's shadow on the speaker when the listener stands between, which is correct.
- Placed cameras and camera model clips (`ShotKind::Placed` and `ShotKind::Animated`) have no pair geometry in the same form. They can take the key light from the speaker's head and the camera's position alone.
- What it touches: `play_view.rs` (the shot), a new resource beside `CarriedLights`, `lights.rs`, and the probe lamp share in `light_probes.rs`. The shader needs no change, unless the exact owner test is wanted.
- It changes how characters look during conversations only. Areas do not change, and gameplay does not change.
- The character designer never sets the Enhanced flag today (`gui_scene.rs:1696`). For Bastila to be judged in the designer, its stage needs the Enhanced flag and the same two lights.

### C. Baked occlusion maps on the hero head

- Bastila is an authored asset, so her maps can be baked once from her mesh. The bake gives an ambient occlusion map, a cavity map and bent normals. Separate occlusion maps can be baked for the eyeballs and for the inside of the mouth.
- The shader uses them in five places.
  1. The ambient and the probe light are multiplied by the smaller of the baked occlusion and the screen-space pass, as Activision does.
  2. The environment reflection and the lamp highlights are multiplied by a specular occlusion. Activision's `lerp(pow(AO, 8), 1, saturate(-0.3 + NdotV²))` is one line, and so is Frostbite's.
  3. Each direct light is multiplied by Uncharted 4's micro-shadow, `saturate(NdotL + 2·AO² − 1)`. This puts a soft shadow into the eye sockets, the nostrils and the corners of the mouth under the key light, at almost no cost.
  4. The bent normal replaces the normal for the probe light. This removes the bright rim on the face's edge that Activision describes.
  5. The eyeball's colour and reflection are darkened under the lids by its own baked map, shifted with the view as Activision does. The Heretic's analytic eyelid occlusion is the alternative when the lids move a great deal.
- What it touches: the hero head's material binding in `material.rs`, which today has no slot for another map (`head-paint: docs/research/2026-11-30-skin-look-in-kjk-plan.md:53`), and the shader's terms behind the hero head's flag. The bake itself is done offline, in Blender or another baker.
- It changes no area. It helps in every scene, conversation or not, and costs a few texture reads per face pixel.

### D. The hero head's own shadow under the key light

- Today a character never shadows itself (`odyssey_shadows.wesl:255-257`, `odyssey_ray_shadows.wesl:227` and `:350`). This is the single largest gap for a photoreal face. Without it the nose casts no shadow and the brow leaves the eye sockets lit.
- At Low and High, kjk already draws each near character's meshes into a shadow atlas, in tiles of 256 texels a side (`shadows.rs:46`). The change plans one more tile, fitted to the hero head alone, under the key light. A tile of 512 texels over 0.4 m gives 0.8 mm per texel. In the close-up the head is drawn at about 1,600 pixels per metre at 1080p, so that tile gives about 0.8 texels per screen pixel. Unreal aims at 1.27. A tile of 1,024 texels would reach 1.6 texels per pixel at 1080p and 0.8 at 4K.
- The head's own pixels then read their own tile. Other characters' tiles keep the rule of no self-shadow.
- The tile is filtered with a variable penumbra (PCSS), which Jimenez calls "a key ingredient" for faces. The eyeballs are not drawn into the tile.
- Under Ultra there is a second way. The ray can keep hits on the head's own mesh for the hero head, with an offset along the normal against shadow acne. The characters' skinned meshes are already in the ray structures (`shadows.rs`, `CasterSlots`).
- What it touches: `shadows.rs` (the tile plan), the tile pass (`crates/game_render/src/shadow_tiles.rs`), and the tile lookup and owner rule in `odyssey_shadows.wesl`.
- It changes no area. The other characters keep their shadows as they are.

### E. A short contact shadow for the face along the key light

- Today's contact shadow marches 0.32 to 0.65 m in 3 to 6 steps. On a character it follows the probe light's strongest direction and darkens the whole lit colour (`odyssey_contact_shadow.wesl:11-35`, `odyssey.wesl:2240-2252`).
- For the hero head the march would follow the key light instead. It would be 2 to 8 cm long, with 12 to 16 steps and a thickness of a few millimetres, and it would darken the key light's own term only. That catches what a shadow tile misses: the eyelashes on the lid, the nostrils, and the lips' contact.
- The march reads the depth prepass. Under multisampling that pass is often not drawn (`docs/PREPASSES.md`). A conversation would have to ask for it through `crates/game/src/prepasses.rs`, where each feature declares what it needs.
- What it touches: `odyssey_contact_shadow.wesl`, the lamp term in `odyssey.wesl` behind the hero head's flag, and `prepasses.rs`.
- It changes no area.

### F. The probe light taken at the head, with a dominant direction per pixel

- Today the head takes the body's six-sided probe value, taken 1 m above the body's origin (`light_probes.rs:126`). That is about 0.6 m below the face.
- The smallest change gives the hero head its own probe entry, taken at its own height (the `camerahook`, as the dialogue camera uses it, `play_view.rs:4806-4835`). A larger change follows The Last of Us Part II and takes the dominant direction of the probe light per pixel, so that the ambient light itself shades the face.
- What it touches: `light_probes.rs` (`light_objects` and the entries) and `odyssey_probes.wesl`.
- It changes how characters are lit in areas a little, if it is given to every head. Given to the hero head only, it changes nothing else.

### What not to do first

- Ray-traced global illumination on characters exists under Ultra (`odyssey.wesl:1508-1518`) and is off by default. It improves the ambient but gives no self-shadow and no highlight, so it does not fix the face's main faults.
- Turning off the rule of no self-shadow for whole characters would put capsule self-shadows on every body. Naughty Dog tried capsule self-shadows and reports "significant artifacts".

## 4. Recommended order

1. **A fixed view to judge every step.** Choose two or three conversation close-ups of Bastila, for example in the Ebon Hawk, the Dantooine enclave and a Taris cantina. Render each in kjk next to the same shot today. This follows the rules that face work is judged in engine and that each step is seen before it is relayed.
2. **Change A, the linear sum and the lamp highlight on the hero head.** It is small, it changes no area, and every later change depends on it.
3. **Change B, the conversation key and rim lights.** This is the largest gain for a face in a conversation, and every shipped game the research could check does it. It changes no area. The designer's stage gets the same lights and the Enhanced flag in the same step.
4. **Change C, the baked occlusion maps.** They come with the authored asset. Its micro-shadow and specular occlusion give the eye sockets and the corners of the face their darkness, in conversations and in play.
5. **Change D, the head's own shadow tile under the key light.** This gives the nose, brow and chin their cast shadows. It needs the key light of change B to know where the light is.
6. **Change E, the short contact shadow along the key light.** It adds the small shadows the tile cannot resolve.
7. **Change F, the probe light taken at the head.** This is last because the key, rim and occlusion of the steps before it already give the face its shape. Its gain is in play more than in conversations.

The changes B, D and E all follow one key light. If gameplay close-ups are wanted later, the same key light can be taken from the strongest lamp that lights the hero head, and D and E then work outside conversations too.
