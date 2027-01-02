//! The video effect scripts enable (`EnableVideoEffect`,
//! `DisableVideoEffect`), or this player's body's effects give (TSL's
//! Force Sight and Fury; render side only: it reads the presented
//! snapshots' `sim::Snapshot::video_effect_for`, a `videoeffects.2da` row),
//! or the conversation's lines' cameras show (`CamVidEffect`, `LineEffect`,
//! over the others while the conversation shows one): a pass over the scene
//! camera's frame, after the scene and before the fade, the loading screen
//! and the screens over it.
//!
//! A row's columns: `enablesaturation` grades the frame, each pixel's
//! colour pulled toward its grey by `saturation` (0 grey, 1 as drawn) and
//! then multiplied by `modulationred`/`green`/`blue` (TSL's `_pc` columns;
//! its `_xbox` ones are the console's); `enablescannoise` adds film noise,
//! the game's procedural `filmnoisetex` (a 32 × 32 random texture whose TXI
//! scales each channel to 0.02), over it. The grey weighs the channels by
//! the weights TSL's executable carries (0.3086, 0.6094, 0.0820: a
//! saturation matrix), and the frame is graded in its stored (encoded)
//! values, as the game's framebuffer was. [verify in the game: the noise's
//! scale on the screen (here one texel a pixel, new each frame) and that it
//! is added after the grade.] TSL's Force views (`enableclairvoyance`,
//! `enableforcesight`, `enableclairvoyancefull`, `enablefury`: clairvoyance,
//! Force Sight, the freelooks of Visas and Kreia, Fury) are not drawn.

use std::collections::HashMap;
use std::sync::Arc;

use crate::shader_checks::load_internal_asset;
use bevy::asset::uuid_handle;
use bevy::core_pipeline::{Core3d, Core3dSystems, FullscreenShader};
use bevy::prelude::*;
use bevy::render::diagnostic::RecordDiagnostics;
use bevy::render::extract_component::{ExtractComponent, ExtractComponentPlugin};
use bevy::render::render_resource::binding_types::{sampler, texture_2d, uniform_buffer_sized};
use bevy::render::render_resource::{
    BindGroup, BindGroupEntries, BindGroupLayoutDescriptor, BindGroupLayoutEntries, Buffer,
    BufferDescriptor, BufferUsages, CachedRenderPipelineId, ColorTargetState, ColorWrites,
    FilterMode, FragmentState, Operations, PipelineCache, RenderPassColorAttachment,
    RenderPassDescriptor, RenderPipelineDescriptor, Sampler, SamplerBindingType, SamplerDescriptor,
    ShaderStages, TextureFormat, TextureSampleType, TextureViewId,
};
use bevy::render::renderer::{RenderContext, RenderDevice, RenderQueue, ViewQuery};
use bevy::render::view::{ExtractedView, RetainedViewEntity, ViewTarget};
use bevy::render::{Render, RenderApp, RenderStartup, RenderSystems};
use fmt_odyssey::twoda::TwoDa;

use crate::fade_view::{FadeCamera, FadeSet};
use crate::lifecycle::Installer;
use crate::lifecycle_view::SceneCamera;
use crate::sim_host::{PresentedSnapshot, SceneSwap};
use sim::combat::passive::Game;

const SHADER: Handle<Shader> = uuid_handle!("3c9e1f57-8b42-4d6a-a0f3-5e7b2c19d846");

/// How strong the film noise is on each channel (`filmnoisetex.txi`'s
/// `channelscale`).
const NOISE: f32 = 0.02;

/// A `videoeffects.2da` row as the pass draws it.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Row {
    /// The saturation (0 grey, 1 as drawn) and the modulation, where the
    /// row grades the frame.
    grade: Option<(f32, [f32; 3])>,
    noise: bool,
    /// Force-view blur strength (0 none, up to 1.0 full Force Sight / clairvoyance).
    blur: f32,
    /// 1.0 weights blur toward screen edges (clairvoyance / fury), 0.0 uniform.
    vignette_blur: f32,
}

