//! The remaster's falling rain (the look file's `[rain]`),
//! drawn on the GPU by `rain_fall.wesl`.
//!
//! The rain is one mesh of quads that the shader moves. Each quad is one
//! drop. The mesh only gives each quad its number. The vertex shader
//! places the drop in a box round the camera from its number and the time,
//! stretches it along the way it falls, and lights it. Nothing is written
//! to the GPU per frame.
//!
//! The drops come in three layers (`Layer`). The near layer has large, fast
//! drops within a few metres of the camera. The middle layer is the bulk of
//! the rain. The far layer is wide, faint streaks between 15 and 70 metres
//! away that read as a haze of rain.
//!
//! A drop is lit by the area's lights (`material::AREA_LIGHTS`), by the
//! lightning's flash, and by the look file's light cones (the floodlights).
//! Each light is weighed by how much a drop scatters forward: a drop
//! between the camera and a light shines, a drop lit from behind the camera
//! is faint. The area's lights fade faster with distance than they do on
//! surfaces, since their wide radii would light every drop in the plaza.
//!
//! A drop also takes the light of the surfaces near it (`RainLit`): the
//! frame drawn so far round it, where the surface it shows is close behind
//! it. Rain in front of a neon sign or a lit wall turns its colour; rain in
//! front of the sky or a far tower does not. A drop that no light reaches
//! keeps only the look file's ambient, so the rain is nearly invisible in
//! the dark. This follows Tatarchuk's ToyShop rain (2006), which lights
//! each streak from the lights and the scene round it.
//!
//! A drop shows only inside the look file's `rain_zone` boxes, and only
//! where the rain reaches (`rain::RainExposure`). The loader reads the
//! exposure over a grid that covers the zones (`rain::RainCover`), and the
//! shader reads that grid as a 3D texture.

use crate::shader_checks::load_internal_asset;
use bevy::asset::{RenderAssetUsages, uuid_handle};
use bevy::camera::primitives::Aabb;
use bevy::camera::visibility::NoFrustumCulling;
use bevy::image::ImageSampler;
use bevy::mesh::{Indices, MeshVertexBufferLayoutRef, PrimitiveTopology};
use bevy::pbr::{MaterialPipeline, MaterialPipelineKey};
use bevy::prelude::*;
use bevy::render::render_resource::{
    AsBindGroup, BlendComponent, BlendFactor, BlendOperation, BlendState, Extent3d,
    RenderPipelineDescriptor, ShaderType, SpecializedMeshPipelineError, TextureDimension,
    TextureFormat,
};
use bevy::render::storage::ShaderBuffer;
use bevy::shader::ShaderRef;

use crate::material::AREA_LIGHTS;
use crate::rain::RainExposure;

pub(crate) const SHADER: Handle<Shader> = uuid_handle!("4f1c8e27-9a3d-4b61-8d05-2e7a6c9b13f4");

/// How many `rain_zone` boxes and light cones the shader takes.
pub const MAX_ZONES: usize = 8;
pub const MAX_CONES: usize = 8;

/// One layer of drops: the box round the camera they fall in, how wide a
/// drop is, how bright, how long its streak is against the middle layer's,
/// and the distances it fades in and out over.
struct Layer {
    /// The box's width and depth, and its height (metres).
    across_m: f32,
    height_m: f32,
    width_m: f32,
    gain: f32,
    length: f32,
    /// The drop fades in from `fade_in.0` to `fade_in.1` metres from the
    /// camera, and out from `fade_out.0` to `fade_out.1`.
    fade_in: (f32, f32),
    fade_out: (f32, f32),
}

impl Layer {
    fn params(&self) -> [Vec4; 3] {
        [
            Vec4::new(self.across_m, self.height_m, self.width_m, self.gain),
            Vec4::new(self.length, self.fade_in.0, self.fade_in.1, 0.0),
            Vec4::new(self.fade_out.0, self.fade_out.1, 0.0, 0.0),
        ]
    }
}

