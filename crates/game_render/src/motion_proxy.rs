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
    &'static GlobalTransform,
    &'static InheritedVisibility,
    Option<&'static RenderLayers>,
    Option<&'static Aabb>,
    Option<&'static MeshTag>,
    Has<NoFrustumCulling>,
    Has<NoAutoAabb>,
    Has<Proxied>,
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
    sources: Query<Source, Without<MotionProxy>>,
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
            commands.entity(entity).remove::<Proxied>();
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
        global,
        shown,
        layers,
        aabb,
        tag,
        unculled,
        fixed_box,
        has_proxy,
    ) in &sources
    {
        let wants = layers.is_none_or(|layers| layers.intersects(&scene))
            && materials
                .get(&material.0)
                .is_some_and(|m| m.wants_proxy_with(modern_water));
        if !wants {
            if has_proxy {
                commands.entity(entity).remove::<Proxied>();
            }
            continue;
        }
        let Some(proxy_material) = proxies.of(&material.0, &mut materials) else {
            continue;
        };
        if has_proxy {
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
        if let Some(skin) = skin {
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
#[allow(clippy::type_complexity)]
fn follow(
    mut proxies: Query<(
        Entity,
        &MotionProxy,
        &mut Mesh3d,
        &mut MeshMaterial3d<OdysseyMaterial>,
        Option<&mut SkinnedMesh>,
        &mut GlobalTransform,
        &mut InheritedVisibility,
        Option<&MeshTag>,
        Has<NoFrustumCulling>,
    )>,
    sources: Query<Source, Without<MotionProxy>>,
    materials: Res<ProxyMaterials>,
    (mut facts, dump_due): (ResMut<DumpFacts>, Res<DumpDue>),
    mut commands: Commands,
) {
    for (entity, proxy, mut mesh, mut material, skin, mut global, mut shown, proxy_tag, unculled) in
        &mut proxies
    {
        let Ok((
            _,
            its_mesh,
            its_material,
            its_skin,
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
            commands.entity(entity).despawn();
            continue;
        };
        if mesh.0 != its_mesh.0 {
            mesh.0 = its_mesh.0.clone();
        }
        if let Some((handle, _)) = materials.0.get(&its_material.0.id())
            && material.0 != *handle
        {
            material.0 = handle.clone();
        }
        global.set_if_neq(*its_global);
        shown.set_if_neq(*its_shown);
        // What the mesh took or lost since its proxy was made.
        let mut proxy = commands.entity(entity);
        match (skin, its_skin) {
            (Some(mut skin), Some(its_skin)) => {
                if skin.joints != its_skin.joints
                    || skin.inverse_bindposes != its_skin.inverse_bindposes
                {
                    *skin = its_skin.clone();
                }
            }
            (None, Some(its_skin)) => {
                proxy.insert(its_skin.clone());
            }
            (Some(_), None) => {
                proxy.remove::<SkinnedMesh>();
            }
            (None, None) => {}
        }
        if its_unculled && !unculled {
            proxy.insert(NoFrustumCulling);
        }
        let wants_cut =
            its_tag.is_some_and(|tag| tag.value & kjk_game::first_person::NEAR_CUT_TAG != 0);
        let has_cut =
            proxy_tag.is_some_and(|tag| tag.value & kjk_game::first_person::NEAR_CUT_TAG != 0);
        if wants_cut && !has_cut {
            proxy.insert(MeshTag::new(kjk_game::first_person::NEAR_CUT_TAG));
        } else if !wants_cut && has_cut {
            proxy.remove::<MeshTag>();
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
