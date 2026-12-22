//! Impostors drawn in an area (`kjk_game::impostor`), and the tree
//! background that places them (`kjk_game::impostor_band`).
//!
//! An area with a background file draws its band of trees under Enhanced
//! lighting, from the bakes of its impostor kinds. Each tree is one card
//! that turns to the camera (`impostor.wesl`). The card shows the three
//! baked views nearest the camera's direction, blended by how near each
//! is, and lines them up by their depth. KOTOR's strips that the band takes
//! the place of (`scene::BackgroundStrip`) are hidden while the band is
//! drawn.
//!
//! The band is not drawn under Classic lighting, nor without a background
//! file, nor for a kind whose bake is missing or stale. Each such kind is
//! named once in the log, with the command that bakes it. KOTOR's strips
//! are drawn as before wherever the band is not.
//!
//! A room's trees show when the room shows (`Culling::shows`), as the
//! strip they stand behind did. The trees a file places by hand show with
//! every room.

// `SHADERS` checks the shader for the look-dev build's spare slots while
// this crate compiles.
#![allow(long_running_const_eval)]

use std::sync::Arc;

use bevy::asset::RenderAssetUsages;
use bevy::camera::primitives::Aabb;
use bevy::camera::visibility::NoAutoAabb;
use bevy::image::{ImageAddressMode, ImageFilterMode, ImageSampler, ImageSamplerDescriptor};
use bevy::mesh::{
    Indices, MeshVertexAttribute, MeshVertexBufferLayoutRef, PrimitiveTopology, VertexFormat,
};
use bevy::pbr::{MaterialPipeline, MaterialPipelineKey};
use bevy::prelude::*;
use bevy::render::render_resource::{
    AsBindGroup, Extent3d, RenderPipelineDescriptor, ShaderType, SpecializedMeshPipelineError,
    TextureDimension, TextureFormat,
};
use bevy::render::storage::ShaderBuffer;
use bevy::shader::ShaderRef;
use console::AnimationTime;
use kjk_game::area_builds::AreaBuilder;
use kjk_game::impostor::{self, BakeInfo};
use kjk_game::impostor_band::{self, Band, Strip, Tree};
use kjk_game::scene::{self, BackgroundStrip, Culling, SceneContent, SceneRoot};
use kjk_game::viewer::LoadedScene;

pub const SHADERS: &[kjk_game::shader_checks::SystemShader] =
    &[kjk_game::system_shader!("impostor.wesl")];

/// Each corner of a tree's card: x and y the corner (-1 or 1), z the
/// tree's turn about Z (radians), w its scale.
const CORNER: MeshVertexAttribute =
    MeshVertexAttribute::new("Impostor_Corner", 0x4b4a_4b01, VertexFormat::Float32x4);

pub const SYSTEM: kjk_game::systems::SystemCrate = kjk_game::systems::SystemCrate {
    name: "impostors",
    plugin: |app| {
        app.add_plugins(ImpostorPlugin);
    },
    shaders: SHADERS,
    area_builders: &[AreaBuilder {
        name: "tree background",
        after: &[],
        build: build_band,
    }],
    vertex_attributes: &[("impostor corner", CORNER)],
    probes: &[],
};

struct ImpostorPlugin;

impl Plugin for ImpostorPlugin {
    fn build(&self, app: &mut App) {
        game_render::extract_gates::gate_material::<ImpostorMaterial>(app);
        app.add_plugins(MaterialPlugin::<ImpostorMaterial>::default())
            .add_systems(
                Update,
                spawn
                    .after(scene::SceneSpawn)
                    .before(kjk_game::pipelines::WarmupStart),
            )
            .add_systems(
                Update,
                (
                    show.after(scene::RoomsCulled),
                    tick,
                    follow_sun.after(spawn),
                ),
            );
    }
}

/// An area's band, made while the area loads.
pub struct AreaBand {
    pub band: Band,
    /// The band's kinds (`Band::kind_names`), each with its bake when it is
    /// there and fresh.
    pub kinds: Vec<(String, Option<KindBake>)>,
    pub trees: Vec<Tree>,
}

/// A kind's bake as the band draws it: its numbers and its two atlases.
pub struct KindBake {
    pub info: BakeInfo,
    atlases: std::sync::Mutex<Atlases>,
}

