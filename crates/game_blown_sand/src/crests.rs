//! The thin veil of grains that a strong gust tears off the crests of the
//! sand's swells and dunes. A rough trial.
//!
//! The `[sand_gust]` table of an area's ground file switches it on
//! (`kjk_game::sand_gust`), beside its `[sand_rise]` one. It shares nothing
//! with the `[blown_sand]` table, which is about high edges.
//!
//! The crests are found while the area loads. Each stretch of a crest is one
//! draw of small quads (`crest_sand.wesl`). It is hidden until the gust
//! reaches it, and again once its last grain has fallen.

use std::any::Any;
use std::sync::Arc;

use bevy::asset::RenderAssetUsages;
use bevy::camera::primitives::Aabb;
use bevy::light::{NotShadowCaster, NotShadowReceiver};
use bevy::mesh::{Indices, MeshVertexBufferLayoutRef, PrimitiveTopology};
use bevy::pbr::{MaterialPipeline, MaterialPipelineKey};
use bevy::prelude::*;
use bevy::render::render_resource::{
    AsBindGroup, RenderPipelineDescriptor, SpecializedMeshPipelineError,
};
use bevy::shader::ShaderRef;
use kjk_game::lifecycle_view::SceneCamera;
use kjk_game::rolloff::{LightingMode, linear_main_active};
use kjk_game::sand_gust::SandGust;
use kjk_game::sand_rise::SandRise;
use kjk_game::scene::{PrimaryScene, SceneSpawn, game_to_bevy};
use kjk_game::sky_now::{Reader, SkyNow, SkySet};
use kjk_game::viewer::LoadedScene;

use crate::edges::Tops;
use crate::{MOMENT_S, MOMENTS, SHADERS, SandParams};

const WARMUP_KIND: &str = "crest_sand";

/// The quads of a stretch by how near the camera is, and the metres up to
/// which each is taken. A stretch keeps its quads for a whole gust.
const QUADS: [(u32, f32); 4] = [
    (14000, 13.0),
    (7000, 26.0),
    (5000, 55.0),
    (4500, f32::INFINITY),
];
/// How far the sand of a swell and of a dune flies, in metres.
const SWELL_REACH_M: f32 = 3.6;
const DUNE_REACH_M: f32 = 13.0;
/// The texture of the ground whose crests give off sand.
const SAND: &str = "lta_flr01a";
/// The most stretches of dunes.
const MOST_DUNES: usize = 160;

/// A stretch of a crest, in game space.
#[derive(Clone, Copy, Debug)]
struct Stretch {
    from: Vec3,
    to: Vec3,
    reach_m: f32,
    strength: f32,
    /// Whether the crest ends at `from` and at `to`.
    ends: [bool; 2],
}

pub(crate) struct Crests {
    stretches: Vec<Stretch>,
    pub(crate) colour: Vec3,
    /// The height of the drawn sand (`rush.rs`).
    pub(crate) land: crate::rush::Land,
}

/// Finds the places along the wind where `height` has a crest, on lanes
/// `step` metres apart, and joins them into stretches.
fn stretches(
    lanes: Vec<Vec<Vec3>>,
    lane_m: f32,
    longest: usize,
    of: impl Fn(Vec3) -> f32,
    reach_m: f32,
) -> Vec<Stretch> {
    let mut open: Vec<Vec<Vec3>> = Vec::new();
    let mut lines: Vec<Vec<Vec3>> = Vec::new();
    for lane in lanes {
        let mut left = lane;
        let mut still = Vec::new();
        for mut line in open {
            let last = *line.last().expect("a line has a point");
            let next = (left.iter().enumerate())
                .map(|(i, p)| (i, p.truncate().distance(last.truncate())))
                .min_by(|a, b| a.1.total_cmp(&b.1));
            match next {
                Some((i, far)) if far < 2.2 * lane_m => {
                    line.push(left.swap_remove(i));
                    still.push(line);
                }
                _ => lines.push(line),
            }
        }
        still.extend(left.into_iter().map(|p| vec![p]));
        open = still;
    }
    lines.extend(open);
    let mut found = Vec::new();
    for line in lines.iter().filter(|line| line.len() >= 3) {
        let parts = (line.len() - 1).div_ceil(longest);
        for part in 0..parts {
            let first = part * longest;
            let last = ((part + 1) * longest).min(line.len() - 1);
            let middle = line[usize::midpoint(first, last)];
            found.push(Stretch {
                from: line[first],
                to: line[last],
                reach_m,
                strength: of(middle),
                ends: [part == 0, part + 1 == parts],
            });
        }
    }
    found
}

