//! The meshes and materials of everything in the sky.
//!
//! Each body and each far ship has a flat square that faces the camera. A planet that fills most
//! of the view has a cube around the camera instead, and a belt has a mesh with its rocks. All of
//! them are at the same distance from the camera ([`AT`]), behind the ships of the cell and in
//! front of the box of the stars. The camera draws a farther body before a nearer one, because the
//! material of each place in the order has a bias of its own ([`SkyMaterial::depth_bias`]).

use std::collections::BTreeMap;

use bevy::camera::visibility::NoFrustumCulling;
use bevy::light::{NotShadowCaster, NotShadowReceiver};
use bevy::mesh::MeshVertexBufferLayoutRef;
use bevy::pbr::{MaterialPipeline, MaterialPipelineKey};
use bevy::prelude::*;
use bevy::render::render_resource::{
    AsBindGroup, RenderPipelineDescriptor, SpecializedMeshPipelineError,
};
use bevy::render::storage::ShaderBuffer;
use bevy::shader::ShaderRef;
use kjk_game::hud_api::{DrawnCrafts, PlayViewDrawn, SceneCamera};
use kjk_game::rolloff::{LightingMode, linear_main_active};
use kjk_game::scene::game_to_bevy;
use kjk_game::shader_data;
use kjk_game::space_bodies::{FarCrafts, MOST, Shown, SpaceSky};
use kjk_game::space_sky::{Ball, Look};
use kjk_game::teardown::SessionResources;
use sim::InternId;

use crate::belts;
use crate::list::{Skies, SkyBody, Star};
use crate::surfaces::Surfaces;

/// How far from the camera everything in the sky is drawn, in metres. All models of ships are
/// nearer (`space_bodies::MODELS_M`), and the box of the stars is farther away.
const AT: f32 = 30_000.0;

/// Each place in the order from near to far is so much farther away for the camera when it sorts
/// what it draws. It is more than the largest difference between two places at the distance [`AT`].
const STEP: f32 = 100_000.0;

/// The kind of the warm-up's pairs for the two pipelines, without and with the rocks of a belt.
const WARMUP_KIND: &str = "sky";
const WARMUP: [&[&str]; 2] = [&["sky 0"], &["sky 1"]];

/// The light on far ships in a place without a star.
const NO_STAR: Star = Star {
    way: Vec3::Z,
    color: Vec3::splat(0.25),
};

/// The material of a body or of a far ship.
#[derive(Asset, TypePath, AsBindGroup, Clone, Debug)]
#[bind_group_data(SkyKey)]
pub struct SkyMaterial {
    /// The list of all bodies ([`Skies`]).
    #[storage(0, read_only)]
    list: Handle<ShaderBuffer>,
    /// x is the place of the body in the list.
    #[uniform(1)]
    slot: UVec4,
    /// The ground and the clouds of a planet.
    #[texture(2, dimension = "cube")]
    #[sampler(3)]
    surface: Option<Handle<Image>>,
    is_belt: bool,
    bias: f32,
}

/// What the pipeline depends on.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct SkyKey {
    is_belt: bool,
}

impl From<&SkyMaterial> for SkyKey {
    fn from(material: &SkyMaterial) -> Self {
        Self {
            is_belt: material.is_belt,
        }
    }
}

impl Material for SkyMaterial {
    fn vertex_shader() -> ShaderRef {
        ShaderRef::Handle(crate::SHADERS[0].handle())
    }

    fn fragment_shader() -> ShaderRef {
        ShaderRef::Handle(crate::SHADERS[0].handle())
    }

    fn alpha_mode(&self) -> AlphaMode {
        AlphaMode::Premultiplied
    }

    fn depth_bias(&self) -> f32 {
        self.bias
    }

    fn enable_prepass() -> bool {
        false
    }

    fn enable_shadows() -> bool {
        false
    }

