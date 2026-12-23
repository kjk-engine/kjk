//! The land beyond an area, which a player sees and never reaches
//! (`docs/DISTANCE.md`). An area gets it from its far view's file,
//! `distance/<area>.toml` in a mod folder (`kjk_game::distance_file`), under
//! Enhanced lighting. Classic lighting and an area without the file look as
//! before.
//!
//! The land is worked out while the area loads (`land`) and is then a mesh
//! of plain triangles with one small shader (`far_land.wesl`).
//! `KJK_DISTANCE=off` hides it, for a benchmark. The perf server can change
//! that while kjk runs.

use std::sync::Arc;

use bevy::asset::{RenderAssetUsages, uuid_handle};
use bevy::light::{NotShadowCaster, NotShadowReceiver};
use bevy::mesh::{Indices, PrimitiveTopology};
use bevy::prelude::*;
use bevy::render::render_resource::{AsBindGroup, ShaderType};
use bevy::shader::ShaderRef;
use distance::area::Area;
use distance::ground::Ground;
use kjk_game::area_builds::AreaBuilder;
use kjk_game::distance_file::{self, Distance};
use kjk_game::lifecycle_view::SceneCamera;
use kjk_game::rolloff::{LightingMode, linear_main_active};
use kjk_game::scene::{SceneContent, SceneRoot, SceneSpawn};
use kjk_game::sky_now::{Reader, SkyNow, SkySet};
use kjk_game::viewer::LoadedScene;

mod land;

pub const SHADERS: &[kjk_game::shader_checks::SystemShader] =
    &[kjk_game::system_shader!("far_land.wesl")];

pub const SYSTEM: kjk_game::systems::SystemCrate = kjk_game::systems::SystemCrate {
    name: "distance",
    plugin: |app| {
        app.add_plugins(DistancePlugin);
    },
    shaders: SHADERS,
    area_builders: &[AreaBuilder {
        name: "far land",
        after: &[],
        build,
    }],
    vertex_attributes: &[],
    probes: &[],
};

/// The calculated sky's table of its light by its way (`game_sky`'s
/// `SKY_TABLE`).
const SKY_TABLE: Handle<Image> = uuid_handle!("6b0c2c1e-0f5e-4b7a-9d53-1c8e2f4a7d10");

struct DistancePlugin;

impl Plugin for DistancePlugin {
    fn build(&self, app: &mut App) {
        game_render::extract_gates::gate_material::<LandMaterial>(app);
        app.add_plugins(MaterialPlugin::<LandMaterial>::default())
            .add_systems(
                Update,
                (
                    spawn
                        .after(SceneSpawn)
                        .before(kjk_game::pipelines::WarmupStart),
                    follow.after(spawn).after(SkySet),
                ),
            );
    }
}

/// The land's meshes, made while the area loads.
struct AreaLand {
    pieces: Vec<land::Piece>,
    /// The height of its plain.
    plain: f32,
    sand: Vec4,
    /// How strong the wind's streaks are.
    streaks: f32,
    /// How fast the area's wind blows, in metres a second.
    wind: f32,
    /// The plain's colour (linear), which throws light back at the rock.
    ground: Vec3,
    beds: [Vec4; distance_file::MOST_BEDS],
    /// The file's haze, when the area keeps its own fog.
    haze: Option<distance_file::Haze>,
}

fn build(scene: &LoadedScene, _: vfs::Game) -> Option<Arc<dyn std::any::Any + Send + Sync>> {
    let mods: Vec<&std::path::Path> = scene.area_data.mod_dirs().collect();
    let area = scene.area_data.area();
    let made = match distance_file::find(mods.into_iter(), area)? {
        Ok((folder, file)) => make(scene, &folder, &file),
        Err(why) => Err(why),
    };
    match made {
        Ok(land) => Some(Arc::new(land)),
        Err(why) => {
            warn!("far land: {area}: {why}");
            None
        }
    }
}

