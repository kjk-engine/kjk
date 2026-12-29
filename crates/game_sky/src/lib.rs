//! The calculated sky (`docs/SKY.md`): drawn under Enhanced lighting in an
//! area whose sky file asks for it (`draw = "calculated"`), in place of the
//! sky rooms the file names. Classic lighting keeps KOTOR's sky.
//!
//! The air is worked out into small tables (`tables`), which are made again
//! only when the air, a sun or a colour of the file has changed. A box around
//! the eye then reads the last table once for each pixel that nothing else
//! covers, and draws the suns' discs and the bodies that are only seen on it
//! (`sky_dome.wesl`).
//!
//! The box writes no depth, so every other pass sees an empty sky there.

use bevy::asset::{RenderAssetUsages, uuid_handle};
use bevy::camera::visibility::NoFrustumCulling;
use bevy::image::{ImageAddressMode, ImageFilterMode, ImageSampler, ImageSamplerDescriptor};
use bevy::light::{NotShadowCaster, NotShadowReceiver};
use bevy::mesh::MeshVertexBufferLayoutRef;
use bevy::pbr::{MaterialPipeline, MaterialPipelineKey};
use bevy::prelude::*;
use bevy::render::render_resource::{
    AsBindGroup, Extent3d, RenderPipelineDescriptor, ShaderType, SpecializedMeshPipelineError,
    TextureDimension, TextureFormat, TextureUsages,
};
use bevy::render::storage::ShaderBuffer;
use bevy::shader::ShaderRef;
use kjk_game::lifecycle_view::SceneCamera;
use kjk_game::rolloff::{LightingMode, linear_main_active};
use kjk_game::scene::{Culling, RoomOf, RoomsCulled, PrimaryScene};
use kjk_game::sky_file::Sky;
use kjk_game::sky_now::{Reader, SkyNow, SkySet, Suns};

mod clouds;
mod faces;
mod surface;
#[cfg(feature = "probes")]
mod table_probe;
mod tables;
mod traffic;

pub const SHADERS: &[kjk_game::shader_checks::SystemShader] = &[
    kjk_game::system_shader!("sky_air.wesl"),
    kjk_game::system_shader!("sky_tables.wesl"),
    kjk_game::system_shader!("sky_dome.wesl", clamped = ["bodies["]),
    kjk_game::system_shader!("sky_ship.wesl", clamped = ["ships["]),
    kjk_game::system_shader!("sky_trail.wesl", clamped = ["points["]),
    kjk_game::system_shader!("sky_clouds.wesl"),
    kjk_game::system_shader!("sky_cloud_make.wesl"),
];

/// The place of the shader that makes the clouds in `SHADERS`.
const CLOUD_MAKE: usize = 6;

pub const SYSTEM: kjk_game::systems::SystemCrate = kjk_game::systems::SystemCrate {
    name: "sky",
    plugin: |app| {
        app.add_plugins(SkyPlugin);
    },
    shaders: SHADERS,
    area_builders: &[],
    vertex_attributes: &[("ship", traffic::SHIP)],
    probes: PROBES,
};

#[cfg(feature = "probes")]
const PROBES: &[kjk_game::systems::ProbeGroup] = &[("sky tables", table_probe::probes)];
#[cfg(not(feature = "probes"))]
const PROBES: &[kjk_game::systems::ProbeGroup] = &[];

/// The table that the box reads: the sky's light by its way.
const SKY_TABLE: Handle<Image> = uuid_handle!("6b0c2c1e-0f5e-4b7a-9d53-1c8e2f4a7d10");
/// Its size: all around, and from straight down to straight up.
const SKY_TABLE_SIZE: UVec2 = UVec2::new(256, 192);

struct SkyPlugin;

impl Plugin for SkyPlugin {
    fn build(&self, app: &mut App) {
        game_render::extract_gates::gate_material::<DomeMaterial>(app);
        let _ = app
            .world_mut()
            .resource_mut::<Assets<Image>>()
            .insert(&SKY_TABLE, sky_table());
        game_render::warmup::register_stand_ins(app, WARMUP_KIND, 0, stand_in);
        game_render::warmup::register_stand_ins(app, WARMUP_CLOUDS, 0, clouds_stand_in);
        app.add_plugins(MaterialPlugin::<DomeMaterial>::default())
            .add_systems(
                Update,
                (
                    follow
                        .after(SkySet)
                        .before(kjk_game::pipelines::WarmupStart),
                    hide_rooms.after(follow).after(RoomsCulled),
                ),
            );
        faces::add(app);
        tables::add(app);
        clouds::add(app);
        traffic::add(app);
    }
}

