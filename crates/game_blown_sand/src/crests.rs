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
use kjk_game::scene::{PrimaryScene, SceneSpawn, game_to_bevy};
use kjk_game::sky_now::{Reader, SkyNow, SkySet};
use kjk_game::viewer::LoadedScene;

use crate::edges::Tops;
use crate::{AreaSand, MOMENT_S, MOMENTS, SHADERS, SandParams};

const WARMUP_KIND: &str = "crest_sand";

/// The quads of a stretch by how near the camera is, and the metres up to
/// which each is taken. A stretch keeps its quads for a whole gust.
const QUADS: [(u32, f32); 4] = [
    (9000, 45.0),
    (6000, 80.0),
    (4500, 130.0),
    (3000, f32::INFINITY),
];
/// How far the sand of a low and of a high dune flies, in metres.
const DUNE_REACH_M: [f32; 2] = [13.0, 26.0];
/// The texture of the ground whose crests give off sand.
const SAND: &str = "lta_flr01a";
/// The most stretches of dunes.
const MOST_DUNES: usize = 420;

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
    pub(crate) look: kjk_game::shading_file::FlyingSandLook,
    /// The height of the drawn sand (`rush.rs`).
    pub(crate) land: crate::rush::Land,
}

/// Finds the places along the wind where `height` has a crest, on lanes
/// `step` metres apart, and joins them into stretches.
fn stretches(
    lanes: Vec<Vec<Vec3>>,
    lane_m: f32,
    longest: usize,
    of: impl Fn(Vec3) -> [f32; 2],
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
            let [strength, reach_m] = of(middle);
            found.push(Stretch {
                from: line[first],
                to: line[last],
                reach_m,
                strength,
                ends: [part == 0, part + 1 == parts],
            });
        }
    }
    found
}

/// Whether the crests of the scene's dunes smoke, and its high edges with them.
pub(crate) fn smokes(scene: &LoadedScene) -> bool {
    let gust = scene.ground.as_ref().and_then(|g| g.ground.sand_gust);
    gust.is_some() && scene.builds.get::<Crests>().is_some()
}

/// The high edges of the area's `[blown_sand]` table, as stretches.
fn edges(sand: &AreaSand) -> impl Iterator<Item = (Stretch, [Vec3; 2])> {
    sand.places.iter().map(|place| {
        let stretch = Stretch {
            from: place.from,
            to: place.to,
            reach_m: sand.reach_m,
            strength: sand.strength * place.strength * place.from.distance(place.to),
            ends: [true, true],
        };
        (stretch, place.lit)
    })
}

fn dunes(gust: &SandGust, over: Vec2, tops: &Tops, sand: &Tops) -> Vec<Stretch> {
    const LANE_M: f32 = 1.5;
    const STEP_M: f32 = 0.5;
    const FAR_M: f32 = 300.0;
    let side = (FAR_M / LANE_M) as i32;
    let steps = (FAR_M / STEP_M) as i32;
    let lanes = (-side..=side)
        .map(|lane| {
            (-steps..=steps)
                .filter_map(|step| {
                    let p = gust.centre
                        + over * (step as f32 * STEP_M)
                        + over.perp() * (lane as f32 * LANE_M);
                    let here = tops.at(p);
                    let on = |m: f32| tops.at(p + over * m);
                    // The broad dunes have no sharp edge, only a highest line.
                    let highest = (1..=8).all(|i| {
                        let m = 0.5 * i as f32;
                        here >= on(m) && here > on(-m) - 0.02
                    });
                    // No wall or rock.
                    let soft = [-1.0_f32, -0.5, 0.5, 1.0]
                        .iter()
                        .all(|m| (on(*m) - here).abs() < 1.0 * m.abs());
                    let falls = here - on(10.0) > 0.35 && here > on(-10.0);
                    // Not the roof of the crawler, nor a rock.
                    let bare = (here - sand.at(p)).abs() < 0.1;
                    (here.is_finite() && bare && highest && soft && falls).then(|| p.extend(here))
                })
                .collect()
        })
        .collect();
    stretches(lanes, LANE_M, 4, |p| {
        let on = |m: f32| tops.at(p.truncate() + over * m);
        let stands = p.z - 0.5 * (on(16.0) + on(-16.0));
        let high = ((stands - 0.6) / 2.4).clamp(0.0, 1.0);
        let [low, far] = DUNE_REACH_M;
        [1.35 + 0.65 * high, low + (far - low) * high]
    })
}

/// The sand's triangles with the drawn dunes raised out of them. The rooms'
/// own meshes do not have the dunes yet (`kjk_game::dunes`).
fn raised(scene: &LoadedScene) -> Vec<[Vec3; 3]> {
    let Some(area) = scene.ground.as_ref() else {
        return Vec::new();
    };
    let Some(dunes) = &area.ground.dunes else {
        return Vec::new();
    };
    let mut all = Vec::new();
    for placed in scene.rooms.iter().filter_map(|room| room.model) {
        let placed = &scene.models[placed];
        let parts = kjk_game::replacement::draw_meshes(&scene.area_data, &placed.ir, true);
        let rest = kjk_game::scene::node_rest_transforms(&placed.ir.nodes);
        let frame = kjk_game::scene::placement(placed);
        for part in parts.as_deref().unwrap_or(&placed.ir.meshes) {
            let sand = part.texture.as_ref();
            if !sand.is_some_and(|name| name.eq_ignore_ascii_case(SAND)) {
                continue;
            }
            let to_game = frame * rest.get(part.node).copied().unwrap_or(Mat4::IDENTITY);
            let wind = area.ground.sand_wind;
            let Some(mesh) = dunes.shaped(part, to_game, wind, &area.mask) else {
                continue;
            };
            let corner =
                |i: u32| to_game.transform_point3(Vec3::from_array(mesh.positions[i as usize]));
            all.extend((mesh.indices.as_chunks::<3>().0.iter()).map(|t| t.map(corner)));
        }
    }
    all
}

