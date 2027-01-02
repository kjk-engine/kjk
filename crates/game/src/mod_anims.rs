//! The movement of a body in the animations of mods (`kjk_anim`, `docs/modding-sdk/animations.md`).
//!
//! The record of an animation has its turns, directions and places along the axes of the
//! character: to the right, forward and up. A clip of a model has them inside the bone's parent.
//! So each body gets a clip of its own, made from its rest pose. An animation can also be a clip
//! of another model.

use std::sync::Arc;

use asset_odyssey::anim::{AnimationIr, NodeTrack, sample_orientation};
use asset_odyssey::model::ModelIr;
use bevy::math::{EulerRot, Quat, Vec3};
use kjk_anim::records::KeyRecord;
use kjk_anim::{AnimCatalog, AnimDef};

/// How long a body goes into an animation whose record does not say it, in seconds.
const FADE_S: f32 = 0.25;
/// The shortest such time. A clip with a time of 0 would get the usual time (`scene::Animator`).
const LEAST_FADE_S: f32 = 0.001;
/// A bone turns at most this far between two keys of the clip, in degrees. A clip takes the
/// shortest way from one key to the next, so a record's longer turn gets keys in between.
const STEP_DEG: f32 = 45.0;
/// A joint closer to the next one than this, in metres, does not say where a bone points.
const LEAST_BONE_M: f32 = 0.01;
/// Two directions are opposite if their cosine is below this.
const OPPOSITE: f32 = -0.9999;

/// The clip of an animation with `bones` while it is made for a body.
struct Making<'a> {
    body: &'a ModelIr,
    /// The turns of the nodes so far, by their numbers. A node stands behind the one it hangs on.
    turns: Vec<Vec<(f32, [f32; 4])>>,
}

impl Making<'_> {
    /// How the parent of `node` is turned at `at_s` in the axes of the character.
    fn parent_turn(&self, node: usize, at_s: Option<f32>) -> Quat {
        let mut turn = Quat::IDENTITY;
        let mut next = self.body.nodes[node].parent;
        while let Some(parent) = next {
            let moved = at_s.and_then(|at_s| sample_orientation(&self.turns[parent], at_s));
            let own = moved.unwrap_or(self.body.nodes[parent].rotation);
            turn = Quat::from_array(own) * turn;
            next = self.body.nodes[parent].parent;
        }
        turn.normalize()
    }

    /// The turns of a bone whose keys say how far it turns away from its rest pose.
    fn turned(&self, node: usize, keys: &[(f32, Vec3)]) -> Vec<(f32, [f32; 4])> {
        let parent = self.parent_turn(node, None);
        let rest = Quat::from_array(self.body.nodes[node].rotation);
        let own = |turn: Quat| (parent.inverse() * turn * parent * rest).normalize();
        turns(keys)
            .into_iter()
            .map(|(at_s, turn)| (at_s, own(turn).to_array()))
            .collect()
    }

    /// The turns of a bone whose keys say where it points. It gets a key at each moment at which
    /// a bone above it has one too, because it does not go along with their turns.
    fn pointing(&self, node: usize, keys: &[(f32, Vec3)]) -> Vec<(f32, [f32; 4])> {
        let nodes = &self.body.nodes;
        let bones = nodes.iter().filter(|bone| bone.parent == Some(node));
        let bones = bones.map(|bone| Vec3::from_array(bone.translation));
        let next = bones.max_by(|a, b| a.length().total_cmp(&b.length()));
        let Some(next) = next.filter(|next| next.length() > LEAST_BONE_M) else {
            return Vec::new();
        };
        let (Some(first), Some(last)) = (keys.first(), keys.last()) else {
            return Vec::new();
        };
        let mut times: Vec<f32> = keys.iter().map(|(at_s, _)| *at_s).collect();
        let mut above = nodes[node].parent;
        while let Some(parent) = above {
            let own = self.turns[parent].iter().map(|(at_s, _)| *at_s);
            times.extend(own.filter(|at_s| (first.0..=last.0).contains(at_s)));
            above = nodes[parent].parent;
        }
        times.sort_by(f32::total_cmp);
        times.dedup();
        let own_rest = Quat::from_array(nodes[node].rotation);
        let rest = self.parent_turn(node, None) * own_rest;
        let rest_way = (rest * next).normalize();
        (times.into_iter())
            .map(|at_s| {
                let way = way_at(keys, at_s);
                let turn = Quat::from_rotation_arc(rest_way, way) * rest;
                let own = self.parent_turn(node, Some(at_s)).inverse() * turn;
                (at_s, own.normalize().to_array())
            })
            .collect()
    }
}

