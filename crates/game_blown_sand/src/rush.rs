//! The low rush of torn sand that a strong gust drives over the ground around
//! the camera (`sand_rush.wesl`). A rough trial.
//!
//! It is one draw of small quads that follows the camera. The shader reads the
//! ground's height from a map (`Land`) that is made while the area loads, and
//! the gust from `kjk::gusts`. Without a gust near the camera nothing is
//! drawn.

use bevy::asset::RenderAssetUsages;
use bevy::camera::visibility::NoFrustumCulling;
use bevy::light::{NotShadowCaster, NotShadowReceiver};
use bevy::mesh::MeshVertexBufferLayoutRef;
use bevy::pbr::{MaterialPipeline, MaterialPipelineKey};
use bevy::prelude::*;
use bevy::render::render_resource::{
    AsBindGroup, Extent3d, RenderPipelineDescriptor, ShaderType, SpecializedMeshPipelineError,
    TextureDimension, TextureFormat,
};
use bevy::shader::ShaderRef;
use kjk_game::lifecycle_view::SceneCamera;
use kjk_game::rolloff::{LightingMode, linear_main_active};
use kjk_game::sand_gust::SandGust;
use kjk_game::sand_rise::SandRise;
use kjk_game::scene::{PrimaryScene, SceneSpawn, game_to_bevy};
use kjk_game::sky_now::{Reader, SkyNow, SkySet};

use crate::SHADERS;
use crate::crests::{Crests, quads};
use crate::edges::Tops;

const WARMUP_KIND: &str = "sand_rush";
const QUADS: u32 = 130000;
/// Half the side of the ground that is covered, in metres, and how far its
/// middle lies ahead of the camera.
const HALF_SIDE_M: f32 = 23.0;
const AHEAD_M: f32 = 16.0;

/// The height of the drawn sand around the ripples' centre.
pub(crate) struct Land {
    low: Vec2,
    side: u32,
    heights: Vec<f32>,
}

impl Land {
    const HALF_M: f32 = 128.0;
    const PER_M: f32 = 2.0;
    /// Stands where something lies on the sand, as in `sand_rush.wesl`.
    const NONE: f32 = -1000.0;

    pub(crate) fn of(gust: &SandGust, rise: &SandRise, tops: &Tops) -> Land {
        let side = (2.0 * Land::HALF_M * Land::PER_M) as u32;
        let low = gust.centre - Land::HALF_M;
        let at = |x: i32, y: i32| low + (Vec2::new(x as f32, y as f32) + 0.5) / Land::PER_M;
        let floor = |x: i32, y: i32| {
            let p = at(x, y);
            // The map of tops keeps the highest point of a cell, so the lowest
            // of four cells is nearest to the floor.
            [(-0.12, -0.12), (0.12, -0.12), (-0.12, 0.12), (0.12, 0.12)]
                .iter()
                .map(|&(dx, dy)| tops.at(p + Vec2::new(dx, dy)))
                .fold(f32::INFINITY, f32::min)
        };
        let side_i = side as i32;
        let floors: Vec<f32> = (0..side_i)
            .flat_map(|y| (0..side_i).map(move |x| (x, y)))
            .map(|(x, y)| floor(x, y))
            .collect();
        let of = |x: i32, y: i32| {
            floors[(y.clamp(0, side_i - 1) * side_i + x.clamp(0, side_i - 1)) as usize]
        };
        let heights = (0..side_i)
            .flat_map(|y| (0..side_i).map(move |x| (x, y)))
            .map(|(x, y)| {
                let here = of(x, y);
                let steep = [(1, 0), (-1, 0), (0, 1), (0, -1)]
                    .iter()
                    .any(|&(dx, dy)| (of(x + dx, y + dy) - here).abs() > 0.45);
                if !here.is_finite() || steep {
                    Land::NONE
                } else {
                    here + rise.at(at(x, y))
                }
            })
            .collect();
        Land { low, side, heights }
    }

    fn image(&self) -> Image {
        Image::new(
            Extent3d {
                width: self.side,
                height: self.side,
                depth_or_array_layers: 1,
            },
            TextureDimension::D2,
            self.heights.iter().flat_map(|h| h.to_le_bytes()).collect(),
            TextureFormat::R32Float,
            RenderAssetUsages::RENDER_WORLD,
        )
    }
}

/// `Rush` in `sand_rush.wesl`.
#[derive(Clone, Copy, Debug, Default, ShaderType)]
struct RushParams {
    strong: [Vec4; 2],
    land: Vec4,
    colour: Vec4,
    way1: Vec4,
    sun1: Vec4,
    way2: Vec4,
    sun2: Vec4,
    soft: Vec4,
    focus: Vec4,
    stands: [Vec4; 4],
}

#[derive(Asset, TypePath, AsBindGroup, Clone, Debug)]
struct RushMaterial {
    #[uniform(0)]
    params: RushParams,
    #[texture(1, sample_type = "float", filterable = false, visibility(vertex, fragment))]
    land: Handle<Image>,
}

