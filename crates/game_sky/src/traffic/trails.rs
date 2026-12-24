//! The trails of the ships (`sky_trail.wesl`): ribbons that turn their width
//! to the camera, all in one mesh and one draw.
//!
//! A trail's points are the places where its ship was a moment ago, which
//! the lane gives for any second. Nothing is kept from frame to frame, so a
//! trail is the same after a pause or a jump in time.
//!
//! The same draw holds the glints: a soft point of light for each ship, with
//! all that its hull mirrors of the suns. A mirroring face is often smaller
//! than a pixel, so drawn by itself it would come and go from frame to frame.

use bevy::asset::RenderAssetUsages;
use bevy::camera::primitives::{Frustum, Sphere};
use bevy::camera::visibility::NoFrustumCulling;
use bevy::light::{NotShadowCaster, NotShadowReceiver};
use bevy::mesh::{Indices, MeshVertexBufferLayoutRef, PrimitiveTopology};
use bevy::pbr::{MaterialPipeline, MaterialPipelineKey};
use bevy::prelude::*;
use bevy::render::render_resource::{
    AsBindGroup, RenderPipelineDescriptor, ShaderType, SpecializedMeshPipelineError,
};
use bevy::render::storage::ShaderBuffer;
use bevy::shader::ShaderRef;
use kjk_game::lifecycle_view::SceneCamera;
use kjk_game::rolloff::{LightingMode, linear_main_active};
use kjk_game::scene::{PrimaryScene, animation_seconds, game_to_bevy};
use kjk_game::sky_file::flash::Flash;
use kjk_game::sky_file::traffic::{Lane, Trail};
use kjk_game::sky_now::{Reader, SkyNow, Suns};

use super::{Drawn, Light, Spot, light, place};
use crate::{SHADERS, SKY_TABLE};

/// The points along a trail (`STEPS` in `sky_trail.wesl`).
const STEPS: usize = 48;

/// A point of a trail (`Point` in `sky_trail.wesl`), in Bevy space.
#[derive(Clone, Copy, Debug, Default, PartialEq, ShaderType)]
struct Point {
    /// w its width.
    at: Vec4,
    /// rgb the share of each colour it scatters, w its density. For a glint,
    /// rgb the light of its middle.
    look: Vec4,
}

#[derive(Asset, TypePath, AsBindGroup, Clone, Debug)]
pub(super) struct TrailMaterial {
    #[uniform(0)]
    light: Light,
    #[storage(1, read_only)]
    points: Handle<ShaderBuffer>,
    #[texture(2)]
    #[sampler(3)]
    sky: Handle<Image>,
}

/// What the warm-up calls the trails' mesh.
const WARMUP_KIND: &str = "sky_trails";

fn stand_in(_words: &[&str], entity: Entity, world: &mut World) {
    let point = Point {
        at: Vec4::ZERO,
        look: Vec4::ZERO,
    };
    let points = world
        .resource_mut::<Assets<ShaderBuffer>>()
        .add(kjk_game::shader_data::buffer_of(&vec![point]));
    let material = world
        .resource_mut::<Assets<TrailMaterial>>()
        .add(TrailMaterial {
            light: Light::default(),
            points,
            sky: SKY_TABLE,
        });
    world.entity_mut(entity).insert(MeshMaterial3d(material));
}

impl Material for TrailMaterial {
    fn vertex_shader() -> ShaderRef {
        ShaderRef::Handle(SHADERS[4].handle())
    }

