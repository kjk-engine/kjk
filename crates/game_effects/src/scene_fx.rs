//! The scene's effects (`viewer::Effects`), rebuilt every frame around the
//! camera as JA's renderer draws them: sprites and puffs face the view,
//! lightning is laid out from the eye (`asset_ja::fx::bolt`), and a push's
//! distortion shows a copy of the screen (below). One mesh per shader,
//! blended as the shader's first stage says.
//!
//! Each frame shows the last client frame's effects, so a held shot
//! repeats, and the game's per-frame random numbers come from the frame
//! and the effect's place in the list.
//!
//! A push or a pull shows as its refraction model (`testboom.md3`) at the
//! hand, facing away from the eye and scaled, its texture coordinates a
//! copy of a square of the screen round the hand (larger the nearer the
//! hand), turning and rippling as the model's shader moves them, and
//! fading (`distort`). JA's renderer reads the turn's sines from a table
//! (`table_sin`), and takes the view's left for its right, so the square
//! it copies is mirrored; here the corner is mirrored back.

use std::collections::BTreeMap;

use asset_ja::fx::{self, Kind, Rng};
use bevy::camera::primitives::Aabb;
use bevy::camera::visibility::{NoAutoAabb, NoFrustumCulling};
use bevy::mesh::MeshVertexBufferLayoutRef;
use bevy::pbr::{MaterialPipeline, MaterialPipelineKey};
use bevy::prelude::*;
use bevy::render::render_resource::{
    AsBindGroup, BlendComponent, BlendFactor, BlendOperation, BlendState, RenderPipelineDescriptor,
    SpecializedMeshPipelineError,
};
use bevy::shader::ShaderRef;
use console::AnimationTime;

use asset_odyssey::texture::{FrameStrip, TextureIr};

use game_render::material::OdysseyMaterial;
use game_render::quad_list::{QuadList, Quads};
use game_render::quad_list::{SprayAssets, SprayStores};
use kjk_game::lights::{AreaLight, Lighting};
use kjk_game::particle_light::sprite_takes_light;
use kjk_game::particle_light::{ParticleLight, SpriteLight};
use kjk_game::quad_batch::Batch;
use kjk_game::scene::SceneEntity;
use kjk_game::scene_camera::Eye;
use kjk_game::surface::Surface;
use kjk_game::viewer::{Effect, EffectBlend, Effects};

/// The distortions' shader, one of the effects' (`effects::SYSTEM`).
pub(crate) const SHADER_FILE: kjk_game::shader_checks::SystemShader =
    kjk_game::system_shader!("refraction.wesl");
const SHADER: Handle<Shader> = SHADER_FILE.handle();
const UNIT: f32 = asset_ja::UNIT;

pub struct EffectsPlugin;

impl Plugin for EffectsPlugin {
    fn build(&self, app: &mut App) {
        kjk_game::teardown::add(app, kjk_game::teardown::Step::SceneEffects, uninstall);
        app.add_plugins(MaterialPlugin::<RefractionMaterial>::default());
        game_render::extract_gates::gate_material::<RefractionMaterial>(app);
        game_render::warmup::register_stand_ins(app, "refraction", 0, refraction_stand_in);
        app.add_systems(
            Update,
            count_refractions
                .after(kjk_game::scene_view::AssetsCounted)
                .before(console::ConsoleQueue),
        );
        app.add_systems(
            PostUpdate,
            // Before the meshes' changes are sent on: after it, the
            // effects would show a frame late (as the blades did).
            draw_effects
                .after(bevy::transform::TransformSystems::Propagate)
                .before(bevy::asset::AssetEventSystems),
        )
        .add_systems(
            Update,
            // After the scene's models, whose textures it shares, and
            // before the warm-up reads the new meshes.
            spawn_laid_out
                .after(kjk_game::scene::SceneSpawn)
                .before(kjk_game::pipelines::WarmupStart)
                .run_if(kjk_game::scene::primary_scene_changed),
        );
    }
}

