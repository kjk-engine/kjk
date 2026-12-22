//! The ships of a sky file's lanes (`sky_file::traffic`), drawn under
//! Enhanced lighting (`sky_ship.wesl`).
//!
//! All ships with one texture are one mesh and one draw. Each corner carries
//! its ship's number, and the shader reads that ship's place from a buffer
//! that is written once a frame. The simulation never sees a ship.

use std::collections::BTreeMap;
use std::sync::Arc;

use bevy::asset::RenderAssetUsages;
use bevy::camera::visibility::NoFrustumCulling;
use bevy::light::{NotShadowCaster, NotShadowReceiver};
use bevy::mesh::{
    Indices, MeshVertexAttribute, MeshVertexBufferLayoutRef, PrimitiveTopology, VertexFormat,
};
use bevy::pbr::{MaterialPipeline, MaterialPipelineKey};
use bevy::prelude::*;
use bevy::render::render_resource::{
    AsBindGroup, RenderPipelineDescriptor, ShaderType, SpecializedMeshPipelineError,
};
use bevy::render::storage::ShaderBuffer;
use bevy::shader::ShaderRef;
use kjk_game::lifecycle_view::SceneCamera;
use kjk_game::rolloff::{LightingMode, linear_main_active};
use kjk_game::scene::{SceneContent, animation_seconds, game_to_bevy};
use kjk_game::sky_file::Sky;
use kjk_game::sky_file::traffic::{Lane, Path, Traffic};
use kjk_game::sky_now::{Reader, SkyNow, SkySet, Suns};
use kjk_game::viewer::LoadedScene;

use crate::{SHADERS, SKY_TABLE};

/// Which ship a corner belongs to.
pub(crate) const SHIP: MeshVertexAttribute =
    MeshVertexAttribute::new("Sky_Ship", 0x4b4a_4b31, VertexFormat::Uint32);

/// A ship now and a frame ago (`Ship` in `sky_ship.wesl`), in Bevy space.
#[derive(Clone, Copy, Debug, Default, PartialEq, ShaderType)]
struct ShipNow {
    /// w its size.
    at: Vec4,
    turn: Vec4,
    /// w 1 when it was there a frame ago too, and not at the path's end.
    was_at: Vec4,
    was_turn: Vec4,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, ShaderType)]
struct Light {
    way1: Vec4,
    sun1: Vec4,
    way2: Vec4,
    sun2: Vec4,
    /// w 1 when the main pass is linear.
    soft: Vec4,
    /// rgb the suns' light that the ground throws back up.
    ground: Vec4,
    /// rgb what a metre of the air at the ground takes out, w 1 when the sky
    /// is calculated and its table can be read.
    air: Vec4,
}

#[derive(Asset, TypePath, AsBindGroup, Clone, Debug)]
struct ShipMaterial {
    #[uniform(0)]
    light: Light,
    #[texture(1)]
    #[sampler(2)]
    colour: Handle<Image>,
    #[storage(3, read_only)]
    ships: Handle<ShaderBuffer>,
    #[texture(4)]
    #[sampler(5)]
    sky: Handle<Image>,
}

fn shader() -> ShaderRef {
    ShaderRef::Handle(SHADERS[3].handle())
}

impl Material for ShipMaterial {
    fn vertex_shader() -> ShaderRef {
        shader()
    }

    fn fragment_shader() -> ShaderRef {
        shader()
    }

    fn prepass_vertex_shader() -> ShaderRef {
        shader()
    }

    fn prepass_fragment_shader() -> ShaderRef {
        shader()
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
        descriptor.vertex.buffers = vec![layout.0.get_layout(&[
            Mesh::ATTRIBUTE_POSITION.at_shader_location(0),
            Mesh::ATTRIBUTE_NORMAL.at_shader_location(1),
            Mesh::ATTRIBUTE_UV_0.at_shader_location(2),
            SHIP.at_shader_location(3),
        ])?];
        descriptor.primitive.cull_mode = None;
        Ok(())
    }
}

