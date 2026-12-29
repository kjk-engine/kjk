//! The limit on what one frame uploads (`UPLOAD_PER_FRAME`), and the memory
//! each load takes: one line in the log when the loading screen
//! lifts and one more `SETTLED` later, so that a load that starts to need
//! much more memory than the area needs in play shows in every log.
//!
//! The peak is read by a thread of its own, every `EVERY`, because one frame
//! of a load can take seconds and allocate gigabytes that are free again
//! before the next frame. On Windows the numbers are the private bytes the
//! system has committed for the process, which the PC's page file must be
//! able to hold as well (`console::vitals::memory`).

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant};

use bevy::prelude::*;
use bevy::render::render_asset::{RenderAssetBytesPerFrame, take_late_uploads};

use crate::lifecycle_view::Picture;
use crate::sim_host::{Loading, SceneSwap};

const MIB: u64 = 1024 * 1024;

/// How often the thread reads the memory during a load.
const EVERY: Duration = Duration::from_millis(50);

/// How long after the loading screen the memory in play is read. The textures
/// and the meshes of the load are freed by then.
const SETTLED: Duration = Duration::from_secs(5);

/// How many bytes of meshes and textures one frame uploads to the graphics
/// card before the rest waits for the next frame. Each upload goes through a
/// copy in main memory that lives until the card has read it. Without a
/// limit, a new area is uploaded in two or three frames, and the copies of
/// all of its meshes and textures exist at once.
///
/// It holds only while the cameras do not see the new area yet (`limit`). Bevy
/// looks at an object once when it is first shown, and skips it for good when
/// its mesh is not on the graphics card in that frame. In play nothing may wait
/// for that reason: a change of the lighting makes all the plants and the sky's
/// box again in one frame.
const UPLOAD_PER_FRAME: usize = 256 * 1024 * 1024;

/// The highest memory seen while its thread runs, which is until it is
/// dropped.
struct Watch {
    peak: Arc<AtomicU64>,
    done: Arc<AtomicBool>,
    before: u64,
}

impl Watch {
    fn start() -> Option<Watch> {
        let before = console::memory()?.footprint;
        let peak = Arc::new(AtomicU64::new(before));
        let done = Arc::new(AtomicBool::new(false));
        let (seen, stop) = (peak.clone(), done.clone());
        std::thread::Builder::new()
            .name("load memory".into())
            .spawn(move || {
                while !stop.load(Ordering::Relaxed) {
                    if let Some(memory) = console::memory() {
                        seen.fetch_max(memory.footprint, Ordering::Relaxed);
                    }
                    std::thread::sleep(EVERY);
                }
            })
            .ok()?;
        Some(Watch { peak, done, before })
    }
}

impl Drop for Watch {
    fn drop(&mut self) {
        self.done.store(true, Ordering::Relaxed);
    }
}

/// The load being watched, and the area whose memory in play is still to be
/// read.
#[derive(Default)]
struct Loads {
    watch: Option<Watch>,
    lifted: Option<(String, Instant)>,
}

/// The graphics card's memory in use, for the end of a line, where the card
/// reports it.
fn card() -> String {
    crate::video_memory::latest().map_or_else(String::new, |(_, used)| {
        format!(", and {used} MiB of the graphics card")
    })
}

/// The most bytes a frame uploads while the limit holds (`UPLOAD_PER_FRAME`).
#[derive(Resource)]
struct Most(usize);

/// Limits the uploads from the frame that brings a new area in until its
/// picture is ready, which is when the cameras see it (`Picture::holds`). It
/// runs after both are known, so all that still waits then is uploaded in the
/// very frame that shows the area.
fn limit(
    loading: Option<Res<Loading>>,
    picture: Option<Res<Picture>>,
    most: Res<Most>,
    mut uploads: ResMut<RenderAssetBytesPerFrame>,
) {
    let is_unseen = loading
        .zip(picture)
        .is_some_and(|(loading, picture)| picture.holds(loading.committed));
    let most = is_unseen.then_some(most.0);
    if uploads.max_bytes != most {
        uploads.max_bytes = most;
    }
}