pub(crate) fn build(scene: &LoadedScene, _: vfs::Game) -> Option<Arc<dyn Any + Send + Sync>> {
    let ground = &scene.ground.as_ref()?.ground;
    let gust = ground.sand_gust.filter(|gust| gust.veil > 0.0)?;
    let rise = ground.sand_rise.as_ref()?;
    let started = std::time::Instant::now();
    let rooms = distance::area::rooms(&scene.rooms, &scene.models, &scene.area_data, &|_| None)
        .inspect_err(|why| warn!("crest sand: {why}"))
        .ok()?;
    let mut tops = Tops::of(&rooms, &|_| false)?;
    let mut sand = Tops::of(&rooms, &|name| !name.eq_ignore_ascii_case(SAND))?;
    let dunes_drawn = raised(scene);
    tops.lay_all(&dunes_drawn);
    sand.lay_all(&dunes_drawn);
    // The dunes stand across the area's wind, and some across a second one.
    let mut ridges = dunes(&gust, gust.wind, &tops, &sand);
    if let Some(turn) = ground.dunes.as_ref().and_then(|dunes| dunes.turn) {
        let more = dunes(&gust, Vec2::from_array(turn.wind).normalize(), &tops, &sand);
        let middle = |s: &Stretch| s.from.midpoint(s.to);
        for s in more {
            if ridges.iter().all(|r| middle(r).distance(middle(&s)) > 3.0) {
                ridges.push(s);
            }
        }
    }
    ridges.sort_by(|a, b| {
        let far = |s: &Stretch| s.from.truncate().distance(gust.centre);
        far(a).total_cmp(&far(b))
    });
    ridges.truncate(MOST_DUNES);
    let found = ridges;
    info!(
        "crest sand: {} stretches of dunes in {} ms",
        found.len(),
        started.elapsed().as_millis()
    );
    for s in found.iter().take(12) {
        debug!("crest sand: a dune from {:.1} to {:.1}", s.from, s.to);
    }
    let look = ground.flying_sand;
    Some(Arc::new(Crests {
        land: crate::rush::Land::of(&gust, rise, &tops),
        stretches: found,
        colour: look
            .colour
            .truncate()
            .max(Vec3::ZERO)
            .powf(kjk_game::stored_fill::GAMMA),
        look,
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
    let (Some(crests), Some(gust), Some(root), true) =
        (scene.builds.get::<Crests>(), gust, primary.root(), enhanced)
    else {
        kept.0.clear();
        return;
    };
    kept.0 = QUADS
        .iter()
        .map(|(count, _)| meshes.add(quads(*count)))
        .collect();
    let to_bevy = game_to_bevy();
    let dunes = (crests.stretches.iter()).map(|s| (*s, [Vec3::ONE; 2]));
    let edges = scene.builds.get::<AreaSand>().into_iter().flat_map(edges);
    for (n, (s, lit)) in dunes.chain(edges).enumerate() {
        let wind = to_bevy * gust.wind.extend(0.0);
        let material = materials.add(CrestMaterial {
            params: SandParams {
                from: (to_bevy * s.from).extend(s.reach_m),
                to: (to_bevy * s.to).extend((n % 997) as f32),
                wind: wind.extend(0.0),
                colour: crests.colour.extend(gust.veil * s.strength),
                lit1: lit[0].extend(f32::from(u8::from(s.ends[0]))),
                lit2: lit[1].extend(f32::from(u8::from(s.ends[1]))),
                look: crests.look,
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
    let eye = eyes.iter().next().map_or(Vec3::ZERO, |eye| {
        game_to_bevy().inverse() * eye.translation()
    });
    let [(way1, sun1), (way2, sun2)] = now.suns(Reader::BlownSand).packed();
    let soft = (now.file().and_then(|sky| sky.soft_light))
        .map_or(Vec3::from_array(scene.ambient), |soft| {
            Vec3::from_array(soft.map(|v| v as f32))
        })
        .powf(kjk_game::stored_fill::GAMMA);
    let linear = linear_main_active(lighting.as_deref(), &cameras);
    let places = (scene.builds.get::<AreaSand>()).map_or(&[][..], |sand| &sand.places);
    let switch = kjk_game::live_env::var("KJK_BLOWN_SAND");
    for (CrestOf(n), material, mut mesh, mut visibility) in &mut stretches {
        let dunes = crests.stretches.len();
        let (at, edge) = match (crests.stretches.get(*n), n.checked_sub(dunes)) {
            (Some(s), _) => (s.from.midpoint(s.to), false),
            (None, Some(place)) if place < places.len() => {
                (places[place].from.midpoint(places[place].to), true)
            }
            _ => continue,
        };
        let blew: [f32; MOMENTS] = std::array::from_fn(|moment| {
            let then = seconds - moment as f32 * MOMENT_S;
            match switch.as_deref() {
                Some("off") if edge => 0.0,
                Some("on") if edge => 1.0,
                _ if edge => gust.smoke_off_edge(at.truncate(), then),
                _ => gust.smoke(at.truncate(), then),
            }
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
            params.sun2.w = f32::from(u8::from(edge));
            params.soft = soft.extend(if linear { 1.0 } else { 0.0 });
            params.blew = std::array::from_fn(|row| Vec4::from_slice(&blew[row * 4..]));
        }
    }
}