/// Marker on entities spawned by [`spawn_laid_out`] so primary-cell swaps can
/// cleanly despawn the departing primary cell's laid-out effect meshes.
#[derive(Component)]
struct LaidOutEffect;

/// Spawns the scene's laid-out effects (`spawn`), with the textures the
/// spawner loaded for the scene (`spawn::SceneTextures`).
fn spawn_laid_out(
    mut commands: Commands,
    primary: kjk_game::scene::PrimaryScene,
    old: Query<Entity, With<LaidOutEffect>>,
    textures: Res<game_render::spawn::SceneTextures>,
    mut stores: SprayStores,
    mut refractions: ResMut<Assets<RefractionMaterial>>,
) {
    for entity in &old {
        commands.entity(entity).despawn();
    }
    let Some((cell, loaded)) = primary.cell().zip(primary.get()) else {
        commands.remove_resource::<EffectMeshes>();
        return;
    };
    let empty = BTreeMap::new();
    let cell_textures = textures.for_cell(cell).unwrap_or(&empty);
    spawn(
        &mut commands,
        &loaded.effects,
        (cell_textures, &loaded.textures),
        stores.assets(),
        &mut refractions,
        loaded.ambient,
    );
}

/// The screen copy a distortion shows (see the module docs).
#[derive(Asset, TypePath, AsBindGroup, Clone, Debug, Default)]
pub struct RefractionMaterial {}

impl Material for RefractionMaterial {
    fn fragment_shader() -> ShaderRef {
        ShaderRef::Handle(SHADER)
    }

    fn reads_view_transmission_texture(&self) -> bool {
        true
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
        descriptor.label = Some(kjk_game::detail_normals::TRANSMISSIVE_LABEL.into());
        descriptor.primitive.cull_mode = None;
        // The game draws the model with its entity alpha forced, which
        // overrides the shader's `blendFunc GL_SRC_ALPHA GL_SRC_COLOR` with
        // source alpha, one minus source alpha.
        let blend = BlendState {
            color: BlendComponent {
                src_factor: BlendFactor::SrcAlpha,
                dst_factor: BlendFactor::OneMinusSrcAlpha,
                operation: BlendOperation::Add,
            },
            alpha: BlendComponent {
                src_factor: BlendFactor::Zero,
                dst_factor: BlendFactor::One,
                operation: BlendOperation::Add,
            },
        };
        if let Some(fragment) = descriptor.fragment.as_mut() {
            for target in fragment.targets.iter_mut().flatten() {
                target.blend = Some(blend);
            }
        }
        if let Some(depth) = descriptor.depth_stencil.as_mut() {
            depth.depth_write_enabled = Some(false);
        }
        Ok(())
    }
}

/// How an effect shader draws: its blend, and its texture's frames when it
/// is an animated map.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Look {
    pub blend: EffectBlend,
    pub strip: Option<FrameStrip>,
}

pub(crate) struct ShaderMeshes {
    shaders: BTreeMap<String, (Entity, QuadList, Look)>,
    empty: std::collections::BTreeSet<String>,
}

impl ShaderMeshes {
    fn new(shaders: BTreeMap<String, (Entity, QuadList, Look)>) -> ShaderMeshes {
        ShaderMeshes {
            empty: shaders.keys().cloned().collect(),
            shaders,
        }
    }

