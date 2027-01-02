//! How closely the crafts of a cell are simulated.
//!
//! A cell with few crafts simulates all of them at full detail. In a large battle, the crafts
//! that no player can see well drop to simple detail. Their AI pilots and gunners then move
//! the controls only in some of the ticks, several shots of a gun fly as one, and a shot
//! meets a stretched sphere in the place of the hull. No craft stores its detail, and none of its
//! numbers change with it. So a craft can have another detail in every tick.

use sim_core::{InternId, SimId};

use crate::Chain;

/// How closely a craft is simulated in a tick.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Detail {
    #[default]
    Full,
    Simple,
}

/// The numbers of the rulebook about detail (`data/rules/vehicles.toml`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DetailNumbers {
    /// How many crafts of a cell can have full detail.
    pub most: usize,
    /// A craft this close to a player is near, in metres.
    pub near_m: f32,
}

/// What a policy knows of a craft.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DetailLook {
    pub id: SimId,
    /// The record of its vehicle.
    pub vehicle: InternId,
    /// How far away the nearest player is, in metres. It is [`f32::MAX`] in a cell without a
    /// player.
    pub far_m: f32,
    /// A player is on board.
    pub has_player: bool,
    /// The missiles of a player are aimed at it.
    pub is_target: bool,
    /// It attacks a craft with a player on board.
    pub is_threat: bool,
}

/// Ranks the crafts of a cell with more than [`DetailNumbers::most`] of them. Only one crate can
/// put another policy in the place of [`NearestFirst`].
///
/// The crafts with a player on board, their targets and their attackers always come first
/// ([`details`]). The ranks decide about the others.
pub trait DetailPolicy: Send + Sync {
    /// How important full detail is for `craft`. The lowest number is the most important one,
    /// and a craft with [`f32::INFINITY`] does not need it.
    fn rank(&self, craft: &DetailLook, numbers: &DetailNumbers) -> f32;
}

/// Changes the ranks of crafts. Mods can have such changes ([`Chain`]).
pub trait DetailChange: Send + Sync {
    /// Changes `ranks`, which has a place for each of `crafts`. There is time for `most` crafts.
    /// The answer is the number of crafts for which there was no time.
    fn change(&self, crafts: &[DetailLook], ranks: &mut [f32], most: usize) -> usize;
}

impl Chain<dyn DetailChange> {
    /// Lets the mods change the ranks. A craft concerns a mod with claims when it lists the
    /// vehicle. All mods together have time for `most` crafts, and each of them gets the same
    /// share. `misses` gets the number of a mod and of the crafts for which it had no time.
    pub fn change(
        &self,
        (crafts, ranks): (&[DetailLook], &mut [f32]),
        most: usize,
        mut misses: impl FnMut(u32, usize),
    ) {
        let share = self.share_of(most);
        self.each(
            (crafts, ranks),
            |craft, claimed| claimed.contains(&craft.vehicle),
            |one, crafts, ranks| {
                let missed = one.does.change(crafts, ranks, share);
                if let Some(index) = one.mod_index
                    && missed > 0
                {
                    misses(index, missed);
                }
            },
        );
    }
}

/// The detail of each of `crafts`, of which at most `most` can have full detail. First come the
/// crafts with a player on board, then their targets and attackers, and then the others by
/// `ranks`.
pub fn details(crafts: &[DetailLook], ranks: &[f32], most: usize) -> Vec<Detail> {
    let class = |craft: &DetailLook| match craft {
        craft if craft.has_player => 0,
        craft if craft.is_target || craft.is_threat => 1,
        _ => 2,
    };
    let mut first: Vec<(u8, f32, usize)> = (crafts.iter().zip(ranks).zip(0..))
        .map(|((craft, rank), nth)| (class(craft), *rank, nth))
        .filter(|(class, rank, _)| *class < 2 || *rank < f32::INFINITY)
        .collect();
    first.sort_unstable_by(|a, b| {
        (a.0.cmp(&b.0))
            .then(a.1.total_cmp(&b.1))
            .then(a.2.cmp(&b.2))
    });
    let mut details = vec![Detail::Simple; crafts.len()];
    for (.., nth) in first.into_iter().take(most) {
        details[nth] = Detail::Full;
    }
    details
}

/// The crafts that are near to a player have full detail, the nearest first. All others are
/// simple.
#[derive(Debug, Clone, Copy, Default)]
pub struct NearestFirst;

impl DetailPolicy for NearestFirst {
    fn rank(&self, craft: &DetailLook, numbers: &DetailNumbers) -> f32 {
        if craft.far_m <= numbers.near_m {
            craft.far_m
        } else {
            f32::INFINITY
        }
    }
}
