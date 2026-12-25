//! Motion proxies: depth and motion in a camera's prepass for the blended
//! opaque surfaces (`Surface::OpaqueAlpha`: characters' skins, hair,
//! foliage), which Bevy's prepass leaves out with everything blended.
//!
//! While the scene camera draws the motion prepass (`prepasses`), each mesh
//! drawn so has a proxy: its own entity, not a child (whatever walks a
//! model's meshes to fade, tint or copy them never meets one), on the same
//! mesh, skin, place and visibility, every frame, with a copy of its
//! material that draws only into the prepass (`OdysseyMaterial::
//! motion_only`): depth and motion where the surface is solid
//! (`material::PROXY_SOLID`), and nothing in the main pass. The mesh itself
//! draws as before; its pixels the proxy covers now say how they moved, as
//! the opaque ones' do.
//!
//! A proxy goes with its mesh (despawned, or drawn otherwise), and every
//! proxy goes when the camera no longer draws the motion prepass. The
//! proxies follow that prepass and never cause it.

use bevy::asset::AssetEventSystems;
use bevy::camera::primitives::Aabb;
use bevy::camera::visibility::{NoAutoAabb, NoFrustumCulling, RenderLayers, VisibilitySystems};
use bevy::ecs::lifecycle::HookContext;
use bevy::ecs::world::DeferredWorld;
use bevy::mesh::MeshTag;
use bevy::mesh::skinning::SkinnedMesh;
use bevy::platform::collections::HashMap;
use bevy::prelude::*;
use bevy::transform::TransformSystems;
use console::{DumpDue, DumpFacts};

use crate::material::{MotionFacts, OdysseyMaterial};
use crate::mesh_shapes::{HeldMesh, HeldSkin, Shapes, is_jointed, skin_for_copy};
use crate::warmup::StandIn;
use kjk_game::prepasses::Prepasses;

/// System set covering `motion_proxy`'s spawn and sync systems (`stand_in`, `follow`).
#[derive(SystemSet, Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) struct ProxiesSynced;

pub struct MotionProxyPlugin;

impl Plugin for MotionProxyPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<ProxyMaterials>().add_systems(
            PostUpdate,
            (
                // Where the meshes stand and whether they show this frame, and
                // before the frame's visibility and asset changes are taken.
                (stand_in, follow)
                    .chain()
                    .in_set(ProxiesSynced)
                    .after(TransformSystems::Propagate)
                    .after(VisibilitySystems::VisibilityPropagate)
                    .before(VisibilitySystems::CheckVisibility)
                    .before(AssetEventSystems),
                // Bevy works out the meshes' boxes after the asset changes.
                copy_bounds
                    .after(follow)
                    .after(VisibilitySystems::CalculateBounds)
                    .before(VisibilitySystems::CheckVisibility),
            ),
        );
    }
}

/// A proxy, standing for the mesh entity `of`.
#[derive(Component)]
pub struct MotionProxy {
    of: Entity,
}

impl MotionProxy {
    /// The mesh entity this proxy stands for.
    pub(crate) fn of(&self) -> Entity {
        self.of
    }

    #[cfg(feature = "probes")]
    pub fn for_probe(of: Entity) -> Self {
        Self { of }
    }
}

/// A mesh entity's proxy, which goes when this does.
#[derive(Component)]
#[component(on_remove = drop_proxy)]
struct Proxied(Entity);

fn drop_proxy(mut world: DeferredWorld, context: HookContext) {
    if let Some(&Proxied(proxy)) = world.get::<Proxied>(context.entity) {
        world.commands().entity(proxy).try_despawn();
    }
}

/// The proxies' materials, one for each material a proxied mesh draws with,
/// and what of it each copied (made anew when that changes).
#[derive(Resource, Default)]
struct ProxyMaterials(HashMap<AssetId<OdysseyMaterial>, (Handle<OdysseyMaterial>, MotionFacts)>);

impl ProxyMaterials {
    /// `source`'s proxy material, made now if it has none.
    fn of(
        &mut self,
        source: &Handle<OdysseyMaterial>,
        materials: &mut Assets<OdysseyMaterial>,
    ) -> Option<Handle<OdysseyMaterial>> {
        if let Some((proxy, _)) = self.0.get(&source.id()) {
            return Some(proxy.clone());
        }
        let copied = materials.get(source)?.clone();
        let facts = copied.motion_facts();
        let proxy = materials.add(copied.motion_only());
        self.0.insert(source.id(), (proxy.clone(), facts));
        Some(proxy)
    }

