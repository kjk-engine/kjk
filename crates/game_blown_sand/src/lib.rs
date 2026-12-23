//! Sand that the wind tears off the high edges of an area: roofs, towers,
//! ledges, and rock (`docs/WEATHER-AND-FOG.md`, "Sand blown off high
//! edges").
//!
//! The `[blown_sand]` table of an area's look file switches it on, under
//! Enhanced lighting. The places are found from the shape of the area while
//! it loads (`edges`), and the file can add places and keep others free. An
//! area without the table draws nothing and holds nothing.
//!
//! Each place is one draw of small quads, which the vertex shader moves
//! (`blown_sand.wesl`). A place blows only while one of the wind's gusts
//! crosses it (`kjk_game::area_wind`), and not in every gust. Between them
//! it is hidden and costs nothing on the graphics card.

use std::any::Any;
use std::sync::Arc;

use bevy::asset::RenderAssetUsages;
use bevy::camera::primitives::Aabb;
use bevy::light::{NotShadowCaster, NotShadowReceiver};
use bevy::mesh::{Indices, MeshVertexBufferLayoutRef, PrimitiveTopology};
use bevy::pbr::{MaterialPipeline, MaterialPipelineKey};
use bevy::prelude::*;
use bevy::render::render_resource::{
    AsBindGroup, RenderPipelineDescriptor, ShaderType, SpecializedMeshPipelineError,
};
use bevy::shader::ShaderRef;
use kjk_game::area_builds::AreaBuilder;
use kjk_game::area_wind::AreaWind;
use kjk_game::lifecycle_view::SceneCamera;
use kjk_game::look_file::{number, vec3};
use kjk_game::rolloff::{LightingMode, linear_main_active};
use kjk_game::scene::{SceneContent, SceneRoot, SceneSpawn, animation_seconds, game_to_bevy};
use kjk_game::sky_now::{Reader, SkyNow, SkySet};
use kjk_game::viewer::LoadedScene;

mod edges;

use edges::{Place, Wanted};

pub const SHADERS: &[kjk_game::shader_checks::SystemShader] =
    &[kjk_game::system_shader!("blown_sand.wesl")];

pub const SYSTEM: kjk_game::systems::SystemCrate = kjk_game::systems::SystemCrate {
    name: "blown sand",
    plugin: |app| {
        app.add_plugins(BlownSandPlugin);
    },
    shaders: SHADERS,
    area_builders: &[AreaBuilder {
        name: "blown sand",
        after: &[],
        build,
    }],
    vertex_attributes: &[],
    probes: &[],
};

/// The quads of a place. As `DUST` in `blown_sand.wesl`, the first of them
/// are soft dust and the others single grains.
const QUADS: u32 = 8000;
/// A place's strength is worked out at this many moments, this far apart in
/// seconds, back from now. Together they are longer than any grain flies.
const MOMENTS: usize = 8;
const MOMENT_S: f32 = 0.5;

/// The kind of the warm-up's stand-in, which compiles the pipeline before
/// the first gust.
const WARMUP_KIND: &str = "blown_sand";

fn stand_in(_words: &[&str], entity: Entity, world: &mut World) {
    let material = world
        .resource_mut::<Assets<SandMaterial>>()
        .add(SandMaterial {
            params: SandParams::default(),
        });
    world.entity_mut(entity).insert(MeshMaterial3d(material));
}

struct BlownSandPlugin;

