//! What each mesh is made of (its shape: its vertex attributes and its
//! topology), and the rule that a skin goes only with a mesh that has joint
//! data (and a mesh with joint data goes only with a non-empty skin).
//!
//! Bevy decides in two places whether a mesh is drawn skinned. It builds
//! the mesh's pipeline for a skin when the mesh has joint indices and joint
//! weights (`jointed`). It binds joint matrices for the draw when the
//! entity has a `SkinnedMesh` with at least one joint (`skin.rs` skips
//! zero-joint allocations) and is in view. When the two disagree, the GPU
//! refuses the draw, and Bevy quits the game with a validation error.
//!
//! A mesh entity can disagree transiently whenever a system swaps a mesh or
//! skin independently (as a lightsaber cut once did when an empty cut mesh
//! kept its skin before `severing` began removing it directly, causing the
//! warm-up to remember a skinned shape without joint data and crash on
//! returning to Korriban's Shyrack cave, 710kor, or Dantooine's crystal cave,
//! 604dan), when a mesh asset is mutated in place, or when a secondary copy
//! (`MotionProxy`, `MaskCopy`, `Glow` shell) reads a mesh while its source's
//! skin is held aside.
//!
//! `match_skins` keeps the rule for every mesh entity. It runs after every
//! system that changes a mesh or a skin (and whenever a mesh asset is
//! modified in place), before the frame goes to the render world:
//!
//! - An entity whose mesh has no joint data sets its skin aside (`HeldSkin`)
//!   and is drawn without it. The entity takes the skin back when its mesh
//!   has joint data again.
//! - An entity with a zero-joint `SkinnedMesh` has that invalid skin stripped
//!   so Bevy never attempts a zero-sized joint allocation.
//! - An entity whose mesh has joint data but no valid skin sets its `Mesh3d`
//!   aside (`HeldMesh`) and logs a warning once, preventing a fatal GPU
//!   validation crash; the mesh returns automatically if a valid skin arrives
//!   or the mesh asset loses its joint data.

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
/// data can still be read, plus per-mesh jointedness tracking so
/// `match_skins` only re-validates entities when a mesh's jointedness flips
/// or when a mesh that an entity was waiting on finishes loading.
/// A mesh made for the render world only (`RenderAssetUsages::RENDER_WORLD`)
/// has no data in the main world once it is drawn, so the warm-up and
/// `match_skins` could not tell its shape after that.
#[derive(Resource, Default)]
pub struct Shapes {
    map: HashMap<AssetId<Mesh>, Shape>,
    jointed_known: HashMap<AssetId<Mesh>, bool>,
    pending: HashSet<AssetId<Mesh>>,
    recheck: HashSet<AssetId<Mesh>>,
}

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
            AssetEvent::Added { id } => {
                let Some(data) = meshes.get(id) else {
                    continue;
                };
                let Some(s) = shape(data) else {
                    continue;
                };
                let is_j = jointed(&s);
                shapes.jointed_known.insert(id, is_j);
                if !data.asset_usage.contains(RenderAssetUsages::MAIN_WORLD) {
                    shapes.map.insert(id, s);
                }
                if shapes.pending.remove(&id) {
                    shapes.recheck.insert(id);
                }
            }
            AssetEvent::Modified { id } => {
                let Some(data) = meshes.get(id) else {
                    continue;
                };
                let Some(s) = shape(data) else {
                    continue;
                };
                let is_j = jointed(&s);
                let prev = shapes.jointed_known.insert(id, is_j);
                if prev != Some(is_j) || shapes.pending.remove(&id) {
                    shapes.recheck.insert(id);
                }
                if data.asset_usage.contains(RenderAssetUsages::MAIN_WORLD) {
                    shapes.map.remove(&id);
                } else {
                    shapes.map.insert(id, s);
                }
            }
            AssetEvent::Removed { id } | AssetEvent::Unused { id } => {
                shapes.map.remove(&id);
                shapes.jointed_known.remove(&id);
                shapes.pending.remove(&id);
                shapes.recheck.remove(&id);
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
    (meshes.get(mesh).and_then(shape)).or_else(|| shapes.map.get(&mesh.id()).cloned())
}

