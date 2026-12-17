//! What each mesh is made of (its shape: its vertex attributes and its
//! topology), and the rule that a skin goes only with a mesh that has joint
//! data.
//!
//! Bevy decides in two places whether a mesh is drawn skinned. It builds
//! the mesh's pipeline for a skin when the mesh has joint indices and joint
//! weights (`jointed`). It binds joint matrices for the draw when the
//! entity has a skin (`SkinnedMesh`) and is in view. When the two disagree,
//! the GPU refuses the draw, and Bevy quits the game with a validation
//! error.
//!
//! A mesh entity can still disagree transiently whenever a system swaps a
//! mesh or skin independently (as a lightsaber cut once did when an empty cut
//! mesh kept its skin before `severing` began removing it directly, causing
//! the warm-up to remember a skinned shape without joint data and crash on
//! returning to Korriban's Shyrack cave, 710kor, or Dantooine's crystal cave,
//! 604dan).
//!
//! `match_skins` keeps the rule for every mesh entity. It runs after every
//! system that changes a mesh or a skin, and before the frame goes to the
//! render world. An entity whose mesh has no joint data sets its skin aside
//! (`HeldSkin`) and is drawn without it. The entity takes the skin back
//! when its mesh has joint data again.
//!
//! The other disagreement, joint data without a skin, cannot be mended
//! here, because there is no skin to give. `match_skins` names such a mesh
//! in the log once.

use bevy::asset::RenderAssetUsages;
use bevy::mesh::skinning::SkinnedMesh;
use bevy::mesh::{MeshVertexAttributeId, PrimitiveTopology, VertexFormat};
use bevy::platform::collections::{HashMap, HashSet};
use bevy::prelude::*;
use bevy::render::RenderApp;

pub(crate) struct MeshShapesPlugin;

impl Plugin for MeshShapesPlugin {
    fn build(&self, app: &mut App) {
        // Nothing is drawn without a renderer.
        if app.get_sub_app(RenderApp).is_none() {
            return;
        }
        app.init_resource::<Shapes>()
            .add_systems(Last, (note_shapes, match_skins).chain());
    }
}

/// A mesh's vertex layout: its attributes, their formats and its topology
/// (what a mesh brings to its pipeline).
pub(crate) type Shape = (
    Vec<(MeshVertexAttributeId, VertexFormat)>,
    PrimitiveTopology,
);

/// The shape of a mesh whose data can be read.
pub(crate) fn shape(data: &Mesh) -> Option<Shape> {
    let attributes = data.try_attributes().ok()?;
    Some((
        attributes
            .map(|(attribute, _)| (attribute.id, attribute.format))
            .collect(),
        data.primitive_topology(),
    ))
}

/// Whether a mesh of `shape` is drawn skinned. Bevy draws a mesh skinned
/// when it has both joint indices and joint weights (`bevy_pbr`'s
/// `is_skinned`).
pub(crate) fn jointed((attributes, _): &Shape) -> bool {
    [Mesh::ATTRIBUTE_JOINT_INDEX, Mesh::ATTRIBUTE_JOINT_WEIGHT]
        .iter()
        .all(|joint| attributes.iter().any(|(id, _)| *id == joint.id))
}

/// Each mesh's shape, noted when the mesh is added or changed, while its
/// data can still be read. A mesh made for the render world only
/// (`RenderAssetUsages::RENDER_WORLD`) has no data in the main world once
/// it is drawn, so the warm-up and `match_skins` could not tell its shape
/// after that.
#[derive(Resource, Default)]
pub(crate) struct Shapes(HashMap<AssetId<Mesh>, Shape>);

/// Notes the shape of each mesh added or changed this frame, and forgets
/// the meshes that are gone. It runs after the asset events are sent and
/// before the frame's meshes go to the render world.
fn note_shapes(
    mut events: MessageReader<AssetEvent<Mesh>>,
    meshes: Res<Assets<Mesh>>,
    mut shapes: ResMut<Shapes>,
) {
    for event in events.read() {
        match *event {
            AssetEvent::Added { id } | AssetEvent::Modified { id } => {
                // A mesh kept in the main world can be read when needed.
                let Some(data) = meshes.get(id) else {
                    continue;
                };
                if data.asset_usage.contains(RenderAssetUsages::MAIN_WORLD) {
                    continue;
                }
                if let Some(shape) = shape(data) {
                    shapes.0.insert(id, shape);
                }
            }
            AssetEvent::Removed { id } | AssetEvent::Unused { id } => {
                shapes.0.remove(&id);
            }
            AssetEvent::LoadedWithDependencies { .. } => {}
        }
    }
}