impl Row {
    fn read(table: &TwoDa, row: usize) -> Row {
        // TSL's PC columns carry `_pc`; K1's have no suffix.
        let float = |column: &str| {
            table
                .float(row, &format!("{column}_pc"))
                .or_else(|| table.float(row, column))
                .unwrap_or(0.0)
        };
        let on = |column: &str| table.int(row, column).is_some_and(|value| value != 0);
        let clairvoyance = on("enableclairvoyance");
        let clairvoyance_full = on("enableclairvoyancefull");
        let forcesight = on("enableforcesight");
        let fury = on("enablefury");
        let blur = if clairvoyance_full || forcesight {
            1.0
        } else if clairvoyance {
            0.85
        } else if fury {
            0.55
        } else {
            0.0
        };
        let vignette_blur = if !clairvoyance_full && !forcesight && (clairvoyance || fury) {
            1.0
        } else {
            0.0
        };
        Row {
            grade: on("enablesaturation").then(|| {
                (
                    float("saturation"),
                    ["modulationred", "modulationgreen", "modulationblue"].map(float),
                )
            }),
            noise: on("enablescannoise"),
            blur,
            vignette_blur,
        }
    }
}

/// The effect a conversation's lines' cameras show, line by line, as each
/// executable sets it when it puts a line's camera up
/// (`rules::dialogue::cameras::EVERY_CAMERA_EFFECT`): an animated camera's
/// line (`CameraAngle` 5) keeps what showed; in K1 a placed camera's line
/// (6) shows its `CamVidEffect` row (0 on) and keeps what showed on -1 or
/// -2, any other camera's line none; in TSL every other camera's line shows
/// its row, none on -1 or -2 (a script's effect then shows, as TSL's keeps
/// it). A conversation begins and ends with none.
#[derive(Default)]
struct LineEffect {
    /// The conversation and line last followed, and what it showed.
    line: Option<(u32, u32, u64)>,
    shown: Option<u16>,
}

/// A line shown: its conversation's id, its entry and when it showed.
type Line = (u32, u32, u64);

/// A line's `CameraAngle` of a placed camera.
const PLACED_CAMERA: u32 = 6;
/// A line's `CameraAngle` of an animated camera.
const ANIMATED_CAMERA: u32 = 5;

impl LineEffect {
    /// Follows the line `(conversation id, entry, shown ms)` with its
    /// `CamVidEffect` and `CameraAngle` (none: no conversation shown) in
    /// `game`; what it shows now.
    fn follow(&mut self, line: Option<(Line, (i32, u32))>, game: Game) -> Option<u16> {
        let Some((key, (effect, angle))) = line else {
            *self = LineEffect::default();
            return None;
        };
        if self.line.is_some_and(|(id, ..)| id != key.0) {
            self.shown = None;
        }
        if self.line != Some(key) {
            self.line = Some(key);
            let row = u16::try_from(effect).ok();
            let every =
                rules::dialogue::cameras::EVERY_CAMERA_EFFECT[usize::from(game == Game::Tsl)];
            self.shown = match angle {
                ANIMATED_CAMERA => self.shown,
                _ if every => row,
                PLACED_CAMERA => row.or(self.shown),
                _ => None,
            };
        }
        self.shown
    }
}