#[derive(Component)]
struct Fleet;

/// The buffer of every ship's place.
#[derive(Resource)]
struct Places(Handle<ShaderBuffer>);

pub(crate) fn add(app: &mut App) {
    game_render::extract_gates::gate_material::<ShipMaterial>(app);
    app.add_plugins(MaterialPlugin::<ShipMaterial>::default())
        .add_systems(
            Update,
            (build, fly)
                .chain()
                .after(SkySet)
                .before(kjk_game::pipelines::WarmupStart),
        );
}

/// The corners of the ships that share a texture.
#[derive(Default)]
struct Corners {
    at: Vec<[f32; 3]>,
    normal: Vec<[f32; 3]>,
    uv: Vec<[f32; 2]>,
    ship: Vec<u32>,
    indices: Vec<u32>,
}

/// Adds the meshes `model` (`room/node+node`) as ship `ship`, around the first
/// node.
fn add_room_model(
    scene: &LoadedScene,
    model: &str,
    ship: u32,
    fleets: &mut BTreeMap<String, Corners>,
) -> Result<(), String> {
    let (room, nodes) = (model.split_once('/'))
        .ok_or_else(|| format!("the model {model} is not written as room/node"))?;
    let placed = (scene.rooms.iter())
        .find(|view| view.name.eq_ignore_ascii_case(room))
        .and_then(|view| view.model.map(|index| &scene.models[index]))
        .ok_or_else(|| format!("the area has no room {room}"))?;
    let rest = kjk_game::scene::node_rest_transforms(&placed.ir.nodes);
    let mut lead = None;
    for name in nodes.split('+') {
        let node = (placed.ir.nodes.iter())
            .position(|node| node.name.eq_ignore_ascii_case(name))
            .ok_or_else(|| format!("the room {room} has no node {name}"))?;
        let to_ship = *lead.get_or_insert_with(|| rest[node].inverse()) * rest[node];
        for mesh in placed.ir.meshes.iter().filter(|mesh| mesh.node == node) {
            let corners = fleets
                .entry(mesh.texture.clone().unwrap_or_else(String::new))
                .or_default();
            let first = corners.at.len() as u32;
            for (index, at) in mesh.positions.iter().enumerate() {
                let normal = mesh.normals.get(index).copied().unwrap_or([0.0, 0.0, 1.0]);
                let normal = to_ship.transform_vector3(Vec3::from_array(normal));
                corners
                    .at
                    .push(to_ship.transform_point3(Vec3::from_array(*at)).to_array());
                corners.normal.push(normal.normalize_or(Vec3::Z).to_array());
                corners
                    .uv
                    .push(mesh.uv1.get(index).copied().unwrap_or([0.0; 2]));
                corners.ship.push(ship);
            }
            corners
                .indices
                .extend(mesh.indices.iter().map(|index| first + index));
        }
    }
    Ok(())
}

impl Corners {
    fn mesh(self) -> Mesh {
        Mesh::new(
            PrimitiveTopology::TriangleList,
            RenderAssetUsages::RENDER_WORLD,
        )
        .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, self.at)
        .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, self.normal)
        .with_inserted_attribute(Mesh::ATTRIBUTE_UV_0, self.uv)
        .with_inserted_attribute(SHIP, self.ship)
        .with_inserted_indices(Indices::U32(self.indices))
    }
}

/// The models of every ship in the order `places` puts them.
fn models(traffic: &Traffic) -> Vec<Option<String>> {
    (traffic.lanes.iter())
        .flat_map(|lane| {
            (0..lane.count).map(|ship| {
                let kind = lane.kinds[ship % lane.kinds.len()];
                traffic.kinds[kind].model.clone()
            })
        })
        .collect()
}