    /// Each proxy material copied again where its source changed, and
    /// dropped where its source is gone.
    fn refresh(&mut self, materials: &mut Assets<OdysseyMaterial>) {
        self.0.retain(|&source, (proxy, facts)| {
            let Some(now) = materials.get(source) else {
                return false;
            };
            let now_facts = now.motion_facts();
            if now_facts != *facts {
                let copied = now.clone().motion_only();
                *facts = now_facts;
                if let Some(mut material) = materials.get_mut(&*proxy) {
                    *material = copied;
                }
            }
            true
        });
    }
}

/// A mesh entity a proxy may stand for, and what the proxy copies of it.
type Source = (
    Entity,
    &'static Mesh3d,
    &'static MeshMaterial3d<OdysseyMaterial>,
    Option<&'static SkinnedMesh>,
    Option<&'static HeldSkin>,
    &'static GlobalTransform,
    &'static InheritedVisibility,
    Option<&'static RenderLayers>,
    Option<&'static Aabb>,
    Option<&'static MeshTag>,
    Has<NoFrustumCulling>,
    Has<NoAutoAabb>,
    Option<&'static Proxied>,
);

/// Gives each mesh that wants one a proxy, and takes it from one that no
/// longer does (or from every mesh, when there is no motion prepass).
#[allow(clippy::type_complexity, clippy::too_many_arguments)]
fn stand_in(
    prepasses: Option<Res<Prepasses>>,
    lighting: Option<Res<kjk_game::rolloff::LightingMode>>,
    visual: Option<Res<kjk_game::visual_settings::VisualSettings>>,
    mut proxies: ResMut<ProxyMaterials>,
    mut materials: ResMut<Assets<OdysseyMaterial>>,
    meshes: Res<Assets<Mesh>>,
    shapes: Option<Res<Shapes>>,
    sources: Query<Source, (Without<MotionProxy>, Without<StandIn>)>,
    live_proxies: Query<(), With<MotionProxy>>,
    proxied: Query<Entity, With<Proxied>>,
    mut commands: Commands,
) {
    let modern_water = lighting.is_some_and(|l| l.enhanced())
        && visual
            .as_deref()
            .map_or_else(kjk_game::render_options::modern_water_enabled, |v| {
                v.modern_water
            });
    if !prepasses.is_some_and(|prepasses| prepasses.motion) {
        for entity in &proxied {
            commands.entity(entity).try_remove::<Proxied>();
        }
        proxies.0.clear();
        return;
    }
    proxies.refresh(&mut materials);
    let scene = RenderLayers::default();
    for (
        entity,
        mesh,
        material,
        skin,
        held_skin,
        global,
        shown,
        layers,
        aabb,
        tag,
        unculled,
        fixed_box,
        proxied_comp,
    ) in &sources
    {
        let has_live_proxy = proxied_comp.is_some_and(|p| live_proxies.contains(p.0));
        let wants = layers.is_none_or(|layers| layers.intersects(&scene))
            && materials
                .get(&material.0)
                .is_some_and(|m| m.wants_proxy_with(modern_water));
        if !wants {
            if proxied_comp.is_some() {
                commands.entity(entity).try_remove::<Proxied>();
            }
            continue;
        }
        let Some(proxy_material) = proxies.of(&material.0, &mut materials) else {
            continue;
        };
        if has_live_proxy {
            continue;
        }
        let copy_skin = skin_for_copy(&meshes, shapes.as_deref(), &mesh.0, skin, held_skin);
        if copy_skin.is_none() && is_jointed(&meshes, shapes.as_deref(), &mesh.0) == Some(true) {
            if proxied_comp.is_some() {
                commands.entity(entity).try_remove::<Proxied>();
            }
            continue;
        }
        let mut proxy = commands.spawn((
            MotionProxy { of: entity },
            Mesh3d(mesh.0.clone()),
            MeshMaterial3d(proxy_material),
            *global,
            *shown,
        ));
        if let Some(tag) = tag
            && tag.value & kjk_game::first_person::NEAR_CUT_TAG != 0
        {
            proxy.insert(MeshTag::new(kjk_game::first_person::NEAR_CUT_TAG));
        }
        if let Some(skin) = copy_skin {
            proxy.insert(skin.clone());
        }
        if let Some(aabb) = aabb {
            proxy.insert(*aabb);
        }
        if unculled {
            proxy.insert(NoFrustumCulling);
        }
        if fixed_box {
            proxy.insert(NoAutoAabb);
        }
        let proxy = proxy.id();
        commands.entity(entity).try_insert(Proxied(proxy));
    }
}

