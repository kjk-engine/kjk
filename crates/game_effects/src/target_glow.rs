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
//! A new target's glow fades in over `GLOW_FADE_SECONDS`. The glow of the target
//! the player looked at before fades out over the same time, while the new
//! one fades in.

use bevy::asset::AssetEventSystems;
use bevy::camera::visibility::{NoFrustumCulling, RenderLayers};
use bevy::camera::{ClearColorConfig, RenderTarget};
use bevy::core_pipeline::blit::{BlitPipeline, BlitPipelineKey};
use bevy::platform::collections::HashMap;
use bevy::prelude::*;
use bevy::render::render_resource::{
    Extent3d, PipelineCache, SpecializedRenderPipelines, TextureFormat,
};
use bevy::render::{Extract, ExtractSchedule, RenderApp};

use crate::glow_shell::{GlowMaterial, SceneMeshes};
use game_render::lanes::Ahead;
use game_render::material::OdysseyMaterial;
use game_render::mesh_shapes::{HeldSkin, Shapes, is_jointed, skin_for_copy};
use game_render::motion_proxy::MotionProxy;
use game_render::warmup::StandIn;
use kjk_game::left_scenes::Left;
use kjk_game::lifecycle_view::{OverlayCamera, SceneCamera};
use kjk_game::scene::{ActiveScenes, DormantCell};
use kjk_game::sim_host::SceneSwap;
use kjk_game::surface::Surface;
use kjk_game::target_view::{GLOW_FADE_SECONDS, GlowTarget};
use kjk_game::ui_composite::UiComposite;

/// The layer the target's mesh copies are on: only the glow's camera draws
/// it.
pub use kjk_game::gui_scene::MASK_LAYER;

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
            commands.entity(copy).try_despawn();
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
    /// Whether `sync_copies` must look at every copy when it next runs,
    /// because it has not run since the last frame without a glow.
    behind: bool,
}

impl Glows {
    /// Whether a glow is drawn this frame, at any strength.
    fn showing(&self) -> bool {
        self.slots.iter().any(|slot| slot.level > 0.0)
    }

    /// Whether it still has a target, mesh copies or its camera.
    fn holds_anything(&self) -> bool {
        self.slots.iter().any(|slot| slot.root.is_some())
            || !self.occluders.is_empty()
            || self.camera.is_some()
    }

    /// Takes the occluders, the camera and the mask away, once the player
    /// has turned the Glow style off and the last glow has faded out.
    fn release(&mut self, commands: &mut Commands) {
        for (_, copy) in self.occluders.drain() {
            commands.entity(copy).try_despawn();
        }
        if let Some(camera) = self.camera.take() {
            commands.entity(camera).try_despawn();
        }
        self.mask = None;
        self.cut.clear();
        self.behind = true;
    }
}

/// Whether the player's reticle options let any target glow
/// (`ui::draw::glow_reticle`). An app without the screens has no options,
/// and there a target always glows.
fn styled(ui: Option<&kjk_game::ui_view::Ui>) -> bool {
    ui.is_none_or(|ui| ui::draw::glow_reticle(&ui.vm.settings))
}