fn smooth(lo: f32, hi: f32, v: f32) -> f32 {
    let t = ((v - lo) / (hi - lo)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn swells(gust: &SandGust, rise: &SandRise, tops: &Tops, sand: &Tops) -> Vec<Stretch> {
    const LANE_M: f32 = 0.5;
    const STEP_M: f32 = 0.08;
    let reach = rise.reach_m[1];
    let side = (reach / LANE_M) as i32;
    let steps = (reach / STEP_M) as i32;
    let lanes = (-side..=side)
        .map(|lane| {
            let at = |step: i32| {
                gust.centre
                    + gust.wind * (step as f32 * STEP_M)
                    + gust.wind.perp() * (lane as f32 * LANE_M)
            };
            (-steps..=steps)
                .filter_map(|step| {
                    let p = at(step);
                    let here = rise.at(p);
                    let crest = here > 0.10
                        && here > rise.at(at(step - 1))
                        && here >= rise.at(at(step + 1))
                        // The lee side falls away.
                        && here - rise.at(p + gust.wind * 0.9) > 0.04;
                    let floor = tops.at(p);
                    // Nothing stands on it, such as the crawler.
                    let bare = [-0.6, 0.6]
                        .iter()
                        .all(|m| (tops.at(p + gust.wind * *m) - floor).abs() < 0.35);
                    let sandy = floor.is_finite() && (floor - sand.at(p)).abs() < 0.1;
                    (crest && bare && sandy).then(|| p.extend(floor + here))
                })
                .collect()
        })
        .collect();
    let of = |p: Vec3| smooth(0.05, 0.28, rise.at(p.truncate()));
    stretches(lanes, LANE_M, 6, of, SWELL_REACH_M)
}

fn dunes(gust: &SandGust, tops: &Tops, sand: &Tops) -> Vec<Stretch> {
    const LANE_M: f32 = 1.5;
    const STEP_M: f32 = 0.5;
    const FAR_M: f32 = 170.0;
    let side = (FAR_M / LANE_M) as i32;
    let steps = (FAR_M / STEP_M) as i32;
    let lanes = (-side..=side)
        .map(|lane| {
            (-steps..=steps)
                .filter_map(|step| {
                    let p = gust.centre
                        + gust.wind * (step as f32 * STEP_M)
                        + gust.wind.perp() * (lane as f32 * LANE_M);
                    let here = tops.at(p);
                    let on = |m: f32| tops.at(p + gust.wind * m);
                    let highest = (1..=6).all(|i| {
                        let m = 0.5 * i as f32;
                        here >= on(m) && here > on(-m) - 0.02
                    });
                    // A rounded dune, and no wall or rock.
                    let soft = [-1.0_f32, -0.5, 0.5, 1.0]
                        .iter()
                        .all(|m| (on(*m) - here).abs() < 1.0 * m.abs());
                    let falls = here - on(5.0) > 0.45;
                    // Not the roof of the crawler, nor a rock.
                    let bare = (here - sand.at(p)).abs() < 0.1;
                    (here.is_finite() && bare && highest && soft && falls).then(|| p.extend(here))
                })
                .collect()
        })
        .collect();
    let mut found = stretches(lanes, LANE_M, 4, |_| 1.7, DUNE_REACH_M);
    let far = |s: &Stretch| s.from.truncate().distance(gust.centre);
    found.sort_by(|a, b| far(a).total_cmp(&far(b)));
    found.truncate(MOST_DUNES);
    found
}

pub(crate) fn build(scene: &LoadedScene, _: vfs::Game) -> Option<Arc<dyn Any + Send + Sync>> {
    let ground = &scene.ground.as_ref()?.ground;
    let gust = ground.sand_gust.filter(|gust| gust.veil > 0.0)?;
    let rise = ground.sand_rise.as_ref()?;
    let started = std::time::Instant::now();
    let rooms = distance::area::rooms(&scene.rooms, &scene.models, &scene.area_data, &|_| None)
        .inspect_err(|why| warn!("crest sand: {why}"))
        .ok()?;
    let tops = Tops::of(&rooms, &|_| false)?;
    let sand = Tops::of(&rooms, &|name| !name.eq_ignore_ascii_case(SAND))?;
    let mut found = swells(&gust, rise, &tops, &sand);
    let of_swells = found.len();
    found.extend(dunes(&gust, &tops, &sand));
    info!(
        "crest sand: {of_swells} stretches of swells and {} of dunes in {} ms",
        found.len() - of_swells,
        started.elapsed().as_millis()
    );
    for s in found.iter().skip(of_swells).take(12) {
        debug!("crest sand: a dune from {:.1} to {:.1}", s.from, s.to);
    }
    Some(Arc::new(Crests {
        land: crate::rush::Land::of(&gust, rise, &tops),
        stretches: found,
        colour: Vec3::new(0.86, 0.66, 0.36).powf(kjk_game::stored_fill::GAMMA),
    }))
}

#[derive(Asset, TypePath, AsBindGroup, Clone, Debug)]
pub(crate) struct CrestMaterial {
    #[uniform(0)]
    params: SandParams,
}

impl Material for CrestMaterial {
    fn vertex_shader() -> ShaderRef {
        ShaderRef::Handle(SHADERS[1].handle())
    }

    fn fragment_shader() -> ShaderRef {
        ShaderRef::Handle(SHADERS[1].handle())
    }

    fn alpha_mode(&self) -> AlphaMode {
        AlphaMode::Premultiplied
    }

    fn enable_prepass() -> bool {
        false
    }

    fn enable_shadows() -> bool {
        false
    }

    fn specialize(
        _: &MaterialPipeline,
        descriptor: &mut RenderPipelineDescriptor,
        layout: &MeshVertexBufferLayoutRef,
        _: MaterialPipelineKey<Self>,
    ) -> Result<(), SpecializedMeshPipelineError> {
        descriptor.vertex.buffers = vec![
            layout
                .0
                .get_layout(&[Mesh::ATTRIBUTE_POSITION.at_shader_location(0)])?,
        ];
        descriptor.primitive.cull_mode = None;
        Ok(())
    }
}

fn stand_in(_words: &[&str], entity: Entity, world: &mut World) {
    let material = world
        .resource_mut::<Assets<CrestMaterial>>()
        .add(CrestMaterial {
            params: SandParams::default(),
        });
    world.entity_mut(entity).insert(MeshMaterial3d(material));
}

/// `count` quads, each corner with its side in x and y and its quad's number
/// in z.
pub(crate) fn quads(count: u32) -> Mesh {
    let corners = (0..count).flat_map(|n| {
        [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)]
            .map(|(x, y): (f32, f32)| [x, y, n as f32])
    });
    let indices = (0..count).flat_map(|n| [0, 1, 2, 0, 2, 3].map(|corner| n * 4 + corner));
    Mesh::new(
        PrimitiveTopology::TriangleList,
        RenderAssetUsages::RENDER_WORLD,
    )
    .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, corners.collect::<Vec<[f32; 3]>>())
    .with_inserted_indices(Indices::U32(indices.collect()))
}