/// Whether `mesh` has both joint indices and joint weights, reading from
/// `meshes` when available and falling back to `Shapes` for `RENDER_WORLD`
/// meshes.
pub fn is_jointed(
    meshes: &Assets<Mesh>,
    shapes: Option<&Shapes>,
    mesh: &Handle<Mesh>,
) -> Option<bool> {
    let found = match shapes {
        Some(shapes) => shape_of(meshes, shapes, mesh),
        None => meshes.get(mesh).and_then(shape),
    };
    found.map(|shape| jointed(&shape))
}

/// A skin that `match_skins` set aside while its entity's mesh has no joint
/// data.
#[derive(Component)]
pub struct HeldSkin(SkinnedMesh);

impl HeldSkin {
    #[cfg(feature = "probes")]
    pub fn for_probe(skin: SkinnedMesh) -> Self {
        Self(skin)
    }
}

/// A jointed mesh that `match_skins` set aside because its entity had no
/// valid non-empty `SkinnedMesh`. Removing `Mesh3d` before `ExtractSchedule`
/// stops Bevy from drawing the entity with mismatched bind group layouts.
#[derive(Component)]
pub struct HeldMesh(Mesh3d);

/// The valid non-empty skin of an entity, whether currently active or held
/// aside in `HeldSkin`, for secondary mesh copiers (`MotionProxy`,
/// `MaskCopy`, `Glow` shells) that run in `PostUpdate` before `Last::match_skins`.
pub fn effective_skin<'a>(
    skin: Option<&'a SkinnedMesh>,
    held: Option<&'a HeldSkin>,
) -> Option<&'a SkinnedMesh> {
    skin.filter(|s| !s.joints.is_empty())
        .or_else(|| held.map(|h| &h.0).filter(|s| !s.joints.is_empty()))
}

/// The skin a secondary copy (`MotionProxy`, `MaskCopy`, `Glow` shell)
/// should carry for `mesh`: `effective_skin` when `mesh` is jointed (or when
/// its shape is unknown and `skin` is active), and `None` when `mesh` has no
/// joint data.
pub fn skin_for_copy<'a>(
    meshes: &Assets<Mesh>,
    shapes: Option<&Shapes>,
    mesh: &Handle<Mesh>,
    skin: Option<&'a SkinnedMesh>,
    held: Option<&'a HeldSkin>,
) -> Option<&'a SkinnedMesh> {
    match is_jointed(meshes, shapes, mesh) {
        Some(true) => effective_skin(skin, held),
        Some(false) => None,
        None => skin.filter(|s| !s.joints.is_empty()),
    }
}

type SkinCheckItem<'a> = (
    Entity,
    Option<&'a Mesh3d>,
    Option<&'a HeldMesh>,
    Option<&'a SkinnedMesh>,
    Option<&'a HeldSkin>,
);

