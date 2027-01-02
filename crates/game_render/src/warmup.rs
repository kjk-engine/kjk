//! The render pipelines a scene draws with, compiled while it comes up
//! (behind the loading screen, or in a run's first frames) rather than when
//! each is first drawn. Bevy compiles a pipeline the first frame something
//! that needs it is in view, and on macOS it does so on the render thread
//! (its asynchronous path is off there): tens of milliseconds each on a
//! cold shader cache, a hitch when a saber, an effect or a room first shows
//! mid-play.
//!
//! A mesh's pipeline follows from its material (its specialization key),
//! its vertex layout and the view. So when a scene is spawned, stand-ins
//! are drawn only for the exact `(MaterialSpec, MeshLayout)` pairs the scene's
//! meshes actually use (plus any shells/motion-proxy twins), scaled to nothing
//! so they cover no pixel. Pairs already warmed in this process for the
//! active camera pipeline key (`WarmedSet`) are skipped cleanly in 0 ms.
//!
//! The warm-up knows more pairs than the scene shows: looks that a mesh may
//! take later, such as the fade of a body, and creatures that play may make.
//! The loading screen waits only for the pairs shown, except on macOS, where
//! it waits for all of them (`SHOWN_PAIRS_FIRST`). The others compile in the
//! background lane (`HeldStandIns`, `lanes`), and most of them after the
//! loading screen lifted. Until then a mesh that takes such a look is not
//! drawn, or is drawn with a substitute (`substitute`).
//!
//! The full-screen passes (the tonemapping, the reflections, the
//! volumetrics, the ambient occlusion, the ray-traced lighting and the
//! others) look up their pipelines through `Compiled::render` and
//! `Compiled::compute`. A pass that finds its pipeline still compiling skips
//! its work for that frame, and it is counted. While any pass is counted,
//! the loading screen keeps the scene hidden (`Compiled::passes_ready`), so
//! a new area never first shows without its tonemapping or its lighting.
//!
//! Exact `(MaterialSpec, MeshLayout)` pairs seen in scenes or spawned
//! mid-play (`learn`) are remembered in the store (`warmup/pairs`), and a
//! run whose session loads behind its loading screen (`kjk play`) draws
//! those first while it loads (`prewarm`), through a camera carrying the
//! same features as the scene's: the scene's own warm-up then finds them
//! already compiled. An area change during play does the same while the
//! next module is planned (`prewarm_install`).
//!
//! A creature made in play (a conversation's, a script's, an encounter's)
//! comes after its area's warm-up. Each scene's warm-up also draws the pairs
//! such a creature most likely needs with the area's lighting
//! (`creature_basis`). A creature whose pairs are still not compiled waits
//! out of sight for 150 milliseconds at most (`show_when_compiled`). A mesh
//! of it whose pipelines take longer is then drawn with a substitute
//! material whose pipelines are compiled (`substitute`), until its own are.
//! Its pairs are remembered for every area (`made_pairs_key`), and every
//! later warm-up and pre-warm draws them, so the next creature made with
//! them shows at once with its own materials.

use std::collections::BTreeSet;
use std::time::{Duration, Instant};

use bevy::asset::RenderAssetUsages;
use bevy::camera::RenderTarget;
use bevy::camera::visibility::{NoFrustumCulling, RenderLayers};
use bevy::ecs::system::SystemParam;
use bevy::mesh::skinning::{SkinnedMesh, SkinnedMeshInverseBindposes};
use bevy::mesh::{
    Indices, MeshVertexAttribute, PrimitiveTopology, VertexAttributeValues, VertexFormat,
};
use bevy::platform::collections::{HashMap, HashSet};
use bevy::prelude::*;
use bevy::render::render_resource::{PipelineCache, SpecializedRenderPipelines};
use bevy::render::view::ViewTarget;
use bevy::render::view::screenshot::ScreenshotToScreenPipeline;
use bevy::render::{Render, RenderApp, RenderSystems};

use crate::lanes::Background;
use crate::material::{OdysseyMaterial, WarmupSpec};
use crate::mesh_shapes::{Shapes, jointed, shape, shape_of};
use crate::rain_fall::RainMaterial;
use crate::rain_runoff::RunoffMaterial;
use crate::substitute::{Outcome, PipelineWatch, Substitutes};
use kjk_game::heat_haze::HeatHazeMaterial;
use kjk_game::light_mode::AreaLight;
use kjk_game::made::{Forecast, Foreseen};
use kjk_game::pipelines::{
    Compiled, LAYER, Prewarm, PrewarmAtLaunch, PrewarmCamera, PrewarmInMenu, ShowWhenCompiled,
    WarmingUp, WarmupModule,
};
use kjk_game::scene::{DormantCell, RenderCell};
use kjk_game::scene_camera::CameraPipelineKey;
use kjk_game::surface::Surface;
use kjk_game::ui_material::{UiMaterial, UiParams};

pub struct WarmupPlugin;

impl Plugin for WarmupPlugin {
    fn build(&self, app: &mut App) {
        // Nothing to warm without a renderer.
        let Some(render) = app.get_sub_app_mut(RenderApp) else {
            return;
        };
        let compiled = Compiled::default();
        kjk_game::pipelines::watch_render_world(render, compiled.clone());
        render.add_systems(Render, warm_screenshots.in_set(RenderSystems::Queue));
        PipelineWatch::add_to(app);
        crate::lanes::add_to(app);
        app.insert_resource(compiled)
            .init_resource::<WarmedSet>()
            .init_resource::<WarmupModule>()
            .init_resource::<PrewarmInstallSeen>()
            .init_resource::<HeldStandIns>()
            .init_resource::<Substitutes>()
            .init_resource::<DoorwayPairs>()
            .add_systems(
                PostUpdate,
                // After the made creatures are spawned (`made::track`), and
                // before visibility is worked out, so that a creature whose
                // pipelines are compiled shows in the frame it is spawned.
                (
                    show_when_compiled,
                    warm_dormant,
                    warm_doorways.in_set(kjk_game::crafts_around::CraftViews),
                )
                    .chain()
                    .after(kjk_game::play_view::Drawn)
                    .before(bevy::camera::visibility::VisibilitySystems::VisibilityPropagate),
            )
            .add_systems(
                Update,
                (
                    prewarm_install
                        .run_if(resource_exists::<kjk_game::sim_host::Loading>)
                        .before(prewarm_more),
                    prewarm_more
                        .run_if(resource_exists::<PrewarmQueue>)
                        .before(finish),
                    // A pre-warm can end in the frame its scene is spawned.
                    // The scene's warm-up then begins after it is gone, and
                    // does not take over a warm-up that is being removed.
                    finish.run_if(resource_exists::<Warmup>).before(start),
                    forecast.run_if(resource_exists::<Forecast>),
                ),
            )
            .add_systems(
                PostUpdate,
                (
                    extend.run_if(resource_exists::<Warmup>).before(learn),
                    learn,
                )
                    .in_set(Learned),
            )
            .add_systems(Last, kjk_game::pipelines::facts)
            .configure_sets(
                PostStartup,
                Prewarm.run_if(resource_exists::<PrewarmAtLaunch>),
            )
            .configure_sets(Update, Prewarm.run_if(resource_exists::<PrewarmInMenu>))
            .add_systems(PostStartup, prewarm.in_set(Prewarm))
            .add_systems(Update, prewarm.in_set(Prewarm));
    }
}

/// While a warm-up runs, the pipeline that copies a view into a picture
/// (Bevy's screenshot) is made for the format of every view's output, so
/// the first picture does not wait for it.
fn warm_screenshots(
    compiled: Res<Compiled>,
    views: Query<&ViewTarget>,
    screenshot: Option<Res<ScreenshotToScreenPipeline>>,
    pipelines: Option<ResMut<SpecializedRenderPipelines<ScreenshotToScreenPipeline>>>,
    cache: Res<PipelineCache>,
) {
    let (Some(screenshot), Some(mut pipelines)) = (screenshot, pipelines) else {
        return;
    };
    if !compiled.warming() {
        return;
    }
    for format in views
        .iter()
        .filter_map(|view| view.out_texture_view_format())
    {
        pipelines.specialize(&cache, &screenshot, format);
    }
}

/// What this process has warmed for each camera pipeline key. The key changes
/// while the game runs, for example when the graphics card gets busy
/// (`LoadCheck`), and later it changes back. The pipelines stay compiled.
#[derive(Resource, Default)]
pub(crate) struct WarmedSet(Vec<(Option<CameraPipelineKey>, Warmed)>);

/// The pairs warmed for one camera pipeline key.
#[derive(Default)]
struct Warmed {
    lines: HashSet<String>,
    /// Whether the last warm-up was a scene's own, and not a pre-warm.
    scene: bool,
}

impl WarmedSet {
    fn of(&self, key: CameraPipelineKey) -> Option<&Warmed> {
        let mut keys = self.0.iter();
        keys.find(|(of, _)| *of == Some(key))
            .map(|(_, warmed)| warmed)
    }

    fn of_mut(&mut self, key: Option<CameraPipelineKey>) -> &mut Warmed {
        let at = (self.0.iter().position(|(of, _)| *of == key)).unwrap_or_else(|| {
            self.0.push((key, Warmed::default()));
            self.0.len() - 1
        });
        &mut self.0[at].1
    }
}

/// The stand-ins being drawn, and the render frame and compiled count when
/// they were spawned.
#[derive(Resource)]
pub(crate) struct Warmup {
    /// Each stand-in with the pair it draws (empty: the screens' stand-ins
    /// and the pre-warm's camera).
    stand_ins: Vec<(String, Entity)>,
    started: Instant,
    frame: u64,
    ready: usize,
    /// The phase it is for the launch's times, and whether it is the
    /// scene's own (the pre-warm's is not).
    phase: &'static str,
    scene: bool,
    camera_key: kjk_game::scene_camera::CameraPipelineKey,
    lines: Vec<String>,
    /// The module whose remembered pairs a pre-warm draws. The main menu
    /// pre-warms the last-played module, which may not be the one the
    /// player then loads.
    module: Option<String>,
}

impl Warmup {
    fn begin(
        compiled: &Compiled,
        stand_ins: Vec<(String, Entity)>,
        phase: &'static str,
        scene: bool,
        camera_key: kjk_game::scene_camera::CameraPipelineKey,
        lines: Vec<String>,
    ) -> Warmup {
        compiled.note_warming();
        Warmup {
            stand_ins,
            started: Instant::now(),
            frame: compiled.frames(),
            ready: compiled.ready(),
            phase,
            scene,
            camera_key,
            lines,
            module: None,
        }
    }
}

/// A mesh entity's mesh and layers.
type MeshData = (&'static Mesh3d, Option<&'static RenderLayers>);

/// A mesh a rendering system marked for the warm-up (`WarmupMesh`), with
/// what `MeshData` holds.
type MarkedData = (
    &'static Mesh3d,
    &'static WarmupMesh,
    Option<&'static RenderLayers>,
);

/// A mesh and its skin, standing for every mesh of its vertex layout.
type Sample = (Handle<Mesh>, Option<SkinnedMesh>);

/// The assets the stand-ins' materials go into.
#[derive(SystemParam)]
pub(crate) struct WarmMaterials<'w> {
    odyssey: ResMut<'w, Assets<OdysseyMaterial>>,
    /// The stand-ins' makers that rendering systems registered
    /// (`register_stand_ins`).
    stand_ins: Option<Res<'w, StandIns>>,
    capsule: ResMut<'w, Assets<crate::saber_capsule::CapsuleMaterial>>,
    heat_haze: Option<ResMut<'w, Assets<HeatHazeMaterial>>>,
    rain: Option<ResMut<'w, Assets<RainMaterial>>>,
    runoff: Option<ResMut<'w, Assets<RunoffMaterial>>>,
    /// None in a run without the game's screens (`kjk view`, `kjk module`).
    ui: Option<ResMut<'w, Assets<UiMaterial>>>,
}

fn canonical_surface(surface: Surface) -> Surface {
    match surface {
        Surface::OpaqueEnvMasked => Surface::Opaque,
        Surface::BlendVertex => Surface::Blend,
        Surface::Lighten => Surface::Additive,
        other => other,
    }
}

/// How many flags an `odyssey` pair line has between its surface and its
/// shape. Each flag is written as 0 or 1. Lines written by older builds,
/// with 21, 28, 30, 31 or 33 flags, are still read, with the flags they lack off.
const OLDER_ODYSSEY_FLAGS: [usize; 5] = [21, 28, 30, 31, 33];
const ODYSSEY_FLAGS: usize = 50;

/// A `WarmupSpec`'s flags, in the order an `odyssey` pair line writes them.
fn odyssey_flags(spec: WarmupSpec) -> [bool; ODYSSEY_FLAGS] {
    [
        spec.culled,
        spec.particles,
        spec.listed_quads,
        spec.cut,
        spec.motion_only,
        spec.wound_cap,
        spec.on_top,
        spec.glowing,
        spec.water,
        spec.ocean_shore,
        spec.room_unlit,
        spec.alpha_test,
        spec.area_lights,
        spec.plain_unlit,
        spec.has_lightmap,
        spec.has_dir_lightmap,
        spec.has_pbr_rm,
        spec.shadowed,
        spec.weather,
        spec.wet,
        spec.slot_tint,
        spec.sided,
        spec.near_cut,
        spec.maps,
        spec.emissive_map,
        spec.height_map,
        spec.packed_height,
        spec.paint_coat,
        spec.room,
        spec.unlit,
        spec.windowed,
        spec.doorway,
        spec.doorway_own,
        spec.built,
        spec.ground,
        spec.sand_relief,
        spec.rock_wall,
        spec.own_surface,
        spec.bark,
        spec.sand_wind,
        spec.hide,
        spec.fall & 1 != 0,
        spec.fall & 2 != 0,
        spec.fall & 4 != 0,
        spec.fall & 8 != 0,
        spec.fall_feet,
        spec.water_wet,
        spec.liquid_surface,
        spec.liquid_solid,
        spec.river_surface,
    ]
}

/// The `WarmupSpec` of a surface with the flags `odyssey_flags` lists.
fn odyssey_spec(surface: Surface, flags: [bool; ODYSSEY_FLAGS]) -> WarmupSpec {
    let [
        culled,
        particles,
        listed_quads,
        cut,
        motion_only,
        wound_cap,
        on_top,
        glowing,
        water,
        ocean_shore,
        room_unlit,
        alpha_test,
        area_lights,
        plain_unlit,
        has_lightmap,
        has_dir_lightmap,
        has_pbr_rm,
        shadowed,
        weather,
        wet,
        slot_tint,
        sided,
        near_cut,
        maps,
        emissive_map,
        height_map,
        packed_height,
        paint_coat,
        room,
        unlit,
        windowed,
        doorway,
        doorway_own,
        built,
        ground,
        sand_relief,
        rock_wall,
        own_surface,
        bark,
        sand_wind,
        hide,
        fall_1,
        fall_2,
        fall_4,
        fall_8,
        fall_feet,
        water_wet,
        liquid_surface,
        liquid_solid,
        river_surface,
    ] = flags;
    WarmupSpec {
        surface,
        culled,
        sided,
        particles,
        listed_quads,
        cut,
        motion_only,
        wound_cap,
        near_cut,
        on_top,
        glowing,
        water,
        ocean_shore,
        room_unlit,
        alpha_test,
        area_lights,
        plain_unlit,
        has_lightmap,
        has_dir_lightmap,
        has_pbr_rm,
        shadowed,
        maps,
        emissive_map,
        height_map,
        packed_height,
        paint_coat,
        weather,
        wet,
        slot_tint,
        room,
        unlit,
        windowed,
        doorway,
        doorway_own,
        built,
        ground,
        sand_relief,
        sand_wind,
        hide,
        rock_wall,
        own_surface,
        bark,
        fall: u8::from(fall_1)
            | u8::from(fall_2) << 1
            | u8::from(fall_4) << 2
            | u8::from(fall_8) << 3,
        fall_feet,
        water_wet,
        liquid_surface,
        liquid_solid,
        river_surface,
    }
}

fn format_odyssey_pair(spec: WarmupSpec, shape: &str) -> String {
    let flags: Vec<&str> = odyssey_flags(spec)
        .iter()
        .map(|&on| if on { "1" } else { "0" })
        .collect();
    format!(
        "odyssey {} {} {shape}",
        canonical_surface(spec.surface).name(),
        flags.join(" ")
    )
}

fn parse_bool_flag(word: &str) -> Option<bool> {
    match word {
        "0" => Some(false),
        "1" => Some(true),
        _ => None,
    }
}

/// The spec and the shape's three words of an `odyssey` pair line
/// (`format_odyssey_pair`). `None` for a line of another kind, or one that
/// does not read. A line of an older build reads with the flags it lacks
/// off (`OLDER_ODYSSEY_FLAGS`).
pub(crate) fn parse_odyssey_pair(line: &str) -> Option<(WarmupSpec, [&str; 3])> {
    let words: Vec<&str> = line.split_whitespace().collect();
    let ["odyssey", surface, rest @ ..] = words.as_slice() else {
        return None;
    };
    let count = rest.len().checked_sub(3)?;
    if count != ODYSSEY_FLAGS && !OLDER_ODYSSEY_FLAGS.contains(&count) {
        return None;
    }
    let (flag_words, shape) = rest.split_at(rest.len() - 3);
    let mut flags: Vec<bool> = flag_words
        .iter()
        .map(|word| parse_bool_flag(word))
        .collect::<Option<_>>()?;
    flags.resize(ODYSSEY_FLAGS, false);
    let flags = <[bool; ODYSSEY_FLAGS]>::try_from(flags).ok()?;
    let surface = Surface::from_name(surface)?;
    Some((odyssey_spec(surface, flags), shape.try_into().ok()?))
}

#[derive(Component)]
pub struct StandIn;

/// On a mesh that a rendering system outside the scene's own materials
/// draws: the first words of the warm-up's pairs for it, each followed by
/// the mesh's shape (`shape_line`). A system that marks its meshes so
/// registers a stand-in maker for each kind it names (`register_stand_ins`).
#[derive(Component, Clone, Copy)]
pub struct WarmupMesh(pub &'static [&'static str]);