/// The run condition of `fade`: a target can glow, or something is left of
/// a glow from before the player turned the style off.
fn in_use(
    ui: Option<Res<kjk_game::ui_view::Ui>>,
    target: Res<GlowTarget>,
    glows: Res<Glows>,
) -> bool {
    target.0.is_some() || glows.holds_anything() || styled(ui.as_deref())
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
            behind: true,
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
struct MaskCopy {
    /// True for scene occluders (opaque surfaces only); false for target
    /// silhouettes (opaque or blended surfaces).
    solid_only: bool,
}

pub struct TargetGlowPlugin;

impl Plugin for TargetGlowPlugin {
    fn build(&self, app: &mut App) {
        kjk_game::teardown::add(app, kjk_game::teardown::Step::PlayEffects, uninstall);
        app.init_resource::<GlowTarget>()
            .init_resource::<Glows>()
            .add_systems(
                PostUpdate,
                (
                    fade.after(kjk_game::target_view::TargetViewProjected)
                        .run_if(in_use),
                    sync_copies
                        .after(fade)
                        .after(AssetEventSystems)
                        .run_if(showing),
                    leave_copies.after(fade).run_if(idle),
                    follow
                        .run_if(has_camera)
                        .after(bevy::transform::TransformSystems::Propagate)
                        .before(bevy::camera::CameraUpdateSystems),
                ),
            );
        if let Some(render) = app.get_sub_app_mut(RenderApp) {
            render.add_systems(ExtractSchedule, compile_last_pass);
        }
    }
}

/// The mask's format: distances in metres, as floats.
const MASK_FORMAT: TextureFormat = TextureFormat::Rgba16Float;

/// Queues the pipeline of the glow camera's last pass, which copies the
/// camera's picture into the mask, once the player's options let a target
/// glow. Bevy holds the render thread until that pipeline is compiled when
/// the camera first draws (`prepare_view_upscaling_pipelines`), 6 to 42 ms.
/// It is compiled in the background lane, so no loading screen waits for it.
///
/// The key is the one Bevy makes for the camera: alone on its image, so not
/// blended, and in linear colour.
///
/// An app without the screens compiles nothing ahead, although a target can
/// glow there (`styled`). Its first glow waits for the pipeline instead.
fn compile_last_pass(
    mut queued: Local<bool>,
    ui: Extract<Option<Res<kjk_game::ui_view::Ui>>>,
    cache: Res<PipelineCache>,
    blit: Option<Res<BlitPipeline>>,
    pipelines: Option<ResMut<SpecializedRenderPipelines<BlitPipeline>>>,
    ahead: Option<ResMut<Ahead>>,
) {
    if *queued || !(ui.as_deref()).is_some_and(|ui| ui::draw::glow_reticle(&ui.vm.settings)) {
        return;
    }
    let (Some(blit), Some(mut pipelines), Some(mut ahead)) = (blit, pipelines, ahead) else {
        return;
    };
    let key = BlitPipelineKey {
        target_format: MASK_FORMAT,
        blend_state: None,
        samples: 1,
        source_space: None,
    };
    ahead.compile(pipelines.specialize(&cache, &blit, key));
    *queued = true;
}

/// Drops the target glow's camera, mask copies, and cached materials when
/// tearing down play (returning to the main menu or shutting down).
fn uninstall(world: &mut World) {
    if let Some(mut glows) = world.get_resource_mut::<Glows>() {
        let mut to_despawn: Vec<Entity> = Vec::new();
        for slot in &mut glows.slots {
            to_despawn.extend(slot.copies.drain(..).map(|(_, copy)| copy));
        }
        to_despawn.extend(glows.occluders.drain().map(|(_, copy)| copy));
        if let Some(camera) = glows.camera.take() {
            to_despawn.push(camera);
        }
        *glows = Glows::default();
        for entity in to_despawn {
            if let Ok(entity) = world.get_entity_mut(entity) {
                entity.despawn();
            }
        }
    }
    if let Some(mut target) = world.get_resource_mut::<GlowTarget>() {
        target.0 = None;
    }
    let mut composites = world.query::<&mut UiComposite>();
    for mut composite in composites.iter_mut(world) {
        composite.glows = [[0.0; 4]; 2];
        composite.glow_mask = None;
    }
}

/// The level a glow reaches `seconds` later, fading in or out.
pub fn faded(level: f32, rising: bool, seconds: f32) -> f32 {
    let step = seconds / GLOW_FADE_SECONDS;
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
    (swap, mut seen_swap): (Option<Res<SceneSwap>>, Local<Option<u32>>),
    (scenes, mut left): (Option<Res<ActiveScenes>>, Local<Left<()>>),
    (children, meshes, copies): (Query<&Children>, SceneMeshes, Query<(), With<MaskCopy>>),
    (mesh_assets, shapes): (Res<Assets<Mesh>>, Option<Res<Shapes>>),
    (odyssey, mut materials, mut images): (
        Res<Assets<OdysseyMaterial>>,
        ResMut<Assets<GlowMaterial>>,
        ResMut<Assets<Image>>,
    ),
    mut composites: Query<&mut UiComposite>,
    (mut cameras, ui): (
        Query<&mut Camera, With<MaskCamera>>,
        Option<Res<kjk_game::ui_view::Ui>>,
    ),
    scene: Query<
        (
            Entity,
            &Mesh3d,
            &MeshMaterial3d<OdysseyMaterial>,
            Option<&bevy::mesh::skinning::SkinnedMesh>,
            Option<&HeldSkin>,
            Has<DormantCell>,
        ),
        (Without<MaskCopy>, Without<StandIn>, Without<MotionProxy>),
    >,
) {
    let glows = &mut *glows;
    let swap_gen = swap.map(|s| s.generation);
    let swapped = *seen_swap != swap_gen;
    if swapped {
        *seen_swap = swap_gen;
        for slot in &mut glows.slots {
            slot.clear(&mut commands);
            slot.hostile = false;
            slot.level = 0.0;
            slot.rising = false;
        }
        // The copies in a scene that stays, hidden, are used again when the
        // player comes back.
        if !left.stays(scenes.as_deref()) {
            for (_, copy) in glows.occluders.drain() {
                commands.entity(copy).try_despawn();
            }
        }
    }
    left.note(scenes.as_deref());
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
            (
                &children,
                &meshes,
                &mesh_assets,
                shapes.as_deref(),
                &odyssey,
            ),
            &mut commands,
        );
    }
    let showing = glows.showing();
    // On a `SceneSwap` frame, keep occluders empty so outgoing-module meshes
    // are not copied right before teardown; background pre-spawning begins on
    // subsequent frames once the new module's scene is settled.
    if !showing && wanted.is_none() && !styled(ui.as_deref()) {
        glows.release(&mut commands);
    } else if !swapped || showing {
        occlude(
            glows,
            showing,
            &scene,
            (
                &children,
                &mesh_assets,
                shapes.as_deref(),
                &odyssey,
                &copies,
                &mut materials,
            ),
            &mut commands,
        );
    }
    // A cut material that no mesh copy uses any more is let go. Its copies
    // went with their meshes, as an area's do when the player leaves it, and
    // the map's handle alone would keep the material and its texture loaded
    // for the rest of the game.
    glows.cut.retain(|_, material| match material {
        Handle::Strong(strong) => std::sync::Arc::strong_count(strong) > 1,
        Handle::Uuid(..) => true,
    });
    if showing && glows.camera.is_none() {
        // Without data: the camera draws the whole mask, so a screen's worth
        // of zeros would be filled, copied and uploaded for nothing.
        let mask = images.add(Image {
            data: None,
            copy_on_resize: false,
            ..Image::new_target_texture(1, 1, MASK_FORMAT, None)
        });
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

/// The most occluder copies spawned in a frame while no glow is showing. The
/// copies are made over the frames after a load, so the first target hovered
/// in a fight does not cost 50 to 80 ms in one frame.
const BACKGROUND_OCCLUDERS_PER_FRAME: usize = 16;

/// Keeps an occluder copy (`GlowMaterial::occluder`) on every solid mesh of
/// the scene that is not part of a glowing target: the rooms, the doors and
/// placeables, and every body, the player's own too. The glow's camera draws
/// them first, so the mask knows how far away the nearest surface is at each
/// pixel. The target's outline is hidden where any of them stands in front of
/// it, and the glow is not painted over a surface nearer than the outline it
/// comes from (`ui_composite.wgsl`). A mesh that becomes part of a target
/// loses its copy, and a mesh that goes takes its copy with it.
///
/// No copies are made while the player's options let no target glow
/// (`in_use`), which is how kjk starts.
///
/// While no glow is showing, `BACKGROUND_OCCLUDERS_PER_FRAME` copies are made
/// a frame. While one is showing, all that are missing are made at once. The
/// glow's camera is off until then, so the copies' pipelines are first asked
/// for when a glow shows.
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
            Option<&HeldSkin>,
            Has<DormantCell>,
        ),
        (Without<MaskCopy>, Without<StandIn>, Without<MotionProxy>),
    >,
    (children, mesh_assets, shapes, odyssey, copies, materials): (
        &Query<&Children>,
        &Assets<Mesh>,
        Option<&Shapes>,
        &Assets<OdysseyMaterial>,
        &Query<(), With<MaskCopy>>,
        &mut Assets<GlowMaterial>,
    ),
    commands: &mut Commands,
) {
    let targets: std::collections::HashSet<Entity> = glows
        .slots
        .iter()
        .filter_map(|slot| slot.root)
        .flat_map(|root| std::iter::once(root).chain(children.iter_descendants(root)))
        .collect();
    glows.occluders.retain(|mesh, copy| {
        let kept = copies.contains(*copy) && !targets.contains(mesh);
        if !kept {
            commands.entity(*copy).try_despawn();
        }
        kept
    });
    let material = glows
        .occluder
        .get_or_insert_with(|| materials.add(GlowMaterial::occluder()))
        .clone();
    let mut spawned = 0usize;
    for (entity, mesh, made, skin, held_skin, is_dormant) in scene {
        if !showing && spawned >= BACKGROUND_OCCLUDERS_PER_FRAME {
            break;
        }
        // Hidden scenes hide nothing now. Their copies can wait.
        if showing && is_dormant {
            continue;
        }
        if targets.contains(&entity) || glows.occluders.contains_key(&entity) {
            continue;
        }
        let Some(made) = odyssey.get(&made.0).filter(|made| made.surface.is_opaque()) else {
            continue;
        };
        let copy_skin = skin_for_copy(mesh_assets, shapes, &mesh.0, skin, held_skin);
        if copy_skin.is_none() && is_jointed(mesh_assets, shapes, &mesh.0) == Some(true) {
            continue;
        }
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
            MaskCopy { solid_only: true },
            ChildOf(entity),
        ));
        if let Some(skin) = copy_skin {
            copy.insert((skin.clone(), NoFrustumCulling));
        }
        let copy = copy.id();
        glows.occluders.insert(entity, copy);
        spawned += 1;
    }
}

