//! A model given a clip is never drawn in its rest pose (issue 1307). A
//! screen's 3D view spawns its figure in a frame after `animate` has posed
//! that frame's models. The figure used to be drawn for that one frame with
//! its nodes at rest, which for a creature is its bind pose, arms out in an
//! A. `kjk_game::scene::first_pose` now poses such a model before the
//! frame's transforms are propagated.
//!
//! The probes spawn three made-up models in one frame, through the hub's
//! spawner, and read where their arms are drawn:
//!
//! - "early" is spawned before `animate` runs, and a later system turns its
//!   arm, as the play view or a head's look turns a node `animate` posed.
//! - "late" is spawned after `animate` has run, as a screen's view is.
//! - "taken" is spawned after `animate` too, and its clip is taken off at
//!   once, as the play view takes a creature's clip off to pose it itself.

use std::collections::BTreeMap;
use std::f32::consts::{FRAC_PI_2, FRAC_PI_4};
use std::sync::Arc;

use asset_odyssey::anim::{AnimationIr, NodeTrack};
use asset_odyssey::model::ModelIr;
use bevy::prelude::*;
use fmt_odyssey::mdl::{Model, Node};
use kjk_game::lights::AreaLight;
use kjk_game::scene::{Animator, SceneModel, Unposed, animate};
use kjk_game::viewer::Placed;
use sim::probe::Checks;

use crate::spawn::{ModelAssets, Spawner};

/// How far the probe's clip turns the arm about the upright axis.
const CLIP_TURN: f32 = FRAC_PI_2;
/// How far a later system turns the arm of the model `animate` posed.
const LATER_TURN: f32 = FRAC_PI_4;
/// The largest angle (radians) by which a drawn turn may miss the expected one.
const NEAR: f32 = 1e-3;

/// A node of the probe's model, at rest, under the clip's keys.
fn node(name: &str, children: Vec<Node>) -> Node {
    Node {
        flags: 0x0001,
        number: 0,
        name: name.to_string(),
        position: [0.0; 3],
        orientation: [1.0, 0.0, 0.0, 0.0],
        controllers: Vec::new(),
        light: None,
        reference: None,
        emitter: None,
        mesh: None,
        children,
        animated: true,
    }
}

/// A model named `name` with one arm, at rest straight, looping a clip that
/// holds the arm turned by `CLIP_TURN`.
fn figure(name: &str) -> Placed {
    let model = Model {
        name: name.to_string(),
        classification: 0,
        subclassification: 0,
        affected_by_fog: false,
        supermodel: None,
        bounding_box: [-1.0, -1.0, 0.0, 1.0, 1.0, 2.0],
        radius: 1.0,
        animation_scale: 1.0,
        root: node(name, vec![node("arm", Vec::new())]),
        animations: Vec::new(),
    };
    let turn = Quat::from_rotation_z(CLIP_TURN).to_array();
    let clip = AnimationIr {
        name: "pause1".to_string(),
        length: 2.0,
        transition: 0.0,
        root: None,
        tracks: vec![NodeTrack {
            node: "arm".to_string(),
            positions: Vec::new(),
            orientations: vec![(0.0, turn), (2.0, turn)],
        }],
        settings: Vec::new(),
        events: Vec::new(),
    };
    Placed {
        clip: Some(Arc::new(clip)),
        ..Placed::at(ModelIr::from_model(&model), [0.0; 3])
    }
}

/// `figure(name)` spawned through the hub's spawner under a root of its own.
/// With `clip_taken`, its clip is taken off again in the same commands.
fn spawn_figure(commands: &mut Commands, assets: &mut ModelAssets, name: &str, clip_taken: bool) {
    let placed = figure(name);
    let textures = BTreeMap::new();
    let (images, mut stores) = assets.split();
    let mut spawner = Spawner::new(&textures, AreaLight::ambient([0.5; 3]), images);
    let parent = commands
        .spawn((Transform::IDENTITY, Visibility::Inherited))
        .id();
    let (root, _) = spawner.model(
        commands,
        &mut stores,
        (&placed, 0, false),
        (parent, Transform::IDENTITY),
    );
    if clip_taken {
        commands.entity(root).remove::<Animator>();
    }
}

