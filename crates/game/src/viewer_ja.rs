//! Loads a Jedi Academy Ghoul2 model for the viewer (`kjk view ja <path>`):
//! the GLM, the GLA its header names, the `model_default.skin` beside it,
//! each surface's shader resolved to its first `map` stage, and the
//! textures decoded. Optionally `animation.cfg` sequences to loop.
//!
//! The archive, shader and texture helpers (`Files`, `stack`, `level_path`,
//! `textures`, `additive_shaders`) live in [`map_build::ja_files`] so both
//! `map_build` and the viewer share one copy (decision D16).

use std::collections::BTreeMap;
use std::sync::Arc;

use asset_odyssey::anim::AnimationIr;
use asset_odyssey::model::ModelIr;
use asset_odyssey::texture::TextureIr;
use fmt_ja::animation_cfg::AnimationConfig;
use fmt_ja::ghoul2::{Gla, Glm};
use vfs::Discovery;

pub use map_build::ja_files::{Files, level_path, stack, textures};
pub(crate) use map_build::ja_files::{additive_shaders, blend_funcs, second_stage};
use map_build::ja_files::{sky_pictures, texture};

use crate::viewer::{BladeSpec, EffectBlend, LoadedScene, Placed, SaberColor};

/// How each effect shader (lower-case) blends: additive or by alpha, from
/// its first stage's `blendFunc`; anything else is drawn additive, with a
/// note.
pub(crate) fn effect_blends(
    files: &Files,
    names: Vec<String>,
    notes: &mut Vec<String>,
) -> BTreeMap<String, EffectBlend> {
    let funcs = blend_funcs(files, &names);
    names
        .into_iter()
        .map(|name| {
            let blend = match funcs.get(&name).map(|(s, d)| (s.as_str(), d.as_str())) {
                Some(("gl_one", "gl_one")) => EffectBlend::Add,
                Some(("gl_src_alpha", "gl_one_minus_src_alpha")) => EffectBlend::Alpha,
                Some(("gl_dst_color", "gl_src_color")) => EffectBlend::Modulate,
                other => {
                    notes.push(format!("{name}: blend {other:?} drawn as GL_ONE GL_ONE"));
                    EffectBlend::Add
                }
            };
            (name, blend)
        })
        .collect()
}

/// An effect file (`effects/….efx`) as templates; what it asks for that
/// is not supported, or its absence, goes to the notes.
pub(crate) fn effect_file(
    files: &Files,
    path: &str,
    notes: &mut Vec<String>,
) -> asset_ja::fx::Effect {
    let parsed = files
        .read(path)
        .ok_or(format!("{path}: not found"))
        .and_then(|bytes| fmt_ja::efx::parse(&bytes).map_err(|e| format!("{path}: {e}")));
    match parsed {
        Ok(group) => {
            let effect = asset_ja::fx::effect(&group);
            if !effect.unsupported.is_empty() {
                notes.push(format!(
                    "{path}: not supported: {}",
                    effect.unsupported.join(", ")
                ));
            }
            effect
        }
        Err(error) => {
            notes.push(error);
            asset_ja::fx::Effect::default()
        }
    }
}

/// A GLM, the GLA its header names, and the GLA's path.
pub fn glm_and_gla(files: &Files, path: &str) -> Result<(Glm, Gla, String), String> {
    let path = fmt_ja::game_path(path);
    let glm_bytes = files.read(&path).ok_or(format!("{path}: not found"))?;
    let glm = Glm::parse(&glm_bytes).map_err(|error| format!("{path}: {error:?}"))?;
    let gla_path = format!("{}.gla", fmt_ja::game_path(&glm.animation));
    let gla_bytes = files
        .read(&gla_path)
        .ok_or(format!("{gla_path}: not found"))?;
    let gla = Gla::parse(&gla_bytes).map_err(|error| format!("{gla_path}: {error:?}"))?;
    Ok((glm, gla, gla_path))
}

/// The `animation.cfg` beside a GLA.
pub fn animation_cfg(files: &Files, gla_path: &str) -> Result<AnimationConfig, String> {
    let cfg_path = format!(
        "{}/animation.cfg",
        gla_path.rsplit_once('/').map_or("", |(folder, _)| folder)
    );
    files
        .read(&cfg_path)
        .map(|bytes| AnimationConfig::parse(&bytes))
        .ok_or(format!("{cfg_path}: not found"))
}