/// A kind's colour and normal atlases. They are made with their mipmaps
/// when the band is made, and handed to the asset store the first time the
/// band is spawned. Every later spawn draws with the same images.
///
/// The band used to keep the decoded bake for as long as the area was
/// loaded, and every spawn made both atlases again with their mipmaps and
/// uploaded them as new images. A scene change, a light view and a change
/// of the band's files each spawn the band. In 402dxn the full bakes are
/// about 1.9 GB decoded, so the band held that much in main memory all the
/// time, and each spawn added about 2.5 GB more until the old images were
/// freed.
struct Atlases {
    /// The images not handed over yet.
    made: Option<[Image; 2]>,
    /// The images in the asset store.
    handles: Option<[Handle<Image>; 2]>,
}

impl KindBake {
    fn new(loaded: impostor::Loaded) -> Self {
        let impostor::Loaded {
            info,
            color,
            normal,
        } = loaded;
        let made = [
            atlas_image(color, info.frame_px, info.frames),
            atlas_image(normal, info.frame_px, info.frames),
        ];
        Self {
            info,
            atlases: std::sync::Mutex::new(Atlases {
                made: Some(made),
                handles: None,
            }),
        }
    }

    /// The colour and normal atlases' images, handed to `images` the first
    /// time.
    fn images(&self, images: &mut Assets<Image>) -> Option<[Handle<Image>; 2]> {
        let mut atlases = self
            .atlases
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if atlases.handles.is_none()
            && let Some([color, normal]) = atlases.made.take()
        {
            atlases.handles = Some([images.add(color), images.add(normal)]);
        }
        atlases.handles.clone()
    }
}

/// Reads the area's background file and its kinds' bakes, and places the
/// trees along the strips. None without a background file.
fn build_band(
    scene: &LoadedScene,
    _game: vfs::Game,
) -> Option<Arc<dyn std::any::Any + Send + Sync>> {
    make_band(scene).map(|band| band as Arc<dyn std::any::Any + Send + Sync>)
}

/// The area's band, from its background file and its kinds' bakes as they
/// are now.
fn make_band(scene: &LoadedScene) -> Option<Arc<AreaBand>> {
    let area_data = &scene.area_data;
    let mods: Vec<&std::path::Path> = area_data.mod_dirs().collect();
    let area = area_data.area();
    let (_, band) = match impostor_band::find(mods.iter().copied(), area)? {
        Ok(found) => found,
        Err(why) => {
            warn!("tree background: {why}; KOTOR's strips are drawn");
            return None;
        }
    };
    let kinds = band
        .kind_names()
        .into_iter()
        .map(|name| {
            let loaded = match impostor::find_kind(mods.iter().copied(), &name) {
                None => {
                    warn!("tree background: {area}: no mod folder has impostors/{name}.toml, so the kind {name} is not drawn");
                    None
                }
                Some(Err(why)) => {
                    warn!("tree background: {area}: {why}, so the kind {name} is not drawn");
                    None
                }
                Some(Ok(kind)) => match impostor::load(&kind, &mods, area) {
                    Ok(loaded) => Some(KindBake::new(loaded)),
                    Err(why) => {
                        warn!("tree background: {area}: {why}");
                        None
                    }
                },
            };
            (name, loaded)
        })
        .collect();
    let mut strips = Vec::new();
    for (room, view) in scene.rooms.iter().enumerate() {
        let Some(placed) = view.model.map(|index| &scene.models[index]) else {
            continue;
        };
        let rest = scene::node_rest_transforms(&placed.ir.nodes);
        let frame = scene::placement(placed);
        let mut triangles = Vec::new();
        for part in &placed.ir.meshes {
            let node = placed
                .ir
                .nodes
                .get(part.node)
                .map_or("", |n| n.name.as_str());
            if !band.is_strip(node) {
                continue;
            }
            let to_game = frame * rest.get(part.node).copied().unwrap_or(Mat4::IDENTITY);
            let at =
                |i: u32| to_game.transform_point3(Vec3::from_array(part.positions[i as usize]));
            for &[a, b, c] in part.indices.as_chunks::<3>().0 {
                if [a, b, c]
                    .iter()
                    .all(|&i| (i as usize) < part.positions.len())
                {
                    triangles.push([at(a), at(b), at(c)]);
                }
            }
        }
        if !triangles.is_empty() {
            strips.push(Strip { room, triangles });
        }
    }
    let floor: Vec<[Vec3; 3]> = scene
        .rooms
        .iter()
        .flat_map(|room| room.floor.iter().map(|t| t.map(Vec3::from_array)))
        .collect();
    let trees = impostor_band::place(&band, &strips, &floor);
    info!(
        "tree background: {area}: {} trees along {} strips, kinds {}",
        trees.len(),
        strips.len(),
        band.kind_names().join(", ")
    );
    Some(Arc::new(AreaBand { band, kinds, trees }))
}