fn spawn_early(mut commands: Commands, mut assets: ModelAssets) {
    spawn_figure(&mut commands, &mut assets, "early", false);
}

fn spawn_late(mut commands: Commands, mut assets: ModelAssets) {
    spawn_figure(&mut commands, &mut assets, "late", false);
    spawn_figure(&mut commands, &mut assets, "taken", true);
}

/// Turns the arm of the model "early" by `LATER_TURN`, after `animate`.
fn turn_early(models: Query<(&Name, &SceneModel)>, mut transforms: Query<&mut Transform>) {
    for (name, model) in &models {
        if name.as_str() == "early"
            && let Some(&arm) = model.nodes.get(1)
            && let Ok(mut transform) = transforms.get_mut(arm)
        {
            transform.rotation = Quat::from_rotation_z(LATER_TURN);
        }
    }
}

/// How far model `name`'s arm is drawn turned from its body (radians), as
/// the frame's propagated transforms place them.
fn drawn_turn(world: &mut World, name: &str) -> Result<f32, String> {
    let nodes = world
        .query::<(&Name, &SceneModel)>()
        .iter(world)
        .find(|(model, _)| model.as_str() == name)
        .map(|(_, model)| model.nodes.clone())
        .ok_or(format!("model {name} was not spawned"))?;
    let &[body, arm] = nodes.as_slice() else {
        return Err(format!("model {name} has {} nodes, not 2", nodes.len()));
    };
    let global = |entity: Entity| {
        world
            .get::<GlobalTransform>(entity)
            .map(|global| global.compute_transform().rotation)
            .ok_or(format!("model {name}'s nodes were not placed"))
    };
    let (body, arm) = (global(body)?, global(arm)?);
    let (axis, angle) = (body.inverse() * arm).to_axis_angle();
    Ok(if axis.z < 0.0 { -angle } else { angle })
}

/// Model `name`'s arm drawn turned by `expected` radians: a check's result.
fn turned(world: &mut World, name: &str, expected: f32) -> Result<String, String> {
    let drawn = drawn_turn(world, name)?;
    let detail = format!(
        "{name}'s arm drawn turned {:.1} degrees, {:.1} expected",
        drawn.to_degrees(),
        expected.to_degrees()
    );
    if (drawn - expected).abs() <= NEAR {
        Ok(detail)
    } else {
        Err(detail)
    }
}

pub fn probes() -> Checks {
    let mut app = crate::render_hub::scene_app();
    app.add_plugins(bevy::transform::TransformPlugin)
        .init_resource::<Assets<crate::saber_capsule::CapsuleMaterial>>()
        .init_resource::<crate::saber_capsule::Looks>()
        .add_systems(
            Update,
            (spawn_early, animate, turn_early, spawn_late).chain(),
        );
    crate::spawn::add_first_pose(&mut app);
    app.update();
    let world = app.world_mut();
    let unposed = world
        .query_filtered::<(), With<Unposed>>()
        .iter(world)
        .count();
    vec![
        (
            "a model spawned after the clips were posed is drawn in its clip's pose",
            turned(world, "late", CLIP_TURN),
        ),
        (
            "a model its clip posed keeps the turn a later system gave it",
            turned(world, "early", LATER_TURN),
        ),
        (
            "a model whose clip was taken off stays at rest",
            turned(world, "taken", 0.0),
        ),
        (
            "no model is left waiting for its first pose",
            if unposed == 0 {
                Ok("every model posed once".into())
            } else {
                Err(format!("{unposed} models still wait for their first pose"))
            },
        ),
    ]
}