/// The lines' video effects' probes (`kjk sim probes --only "line video
/// effect"`): the rule, and on K1's data where this machine has the
/// install, the Endar Spire's Carth (`end_carth001`: his security-camera
/// lines noised, his line at the pod clear) and his call to Trask
/// (`end_trask01`: noised, Trask's answer clear).
#[cfg(feature = "probes")]
pub fn line_probes() -> sim::probe::Checks {
    use sim::probe::check;
    let lines = [
        (3, PLACED_CAMERA),
        (-1, PLACED_CAMERA),
        (-2, ANIMATED_CAMERA),
        (3, 1),
        (-1, 0),
        (1, PLACED_CAMERA),
    ];
    let mut effect = LineEffect::default();
    let shown: Vec<Option<u16>> = (0..)
        .zip(&lines)
        .map(|(entry, node)| effect.follow(Some(((7, entry, u64::from(entry)), *node)), Game::K1))
        .collect();
    let again = effect.follow(Some(((8, 0, 9), lines[1])), Game::K1);
    let mut checks = vec![(
        "a placed camera's row shows, -1 and an animated camera keep it, \
         another camera takes it off",
        check(
            shown == [Some(3), Some(3), Some(3), None, None, Some(1)] && again.is_none(),
            format!("{shown:?}; a new conversation's keep: {again:?}"),
        ),
    )];
    let tsl_lines = [
        (3, 1),
        (-1, PLACED_CAMERA),
        (2, PLACED_CAMERA),
        (-2, ANIMATED_CAMERA),
        (-1, 1),
    ];
    let mut effect = LineEffect::default();
    let tsl: Vec<Option<u16>> = (0..)
        .zip(&tsl_lines)
        .map(|(entry, node)| effect.follow(Some(((7, entry, u64::from(entry)), *node)), Game::Tsl))
        .collect();
    checks.push((
        "TSL: every camera's row shows but an animated one's, -1 and -2 take it off",
        check(
            tsl == [Some(3), None, Some(2), Some(2), None],
            format!("{tsl:?}"),
        ),
    ));
    let Some(index) = crate::k1_index() else {
        return checks;
    };
    // What `dlg` of `module` shows on its `entries` in turn.
    let followed = |module: &str, dlg: &str, entries: &[u32]| {
        let resolver = crate::k1_open(&index, Some(module)).ok()?;
        let bytes = resolver.read(dlg, fmt_odyssey::ResType::DLG)?;
        let dlg = fmt_odyssey::dlg::Dlg::parse(&bytes).ok()?;
        let mut effect = LineEffect::default();
        entries
            .iter()
            .map(|&entry| {
                let node = dlg.entries.get(entry as usize)?;
                Some(effect.follow(
                    Some((
                        (1, entry, u64::from(entry)),
                        (node.cam_vid_effect, node.camera_angle),
                    )),
                    Game::K1,
                ))
            })
            .collect::<Option<Vec<Option<u16>>>>()
    };
    if let Some(shown) = followed("end_m01ab", "end_carth001", &Vec::from_iter(0..12)) {
        checks.push((
            "the Endar Spire's Carth: the security camera's lines noised",
            check(
                shown[..3] == [None, None, None] && shown[3..].iter().all(|row| *row == Some(0)),
                format!("{shown:?}"),
            ),
        ));
    }
    if let Some(shown) = followed("end_m01aa", "end_trask01", &[32, 33, 34, 35]) {
        checks.push((
            "Carth's call to Trask noised, Trask's lines after it clear",
            check(shown == [Some(0), None, None, None], format!("{shown:?}")),
        ));
    }
    let cell = |text: &str| text.as_bytes().to_vec();
    let force_table = TwoDa {
        columns: [
            "enablesaturation",
            "enablescannoise",
            "enableclairvoyance",
            "enableclairvoyancefull",
            "enableforcesight",
            "enablefury",
        ]
        .map(cell)
        .into(),
        row_labels: (0..4).map(|r| cell(&r.to_string())).collect(),
        cells: vec![
            ["0", "0", "1", "0", "0", "0"].map(cell).into(),
            ["0", "0", "1", "1", "0", "0"].map(cell).into(),
            ["0", "0", "0", "0", "1", "0"].map(cell).into(),
            ["0", "0", "0", "0", "0", "1"].map(cell).into(),
        ],
        column_separator: b'\t',
        row_separator: b'\t',
    };
    let rows = (0..4)
        .map(|r| Row::read(&force_table, r))
        .collect::<Vec<_>>();
    checks.push((
        "TSL Force views enable radial or full-screen blur",
        check(
            (rows[0].blur - 0.85).abs() < 1e-4
                && (rows[0].vignette_blur - 1.0).abs() < 1e-4
                && (rows[1].blur - 1.0).abs() < 1e-4
                && rows[1].vignette_blur == 0.0
                && (rows[2].blur - 1.0).abs() < 1e-4
                && rows[2].vignette_blur == 0.0
                && (rows[3].blur - 0.55).abs() < 1e-4
                && (rows[3].vignette_blur - 1.0).abs() < 1e-4,
            format!("{rows:?}"),
        ),
    ));
    checks
}

/// The session's video effects: the install they are read from and the
/// table, once read (one for the install: it is global).
#[derive(Resource)]
struct VideoEffects {
    installer: Option<Arc<Installer>>,
    rows: Option<Vec<Row>>,
    lines: LineEffect,
}