/// Gives the stand-in `entity` its material for a pair whose kind a
/// rendering system registered: `words` are the pair's words between the
/// kind and the mesh's shape. A stand-in whose words do not read is left
/// without a material, and nothing draws it.
pub type StandInMaker = fn(words: &[&str], entity: Entity, world: &mut World);

/// The stand-in makers that rendering systems registered, by the kind that
/// starts their pairs, with how many words follow the kind before the
/// mesh's shape.
#[derive(Resource, Default)]
pub struct StandIns(Vec<(&'static str, usize, StandInMaker)>);

/// The set of the systems that read the meshes spawned after a scene's
/// warm-up began, in `PostUpdate`. A rendering system marks its meshes
/// (`WarmupMesh`) before it, so that the warm-up reads them in the same frame.
#[derive(SystemSet, Debug, Clone, PartialEq, Eq, Hash)]
pub struct Learned;

/// What a rendering system may later draw over a character of the area,
/// such as a glow shell, so that the warm-up compiles its pipelines with
/// the character's (`register_over_characters`). `mesh` gives the pairs for
/// one skinned mesh of the shape `shape`. `any` gives the pairs for an area
/// with any skinned mesh, given the shape of a rigid character mesh.
#[derive(Clone, Copy)]
pub struct OverCharacters {
    pub mesh: fn(shape: &str) -> Vec<String>,
    pub any: fn(rigid: &str) -> Vec<String>,
}

/// The registered `OverCharacters`.
#[derive(Resource, Default)]
pub struct OverCharactersList(Vec<OverCharacters>);

/// Registers what a rendering system may draw over the area's characters
/// (`OverCharacters`).
pub fn register_over_characters(app: &mut App, over: OverCharacters) {
    app.world_mut()
        .get_resource_or_init::<OverCharactersList>()
        .0
        .push(over);
}

/// Registers `maker` for the warm-up's pairs of `kind`, each of which has
/// `words` words between the kind and the mesh's shape.
pub fn register_stand_ins(app: &mut App, kind: &'static str, words: usize, maker: StandInMaker) {
    app.world_mut()
        .get_resource_or_init::<StandIns>()
        .0
        .push((kind, words, maker));
}

/// A stand-in of `sample` that has no material yet, for a registered
/// maker to give one.
fn spawn_bare_stand_in(commands: &mut Commands, (mesh, skin): &Sample) -> Entity {
    let mut stand_in = commands.spawn((
        StandIn,
        Mesh3d(mesh.clone()),
        Transform::from_scale(Vec3::ZERO),
        NoFrustumCulling,
        RenderLayers::from_layers(&[0, LAYER]),
    ));
    if let Some(skin) = skin {
        let entity = stand_in.id();
        stand_in.insert(SkinnedMesh {
            inverse_bindposes: skin.inverse_bindposes.clone(),
            joints: vec![entity; skin.joints.len()],
        });
    }
    stand_in.id()
}

fn spawn_one_stand_in<M: Material>(
    commands: &mut Commands,
    (mesh, skin): &Sample,
    material: Handle<M>,
) -> Entity {
    let mut stand_in = commands.spawn((
        StandIn,
        Mesh3d(mesh.clone()),
        MeshMaterial3d(material),
        Transform::from_scale(Vec3::ZERO),
        NoFrustumCulling,
        RenderLayers::from_layers(&[0, LAYER]),
    ));
    if let Some(skin) = skin {
        let entity = stand_in.id();
        stand_in.insert(SkinnedMesh {
            inverse_bindposes: skin.inverse_bindposes.clone(),
            joints: vec![entity; skin.joints.len()],
        });
    }
    stand_in.id()
}

fn spawn_pair_stand_ins(
    commands: &mut Commands,
    pairs: &[String],
    include_ui: bool,
    meshes: &mut Assets<Mesh>,
    bindposes: &mut Assets<SkinnedMeshInverseBindposes>,
    materials: &mut WarmMaterials,
) -> Vec<(String, Entity)> {
    let mut spawned = Vec::new();
    let mut shapes: HashMap<(String, String, String), Sample> = HashMap::new();
    let capsule_box = pairs
        .iter()
        .any(|pair| pair == "capsule")
        .then(|| meshes.add(crate::saber_capsule::unit_box()));
    let mut get_shape = |topo: &str, skinned: &str, attrs: &str| -> Option<Sample> {
        let key = (topo.to_string(), skinned.to_string(), attrs.to_string());
        if let Some(sample) = shapes.get(&key) {
            return Some(sample.clone());
        }
        let sample = made_shape(topo, skinned, attrs, meshes, bindposes)?;
        shapes.insert(key, sample.clone());
        Some(sample)
    };
    let mut odyssey_cache: HashMap<WarmupSpec, Handle<OdysseyMaterial>> = HashMap::new();
    let mut heat_haze_handle: Option<Handle<HeatHazeMaterial>> = None;
    let mut rain_handle: Option<Handle<RainMaterial>> = None;
    let mut runoff_handles: HashMap<bool, Handle<RunoffMaterial>> = HashMap::new();

    for pair in pairs {
        let words: Vec<&str> = pair.split_whitespace().collect();
        match words.as_slice() {
            ["odyssey", ..] => {
                let Some((spec, [topo, skinned, attrs])) = parse_odyssey_pair(pair) else {
                    continue;
                };
                let Some(sample) = get_shape(topo, skinned, attrs) else {
                    continue;
                };
                let handle = odyssey_cache
                    .entry(spec)
                    .or_insert_with(|| {
                        materials
                            .odyssey
                            .add(OdysseyMaterial::warmup_stand_in(spec))
                    })
                    .clone();
                spawned.push((pair.clone(), spawn_one_stand_in(commands, &sample, handle)));
            }
            ["heat_haze", topo, skinned, attrs] => {
                let (Some(hazes), Some(sample)) = (
                    materials.heat_haze.as_mut(),
                    get_shape(topo, skinned, attrs),
                ) else {
                    continue;
                };
                let handle = heat_haze_handle
                    .get_or_insert_with(|| hazes.add(HeatHazeMaterial::new(None)))
                    .clone();
                spawned.push((pair.clone(), spawn_one_stand_in(commands, &sample, handle)));
            }
            ["rain", topo, skinned, attrs] => {
                let (Some(rain), Some(sample)) =
                    (materials.rain.as_mut(), get_shape(topo, skinned, attrs))
                else {
                    continue;
                };
                let handle = rain_handle
                    .get_or_insert_with(|| rain.add(RainMaterial::stand_in()))
                    .clone();
                spawned.push((pair.clone(), spawn_one_stand_in(commands, &sample, handle)));
            }
            [kind @ ("runoff" | "sheet"), topo, skinned, attrs] => {
                let (Some(runoff), Some(sample)) =
                    (materials.runoff.as_mut(), get_shape(topo, skinned, attrs))
                else {
                    continue;
                };
                let sheet = *kind == "sheet";
                let handle = runoff_handles
                    .entry(sheet)
                    .or_insert_with(|| runoff.add(RunoffMaterial::stand_in(sheet)))
                    .clone();
                spawned.push((pair.clone(), spawn_one_stand_in(commands, &sample, handle)));
            }
            ["capsule"] => {
                if let Some(mesh) = &capsule_box {
                    for part in crate::saber_capsule::Part::ALL {
                        let handle = materials
                            .capsule
                            .add(crate::saber_capsule::CapsuleMaterial {
                                capsule: crate::saber_capsule::Capsule {
                                    part: part as u32,
                                    ..Default::default()
                                },
                                ..Default::default()
                            });
                        spawned.push((
                            pair.clone(),
                            spawn_one_stand_in(commands, &(mesh.clone(), None), handle),
                        ));
                    }
                }
            }
            [kind, rest @ ..] => {
                let registered = materials.stand_ins.as_deref().and_then(|stand_ins| {
                    stand_ins
                        .0
                        .iter()
                        .find(|(name, words, _)| name == kind && rest.len() == words + 3)
                });
                let Some(&(_, count, maker)) = registered else {
                    continue;
                };
                let (own, shape) = rest.split_at(count);
                let [topo, skinned, attrs] = shape else {
                    continue;
                };
                let Some(sample) = get_shape(topo, skinned, attrs) else {
                    continue;
                };
                let entity = spawn_bare_stand_in(commands, &sample);
                let own: Vec<String> = own.iter().map(|word| (*word).to_owned()).collect();
                commands.queue(move |world: &mut World| {
                    let words: Vec<&str> = own.iter().map(String::as_str).collect();
                    maker(&words, entity, world);
                });
                spawned.push((pair.clone(), entity));
            }
            [] => {}
        }
    }

    if include_ui && let Some(ui) = materials.ui.as_mut() {
        let screens = [false, true].map(|additive| {
            ui.add(UiMaterial {
                params: UiParams::default(),
                texture: None,
                additive,
            })
        });
        let quad = (meshes.add(screens_mesh()), None);
        let layer = RenderLayers::layer(kjk_game::ui_view::LAYER);
        for mat in screens {
            let entity = spawn_one_stand_in(commands, &quad, mat);
            commands.entity(entity).insert(layer.clone());
            spawned.push((String::new(), entity));
        }
    }
    spawned
}

type OdysseyData = (
    &'static Mesh3d,
    &'static MeshMaterial3d<OdysseyMaterial>,
    Option<&'static RenderLayers>,
);
type OdysseyEntity<'w, 's, F> = Query<'w, 's, OdysseyData, F>;

/// The meshes that distort the picture behind them, such as a fire's air.
type HazeEntity<'w, 's, F = ()> = Query<
    'w,
    's,
    (Entity, MeshData),
    (
        With<MeshMaterial3d<HeatHazeMaterial>>,
        Without<StandIn>,
        Without<DormantCell>,
        F,
    ),
>;

fn haze_pairs<'a>(
    read: (&Assets<Mesh>, &Shapes),
    hazy: impl Iterator<Item = (&'a Mesh3d, Option<&'a RenderLayers>)>,
) -> Vec<String> {
    let scene = RenderLayers::default();
    let mut pairs = Vec::new();
    for (mesh, _) in
        hazy.filter(|(_, layers)| layers.is_none_or(|layers| layers.intersects(&scene)))
    {
        if let Some((shape, _)) = shape_line(read, &mesh.0) {
            add_missing(&mut pairs, vec![format!("heat_haze {shape}")]);
        }
    }
    pairs
}

/// The falling rain's and the runoff's meshes (its sheets' too), which a weather
/// area spawns before its warm-up (`atmosphere::spawn_atmosphere`,
/// `rain_runoff::spawn_runoff`).
type RainEntity<'w, 's> = Query<
    'w,
    's,
    (MeshData, Option<&'static MeshMaterial3d<RunoffMaterial>>),
    (
        Or<(
            With<MeshMaterial3d<RainMaterial>>,
            With<MeshMaterial3d<RunoffMaterial>>,
        )>,
        Without<StandIn>,
    ),
>;

/// The pair lines of the rain's materials (`RainEntity`): `rain`, `runoff`
/// or `sheet` (`RunoffMaterial::sheet`), then the mesh's shape.
fn rain_pairs(
    read: (&Assets<Mesh>, &Shapes),
    runoff_assets: Option<&Assets<RunoffMaterial>>,
    rainy: &RainEntity,
) -> Vec<String> {
    let scene = RenderLayers::default();
    let mut out = Vec::new();
    for ((mesh, layers), runoff) in rainy {
        if layers.is_some_and(|layers| !layers.intersects(&scene)) {
            continue;
        }
        let kind = match runoff {
            None => "rain",
            Some(runoff) => {
                let sheet = runoff_assets
                    .and_then(|assets| assets.get(&runoff.0))
                    .is_some_and(RunoffMaterial::is_sheet);
                if sheet { "sheet" } else { "runoff" }
            }
        };
        if let Some((shape, _)) = shape_line(read, &mesh.0) {
            let line = format!("{kind} {shape}");
            if !out.contains(&line) {
                out.push(line);
            }
        }
    }
    out
}

/// The shape of a rigid part of a character, such as a weapon.
const RIGID_CHARACTER_SHAPE: &str = "triangles rigid position,normal,uv0,uv1,colour";

/// The shape of a character's skinned body or head.
const SKINNED_SHAPE: &str = "triangles skinned position,normal,uv0,uv1,colour,weights,joints";

/// How the area lights its creatures, read from the material of one of its
/// creatures' opaque skinned meshes. It is that material's spec with every
/// flag that belongs to the one mesh cleared: its surface, culling, cut,
/// alpha test, texture maps and tint. What is left is what the area sets
/// for every creature in it: the area's lights, its shadows and its weather.
#[derive(Clone, Copy)]
struct CreatureLight(WarmupSpec);

impl CreatureLight {
    /// The area's lighting of creatures, from `spec`, the spec of a skinned
    /// mesh. `None` when the mesh is not a plain opaque one, such as a
    /// motion proxy, a wound cap, a glowing shell or a mesh close to the
    /// camera that is cut away (`near_cut`).
    fn of(spec: WarmupSpec) -> Option<CreatureLight> {
        let plain = spec.surface.is_opaque()
            && !(spec.motion_only
                || spec.wound_cap
                || spec.particles
                || spec.plain_unlit
                || spec.room_unlit
                || spec.room
                || spec.unlit
                || spec.has_lightmap
                || spec.on_top
                || spec.water
                || spec.near_cut);
        plain.then_some(CreatureLight(WarmupSpec {
            surface: Surface::Opaque,
            culled: true,
            sided: false,
            listed_quads: false,
            cut: false,
            glowing: false,
            ocean_shore: false,
            alpha_test: false,
            has_dir_lightmap: false,
            has_pbr_rm: false,
            maps: false,
            emissive_map: false,
            height_map: false,
            packed_height: false,
            paint_coat: false,
            wet: false,
            slot_tint: false,
            ground: false,
            sand_relief: false,
            sand_wind: false,
            hide: false,
            rock_wall: false,
            own_surface: false,
            bark: false,
            ..spec
        }))
    }
}

/// The pairs a creature made later in an area most likely needs, with the
/// area's lighting of creatures. A creature's body and head are skinned
/// meshes. The alpha of a mesh's texture makes it opaque, blended opaque
/// (a head with eyelashes, such as Mira's in TSL) or cut out (a Wookiee's
/// fur, such as Hanharr's). Each of the three is drawn culled, and drawn
/// from both sides once a blade cuts it (`sliced_body`). A blended opaque
/// mesh also has a motion proxy (`motion_proxy`), which has a cut.
///
/// The area's own creatures warm the pairs they use. These pairs cover a
/// creature that a conversation or a script makes later with a surface no
/// creature in the area has yet.
fn creature_basis(CreatureLight(plain): CreatureLight) -> impl Iterator<Item = String> {
    [Surface::Opaque, Surface::OpaqueAlpha, Surface::Cutout]
        .into_iter()
        .flat_map(|surface| [true, false].map(|culled| (surface, culled)))
        .flat_map(move |(surface, culled)| {
            let own = WarmupSpec {
                surface,
                culled,
                alpha_test: crate::material::surface_tests_alpha(surface),
                cut: surface == Surface::Cutout,
                ..plain
            };
            let proxy = (surface == Surface::OpaqueAlpha).then(|| own.motion_proxy(true));
            std::iter::once(own).chain(proxy)
        })
        .map(|spec| format_odyssey_pair(spec, SKINNED_SHAPE))
}

/// The pairs a mesh of `shape` draws with `material`: the material's own,
/// and its motion proxy's when it has one (`motion_proxy`).
pub(crate) fn own_lines(material: &OdysseyMaterial, shape: &str) -> Vec<String> {
    let (spec, proxy) = own_specs(material);
    std::iter::once(spec)
        .chain(proxy)
        .map(|spec| format_odyssey_pair(spec, shape))
        .collect()
}

/// The specs of `own_lines`.
fn own_specs(material: &OdysseyMaterial) -> (WarmupSpec, Option<WarmupSpec>) {
    let spec = material.warmup_spec();
    let proxy = material
        .wants_proxy()
        .then(|| spec.motion_proxy(material.has_discard_zero_alpha()));
    (spec, proxy)
}

/// The pairs the meshes given draw with, and those they may draw with
/// later. The second set holds the first kind alone, with the pair of a
/// lightsaber's blade, which the player may light at once.
fn collect_pairs<'a>(
    read: (&Assets<Mesh>, &Shapes),
    odyssey_assets: &Assets<OdysseyMaterial>,
    over: &[OverCharacters],
    odyssey: impl Iterator<
        Item = (
            &'a Mesh3d,
            &'a MeshMaterial3d<OdysseyMaterial>,
            Option<&'a RenderLayers>,
        ),
    >,
    marked: impl Iterator<Item = (&'a Mesh3d, &'a WarmupMesh, Option<&'a RenderLayers>)>,
) -> (Vec<String>, HashSet<String>) {
    let scene = RenderLayers::default();
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    let mut shown = HashSet::new();
    let mut push = |pair: String| {
        if seen.insert(pair.clone()) {
            out.push(pair);
        }
    };
    let mut has_skinned = false;
    let mut creature_light = None;
    // Most meshes of a scene draw the same pairs as a mesh before them.
    let mut known = HashSet::new();
    for (mesh, mat_handle, layers) in odyssey {
        if layers.is_some_and(|layers| !layers.intersects(&scene)) {
            continue;
        }
        let Some(mat) = odyssey_assets.get(&mat_handle.0) else {
            continue;
        };
        let (spec, proxy) = own_specs(mat);
        if !known.insert((shape_of(read.0, read.1, &mesh.0), spec, proxy)) {
            continue;
        }
        let Some((shape, skinned)) = shape_line(read, &mesh.0) else {
            continue;
        };
        for line in own_lines(mat, &shape) {
            shown.insert(line.clone());
            push(line);
        }
        if spec.culled
            && !spec.motion_only
            && !spec.wound_cap
            && skinned
            && matches!(
                spec.surface,
                Surface::Opaque | Surface::OpaqueEnvMasked | Surface::Cutout
            )
        {
            push(format_odyssey_pair(
                WarmupSpec {
                    culled: false,
                    ..spec
                },
                &shape,
            ));
        }
        // Combat effects on characters (corpse/stealth alpha fade, Force/shield
        // glow shells, saber/blaster body marks, and Force-wave heat haze)
        // otherwise compile their first pipeline mid-fight.
        if skinned {
            has_skinned = true;
            creature_light = creature_light.or_else(|| CreatureLight::of(spec));
            if matches!(
                canonical_surface(spec.surface),
                Surface::Opaque | Surface::OpaqueAlpha
            ) && !spec.motion_only
                && !spec.particles
                && !spec.water
                && !spec.plain_unlit
            {
                let fade = WarmupSpec {
                    surface: Surface::Blend,
                    cut: false,
                    alpha_test: false,
                    room_unlit: false,
                    has_lightmap: false,
                    has_dir_lightmap: false,
                    ..spec
                };
                push(format_odyssey_pair(fade, &shape));
                push(format_odyssey_pair(fade, RIGID_CHARACTER_SHAPE));
            }
            for pair in over.iter().flat_map(|over| (over.mesh)(&shape)) {
                push(pair);
            }
        }
    }
    if has_skinned {
        for pair in over
            .iter()
            .flat_map(|over| (over.any)(RIGID_CHARACTER_SHAPE))
        {
            push(pair);
        }
        push(format!("heat_haze {RIGID_CHARACTER_SHAPE}"));
    }
    if let Some(light) = creature_light {
        for pair in creature_basis(light) {
            push(pair);
        }
    }
    for (mesh, kinds, layers) in marked {
        if layers.is_some_and(|layers| !layers.intersects(&scene)) {
            continue;
        }
        if let Some((shape, _)) = shape_line(read, &mesh.0) {
            for kind in kinds.0 {
                shown.insert(format!("{kind} {shape}"));
                push(format!("{kind} {shape}"));
            }
        }
    }
    // A blade drawn as a capsule (`saber_capsule`) may light in any scene.
    if crate::saber_capsule::enabled() {
        shown.insert("capsule".into());
        push("capsule".into());
    }
    // Any enemy may be cut mid-fight.
    for pair in DISMEMBER_PAIRS {
        push(pair.into());
    }
    for pair in CLOTH_PAIRS {
        push(pair.into());
    }
    (out, shown)
}

/// A system takes at most 16 parameters, so `start` reads these as one.
type StartState<'w> = (
    Option<Res<'w, WarmupModule>>,
    Option<Res<'w, kjk_game::scene::ActiveScenes>>,
    Res<'w, PipelineWatch>,
    ResMut<'w, HeldStandIns>,
);

/// Spawns stand-ins only for the exact `(MaterialSpec, MeshLayout)` pairs the
/// spawned scene uses (or skips in 0 ms when already warm in `WarmedSet`).
#[allow(clippy::too_many_arguments)]
pub(crate) fn start(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut bindposes: ResMut<Assets<SkinnedMeshInverseBindposes>>,
    mut materials: WarmMaterials,
    odyssey: OdysseyEntity<(Without<StandIn>, Without<DormantCell>)>,
    marked: Query<MarkedData, (Without<StandIn>, Without<DormantCell>)>,
    over: Option<Res<OverCharactersList>>,
    (rainy, hazy): (RainEntity, HazeEntity),
    previous: Option<ResMut<Warmup>>,
    mut queue: Option<ResMut<PrewarmQueue>>,
    compiled: Option<Res<Compiled>>,
    shapes: Option<Res<Shapes>>,
    features: kjk_game::scene_camera::SceneCameraFeatures,
    warmed: Res<WarmedSet>,
    (module, scenes, watch, mut drawing): StartState,
) {
    let (Some(compiled), Some(shapes)) = (compiled, shapes) else {
        return;
    };
    let camera_key = features.pipeline_key();
    let known = warmed.of(camera_key);
    let is_warm = |pair: &String| known.is_some_and(|known| known.lines.contains(pair));
    let read = (&*meshes, &*shapes);
    let (mut pairs, mut shown) = collect_pairs(
        read,
        &materials.odyssey,
        over.as_deref().map_or(&[][..], |over| &over.0),
        odyssey.iter(),
        marked.iter(),
    );
    let mut air = rain_pairs(read, materials.runoff.as_deref(), &rainy);
    air.extend(haze_pairs(read, hazy.iter().map(|(_, mesh)| mesh)));
    shown.extend(air.iter().cloned());
    add_missing(&mut pairs, air);
    let scene_module = module.as_deref().and_then(|m| m.0.as_deref());
    if let Some(module) = scene_module {
        remember_pairs(module, &pairs);
        // Without a warm-up (below), `extend` would not add what comes later.
        let watched = !(known.is_some_and(|known| known.scene) && shown.iter().all(is_warm));
        remember_shown(module, &shown, watched);
        if let Some(scene) = scenes.as_deref().and_then(|scenes| scenes.primary()) {
            remember_light(
                (module, camera_key.enhanced, scene.lightmaps),
                AreaLight {
                    fitted: kjk_game::light_mode::wanted_in_mode(scene.lighting_mode),
                    baked: scene.baked,
                    untraced: scene.bake_untraced(),
                    sun_stencil: scene.sky.stencil().is_some(),
                    cloud_shade: scene.sky.cloud_shade(),
                },
            );
        }
    }
    // A creature made in play, in this area or any other, may be made here.
    add_missing(&mut pairs, made_pairs());

    let mut previous = previous;
    // The stand-ins the background lane already draws a shown pair with.
    let mut taken: Vec<(String, Entity)> = Vec::new();
    if SHOWN_PAIRS_FIRST {
        let (now, later): (Vec<String>, Vec<String>) =
            pairs.into_iter().partition(|pair| shown.contains(pair));
        pairs = now;
        drawing.for_camera(&mut commands, &watch, camera_key);
        taken = drawing.take(&mut commands, &watch, |pair| shown.contains(pair));
        let later: Vec<String> = later.into_iter().filter(|pair| !is_warm(pair)).collect();
        if let Some(prewarm) = previous
            .as_deref_mut()
            .filter(|prewarm| !prewarm.scene && prewarm.camera_key == camera_key)
        {
            let (kept, unshown): (Vec<_>, Vec<_>) = std::mem::take(&mut prewarm.stand_ins)
                .into_iter()
                .partition(|(pair, _)| pair.is_empty() || shown.contains(pair));
            prewarm.stand_ins = kept;
            prewarm.lines.retain(|pair| shown.contains(pair));
            if let Some(queue) = queue.as_deref_mut() {
                queue.0.retain(|pair| shown.contains(pair));
            }
            // The pre-warm took these to be shown, in this area or in the
            // one it was for.
            let (adopted, unused): (Vec<_>, Vec<_>) = unshown
                .into_iter()
                .partition(|(pair, _)| later.contains(pair) && !drawing.settled_or_drawn(pair));
            for (_, entity) in unused {
                commands.entity(entity).try_despawn();
            }
            drawing.hold(&mut commands, adopted, true, &watch);
        }
        info!(
            target: "pipelines",
            shown = pairs.len(),
            later = later.len(),
            "the loading screen waits for the pairs shown, and the others go in the background"
        );
        drawing.draw(&mut commands, &later, true, &watch, |commands, pairs| {
            spawn_pair_stand_ins(
                commands,
                pairs,
                false,
                &mut meshes,
                &mut bindposes,
                &mut materials,
            )
        });
    }
    if let Some(mut prev) = previous {
        let opt = session::load_pace_opt_enabled();
        if !prev.scene && prev.camera_key == camera_key {
            let same_module = (prev.module.as_deref().zip(scene_module))
                .is_some_and(|(prewarmed, scene)| prewarmed.eq_ignore_ascii_case(scene));
            if opt && !same_module {
                drop_unused_pairs(&pairs, &mut prev, queue.as_deref_mut());
            }
            for (pair, entity) in taken.drain(..) {
                if !prev.lines.contains(&pair) {
                    prev.lines.push(pair.clone());
                }
                prev.stand_ins.push((pair, entity));
            }
            // An install's pre-warm (`prewarm_install`) leaves out the pairs
            // this run has already drawn with the same camera, so those
            // count as drawn and need no stand-ins.
            let missing: Vec<String> = pairs
                .iter()
                .filter(|pair| !prev.lines.contains(*pair) && !is_warm(pair))
                .cloned()
                .collect();
            if missing.is_empty() || opt {
                if missing.is_empty() {
                    if queue.is_some_and(|queue| queue.0.is_empty()) {
                        commands.remove_resource::<PrewarmQueue>();
                    }
                } else {
                    // Queue any missing pairs onto PrewarmQueue when one is
                    // already pacing Metal compilation, or spawn them now
                    // if prewarm already drained.
                    if let Some(mut queued) = queue {
                        queued.0.extend(missing.iter().cloned());
                    } else {
                        let spawned = spawn_pair_stand_ins(
                            &mut commands,
                            &missing,
                            false,
                            &mut meshes,
                            &mut bindposes,
                            &mut materials,
                        );
                        prev.stand_ins.extend(spawned);
                    }
                    prev.lines.extend(missing);
                }
                prev.scene = true;
                prev.phase = "pipeline warm-up";
                prev.frame = compiled.frames();
                return;
            }
        }
        for &(_, entity) in &prev.stand_ins {
            commands.entity(entity).try_despawn();
        }
        commands.remove_resource::<PrewarmQueue>();
    }

    if let Some(known) = known
        && pairs.iter().all(is_warm)
    {
        for (_, entity) in taken {
            commands.entity(entity).try_despawn();
        }
        if known.scene {
            compiled.note_warmed(true);
            kjk_game::launch_times::record("pipeline warm-up", 0.0);
            kjk_game::launch_times::mark("pipelines warmed");
            info!(
                target: "pipelines",
                "pipeline warm-up: 0 new pairs (already warm)"
            );
            return;
        }
        // `prewarm` already compiled the mesh pairs; briefly wait for any
        // scene-level pipelines such as `shadow_tiles` before going `WARM`.
        commands.insert_resource(Warmup::begin(
            &compiled,
            Vec::new(),
            "pipeline warm-up",
            true,
            camera_key,
            Vec::new(),
        ));
        commands.insert_resource(WarmingUp);
        return;
    }

    let to_warm: Vec<String> = pairs.into_iter().filter(|pair| !is_warm(pair)).collect();
    let include_ui = known.is_none();
    let new: Vec<String> = to_warm
        .iter()
        .filter(|&pair| !taken.iter().any(|(held, _)| held == pair))
        .cloned()
        .collect();
    let mut spawned = spawn_pair_stand_ins(
        &mut commands,
        &new,
        include_ui,
        &mut meshes,
        &mut bindposes,
        &mut materials,
    );
    spawned.append(&mut taken);
    commands.insert_resource(Warmup::begin(
        &compiled,
        spawned,
        "pipeline warm-up",
        true,
        camera_key,
        to_warm,
    ));
    commands.insert_resource(WarmingUp);
}

/// Takes the pairs that `pairs` does not use out of a running pre-warm's
/// queue, and out of the pairs it will count as warm. The pre-warm was for
/// another module, and without this the loading screen would also wait for
/// that module's pairs.
fn drop_unused_pairs(pairs: &[String], prewarm: &mut Warmup, queue: Option<&mut PrewarmQueue>) {
    let Some(queue) = queue else {
        return;
    };
    let used: HashSet<&String> = pairs.iter().collect();
    let (kept, dropped): (Vec<String>, Vec<String>) = std::mem::take(&mut queue.0)
        .into_iter()
        .partition(|pair| used.contains(pair));
    queue.0 = kept;
    let dropped: HashSet<String> = dropped.into_iter().collect();
    prewarm.lines.retain(|line| !dropped.contains(line));
}

/// The stand-ins go once the render world has drawn them and gone quiet.
/// With `KJK_LOAD_PACE_OPT` on (the default), that is 2 frames after they
/// were spawned, once a frame compiled nothing and left nothing waiting.
/// With it off, it is 4 frames after, once 2 such frames have passed. A
/// material or shader that is not ready yet holds its pipeline back a frame
/// or more, and the render world counts that pipeline as waiting.
fn finish(
    mut commands: Commands,
    warmup: Res<Warmup>,
    compiled: Res<Compiled>,
    (windows, cameras): (
        Query<&Window, With<bevy::window::PrimaryWindow>>,
        Query<&Camera>,
    ),
    mut warmed: ResMut<WarmedSet>,
    queue: Option<Res<PrewarmQueue>>,
    disk_cache: Option<Res<kjk_game::pipeline_disk_cache::SharedPipelineCache>>,
) {
    if queue.is_some() {
        return;
    }
    if windows
        .iter()
        .any(|w| w.physical_width() == 0 || w.physical_height() == 0)
    {
        return;
    }
    if !warmup.scene
        && warmup
            .stand_ins
            .iter()
            .any(|&(_, entity)| cameras.get(entity).is_ok_and(|camera| !camera.is_active))
    {
        return;
    }
    let frames = compiled.frames();
    // `watch` counts a frame as quiet only when nothing waits, so a quiet
    // frame needs no separate check of `waiting`.
    let (settle_frames, quiet_frames) = if session::load_pace_opt_enabled() {
        (2, 1)
    } else {
        (4, 2)
    };
    let ready = frames >= warmup.frame + settle_frames && compiled.quiet_frames() >= quiet_frames;
    if !ready {
        return;
    }
    let known = warmed.of_mut(Some(warmup.camera_key));
    known.lines.extend(warmup.lines.iter().cloned());
    // A pre-warm draws mesh pairs alone. A scene that uses them may still
    // need pipelines of its own (`shadow_tiles`), so the scene's warm-up
    // waits for those after a pre-warm (`start`).
    known.scene = warmup.scene;
    for &(_, entity) in &warmup.stand_ins {
        commands.entity(entity).try_despawn();
    }
    commands.remove_resource::<Warmup>();
    commands.remove_resource::<WarmingUp>();
    compiled.note_warmed(warmup.scene);
    if let Some(cache) = disk_cache.as_deref() {
        cache.save_async();
    }
    kjk_game::launch_times::record(
        warmup.phase,
        warmup.started.elapsed().as_secs_f64() * 1000.0,
    );
    if warmup.scene {
        kjk_game::launch_times::mark("pipelines warmed");
    }
    info!(
        target: "pipelines",
        "{}: {} pipelines in {} ms ({} stand-ins)",
        warmup.phase,
        compiled.ready() - warmup.ready,
        warmup.started.elapsed().as_millis(),
        warmup.stand_ins.len()
    );
}

/// The vertex attributes a remembered layout can name: those the scene's
/// meshes are made of. A rendering system in a crate of its own names its
/// own (`SystemCrate::vertex_attributes`).
pub(crate) const ATTRIBUTES: [(&str, MeshVertexAttribute); 12] = [
    ("position", Mesh::ATTRIBUTE_POSITION),
    ("normal", Mesh::ATTRIBUTE_NORMAL),
    ("uv0", Mesh::ATTRIBUTE_UV_0),
    ("uv1", Mesh::ATTRIBUTE_UV_1),
    ("colour", Mesh::ATTRIBUTE_COLOR),
    ("joints", Mesh::ATTRIBUTE_JOINT_INDEX),
    ("weights", Mesh::ATTRIBUTE_JOINT_WEIGHT),
    ("dangly", kjk_game::dangly::SLOT),
    ("wind_reach", kjk_game::cloth_wind::REACH_ATTRIBUTE),
    ("wind_tilt", kjk_game::cloth_wind::TILT_ATTRIBUTE),
    ("moving", kjk_game::moving_parts::PART),
    ("limb", kjk_game::limb_sway::LIMB),
];

/// The word after a layout's attributes that says the mesh is packed
/// (`spawn::packed`).
const PACKED: &str = "packed";

const TOPOLOGIES: [(&str, PrimitiveTopology); 5] = [
    ("triangles", PrimitiveTopology::TriangleList),
    ("strip", PrimitiveTopology::TriangleStrip),
    ("lines", PrimitiveTopology::LineList),
    ("line-strip", PrimitiveTopology::LineStrip),
    ("points", PrimitiveTopology::PointList),
];

const PAIRS: &str = "warmup/pairs";

fn pairs_key(module: &str) -> store::Key {
    let normalized = module.to_ascii_lowercase();
    store::Key::of("warmup-pairs-v16", &[normalized.as_bytes()])
}

/// The key of the note of how `module` was lit. Each Lighting setting has a
/// note of its own, as it decides whether an area shows its bake.
/// `lightmaps` says whether the area loads with Enhanced Lightmaps.
fn light_key(module: &str, enhanced: bool, lightmaps: bool) -> store::Key {
    let setting = format!(
        "{enhanced} {lightmaps} {:?}",
        kjk_game::light_mode::variable()
    );
    let module = module.to_ascii_lowercase();
    store::Key::of("warmup-light-v4", &[module.as_bytes(), setting.as_bytes()])
}

fn remember_light((module, enhanced, lightmaps): (&str, bool, bool), light: AreaLight) {
    let Some(store) = store::Store::open() else {
        return;
    };
    let key = light_key(module, enhanced, lightmaps);
    let AreaLight {
        fitted,
        baked,
        untraced,
        sun_stencil,
        cloud_shade,
    } = light;
    let note = [fitted, baked, untraced, sun_stencil, cloud_shade].map(u8::from);
    if store.get(PAIRS, &key).as_deref() != Some(&note[..]) {
        let _ = store.put(PAIRS, &key, &note);
    }
}

/// How `module` will likely be lit: as it was the last time. On a first
/// visit it is taken to be baked when the lighting download has its area,
/// unless `KJK_FITTED_LIGHTS` decides.
fn expected_light(module: &str, enhanced: bool) -> AreaLight {
    use kjk_game::{light_mode, lighting_bakes};
    let lightmaps = lighting_bakes::next_area();
    let key = light_key(module, enhanced, lightmaps);
    let note = store::Store::open().and_then(|store| store.get(PAIRS, &key));
    match note.as_deref() {
        Some(
            &[
                fitted @ (0 | 1),
                baked @ (0 | 1),
                untraced @ (0 | 1),
                sun_stencil @ (0 | 1),
                cloud_shade @ (0 | 1),
            ],
        ) => AreaLight {
            fitted: fitted == 1,
            baked: baked == 1,
            untraced: untraced == 1,
            sun_stencil: sun_stencil == 1,
            cloud_shade: cloud_shade == 1,
        },
        _ => {
            let baked = light_mode::baked_area(lightmaps, lighting_bakes::may_bake(module));
            AreaLight {
                fitted: light_mode::wanted_in(baked),
                baked,
                untraced: baked,
                sun_stencil: false,
                cloud_shade: false,
            }
        }
    }
}

fn shown_key(module: &str) -> store::Key {
    let normalized = module.to_ascii_lowercase();
    store::Key::of("warmup-shown-v1", &[normalized.as_bytes()])
}

/// Notes which pairs `module` showed behind its loading screen, for
/// `part_shown`. With `anew`, they replace those of the last visit.
fn remember_shown(module: &str, shown: &HashSet<String>, anew: bool) {
    if !SHOWN_PAIRS_FIRST {
        return;
    }
    let shown = shown.iter().filter(|line| !is_cut_at_doorway(line));
    let mut shown: Vec<String> = shown.cloned().collect();
    let key = shown_key(module);
    if !anew {
        remember(&key, &shown);
        return;
    }
    shown.sort_unstable();
    if let Some(store) = store::Store::open()
        && remembered(&store, &key) != shown
    {
        let _ = store.put(PAIRS, &key, shown.join("\n").as_bytes());
    }
}

/// Parts the pairs that a pre-warm for `module` draws into those the
/// loading screen will wait for and those it will not. On a first visit
/// nothing tells them apart, and only the pairs of creatures made in play
/// (`made`) are taken to be the latter.
fn part_shown(
    module: Option<&str>,
    mut pairs: Vec<String>,
    made: Vec<String>,
) -> (Vec<String>, Vec<String>) {
    let shown = module
        .filter(|_| SHOWN_PAIRS_FIRST)
        .and_then(|module| Some(remembered(&store::Store::open()?, &shown_key(module))))
        .unwrap_or_else(Vec::new);
    if shown.is_empty() && SHOWN_PAIRS_FIRST {
        let later = made.into_iter().filter(|pair| !pairs.contains(pair));
        let later = later.collect();
        return (pairs, later);
    }
    add_missing(&mut pairs, made);
    if !SHOWN_PAIRS_FIRST {
        return (pairs, Vec::new());
    }
    pairs.into_iter().partition(|pair| shown.contains(pair))
}

/// Dismemberment pipelines warmed on every scene, so that they are most often
/// compiled before the first cut.
/// A body cut in two is drawn from both sides (`sliced_body`). A blended
/// one (`opaque_alpha`) tests its alpha, as every blended opaque surface
/// does (`material::surface_tests_alpha`), and its motion proxy stands for
/// it in the prepass.
const DISMEMBER_PAIRS: [&str; 10] = [
    "odyssey opaque 0 0 0 0 0 1 0 0 0 0 0 0 1 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 triangles skinned position,normal,uv0,colour,weights,joints",
    "odyssey opaque 0 0 0 0 0 1 0 0 0 0 0 0 1 0 0 0 0 1 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 triangles skinned position,normal,uv0,colour,weights,joints",
    "odyssey opaque 0 0 0 0 0 1 0 0 0 0 0 0 1 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 triangles rigid position,normal,uv0,colour",
    "odyssey opaque 0 0 0 0 0 1 0 0 0 0 0 0 1 0 0 0 0 1 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 triangles rigid position,normal,uv0,colour",
    "odyssey opaque 0 0 0 0 0 0 0 0 0 0 0 0 1 0 0 0 0 1 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 triangles skinned position,normal,uv0,uv1,colour,weights,joints",
    "odyssey opaque_alpha 0 0 0 0 0 0 0 0 0 0 0 1 1 0 0 0 0 1 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 triangles skinned position,normal,uv0,uv1,colour,weights,joints",
    "odyssey opaque_alpha 0 0 0 1 1 0 0 0 0 0 0 1 1 0 0 0 0 1 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 triangles skinned position,normal,uv0,uv1,colour,weights,joints",
    "odyssey opaque 0 0 0 0 0 0 0 0 0 0 0 0 1 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 triangles rigid position,normal,uv0,uv1,colour",
    "odyssey opaque 0 0 0 0 0 0 0 0 0 0 0 0 1 0 0 0 0 1 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 triangles rigid position,normal,uv0,uv1,colour",
    "odyssey additive 0 0 0 0 0 0 0 1 0 0 0 0 1 1 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 1 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 triangles rigid position,normal,uv0,colour",
];

/// Skinned cloth pipelines (`CLOTH_SLOT=8`) warmed on every scene for robed
/// creatures that spawn after the loading screen.
const CLOTH_PAIRS: [&str; 2] = [
    "odyssey opaque 1 0 0 0 0 0 0 0 0 0 0 0 1 0 0 0 0 1 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 triangles skinned position,normal,uv0,uv1,colour,weights,joints,dangly",
    "odyssey opaque 0 0 0 0 0 0 0 0 0 0 0 0 1 0 0 0 0 1 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 triangles skinned position,normal,uv0,uv1,colour,weights,joints,dangly",
];

/// Small core set used on a completely cold store before any area pairs have
/// been learned. A blended opaque surface (`opaque_alpha`) and a cut-out one
/// test their alpha (`material::surface_tests_alpha`). A blended opaque
/// surface's own line has no cut, because only a prepass reads the cut and
/// its own pipelines have none. Its motion proxy's line has the cut.
const CORE_PAIRS: [&str; 23] = [
    "odyssey opaque 1 0 0 0 0 0 0 0 0 0 0 0 1 0 0 0 0 1 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 triangles rigid position,normal,uv0,uv1,colour",
    "odyssey opaque 1 0 0 0 0 0 0 0 0 0 1 0 1 0 1 0 0 1 0 0 0 0 0 0 0 0 0 0 1 1 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 triangles rigid position,normal,uv0,uv1,colour",
    "odyssey opaque 1 0 0 0 0 0 0 0 0 0 0 0 1 0 0 0 0 1 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 triangles skinned position,normal,uv0,uv1,colour,weights,joints",
    "odyssey opaque 0 0 0 0 0 0 0 0 0 0 0 0 1 0 0 0 0 1 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 triangles skinned position,normal,uv0,uv1,colour,weights,joints",
    "odyssey opaque 1 0 0 0 0 0 0 0 0 0 0 0 1 0 0 0 0 1 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 triangles skinned position,normal,uv0,uv1,colour,weights,joints,dangly",
    "odyssey opaque 0 0 0 0 0 0 0 0 0 0 0 0 1 0 0 0 0 1 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 triangles skinned position,normal,uv0,uv1,colour,weights,joints,dangly",
    "odyssey opaque 1 0 0 0 0 0 0 0 0 0 0 0 1 0 0 0 0 1 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 triangles rigid position,normal,uv0,uv1,colour,dangly",
    "odyssey opaque 0 0 0 0 0 1 0 0 0 0 0 0 1 0 0 0 0 1 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 triangles skinned position,normal,uv0,colour,weights,joints",
    "odyssey opaque 0 0 0 0 0 1 0 0 0 0 0 0 1 0 0 0 0 1 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 triangles rigid position,normal,uv0,colour",
    "odyssey opaque_alpha 1 0 0 0 0 0 0 0 0 0 0 1 1 0 0 0 0 1 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 triangles rigid position,normal,uv0,uv1,colour",
    "odyssey opaque_alpha 1 0 0 1 1 0 0 0 0 0 0 1 1 0 0 0 0 1 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 triangles rigid position,normal,uv0,uv1,colour",
    "odyssey opaque_alpha 1 0 0 0 0 0 0 0 0 0 0 1 1 0 0 0 0 1 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 triangles skinned position,normal,uv0,uv1,colour,weights,joints",
    "odyssey opaque_alpha 1 0 0 1 1 0 0 0 0 0 0 1 1 0 0 0 0 1 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 triangles skinned position,normal,uv0,uv1,colour,weights,joints",
    "odyssey opaque_alpha 0 0 0 0 0 0 0 0 0 0 0 1 1 0 0 0 0 1 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 triangles skinned position,normal,uv0,uv1,colour,weights,joints",
    "odyssey opaque_alpha 0 0 0 1 1 0 0 0 0 0 0 1 1 0 0 0 0 1 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 triangles skinned position,normal,uv0,uv1,colour,weights,joints",
    "odyssey cutout 1 0 0 1 0 0 0 0 0 0 0 1 1 0 0 0 0 1 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 triangles rigid position,normal,uv0,uv1,colour",
    "odyssey blend 0 0 0 0 0 0 0 0 0 0 0 0 1 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 triangles rigid position,normal,uv0,uv1,colour",
    "odyssey blend 1 0 0 0 0 0 0 0 0 0 0 0 1 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 triangles rigid position,normal,uv0,uv1,colour",
    "odyssey blend 0 1 0 0 0 0 0 0 0 0 0 0 1 1 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 triangles rigid position,normal,uv0,colour",
    "odyssey additive 0 1 0 0 0 0 0 0 0 0 0 0 1 1 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 triangles rigid position,normal,uv0,colour",
    "odyssey additive 0 0 0 0 0 0 0 1 0 0 0 0 1 1 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 1 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 triangles rigid position,normal,uv0,colour",
    "odyssey add_one 0 1 1 0 0 0 0 0 0 0 0 0 1 1 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 triangles rigid position,normal,uv0,uv1,colour",
    "odyssey modulate 0 1 1 0 0 0 0 0 0 0 0 0 1 1 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 triangles rigid position,normal,uv0,uv1,colour",
];

/// A triangle with the screens' vertex layout (`ui_view::run_mesh`).
fn screens_mesh() -> Mesh {
    Mesh::new(
        PrimitiveTopology::TriangleList,
        RenderAssetUsages::RENDER_WORLD,
    )
    .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, vec![[0.0f32; 3]; 3])
    .with_inserted_attribute(Mesh::ATTRIBUTE_UV_0, vec![[0.0f32; 2]; 3])
    .with_inserted_attribute(Mesh::ATTRIBUTE_COLOR, vec![[1.0f32; 4]; 3])
    .with_inserted_indices(Indices::U32(vec![0, 1, 2]))
}

