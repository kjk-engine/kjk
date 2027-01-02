//! What the view draws of module installs (render side only; it reads the
//! presented snapshots and `sim_host::Loading`):
//!
//! - the loading screen while a module is planned: the game's own
//!   (`ui::screens::loading`, the campaign's own layout, with the module's
//!   loading image, a hint and the bar) where the screens are drawn. Where
//!   they are not (a run with no game screens), it is laid out in the 640 ×
//!   480 of KOTOR 1's `loadscreen.gui` for either game: the module's loading
//!   image over black, the progress bar (`PB_PROGRESS`, 238, 279, 164 ×
//!   22, filled with `bluefill` from the left) and no hint. It holds a
//!   moment once the module is in, and then until the new scene can be
//!   drawn whole (`PictureWait`), then this one fades, so the new scene appears
//!   settled. Behind it, the scene's cameras draw nothing of the new area
//!   until its pipelines are compiled (`hold_scene`);
//! - the doors, opening and closing as the sim has them: a door that
//!   changes state plays its `opening1`/`opening2` (or `closing`) clip
//!   (the first for a way its model has no clip for) from
//!   the snapshot it changed in, and holds the last frame; a door open when
//!   the scene is built stands at its opening's end.
//!
//! The loading screen is drawn by a camera of its own over the scene's
//! (ordered after it, not clearing, on a render layer nothing else is on),
//! so it needs no UI plugin and shows in headless captures too.

pub use crate::scene_view::{AssetsCounted, OverlayCamera, SceneCamera};
use std::collections::BTreeMap;
use std::time::Instant;

use bevy::camera::visibility::RenderLayers;
use bevy::camera::{OrthographicProjection, Projection, ScalingMode};
use bevy::ecs::system::StaticSystemParam;
use bevy::prelude::*;
use sim::Kind;
use sim::module::ObjectKind;

use crate::active_scenes::RenderCell;
use crate::doorway_walls::WallsBehind;
use crate::pipelines::{Compiled, WarmingUp};
use crate::scene::{self, Animator, DormantCell, PrimaryScene, SceneModel};
use crate::sim_host::{Loading, PresentedSnapshot, view_ms};
use crate::ui_view::Ui;
use crate::view_material::{OverlayLooks, Overlays, ViewMaterial};

/// The loading screen's layer, how long an in-game transition waits before
/// showing the full loading screen, and how long the fallback overlay fades.
const LAYER: usize = 7;
const HOLD: f32 = 0.0;
const LOADING_SCREEN_DELAY: f32 = 0.15;
const OVERLAY_FADE: f32 = 0.10;
/// `PB_PROGRESS` in `loadscreen.gui` (left, top, width, height).
const BAR: [f32; 4] = [238.0, 279.0, 164.0, 22.0];
/// The longest a new picture is waited for (seconds). A pipeline that
/// never compiles must not hold the loading screen up for ever.
const LONGEST_WAIT: f32 = 30.0;
/// The longest a new picture is waited for while a pass's pipeline is still
/// compiling (seconds). On a cold shader cache, with ray tracing on, one
/// can take about a minute.
const LONGEST_COMPILE: f32 = 120.0;
/// Seconds a new picture is waited for before the loading screen says that
/// shaders are being prepared. With a warm shader cache the picture is
/// ready well before that, so the line does not flash up.
const SHADER_NOTE: f32 = 1.0;
/// Render frames a new picture's meshes take to reach the render world and
/// ask for their pipelines when pipelines are still compiling, and when the
/// pipeline cache is already warm. The render world is up to two frames
/// behind, so the first frames counted may not show the picture yet.
const WAIT_FRAMES: u64 = 4;
const WAIT_FRAMES_WARM: u64 = 3;

/// Waits until the render world can draw a new picture whole. Bevy
/// compiles a render pipeline in the background the first time a mesh
/// needs it, and draws nothing with it until it is ready. On a cold shader
/// cache (the first run after an install or a driver update) that takes
/// seconds: a player saw a Taris area black but for a few doors and the
/// party for about 10 seconds after its loading screen had gone (162
/// pipelines compiled in 11.5 s). The picture is ready once a few render
/// frames have gone by, no pipeline warm-up (`warmup`) is under way, every
/// every pipeline asked for is compiled and no full-screen pass waits for
/// its pipeline (`Compiled::passes_ready`). It is also ready once
/// `LONGEST_WAIT` has passed after warm-up finishes with all passes settled,
/// or `LONGEST_COMPILE` while a warm-up or full-screen pass still waits.
pub(crate) struct PictureWait {
    since: Instant,
    settled_since: Option<Instant>,
    frame: u64,
}

impl PictureWait {
    pub(crate) fn begin(compiled: Option<&Compiled>) -> PictureWait {
        PictureWait {
            since: Instant::now(),
            settled_since: None,
            frame: compiled.map_or(0, Compiled::frames),
        }
    }

    /// Whether the picture can be shown. `warming`: a warm-up is under way.
    /// Without a renderer there is nothing to wait for.
    pub(crate) fn ready(&mut self, compiled: Option<&Compiled>, warming: bool) -> bool {
        let Some(compiled) = compiled else {
            return true;
        };
        let passes = compiled.passes_ready();
        if warming || !passes {
            self.settled_since = None;
            return self.waited() >= LONGEST_COMPILE;
        }
        let since = self.settled_since.get_or_insert_with(Instant::now);
        let settled_timeout = since.elapsed().as_secs_f32() >= LONGEST_WAIT;
        let drawn = if compiled.waiting() == 0 {
            compiled.frames() >= self.frame + WAIT_FRAMES_WARM && compiled.quiet_now()
        } else {
            compiled.frames() >= self.frame + WAIT_FRAMES && compiled.quiet()
        };
        drawn || settled_timeout || self.waited() >= LONGEST_COMPILE
    }

    /// Whether `LONGEST_COMPILE` has passed since the wait began.
    pub(crate) fn compile_timed_out(&self) -> bool {
        self.waited() >= LONGEST_COMPILE
    }

    /// Whether `LONGEST_WAIT` has passed since the wait began.
    pub(crate) fn timed_out(&self) -> bool {
        self.waited() >= LONGEST_WAIT
    }

    /// Seconds since the wait began.
    pub(crate) fn waited(&self) -> f32 {
        self.since.elapsed().as_secs_f32()
    }
}