/// A print of the files the band reads, by their names, sizes and times:
/// every file in the mods' `background/` and `impostors/` folders. A change
/// of it makes the band again while the area stays loaded, so a saved
/// background file or a fresh bake shows without loading the area again.
fn files_print(scene: &LoadedScene) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    for root in scene.area_data.mod_dirs() {
        for folder in [impostor_band::FOLDER, impostor::FOLDER] {
            let Ok(entries) = std::fs::read_dir(root.join(folder)) else {
                continue;
            };
            let mut found: Vec<(String, u64, Option<std::time::SystemTime>)> = entries
                .flatten()
                .filter_map(|entry| {
                    let meta = entry.metadata().ok()?;
                    Some((
                        entry.file_name().to_string_lossy().into_owned(),
                        meta.len(),
                        meta.modified().ok(),
                    ))
                })
                .collect();
            found.sort();
            root.hash(&mut hasher);
            found.hash(&mut hasher);
        }
    }
    hasher.finish()
}

/// What the band was last spawned from: the print of its files, when they
/// were last looked at, and the band made from them.
#[derive(Default)]
struct Watch {
    print: Option<u64>,
    looked: f32,
    band: Option<Arc<AreaBand>>,
}

/// How often (seconds) the band's files are looked at.
const LOOK_EVERY_S: f32 = 0.5;

/// The impostor card's numbers.
#[derive(Clone, Copy, Debug, Default, ShaderType)]
pub struct ImpostorParams {
    /// x views per side, y the sphere's radius (metres), z the pixels of a
    /// view's side, w 1 when the area has fog.
    pub grid: Vec4,
    /// xyz the sphere's centre from the pivot (metres), w the model's
    /// height over the pivot.
    pub centre: Vec4,
    /// rgb what the colour is multiplied by, w how much the light's way
    /// shades it.
    pub light: Vec4,
    pub fog_color: Vec4,
    /// x where the fog starts, y where it is whole (metres), z the most of
    /// it a tree takes.
    pub fog_range: Vec4,
    /// xy the wind (game space), z how far a 20 m tree's top leans in a full
    /// gust (metres).
    pub wind: Vec4,
    /// xyz the way toward the first sun of the area's sky file (game space),
    /// w 1 when there is one.
    pub sun: Vec4,
}

#[derive(Asset, TypePath, AsBindGroup, Clone, Debug)]
pub struct ImpostorMaterial {
    #[uniform(0)]
    pub params: ImpostorParams,
    #[texture(1)]
    #[sampler(2)]
    pub color: Handle<Image>,
    #[texture(3)]
    pub normal: Handle<Image>,
    /// x the sway's clock (seconds), y its reading the frame before, z 1
    /// when the main pass is linear.
    #[storage(4, read_only)]
    pub clock: Handle<ShaderBuffer>,
    /// The weather's fog now (`rain::RAIN_MAP_PARAMS`), so the band is fogged
    /// as the area's surfaces are while it rains.
    #[storage(5, read_only)]
    pub rain_map_params: Handle<ShaderBuffer>,
}

impl Material for ImpostorMaterial {
    fn vertex_shader() -> ShaderRef {
        ShaderRef::Handle(SHADERS[0].handle())
    }

    fn fragment_shader() -> ShaderRef {
        ShaderRef::Handle(SHADERS[0].handle())
    }

    fn prepass_vertex_shader() -> ShaderRef {
        ShaderRef::Handle(SHADERS[0].handle())
    }

    fn prepass_fragment_shader() -> ShaderRef {
        ShaderRef::Handle(SHADERS[0].handle())
    }

