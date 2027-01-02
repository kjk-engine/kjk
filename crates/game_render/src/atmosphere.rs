//! An area's air, drawn only for the view: rising steam, far speeder
//! traffic, soft beams of lamp light and the falling rain, as its look file
//! sets them (`look_file::AreaLook`). It also hands the fog grid the area's
//! tuning. An area without a look file that sets air or weather has none
//! of it, and until such an area loads, no weather pipeline is compiled
//! (`WeatherAndFogPlugin`). Never read by `sim`.

use bevy::asset::RenderAssetUsages;
use bevy::camera::primitives::Aabb;
use bevy::camera::visibility::NoAutoAabb;
use bevy::mesh::{Indices, PrimitiveTopology};
use bevy::prelude::*;
use bevy::render::render_resource::{Extent3d, TextureDimension, TextureFormat};
use bevy::render::storage::ShaderBuffer;

use crate::material::OdysseyMaterial;
use crate::quad_list::{QuadList, Quads};
use crate::rain_fall::{RainMaterial, RainSetup};
use kjk_game::lifecycle_view::SceneCamera;
use kjk_game::lights::{AreaLight, Lighting};
use kjk_game::look_file::{LightCone, SteamPlume};
use kjk_game::scene::{
    PrimaryScene, PrimarySceneRev, SceneEntity, game_to_bevy, primary_scene_changed,
};
use kjk_game::surface::Surface;

#[derive(Component)]
struct AtmosphereEntity;

/// One puff of steam, a card that faces the camera.
struct SteamPuff {
    origin_bevy: Vec3,
    radius: f32,
    height: f32,
    phase: f32,
    speed: f32,
    sway_seed: f32,
    base_alpha: f32,
    tint: [f32; 3],
}

/// The puffs of all plumes that can touch one another, drawn in one call.
#[derive(Component)]
pub(crate) struct SteamColumn {
    middle: Vec3,
    puffs: Vec<SteamPuff>,
    list: QuadList,
    quads: Quads,
}

/// How far a puff's edge gets from its plume's middle, in radii of the
/// plume: 0.83 of sway and half of the widest card (`animate_atmosphere`).
const PUFF_REACH: f32 = 2.4;

/// The plumes of each column. Puffs that overlap must lie in one list,
/// sorted by distance, so plumes that can touch are one column.
fn columns(plumes: &[SteamPlume]) -> Vec<Vec<usize>> {
    let touch = |a: usize, b: usize| {
        let (a, b) = (&plumes[a], &plumes[b]);
        let apart = Vec2::new(a.pos[0] - b.pos[0], a.pos[1] - b.pos[1]).length();
        apart < (a.radius + b.radius) * PUFF_REACH
    };
    let mut left: Vec<usize> = (0..plumes.len()).collect();
    let mut columns = Vec::new();
    while !left.is_empty() {
        let mut column = vec![left.remove(0)];
        let mut next = 0;
        while next < column.len() {
            let (near, far) = left.iter().partition(|i| touch(column[next], **i));
            column.extend::<Vec<usize>>(near);
            left = far;
            next += 1;
        }
        columns.push(column);
    }
    columns
}

impl SteamColumn {
    /// Moves the column when the render origin moves by `shift`
    /// (`spawn::apply_render_origin_rebase`). Gives where its mesh stands.
    pub(crate) fn shift_origin(&mut self, shift: Vec3) -> Vec3 {
        self.middle -= shift;
        for puff in &mut self.puffs {
            puff.origin_bevy -= shift;
        }
        self.middle
    }

    #[cfg(feature = "probes")]
    pub(crate) fn for_probe(origin_bevy: Vec3) -> Self {
        Self {
            middle: origin_bevy,
            puffs: vec![SteamPuff {
                origin_bevy,
                radius: 1.0,
                height: 1.0,
                phase: 0.0,
                speed: 1.0,
                sway_seed: 0.0,
                base_alpha: 0.5,
                tint: [1.0; 3],
            }],
            list: QuadList::for_probe(),
            quads: Quads::default(),
        }
    }

    #[cfg(feature = "probes")]
    pub(crate) fn puff_origins(&self) -> impl Iterator<Item = Vec3> {
        self.puffs.iter().map(|puff| puff.origin_bevy)
    }
}

/// View-only soft Gaussian volumetric light-shaft billboard (zero hard cone edges!).
#[derive(Component)]
pub(crate) struct LightBeam {
    pub(crate) origin_bevy: Vec3,
    dir_bevy: Vec3,
    length: f32,
    width: f32,
    /// The fog grid draws this lamp's light in the air instead, so the card
    /// is hidden while the grid runs.
    to_grid: bool,
}

