//! Per-tick hit and object-bashing queues (`Hit`, `Hits`, `Struck`, `Bash`, `Battering`).

use bevy_ecs::prelude::*;
use sim_core::SimId;

use crate::combat::damage::Source;
use crate::step::BODY;

/// One hit made this step, waiting for `hurt`, in the order made.
#[derive(Debug, Clone, Copy)]
pub struct Hit {
    pub attacker: SimId,
    pub target: SimId,
    pub source: Source,
    pub point: Option<[f32; 3]>,
    pub direction: Option<[f32; 3]>,
}

/// The hits made during one tick; drained by `combat.hurt`.
#[derive(Resource, Default, Clone)]
pub struct Hits(pub Vec<Hit>);

/// What a blow on a door or placeable found: its `SimId` or its collision entity index.
#[derive(Debug, Clone, Copy)]
pub enum Struck {
    Id(SimId),
    Entity(u32),
}

/// One blow on a door or placeable, waiting for `world.objects`.
#[derive(Debug, Clone, Copy)]
pub struct Bash {
    pub struck: Struck,
    pub attacker: SimId,
    pub source: Option<Source>,
}

/// The step's blows on objects; empty between steps.
#[derive(Resource, Default, Clone)]
pub struct Battering(pub Vec<Bash>);

impl Battering {
    /// A hit that found no character.
    #[inline]
    pub fn hit(&mut self, hit: &Hit) {
        self.0.push(Bash {
            struck: Struck::Id(hit.target),
            attacker: hit.attacker,
            source: Some(hit.source),
        });
    }

    /// A shot of `attacker`'s stopped on the level's `entity`.
    #[inline]
    pub fn shot(&mut self, entity: Option<u32>, attacker: SimId, source: Source) {
        if let Some(entity) = entity.filter(|entity| entity & BODY == 0) {
            self.0.push(Bash {
                struck: Struck::Entity(entity),
                attacker,
                source: Some(source),
            });
        }
    }
}