    fn alpha_mode(&self) -> AlphaMode {
        AlphaMode::Mask(0.5)
    }

    fn specialize(
        _pipeline: &MaterialPipeline,
        descriptor: &mut RenderPipelineDescriptor,
        layout: &MeshVertexBufferLayoutRef,
        _key: MaterialPipelineKey<Self>,
    ) -> Result<(), SpecializedMeshPipelineError> {
        let vertex_layout = layout.0.get_layout(&[
            Mesh::ATTRIBUTE_POSITION.at_shader_location(0),
            CORNER.at_shader_location(1),
            Mesh::ATTRIBUTE_UV_0.at_shader_location(2),
        ])?;
        descriptor.vertex.buffers = vec![vertex_layout];
        descriptor.primitive.cull_mode = None;
        Ok(())
    }
}

/// A band's meshes: its kind and its room (none for the trees placed by
/// hand).
#[derive(Component)]
struct BandOf {
    room: Option<usize>,
}

/// The clock of the impostors' sway.
#[derive(Resource)]
struct Clock(Handle<ShaderBuffer>);

/// The images of a kind's two atlases, with a level of detail of their
/// own for each view, so a view never takes its neighbours' texels. The
/// levels are written one after the other into the picture's own pixels.
fn atlas_image(picture: impostor::Picture, frame_px: u32, frames: u32) -> Image {
    let side = frame_px * frames;
    let mut data = picture.rgba;
    data.reserve(data.len() / 3 + 64);
    let mut last_start = 0;
    let mut levels = 1;
    let mut px = frame_px;
    while px > 4 {
        let (from_side, to_side) = ((px * frames) as usize, (px / 2 * frames) as usize);
        let next_start = data.len();
        data.resize(next_start + to_side * to_side * 4, 0);
        let (before, next) = data.split_at_mut(next_start);
        let last = &before[last_start..];
        for y in 0..to_side {
            for x in 0..to_side {
                for c in 0..4 {
                    let at = |xx: usize, yy: usize| u32::from(last[(yy * from_side + xx) * 4 + c]);
                    let sum = at(x * 2, y * 2)
                        + at(x * 2 + 1, y * 2)
                        + at(x * 2, y * 2 + 1)
                        + at(x * 2 + 1, y * 2 + 1);
                    next[(y * to_side + x) * 4 + c] = ((sum + 2) / 4) as u8;
                }
            }
        }
        last_start = next_start;
        levels += 1;
        px /= 2;
    }
    let mut image = Image::new_uninit(
        Extent3d {
            width: side,
            height: side,
            depth_or_array_layers: 1,
        },
        TextureDimension::D2,
        TextureFormat::Rgba8Unorm,
        RenderAssetUsages::RENDER_WORLD,
    );
    image.texture_descriptor.mip_level_count = levels;
    image.data = Some(data);
    image.sampler = ImageSampler::Descriptor(ImageSamplerDescriptor {
        address_mode_u: ImageAddressMode::ClampToEdge,
        address_mode_v: ImageAddressMode::ClampToEdge,
        mag_filter: ImageFilterMode::Linear,
        min_filter: ImageFilterMode::Linear,
        mipmap_filter: ImageFilterMode::Linear,
        ..default()
    });
    image
}

/// Sample the bend along the trunk and across the crown. With only four
/// corners the entire tree shears linearly, even below the first branches.
fn band_mesh(trees: &[&Tree]) -> Mesh {
    const ROWS: u32 = 8;
    const COLS: u32 = 4;
    let count = trees.len() * ((ROWS + 1) * (COLS + 1)) as usize;
    let mut positions = Vec::with_capacity(count);
    let mut corners = Vec::with_capacity(count);
    let mut dice = Vec::with_capacity(count);
    let mut indices = Vec::with_capacity(trees.len() * (ROWS * COLS * 6) as usize);
    for tree in trees {
        for row in 0..=ROWS {
            let y = 2.0 * row as f32 / ROWS as f32 - 1.0;
            for col in 0..=COLS {
                let x = 2.0 * col as f32 / COLS as f32 - 1.0;
                let i = positions.len() as u32;
                positions.push(tree.at.to_array());
                corners.push([x, y, tree.turn, tree.scale]);
                dice.push([tree.dice, 0.0]);
                if row < ROWS && col < COLS {
                    let above = i + COLS + 1;
                    indices.extend_from_slice(&[i, i + 1, above + 1, i, above + 1, above]);
                }
            }
        }
    }
    let mut mesh = Mesh::new(
        PrimitiveTopology::TriangleList,
        RenderAssetUsages::RENDER_WORLD,
    );
    mesh.insert_attribute(Mesh::ATTRIBUTE_POSITION, positions);
    mesh.insert_attribute(CORNER, corners);
    mesh.insert_attribute(Mesh::ATTRIBUTE_UV_0, dice);
    mesh.insert_indices(Indices::U32(indices));
    mesh
}

