//! The low rush of torn sand that a strong gust drives over the ground around
//! the camera (`sand_rush.wesl`). A rough trial.
//!
//! It is one quad over the picture and one draw of small grains that follow the
//! camera (`grains.rs`). The shader reads the ground's height from a map
//! (`Land`) that is made while the area loads, and the gust from `kjk::gusts`.
//! Without a gust near the camera nothing is drawn.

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
use kjk_game::temporal::Temporal;

use crate::SHADERS;
use crate::crests::{Crests, quads};
use crate::edges::Tops;
use crate::grains::GrainsNow;

const WARMUP_KIND: &str = "sand_rush";
/// The single grains. The quad before them is the stream.
pub(crate) const GRAINS: u32 = 640000;
/// Half the side of the ground that is covered, in metres, and how far its
/// middle lies ahead of the camera.
const HALF_SIDE_M: f32 = 23.0;
const AHEAD_M: f32 = 16.0;

/// The height of the drawn sand around the ripples' centre.
pub(crate) struct Land {
    low: Vec2,
    side: u32,
    /// Each place's height, that of the sand that streams over it, and how
    /// much the place stands out into the wind, from 0 to 1. The last is 0
    /// beside something that stands on the sand and 1 from 2 m away.
    heights: Vec<[f32; 4]>,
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
        let ground: Vec<f32> = (0..side_i)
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
        // How much the ground `far` metres up the wind stands over its own
        // surroundings along the wind.
        let stands_out = |x: i32, y: i32, far: f32| {
            let height = |m: f32| {
                let q = Vec2::new(x as f32, y as f32) + gust.wind * Land::PER_M * m;
                let (qx, qy) = (q.x.round() as i32, q.y.round() as i32);
                let inside = qx >= 0 && qy >= 0 && qx < side_i && qy < side_i;
                let h = inside.then(|| ground[(qy * side_i + qx) as usize]);
                h.filter(|h| *h > Land::NONE)
            };
            let (Some(here), Some(before), Some(behind)) =
                (height(-far), height(-far - 3.0), height(3.0 - far))
            else {
                return 0.0;
            };
            let over = ((here - 0.5 * (before + behind) - 0.06) / 0.26).clamp(0.0, 1.0);
            over * over * (3.0 - 2.0 * over)
        };
        // The sand leaves a crest and comes down slowly behind it.
        let back = gust.wind * Land::PER_M;
        let stream = |x: i32, y: i32, here: f32| {
            (1..=14).fold(here, |top, n| {
                let far = 0.5 * n as f32;
                let q = Vec2::new(x as f32, y as f32) - back * far;
                let (qx, qy) = (q.x.round() as i32, q.y.round() as i32);
                if qx < 0 || qy < 0 || qx >= side_i || qy >= side_i {
                    return top;
                }
                let there = ground[(qy * side_i + qx) as usize];
                let height = there - 0.05 * far - 0.030 * far * far;
                if there <= Land::NONE {
                    top
                } else {
                    top.max(height.min(here + 2.0))
                }
            })
        };
        let heights = (0..side_i)
            .flat_map(|y| (0..side_i).map(move |x| (x, y)))
            .map(|(x, y)| {
                let here = ground[(y * side_i + x) as usize];
                if here <= Land::NONE {
                    return [here; 4];
                }
                // The sand that a crest gives flies on behind it.
                let out = (0..=8).fold(0.0_f32, |most, n| {
                    let far = 0.5 * n as f32;
                    most.max(stands_out(x, y, far) * (-far / 2.4).exp())
                });
                let clear = (-4..=4)
                    .flat_map(|dy| (-4..=4).map(move |dx| (dx, dy)))
                    .filter(|&(dx, dy)| {
                        let at = (y + dy).clamp(0, side_i - 1) * side_i;
                        ground[(at + (x + dx).clamp(0, side_i - 1)) as usize] <= Land::NONE
                    })
                    .map(|(dx, dy)| Vec2::new(dx as f32, dy as f32).length() / 4.0)
                    .fold(1.0, f32::min);
                [here, stream(x, y, here), out, clear]
            })
            .collect();
        Land { low, side, heights }
    }

    /// The same with the sand that streams off each swell leaving the edge that
    /// the gusts have walked (`SandGust::edge_moved`), at `seconds`.
    fn walked(&self, gust: &SandGust, seconds: f32) -> Land {
        let mut heights = self.heights.clone();
        let half = (32.0 * 1.5 * Land::PER_M) as i32;
        let middle = self.side as i32 / 2;
        for y in middle - half..middle + half {
            for x in middle - half..middle + half {
                let rel = (Vec2::new((x - middle) as f32, (y - middle) as f32) + 0.5) / Land::PER_M;
                let p = Vec2::new(rel.dot(gust.wind), rel.dot(gust.wind.perp()));
                let back = gust.wind * gust.edge_moved(p, seconds) * Land::PER_M;
                let from = (Vec2::new(x as f32, y as f32) - back).round().as_ivec2();
                let there = self.heights[(from.y * self.side as i32 + from.x) as usize];
                let here = &mut heights[(y * self.side as i32 + x) as usize];
                if here[0] > Land::NONE && there[0] > Land::NONE {
                    here[1] = here[0] + there[1] - there[0];
                    here[2] = there[2];
                }
            }
        }
        Land {
            low: self.low,
            side: self.side,
            heights,
        }
    }

    fn image(&self) -> Image {
        Image::new(
            Extent3d {
                width: self.side,
                height: self.side,
                depth_or_array_layers: 1,
            },
            TextureDimension::D2,
            self.heights
                .iter()
                .flatten()
                .flat_map(|h| h.to_le_bytes())
                .collect(),
            TextureFormat::Rgba32Float,
            RenderAssetUsages::RENDER_WORLD,
        )
    }
}

