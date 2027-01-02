//! How the effect models (`model_fx`, `fx_model`) are drawn with the main
//! material: their sprays' materials made, their keyed meshes given
//! materials of their own and shown, faded and drawn from both sides
//! (`model_fx::FxLooks`, which `FxMaterials` does).

use std::collections::BTreeMap;

use asset_odyssey::model::ModelIr;
use asset_odyssey::texture::TextureIr;
use bevy::camera::visibility::NoFrustumCulling;
use bevy::prelude::*;

use crate::material::{Animated, OdysseyMaterial};
use crate::spawn::{AnimatedMaterials, Stores};
use kjk_game::fx_model::SidesSet;
use kjk_game::heat_haze::HeatHazeMaterial;
use kjk_game::lights::{AreaLight, Lighting, PARTICLE_BYTES};
use kjk_game::model_fx::{self, EffectMaterial, FxLooks, Lit, ModelFx, Spray, SprayChange};
use kjk_game::surface::Surface;

#[cfg(feature = "probes")]
pub mod probes;

/// What drawing an effect model changes in the main material's assets.
#[derive(bevy::ecs::system::SystemParam)]
pub struct FxMaterials<'w, 's> {
    children: Query<'w, 's, &'static Children>,
    mesh_materials: Query<'w, 's, &'static mut MeshMaterial3d<OdysseyMaterial>>,
    materials: ResMut<'w, Assets<OdysseyMaterial>>,
    animated: Option<ResMut<'w, Animated>>,
    moving: Option<ResMut<'w, AnimatedMaterials>>,
}

impl FxLooks for FxMaterials<'_, '_> {
    fn own_materials(
        &mut self,
        model: (&ModelFx, &ModelIr, &[Entity]),
        glows: &[usize],
    ) -> Option<Vec<Lit>> {
        own_materials(
            model,
            glows,
            &self.children,
            (
                &mut self.mesh_materials,
                &mut self.materials,
                self.moving.as_deref_mut(),
            ),
        )
    }

    fn show(&mut self, lit: &Lit) {
        show(lit, &mut self.materials, self.animated.as_deref_mut());
    }

    fn fade(&mut self, nodes: &[Entity], alpha: f32) -> bool {
        let meshes = meshes_of(nodes, &self.children, &self.mesh_materials);
        for entity in &meshes {
            let Ok(mut handle) = self.mesh_materials.get_mut(*entity) else {
                continue;
            };
            let Some(mut faded) = self.materials.get(&handle.0).map(OdysseyMaterial::own_look)
            else {
                continue;
            };
            faded.params.tint.w *= alpha;
            if faded.surface.is_opaque() {
                faded.surface = Surface::Blend;
            }
            handle.0 = self.materials.add(faded);
        }
        !meshes.is_empty()
    }

    fn sides(
        &mut self,
        nodes: &[Entity],
        keyed: &[Lit],
        first: bool,
        (front, back): (f32, f32),
    ) -> SidesSet {
        let Some(animated) = self.animated.as_deref_mut() else {
            return SidesSet::Waiting;
        };
        let keyed: Vec<AssetId<OdysseyMaterial>> = if first {
            keyed.iter().map(|lit| typed(lit.material())).collect()
        } else {
            Vec::new()
        };
        let meshes = meshes_of(nodes, &self.children, &self.mesh_materials);
        if meshes.is_empty() {
            return SidesSet::Waiting;
        }
        let mut all = true;
        for entity in &meshes {
            let Ok(mut handle) = self.mesh_materials.get_mut(*entity) else {
                continue;
            };
            if first
                && !keyed.contains(&handle.0.id())
                && let Some(material) = self.materials.get(&handle.0).map(OdysseyMaterial::own_look)
            {
                let copy = self.materials.add(material);
                if let Some(moving) = self.moving.as_deref_mut() {
                    moving.copied(&handle.0, &copy);
                }
                handle.0 = copy;
            }
            if !animated.sides(handle.0.id(), (front, back), &mut self.materials) {
                all = false;
            } else if (self.materials.get(&handle.0)).is_some_and(|material| !material.sided)
                && let Some(mut material) = self.materials.get_mut(&handle.0)
            {
                material.draw_both_sides();
            }
        }
        if all { SidesSet::All } else { SidesSet::Partly }
    }

    fn change_spray(&mut self, material: &EffectMaterial, change: SprayChange) {
        change_spray(&mut self.materials, material, change);
    }
}