/// What a scene's rain is made from, in Bevy space.
pub struct RainSetup {
    pub near_count: u32,
    pub count: u32,
    pub far_count: u32,
    /// The drops each layer has per unit of rain amount
    /// (`weather_air::rain_amount`): the counts above are these times the
    /// amount the look file is tuned for.
    pub per_amount: Vec3,
    /// The drops each layer keeps beyond its count, hidden until the rain
    /// grows past the look file's, up to a downpour.
    pub extra: UVec3,
    /// The middle layer's box: half its width, and its height (metres).
    pub radius: f32,
    pub height: f32,
    /// How fast a drop falls (metres a second), and the wind (Bevy space).
    pub speed: f32,
    pub wind: Vec3,
    /// How long a drop's streak lasts on the screen (seconds): its length
    /// is the way it falls in that time.
    pub streak_s: f32,
    pub width_m: f32,
    pub alpha: f32,
    pub tint: Vec3,
    pub ambient: Vec3,
    pub light_gain: f32,
    pub cone_gain: f32,
    /// How bright the far layer is against the middle one.
    pub haze: f32,
    pub lit: RainLit,
    pub zones: Vec<(Vec3, Vec3)>,
    /// Light cones: apex, unit way, length, the cone's half angle's
    /// cosine, colour.
    pub cones: Vec<(Vec3, Vec3, f32, f32, Vec3)>,
    /// The area's distance fog: where it starts and where it is whole, in
    /// metres. A far drop lit by the fog grid fades as much as a surface
    /// there. None leaves the drops unfogged.
    pub fog: Option<Vec2>,
}

/// How the drops take their light from what is round them (the look file's
/// `[rain]`). A drop takes the frame round it where the surface it shows is
/// close behind it, so rain shows under signs and lit walls and fades in the
/// dark between them.
#[derive(Clone, Copy, Debug)]
pub struct RainLit {
    /// How much of the frame round a drop it takes.
    pub surround: f32,
    /// How wide that round is, a share of the frame's height.
    pub reach: f32,
    /// The metres past which a surface behind a drop lights it less, as the
    /// square of its distance.
    pub behind_m: f32,
    /// The most light one tap of the frame gives, so a few small bright
    /// windows do not light the rain like a wall.
    pub cap: f32,
    /// The share of that light the near and far layers take.
    pub near_share: f32,
    pub far_share: f32,
    /// How much a surface facing up (a floor the drops fall toward) lights
    /// them against a wall.
    pub floor_share: f32,
    /// How sharply the area's lights fade with distance: a drop at a share
    /// `d` of a light's radius takes `(1 - d)` to this power more.
    pub light_falloff: f32,
    /// The near layer's brightness and its drops' width against the middle
    /// layer's.
    pub near_gain: f32,
    pub near_width: f32,
    /// How bright the fog grid's light in the air makes a drop
    /// (`air_light.rs`), against the area's lights' `light_gain`.
    pub grid_gain: f32,
    /// The share of the frame's light (`surround`) a drop keeps when the fog
    /// grid lights it.
    pub grid_surround: f32,
    /// Whether the drops take the fog grid's light in the air, where the
    /// grid runs (`[rain]`'s `light = "grid"`, the default), or only the
    /// frame drawn round each drop (`light = "screen"`).
    pub from_grid: bool,
}

