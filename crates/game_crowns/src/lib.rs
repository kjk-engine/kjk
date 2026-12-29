//! The crowns of an area's trees: thin branches, twigs and leaves.
//!
//! An area lists its crowns in `crowns/<module>.toml` (`kjk_game::crowns`),
//! and the tool `grow-crown` makes them (the crate `crown`). All the crowns of
//! an area are one entity, drawn under Enhanced lighting.
//!
//! - Each frame the graphics card moves every twig and every piece of wood
//!   with the area's wind, and tests it for the camera (`crown_move.wesl`,
//!   `draw`). What is in view goes into the list of its form, by how large a
//!   leaf is on the screen. One indirect draw for each form draws the twigs of
//!   all the trees.
//! - The leaves are solid. The depth pass places them, and the main pass
//!   shades only what it kept (`crown.wesl`).
//! - A leaf takes the area's suns. How much of a sun gets through the crown to
//!   a twig is worked out here from the leaves in between (`light`).
//! - The rays meet a still copy of each crown with fewer, larger leaves
//!   (`stand_in`), which throws its shadow. The bake does not see it.

// `SHADERS` checks the shaders for the look-dev build's spare slots while
// this crate compiles.
#![allow(long_running_const_eval)]

use std::sync::Arc;

use bevy::asset::RenderAssetUsages;
use bevy::camera::primitives::Aabb;
use bevy::camera::visibility::NoAutoAabb;
use bevy::mesh::{Indices, PrimitiveTopology};
use bevy::prelude::*;
use bevy::render::storage::ShaderBuffer;
use bevy::tasks::{AsyncComputeTaskPool, Task, block_on, poll_once};
use console::AnimationTime;
use kjk_game::area_builds::AreaBuilder;
use kjk_game::crowns::{self, Mode};
use kjk_game::scene::{self, CrownReplaced, PrimaryScene};
use kjk_game::sky_now::{Reader, SkyNow};
use kjk_game::viewer::LoadedScene;

mod build;
mod colour;
mod draw;
mod light;
mod material;
mod outside;

use build::AreaCrowns;
use material::{CrownMaterial, CrownParams};

pub const SHADERS: &[kjk_game::shader_checks::SystemShader] = &[
    kjk_game::system_shader!("crown.wesl"),
    kjk_game::system_shader!("crown_move.wesl"),
];

pub const SYSTEM: kjk_game::systems::SystemCrate = kjk_game::systems::SystemCrate {
    name: "crowns",
    plugin: |app| {
        app.add_plugins(CrownPlugin);
    },
    shaders: SHADERS,
    area_builders: &[
        AreaBuilder {
            name: "crowns",
            after: &[],
            build: build::build_area,
        },
        AreaBuilder {
            name: "swaying arms",
            after: &[],
            build: build::limbs_of_area,
        },
    ],
    vertex_attributes: &[],
    probes: &[],
};

struct CrownPlugin;

impl Plugin for CrownPlugin {
    fn build(&self, app: &mut App) {
        game_render::extract_gates::gate_material::<CrownMaterial>(app);
        app.add_plugins(MaterialPlugin::<CrownMaterial>::default())
            .add_plugins(draw::DrawPlugin)
            .init_resource::<Drawn>()
            .add_systems(
                Update,
                (
                    spawn
                        .after(scene::SceneSpawn)
                        .before(kjk_game::pipelines::WarmupStart),
                    (
                        relight,
                        tick.after(kjk_game::limb_sway::sway),
                        hide_replaced,
                    )
                        .after(spawn),
                ),
            );
    }
}

/// The entity of an area's crowns, and their stand-ins for the rays.
#[derive(Component)]
struct CrownPart;

/// The crowns that are drawn now.
#[derive(Resource, Default)]
struct Drawn {
    crowns: Option<Now>,
    /// Whether the meshes that crowns take the place of are hidden.
    hides: bool,
}