impl Material for RushMaterial {
    fn vertex_shader() -> ShaderRef {
        ShaderRef::Handle(SHADERS[2].handle())
    }

    fn fragment_shader() -> ShaderRef {
        ShaderRef::Handle(SHADERS[2].handle())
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
    let land = world.resource_mut::<Assets<Image>>().add(
        Land {
            low: Vec2::ZERO,
            side: 1,
            heights: vec![Land::NONE],
        }
        .image(),
    );
    let material = world
        .resource_mut::<Assets<RushMaterial>>()
        .add(RushMaterial {
            params: RushParams::default(),
            land,
        });
    world.entity_mut(entity).insert(MeshMaterial3d(material));
}

#[derive(Component)]
struct SandRush;

pub(crate) struct SandRushPlugin;

impl Plugin for SandRushPlugin {
    fn build(&self, app: &mut App) {
        game_render::extract_gates::gate_material::<RushMaterial>(app);
        game_render::warmup::register_stand_ins(app, WARMUP_KIND, 0, stand_in);
        app.add_plugins(MaterialPlugin::<RushMaterial>::default())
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
    old: Query<Entity, With<SandRush>>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut images: ResMut<Assets<Image>>,
    mut materials: ResMut<Assets<RushMaterial>>,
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
    let (Some(crests), Some(gust), true) = (scene.builds.get::<Crests>(), gust, enhanced) else {
        return;
    };
    let land = &crests.land;
    let material = materials.add(RushMaterial {
        params: RushParams {
            land: Vec4::new(land.low.x, land.low.y, Land::PER_M, gust.veil),
            colour: (crests.colour * Vec3::new(1.28, 1.60, 2.6)).extend(QUADS as f32),
            ..default()
        },
        land: images.add(land.image()),
    });
    commands.spawn((
        SandRush,
        kjk_game::scene::SceneEntity,
        game_render::warmup::WarmupMesh(&[WARMUP_KIND]),
        Mesh3d(meshes.add(quads(QUADS))),
        MeshMaterial3d(material),
        Transform::default(),
        NoFrustumCulling,
        Visibility::Hidden,
        NotShadowCaster,
        NotShadowReceiver,
        Name::new("sand rush"),
    ));
}

/// Hands the clock, the gust, the suns and the camera's place now to the
/// rush, and hides it while no gust is near.
#[allow(clippy::type_complexity)]
fn blow(
    now: Res<SkyNow>,
    primary: PrimaryScene,
    lighting: Option<Res<LightingMode>>,
    cameras: Query<&Msaa, SceneCamera>,
    eyes: Query<&GlobalTransform, SceneCamera>,
    time: Res<Time>,
    mut rushes: Query<(&MeshMaterial3d<RushMaterial>, &mut Visibility), With<SandRush>>,
    mut materials: ResMut<Assets<RushMaterial>>,
) {
    let (Some(scene), Some(eye)) = (primary.get(), eyes.iter().next()) else {
        return;
    };
    let gust = kjk_game::sand_gust::at(time.elapsed_secs_wrapped());
    let ahead = (*eye.forward() * Vec3::new(1.0, 0.0, 1.0)).normalize_or_zero();
    let focus = eye.translation() + ahead * AHEAD_M;
    let to_game = game_to_bevy().inverse();
    let middle = (to_game * focus).truncate();
    for (material, mut visibility) in &mut rushes {
        let blows = gust.is_some_and(|(gust, seconds)| {
            let across = gust.wind.perp() * HALF_SIDE_M;
            let along = gust.wind * HALF_SIDE_M;
            [Vec2::ZERO, along, -along, across, -across]
                .iter()
                .any(|off| gust.strength(middle + *off, seconds) > 0.0)
        });
        visibility.set_if_neq(if blows {
            Visibility::Inherited
        } else {
            Visibility::Hidden
        });
        let (true, Some((gust, seconds))) = (blows, gust) else {
            continue;
        };
        let Some(mut material) = materials.get_mut(&material.0) else {
            continue;
        };
        let params = &mut material.params;
        params.strong = gust.rows(seconds);
        let [(way1, sun1), (way2, sun2)] = now.suns(Reader::BlownSand).packed();
        (params.way1, params.sun1, params.way2, params.sun2) = (way1, sun1, way2, sun2);
        let soft = (now.file().and_then(|sky| sky.soft_light))
            .map_or(Vec3::from_array(scene.ambient), |soft| {
                Vec3::from_array(soft.map(|v| v as f32))
            })
            .powf(kjk_game::stored_fill::GAMMA);
        let linear = linear_main_active(lighting.as_deref(), &cameras);
        params.soft = soft.extend(if linear { 1.0 } else { 0.0 });
        params.focus = focus.extend(HALF_SIDE_M);
        params.stands = kjk_game::sand_gust::standing((to_game * eye.translation()).truncate());
    }
}
