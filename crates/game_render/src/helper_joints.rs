//! The helper joints of outfits in the game.
//!
//! A stiff plate over a joint of the body, such as a knee guard, hangs on a
//! bone of its own that no clip moves (`character_gen::helper_joints`). `follow`
//! works out the places of these bones in every frame, as soon as all other
//! bones have theirs. It belongs to `TransformSystems::Propagate`, so everything
//! that reads the places of bones after that set sees the joints where they
//! are in this frame. All detail levels of a body share the joints.
//!
//! A `dump` tells in `facts.helper_joints` how many bodies have joints, how
//! many joints there are, how long the last frame worked on them, and how far
//! a plate was from its place when the frame was drawn.

use std::time::Instant;

use bevy::camera::visibility::VisibilitySystems;
use bevy::math::{Affine3A, Vec3A};
use bevy::prelude::*;
use bevy::transform::TransformSystems;
use bevy::transform::systems::{propagate_parent_transforms, sync_simple_transforms};
pub use character_gen::helper_joints::HelperJoint;
use console::{DumpDue, DumpFacts};

/// A joint that is less than this away from its place, in metres and in parts
/// of a turn, is left alone. The renderer then knows that a body lies still.
const STILL: f32 = 1e-6;

/// How far the points of a plate are from its fixed place, about, in metres.
const PLATE: f32 = 0.1;

/// The most joints on cut pieces that a body keeps. A body in a training hall
/// can be cut and made whole again without end.
const MOST_CUT: usize = 32;

pub struct HelperJointsPlugin;

impl Plugin for HelperJointsPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            PostUpdate,
            follow
                .in_set(TransformSystems::Propagate)
                .after(propagate_parent_transforms)
                .after(sync_simple_transforms),
        )
        .add_systems(
            PostUpdate,
            tell_off.after(VisibilitySystems::CheckVisibility),
        );
    }
}

/// One joint and the entities that it needs.
#[derive(Debug, Clone)]
struct Driven {
    joint: HelperJoint,
    entity: Entity,
    /// What the joint hangs on.
    above: Entity,
    /// The bones that it follows, in the order of `HelperJoint::bones`.
    bones: Vec<Entity>,
    /// Whether a cut left its bones on more than one loose piece. It then keeps
    /// its place under the bone that it hangs on.
    is_parted: bool,
}

/// On the root of a dressed body whose outfits have helper joints.
#[derive(Component, Debug, Clone, Default)]
pub struct HelperJoints {
    own: Vec<Driven>,
    /// The joints on the pieces that were cut off, the newest piece last.
    cut: Vec<Driven>,
}

impl HelperJoints {
    /// For a body whose nodes are the entities `nodes`. None when it has no
    /// helper joints.
    pub fn new(joints: &[HelperJoint], nodes: &[Entity]) -> Option<Self> {
        let own: Vec<Driven> = (joints.iter())
            .filter_map(|joint| {
                let bones = bones(joint, |node| nodes.get(node).copied())?;
                Some(Driven {
                    entity: *nodes.get(joint.node)?,
                    above: bones[0],
                    bones,
                    is_parted: false,
                    joint: joint.clone(),
                })
            })
            .collect();
        (!own.is_empty()).then(|| Self {
            own,
            cut: Vec::new(),
        })
    }

    /// Notes the nodes of the side that was cut off. They hang on `root`, and a
    /// node that this side does not have is None. `is_whole` says whether all
    /// bones of a joint are on one loose piece, on the side that stays and on the
    /// side that goes. Otherwise the joint stays on its largest bone as it was at
    /// the moment of the cut, because its other bones fall in another way.
    pub fn cut(
        &mut self,
        root: Entity,
        nodes: &[Option<Entity>],
        is_whole: [&dyn Fn(&HelperJoint) -> bool; 2],
    ) {
        let [stays, goes] = is_whole;
        let node = |node: usize| nodes.get(node).copied().flatten();
        let whole = self.own.iter().filter(|own| goes(&own.joint));
        self.cut.extend(whole.filter_map(|own| {
            Some(Driven {
                entity: node(own.joint.node)?,
                above: root,
                bones: bones(&own.joint, node)?,
                is_parted: false,
                joint: own.joint.clone(),
            })
        }));
        let old = self.cut.len().saturating_sub(MOST_CUT);
        self.cut.drain(..old);
        for own in &mut self.own {
            own.is_parted |= !stays(&own.joint);
        }
    }

