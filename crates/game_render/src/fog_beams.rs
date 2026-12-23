//! Beams cut by what blocks them (`docs/WEATHER-AND-FOG.md`, `[[beam]]`).
//!
//! The fog grid (`fog_grid.rs`) lights each cell from the lamps that reach
//! it. Without help, a lamp lights the air on both sides of a wall or a hull
//! alike. This module tells the grid where that light is blocked, in two ways.
//!
//! - **Shadow maps** (Volumetrics at High). A few chosen lights get a map of
//!   the distance to the nearest solid surface in each direction. They are
//!   the sun and the lamps a look file marks with `[[beam]]`. The maps are
//!   drawn on the CPU from the area's rooms', doors' and placeables' meshes
//!   on the loader thread, as the rain map is (`rain.rs`), and uploaded only
//!   while Volumetrics is at High or Ultra (`make_maps`). They hold what
//!   stands still, so a character does not cut a beam this way. An aimed
//!   lamp gets one map along its aim. A lamp that shines every way gets six,
//!   one for each side of a cube. The sun gets one map that looks down its
//!   way over the whole area.
//! - **Rays** (Volumetrics at Ultra). Each cell sends a ray toward each lamp
//!   that lights it, against the scene's ray-traced structures
//!   (`ray_structures.rs`). Every lamp's light in the air is then cut, by
//!   characters too. It needs the structures to be traced, which they are
//!   while Shadows is at Ultra. Otherwise Ultra draws as High.
//!
//! The grid lists the chosen lights first, in the order of `BeamMaps::lights`,
//! so that the shader finds a light's maps from its place in the list.
//!
//! A look file marks a lamp like this, in game space:
//!
//! ```toml
//! [[beam]]
//! near = [-111.9, 14.4, 10.4]
//! within = 1.0
//! reach = 22.0
//! cone = 0.94
//! gain = 2.0
//! width = 0.0
//! ```
//!
//! Every fitted light aimed one way that lights the air within `within`
//! metres of `near` gets a map (`aimed = false` takes the lights that shine
//! every way too). The other numbers change only its light in the air, at
//! every Volumetrics level, and not its light on surfaces. `reach` is how
//! far its beam reaches in metres, `cone` the cosine of the beam's half
//! angle, `gain` how bright it is against the grid's other aimed lamps, and
//! `width` half the length of the line it shines from, in metres (0: a
//! point). A wide panel of light then throws one clear beam. `glow` keeps
//! the lamp's own light in the air as well, its glow round the lamp, at this
//! share of its brightness (1 by default, 0 for the beam alone). The glow is
//! not cut by the maps.
//! `KJK_FOG_BEAMS=off` turns the maps and rays off, for a benchmark.

use asset_odyssey::texture::Blending;
use bevy::asset::{RenderAssetUsages, uuid_handle};
use bevy::image::ImageSampler;
use bevy::prelude::*;
use bevy::render::extract_resource::{ExtractResource, ExtractResourcePlugin};
use bevy::render::render_resource::{
    Extent3d, TextureDimension, TextureFormat, TextureViewDescriptor, TextureViewDimension,
};

use crate::volumetrics::FittedVolumeLights;
use kjk_game::viewer::LoadedScene;
use kjk_game::visual_settings::VolumetricsQuality;

/// The shadow maps, one layer for each face.
pub const BEAM_MAPS: Handle<Image> = uuid_handle!("b7e41c2a-6d93-4f08-a5c1-3e9f72d4b0a6");

/// A face's map is this many texels on a side.
const MAP_SIZE: usize = 512;
/// The most lights that get maps (`fog_grid.wesl`'s `BEAM_LIGHTS`).
pub const MAX_BEAMS: usize = 16;
/// The most faces all the maps have together (`fog_grid.wesl`'s `BEAM_FACES`).
const MAX_FACES: usize = 24;
/// The uniform `fog_grid.wesl` reads as `FogBeams`: its counts, a slot for
/// each light, and each face's matrix and numbers.
pub const UNIFORM_BYTES: usize = 16 + MAX_BEAMS * 16 + MAX_FACES * 80;
/// What a map holds where nothing stands.
const OPEN: f32 = 1.0e9;
/// A surface this close to the lamp is the lamp's own housing, and is left
/// out of its map.
const NEAR_M: f32 = 0.6;
/// The widest an aimed lamp's single map may be, as the half angle in
/// degrees. A lamp that shines wider gets a cube of six.
const WIDEST_DEG: f32 = 70.0;
/// How many maps a lamp shining from a line gets along it, such as a
/// floodlight bank's strip. Its beam then comes from the whole strip.
const LINE_MAPS: usize = 3;
/// How far the sun's map reaches past the walkable rooms, in metres.
const SUN_MARGIN_M: f32 = 30.0;
/// The sun's map is at most this many metres on a side.
const SUN_MOST_M: f32 = 600.0;
/// Geometry this far above the highest walkable floor is sky, not a roof.
const SKY_ABOVE_FLOOR_M: f32 = 60.0;