#[cfg(feature = "probes")]
impl LightBeam {
    pub(crate) fn for_probe(origin_bevy: Vec3) -> Self {
        Self {
            origin_bevy,
            dir_bevy: Vec3::NEG_Y,
            length: 5.0,
            width: 1.0,
            to_grid: false,
        }
    }
}

/// The card and the textures the air is drawn with, made once.
#[derive(Resource, Default)]
struct AtmosphereAssets {
    mesh: Option<Handle<Mesh>>,
    texture: Option<Handle<Image>>,
    cone_tex: Option<Handle<Image>>,
}

// A step starts two small clouds. Their initial kick falls away as they
// expand and are carried downwind. The next Update sees last PostUpdate's
// new contacts, separate from the canvas tiles redrawn for old prints.
#[derive(Component)]
pub(crate) struct StepDust {
    pub(crate) start: Vec3,
    wind: Vec3,
    kick: Vec3,
    born: f32,
    roll: f32,
    material: Handle<OdysseyMaterial>,
}

#[allow(clippy::too_many_arguments)]
fn step_dust(
    mut commands: Commands,
    primary: PrimaryScene,
    frame: Option<Res<kjk_game::ground::GroundCanvasFrame>>,
    time: Res<Time>,
    cameras: Query<&GlobalTransform, SceneCamera>,
    mut live: Query<(Entity, &StepDust, &mut Transform)>,
    mut assets: ResMut<AtmosphereAssets>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut images: ResMut<Assets<Image>>,
    mut materials: ResMut<Assets<OdysseyMaterial>>,
    mut animated: ResMut<crate::material::Animated>,
) {
    let (Some(scene), Some(frame)) = (primary.get(), frame) else {
        return;
    };
    let Some(camera) = cameras.iter().next() else {
        return;
    };
    let now = time.elapsed_secs();
    for (entity, puff, mut tf) in &mut live {
        let age = now - puff.born;
        if !(0.0..1.06).contains(&age) || primary.is_changed() {
            commands.entity(entity).despawn();
            continue;
        }
        let t = age / 1.06;
        let impulse = 1.0 - (-6.0 * age).exp();
        tf.translation = puff.start + puff.kick * impulse + puff.wind * (age * 0.14 * t);
        tf.rotation = camera.rotation() * Quat::from_rotation_z(puff.roll + age);
        tf.scale = Vec3::splat(0.13 + 0.46 * impulse + 0.12 * t);
        let alpha = DUST_ALPHA * (age * 28.0).min(1.0) * (1.0 - t).powi(2);
        if !animated.tint(puff.material.id(), (Vec3::ONE, alpha), &mut materials)
            && let Some(mut mat) = materials.get_mut(&puff.material)
        {
            mat.params.tint.w = alpha;
        }
    }
    if frame.prints.dust.is_empty() || primary.is_changed() {
        return;
    }
    let quad = assets
        .mesh
        .get_or_insert_with(|| meshes.add(make_unit_quad()))
        .clone();
    let texture = assets
        .texture
        .get_or_insert_with(|| images.add(make_steam_texture()))
        .clone();
    let lighting = Lighting {
        self_illum: [0.0; 3],
        ambient: [1.0; 3],
        diffuse: [1.0; 3],
        alpha: 1.0,
        is_static: false,
        is_room: false,
        room_flat: false,
        fogged: false,
    };
    let area = scene.area_light();
    for &(at, wind) in &frame.prints.dust {
        let start = game_to_bevy() * at;
        let toward = camera.translation() - start;
        if toward.length_squared() > 900.0 {
            continue;
        }
        // The puff is one flat picture. It stands a little nearer the camera
        // than the boot, or the boot would cut it along a hard line.
        let start = start + toward.normalize_or_zero() * DUST_NEARER_M;
        let angle = at.x * 17.1 + at.y * 8.7;
        for sign in [-1.0_f32, 1.0] {
            let kick = Vec3::new(angle.cos() * sign, 2.1 + 0.8 * sign, angle.sin() * sign) * 0.10;
            let mat = OdysseyMaterial::new(
                Vec4::new(1.0, 0.78, 0.45, 0.55),
                Some(texture.clone()),
                None,
                None,
                Surface::Blend,
                &lighting,
                &area,
            )
            .unlit_unshadowed();
            let material = materials.add(mat);
            commands.spawn((
                Mesh3d(quad.clone()),
                MeshMaterial3d(material.clone()),
                Transform::from_translation(start)
                    .with_rotation(camera.rotation())
                    .with_scale(Vec3::splat(0.13)),
                SceneEntity,
                StepDust {
                    start,
                    wind: game_to_bevy() * wind.extend(0.0),
                    kick,
                    born: now,
                    roll: angle * sign,
                    material,
                },
            ));
        }
    }
}

