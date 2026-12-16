//! The glow round the target, drawn in the interaction reticle's place
//! while the Reticle option "Vanilla Reticle Appearance With Non-enemies"
//! is off for a target that is not hostile (`ui::draw::vanilla_reticle`),
//! or "Enemy reticle style" is Glow for a hostile one
//! (`ui::draw::enemy_reticle_style`).
//!
//! The glow is not a light. It is painted over the world on the screen, as
//! the low health vignette is (`ui_composite.wgsl`). It works in three steps:
//!
//! 1. Each mesh of the target's model gets a copy of itself, sharing its
//!    mesh and skin (`glow_shell::GlowMaterial::silhouette`). The copies are
//!    on a layer of their own (`MASK_LAYER`), which the scene's camera does
//!    not draw. Every other solid mesh of the scene gets an occluder copy
//!    (`GlowMaterial::occluder`, `occlude`).
//! 2. A camera of the glow's own (`MaskCamera`) follows the scene's camera
//!    and draws only those copies, at the window's size with four samples a
//!    pixel, into an image of floats (the mask). The occluders write how far
//!    away they are, and hide the target where they stand in front of it.
//!    The target that fades in writes the mask's red channel or its green
//!    one, and the target that fades out writes the other. Both write one
//!    over the target's distance in the blue channel. A silhouette keeps the
//!    most of what its faces and meshes write, not their sum, so the mask
//!    holds the outline's cover and the glow fades out from its edge. A
//!    see-through surface (a grate, a railing, foliage, alpha-cut hair) is
//!    cut out of the mask where the scene cuts it (`mask_material`).
//! 3. The pass that puts the screens over the world reads the mask. Outside
//!    the target's outline, it spreads the mask out and paints the glow's
//!    colour there, but not over a surface nearer than the outline the glow
//!    comes from: blue round a target that is not hostile and red round a
//!    hostile one. The glow is strongest at the outline and fades to
//!    nothing a few pixels out, and it is never opaque.
//!
//! A new target's glow fades in over `FADE_SECONDS`. The glow of the target
//! the player looked at before fades out over the same time, while the new
//! one fades in.

use bevy::camera::visibility::{NoFrustumCulling, RenderLayers};
use bevy::camera::{ClearColorConfig, RenderTarget};
use bevy::prelude::*;
use bevy::render::render_resource::{Extent3d, TextureFormat};

use crate::glow_shell::{GlowMaterial, SceneMeshes};
use crate::lifecycle_view::{OverlayCamera, SceneCamera};
use crate::material::OdysseyMaterial;
use crate::surface::Surface;
use crate::ui_composite::UiComposite;

/// The layer the target's mesh copies are on: only the glow's camera draws
/// it.
pub const MASK_LAYER: usize = 23;

/// How long a glow takes to fade in, and to fade out (seconds).
pub const FADE_SECONDS: f32 = 0.25;

/// The glow round a target that is not hostile in `game`, in the world's
/// stored (gamma-encoded) values: the colour the game's screens and HUD
/// are drawn in (`ui::skin::interface_colour`), KOTOR 1's blue and KOTOR
/// 2's green.
pub fn friendly_glow(game: vfs::Game) -> [f32; 3] {
    ui::skin::interface_colour(game != vfs::Game::Kotor2)
}

/// The glow round a hostile target, in stored values: the red the HUD
/// draws a hostile target's name and bar in (`ui::screens::hud::HOSTILE`).
pub const HOSTILE_GLOW: [f32; 3] = ui::screens::hud::HOSTILE;

/// What the glow is drawn round this frame, which `target_view::project`
/// works out: the entity whose descendants are the target's meshes, and
/// whether the target is hostile. `None` while the target has no glow:
/// there is no target, its reticle is off, or the reticle keeps the games'
/// look.
#[derive(Resource, Default, Clone, Copy, PartialEq)]
pub struct GlowTarget(pub Option<(Entity, bool)>);

/// One glow: what it is drawn round, how far it has faded in, and the mesh
/// copies it has put on (the mesh, its copy).
struct Slot {
    root: Option<Entity>,
    hostile: bool,
    /// From 0 (not shown) to 1 (in full).
    level: f32,
    rising: bool,
    copies: Vec<(Entity, Entity)>,
    /// The copies' material: white in this slot's channel of the mask.
    material: Option<Handle<GlowMaterial>>,
}