/// One lamp the look file marks for a beam.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BeamMark {
    /// Where it is, in Bevy space.
    pub at: Vec3,
    pub within: f32,
    /// Whether only lights aimed one way are taken.
    pub aimed: bool,
    /// Its beam in the air: how far it reaches (metres), the cosine of its
    /// half angle, how bright it is, and half the length of its line.
    pub reach: Option<f32>,
    pub cone: Option<f32>,
    pub gain: f32,
    pub width: Option<f32>,
    /// How bright the lamp's own glow in the air stays, beside its beam.
    pub glow: f32,
}

/// A chosen light's light in the air, as the grid takes it.
#[derive(Clone, Copy, Debug)]
pub struct AirLight {
    pub pos: Vec3,
    /// How far it reaches in the air, in metres.
    pub reach: f32,
    pub colour: Vec3,
    /// Its aim, and the cosine of its beam's half angle.
    pub aim: Vec4,
    pub way: Vec4,
}

/// Reads a look file's `[[beam]]` entries.
pub fn parse_marks(table: &toml_edit::Table) -> Vec<BeamMark> {
    let Some(entries) = table.get("beam").and_then(|v| v.as_array_of_tables()) else {
        return Vec::new();
    };
    use kjk_game::look_file::{number, vec3};
    entries
        .iter()
        .filter_map(|entry| {
            let near = vec3(entry, "near");
            if near.is_none() {
                warn!("look file: a [[beam]] has no `near` of three numbers, so it is left out");
            }
            let [x, y, z] = near?;
            Some(BeamMark {
                at: kjk_game::scene::game_to_bevy() * Vec3::new(x, y, z),
                within: number(entry, "within").unwrap_or(1.0).max(0.05),
                aimed: entry.get("aimed").and_then(|v| v.as_bool()).unwrap_or(true),
                reach: number(entry, "reach").map(|v| v.clamp(0.5, 200.0)),
                cone: number(entry, "cone").map(|v| v.clamp(0.0, 0.999)),
                gain: number(entry, "gain").unwrap_or(1.0).max(0.0),
                width: number(entry, "width").map(|v| v.max(0.0)),
                glow: number(entry, "glow").unwrap_or(1.0).max(0.0),
            })
        })
        .collect()
}

/// Whether `KJK_FOG_BEAMS=off` turns the beams' shadow maps off, for a
/// benchmark that measures what they cost. The perf server can change it
/// while kjk runs (`live_env`).
pub(crate) fn switched_off() -> bool {
    static OFF: kjk_game::live_env::Cached<bool> = kjk_game::live_env::Cached::new();
    OFF.get(|| {
        matches!(
            kjk_game::live_env::var("KJK_FOG_BEAMS")
                .map(|v| v.trim().to_ascii_lowercase())
                .as_deref(),
            Some("off" | "0" | "false")
        )
    })
}

/// One face of a map: where it looks from and how wide.
#[derive(Clone, Copy, Debug)]
struct Face {
    /// From the world to the face's own frame: x right, y up, z along its look.
    from_world: Mat4,
    /// x and y over z (perspective) or x and y (the sun's) times this give
    /// the map's -1 to 1.
    scale: f32,
    ortho: bool,
    /// Depths nearer than this are left out.
    near: f32,
    /// Depths farther than this are left out.
    far: f32,
}

impl Face {
    fn looking(from: Vec3, forward: Vec3, up_hint: Vec3) -> Mat4 {
        let f = forward.normalize();
        let hint = if f.dot(up_hint).abs() > 0.95 {
            Vec3::X
        } else {
            up_hint
        };
        let r = hint.cross(f).normalize();
        let u = f.cross(r);
        // Rows: right, up, forward.
        Mat4::from_cols(
            Vec4::new(r.x, u.x, f.x, 0.0),
            Vec4::new(r.y, u.y, f.y, 0.0),
            Vec4::new(r.z, u.z, f.z, 0.0),
            Vec4::new(-r.dot(from), -u.dot(from), -f.dot(from), 1.0),
        )
    }
}

/// The area's beam maps, while the grid uses them (`make_maps`).
#[derive(Resource, Default)]
pub struct BeamMaps {
    /// The places in `FittedVolumeLights` of the lights that have maps, in
    /// the order the grid lists them.
    pub lights: Vec<usize>,
    /// For each of `lights`, its light in the air.
    pub air: Vec<AirLight>,
    /// For each of `lights`, how bright its own glow stays (`BeamMark::glow`).
    pub glow: Vec<f32>,
    /// The maps' faces and depths, as the loader or `make_maps` drew them.
    built: Option<std::sync::Arc<Built>>,
    /// The area load and what the maps were drawn from.
    made_for: Option<(u32, BuiltKey)>,
    /// Incremented whenever the maps are rebuilt, so callers can cache
    /// `FogBeamFrame` and avoid re-packing and re-uploading every frame.
    pub generation: u64,
}