fn make(
    scene: &LoadedScene,
    folder: &std::path::Path,
    file: &Distance,
) -> Result<AreaLand, String> {
    let started = std::time::Instant::now();
    let area = Area {
        game: String::new(),
        module: scene.area_data.area().to_string(),
        entry: scene
            .rooms
            .iter()
            .flat_map(|room| &room.floor)
            .flatten()
            .next()
            .map_or(Vec3::ZERO, |corner| Vec3::from_array(*corner)),
        entry_bearing: 0.0,
        rooms: distance::area::rooms(&scene.rooms, &scene.models, &scene.area_data, &|_| None)?,
    };
    let ground = Ground::of(&area)?;
    let wind = (scene.area_data.ground())
        .filter(|ground| ground.dunes.is_none())
        .map(|ground| Vec2::from_array(ground.sand_wind))
        .filter(|wind| wind.length() > 0.0);
    let Some(land) = file.land.as_ref() else {
        return Err("the file has no [land]".into());
    };
    let built = built(folder, file)?;
    let more: Vec<[Vec3; 3]> = built
        .iter()
        .filter(|(ground, _)| *ground)
        .flat_map(|(_, piece)| {
            let corner = |i: &u32| piece.positions[*i as usize];
            (piece.indices.as_chunks::<3>().0.iter())
                .map(move |corners| corners.each_ref().map(corner))
        })
        .collect();
    let shaped = land::shape(&area, &ground, file, wind, &more).ok_or("the file has no land")?;
    let shaper = land::Shaper::new(land, &ground, file);
    let mut pieces = shaped.pieces;
    for mark in &file.landmarks {
        let path = folder.join(&mark.model);
        let bytes = std::fs::read(&path).map_err(|error| format!("{}: {error}", path.display()))?;
        let meshes = kjk_game::model_glb::read_glb(&bytes)
            .map_err(|why| format!("{}: {why}", path.display()))?;
        let (foot, turned) = shaper.foot(mark.bearing, mark.distance_m);
        let frame = Mat4::from_scale_rotation_translation(
            Vec3::splat(mark.height_m),
            Quat::from_rotation_z((mark.turn + turned).to_radians()),
            foot.extend(shaper.at(foot).0 - 0.03 * mark.height_m),
        );
        let mut piece = land::Piece::default();
        for mesh in &meshes {
            let first = piece.positions.len() as u32;
            let turned = |n: &[f32; 3]| {
                frame
                    .transform_vector3(Vec3::from_array(*n))
                    .normalize_or(Vec3::Z)
            };
            (piece.positions).extend(
                mesh.positions
                    .iter()
                    .map(|p| frame.transform_point3(Vec3::from_array(*p))),
            );
            piece.normals.extend(mesh.normals.iter().map(turned));
            piece.indices.extend(mesh.indices.iter().map(|i| i + first));
            let [r, g, b] = *mark.parts.get(&mesh.material).unwrap_or(&mark.colour);
            let colour = [r, g, b, f32::from(u8::from(mark.layers))];
            piece.colours.resize(piece.positions.len(), colour);
        }
        if piece.normals.len() != piece.positions.len() {
            return Err(format!(
                "{}: a landmark's model needs normals",
                path.display()
            ));
        }
        piece.haze = Some(mark.haze);
        pieces.push(piece);
    }
    let of_built: usize = built.iter().map(|(_, piece)| piece.indices.len() / 3).sum();
    pieces.extend(built.into_iter().map(|(_, piece)| piece));
    let triangles: usize = pieces.iter().map(|piece| piece.indices.len() / 3).sum();
    info!(
        "far land: {triangles} triangles, {of_built} of them built, and {} landmarks in {} ms",
        file.landmarks.len(),
        started.elapsed().as_millis()
    );
    let wind = (scene.look.as_deref())
        .and_then(|look| look.table.get("weather"))
        .and_then(|weather| kjk_game::look_file::vec2(weather.as_table()?, "wind"))
        .map_or(Vec2::from_array(land.ripples.wind), Vec2::from_array);
    Ok(AreaLand {
        pieces,
        sand: Vec4::new(
            land.ripples.length_m[0].max(0.5),
            land.ripples.length_m[1].max(0.5),
            land.ripples.steep,
            wind.to_angle(),
        ),
        plain: land.base_m,
        streaks: land.ripples.streaks,
        haze: file.haze.filter(|haze| !haze.area),
        wind: wind.length(),
        ground: Vec3::from_array(land.colour).powf(kjk_game::stored_fill::GAMMA),
        beds: std::array::from_fn(|n| {
            let beds = &land.layers.beds;
            (beds.get(n).or(beds.last())).map_or(Vec4::ZERO, |bed| {
                Vec3::from_array(bed.colour).extend(bed.to_m)
            })
        }),
    })
}

