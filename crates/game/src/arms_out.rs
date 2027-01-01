//! The arms of a body in thick clothes, a little away from the body.
//!
//! An outfit can ask for a turn of the upper arms (`character_gen::arms_out`).
//! `ArmsSpread` on the root of a dressed body carries this turn out. `spread`
//! runs after everything that poses the body, which includes the head look,
//! the aim of a gun and a ragdoll. It runs before everything that reads the
//! places of the bones: the helper joints, the cloth and the cut limbs.
//! `gather` takes the turn off again at the start of the next frame, so it
//! never adds up, and no clip and no ragdoll ever sees it.
//!
//! The simulation knows nothing of it. Its hits, blocks, shots and cuts come
//! from a skeleton of its own. While a drawn hand follows the simulation's
//! blade or aims a gun, its arm gets no turn, so the hand stays where it has
//! to be. The cast says so for each body that it poses (`Busy`). A share that
//! has to change goes over in `GOES_OVER_S` of game time at every frame rate.
//!
//! A `dump` tells in `facts.arms_out` how many bodies have a turn, and the
//! shares and turns of each of them.

use bevy::prelude::*;
use character_gen::arms_out::{ArmsOut, Hold};
use console::{DumpDue, DumpFacts};

#[cfg(feature = "probes")]
pub(crate) mod probes;

/// How long an arm takes to get its turn back or to lose it, in seconds.
pub const GOES_OVER_S: f32 = 0.2;

/// A body that nobody posed for longer than this, in seconds, starts over with
/// the shares that it should have. Nobody saw it meanwhile.
const FORGETS_S: f32 = 1.0;

/// What a body does with its arms in the frame for which it was posed. The
/// left arm comes first.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Busy {
    /// The game time of the pose in milliseconds.
    pub ms: f64,
    /// How far something else than a clip decides where each hand is, from 0
    /// to 1, such as the simulation's blade or an aimed gun. It changes
    /// smoothly by itself, and the arm loses its turn as fast.
    pub led: [f32; 2],
    /// Both arms lose their turn, such as in a ragdoll.
    pub lets_go: bool,
    /// The hands hold weapons. They keep their direction, so a blade points
    /// where it did without the turn.
    pub armed: bool,
}

/// The rotation of a bone without the turn, and the one that is drawn.
#[derive(Debug, Clone, Copy)]
struct Turned {
    bone: Entity,
    clip: Quat,
    drawn: Quat,
}

/// On the root of a body whose outfits turn its upper arms outward.
#[derive(Component, Debug, Clone)]
pub struct ArmsSpread {
    rule: ArmsOut,
    /// The bones that the rule reads, by the numbers of their nodes.
    bones: Vec<(usize, Entity)>,
    /// What the cast said about this frame.
    pub busy: Option<Busy>,
    /// What the cast said last.
    was: Option<Busy>,
    /// The share of the turn that each arm has, and the share by which the
    /// hands keep their direction. Both change evenly (`soft`).
    free: [f32; 2],
    keeps: f32,
    turned: Vec<Turned>,
}

impl ArmsSpread {
    /// For the body whose bones are `ir_nodes`, and whose entities are
    /// `nodes`. `degrees` is what its outfits ask for. None when they ask for
    /// nothing.
    pub fn new(
        ir_nodes: &[asset_odyssey::model::NodeIr],
        nodes: &[Entity],
        degrees: f32,
    ) -> Option<Self> {
        let rule = ArmsOut::new(ir_nodes, degrees)?;
        let bones = (rule.nodes())
            .map(|node| Some((node, *nodes.get(node)?)))
            .collect::<Option<_>>()?;
        Some(Self {
            rule,
            bones,
            busy: None,
            was: None,
            free: [1.0; 2],
            keeps: 0.0,
            turned: Vec::new(),
        })
    }

    /// Puts the turn on the body `root`. A body that has one already keeps its
    /// shares, and the turn of the last frame can still be taken off.
    pub fn put_on(self, root: &mut EntityCommands) {
        root.entry::<Self>()
            .and_modify({
                let new = self.clone();
                move |mut old| {
                    if old.bones == new.bones {
                        old.rule = new.rule;
                    } else {
                        *old = new;
                    }
                }
            })
            .or_insert(self);
    }