/// A session's video effects, their table read from `installer`.
pub fn install(world: &mut World, installer: Option<Arc<Installer>>) {
    world.insert_resource(VideoEffects {
        installer,
        rows: None,
        lines: LineEffect::default(),
    });
}

/// Removes session video effects when returning to the main menu.
pub(crate) fn uninstall(world: &mut World) {
    world.remove_resource::<VideoEffects>();
}

/// On the last camera drawing the world (`grade`) while a row grades or noises its frame: the
/// modulation (xyz) and saturation (w), the noise's strength (x) and the
/// frame's seed (y).
#[derive(Component, ExtractComponent, Clone, Copy, PartialEq)]
#[extract_app(bevy::render::RenderApp)]
pub struct VideoGrade {
    tint: Vec4,
    noise: Vec4,
}

pub struct VideoEffectPlugin;

impl Plugin for VideoEffectPlugin {
    fn build(&self, app: &mut App) {
        load_internal_asset!(app, SHADER, "video_effect.wesl", crate::shader_checks::wesl);
        app.add_plugins(ExtractComponentPlugin::<VideoGrade>::default())
            .add_systems(
                Update,
                grade.after(FadeSet).before(console::ConsoleQueue).run_if(
                    resource_exists::<PresentedSnapshot>.and_then(resource_exists::<VideoEffects>),
                ),
            );
        let Some(render_app) = app.get_sub_app_mut(RenderApp) else {
            return;
        };
        render_app
            .add_systems(RenderStartup, init)
            .add_systems(Render, prepare.in_set(RenderSystems::Prepare))
            .add_systems(
                Core3d,
                pass.in_set(Core3dSystems::PostProcess)
                    .in_set(VideoEffectPass),
            );
    }
}

/// The pass grading the world's frame. The screens' composite runs after
/// it: both post-process the same camera when the scene's hosts the
/// composite, and the render schedule's executor ran the two in either
/// order frame to frame. Run out of order, about one frame in seven lost the
/// screens and showed the graded world bare: the security camera's
/// letterbox and the terminals flickered.
#[derive(SystemSet, Debug, Clone, PartialEq, Eq, Hash)]
pub(crate) struct VideoEffectPass;

/// Puts the presented row's grade on the last camera drawing the world, the
/// fade's while it draws (a grade on the scene's camera is lost under it, and
/// the frame shows its natural colours through the fade), or takes it off.
#[allow(clippy::too_many_arguments)]
fn grade(
    presented: Res<PresentedSnapshot>,
    own: Option<Res<crate::sim_host::OwnSeat>>,
    swap: Option<Res<SceneSwap>>,
    watching: Option<Res<crate::dialogue_view::Watching>>,
    mut effects: ResMut<VideoEffects>,
    cameras: Query<(Entity, Option<&VideoGrade>), SceneCamera>,
    faders: Query<(Entity, &Camera, Option<&VideoGrade>), With<FadeCamera>>,
    mut facts: ResMut<console::DumpFacts>,
    mut frame: Local<u32>,
    mut commands: Commands,
) {
    let seat = own.map_or(sim::Seat(0), |own| own.0);
    let snapshot = presented.0.current();
    // The line's camera's, else this player's body's own (TSL's Force
    // Sight and Fury) before the scripts'.
    let talk = crate::dialogue_view::shown(snapshot, seat, watching.and_then(|w| w.0));
    let line = talk.zip(swap.as_ref()).and_then(|(talk, swap)| {
        let dlg = swap.level.scripts()?.dialogue(&talk.dialog)?;
        let node = dlg.entries.get(talk.entry as usize)?;
        Some((
            (talk.id, talk.entry, talk.shown_ms),
            (node.cam_vid_effect, node.camera_angle),
        ))
    });
    let game = swap
        .as_ref()
        .map_or_else(Game::default, |swap| swap.level.game());
    let current = effects
        .lines
        .follow(line, game)
        .or_else(|| snapshot.video_effect_for(seat));
    if facts.wanted() {
        facts
            .0
            .insert("video_effect".into(), serde_json::json!(current));
    }
    if effects.rows.is_none() && current.is_some() {
        let module = swap.as_ref().map(|swap| swap.level.resources().to_string());
        effects.rows = effects
            .installer
            .as_ref()
            .zip(module)
            .and_then(|(installer, module)| installer.resolver_of_place(&module).ok())
            .and_then(|resolver| resolver.two_da("videoeffects"))
            .map(|table| {
                (0..table.cells.len())
                    .map(|row| Row::read(&table, row))
                    .collect()
            });
    }
    let row = current.and_then(|row| effects.rows.as_ref()?.get(usize::from(row)).copied());
    let Some(scene) = cameras.iter().next() else {
        return;
    };
    let fader = faders.iter().next();
    let (camera, had) = match fader.filter(|(_, camera, _)| camera.is_active) {
        Some((fader, _, had)) => {
            if scene.1.is_some() {
                commands.entity(scene.0).remove::<VideoGrade>();
            }
            (fader, had)
        }
        None => {
            if let Some((fader, _, Some(_))) = fader {
                commands.entity(fader).remove::<VideoGrade>();
            }
            scene
        }
    };
    let wanted = row
        .filter(|row| row.grade.is_some() || row.noise || row.blur > 0.0)
        .map(|row| {
            let (saturation, [r, g, b]) = row.grade.unwrap_or((1.0, [1.0; 3]));
            let (noise_strength, noise_seed) = if row.noise {
                *frame = (*frame + 1) % 4096;
                (NOISE, *frame as f32)
            } else {
                (0.0, 0.0)
            };
            VideoGrade {
                tint: Vec4::new(r, g, b, saturation),
                noise: Vec4::new(noise_strength, noise_seed, row.blur, row.vignette_blur),
            }
        });
    if facts.wanted() {
        facts.0.insert(
            "video_grade".into(),
            serde_json::json!({
                "rows": effects.rows.as_ref().map(Vec::len),
                "cameras": cameras.iter().count(),
                "wanted": wanted.is_some(),
                "had": had.is_some(),
            }),
        );
    }
    match (wanted, had) {
        (Some(wanted), had) if had != Some(&wanted) => {
            commands.entity(camera).insert(wanted);
        }
        (None, Some(_)) => {
            commands.entity(camera).remove::<VideoGrade>();
        }
        _ => {}
    }
}