    /// A mesh and an unlit material per shader of `blends`, with its
    /// texture from `textures` (by name); they outlive the scenes.
    pub(crate) fn spawn(
        commands: &mut Commands,
        (blends, textures): (&BTreeMap<String, EffectBlend>, &BTreeMap<String, TextureIr>),
        images: &mut Assets<Image>,
        (meshes, buffers, materials): SprayAssets,
    ) -> ShaderMeshes {
        let mut shaders = BTreeMap::new();
        for (name, &blend) in blends {
            let strip = textures.get(name).and_then(|texture| texture.facts.strip);
            let texture = textures
                .get(name)
                .map(|texture| images.add(kjk_game::scene::image(texture)));
            let made = material(blend, texture, [1.0; 3]);
            let list = QuadList::new(made, true, (&mut *meshes, &mut *buffers, &mut *materials));
            let (mesh, material) = list.drawn();
            let entity = commands
                .spawn((
                    Mesh3d(mesh),
                    MeshMaterial3d(material),
                    Transform::IDENTITY,
                    Visibility::Hidden,
                    Aabb::default(),
                    NoAutoAabb,
                    kjk_game::passes::DynamicLegacyBounds::Empty,
                ))
                .id();
            shaders.insert(name.clone(), (entity, list, Look { blend, strip }));
        }
        ShaderMeshes::new(shaders)
    }

    /// The blend of a shader (lower-case), if it has a mesh.
    pub(crate) fn blend(&self, shader: &str) -> Option<EffectBlend> {
        self.look(shader).map(|look| look.blend)
    }

    /// The look of a shader (lower-case), if it has a mesh.
    pub(crate) fn look(&self, shader: &str) -> Option<Look> {
        self.shaders.get(shader).map(|&(_, _, look)| look)
    }

    /// Each shader's mesh made of its batch. An alpha-blended batch that
    /// does not glow takes the room's light (`SpriteLight::light_quads`),
    /// and its material says whether it did (`OdysseyMaterial::room_lit`).
    /// Added and modulating batches are drawn as they are.
    pub(crate) fn fill(
        &mut self,
        mut batches: BTreeMap<String, Batch>,
        light: &mut SpriteLight<impl Fn(Vec3) -> Option<Vec3>>,
        assets: SprayAssets,
        vis: &mut Query<(
            &mut Visibility,
            &mut Aabb,
            &mut kjk_game::passes::DynamicLegacyBounds,
        )>,
    ) {
        let (meshes, buffers, materials) = assets;
        for (name, (entity, list, look)) in &mut self.shaders {
            let mut batch = batches.remove(name).unwrap_or_else(Batch::default);
            let empty = batch.is_empty();
            if empty && self.empty.contains(name) {
                continue;
            }
            let bounds = if empty {
                kjk_game::passes::DynamicLegacyBounds::Empty
            } else {
                kjk_game::passes::aabb_from_positions(&batch.positions).map_or(
                    kjk_game::passes::DynamicLegacyBounds::Unbounded,
                    kjk_game::passes::DynamicLegacyBounds::Box,
                )
            };
            let next_aabb = match bounds {
                kjk_game::passes::DynamicLegacyBounds::Box(aabb) => aabb,
                _ => Aabb::default(),
            };
            let next_vis = if empty {
                Visibility::Hidden
            } else {
                Visibility::Inherited
            };
            if let Ok((mut visibility, mut aabb, mut dyn_bounds)) = vis.get_mut(*entity) {
                visibility.set_if_neq(next_vis);
                aabb.set_if_neq(next_aabb);
                dyn_bounds.set_if_neq(bounds);
            }
            let material = list.drawn().1;
            if let Some(made) = materials.get(&material)
                && sprite_takes_light(look.blend, made.params.glow.x)
            {
                let ambient = made.params.world_ambient.truncate();
                let lit = light.light_quads(&batch.positions, &mut batch.colours, ambient);
                if (made.params.glow.z > 0.5) != lit
                    && let Some(mut made) = materials.get_mut(&material)
                {
                    made.room_lit(lit);
                }
            }
            let quads = Quads {
                positions: batch.positions,
                uvs: batch.uvs,
                colours: Some(batch.colours),
            };
            list.write(&quads, (&mut *meshes, &mut *buffers, &mut *materials));
            if empty {
                self.empty.insert(name.clone());
            } else {
                self.empty.remove(name);
            }
        }
    }