/// Whether the world waits for the area a module's install put in to be
/// drawn whole. From the install's commit until the picture is ready
/// (`PictureWait`), the world's ticks are held (`sim_host::advance`, as
/// while a movie is up), so the area's scripts, conversations, fights and
/// timers start when the player can see them. A guest holds back telling
/// the host it has loaded meanwhile (`net_join`), and the host's world
/// waits for it as for any player still loading, at most its load wait.
/// Without a renderer nothing is waited for.
#[derive(Resource, Default)]
pub struct Picture {
    /// The commit the wait is for, the wait, and whether the picture was
    /// ready (it stays so for that commit).
    commit: Option<Instant>,
    wait: Option<PictureWait>,
    ready: bool,
}

impl Picture {
    /// Whether the world waits after the install `committed` (none: no
    /// install waits). A commit not yet looked at waits too, so no tick
    /// slips through before the first look.
    pub fn holds(&self, committed: Option<Instant>) -> bool {
        committed.is_some() && !(self.commit == committed && self.ready)
    }

    /// Looks at the picture after the install `committed`. With a
    /// renderer it is ready no sooner than the loading screen's first
    /// moment (`HOLD`), when the screen starts to lift (`settle`).
    fn observe(&mut self, committed: Option<Instant>, compiled: Option<&Compiled>, warming: bool) {
        if self.commit != committed {
            self.commit = committed;
            self.wait = committed.map(|_| PictureWait::begin(compiled));
            self.ready = false;
        }
        // The scene's cameras draw the area only once the warm-up is done
        // (`hold_scene`), so the render frames it needs are counted from
        // then.
        if warming && let Some(wait) = &mut self.wait {
            wait.frame = compiled.map_or(0, Compiled::frames);
        }
        if let (Some(wait), Some(committed)) = (&mut self.wait, committed)
            && !self.ready
        {
            let held = compiled.is_none() || committed.elapsed().as_secs_f32() >= HOLD;
            self.ready = held && wait.ready(compiled, warming);
        }
    }

    /// Whether the picture after the install `committed` is ready.
    fn ready(&self, committed: Instant) -> bool {
        self.commit == Some(committed) && self.ready
    }

    /// Whether the loading screen says that shaders are being prepared: the
    /// picture after the install `committed` is not ready and has been
    /// waited for `SHADER_NOTE` seconds or more.
    fn preparing(&self, committed: Option<Instant>) -> bool {
        committed.is_some()
            && self.commit == committed
            && !self.ready
            && (self.wait.as_ref()).is_some_and(|wait| wait.waited() >= SHADER_NOTE)
    }
}

/// What the picture waits for: the warm-up under way, and what the render
/// world has compiled.
type Drawing<'w> = (Option<Res<'w, WarmingUp>>, Option<Res<'w, Compiled>>);

/// Whether the render world is still compiling what a new scene draws
/// with: a warm-up is under way (`warmup`), a part of the scene waits for its
/// upload (`load_memory::UPLOAD_PER_FRAME`), or a full-screen pass that the
/// settings use found its pipeline still compiling
/// (`Compiled::passes_ready`).
fn compiling((warmup, compiled): &Drawing) -> bool {
    warmup.is_some()
        || bevy::render::render_asset::uploads_held() > 0
        || (compiled.as_ref()).is_some_and(|compiled| !compiled.passes_ready())
}

/// Looks at the picture after the last install, every frame. While the
/// loading screen covers it, macOS compiles its pipelines on several threads
/// (`compile_new_off_thread`): also those that no warm-up knew and that the
/// area asks for when it is first drawn, such as the grass's.
fn watch_picture(
    loading: Res<Loading>,
    mut picture: ResMut<Picture>,
    drawing: Drawing,
    scenes: Option<Res<scene::ActiveScenes>>,
) {
    // The new area is not spawned yet while the one left goes, so those
    // frames do not count as frames of its picture.
    let is_emptying = scenes.is_some_and(|scenes| scenes.is_emptying());
    let warming = is_emptying || compiling(&drawing);
    picture.observe(loading.committed, drawing.1.as_deref(), warming);
    let shown = (loading.committed).is_some_and(|committed| picture.ready(committed));
    let covered = loading.active && !shown;
    bevy::render::render_resource::compile_new_off_thread(
        covered || (drawing.1.as_ref()).is_some_and(|compiled| compiled.warming()),
    );
}

/// Whether the scene's cameras are currently held on `crate::pipelines::LAYER` while
/// pipelines compile (`hold_scene`). Other systems (such as `ray_structures`)
/// skip building per-frame acceleration structures while held.
#[derive(Resource, Default, Clone, Copy, Debug, PartialEq, Eq)]
pub struct SceneHold(pub bool);

/// A scene camera that sees only the warm-up's stand-ins, and the layers it
/// saw before (none: the scene's own).
#[derive(Component)]
struct Held(Option<RenderLayers>);

fn holding_scene(warming: bool, committed: Option<Instant>, picture: &Picture) -> bool {
    warming && committed.is_some_and(|committed| !picture.ready(committed))
}

/// While the loading screen waits for a new area and the area's pipeline
/// warm-up is under way (`warmup`), or a full-screen pass's pipeline still
/// compiles (`compiling`), the scene's cameras see only the warm-up's layer
/// (`crate::pipelines::LAYER`). They draw only the stand-ins, so the warm-up still
/// compiles every pipeline the area needs, and they draw nothing of the
/// area itself. The passes still run on them and ask for their pipelines.
/// On an RTX 4070 Ti SUPER under Vulkan, with an empty shader cache, the
/// graphics device was lost in 5 of 30 loads
/// when the cameras drew the area while 200 to 340 pipelines were still
/// compiling. The cameras see the area again once the warm-up is done and
/// the passes' pipelines are compiled and all of the area is uploaded, or once
/// the loading screen has waited its longest (`LONGEST_WAIT`, `LONGEST_COMPILE`). The
/// resolve then forgets the frames before (`temporal::TemporalCut`). A
/// camera that does not see the scene's layer, such as the screens' or the
/// HUD's, is left as it is.
fn hold_scene(
    mut commands: Commands,
    (loading, picture, drawing): (Res<Loading>, Res<Picture>, Drawing),
    mut scene_hold: Option<ResMut<SceneHold>>,
    cameras: Query<(Entity, Option<&RenderLayers>, Has<Held>), SceneCamera>,
    held: Query<(Entity, &Held)>,
    cut: Option<ResMut<crate::temporal::TemporalCut>>,
) {
    let hold = holding_scene(compiling(&drawing), loading.committed, &picture);
    if let Some(scene_hold) = scene_hold.as_deref_mut() {
        scene_hold.0 = hold;
    }
    if hold {
        let scene = RenderLayers::default();
        for (entity, layers, held) in &cameras {
            if held || layers.is_some_and(|layers| !layers.intersects(&scene)) {
                continue;
            }
            commands.entity(entity).insert((
                Held(layers.cloned()),
                RenderLayers::layer(crate::pipelines::LAYER),
            ));
        }
        return;
    }
    if held.is_empty() {
        return;
    }
    for (entity, Held(layers)) in &held {
        let mut camera = commands.entity(entity);
        camera.remove::<Held>();
        match layers {
            Some(layers) => camera.insert(layers.clone()),
            None => camera.remove::<RenderLayers>(),
        };
    }
    if let Some(mut cut) = cut {
        cut.0 = true;
    }
}