/// How dense a step's puff of sand is at first. A denser one hides the boot
/// behind a pale patch.
const DUST_ALPHA: f32 = 0.30;
/// How far the puff stands in front of the boot, in metres.
const DUST_NEARER_M: f32 = 0.30;

fn make_steam_texture() -> Image {
    const SIZE: u32 = 128;
    let mut data = vec![0u8; (SIZE * SIZE * 4) as usize];
    for y in 0..SIZE {
        let fy = (y as f32 + 0.5) / SIZE as f32 * 2.0 - 1.0;
        for x in 0..SIZE {
            let fx = (x as f32 + 0.5) / SIZE as f32 * 2.0 - 1.0;
            let r = (fx * fx + fy * fy).sqrt();
            // Soft volumetric radial gaussian + multi-lobe billowing smoke modulation.
            let radial = (1.0 - r).clamp(0.0, 1.0);
            let soft = radial * radial * (3.0 - 2.0 * radial);
            let wisp1 = 0.5 + 0.5 * ((fx * 3.1 + fy * 1.7).sin() * (fy * 2.7 - fx * 1.9).cos());
            let wisp2 =
                0.5 + 0.5 * ((fx * 6.3 - fy * 4.1 + 1.2).sin() * (fy * 5.2 + fx * 3.8).cos());
            let wisp3 =
                0.5 + 0.5 * ((fx * 11.4 + fy * 8.9 - 0.7).cos() * (fy * 9.7 - fx * 7.3).sin());
            let cloud = (soft * (0.48 + 0.30 * wisp1 + 0.14 * wisp2 + 0.08 * wisp3)).powf(0.88);
            // Subtle top-lit shading gradient inside each puff for volumetric fullness.
            let shade = (0.86 - fy * 0.14).clamp(0.70, 1.0);
            let c = (242.0 * shade).round() as u8;
            let a = (cloud.clamp(0.0, 1.0) * 255.0).round() as u8;
            let idx = ((y * SIZE + x) * 4) as usize;
            data[idx] = c;
            data[idx + 1] = c.saturating_add(4);
            data[idx + 2] = c.saturating_add(6);
            data[idx + 3] = a;
        }
    }
    Image::new(
        Extent3d {
            width: SIZE,
            height: SIZE,
            depth_or_array_layers: 1,
        },
        TextureDimension::D2,
        data,
        TextureFormat::Rgba8Unorm,
        RenderAssetUsages::RENDER_WORLD,
    )
}

/// Soft 2D Gaussian volumetric beam billboard texture (zero hard edges from any angle!).
/// U in [0..1] = across beam width (tapers from narrow top to wide soft Gaussian bottom),
/// V in [0..1] = along beam length (0 = lamp fixture, 1 = smooth misty fade-out).
fn make_cone_texture() -> Image {
    const W: u32 = 128;
    const H: u32 = 128;
    let mut data = vec![0u8; (W * H * 4) as usize];
    for y in 0..H {
        let v = (y as f32 + 0.5) / H as f32; // 0 = lamp origin, 1 = far end
        let fade_top = (v / 0.12).clamp(0.0, 1.0).powf(0.8);
        let fade_bot = (1.0 - v).clamp(0.0, 1.0).powf(2.0);
        let vert = fade_top * fade_bot;
        // Beam width expands smoothly from 0.24 at lamp origin to 1.0 at bottom.
        let half_w = 0.24 + 0.76 * v;
        for x in 0..W {
            let u = (x as f32 + 0.5) / W as f32 * 2.0 - 1.0; // -1..+1 across quad
            let nx = u / half_w;
            // Pure smooth Gaussian + zero-clamped outer skirt so edges NEVER clip the quad border.
            let horiz = (-nx * nx * 4.5).exp() * (1.0 - (u.abs() / 0.96).powf(4.0)).clamp(0.0, 1.0);
            let a = (vert * horiz).clamp(0.0, 1.0);
            let v_u8 = (a * 255.0).round() as u8;
            let idx = ((y * W + x) * 4) as usize;
            data[idx] = v_u8;
            data[idx + 1] = v_u8;
            data[idx + 2] = v_u8;
            data[idx + 3] = v_u8;
        }
    }
    Image::new(
        Extent3d {
            width: W,
            height: H,
            depth_or_array_layers: 1,
        },
        TextureDimension::D2,
        data,
        TextureFormat::Rgba8Unorm,
        RenderAssetUsages::RENDER_WORLD,
    )
}