/// Keeps the skin and mesh of each mesh entity in step with the mesh's joint
/// data (the module's doc).
#[allow(clippy::type_complexity, clippy::too_many_arguments)]
pub(crate) fn match_skins(
    meshes: Res<Assets<Mesh>>,
    mut shapes: ResMut<Shapes>,
    changed: Query<SkinCheckItem<'_>, Or<(Changed<Mesh3d>, Changed<SkinnedMesh>)>>,
    all_meshes: Query<SkinCheckItem<'_>, Or<(With<Mesh3d>, With<HeldMesh>)>>,
    parents: Query<&ChildOf>,
    names: Query<&Name>,
    mut named: Local<HashSet<AssetId<Mesh>>>,
    mut empty_named: Local<HashSet<Entity>>,
    mut commands: Commands,
) {
    let recheck = std::mem::take(&mut shapes.recheck);
    let mut newly_pending: Vec<AssetId<Mesh>> = Vec::new();
    // The model a mesh entity belongs to: the nearest name up its tree.
    let model = |entity: Entity| {
        std::iter::once(entity)
            .chain(parents.iter_ancestors(entity))
            .find_map(|up| names.get(up).ok())
            .map_or_else(|| "a model".to_string(), |name| format!("model {name}"))
    };
    let mut visited = HashSet::new();
    let mut inspect = |(entity, mesh, held_mesh, skin, held_skin): SkinCheckItem<'_>| {
        if !visited.insert(entity) {
            return;
        }
        let mut this = commands.entity(entity);
        // Strip zero-joint skins: Bevy's `SkinUniforms` allocator returns
        // `None` for 0 joints, leaving `current_skin_byte_offset = None`
        // (`mesh_layout`) while a jointed mesh specializes `skinned_motion_mesh_layout`.
        let valid_skin = match skin {
            Some(s) if s.joints.is_empty() => {
                this.try_remove::<SkinnedMesh>();
                if empty_named.insert(entity) {
                    warn!(
                        "a skin of {} has zero joints. Removing the empty skin to prevent a GPU validation error (entity {entity})",
                        model(entity)
                    );
                }
                None
            }
            other => other,
        };
        let valid_held_skin = match held_skin {
            Some(h) if h.0.joints.is_empty() => {
                this.try_remove::<HeldSkin>();
                None
            }
            other => other,
        };

        // If a new `Mesh3d` was inserted while an older jointed mesh was held
        // aside, discard the stale `HeldMesh` and validate the new mesh.
        if mesh.is_some() && held_mesh.is_some() {
            this.try_remove::<HeldMesh>();
        }

        match (mesh, held_mesh) {
            (Some(mesh), _) => {
                let Some(has_joints) =
                    shape_of(&meshes, &shapes, &mesh.0).map(|shape| jointed(&shape))
                else {
                    newly_pending.push(mesh.0.id());
                    return;
                };
                match (valid_skin, valid_held_skin, has_joints) {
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
                    (None, None, true) => {
                        this.try_remove::<Mesh3d>()
                            .try_insert(HeldMesh(mesh.clone()));
                        if named.insert(mesh.0.id()) {
                            warn!(
                                "a mesh of {} has joint data but no valid skin. Setting the mesh aside until a valid skin is present to prevent a GPU validation crash (entity {entity})",
                                model(entity)
                            );
                        }
                    }
                    _ => {}
                }
            }
            (None, Some(held_mesh)) => {
                let Some(has_joints) =
                    shape_of(&meshes, &shapes, &held_mesh.0.0).map(|shape| jointed(&shape))
                else {
                    newly_pending.push(held_mesh.0.0.id());
                    return;
                };
                match (valid_skin, valid_held_skin, has_joints) {
                    (Some(_), _, true) => {
                        this.try_insert(held_mesh.0.clone())
                            .try_remove::<HeldMesh>()
                            .try_remove::<HeldSkin>();
                    }
                    (None, Some(held), true) => {
                        this.try_insert((held_mesh.0.clone(), held.0.clone()))
                            .try_remove::<HeldMesh>()
                            .try_remove::<HeldSkin>();
                    }
                    (Some(skin), _, false) => {
                        this.try_insert((held_mesh.0.clone(), HeldSkin(skin.clone())))
                            .try_remove::<HeldMesh>()
                            .try_remove::<SkinnedMesh>();
                    }
                    (None, _, false) => {
                        this.try_insert(held_mesh.0.clone())
                            .try_remove::<HeldMesh>();
                    }
                    (None, None, true) => {}
                }
            }
            (None, None) => {}
        }
    };

    for item in &changed {
        inspect(item);
    }
    if !recheck.is_empty() {
        for item in &all_meshes {
            let id = item
                .1
                .map(|m| m.0.id())
                .or_else(|| item.2.map(|h| h.0.0.id()));
            if id.is_some_and(|id| recheck.contains(&id)) {
                inspect(item);
            }
        }
    }
    shapes.pending.extend(newly_pending);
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
        (
            "a jointed mesh without a skin is held aside until a valid skin arrives",
            held_mesh_probe(),
        ),
        (
            "an empty-joint SkinnedMesh is stripped and its jointed mesh held aside",
            empty_skin_probe(),
        ),
        (
            "modifying a Mesh asset in place re-runs match_skins only when jointedness flips",
            in_place_modified_mesh_probe(),
        ),
        (
            "a mesh asset loaded after its entity spawns is re-checked on AssetEvent::Added",
            late_added_mesh_probe(),
        ),
        (
            "motion_proxy does not leave a jointed mesh unskinned while source skin is held",
            crate::motion_proxy::held_skin_proxy_probe(),
        ),
        (
            "motion_proxy recovers a fresh proxy after its source mesh is held and restored",
            crate::motion_proxy::held_mesh_proxy_restore_probe(),
        ),
        (
            "a mesh and a motion proxy stay out of the prepass while their main pass compiles",
            crate::prepass_wait::wait_probe(),
        ),
        (
            "a creature made in play waits out of sight for its meshes' pipelines for 150 ms at most",
            crate::warmup::held_probe(),
        ),
        (
            "a pair drawn by a stand-in counts as compiled once all the stand-in's pipelines are, and a failed one is not drawn again",
            crate::warmup::settle_probe(),
        ),
        (
            "a pair the loading screen waits for keeps the stand-in the background lane drew it with",
            crate::warmup::take_probe(),
        ),
        (
            "the next session asks again for a pair behind a doorway",
            crate::warmup::doorway_again_probe(),
        ),
        (
            "a stand-in waits for its prepass pipeline too, fails with a refused one, and is stuck only after 30 seconds",
            crate::substitute::watch_probe(),
        ),
        (
            "a mesh made in play is drawn as the nearest substitute whose pipelines are compiled",
            crate::substitute::substitute_probe(),
        ),
        (
            "a pipeline only background stand-ins draw with is created in the background lane, and stays there while queued",
            crate::lanes::lane_probe(),
        ),
        (
            "a creature shown after it waited hangs under the scene's root with its transform",
            crate::warmup::show_probe(),
        ),
        (
            "every forecast set is looked up, also one set over the last area's",
            crate::warmup::forecast_probe(),
        ),
        (
            "a forecast notes its reads as they go, and the next visit goes on where the last one ended",
            crate::warmup::forecast_partial_probe(),
        ),
        (
            "a keyed alpha leaves a substitute alone while the look wanted is the material's own",
            crate::substitute::keyed_look_probe(),
        ),
        (
            "a material drawn from both sides stays so after its substitute is put back",
            crate::substitute::both_sides_probe(),
        ),
        (
            "a lasting copy of a material drawn as a substitute has the material's own look",
            crate::substitute::copy_probe(),
        ),
        (
            "a material made anew while drawn as a substitute keeps its new look",
            crate::substitute::made_anew_probe(),
        ),
        (
            "a plain substitute of a creature wet through its roughness map is dry",
            crate::substitute::wet_plain_probe(),
        ),
    ]
}