    /// The body is whole again.
    pub fn mend(&mut self) {
        self.cut.clear();
        for own in &mut self.own {
            own.is_parted = false;
        }
    }

    /// The joints that follow their bones.
    fn following(&self) -> impl Iterator<Item = &Driven> {
        (self.own.iter().chain(&self.cut)).filter(|driven| !driven.is_parted)
    }

    /// How far a plate of the size `PLATE` is from the place that the bones of
    /// this moment give it, in metres.
    pub fn off(&self, places: &Query<&GlobalTransform>) -> f32 {
        let place = |entity: Entity| Some(places.get(entity).ok()?.affine());
        let mut most = 0.0f32;
        for driven in self.following() {
            let wanted = (driven.joint).follow(|bone| place(*driven.bones.get(bone)?));
            let Some((wanted, now)) = wanted.zip(place(driven.entity)) else {
                continue;
            };
            let middle = (driven.joint.to_rest.inverse()).transform_point3a(driven.joint.middle);
            for side in [Vec3A::X, Vec3A::Y, Vec3A::Z] {
                for point in [middle - side * PLATE, middle + side * PLATE] {
                    let (a, b) = (
                        wanted.transform_point3a(point),
                        now.transform_point3a(point),
                    );
                    most = most.max(a.distance(b));
                }
            }
        }
        most
    }
}

fn bones(joint: &HelperJoint, node: impl Fn(usize) -> Option<Entity>) -> Option<Vec<Entity>> {
    (joint.bones.iter()).map(|bone| node(bone.node)).collect()
}

/// Puts every helper joint at its place.
fn follow(
    bodies: Query<&HelperJoints>,
    mut places: Query<(&mut Transform, &mut GlobalTransform)>,
    (mut facts, dump_due): (ResMut<DumpFacts>, Res<DumpDue>),
) {
    let started = Instant::now();
    let mut joints = 0;
    for body in &bodies {
        for driven in body.following() {
            joints += 1;
            let place =
                |entity: Entity| -> Option<Affine3A> { Some(places.get(entity).ok()?.1.affine()) };
            let wanted = (driven.joint).follow(|bone| place(*driven.bones.get(bone)?));
            let Some((wanted, above)) = wanted.zip(place(driven.above)) else {
                continue;
            };
            let local = Transform::from_matrix((above.inverse() * wanted).into());
            let Ok((mut own, mut global)) = places.get_mut(driven.entity) else {
                continue;
            };
            if is_close(&own, &local) {
                continue;
            }
            *own = local;
            *global = GlobalTransform::from(above).mul_transform(local);
        }
    }
    if dump_due.0 {
        facts.0.insert(
            "helper_joints".into(),
            serde_json::json!({
                "bodies": bodies.iter().count(),
                "joints": joints,
                "ms": started.elapsed().as_secs_f64() * 1000.0,
            }),
        );
    }
}

/// Tells a dump how far the plates are from their places at the end of a frame.
fn tell_off(
    bodies: Query<&HelperJoints>,
    places: Query<&GlobalTransform>,
    (mut facts, dump_due): (ResMut<DumpFacts>, Res<DumpDue>),
) {
    if !dump_due.0 {
        return;
    }
    let off = (bodies.iter()).fold(0.0f32, |most, body| most.max(body.off(&places)));
    if let Some(facts) = facts.0.get_mut("helper_joints") {
        facts["off_mm"] = (f64::from(off) * 1000.0).into();
    }
}

fn is_close(a: &Transform, b: &Transform) -> bool {
    a.translation.abs_diff_eq(b.translation, STILL)
        && a.rotation.abs_diff_eq(b.rotation, STILL)
        && a.scale.abs_diff_eq(b.scale, STILL)
}
