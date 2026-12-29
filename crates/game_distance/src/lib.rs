//! The land beyond an area, which a player sees and never reaches
//! (`docs/DISTANCE.md`). An area gets it from its far view's file,
//! `distance/<area>.toml` in a mod folder (`kjk_game::distance_file`), under
//! Enhanced lighting. Classic lighting and an area without the file look as
//! before.
//!
//! The land is worked out on a thread of its own while the area loads (`land`),
//! and kept in the store for the next load (`kept`). It is then a mesh of few
//! triangles that keep its outline, a picture of its slopes and colours, and
//! one small shader (`far_land.wesl`).
//! `KJK_DISTANCE=off` hides it, for a benchmark. The perf server can change
//! that while kjk runs.

use std::sync::{Arc, Mutex, OnceLock};
use std::thread::JoinHandle;

use bevy::asset::{RenderAssetUsages, uuid_handle};
use bevy::image::{ImageAddressMode, ImageSampler, ImageSamplerDescriptor};
use bevy::light::{NotShadowCaster, NotShadowReceiver};
use bevy::mesh::{Indices, PrimitiveTopology};
use bevy::prelude::*;
use bevy::render::render_resource::{
    AsBindGroup, Extent3d, ShaderType, TextureDimension, TextureFormat,
};
use bevy::shader::ShaderRef;
use distance::area::Area;
use distance::ground::Ground;
use kjk_game::area_builds::AreaBuilder;
use kjk_game::distance_file::{self, Distance};
use kjk_game::lifecycle_view::SceneCamera;
use kjk_game::rolloff::{LightingMode, linear_main_active};
use kjk_game::scene::{PrimaryScene, SceneSpawn};
use kjk_game::sky_now::{Reader, SkyNow, SkySet};
use kjk_game::viewer::{LoadedScene, Placed, RoomView};

mod country;
mod kept;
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
        game_render::warmup::register_stand_ins(app, WARMUP_KIND, 0, stand_in);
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

/// The land while a thread still works on it, and then the land.
struct Making {
    land: OnceLock<Option<AreaLand>>,
    thread: Mutex<Option<JoinHandle<Option<AreaLand>>>>,
}

impl Making {
    /// The land, for which this waits when it is not finished. `None` when it
    /// could not be made.
    fn land(&self) -> Option<&AreaLand> {
        let finished = || {
            let thread = self.thread.lock().ok()?.take()?;
            thread
                .join()
                .unwrap_or_else(|panic| std::panic::resume_unwind(panic))
        };
        self.land.get_or_init(finished).as_ref()
    }
}

/// Everything of the area that its land is made from.
struct Work {
    folder: std::path::PathBuf,
    file: Distance,
    area_data: Arc<kjk_game::area_data::AreaData>,
    /// The area's rooms, and their models alone.
    rooms: Vec<RoomView>,
    models: Vec<Placed>,
    entry: Option<[f32; 3]>,
    /// The way toward the area's first sun (game space).
    sun: Option<Vec3>,
    look: Option<Arc<kjk_game::look_file::Look>>,
}

impl Work {
    fn of(scene: &LoadedScene, folder: std::path::PathBuf, file: Distance) -> Work {
        let mut models = Vec::new();
        let rooms = (scene.rooms.iter())
            .map(|room| RoomView {
                name: room.name.clone(),
                model: room.model.map(|index| {
                    models.push(scene.models[index].clone());
                    models.len() - 1
                }),
                visible: Vec::new(),
                sees_all: room.sees_all,
                floor: room.floor.clone(),
                floor_error: room.floor_error.clone(),
            })
            .collect();
        Work {
            folder,
            file,
            area_data: scene.area_data.clone(),
            rooms,
            models,
            entry: scene.entry.map(|(at, _)| at),
            sun: first_sun(scene),
            look: scene.look.clone(),
        }
    }
}

/// The land's meshes, made while the area loads.
struct AreaLand {
    parts: Vec<Part>,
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
    cover: Option<distance_file::Cover>,
    /// The file's haze, when the area keeps its own fog.
    haze: Option<distance_file::Haze>,
}

/// Meshes that are drawn with the same pictures.
struct Part {
    pieces: Vec<land::Piece>,
    /// The colours, and how the light falls or how the ground slopes.
    pictures: Option<[Image; 2]>,
    /// The land's heights, in which its water finds what it mirrors.
    heights: Option<Image>,
    polar: Polar,
}