/// Puts each proxy where its mesh is this frame, with the mesh's material,
/// skin, place and visibility. The dump also counts the proxies.
#[allow(clippy::type_complexity, clippy::too_many_arguments)]
fn follow(
    mut proxies: Query<(
        Entity,
        &MotionProxy,
        Option<&mut Mesh3d>,
        Has<HeldMesh>,
        &mut MeshMaterial3d<OdysseyMaterial>,
        Option<&mut SkinnedMesh>,
        &mut GlobalTransform,
        &mut InheritedVisibility,
        Option<&MeshTag>,
        Has<NoFrustumCulling>,
    )>,
    sources: Query<Source, (Without<MotionProxy>, Without<StandIn>)>,
    materials: Res<ProxyMaterials>,
    meshes: Res<Assets<Mesh>>,
    shapes: Option<Res<Shapes>>,
    (mut facts, dump_due): (ResMut<DumpFacts>, Res<DumpDue>),
    mut commands: Commands,
) {
    for (
        entity,
        proxy,
        mesh,
        proxy_held_mesh,
        mut material,
        skin,
        mut global,
        mut shown,
        proxy_tag,
        unculled,
    ) in &mut proxies
    {
        let Ok((
            _,
            its_mesh,
            its_material,
            its_skin,
            its_held_skin,
            its_global,
            its_shown,
            _,
            _,
            its_tag,
            its_unculled,
            _,
            _,
        )) = sources.get(proxy.of)
        else {
            commands.entity(entity).try_despawn();
            // Clear `Proxied` on the source too so if its `Mesh3d` was only
            // temporarily held aside (`HeldMesh`), `stand_in` recreates a
            // fresh proxy when `Mesh3d` returns.
            commands.entity(proxy.of).try_remove::<Proxied>();
            continue;
        };
        if let Some((handle, _)) = materials.0.get(&its_material.0.id())
            && material.0 != *handle
        {
            material.0 = handle.clone();
        }
        global.set_if_neq(*its_global);
        shown.set_if_neq(*its_shown);
        // What the mesh took or lost since its proxy was made, resolving
        // `HeldSkin` too so a source swapping back to a jointed mesh before
        // `Last::match_skins` never leaves its proxy jointed without a skin.
        let wanted_skin = skin_for_copy(
            &meshes,
            shapes.as_deref(),
            &its_mesh.0,
            its_skin,
            its_held_skin,
        );
        let mut proxy_cmd = commands.entity(entity);
        match mesh {
            Some(mut mesh) => {
                if mesh.0 != its_mesh.0 {
                    mesh.0 = its_mesh.0.clone();
                }
            }
            None if proxy_held_mesh
                && (wanted_skin.is_some()
                    || is_jointed(&meshes, shapes.as_deref(), &its_mesh.0) != Some(true)) =>
            {
                proxy_cmd
                    .try_insert(Mesh3d(its_mesh.0.clone()))
                    .try_remove::<HeldMesh>();
            }
            None => {}
        }
        match (skin, wanted_skin) {
            (Some(mut skin), Some(its_skin)) => {
                if skin.joints != its_skin.joints
                    || skin.inverse_bindposes != its_skin.inverse_bindposes
                {
                    *skin = its_skin.clone();
                }
            }
            (None, Some(its_skin)) => {
                proxy_cmd.try_insert(its_skin.clone());
            }
            (Some(_), None) => {
                proxy_cmd.try_remove::<SkinnedMesh>();
            }
            (None, None) => {}
        }
        if its_unculled && !unculled {
            proxy_cmd.try_insert(NoFrustumCulling);
        }
        let wants_cut =
            its_tag.is_some_and(|tag| tag.value & kjk_game::first_person::NEAR_CUT_TAG != 0);
        let has_cut =
            proxy_tag.is_some_and(|tag| tag.value & kjk_game::first_person::NEAR_CUT_TAG != 0);
        if wants_cut && !has_cut {
            proxy_cmd.try_insert(MeshTag::new(kjk_game::first_person::NEAR_CUT_TAG));
        } else if !wants_cut && has_cut {
            proxy_cmd.try_remove::<MeshTag>();
        }
    }
    if dump_due.0 {
        facts.0.insert(
            "motion_proxies".into(),
            serde_json::json!(proxies.iter().len()),
        );
    }
}

fn copy_bounds(
    mut proxies: Query<(Entity, &MotionProxy, Option<&mut Aabb>)>,
    sources: Query<&Aabb, Without<MotionProxy>>,
    mut commands: Commands,
) {
    for (entity, proxy, aabb) in &mut proxies {
        let Ok(its_aabb) = sources.get(proxy.of) else {
            continue;
        };
        match aabb {
            Some(mut aabb) => {
                aabb.set_if_neq(*its_aabb);
            }
            None => {
                commands.entity(entity).try_insert(*its_aabb);
            }
        }
    }
}