    fn fragment_shader() -> ShaderRef {
        ShaderRef::Handle(SHADERS[4].handle())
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

/// The ribbons and the glints, and how many of each there are.
#[derive(Component)]
pub(super) struct Ribbons(usize, usize);

pub(super) fn add(app: &mut App) {
    game_render::extract_gates::gate_material::<TrailMaterial>(app);
    game_render::warmup::register_stand_ins(app, WARMUP_KIND, 0, stand_in);
    app.add_plugins(MaterialPlugin::<TrailMaterial>::default());
}

/// Each corner as its point's number and its side, -1 or 1. A glint's corner
/// has two sides, a trail's only one.
fn mesh(trails: usize, glints: usize) -> Mesh {
    let mut corners = (0..trails * STEPS)
        .flat_map(|point| [[point as f32, -1.0, 0.0], [point as f32, 1.0, 0.0]])
        .collect::<Vec<[f32; 3]>>();
    let mut indices: Vec<u32> = (0..trails)
        .flat_map(|trail| {
            (0..STEPS - 1).flat_map(move |step| {
                let at = (2 * (trail * STEPS + step)) as u32;
                [at, at + 1, at + 2, at + 2, at + 1, at + 3]
            })
        })
        .collect();
    for glint in 0..glints {
        let (first, point) = (corners.len() as u32, (trails * STEPS + glint) as f32);
        corners.extend(
            [(-1.0, -1.0), (1.0, -1.0), (-1.0, 1.0), (1.0, 1.0)].map(|(x, y)| [point, x, y]),
        );
        indices.extend([0, 1, 2, 2, 1, 3].map(|corner| first + corner));
    }
    Mesh::new(
        PrimitiveTopology::TriangleList,
        RenderAssetUsages::RENDER_WORLD,
    )
    .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, corners)
    .with_inserted_indices(Indices::U32(indices))
}

/// How far the wind has bent the part of a trail that its ship left after
/// `metres` of flight, from -1 to 1. A part keeps its bend while it grows. The
/// waves are long against the points of a trail `length` metres long.
fn bend(metres: f64, length: f64, ship: usize) -> f32 {
    let wave = std::f64::consts::TAU / (0.55 * length).max(60.0);
    let at = metres * wave + 7.31 * ship as f64;
    (0.65 * at.sin() + 0.35 * (at * 1.7 + 1.1).sin()) as f32
}

/// How far the hull in the box from `low` to `high`, turned by `turn`, reaches
/// against the way it flies.
fn tail((low, high): (Vec3, Vec3), turn: Quat, way: Vec3) -> f32 {
    let back = turn.inverse() * -way;
    (back * low).max(back * high).element_sum()
}

/// Rounds the corners of a trail off, more the older it is. The first point
/// stays at the ship.
fn stir(places: &mut [Vec3; STEPS]) {
    for apart in [6, 4, 3, 2, 1, 1] {
        let was = *places;
        for (step, place) in places.iter_mut().enumerate().skip(1) {
            let apart = apart.min(step).min(STEPS - 1 - step);
            let middle = 0.5 * (was[step - apart] + was[step + apart]);
            *place = place.lerp(middle, 0.6 * (step as f32 / 8.0).min(1.0));
        }
    }
}

/// The points of the trail behind ship `ship` of `lane`, from its tail on.
fn points(
    (lane, index, ship): (&Lane, usize, usize),
    (trail, hull): (&Trail, (Vec3, Vec3)),
    (seconds, wind): (f64, Vec2),
    in_view: &impl Fn(Vec3, &Trail) -> bool,
    into: &mut Vec<Point>,
) {
    let metres = lane.metres();
    let speed = (metres / lane.flight_s()).max(0.1);
    let first = into.len();
    into.resize(first + STEPS, Point::default());
    let closes = lane.closes();
    let Spot {
        at,
        turn,
        size,
        rounds,
        there,
    } = place(lane, index, ship, seconds);
    if there <= 0.0 || !in_view(game_to_bevy() * at, trail) {
        return;
    }
    let round = rounds.floor();
    let before = place(lane, index, ship, seconds - 0.05);
    let way = (at - before.at).normalize_or_zero();
    // The ship may fly faster or slower here than on the whole path.
    let here = if before.rounds.floor() == round {
        f64::from(at.distance(before.at) / 0.05).max(0.1)
    } else {
        speed
    };
    let start = (f64::from(tail(hull, turn, way) * size) + trail.gap) / here;
    let colour = Vec3::from_array(trail.colour.map(|part| part as f32));
    let blown = Vec3::new(wind.x, wind.y, 0.0) * trail.waver as f32;
    let across = Vec3::new(-blown.y, blown.x, 0.4 * blown.length());
    let along = |step: usize| (step as f64 / (STEPS - 1) as f64).powf(1.4);
    let left = |step: usize| seconds - start - along(step) * trail.length / here;
    let mut places = [Vec3::ZERO; STEPS];
    let mut began = [0.0f32; STEPS];
    let mut last = at;
    // A flight gives the place of each part of the trail by its distance.
    let flown = lane.flight.as_ref().map(|flight| {
        let share = rounds.rem_euclid(1.0);
        let along = flight.metres_at((share * lane.round_s()) as f32);
        (flight, along, at - flight.place_at(along))
    });
    for step in 0..STEPS {
        if let Some((flight, ship_at, aside)) = &flown {
            let back = (start * here + along(step) * trail.length) as f32;
            let left = ship_at - back;
            let wrapped = if closes {
                left.rem_euclid(flight.length())
            } else {
                left.max(0.0)
            };
            places[step] = flight.place_at(wrapped) + *aside;
            began[step] = if closes {
                1.0
            } else {
                (left / (0.2 * trail.length) as f32).clamp(0.0, 1.0)
                    * lane.there(wrapped).min(there)
            };
            continue;
        }
        let was = place(lane, index, ship, left(step));
        let then = was.rounds;
        // Where an open path starts, the ship has come out of nowhere.
        let since = match (closes, then.floor() == round, lane.speed < 0.0) {
            (true, ..) => 1.0,
            (_, false, _) => 0.0,
            (_, _, false) => then - round,
            (_, _, true) => round + 1.0 - then,
        };
        if since > 0.0 {
            last = was.at;
        }
        places[step] = last;
        began[step] = (since * lane.round_s() * speed / (0.2 * trail.length)).clamp(0.0, 1.0)
            as f32
            * was.there.min(there);
    }
    if flown.is_none() {
        stir(&mut places);
    }
    for step in 0..STEPS {
        let (along, grown) = (along(step), along(step) as f32);
        let bent = across * bend(left(step) * speed, trail.length, ship);
        let at = places[step] + (blown + bent) * grown;
        let width = trail.width + (trail.end_width - trail.width) * along.powf(trail.spread);
        // What left the ship stays the same, so a wider part is thinner.
        let thin = (trail.width / width) * (1.0 - along).powf(trail.fade);
        into[first + step] = Point {
            at: (game_to_bevy() * at).extend(width as f32),
            look: colour.extend((trail.density * thin) as f32 * began[step]),
        };
    }
}

/// How rough the metal is. Together with `ROCKS` it makes most flashes about a
/// second long.
const ROUGH: f32 = 0.02;
/// The share of a sun's light that bare metal mirrors.
const MIRRORS: f32 = 0.6;

/// The light of a flash's middle at its peak.
const PEAK: f32 = 3.5;

/// How brightly light mirrored from `far` metres away fills the middle of a
/// glint, for a picture 1080 pixels high with a field of view of 60 degrees.
/// The glint is 14 pixels wide, and its falloff covers 0.108 of half its side
/// squared (`sky_trail.wesl`).
fn as_seen(mirrored: Vec3, far: f32) -> f32 {
    let half_side = 7.0 * far * (0.577 / 540.0);
    mirrored.max_element() / (0.108 * half_side * half_side).max(1e-6)
}

/// The suns' light that a hull at `at` mirrors to `eye`, times the area that
/// mirrors it, in square metres.
fn mirrored(faces: &[(Vec3, f32)], (at, turn): (Vec3, Quat), eye: Vec3, suns: &Suns) -> Vec3 {
    let to_eye = (eye - at).normalize_or(Vec3::Y);
    let mut light = Vec3::ZERO;
    for sun in suns.iter() {
        let middle = turn.inverse() * (to_eye + sun.way).normalize_or_zero();
        let (own_eye, own_sun) = (turn.inverse() * to_eye, turn.inverse() * sun.way);
        let a2 = ROUGH * ROUGH;
        let area: f32 = (faces.iter())
            .filter(|(way, _)| way.dot(own_eye) > 0.0 && way.dot(own_sun) > 0.0)
            .map(|(way, area)| {
                // Beckmann's lobe. It has no long tails, which on a large ship
                // would be as bright as the flash itself.
                let square = way.dot(middle).max(0.0).powi(2);
                if square < 0.97 {
                    return 0.0;
                }
                area * (-(1.0 - square) / (square * a2)).exp() / (a2 * square * square)
            })
            .sum();
        light += sun.colour * (0.25 * MIRRORS * area);
    }
    light
}

#[allow(clippy::too_many_arguments)]
pub(super) fn draw(
    now: Res<SkyNow>,
    primary: PrimaryScene,
    lighting: Option<Res<LightingMode>>,
    cameras: Query<&Msaa, SceneCamera>,
    (eyes, frusta): (
        Query<&GlobalTransform, SceneCamera>,
        Query<&Frustum, SceneCamera>,
    ),
    shapes: Res<super::Shapes>,
    profile: Res<game_render::weather_air::AreaProfile>,
    (time, held): (Res<Time>, Res<console::AnimationTime>),
    ribbons: Query<(Entity, &Ribbons, &MeshMaterial3d<TrailMaterial>)>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<TrailMaterial>>,
    mut buffers: ResMut<Assets<ShaderBuffer>>,
    mut commands: Commands,
    mut flashes: Local<Vec<Flash>>,
) {
    let Some(scene) = primary.get() else { return };
    let drawn = Drawn::now(&now, lighting.as_deref(), scene.look.as_deref());
    let seconds = f64::from(animation_seconds(&time, &held));
    let wind = profile.wind_game().unwrap_or(Vec2::ZERO);
    let view = frusta.iter().next();
    // The trail lies within its length of the ship, and the wind moves it.
    let in_view = |at: Vec3, trail: &Trail| {
        let radius =
            1.1 * (trail.length + trail.gap + trail.waver + trail.end_width) as f32 + 100.0;
        view.is_none_or(|view| {
            let sphere = Sphere {
                center: at.into(),
                radius,
            };
            view.intersects_sphere(&sphere, false)
        })
    };
    let mut all = Vec::new();
    for (number, (lane, index, ship, kind)) in drawn.ships().enumerate() {
        if let Some(trail) = &kind.trail {
            let hull = shapes.boxes.get(number).copied();
            let hull = hull.unwrap_or((Vec3::ZERO, Vec3::ZERO));
            let size = kind.size as f32;
            let hull = (hull.0 * size, hull.1 * size);
            points(
                (lane, index, ship),
                (trail, hull),
                (seconds, wind),
                &in_view,
                &mut all,
            );
        }
    }
    let trails = all.len() / STEPS;
    let suns = now.suns(Reader::Ships);
    let eye = eyes.iter().next().map(|eye| eye.translation());
    let ships = drawn.ships().count();
    if flashes.len() != ships {
        *flashes = vec![Flash::default(); ships];
    }
    if let (Some(eye), Some(_)) = (eye, &drawn.sky) {
        for (number, (lane, index, ship, kind)) in drawn.ships().enumerate() {
            let Some(faces) = shapes.faces.get(number).filter(|_| kind.glint > 0.0) else {
                continue;
            };
            let Spot {
                at,
                turn,
                size,
                there,
                ..
            } = place(lane, index, ship, seconds);
            let (at, turn) = (game_to_bevy() * at, (game_to_bevy() * turn).normalize());
            if there <= 0.0 {
                all.push(Point {
                    at: at.extend(0.0),
                    look: Vec4::ZERO,
                });
                continue;
            }
            let size = size * kind.size as f32;
            let light = mirrored(faces, (at, turn), eye, &suns) * size * size;
            let lit = as_seen(light, eye.distance(at)) * kind.glint as f32 * there;
            let flash = flashes[number].at(seconds, lit);
            all.push(Point {
                at: at.extend(0.0),
                look: Vec3::splat(PEAK * flash * there).extend(0.0),
            });
        }
    }
    let glints = all.len() - trails * STEPS;
    let had = ribbons.iter().next();
    if had.is_some_and(|(_, ribbons, _)| (ribbons.0, ribbons.1) != (trails, glints)) {
        for (entity, ..) in &ribbons {
            commands.entity(entity).despawn();
        }
    }
    let Some(sky) = drawn.sky.as_ref().filter(|_| !all.is_empty()) else {
        return;
    };
    // The suns as the air takes them, which may be whiter than on the ground.
    let light = light(
        sky,
        &crate::tables::over_air(sky, &suns),
        now.calculated().is_some(),
        linear_main_active(lighting.as_deref(), &cameras),
    );
    if let Some((_, _, material)) =
        had.filter(|(_, ribbons, _)| (ribbons.0, ribbons.1) == (trails, glints))
    {
        let Some(current) = materials.get(&material.0) else {
            return;
        };
        let (points, relit) = (current.points.clone(), current.light != light);
        if let Some(mut buffer) = buffers.get_mut(&points) {
            kjk_game::shader_data::set(&mut buffer, &all);
        }
        if relit && let Some(mut material) = materials.get_mut(&material.0) {
            material.light = light;
        }
        return;
    }
    commands.spawn((
        Ribbons(trails, glints),
        Name::new("sky trails"),
        game_render::warmup::WarmupMesh(&[WARMUP_KIND]),
        Mesh3d(meshes.add(mesh(trails, glints))),
        MeshMaterial3d(materials.add(TrailMaterial {
            light,
            points: buffers.add(kjk_game::shader_data::buffer_of(&all)),
            sky: SKY_TABLE,
        })),
        NoFrustumCulling,
        NotShadowCaster,
        NotShadowReceiver,
        Transform::IDENTITY,
        Visibility::Visible,
    ));
}