/// The far buildings and the ground of `file`, one piece for each mesh, and
/// whether it is ground.
fn built(folder: &std::path::Path, file: &Distance) -> Result<Vec<(bool, land::Piece)>, String> {
    let mut pieces = Vec::new();
    for built in &file.built {
        let path = folder.join(&built.model);
        let wrong = |why: String| format!("{}: {why}", path.display());
        let bytes = std::fs::read(&path).map_err(|error| wrong(error.to_string()))?;
        let meshes = kjk_game::model_glb::read_glb(&bytes).map_err(wrong)?;
        let seen = kjk_game::model_glb::read_fours(&bytes, "_KJK_SEEN").map_err(wrong)?;
        let mut last: Option<String> = None;
        for (mesh, seen) in meshes.iter().zip(seen) {
            let corners = mesh.positions.len();
            if mesh.normals.len() != corners {
                return Err(wrong("a far building needs normals".into()));
            }
            // The materials of one mesh are drawn together.
            if last.as_ref() != Some(&mesh.name) {
                last = Some(mesh.name.clone());
                let haze = Some(built.haze);
                pieces.push((built.ground, land::Piece { haze, ..default() }));
            }
            let Some((_, piece)) = pieces.last_mut() else {
                continue;
            };
            let first = piece.positions.len() as u32;
            let [r, g, b] = *(built.parts.get(&mesh.material))
                .ok_or_else(|| wrong(format!("no colour for the material {}", mesh.material)))?;
            (piece.positions).extend(mesh.positions.iter().copied().map(Vec3::from_array));
            (piece.normals).extend(mesh.normals.iter().copied().map(Vec3::from_array));
            piece.indices.extend(mesh.indices.iter().map(|i| i + first));
            piece
                .colours
                .extend(std::iter::repeat_n([r, g, b, 0.0], corners));
            if seen.len() == corners {
                piece
                    .seen
                    .extend(seen.iter().map(|[a, b, sky, _]| [*a, *b, *sky]));
            } else {
                piece.seen.extend(std::iter::repeat_n([1.0; 3], corners));
            }
        }
    }
    Ok(pieces)
}

/// The numbers of the land's shader (`Land` in `far_land.wesl`).
#[derive(Clone, Copy, Debug, Default, PartialEq, ShaderType)]
struct LandParams {
    way1: Vec4,
    sun1: Vec4,
    way2: Vec4,
    sun2: Vec4,
    soft: Vec4,
    fog_color: Vec4,
    fog_range: Vec4,
    more: Vec4,
    sand: Vec4,
    horizon: Vec4,
    plain: Vec4,
    ground: Vec4,
    air: Vec4,
    more_air: Vec4,
    beds: [Vec4; distance_file::MOST_BEDS],
}

#[derive(Asset, TypePath, AsBindGroup, Clone, Debug)]
struct LandMaterial {
    #[uniform(0)]
    params: LandParams,
    #[texture(1)]
    #[sampler(2)]
    sky: Handle<Image>,
}

impl Material for LandMaterial {
    fn vertex_shader() -> ShaderRef {
        ShaderRef::Handle(SHADERS[0].handle())
    }

    /// The hot air moves the land's vertices, so the prepass has to move them
    /// too, and to say how far they went since the last frame.
    fn prepass_vertex_shader() -> ShaderRef {
        ShaderRef::Handle(SHADERS[0].handle())
    }

    fn fragment_shader() -> ShaderRef {
        ShaderRef::Handle(SHADERS[0].handle())
    }

    fn enable_shadows() -> bool {
        false
    }
}

#[derive(Component)]
struct FarLand;

fn mesh_of(piece: &land::Piece) -> Mesh {
    let mut mesh = plain_mesh_of(piece);
    if let Some(haze) = piece.haze {
        // What is built has 1 and more in the second number: 1 and how much
        // of the sky a corner sees.
        let sky = |i: usize| piece.seen.get(i).map_or(0.0, |seen| 1.0 + seen[2]);
        let every: Vec<_> = (0..piece.positions.len()).map(|i| [haze, sky(i)]).collect();
        mesh.insert_attribute(Mesh::ATTRIBUTE_UV_0, every);
    }
    if !piece.seen.is_empty() {
        let suns: Vec<_> = piece.seen.iter().map(|[a, b, _]| [*a, *b]).collect();
        mesh.insert_attribute(Mesh::ATTRIBUTE_UV_1, suns);
    }
    mesh
}

fn plain_mesh_of(piece: &land::Piece) -> Mesh {
    // The scene's root turns game space into Bevy's.
    let plain = |all: &[Vec3]| -> Vec<[f32; 3]> { all.iter().map(Vec3::to_array).collect() };
    Mesh::new(
        PrimitiveTopology::TriangleList,
        RenderAssetUsages::RENDER_WORLD,
    )
    .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, plain(&piece.positions))
    .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, plain(&piece.normals))
    .with_inserted_attribute(Mesh::ATTRIBUTE_COLOR, piece.colours.clone())
    .with_inserted_indices(Indices::U32(piece.indices.clone()))
}