/// The words a pair line gives `mesh`'s shape (`made_shape` reads them
/// back), and whether the mesh is drawn skinned. The mesh is skinned when it
/// has joint data, as Bevy tells it (`mesh_shapes`), whatever skin its
/// entity has.
pub(crate) fn shape_line(
    (meshes, shapes): (&Assets<Mesh>, &Shapes),
    mesh: &Handle<Mesh>,
) -> Option<(String, bool)> {
    let shape = shape_of(meshes, shapes, mesh)?;
    let (attributes, topology) = &shape;
    let topology = TOPOLOGIES.iter().find(|(_, known)| known == topology)?.0;
    let is_packed = attributes.iter().any(|(id, format)| {
        (ATTRIBUTES.iter()).any(|(_, known)| known.id == *id && known.format != *format)
    });
    let mut names = attributes
        .iter()
        .map(|(id, _)| {
            ATTRIBUTES
                .iter()
                .find(|(_, known)| known.id == *id)
                .map(|(name, _)| *name)
                .or_else(|| kjk_game::systems::vertex_attribute_name(*id))
        })
        .collect::<Option<Vec<_>>>()?;
    if is_packed {
        names.push(PACKED);
    }
    let skinned = jointed(&shape);
    let word = if skinned { "skinned" } else { "rigid" };
    Some((format!("{topology} {word} {}", names.join(",")), skinned))
}