/// The pass's bindings (the frame, a sampler, the grade) and its pipeline
/// for each target format.
#[derive(Resource)]
struct Pipeline {
    layout: BindGroupLayoutDescriptor,
    sampler: Sampler,
    fullscreen: FullscreenShader,
    ids: HashMap<TextureFormat, CachedRenderPipelineId>,
}

#[derive(Component)]
struct PipelineId(CachedRenderPipelineId);

fn init(mut commands: Commands, device: Res<RenderDevice>, fullscreen: Res<FullscreenShader>) {
    let layout = BindGroupLayoutDescriptor::new(
        "video_effect",
        &BindGroupLayoutEntries::sequential(
            ShaderStages::FRAGMENT,
            (
                texture_2d(TextureSampleType::Float { filterable: true }),
                sampler(SamplerBindingType::Filtering),
                uniform_buffer_sized(false, None),
            ),
        ),
    );
    let sampler = device.create_sampler(&SamplerDescriptor {
        mag_filter: FilterMode::Linear,
        min_filter: FilterMode::Linear,
        ..SamplerDescriptor::default()
    });
    commands.insert_resource(Pipeline {
        layout,
        sampler,
        fullscreen: fullscreen.clone(),
        ids: HashMap::new(),
    });
}

fn prepare(
    mut commands: Commands,
    cache: Res<PipelineCache>,
    mut pipeline: ResMut<Pipeline>,
    views: Query<(Entity, &ExtractedView), With<VideoGrade>>,
) {
    let pipeline = &mut *pipeline;
    for (entity, view) in &views {
        let format = view.target_format;
        let id = *pipeline.ids.entry(format).or_insert_with(|| {
            cache.queue_render_pipeline(RenderPipelineDescriptor {
                label: Some("video_effect".into()),
                layout: vec![pipeline.layout.clone()],
                vertex: pipeline.fullscreen.to_vertex_state(),
                fragment: Some(FragmentState {
                    shader: SHADER,
                    targets: vec![Some(ColorTargetState {
                        format,
                        blend: None,
                        write_mask: ColorWrites::ALL,
                    })],
                    ..default()
                }),
                ..default()
            })
        });
        commands.entity(entity).insert(PipelineId(id));
    }
}