/// `animation.cfg` sequences beside a GLA, comma-separated, each optionally
/// `NAME:blend_ms`, played one after another (`asset_ja::chain`) and baked
/// every 5 ms through the Ghoul2 player.
pub(crate) fn sequences(
    files: &Files,
    gla: &Gla,
    gla_path: &str,
    wanted: &str,
) -> Result<AnimationIr, String> {
    Ok(sequences_cued(files, gla, gla_path, wanted, false)?.0)
}

/// `sequences`, with when each one starts: (ms, animation name). With
/// `quirks`, the player reproduces its reference quirks
/// (`asset_ja::g2::Player::quirks`) and deaths start unblended
/// (`asset_ja::blend_ms`).
pub(crate) fn sequences_cued(
    files: &Files,
    gla: &Gla,
    gla_path: &str,
    wanted: &str,
    quirks: bool,
) -> Result<(AnimationIr, Vec<(f32, String)>), String> {
    let cfg = animation_cfg(files, gla_path)?;
    let entries: Vec<&str> = wanted.split(',').map(str::trim).collect();
    let moves: Vec<(&fmt_ja::animation_cfg::Sequence, f32)> = entries
        .iter()
        .enumerate()
        .map(|(i, entry)| {
            let before = i
                .checked_sub(1)
                .map(|j| entries[j].split(':').next().unwrap_or(entries[j]));
            let (name, blend) = match entry.split_once(':') {
                Some((name, blend)) => (
                    name,
                    blend
                        .parse::<f32>()
                        .map_err(|_| format!("{entry}: blend is not a number"))?,
                ),
                None => (*entry, asset_ja::blend_ms(before, entry, quirks)),
            };
            let sequence = cfg
                .sequences
                .iter()
                .find(|s| s.name.eq_ignore_ascii_case(name))
                .ok_or(format!("{name}: not in animation.cfg"))?;
            Ok((sequence, blend))
        })
        .collect::<Result<_, String>>()?;
    let (cues, length) =
        asset_ja::chain(gla, &moves).ok_or(format!("{wanted}: frames past the GLA"))?;
    let started = cues
        .iter()
        .map(|cue| (cue.at_ms, cue.sequence.name.clone()))
        .collect();
    let mut player = asset_ja::g2::Player::new(gla);
    player.quirks = quirks;
    Ok((
        asset_ja::g2::bake_with(player, &cues, length, 5.0, wanted),
        started,
    ))
}

pub(crate) fn skin_beside(files: &Files, model: &str) -> BTreeMap<String, String> {
    let folder = model.rsplit_once('/').map_or("", |(folder, _)| folder);
    files
        .read(&format!("{folder}/model_default.skin"))
        .map(|bytes| asset_ja::parse_skin(&bytes))
        .unwrap_or_else(BTreeMap::new)
}