/// The main material an effect's mesh or spray is drawn with.
fn typed(material: &EffectMaterial) -> AssetId<OdysseyMaterial> {
    material.handle().id().typed()
}

/// The entities that draw the meshes under `nodes`.
fn meshes_of(
    nodes: &[Entity],
    children: &Query<&Children>,
    mesh_materials: &Query<&mut MeshMaterial3d<OdysseyMaterial>>,
) -> Vec<Entity> {
    (nodes.iter())
        .filter_map(|node| children.get(*node).ok())
        .flat_map(|kids| kids.iter())
        .filter(|kid| mesh_materials.contains(*kid))
        .collect()
}

/// `lit`'s material made to show its alpha and self-illumination: through
/// its slot (`Animated`), else (no slot left, or no slots where no material
/// plugin runs) the material itself.
pub(crate) fn show(
    lit: &Lit,
    materials: &mut Assets<OdysseyMaterial>,
    animated: Option<&mut Animated>,
) {
    let material = typed(lit.material());
    surface(lit, material, materials);
    let (alpha, illum) = lit.light();
    let illum = Vec3::from_array(illum);
    if animated.is_some_and(|animated| animated.light(material, (alpha, illum), materials)) {
        return;
    }
    let glow = illum.extend(1.0);
    if materials
        .get(material)
        .is_some_and(|m| m.params.tint.w != alpha || m.params.self_illum != glow)
        && let Some(mut material) = materials.get_mut(material)
    {
        material.params.tint.w = alpha;
        material.params.self_illum = glow;
    }
}

/// `lit`'s material blended while its keyed alpha is below 1, and drawn
/// with its opaque surface again once the alpha is back at 1. KOTOR's
/// executable blends a mesh only while its alpha is below 1. Blended,
/// a mesh writes no depth, so a body whose clip keys its alpha at 1
/// showed its far arm through its chest: the Star Forge's captive Jedi
/// (`plc_endcorps`, its `torso` keyed 1 in its `default` clip; issue
/// 408). The same holds for a mesh blended at rest by its own alpha
/// and keyed up to 1: the captives' drained bodies. The surface changes
/// only when the alpha crosses 1, so the material is not rebuilt every
/// frame.
fn surface(lit: &Lit, material: AssetId<OdysseyMaterial>, materials: &mut Assets<OdysseyMaterial>) {
    let Some(looks) = lit.looks() else {
        return;
    };
    let whole = lit.light().0 >= 1.0;
    if materials
        .get(material)
        .is_some_and(|m| m.wants_look(looks, whole))
        && let Some(mut material) = materials.get_mut(material)
    {
        material.show_look(looks, whole);
    }
}

/// A spray's material told what changed when its particles were laid
/// (`Spray::put`).
pub(crate) fn change_spray(
    materials: &mut Assets<OdysseyMaterial>,
    material: &EffectMaterial,
    change: SprayChange,
) {
    let Some(mut material) = materials.get_mut(typed(material)) else {
        return;
    };
    if let Some(room_lit) = change.room_lit {
        material.room_lit(room_lit);
    }
    if let Some(list) = change.list {
        material.particles = list;
    }
}

/// The meshes of a model's nodes (`ir`, spawned as `nodes`) a clip keys
/// alpha or self-illumination on, each given a copy of its material: one
/// keyed alpha drawn blended while its alpha is below 1 (`show`),
/// or added by its alpha when it is additive or
/// its node one of `glows` (reone draws a texture its TXI makes additive
/// additive with alpha or without; xoreos only without: the swoop's
/// thruster cards, `lmg_jet01` and `02`, are DXT5 with alpha); `None`
/// until the model's meshes are spawned. A copy goes on scrolling and
/// flipping as its material did (`moving`).
pub(crate) fn own_materials(
    (fx, ir, nodes): (&ModelFx, &ModelIr, &[Entity]),
    glows: &[usize],
    children: &Query<&Children>,
    (mesh_materials, materials, moving): MaterialStores,
) -> Option<Vec<Lit>> {
    let mut keyed: BTreeMap<usize, bool> = BTreeMap::new();
    for surfaces in fx.surfaces.values() {
        // A node a clip only scales keeps the materials it has.
        let drawn = surfaces
            .iter()
            .filter(|(_, surface)| !surface.alpha.is_empty() || !surface.illum.is_empty());
        for (&index, surface) in drawn {
            *keyed.entry(index).or_insert(false) |= !surface.alpha.is_empty();
        }
    }
    copied_materials(
        &keyed,
        (ir, nodes),
        glows,
        children,
        (mesh_materials, materials, moving),
    )
}

