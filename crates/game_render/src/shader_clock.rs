//! `KJK_SHADER_CLOCK=<seconds>`: a debug switch that holds the shaders'
//! clock (`globals.time`) and the water system's wave clock at a number of
//! seconds, so that two builds draw the same waves for a pixel comparison.
//! The console's `anim <seconds>` holds the other animations.

use std::time::Duration;

use bevy::prelude::*;
use bevy::render::{Render, RenderApp, RenderSystems};

pub struct ShaderClockPlugin;

impl Plugin for ShaderClockPlugin {
    fn build(&self, app: &mut App) {
        if kjk_game::render_options::shader_clock().is_none() {
            return;
        }
        let Some(render_app) = app.get_sub_app_mut(RenderApp) else {
            return;
        };
        render_app.add_systems(
            Render,
            hold.after(RenderSystems::ExtractCommands)
                .before(RenderSystems::PrepareResources),
        );
    }
}

fn hold(mut time: ResMut<Time>) {
    let Some(seconds) = kjk_game::render_options::shader_clock() else {
        return;
    };
    let mut held = Time::default();
    held.advance_to(Duration::from_secs_f32((seconds - 1.0 / 60.0).max(0.0)));
    held.advance_to(Duration::from_secs_f32(seconds));
    *time = held;
}