/// One frame of the beams, for the fog grid's render pass.
#[derive(Resource, ExtractResource, Clone, Default)]
#[extract_app(bevy::render::RenderApp)]
pub struct FogBeamFrame {
    /// The uniform `fog_grid.wesl` reads as `FogBeams`.
    pub uniform: Vec<u8>,
    /// Whether each cell traces rays toward the lamps (Ultra).
    pub rays: bool,
    /// How many of the grid's first lights have maps.
    pub lights: usize,
    /// Mirrors `BeamMaps::generation` when this frame was packed.
    pub generation: u64,
}

pub struct FogBeamsPlugin;

impl Plugin for FogBeamsPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<BeamMaps>()
            .init_resource::<FogBeamFrame>()
            .add_plugins(ExtractResourcePlugin::<FogBeamFrame>::default())
            .add_systems(Startup, |mut images: ResMut<Assets<Image>>| {
                let _ = images.insert(&BEAM_MAPS, map_image(1, &[OPEN]));
            })
            .add_systems(
                Update,
                make_maps
                    .after(crate::spawn::spawn_scene)
                    .after(crate::atmosphere::AtmosphereSpawned)
                    .run_if(crate::atmosphere::weather_on),
            );
    }
}

fn map_image(layers: usize, depths: &[f32]) -> Image {
    let size = if layers == 1 && depths.len() == 1 {
        1
    } else {
        MAP_SIZE as u32
    };
    let bytes: Vec<u8> = depths.iter().flat_map(|d| d.to_le_bytes()).collect();
    let mut image = Image::new(
        Extent3d {
            width: size,
            height: size,
            depth_or_array_layers: layers.max(1) as u32,
        },
        TextureDimension::D2,
        bytes,
        TextureFormat::R32Float,
        RenderAssetUsages::RENDER_WORLD,
    );
    image.texture_view_descriptor = Some(TextureViewDescriptor {
        dimension: Some(TextureViewDimension::D2Array),
        ..default()
    });
    image.sampler = ImageSampler::nearest();
    image
}

/// The beam maps of an area, drawn on the loader thread
/// (`prebuild`), or on the main thread when the area's lights, marks or
/// grid change while it is loaded.
pub struct Built {
    lights: Vec<usize>,
    air: Vec<AirLight>,
    glow: Vec<f32>,
    slots: Vec<UVec3>,
    faces: Vec<Face>,
    sun_face: Option<u32>,
    depths: Vec<f32>,
    /// What the maps were made for, without the area load.
    key: BuiltKey,
}

/// What a set of beam maps was drawn from: the fitted lights' count, the
/// marks, the sun and the beams' cone and reach.
type BuiltKey = (usize, Vec<BeamMark>, Option<Vec3>, f32, f32);

/// How far the sun moves before its map is drawn again, in degrees. Drawing
/// it is work of the processor, so it is not done for every small step.
const SUN_MOVES: f32 = 0.5;

/// The sun of `suns` that the sun's map looks down from, if it has one.
fn map_sun(suns: &kjk_game::sky_now::Suns) -> Option<Vec3> {
    suns.first
        .filter(|sun| sun.colour.max_element() > 0.0)
        .map(|sun| sun.way.normalize_or_zero())
        .filter(|way| way.length_squared() > 0.5)
}

/// The beam maps' builder, run while an area loads, after the fitted
/// lights' (`area_builds`).
pub const AREA_BUILDER: kjk_game::area_builds::AreaBuilder = kjk_game::area_builds::AreaBuilder {
    name: "fog beams",
    // It reads the fitted lights (`fitted_lights::Prebuilt`).
    after: &["fitted lights"],
    build: |scene, _| Some(prebuild(scene)?),
};

/// Draws the beam maps of a loaded area on the loader thread, when its look
/// file has a fog grid and its fitted lights were made there too
/// (`area_builds`). The main thread then only uploads them
/// (`make_maps`).
pub fn prebuild(scene: &LoadedScene) -> Option<std::sync::Arc<Built>> {
    if switched_off() || crate::fog_grid::switched_off() {
        return None;
    }
    let look = scene.look.as_deref()?;
    let tuning = kjk_game::look_file::Look::area(Some(look))?
        .fog_grid
        .clone()?;
    let fitted = &scene.builds.get::<crate::fitted_lights::Prebuilt>()?.placed;
    let marks = parse_marks(&look.table);
    let built = build(scene, fitted, &marks, &tuning, map_sun(&scene.sky.suns()));
    Some(std::sync::Arc::new(built))
}