struct Now {
    area: Arc<AreaCrowns>,
    entity: Entity,
    twigs: Handle<ShaderBuffer>,
    wood: Handle<ShaderBuffer>,
    around: Handle<ShaderBuffer>,
    clock: Handle<ShaderBuffer>,
    /// The sun that the twigs' light was worked out for, and the probes.
    sun: [Vec3; 2],
    /// What the level lets through of these suns, once it is worked out.
    outside: Option<Task<outside::Outside>>,
    probes: std::sync::Weak<kjk_game::light_probes::AreaProbes>,
}

fn bytes_of(all: &[[f32; 4]]) -> Vec<u8> {
    all.iter().flatten().flat_map(|v| v.to_le_bytes()).collect()
}

fn buffer(all: &[[f32; 4]]) -> ShaderBuffer {
    // A buffer may not be empty.
    let bytes = if all.is_empty() {
        vec![0; 16]
    } else {
        bytes_of(all)
    };
    ShaderBuffer::new(bytes, RenderAssetUsages::RENDER_WORLD)
}

#[allow(clippy::too_many_arguments)]
fn spawn(
    mut commands: Commands,
    primary: PrimaryScene,
    lighting: Option<Res<kjk_game::rolloff::LightingMode>>,
    old: Query<Entity, With<CrownPart>>,
    mut drawn: ResMut<Drawn>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<CrownMaterial>>,
    mut buffers: ResMut<Assets<ShaderBuffer>>,
    mut last: Local<Option<bool>>,
) {
    let Some(loaded) = primary.get() else { return };
    let enhanced = lighting.is_some_and(|lighting| lighting.enhanced());
    if !primary.is_changed() && *last == Some(enhanced) {
        return;
    }
    // Only the lights of the scene changed.
    let area = loaded.builds.shared::<AreaCrowns>();
    if let (Some(now), Some(area), true) = (&drawn.crowns, &area, *last == Some(enhanced))
        && Arc::ptr_eq(&now.area, area)
        && old.contains(now.entity)
    {
        return;
    }
    *last = Some(enhanced);
    for entity in &old {
        commands.entity(entity).try_despawn();
    }
    *drawn = Drawn::default();
    let (Some(area), Some(root), true) = (area, primary.root(), enhanced) else {
        return;
    };
    drawn.hides = true;
    if crowns::mode() == Mode::Bare {
        return;
    }
    let fog = loaded.area_light().fog;
    let handles = [&area.twigs, &area.wood].map(|all| buffers.add(buffer(all)));
    let [twigs, wood] = handles;
    let moved = buffers.add(buffer(&vec![[0.0; 4]; area.parts() * draw::MOVED_VECS]));
    let around = buffers.add(buffer(&vec![[0.0; 4]; area.trees.len() * light::SIDES]));
    let clock = buffers.add(buffer(&[[0.0; 4]; material::CLOCK_VECS]));
    let material = materials.add(CrownMaterial {
        params: CrownParams {
            fog_color: fog.map_or(Vec4::ZERO, |fog| Vec3::from_array(fog.color).extend(1.0)),
            fog_range: fog.map_or(Vec4::ZERO, |fog| Vec4::new(fog.near, fog.far, 1.0, 0.0)),
        },
        shapes: buffers.add(buffer(&area.shapes)),
        kinds: buffers.add(buffer(&area.kinds)),
        moved: moved.clone(),
        clock: clock.clone(),
        around: around.clone(),
    });
    let entity = commands
        .spawn((
            CrownPart,
            draw::Crowns(Arc::new(draw::Plan {
                area: area.clone(),
                wind: kjk_game::area_wind::AreaWind::of(loaded),
                twigs: twigs.clone(),
                wood: wood.clone(),
                moved,
                material: material.id(),
            })),
            bevy::render::batching::NoAutomaticBatching,
            Mesh3d(meshes.add(kjk_game::grass_blades::blank_mesh(3))),
            MeshMaterial3d(material),
            Aabb::from_min_max(area.low, area.high),
            NoAutoAabb,
            bevy::light::NotShadowCaster,
            Transform::IDENTITY,
            Visibility::Inherited,
            Name::new("crowns"),
        ))
        .id();
    commands.entity(root).add_child(entity);
    let shading = crowns::mode() != Mode::Unshaded;
    for tree in area.trees.iter().filter(|_| shading) {
        let Some((mesh, surface)) = stand_in(tree) else {
            continue;
        };
        let copy = commands
            .spawn((
                CrownPart,
                Mesh3d(meshes.add(mesh)),
                Transform::IDENTITY,
                game_render::ray_structures::RayRoom(tree.room),
                surface,
                Name::new("crown for the rays"),
            ))
            .id();
        commands.entity(root).add_child(copy);
    }
    info!(
        "crowns: {}: {} trees, {} twigs, {} pieces of wood",
        loaded.area_data.area(),
        area.trees.len(),
        area.twig_count,
        area.wood_count,
    );
    drawn.crowns = Some(Now {
        area,
        entity,
        twigs,
        wood,
        around,
        clock,
        sun: [Vec3::ZERO; 2],
        outside: None,
        probes: std::sync::Weak::new(),
    });
}

