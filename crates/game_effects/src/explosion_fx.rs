//! Enhanced detonations are sampled analytically at the presented simulation time.
//! No integration step or per-particle entities: a pause holds even the lightning,
//! and a slow frame can't make the debris tunnel through its first bounce.
//! Three mesh handles cover all live effects, including overlapping blasts.
//! Fire, smoke, dust and gas are sprites from simulated sheets (`explosion_sheets`).

use std::f32::consts::{FRAC_PI_2, TAU};

use bevy::asset::RenderAssetUsages;
use bevy::camera::visibility::NoFrustumCulling;
use bevy::mesh::{Indices, MeshVertexBufferLayoutRef, PrimitiveTopology, VertexAttributeValues};
use bevy::pbr::{MaterialPipeline, MaterialPipelineKey};
use bevy::prelude::*;
use bevy::render::render_resource::{
    AsBindGroup, BlendState, RenderPipelineDescriptor, SpecializedMeshPipelineError,
};
use bevy::shader::ShaderRef;
use game_render::warmup::{self, WarmupMesh};
use kjk_game::explosion_events::{ExplosionEvent, ExplosionKind as Kind, ExplosionQueue};
use kjk_game::lights::{AreaLights, GpuLight, fight_kind};
use kjk_game::scene::{CarriedLights, SceneEntity, game_to_bevy};
use kjk_game::shader_checks::SystemShader;
use kjk_game::sim_host::{PresentedSnapshot, SceneSwap, view_ms};
use sim::module::ObjectKind;

use crate::explosion_sheets as sheets;

pub(super) const VOLUME: SystemShader = kjk_game::system_shader!("explosion_volumetric.wesl");
pub(super) const WAVE: SystemShader = kjk_game::system_shader!("explosion_shockwave.wesl");
pub(super) const MINE: SystemShader = kjk_game::system_shader!("mine_holo.wesl");

pub(super) struct ExplosionFxPlugin;

impl Plugin for ExplosionFxPlugin {
    fn build(&self, app: &mut App) {
        sheets::build(app);
        register::<Blast>(app, "blast");
        register::<Shock>(app, "shock");
        register::<Mine>(app, "mine");
        kjk_game::teardown::add(app, kjk_game::teardown::Step::PlayEffects, uninstall);
        app.init_resource::<Live>().add_systems(
            PostUpdate,
            draw.after(kjk_game::script_fx::GlowsPlaced)
                .after(bevy::transform::TransformSystems::Propagate)
                .before(bevy::camera::visibility::VisibilitySystems::VisibilityPropagate)
                .before(bevy::asset::AssetEventSystems)
                .before(warmup::Learned)
                .run_if(resource_exists::<PresentedSnapshot>)
                .run_if(resource_exists::<SceneSwap>)
                .run_if(resource_exists::<kjk_game::script_fx::ScriptFx>),
        );
    }
}

fn register<M: Material + Default>(app: &mut App, name: &'static str)
where
    M::Data: PartialEq + Eq + std::hash::Hash + Clone,
{
    app.add_plugins(MaterialPlugin::<M>::default());
    game_render::extract_gates::gate_material::<M>(app);
    warmup::register_stand_ins(app, name, 0, |_, entity, world| {
        let handle = world.resource_mut::<Assets<M>>().add(M::default());
        world.entity_mut(entity).insert(MeshMaterial3d(handle));
    });
}

// One premultiplied pass supports both dense smoke and pure emission (alpha zero).
// Keep the wave in Transmissive3d so heat_haze copies the finished scene for it.
macro_rules! material {
    ($name:ident, $shader:ident, $alpha:expr, $transmission:expr) => {
        impl Material for $name {
            fn fragment_shader() -> ShaderRef {
                ShaderRef::Handle($shader.handle())
            }
            fn alpha_mode(&self) -> AlphaMode {
                $alpha
            }
            fn reads_view_transmission_texture(&self) -> bool {
                $transmission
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
                _: &MeshVertexBufferLayoutRef,
                _: MaterialPipelineKey<Self>,
            ) -> Result<(), SpecializedMeshPipelineError> {
                descriptor.primitive.cull_mode = None;
                if $transmission {
                    descriptor.label = Some(kjk_game::detail_normals::TRANSMISSIVE_LABEL.into());
                    if let Some(fragment) = descriptor.fragment.as_mut() {
                        for target in fragment.targets.iter_mut().flatten() {
                            target.blend = Some(BlendState::ALPHA_BLENDING);
                        }
                    }
                    if let Some(depth) = descriptor.depth_stencil.as_mut() {
                        depth.depth_write_enabled = Some(false);
                    }
                }
                Ok(())
            }
        }
    };
}
#[derive(Asset, TypePath, AsBindGroup, Clone, Debug)]
struct Blast {
    #[texture(0, dimension = "2d_array")]
    #[sampler(1)]
    sheets: Handle<Image>,
}
impl Default for Blast {
    fn default() -> Self {
        Self {
            sheets: sheets::IMAGE,
        }
    }
}
#[derive(Asset, TypePath, AsBindGroup, Clone, Debug, Default)]
struct Shock {}
#[derive(Asset, TypePath, AsBindGroup, Clone, Debug, Default)]
struct Mine {}
material!(Blast, VOLUME, AlphaMode::Premultiplied, false);
material!(Shock, WAVE, AlphaMode::Opaque, true);
material!(Mine, MINE, AlphaMode::Add, false);

#[derive(Default)]
struct Geometry {
    positions: Vec<[f32; 3]>,
    normals: Vec<[f32; 3]>,
    uv: Vec<[f32; 2]>,
    /// A sheet sprite's opacity, and half its depth in metres.
    fades: Vec<[f32; 2]>,
    colours: Vec<[f32; 4]>,
    indices: Vec<u32>,
}

impl Geometry {
    fn vertex(&mut self, p: Vec3, n: Vec3, uv: [f32; 2], paint: Vec4) {
        self.positions.push(p.to_array());
        self.normals.push(n.to_array());
        self.uv.push(uv);
        self.fades.push([1., 0.]);
        self.colours.push(paint.to_array());
    }

    fn quad(&mut self, p: Vec3, x: Vec3, y: Vec3, paint: Vec4) {
        let base = self.positions.len() as u32;
        let normal = x.cross(y).try_normalize().unwrap_or(Vec3::Y);
        for [u, v] in [[-1., -1.], [1., -1.], [1., 1.], [-1., 1.]] {
            self.vertex(p + x * u + y * v, normal, [u, v], paint);
        }
        self.indices.extend([0, 1, 2, 0, 2, 3].map(|i| base + i));
    }

    // Draw at the near side of the smoke, with the same outline on screen, so a
    // character halfway through it is half covered. The shader fades it by the
    // depth of what stands behind.
    fn sprite(&mut self, view: &BurstView, s: Sprite) {
        let fwd = view.up.cross(view.right);
        let z = (s.centre - view.eye).dot(fwd);
        let near = (z - s.depth).max(0.2);
        if z <= 0.2 || s.opacity <= 0.002 {
            return;
        }
        let k = near / z;
        let base = self.positions.len() as u32;
        for [u, v] in [[-1., -1.], [1., -1.], [1., 1.], [-1., 1.]] {
            let p = s.centre + s.x * u + s.y * v;
            self.vertex(view.eye + (p - view.eye) * k, view.key, [u, v], s.paint);
        }
        let from = self.fades.len() - 4;
        self.fades[from..].fill([s.opacity.min(1.), s.depth]);
        self.indices.extend([0, 1, 2, 0, 2, 3].map(|i| base + i));
    }

    fn facet(&mut self, a: Vec3, b: Vec3, c: Vec3, paint: Vec4) {
        let base = self.positions.len() as u32;
        let n = (b - a).cross(c - a).try_normalize().unwrap_or(Vec3::Y);
        self.vertex(a, n, [0., 0.], paint);
        self.vertex(b, n, [1., 0.], paint);
        self.vertex(c, n, [0., 1.], paint);
        self.indices.extend([base, base + 1, base + 2]);
    }

    // Fractured blocks. Each column has a skewed waist and an oblique,
    // broken cap. Keep the same fracture planes while it grows or tumbles.
    fn shard(&mut self, p: Vec3, rotation: Quat, size: Vec3, seed: u32, paint: Vec4) {
        let mut rng = Random(seed);
        let lean = Vec3::new(rng.signed(), 0., rng.signed()) * 0.41;
        let bevel = 0.19 + rng.next() * 0.56;
        let point = |v| p + rotation * (size * v);
        let mut rim = [[Vec3::ZERO; 3]; 6];
        for (i, section) in rim.iter_mut().enumerate() {
            let axis = radial((i as f32 + rng.signed() * 0.21) * TAU / 6.);
            let extent = axis * (0.7 + 0.41 * rng.next());
            *section = [
                point(extent * 0.68 - Vec3::Y * 0.63),
                point(extent + Vec3::Y * (0.21 + rng.signed() * 0.17)),
                point(
                    lean + extent * bevel + Vec3::Y * (0.73 + 0.19 * axis.x + 0.16 * rng.signed()),
                ),
            ];
        }
        let top = point(lean + Vec3::Y * 0.92);
        let base = point(-Vec3::Y * 0.75);
        for i in 0..rim.len() {
            let a = rim[i];
            let b = rim[(i + 1) % rim.len()];
            for j in 0..2 {
                self.facet(a[j], a[j + 1], b[j], paint);
                self.facet(b[j], a[j + 1], b[j + 1], paint);
            }
            self.facet(a[2], top, b[2], paint);
            self.facet(b[0], base, a[0], paint);
        }
    }

    // A broken plate has a broad sloping top. A lump has a rounded shoulder
    // and a smaller cap. The lower ring stays buried as the top melts down.
    fn ice_block(
        &mut self,
        p: Vec3,
        rotation: Quat,
        size: Vec3,
        seed: u32,
        plate: bool,
        paint: Vec4,
    ) {
        let mut rng = Random(seed);
        let bevel = if plate {
            0.88
        } else {
            0.44 + rng.next() * 0.31
        };
        let tilt = rng.signed() * if plate { 0.48 } else { 0.18 };
        let shift = radial(TAU * rng.next()) * (1. - bevel) * 0.56;
        let point = |v| p + rotation * (size * v);
        let mut rim = [[Vec3::ZERO; 3]; 6];
        for (i, section) in rim.iter_mut().enumerate() {
            let dir = radial((i as f32 + rng.signed() * 0.26) * TAU / 6.);
            let edge = dir * (0.9 + rng.signed() * 0.19);
            let cap = shift + edge * (bevel + rng.signed() * 0.09);
            let height = 0.77 + tilt * cap.x + rng.signed() * 0.09;
            *section = [
                point(edge * 0.81 - Vec3::Y * 0.54),
                point(edge.with_y(height * (0.48 + rng.signed() * 0.22))),
                point(cap.with_y(height)),
            ];
        }
        let top = point(shift.with_y(if plate { 0.81 } else { 1. }));
        for i in 0..rim.len() {
            let a = rim[i];
            let b = rim[(i + 1) % rim.len()];
            for j in 0..2 {
                self.facet(a[j], a[j + 1], b[j], paint);
                self.facet(b[j], a[j + 1], b[j + 1], paint);
            }
            self.facet(a[2], top, b[2], paint);
        }
    }

    // A conservative projection of the lobe's bounding box. Draw at its
    // near side so a character halfway through the smoke still has smoke
    // in front of them. The shader clips the actual chord to opaque depth.
    fn lobe(&mut self, camera: &BurstView, centre: Vec3, radii: Vec2, paint: Vec4) {
        let fwd = camera.up.cross(camera.right);
        let offset = centre - camera.eye;
        let extents = Vec3::new(radii.x, radii.y, radii.x);
        let z = offset.dot(fwd);
        let dz = extents.dot(fwd.abs());
        let near = (z - dz).max(0.16);
        if z + dz <= near {
            return;
        }
        let bounds = |axis: Vec3| {
            let c = offset.dot(axis);
            let d = extents.dot(axis.abs());
            let k = near / (z + dz);
            [(c - d).min((c - d) * k), (c + d).max((c + d) * k)]
        };
        let [left, right] = bounds(camera.right);
        let [bottom, top] = bounds(camera.up);
        let base = self.positions.len() as u32;
        for (x, y) in [(left, bottom), (right, bottom), (right, top), (left, top)] {
            let pos = camera.eye + fwd * near + camera.right * x + camera.up * y;
            self.vertex(pos, camera.key, radii.to_array(), paint);
        }
        self.indices.extend([0, 1, 2, 0, 2, 3].map(|i| base + i));
    }

    fn shell(&mut self, p: Vec3, radius: f32, paint: Vec4) {
        let rows = 20;
        let cols = 48;
        for j in 0..=rows {
            let latitude = FRAC_PI_2 * (1. - (rows - j) as f32 / 10.);
            let (height, width) = latitude.sin_cos();
            for i in 0..=cols {
                let (s, c) = (TAU * i as f32 / cols as f32).sin_cos();
                let n = Vec3::new(width * c, height, width * s);
                let a = self.positions.len() as u32;
                self.vertex(p + n * radius, n, [n.x, n.z], paint);
                if i < cols && j < rows {
                    let b = a + cols + 1;
                    self.indices.extend([a, b, a + 1, a + 1, b, b + 1]);
                }
            }
        }
    }

    // Keep both sides of the buffer swap. Once the largest blast has been
    // drawn twice, its geometry needs no more CPU vector allocations.
    fn update(&mut self, mesh: &mut Mesh) {
        use VertexAttributeValues::{Float32x2, Float32x3, Float32x4};
        if let Some(Float32x3(v)) = mesh.attribute_mut(Mesh::ATTRIBUTE_POSITION) {
            std::mem::swap(v, &mut self.positions);
        }
        if let Some(Float32x3(v)) = mesh.attribute_mut(Mesh::ATTRIBUTE_NORMAL) {
            std::mem::swap(v, &mut self.normals);
        }
        if let Some(Float32x2(v)) = mesh.attribute_mut(Mesh::ATTRIBUTE_UV_0) {
            std::mem::swap(v, &mut self.uv);
        }
        if let Some(Float32x2(v)) = mesh.attribute_mut(Mesh::ATTRIBUTE_UV_1) {
            std::mem::swap(v, &mut self.fades);
        }
        if let Some(Float32x4(v)) = mesh.attribute_mut(Mesh::ATTRIBUTE_COLOR) {
            std::mem::swap(v, &mut self.colours);
        }
        if let Some(Indices::U32(v)) = mesh.indices_mut() {
            std::mem::swap(v, &mut self.indices);
        }
        self.positions.clear();
        self.normals.clear();
        self.uv.clear();
        self.fades.clear();
        self.colours.clear();
        self.indices.clear();
    }

    fn mesh(self) -> Mesh {
        Mesh::new(
            PrimitiveTopology::TriangleList,
            RenderAssetUsages::default(),
        )
        .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, self.positions)
        .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, self.normals)
        .with_inserted_attribute(Mesh::ATTRIBUTE_UV_0, self.uv)
        .with_inserted_attribute(Mesh::ATTRIBUTE_UV_1, self.fades)
        .with_inserted_attribute(Mesh::ATTRIBUTE_COLOR, self.colours)
        .with_inserted_indices(Indices::U32(self.indices))
    }
}