/// The key of the pairs of every creature made in play, in any area of any
/// module (`show_when_compiled`). Every scene's warm-up and every pre-warm
/// draws them too, so a creature that a conversation, a script or an
/// encounter makes later finds its pipelines compiled.
fn made_pairs_key() -> store::Key {
    store::Key::of("warmup-made-pairs-v14", &[])
}

fn remembered_pairs(store: &store::Store, module: &str) -> Vec<String> {
    remembered(store, &pairs_key(module))
}

/// The pairs remembered under `key`.
fn remembered(store: &store::Store, key: &store::Key) -> Vec<String> {
    store
        .get(PAIRS, key)
        .and_then(|bytes| String::from_utf8(bytes).ok())
        .map(|text| {
            text.lines()
                .filter(|line| !line.is_empty())
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_else(Vec::new)
}

/// The pairs of the creatures made in play that the store remembers, for
/// every area.
fn made_pairs() -> Vec<String> {
    store::Store::open().map_or_else(Vec::new, |store| remembered(&store, &made_pairs_key()))
}

/// Adds to `pairs` each of `more` that it does not have yet.
fn add_missing(pairs: &mut Vec<String>, more: Vec<String>) {
    for pair in more {
        if !pairs.contains(&pair) {
            pairs.push(pair);
        }
    }
}

/// Adds `new` to the exact pairs remembered for `module` in the store.
fn remember_pairs(module: &str, new: &[String]) {
    remember(&pairs_key(module), new);
}

/// Whether the pair `line` is that of a mesh cut at a doorway into another
/// cell (`doorway_view`).
fn is_cut_at_doorway(line: &str) -> bool {
    parse_odyssey_pair(line).is_some_and(|(spec, _)| spec.doorway)
}

/// Adds `new` to the exact pairs remembered under `key` in the store. The
/// pairs of a doorway into another cell are not remembered. The loading
/// screen would compile them on each visit, also when no ship is there.
fn remember(key: &store::Key, new: &[String]) {
    let Some(store) = store::Store::open() else {
        return;
    };
    let mut lines = remembered(&store, key);
    let before = lines.len();
    for line in new {
        if !lines.contains(line) && !is_cut_at_doorway(line) {
            lines.push(line.clone());
        }
    }
    if lines.len() > before {
        let _ = store.put(PAIRS, key, lines.join("\n").as_bytes());
    }
}

/// The key of the note of how many of the creatures play may make in a
/// module (`Forecast`) have their pairs remembered for it, in the order of
/// `Forecast::templates`. The key names the module and its creature
/// templates, so that a mod that names other creatures in the module has
/// them foreseen again.
fn forecast_key(forecast: &Forecast) -> store::Key {
    let templates = forecast.templates.join(",");
    store::Key::of(
        "warmup-forecast-v14",
        &[forecast.module.as_bytes(), templates.as_bytes()],
    )
}

/// How many templates the note under `forecast_key` says were read: a
/// number written as text.
fn forecast_read(note: &[u8]) -> usize {
    std::str::from_utf8(note)
        .ok()
        .and_then(|count| count.trim().parse().ok())
        .unwrap_or(0)
}

/// Asks for the creatures that play may make in the module just entered
/// (`Forecast`) that earlier visits have not read. Each forecast set is
/// looked up once (`Forecast::checked`): the first area of a session,
/// every area entered later, a save loaded in place and a second session.
/// The reads start at the first template not read before
/// (`Forecast::start_at`). Each time the pairs of every creature read so
/// far are taken (`show_when_compiled`), the store notes how many
/// templates were read. A later visit goes on from there, and one after
/// all were read skips the reads. During play, a read may start only while
/// the gates of World Streaming's own work during play are open
/// (`PlayGates`), and never on macOS (`FORECASTS_IN_PLAY`).
fn forecast(mut forecast: ResMut<Forecast>, gates: PlayGates) {
    let in_play = FORECASTS_IN_PLAY && gates.open();
    if forecast.in_play != in_play {
        forecast.in_play = in_play;
    }
    if !forecast.checked {
        forecast.checked = true;
        let before = store::Store::open()
            .and_then(|store| store.get(PAIRS, &forecast_key(&forecast)))
            .map_or(0, |note| forecast_read(&note));
        forecast.start_at(before);
        forecast.noted = before;
        forecast.wanted = forecast.read() < forecast.templates.len();
        info!(
            target: "pipelines",
            module = %forecast.module,
            templates = forecast.templates.len(),
            read_before = before,
            wanted = forecast.wanted,
            "the creatures play may make in the module"
        );
        return;
    }
    if !forecast.wanted || !forecast.settled() || forecast.read() <= forecast.noted {
        return;
    }
    forecast.noted = forecast.read();
    if let Some(store) = store::Store::open() {
        let read = forecast.read().to_string();
        let _ = store.put(PAIRS, &forecast_key(&forecast), read.as_bytes());
    }
    if forecast.read() >= forecast.templates.len() {
        info!(
            target: "pipelines",
            module = %forecast.module,
            templates = forecast.templates.len(),
            foreseen = forecast.taken,
            "the pairs of the creatures play may make in the module are remembered"
        );
    }
}

/// Spawns stand-ins for the meshes added while a scene's warm-up is still in
/// progress. The loading screen waits for the pairs they show, but not for
/// those of a creature foreseen out of sight (`Foreseen`).
#[allow(clippy::too_many_arguments, clippy::type_complexity)]
fn extend(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut bindposes: ResMut<Assets<SkinnedMeshInverseBindposes>>,
    mut materials: WarmMaterials,
    shapes: Option<Res<Shapes>>,
    compiled: Option<Res<Compiled>>,
    mut warmup: ResMut<Warmup>,
    warmed: Res<WarmedSet>,
    (module, watch, mut drawing): (
        Option<Res<WarmupModule>>,
        Res<PipelineWatch>,
        ResMut<HeldStandIns>,
    ),
    (foreseen, children, hazy): (
        Query<Entity, With<Foreseen>>,
        Query<&Children>,
        HazeEntity<Or<(Added<Mesh3d>, Changed<MeshMaterial3d<HeatHazeMaterial>>)>>,
    ),
    odyssey: Query<
        (Entity, OdysseyData),
        (
            Without<StandIn>,
            Without<DormantCell>,
            Or<(Added<Mesh3d>, Changed<MeshMaterial3d<OdysseyMaterial>>)>,
        ),
    >,
    marked: Query<
        (Entity, MarkedData),
        (
            Without<StandIn>,
            Without<DormantCell>,
            Or<(Added<Mesh3d>, Changed<WarmupMesh>)>,
        ),
    >,
    over: Option<Res<OverCharactersList>>,
) {
    if !warmup.scene || (odyssey.is_empty() && marked.is_empty() && hazy.is_empty()) {
        return;
    }
    let (Some(shapes), Some(compiled)) = (shapes, compiled) else {
        return;
    };
    let hidden: HashSet<Entity> = foreseen
        .iter()
        .filter(|_| SHOWN_PAIRS_FIRST)
        .flat_map(|staging| children.iter_descendants(staging))
        .collect();
    let read = (&*meshes, &*shapes);
    let [seen, unseen] = [false, true].map(|unseen| {
        collect_pairs(
            read,
            &materials.odyssey,
            over.as_deref().map_or(&[][..], |over| &over.0),
            odyssey
                .iter()
                .filter(|(entity, _)| hidden.contains(entity) == unseen)
                .map(|(_, mesh)| mesh),
            marked
                .iter()
                .filter(|(entity, _)| hidden.contains(entity) == unseen)
                .map(|(_, mesh)| mesh),
        )
    });
    let ((mut pairs, mut shown), (unseen, _)) = (seen, unseen);
    let [haze, unseen_haze] = [false, true].map(|unseen| {
        let hazy = hazy
            .iter()
            .filter(|(entity, _)| hidden.contains(entity) == unseen);
        haze_pairs(read, hazy.map(|(_, mesh)| mesh))
    });
    shown.extend(haze.iter().cloned());
    for more in [haze, unseen, unseen_haze] {
        add_missing(&mut pairs, more);
    }
    let module = module.as_deref().and_then(|m| m.0.as_deref());
    if let Some(module) = module {
        remember_shown(module, &shown, false);
    }
    let known = warmed.of(warmup.camera_key);
    let added: Vec<String> = pairs
        .into_iter()
        .filter(|pair| {
            !warmup.lines.contains(pair) && known.is_none_or(|known| !known.lines.contains(pair))
        })
        .collect();
    if added.is_empty() {
        return;
    }
    if let Some(module) = module {
        remember_pairs(module, &added);
    }
    let (added, later): (Vec<String>, Vec<String>) = added
        .into_iter()
        .partition(|pair| !SHOWN_PAIRS_FIRST || shown.contains(pair));
    drawing.draw(&mut commands, &later, true, &watch, |commands, pairs| {
        spawn_pair_stand_ins(
            commands,
            pairs,
            false,
            &mut meshes,
            &mut bindposes,
            &mut materials,
        )
    });
    if added.is_empty() {
        return;
    }
    // A pair that was not shown when the warm-up began may be now.
    let taken = drawing.take(&mut commands, &watch, |pair| shown.contains(pair));
    let new: Vec<String> = added
        .iter()
        .filter(|&pair| !taken.iter().any(|(held, _)| held == pair))
        .cloned()
        .collect();
    let spawned = spawn_pair_stand_ins(
        &mut commands,
        &new,
        false,
        &mut meshes,
        &mut bindposes,
        &mut materials,
    );
    warmup.stand_ins.extend(taken);
    warmup.stand_ins.extend(spawned);
    warmup.lines.extend(added.iter().cloned());
    warmup.frame = compiled.frames();
}

/// Remembers exact pairs of meshes spawned after a scene's warm-up.
#[allow(clippy::too_many_arguments, clippy::type_complexity)]
fn learn(
    meshes: Res<Assets<Mesh>>,
    shapes: Res<Shapes>,
    odyssey_assets: Res<Assets<OdysseyMaterial>>,
    module: Option<Res<WarmupModule>>,
    odyssey: OdysseyEntity<(
        Without<StandIn>,
        Without<DormantCell>,
        Or<(Added<Mesh3d>, Changed<MeshMaterial3d<OdysseyMaterial>>)>,
    )>,
    marked: Query<
        MarkedData,
        (
            Without<StandIn>,
            Without<DormantCell>,
            Or<(Added<Mesh3d>, Changed<WarmupMesh>)>,
        ),
    >,
    over: Option<Res<OverCharactersList>>,
    mut known: Local<(Option<String>, HashSet<String>)>,
) {
    if odyssey.is_empty() && marked.is_empty() {
        return;
    }
    // The pairs remembered are each module's own, so a pair learned in one
    // module is learned again in the next.
    let module = module.as_deref().and_then(|m| m.0.as_deref());
    let (known_module, known) = &mut *known;
    if known_module.as_deref() != module {
        *known_module = module.map(str::to_string);
        known.clear();
    }
    let read = (&*meshes, &*shapes);
    let (pairs, _) = collect_pairs(
        read,
        &odyssey_assets,
        over.as_deref().map_or(&[][..], |over| &over.0),
        odyssey.iter(),
        marked.iter(),
    );
    let new: Vec<String> = pairs
        .into_iter()
        .filter(|pair| known.insert(pair.clone()))
        .collect();
    if !new.is_empty()
        && let Some(module) = module
    {
        remember_pairs(module, &new);
    }
}

/// How long a creature made in play waits out of sight at most for the
/// pipelines of its meshes (`ShowWhenCompiled`). A pipeline that the
/// driver has cached compiles in a few milliseconds, so a creature whose
/// pairs this run has not drawn yet still shows with its own materials. A
/// mesh whose pipelines take longer is then drawn with a substitute
/// (`substitute`) until they are compiled.
const GRACE: Duration = Duration::from_millis(150);

/// How long a creature spawned while its scene's warm-up runs waits at most
/// for that warm-up, which draws the pairs of its meshes too (`extend`).
/// The loading screen hides the scene meanwhile. It is the time after which
/// a compiling pipeline counts as stuck (`pipelines::STUCK_COMPILING`).
const SHOWN_AFTER: Duration = Duration::from_secs(30);

/// The stand-ins of the pairs that no loading screen waits for. While an
/// area loads, they are the pairs it does not show yet (`start`, `extend`,
/// `prewarm`). During play, they are the pairs of the creatures made in
/// play, of the materials drawn as substitutes and of the foreseen creatures
/// (`show_when_compiled`), and those of a hidden neighbouring cell
/// (`warm_dormant`). A pair is drawn here or by a `Warmup`, never by both,
/// except on macOS: there `start` does not take over the pairs of a hidden
/// cell, and its warm-up waits for the pipelines they share.
#[derive(Resource, Default)]
pub(crate) struct HeldStandIns {
    drawn: Vec<Drawn>,
    camera_key: Option<kjk_game::scene_camera::CameraPipelineKey>,
    /// The pairs with a pipeline that failed to compile (`PipelineWatch`).
    /// They are not drawn again for the same camera key, and a material
    /// that waits for one keeps its substitute.
    failed: HashSet<String>,
    /// The pairs that `warm_doorways` asked for. A pair without stand-ins,
    /// because its line names no mesh, is asked for once.
    asked: HashSet<String>,
}

/// A pair drawn by stand-ins (`HeldStandIns`), and whether its pipelines
/// are created in the background lane (`lanes`). A pair that nothing on
/// screen waits for yet, such as the fade of a creature that is alive, is.
struct Drawn {
    pair: String,
    stand_ins: Vec<Entity>,
    background: bool,
}

impl HeldStandIns {
    fn drawing(&self, pair: &str) -> bool {
        self.drawn.iter().any(|drawn| drawn.pair == pair)
    }

    /// Makes the stand-ins draw for camera pipeline key `key`. Stand-ins
    /// drawn for another key, such as before a switch of the lighting, are
    /// despawned, because their pipelines are not the ones the cameras use.
    fn for_camera(
        &mut self,
        commands: &mut Commands,
        watch: &PipelineWatch,
        key: kjk_game::scene_camera::CameraPipelineKey,
    ) {
        if self.camera_key == Some(key) {
            return;
        }
        self.despawn(commands, watch);
        self.camera_key = Some(key);
    }

    /// Despawns every stand-in and forgets every pair, also those that failed
    /// and those that were asked for.
    fn despawn(&mut self, commands: &mut Commands, watch: &PipelineWatch) {
        for drawn in self.drawn.drain(..) {
            watch.forget(&drawn.stand_ins);
            for entity in drawn.stand_ins {
                commands.entity(entity).try_despawn();
            }
        }
        self.failed.clear();
        self.asked.clear();
        self.camera_key = None;
    }

    /// Moves each pair that `urgent` names from the background lane into
    /// the urgent one. A creature on screen waits for it now.
    fn hurry(&mut self, commands: &mut Commands, urgent: impl Fn(&str) -> bool) {
        for drawn in &mut self.drawn {
            if drawn.background && urgent(&drawn.pair) {
                drawn.background = false;
                for &entity in &drawn.stand_ins {
                    commands.entity(entity).try_remove::<Background>();
                }
            }
        }
    }

    /// Whether `pair` needs no stand-ins from here, because it has some or
    /// failed to compile.
    fn settled_or_drawn(&self, pair: &str) -> bool {
        self.drawing(pair) || self.failed.contains(pair)
    }

    /// Draws `pairs` with stand-ins (`spawn`), in the background lane or the
    /// urgent one. Those that need none (`settled_or_drawn`) are left out.
    fn draw(
        &mut self,
        commands: &mut Commands,
        pairs: &[String],
        background: bool,
        watch: &PipelineWatch,
        spawn: impl FnOnce(&mut Commands, &[String]) -> Vec<(String, Entity)>,
    ) {
        let pairs: Vec<String> = pairs
            .iter()
            .filter(|pair| !self.settled_or_drawn(pair))
            .cloned()
            .collect();
        if pairs.is_empty() {
            return;
        }
        info!(
            target: "pipelines",
            pairs = pairs.len(),
            background,
            "pairs are drawn by stand-ins outside the warm-up"
        );
        let stand_ins = spawn(commands, &pairs);
        self.hold(commands, stand_ins, background, watch);
    }

    /// Takes over stand-ins, each with the pair it draws. None of the pairs
    /// is drawn here yet.
    fn hold(
        &mut self,
        commands: &mut Commands,
        stand_ins: Vec<(String, Entity)>,
        background: bool,
        watch: &PipelineWatch,
    ) {
        let from = self.drawn.len();
        for (pair, entity) in stand_ins {
            if background {
                commands.entity(entity).try_insert(Background);
            }
            match self.drawn[from..]
                .iter_mut()
                .find(|drawn| drawn.pair == pair)
            {
                Some(drawn) => drawn.stand_ins.push(entity),
                None => self.drawn.push(Drawn {
                    pair,
                    stand_ins: vec![entity],
                    background,
                }),
            }
        }
        for drawn in &self.drawn[from..] {
            watch.ask(&drawn.stand_ins);
        }
    }

    /// Hands over the stand-ins of the pairs that `wanted` names, to a
    /// warm-up that waits for them. They are urgent from now on.
    fn take(
        &mut self,
        commands: &mut Commands,
        watch: &PipelineWatch,
        wanted: impl Fn(&str) -> bool,
    ) -> Vec<(String, Entity)> {
        let mut taken = Vec::new();
        for drawn in self.drawn.extract_if(.., |drawn| wanted(&drawn.pair)) {
            watch.forget(&drawn.stand_ins);
            for entity in drawn.stand_ins {
                commands.entity(entity).try_remove::<Background>();
                taken.push((drawn.pair.clone(), entity));
            }
        }
        taken
    }

    /// Counts each pair as compiled once the main pass and prepass
    /// pipelines of its stand-ins are (`PipelineWatch`), and nothing else
    /// does. A pair with a pipeline that failed to compile does not count,
    /// and it is not drawn again for the same camera key. One with a stuck
    /// pipeline does not count either, but it is drawn again when a mesh
    /// needs it, because a driver can take longer than `STUCK` for it.
    /// The pair's stand-ins then go. A pair whose pipeline compiles in 19
    /// seconds does not hold back one that compiles in 1 second. Returns
    /// how many pairs it counted as compiled.
    fn settle(
        &mut self,
        commands: &mut Commands,
        watch: &PipelineWatch,
        warmed: &mut WarmedSet,
    ) -> usize {
        if self.drawn.is_empty() {
            return 0;
        }
        let done: Vec<(Drawn, Outcome)> = self
            .drawn
            .extract_if(.., |drawn| {
                watch.outcome(&drawn.stand_ins) != Outcome::Waiting
            })
            .map(|drawn| {
                let outcome = watch.outcome(&drawn.stand_ins);
                (drawn, outcome)
            })
            .collect();
        if done.is_empty() {
            return 0;
        }
        let known = warmed.of_mut(self.camera_key);
        let mut compiled = 0;
        for (drawn, outcome) in done {
            if outcome == Outcome::Compiled {
                known.lines.insert(drawn.pair);
                compiled += 1;
            } else if outcome == Outcome::Failed {
                warn!(
                    target: "pipelines",
                    pair = %drawn.pair,
                    "a pair made in play failed to compile, so a mesh that waits for it keeps its substitute"
                );
                self.failed.insert(drawn.pair);
            }
            watch.forget(&drawn.stand_ins);
            for entity in drawn.stand_ins {
                commands.entity(entity).try_despawn();
            }
        }
        compiled
    }
}

/// How often at most `show_when_compiled` saves the pipeline disk cache
/// while pairs get compiled during play. A save writes the driver's whole
/// cache on a thread of its own.
const SAVE_EVERY: Duration = Duration::from_secs(5);

/// When `show_when_compiled` last saved the pipeline disk cache, and
/// whether pairs got compiled since.
#[derive(Default)]
struct CacheSave {
    last: Option<Instant>,
    due: bool,
}

/// What a creature made in play does in a frame (`held_step`).
#[derive(Debug, PartialEq)]
enum Held {
    /// It stays out of sight.
    Wait,
    /// It is shown. Each of its meshes whose own pairs are not compiled yet
    /// is drawn with a substitute (`substitute`).
    Show,
}

/// What a creature made in play does in its `frames`-th frame, `waited`
/// after it was spawned. `own` are the pairs its meshes and their motion
/// proxies draw with (`OwnMesh`), and `meshes` is how many of its meshes
/// they could be read from. `warm` says whether a pair's pipelines are
/// compiled for the scene's cameras. The creature shows once all of `own`
/// are compiled, or after `GRACE`. While its scene's warm-up runs, it waits
/// for that warm-up instead, up to `SHOWN_AFTER`.
fn held_step<'a>(
    (own, meshes): (impl IntoIterator<Item = &'a String>, usize),
    (frames, waited): (u32, Duration),
    scene_warming: bool,
    warm: impl Fn(&str) -> bool,
) -> Held {
    let shown = if scene_warming {
        waited >= SHOWN_AFTER
    } else {
        waited >= GRACE || ((meshes > 0 || frames >= 2) && own.into_iter().all(|pair| warm(pair)))
    };
    if shown { Held::Show } else { Held::Wait }
}

/// Shows a creature that waited out of sight under `staging`: the models
/// under it go under its parent, the scene's root, and it is despawned. The
/// models keep their transforms, because `staging` has none of its own.
fn show(
    commands: &mut Commands,
    staging: Entity,
    parent: Option<&ChildOf>,
    models: Option<&Children>,
) {
    let Some(parent) = parent.map(ChildOf::parent) else {
        commands
            .entity(staging)
            .try_insert(Visibility::Inherited)
            .try_remove::<ShowWhenCompiled>();
        return;
    };
    for &model in models.map_or(&[][..], |models| &**models) {
        commands.entity(model).try_insert(ChildOf(parent));
    }
    commands.entity(staging).try_despawn();
}

/// One mesh of a creature made in play: the material it is drawn with,
/// when it is the scene's own kind of material, its shape, and the pairs
/// it draws with (`own_lines`, or the kinds of a marked mesh, `WarmupMesh`).
struct OwnMesh {
    material: Option<AssetId<OdysseyMaterial>>,
    shape: String,
    lines: Vec<String>,
}

/// The meshes of a creature made in play that the scene's cameras draw.
fn own_meshes<'a>(
    read: (&Assets<Mesh>, &Shapes),
    odyssey_assets: &Assets<OdysseyMaterial>,
    odyssey: impl Iterator<
        Item = (
            &'a Mesh3d,
            &'a MeshMaterial3d<OdysseyMaterial>,
            Option<&'a RenderLayers>,
        ),
    >,
    marked: impl Iterator<Item = (&'a Mesh3d, &'a WarmupMesh, Option<&'a RenderLayers>)>,
) -> Vec<OwnMesh> {
    let scene = RenderLayers::default();
    let in_scene = |layers: Option<&RenderLayers>| layers.is_none_or(|l| l.intersects(&scene));
    let drawn = odyssey
        .filter(|(_, _, layers)| in_scene(*layers))
        .filter_map(|(mesh, material, _)| {
            let (shape, _) = shape_line(read, &mesh.0)?;
            let lines = own_lines(odyssey_assets.get(&material.0)?, &shape);
            Some(OwnMesh {
                material: Some(material.0.id()),
                shape,
                lines,
            })
        });
    let marked = marked
        .filter(|(_, _, layers)| in_scene(*layers))
        .filter_map(|(mesh, kinds, _)| {
            let (shape, _) = shape_line(read, &mesh.0)?;
            let lines = kinds
                .0
                .iter()
                .map(|kind| format!("{kind} {shape}"))
                .collect();
            Some(OwnMesh {
                material: None,
                shape,
                lines,
            })
        });
    drawn.chain(marked).collect()
}

/// Draws each material of `own` with a pair not compiled yet (`warm`) as a
/// substitute (`Substitutes::draw`), for every shape the creature draws it
/// with. Returns how many materials it drew as one, and how many had no
/// substitute whose pairs are compiled. Those are drawn once their own
/// pipelines are compiled, and the prepass leaves them out until then
/// (`prepass_wait`).
fn draw_substitutes(
    own: &[OwnMesh],
    substitutes: &mut Substitutes,
    materials: &mut Assets<OdysseyMaterial>,
    warm: &impl Fn(&str) -> bool,
) -> (usize, usize) {
    let mut by_material: HashMap<AssetId<OdysseyMaterial>, (Vec<String>, Vec<String>)> =
        HashMap::new();
    for mesh in own {
        let Some(id) = mesh.material else {
            continue;
        };
        let (shapes, lines) = by_material.entry(id).or_default();
        if !shapes.contains(&mesh.shape) {
            shapes.push(mesh.shape.clone());
        }
        add_missing(lines, mesh.lines.clone());
    }
    let (mut drawn, mut none) = (0, 0);
    for (id, (shapes, lines)) in by_material {
        if lines.iter().all(|pair| warm(pair)) {
            continue;
        }
        let missing: Vec<String> = lines.iter().filter(|pair| !warm(pair)).cloned().collect();
        match substitutes.draw(materials, id, (&shapes, lines), warm) {
            Some(substitute) => {
                drawn += 1;
                info!(
                    target: "pipelines",
                    ?substitute,
                    missing = ?missing,
                    "a mesh made in play is drawn with a substitute while its own pipelines compile"
                );
            }
            None => {
                none += 1;
                info!(
                    target: "pipelines",
                    missing = ?missing,
                    "a mesh made in play has no compiled substitute and waits for its own pipelines"
                );
            }
        }
    }
    (drawn, none)
}

/// Shows each creature made in play (`ShowWhenCompiled`) once the
/// pipelines of its meshes are compiled, or after `GRACE`. Its pairs are
/// remembered for every area (`made_pairs_key`). Stand-ins draw the pairs
/// whose pipelines this run has not compiled for the scene's cameras yet
/// (`WarmedSet`), as the warm-up behind the loading screen draws them.
/// When the creature is shown, each material of its meshes with a pair not
/// compiled yet is drawn as a substitute whose pairs are compiled
/// (`Substitutes::draw`). The material gets its own look back once its own
/// pairs are compiled (`Substitutes::put_back`). A creature whose pairs are
/// all compiled already is shown in the frame it is spawned, as before.
/// When pairs got compiled, the pipeline disk cache is saved, at most once
/// every `SAVE_EVERY`.
#[allow(clippy::too_many_arguments, clippy::type_complexity)]
fn show_when_compiled(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut bindposes: ResMut<Assets<SkinnedMeshInverseBindposes>>,
    mut materials: WarmMaterials,
    (shapes, warmup, watch, disk_cache): (
        Option<Res<Shapes>>,
        Option<Res<Warmup>>,
        Res<PipelineWatch>,
        Option<Res<kjk_game::pipeline_disk_cache::SharedPipelineCache>>,
    ),
    features: kjk_game::scene_camera::SceneCameraFeatures,
    (mut warmed, mut drawing, mut substitutes): (
        ResMut<WarmedSet>,
        ResMut<HeldStandIns>,
        ResMut<Substitutes>,
    ),
    mut held: Query<(
        Entity,
        &mut ShowWhenCompiled,
        Option<&ChildOf>,
        Option<&Children>,
    )>,
    (children, odyssey, marked): (
        Query<&Children>,
        OdysseyEntity<Without<StandIn>>,
        Query<MarkedData, Without<StandIn>>,
    ),
    over: Option<Res<OverCharactersList>>,
    (mut foreseen, mut forecast): (Query<(Entity, &mut Foreseen)>, Option<ResMut<Forecast>>),
    mut save: Local<CacheSave>,
) {
    let Some(shapes) = shapes else {
        return;
    };
    if drawing.drawn.is_empty()
        && substitutes.is_empty()
        && held.is_empty()
        && foreseen.is_empty()
        && !save.due
    {
        return;
    }
    let camera_key = features.pipeline_key();
    // Before `settle`, which counts the pairs as compiled for the stand-ins'
    // key. The player may have changed the graphics settings since.
    if drawing.camera_key.is_some() {
        drawing.for_camera(&mut commands, &watch, camera_key);
    }
    save.due |= drawing.settle(&mut commands, &watch, &mut warmed) > 0;
    if save.due && save.last.is_none_or(|last| last.elapsed() >= SAVE_EVERY) {
        if let Some(cache) = disk_cache.as_deref() {
            cache.save_async();
        }
        *save = CacheSave {
            last: Some(Instant::now()),
            due: false,
        };
    }
    let known = warmed.of(camera_key);
    let warm = |pair: &str| known.is_some_and(|known| known.lines.contains(pair));
    substitutes.put_back(&mut materials.odyssey, warm);
    // A pair that failed to compile for this camera key is not drawn
    // again, and a material that waits for it keeps its substitute.
    let failed: Vec<String> = if drawing.camera_key == Some(camera_key) {
        drawing.failed.iter().cloned().collect()
    } else {
        Vec::new()
    };
    let wanted = |pair: &String| !warm(pair) && !failed.contains(pair);
    // A material drawn as a substitute waits for its own pairs. A new
    // camera pipeline key, such as a switch of the lighting, makes them
    // new, and they are drawn again. The pairs a mesh on screen or a
    // creature waits for are urgent, and the others go in the background.
    let mut urgent: Vec<String> = Vec::new();
    let mut later: Vec<String> = Vec::new();
    add_missing(
        &mut urgent,
        substitutes
            .waiting()
            .filter(|&pair| wanted(pair))
            .cloned()
            .collect(),
    );
    let scene_warming = warmup.as_deref().is_some_and(|warmup| warmup.scene);
    let over = over.as_deref().map_or(&[][..], |over| &over.0);
    for (staging, mut hold, parent, models) in &mut held {
        hold.frames = hold.frames.saturating_add(1);
        let members: Vec<Entity> = children.iter_descendants(staging).collect();
        if members.is_empty() {
            // The creature left before it was shown.
            if hold.frames > 2 {
                commands.entity(staging).try_despawn();
            }
            continue;
        }
        let read = (&*meshes, &*shapes);
        let (pairs, _) = collect_pairs(
            read,
            &materials.odyssey,
            over,
            odyssey.iter_many(members.iter().copied()).flatten(),
            marked.iter_many(members.iter().copied()).flatten(),
        );
        let own = own_meshes(
            read,
            &materials.odyssey,
            odyssey.iter_many(members.iter().copied()).flatten(),
            marked.iter_many(members.iter().copied()).flatten(),
        );
        let count = odyssey.iter_many(members.iter().copied()).flatten().count()
            + marked.iter_many(members.iter().copied()).flatten().count();
        if count > 0 && !hold.remembered {
            remember(&made_pairs_key(), &pairs);
            hold.remembered = true;
        }
        // While a scene's warm-up runs, that warm-up draws the pairs of
        // every mesh spawned meanwhile (`extend`).
        if !scene_warming {
            let own_lines: Vec<&String> = own.iter().flat_map(|mesh| &mesh.lines).collect();
            let (mine, extras): (Vec<String>, Vec<String>) = pairs
                .into_iter()
                .filter(wanted)
                .partition(|pair| own_lines.contains(&pair));
            add_missing(&mut urgent, mine);
            add_missing(&mut later, extras);
        }
        let step = held_step(
            (own.iter().flat_map(|mesh| &mesh.lines), count),
            (hold.frames, hold.since.elapsed()),
            scene_warming,
            warm,
        );
        if step == Held::Wait {
            continue;
        }
        let (substituted, none) =
            draw_substitutes(&own, &mut substitutes, &mut materials.odyssey, &warm);
        info!(
            target: "pipelines",
            "a creature made in play is shown after {} ms and {} frames ({} meshes, {} drawn with a substitute, {} with none)",
            hold.since.elapsed().as_millis(),
            hold.frames,
            own.len(),
            substituted,
            none
        );
        show(&mut commands, staging, parent, models);
    }
    // A creature foreseen out of sight (`Forecast`) stands for two frames,
    // so that its meshes and materials are made and the scene's warm-up has
    // seen them. Its pairs are then remembered for the module it was
    // foreseen for. Those not compiled yet go in the background lane,
    // unless the scene's warm-up draws them already (`extend`). One
    // foreseen for another module than the forecast's now, such as the
    // area left, is despawned without a count.
    for (staging, mut stood) in &mut foreseen {
        let Some(forecast) = forecast
            .as_deref_mut()
            .filter(|forecast| forecast.module == stood.module)
        else {
            commands.entity(staging).try_despawn();
            continue;
        };
        stood.frames = stood.frames.saturating_add(1);
        if stood.frames < 2 {
            continue;
        }
        let members: Vec<Entity> = children.iter_descendants(staging).collect();
        let (pairs, _) = collect_pairs(
            (&*meshes, &*shapes),
            &materials.odyssey,
            over,
            odyssey.iter_many(members.iter().copied()).flatten(),
            marked.iter_many(members.iter().copied()).flatten(),
        );
        remember_pairs(&stood.module, &pairs);
        if !scene_warming {
            add_missing(&mut later, pairs.into_iter().filter(wanted).collect());
        }
        commands.entity(staging).try_despawn();
        forecast.taken += 1;
    }
    // On macOS only the pairs a creature on screen waits for are drawn. The
    // others are remembered already, and the next loading screen compiles
    // them.
    if !FORECASTS_IN_PLAY {
        later.clear();
    }
    if urgent.is_empty() && later.is_empty() {
        return;
    }
    drawing.for_camera(&mut commands, &watch, camera_key);
    drawing.hurry(&mut commands, |pair| urgent.iter().any(|line| line == pair));
    for (pairs, background) in [(urgent, false), (later, true)] {
        drawing.draw(
            &mut commands,
            &pairs,
            background,
            &watch,
            |commands, pairs| {
                spawn_pair_stand_ins(
                    commands,
                    pairs,
                    false,
                    &mut meshes,
                    &mut bindposes,
                    &mut materials,
                )
            },
        );
    }
}

/// Whether a loading screen waits only for the pairs its area shows, and the
/// others compile in the background lane. On macOS it waits for every pair,
/// and a pair first needed in play is only remembered for the next loading
/// screen. The background lane creates its pipelines off the render thread
/// there too (`PipelineCache::set_background`), but an urgent pipeline is
/// still created on the render thread and stops the picture. A pair left for
/// later would do that when a mesh on screen needs it before the background
/// lane has started it.
const SHOWN_PAIRS_FIRST: bool = !cfg!(target_os = "macos");

/// Whether the pairs of creatures that play may make (`Forecast`) are read
/// and compiled during play. On macOS they are only remembered, and the next
/// loading screen compiles them. This rule is older than the background lane
/// on macOS (`PipelineCache::set_background`), where every pipeline was
/// created on the render thread before, and stopped the picture.
const FORECASTS_IN_PLAY: bool = !cfg!(target_os = "macos");

/// What World Streaming's own staging of a hidden cell checks before it
/// works during play (`cell_streamer::tick_cell_upload_queue`).
#[derive(SystemParam)]
pub(crate) struct PlayGates<'w, 's> {
    windows: Query<'w, 's, &'static Window, With<bevy::window::PrimaryWindow>>,
    presented: Option<Res<'w, kjk_game::sim_host::PresentedSnapshot>>,
    loading: Option<Res<'w, kjk_game::sim_host::Loading>>,
    gpu_load: Option<Res<'w, kjk_game::GpuLoad>>,
}

impl PlayGates<'_, '_> {
    /// Whether the window is shown, no fight goes on, no loading screen is
    /// up, the graphics card is not busy (`cell_streamer::GPU_THROTTLE_BPS`)
    /// and the memory has room (`HardwareBudget::has_memory_headroom`).
    fn open(&self) -> bool {
        let minimized = self
            .windows
            .iter()
            .any(|window| window.physical_width() == 0 || window.physical_height() == 0);
        let fighting =
            (self.presented.as_deref()).is_some_and(|presented| presented.0.current().in_combat);
        let loading = self
            .loading
            .as_deref()
            .is_some_and(|loading| loading.active);
        let busy = kjk_game::gpu_pressure_bps(self.gpu_load.as_deref())
            .is_some_and(|bps| bps >= crate::cell_streamer::GPU_THROTTLE_BPS);
        !minimized
            && !fighting
            && !loading
            && !busy
            && kjk_game::hardware_budget::HardwareBudget::current().has_memory_headroom()
    }
}

/// Whether hidden cell `cell` is lit as the area on screen is: by the same
/// lighting mode, and both with baked lighting or both without. Those set
/// the switches that the shaders are compiled with (`spawn`'s activation of
/// a scene), so the pipelines of a cell lit otherwise would not be the
/// ones its meshes draw with once the cell is on screen.
fn lit_as_on_screen(scenes: &kjk_game::scene::ActiveScenes, cell: RenderCell) -> bool {
    let (Some(scene), Some(primary)) = (scenes.get(cell), scenes.primary()) else {
        return false;
    };
    scenes.primary_cell() != Some(cell)
        && scene.lighting_mode == primary.lighting_mode
        && scene.baked == primary.baked
}

/// Draws in the background lane the pairs of the meshes that World
/// Streaming spawns into a hidden neighbouring cell (`DormantCell`). Nothing
/// draws those meshes while their cell is hidden, so nothing else compiles
/// their pipelines before the cell becomes the area on screen. With this,
/// the area's warm-up then finds them compiled. The background lane leaves
/// the urgent pipelines at least half of the compile threads.
///
/// The pairs wait while a scene's warm-up runs, and whenever World
/// Streaming would wait too (`PlayGates`): while the window is minimized,
/// a fight goes on, a loading screen is up, or the graphics card or the
/// memory has no room. A cell that is on screen by then, that is gone, or
/// that is lit otherwise than the area on screen (`lit_as_on_screen`) is
/// skipped. The pairs of every hidden cell are remembered for its own
/// module, so the loading screen of a later visit compiles them.
#[allow(clippy::too_many_arguments, clippy::type_complexity)]
fn warm_dormant(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut bindposes: ResMut<Assets<SkinnedMeshInverseBindposes>>,
    mut materials: WarmMaterials,
    (shapes, warmup, watch, warmed, mut drawing): (
        Option<Res<Shapes>>,
        Option<Res<Warmup>>,
        Res<PipelineWatch>,
        Res<WarmedSet>,
        ResMut<HeldStandIns>,
    ),
    features: kjk_game::scene_camera::SceneCameraFeatures,
    (added, odyssey, marked): (
        Query<
            (Entity, &kjk_game::scene::CellMember),
            (With<DormantCell>, Without<StandIn>, Added<Mesh3d>),
        >,
        OdysseyEntity<(With<DormantCell>, Without<StandIn>)>,
        Query<MarkedData, (With<DormantCell>, Without<StandIn>)>,
    ),
    (over, scenes, gates): (
        Option<Res<OverCharactersList>>,
        Option<Res<kjk_game::scene::ActiveScenes>>,
        PlayGates,
    ),
    mut waiting: Local<Vec<(RenderCell, String)>>,
) {
    let Some(shapes) = shapes else {
        return;
    };
    let scenes = scenes.as_deref();
    if !added.is_empty() {
        let mut by_cell: HashMap<RenderCell, Vec<Entity>> = HashMap::new();
        for (entity, member) in &added {
            by_cell.entry(member.0).or_default().push(entity);
        }
        let over = over.as_deref().map_or(&[][..], |over| &over.0);
        for (cell, entities) in by_cell {
            let (pairs, _) = collect_pairs(
                (&*meshes, &*shapes),
                &materials.odyssey,
                over,
                odyssey.iter_many(entities.iter().copied()).flatten(),
                marked.iter_many(entities.iter().copied()).flatten(),
            );
            if let Some(scene) = scenes.and_then(|scenes| scenes.get(cell))
                && !scene.name.is_empty()
            {
                remember_pairs(&kjk_game::pipelines::module_of(&scene.name), &pairs);
            }
            waiting.extend(pairs.into_iter().map(|pair| (cell, pair)));
        }
    }
    if waiting.is_empty() || warmup.as_deref().is_some_and(|warmup| warmup.scene) || !gates.open() {
        return;
    }
    let camera_key = features.pipeline_key();
    let known = warmed.of(camera_key);
    let missing: Vec<String> = waiting
        .drain(..)
        .filter(|(cell, pair)| {
            scenes.is_some_and(|scenes| lit_as_on_screen(scenes, *cell))
                && known.is_none_or(|known| !known.lines.contains(pair))
        })
        .map(|(_, pair)| pair)
        .collect();
    if missing.is_empty() {
        return;
    }
    drawing.for_camera(&mut commands, &watch, camera_key);
    drawing.draw(&mut commands, &missing, true, &watch, |commands, pairs| {
        spawn_pair_stand_ins(
            commands,
            pairs,
            false,
            &mut meshes,
            &mut bindposes,
            &mut materials,
        )
    });
}

/// The pairs that the two cells at a doorway draw with, cut at the opening
/// (`doorway_view`). `doorway_view::ready` writes them.
#[derive(Resource, Default)]
pub(crate) struct DoorwayPairs {
    /// Those for the picture that the player sees now.
    pub now: BTreeSet<String>,
    /// Those for the picture once the player went through the doorway.
    pub later: BTreeSet<String>,
    /// Those of somebody who came later, such as a creature that was just
    /// made. They are not among the pairs that the door waits for.
    more: BTreeSet<String>,
    /// All pairs in `now` are compiled, or failed to compile.
    pub are_compiled: bool,
    /// What the pipelines are compiled for.
    camera_key: Option<CameraPipelineKey>,
}

/// Says whether a mesh that is cut at a doorway can be drawn already.
#[derive(SystemParam)]
pub(crate) struct DoorwayPipelines<'w> {
    meshes: Res<'w, Assets<Mesh>>,
    shapes: Option<Res<'w, Shapes>>,
    warmed: Option<Res<'w, WarmedSet>>,
    pairs: Option<ResMut<'w, DoorwayPairs>>,
}

impl DoorwayPipelines<'_> {
    /// Whether all pipelines of `mesh` with `material` are compiled. Those
    /// that are not are compiled from now on.
    pub fn are_compiled(&mut self, mesh: &Handle<Mesh>, material: &OdysseyMaterial) -> bool {
        let (Some(shapes), Some(warmed), Some(pairs)) =
            (&self.shapes, &self.warmed, &mut self.pairs)
        else {
            return true;
        };
        let (Some(key), Some((shape, _))) =
            (pairs.camera_key, shape_line((&self.meshes, shapes), mesh))
        else {
            return true;
        };
        let known = warmed.of(key);
        let mut missing = own_lines(material, &shape);
        missing.retain(|pair| known.is_none_or(|known| !known.lines.contains(pair)));
        if missing.is_empty() {
            return true;
        }
        pairs.more.extend(missing);
        false
    }
}