#[cfg(feature = "probes")]
fn probe_mesh(usage: RenderAssetUsages, joints: bool) -> Mesh {
    use bevy::mesh::{Indices, VertexAttributeValues};

    let mut mesh = Mesh::new(PrimitiveTopology::TriangleList, usage)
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
}

/// Gives a skinned entity a mesh without joint data, then its whole mesh back,
/// and reads its skin after each step.
#[cfg(feature = "probes")]
fn held_skin_probe() -> Result<String, String> {
    let mut world = World::new();
    world.init_resource::<Assets<Mesh>>();
    world.init_resource::<Shapes>();
    let mut meshes = world.resource_mut::<Assets<Mesh>>();
    let (whole, jointless) = (
        meshes.add(probe_mesh(RenderAssetUsages::default(), true)),
        meshes.add(probe_mesh(RenderAssetUsages::default(), false)),
    );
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
    let mut world = World::new();
    world.init_resource::<Assets<Mesh>>();
    world.init_resource::<Messages<AssetEvent<Mesh>>>();
    world.init_resource::<Shapes>();

    let handle = world
        .resource_mut::<Assets<Mesh>>()
        .add(probe_mesh(RenderAssetUsages::RENDER_WORLD, false));
    let id = handle.id();
    world
        .resource_mut::<Messages<AssetEvent<Mesh>>>()
        .write(AssetEvent::Added { id });
    let system = world.register_system(note_shapes);
    world
        .run_system(system)
        .map_err(|error| format!("note_shapes (Added) failed: {error}"))?;
    let before = world.resource::<Shapes>().map.get(&id).map(jointed);

    if let Some(mut mesh) = world.resource_mut::<Assets<Mesh>>().get_mut(&handle) {
        *mesh = probe_mesh(RenderAssetUsages::RENDER_WORLD, true);
    }
    world
        .resource_mut::<Messages<AssetEvent<Mesh>>>()
        .write(AssetEvent::Modified { id });
    world
        .run_system(system)
        .map_err(|error| format!("note_shapes (Modified) failed: {error}"))?;
    let after = world.resource::<Shapes>().map.get(&id).map(jointed);

    if (before, after) != (Some(false), Some(true)) {
        return Err(format!(
            "expected (Some(false), Some(true)), saw ({before:?}, {after:?})"
        ));
    }
    Ok(format!("before={before:?}, after={after:?}"))
}