    /// Despawns every shader mesh entity owned by this collection.
    pub(crate) fn despawn(self, world: &mut World) {
        for (_, (entity, ..)) in self.shaders {
            if let Ok(entity) = world.get_entity_mut(entity) {
                entity.despawn();
            }
        }
    }
}

/// Removes the scene's `EffectMeshes` resource and despawns its entities.
pub(crate) fn uninstall(world: &mut World) {
    if let Some(meshes) = world.remove_resource::<EffectMeshes>() {
        meshes.shaders.despawn(world);
    }
}

/// The effects to draw and the meshes they are drawn into.
#[derive(Resource)]
pub struct EffectMeshes {
    effects: Effects,
    shaders: ShaderMeshes,
    refraction: Option<Handle<Mesh>>,
    /// The distortion's mesh holds nothing now.
    refraction_empty: bool,
}

/// Spawns a mesh per effect shader and the distortion's, and hands the
/// effects to `draw_effects`. `textures` are the scene's by name. The
/// meshes belong to the scene (`SceneEntity`): the next scene despawns them,
/// and a scene without effects leaves none to draw.
pub fn spawn(
    commands: &mut Commands,
    effects: &Effects,
    (textures, irs): (
        &BTreeMap<String, Handle<Image>>,
        &BTreeMap<String, TextureIr>,
    ),
    (meshes, buffers, materials): SprayAssets,
    refractions: &mut Assets<RefractionMaterial>,
    ambient: [f32; 3],
) {
    if effects.items.is_empty() {
        commands.remove_resource::<EffectMeshes>();
        return;
    }
    let mut shaders = BTreeMap::new();
    for (name, &blend) in &effects.blends {
        let texture = textures.get(name.as_str()).cloned();
        let made = material(blend, texture, ambient);
        let list = QuadList::new(made, true, (&mut *meshes, &mut *buffers, &mut *materials));
        let (mesh, material) = list.drawn();
        let entity = commands
            .spawn((
                Mesh3d(mesh),
                MeshMaterial3d(material),
                Transform::IDENTITY,
                Visibility::Hidden,
                Aabb::default(),
                NoAutoAabb,
                kjk_game::passes::DynamicLegacyBounds::Empty,
                SceneEntity,
                LaidOutEffect,
            ))
            .id();
        let strip = irs.get(name).and_then(|texture| texture.facts.strip);
        shaders.insert(name.clone(), (entity, list, Look { blend, strip }));
    }
    let refraction = effects.refraction_model.as_ref().map(|_| {
        let mesh = meshes.add(Batch::default().into_mesh());
        commands.spawn((
            Mesh3d(mesh.clone()),
            MeshMaterial3d(refractions.add(RefractionMaterial::default())),
            game_render::warmup::WarmupMesh(&["refraction"]),
            Transform::IDENTITY,
            NoFrustumCulling,
            SceneEntity,
            LaidOutEffect,
        ));
        mesh
    });
    commands.insert_resource(EffectMeshes {
        effects: effects.clone(),
        shaders: ShaderMeshes::new(shaders),
        refraction,
        refraction_empty: true,
    });
}

/// An effect shader's material: its texture, unlit, blended as its first
/// stage says.
pub(crate) fn material(
    blend: EffectBlend,
    texture: Option<Handle<Image>>,
    ambient: [f32; 3],
) -> OdysseyMaterial {
    let surface = match blend {
        EffectBlend::Add => Surface::AddOne,
        EffectBlend::Alpha => Surface::BlendVertex,
        EffectBlend::Modulate => Surface::Modulate,
    };
    OdysseyMaterial::new(
        Vec4::ONE,
        texture,
        None,
        None,
        surface,
        &Lighting {
            self_illum: [0.0; 3],
            ambient: [1.0; 3],
            diffuse: [1.0; 3],
            alpha: 1.0,
            is_static: false,
            is_room: true,
            room_flat: false,
            fogged: false,
        },
        &AreaLight::ambient(ambient),
    )
}