pub fn load(
    discovery: &Discovery,
    path: &str,
    sequence: Option<&str>,
    saber: Option<&str>,
) -> Result<LoadedScene, String> {
    let stack = stack(discovery)?;
    let files = Files::new(&stack);
    let (glm, gla, gla_path) = glm_and_gla(&files, path)?;
    let path = fmt_ja::game_path(path);
    let mut ir = asset_ja::model(&glm, &gla, &skin_beside(&files, &path));
    let clip = match sequence {
        None => None,
        Some(wanted) => Some(Arc::new(sequences(&files, &gla, &gla_path, wanted)?)),
    };
    if let Some(clip) = &clip {
        ir.animations.push((**clip).clone());
    }

    // An animated model stands on the floor above its origin.
    let floor = if clip.is_some() {
        asset_ja::ORIGIN_HEIGHT
    } else {
        0.0
    };
    let mut models = vec![Placed {
        ir,
        offset: [0.0, 0.0, floor],
        facing: 0.0,
        is_static: false,
        attach: None,
        hook: None,
        hook_local: None,
        clip,
        envmap: None,
        room_glow: false,
    }];
    let mut blades = Vec::new();
    let mut notes = Vec::new();
    if let Some(name) = saber {
        let (hilt, hilt_blades, note) = hilt(&files, name)?;
        let hand = asset_ja::bolt(&glm, "*r_hand").ok_or("*r_hand: no such tag")?;
        notes.push(format!(
            "{note}; *r_hand on bone {} (rigid {})",
            hand.bone, hand.rigid
        ));
        models.push(Placed {
            ir: hilt,
            offset: [0.0; 3],
            facing: 0.0,
            is_static: false,
            attach: None,
            hook: Some((0, hand.bone + 1)),
            hook_local: Some(hand.matrix),
            clip: None,
            envmap: None,
            room_glow: false,
        });
        let model = models.len() - 1;
        blades.extend(hilt_blades.into_iter().map(|b| BladeSpec { model, ..b }));
    }
    let (textures, missing) = textures(&files, &scene_textures(&models, &blades));
    Ok(LoadedScene {
        name: path.clone(),
        models,
        textures,
        missing,
        missing_body_textures: Vec::new(),
        default_envmap: None,
        probes: Default::default(),
        entry: None,
        missing_models: Vec::new(),
        rooms: Vec::new(),
        own_fx: Vec::new(),
        instances: 0,
        creatures: 0,
        creature_refusals: Vec::new(),
        missing_clips: Vec::new(),
        creature_notes: notes,
        weapons: 0,
        ambient: [0.2; 3],
        fog: None,
        cameras: Vec::new(),
        map: None,
        cutscene_models: BTreeMap::new(),
        lit: false,
        blades,
        shown: Vec::new(),
        effects: crate::viewer::Effects::default(),
        doors: Vec::new(),
        instance_models: BTreeMap::new(),
        creature_views: Vec::new(),
        arms: BTreeMap::new(),
        ..LoadedScene::default()
    })
}

/// A Jedi Academy level for the viewer (`kjk view ja maps/t1_sour.bsp`):
/// its surfaces and its static models as one model, lit by the level's own
/// stored light (`asset_ja::level`), with the camera at the player's start. A shader
/// whose first blend adds its colour to what is behind it (a glow, a
/// light's halo) is drawn additive. The scene's notes say what was drawn
/// and what was left out.
pub fn load_level(discovery: &Discovery, name: &str) -> Result<LoadedScene, String> {
    let parts = level_parts(discovery, name)?;
    let tally = &parts.tally;
    let notes = vec![
        format!(
            "{} triangles in {} meshes, {} lightmaps",
            tally.triangles,
            parts.model.meshes.len(),
            parts.bsp.lightmaps.len(),
        ),
        format!(
            "surfaces: {} with a lightmap in the level, {} with a lightmap kept beside it, {} lit by their vertices, {} curved",
            tally.lightmapped, tally.kept_beside, tally.vertex_lit, tally.patches,
        ),
        format!(
            "static models: {} placed with {} triangles, {} left out",
            tally.static_models, tally.static_triangles, tally.static_missing,
        ),
        format!(
            "left out: {} sky surfaces, {} never drawn, {} of fog, {} flares, {} of a kind not known",
            tally.sky, tally.not_drawn, tally.fog, tally.flares, tally.unknown,
        ),
    ];
    let mut scene = level_scene(
        parts.path,
        parts.model,
        parts.sky,
        parts.doors,
        parts.textures,
        parts.start,
        notes,
    );
    scene.missing = parts.missing;
    Ok(scene)
}