#[derive(Default)]
struct Layer(Option<(Entity, Handle<Mesh>)>);

impl Layer {
    fn upload<M: Material + Default>(
        &mut self,
        geometry: &mut Geometry,
        name: &'static [&'static str],
        commands: &mut Commands,
        meshes: &mut Assets<Mesh>,
        materials: &mut Assets<M>,
    ) {
        if geometry.indices.is_empty() {
            if let Some((entity, _)) = self.0.take() {
                commands.entity(entity).try_despawn();
            }
            return;
        }
        if let Some((_, mesh)) = &self.0
            && let Some(mut data) = meshes.get_mut(mesh)
        {
            geometry.update(&mut data);
            return;
        }
        let mesh = meshes.add(std::mem::take(geometry).mesh());
        let entity = commands
            .spawn((
                Mesh3d(mesh.clone()),
                MeshMaterial3d(materials.add(M::default())),
                WarmupMesh(name),
                Transform::IDENTITY,
                NoFrustumCulling,
                SceneEntity,
            ))
            .id();
        self.0 = Some((entity, mesh));
    }
}

#[derive(Resource, Default)]
struct Live {
    generation: u32,
    events: Vec<Detonation>,
    volume: Layer,
    waves: Layer,
    mines: Layer,
}

impl Live {
    fn reset(&mut self) -> impl Iterator<Item = Entity> {
        self.events.clear();
        [
            self.volume.0.take(),
            self.waves.0.take(),
            self.mines.0.take(),
        ]
        .into_iter()
        .flatten()
        .map(|(entity, _)| entity)
    }
}

fn uninstall(world: &mut World) {
    if let Some(mut queue) = world.get_resource_mut::<ExplosionQueue>() {
        queue.events.clear();
    }
    let entities: Vec<_> = world.resource_mut::<Live>().reset().collect();
    for entity in entities {
        if let Ok(e) = world.get_entity_mut(entity) {
            e.despawn();
        }
    }
}

struct Detonation {
    event: ExplosionEvent,
    origin: Vec3,
    floor: Vec3,
    slope: Quat,
}

impl Detonation {
    fn new(event: ExplosionEvent, level: &sim::Level) -> Self {
        let at = event.origin_game;
        let hit = level.with_unremembered(None, |world| {
            world.trace(
                ((at + Vec3::Z * 0.35) / collision::UNIT).to_array(),
                ((at - Vec3::Z * 4.) / collision::UNIT).to_array(),
                &collision::Extents::POINT,
                collision::Contents::SOLID,
            )
        });
        let rot = game_to_bevy();
        let origin = rot * at;
        let (floor, slope) = if hit.fraction < 1. && !hit.start_solid && hit.plane.normal[2] > 0.4 {
            (
                rot * Vec3::from_array(hit.end) * collision::UNIT,
                Quat::from_rotation_arc(
                    Vec3::Y,
                    rot * Vec3::from_array(hit.plane.normal).normalize(),
                ),
            )
        } else {
            let h = level
                .nav()
                .and_then(|nav| nav.height(at.to_array(), 0.35, 4.))
                .unwrap_or(at.z);
            (origin.with_y(h), Quat::IDENTITY)
        };
        Self {
            event,
            origin,
            floor,
            slope,
        }
    }

    fn lifetime(&self) -> f32 {
        match self.event.kind {
            Kind::Sonic | Kind::ConcussionStun | Kind::GravityPulse => 2.,
            Kind::RockFall | Kind::RancorDeath | Kind::TerentatekDeath => 4.,
            Kind::CryoBan => 3.2,
            Kind::Adhesive | Kind::AdhesiveTarget | Kind::Ion => 6.,
            Kind::PoisonGas => 10.,
            _ => 15.,
        }
    }
}

#[derive(Default)]
struct Frame {
    volume: Geometry,
    waves: Geometry,
    mines: Geometry,
    lights: Vec<GpuLight>,
}

fn light(p: Vec3, radius: f32, colour: Vec3, strength: f32) -> GpuLight {
    GpuLight {
        position_radius: p.extend(radius),
        color_multiplier: colour.extend(strength),
        kind: fight_kind(false),
        ..Default::default()
    }
}

#[derive(bevy::ecs::system::SystemParam)]
struct EffectAssets<'w> {
    meshes: ResMut<'w, Assets<Mesh>>,
    blasts: ResMut<'w, Assets<Blast>>,
    shocks: ResMut<'w, Assets<Shock>>,
    mines: ResMut<'w, Assets<Mine>>,
    lighting: Option<Res<'w, AreaLights>>,
}

fn draw(
    mut commands: Commands,
    mut scratch: Local<Frame>,
    (mut live, mut queue, mut carried): (
        ResMut<Live>,
        ResMut<ExplosionQueue>,
        ResMut<CarriedLights>,
    ),
    (swap, presented, lighting): (
        Res<SceneSwap>,
        Res<PresentedSnapshot>,
        Option<Res<kjk_game::rolloff::LightingMode>>,
    ),
    cameras: Query<&GlobalTransform, kjk_game::lifecycle_view::SceneCamera>,
    mut assets: EffectAssets,
) {
    let enhanced = lighting.is_some_and(|mode| mode.enhanced());
    if !enhanced || swap.generation != live.generation {
        for entity in live.reset() {
            commands.entity(entity).try_despawn();
        }
        live.generation = swap.generation;
        if !enhanced {
            queue.events.clear();
            return;
        }
    }
    let now = view_ms(&presented.0);
    live.events.extend(
        queue
            .events
            .drain(..)
            .map(|event| Detonation::new(event, &swap.level)),
    );
    live.events
        .retain(|d| now - (d.event.start_ms as f64) < f64::from(d.lifetime()) * 1000.);
    let Ok(camera) = cameras.single() else { return };
    let frame = &mut *scratch;
    let eye = camera.translation();
    live.events.sort_unstable_by(|a, b| {
        b.origin
            .distance_squared(eye)
            .total_cmp(&a.origin.distance_squared(eye))
    });
    for d in &live.events {
        let age = ((now - d.event.start_ms as f64) * 0.001) as f32;
        if age >= 0. {
            let view = BurstView::new(camera, assets.lighting.as_deref(), d.origin);
            Burst::new(d, age, view, frame).draw();
        }
    }
    draw_mines(frame, &swap.level, presented.0.current(), now, eye);
    if !frame.lights.is_empty() {
        carried.0.append(&mut frame.lights);
    }
    live.volume.upload(
        &mut frame.volume,
        &["blast"],
        &mut commands,
        &mut assets.meshes,
        &mut assets.blasts,
    );
    live.waves.upload(
        &mut frame.waves,
        &["shock"],
        &mut commands,
        &mut assets.meshes,
        &mut assets.shocks,
    );
    live.mines.upload(
        &mut frame.mines,
        &["mine"],
        &mut commands,
        &mut assets.meshes,
        &mut assets.mines,
    );
}

