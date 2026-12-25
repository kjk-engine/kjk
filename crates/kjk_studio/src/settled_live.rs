//! The new bodies in the character view, their feet on the floor and their
//! hands round their weapons as in play (`kjk_game::settled`).

use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

use asset_odyssey::model::ModelIr;
use bevy::prelude::*;
use kjk_game::scene::{Animator, SceneContent, SceneModel};
use kjk_game::settled::{Fit, HelperBones, InHand, InHands, Looping, Shape};
use kjk_game::viewer::LoadedScene;

use crate::anim_catalog;
use crate::character::CharacterState;
use crate::state::EditorState;

/// The body that was fitted last, and the shapes of the weapons it held.
#[derive(Default)]
pub(crate) struct Fitted {
    /// The body's root in the scene, and the fit of its model.
    body: Option<(Entity, Option<Arc<Fit>>)>,
    shapes: HashMap<String, Arc<Shape>>,
}

/// A gun, told by its model. A stun baton is not one.
fn gun(ir: &ModelIr) -> bool {
    kjk_game::weapons::GunShape::of(ir).is_some() && !ir.name.to_ascii_lowercase().contains("stun")
}

/// The number of the ready stance that `clip` belongs to (`c7a1`: 7), else
/// the one for what the hands hold.
fn stance(clip: &str, held: &InHands) -> u8 {
    let name = clip.as_bytes();
    if let [letter, digit, next, ..] = name
        && letter.is_ascii_alphabetic()
        && digit.is_ascii_digit()
        && next.is_ascii_alphabetic()
    {
        return digit - b'0';
    }
    match held {
        [Some(left), Some(right)] if left.gun && right.gun => 6,
        [Some(_), Some(_)] => 4,
        [None, Some(right)] if right.gun => 5,
        _ => 2,
    }
}

/// What hangs from the weapon nodes of the body `on`, left and right.
fn in_hands(
    (scene, on): (&LoadedScene, usize),
    models: &Query<(Entity, &SceneModel)>,
    transforms: &Query<&Transform>,
    shapes: &mut HashMap<String, Arc<Shape>>,
) -> InHands {
    let mut held = InHands::default();
    let nodes = &scene.models[on].ir.nodes;
    for (index, placed) in scene.models.iter().enumerate() {
        let side = (placed.hook)
            .filter(|(body, _)| *body == on)
            .and_then(|(_, node)| kjk_game::settled::side(&nodes.get(node)?.name));
        let root = models.iter().find(|(_, model)| model.index == index);
        if let (Some(side), Some((root, _))) = (side, root) {
            let shape =
                (shapes.entry(placed.ir.name.clone())).or_insert_with(|| Shape::of(&placed.ir));
            held[side] = Some(InHand {
                shape: shape.clone(),
                local: (transforms.get(root).copied()).unwrap_or(Transform::IDENTITY),
                gun: gun(&placed.ir),
            });
        }
    }
    held
}

/// Keeps the body in the view fitted to the clip it plays and the weapons it
/// holds.
#[allow(clippy::too_many_arguments, clippy::type_complexity)]
pub(crate) fn follow(
    mut commands: Commands,
    mut fitted: Local<Fitted>,
    (state, cs): (Res<EditorState>, Option<Res<CharacterState>>),
    content: Option<Res<SceneContent>>,
    bodies: Query<(&SceneModel, Option<&Animator>, Option<&Looping>), With<HelperBones>>,
    models: Query<(Entity, &SceneModel)>,
    transforms: Query<&Transform>,
) {
    let (Some(cs), Some(content)) = (cs, content) else {
        return;
    };
    let scene = &*content.0;
    let Some(body) = cs.body_model_idx.filter(|&body| body < scene.models.len()) else {
        return;
    };
    let Some((root, _)) = models.iter().find(|(_, model)| model.index == body) else {
        return;
    };
    let Ok((model, animator, looping)) = bodies.get(root) else {
        return;
    };
    let Some(clip) = animator.map(Animator::clip) else {
        if looping.is_some() {
            commands.entity(root).remove::<Looping>();
        }
        return;
    };
    let fitted = &mut *fitted;
    let held = in_hands((scene, body), &models, &transforms, &mut fitted.shapes);
    if looping.is_some_and(|looping| looping.shows(clip, &held, &model.nodes)) {
        return;
    }
    let ir = &scene.models[body].ir;
    if fitted.body.as_ref().is_none_or(|(on, _)| *on != root) {
        let mut cache = BTreeMap::new();
        let resolver = &state.setup.resolver;
        let ready = (1..=11u8)
            .filter_map(|number| {
                let name = format!("g{number}r1");
                let clip = kjk_game::viewer::clip(&mut cache, resolver, cs.game, ir, &name);
                Some((number, clip.ok()??))
            })
            .collect();
        let skin = cs.creator.whole_skin(ir);
        fitted.body = Some((root, Fit::new(Arc::new(ir.clone()), skin, ready)));
    }
    let Some((_, Some(fit))) = &fitted.body else {
        return;
    };
    let own = if anim_catalog::is_ja_clip_id(&clip.name) {
        1.0
    } else {
        0.0
    };
    let keys = (cs.ja_clip_cache.iter())
        .find(|(_, cached)| Arc::ptr_eq(cached, clip))
        .and_then(|(key, _)| cs.ja_keys.get(key)?.clone());
    let wield = stance(&clip.name, &held);
    let looping = Looping::new(
        (fit.clone(), ir, &model.nodes),
        clip.clone(),
        (held, wield, own, keys),
    );
    commands.entity(root).insert(looping);
}