impl Slot {
    const fn empty() -> Slot {
        Slot {
            root: None,
            hostile: false,
            level: 0.0,
            rising: false,
            copies: Vec::new(),
            material: None,
        }
    }

    /// Takes its mesh copies away.
    fn clear(&mut self, commands: &mut Commands) {
        for (_, copy) in self.copies.drain(..) {
            if let Ok(mut copy) = commands.get_entity(copy) {
                copy.despawn();
            }
        }
        self.root = None;
    }
}

/// The two glows, the glow's camera and its mask image.
#[derive(Resource)]
struct Glows {
    slots: [Slot; 2],
    /// Each solid mesh of the scene that is not part of a glowing target,
    /// and its occluder copy in the mask (`occlude`).
    occluders: std::collections::HashMap<Entity, Entity>,
    /// The occluders' material (`GlowMaterial::occluder`).
    occluder: Option<Handle<GlowMaterial>>,
    /// The mask materials cut by a see-through surface's texture
    /// (`GlowMaterial::cut_by`): by the texture, the alpha cut, and whose
    /// material it cuts (a glow's slot, or `OCCLUDER`).
    cut: CutMaterials,
    camera: Option<Entity>,
    mask: Option<Handle<Image>>,
}

impl Default for Glows {
    fn default() -> Glows {
        Glows {
            slots: [Slot::empty(), Slot::empty()],
            occluders: std::collections::HashMap::new(),
            occluder: None,
            cut: std::collections::HashMap::new(),
            camera: None,
            mask: None,
        }
    }
}

/// The camera that draws the target's mesh copies into the mask.
#[derive(Component)]
struct MaskCamera;

/// The mask materials cut by a see-through surface's texture, by the
/// texture, the alpha cut (its bits) and whose material each cuts.
type CutMaterials = std::collections::HashMap<(AssetId<Image>, u32, usize), Handle<GlowMaterial>>;

/// Whose material a cut mask material is cut from, beside the two glows'
/// slots (`Glows::cut`).
const OCCLUDER: usize = 2;

/// The mask material for a copy of a mesh drawn with `made`: `base`, or, for
/// a see-through surface (`OdysseyMaterial::alpha_cut`), `base` cut by its
/// texture as the scene cuts it, made once per texture (`Glows::cut`). A
/// grate, a railing or foliage then hides the target only where it is
/// solid, and alpha-cut hair adds its strands to the outline, not its
/// whole cards.
fn mask_material(
    (cut, materials): (&mut CutMaterials, &mut Assets<GlowMaterial>),
    (base, whose): (&Handle<GlowMaterial>, usize),
    made: &OdysseyMaterial,
) -> Handle<GlowMaterial> {
    let Some((texture, alpha)) = made.alpha_cut() else {
        return base.clone();
    };
    let Some(uncut) = materials.get(base).cloned() else {
        return base.clone();
    };
    cut.entry((texture.id(), alpha.to_bits(), whose))
        .or_insert_with(|| materials.add(uncut.cut_by(texture, alpha)))
        .clone()
}

/// A copy of a target's mesh, drawn into the mask only.
#[derive(Component)]
struct MaskCopy;

pub struct TargetGlowPlugin;

impl Plugin for TargetGlowPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<GlowTarget>()
            .init_resource::<Glows>()
            .add_systems(
                PostUpdate,
                (
                    fade.after(crate::target_view::project),
                    follow
                        .after(bevy::transform::TransformSystems::Propagate)
                        .before(bevy::camera::CameraUpdateSystems),
                ),
            );
    }
}

/// The level a glow reaches `seconds` later, fading in or out.
pub fn faded(level: f32, rising: bool, seconds: f32) -> f32 {
    let step = seconds / FADE_SECONDS;
    if rising {
        (level + step).min(1.0)
    } else {
        (level - step).max(0.0)
    }
}