/// Spawns a jointed mesh without a `SkinnedMesh` and verifies `match_skins`
/// sets `Mesh3d` aside in `HeldMesh`, then restores it once a valid skin is
/// inserted.
#[cfg(feature = "probes")]
fn held_mesh_probe() -> Result<String, String> {
    let mut world = World::new();
    world.init_resource::<Assets<Mesh>>();
    world.init_resource::<Shapes>();
    let jointed_mesh = world
        .resource_mut::<Assets<Mesh>>()
        .add(probe_mesh(RenderAssetUsages::default(), true));
    let entity = world.spawn(Mesh3d(jointed_mesh)).id();
    let system = world.register_system(match_skins);

    world
        .run_system(system)
        .map_err(|error| format!("match_skins failed: {error}"))?;
    if world.get::<Mesh3d>(entity).is_some() || world.get::<HeldMesh>(entity).is_none() {
        return Err("expected Mesh3d to be held aside in HeldMesh when skin is missing".into());
    }

    world.entity_mut(entity).insert(SkinnedMesh {
        inverse_bindposes: Handle::default(),
        joints: vec![Entity::PLACEHOLDER],
    });
    world
        .run_system(system)
        .map_err(|error| format!("match_skins restore failed: {error}"))?;
    if world.get::<Mesh3d>(entity).is_none() || world.get::<HeldMesh>(entity).is_some() {
        return Err("expected Mesh3d to be restored once valid SkinnedMesh arrived".into());
    }
    Ok("held aside without skin, restored with valid skin".into())
}

/// Verifies a `SkinnedMesh` with zero joints is stripped and its jointed mesh
/// is held aside so Bevy never binds a mismatched layout.
#[cfg(feature = "probes")]
fn empty_skin_probe() -> Result<String, String> {
    let mut world = World::new();
    world.init_resource::<Assets<Mesh>>();
    world.init_resource::<Shapes>();
    let jointed_mesh = world
        .resource_mut::<Assets<Mesh>>()
        .add(probe_mesh(RenderAssetUsages::default(), true));
    let entity = world
        .spawn((
            Mesh3d(jointed_mesh),
            SkinnedMesh {
                inverse_bindposes: Handle::default(),
                joints: Vec::new(),
            },
        ))
        .id();
    let system = world.register_system(match_skins);
    world
        .run_system(system)
        .map_err(|error| format!("match_skins failed: {error}"))?;
    if world.get::<SkinnedMesh>(entity).is_some() {
        return Err("empty SkinnedMesh was not removed".into());
    }
    if world.get::<Mesh3d>(entity).is_some() || world.get::<HeldMesh>(entity).is_none() {
        return Err("jointed mesh with empty SkinnedMesh was not held aside".into());
    }
    Ok("empty SkinnedMesh stripped and jointed mesh held aside".into())
}