/// Draws the maps of the lights in `fitted` that `marks` chooses.
fn build(
    scene: &LoadedScene,
    fitted: &[crate::fitted_lights::GridLight],
    marks: &[BeamMark],
    tuning: &kjk_game::look_file::FogGridLook,
    sun: Option<Vec3>,
) -> Built {
    let started = std::time::Instant::now();
    let key = (
        fitted.len(),
        marks.to_vec(),
        sun,
        tuning.beam_cone,
        tuning.reach,
    );
    let mut chosen: Vec<(usize, AirLight, f32)> = Vec::new();
    for (i, light) in fitted.iter().enumerate() {
        if light.air <= 0.0 || chosen.len() >= MAX_BEAMS {
            continue;
        }
        let pos = light.position_radius.truncate();
        let aimed = light.aim.w > 0.0;
        let Some(mark) = marks.iter().find(|mark| {
            (aimed || !mark.aimed) && mark.at.distance_squared(pos) <= mark.within * mark.within
        }) else {
            continue;
        };
        let mut aim = light.aim;
        if aimed {
            aim.w = mark.cone.unwrap_or(aim.w.max(tuning.beam_cone));
        }
        let mut way = light.way;
        if let Some(width) = mark.width {
            way.w = width;
            if width <= 0.0 {
                way = Vec4::ZERO;
            }
        }
        let reach = mark.reach.unwrap_or(light.position_radius.w * tuning.reach);
        // A beam from a line spreads the light of a beam from a point over
        // the line's length, so a wide panel's beam is as bright to look
        // through as a point's: the share of the beam's width a quarter of
        // the way out, where the grid's beams are brightest, that a point's
        // beam would fill.
        let spread = if aimed && way.w > 0.0 {
            let half_width = 0.25 * reach * aim.w.clamp(0.05, 0.999).acos().tan();
            half_width / (half_width + way.w)
        } else {
            1.0
        };
        chosen.push((
            i,
            AirLight {
                pos,
                reach,
                colour: light.colour * light.air * mark.gain * spread,
                aim,
                way,
            },
            mark.glow,
        ));
    }

    let mut faces: Vec<Face> = Vec::new();
    let mut slots: Vec<UVec3> = Vec::new();
    let mut lights: Vec<usize> = Vec::new();
    let mut air: Vec<AirLight> = Vec::new();
    let mut glow: Vec<f32> = Vec::new();
    for &(i, light, light_glow) in &chosen {
        let pos = light.pos;
        let far = light.reach + light.way.w.max(0.0);
        let first = faces.len() as u32;
        let cone = if light.aim.w > 0.0 { light.aim.w } else { -1.0 };
        // The grid's beam fades in from 0.2 under its cone (`fog_grid.wesl`).
        let half = (cone - 0.2).clamp(-1.0, 1.0).acos().to_degrees() + 5.0;
        let mut along_line = 0;
        if light.aim.w > 0.0 && half <= WIDEST_DEG {
            // A lamp along a line gets maps spread along it, one at the
            // middle of each equal part of the line.
            let (count, length) = if light.way.w > 0.05 {
                (LINE_MAPS, light.way.w)
            } else {
                (1, 0.0)
            };
            if faces.len() + count > MAX_FACES {
                break;
            }
            along_line = u32::from(count > 1);
            for k in 0..count {
                let along = -length + (k as f32 + 0.5) * 2.0 * length / count as f32;
                faces.push(Face {
                    from_world: Face::looking(
                        pos + light.way.truncate() * along,
                        light.aim.truncate(),
                        Vec3::Y,
                    ),
                    scale: 1.0 / half.to_radians().tan(),
                    ortho: false,
                    near: NEAR_M,
                    far,
                });
            }
        } else {
            if faces.len() + 6 > MAX_FACES {
                break;
            }
            for (forward, up) in [
                (Vec3::X, Vec3::Y),
                (Vec3::NEG_X, Vec3::Y),
                (Vec3::Y, Vec3::Z),
                (Vec3::NEG_Y, Vec3::Z),
                (Vec3::Z, Vec3::Y),
                (Vec3::NEG_Z, Vec3::Y),
            ] {
                faces.push(Face {
                    from_world: Face::looking(pos, forward, up),
                    scale: 1.0,
                    ortho: false,
                    near: NEAR_M,
                    far,
                });
            }
        }
        slots.push(UVec3::new(first, faces.len() as u32 - first, along_line));
        lights.push(i);
        air.push(light);
        glow.push(light_glow);
        info!(
            "fog beams: light {i} at {:.1?} (game), reach {far:.1} m, aim {:.2?} cone {:.2}, length {:.1} m, {} faces",
            kjk_game::scene::game_to_bevy().inverse() * pos,
            light.aim.truncate(),
            light.aim.w,
            light.way.w * 2.0,
            faces.len() as u32 - first
        );
    }

    // Without a face to draw, the area's triangles are not collected.
    let mut sun_face = None;
    let mut tris = Vec::new();
    if !faces.is_empty() || (sun.is_some() && faces.len() < MAX_FACES) {
        tris = solid_triangles(scene);
    }
    if let Some(way) = sun
        && faces.len() < MAX_FACES
        && let Some(face) = sun_face_for(&tris, way)
    {
        sun_face = Some(faces.len() as u32);
        faces.push(face);
    }

    let depths = draw_faces(&faces, &tris);
    if let Some(dir) = std::env::var_os("KJK_FOG_BEAMS_DUMP") {
        dump(std::path::Path::new(&dir), &faces, &depths);
    }
    info!(
        "fog beams: {} lights and {} with {} faces of {MAP_SIZE} texels from {} triangles, made in {:.1} ms",
        lights.len(),
        if sun_face.is_some() {
            "the sun"
        } else {
            "no sun"
        },
        faces.len(),
        tris.len(),
        started.elapsed().as_secs_f64() * 1000.0
    );
    Built {
        lights,
        air,
        glow,
        slots,
        faces,
        sun_face,
        depths,
        key,
    }
}