/// A tree's crown as the rays meet it.
fn stand_in(tree: &build::Tree) -> Option<(Mesh, game_render::ray_structures::RayTriSurface)> {
    use game_render::ray_structures::{RayTriLocal, RayTriSurface, pack_albedo_flags};
    if tree.stand_in.is_empty() {
        return None;
    }
    let positions: Vec<[f32; 3]> = tree
        .stand_in
        .iter()
        .flatten()
        .map(|p| p.to_array())
        .collect();
    let indices: Vec<u32> = (0..positions.len() as u32).collect();
    let colour = pack_albedo_flags(tree.ray_colour, false);
    let surface = (tree.stand_in.iter())
        .map(|[a, b, c]| RayTriLocal {
            albedo_flags: colour,
            emissive_rgb9e5: 0,
            local_normal: (*b - *a).cross(*c - *a).normalize_or(Vec3::Z).to_array(),
            corner_light: [0; 3],
        })
        .collect();
    let mesh = Mesh::new(
        PrimitiveTopology::TriangleList,
        RenderAssetUsages::RENDER_WORLD,
    )
    .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, positions)
    .with_inserted_indices(Indices::U32(indices));
    Some((mesh, RayTriSurface(Arc::new(surface))))
}

/// The light of each twig worked out again when the suns have moved, and the
/// light round each tree taken again from the probes when that has changed.
fn relight(
    primary: PrimaryScene,
    sky: Res<SkyNow>,
    mut drawn: ResMut<Drawn>,
    mut buffers: ResMut<Assets<ShaderBuffer>>,
) {
    let (Some(loaded), Some(now)) = (primary.get(), &mut drawn.crowns) else {
        return;
    };
    let suns = sky.suns(Reader::Crowns);
    let way = |sun: Option<kjk_game::sky_now::Sun>| {
        sun.map_or(Vec3::ZERO, |sun| scene::game_to_bevy().inverse() * sun.way)
    };
    let ways = [way(suns.first), way(suns.second)];
    let mut light = None;
    // A third of a degree cannot be seen in the crown.
    if (ways.iter().zip(&now.sun)).any(|(a, b)| a.distance(*b) > 0.006) {
        now.sun = ways;
        let (area, level) = (now.area.clone(), outside::solid(loaded));
        let work = async move {
            let started = std::time::Instant::now();
            let outside = outside::of(&area, &level, ways);
            debug!(
                "crowns: the suns past the level took {:?}",
                started.elapsed()
            );
            outside
        };
        now.outside = Some(AsyncComputeTaskPool::get().spawn(work));
        light = Some(light::lit(&now.area, ways, None));
    }
    if let Some(outside) = now
        .outside
        .as_mut()
        .and_then(|task| block_on(poll_once(task)))
    {
        now.outside = None;
        light = Some(light::lit(&now.area, now.sun, Some(&outside)));
    }
    if let Some((twigs, wood)) = light {
        for (handle, all) in [(&now.twigs, twigs), (&now.wood, wood)] {
            if let Some(mut buffer) = buffers.get_mut(handle) {
                kjk_game::shader_data::replace_bytes(&mut buffer, bytes_of(&all));
            }
        }
    }
    if now.probes.as_ptr() != Arc::as_ptr(&loaded.probes) {
        now.probes = Arc::downgrade(&loaded.probes);
        if let Some(mut buffer) = buffers.get_mut(&now.around) {
            let all = light::around(&now.area, loaded, sky.baked_light());
            kjk_game::shader_data::replace_bytes(&mut buffer, bytes_of(&all));
        }
    }
}

