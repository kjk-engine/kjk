//! The particles that the graphics card moves and lights
//! (`gpu_particles.wesl`), drawn from the emitters that systems put in
//! `kjk_game::gpu_particles::Emitters`.
//!
//! Each emitter is one mesh of quads with a material of its own, which
//! holds the emitter's numbers. The mesh only gives each quad its number.
//! The vertex shader works out each particle's age from its number and the
//! clock, so a particle is born, flies and dies with nothing written to the
//! graphics card per frame but one small buffer of the frame's light, wind
//! and fog (`FRAME`). The particles are lit by the fog grid's light
//! (`air_light::AIR_LIGHT`) where the area has one, by the area's ambient
//! light and by the lightning's flash. They fade softly where they pass
//! through a surface, and blend over the scene with premultiplied alpha.
//!
//! This is the first form of the particle material that
//! https://github.com/kjk-engine/roadmap/issues/36 plans to share between
//! steam, smoke, mist and spray. Every particle lives as long as the others
//! of its emitter and none of them collides with the scene yet.

use bevy::asset::{RenderAssetUsages, uuid_handle};
use bevy::camera::primitives::Aabb;
use bevy::camera::visibility::NoFrustumCulling;
use bevy::mesh::{Indices, MeshVertexBufferLayoutRef, PrimitiveTopology};
use bevy::pbr::{MaterialPipeline, MaterialPipelineKey};
use bevy::prelude::*;
use bevy::render::render_resource::{
    AsBindGroup, RenderPipelineDescriptor, ShaderType, SpecializedMeshPipelineError,
};
use bevy::render::storage::ShaderBuffer;
use bevy::shader::ShaderRef;

use kjk_game::gpu_particles::{Emitter, Emitters, Kind};
use kjk_game::scene::{SceneContent, SceneEntity};

pub(crate) const SHADER: Handle<Shader> = crate::shaders::GPU_PARTICLES.handle();

/// The frame's clock, light, wind and fog, which every emitter reads
/// (`FrameParams`).
pub const FRAME: Handle<ShaderBuffer> = uuid_handle!("6e2b9d4c-1f83-4a57-b9c0-3d8e7a1f5c26");

#[derive(Clone, Copy, Debug, Default, ShaderType, PartialEq)]
pub struct EmitterParams {
    from_radius: Vec4,
    to_kind: Vec4,
    velocity_life: Vec4,
    spread_gravity: Vec4,
    motion: Vec4,
    colour: Vec4,
    look: Vec4,
    /// x the share of its colour a particle shows whatever the light, y a
    /// drop's streak time (seconds, 0 for the default).
    extra: Vec4,
}

impl EmitterParams {
    fn of(emitter: &Emitter, salt: u32) -> EmitterParams {
        let kind = match emitter.kind {
            Kind::Mist => 0.0,
            Kind::Spray => 1.0,
            Kind::Churn => 2.0,
        };
        EmitterParams {
            from_radius: emitter.from.extend(emitter.radius),
            to_kind: emitter.to.extend(kind),
            velocity_life: emitter.velocity.extend(emitter.life_s),
            spread_gravity: emitter.spread.extend(emitter.gravity),
            motion: Vec4::new(
                emitter.drag,
                emitter.wind,
                emitter.size_m[0],
                emitter.size_m[1],
            ),
            colour: emitter.colour.extend(emitter.opacity),
            look: Vec4::new(
                emitter.fade[0],
                emitter.fade[1],
                emitter.forward,
                salt as f32,
            ),
            extra: Vec4::new(emitter.own_light, emitter.streak_s, 0.0, 0.0),
        }
    }
}

/// What `FRAME` holds (`Frame` in `gpu_particles.wesl`).
#[derive(Clone, Copy, Debug, Default, ShaderType, PartialEq)]
struct FrameParams {
    clock: Vec4,
    ambient: Vec4,
    sun_way: Vec4,
    sun: Vec4,
    wind: Vec4,
    fog_colour: Vec4,
    fog_range: Vec4,
    haze: Vec4,
    flash_at: Vec4,
    flash_colour: Vec4,
}

#[derive(Asset, TypePath, AsBindGroup, Clone, Debug)]
pub struct ParticleMaterial {
    #[uniform(0)]
    params: EmitterParams,
    #[storage(1, read_only)]
    frame: Handle<ShaderBuffer>,
    #[texture(2, dimension = "3d", visibility(vertex))]
    #[sampler(3, visibility(vertex))]
    air: Handle<Image>,
    #[storage(4, read_only, visibility(vertex))]
    air_params: Handle<ShaderBuffer>,
}

impl ParticleMaterial {
    fn new(params: EmitterParams) -> ParticleMaterial {
        ParticleMaterial {
            params,
            frame: FRAME,
            air: crate::air_light::AIR_LIGHT,
            air_params: crate::air_light::AIR_LIGHT_PARAMS,
        }
    }
}

impl Material for ParticleMaterial {
    fn vertex_shader() -> ShaderRef {
        ShaderRef::Handle(SHADER)
    }

    fn fragment_shader() -> ShaderRef {
        ShaderRef::Handle(SHADER)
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
        _pipeline: &MaterialPipeline,
        descriptor: &mut RenderPipelineDescriptor,
        _layout: &MeshVertexBufferLayoutRef,
        _key: MaterialPipelineKey<Self>,
    ) -> Result<(), SpecializedMeshPipelineError> {
        descriptor.primitive.cull_mode = None;
        if let Some(depth) = descriptor.depth_stencil.as_mut() {
            depth.depth_write_enabled = Some(false);
        }
        Ok(())
    }
}

