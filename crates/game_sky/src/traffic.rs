//! The ships of a sky file's lanes (`sky_file::traffic`), drawn under
//! Enhanced lighting (`sky_ship.wesl`).
//!
//! All ships with one texture are one mesh and one draw. Each corner carries
//! its ship's number, and the shader reads that ship's place from a buffer
//! that is written once a frame. The simulation never sees a ship.
//!
//! A streak is a glowing card that turns to the camera. The streaks of one
//! kind share a card and a material, so they are one draw too. The old
//! `[[traffic]]` entries of a look file are lanes of streaks
//! (`look_file::TrafficLane::as_lane`), drawn under every lighting.

use std::collections::BTreeMap;
use std::sync::Arc;

use bevy::asset::RenderAssetUsages;
use bevy::camera::primitives::Aabb;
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
use bevy::render::render_resource::{Extent3d, TextureDimension, TextureFormat};
use bevy::render::storage::ShaderBuffer;
use bevy::shader::ShaderRef;
use game_render::material::OdysseyMaterial;
use kjk_game::lifecycle_view::SceneCamera;
use kjk_game::lights::{AreaLight, Lighting};
use kjk_game::live_env;
use kjk_game::look_file::Look;
use kjk_game::rolloff::{LightingMode, linear_main_active};
use kjk_game::scene::{PrimaryScene, animation_seconds, game_to_bevy};
use kjk_game::sky_file::traffic::{Kind, Lane, Path, Streak, Traffic};
use kjk_game::sky_file::{Sky, ship_model};
use kjk_game::sky_now::{Reader, SkyNow, SkySet, Suns};
use kjk_game::surface::Surface;
use kjk_game::viewer::LoadedScene;

use crate::{SHADERS, SKY_TABLE};

mod trails;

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
    /// x its glint, y the farthest corner from its middle (metres), z how much
    /// of it is there.
    more: Vec4,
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

/// What the warm-up calls the ships' meshes.
const WARMUP_KIND: &str = "sky_ships";