/// The corners of a card one metre wide and high, with their texture
/// coordinates.
const CARD: [([f32; 3], [f32; 2]); 4] = [
    ([-0.5, -0.5, 0.0], [0.0, 1.0]),
    ([0.5, -0.5, 0.0], [1.0, 1.0]),
    ([0.5, 0.5, 0.0], [1.0, 0.0]),
    ([-0.5, 0.5, 0.0], [0.0, 0.0]),
];

/// A card one metre wide and high, seen from both sides.
pub fn make_unit_quad() -> Mesh {
    let mut mesh = Mesh::new(
        PrimitiveTopology::TriangleList,
        RenderAssetUsages::RENDER_WORLD,
    );
    mesh.insert_attribute(
        Mesh::ATTRIBUTE_POSITION,
        CARD.map(|(corner, _)| corner).to_vec(),
    );
    mesh.insert_attribute(Mesh::ATTRIBUTE_NORMAL, vec![[0.0, 0.0, 1.0]; 4]);
    mesh.insert_attribute(Mesh::ATTRIBUTE_UV_0, CARD.map(|(_, uv)| uv).to_vec());
    // One winding: the cards' materials are not culled, so their back
    // faces are drawn too, once.
    mesh.insert_indices(Indices::U16(vec![0, 1, 2, 0, 2, 3]));
    mesh
}