/// Verifies `motion_proxy` ignores `StandIn` entities and resolves `HeldSkin`
/// when a source swaps from a jointless mesh back to a jointed mesh before
/// `Last::match_skins` restores `SkinnedMesh`.
#[cfg(feature = "probes")]
pub(crate) fn held_skin_proxy_probe() -> Result<String, String> {
    use bevy::asset::RenderAssetUsages;
    use bevy::mesh::{Indices, PrimitiveTopology, VertexAttributeValues};

    let make_mesh = |joints: bool| {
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

    let mut world = World::new();
    let mut prepasses = Prepasses::default();
    prepasses.motion = true;
    world.insert_resource(prepasses);
    world.init_resource::<ProxyMaterials>();
    world.init_resource::<Assets<OdysseyMaterial>>();
    world.init_resource::<Assets<Mesh>>();
    world.init_resource::<Shapes>();
    world.init_resource::<DumpFacts>();
    world.init_resource::<DumpDue>();

    let lighting = kjk_game::lights::Lighting {
        self_illum: [0.0; 3],
        ambient: [1.0; 3],
        diffuse: [1.0; 3],
        alpha: 1.0,
        is_static: false,
        is_room: false,
        room_flat: false,
        fogged: false,
    };
    let area = kjk_game::lights::AreaLight::ambient([1.0; 3]);
    let mat = world
        .resource_mut::<Assets<OdysseyMaterial>>()
        .add(OdysseyMaterial::new(
            Vec4::ONE,
            None,
            None,
            None,
            kjk_game::surface::Surface::OpaqueAlpha,
            &lighting,
            &area,
        ));
    let (jointed, jointless) = {
        let mut meshes = world.resource_mut::<Assets<Mesh>>();
        (meshes.add(make_mesh(true)), meshes.add(make_mesh(false)))
    };

    // 1. A warmup `StandIn` must never receive a `MotionProxy`.
    let stand_in_ent = world
        .spawn((
            StandIn,
            Mesh3d(jointless.clone()),
            MeshMaterial3d(mat.clone()),
            GlobalTransform::IDENTITY,
            InheritedVisibility::VISIBLE,
        ))
        .id();

    // 2. A source mesh whose skin was held aside while jointless.
    let skin = SkinnedMesh {
        inverse_bindposes: Handle::default(),
        joints: vec![Entity::PLACEHOLDER],
    };
    let source = world
        .spawn((
            Mesh3d(jointless.clone()),
            MeshMaterial3d(mat),
            skin,
            GlobalTransform::IDENTITY,
            InheritedVisibility::VISIBLE,
        ))
        .id();

    let match_sys = world.register_system(crate::mesh_shapes::match_skins);
    let stand_sys = world.register_system(stand_in);
    let follow_sys = world.register_system(follow);

    // Frame 1: `match_skins` sets `source`'s skin aside into `HeldSkin`, then
    // `stand_in` creates a proxy for `source` (without `SkinnedMesh` or `HeldSkin`).
    world
        .run_system(match_sys)
        .map_err(|e| format!("match_skins: {e}"))?;
    world
        .run_system(stand_sys)
        .map_err(|e| format!("stand_in: {e}"))?;
    if world.get::<Proxied>(stand_in_ent).is_some() {
        return Err("warmup StandIn received a MotionProxy".into());
    }
    let proxy = world
        .get::<Proxied>(source)
        .map(|p| p.0)
        .ok_or_else(|| "source did not receive a MotionProxy".to_string())?;
    if world.get::<SkinnedMesh>(proxy).is_some() {
        return Err("jointless proxy should not have SkinnedMesh".into());
    }

    // Frame 2: `source` swaps back to `jointed` in Update/early PostUpdate,
    // BEFORE `Last::match_skins` restores `HeldSkin`. `follow` must copy the
    // held skin onto `proxy` so `proxy` is never jointed without a skin.
    world.entity_mut(source).insert(Mesh3d(jointed));
    world
        .run_system(follow_sys)
        .map_err(|e| format!("follow: {e}"))?;
    if world.get::<SkinnedMesh>(proxy).is_none() {
        return Err(
            "proxy received jointed mesh without SkinnedMesh while source had HeldSkin".into(),
        );
    }
    Ok("StandIn skipped, proxy inherited HeldSkin on jointed swap".into())
}

/// Verifies that when `match_skins` temporarily holds a source entity's
/// `Mesh3d` aside in `HeldMesh` (despawning its proxy), restoring the mesh
/// recreates a live `MotionProxy` instead of leaving a stale `Proxied`.
#[cfg(feature = "probes")]
pub(crate) fn held_mesh_proxy_restore_probe() -> Result<String, String> {
    use bevy::asset::RenderAssetUsages;
    use bevy::mesh::{Indices, PrimitiveTopology, VertexAttributeValues};

    let make_mesh = |joints: bool| {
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
            mesh.insert_attribute(Mesh::ATTRIBUTE_JOINT_WEIGHT, vec![[1.0, 0.0, 0.0, 0.0]; 3]);
        }
        mesh.with_inserted_indices(Indices::U32(vec![0, 1, 2]))
    };

    let mut world = World::new();
    let mut prepasses = Prepasses::default();
    prepasses.motion = true;
    world.insert_resource(prepasses);
    world.init_resource::<ProxyMaterials>();
    world.init_resource::<Assets<OdysseyMaterial>>();
    world.init_resource::<Assets<Mesh>>();
    world.init_resource::<Shapes>();
    world.init_resource::<DumpFacts>();
    world.init_resource::<DumpDue>();

    let lighting = kjk_game::lights::Lighting {
        self_illum: [0.0; 3],
        ambient: [1.0; 3],
        diffuse: [1.0; 3],
        alpha: 1.0,
        is_static: false,
        is_room: false,
        room_flat: false,
        fogged: false,
    };
    let area = kjk_game::lights::AreaLight::ambient([1.0; 3]);
    let mat = world
        .resource_mut::<Assets<OdysseyMaterial>>()
        .add(OdysseyMaterial::new(
            Vec4::ONE,
            None,
            None,
            None,
            kjk_game::surface::Surface::OpaqueAlpha,
            &lighting,
            &area,
        ));
    let (jointed, jointless) = {
        let mut meshes = world.resource_mut::<Assets<Mesh>>();
        (meshes.add(make_mesh(true)), meshes.add(make_mesh(false)))
    };
    let source = world
        .spawn((
            Mesh3d(jointless),
            MeshMaterial3d(mat),
            GlobalTransform::IDENTITY,
            InheritedVisibility::VISIBLE,
        ))
        .id();

    let match_sys = world.register_system(crate::mesh_shapes::match_skins);
    let stand_sys = world.register_system(stand_in);
    let follow_sys = world.register_system(follow);

    // Frame 1: source gets its initial proxy.
    world
        .run_system(stand_sys)
        .map_err(|e| format!("stand_in 1: {e}"))?;
    let first_proxy = world
        .get::<Proxied>(source)
        .map(|p| p.0)
        .ok_or_else(|| "source missing initial proxy".to_string())?;

    // Frame 2: source swaps to a jointed mesh without a skin -> match_skins holds
    // Mesh3d in HeldMesh, follow despawns first_proxy and removes Proxied.
    world.entity_mut(source).insert(Mesh3d(jointed));
    world
        .run_system(match_sys)
        .map_err(|e| format!("match_skins hold: {e}"))?;
    world
        .run_system(follow_sys)
        .map_err(|e| format!("follow hold: {e}"))?;
    if world.get_entity(first_proxy).is_ok() {
        return Err("first proxy should be despawned while source mesh is held".into());
    }
    if world.get::<Proxied>(source).is_some() {
        return Err("stale Proxied remained on source after proxy despawn".into());
    }

    // Frame 3: valid skin arrives -> match_skins restores Mesh3d -> stand_in creates
    // a fresh live proxy with the skin.
    world.entity_mut(source).insert(SkinnedMesh {
        inverse_bindposes: Handle::default(),
        joints: vec![Entity::PLACEHOLDER],
    });
    world
        .run_system(match_sys)
        .map_err(|e| format!("match_skins restore: {e}"))?;
    world
        .run_system(stand_sys)
        .map_err(|e| format!("stand_in restore: {e}"))?;
    let fresh_proxy = world
        .get::<Proxied>(source)
        .map(|p| p.0)
        .ok_or_else(|| "source did not receive a fresh proxy after HeldMesh restore".to_string())?;
    if world.get_entity(fresh_proxy).is_err() || world.get::<SkinnedMesh>(fresh_proxy).is_none() {
        return Err("fresh proxy missing or lacks SkinnedMesh".into());
    }
    Ok("held source cleared Proxied and recreated a fresh skinned proxy on restore".into())
}
