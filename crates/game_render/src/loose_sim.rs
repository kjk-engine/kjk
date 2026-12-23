//! `--sim` in the viewers (`kjk view`, `kjk rig`). It runs the robe and cape
//! solver on the robe skirts and capes of the body shown, as the game does
//! (`loose_parts`), so that a person can watch it on one body
//! (https://github.com/kjk-engine/roadmap/issues/5).
//!
//! The viewers have no sim. The solver therefore steps by the time the clip
//! plays at. The floor is at the model's feet.

use std::time::Instant;

use bevy::prelude::*;
use bevy::transform::TransformSystems;
use console::{AnimationTime, DumpFacts};
use loose::Frame;

use kjk_game::scene::{ActiveScenes, SceneModel, animation_seconds};
use loose_wear::model::Model;
use loose_wear::wearing::Wearing;

/// The solver on one body.
#[derive(Component)]
pub(crate) struct Simulated {
    wearing: Wearing,
    last: Option<f32>,
    stats: Stats,
}

#[derive(Debug, Default, Clone, Copy)]
struct Stats {
    frames: u64,
    substeps: u64,
    resets: u64,
    seconds: f64,
}

/// The solver set up on a scene's first model, once it is spawned.
fn start(
    mut commands: Commands,
    scenes: Option<Res<ActiveScenes>>,
    added: Query<(Entity, &SceneModel), Added<SceneModel>>,
) {
    let Some(scenes) = scenes else { return };
    for (entity, model) in &added {
        if model.index != 0 {
            continue;
        }
        let Some(scene) = scenes.scene_of(model.cell) else {
            continue;
        };
        if !scene.loose.as_ref().is_some_and(|loose| loose.sim) {
            continue;
        }
        let placed = &scene.models[model.index];
        let ir = &placed.ir;
        let clips: Vec<_> = scene.loose.iter().flat_map(|loose| &loose.chain).collect();
        let Some(model) = Model::new(ir, None, &clips, None) else {
            warn!("{}: --sim found no garment or hood", ir.name);
            continue;
        };
        let wearing = Wearing::new(&model);
        info!(
            "{}: --sim moves {} points on {}",
            ir.name,
            wearing.points(),
            model
                .bones()
                .iter()
                .map(|&(node, _)| ir.nodes[node].name.as_str())
                .collect::<Vec<_>>()
                .join(", ")
        );
        commands.entity(entity).insert(Simulated {
            wearing,
            last: None,
            stats: Stats::default(),
        });
    }
}

/// One step of the solver on each body, by the time the clip plays at, and
/// the new turns of its loose bones.
fn solve(
    (time, held, slow): (
        Res<Time>,
        Res<AnimationTime>,
        Option<Res<kjk_game::loose_view::Slow>>,
    ),
    mut bodies: Query<(&mut Simulated, &SceneModel, &Transform)>,
    mut transforms: Query<&mut Transform, Without<Simulated>>,
    mut facts: ResMut<DumpFacts>,
    wind: Option<Res<kjk_game::wind::Wind>>,
) {
    let seconds = animation_seconds(&time, &held) / slow.map_or(1.0, |slow| slow.0.max(0.01));
    for (mut simulated, model, placed) in &mut bodies {
        let started = Instant::now();
        let simulated = &mut *simulated;
        let elapsed = simulated
            .last
            .filter(|&last| seconds >= last)
            .map(|last| seconds - last);
        simulated.last = Some(seconds);
        let model_frame = Frame::new(placed.translation, placed.rotation);
        let wearing = &mut simulated.wearing;
        if let Some(wind) = &wind {
            wearing.blow(
                kjk_game::loose_parts::area_wind(wind, placed.translation),
                elapsed,
            );
        }
        wearing.step(
            elapsed,
            (model_frame, Some(placed.translation.z), 0.0),
            &model.nodes,
            |node| {
                let t = transforms.get(node).ok()?;
                Some(Frame::new(t.translation, t.rotation))
            },
        );
        for &(node, solved) in wearing.turns() {
            let Some(&entity) = model.nodes.get(node) else {
                continue;
            };
            if let Ok(mut transform) = transforms.get_mut(entity) {
                transform.rotation = solved.rotation;
                transform.translation = solved.translation;
            }
        }
        let stats = &mut simulated.stats;
        stats.frames += 1;
        stats.substeps += u64::from(wearing.substeps());
        stats.resets += u64::from(wearing.reset());
        stats.seconds += started.elapsed().as_secs_f64();
        facts.0.insert(
            "loose_sim".into(),
            serde_json::json!({
                "points": wearing.points(),
                "frames": stats.frames,
                "substeps": stats.substeps,
                "resets": stats.resets,
                "ms_per_frame": stats.seconds * 1000.0 / stats.frames.max(1) as f64,
            }),
        );
    }
}

pub(crate) struct LooseSimPlugin;

impl Plugin for LooseSimPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            PostUpdate,
            (start, solve).chain().before(TransformSystems::Propagate),
        );
    }
}