#[allow(clippy::too_many_arguments)]
fn spawn_atmosphere(
    mut commands: Commands,
    (primary, render_origin): (PrimaryScene, Option<Res<kjk_game::scene::RenderOrigin>>),
    mut steam_assets: ResMut<AtmosphereAssets>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut images: ResMut<Assets<Image>>,
    mut materials: ResMut<Assets<OdysseyMaterial>>,
    (mut rain_materials, mut buffers): (ResMut<Assets<RainMaterial>>, ResMut<Assets<ShaderBuffer>>),
    (mut fog_grid, mut light_sheets): (
        ResMut<crate::fog_grid::FogGridArea>,
        ResMut<crate::volumetrics::LightSheets>,
    ),
    (old_atmos, drawn): (
        Query<Entity, With<AtmosphereEntity>>,
        Option<Res<RainInProfile>>,
    ),
    mut last_rev: Local<u64>,
) {
    let rev = primary.rev();
    if *last_rev == rev {
        return;
    }
    *last_rev = rev;
    for e in &old_atmos {
        commands.entity(e).despawn();
    }
    let generation = fog_grid.generation.wrapping_add(1);
    *fog_grid = crate::fog_grid::FogGridArea {
        generation,
        ..default()
    };
    light_sheets.0.clear();
    let Some(scene) = primary.get() else {
        return;
    };
    let Some(look) = kjk_game::look_file::Look::area(scene.look.as_deref()) else {
        return;
    };
    fog_grid.look = look.fog_grid.clone();
    light_sheets.0 = look
        .light_sheets
        .iter()
        .filter_map(|sheet| {
            crate::volumetrics::Sheet::new(sheet, |at| {
                kjk_game::scene::to_bevy_world(at, render_origin.as_deref())
            })
        })
        .collect();
    // A cone handed to the grid is hidden only while the grid runs
    // (`animate_atmosphere`). The grid leaves out the lamps of the others.
    let all_to_grid = look
        .fog_grid
        .as_ref()
        .is_some_and(|grid| grid.replace_cones);
    let to_grid = |cone: &LightCone| all_to_grid || cone.to_grid;
    fog_grid.cone_spots = look
        .cones
        .iter()
        .filter(|cone| !to_grid(cone))
        .map(|cone| {
            kjk_game::scene::to_bevy_world(Vec3::from_array(cone.pos), render_origin.as_deref())
        })
        .collect();
    let quad = steam_assets
        .mesh
        .get_or_insert_with(|| meshes.add(make_unit_quad()))
        .clone();
    let area = scene.area_light();
    let to_bevy = game_to_bevy();
    let lighting = Lighting {
        self_illum: [0.0; 3],
        ambient: [1.0; 3],
        diffuse: [1.0; 3],
        alpha: 1.0,
        is_static: false,
        is_room: false,
        room_flat: false,
        fogged: false,
    };
    let unlit_area = AreaLight {
        ambient: area.ambient,
        fog: None,
        shadowed: false,
        probed: false,
        fitted: false,
        dark_unlit: false,
        baked: false,
        windowed: false,
    };

    // 1. Rising lit steam / exhaust plumes
    if !look.steam.is_empty() {
        let tex = steam_assets
            .texture
            .get_or_insert_with(|| images.add(make_steam_texture()))
            .clone();
        for column in columns(&look.steam) {
            let mut puffs = Vec::new();
            for &p_idx in &column {
                let plume = &look.steam[p_idx];
                puffs.extend((0..plume.puffs).map(|i| SteamPuff {
                    origin_bevy: kjk_game::scene::to_bevy_world(
                        Vec3::from_array(plume.pos),
                        render_origin.as_deref(),
                    ),
                    radius: plume.radius,
                    height: plume.height,
                    phase: (i as f32 + (p_idx as f32 * 0.37).fract()) / plume.puffs as f32,
                    speed: plume.speed,
                    sway_seed: (p_idx as f32 * 7.13 + i as f32 * 2.41) * 1.7,
                    base_alpha: plume.alpha,
                    tint: plume.tint,
                }));
            }
            if puffs.is_empty() {
                continue;
            }
            // Everywhere a puff can be: it sways by its radius and grows to
            // three times that.
            let reach = |puff: &SteamPuff| Vec3::splat(puff.radius * 4.0);
            let low = (puffs.iter())
                .map(|p| p.origin_bevy - reach(p))
                .fold(Vec3::MAX, Vec3::min);
            let high = (puffs.iter())
                .map(|p| p.origin_bevy + Vec3::Y * p.height + reach(p))
                .fold(Vec3::MIN, Vec3::max);
            let middle = (low + high) * 0.5;
            // The colour and the alpha of each puff stand in its corners.
            let mut mat = OdysseyMaterial::new(
                Vec4::ONE,
                Some(tex.clone()),
                None,
                None,
                Surface::BlendVertex,
                &lighting,
                &unlit_area,
            )
            .unlit_unshadowed();
            // The colour holds the lamps' light already, so the area's
            // ambient must not tint it.
            mat.room_lit(true);
            let list = QuadList::new(mat, true, (&mut *meshes, &mut *buffers, &mut *materials));
            let (mesh, material) = list.drawn();
            commands.spawn((
                Mesh3d(mesh),
                MeshMaterial3d(material),
                Transform::from_translation(middle),
                Aabb::from_min_max(low - middle, high - middle),
                // The mesh holds no places, so its own box would be a point.
                NoAutoAabb,
                SceneEntity,
                AtmosphereEntity,
                SteamColumn {
                    middle,
                    puffs,
                    list,
                    quads: Quads::default(),
                },
            ));
        }
    }

    // 2. Soft camera-aligned Gaussian volumetric light shafts (zero hard cone edges!)
    if !look.cones.is_empty() {
        let cone_tex = steam_assets
            .cone_tex
            .get_or_insert_with(|| images.add(make_cone_texture()))
            .clone();
        for cone in &look.cones {
            let origin_bevy = kjk_game::scene::to_bevy_world(
                Vec3::from_array(cone.pos),
                render_origin.as_deref(),
            );
            let dir_bevy = (to_bevy * Vec3::from_array(cone.dir)).normalize_or_zero();
            let dir_bevy = if dir_bevy.length_squared() > 1e-4 {
                dir_bevy
            } else {
                -Vec3::Y
            };
            let mat = OdysseyMaterial::new(
                Vec4::new(cone.tint[0], cone.tint[1], cone.tint[2], cone.alpha),
                Some(cone_tex.clone()),
                None,
                None,
                Surface::Additive,
                &lighting,
                &unlit_area,
            )
            .faded_additive();
            let mat_handle = materials.add(mat);
            let width = cone.bottom_radius * 2.0;
            let bound = cone.length.max(width) + 2.0;
            commands.spawn((
                Mesh3d(quad.clone()),
                MeshMaterial3d(mat_handle),
                Transform::from_translation(origin_bevy + dir_bevy * (cone.length * 0.5)),
                Aabb::from_min_max(Vec3::splat(-bound), Vec3::splat(bound)),
                SceneEntity,
                AtmosphereEntity,
                LightBeam {
                    origin_bevy,
                    dir_bevy,
                    length: cone.length,
                    width,
                    to_grid: to_grid(cone),
                },
            ));
        }
    }

    // 3. Falling rain, drawn only inside the `rain_zone` boxes (`rain_fall`),
    // and only when its material plugin was added (`RainInProfile`).
    if let Some(rain) = look.rain.as_ref().filter(|_| drawn.is_some_and(|d| d.0)) {
        let zones = rain.zones_in_bevy();
        let cones = look.cones.iter().map(LightCone::in_bevy).collect();
        // Room for a downpour's drops beyond the look file's own.
        let most = kjk_game::look_file::rain_amount(1.0);
        let extra = |base: usize, now: usize| {
            ((base as f32 * most).round() as usize).saturating_sub(now) as u32
        };
        let [mid, near, far] = rain.per_amount;
        let setup = RainSetup {
            near_count: rain.near_count as u32,
            count: rain.count as u32,
            far_count: rain.far_count as u32,
            per_amount: Vec3::new(near as f32, mid as f32, far as f32),
            extra: UVec3::new(
                extra(near, rain.near_count),
                extra(mid, rain.count),
                extra(far, rain.far_count),
            ),
            radius: rain.radius,
            height: rain.height,
            speed: rain.speed,
            wind: to_bevy * Vec3::new(rain.wind[0], rain.wind[1], 0.0),
            streak_s: rain.streak,
            width_m: rain.width,
            alpha: rain.alpha,
            tint: Vec3::from_array(rain.tint),
            ambient: Vec3::from_array(rain.ambient),
            light_gain: rain.light_gain,
            cone_gain: rain.cone_gain,
            haze: rain.haze,
            lit: rain.lit,
            zones,
            cones,
            fog: look
                .fog_near
                .zip(look.fog_far)
                .map(|(near, far)| Vec2::new(near, far)),
        };
        commands.spawn((
            crate::rain_fall::spawn(&setup, &mut meshes, &mut rain_materials, &mut images),
            SceneEntity,
            AtmosphereEntity,
        ));
    }
}

