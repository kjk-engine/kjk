//! The clips of a character, matched to its nodes by the thread that reads it.
//!
//! `animations.2da` gives a humanoid more than 300 clips. Each of them is
//! matched by name to the nodes of the body and to those of the head. The frame
//! that showed a character for the first time did all of it, and it took 10 to
//! 15 ms longer. Now that frame only adds the entities of the nodes.

use std::collections::HashMap;
use std::sync::Arc;

use asset_odyssey::anim::AnimationIr;
use asset_odyssey::model::ModelIr;
use bevy::prelude::Entity;

use crate::acting;
use crate::scene::Unbound;
use crate::viewer::{HeadRigid, Placed};

/// The clips of one character on its body and on the head that hangs on it.
pub struct Matched {
    /// The body and how many nodes it has.
    body: (String, usize),
    acted: Vec<(u16, Unbound)>,
    head: Option<Head>,
}

struct Head {
    name: String,
    nodes: usize,
    /// The body's clips on the head, by their addresses. None for a clip that
    /// the head does not play.
    clips: HashMap<usize, Option<Unbound>>,
    /// Those clips. While they are kept, no other clip gets their addresses.
    _kept: Vec<Arc<AnimationIr>>,
}

fn address(clip: &Arc<AnimationIr>) -> usize {
    Arc::as_ptr(clip).addr()
}

impl Matched {
    /// The clips `acted` on the model number `body` of `models` and on its
    /// head. The head also gets `others`, the clips that the body plays besides.
    pub fn of(
        (models, body): (&[Placed], usize),
        acted: &[(u16, Arc<AnimationIr>)],
        others: &[&Option<Arc<AnimationIr>>],
        rigid: &HeadRigid,
    ) -> Option<Arc<Matched>> {
        let ir = &models.get(body)?.ir;
        let acted = acting::matched(ir, acted);
        let head = crate::face::hung_head(models, body).map(|head| {
            let head = &models[head].ir;
            let kept: Vec<Arc<AnimationIr>> = (acted.iter().map(|(_, clip)| clip.clip()))
                .chain(others.iter().filter_map(|clip| clip.as_ref()))
                .cloned()
                .collect();
            let mut on_head = crate::face::matcher(head, rigid);
            Head {
                name: head.name.clone(),
                nodes: head.nodes.len(),
                clips: (kept.iter().map(|clip| (address(clip), on_head(clip)))).collect(),
                _kept: kept,
            }
        });
        Some(Arc::new(Matched {
            body: (ir.name.clone(), ir.nodes.len()),
            acted,
            head,
        }))
    }

    /// The scripted clips on the spawned body `ir`. None when this is not about
    /// that body.
    pub(crate) fn bound(&self, ir: &ModelIr, nodes: &[Entity]) -> Option<acting::Bound> {
        let fits = self.body.0 == ir.name && self.body.1 == ir.nodes.len();
        fits.then(|| acting::bound(&self.acted, nodes))
    }

    /// The body's clip `clip` on the head `ir`. None when it is not known, and
    /// a None within when the head does not play it.
    pub(crate) fn on_head(
        &self,
        ir: &ModelIr,
        clip: &Arc<AnimationIr>,
    ) -> Option<&Option<Unbound>> {
        let head = self.head.as_ref()?;
        (head.name == ir.name && head.nodes == ir.nodes.len())
            .then(|| head.clips.get(&address(clip)))
            .flatten()
    }
}