/// A mesh's shape, read from its data. A mesh whose data has gone to the
/// render world falls back to the shape noted in `Shapes`.
pub(crate) fn shape_of(
    meshes: &Assets<Mesh>,
    shapes: &Shapes,
    mesh: &Handle<Mesh>,
) -> Option<Shape> {
    (meshes.get(mesh).and_then(shape)).or_else(|| shapes.0.get(&mesh.id()).cloned())
}

/// A skin that `match_skins` set aside while its entity's mesh has no joint
/// data.
#[derive(Component)]
pub(crate) struct HeldSkin(SkinnedMesh);

/// Keeps the skin of each mesh entity whose mesh or skin changed this
/// frame in step with the mesh's joint data (the module's doc).
#[allow(clippy::type_complexity)]
fn match_skins(
    meshes: Res<Assets<Mesh>>,
    shapes: Res<Shapes>,
    changed: Query<
        (Entity, &Mesh3d, Option<&SkinnedMesh>, Option<&HeldSkin>),
        Or<(Changed<Mesh3d>, Changed<SkinnedMesh>)>,
    >,
    parents: Query<&ChildOf>,
    names: Query<&Name>,
    mut named: Local<HashSet<AssetId<Mesh>>>,
    mut commands: Commands,
) {
    // The model a mesh entity belongs to: the nearest name up its tree.
    let model = |entity: Entity| {
        std::iter::once(entity)
            .chain(parents.iter_ancestors(entity))
            .find_map(|up| names.get(up).ok())
            .map_or_else(|| "a model".to_string(), |name| format!("model {name}"))
    };
    for (entity, mesh, skin, held) in &changed {
        let Some(has_joints) = shape_of(&meshes, &shapes, &mesh.0).map(|shape| jointed(&shape))
        else {
            continue;
        };
        let mut this = commands.entity(entity);
        match (skin, held, has_joints) {
            (Some(skin), _, false) => {
                this.try_remove::<SkinnedMesh>()
                    .try_insert(HeldSkin(skin.clone()));
                if named.insert(mesh.0.id()) {
                    info!(
                        "a mesh of {} has a skin but no joint data. The mesh is drawn without its skin until it has joint data again (entity {entity})",
                        model(entity)
                    );
                }
            }
            // A new skin came while an old one was set aside.
            (Some(_), Some(_), true) => {
                this.try_remove::<HeldSkin>();
            }
            (None, Some(held), true) => {
                this.try_insert(held.0.clone()).try_remove::<HeldSkin>();
            }
            (None, None, true) if named.insert(mesh.0.id()) => {
                warn!(
                    "a mesh of {} has joint data but no skin. If it is drawn, the GPU refuses the draw and the game quits (entity {entity})",
                    model(entity)
                );
            }
            _ => {}
        }
    }
}

/// `kjk sim probes`' group for the rule that a skin goes only with a mesh
/// that has joint data.
#[cfg(feature = "probes")]
pub fn probes() -> sim::probe::Checks {
    vec![
        (
            "a skin is set aside while its mesh has no joint data, and comes back with the data",
            held_skin_probe(),
        ),
        (
            "the warm-up builds a stand-in only when its skin and its joint data agree",
            crate::warmup::stand_in_skin_probe(),
        ),
        (
            "note_shapes refreshes a render-world mesh's shape when it is modified",
            modified_render_world_shape_probe(),
        ),
    ]
}