    fn specialize(
        _pipeline: &MaterialPipeline,
        descriptor: &mut RenderPipelineDescriptor,
        layout: &MeshVertexBufferLayoutRef,
        key: MaterialPipelineKey<Self>,
    ) -> Result<(), SpecializedMeshPipelineError> {
        let mut attributes = vec![
            Mesh::ATTRIBUTE_POSITION.at_shader_location(0),
            Mesh::ATTRIBUTE_UV_0.at_shader_location(1),
        ];
        if key.bind_group_data.is_belt {
            attributes.push(Mesh::ATTRIBUTE_NORMAL.at_shader_location(2));
            descriptor.vertex.shader_defs.push("BELT".into());
            if let Some(fragment) = descriptor.fragment.as_mut() {
                fragment.shader_defs.push("BELT".into());
            }
        }
        descriptor.vertex.buffers = vec![layout.0.get_layout(&attributes)?];
        // The camera is inside of the cube.
        descriptor.primitive.cull_mode = None;
        Ok(())
    }
}

/// The mesh of something in the sky.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Shape {
    /// A flat square that faces the camera. The number is half of its width at the distance 1.
    Square(f32),
    /// A cube around the camera.
    Cube,
    /// The rocks of the belt with this number.
    Belt(InternId),
}

impl Shape {
    /// The mesh for a body.
    pub fn of(shown: &Shown) -> Self {
        match (&shown.look, shown.look.half()) {
            (Look::Belt(_), _) => Self::Belt(shown.id),
            (_, Some(half)) => Self::Square(half),
            (_, None) => Self::Cube,
        }
    }

    /// Where the mesh stands when the camera is at `eye` and sees the middle of the body in the
    /// direction `way`. Both are along the axes of the world.
    pub fn place(self, eye: Vec3, way: Vec3) -> Transform {
        match self {
            Self::Square(half) => {
                // The square has its front on the side of the camera.
                let helper = if way.y.abs() > 0.9 { Vec3::X } else { Vec3::Y };
                Transform::from_translation(eye + way * AT)
                    .looking_to(way, helper)
                    .with_scale(Vec3::splat(half * AT))
            }
            Self::Cube => Transform::from_translation(eye).with_scale(Vec3::splat(AT)),
            Self::Belt(_) => Transform::from_translation(eye),
        }
    }
}

/// How far away a material is for the sorting, next to one without a bias. Far ships are in front
/// of all bodies, and then the bodies come in the order `nth` from near to far.
pub fn bias(nth: Option<usize>) -> f32 {
    -STEP * nth.map_or(1.0, |nth| nth as f32 + 2.0)
}

/// Something that is drawn.
struct Drawn {
    entity: Entity,
    material: Handle<SkyMaterial>,
    mesh: Handle<Mesh>,
    surface: Option<Handle<Image>>,
    is_belt: bool,
}

/// Something that is in the sky now.
struct Wanted {
    mesh: Handle<Mesh>,
    surface: Option<Handle<Image>>,
    is_belt: bool,
    place: Transform,
    slot: usize,
    bias: f32,
}

/// What is drawn of the sky.
#[derive(Resource)]
struct Sky {
    list: Handle<ShaderBuffer>,
    /// What is in the list.
    written: Option<Box<Skies>>,
    square: Handle<Mesh>,
    cube: Handle<Mesh>,
    belts: BTreeMap<InternId, Handle<Mesh>>,
    surfaces: Surfaces,
    bodies: Vec<Drawn>,
    ships: Vec<Drawn>,
}

impl FromWorld for Sky {
    fn from_world(world: &mut World) -> Self {
        let list = shader_data::buffer_of(&Skies::new(false));
        let list = world.resource_mut::<Assets<ShaderBuffer>>().add(list);
        let mut meshes = world.resource_mut::<Assets<Mesh>>();
        Self {
            list,
            written: None,
            square: meshes.add(square()),
            cube: meshes.add(Cuboid::new(2.0, 2.0, 2.0)),
            belts: BTreeMap::new(),
            surfaces: Surfaces::default(),
            bodies: Vec::new(),
            ships: Vec::new(),
        }
    }
}

/// A square whose corners are 1 away from its middle along both edges. The shader reads the same
/// numbers as texture coordinates.
fn square() -> Mesh {
    let corners: Vec<[f32; 2]> = vec![[1.0, 1.0], [-1.0, 1.0], [-1.0, -1.0], [1.0, -1.0]];
    let square = Mesh::from(Rectangle::new(2.0, 2.0));
    square.with_inserted_attribute(Mesh::ATTRIBUTE_UV_0, corners)
}