/// A primitive at `now` (client frames `frame` ms apart) into its shader's
/// batch, drawn as the renderer draws its kind: a sprite facing the view, a
/// line or lightning square to the eye's line of sight. An animated map
/// shows its frame of the moment, timed from the primitive's start when
/// it says so (`setShaderTime`), else from the clock's.
pub(crate) fn primitive(
    batch: &mut Batch,
    spawned: &fx::Spawned,
    look: Look,
    (now, frame): (f32, f32),
    rng: &mut Rng,
    eye: &Eye,
    to_bevy: impl Fn(Vec3) -> Vec3 + Copy,
) {
    let from = batch.uvs.len();
    draw_primitive(batch, spawned, look.blend, (now, frame), rng, eye, to_bevy);
    if let Some(strip) = look.strip {
        let since = if spawned.flags.contains(fx::Flags::SET_SHADER_TIME) {
            now - spawned.start_ms
        } else {
            now
        };
        batch.show_frame(from, strip.frame(since / 1000.0), strip.frames);
    }
}

fn draw_primitive(
    batch: &mut Batch,
    spawned: &fx::Spawned,
    blend: EffectBlend,
    (now, frame): (f32, f32),
    rng: &mut Rng,
    eye: &Eye,
    to_bevy: impl Fn(Vec3) -> Vec3 + Copy,
) {
    let shown = spawned.shown(now, frame, rng);
    let colour = vertex_colour(shown.rgba, blend);
    match spawned.kind {
        Kind::Particle => batch.quad(
            fx::sprite(shown.origin, shown.radius, shown.rotation, eye.left, eye.up),
            colour,
            to_bevy,
        ),
        Kind::Line => batch.strip(fx::line(spawned, shown.radius, eye.eye), colour, to_bevy),
        Kind::Electricity => {
            for strip in fx::bolt(spawned, shown.radius, now, eye.eye, rng) {
                batch.strip(strip, colour, to_bevy);
            }
        }
        Kind::OrientedParticle => batch.quad(fx::oriented(spawned, &shown), colour, to_bevy),
        Kind::Tail => batch.strip(
            fx::tail(spawned, &shown, (now, frame), eye.eye),
            colour,
            to_bevy,
        ),
        Kind::Cylinder => {
            for quad in fx::cylinder(spawned, &shown, eye.eye) {
                batch.quad(quad, colour, to_bevy);
            }
        }
        // Heard or played by their caller (`combat_fx`), or laid as marks.
        Kind::Sound | Kind::Runner | Kind::Decal => {}
    }
}

/// The view as the effects need it, in game-space units.
pub(crate) struct View {
    eye: Vec3,
    forward: Vec3,
    left: Vec3,
    up: Vec3,
    /// Horizontal and vertical fields of view (degrees) and the target's
    /// size in pixels.
    fov: (f32, f32),
    size: (f32, f32),
}

impl View {
    /// The view of a scene camera.
    pub(crate) fn of(camera: &GlobalTransform, projection: &Projection, info: &Camera) -> View {
        Self::of_with_origin(camera, projection, info, None)
    }

    /// The view of a scene camera placed in shifted Bevy space (`origin`).
    pub(crate) fn of_with_origin(
        camera: &GlobalTransform,
        projection: &Projection,
        info: &Camera,
        origin: Option<&kjk_game::scene::RenderOrigin>,
    ) -> View {
        let to_game = kjk_game::scene::game_to_bevy().inverse();
        let (fov_y, aspect) = match projection {
            Projection::Perspective(p) => (p.fov, p.aspect_ratio),
            _ => (60f32.to_radians(), 1.0),
        };
        let size = info
            .physical_viewport_size()
            .map_or((640.0, 480.0), |s| (s.x as f32, s.y as f32));
        let Eye { eye, left, up } = kjk_game::scene_camera::eye_of_with_origin(camera, origin);
        View {
            eye,
            forward: to_game * camera.forward().as_vec3(),
            left,
            up,
            fov: (
                (2.0 * ((fov_y / 2.0).tan() * aspect).atan()).to_degrees(),
                fov_y.to_degrees(),
            ),
            size,
        }
    }