/// `kjk sim probes --only "area left goes"`: behind the loading
/// screen a new area is held back for a few frames after the one that takes the
/// old area down, and there is no primary cell meanwhile. A first area is not
/// held back, nor is one without a loading screen. An area that comes while
/// another is held back takes that one's place.
#[cfg(feature = "probes")]
pub fn area_left_probes() -> sim::probe::Checks {
    let waits_after = |areas: u32, covered: bool| {
        let mut scenes = scene::ActiveScenes::default();
        for _ in 0..areas {
            // The areas before this one are gone already.
            scenes.take_pending_teardowns();
            let cell = scenes.allocate_cell(None);
            scenes.replace_primary(cell, None, None, Box::default(), [0; 3]);
        }
        let mut waits = 0;
        loop {
            scenes.hold_back(covered);
            if waits == 100 || !scenes.is_emptying() || scenes.primary_cell().is_some() {
                break;
            }
            // The teardown runs right after the spawn (`spawn_cells`).
            scenes.take_pending_teardowns();
            waits += 1;
        }
        let shown = scenes.primary_cell().is_some() && scenes.len() == 1;
        if shown { waits } else { 100 }
    };
    let mut scenes = scene::ActiveScenes::default();
    let mut last = None;
    for _ in 0..3 {
        let cell = scenes.allocate_cell(None);
        scenes.replace_primary(cell, None, None, Box::default(), [0; 3]);
        scenes.hold_back(true);
        last = Some(cell);
    }
    scenes.hold_back(false);
    let takes_place = scenes.len() == 1 && scenes.primary_cell() == last;
    let (first, next, seen) = (
        waits_after(1, true),
        waits_after(2, true),
        waits_after(2, false),
    );
    vec![(
        "area_left_goes_before_the_new_one",
        sim::probe::check(
            first == 0 && (3..10).contains(&next) && seen == 0 && takes_place,
            format!(
                "a first area waits {first} frames, the next one {next}, and one without a loading screen {seen}; an area that comes meanwhile takes the place of the one held back {takes_place}"
            ),
        ),
    )]
}

/// `kjk sim probes --only "loading hold"`: when the world waits for the
/// picture after an install (`Picture::holds`), the rule `sim_host` holds
/// the world's ticks by.
#[cfg(feature = "probes")]
pub fn picture_probes() -> sim::probe::Checks {
    // An install a second ago, past the loading screen's first moment.
    let now = Instant::now();
    let committed = Some(
        now.checked_sub(std::time::Duration::from_secs(1))
            .unwrap_or(now),
    );
    let mut picture = Picture::default();
    let unseen = picture.holds(committed);
    let none = !picture.holds(None);
    // No renderer: ready at the first look.
    picture.observe(committed, None, false);
    let headless = !picture.holds(committed);
    let again = committed.map(|at| at + std::time::Duration::from_millis(1));
    let next = picture.holds(again);
    // A renderer that has drawn nothing yet: the world waits.
    let compiled = Compiled::default();
    let mut drawing = Picture::default();
    drawing.observe(committed, Some(&compiled), false);
    let waits = drawing.holds(committed);
    // Never drawn, it waits its longest and no more: `LONGEST_WAIT` once
    // warm-up is done and no pass waits for its pipeline, `LONGEST_COMPILE`
    // while a warm-up or pass still compiles.
    let settled = Compiled::passes_compiled();
    let mut stalled = Picture::default();
    stalled.observe(committed, Some(&settled), false);
    aged(&mut stalled, LONGEST_WAIT);
    stalled.observe(committed, Some(&settled), false);
    let capped = !stalled.holds(committed);
    let mut warming_settled = Picture::default();
    warming_settled.observe(committed, Some(&settled), true);
    aged(&mut warming_settled, LONGEST_WAIT);
    warming_settled.observe(committed, Some(&settled), true);
    let warming_waits = warming_settled.holds(committed);
    aged(&mut warming_settled, LONGEST_COMPILE - LONGEST_WAIT);
    warming_settled.observe(committed, Some(&settled), true);
    let warming_capped = !warming_settled.holds(committed);
    aged(&mut drawing, LONGEST_WAIT);
    drawing.observe(committed, Some(&compiled), true);
    let compiling_waits = drawing.holds(committed);
    aged(&mut drawing, LONGEST_COMPILE - LONGEST_WAIT);
    drawing.observe(committed, Some(&compiled), true);
    let compiling_capped = !drawing.holds(committed);
    vec![
        (
            "picture_holds_the_world",
            sim::probe::check(
                unseen && none && waits && next,
                format!(
                    "a commit not looked at holds {unseen}, no commit goes on {none}, a picture not drawn holds {waits}, the next commit holds {next}"
                ),
            ),
        ),
        (
            "picture_waits_within_bounds",
            sim::probe::check(
                headless
                    && capped
                    && warming_waits
                    && warming_capped
                    && compiling_waits
                    && compiling_capped,
                format!(
                    "no renderer goes on at once {headless}, the longest wait goes on {capped}, a warm-up with settled passes holds past it {warming_waits} and caps at {warming_capped}, a pass compiling holds past it {compiling_waits} and goes on after its own longest wait {compiling_capped}"
                ),
            ),
        ),
    ]
}