/// Where the land's pictures have a place (`land::Picture`). All 0 for what
/// has none, or texture coordinates of its own.
#[derive(Clone, Copy, Debug, Default, PartialEq, ShaderType)]
struct Polar {
    /// xy the middle (game space), z the number of rings, w of columns.
    middle: Vec4,
    /// x the radius where each band of rings starts, y its first ring, z the
    /// logarithm of how much wider each ring is than the last.
    bands: [Vec4; 4],
}

/// The most triangles that a far view should have, all the way round and in
/// one view. A pixel of the far land is worth no more.
const MOST_TRIANGLES: usize = 40_000;
const MOST_IN_VIEW: usize = 20_000;

/// The most triangles that one view of the game's camera holds (a wide
/// screen, with the camera's widest angle), and all of them.
fn count(parts: &[Part], middle: Vec2) -> (usize, usize) {
    const WAYS: usize = 72;
    const VIEW: usize = 22;
    let mut round = [0_usize; WAYS];
    for piece in parts.iter().flat_map(|part| &part.pieces) {
        for corners in piece.indices.as_chunks::<3>().0 {
            let at = corners
                .iter()
                .map(|i| piece.positions[*i as usize])
                .sum::<Vec3>()
                / 3.0;
            let way = (at.truncate() - middle)
                .to_angle()
                .rem_euclid(std::f32::consts::TAU);
            round[(way / std::f32::consts::TAU * WAYS as f32) as usize % WAYS] += 1;
        }
    }
    let view = |from: usize| (from..from + VIEW).map(|way| round[way % WAYS]).sum();
    ((0..WAYS).map(view).max().unwrap_or(0), round.iter().sum())
}

/// Starts the land's thread. The area's load goes on meanwhile, and `spawn`
/// takes the land.
fn build(scene: &LoadedScene, _: vfs::Game) -> Option<Arc<dyn std::any::Any + Send + Sync>> {
    let mods: Vec<&std::path::Path> = scene.area_data.mod_dirs().collect();
    let area = scene.area_data.area();
    let (folder, file) = distance_file::find(mods.into_iter(), area)?
        .inspect_err(|why| warn!("far land: {area}: {why}"))
        .ok()?;
    let work = Work::of(scene, folder, file);
    let thread = std::thread::spawn(move || {
        finish(&work)
            .inspect_err(|why| warn!("far land: {}: {why}", work.area_data.area()))
            .ok()
    });
    Some(Arc::new(Making {
        land: OnceLock::new(),
        thread: Mutex::new(Some(thread)),
    }))
}

/// The meshes and the pictures of the land of `work`.
fn make(work: &Work, wind: Option<Vec2>) -> Result<kept::Made, String> {
    let Work {
        folder,
        file,
        area_data,
        ..
    } = work;
    let area = Area {
        game: String::new(),
        module: area_data.area().to_string(),
        // Without an entry, the first corner of the floor. It may belong to a
        // scrap of floor that joins nothing.
        entry: work
            .entry
            .or_else(|| {
                (work.rooms.iter())
                    .flat_map(|room| &room.floor)
                    .flatten()
                    .next()
                    .copied()
            })
            .map_or(Vec3::ZERO, Vec3::from_array),
        entry_bearing: 0.0,
        rooms: distance::area::rooms(&work.rooms, &work.models, area_data, &|_| None)?,
    };
    let ground = Ground::with(&area, &file.edge.ground)?;
    let Some(land) = file.land.as_ref() else {
        return Err("the file has no [land]".into());
    };
    let built = built(folder, file)?;
    let more: Vec<[Vec3; 3]> = built
        .iter()
        .filter(|(ground, _)| *ground)
        .flat_map(|(_, part)| &part.pieces)
        .flat_map(|piece| {
            let corner = |i: &u32| piece.positions[*i as usize];
            (piece.indices.as_chunks::<3>().0.iter())
                .map(move |corners| corners.each_ref().map(corner))
        })
        .collect();
    let shaped =
        land::shape(&area, &ground, file, wind, &more, work.sun).ok_or("the file has no land")?;
    let shaper = land::Shaper::new(land, &ground, file);
    let strays = shaped.strays_px;
    let picture = shaped.picture;
    let mut parts = vec![Part {
        pieces: shaped.pieces,
        polar: Polar {
            middle: Vec4::new(
                picture.middle.x,
                picture.middle.y,
                picture.high as f32,
                picture.wide as f32,
            ),
            bands: picture
                .bands
                .map(|[from, ring, grows]| Vec4::new(from, ring, grows, 0.0)),
        },
        pictures: Some(pictures_of(&picture)),
        heights: land.cover.map(|_| heights_of(&picture)),
    }];
    let mut marks: Vec<land::Piece> = Vec::new();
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
            let placed: Vec<Vec3> = (mesh.positions.iter())
                .map(|p| frame.transform_point3(Vec3::from_array(*p)))
                .collect();
            let [r, g, b] = *mark.parts.get(&mesh.material).unwrap_or(&mark.colour);
            let colour = [r, g, b, f32::from(u8::from(mark.layers))];
            for corners in land::lighter(&placed, &mesh.indices, mark.distance_m) {
                let first = piece.positions.len() as u32;
                let face = (corners[1] - corners[0]).cross(corners[2] - corners[0]);
                piece.positions.extend(corners);
                piece.normals.extend([face.normalize_or(Vec3::Z); 3]);
                piece.colours.extend([colour; 3]);
                piece.indices.extend([first, first + 1, first + 2]);
            }
        }
        piece.haze = Some(mark.haze);
        marks.push(piece);
    }
    marks.extend(shaper.on_cliffs());
    parts.push(Part {
        pieces: marks,
        pictures: None,
        heights: None,
        polar: Polar::default(),
    });
    parts.extend(built.into_iter().map(|(_, part)| part));
    Ok(kept::Made {
        parts,
        strays_px: strays,
    })
}