fn stand_in(_words: &[&str], entity: Entity, world: &mut World) {
    let ships = world
        .resource_mut::<Assets<ShaderBuffer>>()
        .add(kjk_game::shader_data::buffer_of(&vec![ShipNow::default()]));
    let material = world
        .resource_mut::<Assets<ShipMaterial>>()
        .add(ShipMaterial {
            light: Light::default(),
            colour: SKY_TABLE,
            ships,
            sky: SKY_TABLE,
        });
    world.entity_mut(entity).insert(MeshMaterial3d(material));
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

/// What the ships' shapes give the drawing, by the ship's number.
#[derive(Resource, Default)]
struct Shapes {
    /// How far the farthest corner is from the middle.
    reach: Vec<f32>,
    /// The box around the hull.
    boxes: Vec<(Vec3, Vec3)>,
    /// The ways the hull faces, and how many square metres face each.
    faces: Vec<Vec<(Vec3, f32)>>,
}

/// How many faces of a hull can flash, the largest ones.
const MOST_FACES: usize = 24;

impl Shapes {
    fn add(&mut self, corners: &Corners) {
        let at = |index: u32| Vec3::from_array(corners.at[index as usize]);
        for &[a, b, c] in corners.indices.as_chunks::<3>().0 {
            let ship = corners.ship[a as usize];
            if ship & FAR != 0 {
                continue;
            }
            let ship = ship as usize;
            let far = at(a).length().max(at(b).length()).max(at(c).length());
            self.reach[ship] = self.reach[ship].max(far);
            let (low, high) = &mut self.boxes[ship];
            *low = low.min(at(a)).min(at(b)).min(at(c));
            *high = high.max(at(a)).max(at(b)).max(at(c));
            let (way, twice) = (at(b) - at(a)).cross(at(c) - at(a)).normalize_and_length();
            if twice <= 0.0 {
                continue;
            }
            // The file's own normals say which side is outside.
            let normal = Vec3::from_array(corners.normal[a as usize]);
            let way = if way.dot(normal) < 0.0 { -way } else { way };
            let faces = &mut self.faces[ship];
            match faces.iter_mut().find(|(other, _)| other.dot(way) > 0.996) {
                Some((_, area)) => *area += 0.5 * twice,
                None => faces.push((way, 0.5 * twice)),
            }
        }
    }
}

/// The streak of a ship, by the ship's number.
#[derive(Component)]
struct Glow(usize);

/// The buffer of every ship's place.
#[derive(Resource)]
struct Places(Handle<ShaderBuffer>);

pub(crate) fn add(app: &mut App) {
    game_render::extract_gates::gate_material::<ShipMaterial>(app);
    app.init_resource::<Shapes>()
        .add_plugins(MaterialPlugin::<ShipMaterial>::default())
        .add_systems(
            Update,
            (build, fly, trails::draw)
                .chain()
                .run_if(any_traffic)
                .after(SkySet)
                .before(kjk_game::pipelines::WarmupStart),
        );
    game_render::warmup::register_stand_ins(app, WARMUP_KIND, 0, stand_in);
    trails::add(app);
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

/// Marks the corners of a ship's lighter version, in its number.
const FAR: u32 = 1 << 31;

/// Adds the ship `model` as ship `ship`: a mod's own, or a room's meshes
/// (`room/node+node`) around the first node.
fn add_room_model(
    scene: &LoadedScene,
    model: &str,
    ship: u32,
    fleets: &mut BTreeMap<String, Corners>,
) -> Result<(), String> {
    let Some((room, nodes)) = model.split_once('/') else {
        let own = (scene.area_data.ships().get(model))
            .ok_or_else(|| format!("no mod has a ship {model} that reads"))?;
        for (meshes, version) in [(&own.near, 0), (&own.far, FAR)] {
            for mesh in meshes {
                let corners = fleets.entry(ship_model::texture(mesh)).or_default();
                let first = corners.at.len() as u32;
                corners.at.extend(&mesh.positions);
                corners.normal.extend(&mesh.normals);
                corners.uv.extend(&mesh.uv1);
                (corners.ship).extend(mesh.positions.iter().map(|_| ship | version));
                (corners.indices).extend(mesh.indices.iter().map(|index| first + index));
            }
        }
        return Ok(());
    };
    let placed = (scene.rooms.iter())
        .find(|view| view.name.eq_ignore_ascii_case(room))
        .and_then(|view| view.model.map(|index| &scene.models[index]))
        .ok_or_else(|| format!("the area has no room {room}"))?;
    // A mod's own meshes for the room, when it has them.
    let own = kjk_game::replacement::draw_meshes(&scene.area_data, &placed.ir, true);
    let meshes = own.as_deref().unwrap_or(&placed.ir.meshes);
    let rest = kjk_game::scene::node_rest_transforms(&placed.ir.nodes);
    let mut lead = None;
    for name in nodes.split('+') {
        let node = (placed.ir.nodes.iter())
            .position(|node| node.name.eq_ignore_ascii_case(name))
            .ok_or_else(|| format!("the room {room} has no node {name}"))?;
        let to_ship = *lead.get_or_insert_with(|| rest[node].inverse()) * rest[node];
        for mesh in meshes.iter().filter(|mesh| mesh.node == node) {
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

/// The traffic drawn now: the sky file's lanes, then the look file's old
/// entries. Each lane carries its number in its own file, which its ships'
/// dice are thrown with.
#[derive(Default)]
struct Drawn {
    sky: Option<Arc<Sky>>,
    old: Traffic,
}

impl Drawn {
    /// The sky file's ships are drawn under Enhanced lighting.
    /// `KJK_SKY=original` brings the game's own sky back with its ships, so
    /// ours go. `KJK_SKY_SHIPS=off` hides ours alone, for a benchmark.
    fn now(now: &SkyNow, lighting: Option<&LightingMode>, look: Option<&Look>) -> Drawn {
        static HIDDEN: live_env::Cached<bool> = live_env::Cached::new();
        let hidden = HIDDEN.get(|| live_env::var("KJK_SKY_SHIPS").as_deref() == Some("off"));
        let enhanced = lighting.is_some_and(|mode| mode.enhanced()) && !hidden;
        let mut old = Traffic::default();
        for entry in Look::area(look).map_or(&[][..], |look| &look.traffic) {
            let (kind, lane) = entry.as_lane(old.kinds.len());
            old.kinds.push(kind);
            old.lanes.push(lane);
        }
        Drawn {
            sky: (now.file())
                .filter(|sky| enhanced && sky.calculated == now.calculated().is_some())
                .cloned(),
            old,
        }
    }

    /// Every ship: its lane, the lane's number, its number on the lane, and
    /// its kind.
    fn ships(&self) -> impl Iterator<Item = (&Lane, usize, usize, &Kind)> {
        let own = self.sky.as_ref().map(|sky| &sky.traffic);
        own.into_iter().chain([&self.old]).flat_map(|traffic| {
            (traffic.lanes.iter().enumerate()).flat_map(move |(index, lane)| {
                (0..lane.ships()).map(move |ship| {
                    let flight = ship / lane.wing;
                    let kind = &traffic.kinds[lane.kinds[flight % lane.kinds.len()]];
                    (lane, index, ship, kind)
                })
            })
        })
    }
}

/// Whether there is traffic to draw, or was a frame ago.
fn any_traffic(
    now: Res<SkyNow>,
    primary: PrimaryScene,
    drawn: Query<(), AnyShips>,
) -> bool {
    !drawn.is_empty()
        || (now.file()).is_some_and(|sky| !sky.traffic.lanes.is_empty())
        || primary.get().is_some_and(|scene| {
            Look::area(scene.look.as_deref()).is_some_and(|look| !look.traffic.is_empty())
        })
}

/// Tapered additive light-streak texture for far ships:
/// bright glowing headlight/engine core near u=0.88 with silky fading tail to u=0.0.
fn make_streak_texture() -> Image {
    const W: u32 = 128;
    const H: u32 = 32;
    let mut data = vec![0u8; (W * H * 4) as usize];
    for y in 0..H {
        let v = (y as f32 + 0.5) / H as f32 * 2.0 - 1.0;
        let radial_y = (-v * v * 5.5).exp();
        let core_y = (-v * v * 16.0).exp();
        for x in 0..W {
            let u = (x as f32 + 0.5) / W as f32;
            // Leading nose tapers sharply past u=0.88; trailing tail fades smoothly back to u=0.0.
            let along = if u > 0.88 {
                let d = (u - 0.88) / 0.12;
                (1.0 - d * d).clamp(0.0, 1.0)
            } else {
                (u / 0.88).powf(2.1)
            };
            let head_hot = (-(u - 0.88) * (u - 0.88) * 95.0).exp() * core_y;
            let glow = (along * radial_y * 0.78 + head_hot * 0.95).clamp(0.0, 1.0);
            let white_core = (head_hot * 0.65).clamp(0.0, 1.0);
            let idx = ((y * W + x) * 4) as usize;
            let base = (glow * 255.0).round() as u8;
            let boost = ((glow + white_core).clamp(0.0, 1.0) * 255.0).round() as u8;
            data[idx] = boost;
            data[idx + 1] = boost;
            data[idx + 2] = base;
            data[idx + 3] = (glow * 255.0).round() as u8;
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

/// A streak's material: added to what is behind it, unlit and without fog.
fn streak_material(streak: &Streak, picture: Handle<Image>, area: [f32; 3]) -> OdysseyMaterial {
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
    let [r, g, b] = streak.colour.map(|part| part as f32);
    OdysseyMaterial::new(
        Vec4::new(r, g, b, streak.alpha as f32),
        Some(picture),
        None,
        None,
        Surface::Additive,
        &lighting,
        &AreaLight::ambient(area),
    )
    .faded_additive()
}

/// What the ships were last made from.
#[derive(Default)]
struct Built {
    area: String,
    kinds: Vec<(Option<String>, Option<Streak>)>,
    card: Option<(Handle<Mesh>, Handle<Image>)>,
}

#[allow(clippy::too_many_arguments)]
fn build(
    now: Res<SkyNow>,
    primary: PrimaryScene,
    lighting: Option<Res<LightingMode>>,
    old: Query<Entity, AnyShips>,
    mut built: Local<Built>,
    mut meshes: ResMut<Assets<Mesh>>,
    (mut materials, mut glows): (
        ResMut<Assets<ShipMaterial>>,
        ResMut<Assets<OdysseyMaterial>>,
    ),
    mut images: ResMut<Assets<Image>>,
    (mut buffers, mut shapes): (ResMut<Assets<ShaderBuffer>>, ResMut<Shapes>),
    mut commands: Commands,
) {
    let Some(scene) = primary.get() else { return };
    let drawn = Drawn::now(&now, lighting.as_deref(), scene.look.as_deref());
    let wanted: Vec<_> = (drawn.ships())
        .map(|(.., kind)| (kind.model.clone(), kind.streak.clone()))
        .collect();
    if !primary.is_changed() && built.kinds == wanted && built.area == scene.name {
        return;
    }
    for ship in &old {
        commands.entity(ship).despawn();
    }
    let mut made: BTreeMap<String, Corners> = BTreeMap::new();
    let mut glowing: Vec<(&Streak, Handle<OdysseyMaterial>)> = Vec::new();
    for (ship, (model, streak)) in wanted.iter().enumerate() {
        if let Some(model) = model
            && let Err(why) = add_room_model(scene, model, ship as u32, &mut made)
        {
            warn!("sky: {why}, so that ship is not drawn");
        }
        let Some(streak) = streak else { continue };
        let (card, picture) = built
            .card
            .get_or_insert_with(|| {
                (
                    meshes.add(game_render::atmosphere::make_unit_quad()),
                    images.add(make_streak_texture()),
                )
            })
            .clone();
        let known = glowing.iter().find(|(other, _)| *other == streak);
        let material = match known {
            Some((_, material)) => material.clone(),
            None => {
                let ambient = scene.area_light().ambient;
                let material = glows.add(streak_material(streak, picture, ambient));
                glowing.push((streak, material.clone()));
                material
            }
        };
        commands.spawn((
            Glow(ship),
            Name::new("sky streak"),
            Mesh3d(card),
            MeshMaterial3d(material),
            Aabb::from_min_max(Vec3::splat(-45.0), Vec3::splat(45.0)),
            Transform::from_scale(Vec3::ZERO),
            Visibility::Visible,
        ));
    }
    *shapes = Shapes {
        reach: vec![0.0; wanted.len()],
        boxes: vec![(Vec3::ZERO, Vec3::ZERO); wanted.len()],
        faces: vec![Vec::new(); wanted.len()],
    };
    for corners in made.values() {
        shapes.add(corners);
    }
    for faces in &mut shapes.faces {
        faces.sort_by(|a, b| b.1.total_cmp(&a.1));
        faces.truncate(MOST_FACES);
    }
    if !made.is_empty() {
        let places = buffers.add(kjk_game::shader_data::buffer_of(&vec![
            ShipNow::default();
            wanted.len()
        ]));
        commands.insert_resource(Places(places.clone()));
        for (texture, corners) in made {
            let Some(stored) = scene.textures.get(&texture) else {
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
                game_render::warmup::WarmupMesh(&[WARMUP_KIND]),
                Mesh3d(meshes.add(corners.mesh())),
                MeshMaterial3d(materials.add(ShipMaterial {
                    light: Light::default(),
                    colour: scene.images.image(&texture, stored, &mut images),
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
    built.area.clone_from(&scene.name);
    built.kinds = wanted;
}

/// Two numbers from 0 to 1 that stay with a ship of a lane.
fn dice(lane: usize, ship: usize) -> (f64, f64) {
    let (lane, ship) = (lane as f32, ship as f32);
    let one = ((lane * 13.7 + ship * 5.31).sin() * 43_758.547).fract();
    let two = ((lane * 7.1 + ship * 19.17).cos() * 21_317.13).fract();
    (f64::from(one), f64::from(two))
}

/// Where ship `ship` of `lane` is, `seconds` into the animations' clock, and
/// how many rounds of its path it has flown.
fn place(lane: &Lane, index: usize, ship: usize, seconds: f64) -> Spot {
    let (ship, member) = (ship / lane.wing, ship % lane.wing);
    let vary = &lane.variation;
    let (one, two) = dice(index, ship);
    let gap = 1.0 / lane.count as f64;
    let start = ship as f64 * gap + (one - 0.5) * gap * vary.spacing;
    let speed = (1.0 + (two - 0.5) * vary.speed) * lane.speed.signum();
    let speed = if lane.flight.is_some() {
        speed.abs()
    } else {
        speed
    };
    let rounds = start + (seconds - lane.delay_s) / lane.round_s() * speed;
    let mut placed = lane.place(rounds.rem_euclid(1.0));
    if let Path::Ellipse { centre, .. } = &lane.path {
        let middle = Vec3::new(centre[0] as f32, centre[1] as f32, placed.at.z);
        placed.at = middle + (placed.at - middle) * (1.0 + (two - 0.5) * vary.radius) as f32;
    }
    placed.at.z += ((one - 0.5) * vary.height) as f32;
    let size = 1.0 + (one - 0.5) * vary.size;
    if lane.flight.is_some() {
        placed.turn *= rocking(index, member + lane.wing * ship, seconds);
    }
    if member > 0 {
        // Beside and behind the first of the group, each a little off, and
        // level whatever the bank.
        let way = placed.turn * Vec3::Y;
        let right = way.cross(Vec3::Z).normalize_or(Vec3::X);
        let row = member.div_ceil(2) as f32;
        let side = if member % 2 == 1 { 1.0 } else { -1.0 };
        let (off, more) = dice(index + 31, member + 7 * ship);
        let loose = Vec3::new(off as f32, more as f32, (off - more) as f32) * 0.35;
        let gap = lane.wing_gap_m as f32;
        placed.at += (right * (side * row + loose.x) - way * (0.8 * row + loose.y)
            + Vec3::Z * (0.3 * loose.z))
            * gap;
    }
    Spot {
        at: placed.at,
        turn: placed.turn,
        size: size as f32,
        rounds,
        there: placed.there,
    }
}

/// A ship's place in game space.
#[derive(Clone, Copy, Debug)]
struct Spot {
    at: Vec3,
    turn: Quat,
    size: f32,
    /// How many rounds of its path it has flown.
    rounds: f64,
    /// How much of it is there, from 0 to 1.
    there: f32,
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

/// Everything that this module spawns to draw ships.
type AnyShips = Or<(With<Fleet>, With<Glow>)>;

/// How far a ship in flight rocks to each side, in radians. Without it a ship
/// on a straight leg would mirror a sun for as long as the leg lasts.
const ROCKS: f64 = 0.11;

fn rocking(index: usize, ship: usize, seconds: f64) -> Quat {
    let own = 2.4 * index as f64 + 5.1 * ship as f64;
    let part = 0.6 * (0.83 * seconds + own).sin() + 0.4 * (1.37 * seconds + 1.7 * own).sin();
    Quat::from_rotation_y((ROCKS * part) as f32)
}

/// How far a ship `far` metres away is its streak and not its model, from 0
/// to 1.
fn as_streak(kind: &Kind, far: f32, night: bool) -> f32 {
    match (&kind.model, &kind.streak) {
        (_, None) => 0.0,
        (None, Some(_)) => 1.0,
        (Some(_), Some(_)) if night && kind.streak_at_night => 1.0,
        (Some(_), Some(_)) => {
            let whole = kind.streak_from_m as f32;
            if whole <= 0.0 {
                return 0.0;
            }
            ((far / whole - 0.7) / 0.3).clamp(0.0, 1.0)
        }
    }
}

/// The card of a streak at `at` that flies along `way`, turned to the camera.
fn card(at: Vec3, way: Vec3, eye: Vec3, size: Vec2) -> Transform {
    let to_eye = (eye - at).normalize_or_zero();
    let up = to_eye.cross(way).normalize_or_zero();
    let rotation = if up.length_squared() > 1e-4 {
        Quat::from_mat3(&Mat3::from_cols(way, up, way.cross(up).normalize_or_zero()))
    } else {
        Quat::IDENTITY
    };
    Transform {
        translation: at,
        rotation,
        scale: size.extend(1.0),
    }
}

/// Moves every ship and lights it.
#[allow(clippy::too_many_arguments)]
fn fly(
    now: Res<SkyNow>,
    primary: PrimaryScene,
    lighting: Option<Res<LightingMode>>,
    cameras: Query<&Msaa, SceneCamera>,
    eyes: Query<&GlobalTransform, SceneCamera>,
    (time, held): (Res<Time>, Res<console::AnimationTime>),
    fleets: Query<&MeshMaterial3d<ShipMaterial>, With<Fleet>>,
    mut glows: Query<(&Glow, &mut Transform)>,
    (places, shapes): (Option<Res<Places>>, Res<Shapes>),
    mut buffers: ResMut<Assets<ShaderBuffer>>,
    mut materials: ResMut<Assets<ShipMaterial>>,
    mut last: Local<Vec<(ShipNow, i64)>>,
) {
    let (Some(scene), Some(eye)) = (primary.get(), eyes.iter().next()) else {
        return;
    };
    if fleets.is_empty() && glows.is_empty() {
        last.clear();
        return;
    }
    let eye = eye.translation();
    let drawn = Drawn::now(&now, lighting.as_deref(), scene.look.as_deref());
    let suns = now.suns(Reader::Ships);
    let night = drawn.sky.is_some() && suns.iter().all(|sun| sun.way.y <= 0.0);
    let seconds = f64::from(animation_seconds(&time, &held));
    let to_bevy = game_to_bevy();
    let mut ships = Vec::with_capacity(last.len());
    let mut cards = Vec::with_capacity(last.len());
    for (lane, index, ship, kind) in drawn.ships() {
        let Spot {
            at,
            turn,
            size,
            rounds,
            there,
        } = place(lane, index, ship, seconds);
        let round = rounds.floor() as i64;
        let (at, turn) = (to_bevy * at, (to_bevy * turn).normalize());
        let glow = as_streak(kind, at.distance(eye), night);
        cards.push(kind.streak.as_ref().filter(|_| glow > 0.0).map(|streak| {
            // The widths differ less from ship to ship than the lengths.
            let (_, two) = dice(index, ship);
            let wide = 1.0 + (two - 0.5) * lane.variation.size * (0.30 / 0.44);
            let size = Vec2::new(
                streak.length as f32 * size,
                (streak.width * wide) as f32 * glow * there,
            );
            card(at, turn * Vec3::Y, eye, size)
        }));
        let model = if glow < 1.0 && there > 0.0 {
            size * kind.size as f32
        } else {
            0.0
        };
        // 1 for a mod's own model, and 2 when it has a lighter version.
        let own = (kind.model.as_ref())
            .and_then(|model| scene.area_data.ships().get(model))
            .map_or(0.0, |own| if own.far.is_empty() { 1.0 } else { 2.0 });
        let turn = Vec4::from(turn);
        let was = last.get(ships.len()).filter(|(_, was)| *was == round);
        let (was_at, was_turn) = was.map_or((at.extend(0.0), turn), |(was, _)| {
            (was.at.truncate().extend(1.0), was.turn)
        });
        ships.push((
            ShipNow {
                at: at.extend(model),
                turn,
                was_at,
                was_turn,
                more: Vec4::new(
                    kind.glint as f32,
                    shapes.reach.get(ships.len()).copied().unwrap_or(0.0),
                    there,
                    own,
                ),
            },
            round,
        ));
    }
    for (glow, mut transform) in &mut glows {
        let card = (cards.get(glow.0).copied().flatten())
            .unwrap_or_else(|| Transform::from_scale(Vec3::ZERO));
        transform.set_if_neq(card);
    }
    if let (Some(places), false) = (&places, fleets.is_empty())
        && *last != ships
        && let Some(mut buffer) = buffers.get_mut(&places.0)
    {
        let all: Vec<ShipNow> = ships.iter().map(|(ship, _)| *ship).collect();
        kjk_game::shader_data::set(&mut buffer, &all);
    }
    *last = ships;
    let Some(sky) = &drawn.sky else { return };
    let light = light(
        sky,
        &suns,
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