/// The clock of the wind, and where the scene's root stands, for this frame
/// and the one before.
#[allow(clippy::too_many_arguments)]
fn tick(
    drawn: Res<Drawn>,
    places: Query<&GlobalTransform>,
    mut buffers: ResMut<Assets<ShaderBuffer>>,
    (time, held): (Res<Time>, Res<AnimationTime>),
    lighting: Option<Res<kjk_game::rolloff::LightingMode>>,
    cameras: Query<&Msaa, kjk_game::scene_view::SceneCamera>,
    (turns, mut frame): (
        Res<kjk_game::limb_sway::LimbTurns>,
        ResMut<draw::CrownFrame>,
    ),
    mut written: Local<[Vec4; material::CLOCK_VECS]>,
) {
    let Some(now) = &drawn.crowns else { return };
    let seconds = scene::animation_seconds(&time, &held);
    let linear = kjk_game::rolloff::linear_main_active(lighting.as_deref(), &cameras);
    let root = places
        .get(now.entity)
        .map_or(Mat4::IDENTITY, GlobalTransform::to_matrix);
    let last = if written[1..5] == [Vec4::ZERO; 4] {
        root
    } else {
        Mat4::from_cols(written[1], written[2], written[3], written[4])
    };
    let mut clock = [Vec4::ZERO; material::CLOCK_VECS];
    clock[0] = Vec4::new(seconds, written[0].x, if linear { 1.0 } else { 0.0 }, 0.0);
    clock[1..5].copy_from_slice(&root.to_cols_array_2d().map(Vec4::from_array));
    clock[5..9].copy_from_slice(&last.to_cols_array_2d().map(Vec4::from_array));
    *frame = draw::CrownFrame {
        world_from_local: root,
        seconds,
        last_seconds: written[0].x,
        turns: turns.0.clone(),
    };
    if clock != *written
        && let Some(mut buffer) = buffers.get_mut(&now.clock)
    {
        kjk_game::shader_data::replace_bytes(&mut buffer, bytes_of(&clock.map(|v| v.to_array())));
        *written = clock;
    }
}

/// KOTOR's own leaves hidden while a crown stands in their place.
fn hide_replaced(drawn: Res<Drawn>, mut meshes: Query<&mut Visibility, With<CrownReplaced>>) {
    let want = if drawn.hides {
        Visibility::Hidden
    } else {
        Visibility::Inherited
    };
    for mut visibility in &mut meshes {
        visibility.set_if_neq(want);
    }
}

/// The room of a loaded area by its name, and where the room's own space lies
/// in the area's.
fn room_of(scene: &LoadedScene, name: &str) -> Option<(usize, Mat4)> {
    let room = (scene.rooms.iter()).position(|room| room.name.eq_ignore_ascii_case(name))?;
    let model = scene.rooms[room].model?;
    Some((room, scene::placement(&scene.models[model])))
}