/// The scene of a level: its model, lit by its own stored light through
/// `textures`, its sky's box when it has one, and its doors, the camera at
/// the player's start. Door `n` is the scene's door of object `n`, as a
/// level's module numbers them (`stage::ja_module`), and its model is among
/// the last of the scene's.
pub fn level_scene(
    name: String,
    model: ModelIr,
    sky: Option<ModelIr>,
    doors: Vec<asset_ja::level::DoorModel>,
    textures: BTreeMap<String, TextureIr>,
    start: Option<([f32; 3], [f32; 2])>,
    notes: Vec<String>,
) -> LoadedScene {
    let placed = |ir: ModelIr| Placed {
        ir,
        offset: [0.0; 3],
        facing: 0.0,
        is_static: true,
        attach: None,
        hook: None,
        hook_local: None,
        clip: None,
        envmap: None,
        room_glow: false,
    };
    let mut models: Vec<Placed> = std::iter::once(model).chain(sky).map(placed).collect();
    let first_door = models.len();
    let door_views = (doors.into_iter().enumerate())
        .map(|(number, door)| {
            models.push(placed(door.model));
            crate::viewer::DoorView {
                object: number as u32,
                model: first_door + number,
                opening: [Some(Arc::new(door.opening)), None],
                closing: [Some(Arc::new(door.closing)), None],
                busted: None,
                fx: None,
            }
        })
        .collect::<Vec<_>>();
    LoadedScene {
        name,
        instances: door_views.len(),
        doors: door_views,
        models,
        textures,
        entry: start,
        creature_notes: notes,
        ambient: [0.2; 3],
        lit: false,
        ..LoadedScene::default()
    }
}

/// A level read from Jedi Academy's archives: its file as parsed, the
/// model the scene draws of it, and that model's textures with the level's
/// light atlas among them.
pub struct LevelParts {
    /// The level's path in the archives (`maps/t1_sour.bsp`).
    pub path: String,
    pub bsp: fmt_ja::bsp::Bsp,
    pub model: ModelIr,
    pub textures: BTreeMap<String, TextureIr>,
    /// Shaders the model names whose texture was not found.
    pub missing: Vec<String>,
    /// Where a player starts (metres, at the feet) and the way they face.
    pub start: Option<([f32; 3], [f32; 2])>,
    /// The sky's box (`asset_ja::sky`), when the level's sky shader names
    /// pictures the game's files hold.
    pub sky: Option<ModelIr>,
    /// The level's doors, each a model of its own.
    pub doors: Vec<asset_ja::level::DoorModel>,
    pub tally: asset_ja::level::Tally,
}

/// The level `name` (`level_path`), read and made ready to draw.
pub fn level_parts(discovery: &Discovery, name: &str) -> Result<LevelParts, String> {
    let stack = stack(discovery)?;
    let files = Files::new(&stack);
    let path = level_path(name);
    let bytes = files
        .read(&path)
        .ok_or(format!("{path}: not in Jedi Academy's archives"))?;
    let bsp = fmt_ja::bsp::parse(&bytes).map_err(|error| format!("{path}: {error}"))?;
    let md3 = |model: &str| fmt_ja::md3::parse(&files.read(model)?).ok();
    let level = asset_ja::level::level(&path, &bsp, &md3, &asset_ja::level::Paint::Shaders);

    let names: Vec<String> = (level.model.meshes.iter())
        .chain(level.doors.iter().flat_map(|door| &door.model.meshes))
        .filter_map(|mesh| mesh.texture.clone())
        .collect::<std::collections::BTreeSet<_>>()
        .into_iter()
        .collect();
    let (mut textures, missing) = textures(&files, &names);
    for shader in additive_shaders(&files, &names) {
        if let Some(texture) = textures.get_mut(&shader) {
            texture.facts.blending = asset_odyssey::texture::Blending::Additive;
        }
    }
    textures.insert(asset_ja::level::light_name(&path), level.light);
    let mut missing = missing;
    let pictures = level
        .sky
        .first()
        .and_then(|shader| sky_pictures(&files, shader));
    let sky = pictures.map(|pictures| {
        let (mut loaded, lacking) = self::textures(&files, pictures.iter());
        // Clamped, so no side shows a seam of the side across from it.
        for texture in loaded.values_mut() {
            texture.facts.clamp = true;
        }
        missing.extend(lacking);
        textures.extend(loaded);
        asset_ja::sky::model(&path, pictures, asset_ja::sky::reach(&bsp))
    });
    for page in &level.beside {
        let picture = asset_ja::level::beside_path(&path, *page);
        match texture(&files, &picture) {
            Some(light) => {
                textures.insert(asset_ja::level::beside_name(&path, *page), light);
            }
            None => missing.push(picture),
        }
    }
    Ok(LevelParts {
        path,
        bsp,
        model: level.model,
        textures,
        missing,
        start: level.start,
        sky,
        doors: level.doors,
        tally: level.tally,
    })
}