/// Puts the area's beam maps in place when the area, its lights, its look
/// or the Volumetrics setting change. The maps are drawn on the loader
/// thread (`prebuild`). They are uploaded only while the grid uses them, at
/// Volumetrics High or Ultra, and drawn here only when the lights, the
/// marks or the grid's tuning no longer match what the loader drew.
#[allow(clippy::too_many_arguments)]
fn make_maps(
    primary: kjk_game::scene::PrimaryScene,
    fitted: Res<FittedVolumeLights>,
    grid: Res<crate::fog_grid::FogGridArea>,
    visual: Option<Res<kjk_game::visual_settings::VisualSettings>>,
    mut maps: ResMut<BeamMaps>,
    mut images: ResMut<Assets<Image>>,
    mut marks: Local<(u32, Vec<BeamMark>)>,
    mut switches: Local<Option<(bool, bool, bool)>>,
    sky: Option<Res<kjk_game::sky_now::SkyNow>>,
    mut last_rev: Local<u64>,
) {
    let Some(scene) = primary.get() else { return };
    let rev = primary.rev();
    let rev_changed = *last_rev != rev;
    *last_rev = rev;
    // `KJK_FOG_BEAMS`, `KJK_FOG_GRID` and the Volumetrics setting can
    // change while the game runs (`live_env`), as between a benchmark's
    // variants.
    let quality = kjk_game::visual_settings::active(visual.as_deref()).volumetrics_quality;
    let used = matches!(
        quality,
        VolumetricsQuality::High | VolumetricsQuality::Ultra
    );
    let now = (
        switched_off(),
        grid.look.is_some() && !crate::fog_grid::switched_off(),
        used,
    );
    let switched = *switches != Some(now);
    *switches = Some(now);
    let sun = sky
        .as_ref()
        .and_then(|sky| map_sun(&sky.suns(kjk_game::sky_now::Reader::FogMap)));
    let held = maps.made_for.as_ref().and_then(|(_, key)| key.2);
    let moved = maps.made_for.is_some() && kjk_game::sky_now::has_moved(held, sun, SUN_MOVES);
    if !(switched || moved || fitted.is_changed() || grid.is_changed() || rev_changed) {
        return;
    }
    let tuning = grid.tuning().filter(|_| used && !switched_off());
    let Some(tuning) = tuning else {
        if maps.made_for.is_some() {
            let next_gen = maps.generation.wrapping_add(1);
            *maps = BeamMaps {
                generation: next_gen,
                ..default()
            };
            let _ = images.insert(&BEAM_MAPS, map_image(1, &[OPEN]));
        }
        return;
    };
    if marks.0 != grid.generation {
        *marks = (
            grid.generation,
            scene
                .look
                .as_deref()
                .map_or_else(Vec::new, |look| parse_marks(&look.table)),
        );
    }
    let key: BuiltKey = (
        fitted.0.len(),
        marks.1.clone(),
        if moved || maps.made_for.is_none() {
            sun
        } else {
            held
        },
        tuning.beam_cone,
        tuning.reach,
    );
    let made_for = (grid.generation, key);
    if maps.made_for.as_ref() == Some(&made_for) {
        return;
    }
    let built = match scene
        .builds
        .shared::<Built>()
        .filter(|built| built.key == made_for.1)
    {
        Some(built) => built,
        None => std::sync::Arc::new(build(scene, &fitted.0, &marks.1, &tuning, made_for.1.2)),
    };
    let image = if built.faces.is_empty() {
        map_image(1, &[OPEN])
    } else {
        map_image(built.faces.len(), &built.depths)
    };
    let _ = images.insert(&BEAM_MAPS, image);
    let next_gen = maps.generation.wrapping_add(1);
    *maps = BeamMaps {
        lights: built.lights.clone(),
        air: built.air.clone(),
        glow: built.glow.clone(),
        built: Some(built),
        made_for: Some(made_for),
        generation: next_gen,
    };
}

impl BeamMaps {
    /// How much of the `k`th chosen light's light reaches `p`, from its maps,
    /// as `fog_grid.wesl`'s `beam_lit` gives it. `along` is where on the
    /// light's line its light comes from, and `half_length` half the line.
    pub(crate) fn lit(&self, k: usize, p: Vec3, along: f32, half_length: f32) -> f32 {
        let Some(built) = self.built.as_deref() else {
            return 1.0;
        };
        built.lit(k, p, along, half_length)
    }
}