#[allow(clippy::too_many_arguments, clippy::type_complexity)]
fn animate_atmosphere(
    (time, held): (Res<Time>, Res<console::AnimationTime>),
    cameras: Query<&GlobalTransform, SceneCamera>,
    mut columns: Query<&mut SteamColumn>,
    mut beams: Query<(&LightBeam, &mut Transform, &mut Visibility)>,
    mut stores: crate::quad_list::SprayStores,
    air: Res<crate::fog_grid::FogGridFrame>,
    beam_maps: Res<crate::fog_beams::BeamMaps>,
) {
    let Some(cam_tf) = cameras.iter().next() else {
        return;
    };
    let cam_pos = cam_tf.translation();
    // The animation clock, which `anim` holds still for a film.
    let t = kjk_game::scene::animation_seconds(&time, &held);

    // 1. Animate rising steam plumes
    for mut column in &mut columns {
        let SteamColumn {
            middle,
            puffs,
            list,
            quads,
        } = &mut *column;
        let mut cards: Vec<_> = (puffs.iter())
            .map(|puff| {
                let cycle = (puff.phase + t * (puff.speed / puff.height.max(1.0))).fract();
                let rise = cycle * puff.height;
                let drift_x =
                    (t * 0.35 + puff.sway_seed).sin() * puff.radius * (0.28 + 0.55 * cycle);
                let drift_z =
                    (t * 0.29 + puff.sway_seed * 1.37).cos() * puff.radius * (0.28 + 0.55 * cycle);
                let pos = puff.origin_bevy + Vec3::new(drift_x, rise, drift_z);
                let scale = puff.radius * (1.25 + 1.85 * cycle);
                let fade_in = (cycle / 0.16).clamp(0.0, 1.0);
                let fade_out = ((1.0 - cycle) / 0.38).clamp(0.0, 1.0);
                let cam_dist = (cam_pos - pos).length();
                let near_fade = ((cam_dist - 1.8) / 3.2).clamp(0.0, 1.0);
                let alpha = puff.base_alpha * fade_in * fade_out * near_fade;
                let to_cam = (cam_pos - pos).normalize_or_zero();
                let rot = if to_cam.length_squared() > 1e-4 {
                    let right = Vec3::Y.cross(to_cam).normalize_or_zero();
                    let up = to_cam.cross(right).normalize_or_zero();
                    let roll = Quat::from_axis_angle(to_cam, puff.sway_seed + cycle * 0.8);
                    roll * Quat::from_mat3(&Mat3::from_cols(right, up, to_cam))
                } else {
                    Quat::IDENTITY
                };
                let lit = air
                    .drop_light(pos, &beam_maps)
                    .map_or(Vec3::ONE, |light| Vec3::ONE + light);
                let colour = (Vec3::from_array(puff.tint) * lit).extend(alpha);
                let depth = (pos - cam_pos).dot(*cam_tf.forward());
                (depth, pos - *middle, rot, scale, colour)
            })
            .collect();
        // The farthest puff first, as the frame sorts what it blends.
        cards.sort_by(|a, b| b.0.total_cmp(&a.0));
        quads.positions.clear();
        quads.uvs.clear();
        let colours = quads.colours.get_or_insert_default();
        colours.clear();
        for (_, pos, rot, scale, colour) in cards {
            for (corner, uv) in CARD {
                let at = pos + rot * (Vec3::from_array(corner) * scale);
                quads.positions.push(at.to_array());
                quads.uvs.push(uv);
                colours.push(colour.to_array());
            }
        }
        list.write(quads, stores.assets());
    }

    // 2. Orient soft Gaussian volumetric light beams around their beam axis toward camera
    for (beam, mut tf, mut visibility) in &mut beams {
        // A cone handed to the grid shows whenever the grid does not run,
        // such as with Volumetrics off, under Classic lighting or with MSAA.
        let shown = if beam.to_grid && air.active() {
            Visibility::Hidden
        } else {
            Visibility::Inherited
        };
        visibility.set_if_neq(shown);
        // A hidden cone keeps its transform until it shows again.
        if shown == Visibility::Hidden {
            continue;
        }
        let mid = beam.origin_bevy + beam.dir_bevy * (beam.length * 0.5);
        let to_cam = (cam_pos - mid).normalize_or_zero();
        // Unit quad +Y has V=0 (lamp apex) and -Y has V=1 (beam fadeout), so quad +Y = -dir_bevy.
        let up = -beam.dir_bevy;
        let right = up.cross(to_cam).normalize_or_zero();
        if right.length_squared() > 1e-4 {
            let fwd = right.cross(up).normalize_or_zero();
            tf.translation = mid;
            tf.rotation = Quat::from_mat3(&Mat3::from_cols(right, up, fwd));
            tf.scale = Vec3::new(beam.width, beam.length, 1.0);
        } else {
            tf.scale = Vec3::ZERO;
        }
    }
}