/// Moves the start of a picture's wait `seconds` back, as if it had been
/// waited for that much longer.
#[cfg(feature = "probes")]
fn aged(picture: &mut Picture, seconds: f32) {
    let delta = std::time::Duration::from_secs_f32(seconds);
    picture.wait = picture.wait.take().map(|wait| PictureWait {
        since: wait.since.checked_sub(delta).unwrap_or(wait.since),
        settled_since: wait
            .settled_since
            .map(|since| since.checked_sub(delta).unwrap_or(since)),
        ..wait
    });
}

pub struct LifecycleViewPlugin<H>(std::marker::PhantomData<fn() -> H>);

impl<H> Default for LifecycleViewPlugin<H> {
    fn default() -> Self {
        LifecycleViewPlugin(std::marker::PhantomData)
    }
}

impl<H: crate::model_spawn::RenderHub> Plugin for LifecycleViewPlugin<H> {
    fn build(&self, app: &mut App) {
        app.init_resource::<Overlay>()
            .init_resource::<GameScreen>()
            .init_resource::<Picture>()
            .init_resource::<SceneHold>()
            .init_resource::<Doors>()
            .add_systems(
                Update,
                (
                    (
                        watch_picture,
                        loading_screen::<H::Material>.before(console::ConsoleQueue),
                        game_screen,
                    )
                        .chain()
                        .run_if(resource_exists::<Loading>),
                    count_assets
                        .in_set(AssetsCounted)
                        .before(console::ConsoleQueue),
                    hold_scene
                        .after(watch_picture)
                        .after(crate::pipelines::WarmupStart)
                        .run_if(resource_exists::<Loading>),
                ),
            )
            .add_systems(
                PostUpdate,
                doors::<H>
                    .run_if(resource_exists::<PresentedSnapshot>)
                    .before(bevy::transform::TransformSystems::Propagate),
            );
    }
}

/// The loading screen's entities, while it is up.
#[derive(Resource, Default)]
struct Overlay {
    camera: Option<Entity>,
    /// Everything but the camera, and the fill bar.
    parts: Vec<Entity>,
    fill: Option<Entity>,
    /// The `Loading::images` the parts were built for.
    images: u32,
    /// The commit the fade is for, and when it began.
    fading: Option<(Instant, Instant)>,
}

/// A part of the loading screen.
#[derive(Component)]
struct OverlayPart;

/// Despawns any loading overlay entities and resets lifecycle view state when
/// returning to the main menu.
pub(crate) fn uninstall(world: &mut World) {
    let mut to_despawn: Vec<Entity> = world
        .query_filtered::<Entity, With<OverlayPart>>()
        .iter(world)
        .collect();
    if let Some(mut overlay) = world.get_resource_mut::<Overlay>() {
        if let Some(camera) = overlay.camera.take() {
            to_despawn.push(camera);
        }
        to_despawn.append(&mut overlay.parts);
        if let Some(fill) = overlay.fill.take() {
            to_despawn.push(fill);
        }
        *overlay = Overlay::default();
    }
    for entity in to_despawn {
        if let Ok(entity) = world.get_entity_mut(entity) {
            entity.despawn();
        }
    }
    if let Some(mut screen) = world.get_resource_mut::<GameScreen>() {
        screen.0 = false;
    }
    if let Some(mut picture) = world.get_resource_mut::<Picture>() {
        *picture = Picture::default();
    }
    if let Some(mut hold) = world.get_resource_mut::<SceneHold>() {
        hold.0 = false;
    }
    if let Some(mut doors) = world.get_resource_mut::<Doors>() {
        *doors = Doors::default();
    }
}

/// A quad in the screen's 640 × 480 layout (GUI pixels, top left origin),
/// `depth` over the ones below.
pub(crate) fn gui_quad(rect: [f32; 4], depth: f32) -> Transform {
    let [left, top, width, height] = rect;
    Transform::from_xyz(
        left + width / 2.0 - 320.0,
        240.0 - (top + height / 2.0),
        depth,
    )
    .with_scale(Vec3::new(width, height, 1.0))
}

/// The progress bar filled `done` (0 to 1) from the left.
fn bar_fill(done: f32) -> Transform {
    let [left, top, width, height] = BAR;
    gui_quad(
        [left, top, (width * done.clamp(0.0, 1.0)).max(0.01), height],
        2.0,
    )
}

/// Whether the loading screen shows: it comes up with its image once the
/// load exceeds `LOADING_SCREEN_DELAY` (so sub-150 ms in-game transitions
/// never flash the full screen), or immediately when handed over from the
/// menu/session loading screen.
/// Whether the loading screen of the install under way covers the area left.
pub fn screen_up(loading: &Loading) -> bool {
    up(loading, false)
}

fn up(loading: &Loading, already_open: bool) -> bool {
    loading.active
        && ((loading.screen
            && (already_open
                || loading.started.is_none_or(|started| {
                    started.elapsed().as_secs_f32() >= LOADING_SCREEN_DELAY
                })))
            || loading
                .started
                .is_none_or(|started| started.elapsed().as_secs_f32() >= 0.3))
}

/// Whether the game's loading screen is this view's to close.
#[derive(Resource, Default)]
struct GameScreen(bool);

/// A session just installed behind its own loading screen (`session_flow`):
/// the screen stays up, with the session's image and words, and is closed
/// as a module's is, once the area can be drawn whole (`settle`). Closed at
/// once, it showed the area black for seconds on a cold shader cache
/// (issue 410).
pub(crate) fn hand_over(world: &mut World) {
    if !world.contains_resource::<Loading>() {
        return;
    }
    let (image, status) = {
        let mut ui = world.resource_mut::<Ui>();
        let ui = &mut *ui;
        ui.stack.open("loading", &ui.vm);
        (ui.vm.session.image.clone(), ui.vm.session.status.clone())
    };
    let now = Instant::now();
    let mut loading = world.resource_mut::<Loading>();
    loading.active = true;
    loading.screen = true;
    loading.started = Some(now);
    loading.committed = Some(now);
    loading.image_name = image;
    loading.title = (!status.is_empty()).then_some(status);
    loading.progress = 1.0;
    world.insert_resource(GameScreen(true));
}