/// Where a bone points at `at_s`, between the two keys around it.
fn way_at(keys: &[(f32, Vec3)], at_s: f32) -> Vec3 {
    let after = keys.partition_point(|(key_s, _)| *key_s < at_s);
    let (to_s, to) = keys[after.min(keys.len() - 1)];
    let (from_s, from) = keys[after.saturating_sub(1)];
    let share = if to_s > from_s {
        ((at_s - from_s) / (to_s - from_s)).clamp(0.0, 1.0)
    } else {
        1.0
    };
    let [from, to] = [from.normalize_or_zero(), to.normalize_or_zero()];
    if from.dot(to) < OPPOSITE {
        // No direction lies in the middle of two opposite ones. The bone stays at the first one.
        return if share < 1.0 { from } else { to };
    }
    // The bone turns with the same speed all the way, as between two keys of the model.
    Quat::IDENTITY.slerp(Quat::from_rotation_arc(from, to), share) * from
}

/// The turn around the axis to the right, then around the one forward and then around the one
/// up, in degrees.
fn turn_of(degrees: Vec3) -> Quat {
    let [x, y, z] = degrees.to_array().map(f32::to_radians);
    Quat::from_euler(EulerRot::ZYX, z, y, x)
}

/// The keys of one field of the record, each with its time.
fn keyed(keys: &[KeyRecord], field: fn(&KeyRecord) -> Option<[f32; 3]>) -> Vec<(f32, Vec3)> {
    (keys.iter())
        .filter_map(|key| Some((key.at_s, Vec3::from_array(field(key)?))))
        .collect()
}

/// The turns at the keys, and between two keys that are far from each other.
fn turns(keys: &[(f32, Vec3)]) -> Vec<(f32, Quat)> {
    let mut all = Vec::with_capacity(keys.len());
    let mut before: Option<(f32, Vec3)> = None;
    for &(at_s, turn) in keys {
        if let Some((from_s, from)) = before {
            let steps = ((turn - from).abs().max_element() / STEP_DEG).ceil() as u32;
            for step in 1..steps {
                let share = step as f32 / steps as f32;
                let between_s = from_s + (at_s - from_s) * share;
                all.push((between_s, turn_of(from.lerp(turn, share))));
            }
        }
        all.push((at_s, turn_of(turn)));
        before = Some((at_s, turn));
    }
    all
}

/// The clip for `body` of an animation with `bones`. A bone that the body does not have is left
/// out. `None` when the body has none of them, or when the animation comes from a model.
pub fn clip_of(def: &AnimDef, body: &ModelIr) -> Option<AnimationIr> {
    let length = def.record.length_s?;
    let scale = body.animation_scale;
    let mut making = Making {
        body,
        turns: vec![Vec::new(); body.nodes.len()],
    };
    let mut bones: Vec<(usize, &[KeyRecord])> = (def.record.bones.iter())
        .filter_map(|(bone, keys)| Some((body.node_index(bone)?, keys.as_slice())))
        .collect();
    // The bones that others hang on come first.
    bones.sort_by_key(|(node, _)| *node);
    let mut tracks = Vec::new();
    for (node, keys) in bones {
        let (turn, way) = (
            keyed(keys, |key| key.turn_deg),
            keyed(keys, |key| key.points),
        );
        making.turns[node] = if way.is_empty() {
            making.turned(node, &turn)
        } else {
            making.pointing(node, &way)
        };
        // A model with a scale of 0 for its places cannot move its bones.
        let moves = keyed(keys, |key| key.move_m).into_iter();
        let moves = moves.filter(|_| scale != 0.0);
        let back = making.parent_turn(node, None).inverse();
        let track = NodeTrack {
            node: body.nodes[node].name.clone(),
            positions: moves
                .map(|(at_s, to)| (at_s, (back * to / scale).to_array()))
                .collect(),
            orientations: making.turns[node].clone(),
        };
        if !track.positions.is_empty() || !track.orientations.is_empty() {
            tracks.push(track);
        }
    }
    (!tracks.is_empty()).then(|| AnimationIr {
        name: def.name.clone(),
        length,
        transition: fade(def, FADE_S),
        root: None,
        tracks,
        settings: Vec::new(),
        events: Vec::new(),
    })
}

fn fade(def: &AnimDef, usual: f32) -> f32 {
    def.record
        .fade_s
        .map_or(usual, |fade| fade.max(LEAST_FADE_S))
}

/// The clips of `catalog` for `body`, each with the number that a character plays. `clip` finds a
/// clip of a model by the names of both, as the body can play it. An animation that the body
/// cannot play is left out.
pub fn clips(
    catalog: &AnimCatalog,
    body: &ModelIr,
    mut clip: impl FnMut(&str, &str) -> Result<Option<Arc<AnimationIr>>, String>,
) -> Result<Vec<(u16, Arc<AnimationIr>)>, String> {
    let mut all = Vec::new();
    for def in catalog.iter() {
        let made = match def.source() {
            Some((model, name)) => clip(model, name)?.map(|own| AnimationIr {
                name: def.name.clone(),
                transition: fade(def, own.transition),
                ..(*own).clone()
            }),
            None => clip_of(def, body),
        };
        all.extend(made.map(|made| (def.number, Arc::new(made))));
    }
    Ok(all)
}