impl Plugin for BlownSandPlugin {
    fn build(&self, app: &mut App) {
        game_render::extract_gates::gate_material::<SandMaterial>(app);
        game_render::warmup::register_stand_ins(app, WARMUP_KIND, 0, stand_in);
        app.add_plugins(MaterialPlugin::<SandMaterial>::default())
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

/// An area's places and the look of its sand.
struct AreaSand {
    places: Vec<Place>,
    wind: AreaWind,
    /// Linear.
    colour: Vec3,
    strength: f32,
    /// How often a place blows when a gust crosses it, from 0 to 1.
    share: f32,
    reach_m: f32,
}

fn build(scene: &LoadedScene, _: vfs::Game) -> Option<Arc<dyn Any + Send + Sync>> {
    let table = (scene.look.as_deref()?.table.get("blown_sand")?).as_table()?;
    let started = std::time::Instant::now();
    let wind = AreaWind::of(scene);
    if wind.wind.length() < 0.1 {
        warn!("blown sand: the area has no wind");
        return None;
    }
    let set = |key: &str, usual: f32, least: f32, most: f32| {
        number(table, key).unwrap_or(usual).clamp(least, most)
    };
    let tables = |key: &str| {
        (table.get(key).and_then(|item| item.as_array_of_tables()))
            .into_iter()
            .flat_map(|tables| tables.iter())
    };
    let reach_m = set("reach_m", 6.0, 1.0, 20.0);
    let wanted = Wanted {
        count: set("places", 16.0, 0.0, 64.0) as usize,
        apart_m: set("apart_m", 14.0, 2.0, 200.0),
        least_height_m: set("least_height_m", 5.0, 1.0, 100.0),
        reach_m,
        added: tables("place")
            .filter_map(|place| {
                let from = Vec3::from_array(vec3(place, "from")?);
                let to = Vec3::from_array(vec3(place, "to")?);
                Some((from, to, number(place, "strength").unwrap_or(1.0)))
            })
            .collect(),
        kept_free: tables("keep_free")
            .filter_map(|place| {
                let at = Vec3::from_array(vec3(place, "at")?);
                Some((at, number(place, "radius").unwrap_or(5.0)))
            })
            .collect(),
    };
    let rooms = distance::area::rooms(&scene.rooms, &scene.models, &scene.area_data, &|_| None);
    let rooms = match rooms {
        Ok(rooms) => rooms,
        Err(why) => {
            warn!("blown sand: {why}");
            return None;
        }
    };
    let built = scene.area_data.built().unwrap_or(Vec::new());
    let cloth = |name: &str| {
        (built.iter().filter(|built| built.wind > 0.0))
            .any(|built| built.textures.iter().any(|t| t.eq_ignore_ascii_case(name)))
    };
    let suns = scene.sky.suns();
    let to_game = game_to_bevy().inverse();
    let ways = [suns.first, suns.second].map(|sun| sun.map(|sun| to_game * sun.way.normalize()));
    let places = edges::find(&rooms, &cloth, wind.wind.normalize(), ways, &wanted);
    info!(
        "blown sand: {} places in {} ms",
        places.len(),
        started.elapsed().as_millis()
    );
    for place in &places {
        debug!(
            "blown sand: from {:.1} to {:.1}, lit {:.1} {:.1}",
            place.from, place.to, place.lit[0], place.lit[1]
        );
    }
    let colour = vec3(table, "colour").map_or(Vec3::new(0.80, 0.60, 0.34), Vec3::from_array);
    Some(Arc::new(AreaSand {
        places,
        wind,
        colour: colour.max(Vec3::ZERO).powf(kjk_game::stored_fill::GAMMA),
        strength: set("strength", 1.0, 0.0, 4.0),
        share: set("share", 0.4, 0.0, 1.0),
        reach_m,
    }))
}

/// The numbers of a place's shader (`Sand` in `blown_sand.wesl`), in Bevy's
/// space.
#[derive(Clone, Copy, Debug, Default, PartialEq, ShaderType)]
struct SandParams {
    /// w how far the sand flies, in metres.
    from: Vec4,
    /// w a number that makes this place differ from the others.
    to: Vec4,
    /// w the clock, in seconds.
    wind: Vec4,
    /// Linear. w its thickness.
    colour: Vec4,
    way1: Vec4,
    sun1: Vec4,
    way2: Vec4,
    sun2: Vec4,
    /// rgb the soft light, w 1 when the main pass is linear.
    soft: Vec4,
    /// How much of each sun reaches the sand (`Place::lit`).
    lit1: Vec4,
    lit2: Vec4,
    /// How strongly the place blew at each of `MOMENTS`, from now back.
    blew: [Vec4; MOMENTS / 4],
}

#[derive(Asset, TypePath, AsBindGroup, Clone, Debug)]
struct SandMaterial {
    #[uniform(0)]
    params: SandParams,
}

impl Material for SandMaterial {
    fn vertex_shader() -> ShaderRef {
        ShaderRef::Handle(SHADERS[0].handle())
    }

    fn fragment_shader() -> ShaderRef {
        ShaderRef::Handle(SHADERS[0].handle())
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

/// A place's entity, by its number in `AreaSand::places`.
#[derive(Component)]
struct SandOf(usize);

/// The quads, each corner with its side in x and y and its quad's number in
/// z.
fn quads() -> Mesh {
    let corners = (0..QUADS).flat_map(|n| {
        [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)]
            .map(|(x, y): (f32, f32)| [x, y, n as f32])
    });
    let indices = (0..QUADS).flat_map(|n| [0, 1, 2, 0, 2, 3].map(|corner| n * 4 + corner));
    Mesh::new(
        PrimitiveTopology::TriangleList,
        RenderAssetUsages::RENDER_WORLD,
    )
    .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, corners.collect::<Vec<[f32; 3]>>())
    .with_inserted_indices(Indices::U32(indices.collect()))
}

#[allow(clippy::too_many_arguments)]
fn spawn(
    mut commands: Commands,
    scene: Option<Res<SceneContent>>,
    lighting: Option<Res<LightingMode>>,
    roots: Query<Entity, With<SceneRoot>>,
    old: Query<Entity, With<SandOf>>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<SandMaterial>>,
    mut spawned: Local<Option<bool>>,
) {
    let Some(scene) = scene else { return };
    let enhanced = lighting.is_some_and(|lighting| lighting.enhanced());
    if !scene.is_changed() && *spawned == Some(enhanced) {
        return;
    }
    *spawned = Some(enhanced);
    for entity in &old {
        commands.entity(entity).try_despawn();
    }
    let (Some(sand), Ok(root), true) = (scene.0.builds.get::<AreaSand>(), roots.single(), enhanced)
    else {
        return;
    };
    let mesh = meshes.add(quads());
    let to_bevy = game_to_bevy();
    for (n, place) in sand.places.iter().enumerate() {
        let (from, to) = (to_bevy * place.from, to_bevy * place.to);
        let wind = to_bevy * sand.wind.wind.normalize().extend(0.0);
        let material = materials.add(SandMaterial {
            params: SandParams {
                from: from.extend(sand.reach_m),
                to: to.extend(n as f32),
                wind: wind.extend(0.0),
                colour: sand.colour.extend(sand.strength * place.strength),
                lit1: place.lit[0].extend(0.0),
                lit2: place.lit[1].extend(0.0),
                ..SandParams::default()
            },
        });
        // The scene's root turns game space into Bevy's.
        let away = (sand.wind.wind.normalize() * sand.reach_m * 1.3).extend(0.0);
        let ends = [place.from, place.to, place.from + away, place.to + away];
        let low = ends.into_iter().fold(Vec3::MAX, Vec3::min) - 2.0;
        let high = ends.into_iter().fold(Vec3::MIN, Vec3::max) + 2.0;
        let middle = low.midpoint(high);
        let part = commands
            .spawn((
                SandOf(n),
                game_render::warmup::WarmupMesh(&[WARMUP_KIND]),
                Mesh3d(mesh.clone()),
                MeshMaterial3d(material),
                Transform::from_translation(middle),
                Aabb::from_min_max(low - middle, high - middle),
                Visibility::Hidden,
                NotShadowCaster,
                NotShadowReceiver,
                Name::new("blown sand"),
            ))
            .id();
        commands.entity(root).add_child(part);
    }
}

/// How strongly the place `n` with its middle at `at` (game space) blows at
/// `seconds`, from 0 to 1.
fn strength(sand: &AreaSand, n: usize, at: Vec3, seconds: f32) -> f32 {
    let gust = sand.wind.gust(at.truncate(), seconds);
    // Which gusts it takes part in. The number changes about as slowly as
    // the gusts come.
    let slow = seconds * kjk_game::area_wind::GUST_SPEED / sand.wind.gust_length_m;
    let turn = kjk_game::area_wind::noise(slow * 0.55 + n as f32 * 37.7 + 500.0);
    let limit = 0.85 - 0.7 * sand.share;
    let takes_part = ((turn - limit) / 0.12).clamp(0.0, 1.0);
    ((gust - 0.15) / 0.85).max(0.0) * takes_part
}

/// Hands the clock, the gusts and the suns now to each place, and hides the
/// places that do not blow. `KJK_BLOWN_SAND=off` hides them all, and
/// `KJK_BLOWN_SAND=on` lets every place blow all the time.
#[allow(clippy::too_many_arguments)]
fn blow(
    now: Res<SkyNow>,
    scene: Option<Res<SceneContent>>,
    lighting: Option<Res<LightingMode>>,
    cameras: Query<&Msaa, SceneCamera>,
    (time, held): (Res<Time>, Res<console::AnimationTime>),
    mut places: Query<(&SandOf, &MeshMaterial3d<SandMaterial>, &mut Visibility)>,
    mut materials: ResMut<Assets<SandMaterial>>,
) {
    let Some(scene) = scene.filter(|_| !places.is_empty()) else {
        return;
    };
    let Some(sand) = scene.0.builds.get::<AreaSand>() else {
        return;
    };
    let switch = kjk_game::live_env::var("KJK_BLOWN_SAND");
    let (off, on) = (
        switch.as_deref() == Some("off"),
        switch.as_deref() == Some("on"),
    );
    let seconds = animation_seconds(&time, &held);
    let [(way1, sun1), (way2, sun2)] = now.suns(Reader::BlownSand).packed();
    let soft = (now.file().and_then(|sky| sky.soft_light))
        .map_or(Vec3::from_array(scene.0.ambient), |soft| {
            Vec3::from_array(soft.map(|v| v as f32))
        })
        .powf(kjk_game::stored_fill::GAMMA);
    let linear = linear_main_active(lighting.as_deref(), &cameras);
    for (SandOf(n), material, mut visibility) in &mut places {
        let Some(place) = sand.places.get(*n) else {
            continue;
        };
        let at = place.from.midpoint(place.to);
        let blew: [f32; MOMENTS] = std::array::from_fn(|moment| {
            if on {
                return 1.0;
            }
            strength(sand, *n, at, seconds - moment as f32 * MOMENT_S)
        });
        let shows = !off && blew.iter().any(|blew| *blew > 0.0);
        visibility.set_if_neq(if shows {
            Visibility::Inherited
        } else {
            Visibility::Hidden
        });
        if !shows {
            continue;
        }
        if let Some(mut material) = materials.get_mut(&material.0) {
            let params = &mut material.params;
            params.wind.w = seconds;
            (params.way1, params.sun1, params.way2, params.sun2) = (way1, sun1, way2, sun2);
            params.soft = soft.extend(if linear { 1.0 } else { 0.0 });
            params.blew = std::array::from_fn(|row| Vec4::from_slice(&blew[row * 4..]));
        }
    }
}
