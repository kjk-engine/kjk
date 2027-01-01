//! What takes long before a dressed body can move, done by the thread that
//! reads the character.
//!
//! A body needs a copy of its model for its rig (`cast::BodyRig`), a ragdoll
//! fitted to its skin (`ragdolls::Doll`), the measures of its hips for a hilt on
//! the belt (`hilt_stow::HipRig`), and the outside of its clothes for the other
//! weapons (`stow_fit::Rests`). Each of them reads the whole skin. A
//! dressed body has more than 50,000 points, so the frame that showed the
//! character for the first time took 20 ms longer for them.
//!
//! The name of a dressed body says what its model holds. The copy is therefore
//! made once for each name, and it is kept for as long as the game runs.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use asset_odyssey::model::{MADE, ModelIr};

use crate::ragdolls::{Doll, humanoid_doll};

#[derive(Clone)]
struct Ahead {
    model: &'static ModelIr,
    doll: Option<Arc<Doll>>,
}

/// The bodies that are ready, by the names of their models.
static BODIES: Mutex<BTreeMap<String, Ahead>> = Mutex::new(BTreeMap::new());

fn bodies() -> MutexGuard<'static, BTreeMap<String, Ahead>> {
    BODIES.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Gets the dressed body `ir` ready. Any other model is left as it is.
pub fn prepare(ir: &ModelIr) {
    if !ir.name.contains(MADE) || bodies().contains_key(&ir.name) {
        return;
    }
    crate::hilt_stow::HipRig::cached(ir);
    crate::stow_fit::Rests::cached(ir);
    let model: &'static ModelIr = Box::leak(Box::new(ir.clone()));
    let doll = humanoid_doll(model, &crate::cast::rest_of(model));
    bodies().insert(ir.name.clone(), Ahead { model, doll });
}

/// The copy of the model `ir` that lasts as long as the game runs, if it is
/// ready.
pub(crate) fn model(ir: &ModelIr) -> Option<&'static ModelIr> {
    let model = bodies().get(&ir.name)?.model;
    (model.nodes.len() == ir.nodes.len() && model.meshes.len() == ir.meshes.len()).then_some(model)
}

/// The ragdoll of the body `ir`, if it is ready.
pub(crate) fn doll(ir: &ModelIr) -> Option<Arc<Doll>> {
    let ahead = bodies().get(&ir.name)?.clone();
    ahead.doll.filter(|_| std::ptr::eq(ahead.model, ir))
}