/// Whether the game started with the falling rain's and the runoff's
/// material plugins (`rain_materials_wanted`). Without them, whose systems
/// would run every frame in every area, the rain and the runoff are not
/// spawned. A profile with rain in its look files chosen later in the menu
/// draws its fog, puddles and wet surfaces at once, and its falling rain
/// and runoff after the game starts again.
#[derive(Resource, Clone, Copy, Default)]
pub struct RainInProfile(pub bool);

/// Whether the game starts with the rain's material plugins: kjk Studio
/// always does, since its projects are mod folders whose look files can
/// appear while it runs; a run does when a mod of one of its profiles (the
/// `--profile` file's, or else each game's active profile) has a look file
/// with rain, or when the area it starts in has one
/// (`kjk module --profile`). A look file that only tunes texture maps adds
/// no plugin.
pub fn rain_materials_wanted(
    profiles: &[&kjk_game::profile::LoadedProfile],
    scene: Option<&kjk_game::viewer::LoadedScene>,
    studio: bool,
) -> bool {
    studio
        || profiles
            .iter()
            .any(|loaded| kjk_game::look_file::profile_has_rain(loaded))
        || scene.is_some_and(|scene| {
            scene
                .look
                .as_deref()
                .is_some_and(kjk_game::look_file::Look::has_rain)
        })
}

/// Whether the game starts with the rain's material plugins
/// (`RainInProfile`). A run that does not say has none.
pub(crate) fn rain_in_profile(app: &App) -> bool {
    app.world()
        .get_resource::<RainInProfile>()
        .is_some_and(|looks| looks.0)
}

/// Whether the loaded area's look file sets air or weather
/// (`look_file::Look::area`). Until one does, the fog grid, the sky haze
/// and the splashes queue no pipeline (`queue_weather_pipelines`).
#[derive(Resource, bevy::render::extract_resource::ExtractResource, Clone, Copy, Default)]
#[extract_app(bevy::render::RenderApp)]
pub struct WeatherWanted(pub bool);