/// The game's own loading screen while a module installs, where the
/// screens are drawn (a session's start shows its own already). Its hint
/// line says that shaders are being prepared while the new area waits for
/// its pipelines (`Picture::preparing`).
fn game_screen(
    loading: Res<Loading>,
    ui: Option<ResMut<Ui>>,
    mut ours: ResMut<GameScreen>,
    picture: Res<Picture>,
) {
    let ours = &mut ours.0;
    let Some(mut ui) = ui.filter(|ui| ui.assets.is_some()) else {
        return;
    };
    let ui = &mut *ui;
    if !up(&loading, *ours) {
        if std::mem::take(&mut *ours) {
            ui.stack.close("loading");
        }
        return;
    }
    if !*ours && ui.stack.has("loading") {
        return;
    }
    let status = if picture.preparing(loading.committed) {
        ui::strings::PREPARING_SHADERS.to_string()
    } else {
        loading.title.clone().unwrap_or(String::new())
    };
    ui.vm.session = ui::vm::SessionView {
        status,
        image: loading.image_name.clone(),
        progress: Some(loading.progress),
        error: None,
        version: std::mem::take(&mut ui.vm.session.version),
        campaign: ui.vm.session.campaign,
    };
    // A guest's galaxy map goes with the world it was shown in (the host
    // travelled).
    ui.stack.close("galaxymap");
    ui.stack.sync("loading", true, &ui.vm);
    *ours = true;
}

/// Once the module is in: a moment, and then until the new scene can be
/// drawn whole (`Picture`), then the fade; the screen's alpha. A scene
/// already ready fades after the moment, as it always did. The world's
/// first tick in the new area comes as the fade begins.
fn settle(loading: &mut Loading, overlay: &mut Overlay, picture: &Picture, game: bool) -> f32 {
    let Some(committed) = loading.committed else {
        overlay.fading = None;
        return 1.0;
    };
    let fade = if !game && overlay.camera.is_some() {
        OVERLAY_FADE
    } else {
        0.0
    };
    let fading = match overlay.fading.filter(|(of, _)| *of == committed) {
        Some((_, fading)) => fading,
        None => {
            let held = committed.elapsed().as_secs_f32() >= HOLD;
            if !held || !picture.ready(committed) {
                return 1.0;
            }
            let ms = (committed.elapsed().as_secs_f32() * 1000.0).round();
            info!(target: "lifecycle", ms, "the loading screen lifts, the area drawn");
            let now = Instant::now();
            overlay.fading = Some((committed, now));
            now
        }
    };
    let since = fading.elapsed().as_secs_f32();
    if since >= fade {
        loading.active = false;
        loading.committed = None;
        overlay.fading = None;
        return 0.0;
    }
    (1.0 - since / fade).clamp(0.0, 1.0)
}