/// Every texture the models' meshes and the blades name.
pub(crate) fn scene_textures<'m>(
    models: impl IntoIterator<Item = &'m Placed>,
    blades: &[BladeSpec],
) -> Vec<String> {
    models
        .into_iter()
        .flat_map(|placed| {
            placed
                .ir
                .meshes
                .iter()
                .filter_map(|mesh| mesh.texture.clone())
        })
        .chain(blades.iter().flat_map(|b| {
            [
                b.glow.clone(),
                b.core.clone(),
                b.trail_texture.clone(),
                second_stage(&b.trail_texture),
            ]
        }))
        .collect()
}

/// A saber's `.sab` block (searched in every `ext_data/sabers/*.sab`) and
/// its hilt's GLM.
pub fn saber_and_hilt(files: &Files, name: &str) -> Result<(asset_ja::Saber, Glm), String> {
    let saber = files
        .names()
        .filter(|path| path.starts_with("ext_data/sabers/") && path.ends_with(".sab"))
        .find_map(|path| asset_ja::saber(&files.read(path)?, name))
        .ok_or(format!("saber {name}: no .sab block"))?;
    let hilt_bytes = files
        .read(&saber.model)
        .ok_or(format!("{}: not found", saber.model))?;
    let hilt = Glm::parse(&hilt_bytes).map_err(|error| format!("{}: {error:?}", saber.model))?;
    Ok((saber, hilt))
}

/// Where a blade leaves its hilt and which way it runs, from its
/// `*bladeN` bolt: along the bolt's negative X. The axis is single-player's
/// (negative X, noting the GLM exporter turned the tag); multiplayer reads
/// negative Y of a bolt its query has turned a quarter, the same axis (QUIRKS.md Q-0002).
pub(crate) fn blade_axis(bolt: &asset_ja::Bolt) -> ([f32; 3], [f32; 3]) {
    let m = bolt.matrix;
    ([m[0][3], m[1][3], m[2][3]], [-m[0][0], -m[1][0], -m[2][0]])
}

/// A saber from its `.sab` block: the hilt model and its blade from the
/// hilt's `*blade1` bolt (`blade_axis`), blue (the engine's default
/// colour). A saber with more blades has a `*bladeN` bolt for each; those
/// from the first missing tag on are left out, as JA leaves them
/// (`asset_ja::blade_tags`, said so in the note). The blades' `model` is
/// left 0 for the caller to set.
pub(crate) fn hilt(files: &Files, name: &str) -> Result<(ModelIr, Vec<BladeSpec>, String), String> {
    let (saber, hilt) = saber_and_hilt(files, name)?;
    let hilt_gla = if hilt.animation.eq_ignore_ascii_case("*default") {
        asset_ja::default_gla(&hilt.name)
    } else {
        let path = format!("{}.gla", hilt.animation.to_ascii_lowercase());
        Gla::parse(&files.read(&path).ok_or(format!("{path}: not found"))?)
            .map_err(|error| format!("{path}: {error:?}"))?
    };
    let tags = asset_ja::blade_tags(&hilt, saber.lengths.len());
    let blades: Vec<BladeSpec> = tags
        .iter()
        .zip(&saber.lengths)
        .filter_map(|(tag, &length)| {
            let (origin, dir) = blade_axis(&asset_ja::bolt(&hilt, tag)?);
            Some(BladeSpec::new(
                origin,
                dir,
                length,
                saber.radius,
                SaberColor::Blue,
            ))
        })
        .collect();
    // No tag, no blade: the hilt is still held.
    let untagged: Vec<String> = (tags.len() + 1..=saber.lengths.len())
        .map(|n| format!("*blade{n}"))
        .collect();
    let mut note = format!(
        "saber {}: hilt {}, blades {:?}, radius {}, blade axes {:?}",
        saber.name,
        saber.model,
        saber.lengths,
        saber.radius,
        blades.iter().map(|b| b.dir).collect::<Vec<_>>()
    );
    if !untagged.is_empty() {
        note.push_str(&format!(
            ", no blade for the missing {}",
            untagged.join(", ")
        ));
    }
    Ok((
        asset_ja::model(&hilt, &hilt_gla, &skin_beside(files, &saber.model)),
        blades,
        note,
    ))
}