fn follow_weather_wanted(primary: PrimaryScene, mut wanted: ResMut<WeatherWanted>) {
    let now = primary
        .get()
        .is_some_and(|scene| kjk_game::look_file::Look::area(scene.look.as_deref()).is_some());
    if wanted.0 != now {
        wanted.0 = now;
    }
}

/// Where `WeatherWanted` follows a new area: after `crate::spawn::spawn_scene`,
/// before the weather's `Update` systems.
#[derive(SystemSet, Debug, Clone, PartialEq, Eq, Hash)]
pub(crate) struct WeatherFollowed;

/// Where the area's steam, traffic, light cones and falling rain are
/// spawned (`spawn_atmosphere`), which also gives the fog grid its tuning.
#[derive(SystemSet, Debug, Clone, PartialEq, Eq, Hash)]
pub(crate) struct AtmosphereSpawned;

/// Whether the weather's per-frame systems run: while the loaded area wants
/// weather, on the frame that changes, and on the frame a new area arrives,
/// so each can put itself away. A game without such an area runs none of
/// them. The change of `WeatherWanted` reaches every schedule of that frame
/// in order, even when the area itself changed in `Last` (as kjk Studio
/// does when it opens a project).
pub(crate) fn weather_on(wanted: Res<WeatherWanted>, rev: Option<Res<PrimarySceneRev>>) -> bool {
    wanted.0 || wanted.is_changed() || rev.is_some_and(|rev| rev.is_changed())
}

/// Whether the render world's weather passes run: while the loaded area
/// wants weather (the extracted `WeatherWanted`).
pub(crate) fn weather_drawn(wanted: Option<Res<WeatherWanted>>) -> bool {
    wanted.is_some_and(|wanted| wanted.0)
}

/// Whether a weather pass should queue its pipelines (`P`) now: an area
/// wants weather and they are not queued yet. Once queued, they stay.
pub(crate) fn queue_weather_pipelines<P: Resource>(
    wanted: Option<Res<WeatherWanted>>,
    pipeline: Option<Res<P>>,
) -> bool {
    pipeline.is_none() && wanted.is_some_and(|wanted| wanted.0)
}

/// The weather and fog of look files (`docs/WEATHER-AND-FOG.md`): the
/// rain map and the weather profile, the fog grid and its beams, the sky
/// haze, the falling rain with its splashes and runoff, and the steam,
/// traffic and light cones. Look files come from the profile's mods
/// (`look_file`). An area without a look file that sets air or weather
/// runs none of the per-frame work and keeps no GPU memory of it, and the
/// passes' pipelines are queued only when the first such area loads.
pub struct WeatherAndFogPlugin;

impl Plugin for WeatherAndFogPlugin {
    fn build(&self, app: &mut App) {
        // `odyssey.wesl` imports these under `MATERIAL_WEATHER`.
        crate::rain::load_shaders(app);
        app.init_resource::<WeatherWanted>()
            .add_plugins(bevy::render::extract_resource::ExtractResourcePlugin::<
                WeatherWanted,
            >::default())
            .configure_sets(Update, WeatherFollowed.after(crate::cell_streamer::CellsTornDown))
            .add_systems(
                Update,
                follow_weather_wanted
                    .run_if(primary_scene_changed)
                    .in_set(WeatherFollowed),
            );
        app.add_plugins((
            crate::rain::RainPlugin,
            crate::weather_air::WeatherAirPlugin,
            crate::fog_grid::FogGridPlugin,
            crate::sky_haze::SkyHazePlugin,
            crate::rain_splashes::RainSplashesPlugin,
            crate::rain_fall::RainFallPlugin,
            crate::rain_runoff::RainRunoffPlugin,
            crate::gpu_particles::GpuParticlesPlugin,
            crate::water_falls::WaterFallsPlugin,
        ))
        .init_resource::<AtmosphereAssets>()
        .add_systems(Update, step_dust)
        .add_systems(
            Update,
            // The grid's light texture is sized for the area this frame.
            (spawn_atmosphere, animate_atmosphere)
                .chain()
                .in_set(AtmosphereSpawned)
                .after(WeatherFollowed)
                .before(crate::fog_grid::size_air_light)
                // The warm-up then compiles the pipelines of the steam,
                // the traffic, the cones and the rain behind the loading
                // screen.
                .before(crate::warmup::start)
                .run_if(weather_on),
        );
    }
}