/// The loading screen, its parts drawn over whatever their camera's target
/// already shows, with the view material `M` (`ViewMaterial::overlay`).
#[allow(clippy::too_many_arguments)]
fn loading_screen<M: ViewMaterial>(
    commands: Commands,
    loading: ResMut<Loading>,
    ui: Option<Res<Ui>>,
    ours: Res<GameScreen>,
    overlay: ResMut<Overlay>,
    cameras: Query<(Entity, Option<&bevy::camera::RenderTarget>), SceneCamera>,
    (meshes, images): (ResMut<Assets<Mesh>>, ResMut<Assets<Image>>),
    (mut materials, drawn): (ResMut<Assets<M>>, Query<&'static MeshMaterial3d<M>>),
    transforms: Query<&mut Transform, With<OverlayPart>>,
    facts: (ResMut<console::DumpFacts>, ResMut<console::States>),
    picture: Res<Picture>,
) {
    let mut looks = Overlays::new(&mut materials, &drawn);
    let at = (cameras, meshes, images, transforms);
    loading_screen_with(
        commands,
        loading,
        (ui, ours),
        overlay,
        at,
        &mut looks,
        facts,
        picture,
    );
}

#[allow(clippy::too_many_arguments, clippy::type_complexity)]
fn loading_screen_with(
    mut commands: Commands,
    mut loading: ResMut<Loading>,
    (ui, ours): (Option<Res<Ui>>, Res<GameScreen>),
    mut overlay: ResMut<Overlay>,
    (cameras, mut meshes, mut images, mut transforms): (
        Query<(Entity, Option<&bevy::camera::RenderTarget>), SceneCamera>,
        ResMut<Assets<Mesh>>,
        ResMut<Assets<Image>>,
        Query<&mut Transform, With<OverlayPart>>,
    ),
    looks: &mut dyn OverlayLooks,
    (mut facts, mut states): (ResMut<console::DumpFacts>, ResMut<console::States>),
    picture: Res<Picture>,
) {
    let overlay = &mut *overlay;
    let game = ui.as_ref().is_some_and(|ui| ui.assets.is_some());
    // `wait loading_screen`: up, with the module's image.
    let drawn = if game {
        up(&loading, ours.0)
    } else {
        overlay.images == loading.images
    };
    let shown = loading.active && drawn && loading.image.is_some();
    states.0.insert("loading_screen".into(), shown);
    if game {
        settle(&mut loading, overlay, &picture, true);
    }
    if !loading.active || game {
        if overlay.camera.is_some() {
            for entity in overlay.parts.drain(..).chain(overlay.camera.take()) {
                commands.entity(entity).despawn();
            }
            overlay.fill = None;
        }
        return;
    }
    if overlay.camera.is_none() && !up(&loading, false) {
        return;
    }
    if overlay.camera.is_none() {
        let target = cameras
            .iter()
            .next()
            .and_then(|(_, target)| target.cloned());
        let mut camera = commands.spawn((
            crate::reshade::overlay_camera(),
            scene::over_world(10),
            Projection::Orthographic(OrthographicProjection {
                scaling_mode: ScalingMode::FixedVertical {
                    viewport_height: 480.0,
                },
                ..OrthographicProjection::default_3d()
            }),
            crate::scene::encoded_view(),
            Transform::from_xyz(0.0, 0.0, 100.0),
            RenderLayers::layer(LAYER),
            OverlayCamera,
        ));
        if let Some(target) = target {
            camera.insert(target);
        }
        overlay.camera = Some(camera.id());
        overlay.images = u32::MAX;
    }
    if overlay.images != loading.images {
        for entity in overlay.parts.drain(..) {
            commands.entity(entity).despawn();
        }
        let quad = meshes.add(Rectangle::new(1.0, 1.0));
        // Drawn as it is (the texture, or white, times the tint), blended by
        // the tint's alpha, over whatever its camera's target already shows.
        let mut part = |commands: &mut Commands,
                        (tint, texture): (Vec4, Option<Handle<Image>>),
                        transform: Transform,
                        overlay: &mut Overlay| {
            let mut entity = commands.spawn((
                Mesh3d(quad.clone()),
                transform,
                RenderLayers::layer(LAYER),
                OverlayPart,
            ));
            looks.overlay(&mut entity, tint, texture);
            let entity = entity.id();
            overlay.parts.push(entity);
            entity
        };
        // Black to the screen's edges, whatever its shape.
        let backdrop = Transform::from_xyz(0.0, 0.0, 0.0).with_scale(Vec3::new(8000.0, 960.0, 1.0));
        part(
            &mut commands,
            (Vec4::new(0.0, 0.0, 0.0, 1.0), None),
            backdrop,
            overlay,
        );
        if let Some(texture) = &loading.image {
            let image = images.add(scene::image(texture));
            // Its rows are stored bottom to top (TPC): turned over.
            let mut place = gui_quad([0.0, 0.0, 640.0, 480.0], 1.0);
            place.scale.y = -place.scale.y;
            part(&mut commands, (Vec4::ONE, Some(image)), place, overlay);
        }
        let bar = loading
            .bar
            .as_ref()
            .map(|texture| images.add(scene::image(texture)));
        // Without the bar's art, the bar is filled with the game's
        // interface colour.
        let fill_color = if bar.is_some() {
            Vec4::ONE
        } else {
            let campaign = ui.as_ref().and_then(|ui| ui.vm.session.campaign);
            let palette = campaign.map_or_else(ui::paint::Palette::k1, ui::paint::Palette::of);
            let [r, g, b] = palette.base;
            Vec4::new(r, g, b, 1.0)
        };
        let fill = part(
            &mut commands,
            (fill_color, bar),
            bar_fill(loading.progress),
            overlay,
        );
        overlay.fill = Some(fill);
        overlay.images = loading.images;
    }
    if facts.wanted() {
        facts.0.insert(
            "loading_screen".into(),
            serde_json::json!({
                "module": loading.module,
                "title": loading.title,
                "image": loading.image.as_ref().map(|image| [image.width, image.height]),
                "progress": loading.progress,
            }),
        );
    }
    // The bar fills from the left.
    if let Some(Ok(mut transform)) = overlay.fill.map(|fill| transforms.get_mut(fill)) {
        *transform = bar_fill(loading.progress);
    }
    if loading.committed.is_some() {
        let alpha = settle(&mut loading, overlay, &picture, false);
        looks.fade(&overlay.parts, alpha);
    }
}

/// How many meshes, images and materials are loaded: a module left must
/// take its own with it (`dump` shows them).
/// The other materials and the shaders are counted too: one that grows with
/// every load or area change is kept by something the session holds on to
/// (issue 445). The rendering hub adds the count of its own materials after
/// it (`AssetsCounted`).
fn count_assets(
    meshes: Res<Assets<Mesh>>,
    images: Res<Assets<Image>>,
    others: OtherAssets,
    mut facts: ResMut<console::DumpFacts>,
) {
    if !facts.wanted() {
        return;
    }
    let (haze, blur, ui, standard, shaders) = others;
    let len = |assets: Option<usize>| assets.unwrap_or(0);
    facts.0.insert(
        "assets".into(),
        serde_json::json!({
            "meshes": meshes.len(),
            "images": images.len(),
            "heat_haze_materials": len(haze.map(|assets| assets.len())),
            "speed_blur_materials": len(blur.map(|assets| assets.len())),
            "ui_materials": len(ui.map(|assets| assets.len())),
            "standard_materials": len(standard.map(|assets| assets.len())),
            "shaders": len(shaders.map(|assets| assets.len())),
        }),
    );
}

/// The assets `count_assets` counts besides meshes and images, where their
/// plugins run.
type OtherAssets<'w> = (
    Option<Res<'w, Assets<crate::heat_haze::HeatHazeMaterial>>>,
    Option<Res<'w, Assets<crate::speed_blur::SpeedBlurMaterial>>>,
    Option<Res<'w, Assets<crate::ui_material::UiMaterial>>>,
    Option<Res<'w, Assets<StandardMaterial>>>,
    Option<Res<'w, Assets<Shader>>>,
);

/// A door of the scene, animated as the sim has it.
struct DoorAnim {
    object: u32,
    /// Its opening (1, 2) and closing (1, 2) clips on its nodes.
    opening: [Option<Animator>; 2],
    closing: [Option<Animator>; 2],
    /// Played in place of opening once blows break it.
    busted: Option<Animator>,
    broken: bool,
    state: u8,
    /// The state before the last change, and when it changed (sim ms);
    /// `None` for a door that has not moved since the scene was built.
    from: u8,
    since: Option<f64>,
    /// The scene's model, what its clips key on its meshes, and those
    /// meshes' materials, once it has played (a force field fades by
    /// alpha as it opens: Onderon's palace, `DOR_OND05`).
    model: usize,
    fx: Option<std::sync::Arc<crate::model_fx::ModelFx>>,
    lit: Option<Vec<crate::model_fx::Lit>>,
}

/// The doors of the shown scene, and those of the scenes that the player sees through a doorway
/// (`doorways`).
#[derive(Resource, Default)]
struct Doors {
    shown: Vec<DoorAnim>,
    behind: BTreeMap<RenderCell, Vec<DoorAnim>>,
    /// The cell of `shown`, and the `SceneSwap::generation` of it.
    of: Option<RenderCell>,
    generation: u32,
}

/// Open state `state`'s clip of a door's two (opening or closing): the
/// first for a way the model has no clip for.
fn way(clips: &[Option<Animator>; 2], state: u8) -> Option<&Animator> {
    clips[usize::from(state - 1).min(1)]
        .as_ref()
        .or(clips[0].as_ref())
}

/// Door `object`'s state in `snapshot`, and whether blows broke it
/// (`sim::objects`), or `None` once the door is destroyed and gone from the
/// world so its pose is left alone until hidden.
fn door_state(
    snapshot: &sim::Snapshot,
    instances: &sim::Instances,
    object: u32,
) -> Option<(u8, bool)> {
    let entity = snapshot
        .entities
        .iter()
        .find(|entity| entity.kind == Kind::Object(ObjectKind::Door, object))?;
    let state = entity.object.unwrap_or(sim::ObjectState::default());
    let broken = instances
        .of_entity(entity)
        .is_some_and(|facts| state.broken(facts));
    Some((state.state, broken))
}