/// Which slot a new target takes: the one already on it, else the one
/// least faded in. The other slot fades out.
fn slot_for(slots: &[Slot; 2], root: Entity) -> usize {
    if let Some(held) = slots.iter().position(|slot| slot.root == Some(root)) {
        return held;
    }
    if slots[0].level <= slots[1].level {
        0
    } else {
        1
    }
}

/// Moves the two glows on by the frame's time, puts mesh copies on the
/// meshes of the glowing targets (a weapon drawn or a head put on since
/// included), turns the glow's camera on while a glow shows, and hands the
/// glows to the pass that draws them (`UiComposite::glows`).
#[allow(clippy::too_many_arguments, clippy::type_complexity)]
fn fade(
    mut commands: Commands,
    time: Res<Time>,
    target: Res<GlowTarget>,
    mut glows: ResMut<Glows>,
    (children, meshes, copies): (Query<&Children>, SceneMeshes, Query<(), With<MaskCopy>>),
    (odyssey, mut materials, mut images): (
        Res<Assets<OdysseyMaterial>>,
        ResMut<Assets<GlowMaterial>>,
        ResMut<Assets<Image>>,
    ),
    mut composites: Query<&mut UiComposite>,
    (mut cameras, ui): (
        Query<&mut Camera, With<MaskCamera>>,
        Option<Res<crate::ui_view::Ui>>,
    ),
    scene: Query<
        (
            Entity,
            &Mesh3d,
            &MeshMaterial3d<OdysseyMaterial>,
            Option<&bevy::mesh::skinning::SkinnedMesh>,
        ),
        Without<MaskCopy>,
    >,
) {
    let glows = &mut *glows;
    let seconds = time.delta_secs();
    let wanted = target.0;
    let chosen = wanted.map(|(root, _)| slot_for(&glows.slots, root));
    for (at, slot) in glows.slots.iter_mut().enumerate() {
        if chosen == Some(at)
            && let Some((root, hostile)) = wanted
        {
            if slot.root != Some(root) {
                slot.clear(&mut commands);
                slot.root = Some(root);
                slot.level = 0.0;
            }
            slot.hostile = hostile;
            slot.rising = true;
        } else {
            slot.rising = false;
        }
        slot.level = faded(slot.level, slot.rising, seconds);
        if slot.level <= 0.0 && !slot.rising {
            slot.clear(&mut commands);
            continue;
        }
        // Copies whose meshes went took themselves with them.
        slot.copies.retain(|(_, copy)| copies.contains(*copy));
        let Some(root) = slot.root else {
            continue;
        };
        let material = slot
            .material
            .get_or_insert_with(|| {
                // Its own channel, red or green, and its distance in blue.
                let mut channel = Vec4::new(0.0, 0.0, 1.0, 0.0);
                channel[at] = 1.0;
                materials.add(GlowMaterial::silhouette(channel))
            })
            .clone();
        cover(
            root,
            &mut slot.copies,
            (&material, at, false),
            (&mut glows.cut, &mut materials),
            (&children, &meshes, &odyssey),
            &mut commands,
        );
    }
    let showing = glows.slots.iter().any(|slot| slot.level > 0.0);
    occlude(
        glows,
        showing,
        &scene,
        (&children, &odyssey, &copies, &mut materials),
        &mut commands,
    );
    // A cut material that no mesh copy uses any more is let go. Its copies
    // went with their meshes, as an area's do when the player leaves it, and
    // the map's handle alone would keep the material and its texture loaded
    // for the rest of the game.
    glows.cut.retain(|_, material| match material {
        Handle::Strong(strong) => std::sync::Arc::strong_count(strong) > 1,
        Handle::Uuid(..) => true,
    });
    if showing && glows.camera.is_none() {
        let mask = images.add(Image::new_target_texture(
            1,
            1,
            TextureFormat::Rgba16Float,
            None,
        ));
        let camera = commands
            .spawn((
                Camera3d::default(),
                Camera {
                    // Before the scene's camera and the screens, which read
                    // the mask.
                    order: -1,
                    clear_color: ClearColorConfig::Custom(Color::NONE),
                    is_active: false,
                    ..default()
                },
                RenderTarget::Image(mask.clone().into()),
                // The mask holds distances in metres: drawn in floats as
                // they are, and smooth along the outline.
                Msaa::Sample4,
                bevy::camera::Hdr,
                bevy::core_pipeline::tonemapping::Tonemapping::None,
                bevy::core_pipeline::tonemapping::DebandDither::Disabled,
                bevy::camera::CompositingSpace::Linear,
                Projection::default(),
                Transform::default(),
                RenderLayers::layer(MASK_LAYER),
                OverlayCamera,
                MaskCamera,
            ))
            .id();
        glows.camera = Some(camera);
        glows.mask = Some(mask);
    }
    for mut camera in &mut cameras {
        if camera.is_active != showing {
            camera.is_active = showing;
        }
    }
    let game = ui
        .as_deref()
        .and_then(|ui| ui.vm.session.campaign)
        .unwrap_or(vfs::Game::Kotor1);
    let shown = |slot: &Slot| {
        let [red, green, blue] = if slot.hostile {
            HOSTILE_GLOW
        } else {
            friendly_glow(game)
        };
        [red, green, blue, slot.level]
    };
    let now = [shown(&glows.slots[0]), shown(&glows.slots[1])];
    for mut composite in &mut composites {
        if composite.glows != now {
            composite.glows = now;
        }
        if composite.glow_mask != glows.mask {
            composite.glow_mask = glows.mask.clone();
        }
    }
}