/// Draws the pairs of `DoorwayPairs` whose pipelines are not compiled yet.
/// The door in front of the other cell stays shut until those in `now` are,
/// so they are urgent. The others go in the background lane, when the pairs
/// of a hidden cell may go there too (`warm_dormant`).
#[allow(clippy::too_many_arguments)]
pub(crate) fn warm_doorways(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut bindposes: ResMut<Assets<SkinnedMeshInverseBindposes>>,
    mut materials: WarmMaterials,
    (warmup, watch, warmed, mut drawing): (
        Option<Res<Warmup>>,
        Res<PipelineWatch>,
        Res<WarmedSet>,
        ResMut<HeldStandIns>,
    ),
    features: kjk_game::scene_camera::SceneCameraFeatures,
    gates: PlayGates,
    mut pairs: ResMut<DoorwayPairs>,
) {
    if pairs.now.is_empty() && pairs.later.is_empty() {
        return;
    }
    let camera_key = features.pipeline_key();
    let known = warmed.of(camera_key);
    let is_missing = |pair: &&String| {
        known.is_none_or(|known| !known.lines.contains(*pair)) && !drawing.failed.contains(*pair)
    };
    let missing = |pairs: &BTreeSet<String>| -> Vec<String> {
        pairs.iter().filter(is_missing).cloned().collect()
    };
    let mut urgent = missing(&pairs.now);
    let are_compiled = urgent.is_empty();
    add_missing(&mut urgent, missing(&pairs.more));
    let (missing, background) = match urgent.is_empty() {
        true => (missing(&pairs.later), true),
        false => (urgent, false),
    };
    pairs.are_compiled = are_compiled;
    pairs.camera_key = Some(camera_key);
    let is_warming = warmup.is_some_and(|warmup| warmup.scene);
    if missing.is_empty() || is_warming || (background && !gates.open()) {
        return;
    }
    drawing.for_camera(&mut commands, &watch, camera_key);
    if !background {
        drawing.hurry(&mut commands, |pair| {
            pairs.now.contains(pair) || pairs.more.contains(pair)
        });
    }
    let new: Vec<String> = (missing.into_iter())
        .filter(|pair| drawing.asked.insert(pair.clone()))
        .collect();
    drawing.draw(
        &mut commands,
        &new,
        background,
        &watch,
        |commands, pairs| {
            spawn_pair_stand_ins(
                commands,
                pairs,
                false,
                &mut meshes,
                &mut bindposes,
                &mut materials,
            )
        },
    );
}