const FIRE: Vec3 = Vec3::new(1., 0.24, 0.038);
const GOLD: Vec3 = Vec3::new(1., 0.68, 0.23);
const ICE: Vec3 = Vec3::new(0.55, 0.78, 0.92);
const WHITE: Vec3 = Vec3::new(0.81, 0.91, 1.);
const EMP: Vec3 = Vec3::new(0.36, 0.59, 0.95);
/// The original gas is yellow-green with no blue at all.
const GAS: Vec3 = Vec3::new(0.245, 0.285, 0.008);
const VAPOUR: Vec3 = Vec3::new(0.86, 0.9, 0.94);
const SOOT: Vec3 = Vec3::new(0.084, 0.083, 0.082);
const POWDER: Vec3 = Vec3::new(0.225, 0.22, 0.208);
/// The gold of the original plasma grenade.
const PLASMA: Vec3 = Vec3::new(1., 0.63, 0.12);
/// The pale yellow of the original frag grenade's bursts.
const STRAW: Vec3 = Vec3::new(1., 0.84, 0.5);
/// What burning fuel casts on the surfaces around it.
const EMBER: Vec3 = Vec3::new(1., 0.52, 0.19);
/// How far a grenade reaches (`grenades.blast.radius_m` in the rulebook).
const BLAST_M: f32 = sim::combat::grenades::RADIUS * collision::UNIT;
const POLYMER: Vec3 = Vec3::new(0.38, 0.34, 0.28);
const DUST: Vec3 = Vec3::new(0.21, 0.19, 0.165);
const METAL: Vec3 = Vec3::new(0.085, 0.079, 0.071);

fn draw_mines(
    frame: &mut Frame,
    level: &sim::Level,
    snapshot: &sim::Snapshot,
    now: f64,
    eye: Vec3,
) {
    let Some(module) = level.module() else { return };
    let objects = sim::Instances::in_snapshot(level, snapshot);
    for entity in &snapshot.entities {
        let sim::Kind::Object(ObjectKind::Trigger, index) = entity.kind else {
            continue;
        };
        let Some(state) = entity.object else { continue };
        if state.trap & sim::trap::PARTY_SEES == 0 || state.trap & sim::trap::DISABLED != 0 {
            continue;
        }
        let Some(facts) = objects.of_entity(entity) else {
            continue;
        };
        let Some(trap) = &facts.trap else { continue };
        let Some(row) = module.traps.get(usize::from(trap.row)) else {
            continue;
        };
        // The detect clip adds its final translation to the rest pose.
        // Leave the lens just above the exposed cap, between the plasma pins.
        let (colour, cap) = match Kind::from_trap_model(&row.model, &row.sound) {
            Some(Kind::Frag | Kind::RockFall) => (Vec3::new(1., 0.075, 0.012), 0.025),
            Some(Kind::Plasma) => (GOLD, 0.08),
            Some(Kind::PoisonGas) => (Vec3::new(0.64, 0.69, 0.26), 0.024),
            Some(Kind::Sonic | Kind::ConcussionStun) => (ICE, 0.032),
            _ => continue,
        };
        let middle = sim::traps::centre(&facts.geometry, entity.position);
        let mut at = game_to_bevy() * Vec3::from_array(middle);
        if at.distance_squared(eye) > 60. * 60. {
            continue;
        }
        let mut led = at + Vec3::Y * cap;
        if let Some(y) = level.nav().and_then(|nav| nav.height(middle, 1., 1.)) {
            at.y = y;
            led.y = led.y.max(y + 0.016);
        }
        let radius = module.ranges.trap_radius_m;
        let phase = ((now / 2400. + f64::from(index) * 0.37).fract() as f32).clamp(0.0001, 0.9999);
        let beacon = 0.5 + 0.5 * (phase * TAU * 2.).cos();
        frame.mines.quad(
            at + Vec3::Y * 0.018,
            Vec3::X * radius,
            Vec3::Z * radius,
            colour.extend(1. + phase),
        );
        let normal = (eye - led).try_normalize().unwrap_or(Vec3::Y);
        let side = normal.any_orthonormal_vector();
        frame.mines.quad(
            led,
            side * 0.04,
            normal.cross(side) * 0.04,
            colour.extend(2. + phase),
        );
        frame
            .lights
            .push(light(led, 0.7, colour, 0.009 + 0.14 * beacon.powi(9)));
    }
}

// The integer part of vertex alpha selects a branch in explosion_volumetric.
// Its fraction is the layer's normalized age. Volumes carry centre in RGB and radii in UV.
// The other primitives carry linear colour.
#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
enum Look {
    Flash,
    Flare,
    Dust = 6,
    Trail,
    Rock = 10,
    Foam,
    Burn,
    Frost = 14,
    Residue,
    Star = 17,
    Beam,
    Metal,
    Strand,
    Pool,
    Oil = 23,
    Rubble,
    Mist,
    Ochre,
    Bile,
    Droplet,
    Slag,
    Magnesium = 32,
    IceChip,
    /// A sprite of a simulated sheet. Its age is the frame.
    Fireball,
    Burst,
    Puff,
    /// The fire of the fireball sheet in one colour, white where it is hottest.
    Blaze = 38,
    /// The smoke of the fireball sheet without its fire.
    Fume,
    /// A body of glowing plasma. `lobe` geometry, with its strength and its
    /// colour (0 for gold, 1 for blue) in the fades.
    Ionised,
}

/// One sprite of a sheet, placed by its middle and two half axes in metres.
struct Sprite {
    centre: Vec3,
    x: Vec3,
    y: Vec3,
    depth: f32,
    opacity: f32,
    paint: Vec4,
}

fn paint(look: Look, colour: Vec3, t: f32) -> Vec4 {
    // Leave room for interpolation error at both ends of each branch.
    colour.extend(look as u8 as f32 + t.clamp(0.0001, 0.999))
}

fn radial(a: f32) -> Vec3 {
    let (s, c) = a.sin_cos();
    Vec3::new(c, 0., s)
}

struct Random(u32);
impl Random {
    fn next(&mut self) -> f32 {
        self.0 = self.0.wrapping_mul(1664525).wrapping_add(1013904223);
        (self.0 >> 8) as f32 / 16777216.
    }
    fn signed(&mut self) -> f32 {
        2. * self.next() - 1.
    }
}

struct BurstView {
    right: Vec3,
    up: Vec3,
    eye: Vec3,
    key: Vec3,
    fill: Vec3,
}

impl BurstView {
    fn new(camera: &GlobalTransform, lights: Option<&AreaLights>, origin: Vec3) -> Self {
        let mut key = Vec3::new(-0.41, 0.84, 0.34);
        let mut fill = Vec3::splat(0.46);
        let mut brightest = 0.;
        if let Some(area) = lights {
            for lamp in area.0.lights.iter().take(area.0.count as usize) {
                if lamp.kind.z != 0 || lamp.position_radius.w <= 0. {
                    continue;
                }
                let delta = lamp.position_radius.truncate() - origin;
                let falloff = (1. - delta.length() / lamp.position_radius.w).max(0.);
                let energy =
                    lamp.color_multiplier.truncate() * lamp.color_multiplier.w * falloff.powi(2);
                fill += energy * 0.42;
                if energy.max_element() > brightest && lamp.kind.x == 0 {
                    brightest = energy.max_element();
                    key = delta.try_normalize().unwrap_or(key);
                }
            }
        }
        Self {
            right: camera.right().as_vec3(),
            up: camera.up().as_vec3(),
            eye: camera.translation(),
            key: key.normalize(),
            fill: fill.min(Vec3::splat(1.2)),
        }
    }
}

/// How `Burst::rolls` spreads its smoke. Metres and seconds.
struct Rolls {
    radius: f32,
    size: f32,
    rise: f32,
    pace: f32,
    life: f32,
    /// Turns of the sheet in a second.
    speed: f32,
    light: Vec3,
    opacity: f32,
    /// Height of a puff as a share of its width.
    flat: f32,
}

/// The sum of flashes given as (start, length) in seconds, each from 1 to 0.
fn pulses(t: f32, beats: &[(f32, f32)]) -> f32 {
    beats
        .iter()
        .filter(|(start, _)| t >= *start)
        .map(|(start, length)| (-(t - start) / (0.4 * length)).exp())
        .sum()
}

fn ease(from: f32, to: f32, x: f32) -> f32 {
    let t = ((x - from) / (to - from)).clamp(0., 1.);
    t * t * (3. - 2. * t)
}

struct Burst<'a> {
    d: &'a Detonation,
    frame: &'a mut Frame,
    t: f32,
    scale: f32,
    centre: Vec3,
    /// The floor under the centre.
    foot: Vec3,
    view: BurstView,
}

impl<'a> Burst<'a> {
    fn new(d: &'a Detonation, t: f32, view: BurstView, frame: &'a mut Frame) -> Self {
        let scale = d.event.scale
            * match d.event.kind {
                Kind::DroidExplosionLarge => 1.45,
                Kind::AdhesiveTarget => 0.48,
                _ => 1.,
            };
        Self {
            d,
            frame,
            t,
            scale,
            centre: d.origin + Vec3::Y * 0.42 * scale,
            foot: d.floor,
            view,
        }
    }