/// `Rush` in `sand_rush.wesl`.
#[derive(Clone, Copy, Debug, Default, ShaderType)]
pub(crate) struct RushParams {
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
    calm: Vec4,
    still: Vec4,
    look: kjk_game::shading_file::FlyingSandLook,
}

#[derive(Asset, TypePath, AsBindGroup, Clone, Debug)]
struct RushMaterial {
    #[uniform(0)]
    params: RushParams,
    #[texture(
        1,
        sample_type = "float",
        filterable = false,
        visibility(vertex, fragment)
    )]
    land: Handle<Image>,
    #[texture(2, sample_type = "u_int", visibility(fragment))]
    ripples: Handle<Image>,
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
            heights: vec![[Land::NONE; 4]],
        }
        .image(),
    );
    let ripples = world.resource_mut::<Assets<Image>>().add(Image::new(
        Extent3d::default(),
        TextureDimension::D2,
        vec![0; 2],
        TextureFormat::R16Uint,
        RenderAssetUsages::RENDER_WORLD,
    ));
    let material = world
        .resource_mut::<Assets<RushMaterial>>()
        .add(RushMaterial {
            params: RushParams::default(),
            land,
            ripples,
        });
    world.entity_mut(entity).insert(MeshMaterial3d(material));
}

/// Whether it draws the stream alone, without its grains.
#[derive(Component)]
struct SandRush {
    alone: bool,
}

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
        crate::grains::add(app);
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
            colour: (crests.colour * crests.look.rush.truncate()).extend(GRAINS as f32),
            look: crests.look,
            ..default()
        },
        land: images.add(land.image()),
        ripples: kjk_game::sand_relief::SAND_RIPPLES,
    });
    for (alone, count) in [(true, 1), (false, GRAINS + 1)] {
        commands.spawn((
            SandRush { alone },
            kjk_game::scene::SceneEntity,
            game_render::warmup::WarmupMesh(&[WARMUP_KIND]),
            Mesh3d(meshes.add(quads(count))),
            MeshMaterial3d(material.clone()),
            Transform::default(),
            NoFrustumCulling,
            Visibility::Hidden,
            NotShadowCaster,
            NotShadowReceiver,
            Name::new("sand rush"),
        ));
    }
}

/// Hands the clock, the gust, the suns and the camera's place now to the
/// rush, and hides it while no gust is near.
#[allow(clippy::too_many_arguments, clippy::type_complexity)]
fn blow(
    (now, time): (Res<SkyNow>, Res<Time>),
    primary: PrimaryScene,
    lighting: Option<Res<LightingMode>>,
    cameras: Query<&Msaa, SceneCamera>,
    eyes: Query<&GlobalTransform, SceneCamera>,
    mut rushes: Query<(&SandRush, &MeshMaterial3d<RushMaterial>, &mut Visibility)>,
    mut materials: ResMut<Assets<RushMaterial>>,
    mut images: ResMut<Assets<Image>>,
    mut walked: Local<Option<(AssetId<Image>, i32)>>,
    (temporal, mut grains): (Res<Temporal>, ResMut<GrainsNow>),
) {
    *grains = GrainsNow {
        wanted: !rushes.is_empty(),
        rush: None,
    };
    let (Some(scene), Some(eye)) = (primary.get(), eyes.iter().next()) else {
        return;
    };
    // A temporal choice would swallow the grains, so they are drawn after it.
    let after = temporal.used.temporal();
    let gust = kjk_game::sand_gust::at(time.elapsed_secs_wrapped());
    // Before a gust arrives, the sand learns which edges it will leave. Nothing
    // streams at that moment.
    if let Some((gust, seconds)) = gust
        && gust.swell_shade_m > 0.0
        && let Some(crests) = scene.builds.get::<Crests>()
        && let Some(land) = (rushes.iter().next())
            .and_then(|(_, material, _)| materials.get(&material.0))
            .map(|material| material.land.clone())
    {
        let now = Some((land.id(), gust.newest(seconds)));
        if *walked != now {
            *walked = now;
            // Half way through its work the edges are nearest to where they lie
            // while it blows.
            let then = seconds + 0.5 * gust.lasts_s + 7.0;
            let _ = images.insert(&land, crests.land.walked(&gust, then).image());
        }
    }
    let ahead = (*eye.forward() * Vec3::new(1.0, 0.0, 1.0)).normalize_or_zero();
    let focus = eye.translation() + ahead * AHEAD_M;
    let to_game = game_to_bevy().inverse();
    let middle = (to_game * focus).truncate();
    for (rush, material, mut visibility) in &mut rushes {
        if rush.alone != after {
            visibility.set_if_neq(Visibility::Hidden);
            continue;
        }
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
        params.calm = Vec4::from((gust.sand_ends_m, gust.calm_side_m));
        params.still = Vec4::from((gust.still_at, gust.still_m));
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
        if after {
            grains.rush = Some((material.params, material.land.clone()));
        }
    }
}