impl Built {
    fn lit(&self, k: usize, p: Vec3, along: f32, half_length: f32) -> f32 {
        let Some(slot) = self.slots.get(k) else {
            return 1.0;
        };
        if slot.y == 0 {
            return 1.0;
        }
        if slot.z == 1 {
            let n = slot.y as f32;
            let t = ((along / half_length.max(1e-3) + 1.0) * 0.5 * n - 0.5).clamp(0.0, n - 1.0);
            let k0 = t.floor() as u32;
            let f = t - k0 as f32;
            let v0 = self.face_lit(slot.x + k0, p);
            if f <= 1e-4 || k0 + 1 >= slot.y {
                return v0;
            }
            return v0 * (1.0 - f) + self.face_lit(slot.x + k0 + 1, p) * f;
        }
        let first = slot.x;
        if slot.y == 6 {
            let at = self.faces[first as usize]
                .from_world
                .inverse()
                .w_axis
                .truncate();
            let d = p - at;
            let a = d.abs();
            let side = if a.x >= a.y && a.x >= a.z {
                u32::from(d.x <= 0.0)
            } else if a.y >= a.z {
                2 + u32::from(d.y <= 0.0)
            } else {
                4 + u32::from(d.z <= 0.0)
            };
            return self.face_lit(first + side, p);
        }
        self.face_lit(first, p)
    }

    fn face_lit(&self, f: u32, p: Vec3) -> f32 {
        let Some(face) = self.faces.get(f as usize) else {
            return 1.0;
        };
        let texels = MAP_SIZE * MAP_SIZE;
        let Some(map) = self
            .depths
            .get(f as usize * texels..(f as usize + 1) * texels)
        else {
            return 1.0;
        };
        let local = face.from_world.transform_point3(p);
        let size = MAP_SIZE as f32;
        let mut uv = local.truncate() * face.scale;
        let mut texel = 2.0 / (face.scale * size);
        if !face.ortho {
            if local.z <= face.near {
                return 1.0;
            }
            uv /= local.z;
            texel *= local.z;
        }
        if uv.x.abs() >= 1.0 || uv.y.abs() >= 1.0 || local.z >= face.far {
            return 1.0;
        }
        let st = Vec2::new(uv.x * 0.5 + 0.5, 0.5 - uv.y * 0.5) * size - 0.5;
        let base = st.floor();
        let frac = st - base;
        let z = local.z - (0.1 + texel * 2.0);
        let top = MAP_SIZE as i32 - 1;
        let mut lit = [0.0_f32; 4];
        for (k, l) in lit.iter_mut().enumerate() {
            let x = (base.x as i32 + (k & 1) as i32).clamp(0, top) as usize;
            let y = (base.y as i32 + (k >> 1) as i32).clamp(0, top) as usize;
            *l = if map[y * MAP_SIZE + x] >= z { 1.0 } else { 0.0 };
        }
        let top_row = lit[0] + (lit[1] - lit[0]) * frac.x;
        let bottom_row = lit[2] + (lit[3] - lit[2]) * frac.x;
        top_row + (bottom_row - top_row) * frac.y
    }
}

/// The sun's map: it looks down the sun's way over the walkable rooms.
fn sun_face_for(tris: &[[Vec3; 3]], way: Vec3) -> Option<Face> {
    let (mut lo, mut hi) = (Vec3::splat(f32::MAX), Vec3::splat(f32::MIN));
    for tri in tris {
        for p in tri {
            lo = lo.min(*p);
            hi = hi.max(*p);
        }
    }
    if lo.x > hi.x {
        return None;
    }
    let centre = (lo + hi) * 0.5;
    let half = ((hi - lo).xz().length() * 0.5 + SUN_MARGIN_M).min(SUN_MOST_M * 0.5);
    let reach = (hi - lo).length() + SUN_MARGIN_M * 2.0;
    let from = centre + way * reach * 0.5;
    Some(Face {
        from_world: Face::looking(from, -way, Vec3::Y),
        scale: 1.0 / half,
        ortho: true,
        near: 0.0,
        far: reach * 1.5,
    })
}