/// The bounds of a band's trees (game space), each grown by its sphere.
fn band_bounds(trees: &[&Tree], info: &impostor::BakeInfo, lean_m: f32) -> Aabb {
    let centre = Vec3::from_array(info.centre_m);
    let (low, high) = trees
        .iter()
        .fold((Vec3::MAX, Vec3::MIN), |(low, high), tree| {
            let middle = tree.at + centre * tree.scale;
            let reach = Vec3::splat(info.radius_m * tree.scale + lean_m);
            (low.min(middle - reach), high.max(middle + reach))
        });
    Aabb::from_min_max(low, high)
}

#[allow(clippy::too_many_arguments)]
fn spawn(
    mut commands: Commands,
    scene: Option<Res<SceneContent>>,
    lighting: Option<Res<kjk_game::rolloff::LightingMode>>,
    roots: Query<Entity, With<SceneRoot>>,
    old: Query<Entity, With<BandOf>>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<ImpostorMaterial>>,
    mut images: ResMut<Assets<Image>>,
    mut buffers: ResMut<Assets<ShaderBuffer>>,
    clock: Option<Res<Clock>>,
    time: Res<Time<Real>>,
    mut spawned_enhanced: Local<Option<bool>>,
    mut watch: Local<Watch>,
) {
    let Some(scene) = scene else { return };
    let loaded = &scene.0;
    let enhanced = lighting.is_some_and(|lighting| lighting.enhanced());
    let now = time.elapsed_secs();
    let mut files_changed = false;
    if scene.is_changed() {
        watch.band = loaded.builds.shared::<AreaBand>();
        watch.print = Some(files_print(loaded));
        watch.looked = now;
    } else if now - watch.looked >= LOOK_EVERY_S {
        watch.looked = now;
        let print = files_print(loaded);
        if watch.print != Some(print) {
            watch.print = Some(print);
            watch.band = make_band(loaded);
            files_changed = true;
            info!("tree background: its files changed, so the band is made again");
        }
    }
    if !scene.is_changed() && !files_changed && *spawned_enhanced == Some(enhanced) {
        return;
    }
    *spawned_enhanced = Some(enhanced);
    for entity in &old {
        commands.entity(entity).try_despawn();
    }
    let (Some(area_band), Ok(root), true) = (watch.band.clone(), roots.single(), enhanced) else {
        return;
    };
    let clock = match clock {
        Some(clock) => clock.0.clone(),
        None => {
            let handle = buffers.add(kjk_game::shader_data::buffer_of(&Vec4::ZERO));
            commands.insert_resource(Clock(handle.clone()));
            handle
        }
    };
    let band = &area_band.band;
    // The fog as the look file sets it, as the area's surfaces have it.
    let fog = loaded.area_light().fog;
    let wind = loaded.grass.as_ref().map_or(0.0, |grass| grass.wind);
    let wind = Vec2::ONE.normalize() * wind;
    for (index, (name, bake)) in area_band.kinds.iter().enumerate() {
        let Some(bake) = bake else { continue };
        let Some([color, normal]) = bake.images(&mut images) else {
            continue;
        };
        let info = &bake.info;
        let material = materials.add(ImpostorMaterial {
            params: ImpostorParams {
                grid: Vec4::new(
                    info.frames as f32,
                    info.radius_m,
                    info.frame_px as f32,
                    if fog.is_some() { 1.0 } else { 0.0 },
                ),
                centre: Vec3::from_array(info.centre_m).extend(info.high_m[2]),
                light: Vec3::from_array(band.light).extend(band.shade),
                fog_color: fog.map_or(Vec4::ZERO, |fog| Vec3::from_array(fog.color).extend(1.0)),
                fog_range: fog.map_or(Vec4::ZERO, |fog| {
                    let [near, far] = band.fog_m.unwrap_or([fog.near, fog.far]);
                    Vec4::new(near, far, band.fog_most, 0.0)
                }),
                wind: Vec4::new(wind.x, wind.y, band.lean_m, 0.0),
                sun: Vec4::ZERO,
            },
            color,
            normal,
            clock: clock.clone(),
            rain_map_params: game_render::rain::RAIN_MAP_PARAMS,
        });
        let mut rooms: Vec<Option<usize>> = area_band
            .trees
            .iter()
            .filter(|t| t.kind == index)
            .map(|t| t.room)
            .collect();
        rooms.sort();
        rooms.dedup();
        for room in rooms {
            let trees: Vec<&Tree> = area_band
                .trees
                .iter()
                .filter(|t| t.kind == index && t.room == room)
                .collect();
            let patch = commands
                .spawn((
                    BandOf { room },
                    Mesh3d(meshes.add(band_mesh(&trees))),
                    MeshMaterial3d(material.clone()),
                    band_bounds(&trees, info, band.lean_m),
                    NoAutoAabb,
                    Transform::IDENTITY,
                    Visibility::Inherited,
                    Name::new(format!("impostors {name}")),
                ))
                .id();
            if !band.shadows {
                commands.entity(patch).insert(bevy::light::NotShadowCaster);
            }
            if let Some(room) = room {
                commands.entity(patch).insert(scene::RoomPart(room));
            }
            commands.entity(root).add_child(patch);
        }
    }
}