    /// Moves the shares on to the time of `busy`. Since the last frame they
    /// went toward what the cast said in that frame. A change that shows for
    /// the first time now starts now, so no part of it is over already. At a
    /// low frame rate this part would be large.
    fn step(&mut self, busy: Busy) {
        let since = |was: Busy| ((busy.ms - was.ms) / 1000.0) as f32;
        let (toward, change) = match self.was.replace(busy) {
            Some(was) if (0.0..FORGETS_S).contains(&since(was)) => (was, since(was) / GOES_OVER_S),
            _ => (busy, 1.0),
        };
        let moved = |share: f32, to: f32| share + (to - share).clamp(-change, change);
        let wanted = if toward.lets_go { 0.0 } else { 1.0 };
        for (free, led) in self.free.iter_mut().zip(busy.led) {
            *free = moved(*free, wanted).min(1.0 - led.clamp(0.0, 1.0));
        }
        self.keeps = moved(self.keeps, if toward.armed { 1.0 } else { 0.0 });
    }

    fn hold(&self) -> Hold {
        Hold {
            free: self.free.map(soft),
            keeps_way: [soft(self.keeps); 2],
        }
    }

    /// How far each upper arm is turned now, in degrees, and the shares.
    fn facts(&self) -> serde_json::Value {
        let turns: Vec<f32> = (self.turned.iter().step_by(2))
            .map(|one| one.drawn.angle_between(one.clip).to_degrees())
            .collect();
        serde_json::json!({ "degrees": turns, "free": self.free, "keeps_way": self.keeps })
    }
}

/// An even change with a soft start and a soft end.
fn soft(share: f32) -> f32 {
    share * share * (3.0 - 2.0 * share)
}

pub struct ArmsOutPlugin;

impl Plugin for ArmsOutPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(PreUpdate, gather).add_systems(
            PostUpdate,
            spread
                .after(crate::loose_parts::PosesBones)
                .before(crate::settled::BonesDriven)
                .before(crate::loose_parts::solve)
                .before(crate::dismemberment::Severed)
                .before(bevy::transform::TransformSystems::Propagate),
        );
    }
}

/// Takes the turns of the last frame off, before anything poses the bodies. A
/// bone that has another rotation by now is left alone. The renderer is not
/// told, because `spread` puts the same turn back on a body that lies still.
pub(crate) fn gather(bodies: Query<&ArmsSpread>, mut transforms: Query<&mut Transform>) {
    for one in bodies.iter().flat_map(|body| &body.turned) {
        if let Ok(mut transform) = transforms.get_mut(one.bone)
            && transform.rotation == one.drawn
        {
            transform.bypass_change_detection().rotation = one.clip;
        }
    }
}

/// Turns the arms of every body whose outfits ask for it.
pub(crate) fn spread(
    mut bodies: Query<(Entity, &mut ArmsSpread)>,
    mut transforms: Query<&mut Transform>,
    (mut facts, dump_due): (ResMut<DumpFacts>, Res<DumpDue>),
) {
    for (_, mut body) in &mut bodies {
        let body = &mut *body;
        if let Some(busy) = body.busy.take() {
            body.step(busy);
        }
        if body.free == [0.0; 2] {
            // `gather` put these bones back without telling the renderer.
            for one in body.turned.drain(..) {
                if let Ok(mut transform) = transforms.get_mut(one.bone) {
                    transform.set_changed();
                }
            }
            continue;
        }
        let entity = |node: usize| {
            let (_, entity) = body.bones.iter().find(|(own, _)| *own == node)?;
            Some(*entity)
        };
        let turns = body.rule.turns(body.hold(), |node| {
            let place = transforms.get(entity(node)?).ok()?;
            Some((place.translation, place.rotation))
        });
        let before = std::mem::take(&mut body.turned);
        for (node, drawn) in turns.into_iter().flatten() {
            let Some(bone) = entity(node) else { continue };
            let Ok(mut transform) = transforms.get_mut(bone) else {
                continue;
            };
            let clip = transform.rotation;
            let last = before.iter().find(|one| one.bone == bone);
            if last.is_some_and(|last| last.drawn == drawn) {
                transform.bypass_change_detection().rotation = drawn;
            } else if clip != drawn || last.is_some() {
                transform.rotation = drawn;
            }
            body.turned.push(Turned { bone, clip, drawn });
        }
    }
    if dump_due.0 {
        let all: Vec<_> = (bodies.iter())
            .map(|(root, body)| (root.to_string(), body.facts()))
            .collect();
        facts.0.insert(
            "arms_out".into(),
            serde_json::json!({ "bodies": all.len(), "arms": all }),
        );
    }
}