/// As `own_materials`, for a creature's body, whose clips key the
/// self-illumination of its meshes and not their alpha. A mesh with a decal
/// texture glows at full light whatever a clip keys, as in the executable
/// (`surface::decal_glow`), so it keeps the material it has. `None` until
/// one of its meshes is spawned.
pub(crate) fn glow_materials(
    (fx, ir, nodes): (&ModelFx, &ModelIr, &[Entity]),
    textures: &BTreeMap<String, TextureIr>,
    children: &Query<&Children>,
    stores: MaterialStores,
) -> Option<Vec<Lit>> {
    let decal = |node: usize| {
        (ir.meshes.iter().find(|mesh| mesh.node == node))
            .and_then(|mesh| textures.get(mesh.texture.as_ref()?))
            .is_some_and(|texture| texture.facts.decal)
    };
    let keyed: BTreeMap<usize, bool> = (fx.surfaces.values().flatten())
        .filter(|(node, surface)| !surface.illum.is_empty() && !decal(**node))
        .map(|(&node, _)| (node, false))
        .collect();
    copied_materials(&keyed, (ir, nodes), &[], children, stores)
        .filter(|lit| keyed.is_empty() || !lit.is_empty())
}

/// The meshes' materials, the materials and those that scroll and flip.
type MaterialStores<'a, 'w, 's, 'q> = (
    &'a mut Query<'w, 's, &'q mut MeshMaterial3d<OdysseyMaterial>>,
    &'a mut Assets<OdysseyMaterial>,
    Option<&'a mut crate::spawn::AnimatedMaterials>,
);

/// A material of its own for each mesh of the `keyed` nodes, each with
/// whether a clip keys its alpha.
fn copied_materials(
    keyed: &BTreeMap<usize, bool>,
    (ir, nodes): (&ModelIr, &[Entity]),
    glows: &[usize],
    children: &Query<&Children>,
    (mesh_materials, materials, mut moving): MaterialStores,
) -> Option<Vec<Lit>> {
    let mut lit = Vec::new();
    for (&node, &fades) in keyed {
        let Some(mesh) = ir.meshes.iter().find(|mesh| mesh.node == node) else {
            continue;
        };
        let meshes: Vec<Entity> = children
            .get(nodes[node])
            .map(|kids| {
                kids.iter()
                    .filter(|kid| mesh_materials.contains(*kid))
                    .collect()
            })
            .unwrap_or(Vec::new());
        if meshes.is_empty() {
            // Not spawned yet (its texture missing: never drawn).
            continue;
        }
        for entity in meshes {
            let Ok(mut handle) = mesh_materials.get_mut(entity) else {
                continue;
            };
            let mut copy = materials.get(&handle.0).map(OdysseyMaterial::own_look)?;
            // A mesh that was spawned without its glow, since it takes the
            // area's light instead (`sky_file::Sky::no_glow`, the bake's light
            // of `room_flat_light`), does not get the glow back from a clip.
            if !fades
                && mesh.self_illum != [0.0; 3]
                && copy.params.self_illum.truncate() == Vec3::ZERO
            {
                continue;
            }
            let mut looks = None;
            if fades
                && (glows.contains(&node) || copy.surface == kjk_game::surface::Surface::Additive)
            {
                copy = copy.faded_additive();
            } else if fades && let Some(keyed) = copy.keyed_looks() {
                // Blended only while the alpha is below 1 (`show`).
                copy.show_look(&keyed, mesh.alpha >= 1.0);
                looks = Some(keyed);
            }
            let material = materials.add(copy);
            if let Some(moving) = moving.as_deref_mut() {
                moving.copied(&handle.0, &material);
            }
            handle.0 = material.clone();
            lit.push(Lit::new(
                node,
                EffectMaterial::new(material.untyped()),
                (mesh.alpha, mesh.self_illum),
                looks,
            ));
        }
    }
    (!keyed.is_empty() || lit.is_empty()).then_some(lit)
}