impl Default for RainLit {
    fn default() -> Self {
        Self {
            surround: 30.0,
            reach: 0.03,
            behind_m: 15.0,
            cap: 1.0,
            near_share: 1.0,
            far_share: 0.1,
            floor_share: 0.0,
            light_falloff: 1.5,
            near_gain: 0.6,
            near_width: 1.2,
            grid_gain: 1.0,
            grid_surround: 0.0,
            from_grid: true,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, ShaderType)]
pub struct RainCone {
    /// xyz the apex, w the cone's length (metres).
    at_length: Vec4,
    /// xyz the way it shines, w the cosine of its half angle.
    way_cos: Vec4,
    colour: Vec4,
}

#[derive(Clone, Debug, Default, ShaderType)]
pub struct RainParams {
    /// Drops in the near, middle and far layers, and the zones' count.
    counts: UVec4,
    /// The drops each layer keeps after all of `counts`, for heavier rain.
    extra: UVec4,
    /// How many of each layer's drops fall now (`RainMaterial::set_amount`).
    live: UVec4,
    /// The drops each layer has per unit of rain amount.
    per_amount: Vec4,
    /// xyz the wind (Bevy space, metres a second), w the fall speed.
    fall: Vec4,
    /// x the streak's time (seconds), y the drops' alpha, z the gain of the
    /// area's lights, w the gain of the light cones.
    look: Vec4,
    /// rgb the light every drop has, w the cones' count.
    ambient: Vec4,
    tint: Vec4,
    layers: [Vec4; 9],
    /// xyz where the cover grid starts, w 1 once it is filled.
    cover_min: Vec4,
    cover_size: Vec4,
    zone_min: [Vec4; MAX_ZONES],
    zone_max: [Vec4; MAX_ZONES],
    cones: [RainCone; MAX_CONES],
    /// `RainLit`: x the surround, y its reach, z the lights' falloff, w a
    /// debug view of one light (`KJK_RAIN_DEBUG`: 1 the ambient, 2 the
    /// area's lights, 3 the cones, 4 the surround).
    lit: Vec4,
    /// `RainLit`: x the metres behind, y the cap, z and w the near and far
    /// layers' shares.
    near_light: Vec4,
    /// `RainLit`: x the floors' share, y the share of the frame's light a
    /// drop lit by the fog grid keeps.
    floors: Vec4,
    /// x 1 when the drops take the fog grid's light (`air_light.rs`), y its
    /// gain, z and w the distance fog's near and far (none when far <= near).
    grid: Vec4,
}

#[derive(Asset, TypePath, AsBindGroup, Clone, Debug)]
pub struct RainMaterial {
    #[uniform(0)]
    params: RainParams,
    #[storage(1, read_only, visibility(vertex))]
    lights: Handle<ShaderBuffer>,
    #[texture(2, dimension = "3d", visibility(vertex))]
    #[sampler(3, visibility(vertex))]
    cover: Handle<Image>,
    #[texture(4, dimension = "3d", visibility(vertex))]
    #[sampler(5, visibility(vertex))]
    air: Handle<Image>,
    #[storage(6, read_only, visibility(vertex))]
    air_params: Handle<ShaderBuffer>,
    #[storage(7, read_only, visibility(vertex))]
    rain_map_params: Handle<ShaderBuffer>,
    /// The weather's clock (`rain_runoff::CLOCK`), whose x the drops fall by.
    #[storage(8, read_only, visibility(vertex))]
    clock: Handle<ShaderBuffer>,
}

/// The cover grid of the warm-up's stand-in rain (`RainMaterial::stand_in`):
/// open sky.
const STAND_IN_COVER: Handle<Image> = uuid_handle!("5d0b7e4a-9c21-4f3e-8a6d-2b1f4c9e7a05");

impl RainMaterial {
    /// A rain with no drops, whose pipeline is the rain's own, for the
    /// pipeline warm-up (`warmup`).
    pub(crate) fn stand_in() -> RainMaterial {
        RainMaterial {
            params: RainParams::default(),
            lights: AREA_LIGHTS,
            cover: STAND_IN_COVER,
            air: crate::air_light::AIR_LIGHT,
            air_params: crate::air_light::AIR_LIGHT_PARAMS,
            rain_map_params: crate::rain::RAIN_MAP_PARAMS,
            clock: crate::rain_runoff::CLOCK,
        }
    }

    /// Lets as many drops fall as rain amount `amount` (`weather_air`)
    /// gives: all of the look file's drops at its own amount, and up to
    /// the extra ones in a downpour.
    pub fn set_amount(&mut self, amount: f32) {
        let p = &mut self.params;
        let cap = |base: u32, extra: u32, per: f32| {
            ((per * amount).round().max(0.0) as u32).min(base + extra)
        };
        let live = UVec4::new(
            cap(p.counts.x, p.extra.x, p.per_amount.x),
            cap(p.counts.y, p.extra.y, p.per_amount.y),
            cap(p.counts.z, p.extra.z, p.per_amount.z),
            0,
        );
        if p.live != live {
            p.live = live;
        }
    }
}

impl Material for RainMaterial {
    fn vertex_shader() -> ShaderRef {
        ShaderRef::Handle(SHADER)
    }

    fn fragment_shader() -> ShaderRef {
        ShaderRef::Handle(SHADER)
    }