/// The area's solid triangles in Bevy space, as the rain map takes them.
fn solid_triangles(scene: &LoadedScene) -> Vec<[Vec3; 3]> {
    let to_bevy = kjk_game::scene::game_to_bevy();
    let mut solid = vec![false; scene.models.len()];
    for idx in scene.rooms.iter().filter_map(|room| room.model) {
        solid[idx] = true;
    }
    for &idx in scene.instance_models.values() {
        if let Some(s) = solid.get_mut(idx) {
            *s = true;
        }
    }
    let mut floor_top = f32::MIN;
    for room in scene
        .rooms
        .iter()
        .filter(|room| !kjk_game::fight_rooms::seen_only(room))
    {
        let Some(idx) = room.model else { continue };
        let placed = &scene.models[idx];
        let frame = kjk_game::scene::placement(placed);
        for mesh in &placed.ir.meshes {
            let node = frame * kjk_game::scene::to_mat4(&placed.ir.nodes[mesh.node].world);
            for p in &mesh.positions {
                floor_top =
                    floor_top.max((to_bevy * node.transform_point3(Vec3::from_array(*p))).y);
            }
        }
    }
    let sky_y = floor_top + SKY_ABOVE_FLOOR_M;
    let mut tris = Vec::new();
    for (idx, placed) in scene.models.iter().enumerate() {
        if !solid[idx] {
            continue;
        }
        let frame = kjk_game::scene::placement(placed);
        for mesh in &placed.ir.meshes {
            if mesh.skin.is_some() || mesh.dangly.is_some() || mesh.alpha < 0.99 {
                continue;
            }
            let facts = mesh.texture.as_deref().and_then(|name| {
                scene
                    .textures
                    .get(name)
                    .or_else(|| scene.textures.get(&name.to_ascii_lowercase()))
                    .map(|ir| &ir.facts)
            });
            // Glass, light beams, decals and grates let light through.
            if facts.is_some_and(|f| f.decal || f.blending != Blending::Default) {
                continue;
            }
            let node = frame * kjk_game::scene::to_mat4(&placed.ir.nodes[mesh.node].world);
            let corners: Vec<Vec3> = mesh
                .positions
                .iter()
                .map(|p| to_bevy * node.transform_point3(Vec3::from_array(*p)))
                .collect();
            for tri in mesh.indices.as_chunks::<3>().0 {
                let (Some(&a), Some(&b), Some(&c)) = (
                    corners.get(tri[0] as usize),
                    corners.get(tri[1] as usize),
                    corners.get(tri[2] as usize),
                ) else {
                    continue;
                };
                if a.y.min(b.y).min(c.y) > sky_y {
                    continue;
                }
                tris.push([a, b, c]);
            }
        }
    }
    tris
}

/// Writes each face's map as a grey picture (`KJK_FOG_BEAMS_DUMP`): black
/// at the lamp, white at its reach or where nothing stands.
fn dump(dir: &std::path::Path, faces: &[Face], depths: &[f32]) {
    let _ = std::fs::create_dir_all(dir);
    let texels = MAP_SIZE * MAP_SIZE;
    for (k, (face, map)) in faces.iter().zip(depths.chunks(texels)).enumerate() {
        let mut bytes = format!("P5\n{MAP_SIZE} {MAP_SIZE}\n255\n").into_bytes();
        bytes.extend(
            map.iter()
                .map(|d| ((d / face.far).clamp(0.0, 1.0) * 255.0) as u8),
        );
        let _ = std::fs::write(dir.join(format!("face{k:02}.pgm")), bytes);
    }
}

/// Draws every face's map on Bevy's compute threads, so a machine with
/// few cores, such as a Steam Deck, runs no more threads than it has.
fn draw_faces(faces: &[Face], tris: &[[Vec3; 3]]) -> Vec<f32> {
    let texels = MAP_SIZE * MAP_SIZE;
    let mut depths = vec![OPEN; texels * faces.len()];
    let pool = bevy::tasks::ComputeTaskPool::get_or_init(bevy::tasks::TaskPool::default);
    pool.scope(|scope| {
        for (face, out) in faces.iter().zip(depths.chunks_mut(texels)) {
            scope.spawn(async move { draw_face(face, tris, out) });
        }
    });
    depths
}

/// Draws one face: the nearest depth along its look in each texel.
fn draw_face(face: &Face, tris: &[[Vec3; 3]], out: &mut [f32]) {
    let size = MAP_SIZE as f32;
    let origin = face.from_world.inverse().w_axis.truncate();
    let reach2 = face.far * face.far;
    let mut poly: Vec<Vec3> = Vec::with_capacity(8);
    let mut clipped: Vec<Vec3> = Vec::with_capacity(8);
    for tri in tris {
        if !face.ortho {
            // A triangle wholly past the lamp's reach is left out.
            let centre = (tri[0] + tri[1] + tri[2]) / 3.0;
            let radius = tri
                .iter()
                .map(|p| p.distance(centre))
                .fold(0.0_f32, f32::max);
            let d = centre.distance(origin) - radius;
            if d > 0.0 && d * d > reach2 {
                continue;
            }
        }
        poly.clear();
        poly.extend(tri.iter().map(|p| face.from_world.transform_point3(*p)));
        if !face.ortho {
            if poly.iter().all(|p| p.z < face.near) || poly.iter().all(|p| p.z > face.far) {
                continue;
            }
            // Cut at the near plane.
            clipped.clear();
            for k in 0..poly.len() {
                let a = poly[k];
                let b = poly[(k + 1) % poly.len()];
                let a_in = a.z >= face.near;
                let b_in = b.z >= face.near;
                if a_in {
                    clipped.push(a);
                }
                if a_in != b_in {
                    let t = (face.near - a.z) / (b.z - a.z);
                    clipped.push(a.lerp(b, t));
                }
            }
            std::mem::swap(&mut poly, &mut clipped);
            if poly.len() < 3 {
                continue;
            }
        }
        // Each corner on the map, with 1/z (perspective) or z (the sun's).
        let screen: Vec<Vec3> = poly
            .iter()
            .map(|p| {
                let (sx, sy, w) = if face.ortho {
                    (p.x * face.scale, p.y * face.scale, p.z)
                } else {
                    (p.x * face.scale / p.z, p.y * face.scale / p.z, 1.0 / p.z)
                };
                Vec3::new((sx * 0.5 + 0.5) * size, (0.5 - sy * 0.5) * size, w)
            })
            .collect();
        for k in 1..screen.len() - 1 {
            fill(face.ortho, screen[0], screen[k], screen[k + 1], out);
        }
    }
}

