//! The drawn level, for the commands that work on what the player sees.
//!
//! A button of Studio's window puts such a command off to a system that has
//! the scene. A command of an AI runs with all of this at hand, so it is done
//! before it is answered ([`crate::run`]).

use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use kjk_game::rolloff::LightingMode;
use kjk_game::scene::{ActiveScenes, FlyCamera, SceneModel};
use kjk_game::viewer::LoadedScene;

use crate::character::{self, CharacterState};
use crate::state::EditorState;

#[derive(SystemParam)]
pub(crate) struct Stage<'w, 's> {
    pub(crate) cameras: Query<'w, 's, (&'static Camera, &'static GlobalTransform), With<FlyCamera>>,
    pub(crate) character: Option<ResMut<'w, CharacterState>>,
    commands: Commands<'w, 's>,
    lighting: Option<ResMut<'w, LightingMode>>,
    scenes: Option<ResMut<'w, ActiveScenes>>,
    models: Query<'w, 's, (Entity, &'static SceneModel)>,
    transforms: Query<'w, 's, &'static mut Transform>,
    images: ResMut<'w, Assets<Image>>,
}

impl Stage<'_, '_> {
    /// The level as the view draws it.
    pub(crate) fn scene(&self) -> Option<&LoadedScene> {
        self.scenes.as_deref().and_then(ActiveScenes::primary)
    }

    /// Runs a command of the character preview. The answer begins with `ok: `
    /// when it worked. There is no answer to words that are no such command.
    pub(crate) fn run(
        &mut self,
        words: &[&str],
        state: &mut EditorState,
        camera_request: &mut console::CameraRequest,
    ) -> Option<String> {
        character::handle_command(
            words,
            state,
            self.character.as_deref_mut()?,
            camera_request,
            self.lighting.as_deref_mut(),
            &mut self.commands,
            self.scenes.as_deref_mut(),
            &self.models,
            &mut self.transforms,
            &mut self.images,
        )
    }

    /// Whether Studio still has to read files or the character again.
    pub(crate) fn reloads(&self, state: &EditorState) -> bool {
        state.manual_reload_requested
            || (self.character.as_deref()).is_some_and(|cs| cs.pending_reload.is_some())
    }
}