/// The models of the shown scene, and those of the hidden ones.
type DoorModels<'w, 's> = (
    Query<'w, 's, &'static SceneModel, Without<DormantCell>>,
    Query<'w, 's, &'static SceneModel, With<DormantCell>>,
);

/// What a door's keyed alpha is shown through: its meshes' materials, and
/// the animated materials' slots where the material plugin runs.
#[allow(clippy::too_many_arguments)]
fn doors<H: crate::model_spawn::RenderHub>(
    primary: PrimaryScene,
    swap: Option<Res<crate::sim_host::SceneSwap>>,
    presented: Res<PresentedSnapshot>,
    models: DoorModels,
    transforms: Query<&mut Transform>,
    mut looks: StaticSystemParam<H::Looks>,
    doors: ResMut<Doors>,
    last_rev: Local<u64>,
    behind: Option<Res<WallsBehind>>,
) {
    let looks = <H::Looks as crate::model_spawn::LooksParam>::looks(&mut looks);
    doors_with(
        primary, swap, presented, models, transforms, looks, doors, last_rev, behind,
    )
}

#[allow(clippy::too_many_arguments)]
fn doors_with(
    primary: PrimaryScene,
    swap: Option<Res<crate::sim_host::SceneSwap>>,
    presented: Res<PresentedSnapshot>,
    (models, hidden): DoorModels,
    mut transforms: Query<&mut Transform>,
    looks: &mut dyn crate::model_fx::FxLooks,
    mut doors: ResMut<Doors>,
    mut last_rev: Local<u64>,
    behind: Option<Res<WallsBehind>>,
) {
    let (Some(scene), Some(swap)) = (primary.get(), swap) else {
        return;
    };
    let doors = &mut *doors;
    let primary_cell = primary.cell();
    let current = presented.0.current();
    let state = DoorStates::of(&swap.level, current);
    let rev = primary.rev();
    if *last_rev != rev {
        *last_rev = rev;
        // After a step through a doorway, the doors of both scenes go on.
        let is_step = swap.step_since(doors.generation).is_some();
        let was = std::mem::take(&mut doors.shown);
        let kept = primary_cell.and_then(|cell| doors.behind.remove(&cell));
        if let Some(before) = doors.of.filter(|_| is_step) {
            doors.behind.insert(before, was);
        } else {
            doors.behind.clear();
        }
        doors.shown = match kept.filter(|_| is_step) {
            Some(kept) => kept,
            None => bind_doors(scene, models_of(&models, primary_cell), &state),
        };
        (doors.of, doors.generation) = (primary_cell, swap.generation);
    }
    let now = view_ms(&presented.0);
    let nodes = |door: &DoorAnim| {
        (models.iter())
            .find(|model| model.index == door.model)
            .map(|model| &model.nodes)
    };
    for door in &mut doors.shown {
        door.animate((scene, &nodes), &state, now, (&mut transforms, &mut *looks));
    }
    let seen = primary.scenes().zip(behind.as_deref());
    let seen: Vec<_> = seen
        .into_iter()
        .flat_map(|(scenes, behind)| behind.scenes(scenes))
        .collect();
    (doors.behind).retain(|cell, _| seen.iter().any(|(entry, ..)| entry.cell == *cell));
    for (entry, _, behind) in seen {
        let state = DoorStates::of(behind.walls().0, behind.snapshot());
        let its = || models_of(&hidden, Some(entry.cell));
        let doors = (doors.behind.entry(entry.cell))
            .or_insert_with(|| bind_doors(&entry.scene, its(), &state));
        let nodes = |door: &DoorAnim| {
            its()
                .find(|(index, _)| *index == door.model)
                .map(|(_, nodes)| nodes)
        };
        for door in doors {
            door.animate(
                (&entry.scene, &nodes),
                &state,
                now,
                (&mut transforms, &mut *looks),
            );
        }
    }
}

/// The models of the scene of `cell`: their indices and their nodes.
fn models_of<'a, F: bevy::ecs::query::QueryFilter>(
    models: &'a Query<&'static SceneModel, F>,
    cell: Option<RenderCell>,
) -> impl Iterator<Item = (usize, &'a Vec<Entity>)> {
    (models.iter())
        .filter(move |model| Some(model.cell) == cell)
        .map(|model| (model.index, &model.nodes))
}

/// The doors as one snapshot has them.
struct DoorStates<'a> {
    snapshot: &'a sim::Snapshot,
    instances: sim::Instances,
}

impl<'a> DoorStates<'a> {
    fn of(level: &sim::Level, snapshot: &'a sim::Snapshot) -> Self {
        DoorStates {
            snapshot,
            instances: sim::Instances::in_snapshot(level, snapshot),
        }
    }

    fn get(&self, object: u32) -> Option<(u8, bool)> {
        door_state(self.snapshot, &self.instances, object)
    }
}

/// The doors of `scene`, whose spawned models are `models`, each one as `states` has it now.
fn bind_doors<'a>(
    scene: &crate::viewer::LoadedScene,
    models: impl Iterator<Item = (usize, &'a Vec<Entity>)>,
    states: &DoorStates,
) -> Vec<DoorAnim> {
    let nodes: BTreeMap<usize, &Vec<Entity>> = models.collect();
    let bound = |door: &crate::viewer::DoorView| {
        let nodes = nodes.get(&door.model)?;
        let placed = &scene.models[door.model];
        let bind = |clip: &Option<std::sync::Arc<asset_odyssey::anim::AnimationIr>>| {
            clip.as_ref()
                .and_then(|clip| scene::animator(placed, clip, nodes))
        };
        let (state, broken) = states.get(door.object).unwrap_or((0, false));
        Some(DoorAnim {
            object: door.object,
            opening: [bind(&door.opening[0]), bind(&door.opening[1])],
            closing: [bind(&door.closing[0]), bind(&door.closing[1])],
            busted: bind(&door.busted),
            broken,
            state,
            from: 0,
            since: None,
            model: door.model,
            fx: door.fx.clone(),
            lit: None,
        })
    };
    scene.doors.iter().filter_map(bound).collect()
}