/// Gives a skinned entity a mesh without joint data, then its whole mesh back,
/// and reads its skin after each step.
#[cfg(feature = "probes")]
fn held_skin_probe() -> Result<String, String> {
    use bevy::mesh::{Indices, VertexAttributeValues};

    let mut world = World::new();
    world.init_resource::<Assets<Mesh>>();
    world.init_resource::<Shapes>();
    let made = |joints: bool| {
        let mut mesh = Mesh::new(
            PrimitiveTopology::TriangleList,
            RenderAssetUsages::default(),
        )
        .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, vec![[0.0f32; 3]; 3]);
        if joints {
            mesh.insert_attribute(
                Mesh::ATTRIBUTE_JOINT_INDEX,
                VertexAttributeValues::Uint16x4(vec![[0; 4]; 3]),
            );
            mesh.insert_attribute(
                Mesh::ATTRIBUTE_JOINT_WEIGHT,
                vec![[1.0f32, 0.0, 0.0, 0.0]; 3],
            );
        }
        mesh.with_inserted_indices(Indices::U32(vec![0, 1, 2]))
    };
    let mut meshes = world.resource_mut::<Assets<Mesh>>();
    let (whole, jointless) = (meshes.add(made(true)), meshes.add(made(false)));
    let skin = SkinnedMesh {
        inverse_bindposes: Handle::default(),
        joints: vec![Entity::PLACEHOLDER],
    };
    let body = world.spawn((Mesh3d(whole.clone()), skin)).id();
    let system = world.register_system(match_skins);
    let mut steps = Vec::new();
    for (mesh, skinned) in [(None, true), (Some(jointless), false), (Some(whole), true)] {
        if let Some(mesh) = mesh {
            world.entity_mut(body).insert(Mesh3d(mesh));
        }
        world
            .run_system(system)
            .map_err(|error| format!("match_skins did not run: {error}"))?;
        let has = (
            world.get::<SkinnedMesh>(body).is_some(),
            world.get::<HeldSkin>(body).is_some(),
        );
        steps.push(format!("skin {} held {}", has.0, has.1));
        if has != (skinned, !skinned) {
            return Err(format!(
                "expected skin {skinned}, saw {}",
                steps.join(", then ")
            ));
        }
    }
    Ok(steps.join(", then "))
}

/// Modifies a `RENDER_WORLD` mesh from rigid to jointed and verifies
/// `note_shapes` updates its cached shape on `AssetEvent::Modified`.
#[cfg(feature = "probes")]
fn modified_render_world_shape_probe() -> Result<String, String> {
    use bevy::mesh::{Indices, VertexAttributeValues};

    let mut world = World::new();
    world.init_resource::<Assets<Mesh>>();
    world.init_resource::<Messages<AssetEvent<Mesh>>>();
    world.init_resource::<Shapes>();
    let made = |joints: bool| {
        let mut mesh = Mesh::new(
            PrimitiveTopology::TriangleList,
            RenderAssetUsages::RENDER_WORLD,
        )
        .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, vec![[0.0f32; 3]; 3]);
        if joints {
            mesh.insert_attribute(
                Mesh::ATTRIBUTE_JOINT_INDEX,
                VertexAttributeValues::Uint16x4(vec![[0; 4]; 3]),
            );
            mesh.insert_attribute(
                Mesh::ATTRIBUTE_JOINT_WEIGHT,
                vec![[1.0f32, 0.0, 0.0, 0.0]; 3],
            );
        }
        mesh.with_inserted_indices(Indices::U32(vec![0, 1, 2]))
    };

    let handle = world.resource_mut::<Assets<Mesh>>().add(made(false));
    let id = handle.id();
    world
        .resource_mut::<Messages<AssetEvent<Mesh>>>()
        .write(AssetEvent::Added { id });
    let system = world.register_system(note_shapes);
    world
        .run_system(system)
        .map_err(|error| format!("note_shapes (Added) failed: {error}"))?;
    let before = world.resource::<Shapes>().0.get(&id).map(jointed);

    if let Some(mut mesh) = world.resource_mut::<Assets<Mesh>>().get_mut(&handle) {
        *mesh = made(true);
    }
    world
        .resource_mut::<Messages<AssetEvent<Mesh>>>()
        .write(AssetEvent::Modified { id });
    world
        .run_system(system)
        .map_err(|error| format!("note_shapes (Modified) failed: {error}"))?;
    let after = world.resource::<Shapes>().0.get(&id).map(jointed);

    if (before, after) != (Some(false), Some(true)) {
        return Err(format!(
            "expected (Some(false), Some(true)), saw ({before:?}, {after:?})"
        ));
    }
    Ok(format!("before={before:?}, after={after:?}"))
}
