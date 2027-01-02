//! What an AI pilot does about a fight as a whole.
//!
//! A pilot can fight on, flee, leave the cargo behind, surrender or call for help. The
//! simulation asks the pilot's [`crate::PilotModel`] with a [`Situation`], and so does the quick
//! calculation of fights that no player sees. Both therefore choose in the same way. The record
//! of a pilot can name a [`ChoiceModel`] that chooses instead.

use std::collections::BTreeMap;
use std::sync::Arc;

use sim_world::craft::{Cargo, Choice, CraftSystems};

use crate::catalog::{PilotDef, VehicleCatalog};
use crate::pilot::PilotRules;

/// How a fight stands for one ship.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Situation {
    /// The share of its hull points that is left, from 0 to 1.
    pub hull: f32,
    /// How strong its own side is, as a share of both sides together. With 0.5 both are
    /// equally strong. Without an enemy it is 1.
    pub odds: f32,
    /// How fast it is with its boost, compared with the fastest enemy. With 1 both are
    /// equally fast.
    pub speed: f32,
    pub cargo: Cargo,
    /// Whether somebody could come to help who attacks nobody yet.
    pub has_friends: bool,
    /// Whether it has called for help in this fight.
    pub has_called: bool,
    /// What it chose last.
    pub now: Choice,
}

/// A pilot who chooses, and how the fight stands for it.
#[derive(Debug, Clone, Copy)]
pub struct ChoiceAsk<'a> {
    pub pilot: &'a PilotDef,
    pub now: Situation,
}

/// A way to choose what AI pilots do about a fight as a whole. The record of a pilot names it as
/// its `choices`. The rules of [`crate::HandlingModel`] for numbers hold here too.
pub trait ChoiceModel: Send + Sync {
    /// The name in the field `choices` of a pilot's record. That of a mod is its id, a colon and
    /// a name.
    fn id(&self) -> &str;

    /// Writes what each of the pilots `asked` chooses to the same place of `out`. A pilot without
    /// an answer does what the model of its record says ([`crate::PilotModel::decide`]). The
    /// answers depend on nothing else, so a fight goes the same way with a player near and
    /// without one.
    fn choose(&self, asked: &[ChoiceAsk<'_>], out: &mut [Option<Choice>]);
}

/// What the pilots of `asked` choose. Each [`ChoiceModel`] gets all of its pilots at once.
pub fn choices(asked: &[ChoiceAsk<'_>], rules: &PilotRules) -> Vec<Choice> {
    let mut of_models: BTreeMap<&str, (&Arc<dyn ChoiceModel>, Vec<usize>)> = BTreeMap::new();
    for (nth, ask) in asked.iter().enumerate() {
        if let Some(model) = &ask.pilot.choices {
            let (_, own) = of_models
                .entry(model.id())
                .or_insert_with(|| (model, Vec::new()));
            own.push(nth);
        }
    }
    let mut chosen = vec![None; asked.len()];
    for (model, own) in of_models.into_values() {
        let rows: Vec<ChoiceAsk<'_>> = own.iter().map(|nth| asked[*nth]).collect();
        let mut out = vec![None; rows.len()];
        model.choose(&rows, &mut out);
        for (nth, choice) in own.into_iter().zip(out) {
            chosen[nth] = choice;
        }
    }
    (chosen.into_iter().zip(asked))
        .map(|(choice, ask)| {
            choice.unwrap_or_else(|| {
                let pilot = ask.pilot;
                pilot.model.decide(&pilot.numbers, rules, &ask.now)
            })
        })
        .collect()
}

impl PilotDef {
    /// Whether the pilot ever does anything but fight.
    pub fn has_choice(&self) -> bool {
        self.choices.is_some() || self.model.has_choice(&self.numbers)
    }
}

impl VehicleCatalog {
    /// How strong a craft is: the square root of the damage that its guns can do in a
    /// second times the points that it can lose. The strengths of the ships of a group can
    /// be added. A group of two then stands up to a single ship that has twice the damage
    /// and twice the points of each of them.
    pub fn strength(&self, systems: &CraftSystems) -> f32 {
        let guns = (systems.parts.iter())
            .filter(|part| part.integrity > 0)
            .filter_map(|part| self.gun(part.part));
        let per_s: f32 = guns
            .map(|gun| {
                f32::from(gun.shot.record.damage) * 1_000.0 / f32::from(gun.interval_ms.max(1))
            })
            .sum();
        let shields: i32 = systems.shields.iter().sum();
        let points = systems.hull.saturating_add(shields).max(0) as f32;
        (per_s * points).sqrt()
    }
}