fn sky_table() -> Image {
    let mut image = Image::new_uninit(
        Extent3d {
            width: SKY_TABLE_SIZE.x,
            height: SKY_TABLE_SIZE.y,
            depth_or_array_layers: 1,
        },
        TextureDimension::D2,
        TextureFormat::Rgba16Float,
        RenderAssetUsages::RENDER_WORLD,
    );
    image.texture_descriptor.usage =
        TextureUsages::TEXTURE_BINDING | TextureUsages::STORAGE_BINDING;
    image.sampler = ImageSampler::Descriptor(ImageSamplerDescriptor {
        address_mode_u: ImageAddressMode::Repeat,
        address_mode_v: ImageAddressMode::ClampToEdge,
        mag_filter: ImageFilterMode::Linear,
        min_filter: ImageFilterMode::Linear,
        ..default()
    });
    image
}

/// The numbers of the box's shader (`Dome` in `sky_dome.wesl`).
#[derive(Clone, Copy, Debug, Default, PartialEq, ShaderType)]
struct DomeParams {
    way1: Vec4,
    way2: Vec4,
    disc1: Vec4,
    disc2: Vec4,
    glare1: Vec4,
    glare2: Vec4,
    more: Vec4,
    stars: Vec4,
}

/// A body that is only seen (`Body` in `sky_dome.wesl`).
#[derive(Clone, Copy, Debug, Default, PartialEq, ShaderType)]
struct BodyNow {
    /// The way toward it, w half its width (radians). 0 draws none.
    way: Vec4,
    /// Its light where it is lit squarely, w the share its dark side shows.
    light: Vec4,
    /// The way toward what lights it, w how evenly its lit side shines.
    lit: Vec4,
    /// The way to the right on its face, w the layer of its face.
    right: Vec4,
    /// The light of its dark plains, against `light`.
    plain: Vec4,
}

#[derive(Asset, TypePath, AsBindGroup, Clone, Debug)]
#[bind_group_data(DomeKey)]
struct DomeMaterial {
    /// Whether its shader draws clouds. A stand-in has none of their pictures.
    clouded: bool,
    #[uniform(0)]
    params: DomeParams,
    #[texture(1)]
    #[sampler(2)]
    table: Handle<Image>,
    #[storage(3, read_only, visibility(fragment))]
    bodies: Handle<ShaderBuffer>,
    #[texture(4, dimension = "2d_array")]
    #[sampler(5)]
    faces: Handle<Image>,
    #[texture(6, dimension = "2d_array")]
    #[sampler(7)]
    cloud_lights: Option<Handle<Image>>,
    #[texture(8, dimension = "2d_array")]
    cloud_mores: Option<Handle<Image>>,
    #[texture(9, dimension = "2d_array")]
    cloud_near: Option<Handle<Image>>,
    #[texture(10)]
    #[sampler(11)]
    thin: Option<Handle<Image>>,
    #[texture(12, filterable = false)]
    cloud_now: Option<Handle<Image>>,
}

impl DomeMaterial {
    /// Takes the clouds' pictures, or lets them go.
    fn with_clouds(mut self, on: bool) -> DomeMaterial {
        let picture = |handle: Handle<Image>| on.then_some(handle);
        self.clouded = on;
        self.cloud_lights = picture(clouds::LIGHTS);
        self.cloud_mores = picture(clouds::MORES);
        self.cloud_near = picture(clouds::NEAR);
        self.thin = picture(clouds::THIN);
        self.cloud_now = picture(clouds::NOW);
        self
    }
}

/// Whether the shader draws clouds.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
struct DomeKey {
    clouds: bool,
}

impl From<&DomeMaterial> for DomeKey {
    fn from(material: &DomeMaterial) -> DomeKey {
        DomeKey {
            clouds: material.clouded,
        }
    }
}

/// What the warm-up calls the calculated sky's mesh.
const WARMUP_KIND: &str = "sky_dome";
/// The same with clouds.
const WARMUP_CLOUDS: &str = "sky_dome_clouds";

/// The kinds of the box without and with clouds.
fn warmup_kinds(clouds: bool) -> game_render::warmup::WarmupMesh {
    game_render::warmup::WarmupMesh(if clouds {
        &[WARMUP_CLOUDS]
    } else {
        &[WARMUP_KIND]
    })
}

fn stand_in(_words: &[&str], entity: Entity, world: &mut World) {
    put_stand_in(entity, world, false);
}

fn clouds_stand_in(_words: &[&str], entity: Entity, world: &mut World) {
    put_stand_in(entity, world, true);
}