    fn draw(&mut self) {
        use Kind::*;
        use Look::*;
        let t = self.t;
        match self.d.event.kind {
            // The original is a blinding white dome with a ragged edge that sheds
            // white streaks, throws rays over the floor and leaves a hot spot
            // under a rain of sparks. It goes off three times and hardly smokes.
            ThermalDetonator => {
                self.mark(Burn, Vec3::ZERO, 2.45);
                let heat = 1. - ease(0.32, 0.67, t);
                let cooling = Vec3::new(1., 0.93, 0.8).lerp(EMBER, ease(0.35, 0.95, t));
                let beat = pulses(t, &[(0., 0.11), (0.2, 0.06), (0.267, 0.1)]);
                self.glare(
                    cooling * (26. * beat + 12. * (1. - ease(0.1, 1.6, t))),
                    7.,
                    1.9,
                );
                self.burst(8.6, 1., 0.3, POWDER);
                self.fireball(10., 2.1, 0.3, Vec3::new(1., 0.9, 0.72) * 3. * heat);
                self.jets(170, Vec3::new(1., 0.93, 0.78), 17., FIRE);
                self.flash(Vec3::new(1., 0.95, 0.84), 2.3, 0.2);
                self.wave(0., 0.235, 6.8, 0.);
                self.chunks(12, 14., false);
                self.spray(Slag, 62, GOLD, 12.5);
                self.spray(Trail, 330, GOLD, 15.);
                self.lamp(Vec3::new(1., 0.94, 0.82), 15., 13., 0.34);
                self.lamp(EMBER, 9., 3.6, 0.9);
            }
            // The original crackles: three bursts of white and pale yellow light
            // inside a grey dome of smoke, eight chunks and a shower of sparks.
            Frag => {
                self.mark(Burn, Vec3::ZERO, 1.34);
                let beat = pulses(t, &[(0., 0.07), (0.1, 0.08), (0.21, 0.1)]);
                self.glare(STRAW.lerp(Vec3::ONE, 0.4) * 11. * beat, 6., 0.5);
                self.dust(beat);
                self.burst(
                    9.,
                    0.8,
                    0.3,
                    POWDER.lerp(STRAW * 0.3, 0.5 * beat.min(1.)) * (1. + 0.9 * beat),
                );
                for (i, (delay, width)) in [(0., 4.8), (0.1, 4.1), (0.21, 3.4)].iter().enumerate() {
                    let aside = radial(self.d.event.seed as f32 % TAU + i as f32 * 2.5);
                    let out = aside * (0.95 * i.min(1) as f32);
                    self.later(*delay, out, |s| {
                        s.fireball(
                            *width,
                            0.42,
                            0.18,
                            STRAW * 3. * (1. - ease(0.09, 0.26, s.t)),
                        );
                        s.flash(Vec3::new(1., 0.95, 0.84), 0.26 * width, 0.07);
                        s.lamp(Vec3::new(1., 0.95, 0.84), 9., 8., 0.085);
                    });
                }
                self.wave(0., 0.16, 4.8, 0.);
                self.chunks(8, 9.5, true);
                self.spray(Metal, 94, METAL, 15.5);
                self.spray(Trail, 192, Vec3::ONE, 21.);
            }
            // The original is a golden dome wider than the blast, and a circle of
            // heat on the floor that shrinks for 1.5 s under sparks that float
            // almost without weight. Nothing burns and nothing smokes.
            Plasma => {
                self.later(1.5, Vec3::ZERO, |s| s.mark(Burn, Vec3::ZERO, 2.4));
                let beat = pulses(t, &[(0., 0.13), (0.2, 0.1)]);
                self.heat_circle(20. * beat, 1.35 * (1. - t / 2.2).max(0.).powf(1.15));
                let bright = 1. - ease(0.12, 0.62, t);
                self.ionised([5.4, 3.8, 0.5], 15., 4.2 * bright + 4. * beat, 0.);
                self.jets(150, STRAW, 15., PLASMA);
                self.motes(210, Vec3::new(1., 0.95, 0.8), PLASMA);
                self.flash(Vec3::new(1., 0.86, 0.52), 2.5, 0.16);
                self.wave(0., 0.215, 6., 0.);
                self.lamp(Vec3::new(1., 0.8, 0.42), 15., 11., 0.4);
                self.lamp(PLASMA, 11., 4.6, 2.1);
            }
            CryoBan => {
                self.mark(Frost, Vec3::new(0.62, 0.71, 0.76), 4.12);
                self.crystals();
                self.nitrogen();
                self.splash();
                let start = self.frame.waves.positions.len();
                self.spray(IceChip, 42, ICE, 6.8);
                self.ice_light(start, 0.048);
                self.spray(Star, 128, self.view.fill * 0.54, 3.45);
            }
            // An arc flash, as when a switchboard blows up: a blue-white core far
            // brighter than the room, that stutters while it dies and lights its
            // own smoke. The original adds a white floor and floating sparks.
            Ion => {
                self.later(0.5, Vec3::ZERO, |s| s.mark(Burn, Vec3::ZERO, 2.));
                let beat = pulses(
                    t,
                    &[
                        (0., 0.17),
                        (0.12, 0.05),
                        (0.2, 0.09),
                        (0.3, 0.04),
                        (0.37, 0.09),
                    ],
                );
                let pale = EMP.lerp(WHITE, 0.45);
                self.glare(
                    pale * (20. * beat + 9. * (1. - ease(0.1, 1.2, t))),
                    7.,
                    1.25,
                );
                self.fume(
                    9.,
                    1.25,
                    0.34 * ease(0.03, 0.2, t),
                    Vec3::new(0.2, 0.25, 0.33) + pale * beat,
                );
                let dying = 1. - ease(0.28, 0.6, t);
                self.blaze(9.6, 1.5, EMP * dying * (1.3 + 3.2 * beat));
                for (i, (delay, width)) in [(0.2, 5.6), (0.37, 4.2)].iter().enumerate() {
                    let aside = radial(self.d.event.seed as f32 % TAU + i as f32 * 2.7) * 0.5;
                    self.later(*delay, aside, |s| {
                        s.blaze(*width, 0.5, EMP * 4.5 * (1. - ease(0.05, 0.24, s.t)));
                        s.flash(WHITE, 0.3 * width, 0.09);
                    });
                }
                self.ionised([3.9, 3.3, 1.35], 24., 10. * beat, 1.);
                self.jets(130, WHITE, 15., EMP);
                self.motes(170, WHITE, EMP);
                self.flash(WHITE, 2.6, 0.15);
                self.wave(0., 0.31, 7., 0.);
                self.lamp(WHITE, 15., 14., 0.17);
                self.lamp(EMP, 13., 3. + 9. * beat, 0.75);
            }
            ConcussionStun => {
                self.cloud(Mist, 2.67, 1.14);
                self.flash(WHITE, 1.64, 0.16);
                if t < 0.145 {
                    self.sprite(
                        self.centre,
                        Vec2::new(4.7, 0.205),
                        paint(Flare, WHITE * 6.8, t / 0.145),
                    );
                }
                self.wave(0., 0.235, 6.8, 0.);
                self.dust_ring(5.6, 0.7);
                self.spray(Trail, 192, WHITE, 12.6);
                self.lamp(WHITE, 15., 19., 0.18);
            }
            Sonic => {
                // As in the original, a white core throws a pressure front out on all
                // sides, and a wider pale blue one sweeps the floor after it.
                self.wave(0., 0.3, 6.4, 0.);
                self.nova(0., 0.42, [0.4, 6.6], WHITE);
                self.nova(0.34, 0.66, [1.6, 12.], Vec3::new(0.6, 0.78, 1.));
                self.jets(46, WHITE * 0.6, 13., FIRE);
                self.glare(WHITE * 15. * pulses(t, &[(0., 0.32)]), 5.5, 0.4);
                self.flash(WHITE, 1.7, 0.33);
                self.spray(Trail, 80, WHITE, 7.);
                self.lamp(WHITE, 10., 8., 0.26);
            }
            PoisonGas => {
                self.gas();
            }
            Adhesive | AdhesiveTarget => {
                self.mark(Pool, POLYMER, 1.8);
                self.tendrils(POLYMER * self.view.fill, 18);
                self.spray(Foam, 68, POLYMER, 4.2);
            }
            DroidExplosionSmall | DroidExplosionLarge => {
                self.mark(Burn, Vec3::ZERO, 1.25);
                self.cloud(Oil, 1.46, 3.3);
                self.flash(GOLD, 0.85, 0.12);
                self.wave(0., 0.195, 4.2, 0.);
                self.spray(Metal, 32, METAL, 5.3);
                self.spray(Trail, 96, WHITE, 10.1);
                self.lamp(FIRE, 6., 4.2, 0.44);
                if self.d.event.kind == DroidExplosionLarge && (0.25..0.86).contains(&t) {
                    self.t -= 0.25;
                    self.centre += (Vec3::Y * 0.62 + Vec3::X * 0.48) * self.scale;
                    self.flash(WHITE, 0.43, 0.09);
                    self.spray(Trail, 41, WHITE, 6.);
                    self.lamp(WHITE, 4., 3., 0.13);
                }
            }
            SpaceLaser => {
                self.mark(Burn, Vec3::ZERO, 1.65);
                self.fireball(6., 1.2, 0.8, Vec3::ZERO);
                self.flash(GOLD.lerp(Vec3::ONE, 0.52), 0.94, 0.135);
                if t < 0.08 {
                    self.line(
                        self.centre - Vec3::Y * self.scale * 0.5,
                        self.centre + Vec3::Y * 24.,
                        0.106,
                        paint(Beam, Vec3::new(0.29, 1., 0.53), t / 0.08),
                    );
                }
                self.wave(0., 0.215, 5.2, 0.);
                self.spray(Trail, 106, GOLD, 11.);
                self.lamp(GOLD, 9., 6., 0.48);
            }
            GravityPulse => {
                self.wave(0., 0.48, 2.65, 2.);
                self.wave(0.48, 0.69, 5.3, 3.);
                self.dust_ring(3.67, 1.94);
            }
            RockFall => {
                self.cloud(Rubble, 1.89, 4.);
                self.dust_ring(3.2, 1.68);
                self.spray(Rock, 32, DUST * 0.58, 2.68);
            }
            RancorDeath | TerentatekDeath => {
                let (mist, colour) = if self.d.event.kind == RancorDeath {
                    (Ochre, Vec3::new(0.116, 0.051, 0.018))
                } else {
                    (Bile, Vec3::new(0.062, 0.073, 0.023))
                };
                self.mark(Residue, colour, 1.48);
                self.cloud(mist, 1.62, 2.57);
                self.spray(Droplet, 79, colour, 5.);
            }
            ScorchMark => self.mark(Burn, Vec3::ZERO, 1.2),
        }
    }

    fn sprite(&mut self, p: Vec3, size: Vec2, colour: Vec4) {
        self.frame.volume.quad(
            p,
            self.view.right * size.x * self.scale,
            self.view.up * size.y * self.scale,
            colour,
        );
    }

    fn line(&mut self, a: Vec3, b: Vec3, width: f32, colour: Vec4) {
        let along = (b - a) * 0.5;
        let side = along
            .cross(self.view.eye - a)
            .try_normalize()
            .unwrap_or(self.view.right);
        self.frame
            .volume
            .quad(a + along, along, side * width * self.scale, colour);
    }

    fn lamp(&mut self, colour: Vec3, radius: f32, strength: f32, duration: f32) {
        if self.t >= duration {
            return;
        }
        let pulse = (1. - self.t / duration).powi(2) * (0.91 + 0.09 * (self.t * 47.).cos());
        self.frame.lights.push(light(
            self.centre,
            radius * self.scale,
            colour,
            pulse * strength,
        ));
    }

    fn mark(&mut self, look: Look, colour: Vec3, radius: f32) {
        let d = self.d;
        let r = radius * self.scale;
        let rotation = d.slope * Quat::from_rotation_y((d.event.seed % 4096) as f32 * 0.01);
        self.frame.volume.quad(
            d.floor + d.slope * Vec3::Y * 0.016,
            rotation * Vec3::X * r,
            rotation * Vec3::Z * r,
            paint(look, colour * self.view.fill, self.t / d.lifetime()),
        );
    }