/// Three vertices' values of zero in `format`, for a stand-in's triangle.
/// `None` for a format that no scene mesh uses.
fn zeros(format: VertexFormat) -> Option<VertexAttributeValues> {
    Some(match format {
        VertexFormat::Float32 => VertexAttributeValues::Float32(vec![0.0; 3]),
        VertexFormat::Float32x2 => VertexAttributeValues::Float32x2(vec![[0.0; 2]; 3]),
        VertexFormat::Float32x3 => VertexAttributeValues::Float32x3(vec![[0.0; 3]; 3]),
        VertexFormat::Float32x4 => VertexAttributeValues::Float32x4(vec![[0.0; 4]; 3]),
        VertexFormat::Uint32 => VertexAttributeValues::Uint32(vec![0; 3]),
        VertexFormat::Uint16x4 => VertexAttributeValues::Uint16x4(vec![[0; 4]; 3]),
        VertexFormat::Snorm16x4 => VertexAttributeValues::Snorm16x4(vec![[0; 4]; 3]),
        VertexFormat::Snorm8x4 => VertexAttributeValues::Snorm8x4(vec![[0; 4]; 3]),
        _ => return None,
    })
}

/// A mesh of one triangle with the given topology, skinning and attributes.
/// `None` when the skinning word disagrees with the attributes: a skinned
/// shape without joint data, or a rigid one with it. Bevy cannot draw such
/// a mesh (`mesh_shapes`), and a line remembered by an older build may name
/// one.
fn made_shape(
    topology: &str,
    skinned: &str,
    attrs: &str,
    meshes: &mut Assets<Mesh>,
    bindposes: &mut Assets<SkinnedMeshInverseBindposes>,
) -> Option<Sample> {
    let topology = TOPOLOGIES.iter().find(|(name, _)| *name == topology)?.1;
    let skinned = match skinned {
        "skinned" => true,
        "rigid" => false,
        _ => return None,
    };
    let mut mesh = Mesh::new(topology, RenderAssetUsages::RENDER_WORLD);
    for name in attrs.split(',').filter(|name| *name != PACKED) {
        let attribute = ATTRIBUTES
            .iter()
            .find(|(known, _)| *known == name)
            .map(|(_, attribute)| *attribute)
            .or_else(|| kjk_game::systems::vertex_attribute(name))?;
        let values = match name {
            "colour" | "weights" => VertexAttributeValues::Float32x4(vec![[1.0, 0.0, 0.0, 0.0]; 3]),
            _ => zeros(attribute.format)?,
        };
        mesh.insert_attribute(attribute, values);
    }
    mesh.insert_indices(Indices::U32(vec![0, 1, 2]));
    if attrs.split(',').any(|name| name == PACKED) {
        mesh = crate::spawn::packed(mesh);
    }
    if shape(&mesh).is_none_or(|shape| jointed(&shape) != skinned) {
        return None;
    }
    let skin = skinned.then(|| SkinnedMesh {
        inverse_bindposes: bindposes.add(SkinnedMeshInverseBindposes::from(vec![Mat4::IDENTITY])),
        joints: vec![Entity::PLACEHOLDER],
    });
    Some((meshes.add(mesh), skin))
}