/// Keeps an occluder copy (`GlowMaterial::occluder`) on every solid mesh of
/// the scene that is not part of a glowing target, while a glow shows: the
/// rooms, the doors and placeables, and every body, the player's own too.
/// The glow's camera draws them first, so the mask knows how far away the
/// nearest surface is at each pixel. The target's outline is hidden where
/// any of them stands in front of it, and the glow is not painted over a
/// surface nearer than the outline it comes from (`ui_composite.wgsl`). A
/// mesh that becomes part of a target loses its copy, and a mesh that goes
/// takes its copy with it.
#[allow(clippy::type_complexity)]
fn occlude(
    glows: &mut Glows,
    showing: bool,
    scene: &Query<
        (
            Entity,
            &Mesh3d,
            &MeshMaterial3d<OdysseyMaterial>,
            Option<&bevy::mesh::skinning::SkinnedMesh>,
        ),
        Without<MaskCopy>,
    >,
    (children, odyssey, copies, materials): (
        &Query<&Children>,
        &Assets<OdysseyMaterial>,
        &Query<(), With<MaskCopy>>,
        &mut Assets<GlowMaterial>,
    ),
    commands: &mut Commands,
) {
    if !showing {
        return;
    }
    let targets: std::collections::HashSet<Entity> = glows
        .slots
        .iter()
        .filter_map(|slot| slot.root)
        .flat_map(|root| std::iter::once(root).chain(children.iter_descendants(root)))
        .collect();
    glows.occluders.retain(|mesh, copy| {
        let kept = copies.contains(*copy) && !targets.contains(mesh);
        if !kept && let Ok(mut copy) = commands.get_entity(*copy) {
            copy.despawn();
        }
        kept
    });
    let material = glows
        .occluder
        .get_or_insert_with(|| materials.add(GlowMaterial::occluder()))
        .clone();
    for (entity, mesh, made, skin) in scene {
        if targets.contains(&entity) || glows.occluders.contains_key(&entity) {
            continue;
        }
        let Some(made) = odyssey.get(&made.0).filter(|made| made.surface.is_opaque()) else {
            continue;
        };
        let material = mask_material(
            (&mut glows.cut, &mut *materials),
            (&material, OCCLUDER),
            made,
        );
        let mut copy = commands.spawn((
            Mesh3d(mesh.0.clone()),
            MeshMaterial3d(material),
            Transform::IDENTITY,
            RenderLayers::layer(MASK_LAYER),
            MaskCopy,
        ));
        if let Some(skin) = skin {
            copy.insert((skin.clone(), NoFrustumCulling));
        }
        let copy = copy.id();
        commands.entity(entity).add_child(copy);
        glows.occluders.insert(entity, copy);
    }
}