    fn flash(&mut self, colour: Vec3, radius: f32, duration: f32) {
        let a = self.t / duration;
        if a >= 1. {
            return;
        }
        let r = if self.d.event.kind == Kind::ThermalDetonator {
            1.12 - 0.8 * a
        } else {
            0.62 + 0.57 * a.sqrt()
        };
        self.sprite(
            self.centre,
            Vec2::splat(radius * r),
            paint(
                if self.d.event.kind == Kind::ConcussionStun {
                    Look::Magnesium
                } else {
                    Look::Flash
                },
                colour * 24.,
                a,
            ),
        );
        if matches!(self.d.event.kind, Kind::Sonic | Kind::Ion) {
            let from = self.frame.volume.fades.len() - 4;
            self.frame.volume.fades[from..].fill([1., 0.6]);
        }
    }

    // 0 is a transient pressure front. 2 and 3 are the two directions
    // of gravitational lensing. The flashbang drives a stronger pressure front.
    fn wave(&mut self, delay: f32, duration: f32, radius: f32, mode: f32) {
        let t = (self.t - delay) / duration;
        if !(0.0..1.0).contains(&t) {
            return;
        }
        let r = if mode == 2. {
            1. - t * t
        } else {
            1. - (1. - t).powi(2)
        };
        self.frame.waves.shell(
            self.centre,
            self.scale * radius * r.max(0.015),
            Vec3::new(
                self.t,
                if matches!(self.d.event.kind, Kind::ConcussionStun | Kind::Sonic) {
                    2.7
                } else {
                    1.
                },
                0.,
            )
            .extend(mode + t.clamp(0.0001, 0.999)),
        );
    }

    // A ring of compressed air along the floor. The band reaches from its front
    // far in towards the middle, where the shader draws it out in fibres.
    fn nova(&mut self, delay: f32, duration: f32, reach: [f32; 2], tint: Vec3) {
        let t = (self.t - delay) / duration;
        if !(0.0..1.0).contains(&t) {
            return;
        }
        let phase = (self.d.event.seed % 1024) as f32 * 0.013 + delay * 70.;
        let r = reach[0] + (reach[1] - reach[0]) * (1. - (1. - t).powf(1.5));
        let base = self.frame.waves.positions.len() as u32;
        let mut rng = Random(self.d.event.seed);
        for i in 0_u32..=192 {
            let a = TAU * i as f32 / 192.;
            let dir = radial(a);
            // Sound bends round people and walls, so the ring is no true circle.
            let bend = (3. * a + phase).sin()
                + 0.6 * (7. * a - phase * 1.7 + t * 2.).cos()
                + 0.3 * (17. * a + phase).sin();
            let front = r * (1. + 0.012 * bend);
            if i < 192 && i.is_multiple_of(4) {
                let size = (0.2 + 0.4 * rng.next()) * r.min(1.4);
                let offset = dir * (front - size * (0.4 + rng.next()));
                self.sprite(
                    self.d.floor + self.d.slope * (offset + Vec3::Y * 0.1) * self.scale,
                    Vec2::new(size, size * 0.4),
                    paint(Look::Dust, POWDER * self.view.fill * 0.6, t),
                );
            }
            let g = &mut self.frame.waves;
            for u in [0., 1.] {
                let offset = dir * front * (0.42 + 0.58 * u) + Vec3::Y * 0.1;
                g.vertex(
                    self.d.floor + self.d.slope * offset * self.scale,
                    self.d.slope * dir,
                    [u, a],
                    Vec3::new(phase, 0., tint.x).extend(1. + t.clamp(0.0001, 0.999)),
                );
            }
            if i < 192 {
                let j = base + i * 2;
                g.indices.extend([j, j + 1, j + 2, j + 2, j + 1, j + 3]);
            }
        }
    }

    /// One sprite of a sheet. `width` is what the sheet shows across, `up` how
    /// far its middle stands over `foot`, both in metres. `turn` rolls it, and
    /// a negative `flip` mirrors it.
    fn sheet(
        &mut self,
        look: Look,
        foot: Vec3,
        shape: [f32; 3],
        turn: (f32, f32),
        frame: f32,
        light: (Vec3, f32),
    ) {
        self.flat_sheet(look, foot, shape, 1., turn, frame, light);
    }

    /// A sheet pressed to `flat` times its height.
    #[allow(clippy::too_many_arguments)]
    fn flat_sheet(
        &mut self,
        look: Look,
        foot: Vec3,
        [width, up, depth]: [f32; 3],
        flat: f32,
        (turn, flip): (f32, f32),
        frame: f32,
        (light, opacity): (Vec3, f32),
    ) {
        let half = 0.5 * width * self.scale;
        let (sin, cos) = turn.sin_cos();
        let (right, top) = (self.view.right, self.view.up * flat);
        let sprite = Sprite {
            centre: foot + self.view.up * up * self.scale,
            x: (right * cos + top * sin) * half * flip,
            y: (top * cos - right * sin) * half,
            depth: depth * self.scale,
            opacity,
            paint: paint(look, light, frame),
        };
        self.frame.volume.sprite(&self.view, sprite);
    }

    /// Which way round a sheet is drawn, so two blasts never look the same.
    fn flip(&self) -> f32 {
        if self.d.event.seed & 64 == 0 { 1. } else { -1. }
    }

    /// The simulated fireball, `width` metres of air around it, played over
    /// `seconds`. `smoke` is how much of its smoke is kept once the fire is out.
    /// `heat` is the light of the same fire while it is still hotter than flame.
    fn fireball(&mut self, width: f32, seconds: f32, smoke: f32, heat: Vec3) {
        let frame = (self.t / seconds).powf(1. / 1.6);
        if frame >= 1. {
            return;
        }
        let thin = 1. - (1. - smoke) * ease(0.35, 0.6, frame);
        let opacity = thin * (1. - ease(0.48, 0.9, frame));
        let soot = SOOT * self.view.fill;
        self.fireball_sheet(Look::Fireball, width, frame, (soot, opacity));
        self.blaze(width, seconds, heat);
    }

    /// The light of the fireball in one colour, for what is hotter than flame.
    fn blaze(&mut self, width: f32, seconds: f32, heat: Vec3) {
        let frame = (self.t / seconds).powf(1. / 1.6);
        if frame < 1. && heat.max_element() > 0.01 {
            self.fireball_sheet(Look::Blaze, width, frame, (heat, 1.));
        }
    }

    /// The smoke of the fireball without its fire.
    fn fume(&mut self, width: f32, seconds: f32, opacity: f32, colour: Vec3) {
        let frame = (self.t / seconds).powf(1. / 1.6);
        if frame < 1. {
            let opacity = opacity * (1. - ease(0.35, 0.95, frame));
            let light = colour * self.view.fill;
            self.fireball_sheet(Look::Fume, width, frame, (light, opacity));
        }
    }

    fn fireball_sheet(&mut self, look: Look, width: f32, frame: f32, light: (Vec3, f32)) {
        let shape = [width, width * 0.4, width * 0.16];
        self.sheet(look, self.foot, shape, (0., self.flip()), frame, light);
    }

    /// A body of glowing plasma, `[wide, high]` metres from its middle, which
    /// stands `up` metres over the floor. `pace` is how fast it gets there, `hue` 0 for gold and 1 for blue.
    fn ionised(&mut self, [wide, high, up]: [f32; 3], pace: f32, strength: f32, hue: f32) {
        if strength < 0.01 {
            return;
        }
        let grown = 0.12 + 0.88 * (1. - (-pace * self.t).exp());
        let radii = Vec2::new(wide, high) * grown * self.scale;
        let centre = self.foot + self.d.slope * Vec3::Y * up * self.scale;
        let from = self.frame.volume.fades.len();
        self.frame.volume.lobe(
            &self.view,
            centre,
            radii,
            paint(Look::Ionised, centre, self.t),
        );
        self.frame.volume.fades[from..].fill([strength, hue]);
    }

    /// Dust and thin powder smoke driven out along the floor.
    fn burst(&mut self, width: f32, seconds: f32, opacity: f32, colour: Vec3) {
        let frame = (self.t / seconds).powf(1. / 1.7);
        if frame >= 1. {
            return;
        }
        let opacity = opacity * (1. - ease(0.4, 1., frame));
        let shape = [width, width * 0.325, width * 0.2];
        let light = colour * self.view.fill;
        self.sheet(
            Look::Burst,
            self.foot,
            shape,
            (0., -self.flip()),
            frame,
            (light, opacity),
        );
    }

    /// Runs a part of the effect again, `delay` seconds later and `aside` metres
    /// away.
    fn later(&mut self, delay: f32, aside: Vec3, part: impl FnOnce(&mut Self)) {
        if self.t < delay {
            return;
        }
        let (t, centre, foot) = (self.t, self.centre, self.foot);
        let aside = self.d.slope * aside * self.scale;
        self.t -= delay;
        self.centre += aside;
        self.foot += aside;
        part(self);
        (self.t, self.centre, self.foot) = (t, centre, foot);
    }

    /// Light on the floor under the blast, with the rays that a bright core
    /// throws. It multiplies the floor as drawn, so its texture stays.
    fn glare(&mut self, light: Vec3, radius: f32, seconds: f32) {
        if self.t >= seconds || light.max_element() < 0.01 {
            return;
        }
        let r = radius * self.scale;
        let turn = self.d.slope * Quat::from_rotation_y((self.d.event.seed % 4096) as f32 * 0.01);
        let g = &mut self.frame.waves;
        g.quad(
            self.foot + self.d.slope * Vec3::Y * 0.022,
            turn * Vec3::X * r,
            turn * Vec3::Z * r,
            light.extend(7. + (self.t / seconds).clamp(0.0001, 0.999)),
        );
    }

    /// The floor heated until it glows, white in the middle and golden at the
    /// edge of the blast. The edge cools first, so the circle shrinks. `beat`
    /// is the light of the blast on the floor around it.
    fn heat_circle(&mut self, beat: f32, heat: f32) {
        if heat < 0.01 {
            return;
        }
        let r = 1.8 * BLAST_M * self.scale;
        let turn = self.d.slope * Quat::from_rotation_y((self.d.event.seed % 4096) as f32 * 0.01);
        self.frame.waves.quad(
            self.foot + self.d.slope * Vec3::Y * 0.022,
            turn * Vec3::X * r,
            turn * Vec3::Z * r,
            Vec3::new(beat, heat, self.t).extend(9.5),
        );
    }