/// Mutates a `Mesh` asset in place (without touching `Mesh3d` or `SkinnedMesh`)
/// and verifies `(note_shapes, match_skins)` catches the transition both ways.
#[cfg(feature = "probes")]
fn in_place_modified_mesh_probe() -> Result<String, String> {
    let mut world = World::new();
    world.init_resource::<Assets<Mesh>>();
    world.init_resource::<Messages<AssetEvent<Mesh>>>();
    world.init_resource::<Shapes>();

    let handle = world
        .resource_mut::<Assets<Mesh>>()
        .add(probe_mesh(RenderAssetUsages::default(), true));
    let id = handle.id();
    let entity = world
        .spawn((
            Mesh3d(handle.clone()),
            SkinnedMesh {
                inverse_bindposes: Handle::default(),
                joints: vec![Entity::PLACEHOLDER],
            },
        ))
        .id();
    let note = world.register_system(note_shapes);
    let check = world.register_system(match_skins);

    world
        .resource_mut::<Messages<AssetEvent<Mesh>>>()
        .write(AssetEvent::Added { id });
    world.run_system(note).map_err(|e| format!("note: {e}"))?;
    world.run_system(check).map_err(|e| format!("check: {e}"))?;
    if world.get::<SkinnedMesh>(entity).is_none() {
        return Err("expected initial SkinnedMesh to stay active".into());
    }

    // Modifying a mesh without flipping jointedness must not trigger a full-world recheck.
    world
        .resource_mut::<Messages<AssetEvent<Mesh>>>()
        .write(AssetEvent::Modified { id });
    world.run_system(note).map_err(|e| format!("note: {e}"))?;
    if !world.resource::<Shapes>().recheck.is_empty() {
        return Err("non-flipping Modified event should not schedule recheck".into());
    }
    world.run_system(check).map_err(|e| format!("check: {e}"))?;

    // Mutate the Mesh asset in place to remove joint attributes without
    // touching `Mesh3d` or `SkinnedMesh`.
    if let Some(mut mesh) = world.resource_mut::<Assets<Mesh>>().get_mut(&handle) {
        *mesh = probe_mesh(RenderAssetUsages::default(), false);
    }
    world
        .resource_mut::<Messages<AssetEvent<Mesh>>>()
        .write(AssetEvent::Modified { id });
    world.run_system(note).map_err(|e| format!("note: {e}"))?;
    world.run_system(check).map_err(|e| format!("check: {e}"))?;
    if world.get::<SkinnedMesh>(entity).is_some() || world.get::<HeldSkin>(entity).is_none() {
        return Err("expected in-place joint removal to move SkinnedMesh into HeldSkin".into());
    }

    // Mutate back to jointed in place: `HeldSkin` must be restored.
    if let Some(mut mesh) = world.resource_mut::<Assets<Mesh>>().get_mut(&handle) {
        *mesh = probe_mesh(RenderAssetUsages::default(), true);
    }
    world
        .resource_mut::<Messages<AssetEvent<Mesh>>>()
        .write(AssetEvent::Modified { id });
    world.run_system(note).map_err(|e| format!("note: {e}"))?;
    world.run_system(check).map_err(|e| format!("check: {e}"))?;
    if world.get::<SkinnedMesh>(entity).is_none() || world.get::<HeldSkin>(entity).is_some() {
        return Err("expected in-place joint restoration to restore SkinnedMesh".into());
    }
    Ok("in-place mesh modification moved skin to HeldSkin and restored it; non-flipping edits skipped recheck".into())
}

/// Spawns a skinned entity referencing a `Mesh` handle before the asset is
/// inserted into `Assets<Mesh>`, then delivers `AssetEvent::Added` with a
/// jointless mesh and verifies `match_skins` sets its skin aside.
#[cfg(feature = "probes")]
fn late_added_mesh_probe() -> Result<String, String> {
    let mut world = World::new();
    world.init_resource::<Assets<Mesh>>();
    world.init_resource::<Messages<AssetEvent<Mesh>>>();
    world.init_resource::<Shapes>();

    let handle = world.resource_mut::<Assets<Mesh>>().reserve_handle();
    let id = handle.id();
    let entity = world
        .spawn((
            Mesh3d(handle.clone()),
            SkinnedMesh {
                inverse_bindposes: Handle::default(),
                joints: vec![Entity::PLACEHOLDER],
            },
        ))
        .id();
    let note = world.register_system(note_shapes);
    let check = world.register_system(match_skins);

    // Frame 1: asset does not exist yet; entity's mesh id is recorded as pending.
    world.run_system(note).map_err(|e| format!("note: {e}"))?;
    world.run_system(check).map_err(|e| format!("check: {e}"))?;
    if world.get::<SkinnedMesh>(entity).is_none() {
        return Err("skin should stay until mesh asset arrives".into());
    }

    // Frame 2: asset arrives as jointless -> AssetEvent::Added must re-check entity.
    let _ = world
        .resource_mut::<Assets<Mesh>>()
        .insert(&handle, probe_mesh(RenderAssetUsages::default(), false));
    world
        .resource_mut::<Messages<AssetEvent<Mesh>>>()
        .write(AssetEvent::Added { id });
    world.run_system(note).map_err(|e| format!("note: {e}"))?;
    world.run_system(check).map_err(|e| format!("check: {e}"))?;
    if world.get::<SkinnedMesh>(entity).is_some() || world.get::<HeldSkin>(entity).is_none() {
        return Err("expected late AssetEvent::Added to move skin into HeldSkin".into());
    }
    Ok("late-loaded jointless mesh re-checked on AssetEvent::Added".into())
}
