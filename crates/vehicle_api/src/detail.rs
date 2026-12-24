//! How closely the crafts of a cell are simulated.
//!
//! A cell with few crafts simulates all of them at full detail. In a large battle, the crafts
//! that no player can see well drop to simple detail. Their AI pilots and gunners then move
//! the controls only in some of the ticks, several shots of a gun fly as one, and a shot
//! meets a stretched sphere in the place of the hull. No craft stores its detail, and none of its
//! numbers change with it. So a craft can have another detail in every tick.

use sim_core::SimId;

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

/// Decides which crafts of a cell keep full detail. Only one crate can put another policy in
/// the place of [`NearestFirst`].
pub trait DetailPolicy: Send + Sync {
    /// The detail of each of `crafts`, in the same order. The engine asks only about cells
    /// with more than [`DetailNumbers::most`] crafts.
    fn choose(&self, crafts: &[DetailLook], numbers: &DetailNumbers) -> Vec<Detail>;
}

/// The crafts with a player on board come first, then their targets and attackers, and then
/// the crafts that are near, the nearest first. All others are simple.
#[derive(Debug, Clone, Copy, Default)]
pub struct NearestFirst;

impl DetailPolicy for NearestFirst {
    fn choose(&self, crafts: &[DetailLook], numbers: &DetailNumbers) -> Vec<Detail> {
        let rank = |craft: &DetailLook| match craft {
            craft if craft.has_player => Some(0),
            craft if craft.is_target || craft.is_threat => Some(1),
            craft => (craft.far_m <= numbers.near_m).then_some(2),
        };
        let mut first: Vec<(u8, f32, usize)> = (crafts.iter().enumerate())
            .filter_map(|(nth, craft)| Some((rank(craft)?, craft.far_m, nth)))
            .collect();
        first.sort_unstable_by(|a, b| {
            (a.0.cmp(&b.0))
                .then(a.1.total_cmp(&b.1))
                .then(a.2.cmp(&b.2))
        });
        let mut details = vec![Detail::Simple; crafts.len()];
        for (.., nth) in first.into_iter().take(numbers.most) {
            details[nth] = Detail::Full;
        }
        details
    }
}