/// Has Bevy look again at the objects whose meshes were uploaded late, for the
/// views that looked at them before, such as a sun's shadow map
/// (`take_late_uploads`).
fn look_again(mut objects: Query<&mut Mesh3d>) {
    let late: std::collections::HashSet<AssetId<Mesh>> = take_late_uploads()
        .into_iter()
        .filter_map(|id| id.try_typed().ok())
        .collect();
    if late.is_empty() {
        return;
    }
    for mut mesh in &mut objects {
        if late.contains(&mesh.0.id()) {
            mesh.set_changed();
        }
    }
}

fn watch(loading: Option<Res<Loading>>, swap: Option<Res<SceneSwap>>, mut loads: Local<Loads>) {
    let Some(loading) = loading else {
        return;
    };
    if loading.active && loads.watch.is_none() {
        loads.watch = Watch::start();
        loads.lifted = None;
    }
    if !loading.active
        && let Some(watch) = loads.watch.take()
        && let Some(now) = console::memory()
    {
        // A session's first area loads under a screen that has no name.
        let module = match swap {
            Some(swap) if loading.module.is_empty() => swap.level.name().to_string(),
            _ => loading.module.clone(),
        };
        info!(
            target: "memory",
            "loading {module} took {} MiB at the peak, from {} MiB before to {} MiB after{}",
            watch.peak.load(Ordering::Relaxed).max(now.footprint) / MIB,
            watch.before / MIB,
            now.footprint / MIB,
            card(),
        );
        loads.lifted = Some((module, Instant::now()));
    }
    if let Some((module, _)) = loads.lifted.take_if(|(_, at)| at.elapsed() >= SETTLED)
        && let Some(now) = console::memory()
    {
        info!(target: "memory", "{module} takes {} MiB in play{}", now.footprint / MIB, card());
    }
}

pub struct LoadMemoryPlugin;

impl Plugin for LoadMemoryPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<RenderAssetBytesPerFrame>()
            .insert_resource(Most(UPLOAD_PER_FRAME))
            .add_systems(Last, (watch, limit, look_again));
    }
}

/// How many squares a side the pictures of `probes` have, and how many texels a
/// square.
#[cfg(feature = "probes")]
const SQUARES: u32 = 8;
#[cfg(feature = "probes")]
const TEXELS: u32 = 32;

/// `kjk sim probes --only "late uploads"`: many new meshes shown in one frame
/// are all drawn, although together they pass the upload limit. In play none of
/// them waits. Behind a loading screen they come one in each frame, and all of
/// them are in the picture afterwards. The same meshes with a limit that nobody
/// lifts and nobody follows up on are lost, which shows that the picture tells
/// the two apart. A machine with no graphics card passes with a line that says
/// so.
#[cfg(feature = "probes")]
pub fn probes() -> sim::probe::Checks {
    vec![("new_meshes_over_the_limit_are_drawn", late_uploads_probe())]
}

#[cfg(feature = "probes")]
fn late_uploads_probe() -> Result<String, String> {
    // With a graphics card this is an error, and the pictures are drawn.
    if let Ok(why) = crate::video_memory::ProbeDevice::with(None, |_| Err(String::new())) {
        return Ok(why);
    }
    let all = (SQUARES * SQUARES) as usize;
    let unguarded = drawn_squares(false, |world| {
        world.insert_resource(RenderAssetBytesPerFrame::new(1));
    })?;
    let in_play = drawn_squares(true, |_| {})?;
    let behind_a_screen = drawn_squares(true, |world| {
        // The picture of an install that nobody has looked at yet.
        world.insert_resource(Picture::default());
        world.insert_resource(Loading {
            active: true,
            committed: Some(Instant::now()),
            ..default()
        });
    })?;
    sim::probe::check(
        unguarded < all && in_play == all && behind_a_screen == all,
        format!(
            "of {all} squares, {in_play} are drawn in play, {behind_a_screen} behind a loading screen, and {unguarded} with a limit that nobody follows up on"
        ),
    )
}