/// How many pairs `prewarm` draws for the first time in one frame. The
/// worker threads compile their pipelines, on macOS too while a warm-up runs
/// (`Compiled::note_warming`), so the whole batch goes at once and keeps all
/// of them busy from the first frame.
const PREWARM_BATCH: usize = 64;

/// The pairs `prewarm` has not drawn yet. `prewarm_more` draws the next
/// `PREWARM_BATCH` of them each frame.
#[derive(Resource)]
pub(crate) struct PrewarmQueue(Vec<String>);

/// Adds the next pairs of the queue to the warm-up under way. The queue is
/// dropped when no warm-up is under way any more.
fn prewarm_more(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut bindposes: ResMut<Assets<SkinnedMeshInverseBindposes>>,
    mut materials: WarmMaterials,
    mut queue: ResMut<PrewarmQueue>,
    warmup: Option<ResMut<Warmup>>,
    compiled: Res<Compiled>,
) {
    let Some(mut warmup) = warmup else {
        commands.remove_resource::<PrewarmQueue>();
        return;
    };
    let count = queue.0.len().min(PREWARM_BATCH);
    let batch: Vec<String> = queue.0.drain(..count).collect();
    let spawned = spawn_pair_stand_ins(
        &mut commands,
        &batch,
        false,
        &mut meshes,
        &mut bindposes,
        &mut materials,
    );
    warmup.stand_ins.extend(spawned);
    warmup.frame = compiled.frames();
    if queue.0.is_empty() {
        commands.remove_resource::<PrewarmQueue>();
    }
}

/// While a session loads behind the loading screen: every exact
/// `(MaterialSpec, MeshLayout)` pair remembered for the game (or `CORE_PAIRS`
/// on a cold store) drawn through a camera matching the scene's features.
/// Runs in `Prewarm`, and takes away the request it ran for.
#[allow(clippy::too_many_arguments)]
fn prewarm(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut bindposes: ResMut<Assets<SkinnedMeshInverseBindposes>>,
    mut materials: WarmMaterials,
    screen: Query<Option<&RenderTarget>, With<Camera2d>>,
    compiled: Option<Res<Compiled>>,
    features: kjk_game::scene_camera::SceneCameraFeatures,
    module: Option<Res<WarmupModule>>,
    (watch, mut drawing): (Res<PipelineWatch>, ResMut<HeldStandIns>),
) {
    commands.remove_resource::<PrewarmAtLaunch>();
    commands.remove_resource::<PrewarmInMenu>();
    let Some(compiled) = compiled else {
        return;
    };
    let module = module.as_deref().and_then(|m| m.0.clone());
    // The scene's shaders depend on how its area is lit, and no scene is
    // made yet. Compiled for another light, they would all be compiled a
    // second time once the scene is made.
    kjk_game::light_mode::expect_area(
        module.as_deref().map_or_else(AreaLight::default, |module| {
            expected_light(module, features.pipeline_key().enhanced)
        }),
    );
    features.note_shader_switches();
    let stored = module
        .as_deref()
        .and_then(|module| Some(remembered_pairs(&store::Store::open()?, module)))
        .unwrap_or_else(Vec::new);
    let mut pairs: Vec<String> = if stored.is_empty() {
        CORE_PAIRS.iter().map(|s| (*s).to_string()).collect()
    } else {
        stored
    };
    if crate::saber_capsule::enabled() && !pairs.iter().any(|pair| pair == "capsule") {
        pairs.push("capsule".into());
    }
    let (pairs, later) = part_shown(module.as_deref(), pairs, made_pairs());
    let target = screen.iter().flatten().next().cloned();
    let stands = PrewarmStands {
        commands: &mut commands,
        meshes: &mut meshes,
        bindposes: &mut bindposes,
        materials: &mut materials,
    };
    let camera = stands.begin(
        &compiled,
        &features,
        target,
        module,
        pairs,
        true,
        "pipeline pre-warm (loading)",
        (later, &mut drawing, &watch),
    );
    commands
        .entity(camera)
        .insert(kjk_game::pipelines::MenuPrewarmCamera);
}

/// Tracks the last `Loading::started` instant handled by `prewarm_install`,
/// reset on session teardown so a new session can prewarm again.
#[derive(Resource, Default)]
struct PrewarmInstallSeen(Option<Instant>);

/// Aborts any in-flight pipeline warm-up or pre-warm when leaving a session
/// in-process. Compiled pipelines in `WarmedSet` remain valid for the process
/// and are preserved. The stand-ins drawn after a warm-up go too
/// (`HeldStandIns`), and so do the materials drawn as substitutes and the
/// forecast's read under way, with every pair the render world was asked
/// about. A pipeline still being compiled for them in the background lane
/// stays there (`lanes`).
pub(crate) fn abort(world: &mut World) {
    world.remove_resource::<PrewarmQueue>();
    world.remove_resource::<WarmingUp>();
    world.remove_resource::<Forecast>();
    kjk_game::light_mode::expect_area(AreaLight::default());
    let mut stand_ins = Vec::new();
    if let Some(warmup) = world.remove_resource::<Warmup>() {
        stand_ins.extend(warmup.stand_ins.into_iter().map(|(_, entity)| entity));
    }
    if let Some(mut drawing) = world.get_resource_mut::<HeldStandIns>() {
        let drawing = std::mem::take(&mut *drawing);
        stand_ins.extend(drawing.drawn.into_iter().flat_map(|drawn| drawn.stand_ins));
    }
    for entity in stand_ins {
        if let Ok(entity) = world.get_entity_mut(entity) {
            entity.despawn();
        }
    }
    if let Some(watch) = world.get_resource::<PipelineWatch>() {
        watch.clear();
    }
    if let Some(mut substitutes) = world.get_resource_mut::<Substitutes>() {
        substitutes.clear();
    }
    if let Some(compiled) = world.get_resource::<Compiled>() {
        compiled.note_warmed(false);
    }
    if let Some(mut seen) = world.get_resource_mut::<PrewarmInstallSeen>() {
        seen.0 = None;
    }
}

/// What `prewarm` and `prewarm_install` draw their stand-ins with.
struct PrewarmStands<'a, 'w, 's, 'm> {
    commands: &'a mut Commands<'w, 's>,
    meshes: &'a mut Assets<Mesh>,
    bindposes: &'a mut Assets<SkinnedMeshInverseBindposes>,
    materials: &'a mut WarmMaterials<'m>,
}

impl PrewarmStands<'_, '_, '_, '_> {
    /// Draws the pairs in `later` in the background lane, which no loading
    /// screen waits for.
    fn draw_later(
        &mut self,
        features: &kjk_game::scene_camera::SceneCameraFeatures,
        later: &[String],
        (drawing, watch): (&mut HeldStandIns, &PipelineWatch),
    ) {
        drawing.for_camera(self.commands, watch, features.pipeline_key());
        drawing.draw(self.commands, later, true, watch, |commands, pairs| {
            spawn_pair_stand_ins(
                commands,
                pairs,
                false,
                self.meshes,
                self.bindposes,
                self.materials,
            )
        });
    }

    /// Draws `pairs` through a camera of their own that carries the scene's
    /// camera features and draws into `target` (none: the window). The
    /// first `PREWARM_BATCH` pairs are drawn now, and `prewarm_more` draws
    /// the rest, a batch a frame. The pairs in `later` go in the background
    /// lane, and the pre-warm does not wait for them. `module` is the module
    /// the pairs are remembered for. Returns the camera.
    #[allow(clippy::too_many_arguments)]
    fn begin(
        mut self,
        compiled: &Compiled,
        features: &kjk_game::scene_camera::SceneCameraFeatures,
        target: Option<RenderTarget>,
        module: Option<String>,
        pairs: Vec<String>,
        include_ui: bool,
        phase: &'static str,
        (later, drawing, watch): (Vec<String>, &mut HeldStandIns, &PipelineWatch),
    ) -> Entity {
        self.draw_later(features, &later, (&mut *drawing, watch));
        // The area left may still draw some of the pairs in the background.
        let mut taken = drawing.take(self.commands, watch, |pair| {
            pairs.iter().any(|wanted| wanted == pair)
        });
        let new: Vec<String> = pairs
            .iter()
            .filter(|&pair| !taken.iter().any(|(held, _)| held == pair))
            .cloned()
            .collect();
        let first = new.len().min(PREWARM_BATCH);
        let mut spawned = spawn_pair_stand_ins(
            self.commands,
            &new[..first],
            include_ui,
            self.meshes,
            self.bindposes,
            self.materials,
        );
        spawned.append(&mut taken);
        if first < new.len() {
            self.commands
                .insert_resource(PrewarmQueue(new[first..].to_vec()));
        }
        let mut camera = self.commands.spawn((
            kjk_game::scene::camera_view(),
            Camera {
                // Render before the main menu's 3D backdrop (`order: -5`),
                // the scene's cameras and the UI (`order: 0`), so that a
                // pre-warm never clears over them.
                order: -10,
                ..default()
            },
            RenderLayers::layer(LAYER),
        ));
        if let Some(target) = target {
            camera.insert(target);
        }
        kjk_game::scene_camera::attach_camera_features(&mut camera, features);
        let camera = camera.id();
        spawned.push((String::new(), camera));
        let mut warmup = Warmup::begin(
            compiled,
            spawned,
            phase,
            false,
            features.pipeline_key(),
            pairs,
        );
        warmup.module = module;
        self.commands.insert_resource(warmup);
        self.commands.insert_resource(WarmingUp);
        camera
    }
}

/// While a module installs during play (an area change, or a save loaded in
/// play), the pairs remembered for it that this run has not drawn yet are
/// drawn behind the loading screen, as `prewarm` draws a session's. The
/// module is planned on a thread of its own for 200 to 350 ms, and the
/// render thread has little else to do meanwhile. On macOS the render
/// thread compiles each new pipeline before its frame ends: an area's took
/// 50 to 160 ms after its scene was spawned, and the loading screen waited
/// for them. The scene's warm-up (`start`) now finds them compiled. The
/// camera draws where the scene's cameras draw, with their features, so
/// that its pipelines are the ones the scene's meshes ask for.
#[allow(clippy::too_many_arguments)]
fn prewarm_install(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut bindposes: ResMut<Assets<SkinnedMeshInverseBindposes>>,
    mut materials: WarmMaterials,
    loading: Res<kjk_game::sim_host::Loading>,
    scene_cameras: Query<Option<&RenderTarget>, With<kjk_game::scene::FlyCamera>>,
    (compiled, warmup, warmed): (Option<Res<Compiled>>, Option<Res<Warmup>>, Res<WarmedSet>),
    features: kjk_game::scene_camera::SceneCameraFeatures,
    mut seen: ResMut<PrewarmInstallSeen>,
    (watch, mut drawing): (Res<PipelineWatch>, ResMut<HeldStandIns>),
) {
    // A new install under way: started, not committed yet.
    let Some(started) = loading
        .started
        .filter(|_| loading.active && loading.committed.is_none())
    else {
        return;
    };
    if seen.0 == Some(started) {
        return;
    }
    // With DLSS or FSR the pre-warm waits until the loading screen covers
    // the area left, 150 ms into the install. Its camera then cannot show in
    // the frames the player sees.
    if features.vendor_upscaler() && !kjk_game::lifecycle_view::screen_up(&loading) {
        return;
    }
    seen.0 = Some(started);
    // Only once a scene was warmed with the cameras the next one will have;
    // a session's first scene has `prewarm`.
    let Some(compiled) = compiled else {
        return;
    };
    let known = warmed.of(features.pipeline_key());
    let Some(known) = known.filter(|known| known.scene && warmup.is_none()) else {
        return;
    };
    let Some(store) = store::Store::open() else {
        return;
    };
    let mut pairs = remembered_pairs(&store, &loading.module);
    let mut made = remembered(&store, &made_pairs_key());
    pairs.retain(|pair| !known.lines.contains(pair));
    made.retain(|pair| !known.lines.contains(pair));
    info!(
        target: "pipelines",
        module = %loading.module,
        pairs = pairs.len(),
        "pipeline pre-warm (install): the module's remembered pairs not drawn yet"
    );
    let (pairs, later) = part_shown(Some(&loading.module), pairs, made);
    let Some(target) = scene_cameras
        .iter()
        .next()
        .filter(|_| !pairs.is_empty() || !later.is_empty())
    else {
        return;
    };
    let target = target.cloned();
    let mut stands = PrewarmStands {
        commands: &mut commands,
        meshes: &mut meshes,
        bindposes: &mut bindposes,
        materials: &mut materials,
    };
    if pairs.is_empty() {
        // The scene's camera draws these, so no camera is made for them.
        stands.draw_later(&features, &later, (&mut *drawing, &watch));
        return;
    }
    let camera = stands.begin(
        &compiled,
        &features,
        target,
        Some(loading.module.clone()),
        pairs,
        false,
        "pipeline pre-warm (install)",
        (later, &mut drawing, &watch),
    );
    commands.entity(camera).insert(PrewarmCamera);
}