    /// White-hot matter shed for the first 0.3 s, drawn as the long streaks that
    /// a camera sees. It turns to `cool` as it slows down.
    fn jets(&mut self, count: usize, colour: Vec3, speed: f32, cool: Vec3) {
        const BIRTH_S: f32 = 0.24;
        const LIFE_S: f32 = 0.3;
        if self.t >= BIRTH_S + LIFE_S {
            return;
        }
        let mut rng = Random(self.d.event.seed ^ 0x3e75);
        for _ in 0..count {
            let t = self.t - BIRTH_S * rng.next().powi(2);
            // Even over the half sphere, with a third thrown flat along the floor.
            let y = rng.next() * if rng.next() < 0.35 { 0.2 } else { 1. };
            let dir = radial(TAU * rng.next()) * (1. - y * y).sqrt() + Vec3::Y * y;
            let v = speed * (0.45 + 0.75 * rng.next());
            let width = 0.008 + 0.022 * rng.next().powi(3);
            let age = t / (LIFE_S * (0.5 + 0.5 * rng.next()));
            if !(0.0..1.0).contains(&age) {
                continue;
            }
            let run = |t: f32| v * (1. - (-3. * t.max(0.)).exp()) / 3.;
            let path = self.d.slope * dir * self.scale;
            let (tail, head) = (run(t - 0.085), run(t));
            let hot = colour.lerp(cool, age * age * 0.8) * 3.4;
            let from = self.centre;
            self.line(
                from + path * tail,
                from + path * head,
                width,
                paint(Look::Trail, hot, age * 0.8),
            );
        }
    }

    /// Plasma sparks. They leave fast, stop in the air and float.
    fn motes(&mut self, count: usize, colour: Vec3, cool: Vec3) {
        let mut rng = Random(self.d.event.seed ^ 0x90b1);
        for _ in 0..count {
            let t = self.t - 0.22 * rng.next();
            let age = t / (1.5 * (0.45 + 0.55 * rng.next()));
            let y = rng.next() * 0.9;
            let dir = radial(TAU * rng.next()) * (1. - y * y).sqrt() + Vec3::Y * y;
            let v = 11. * (0.35 + 0.65 * rng.next());
            let phase = TAU * rng.next();
            let size = 0.006 + 0.009 * rng.next().powi(2);
            if !(0.0..1.0).contains(&age) {
                continue;
            }
            let at = |t: f32| {
                let t = t.max(0.);
                let sway = Vec3::new((t * 3.1 + phase).sin(), 0., (t * 2.6 - phase).cos());
                self.centre
                    + self.scale
                        * (self.d.slope * dir * v * (1. - (-3.4 * t).exp()) / 3.4 + sway * 0.1 * t
                            - Vec3::Y * 0.42 * t * t)
            };
            let (tail, head) = (at(t - 0.02), at(t));
            let hot = colour.lerp(cool, age) * (0.75 + 0.25 * (t * 31. + phase).sin());
            self.line(tail, head, size, paint(Look::Trail, hot * 3.2, age));
            self.sprite(
                head,
                Vec2::splat(size * 2.2),
                paint(Look::Flash, hot * 7., age),
            );
        }
    }

    /// Burning pieces of the casing. The frag grenade's trail smoke.
    fn chunks(&mut self, count: usize, speed: f32, smoky: bool) {
        const LIFE_S: f32 = 1.25;
        if self.t >= LIFE_S {
            return;
        }
        let mut rng = Random(self.d.event.seed ^ 0x0c47);
        let up = self.d.slope * Vec3::Y;
        let h = (self.centre - self.d.floor).dot(up).max(0.) / self.scale;
        for i in 0..count {
            let angle = TAU * (i as f32 + 0.8 * rng.next()) / count as f32;
            let dir = self.d.slope * radial(angle);
            let v = speed * (0.4 + 0.45 * rng.next());
            let lift = speed * (0.2 + 0.4 * rng.next());
            let size = 0.02 + 0.026 * rng.next();
            let spin = 9. + 14. * rng.next();
            let shape = rng.0;
            // The original's chunks fall at 1.3 g and keep a fifth of their speed.
            let g = 12.75;
            let hit = (lift + (lift * lift + 2. * g * h).sqrt()) / g;
            let kick = 0.24 * (g * hit - lift);
            let (floor, scale) = (self.d.floor, self.scale);
            let path = |t: f32| {
                let air = t.min(hit);
                let after = (t - hit).clamp(0., 2. * kick / g);
                let run = v * (air + 0.4 * after);
                let y = if t < hit {
                    h + lift * air - 0.5 * g * air * air
                } else {
                    after * (kick - 0.5 * g * after)
                };
                floor + scale * (dir * run + up * (y + size))
            };
            let age = self.t / LIFE_S;
            let hot = STRAW.lerp(FIRE, ease(0., 0.55, age)) * (5. * (1. - age).powi(2));
            let at = path(self.t);
            if smoky {
                for j in (1_u8..=9).rev() {
                    let lag = f32::from(j) * 0.034;
                    let since = self.t - lag;
                    if since < 0. || since > hit {
                        continue;
                    }
                    let width = 0.2 + 1.5 * lag + 0.3 * size;
                    let shown = 0.3 * (1. - f32::from(j) / 10.) * (1. - ease(0.35, 0.95, age));
                    let phase = (f32::from(j) * 0.17 + i as f32 * 0.31).fract();
                    self.sheet(
                        Look::Puff,
                        path(since) + up * lag * 0.5 * scale,
                        [width * 1.9, 0., width * 0.4],
                        (phase * 6., 1.),
                        phase,
                        (POWDER * 0.8 * self.view.fill, shown),
                    );
                }
            }
            let turn = Quat::from_axis_angle((dir + up).normalize(), spin * self.t.min(hit + 0.2));
            self.frame.volume.shard(
                at,
                turn,
                Vec3::new(0.8, 1.2, 0.7) * size * scale,
                shape,
                paint(Look::Slag, hot, age),
            );
            if self.t < hit {
                let tail = path((self.t - 0.035).max(0.));
                self.line(tail, at, size * 0.9, paint(Look::Trail, hot * 0.9, age));
            }
        }
    }

    /// Rolls of smoke over a round patch of floor, drawn from far to near.
    /// Each one starts at the middle, slows down as it spreads and turns
    /// over for as long as it lives.
    fn rolls<const N: usize>(&mut self, c: Rolls) {
        let mut rng = Random(self.d.event.seed ^ 0x51ed);
        let bias = TAU * rng.next();
        let mut rolls = [(Vec3::ZERO, 0., 0., 0., 0., 0.); N];
        for (i, roll) in rolls.iter_mut().enumerate() {
            // Golden angle steps fill the circle evenly, jitter hides the pattern.
            let share = (i as f32 + 0.5 * rng.next()) / N as f32;
            let angle = bias + 2.39996 * i as f32 + 0.5 * rng.signed();
            // The gas leaves the can in uneven jets, so some sides fill first.
            let jet = 0.5 + 0.5 * (angle * 3. + bias).sin() * (angle * 2. - bias).cos();
            let pace = c.pace * (0.45 + 0.75 * jet + 0.5 * rng.next());
            let run = 1. - (-self.t * pace).exp();
            let size =
                c.size * (0.72 + 0.56 * rng.next()) * (0.28 + 0.72 * run) * (1. + 0.05 * self.t);
            let reach = (c.radius - c.size * 0.34) * share.sqrt() * run;
            let sway = radial(angle + 1.6) * 0.12 * (self.t * 0.9 + angle).sin() * run;
            let high = rng.next();
            let height = size * c.flat * (0.2 + c.rise * high * (1. - 0.55 * share));
            let at = self.d.floor
                + self.scale * (self.d.slope * (radial(angle) * reach + sway) + Vec3::Y * height);
            let end = c.life * (0.72 + 0.28 * rng.next());
            let shown = ease(0., 0.1, self.t) * (1. - ease(end * 0.55, end, self.t));
            *roll = (
                at,
                size,
                rng.next(),
                shown * (0.7 + 0.3 * rng.next()) * (1. - 0.4 * share),
                rng.signed(),
                // What lies low stands in the shadow of the smoke above it.
                0.5 + 0.6 * high,
            );
        }
        rolls.sort_unstable_by(|a, b| {
            b.0.distance_squared(self.view.eye)
                .total_cmp(&a.0.distance_squared(self.view.eye))
        });
        for (at, size, phase, shown, turn, lit) in rolls {
            let frame = (phase + self.t * c.speed * (1. + 0.3 * turn)).fract();
            let flip = if phase < 0.5 { -1. } else { 1. };
            self.flat_sheet(
                Look::Puff,
                at,
                [size * 1.9, 0., size * 0.5],
                c.flat,
                (turn * 0.9, flip),
                frame,
                (c.light * self.view.fill * lit, shown * c.opacity),
            );
        }
    }

    /// Poison gas over the same 4 m that the grenade poisons.
    fn gas(&mut self) {
        self.rolls::<46>(Rolls {
            radius: BLAST_M,
            size: 1.5,
            rise: 0.75,
            pace: 5.2,
            life: 8.5,
            speed: 0.2,
            light: GAS,
            opacity: 0.66,
            flat: 1.,
        });
    }

    /// What spilled liquid nitrogen looks like: it boils into thick white fog
    /// that bursts up in the middle, rolls out flat over the floor and thins
    /// from the top until the frost shows.
    fn nitrogen(&mut self) {
        self.burst(9.4, 1.25, 0.5, VAPOUR);
        self.rolls::<64>(Rolls {
            radius: BLAST_M * 1.12,
            size: 1.55,
            rise: 0.3,
            pace: 3.9,
            life: 2.9,
            speed: 0.42,
            light: VAPOUR * 0.85,
            opacity: 0.38,
            flat: 0.56,
        });
        self.rolls::<16>(Rolls {
            radius: 1.7,
            size: 1.35,
            rise: 0.85,
            pace: 7.,
            life: 1.25,
            speed: 0.7,
            light: VAPOUR,
            opacity: 0.42,
            flat: 0.85,
        });
    }