/// Puts a mask copy on every mesh under `root` that has none yet. A mesh is
/// copied when it is solid or blended. A mesh that only adds light (a glow,
/// a flame, a saber's blade) is not part of the outline.
fn cover(
    root: Entity,
    covered: &mut Vec<(Entity, Entity)>,
    (material, whose, solid_only): (&Handle<GlowMaterial>, usize, bool),
    cut: (&mut CutMaterials, &mut Assets<GlowMaterial>),
    (children, meshes, odyssey): (&Query<&Children>, &SceneMeshes, &Assets<OdysseyMaterial>),
    commands: &mut Commands,
) {
    for entity in std::iter::once(root).chain(children.iter_descendants(root)) {
        let Ok((mesh, made, skin, ..)) = meshes.get(entity) else {
            continue;
        };
        let Some(made) = odyssey.get(&made.0).filter(|made| {
            made.surface.is_opaque() || (!solid_only && made.surface == Surface::Blend)
        }) else {
            continue;
        };
        if covered.iter().any(|(mesh, _)| *mesh == entity) {
            continue;
        }
        let material = mask_material((&mut *cut.0, &mut *cut.1), (material, whose), made);
        let mut copy = commands.spawn((
            Mesh3d(mesh.0.clone()),
            MeshMaterial3d(material),
            Transform::IDENTITY,
            NoFrustumCulling,
            RenderLayers::layer(MASK_LAYER),
            MaskCopy,
        ));
        if let Some(skin) = skin {
            copy.insert(skin.clone());
        }
        let copy = copy.id();
        commands.entity(entity).add_child(copy);
        covered.push((entity, copy));
    }
}

/// Keeps the glow's camera where the scene's camera is, looking the same
/// way through the same lens, and its mask at the scene camera's size.
#[allow(clippy::type_complexity)]
fn follow(
    glows: Res<Glows>,
    scene: Query<(&GlobalTransform, &Projection, &Camera), (SceneCamera, Without<MaskCamera>)>,
    mut mask_camera: Query<
        (&mut Transform, &mut GlobalTransform, &mut Projection),
        With<MaskCamera>,
    >,
    mut images: ResMut<Assets<Image>>,
) {
    let Ok((place, lens, camera)) = scene.single() else {
        return;
    };
    let Ok((mut transform, mut global, mut projection)) = mask_camera.single_mut() else {
        return;
    };
    if *global != *place {
        *transform = place.compute_transform();
        *global = *place;
    }
    *projection = lens.clone();
    let Some(size) = camera.physical_target_size() else {
        return;
    };
    let wanted = size.max(UVec2::ONE);
    if let Some(mask) = &glows.mask
        && images.get(mask).is_some_and(|image| image.size() != wanted)
        && let Some(mut image) = images.get_mut(mask)
    {
        image.resize(Extent3d {
            width: wanted.x,
            height: wanted.y,
            depth_or_array_layers: 1,
        });
    }
}

/// The probes of the target glow (`kjk sim probes`, group "target glow"):
/// it fades in and out over a quarter of a second, and a new target takes
/// the glow that is least faded in.
#[cfg(feature = "probes")]
pub fn probes() -> sim::probe::Checks {
    use sim::probe::check;
    let mut level = 0.0;
    let mut steps = 0;
    while level < 1.0 && steps < 100 {
        level = faded(level, true, 0.05);
        steps += 1;
    }
    let half = faded(1.0, false, FADE_SECONDS / 2.0);
    let mut slots = [Slot::empty(), Slot::empty()];
    let first = Entity::from_raw_u32(1).expect("an entity");
    let second = Entity::from_raw_u32(2).expect("an entity");
    slots[0].root = Some(first);
    slots[0].level = 1.0;
    let taken = slot_for(&slots, second);
    let kept = slot_for(&slots, first);
    vec![
        (
            "a glow fades in over a quarter of a second",
            check(steps == 5, format!("{steps} steps of 50 ms")),
        ),
        (
            "a glow is half faded out an eighth of a second after it starts fading",
            check((half - 0.5).abs() < 1e-5, format!("{half}")),
        ),
        (
            "a new target takes the glow least faded in, and the old one keeps its own",
            check(taken == 1 && kept == 0, format!("new {taken}, old {kept}")),
        ),
    ]
}