    fn alpha_mode(&self) -> AlphaMode {
        AlphaMode::Add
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
        if let Some(fragment) = descriptor.fragment.as_mut() {
            for target in fragment.targets.iter_mut().flatten() {
                target.blend = Some(BlendState {
                    color: BlendComponent {
                        src_factor: BlendFactor::One,
                        dst_factor: BlendFactor::One,
                        operation: BlendOperation::Add,
                    },
                    alpha: BlendComponent {
                        src_factor: BlendFactor::Zero,
                        dst_factor: BlendFactor::One,
                        operation: BlendOperation::Add,
                    },
                });
            }
        }
        if let Some(depth) = descriptor.depth_stencil.as_mut() {
            depth.depth_write_enabled = Some(false);
        }
        Ok(())
    }
}

/// The rain's entity, and whether its cover grid has been uploaded for the
/// exposure there is now.
#[derive(Component)]
pub struct Cover {
    filled: bool,
}

pub struct RainFallPlugin;

impl Plugin for RainFallPlugin {
    fn build(&self, app: &mut App) {
        load_internal_asset!(app, SHADER, "rain_fall.wesl", crate::shader_checks::wesl);
        if let Some(mut images) = app.world_mut().get_resource_mut::<Assets<Image>>() {
            let _ = images.insert(&STAND_IN_COVER, open_sky());
        }
        // The drops' material plugin runs systems every frame even with no
        // drop, so it is added only when the profile has a look file with
        // rain.
        if crate::atmosphere::rain_in_profile(app) {
            app.add_plugins(MaterialPlugin::<RainMaterial>::default());
        } else {
            app.init_asset::<RainMaterial>();
        }
        app.add_systems(
            Update,
            fill_cover
                .after(crate::rain::update_rain_map)
                .after(crate::atmosphere::WeatherFollowed)
                .run_if(crate::atmosphere::weather_on),
        );
    }
}

/// The rain's mesh: `drops` quads, each vertex holding its corner in x and
/// y and its drop's number in z.
fn drops_mesh(drops: u32) -> Mesh {
    let mut positions = Vec::with_capacity(drops as usize * 4);
    let mut indices = Vec::with_capacity(drops as usize * 6);
    for drop in 0..drops {
        let id = drop as f32;
        positions.extend_from_slice(&[
            [-0.5, -0.5, id],
            [0.5, -0.5, id],
            [0.5, 0.5, id],
            [-0.5, 0.5, id],
        ]);
        let first = drop * 4;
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

/// A one-cell cover grid where all the rain reaches, until `fill_cover`
/// reads the exposure.
fn open_sky() -> Image {
    cover_image(UVec3::ONE, vec![255])
}

fn cover_image(cells: UVec3, data: Vec<u8>) -> Image {
    let mut image = Image::new(
        Extent3d {
            width: cells.x,
            height: cells.y,
            depth_or_array_layers: cells.z,
        },
        TextureDimension::D3,
        data,
        TextureFormat::R8Unorm,
        RenderAssetUsages::RENDER_WORLD,
    );
    image.sampler = ImageSampler::linear();
    image
}

/// The rain's entity for `setup`, without the scene's own markers.
pub fn spawn(
    setup: &RainSetup,
    meshes: &mut Assets<Mesh>,
    materials: &mut Assets<RainMaterial>,
    images: &mut Assets<Image>,
) -> impl Bundle {
    let layers = [
        Layer {
            across_m: 12.0,
            height_m: 12.0,
            width_m: setup.width_m * setup.lit.near_width,
            gain: setup.lit.near_gain,
            length: 1.25,
            fade_in: (0.9, 2.0),
            fade_out: (4.5, 6.0),
        },
        Layer {
            across_m: setup.radius * 2.0,
            height_m: setup.height,
            width_m: setup.width_m,
            gain: 1.0,
            length: 1.0,
            fade_in: (1.2, 3.0),
            fade_out: (setup.radius * 0.8, setup.radius),
        },
        Layer {
            across_m: 140.0,
            height_m: 48.0,
            width_m: 0.05,
            gain: setup.haze,
            // Far drops drawn as short dashes drift like snow; long thin
            // streaks read as rain falling.
            length: 6.0,
            fade_in: (setup.radius * 0.8, setup.radius * 1.4),
            fade_out: (55.0, 70.0),
        },
    ];
    let mut params = RainParams {
        counts: UVec4::new(
            setup.near_count,
            setup.count,
            setup.far_count,
            setup.zones.len().min(MAX_ZONES) as u32,
        ),
        extra: setup.extra.extend(0),
        live: UVec4::new(setup.near_count, setup.count, setup.far_count, 0),
        per_amount: setup.per_amount.extend(0.0),
        fall: setup.wind.extend(setup.speed),
        look: Vec4::new(
            setup.streak_s,
            setup.alpha,
            setup.light_gain,
            setup.cone_gain,
        ),
        ambient: setup
            .ambient
            .extend(setup.cones.len().min(MAX_CONES) as f32),
        tint: setup.tint.extend(1.0),
        layers: [Vec4::ZERO; 9],
        cover_min: Vec4::ZERO,
        cover_size: Vec4::ONE,
        zone_min: [Vec4::ZERO; MAX_ZONES],
        zone_max: [Vec4::ZERO; MAX_ZONES],
        cones: [RainCone::default(); MAX_CONES],
        lit: Vec4::new(
            setup.lit.surround,
            setup.lit.reach,
            setup.lit.light_falloff,
            std::env::var("KJK_RAIN_DEBUG")
                .ok()
                .and_then(|v| v.parse().ok())
                .unwrap_or(0.0),
        ),
        near_light: Vec4::new(
            setup.lit.behind_m,
            setup.lit.cap,
            setup.lit.near_share,
            setup.lit.far_share,
        ),
        floors: Vec4::new(setup.lit.floor_share, setup.lit.grid_surround, 0.0, 0.0),
        grid: {
            let fog = setup.fog.unwrap_or(Vec2::ZERO);
            Vec4::new(
                f32::from(u8::from(setup.lit.from_grid)),
                setup.lit.grid_gain,
                fog.x,
                fog.y,
            )
        },
    };
    for (i, layer) in layers.iter().enumerate() {
        params.layers[i * 3..i * 3 + 3].copy_from_slice(&layer.params());
    }
    for (i, (zone_min, zone_max)) in setup.zones.iter().take(MAX_ZONES).enumerate() {
        params.zone_min[i] = zone_min.extend(0.0);
        params.zone_max[i] = zone_max.extend(0.0);
    }
    for (i, (at, way, length, cos, colour)) in setup.cones.iter().take(MAX_CONES).enumerate() {
        params.cones[i] = RainCone {
            at_length: at.extend(*length),
            way_cos: way.extend(*cos),
            colour: colour.extend(1.0),
        };
    }
    let drops = setup.near_count
        + setup.count
        + setup.far_count
        + setup.extra.x
        + setup.extra.y
        + setup.extra.z;
    let material = materials.add(RainMaterial {
        params,
        lights: AREA_LIGHTS,
        cover: images.add(open_sky()),
        air: crate::air_light::AIR_LIGHT,
        air_params: crate::air_light::AIR_LIGHT_PARAMS,
        rain_map_params: crate::rain::RAIN_MAP_PARAMS,
        clock: crate::rain_runoff::CLOCK,
    });
    (
        Mesh3d(meshes.add(drops_mesh(drops))),
        MeshMaterial3d(material),
        Transform::IDENTITY,
        Aabb::from_min_max(Vec3::splat(-1.0e4), Vec3::splat(1.0e4)),
        NoFrustumCulling,
        Cover {
            filled: setup.zones.is_empty(),
        },
    )
}

/// Uploads the cover grid the loader made (`rain::RainCover`), when the
/// rain is new or the exposure changes. The rain then takes a new material
/// with that grid: an edited one keeps its old grid on the GPU.
fn fill_cover(
    exposure: Res<RainExposure>,
    mut rains: Query<(&mut Cover, &mut MeshMaterial3d<RainMaterial>)>,
    mut materials: ResMut<Assets<RainMaterial>>,
    mut images: ResMut<Assets<Image>>,
) {
    for (mut cover, mut material) in &mut rains {
        if cover.filled && !exposure.is_changed() {
            continue;
        }
        cover.filled = true;
        let Some(grid) = exposure.cover() else {
            continue;
        };
        let Some(old) = materials.get(&material.0) else {
            continue;
        };
        let mut new = old.clone();
        new.cover = images.add(cover_image(grid.cells, grid.data.clone()));
        new.params.cover_min = grid.min.extend(1.0);
        new.params.cover_size = grid.size.extend(0.0);
        let old = std::mem::replace(&mut material.0, materials.add(new));
        materials.remove(&old);
    }
}