#[derive(Resource, Default)]
struct Meshes(Vec<Handle<Mesh>>);

/// A stretch's entity, by its number in `Crests::stretches`.
#[derive(Component)]
struct CrestOf(usize);

pub(crate) struct CrestSandPlugin;

impl Plugin for CrestSandPlugin {
    fn build(&self, app: &mut App) {
        game_render::extract_gates::gate_material::<CrestMaterial>(app);
        game_render::warmup::register_stand_ins(app, WARMUP_KIND, 0, stand_in);
        app.init_resource::<Meshes>()
            .add_plugins(MaterialPlugin::<CrestMaterial>::default())
            .add_systems(
                Update,
                (
                    spawn
                        .after(SceneSpawn)
                        .before(kjk_game::pipelines::WarmupStart),
                    blow.after(spawn).after(SkySet),
                ),
            );
    }
}

#[allow(clippy::too_many_arguments)]
fn spawn(
    mut commands: Commands,
    primary: PrimaryScene,
    lighting: Option<Res<LightingMode>>,
    old: Query<Entity, With<CrestOf>>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut kept: ResMut<Meshes>,
    mut materials: ResMut<Assets<CrestMaterial>>,
    mut spawned: Local<Option<bool>>,
) {
    let Some(scene) = primary.get() else { return };
    let enhanced = lighting.is_some_and(|lighting| lighting.enhanced());
    if !primary.is_changed() && *spawned == Some(enhanced) {
        return;
    }
    *spawned = Some(enhanced);
    for entity in &old {
        commands.entity(entity).try_despawn();
    }
    let gust = scene.ground.as_ref().and_then(|g| g.ground.sand_gust);
    let (Some(crests), Some(gust), Some(root), true) = (
        scene.builds.get::<Crests>(),
        gust,
        primary.root(),
        enhanced,
    ) else {
        kept.0.clear();
        return;
    };
    kept.0 = QUADS
        .iter()
        .map(|(count, _)| meshes.add(quads(*count)))
        .collect();
    let to_bevy = game_to_bevy();
    for (n, s) in crests.stretches.iter().enumerate() {
        let wind = to_bevy * gust.wind.extend(0.0);
        let material = materials.add(CrestMaterial {
            params: SandParams {
                from: (to_bevy * s.from).extend(s.reach_m),
                to: (to_bevy * s.to).extend((n % 997) as f32),
                wind: wind.extend(0.0),
                colour: crests.colour.extend(gust.veil * s.strength),
                lit1: Vec3::ONE.extend(f32::from(u8::from(s.ends[0]))),
                lit2: Vec3::ONE.extend(f32::from(u8::from(s.ends[1]))),
                ..SandParams::default()
            },
        });
        let away = (gust.wind * s.reach_m * 2.2).extend(0.0);
        let ends = [s.from, s.to, s.from + away, s.to + away];
        let low = ends.into_iter().fold(Vec3::MAX, Vec3::min) - 2.0;
        let high = ends.into_iter().fold(Vec3::MIN, Vec3::max) + 2.0;
        let middle = low.midpoint(high);
        let part = commands
            .spawn((
                CrestOf(n),
                game_render::warmup::WarmupMesh(&[WARMUP_KIND]),
                Mesh3d(kept.0[QUADS.len() - 1].clone()),
                MeshMaterial3d(material),
                Transform::from_translation(middle),
                Aabb::from_min_max(low - middle, high - middle),
                Visibility::Hidden,
                NotShadowCaster,
                NotShadowReceiver,
                Name::new("crest sand"),
            ))
            .id();
        commands.entity(root).add_child(part);
    }
}