/// Each room's trees shown when the room is, and KOTOR's strips hidden
/// while a band is drawn.
fn show(
    culling: Res<Culling>,
    mut bands: Query<(&BandOf, &mut Visibility), Without<BackgroundStrip>>,
    mut strips: Query<&mut Visibility, With<BackgroundStrip>>,
) {
    let mut any = false;
    for (band, mut visibility) in &mut bands {
        any = true;
        let shown = band.room.is_none_or(|room| culling.shows(room));
        let want = if shown {
            Visibility::Inherited
        } else {
            Visibility::Hidden
        };
        visibility.set_if_neq(want);
    }
    let want = if any {
        Visibility::Hidden
    } else {
        Visibility::Inherited
    };
    for mut visibility in &mut strips {
        visibility.set_if_neq(want);
    }
}

/// The sun the band is shaded by, when the area has a sky file.
fn follow_sun(
    sky: Res<kjk_game::sky_now::SkyNow>,
    bands: Query<&MeshMaterial3d<ImpostorMaterial>, With<BandOf>>,
    mut materials: ResMut<Assets<ImpostorMaterial>>,
) {
    if bands.is_empty() {
        return;
    }
    let sun = (sky.file())
        .and(sky.suns(kjk_game::sky_now::Reader::FarTrees).first)
        .map_or(Vec4::ZERO, |sun| {
            (scene::game_to_bevy().inverse() * sun.way).extend(1.0)
        });
    for material in &bands {
        if (materials.get(&material.0)).is_some_and(|material| material.params.sun != sun)
            && let Some(mut material) = materials.get_mut(&material.0)
        {
            material.params.sun = sun;
        }
    }
}

/// The sway's clock, written once a frame.
fn tick(
    clock: Option<Res<Clock>>,
    mut buffers: ResMut<Assets<ShaderBuffer>>,
    (time, held): (Res<Time>, Res<AnimationTime>),
    lighting: Option<Res<kjk_game::rolloff::LightingMode>>,
    cameras: Query<&Msaa, kjk_game::scene_view::SceneCamera>,
    mut written: Local<Vec4>,
) {
    let Some(clock) = clock else { return };
    let seconds = scene::animation_seconds(&time, &held);
    let linear = kjk_game::rolloff::linear_main_active(lighting.as_deref(), &cameras);
    let now = Vec4::new(seconds, written.x, if linear { 1.0 } else { 0.0 }, 0.0);
    if now != *written
        && let Some(mut buffer) = buffers.get_mut(&clock.0)
    {
        kjk_game::shader_data::set(&mut buffer, &now);
        *written = now;
    }
}