    pub(crate) fn eye(&self) -> Eye {
        Eye {
            eye: self.eye,
            left: self.left,
            up: self.up,
        }
    }
}

/// A puff: a sprite facing the view that drifts along the view's left at
/// `speed` (units a second) from `origin` (units), turned by `rotation`
/// (degrees), growing from 8 units to `radius` + 8 and darkening to
/// nothing between `start_ms` and `end_ms`.
pub(crate) struct Puff {
    pub start_ms: f32,
    pub end_ms: f32,
    pub origin: [f32; 3],
    pub speed: f32,
    pub radius: f32,
    pub rotation: f32,
    pub colour: [u8; 3],
}

impl Puff {
    /// Its quad at `now` into `batch`, coloured for `blend`.
    pub(crate) fn draw(
        &self,
        batch: &mut Batch,
        (blend, now): (EffectBlend, f32),
        view: &View,
        to_bevy: impl Fn(Vec3) -> Vec3,
    ) {
        // The share of its life still to come.
        let share = (self.end_ms - now) / (self.end_ms - self.start_ms).max(1.0);
        let [r, g, b] = self.colour.map(|byte| (f32::from(byte) * share) as u8);
        let drift = self.speed * (now - self.start_ms) / 1000.0;
        let place = Vec3::from_array(self.origin) + view.left * drift;
        let size = self.radius * (1.0 - share) + 8.0;
        batch.quad(
            fx::sprite(place, size, self.rotation, view.left, view.up),
            vertex_colour([r, g, b, 0], blend),
            to_bevy,
        );
    }
}

#[allow(clippy::too_many_arguments, clippy::type_complexity)]
fn draw_effects(
    time: Res<Time>,
    held: Res<AnimationTime>,
    drawn: Option<ResMut<EffectMeshes>>,
    cameras: Query<(&GlobalTransform, &Projection, &Camera), kjk_game::lifecycle_view::SceneCamera>,
    origin: Option<Res<kjk_game::scene::RenderOrigin>>,
    mut stores: SprayStores,
    room_light: ParticleLight,
    mut shader_vis: Query<(
        &mut Visibility,
        &mut Aabb,
        &mut kjk_game::passes::DynamicLegacyBounds,
    )>,
) {
    let Some(mut drawn) = drawn else { return };
    let Ok((camera, projection, camera_info)) = cameras.single() else {
        return;
    };
    let drawn = &mut *drawn;
    let effects = &drawn.effects;
    let seconds = kjk_game::scene::animation_seconds(&time, &held);
    let at = kjk_game::scene::within(seconds, effects.period_ms / 1000.0) * 1000.0;
    // The client frame showing: the last one by now.
    let frame = effects.frame_ms.max(1.0);
    let now = effects.frame_origin_ms + ((at - effects.frame_origin_ms) / frame).floor() * frame;
    let origin_ref = origin.as_deref();
    let to_bevy = |p: Vec3| kjk_game::scene::to_bevy_world(p * UNIT, origin_ref);
    let view = View::of_with_origin(camera, projection, camera_info, origin_ref);
    let mut batches: BTreeMap<String, Batch> = BTreeMap::new();
    let mut refraction = Batch::default();
    let mut refraction_indices: Vec<u32> = Vec::new();
    let frame_index = (now / frame).round() as i32;
    for (index, item) in effects.items.iter().enumerate() {
        // The game's generator for this frame and effect.
        let mut rng = Rng(frame_index.wrapping_mul(7919) ^ (index as i32).wrapping_mul(104_729));
        match item {
            Effect::Fx(spawned) if spawned.alive(now) => {
                let Some(look) = drawn.shaders.look(&spawned.shader.to_ascii_lowercase()) else {
                    continue;
                };
                let batch = batches
                    .entry(spawned.shader.to_ascii_lowercase())
                    .or_default();
                primitive(
                    batch,
                    spawned,
                    look,
                    (now, frame),
                    &mut rng,
                    &view.eye(),
                    to_bevy,
                );
            }
            Effect::Puff {
                start_ms,
                end_ms,
                origin,
                speed,
                radius,
                rotation,
                colour,
                shader,
            } if now >= *start_ms && now <= *end_ms => {
                let Some(blend) = drawn.shaders.blend(&shader.to_ascii_lowercase()) else {
                    continue;
                };
                let puff = Puff {
                    start_ms: *start_ms,
                    end_ms: *end_ms,
                    origin: *origin,
                    speed: *speed,
                    radius: *radius,
                    rotation: *rotation,
                    colour: *colour,
                };
                let batch = batches.entry(shader.to_ascii_lowercase()).or_default();
                puff.draw(batch, (blend, now), &view, to_bevy);
            }
            Effect::Refraction {
                start_ms,
                end_ms,
                pull,
                path,
            } if now >= *start_ms && now < *end_ms => {
                if let Some(model) = &effects.refraction_model {
                    distort(
                        model,
                        (*start_ms, *pull, path),
                        now,
                        &view,
                        &mut refraction,
                        &mut refraction_indices,
                        to_bevy,
                    );
                }
            }
            _ => {}
        }
    }
    drawn.shaders.fill(
        batches,
        &mut room_light.sprites(),
        stores.assets(),
        &mut shader_vis,
    );
    let (meshes, ..) = stores.assets();
    let empty = refraction_indices.is_empty();
    if let Some(mesh) = &drawn.refraction
        && !(empty && drawn.refraction_empty)
    {
        if let Some(mut handle) = meshes.get_mut(mesh) {
            *handle = refraction.into_triangles(refraction_indices);
        }
        drawn.refraction_empty = empty;
    }
}