    /// Thrown liquid nitrogen. Streams of it leave white trails in the air. On
    /// the warm floor it breaks into beads that skate on their own vapour and
    /// boil away.
    fn splash(&mut self) {
        const LIFE_S: f32 = 2.3;
        if self.t >= LIFE_S {
            return;
        }
        let mut rng = Random(self.d.event.seed ^ 0x17a2);
        let up = self.d.slope * Vec3::Y;
        let (floor, scale) = (self.d.floor, self.scale);
        let h = (self.centre - floor).dot(up).max(0.) / scale;
        for i in 0..150_usize {
            let stream = i < 20;
            let dir = self.d.slope * radial(2.39996 * i as f32 + 0.7 * rng.signed());
            let lift = if stream {
                1.5 + 1.9 * rng.next()
            } else {
                3. * rng.next()
            };
            let v = 1.6 + 4.2 * rng.next();
            let size = 0.012 + 0.032 * rng.next().powi(2);
            let hit = (lift + (lift * lift + 19.62 * h).sqrt()) / 9.81;
            let sway = 2. + 3. * rng.next();
            let end = LIFE_S * (0.45 + 0.55 * rng.next());
            let across = dir.cross(up);
            let path = |t: f32| {
                let air = t.clamp(0., hit);
                let glide = (t - hit).max(0.);
                let run = v * air + 0.62 * v * (1. - (-1.9 * glide).exp()) / 1.9;
                let y = h + lift * air - 4.905 * air * air;
                let veer = 0.09 * ((sway * glide * 2.).sin() + glide * (sway - 3.5));
                floor + scale * (dir * run + across * veer + up * (y.max(0.) + size * 0.6))
            };
            if stream {
                for j in (0_u8..8).rev() {
                    let lag = f32::from(j) * 0.036;
                    let since = self.t - lag;
                    if since <= 0. || since > hit {
                        continue;
                    }
                    let width = 0.16 + 1.5 * lag;
                    let phase = (f32::from(j) * 0.21 + i as f32 * 0.37).fract();
                    let shown = 0.62 * (1. - f32::from(j) / 9.) * (1. - ease(0.5, 1., self.t));
                    self.sheet(
                        Look::Puff,
                        path(since) - up * lag * 0.4 * scale,
                        [width * 1.9, 0., width * 0.4],
                        (phase * 6., 1.),
                        phase,
                        (VAPOUR * self.view.fill, shown),
                    );
                }
            }
            let left = 1. - ease(end * 0.3, end, self.t);
            let r = size * left.sqrt() * scale;
            if r < 0.002 {
                continue;
            }
            // In the air a bead is drawn out along its path. On the floor it lies flat.
            let at = path(self.t);
            let (x, y) = if self.t < hit {
                let along = (at - path(self.t - 0.012)).try_normalize().unwrap_or(up);
                let side = along
                    .cross(self.view.eye - at)
                    .try_normalize()
                    .unwrap_or(self.view.right);
                (along * r * 2.6, side * r * 0.8)
            } else {
                (self.view.right * r * 1.35, self.view.up * r * 0.8)
            };
            let fill = self.view.fill.dot(Vec3::new(0.213, 0.715, 0.072));
            self.frame.waves.quad(
                at,
                x,
                y,
                self.view.key.extend(8. + (fill * 0.5).clamp(0.001, 0.999)),
            );
        }
    }

    /// The frag grenade's smoke. It bursts out as a grey dome, lit from inside by
    /// each flash, and thins as it runs out to the sides.
    fn dust(&mut self, beat: f32) {
        let light = POWDER.lerp(STRAW * 0.3, 0.5 * beat.min(1.)) * (1. + 1.3 * beat);
        self.rolls::<18>(Rolls {
            radius: 2.4,
            size: 1.9,
            rise: 0.7,
            pace: 11.,
            life: 0.62,
            speed: 0.7,
            light,
            opacity: 0.4,
            flat: 1.,
        });
        self.rolls::<30>(Rolls {
            radius: BLAST_M * 1.15,
            size: 1.2,
            rise: 0.15,
            pace: 9.,
            life: 1.15,
            speed: 0.5,
            light,
            opacity: 0.34,
            flat: 0.8,
        });
    }

    fn cloud(&mut self, look: Look, radius: f32, duration: f32) {
        use Look::*;
        let age = self.t / duration;
        if age >= 1. {
            return;
        }
        let mut rng = Random(self.d.event.seed);
        let low = look == Rubble;
        let rate = if look == Mist { 15. } else { 9.8 };
        let spread = 1. - (-self.t * rate).exp();
        let lift = age.sqrt()
            * match look {
                Rubble => 0.,
                Mist => 0.31,
                _ => 1.24,
            };
        let origin = if low { self.d.floor } else { self.centre };
        let radius = radius * self.scale;
        let phase = TAU * rng.next();
        let mut storage = [(Vec3::ZERO, Vec2::ZERO); 7];
        let count = if matches!(look, Mist | Ochre | Bile) {
            4
        } else {
            7
        };
        let lobes = &mut storage[..count];
        for (i, (centre, radii)) in lobes.iter_mut().enumerate() {
            let f = if i == 0 { 0. } else { 0.38 + rng.next() * 0.39 };
            let angle = phase + 2.4 * i as f32 + rng.signed() * 0.32 + age * 0.41;
            let size =
                (0.09 + 0.68 * spread + age * 0.25) * (1. - 0.53 * f) * (1. + rng.signed() * 0.23);
            let height = size
                * match look {
                    Mist => 0.5,
                    Rubble => 0.58,
                    _ => 1.,
                };
            let y = if low {
                height * (0.28 + 0.33 * rng.next())
            } else {
                lift * (1.24 - f * 0.69) + spread * rng.signed() * 0.26
            };
            let offset = radial(angle) * f * spread + Vec3::Y * y + radial(phase) * age * 0.38;
            *centre = origin + radius * offset;
            *radii = Vec2::new(size, height) * radius;
        }
        self.draw_lobes(lobes, look, age);
    }

    fn draw_lobes(&mut self, lobes: &mut [(Vec3, Vec2)], look: Look, age: f32) {
        lobes.sort_unstable_by(|a, b| {
            b.0.distance_squared(self.view.eye)
                .total_cmp(&a.0.distance_squared(self.view.eye))
        });
        for &(centre, radii) in lobes.iter() {
            if radii.x > 0.001 {
                self.frame
                    .volume
                    .lobe(&self.view, centre, radii, paint(look, centre, age));
            }
        }
    }

    fn dust_ring(&mut self, radius: f32, duration: f32) {
        let t = self.t / duration;
        if t >= 1. {
            return;
        }
        let gravity = self.d.event.kind == Kind::GravityPulse;
        let r = if gravity && self.t < 0.48 {
            1. - self.t / 0.48
        } else if gravity {
            (self.t - 0.48).sqrt() * 0.8
        } else {
            1. - (1. - t).powi(4)
        };
        let mut rng = Random(self.d.event.seed);
        for i in 0..25 {
            let direction = radial(
                i as f32 * TAU / 25. + 0.11 * rng.signed() + if gravity { t * 5. } else { 0. },
            );
            let p = self.d.floor
                + self.scale
                    * (direction * radius * r * (1. + 0.14 * rng.signed())
                        + Vec3::Y * (0.08 + t * 0.33));
            let size = (0.16 + 0.57 * r.sqrt()) * (1. + 0.24 * rng.signed());
            self.sprite(
                p,
                Vec2::new(size, size * 0.56),
                paint(Look::Dust, DUST * self.view.fill, t),
            );
        }
    }

    fn crystals(&mut self) {
        const RADIUS: f32 = 4.;
        const CLUSTERS: usize = 88;
        const SHARDS: usize = 7;
        let age = self.t / self.d.lifetime();
        let mut rng = Random(self.d.event.seed);
        let phase = rng.next() * TAU;
        let mut patches = [Vec3::ZERO; CLUSTERS];
        for (i, patch) in patches.iter_mut().enumerate() {
            let r = ((i as f32 + rng.next()) / CLUSTERS as f32).sqrt();
            let axis = radial(phase + i as f32 * 2.4 + rng.signed() * 0.13);
            *patch = axis * r * (RADIUS - 0.24 + 0.2 * rng.signed());
        }
        self.glaze(&patches, RADIUS);

        // Each patch breaks into a large piece, smaller blocks and loose gravel.
        let mut blocks =
            [(Vec3::ZERO, Quat::IDENTITY, Vec3::ZERO, 0, false); CLUSTERS * 4 + SHARDS];
        for (i, block) in blocks.iter_mut().enumerate() {
            let shard = i >= CLUSTERS * 4;
            let (mut offset, width, height) = if shard {
                let at = radial(TAU * rng.next()) * (0.32 + 1.28 * rng.next());
                (at, 0.15 + 0.13 * rng.next(), 0.29 + 0.14 * rng.next())
            } else {
                let j = i % 4;
                let scatter = radial(TAU * rng.next()) * (0.18 + 0.14 * j as f32) * rng.next();
                let at = patches[i / 4] + scatter;
                let w = [0.52, 0.29, 0.15, 0.086][j] * (0.41 + 0.69 * rng.next());
                (at, w, (w * (0.14 + 0.5 * rng.next())).min(0.16))
            };
            offset = offset.clamp_length_max(RADIUS - width * 0.62);
            let r = offset.length() / RADIUS;
            let growth = ((self.t - r * 0.4 - 0.12 * rng.next()) / 0.16).clamp(0., 1.);
            let thaw = 0.77 + 0.18 * rng.next() + 0.05 * (1. - r);
            let remaining = ((thaw - age) / 0.28).clamp(0., 1.);
            let h = height * growth * (2. - growth) * remaining;
            let w = width * (growth * remaining).sqrt();
            let size = Vec3::new(w, h, w * (0.48 + 0.51 * rng.next()));
            let at = self.d.floor + self.d.slope * offset * self.scale;
            let turn = self.d.slope * Quat::from_rotation_y(TAU * rng.next());
            // Choose the fracture shape before growth and melting change the aspect ratio.
            *block = (at, turn, size, rng.0, width > 2. * height);
        }
        blocks.sort_unstable_by(|a, b| {
            b.0.distance_squared(self.view.eye)
                .total_cmp(&a.0.distance_squared(self.view.eye))
        });
        let paint = self.view.key.extend(5. + age.clamp(0.0001, 0.999));
        for (at, turn, size, seed, plate) in blocks {
            if size.y > 0.002 {
                let geometry = &mut self.frame.waves;
                let start = geometry.positions.len();
                geometry.ice_block(at, turn, size * self.scale, seed, plate, paint);
                self.ice_light(start, size.y);
            }
        }
    }

    // The opaque frame supplies the colour of the surroundings. RGB carries
    // the key direction and UV carries ice thickness and local fill intensity.
    fn ice_light(&mut self, start: usize, depth: f32) {
        let mesh = &mut self.frame.waves;
        let fill = self.view.fill.dot(Vec3::new(0.213, 0.715, 0.072));
        for (uv, colour) in mesh.uv[start..].iter_mut().zip(&mut mesh.colours[start..]) {
            *uv = [depth, fill];
            colour[..3].copy_from_slice(&self.view.key.to_array());
        }
    }

