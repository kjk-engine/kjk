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
//! After a step through a doorway (`doorways`), a view does not forget its models
//! for a moment. It takes them along into the scene that is shown now
//! ([`TakenAlong`]). Those that no view took go at the end of the frame.
//!
//! What a view changed on the scene's own models, it changes back when another
//! scene comes, as it does when the same scene starts over.
//!
//! A view also uses a [`Left`] to prepare a hidden scene before it is shown.

use std::collections::BTreeMap;

use bevy::math::Affine3A;
use bevy::prelude::*;

use crate::active_scenes::{ActiveScenes, CellMember, DormantCell, RenderCell};
use crate::doorways::{Step, Twins, affine};

/// On the root of a model that a view shows for a moment, somewhere under the
/// scene's root (see the module documentation).
#[derive(Component)]
pub struct ForNow;

/// On a weapon that is away from the hand, right under the scene's root, such as a thrown
/// lightsaber.
#[derive(Component)]
pub struct Away;

/// Where the models for a moment go at a step through a doorway.
#[derive(Clone, Copy)]
pub struct TakenAlong<'a> {
    /// The root of the scene that is shown now, and its cell.
    root: Entity,
    cell: RenderCell,
    /// From the places of the scene before to those of this one, in metres of the
    /// game.
    pub by: Affine3A,
    twins: Option<&'a Twins>,
}

impl<'a> TakenAlong<'a> {
    /// `twins` is `None` for a view that hangs nothing on a body.
    pub fn new(step: Step, (root, cell): (Entity, RenderCell), twins: Option<&'a Twins>) -> Self {
        TakenAlong {
            root,
            cell,
            by: affine(step.way),
            twins,
        }
    }

    pub fn root(&self) -> Entity {
        self.root
    }

    /// The entity in this scene that is in the place of `was`.
    pub fn twin(&self, was: Entity) -> Option<Entity> {
        self.twins?.of(was)
    }

    /// Takes the model `entity`, which was right under the root of the scene
    /// before. It stays where it is seen.
    pub fn take(&self, entity: Entity, commands: &mut Commands) {
        self.hang(entity, self.root, Some(self.by), commands);
    }

    /// Hangs `entity` with all below it on `parent`, moved by `by`.
    pub fn hang(
        &self,
        entity: Entity,
        parent: Entity,
        by: Option<Affine3A>,
        commands: &mut Commands,
    ) {
        let cell = self.cell;
        commands.queue(move |world: &mut World| {
            if world.get_entity(parent).is_err() {
                return;
            }
            let Ok(mut model) = world.get_entity_mut(entity) else {
                return;
            };
            model.insert(ChildOf(parent));
            if let Some(by) = by
                && let Some(mut place) = model.get_mut::<Transform>()
            {
                *place = moved(by, *place);
            }
            join(world, entity, cell);
        });
    }
}

/// `entity` and all below it belong to the scene of `cell` from now on. The renderer draws them with
/// that scene, and they stay when the scene before is taken away.
pub fn join(world: &mut World, entity: Entity, cell: RenderCell) {
    let mut below = vec![entity];
    while let Some(entity) = below.pop() {
        let Ok(mut one) = world.get_entity_mut(entity) else {
            continue;
        };
        one.remove::<DormantCell>();
        if let Some(mut member) = one.get_mut::<CellMember>() {
            member.0 = cell;
        }
        if let Some(children) = one.get::<Children>() {
            below.extend(children.iter());
        }
    }
}

/// `place` moved by `by`, with its size.
pub fn moved(by: Affine3A, place: Transform) -> Transform {
    let (_, turn, _) = by.to_scale_rotation_translation();
    Transform {
        translation: by.transform_point3(place.translation),
        rotation: turn * place.rotation,
        scale: place.scale,
    }
}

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

    /// The cell whose scene the view drew in its last frame.
    pub fn drawn(&self) -> Option<RenderCell> {
        self.drew
    }

    /// The list of the hidden scene `cell`, if there is one.
    pub fn get(&self, cell: RenderCell) -> Option<&T> {
        self.lists.get(&cell)
    }

    /// The lists of all hidden scenes.
    pub fn lists(&mut self) -> impl Iterator<Item = (RenderCell, &mut T)> {
        self.lists.iter_mut().map(|(cell, list)| (*cell, list))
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