/// The sky file whose ships are drawn now. `KJK_SKY=original` brings the
/// game's own sky back with its ships, so ours go.
fn shown(now: &SkyNow, lighting: Option<&LightingMode>) -> Option<Arc<Sky>> {
    let enhanced = lighting.is_some_and(|mode| mode.enhanced());
    (now.file())
        .filter(|sky| enhanced && sky.calculated == now.calculated().is_some())
        .cloned()
}

/// What the fleets were last made from.
#[derive(Default)]
struct Built {
    area: String,
    models: Vec<Option<String>>,
}

#[allow(clippy::too_many_arguments)]
fn build(
    now: Res<SkyNow>,
    scene: Option<Res<SceneContent>>,
    lighting: Option<Res<LightingMode>>,
    fleets: Query<Entity, With<Fleet>>,
    mut built: Local<Built>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<ShipMaterial>>,
    mut images: ResMut<Assets<Image>>,
    mut buffers: ResMut<Assets<ShaderBuffer>>,
    mut commands: Commands,
) {
    let Some(scene) = scene else { return };
    let wanted = (shown(&now, lighting.as_deref())).map_or(Vec::new(), |sky| models(&sky.traffic));
    if !scene.is_changed() && built.models == wanted && built.area == scene.0.name {
        return;
    }
    for fleet in &fleets {
        commands.entity(fleet).despawn();
    }
    let mut made: BTreeMap<String, Corners> = BTreeMap::new();
    for (ship, model) in wanted.iter().enumerate() {
        let Some(model) = model else { continue };
        if let Err(why) = add_room_model(&scene.0, model, ship as u32, &mut made) {
            warn!("sky: {why}, so that ship is not drawn");
        }
    }
    if !made.is_empty() {
        let places = buffers.add(kjk_game::shader_data::buffer_of(&vec![
            ShipNow::default();
            wanted.len()
        ]));
        commands.insert_resource(Places(places.clone()));
        for (texture, corners) in made {
            let Some(stored) = scene.0.textures.get(&texture) else {
                warn!("sky: the ships' texture {texture} is not loaded, so they are not drawn");
                continue;
            };
            info!(
                "sky: ships with {texture}, {} triangles in one draw",
                corners.indices.len() / 3
            );
            commands.spawn((
                Fleet,
                Name::new("sky ships"),
                Mesh3d(meshes.add(corners.mesh())),
                MeshMaterial3d(materials.add(ShipMaterial {
                    light: Light::default(),
                    colour: scene.0.images.image(&texture, stored, &mut images),
                    ships: places.clone(),
                    sky: SKY_TABLE,
                })),
                NoFrustumCulling,
                NotShadowCaster,
                NotShadowReceiver,
                Transform::IDENTITY,
                Visibility::Visible,
            ));
        }
    }
    *built = Built {
        area: scene.0.name.clone(),
        models: wanted,
    };
}

/// Two numbers from 0 to 1 that stay with a ship of a lane.
fn dice(lane: usize, ship: usize) -> (f64, f64) {
    let (lane, ship) = (lane as f32, ship as f32);
    let one = ((lane * 13.7 + ship * 5.31).sin() * 43_758.547).fract();
    let two = ((lane * 7.1 + ship * 19.17).cos() * 21_317.13).fract();
    (f64::from(one), f64::from(two))
}

/// Where ship `ship` of `lane` is, `seconds` into the animations' clock, and
/// which round of its path it is on.
fn place(lane: &Lane, index: usize, ship: usize, seconds: f64) -> (Vec3, Quat, f32, i64) {
    let vary = &lane.variation;
    let (one, two) = dice(index, ship);
    let gap = 1.0 / lane.count as f64;
    let start = ship as f64 * gap + (one - 0.5) * gap * vary.spacing;
    let speed = 1.0 + (two - 0.5) * vary.speed;
    let rounds = start + seconds / lane.round_s() * speed;
    let mut placed = lane.place(rounds.rem_euclid(1.0));
    if let Path::Ellipse { centre, .. } = &lane.path {
        let middle = Vec3::new(centre[0] as f32, centre[1] as f32, placed.at.z);
        placed.at = middle + (placed.at - middle) * (1.0 + (two - 0.5) * vary.radius) as f32;
    }
    placed.at.z += ((one - 0.5) * vary.height) as f32;
    let size = 1.0 + (one - 0.5) * vary.size;
    (placed.at, placed.turn, size as f32, rounds.floor() as i64)
}