    fn glaze(&mut self, patches: &[Vec3], radius: f32) {
        const N: usize = 73;
        let step = radius * 2. / (N - 1) as f32;
        let coord = |i: usize| i as f32 * step - radius;
        let mut rng = Random(self.d.event.seed ^ 0x7125_b16c);
        let mut heights = [[0_f32; N]; N];
        // Freeze overlapping puddles under the rubble. Only visit the grid
        // cells within each puddle's bounds.
        for patch in patches {
            let width = 0.48 + 0.65 * rng.next();
            let depth = 0.022 + 0.038 * rng.next();
            let bounds = |x: f32| {
                let lo = ((x + radius - width) / step) as usize;
                let hi = ((x + radius + width) / step) as usize;
                lo..=hi.min(N - 1)
            };
            for z in bounds(patch.z) {
                for x in bounds(patch.x) {
                    let delta = Vec3::new(coord(x), 0., coord(z)) - *patch;
                    let weight = (1. - delta.length_squared() / (width * width)).max(0.);
                    heights[z][x] += depth * weight * weight;
                }
            }
        }
        let age = self.t / self.d.lifetime();
        let spread = (self.t / 0.2).min(1.1);
        let melt = ((age - 0.53) / 0.47).clamp(0., 1.);
        for (z, row) in heights.iter_mut().enumerate() {
            for (x, height) in row.iter_mut().enumerate() {
                let r = Vec2::new(coord(x), coord(z)).length() / radius;
                let thick = *height + 0.028 * (1. - r) - 0.008 + 0.006 * rng.signed();
                let front = ((spread - r) * 9. + rng.signed() * 0.26).clamp(0., 1.);
                let edge = ((1. - r) * 8.).clamp(0., 1.);
                *height = (thick.min(0.092) * front * edge - 0.094 * melt * melt).max(0.);
            }
        }

        let mesh = &mut self.frame.waves;
        let base = mesh.positions.len() as u32;
        let paint = self.view.key.extend(6. + age.clamp(0.0001, 0.999));
        let fill = self.view.fill.dot(Vec3::new(0.213, 0.715, 0.072));
        for z in 0..N {
            for x in 0..N {
                let h = heights[z][x];
                let dx = heights[z][x.saturating_sub(1)] - heights[z][(x + 1).min(N - 1)];
                let dz = heights[z.saturating_sub(1)][x] - heights[(z + 1).min(N - 1)][x];
                let normal = self.d.slope * Vec3::new(dx, 2. * step, dz).normalize();
                let pos = Vec3::new(coord(x), h + 0.004, coord(z));
                mesh.vertex(
                    self.d.floor + self.d.slope * pos * self.scale,
                    normal,
                    [h, fill],
                    paint,
                );
                if x > 0
                    && z > 0
                    && h + heights[z][x - 1] + heights[z - 1][x] + heights[z - 1][x - 1] > 0.
                {
                    let a = base + (z * N + x) as u32;
                    let b = a - N as u32;
                    mesh.indices.extend([b - 1, a - 1, b, b, a - 1, a]);
                }
            }
        }
    }

    fn tendrils(&mut self, colour: Vec3, count: usize) {
        if self.t >= 0.86 {
            return;
        }
        let mut rng = Random(self.d.event.seed);
        let age = self.t / 0.86;
        for i in 0..count {
            let direction = radial(TAU * i as f32 / count as f32);
            let speed = 2.4 + 1.9 * rng.next();
            let lift = 1.8 + 3.1 * rng.next();
            let mut last = self.centre;
            for step in 1..=10 {
                let t = self.t * step as f32 / 10.;
                let lateral = direction.cross(Vec3::Y) * (t * 13. + i as f32).sin() * t * 0.48;
                let next = self.centre
                    + self.scale
                        * (direction * speed * t + lateral + Vec3::Y * t * (lift - 5.8 * t));
                let look = Look::Strand;
                self.line(
                    last,
                    next,
                    0.023 - step as f32 * 0.0016,
                    paint(look, colour, age),
                );
                last = next;
            }
        }
    }

    fn impact(&mut self, at: Vec3, normal: Vec3, tint: Vec3, seed: u32, t: f32, count: usize) {
        if !(0.0..0.085).contains(&t) {
            return;
        }
        let mut rng = Random(seed);
        let age = t / 0.085;
        self.sprite(at, Vec2::splat(0.13), paint(Look::Flash, tint * 7., age));
        let turn = Quat::from_rotation_arc(Vec3::Y, normal);
        for _ in 0..count {
            let kick = turn
                * (radial(rng.next() * TAU) * (1. + 3.3 * rng.next())
                    + Vec3::Y * (0.9 + 3.9 * rng.next()));
            self.line(
                at + kick * self.scale * (t - 0.014).max(0.),
                at + kick * self.scale * t,
                0.009,
                paint(Look::Trail, tint * 2.8, age),
            );
        }
    }

    fn spray(&mut self, look: Look, count: usize, colour: Vec3, speed: f32) {
        use Look::*;
        let kind = self.d.event.kind;
        let thermal = kind == Kind::ThermalDetonator;
        let shrapnel = matches!(
            kind,
            Kind::Frag | Kind::ThermalDetonator | Kind::ConcussionStun
        );
        let life = match look {
            Star => 1.29,
            IceChip => 1.57,
            Slag => 1.21,
            Droplet => 2.65,
            Rock => 3.6,
            Foam => 2.8,
            Metal if kind == Kind::Frag => 1.1,
            Trail if kind == Kind::Frag => 0.47,
            Trail if thermal => 1.35,
            Trail if kind == Kind::ConcussionStun => 0.34,
            Trail => 0.88,
            _ => 1.92,
        };
        if self.t >= life {
            return;
        }
        let mut rng = Random(self.d.event.seed ^ ((look as u32) * 7933));
        for _ in 0..count {
            let dir = radial(rng.next() * TAU);
            let f = rng.next();
            let spin = rng.signed();
            let v = speed * (0.23 + 0.77 * rng.next());
            let mut vy = speed * (rng.next() - 0.4);
            if thermal && look == Trail {
                // The original's sparks go up first and rain down after the flash.
                vy = speed * (0.75 * rng.next() - 0.1);
            }
            let mut start = self.centre;
            let t = self.t;
            let age = t / (life * (0.59 + 0.41 * rng.next()));
            if age >= 1. {
                continue;
            }
            if look == Star {
                let offset = radial(spin * t * 1.65 + f * TAU) * (1. - (-t * 5.2).exp()) * v;
                let rise = (0.62 + 1.36 * f) * (1. - (-t * 7.).exp()) - t * 0.7;
                let p = start
                    + self.scale * (offset + Vec3::Y * (rise + 0.35 * (t * 4. + spin * 9.).sin()));
                let shimmer = 1.3 + (t * 15. + f * 26.).sin();
                self.sprite(
                    p,
                    Vec2::splat(0.013 + 0.015 * f),
                    paint(Star, colour * shimmer, age),
                );
                continue;
            }
            if look == Rock {
                start += (Vec3::Y * (2. + f * 2.8) + dir * 0.4) * self.scale;
                vy = -v;
            }
            let size = match look {
                Rock => 0.12 + 0.23 * f,
                Metal if kind == Kind::Frag => 0.007 + 0.019 * f * f,
                Metal => 0.014 + 0.042 * f,
                Foam => 0.035 + 0.083 * f,
                Droplet => 0.012 + 0.038 * f,
                IceChip => 0.027 + 0.065 * f,
                Slag => 0.011 + 0.023 * f,
                Trail if shrapnel => 0.007 + 0.006 * f,
                _ => 0.003 + 0.003 * f,
            };
            let turn = if shrapnel || look == IceChip {
                self.d.slope
            } else {
                Quat::IDENTITY
            };
            let up = turn * Vec3::Y;
            let dir = turn * dir;
            let h = ((start - self.d.floor).dot(up) / self.scale - size).max(0.);
            let foot = start - up * h * self.scale;
            let impact = (vy + (vy * vy + 19.62 * h).sqrt()) / 9.81;
            let sticky = matches!(look, Foam | Droplet);
            let bounce = if sticky {
                0.
            } else {
                0.37 * (9.81 * impact - vy)
            };
            let scale = self.scale;
            let trajectory = |seconds: f32| {
                let before = seconds.min(impact);
                let after = (seconds - impact).clamp(0., 2. * bounce / 9.81);
                let run = v * (before + 0.42 * after);
                let y = if seconds < impact {
                    h + before * (vy - 4.905 * before)
                } else {
                    after * (bounce - 4.905 * after)
                };
                foot + scale * (dir * run + up * y)
            };
            let p = trajectory(t);
            let lit = colour * self.view.fill * (0.76 + f * 0.38);
            let settled = impact + 2. * bounce / 9.81;
            let hot = if thermal {
                Vec3::new(1., 0.94, 0.75).lerp(FIRE, ease(0.3, 1., age))
            } else if colour == WHITE || kind == Kind::Frag {
                colour
            } else {
                colour.lerp(FIRE, age * 0.71)
            };
            if shrapnel {
                let tint = if thermal { GOLD } else { WHITE };
                self.impact(trajectory(impact), up, tint, rng.0, t - impact, 3);
                if look == Slag {
                    self.impact(trajectory(settled), up, FIRE, rng.0, t - settled, 5);
                }
            }
            if sticky && t >= settled {
                let r = size * self.scale * (1. + ((t - settled) * 14.).min(1.));
                let surface = if look == Foam { Pool } else { Residue };
                self.frame.volume.quad(
                    p.with_y(self.d.floor.y + 0.012),
                    dir * r * 1.38,
                    dir.cross(Vec3::Y) * r,
                    paint(surface, lit, age),
                );
            } else if matches!(look, Rock | Metal | Slag | IceChip) {
                let rotation =
                    Quat::from_axis_angle((dir + up).normalize(), spin * 16. * t.min(settled));
                let shape = match look {
                    Metal if kind == Kind::Frag => Vec3::new(0.62, 1.87, 0.21),
                    Metal => Vec3::new(0.85, 1.23, 0.12),
                    _ => Vec3::new(0.85, 1.23, 0.72),
                };
                let (mesh, tint) = match look {
                    IceChip => (
                        &mut self.frame.waves,
                        ICE.extend(4. + age.clamp(0.0001, 0.999)),
                    ),
                    Slag => (&mut self.frame.volume, paint(Slag, hot * 4.8, age)),
                    _ => (&mut self.frame.volume, paint(look, lit, age)),
                };
                mesh.shard(p, rotation, shape * size * scale, rng.0, tint);
                if look == Slag && t < settled {
                    self.line(
                        trajectory((t - 0.029).max(0.)),
                        p,
                        size,
                        paint(Trail, hot * 4., age),
                    );
                    for j in 1..=4 {
                        let lag = j as f32 * 0.018;
                        let spark = trajectory((t - lag).max(0.)) + up * lag * spin * scale;
                        self.sprite(
                            spark,
                            Vec2::splat(size),
                            paint(Star, hot * (5. - j as f32), age),
                        );
                    }
                }
            } else if sticky {
                self.sprite(p, Vec2::new(size, size * 0.72), paint(Foam, lit, age));
            } else if t < settled {
                let shutter = if shrapnel { 0.021 } else { 0.011 };
                let tail = trajectory((t - shutter).max(0.));
                self.line(tail, p, size, paint(Trail, hot * 2., age));
                self.sprite(p, Vec2::splat(size * 1.6), paint(Flash, hot * 4., age));
            }
        }
    }
}