/// An emitter's entity, by its place in `Emitters::all`.
#[derive(Component)]
pub struct ParticlesOf(pub usize);

pub struct GpuParticlesPlugin;

impl Plugin for GpuParticlesPlugin {
    fn build(&self, app: &mut App) {
        crate::shaders::GPU_PARTICLES.load(app);
        let _ = app
            .world_mut()
            .resource_mut::<Assets<ShaderBuffer>>()
            .insert(
                &FRAME,
                kjk_game::shader_data::buffer_of(&FrameParams::default()),
            );
        app.init_resource::<Emitters>()
            .add_plugins(MaterialPlugin::<ParticleMaterial>::default())
            .add_systems(
                Update,
                (spawn_emitters, write_frame)
                    .chain()
                    .after(crate::spawn::spawn_scene)
                    .before(crate::warmup::start),
            );
    }
}

/// The quads of `count` particles, each vertex holding its corner in x and
/// y and its particle's number in z.
fn particles_mesh(count: u32) -> Mesh {
    let mut positions = Vec::with_capacity(count as usize * 4);
    let mut indices = Vec::with_capacity(count as usize * 6);
    for n in 0..count {
        let id = n as f32;
        positions.extend_from_slice(&[
            [-0.5, -0.5, id],
            [0.5, -0.5, id],
            [0.5, 0.5, id],
            [-0.5, 0.5, id],
        ]);
        let first = n * 4;
        indices.extend_from_slice(&[first, first + 1, first + 2, first, first + 2, first + 3]);
    }
    let mut mesh = Mesh::new(
        PrimitiveTopology::TriangleList,
        RenderAssetUsages::RENDER_WORLD,
    );
    mesh.insert_attribute(Mesh::ATTRIBUTE_POSITION, positions);
    mesh.insert_indices(Indices::U32(indices));
    mesh
}

/// Spawns an entity for each emitter when the list changes, or when the
/// scene was spawned again and took the old ones with it.
fn spawn_emitters(
    mut commands: Commands,
    emitters: Res<Emitters>,
    old: Query<Entity, With<ParticlesOf>>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<ParticleMaterial>>,
) {
    let wanted = emitters.all().count();
    if !emitters.is_changed() && old.iter().count() == wanted {
        return;
    }
    for entity in &old {
        commands.entity(entity).despawn();
    }
    for (n, emitter) in emitters.all().enumerate() {
        if emitter.count == 0 {
            continue;
        }
        let middle = (emitter.from + emitter.to) * 0.5;
        let material = materials.add(ParticleMaterial::new(EmitterParams::of(
            emitter,
            (n as u32).wrapping_mul(7_919).wrapping_add(13),
        )));
        // The entity stands at the emitter's middle, so the transparent
        // pass sorts it against the water and the fall it belongs to.
        commands.spawn((
            Mesh3d(meshes.add(particles_mesh(emitter.count))),
            MeshMaterial3d(material),
            Transform::from_translation(middle),
            Aabb::from_min_max(Vec3::splat(-1.0e4), Vec3::splat(1.0e4)),
            NoFrustumCulling,
            ParticlesOf(n),
            SceneEntity,
        ));
    }
}

fn decoded(colour: Vec3) -> Vec3 {
    colour.max(Vec3::ZERO).powf(2.2)
}

/// Writes the frame's clock, light, wind and fog (`FRAME`) while any
/// emitter exists.
#[allow(clippy::too_many_arguments)]
fn write_frame(
    particles: Query<(), With<ParticlesOf>>,
    (time, held): (Res<Time>, Res<console::AnimationTime>),
    scene: Option<Res<SceneContent>>,
    air: Option<Res<crate::weather_air::AirNow>>,
    flash: Option<Res<crate::weather::Flash>>,
    lighting: Option<Res<kjk_game::rolloff::LightingMode>>,
    mut buffers: ResMut<Assets<ShaderBuffer>>,
    mut written: Local<Option<FrameParams>>,
) {
    if particles.is_empty() {
        return;
    }
    let enhanced = lighting.is_some_and(|lighting| lighting.enhanced());
    let seconds = kjk_game::scene::animation_seconds(&time, &held);
    let mut params = FrameParams {
        clock: Vec4::new(seconds, 0.0, 0.0, 0.0),
        ..FrameParams::default()
    };
    if let Some(scene) = scene.as_deref() {
        params.ambient = decoded(Vec3::from_array(scene.0.ambient)).extend(0.0);
        if let Some(fog) = scene.0.fog.as_ref() {
            params.fog_colour = decoded(Vec3::from_array(fog.color)).extend(1.0);
            params.fog_range = Vec4::new(fog.near, fog.far, 0.0, 0.0);
            if let Some(haze) = fog.haze.filter(|_| enhanced) {
                params.haze = Vec4::new(haze.low_most, haze.low_m, haze.thin_m, 0.0);
            }
        }
    }
    if let Some(air) = air.as_deref().and_then(|now| now.air.as_ref()) {
        // The area's own ambient light, which the air's adds to.
        params.ambient = (params.ambient.truncate() + air.ambient).extend(1.0);
        params.sun_way = air
            .sun_way
            .extend(f32::from(u8::from(air.sun.max_element() > 0.0)));
        params.sun = air.sun.extend(1.0);
        params.wind = air.wind.extend(0.0);
    }
    if let Some(flash) = flash.as_deref() {
        params.flash_at = flash.at.extend(flash.radius);
        params.flash_colour = flash.colour.extend(1.0);
    }
    if *written != Some(params)
        && let Some(mut buffer) = buffers.get_mut(&FRAME)
    {
        kjk_game::shader_data::set(&mut buffer, &params);
        *written = Some(params);
    }
}