/// Makes `drawn` what `wanted` says.
fn renew(
    drawn: &mut Vec<Drawn>,
    wanted: Vec<Wanted>,
    list: &Handle<ShaderBuffer>,
    materials: &mut Assets<SkyMaterial>,
    commands: &mut Commands,
) {
    for old in drawn.drain(wanted.len().min(drawn.len())..) {
        commands.entity(old.entity).try_despawn();
    }
    for (nth, wanted) in wanted.into_iter().enumerate() {
        let material = || SkyMaterial {
            list: list.clone(),
            slot: UVec4::new(wanted.slot as u32, 0, 0, 0),
            surface: wanted.surface.clone(),
            is_belt: wanted.is_belt,
            bias: wanted.bias,
        };
        let Some(had) = drawn.get_mut(nth) else {
            let material = materials.add(material());
            let entity = commands.spawn((
                Mesh3d(wanted.mesh.clone()),
                MeshMaterial3d(material.clone()),
                wanted.place,
                NoFrustumCulling,
                NotShadowCaster,
                NotShadowReceiver,
                game_render::warmup::WarmupMesh(WARMUP[usize::from(wanted.is_belt)]),
            ));
            drawn.push(Drawn {
                entity: entity.id(),
                material,
                mesh: wanted.mesh,
                surface: wanted.surface,
                is_belt: wanted.is_belt,
            });
            continue;
        };
        let mut entity = commands.entity(had.entity);
        entity.try_insert(wanted.place);
        if had.is_belt != wanted.is_belt {
            had.material = materials.add(material());
            entity.try_insert((
                MeshMaterial3d(had.material.clone()),
                game_render::warmup::WarmupMesh(WARMUP[usize::from(wanted.is_belt)]),
            ));
        } else if had.surface != wanted.surface
            && let Some(mut changed) = materials.get_mut(&had.material)
        {
            // The old picture stays until the new one is on the graphics card.
            changed.surface.clone_from(&wanted.surface);
        }
        if had.mesh != wanted.mesh {
            entity.try_insert(Mesh3d(wanted.mesh.clone()));
        }
        (had.mesh, had.surface, had.is_belt) = (wanted.mesh, wanted.surface, wanted.is_belt);
    }
}

/// The bodies that are drawn. A station whose ship is one of `crafts` is not among them.
pub fn without_ships<'s>(bodies: &'s [Shown], crafts: &DrawnCrafts) -> Vec<&'s Shown> {
    let mut near: Vec<InternId> = crafts.0.values().map(|craft| craft.class).collect();
    let is_body = |shown: &&Shown| {
        let Look::Station { vehicle, .. } = &shown.look else {
            return true;
        };
        // The nearest station comes first, and so it is the one that has a ship here.
        let ship = near.iter().position(|class| class == vehicle);
        ship.map(|ship| near.swap_remove(ship)).is_none()
    };
    bodies.iter().filter(is_body).take(MOST).collect()
}

type Lists<'w> = (
    ResMut<'w, Assets<ShaderBuffer>>,
    ResMut<'w, Assets<Mesh>>,
    ResMut<'w, Assets<Image>>,
    ResMut<'w, Assets<SkyMaterial>>,
);