/// Fills the texels whose centres a triangle on the map covers.
fn fill(ortho: bool, a: Vec3, b: Vec3, c: Vec3, out: &mut [f32]) {
    let size = MAP_SIZE as f32;
    let lo = a.min(b).min(c);
    let hi = a.max(b).max(c);
    if hi.x < 0.0 || hi.y < 0.0 || lo.x > size || lo.y > size {
        return;
    }
    let area = (b.x - a.x) * (c.y - a.y) - (b.y - a.y) * (c.x - a.x);
    if area.abs() < 1e-9 {
        return;
    }
    let x0 = (lo.x - 0.5).ceil().max(0.0) as usize;
    let y0 = (lo.y - 0.5).ceil().max(0.0) as usize;
    let x1 = ((hi.x - 0.5).floor().min(size - 1.0)).max(-1.0);
    let y1 = ((hi.y - 0.5).floor().min(size - 1.0)).max(-1.0);
    if x1 < 0.0 || y1 < 0.0 {
        return;
    }
    let (x1, y1) = (x1 as usize, y1 as usize);
    let inv = 1.0 / area;
    for y in y0..=y1 {
        let py = y as f32 + 0.5;
        let row = y * MAP_SIZE;
        for x in x0..=x1 {
            let px = x as f32 + 0.5;
            let w0 = ((b.x - px) * (c.y - py) - (b.y - py) * (c.x - px)) * inv;
            let w1 = ((c.x - px) * (a.y - py) - (c.y - py) * (a.x - px)) * inv;
            let w2 = 1.0 - w0 - w1;
            if w0 < 0.0 || w1 < 0.0 || w2 < 0.0 {
                continue;
            }
            let v = w0 * a.z + w1 * b.z + w2 * c.z;
            let depth = if ortho { v } else { 1.0 / v.max(1e-9) };
            let texel = &mut out[row + x];
            if depth < *texel {
                *texel = depth;
            }
        }
    }
}

/// Writes this frame's beams for the grid. `quality` is the Volumetrics
/// setting; `traced` says whether the ray-traced structures are traced.
pub(crate) fn frame(maps: &BeamMaps, quality: VolumetricsQuality, traced: bool) -> FogBeamFrame {
    let beams = !switched_off()
        && matches!(
            quality,
            VolumetricsQuality::High | VolumetricsQuality::Ultra
        );
    let rays = beams && quality == VolumetricsQuality::Ultra && traced;
    let lights = if beams { maps.lights.len() } else { 0 };
    let mut bytes: Vec<u8> = Vec::with_capacity(UNIFORM_BYTES);
    let built = maps.built.as_deref();
    let sun = match built {
        Some(built) if beams => built.sun_face.map_or(0, |f| f + 1),
        _ => 0,
    };
    for word in [lights as u32, u32::from(rays), sun, MAP_SIZE as u32] {
        bytes.extend_from_slice(&word.to_le_bytes());
    }
    for k in 0..MAX_BEAMS {
        let slot = built
            .and_then(|built| built.slots.get(k).copied())
            .unwrap_or(UVec3::ZERO);
        for word in [slot.x, slot.y, slot.z, 0] {
            bytes.extend_from_slice(&word.to_le_bytes());
        }
    }
    for k in 0..MAX_FACES {
        let face = built.and_then(|built| built.faces.get(k));
        let (matrix, info) = face.map_or((Mat4::IDENTITY, Vec4::ZERO), |f| {
            (
                f.from_world,
                Vec4::new(f.scale, f32::from(u8::from(f.ortho)), f.near, f.far),
            )
        });
        for v in matrix.to_cols_array().into_iter().chain(info.to_array()) {
            bytes.extend_from_slice(&v.to_le_bytes());
        }
    }
    debug_assert_eq!(bytes.len(), UNIFORM_BYTES);
    FogBeamFrame {
        uniform: bytes,
        rays,
        lights,
        generation: maps.generation,
    }
}