/// What the suns, the soft light and the air give a ship.
fn light(sky: &Sky, suns: &Suns, calculated: bool, linear: bool) -> Light {
    let [(way1, sun1), (way2, sun2)] = suns.packed();
    let soft = sky.soft_light.unwrap_or([0.6; 3]);
    let soft = Vec3::from_array(soft.map(|part| part as f32)).powf(kjk_game::stored_fill::GAMMA);
    let ground = Vec3::from_array(sky.ground.map(|part| part as f32));
    let on_ground = |way: Vec4, sun: Vec4| sun.truncate() * way.y.max(0.0);
    let ground = ground.powf(kjk_game::stored_fill::GAMMA)
        * (on_ground(way1, sun1) + on_ground(way2, sun2) + soft);
    Light {
        way1,
        sun1,
        way2,
        sun2,
        soft: soft.extend(if linear { 1.0 } else { 0.0 }),
        ground: ground.extend(0.0),
        air: if calculated {
            crate::tables::Air::of(sky, suns).lost_per_m().extend(1.0)
        } else {
            Vec4::ZERO
        },
    }
}

/// Moves every ship and lights it.
#[allow(clippy::too_many_arguments)]
fn fly(
    now: Res<SkyNow>,
    lighting: Option<Res<LightingMode>>,
    cameras: Query<&Msaa, SceneCamera>,
    (time, held): (Res<Time>, Res<console::AnimationTime>),
    fleets: Query<&MeshMaterial3d<ShipMaterial>, With<Fleet>>,
    places: Option<Res<Places>>,
    mut buffers: ResMut<Assets<ShaderBuffer>>,
    mut materials: ResMut<Assets<ShipMaterial>>,
    mut last: Local<Vec<(ShipNow, i64)>>,
) {
    let (Some(places), Some(sky)) = (places, shown(&now, lighting.as_deref())) else {
        return;
    };
    if fleets.is_empty() {
        last.clear();
        return;
    }
    let seconds = f64::from(animation_seconds(&time, &held));
    let to_bevy = game_to_bevy();
    let mut ships = Vec::with_capacity(last.len());
    for (index, lane) in sky.traffic.lanes.iter().enumerate() {
        for ship in 0..lane.count {
            let kind = &sky.traffic.kinds[lane.kinds[ship % lane.kinds.len()]];
            let (at, turn, size, round) = place(lane, index, ship, seconds);
            let at = (to_bevy * at).extend(size * kind.size as f32);
            let turn = Vec4::from((to_bevy * turn).normalize());
            let was = last.get(ships.len()).filter(|(_, was)| *was == round);
            let (was_at, was_turn) = was.map_or((at.truncate().extend(0.0), turn), |(was, _)| {
                (was.at.truncate().extend(1.0), was.turn)
            });
            let ship = ShipNow {
                at,
                turn,
                was_at,
                was_turn,
            };
            ships.push((ship, round));
        }
    }
    if *last != ships
        && let Some(mut buffer) = buffers.get_mut(&places.0)
    {
        let all: Vec<ShipNow> = ships.iter().map(|(ship, _)| *ship).collect();
        kjk_game::shader_data::set(&mut buffer, &all);
        *last = ships;
    }
    let light = light(
        &sky,
        &now.suns(Reader::Ships),
        now.calculated().is_some(),
        linear_main_active(lighting.as_deref(), &cameras),
    );
    for fleet in &fleets {
        if (materials.get(&fleet.0)).is_some_and(|material| material.light != light)
            && let Some(mut material) = materials.get_mut(&fleet.0)
        {
            material.light = light;
        }
    }
}