fn put_stand_in(entity: Entity, world: &mut World, clouds: bool) {
    let bodies = world
        .resource_mut::<Assets<ShaderBuffer>>()
        .add(kjk_game::shader_data::buffer_of(&vec![BodyNow::default()]));
    let material = world
        .resource_mut::<Assets<DomeMaterial>>()
        .add(DomeMaterial {
            clouded: clouds,
            params: DomeParams::default(),
            table: SKY_TABLE,
            bodies,
            faces: faces::BLANK,
            cloud_lights: None,
            cloud_mores: None,
            cloud_near: None,
            thin: None,
            cloud_now: None,
        });
    world.entity_mut(entity).insert(MeshMaterial3d(material));
}

impl Material for DomeMaterial {
    fn vertex_shader() -> ShaderRef {
        ShaderRef::Handle(SHADERS[2].handle())
    }

    fn fragment_shader() -> ShaderRef {
        ShaderRef::Handle(SHADERS[2].handle())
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
        key: MaterialPipelineKey<Self>,
    ) -> Result<(), SpecializedMeshPipelineError> {
        descriptor.vertex.buffers = vec![
            layout
                .0
                .get_layout(&[Mesh::ATTRIBUTE_POSITION.at_shader_location(0)])?,
        ];
        descriptor.primitive.cull_mode = None;
        if let Some(depth) = descriptor.depth_stencil.as_mut() {
            depth.depth_write_enabled = Some(false);
        }
        if key.bind_group_data.clouds
            && let Some(fragment) = descriptor.fragment.as_mut()
        {
            fragment.shader_defs.push("SKY_CLOUDS".into());
        }
        Ok(())
    }
}

/// The box around the eye.
#[derive(Component)]
struct Dome;

/// Half the box's side in metres. Everything of an area is nearer.
const BOX_M: f32 = 50_000.0;

/// The numbers of the box's shader for `sky` with its suns at `suns`.
fn dome_params(sky: &Sky, suns: &Suns, linear: bool) -> DomeParams {
    let part = |index: usize, sun: Option<kjk_game::sky_now::Sun>| {
        let (Some(sun), Some(light)) = (sun, sky.lights.get(index)) else {
            return (Vec4::ZERO, Vec4::ZERO, Vec4::ONE, 0.0);
        };
        let half = (0.5 * light.size_deg as f32).to_radians();
        (
            sun.way.extend(half.cos()),
            light.disc(sun.colour).extend(0.0),
            Vec4::new(
                light.halo as f32,
                (light.halo_widths as f32 * 2.0 * half).max(1e-5),
                light.glow as f32,
                (light.glow_widths as f32 * 2.0 * half).max(1e-5),
            ),
            half,
        )
    };
    let (way1, disc1, glare1, half1) = part(0, suns.first);
    let (way2, disc2, glare2, half2) = part(1, suns.second);
    let moon = |index: usize| f32::from(sky.lights.get(index).is_some_and(|light| light.moon));
    let stars = &sky.stars;
    DomeParams {
        way1,
        way2,
        disc1,
        disc2,
        glare1,
        glare2,
        more: Vec4::new(
            half1,
            half2,
            if linear { 1.0 } else { 0.0 },
            moon(0) + 2.0 * moon(1),
        ),
        stars: Vec4::new(
            stars.brightness as f32,
            stars.amount as f32,
            stars.band as f32,
            (stars.from_deg as f32).to_radians().sin(),
        ),
    }
}

/// How evenly the lit side of a moon shines when its light comes from
/// `phase` degrees beside the eye: 1 for a full moon, less toward a crescent
/// (McEwen 1996, fitted to the Earth's moon).
fn evenness(phase: f32) -> f32 {
    let fitted = 1.0 + phase * (-0.019 + phase * (2.42e-4 - phase * 1.46e-6));
    fitted.clamp(0.0, 1.0)
}

/// The bodies of `sky` as the box's shader takes them. A buffer cannot be
/// empty, so a sky without any has one that is not drawn.
fn bodies_now(sky: &Sky, suns: &Suns) -> Vec<BodyNow> {
    let sun = (suns.first)
        .filter(|_| sky.lights.first().is_some_and(|light| !light.moon))
        .map(|sun| sun.way);
    let mut bodies: Vec<BodyNow> = (sky.bodies.iter().enumerate())
        .map(|(layer, body)| {
            let (way, lit) = (body.way(), body.light_way(sun));
            let right = way.cross(Vec3::Y).try_normalize().unwrap_or(Vec3::X);
            BodyNow {
                way: way.extend((0.5 * body.size_deg as f32).to_radians()),
                light: body.linear().extend(body.dark_side as f32),
                lit: lit.extend(evenness(lit.angle_between(-way).to_degrees())),
                right: right.extend(layer as f32),
                plain: body.plains_linear().extend(0.0),
            }
        })
        .collect();
    if bodies.is_empty() {
        bodies.push(BodyNow::default());
    }
    bodies
}