/// Hands the clock, the gust and the suns now to each stretch, and hides
/// those it does not blow on.
#[allow(clippy::too_many_arguments, clippy::type_complexity)]
fn blow(
    now: Res<SkyNow>,
    primary: PrimaryScene,
    lighting: Option<Res<LightingMode>>,
    cameras: Query<&Msaa, SceneCamera>,
    eyes: Query<&GlobalTransform, SceneCamera>,
    time: Res<Time>,
    kept: Res<Meshes>,
    mut stretches: Query<(
        &CrestOf,
        &MeshMaterial3d<CrestMaterial>,
        &mut Mesh3d,
        &mut Visibility,
    )>,
    mut materials: ResMut<Assets<CrestMaterial>>,
) {
    let Some(scene) = primary.get().filter(|_| !stretches.is_empty()) else {
        return;
    };
    let clock = time.elapsed_secs_wrapped();
    let (Some(crests), Some((gust, seconds))) =
        (scene.builds.get::<Crests>(), kjk_game::sand_gust::at(clock))
    else {
        return;
    };
    let eye = eyes
        .iter()
        .next()
        .map_or(Vec3::ZERO, |eye| game_to_bevy().inverse() * eye.translation());
    let [(way1, sun1), (way2, sun2)] = now.suns(Reader::BlownSand).packed();
    let soft = (now.file().and_then(|sky| sky.soft_light))
        .map_or(Vec3::from_array(scene.ambient), |soft| {
            Vec3::from_array(soft.map(|v| v as f32))
        })
        .powf(kjk_game::stored_fill::GAMMA);
    let linear = linear_main_active(lighting.as_deref(), &cameras);
    for (CrestOf(n), material, mut mesh, mut visibility) in &mut stretches {
        let Some(s) = crests.stretches.get(*n) else {
            continue;
        };
        let at = s.from.midpoint(s.to);
        let blew: [f32; MOMENTS] = std::array::from_fn(|moment| {
            gust.strength(at.truncate(), seconds - moment as f32 * MOMENT_S)
        });
        let shows = blew.iter().any(|blew| *blew > 0.0);
        if shows && *visibility == Visibility::Hidden {
            let far = eye.distance(at);
            let nearest = QUADS.iter().position(|(_, to)| far < *to);
            if let Some(quads) = nearest.and_then(|n| kept.0.get(n)) {
                mesh.0 = quads.clone();
            }
        }
        visibility.set_if_neq(if shows {
            Visibility::Inherited
        } else {
            Visibility::Hidden
        });
        if !shows {
            continue;
        }
        let quads = (kept.0.iter())
            .position(|kept| *kept == mesh.0)
            .map_or(QUADS[0].0, |n| QUADS[n].0);
        if let Some(mut material) = materials.get_mut(&material.0) {
            let params = &mut material.params;
            params.wind.w = seconds;
            (params.way1, params.sun1, params.way2, params.sun2) = (way1, sun1, way2, sun2);
            // The number of quads tells the shader which of them are dust.
            params.sun1.w = quads as f32;
            params.soft = soft.extend(if linear { 1.0 } else { 0.0 });
            params.blew = std::array::from_fn(|row| Vec4::from_slice(&blew[row * 4..]));
        }
    }
}