struct ViewVideoEffectCache {
    settings_buf: Buffer,
    bind_groups: Vec<(TextureViewId, BindGroup)>,
}

#[allow(clippy::too_many_arguments)]
fn pass(
    view: ViewQuery<(&ExtractedView, &ViewTarget, &VideoGrade, &PipelineId)>,
    pipeline: Res<Pipeline>,
    compiled: Res<crate::pipelines::Compiled>,
    cache: Res<PipelineCache>,
    device: Res<RenderDevice>,
    queue: Res<RenderQueue>,
    active_fg: Option<Res<crate::frame_gen::ActiveFrameGen>>,
    #[cfg(feature = "fsr")] deferred_noise: Option<Res<crate::frame_gen::FgDeferredNoise>>,
    live_views: Option<Res<crate::view_cache::LiveViews>>,
    mut view_cache: Local<HashMap<RetainedViewEntity, ViewVideoEffectCache>>,
    mut ctx: RenderContext,
) {
    crate::view_cache::prune(&mut view_cache, live_views.as_deref());
    let (extracted, target, grade, id) = view.into_inner();
    let Some(render) = compiled.render(&cache, id.0) else {
        return;
    };
    #[cfg_attr(not(feature = "fsr"), allow(unused_variables))]
    let fg_hudless = active_fg.as_deref().is_some_and(|fg| fg.hudless());
    #[cfg_attr(not(feature = "fsr"), allow(unused_mut))]
    let mut noise = grade.noise;
    #[cfg(feature = "fsr")]
    if fg_hudless && noise.x > 0.0 {
        if let Some(deferred) = deferred_noise.as_deref() {
            deferred.set(Some((noise.x, noise.y as u32)));
        }
        noise.x = 0.0;
    }
    let post = target.post_process_write();
    let mut param_bytes = [0u8; 32];
    for (idx, value) in grade
        .tint
        .to_array()
        .into_iter()
        .chain(noise.to_array())
        .enumerate()
    {
        param_bytes[idx * 4..(idx + 1) * 4].copy_from_slice(&value.to_le_bytes());
    }
    let entry = view_cache
        .entry(extracted.retained_view_entity)
        .or_insert_with(|| ViewVideoEffectCache {
            settings_buf: device.create_buffer(&BufferDescriptor {
                label: Some("video_effect"),
                size: 32,
                usage: BufferUsages::UNIFORM | BufferUsages::COPY_DST,
                mapped_at_creation: false,
            }),
            bind_groups: Vec::with_capacity(4),
        });
    queue.write_buffer(&entry.settings_buf, 0, &param_bytes);
    let source_id = post.source.id();
    let bindings = if let Some(pos) = entry.bind_groups.iter().position(|(k, _)| *k == source_id) {
        let last = entry.bind_groups.len() - 1;
        if pos != last {
            entry.bind_groups.swap(pos, last);
        }
        &entry.bind_groups[last].1
    } else {
        if entry.bind_groups.len() >= 4 {
            entry.bind_groups.remove(0);
        }
        entry.bind_groups.push((
            source_id,
            device.create_bind_group(
                "video_effect",
                &cache.get_bind_group_layout(&pipeline.layout),
                &BindGroupEntries::sequential((
                    post.source,
                    &pipeline.sampler,
                    entry.settings_buf.as_entire_binding(),
                )),
            ),
        ));
        &entry.bind_groups[entry.bind_groups.len() - 1].1
    };
    // The pass's time on the GPU, where a run measures it
    // (`console::gpu_times`).
    let diagnostics = ctx.diagnostic_recorder();
    let diagnostics = diagnostics.as_deref();
    let time_span = diagnostics.time_span(ctx.command_encoder(), "video_effect");
    {
        let mut pass = ctx
            .command_encoder()
            .begin_render_pass(&RenderPassDescriptor {
                label: Some("video_effect"),
                color_attachments: &[Some(RenderPassColorAttachment {
                    view: post.destination,
                    depth_slice: None,
                    resolve_target: None,
                    ops: Operations::default(),
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
        pass.set_pipeline(render);
        pass.set_bind_group(0, bindings, &[]);
        pass.draw(0..3, 0..1);
    }
    time_span.end(ctx.command_encoder());
}