/// Checks every pair line the warm-up writes by hand (`CORE_PAIRS`,
/// `DISMEMBER_PAIRS`, `CLOTH_PAIRS`) and every line of the creature basis
/// (`creature_basis`), in an area without weather and in one with it. Each
/// line must give a stand-in, and the stand-in's material must give back
/// the same line, word for word. A line that does not is a pipeline that
/// no real mesh draws with. Each line that is not a particle's or a wound
/// cap's must also test alpha exactly when its surface does
/// (`surface_tests_alpha`). A blended opaque head that does not was the
/// pipeline issue 1287's Mira waited 19 seconds for.
#[cfg(feature = "probes")]
pub(crate) fn core_pairs_probe() -> Result<String, String> {
    use bevy::ecs::system::SystemState;

    let mut world = World::new();
    world.init_resource::<Assets<Mesh>>();
    world.init_resource::<Assets<SkinnedMeshInverseBindposes>>();
    world.init_resource::<Assets<OdysseyMaterial>>();
    world.init_resource::<Assets<crate::saber_capsule::CapsuleMaterial>>();

    let area = |weather: bool| {
        let (spec, _) = parse_odyssey_pair(CORE_PAIRS[2])?;
        CreatureLight::of(WarmupSpec { weather, ..spec })
    };
    let lights = [area(false), area(true)]
        .into_iter()
        .collect::<Option<Vec<_>>>()
        .ok_or("the core skinned body line does not read as a creature's lighting")?;
    let pairs: Vec<String> = CORE_PAIRS
        .iter()
        .chain(&DISMEMBER_PAIRS)
        .chain(&CLOTH_PAIRS)
        .map(|s| (*s).to_string())
        .chain(lights.into_iter().flat_map(creature_basis))
        .collect();
    type StandInParams<'w, 's> = (
        Commands<'w, 's>,
        ResMut<'w, Assets<Mesh>>,
        ResMut<'w, Assets<SkinnedMeshInverseBindposes>>,
        WarmMaterials<'w>,
    );
    let mut state: SystemState<StandInParams<'_, '_>> = SystemState::new(&mut world);
    let spawned = {
        let (mut commands, mut meshes, mut bindposes, mut materials) = state
            .get_mut(&mut world)
            .map_err(|e| format!("system state: {e:?}"))?;
        spawn_pair_stand_ins(
            &mut commands,
            &pairs,
            false,
            &mut meshes,
            &mut bindposes,
            &mut materials,
        )
    };
    state.apply(&mut world);
    if spawned.len() != pairs.len() {
        return Err(format!(
            "spawned {} stand-ins for {} lines",
            spawned.len(),
            pairs.len()
        ));
    }
    let materials = world.resource::<Assets<OdysseyMaterial>>();
    for ((_, entity), line) in spawned.iter().zip(&pairs) {
        let handle = world
            .get::<MeshMaterial3d<OdysseyMaterial>>(*entity)
            .ok_or_else(|| format!("missing material on stand-in for {line}"))?;
        let mat = materials
            .get(&handle.0)
            .ok_or_else(|| format!("missing material asset for {line}"))?;
        let (spec, shape) =
            parse_odyssey_pair(line).ok_or_else(|| format!("{line:?} does not read"))?;
        let round_trip = format_odyssey_pair(mat.warmup_spec(), &shape.join(" "));
        if round_trip != *line {
            return Err(format!("round-trip mismatch: {round_trip:?} != {line:?}"));
        }
        if !spec.particles
            && !spec.wound_cap
            && spec.alpha_test != crate::material::surface_tests_alpha(spec.surface)
        {
            return Err(format!(
                "{line:?} tests alpha {}, but its surface tests it {}",
                spec.alpha_test,
                crate::material::surface_tests_alpha(spec.surface)
            ));
        }
    }
    Ok(format!(
        "{} hand-written and basis lines read, test alpha as their surfaces do, and round-trip",
        spawned.len()
    ))
}

/// Builds a stand-in for each skinning word, with and without joint data.
/// Only the shapes Bevy can draw are built, and each has a skin exactly
/// when it has joint data (`made_shape`).
#[cfg(feature = "probes")]
pub(crate) fn stand_in_skin_probe() -> Result<String, String> {
    let mut meshes = Assets::<Mesh>::default();
    let mut bindposes = Assets::<SkinnedMeshInverseBindposes>::default();
    let cases = [
        ("skinned", "position,normal,joints,weights", Some(true)),
        ("rigid", "position,normal", Some(false)),
        ("skinned", "position,normal,uv0,uv1,colour", None),
        ("rigid", "position,normal,joints,weights", None),
    ];
    let mut seen = Vec::new();
    for (word, attrs, expected) in cases {
        let made = made_shape("triangles", word, attrs, &mut meshes, &mut bindposes)
            .map(|(_, skin)| skin.is_some());
        seen.push(format!("{word} {attrs}: skin {made:?}"));
        if made != expected {
            return Err(format!(
                "expected skin {expected:?}, saw {}",
                seen.join("; ")
            ));
        }
    }
    Ok(seen.join("; "))
}

/// A creature made in play (issue 1287's Mira) waits out of sight while a
/// pair of its meshes has no compiled pipelines, but for 150 milliseconds
/// at most (`GRACE`). Her head's pipeline took 19 seconds on an NVIDIA L4,
/// and she was hidden all that time. A creature whose pairs are all
/// compiled shows in the frame it is spawned. One spawned while its scene's
/// warm-up runs waits for that warm-up, behind the loading screen.
#[cfg(feature = "probes")]
pub(crate) fn held_probe() -> Result<String, String> {
    let pairs = ["body".to_string(), "head".to_string()];
    let body_only = |pair: &str| pair == "body";
    let both = |_: &str| true;
    let first = (1, Duration::ZERO);
    let later = |millis: u64| (9, Duration::from_millis(millis));
    let cases: [(&str, Held, Held); 8] = [
        (
            "every pair compiled",
            held_step((&pairs, 2), first, false, both),
            Held::Show,
        ),
        (
            "the head's pair new",
            held_step((&pairs, 2), first, false, body_only),
            Held::Wait,
        ),
        (
            "the head's pair still compiling after 100 ms",
            held_step((&pairs, 2), later(100), false, body_only),
            Held::Wait,
        ),
        (
            "the head's pair compiled after 40 ms",
            held_step((&pairs, 2), later(40), false, both),
            Held::Show,
        ),
        (
            "the head's pair still compiling after 150 ms",
            held_step((&pairs, 2), later(150), false, body_only),
            Held::Show,
        ),
        (
            "a scene's warm-up under way after 3 s",
            held_step((&pairs, 2), later(3_000), true, body_only),
            Held::Wait,
        ),
        (
            "a scene's warm-up still under way after 30 s",
            held_step((&pairs, 2), later(30_000), true, body_only),
            Held::Show,
        ),
        (
            "no mesh read in its first frame",
            held_step((&pairs, 0), first, false, body_only),
            Held::Wait,
        ),
    ];
    let mut seen = Vec::new();
    for (what, got, want) in cases {
        if got != want {
            return Err(format!("{what}: {got:?}, should be {want:?}"));
        }
        seen.push(format!("{what}: {got:?}"));
    }
    Ok(seen.join("; "))
}

/// A stand-in's pair counts as compiled once all the pipelines of the
/// stand-in are (`HeldStandIns::settle`), while another stand-in's pipeline
/// still compiles. A pair whose pipeline failed does not count. Its
/// stand-in goes, and the pair is not drawn again. Only the stand-ins of
/// the compiled and the failed pairs go.
#[cfg(feature = "probes")]
pub(crate) fn settle_probe() -> Result<String, String> {
    let mut world = World::new();
    let [quick, slow, broken] = [(); 3].map(|()| world.spawn_empty().id());
    let watch = PipelineWatch::default();
    watch.ask(&[quick, slow, broken]);
    watch.mark_for_probe(quick, Outcome::Compiled);
    watch.mark_for_probe(broken, Outcome::Failed);
    let drawn = |pair: &str, stand_in: Entity| Drawn {
        pair: pair.into(),
        stand_ins: vec![stand_in],
        background: false,
    };
    let mut drawing = HeldStandIns {
        drawn: vec![
            drawn("body", quick),
            drawn("head", slow),
            drawn("eyes", broken),
        ],
        ..HeldStandIns::default()
    };
    let mut warmed = WarmedSet::default();
    let mut queue = bevy::ecs::world::CommandQueue::default();
    {
        let mut commands = Commands::new(&mut queue, &world);
        drawing.settle(&mut commands, &watch, &mut warmed);
    }
    queue.apply(&mut world);
    let warm: Vec<&String> = warmed.of_mut(None).lines.iter().collect();
    if warm != [&"body".to_string()] {
        return Err(format!(
            "the pairs counted as compiled are {warm:?}, not the body's"
        ));
    }
    let gone = |entity: Entity| world.get_entity(entity).is_err();
    if !gone(quick) || !gone(broken) || gone(slow) {
        return Err("the stand-ins that went are not the compiled and the failed pairs'".into());
    }
    if !drawing.drawing("head") || drawing.drawing("body") || drawing.drawing("eyes") {
        return Err("the head's pair is no longer drawn, or another pair still is".into());
    }
    {
        let mut commands = Commands::new(&mut queue, &world);
        drawing.draw(
            &mut commands,
            &["eyes".into()],
            false,
            &watch,
            |commands, _| vec![("eyes".into(), commands.spawn_empty().id())],
        );
    }
    queue.apply(&mut world);
    if drawing.drawing("eyes") {
        return Err("the pair that failed to compile is drawn again".into());
    }
    Ok("the body's pair is compiled and its stand-in gone, the eyes' failed and is not drawn again, the head's is still drawn".into())
}

/// A pair in the background lane that a warm-up needs is handed over with
/// its stand-in (`HeldStandIns::take`), which is urgent then. A pair is
/// drawn by one stand-in, however often it is asked for.
#[cfg(feature = "probes")]
pub(crate) fn take_probe() -> Result<String, String> {
    let mut world = World::new();
    let watch = PipelineWatch::default();
    let mut drawing = HeldStandIns::default();
    let mut queue = bevy::ecs::world::CommandQueue::default();
    let mut spawned = 0;
    let taken = {
        let mut commands = Commands::new(&mut queue, &world);
        for pairs in [
            &["body".to_string(), "fade".to_string()][..],
            &["fade".to_string()],
        ] {
            drawing.draw(&mut commands, pairs, true, &watch, |commands, pairs| {
                spawned += pairs.len();
                pairs
                    .iter()
                    .map(|pair| (pair.clone(), commands.spawn_empty().id()))
                    .collect()
            });
        }
        drawing.take(&mut commands, &watch, |pair| pair == "body")
    };
    queue.apply(&mut world);
    let [(pair, body)] = &taken[..] else {
        return Err(format!("{} stand-ins were handed over, not 1", taken.len()));
    };
    let fade = drawing.drawn.iter().flat_map(|drawn| &drawn.stand_ins);
    let in_background: Vec<bool> = std::iter::once(body)
        .chain(fade)
        .map(|&entity| world.get::<Background>(entity).is_some())
        .collect();
    if spawned != 2 || pair != "body" || in_background != [false, true] {
        return Err(format!(
            "{spawned} stand-ins were spawned, {pair}'s was handed over, and in the background are {in_background:?}"
        ));
    }
    Ok(
        "the body's stand-in was handed over as urgent, and the fade's stays in the background"
            .into(),
    )
}

/// The next session asks again for a pair behind a doorway whose pipeline was
/// still compiling when the last session ended (`warm_doorways`, `abort`).
/// Within a session, a pair is asked for once.
#[cfg(feature = "probes")]
pub(crate) fn doorway_again_probe() -> Result<String, String> {
    let mut world = World::new();
    world.init_resource::<Assets<Mesh>>();
    world.init_resource::<Assets<SkinnedMeshInverseBindposes>>();
    world.init_resource::<Assets<OdysseyMaterial>>();
    world.init_resource::<Assets<crate::saber_capsule::CapsuleMaterial>>();
    world.init_resource::<PipelineWatch>();
    world.init_resource::<WarmedSet>();
    world.init_resource::<HeldStandIns>();
    kjk_game::scene_camera::insert_features_for_probe(&mut world);
    let pair = CORE_PAIRS[0].to_string();
    let mut drawn = Vec::new();
    for ends in [false, true, false] {
        if ends {
            abort(&mut world);
        }
        // `doorway_view` names the pairs anew in every session.
        world.insert_resource(DoorwayPairs {
            now: [pair.clone()].into(),
            ..DoorwayPairs::default()
        });
        world
            .run_system_cached(warm_doorways)
            .map_err(|error| error.to_string())?;
        let drawing = world.resource::<HeldStandIns>();
        drawn.push(
            drawing
                .drawn
                .iter()
                .map(|drawn| drawn.stand_ins.len())
                .sum(),
        );
    }
    let pairs: [usize; 3] = [drawn[0], drawn[1], drawn[2]];
    if pairs != [1; 3] {
        return Err(format!(
            "the pair behind the doorway has {} stand-ins in the first session, {} in the next one and {} a frame later, not one each",
            pairs[0], pairs[1], pairs[2]
        ));
    }
    Ok(
        "the pair behind the doorway has a stand-in in the first session and one in the next"
            .into(),
    )
}

/// A creature shown after it waited (`show`) hangs under the scene's root,
/// where it would have been spawned, with the transform it was given, and
/// the hidden entity it waited under is gone.
#[cfg(feature = "probes")]
pub(crate) fn show_probe() -> Result<String, String> {
    let mut world = World::new();
    let root = world
        .spawn((Transform::IDENTITY, Visibility::Inherited))
        .id();
    let staging = world
        .spawn((
            ShowWhenCompiled {
                since: Instant::now(),
                frames: 0,
                remembered: false,
            },
            Transform::IDENTITY,
            Visibility::Hidden,
            ChildOf(root),
        ))
        .id();
    let placed = Transform::from_xyz(3.0, 0.0, -2.0);
    let body = world.spawn((placed, ChildOf(staging))).id();
    type Staged<'w, 's> = Query<
        'w,
        's,
        (Entity, Option<&'static ChildOf>, Option<&'static Children>),
        With<ShowWhenCompiled>,
    >;
    let shown = world.register_system(|mut commands: Commands, held: Staged| {
        for (staging, parent, models) in &held {
            show(&mut commands, staging, parent, models);
        }
    });
    world
        .run_system(shown)
        .map_err(|error| format!("show did not run: {error}"))?;
    let parent = world.get::<ChildOf>(body).map(ChildOf::parent);
    if parent != Some(root) {
        return Err(format!(
            "the body hangs under {parent:?}, not the root {root:?}"
        ));
    }
    if world.get_entity(staging).is_ok() {
        return Err("the hidden entity it waited under is still there".into());
    }
    if world.get::<Transform>(body) != Some(&placed) {
        return Err("the body's transform changed".into());
    }
    Ok("the body hangs under the scene's root with its transform".into())
}

/// Each forecast that is set is looked up in the store, also one set over
/// an earlier one. An area entered after the first, a save loaded in place
/// and a second session each set a forecast over the last one, and Bevy
/// keeps the old resource's added tick then, so a lookup on `is_added` saw
/// only the first area of a run.
#[cfg(feature = "probes")]
pub(crate) fn forecast_probe() -> Result<String, String> {
    let mut app = App::new();
    app.add_systems(Update, forecast.run_if(resource_exists::<Forecast>));
    let mut seen = Vec::new();
    for module in ["kjk-probe-first-area", "kjk-probe-second-area"] {
        app.insert_resource(Forecast::new(module, vec!["kjk_probe_creature".into()]));
        app.update();
        let forecast = app.world().resource::<Forecast>();
        seen.push(format!("{module}: wanted {}", forecast.wanted));
        if !forecast.wanted {
            return Err(format!("a forecast was not looked up: {}", seen.join("; ")));
        }
    }
    Ok(seen.join("; "))
}

/// A forecast notes how many templates were read after each read, so a
/// visit that ends before every template is read is followed by one that
/// goes on from there. Once every template is read, a later visit does not
/// want the reads.
#[cfg(feature = "probes")]
pub(crate) fn forecast_partial_probe() -> Result<String, String> {
    let module = "kjk-probe-partial";
    let templates = vec!["kjk_probe_first".to_string(), "kjk_probe_second".into()];
    let Some(store) = store::Store::open() else {
        return Ok("no store here, so nothing is noted".into());
    };
    let note = store.path(
        PAIRS,
        &forecast_key(&Forecast::new(module, templates.clone())),
    );
    let _ = std::fs::remove_file(&note);
    let mut app = App::new();
    app.add_systems(Update, forecast.run_if(resource_exists::<Forecast>));
    // Each visit: the forecast is looked up, then the first `read`
    // templates are read, and the visit ends.
    let mut visit = |read: usize| {
        app.insert_resource(Forecast::new(module, templates.clone()));
        app.update();
        let looked_up = app.world().resource::<Forecast>();
        let seen = (looked_up.wanted, looked_up.read());
        app.world_mut().resource_mut::<Forecast>().start_at(read);
        app.update();
        seen
    };
    let visits = [visit(1), visit(2), visit(2)];
    let _ = std::fs::remove_file(&note);
    let want = [(true, 0), (true, 1), (false, 2)];
    if visits != want {
        return Err(format!(
            "the visits wanted the reads and started at {visits:?}, not {want:?}"
        ));
    }
    Ok("the second visit goes on at the second template, and the third reads none".into())
}