/// The land of `work`, from the store when it is there.
fn finish(work: &Work) -> Result<AreaLand, String> {
    let started = std::time::Instant::now();
    let wind = (work.area_data.ground())
        .filter(|ground| ground.dunes.is_none())
        .map(|ground| Vec2::from_array(ground.sand_wind))
        .filter(|wind| wind.length() > 0.0);
    let file = &work.file;
    let Some(land) = file.land.as_ref() else {
        return Err("the file has no [land]".into());
    };
    let (kept::Made { parts, strays_px }, was_kept) =
        kept::get_or_make(kept::key(work, wind), || make(work, wind))?;
    let middle = (parts.first()).map_or(Vec2::ZERO, |part| part.polar.middle.truncate().truncate());
    let of_land = count(&parts[..parts.len().min(2)], middle);
    let (in_view, all) = count(&parts, middle);
    info!(
        "far land: {all} triangles, at most {in_view} in one view. The land and its {} landmarks \
         have {} of them, at most {} in one view. The outline strays by {strays_px:.1} pixels. \
         {} in {} ms",
        file.landmarks.len(),
        of_land.1,
        of_land.0,
        if was_kept {
            "Read from the store"
        } else {
            "Worked out"
        },
        started.elapsed().as_millis()
    );
    if all > MOST_TRIANGLES || in_view > MOST_IN_VIEW {
        warn!(
            "far land: too many triangles. A far view should have at most {MOST_TRIANGLES}, and \
             {MOST_IN_VIEW} in one view. Lower `triangles` in its [land], or its models"
        );
    }
    let wind = (work.look.as_deref())
        .and_then(|look| look.table.get("weather"))
        .and_then(|weather| kjk_game::look_file::vec2(weather.as_table()?, "wind"))
        .map_or(Vec2::from_array(land.ripples.wind), Vec2::from_array);
    Ok(AreaLand {
        parts,
        sand: Vec4::new(
            land.ripples.length_m[0].max(0.5),
            land.ripples.length_m[1].max(0.5),
            land.ripples.steep,
            wind.to_angle(),
        ),
        plain: land.base_m,
        streaks: land.ripples.streaks,
        cover: land.cover,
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

/// The way toward the area's first sun (game space).
fn first_sun(scene: &LoadedScene) -> Option<Vec3> {
    let way = scene.sky.suns().first?.way;
    Some(Vec3::new(way.x, -way.z, way.y))
}

/// A picture of the land with one texel for each place of its rings.
fn ring_image([width, height]: [u32; 2], data: Vec<u8>, format: TextureFormat) -> Image {
    let size = Extent3d {
        width,
        height,
        depth_or_array_layers: 1,
    };
    let usage = RenderAssetUsages::RENDER_WORLD;
    let mut image = Image::new(size, TextureDimension::D2, data, format, usage);
    image.sampler = ImageSampler::Descriptor(ImageSamplerDescriptor {
        address_mode_u: ImageAddressMode::Repeat,
        address_mode_v: ImageAddressMode::ClampToEdge,
        ..ImageSamplerDescriptor::linear()
    });
    image
}

fn heights_of(picture: &land::Picture) -> Image {
    let data = (picture.heights.iter())
        .flat_map(|z| half::f16::from_f32(*z).to_le_bytes())
        .collect();
    ring_image([picture.wide, picture.high], data, TextureFormat::R16Float)
}

/// The land's two pictures for the shader.
fn pictures_of(picture: &land::Picture) -> [Image; 2] {
    let make = |data, format| ring_image([picture.wide, picture.high], data, format);
    let half = |v: f32| half::f16::from_f32(v).to_le_bytes();
    let slopes = (picture.normals.iter().zip(&picture.off).zip(&picture.sun))
        .flat_map(|((n, off), sun)| [n.x, n.y, *off, *sun])
        .flat_map(half)
        .collect();
    [
        make(
            picture.colours.as_flattened().to_vec(),
            TextureFormat::Rgba8Unorm,
        ),
        make(slopes, TextureFormat::Rgba16Float),
    ]
}

/// A picture of what is built, with its smaller copies. Its numbers are
/// stored levels, and the shader decodes them.
fn read_picture(path: &std::path::Path) -> Result<Image, String> {
    let wrong = |why: String| format!("{}: {why}", path.display());
    let bytes = std::fs::read(path).map_err(|error| wrong(error.to_string()))?;
    let mut level = image::load_from_memory(&bytes)
        .map_err(|error| wrong(error.to_string()))?
        .to_rgba8();
    let (width, height) = level.dimensions();
    let levels = width.min(height).max(1).ilog2().clamp(1, 7);
    let mut data = level.as_raw().clone();
    for _ in 1..levels {
        let (wide, high) = (level.width() / 2, level.height() / 2);
        level = image::imageops::resize(&level, wide, high, image::imageops::FilterType::Triangle);
        data.extend_from_slice(level.as_raw());
    }
    Ok(built_image([width, height], levels, data))
}

/// A picture of what is built, from the bytes of all its copies.
fn built_image([width, height]: [u32; 2], levels: u32, data: Vec<u8>) -> Image {
    let size = Extent3d {
        width,
        height,
        depth_or_array_layers: 1,
    };
    let mut image = Image::new_uninit(
        size,
        TextureDimension::D2,
        TextureFormat::Rgba8Unorm,
        RenderAssetUsages::RENDER_WORLD,
    );
    image.data = Some(data);
    image.texture_descriptor.mip_level_count = levels;
    image.sampler = ImageSampler::Descriptor(ImageSamplerDescriptor {
        anisotropy_clamp: 4,
        ..ImageSamplerDescriptor::linear()
    });
    image
}

/// The far buildings and the ground of `file`, one piece for each mesh, and
/// whether it is ground.
fn built(folder: &std::path::Path, file: &Distance) -> Result<Vec<(bool, Part)>, String> {
    let mut parts = Vec::new();
    for built in &file.built {
        let path = folder.join(&built.model);
        let wrong = |why: String| format!("{}: {why}", path.display());
        let bytes = std::fs::read(&path).map_err(|error| wrong(error.to_string()))?;
        let mut pieces = Vec::new();
        for mesh in kjk_game::model_glb::read_glb(&bytes).map_err(wrong)? {
            let corners = mesh.positions.len();
            if mesh.normals.len() != corners || mesh.uv1.len() != corners {
                return Err(wrong("it needs normals and texture coordinates".into()));
            }
            pieces.push(land::Piece {
                positions: mesh.positions.into_iter().map(Vec3::from_array).collect(),
                normals: mesh.normals.into_iter().map(Vec3::from_array).collect(),
                colours: vec![[1.0, 1.0, 1.0, 0.0]; corners],
                indices: mesh.indices,
                haze: Some(built.haze),
                uvs: mesh.uv1,
            });
        }
        let picture = read_picture(&folder.join(&built.picture))?;
        let light = read_picture(&folder.join(&built.light))?;
        parts.push((
            built.ground,
            Part {
                pieces,
                pictures: Some([picture, light]),
                heights: None,
                polar: Polar::default(),
            },
        ));
    }
    Ok(parts)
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
    cover: Vec4,
    glow: Vec4,
    water: Vec4,
    mist: Vec4,
    dapple: Vec4,
    rows: Vec4,
    clouded: Vec4,
    polar: Polar,
}

#[derive(Asset, TypePath, AsBindGroup, Clone, Debug)]
struct LandMaterial {
    #[uniform(0)]
    params: LandParams,
    #[texture(1)]
    #[sampler(2)]
    sky: Handle<Image>,
    #[texture(3)]
    #[sampler(4)]
    picture: Option<Handle<Image>>,
    #[texture(5)]
    light: Option<Handle<Image>>,
    /// The shade of the clouds on the land.
    #[texture(6)]
    clouds: Handle<Image>,
    #[texture(7)]
    heights: Option<Handle<Image>>,
}

/// What the warm-up calls the far land's meshes.
const WARMUP_KIND: &str = "far_land";

fn stand_in(_words: &[&str], entity: Entity, world: &mut World) {
    let material = world
        .resource_mut::<Assets<LandMaterial>>()
        .add(LandMaterial {
            params: LandParams::default(),
            sky: SKY_TABLE,
            picture: None,
            light: None,
            clouds: kjk_game::cloud_shade::CLOUD_SHADE,
            heights: None,
        });
    world.entity_mut(entity).insert(MeshMaterial3d(material));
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

    /// Both sides are drawn. When the mesh loses triangles, a few behind a
    /// crest turn over, and one that is not drawn leaves a hole to the sky.
    fn specialize(
        _pipeline: &bevy::pbr::MaterialPipeline,
        descriptor: &mut bevy::render::render_resource::RenderPipelineDescriptor,
        _layout: &bevy::mesh::MeshVertexBufferLayoutRef,
        _key: bevy::pbr::MaterialPipelineKey<Self>,
    ) -> Result<(), bevy::render::render_resource::SpecializedMeshPipelineError> {
        descriptor.primitive.cull_mode = None;
        Ok(())
    }
}

#[derive(Component)]
struct FarLand;

fn mesh_of(piece: &land::Piece) -> Mesh {
    let mut mesh = plain_mesh_of(piece);
    if let Some(haze) = piece.haze {
        let every = vec![[haze, 0.0]; piece.positions.len()];
        mesh.insert_attribute(Mesh::ATTRIBUTE_UV_0, every);
    }
    if !piece.uvs.is_empty() {
        mesh.insert_attribute(Mesh::ATTRIBUTE_UV_1, piece.uvs.clone());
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
    primary: PrimaryScene,
    lighting: Option<Res<LightingMode>>,
    old: Query<Entity, With<FarLand>>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<LandMaterial>>,
    mut images: ResMut<Assets<Image>>,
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
    let made = (scene.builds.get::<Making>())
        .filter(|_| enhanced)
        .and_then(Making::land);
    let (Some(land), Some(root), true) = (made, primary.root(), enhanced) else {
        return;
    };
    for part in &land.parts {
        let [picture, light] = match &part.pictures {
            Some(pictures) => pictures
                .each_ref()
                .map(|picture| Some(images.add(picture.clone()))),
            None => [None, None],
        };
        let material = materials.add(LandMaterial {
            params: LandParams {
                polar: part.polar,
                ..default()
            },
            sky: SKY_TABLE,
            picture,
            light,
            clouds: kjk_game::cloud_shade::CLOUD_SHADE,
            heights: part.heights.clone().map(|heights| images.add(heights)),
        });
        for piece in &part.pieces {
            let drawn = commands
                .spawn((
                    FarLand,
                    // The land belongs to no room. Without this mark, a piece
                    // of it that touches only hidden rooms is left out
                    // (`entity_cull`), and the sky shows through the hills.
                    kjk_game::scene::RoomPart(usize::MAX),
                    game_render::warmup::WarmupMesh(&[WARMUP_KIND]),
                    Mesh3d(meshes.add(mesh_of(piece))),
                    MeshMaterial3d(material.clone()),
                    Transform::IDENTITY,
                    Visibility::Inherited,
                    NotShadowCaster,
                    NotShadowReceiver,
                    Name::new("far land"),
                ))
                .id();
            commands.entity(root).add_child(drawn);
        }
    }
}

/// Hands the suns, the soft light and the haze now to the land's shader, and
/// hides the land while `KJK_DISTANCE` is `off`.
fn follow(
    now: Res<SkyNow>,
    primary: PrimaryScene,
    lighting: Option<Res<LightingMode>>,
    cameras: Query<&Msaa, SceneCamera>,
    mut lands: Query<(&MeshMaterial3d<LandMaterial>, &mut Visibility), With<FarLand>>,
    mut materials: ResMut<Assets<LandMaterial>>,
) {
    let Some(scene) = primary.get().filter(|_| !lands.is_empty()) else {
        return;
    };
    static OFF: kjk_game::live_env::Cached<bool> = kjk_game::live_env::Cached::new();
    let off = OFF.get(|| kjk_game::live_env::var("KJK_DISTANCE").as_deref() == Some("off"));
    let suns = now.suns(Reader::FarLand);
    let [(way1, sun1), (way2, sun2)] = suns.packed();
    let soft = (now.file().and_then(|sky| sky.soft_light)).map_or(Vec3::splat(0.02), |soft| {
        Vec3::from_array(soft.map(|v| v as f32)).powf(kjk_game::stored_fill::GAMMA)
    });
    let Some(land) = scene.builds.get::<Making>().and_then(Making::land) else {
        return;
    };
    let fog = (scene.area_light().fog).map(|fog| kjk_game::lights::Fog {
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
    let air = (fog.and_then(|fog| fog.haze)).map(|haze| {
        let mut shimmer = haze.shimmer;
        if (scene.look.as_deref()).is_some_and(|look| look.heat().is_some()) {
            // The strip under far things bends nothing, so it stays.
            shimmer.strength = 0.0;
        }
        (haze.drift, shimmer)
    });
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
            (now.file().and_then(|sky| sky.fog_colour))
                .map_or(Vec3::from_array(fog.color), |own| {
                    Vec3::from_array(own.map(|part| part as f32))
                })
                .extend(fog.haze.map_or(0.0, |haze| haze.low_most))
        }),
        fog_range: fog.map_or(Vec4::new(1e9, 2e9, 0.0, 0.0), |fog| {
            let (low, thin) = fog
                .haze
                .map_or((0.0, 0.0), |haze| (haze.low_m, haze.thin_m));
            Vec4::new(fog.near, fog.far, low, thin)
        }),
        more: Vec4::new(
            if now.calculated().is_some() { 1.0 } else { 0.0 },
            if scene.sky.cloud_shade() { 1.0 } else { 0.0 },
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
        cover: (land.cover).map_or(Vec4::ZERO, |cover| {
            Vec4::new(
                1.0,
                cover.waves.clamp(0.0, 1.0),
                cover.drift_m.max(1.0),
                land.wind,
            )
        }),
        glow: (land.cover).map_or(Vec4::ZERO, |cover| {
            let colour = Vec3::from_array(cover.glow_colour);
            colour.powf(kjk_game::stored_fill::GAMMA).extend(cover.glow)
        }),
        water: (land.cover).map_or(Vec4::ZERO, |cover| {
            Vec3::from_array(cover.water)
                .powf(kjk_game::stored_fill::GAMMA)
                .extend(0.0)
        }),
        dapple: (land.cover).map_or(Vec4::ZERO, |cover| {
            Vec4::new(
                cover.dapple.clamp(0.0, 1.0),
                cover.dapple_m.max(10.0),
                cover.dapple_speed,
                0.0,
            )
        }),
        rows: (fog.and_then(|fog| fog.haze)).map_or(Vec4::ZERO, |haze| {
            let air = haze.air;
            Vec4::new(
                air.most.clamp(0.0, 1.0),
                air.from_m,
                air.half_m.max(1.0),
                0.0,
            )
        }),
        clouded: (fog.and_then(|fog| fog.haze)).map_or(Vec4::ONE, |haze| {
            Vec3::from_array(haze.air.clouds).extend(0.0)
        }),
        mist: (fog.and_then(|fog| fog.haze)).map_or(Vec4::ZERO, |haze| {
            let [from, to] = haze.mist.from_m;
            let most = haze.mist.most.clamp(0.0, 1.0);
            Vec4::new(most, haze.mist.wide_m.max(1.0), from, to.max(from + 1.0))
        }),
        polar: Polar::default(),
    };
    for (material, mut visibility) in &mut lands {
        visibility.set_if_neq(if off {
            Visibility::Hidden
        } else {
            Visibility::Inherited
        });
        let Some(polar) = materials
            .get(&material.0)
            .map(|material| material.params.polar)
        else {
            continue;
        };
        let params = LandParams { polar, ..params };
        if (materials.get(&material.0)).is_some_and(|material| material.params != params)
            && let Some(mut material) = materials.get_mut(&material.0)
        {
            material.params = params;
        }
    }
}
