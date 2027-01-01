//! The clothes of a dressed body (`loose_wear::hilt::clothes`) on the entities of
//! one body in the game.

use bevy::prelude::*;
use loose_wear::hilt::clothes::{Clothes, MOST_NODES};

/// The body's own entities for the nodes of some `Clothes`.
#[derive(Debug, Clone, Copy)]
pub struct ClothesMount {
    pub(super) clothes: &'static Clothes,
    entities: [Entity; MOST_NODES],
}

impl ClothesMount {
    /// The mount on a body whose nodes are `nodes`, by the numbers of the model.
    pub(super) fn of(clothes: &'static Clothes, nodes: &[Entity]) -> Option<Self> {
        let mut entities = [Entity::PLACEHOLDER; MOST_NODES];
        for (node, entity) in clothes.nodes().zip(&mut entities) {
            *entity = *nodes.get(node)?;
        }
        Some(Self { clothes, entities })
    }

    /// Where the points `near` of the clothes are now, in the space of the map,
    /// with the body posed as `local` says. `local` gives the place under its
    /// parent for a node, by its entity and its number in the model. None when a
    /// node is gone.
    pub(super) fn posed<'a>(
        &self,
        near: &'a [u16],
        local: impl Fn(Entity, usize) -> Option<Transform>,
    ) -> Option<impl Iterator<Item = Vec3> + 'a> {
        (self.clothes).posed(near, &|at, node| {
            Some(local(self.entities[at], node)?.to_matrix())
        })
    }
}