/// A spray under `parent` for each emitter of a model (`fx`, `ir`, its
/// emitters' `chunks`) that is drawn, their seeds drawn on from `seed`: a
/// heat haze's with its own material, a chunk's with its model's texture
/// blended, the rest with the emitter's texture added or blended.
#[allow(clippy::too_many_arguments)]
pub(crate) fn sprays(
    (fx, ir, chunks): (&ModelFx, &ModelIr, &BTreeMap<String, model_fx::Chunk>),
    (textures, texture_irs, area): (
        &BTreeMap<&str, Handle<Image>>,
        &BTreeMap<String, TextureIr>,
        &AreaLight,
    ),
    stores: &mut Stores,
    hazes: &mut Assets<HeatHazeMaterial>,
    commands: &mut Commands,
    parent: Entity,
    seed: &mut u32,
) -> Vec<Spray> {
    fx.emitters
        .iter()
        .enumerate()
        .filter(|(_, e)| e.update != model_fx::Update::Other)
        .map(|(k, e)| {
            let chunk = e.chunk.as_ref().and_then(|name| chunks.get(name));
            // Room for a few quads, grown as its particles need: most
            // emitters have far fewer than they may, and the whole list
            // is written each frame.
            let quads = (!e.distorts() && chunk.is_none()).then_some(model_fx::FIRST_QUADS);
            let mesh = stores.meshes.add(match quads {
                Some(quads) => model_fx::blank_quads(quads),
                None => kjk_game::scene::coloured_quads(Vec::new(), Vec::new(), Vec::new()),
            });
            let mut pulled = None;
            let mut own_material = None;
            let spray = commands
                .spawn((
                    Mesh3d(mesh.clone()),
                    Transform::IDENTITY,
                    Visibility::Hidden,
                    NoFrustumCulling,
                    kjk_game::passes::DynamicLegacyBounds::Unbounded,
                ))
                .id();
            if e.distorts() {
                let art = textures.get(e.texture.as_str()).cloned();
                commands
                    .entity(spray)
                    .insert(MeshMaterial3d(hazes.add(HeatHazeMaterial::new(art))));
            } else {
                let (texture, surface) = match chunk {
                    Some(chunk) => (
                        chunk.texture.as_str(),
                        kjk_game::surface::Surface::BlendVertex,
                    ),
                    // Added by the texture's alpha: KOTOR's flares and
                    // sparks are white, their shape in their alpha; one
                    // without alpha adds whole.
                    None if e.blend == model_fx::Blend::Lighten => {
                        (e.texture.as_str(), kjk_game::surface::Surface::Lighten)
                    }
                    None => (e.texture.as_str(), kjk_game::surface::Surface::BlendVertex),
                };
                let lighting = Lighting {
                    self_illum: [0.0; 3],
                    ambient: [1.0; 3],
                    diffuse: [1.0; 3],
                    alpha: 1.0,
                    is_static: false,
                    is_room: false,
                    room_flat: false,
                    fogged: surface == kjk_game::surface::Surface::BlendVertex,
                };
                let made = OdysseyMaterial::new(
                    Vec4::ONE,
                    textures.get(texture).cloned(),
                    None,
                    None,
                    surface,
                    &lighting,
                    area,
                );
                // Punch-through: whole where its alpha is above nothing
                // (the second ion ray's rings), as the executable draws it.
                let mut made = match (chunk, e.blend) {
                    (None, model_fx::Blend::PunchThrough) => made.punch_through(),
                    _ => made,
                };
                if e.blend == model_fx::Blend::Lighten
                    || e.facing == model_fx::Facing::Linked
                    || e.update == model_fx::Update::Lightning
                {
                    made = made.no_soft_fade();
                }
                let buffer = quads.map(|quads| {
                    stores
                        .buffers
                        .add(model_fx::particle_list(vec![0; quads * 4 * PARTICLE_BYTES]))
                });
                if let Some(buffer) = &buffer {
                    made.particles = buffer.clone();
                }
                let material = stores.materials.add(made);
                pulled = buffer.zip(quads);
                commands
                    .entity(spray)
                    .insert(MeshMaterial3d(material.clone()));
                own_material = Some(material);
            }
            commands.entity(parent).add_child(spray);
            *seed = seed.wrapping_mul(747_796_405).wrapping_add(2_891_336_453);
            Spray::new(
                (fx, k, ir),
                (texture_irs, chunk.is_some()),
                *seed,
                (
                    mesh,
                    pulled,
                    own_material.map(|material| EffectMaterial::new(material.untyped())),
                ),
                (spray, parent),
            )
        })
        .collect()
}