/// Draws what is in the sky now.
#[allow(clippy::type_complexity)]
fn draw(
    mut sky: ResMut<Sky>,
    (space, far, crafts): (Res<SpaceSky>, Res<FarCrafts>, Res<DrawnCrafts>),
    lighting: Option<Res<LightingMode>>,
    (eyes, targets): (
        Query<(&Camera, &Transform), SceneCamera>,
        Query<&Msaa, SceneCamera>,
    ),
    (mut buffers, mut meshes, mut images, mut materials): Lists,
    mut commands: Commands,
) {
    let sky = &mut *sky;
    let is_empty = space.bodies.is_empty() && far.0.is_empty();
    // The camera of the box of the stars (`game_render::sky_box`).
    let eyes = eyes.iter().filter(|(camera, _)| camera.is_active);
    let eye = eyes.min_by_key(|(camera, _)| camera.order);
    let Some((_, eye)) = eye.filter(|_| !is_empty) else {
        if !(sky.bodies.is_empty() && sky.ships.is_empty()) {
            renew(
                &mut sky.bodies,
                Vec::new(),
                &sky.list,
                &mut materials,
                &mut commands,
            );
            renew(
                &mut sky.ships,
                Vec::new(),
                &sky.list,
                &mut materials,
                &mut commands,
            );
            sky.belts.clear();
            sky.surfaces = Surfaces::default();
        }
        return;
    };
    let star = space
        .star
        .map_or(NO_STAR, |(way, color)| Star { way, color });
    let mut skies = Skies::new(linear_main_active(lighting.as_deref(), &targets));

    let bodies = without_ships(&space.bodies, &crafts);
    let mut wanted = Vec::new();
    let mut planets: Vec<(InternId, &Ball, f32)> = Vec::new();
    for (nth, shown) in bodies.iter().enumerate() {
        skies.bodies[nth] = SkyBody::of(&shown.look, star);
        let shape = Shape::of(shown);
        let mesh = match (shape, &shown.look) {
            (Shape::Belt(id), Look::Belt(belt)) => {
                let rocks = sky.belts.entry(id);
                (rocks.or_insert_with(|| meshes.add(belts::mesh(belt)))).clone()
            }
            (Shape::Square(_), _) => sky.square.clone(),
            _ => sky.cube.clone(),
        };
        let surface = match &shown.look {
            Look::Ball(ball) => {
                let half = 1.0 / (ball.away * ball.away - 1.0).max(0.05).sqrt();
                planets.push((shown.id, ball, half));
                Some(sky.surfaces.of(shown.id, ball, &mut images))
            }
            _ => None,
        };
        let way = game_to_bevy() * shown.look.place().0;
        wanted.push(Wanted {
            mesh,
            surface,
            is_belt: matches!(shape, Shape::Belt(_)),
            place: shape.place(eye.translation, way),
            slot: nth,
            bias: bias(Some(nth)),
        });
    }
    sky.surfaces.work(&planets, &mut images);
    let is_seen = |id: &InternId| bodies.iter().any(|shown| shown.id == *id);
    sky.belts.retain(|id, _| is_seen(id));
    renew(
        &mut sky.bodies,
        wanted,
        &sky.list,
        &mut materials,
        &mut commands,
    );

    let ships = far.0.iter().take(MOST - bodies.len());
    let ships = ships.enumerate().map(|(nth, craft)| {
        // The ships fill the list from its end, so that a new one does not move the bodies.
        let slot = MOST - 1 - nth;
        let (entry, half) = SkyBody::hull(craft, star);
        skies.bodies[slot] = entry;
        Wanted {
            mesh: sky.square.clone(),
            surface: None,
            is_belt: false,
            place: Shape::Square(half).place(eye.translation, game_to_bevy() * craft.way),
            slot,
            bias: bias(None),
        }
    });
    let ships: Vec<Wanted> = ships.collect();
    renew(
        &mut sky.ships,
        ships,
        &sky.list,
        &mut materials,
        &mut commands,
    );

    if sky.written.as_deref() != Some(&skies)
        && let Some(mut list) = buffers.get_mut(&sky.list)
    {
        shader_data::set(&mut list, &skies);
        sky.written = Some(Box::new(skies));
    }
}

/// Gives a stand-in of the warm-up its material.
fn stand_in(words: &[&str], entity: Entity, world: &mut World) {
    let material = SkyMaterial {
        list: world.resource::<Sky>().list.clone(),
        slot: UVec4::ZERO,
        surface: None,
        is_belt: words.first() == Some(&"1"),
        bias: 0.0,
    };
    let material = world.resource_mut::<Assets<SkyMaterial>>().add(material);
    if let Ok(mut entity) = world.get_entity_mut(entity) {
        entity.insert(MeshMaterial3d(material));
    }
}

pub struct SkyPlugin;

impl Plugin for SkyPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(MaterialPlugin::<SkyMaterial>::default());
        game_render::extract_gates::gate_material::<SkyMaterial>(app);
        game_render::warmup::register_stand_ins(app, WARMUP_KIND, 1, stand_in);
        app.init_resource::<Sky>()
            .init_session_resource::<SpaceSky>()
            .init_session_resource::<FarCrafts>()
            .init_session_resource::<DrawnCrafts>()
            .add_systems(
                PostUpdate,
                draw.after(PlayViewDrawn)
                    .after(kjk_game::space_bodies::ShipsPlaced)
                    .before(TransformSystems::Propagate),
            );
    }
}