/// How many of `SQUARES` by `SQUARES` squares a camera shows long after all of
/// them were put up in one frame, each with a mesh of its own. `is_guarded` is
/// whether the game's own limit runs, with one byte in place of its usual one.
/// `before` runs in the frame that puts the squares up, because the renderer
/// makes meshes of its own as it starts.
#[cfg(feature = "probes")]
fn drawn_squares(is_guarded: bool, before: impl FnOnce(&mut World)) -> Result<usize, String> {
    use bevy::camera::{RenderTarget, ScalingMode};
    use bevy::render::gpu_readback::{Readback, ReadbackComplete};
    use bevy::render::render_resource::{TextureFormat, TextureUsages};

    // Another picture's late meshes are none of this one's.
    let _ = take_late_uploads();
    let mut app = App::new();
    app.add_plugins(
        DefaultPlugins
            .set(WindowPlugin {
                primary_window: None,
                exit_condition: bevy::window::ExitCondition::DontExit,
                close_when_requested: false,
                ..default()
            })
            .set(bevy::render::RenderPlugin {
                synchronous_pipeline_compilation: true,
                ..default()
            })
            .disable::<bevy::log::LogPlugin>()
            .disable::<bevy::winit::WinitPlugin>(),
    );
    if is_guarded {
        app.add_plugins(LoadMemoryPlugin).insert_resource(Most(1));
    }
    let started = Instant::now();
    while app.plugins_state() == bevy::app::PluginsState::Adding {
        if started.elapsed() > Duration::from_secs(60) {
            return Err("the renderer did not start within 60 seconds".into());
        }
        bevy::tasks::tick_global_task_pools_on_main_thread();
    }
    app.finish();
    app.cleanup();

    let side = SQUARES * TEXELS;
    let mut target = Image::new_target_texture(side, side, TextureFormat::Rgba8UnormSrgb, None);
    target.texture_descriptor.usage |= TextureUsages::COPY_SRC;
    let target = app.world_mut().resource_mut::<Assets<Image>>().add(target);
    app.world_mut().spawn((
        Camera3d::default(),
        Camera {
            clear_color: ClearColorConfig::Custom(Color::BLACK),
            ..default()
        },
        RenderTarget::Image(target.clone().into()),
        Projection::Orthographic(OrthographicProjection {
            scaling_mode: ScalingMode::Fixed {
                width: SQUARES as f32,
                height: SQUARES as f32,
            },
            ..OrthographicProjection::default_3d()
        }),
        bevy::core_pipeline::tonemapping::Tonemapping::None,
        Msaa::Off,
        Transform::from_xyz(0.0, 0.0, 10.0),
    ));
    let white = StandardMaterial {
        base_color: Color::WHITE,
        unlit: true,
        ..default()
    };
    let white = (app.world_mut().resource_mut::<Assets<StandardMaterial>>()).add(white);
    for _ in 0..10 {
        app.update();
    }
    before(app.world_mut());
    let place = |at: u32| at as f32 + 0.5 - SQUARES as f32 / 2.0;
    for at in 0..SQUARES * SQUARES {
        let mesh = Mesh::from(Rectangle::new(0.8, 0.8));
        let mesh = app.world_mut().resource_mut::<Assets<Mesh>>().add(mesh);
        app.world_mut().spawn((
            Mesh3d(mesh),
            MeshMaterial3d(white.clone()),
            Transform::from_xyz(place(at % SQUARES), place(at / SQUARES), 0.0),
        ));
    }
    // One mesh comes in each frame behind the loading screen.
    for _ in 0..SQUARES * SQUARES + 20 {
        app.update();
    }
    let seen = Arc::new(std::sync::Mutex::new(Vec::<u8>::new()));
    let read = seen.clone();
    app.world_mut().spawn(Readback::texture(target)).observe(
        move |picture: On<ReadbackComplete>| {
            *read
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner) = picture.data.clone();
        },
    );
    let started = Instant::now();
    loop {
        app.update();
        let picture = seen
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if picture.len() == (side * side * 4) as usize {
            let red = |x: u32, y: u32| picture[((y * side + x) * 4) as usize];
            let middle = |square: u32| square * TEXELS + TEXELS / 2;
            return Ok((0..SQUARES * SQUARES)
                .filter(|at| red(middle(at % SQUARES), middle(at / SQUARES)) > 128)
                .count());
        }
        if started.elapsed() > Duration::from_secs(30) {
            return Err(format!("no picture came back, but {} bytes", picture.len()));
        }
    }
}
