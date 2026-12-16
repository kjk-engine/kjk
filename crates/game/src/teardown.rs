//! The parts of the return to the main menu (`session_flow::uninstall`)
//! that belong to the crates above the game: the rendering hub's and the
//! rendering systems'. Each registers its teardown at the step where it
//! runs, and the game runs every teardown of a step there, in the order
//! the plugins registered them.

use bevy::prelude::*;

/// Where a teardown runs among the game's own steps.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    /// First of the session's views: the warm-up stops, before the movies.
    Warmup,
    /// After the HUD's, before the blades' effects: the fights' effects.
    Fights,
    /// In the play view's, after the grenades' view: the cuts' effects.
    Cuts,
    /// In the play view's, after the blasts': the remote players' view.
    Remote,
    /// Last of the play view's, after the loose parts': the effects'
    /// pieces and looks over characters.
    PlayEffects,
    /// After the play view's: the scene and its camera.
    Scene,
    /// In the scene's, after the menu's camera is back: the scene's laid-out
    /// effects.
    SceneEffects,
}

/// A crate's part of the return to the main menu.
pub type Teardown = fn(&mut World);

/// The registered teardowns, each with its step.
#[derive(Resource, Default)]
pub struct Teardowns(Vec<(Step, Teardown)>);

/// Registers `teardown` to run at `step` of the return to the main menu.
pub fn add(app: &mut App, step: Step, teardown: Teardown) {
    app.world_mut()
        .get_resource_or_init::<Teardowns>()
        .0
        .push((step, teardown));
}

/// Runs every teardown registered for `step`, in the order of registration.
pub fn run(world: &mut World, step: Step) {
    let hooks: Vec<Teardown> = world
        .get_resource::<Teardowns>()
        .map(|teardowns| {
            teardowns
                .0
                .iter()
                .filter(|(at, _)| *at == step)
                .map(|(_, teardown)| *teardown)
                .collect()
        })
        .unwrap_or(Vec::new());
    for teardown in hooks {
        teardown(world);
    }
}