/// Puts a mask copy on every mesh under `root` that has none yet. A mesh is
/// copied when it is solid or blended. A mesh that only adds light (a glow,
/// a flame, a saber's blade) is not part of the outline.
#[allow(clippy::type_complexity)]
fn cover(
    root: Entity,
    covered: &mut Vec<(Entity, Entity)>,
    (material, whose, solid_only): (&Handle<GlowMaterial>, usize, bool),
    cut: (&mut CutMaterials, &mut Assets<GlowMaterial>),
    (children, meshes, mesh_assets, shapes, odyssey): (
        &Query<&Children>,
        &SceneMeshes,
        &Assets<Mesh>,
        Option<&Shapes>,
        &Assets<OdysseyMaterial>,
    ),
    commands: &mut Commands,
) {
    for entity in std::iter::once(root).chain(children.iter_descendants(root)) {
        let Ok((mesh, made, skin, _, _, _, _, held_skin)) = meshes.get(entity) else {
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
        let copy_skin = skin_for_copy(mesh_assets, shapes, &mesh.0, skin, held_skin);
        if copy_skin.is_none() && is_jointed(mesh_assets, shapes, &mesh.0) == Some(true) {
            continue;
        }
        let material = mask_material((&mut *cut.0, &mut *cut.1), (material, whose), made);
        let mut copy = commands.spawn((
            Mesh3d(mesh.0.clone()),
            MeshMaterial3d(material),
            Transform::IDENTITY,
            NoFrustumCulling,
            RenderLayers::layer(MASK_LAYER),
            MaskCopy { solid_only },
            ChildOf(entity),
        ));
        if let Some(skin) = copy_skin {
            copy.insert(skin.clone());
        }
        let copy = copy.id();
        covered.push((entity, copy));
    }
}

/// The run condition of `sync_copies`.
fn showing(glows: Res<Glows>) -> bool {
    glows.showing()
}

/// The run condition of `leave_copies`: no glow shows, but something is kept
/// ready for the next one. While the Glow style is off, nothing is.
fn idle(glows: Res<Glows>) -> bool {
    !glows.showing() && glows.holds_anything()
}

/// The run condition of `follow`: the glow's camera is there.
fn has_camera(glows: Res<Glows>) -> bool {
    glows.camera.is_some()
}

/// The copies that lost their parent or their mesh.
type OrphanCopies<'w, 's> =
    Query<'w, 's, Entity, (With<MaskCopy>, Or<(Without<ChildOf>, Without<Mesh3d>)>)>;

/// Runs in place of `sync_copies` while no glow shows. It notes that the
/// copies fall behind their parents, and despawns those that lost their
/// parent or their mesh, so that `fade` makes them again before a glow shows.
fn leave_copies(mut commands: Commands, mut glows: ResMut<Glows>, orphans: OrphanCopies) {
    glows.behind = true;
    for orphan in &orphans {
        commands.entity(orphan).try_despawn();
    }
}

type ParentComponents<'w, 's> = Query<
    'w,
    's,
    (
        Option<&'static Mesh3d>,
        Option<&'static MeshMaterial3d<OdysseyMaterial>>,
        Option<&'static bevy::mesh::skinning::SkinnedMesh>,
        Option<&'static HeldSkin>,
    ),
    Without<MaskCopy>,
>;

#[allow(clippy::too_many_arguments)]
fn sync_one_copy(
    commands: &mut Commands,
    mesh_assets: &Assets<Mesh>,
    shapes: Option<&Shapes>,
    odyssey: &Assets<OdysseyMaterial>,
    parents: &ParentComponents<'_, '_>,
    (copy_entity, copy_kind, parent, mut copy_mesh, copy_skin): (
        Entity,
        &MaskCopy,
        Option<&ChildOf>,
        Mut<'_, Mesh3d>,
        Option<Mut<'_, bevy::mesh::skinning::SkinnedMesh>>,
    ),
) {
    let Some(parent) = parent else {
        commands.entity(copy_entity).try_despawn();
        return;
    };
    let Ok((parent_mesh, parent_mat, parent_skin, parent_held)) = parents.get(parent.parent())
    else {
        commands.entity(copy_entity).try_despawn();
        return;
    };
    let Some(parent_mesh) = parent_mesh else {
        commands.entity(copy_entity).try_despawn();
        return;
    };
    if let Some(parent_mat) = parent_mat {
        let eligible = odyssey.get(&parent_mat.0).is_some_and(|made| {
            made.surface.is_opaque() || (!copy_kind.solid_only && made.surface == Surface::Blend)
        });
        if !eligible {
            commands.entity(copy_entity).try_despawn();
            return;
        }
    }
    let wanted_skin = skin_for_copy(
        mesh_assets,
        shapes,
        &parent_mesh.0,
        parent_skin,
        parent_held,
    );
    if wanted_skin.is_none() && is_jointed(mesh_assets, shapes, &parent_mesh.0) == Some(true) {
        commands.entity(copy_entity).try_despawn();
        return;
    }
    if copy_mesh.0 != parent_mesh.0 {
        copy_mesh.0 = parent_mesh.0.clone();
    }
    match (wanted_skin, copy_skin) {
        (Some(wanted), Some(mut current)) => {
            if current.inverse_bindposes != wanted.inverse_bindposes
                || current.joints != wanted.joints
            {
                *current = wanted.clone();
            }
        }
        (Some(wanted), None) => {
            commands
                .entity(copy_entity)
                .try_insert((wanted.clone(), NoFrustumCulling));
        }
        (None, Some(_)) => {
            commands
                .entity(copy_entity)
                .try_remove::<bevy::mesh::skinning::SkinnedMesh>();
        }
        (None, None) => {}
    }
}

/// Keeps existing `MaskCopy` children in sync with their parent's `Mesh3d`,
/// material eligibility, and effective `SkinnedMesh` when the parent swaps
/// meshes, materials, or skins (e.g. during dismemberment, uncutting, or
/// `HeldSkin` transitions). It despawns a copy whose parent is gone, and one
/// that lost its mesh because the mesh got joint data in place (`match_skins`),
/// so that `fade` makes it again.
///
/// It looks at every copy only when a mesh or a material is gone, or when a
/// see-through material has a new `Surface`. Effects change such materials in
/// most frames of a large fight, but not their surface.
///
/// It runs only while a glow shows (`showing`), since nothing draws the
/// copies otherwise. The messages about changed assets are gone after two
/// frames, so it also looks at every copy in the first frame of a glow
/// (`Glows::behind`). It runs after `fade` in that frame, so the copies are
/// right before the glow is first drawn.
#[allow(clippy::type_complexity, clippy::too_many_arguments)]
fn sync_copies(
    mut commands: Commands,
    glows: Option<ResMut<Glows>>,
    (mesh_assets, shapes, odyssey): (
        Res<Assets<Mesh>>,
        Option<Res<Shapes>>,
        Res<Assets<OdysseyMaterial>>,
    ),
    (mut mat_events, mut mesh_events): (
        MessageReader<AssetEvent<OdysseyMaterial>>,
        MessageReader<AssetEvent<Mesh>>,
    ),
    (parents, parent_children, changed_parents): (
        ParentComponents<'_, '_>,
        Query<&Children, Without<MaskCopy>>,
        Query<
            &Children,
            (
                Without<MaskCopy>,
                Or<(
                    Changed<Mesh3d>,
                    Changed<MeshMaterial3d<OdysseyMaterial>>,
                    Changed<bevy::mesh::skinning::SkinnedMesh>,
                    Changed<HeldSkin>,
                )>,
            ),
        >,
    ),
    (mut removed_mesh, mut removed_mat, mut removed_skin, mut removed_held): (
        RemovedComponents<Mesh3d>,
        RemovedComponents<MeshMaterial3d<OdysseyMaterial>>,
        RemovedComponents<bevy::mesh::skinning::SkinnedMesh>,
        RemovedComponents<HeldSkin>,
    ),
    (orphans, changed_copies): (
        OrphanCopies,
        Query<Entity, (With<MaskCopy>, Or<(Added<MaskCopy>, Changed<ChildOf>)>)>,
    ),
    mut copies: Query<
        (
            Entity,
            &MaskCopy,
            Option<&ChildOf>,
            &mut Mesh3d,
            Option<&mut bevy::mesh::skinning::SkinnedMesh>,
        ),
        With<MaskCopy>,
    >,
    (mut dirty, mut see_through): (
        Local<Vec<Entity>>,
        Local<HashMap<AssetId<OdysseyMaterial>, Option<Surface>>>,
    ),
) {
    let mut full_scan = glows.is_some_and(|mut glows| std::mem::take(&mut glows.behind));
    if full_scan {
        // These surfaces may have changed since without a message read here.
        see_through.clear();
    }
    for event in mat_events.read() {
        match *event {
            AssetEvent::Removed { id } => {
                see_through.remove(&id);
                full_scan = true;
            }
            AssetEvent::Modified { id } => {
                let surface = odyssey.get(id).map(|made| made.surface);
                if surface.is_some_and(Surface::is_opaque) {
                    see_through.remove(&id);
                } else if see_through.insert(id, surface) != Some(surface) {
                    full_scan = true;
                }
            }
            _ => {}
        }
    }
    for event in mesh_events.read() {
        if matches!(*event, AssetEvent::Removed { .. }) {
            full_scan = true;
        }
    }
    // The look at every copy below does not see a copy without a mesh.
    for orphan in &orphans {
        commands.entity(orphan).try_despawn();
    }
    if full_scan {
        // Drain removal cursors so they do not replay on the next frame.
        removed_mesh.read().for_each(drop);
        removed_mat.read().for_each(drop);
        removed_skin.read().for_each(drop);
        removed_held.read().for_each(drop);
        for item in &mut copies {
            sync_one_copy(
                &mut commands,
                &mesh_assets,
                shapes.as_deref(),
                &odyssey,
                &parents,
                item,
            );
        }
        return;
    }

    dirty.clear();
    dirty.extend(&changed_copies);
    for children in &changed_parents {
        for child in children.iter() {
            if copies.contains(child) {
                dirty.push(child);
            }
        }
    }
    for parent in removed_mesh
        .read()
        .chain(removed_mat.read())
        .chain(removed_skin.read())
        .chain(removed_held.read())
    {
        if let Ok(children) = parent_children.get(parent) {
            for child in children.iter() {
                if copies.contains(child) {
                    dirty.push(child);
                }
            }
        }
    }
    if dirty.is_empty() {
        return;
    }
    if dirty.len() > 1 {
        dirty.sort_unstable();
        dirty.dedup();
    }
    for copy_entity in dirty.drain(..) {
        if let Ok(item) = copies.get_mut(copy_entity) {
            sync_one_copy(
                &mut commands,
                &mesh_assets,
                shapes.as_deref(),
                &odyssey,
                &parents,
                item,
            );
        }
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
    let half = faded(1.0, false, GLOW_FADE_SECONDS / 2.0);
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
        (
            "occlude skips warmup StandIn and MotionProxy entities and resets on SceneSwap",
            occlude_and_swap_probe(),
        ),
        (
            "sync_copies keeps MaskCopy meshes and skins aligned with their parents",
            sync_copies_probe(),
        ),
        (
            "the first frame of a glow after a time without one has the right copies",
            after_idle_probe(),
        ),
    ]
}

#[cfg(feature = "probes")]
fn probe_mesh(jointed: bool) -> Mesh {
    use bevy::asset::RenderAssetUsages;
    use bevy::mesh::{Indices, PrimitiveTopology, VertexAttributeValues};
    let mut mesh = Mesh::new(
        PrimitiveTopology::TriangleList,
        RenderAssetUsages::MAIN_WORLD | RenderAssetUsages::RENDER_WORLD,
    );
    mesh.insert_attribute(
        Mesh::ATTRIBUTE_POSITION,
        vec![[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]],
    );
    if jointed {
        mesh.insert_attribute(
            Mesh::ATTRIBUTE_JOINT_INDEX,
            VertexAttributeValues::Uint16x4(vec![[0, 0, 0, 0]; 3]),
        );
        mesh.insert_attribute(Mesh::ATTRIBUTE_JOINT_WEIGHT, vec![[1.0, 0.0, 0.0, 0.0]; 3]);
    }
    mesh.insert_indices(Indices::U32(vec![0, 1, 2]));
    mesh
}

#[cfg(feature = "probes")]
fn occlude_and_swap_probe() -> Result<String, String> {
    let mut app = App::new();
    app.add_plugins((MinimalPlugins, bevy::asset::AssetPlugin::default()))
        .insert_resource(bevy::time::TimeUpdateStrategy::ManualDuration(
            std::time::Duration::from_millis(100),
        ))
        .init_asset::<Mesh>()
        .init_asset::<Image>()
        .init_asset::<OdysseyMaterial>()
        .init_asset::<GlowMaterial>()
        .init_resource::<GlowTarget>()
        .init_resource::<Glows>()
        .insert_resource(SceneSwap {
            generation: 1,
            session_generation: 1,
            cell_rev: 0,
            body: None,
            level: sim::Level::arena(),
            scene: true,
            resolver: None,
            step: None,
        })
        .add_systems(PostUpdate, (fade, sync_copies).chain());

    let rigid = app
        .world_mut()
        .resource_mut::<Assets<Mesh>>()
        .add(probe_mesh(false));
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
    let opaque = app
        .world_mut()
        .resource_mut::<Assets<OdysseyMaterial>>()
        .add(OdysseyMaterial::new(
            Vec4::ONE,
            None,
            None,
            None,
            Surface::Opaque,
            &lighting,
            &area,
        ));

    let target_root = app.world_mut().spawn(Transform::IDENTITY).id();
    let _target_mesh = app
        .world_mut()
        .spawn((
            Mesh3d(rigid.clone()),
            MeshMaterial3d(opaque.clone()),
            Transform::IDENTITY,
            ChildOf(target_root),
        ))
        .id();
    let real_occluder = app
        .world_mut()
        .spawn((
            Mesh3d(rigid.clone()),
            MeshMaterial3d(opaque.clone()),
            Transform::IDENTITY,
        ))
        .id();
    let stand_in_entity = app
        .world_mut()
        .spawn((
            Mesh3d(rigid.clone()),
            MeshMaterial3d(opaque.clone()),
            Transform::IDENTITY,
            StandIn,
        ))
        .id();
    let proxy_entity = app
        .world_mut()
        .spawn((
            Mesh3d(rigid),
            MeshMaterial3d(opaque),
            Transform::IDENTITY,
            MotionProxy::for_probe(real_occluder),
        ))
        .id();
    app.world_mut().resource_mut::<GlowTarget>().0 = Some((target_root, false));
    // First update initializes Bevy's TimePlugin (delta 0); second advances by 100 ms.
    app.update();
    app.update();

    let (has_real, has_stand_in, has_proxy) = {
        let glows = app.world().resource::<Glows>();
        (
            glows.occluders.contains_key(&real_occluder),
            glows.occluders.contains_key(&stand_in_entity),
            glows.occluders.contains_key(&proxy_entity),
        )
    };
    if !has_real || has_stand_in || has_proxy {
        return Err(format!(
            "occluders wrong: real={has_real}, stand_in={has_stand_in}, proxy={has_proxy}"
        ));
    }

    // Trigger a SceneSwap with no target: slots and occluders must clear and camera turn off.
    app.world_mut().resource_mut::<GlowTarget>().0 = None;
    app.world_mut().resource_mut::<SceneSwap>().generation = 2;
    app.world_mut()
        .resource_mut::<Time>()
        .advance_by(std::time::Duration::from_millis(16));
    app.update();

    let mask_copies = app
        .world_mut()
        .query_filtered::<Entity, With<MaskCopy>>()
        .iter(app.world())
        .count();
    let active_cameras = app
        .world_mut()
        .query_filtered::<&Camera, With<MaskCamera>>()
        .iter(app.world())
        .filter(|c| c.is_active)
        .count();
    let glows = app.world().resource::<Glows>();
    let all_zero = glows
        .slots
        .iter()
        .all(|s| s.level == 0.0 && s.root.is_none());
    if !all_zero || !glows.occluders.is_empty() || mask_copies != 0 || active_cameras != 0 {
        return Err(format!(
            "after SceneSwap: all_zero={all_zero}, occluders={}, mask_copies={mask_copies}, active_cameras={active_cameras}",
            glows.occluders.len()
        ));
    }
    Ok(
        "StandIn and MotionProxy skipped; SceneSwap cleared slots, occluders, and MaskCamera"
            .into(),
    )
}

#[cfg(feature = "probes")]
fn sync_copies_probe() -> Result<String, String> {
    use bevy::mesh::skinning::{SkinnedMesh, SkinnedMeshInverseBindposes};

    let mut app = App::new();
    app.add_plugins((MinimalPlugins, bevy::asset::AssetPlugin::default()))
        .insert_resource(bevy::time::TimeUpdateStrategy::ManualDuration(
            std::time::Duration::from_millis(100),
        ))
        .init_asset::<Mesh>()
        .init_asset::<OdysseyMaterial>()
        .init_asset::<SkinnedMeshInverseBindposes>()
        .init_asset::<GlowMaterial>()
        .add_systems(PostUpdate, sync_copies);

    let rigid = app
        .world_mut()
        .resource_mut::<Assets<Mesh>>()
        .add(probe_mesh(false));
    let jointed = app
        .world_mut()
        .resource_mut::<Assets<Mesh>>()
        .add(probe_mesh(true));
    let bindposes = app
        .world_mut()
        .resource_mut::<Assets<SkinnedMeshInverseBindposes>>()
        .add(SkinnedMeshInverseBindposes::from(vec![Mat4::IDENTITY]));
    let mat = app
        .world_mut()
        .resource_mut::<Assets<GlowMaterial>>()
        .add(GlowMaterial::occluder());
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
    let additive = app
        .world_mut()
        .resource_mut::<Assets<OdysseyMaterial>>()
        .add(OdysseyMaterial::new(
            Vec4::ONE,
            None,
            None,
            None,
            Surface::Additive,
            &lighting,
            &area,
        ));
    let joint = app.world_mut().spawn_empty().id();
    let skin = SkinnedMesh {
        inverse_bindposes: bindposes,
        joints: vec![joint],
    };

    // Parent temporarily holds its skin in HeldSkin while switching back to a jointed mesh.
    let parent = app
        .world_mut()
        .spawn((Mesh3d(jointed.clone()), HeldSkin::for_probe(skin.clone())))
        .id();
    let copy = app
        .world_mut()
        .spawn((
            Mesh3d(rigid.clone()),
            MeshMaterial3d(mat.clone()),
            MaskCopy { solid_only: true },
            ChildOf(parent),
        ))
        .id();
    // Orphaned MaskCopy without ChildOf must be despawned.
    let orphan = app
        .world_mut()
        .spawn((
            Mesh3d(rigid.clone()),
            MeshMaterial3d(mat.clone()),
            MaskCopy { solid_only: true },
        ))
        .id();

    app.update();

    if app.world().get_entity(orphan).is_ok() {
        return Err("orphaned MaskCopy without ChildOf was not despawned".into());
    }
    let synced_mesh = app
        .world()
        .get::<Mesh3d>(copy)
        .is_some_and(|m| m.0 == jointed);
    let synced_skin = app
        .world()
        .get::<SkinnedMesh>(copy)
        .is_some_and(|s| s.joints == vec![joint]);
    if !synced_mesh || !synced_skin {
        return Err(format!(
            "copy failed to adopt jointed mesh+HeldSkin: mesh={synced_mesh}, skin={synced_skin}"
        ));
    }

    // Parent swaps to a rigid mesh: copy must swap to rigid and drop SkinnedMesh.
    app.world_mut()
        .entity_mut(parent)
        .insert(Mesh3d(rigid.clone()));
    app.update();

    let reverted_mesh = app
        .world()
        .get::<Mesh3d>(copy)
        .is_some_and(|m| m.0 == rigid);
    let dropped_skin = app.world().get::<SkinnedMesh>(copy).is_none();
    if !reverted_mesh || !dropped_skin {
        return Err(format!(
            "copy failed to revert to rigid: mesh={reverted_mesh}, dropped_skin={dropped_skin}"
        ));
    }

    // Each of these must despawn a copy with the same parts as the first one: the
    // parent gets an additive material, the material changes in place from one
    // surface to another, and the copy loses its mesh.
    let copy_of = |app: &mut App, material: &Handle<OdysseyMaterial>| {
        let world = app.world_mut();
        let parts = (Mesh3d(rigid.clone()), MeshMaterial3d(material.clone()));
        let parent = world.spawn(parts).id();
        let parts = (Mesh3d(rigid.clone()), MeshMaterial3d(mat.clone()));
        let copy = (world.spawn((parts, MaskCopy { solid_only: true }, ChildOf(parent)))).id();
        app.update();
        (parent, copy)
    };
    let [opaque, changing] = [(); 2].map(|()| {
        let surface = Surface::Opaque;
        let made = OdysseyMaterial::new(Vec4::ONE, None, None, None, surface, &lighting, &area);
        (app.world_mut().resource_mut::<Assets<OdysseyMaterial>>()).add(made)
    });
    let swaps = |world: &mut World, parent: Entity, _: Entity| {
        (world.entity_mut(parent)).insert(MeshMaterial3d(additive.clone()));
    };
    let becomes = |world: &mut World, _: Entity, _: Entity| {
        let mut materials = world.resource_mut::<Assets<OdysseyMaterial>>();
        materials.get_mut(&changing).expect("it is held").surface = Surface::Additive;
    };
    let loses = |world: &mut World, _: Entity, copy: Entity| {
        world.entity_mut(copy).remove::<Mesh3d>();
    };
    type Change<'a> = &'a dyn Fn(&mut World, Entity, Entity);
    let changes: [(&str, &Handle<OdysseyMaterial>, Change); 3] = [
        ("its parent got an additive material", &opaque, &swaps),
        ("its parent's material became additive", &changing, &becomes),
        ("it lost its mesh", &opaque, &loses),
    ];
    for (what, material, change) in changes {
        let (parent, copy) = copy_of(&mut app, material);
        if app.world().get_entity(copy).is_err() {
            return Err(format!("a copy was gone before {what}"));
        }
        change(app.world_mut(), parent, copy);
        // The event of a changed asset arrives after the systems of its frame.
        app.update();
        app.update();
        if app.world().get_entity(copy).is_ok() {
            return Err(format!("a copy was left after {what}"));
        }
    }
    Ok("a copy follows its parent's mesh and skin, and goes with its parent, its mesh or the surface".into())
}

/// The approved test `glow_after_idle`: `TargetGlowPlugin` with its own run
/// conditions, over ten frames without a glow and then two with one.
///
/// Without a glow, one mesh's material becomes additive, one mesh is
/// exchanged for another and one copy loses its own mesh. A second copy
/// loses its mesh in the last frame before the glow. In the glow's first
/// frame, the additive mesh has no copy, the exchanged mesh's copy shows the
/// new mesh, the first copy is made again and the second is gone. In the
/// next frame, the second is made again too.
#[cfg(feature = "probes")]
pub fn after_idle_probe() -> Result<String, String> {
    let mut app = App::new();
    app.add_plugins((MinimalPlugins, bevy::asset::AssetPlugin::default()))
        .insert_resource(bevy::time::TimeUpdateStrategy::ManualDuration(
            std::time::Duration::from_millis(100),
        ))
        .init_asset::<Mesh>()
        .init_asset::<Image>()
        .init_asset::<OdysseyMaterial>()
        .init_asset::<GlowMaterial>()
        .add_plugins(TargetGlowPlugin);

    let [mesh, other_mesh] = [(); 2].map(|()| {
        let mut meshes = app.world_mut().resource_mut::<Assets<Mesh>>();
        meshes.add(probe_mesh(false))
    });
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
    let [opaque, changing] = [(); 2].map(|()| {
        let surface = Surface::Opaque;
        let made = OdysseyMaterial::new(Vec4::ONE, None, None, None, surface, &lighting, &area);
        (app.world_mut().resource_mut::<Assets<OdysseyMaterial>>()).add(made)
    });
    let mut spawn = |material: &Handle<OdysseyMaterial>| {
        let parts = (Mesh3d(mesh.clone()), MeshMaterial3d(material.clone()));
        app.world_mut().spawn((parts, Transform::IDENTITY)).id()
    };
    let target = spawn(&opaque);
    let additive = spawn(&changing);
    let [exchanged, lost_early, lost_late] = [(); 3].map(|()| spawn(&opaque));

    let copy_of = |app: &App, parent: Entity| {
        let world = app.world();
        let copy = *world.resource::<Glows>().occluders.get(&parent)?;
        world.get::<Mesh3d>(copy).map(|mesh| (copy, mesh.0.clone()))
    };
    app.update();
    app.update();
    for (what, parent) in [
        ("the additive mesh", additive),
        ("the exchanged mesh", exchanged),
        ("the mesh whose copy is lost early", lost_early),
        ("the mesh whose copy is lost late", lost_late),
    ] {
        if copy_of(&app, parent).is_none() {
            return Err(format!("{what} has no copy ready before the glow"));
        }
    }

    (app.world_mut().resource_mut::<Assets<OdysseyMaterial>>())
        .get_mut(&changing)
        .ok_or("the material is gone")?
        .surface = Surface::Additive;
    (app.world_mut().entity_mut(exchanged)).insert(Mesh3d(other_mesh.clone()));
    let lose = |app: &mut App, parent: Entity| {
        let (copy, _) = copy_of(app, parent).ok_or("a copy went before it lost its mesh")?;
        app.world_mut().entity_mut(copy).remove::<Mesh3d>();
        Ok::<Entity, String>(copy)
    };
    lose(&mut app, lost_early)?;
    // Bevy drops the messages about changed assets after two frames.
    for _ in 0..8 {
        app.update();
    }
    let late_copy = lose(&mut app, lost_late)?;

    app.world_mut().resource_mut::<GlowTarget>().0 = Some((target, false));
    app.update();
    if !app.world().resource::<Glows>().showing() {
        return Err("no glow shows in the target's first frame".into());
    }
    if copy_of(&app, additive).is_some() {
        return Err("the additive mesh still has a copy in the first frame".into());
    }
    if copy_of(&app, exchanged).is_none_or(|(_, shown)| shown != other_mesh) {
        return Err("the exchanged mesh's copy shows the old mesh in the first frame".into());
    }
    if copy_of(&app, lost_early).is_none() {
        return Err("a copy lost long before the glow is missing in the first frame".into());
    }
    if app.world().get_entity(late_copy).is_ok() {
        return Err("a copy without a mesh is left after the first frame".into());
    }
    app.update();
    if copy_of(&app, lost_late).is_none() {
        return Err("a copy lost just before the glow is missing in the second frame".into());
    }
    Ok("the copies are right in the first frame, and one lost just before it is back in the second".into())
}