impl DoorAnim {
    /// Poses the door as `states` has it at `now` (sim ms), and keys its meshes. `nodes` finds the
    /// nodes of its model in the scene.
    #[allow(clippy::type_complexity)]
    fn animate<'a>(
        &mut self,
        (scene, nodes): (
            &crate::viewer::LoadedScene,
            &dyn Fn(&DoorAnim) -> Option<&'a Vec<Entity>>,
        ),
        states: &DoorStates,
        now: f64,
        (transforms, looks): (
            &mut Query<&mut Transform>,
            &mut dyn crate::model_fx::FxLooks,
        ),
    ) {
        let Some((state, broken)) = states.get(self.object) else {
            return;
        };
        // Broken where it stood open: its `busted` from now.
        if broken != self.broken || state != self.state {
            self.since = Some(states.snapshot.time_ms as f64);
        }
        self.broken = broken;
        if state != self.state {
            self.from = self.state;
            self.state = state;
        }
        let seconds = self
            .since
            .map_or(f32::MAX, |since| ((now - since) / 1000.0) as f32);
        let clip = match self.state {
            0 if self.from > 0 => self.since.and(way(&self.closing, self.from)),
            0 => None,
            _ if self.broken && self.busted.is_some() => self.busted.as_ref(),
            state => way(&self.opening, state),
        };
        let shown = clip.map(|animator| {
            let at = seconds.clamp(0.0, animator.length());
            (animator.clip_name(), at)
        });
        match clip {
            Some(animator) => animator.pose(seconds.clamp(0.0, animator.length()), transforms),
            None if self.state == 0 => {
                for animator in self.opening.iter().flatten() {
                    animator.rest(transforms);
                }
            }
            None => {}
        }
        // Its meshes' alpha as the clip keys it, once it has moved or stands
        // open; a door never moved draws as its model is.
        let Some(fx) = self.fx.clone().filter(|fx| !fx.surfaces.is_empty()) else {
            return;
        };
        let placed = &scene.models[self.model];
        if self.lit.is_none() && shown.is_some() {
            self.lit = nodes(self).and_then(|nodes| {
                looks.own_materials(
                    (&fx, &placed.ir, nodes),
                    &crate::model_fx::glows(&placed.ir, &scene.textures),
                )
            });
        }
        for lit in self.lit.iter_mut().flatten() {
            match &shown {
                Some((name, at)) => lit.key(&fx, name, *at),
                None => lit.reset(&placed.ir),
            }
            looks.show(lit);
        }
    }
}

/// No door of a check keys its look.
#[cfg(feature = "probes")]
struct NoLooks;

#[cfg(feature = "probes")]
impl crate::model_fx::FxLooks for NoLooks {
    fn own_materials(
        &mut self,
        _: (
            &crate::model_fx::ModelFx,
            &asset_odyssey::model::ModelIr,
            &[Entity],
        ),
        _: &[usize],
    ) -> Option<Vec<crate::model_fx::Lit>> {
        None
    }

    fn show(&mut self, _: &crate::model_fx::Lit) {}

    fn fade(&mut self, _: &[Entity], _: f32) -> bool {
        false
    }

    fn sides(
        &mut self,
        _: &[Entity],
        _: &[crate::model_fx::Lit],
        _: bool,
        _: (f32, f32),
    ) -> crate::fx_model::SidesSet {
        crate::fx_model::SidesSet::Waiting
    }

    fn change_spray(
        &mut self,
        _: &crate::model_fx::EffectMaterial,
        _: crate::model_fx::SprayChange,
    ) {
    }
}

/// The system that moves the doors, for the checks of the doorways.
#[cfg(feature = "probes")]
pub(crate) fn doors_of_a_check(world: &mut World) -> bevy::ecs::system::SystemId {
    world.init_resource::<Doors>();
    world.register_system(
        |primary: PrimaryScene,
         swap: Option<Res<crate::sim_host::SceneSwap>>,
         presented: Res<PresentedSnapshot>,
         models: DoorModels,
         transforms: Query<&mut Transform>,
         doors: ResMut<Doors>,
         last_rev: Local<u64>,
         behind: Option<Res<WallsBehind>>| {
            doors_with(
                primary,
                swap,
                presented,
                models,
                transforms,
                &mut NoLooks,
                doors,
                last_rev,
                behind,
            );
        },
    )
}

#[cfg(feature = "probes")]
pub fn scene_hold_probes() -> sim::probe::Checks {
    use sim::probe::check;
    let now = Instant::now();
    let committed = Some(
        now.checked_sub(std::time::Duration::from_secs(1))
            .unwrap_or(now),
    );
    let mut picture = Picture::default();
    let initial_false = !SceneHold::default().0;
    let uncommitted_false = !holding_scene(true, None, &picture);
    let committed_warming_true = holding_scene(true, committed, &picture);
    let stopped_warming_false = !holding_scene(false, committed, &picture);
    picture.observe(committed, None, false);
    let ready_false = !holding_scene(true, committed, &picture);
    let ok = initial_false
        && uncommitted_false
        && committed_warming_true
        && stopped_warming_false
        && ready_false;
    // The loading screen's line about shaders: not at first, after
    // `SHADER_NOTE` seconds of waiting, and not once the picture is ready.
    let compiled = Compiled::default();
    let mut waiting = Picture::default();
    waiting.observe(committed, Some(&compiled), true);
    let silent_at_first = !waiting.preparing(committed);
    aged(&mut waiting, SHADER_NOTE);
    let told = waiting.preparing(committed);
    aged(&mut waiting, LONGEST_COMPILE);
    waiting.observe(committed, Some(&compiled), true);
    let silent_when_ready = !waiting.preparing(committed);
    vec![
        (
            "scene_hold_follows_warmup_and_picture_ready",
            check(
                ok,
                format!(
                    "initial={initial_false} uncommitted={uncommitted_false} warming={committed_warming_true} stopped={stopped_warming_false} ready={ready_false}"
                ),
            ),
        ),
        (
            "loading_screen_tells_of_shaders_after_a_second",
            check(
                silent_at_first && told && silent_when_ready,
                format!(
                    "silent at first {silent_at_first}, told after {SHADER_NOTE} s {told}, silent once ready {silent_when_ready}"
                ),
            ),
        ),
    ]
}
