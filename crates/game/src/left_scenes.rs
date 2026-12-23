//! What the views remember of a scene that the player left.
//!
//! A joined player goes from one cell into another without a loading screen
//! (`net_cells`). The scene of the cell that was left stays, hidden, so that the
//! player can go back at once. Two kinds of things that a view added stay in it
//! or leave it:
//!
//! - **Models with a list.** The bodies of creatures made in play, the clothes
//!   and the weapons stay. The view keeps its list of them in a [`Left`], and
//!   takes the list back when the scene is shown again.
//! - **Models for a moment**, such as a bolt, a blast, a grenade or the rain.
//!   Their views forget them when another scene comes. Each one carries
//!   [`ForNow`], and `activate_area` removes it from the scene that was left.
//!
//! What a view changed on the scene's own models, it changes back when another
//! scene comes, as it does when the same scene starts over.
//!
//! A view also uses a [`Left`] to prepare a hidden scene before it is shown.

use std::collections::BTreeMap;

use bevy::prelude::*;

use crate::active_scenes::{ActiveScenes, RenderCell};

/// On the root of a model that a view shows for a moment, somewhere under the
/// scene's root (see the module documentation).
#[derive(Component)]
pub struct ForNow;

/// A view's lists for the scenes that the player left, while those scenes stay.
pub struct Left<T> {
    /// The cell whose scene the view drew in its last frame.
    drew: Option<RenderCell>,
    lists: BTreeMap<RenderCell, T>,
}

impl<T> Default for Left<T> {
    fn default() -> Left<T> {
        Left {
            drew: None,
            lists: BTreeMap::new(),
        }
    }
}

impl<T: Default> Left<T> {
    /// Whether another scene is shown now, and the one that the view drew in its
    /// last frame is still there.
    pub fn stays(&self, scenes: Option<&ActiveScenes>) -> bool {
        self.drew.zip(scenes).is_some_and(|(drew, scenes)| {
            scenes.primary_cell() != Some(drew) && scenes.contains(drew)
        })
    }

    /// Another scene is shown from this frame on. The view's list `here` waits
    /// for the scene that was left, if that one stays, and becomes the list of
    /// the scene that is shown. That list is empty for a scene that the view
    /// never drew.
    pub fn turn(&mut self, here: &mut T, scenes: Option<&ActiveScenes>) {
        let was = std::mem::take(here);
        if let Some(drew) = self.drew.filter(|_| self.stays(scenes)) {
            self.lists.insert(drew, was);
        }
        let Some(scenes) = scenes else {
            self.lists.clear();
            return;
        };
        if let Some(kept) = (scenes.primary_cell()).and_then(|now| self.lists.remove(&now)) {
            *here = kept;
        }
    }

    /// The view draws the scene that is shown now. Called in every frame, after
    /// [`Left::turn`]. Lists of scenes that are gone are dropped.
    pub fn note(&mut self, scenes: Option<&ActiveScenes>) {
        self.drew = scenes.and_then(ActiveScenes::primary_cell);
        (self.lists).retain(|cell, _| scenes.is_some_and(|scenes| scenes.contains(*cell)));
    }

    /// The list for the hidden scene `cell`, which the player may not have seen
    /// yet. A view prepares it, so that the scene can be shown in a short frame.
    pub fn of(&mut self, cell: RenderCell) -> &mut T {
        self.lists.entry(cell).or_default()
    }

    /// [`Left::turn`] when `is_new`, and [`Left::note`].
    pub fn follow(&mut self, here: &mut T, scenes: Option<&ActiveScenes>, is_new: bool) {
        if is_new {
            self.turn(here, scenes);
        }
        self.note(scenes);
    }
}