/// A shader's vertex colour from the effect's colour bytes: additive art
/// ignores alpha (it fades by darkening), alpha-blended art fades by it.
pub(crate) fn vertex_colour(rgba: [u8; 4], blend: EffectBlend) -> [f32; 4] {
    let [r, g, b, a] = rgba.map(|v| f32::from(v) / 255.0);
    match blend {
        EffectBlend::Add => [r, g, b, 1.0],
        EffectBlend::Alpha => [r, g, b, a],
        EffectBlend::Modulate => [1.0; 4],
    }
}

/// The sine of `turns` (a fraction of a turn) as JA's renderer reads it:
/// from a table of 1024 entries a turn, the fraction cut down to its entry
/// and wrapped into the table by a bit mask (NaN reads the first entry).
fn table_sin(turns: f32) -> f32 {
    let index = ((turns * 1024.0) as i32) & 1023;
    (index as f32 * std::f32::consts::TAU / 1024.0).sin()
}

/// One frame at `now` of a push's or pull's distortion cast at `start_ms`:
/// the refraction `model` at the hand (the latest place of `path` by now),
/// facing away from the eye, scaled (a pull grows, a push shrinks, held at
/// full size for its first third) and fading, showing through its texture
/// coordinates a square of the screen round the hand, those coordinates
/// turning 15° a second backward and rippling. Its vertices go to `batch`,
/// its triangles to `indices`.
pub(crate) fn distort(
    model: &kjk_game::viewer::EffectModel,
    (start_ms, pull, path): (f32, bool, &[(f32, [f32; 3])]),
    now: f32,
    view: &View,
    batch: &mut Batch,
    indices: &mut Vec<u32>,
    to_bevy: impl Fn(Vec3) -> Vec3,
) {
    let left = start_ms + 500.0 - now;
    let grown = if pull {
        (500.0 - left) * 0.003
    } else {
        left * 0.003
    };
    let scale = grown.clamp(0.2, 1.0);
    let alpha = (left * 0.488).clamp(10.0, 244.0).trunc() / 255.0;

    let Some(&(_, origin)) = path.iter().rfind(|(ms, _)| *ms <= now).or(path.first()) else {
        return;
    };
    let origin = Vec3::from_array(origin);
    let away = origin - view.eye;
    let distance = away.length();
    if distance <= 0.1 {
        return;
    }
    // Facing away from the eye, rolled half a turn.
    let forward = away / distance;
    let yaw = forward.y.atan2(forward.x);
    let flat_left = Vec3::new(-yaw.sin(), yaw.cos(), 0.0);
    let pitch_up = forward.cross(flat_left).normalize_or(Vec3::Z);
    let axes = [forward * scale, -flat_left * scale, -pitch_up * scale];

    // Where the hand shows on the screen. JA's renderer takes the view's
    // left for its right, so its screen comes out mirrored; the corner is
    // mirrored back.
    let x = away.dot(view.left);
    let y = away.dot(view.up);
    let z = away.dot(view.forward);
    if z < 0.01 {
        return;
    }
    let (width, height) = view.size;
    let (cx, cy) = (width / 2.0, height / 2.0);
    let sx = cx + cx / z * (90.0 / view.fov.0) * x;
    let sy = cy - cy / z * (90.0 / view.fov.1) * y;
    let square = if distance < 128.0 {
        256.0
    } else if distance < 256.0 {
        128.0
    } else if distance < 512.0 {
        64.0
    } else {
        32.0
    };
    let corner = |size: f32, at: f32| {
        (size - at.trunc() - square / 2.0).clamp(0.0, (size - square).max(0.0))
    };
    let (corner_x, corner_y) = (corner(width, sx), corner(height, sy));

    // The texture's turn and ripple, timed from the cast.
    let seconds = (now - start_ms) / 1000.0;
    let index = (-15.0 * seconds * (1024.0 / 360.0)) as i32;
    let sin = table_sin(index as f32 / 1024.0);
    let cos = table_sin(index.wrapping_add(256) as f32 / 1024.0);
    let wave = seconds * 2.0;

    let (positions, uvs, faces) = model;
    let base = batch.positions.len() as u32;
    for (p, &[s, t]) in positions.iter().zip(uvs) {
        let s1 = s * cos + t * -sin + (0.5 - 0.5 * cos + 0.5 * sin);
        let t1 = s * sin + t * cos + (0.5 - 0.5 * sin - 0.5 * cos);
        let s2 = s1 + table_sin((p[0] + p[2]) / 128.0 * 0.125 + wave) * 0.03;
        let t2 = t1 + table_sin(p[1] / 128.0 * 0.125 + wave) * 0.03;
        // On the screen's copy, which GL lays bottom-up.
        let u = (corner_x + s2 * square) / width;
        let v = 1.0 - (corner_y + t2 * square) / height;
        let world = origin + axes[0] * p[0] + axes[1] * p[1] + axes[2] * p[2];
        batch.positions.push(to_bevy(world).to_array());
        batch.uvs.push([u, v]);
        batch.colours.push([1.0, 1.0, 1.0, alpha]);
    }
    for face in faces {
        indices.extend(face.map(|i| i + base));
    }
}

/// The refraction materials, counted in the dump's `assets` (`scene_view::add_asset_count`).
fn count_refractions(
    materials: Res<Assets<RefractionMaterial>>,
    facts: Option<ResMut<console::DumpFacts>>,
) {
    let Some(mut facts) = facts.filter(|facts| facts.wanted()) else {
        return;
    };
    kjk_game::scene_view::add_asset_count(&mut facts, "refraction_materials", materials.len());
}

/// Gives a warm-up stand-in of the pairs `refraction` its material.
fn refraction_stand_in(_words: &[&str], entity: Entity, world: &mut World) {
    let material = world
        .resource_mut::<Assets<RefractionMaterial>>()
        .add(RefractionMaterial::default());
    world.entity_mut(entity).insert(MeshMaterial3d(material));
}