/// Puts the box up while the shown area draws a calculated sky, and hands the
/// air and the suns now to the tables and to the box.
#[allow(clippy::too_many_arguments)]
fn follow(
    now: Res<SkyNow>,
    lighting: Option<Res<LightingMode>>,
    cameras: Query<&Msaa, SceneCamera>,
    domes: Query<(Entity, &MeshMaterial3d<DomeMaterial>), With<Dome>>,
    mut wanted: ResMut<tables::Wanted>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<DomeMaterial>>,
    mut buffers: ResMut<Assets<ShaderBuffer>>,
    faces: Res<faces::Faces>,
    mut clouds: clouds::Follow,
    mut shown: Local<Vec<BodyNow>>,
    mut commands: Commands,
) {
    let sky = now
        .calculated()
        .filter(|_| lighting.as_ref().is_some_and(|mode| mode.enhanced()));
    let Some(sky) = sky else {
        for (dome, _) in &domes {
            commands.entity(dome).despawn();
        }
        wanted.set_if_neq(tables::Wanted(None));
        clouds.show(None);
        return;
    };
    let suns = now.suns(Reader::Sky);
    wanted.set_if_neq(tables::Wanted(Some(tables::Air::of(sky, &suns))));
    let clouded = clouds.show(Some((sky, &suns)));
    let params = dome_params(
        sky,
        &suns,
        linear_main_active(lighting.as_deref(), &cameras),
    );
    let bodies = bodies_now(sky, &suns);
    if let Some((dome, material)) = domes.iter().next() {
        if (materials.get(&material.0)).is_some_and(|material| material.clouded != clouded)
            && let Some(mut material) = materials.get_mut(&material.0)
        {
            *material = material.clone().with_clouds(clouded);
            commands.entity(dome).insert(warmup_kinds(clouded));
        }
        // Another number of bodies needs another buffer, so each change makes one.
        if *shown != bodies
            && let Some(mut material) = materials.get_mut(&material.0)
        {
            material.bodies = buffers.add(kjk_game::shader_data::buffer_of(&bodies));
            *shown = bodies;
        }
        if (materials.get(&material.0))
            .is_some_and(|material| material.params != params || material.faces != faces.0)
            && let Some(mut material) = materials.get_mut(&material.0)
        {
            material.params = params;
            material.faces = faces.0.clone();
        }
        return;
    }
    let buffer = buffers.add(kjk_game::shader_data::buffer_of(&bodies));
    *shown = bodies;
    commands.spawn((
        Dome,
        Name::new("calculated sky"),
        warmup_kinds(clouded),
        Mesh3d(meshes.add(Cuboid::from_length(2.0 * BOX_M))),
        MeshMaterial3d(
            materials.add(
                DomeMaterial {
                    clouded,
                    params,
                    table: SKY_TABLE,
                    bodies: buffer,
                    faces: faces.0.clone(),
                    cloud_lights: None,
                    cloud_mores: None,
                    cloud_near: None,
                    thin: None,
                    cloud_now: None,
                }
                .with_clouds(clouded),
            ),
        ),
        NoFrustumCulling,
        NotShadowCaster,
        NotShadowReceiver,
        Transform::IDENTITY,
        Visibility::Visible,
    ));
}

/// Hides the sky rooms that the calculated sky replaces.
fn hide_rooms(
    now: Res<SkyNow>,
    wanted: Res<tables::Wanted>,
    primary: PrimaryScene,
    mut culling: ResMut<Culling>,
    mut rooms: Query<(&RoomOf, &mut Visibility)>,
) {
    let mut hidden = std::collections::BTreeSet::new();
    if wanted.0.is_some()
        && let (Some(sky), Some(scene)) = (now.file(), primary.get())
    {
        hidden.extend(
            scene
                .rooms
                .iter()
                .enumerate()
                .filter_map(|(index, room)| {
                    sky.replaces
                        .iter()
                        .any(|name| room.name.eq_ignore_ascii_case(name))
                        .then_some(index)
                }),
        );
    }
    if culling.replaced != hidden {
        culling.bypass_change_detection().replaced = hidden;
    } else if culling.replaced.is_empty() {
        return;
    }
    for (room, mut visibility) in &mut rooms {
        let shown = culling.shows(room.0) && !culling.replaced.contains(&room.0);
        visibility.set_if_neq(if shown {
            Visibility::Inherited
        } else {
            Visibility::Hidden
        });
    }
}