#[allow(clippy::too_many_arguments)]
fn spawn(
    mut commands: Commands,
    scene: Option<Res<SceneContent>>,
    lighting: Option<Res<LightingMode>>,
    roots: Query<Entity, With<SceneRoot>>,
    old: Query<Entity, With<FarLand>>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<LandMaterial>>,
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
    let (Some(land), Ok(root), true) = (scene.0.builds.get::<AreaLand>(), roots.single(), enhanced)
    else {
        return;
    };
    let material = materials.add(LandMaterial {
        params: LandParams::default(),
        sky: SKY_TABLE,
    });
    for piece in &land.pieces {
        let part = commands
            .spawn((
                FarLand,
                Mesh3d(meshes.add(mesh_of(piece))),
                MeshMaterial3d(material.clone()),
                Transform::IDENTITY,
                Visibility::Inherited,
                NotShadowCaster,
                NotShadowReceiver,
                Name::new("far land"),
            ))
            .id();
        commands.entity(root).add_child(part);
    }
}

/// Hands the suns, the soft light and the haze now to the land's shader, and
/// hides the land while `KJK_DISTANCE` is `off`.
fn follow(
    now: Res<SkyNow>,
    scene: Option<Res<SceneContent>>,
    lighting: Option<Res<LightingMode>>,
    cameras: Query<&Msaa, SceneCamera>,
    mut lands: Query<(&MeshMaterial3d<LandMaterial>, &mut Visibility), With<FarLand>>,
    mut materials: ResMut<Assets<LandMaterial>>,
) {
    let Some(scene) = scene.filter(|_| !lands.is_empty()) else {
        return;
    };
    static OFF: kjk_game::live_env::Cached<bool> = kjk_game::live_env::Cached::new();
    let off = OFF.get(|| kjk_game::live_env::var("KJK_DISTANCE").as_deref() == Some("off"));
    let suns = now.suns(Reader::FarLand);
    let [(way1, sun1), (way2, sun2)] = suns.packed();
    let soft = (now.file().and_then(|sky| sky.soft_light)).map_or(Vec3::splat(0.02), |soft| {
        Vec3::from_array(soft.map(|v| v as f32)).powf(kjk_game::stored_fill::GAMMA)
    });
    let Some(land) = scene.0.builds.get::<AreaLand>() else {
        return;
    };
    let fog = (scene.0.area_light().fog).map(|fog| kjk_game::lights::Fog {
        haze: fog.haze.or(land.haze),
        ..fog
    });
    let horizon = fog.and_then(|fog| fog.haze).map_or(Vec4::ZERO, |haze| {
        let far = haze.horizon;
        let [from, to] = far.from_m;
        Vec4::new(far.most, from, to.max(from + 1.0), far.high_m.max(1.0))
    });
    let sky_m = fog
        .and_then(|fog| fog.haze)
        .map_or([300.0, 2500.0], |haze| haze.sky_m);
    let air = (fog.and_then(|fog| fog.haze)).map(|haze| (haze.drift, haze.shimmer));
    let params = LandParams {
        way1,
        sun1,
        way2,
        sun2,
        soft: soft.extend(if linear_main_active(lighting.as_deref(), &cameras) {
            1.0
        } else {
            0.0
        }),
        fog_color: fog.map_or(Vec4::ZERO, |fog| {
            Vec3::from_array(fog.color).extend(fog.haze.map_or(0.0, |haze| haze.low_most))
        }),
        fog_range: fog.map_or(Vec4::new(1e9, 2e9, 0.0, 0.0), |fog| {
            let (low, thin) = fog
                .haze
                .map_or((0.0, 0.0), |haze| (haze.low_m, haze.thin_m));
            Vec4::new(fog.near, fog.far, low, thin)
        }),
        more: Vec4::new(
            if now.calculated().is_some() { 1.0 } else { 0.0 },
            0.0,
            0.0,
            0.0,
        ),
        sand: land.sand,
        horizon,
        plain: Vec4::new(
            land.plain,
            sky_m[0],
            sky_m[1].max(sky_m[0] + 1.0),
            land.streaks,
        ),
        ground: land
            .ground
            .extend(fog.and_then(|fog| fog.haze).map_or(1.0, |haze| haze.rock)),
        air: air.map_or(Vec4::ZERO, |(drift, shimmer)| {
            Vec4::new(
                drift.strength.clamp(0.0, 1.0),
                drift.speed * land.wind,
                shimmer.strength.max(0.0),
                shimmer.speed,
            )
        }),
        more_air: air.map_or(Vec4::ZERO, |(drift, shimmer)| {
            Vec4::new(shimmer.mirage.clamp(0.0, 1.0), drift.speed, 0.0, 0.0)
        }),
        beds: land.beds,
    };
    for (material, mut visibility) in &mut lands {
        visibility.set_if_neq(if off {
            Visibility::Hidden
        } else {
            Visibility::Inherited
        });
        if (materials.get(&material.0)).is_some_and(|material| material.params != params)
            && let Some(mut material) = materials.get_mut(&material.0)
        {
            material.params = params;
        }
    }
}
