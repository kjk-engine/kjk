//! A body's head turned toward what it looks at (S7), drawn only: whom
//! its line pairs it with in a conversation, held level over a leaning
//! spine, and down a raised gun's sight. One owner of the head's and neck's
//! turns (`Head::turn`), so the look, the level hold and the aim never
//! fight or add up from frame to frame.

use bevy::prelude::*;

use asset_ja::g2::{Local, Player as G2};
use asset_ja::rig::audit_off;
use asset_odyssey::hooks;
use asset_odyssey::model::ModelIr;
use script_ncs::vm::ObjectId;
use sim::motion::{Anim, MotionState};
use sim::{EntityState, Instances, Kind, SimId, Snapshot};

use crate::cast::{LinePair, edit, entity, line_pair, on_stunts, turn_under};
use crate::transforms::Transforms;

/// Who looks at whom in the conversations under way (S7), whether or not
/// one holds the world (a body S2 turns short of its listener leaves the
/// rest to its head), and how far the looker's head turns (degrees, its
/// `head_arc_h`; a player's by its persona's appearance): each line's pair
/// (`line_pair`) at each other, but in an animated cut, a body that the
/// shown line poses on a stunt clip (`on_stunts`) and a body on the
/// head-follow lock list. A head of no arc does not turn [verify]. None
/// with no conversation under way (free play).
pub(crate) fn looks(snapshot: &Snapshot, level: &sim::Level) -> Vec<(SimId, SimId, f32)> {
    let Some(scripts) = level
        .scripts()
        .filter(|_| !snapshot.talk.conversations.is_empty())
    else {
        return Vec::new();
    };
    let objects = Instances::in_snapshot(level, snapshot);
    let arc = |id: SimId| {
        let entity = entity(snapshot, id)?;
        match entity.kind {
            Kind::Avatar(seat) => {
                let (row, _) = sim::persona::dressed(snapshot, seat)?;
                Some(scripts.head_arc(row))
            }
            _ => Some(objects.of_entity(entity)?.body?.head_arc_h),
        }
    };
    let mut looks = Vec::new();
    for talk in &snapshot.talk.conversations {
        if scripts
            .dialogue(&talk.dialog)
            .is_none_or(|dlg| dlg.animated_cut)
        {
            continue;
        }
        let stunts = on_stunts(snapshot, level, &objects, talk);
        let LinePair {
            speaker, listener, ..
        } = line_pair(snapshot, talk);
        for (who, other) in [(speaker, listener), (listener, speaker)] {
            if who == other || stunts.contains(&who) || talk.lock_head.contains(&ObjectId(who.0)) {
                continue;
            }
            if let Some(arc) = arc(who).filter(|arc| *arc > 0.0) {
                looks.push((who, other, arc));
            }
        }
    }
    looks
}

/// How fast (degrees a second, at most) a head turns toward whom its body
/// looks at in a conversation, and back: KOTOR's look-at speed is 10, in a
/// unit not read [verify]; read as radians a second (573°) a speaker's
/// change snapped the head round, so the look turns at a person's pace.
pub(crate) const TALK_TURN_DEG_S: f32 = 180.0;
/// How fast (degrees a second, at most) a head turns to glance at a player
/// passing by (`Glance`), and back: gentler than a conversation's.
pub(crate) const GLANCE_TURN_DEG_S: f32 = 120.0;
/// How a head comes to rest on what it looks at (seconds, the time
/// constant): the last of the turn eases in, so it arrives without a stop.
const ARRIVE_S: f32 = 0.06;
/// How far (degrees) a head turns up or down at most where its
/// `appearance.2da` row gives no `head_arc_v`.
pub(crate) const PITCH_ARC_DEG: f32 = 25.0;
/// The share of a look's turn a hung head's neck (`neck_g`) takes, the rest
/// turned at the head's own turning node (`hturn_g`), so the neck bends
/// with the turn rather than the head swivelling on it. The neck turns
/// above the lower neck (`necklwr_g`) that alone moves the ring joined to
/// the body's collar, so the seam stays shut (`seam_probes`).
pub(crate) const NECK_SHARE: f32 = 0.35;

/// Whether heads look at anyone this run: not with `KJK_HEAD_LOOK=off` nor
/// with `head_look` among `KJK_AUDIT_OFF`'s layers, to compare (the level
/// hold and the aim still turn the head). Read once.
pub(crate) fn enabled() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        let off = std::env::var("KJK_HEAD_LOOK").is_ok_and(|value| {
            matches!(
                value.trim().to_ascii_lowercase().as_str(),
                "off" | "0" | "no" | "false"
            )
        });
        !off && !audit_off("head_look")
    })
}

/// What a head looks at this frame (`Head::turn`): a point in the model's
/// space (its eyes' target), how far the head may turn toward it (degrees:
/// about the up, and up or down), and how fast (degrees a second, at most).
#[derive(Debug, Clone, Copy)]
pub(crate) struct Gaze {
    pub(crate) at: Vec3,
    pub(crate) arc: (f32, f32),
    pub(crate) speed: f32,
}

/// How far (degrees: to the left about the up, and up) a head standing at
/// `head` (the model's space) turns from `ahead` (the way its body faces,
/// level) to look at `gaze`'s point, each within its arc.
pub(crate) fn gaze_angles(head: Vec3, ahead: Vec3, gaze: &Gaze) -> (f32, f32) {
    let to = gaze.at - head;
    let level = to.truncate();
    let ahead = ahead.truncate().normalize_or(bevy::math::Vec2::Y);
    let yaw = ahead.angle_to(level.normalize_or(ahead)).to_degrees();
    let pitch = to.z.atan2(level.length()).to_degrees();
    let arc_h = if gaze.arc.0.is_finite() {
        gaze.arc.0.max(0.0)
    } else {
        0.0
    };
    let arc_v = if gaze.arc.1.is_finite() {
        gaze.arc.1.max(0.0)
    } else {
        0.0
    };
    (yaw.clamp(-arc_h, arc_h), pitch.clamp(-arc_v, arc_v))
}

/// How high (metres over the soles) a head stands whose body gives no
/// height: about a person's.
pub(crate) const HEAD_M: f32 = 1.6;
/// How far up its model's top a head stands whose head node is unknown.
pub(crate) const HEAD_SHARE: f32 = 0.93;
/// How far (degrees: about the up, and up or down) a glance turns the head
/// at most, within the body's own arcs.
pub(crate) const GLANCE_ARC_DEG: (f32, f32) = (55.0, 25.0);
/// How near (metres) a player passes for a party member to glance at it.
pub(crate) const GLANCE_M: f32 = 4.0;
/// How near (metres, center-to-center) a player passes for a non-party
/// friendly or neutral creature to glance at it.
pub(crate) const CLOSE_GLANCE_M: f32 = 1.5;
/// How wide (degrees) the cone before a party member's face is in which it
/// sees a player to glance at.
pub(crate) const GLANCE_CONE_DEG: f32 = 150.0;
/// How long (seconds) a glance holds before the head turns back.
pub(crate) const GLANCE_S: f64 = 3.0;
/// How long (seconds) after a glance its body glances at no one, so it does
/// not turn back to the same player every few seconds.
pub(crate) const GLANCE_REST_S: f64 = 12.0;
/// How often (seconds) whether a glanced player is still in sight is traced
/// again: a wall between them ends the glance.
const SIGHT_EVERY_S: f64 = 0.25;

impl Gaze {
    /// The same gaze with its point (game space) in the model's space of a
    /// body whose root stands at `root`, `to_model` turning game space into
    /// its model's.
    pub(crate) fn in_model(self, to_model: Quat, root: Vec3) -> Gaze {
        Gaze {
            at: to_model * (self.at - root),
            ..self
        }
    }
}

/// The way (game space, level) a body facing `facing` (degrees from +X)
/// faces.
pub(crate) fn ahead(facing: f32) -> Vec3 {
    let (sin, cos) = facing.to_radians().sin_cos();
    Vec3::new(cos, sin, 0.0)
}

/// Whether nothing solid stands between `from` and `to` (game space,
/// metres) in `level` with its doors as `states` have them.
pub(crate) fn in_sight(level: &sim::Level, states: Option<&[u8]>, from: Vec3, to: Vec3) -> bool {
    let trace = level.with_unremembered(states, |world| {
        world.trace(
            from.to_array(),
            to.to_array(),
            &collision::Extents::POINT,
            collision::Contents::SOLID,
        )
    });
    !trace.start_solid && trace.fraction >= 1.0
}

/// The players a party member may glance at (`Glance`): each seat's body,
/// living, unhidden, and not in stealth (an unseen player is never tracked),
/// with where its head is (`head_of`, game space).
pub(crate) fn players(
    snapshot: &Snapshot,
    head_of: impl Fn(SimId) -> Option<Vec3>,
) -> Vec<(SimId, Vec3)> {
    (0..snapshot.seats())
        .filter_map(|seat| snapshot.body(sim::Seat(seat)))
        .filter(|body| {
            body.fighter
                .is_none_or(|f| f.alive() && !f.covert.stealth && !f.hidden)
        })
        .filter_map(|body| Some((body.id, head_of(body.id)?)))
        .collect()
}

/// Whether `entity` is hostile to the player's character `who` by current module
/// faction standings and by the factions of mods. `None` stands for the player's party in
/// general.
pub fn hostile_to_party(
    snapshot: &Snapshot,
    level: &sim::Level,
    objects: &Instances,
    entity: &EntityState,
    who: Option<SimId>,
) -> bool {
    let Some(fighter) = entity.fighter.as_ref() else {
        return false;
    };
    let Some(sheet) = entity.sheet.as_ref().or_else(|| {
        objects
            .of_entity(entity)
            .and_then(|facts| facts.sheet.as_ref())
    }) else {
        return false;
    };
    let standing = level.module().map(|module| snapshot.standings(module));
    let npc = sim::module::Side {
        id: entity.id.0,
        faction: fighter.faction.unwrap_or(sheet.faction),
        party: sim::party_member(entity),
    };
    let party = sim::module::Side {
        id: who.map_or(u32::MAX, |who| who.0),
        faction: 0,
        party: true,
    };
    sim::module::relation(standing, npc, party) == sim::combat::Relation::Hostile
}

/// An ambient glance at a player passing near, out of a fight and of any
/// conversation: whom and since when (sim ms), until when it rests
/// (`GLANCE_REST_S`), and whether the player was last seen and when.
#[derive(Debug, Default)]
pub(crate) struct Glance {
    at: Option<(SimId, f64)>,
    rests_until: f64,
    seen: Option<(SimId, f64, bool)>,
}

impl Glance {
    /// Whether this body is currently holding an ambient glance.
    pub(crate) fn active(&self) -> bool {
        self.at.is_some()
    }

    /// Whom it glances at (sim id) and until when (sim ms) it rests, for
    /// the dumps.
    pub(crate) fn facts(&self) -> serde_json::Value {
        serde_json::json!({
            "at": self.at.map(|(id, since)| (id.0, since)),
            "rests_until": self.rests_until,
        })
    }

    /// At `ms`, whom its body glances at and where that one's head is
    /// (game space), among `players` (each one's id and head): `free`
    /// (it may glance at all), `range` (max distance in metres), its eyes at
    /// `eyes` facing `facing` (degrees), `sees` telling whether nothing
    /// stands between two points. A glance starts at the nearest player
    /// within `range` in its front `GLANCE_CONE_DEG` and in sight, holds
    /// `GLANCE_S` while that one stays so, then rests `GLANCE_REST_S`.
    pub(crate) fn follow(
        &mut self,
        ms: f64,
        free: bool,
        range: f32,
        (eyes, facing): (Vec3, f32),
        players: &[(SimId, Vec3)],
        sees: &mut dyn FnMut(Vec3, Vec3) -> bool,
    ) -> Option<(SimId, Vec3)> {
        let forward = ahead(facing).truncate();
        let near = |head: Vec3| {
            let to = head - eyes;
            to.length() <= range
                && forward.angle_to(to.truncate()).abs().to_degrees() <= GLANCE_CONE_DEG / 2.0
        };
        let mut seen = |id: SimId, head: Vec3, seen: &mut Option<(SimId, f64, bool)>| match *seen {
            Some((who, when, sees))
                if who == id && ms >= when && (ms - when) / 1000.0 < SIGHT_EVERY_S =>
            {
                sees
            }
            _ => {
                let sees = sees(eyes, head);
                *seen = Some((id, ms, sees));
                sees
            }
        };
        let rest = |glance: &mut Glance| {
            if glance.at.take().is_some() {
                glance.rests_until = ms + GLANCE_REST_S * 1000.0;
            }
        };
        if !free {
            rest(self);
            return None;
        }
        if let Some((who, since)) = self.at {
            let held = ms >= since && (ms - since) / 1000.0 < GLANCE_S;
            let still = players.iter().find(|(id, _)| *id == who).copied();
            match still {
                Some((id, head)) if held && near(head) && seen(id, head, &mut self.seen) => {
                    return Some((id, head));
                }
                _ => {
                    rest(self);
                    return None;
                }
            }
        }
        if self.rests_until - ms > GLANCE_REST_S * 1000.0 {
            self.rests_until = 0.0;
        }
        if ms < self.rests_until {
            return None;
        }
        let mut nearby: Vec<(f32, SimId, Vec3)> = (players.iter())
            .filter(|(_, head)| near(*head))
            .map(|&(id, head)| (head.distance(eyes), id, head))
            .collect();
        nearby.sort_by(|a, b| a.0.total_cmp(&b.0));
        nearby
            .into_iter()
            .find(|&(_, id, head)| seen(id, head, &mut self.seen))
            .map(|(_, id, head)| {
                self.at = Some((id, ms));
                (id, head)
            })
    }
}

/// `(yaw, pitch)` turned toward `(to_yaw, to_pitch)` over `seconds`: easing in
/// as it arrives (`ARRIVE_S`), total 2D angular speed never faster than `speed`
/// (degrees a second).
fn turned_toward_2d(
    (yaw, pitch): (f32, f32),
    (to_yaw, to_pitch): (f32, f32),
    speed: f32,
    seconds: f32,
) -> (f32, f32) {
    let delta = bevy::math::Vec2::new(to_yaw - yaw, to_pitch - pitch);
    let dist = delta.length();
    if dist <= 1e-6 || seconds <= 0.0 {
        return (yaw, pitch);
    }
    let step = dist * (1.0 - (-seconds / ARRIVE_S).exp());
    let most = speed * seconds;
    let move_by = delta * (step.min(most) / dist);
    (yaw + move_by.x, pitch + move_by.y)
}

/// The bone a creature turns its head by when it looks at someone, where
/// its `appearance.2da` row names none (`headbone`, blank in every row of
/// both games): the neck's top, so the neck stays on the torso.
const HEAD_TURN_BONE: &str = "hturn_g";
/// A hung head's neck, the head's turning node's parent.
const NECK: &str = "neck_g";

/// The node a body's head turns by (S7) and the nodes above it, from the
/// body model's root down (across the head model hung on it), with the
/// turn each takes in the model's space at rest: the head's (`rest`) and
/// the chest's it hangs from (`chest`, the last of `above` from the body).
pub(crate) struct HeadBone {
    node: Entity,
    above: Vec<Entity>,
    rest: Quat,
    chest: (usize, Quat),
    /// The upper spine the head rides on, straightened with it (`level`).
    spine: Option<Spine>,
    /// The face's own node under the head's (`head_g` under `hturn_g`),
    /// which a head model's clips turn on their own, with its turn in the
    /// model's space at rest. None where the head's node is the face's.
    face: Option<(Entity, Quat)>,
    /// The head model's neck and face (`neck_g`, `head_g`), which its
    /// standing clip turns as the head looks about, each with its own turn
    /// at rest: held near rest while a gun is raised (`AIM_STILL`). A
    /// humanoid body with its head in its own model has them too (Sith
    /// armour, Mandalorian armour), and JA's clips turn them. JA's aiming
    /// pose lays its head far over onto the stock. Holding them near rest
    /// keeps such a body's helmet upright while it aims a rifle, instead of
    /// leaning over on a stretched neck.
    still: Vec<(Entity, Quat)>,
    /// The bottom of the face's jaw in the face's own node's space
    /// (`aim_pose::jaw_of`), for the cheek on a rifle's stock.
    jaw: Option<Vec3>,
    /// A hung head's neck (`neck_g`), the head's node's parent: its place
    /// among `above`. A look turns it its share (`NECK_SHARE`). None for a
    /// head of the body's own model (an alien's, a droid's).
    neck: Option<usize>,
}

/// How much of the head model's own looking about (its standing clip's
/// turns of its neck and face, `HeadBone::still`) a raised gun takes away,
/// at full raise. The rest is left so the head still looks alive: the
/// standing clip swings Carth's face up to 11 degrees, so under one degree
/// is left.
const AIM_STILL: f32 = 0.92;

/// A body's spine (`SPINE`) where the head's way passes it: its joints low
/// to high, each a child of the one before; the nodes above the lowest
/// from the model's root down, with their turn in the model's space at
/// rest; and the top joint's children off the head's way (the collars),
/// each with its own children (the upper arms).
struct Spine {
    joints: Vec<Joint>,
    base: Vec<Entity>,
    base_rest: Quat,
    collars: Vec<(Entity, Vec<Entity>)>,
}

/// A spine joint: its node and its turn in its parent's space at rest.
struct Joint {
    node: Entity,
    rest: Quat,
}

/// The joints of KOTOR's spine, low to high: the lower back, bent at the
/// waist, and the upper back the collars and the neck hang from.
const SPINE: [&str; 2] = [hooks::TORSO, hooks::UPPER_TORSO];

/// How much of its bend each spine joint of a body held level
/// (`HeadBone::level`) gives back: the neck turns that much less to hold
/// the head level, and the back looks less hunched; a crouch keeps a slight
/// hunch with it too (tuning, view only).
const SPINE_SHARE: f32 = 0.4;

/// `body`'s spine (`Spine`), where the head's way up from body node `end`
/// (the node the head model hangs at, or the head itself) passes it: its
/// joints there that hang one from the next, else its top one alone.
fn spine_of((ir, nodes): (&ModelIr, &[Entity]), end: usize) -> Option<Spine> {
    let way: Vec<usize> =
        std::iter::successors(Some(end), |&at| ir.nodes.get(at).and_then(|n| n.parent)).collect();
    let mut found: Vec<usize> = (SPINE.iter())
        .filter_map(|name| (way.iter()).find(|&&at| ir.nodes[at].name.eq_ignore_ascii_case(name)))
        .copied()
        .collect();
    if found
        .windows(2)
        .any(|pair| ir.nodes[pair[1]].parent != Some(pair[0]))
    {
        found.drain(..found.len() - 1);
    }
    let (&low, &top) = (found.first()?, found.last()?);
    let base = ancestors((ir, nodes), low);
    let joints = (found.iter())
        .map(|&at| at_rest_of((ir, nodes), at).map(|(node, rest)| Joint { node, rest }))
        .collect::<Option<_>>()?;
    let children =
        |of: usize| (ir.nodes.iter().enumerate()).filter(move |(_, n)| n.parent == Some(of));
    let hand_nodes: Vec<usize> = hooks::HANDS
        .iter()
        .filter_map(|name| ir.node_index(name))
        .collect();
    let has_hand = |branch: usize| {
        hand_nodes.iter().any(|&hand| {
            let mut at = Some(hand);
            while let Some(node) = at {
                if node == branch {
                    return true;
                }
                at = ir.nodes[node].parent;
            }
            false
        })
    };
    let collars = children(top)
        .filter(|&(at, _)| !way.contains(&at) && has_hand(at))
        .filter_map(|(at, _)| {
            let arms = children(at)
                .filter_map(|(arm, _)| nodes.get(arm).copied())
                .collect();
            Some((*nodes.get(at)?, arms))
        })
        .collect();
    Some(Spine {
        joints,
        base_rest: (base.iter()).fold(Quat::IDENTITY, |turn, (_, rotation)| turn * *rotation),
        base: base.into_iter().map(|(entity, _)| entity).collect(),
        collars,
    })
}

impl Spine {
    /// Each joint, low to high, bent back toward its parent's up by `share`
    /// of its bend from it (a turn across, its twist kept), so the back
    /// straightens all along and no joint bends backward. `keep` (a weapon
    /// in hand): the collars set again where they stood, so the arms, the
    /// hands and what they hold stay where the pose put them (the drawn
    /// blade on the sim's). Else the shoulders ride on the chest, and the
    /// upper arms keep the way the pose swings them.
    fn straighten<T: Transforms>(&self, share: f32, keep: bool, transforms: &mut T) -> Vec<Set> {
        let affine = |transforms: &T, entity: Entity| {
            transforms
                .read(entity)
                .map_or(Default::default(), |t| t.compute_affine())
        };
        let chain = |transforms: &T| {
            (self.joints.iter()).fold(bevy::math::Affine3A::IDENTITY, |chain, joint| {
                chain * affine(transforms, joint.node)
            })
        };
        let turn = |affine: bevy::math::Affine3A| affine.to_scale_rotation_translation().1;
        // Before: the collars where they stand, or the arms (with their
        // collar) as they turn, in the spine's parent's space.
        let before = chain(transforms);
        let stood: Vec<(Entity, Option<Entity>, bevy::math::Affine3A)> = (self.collars.iter())
            .flat_map(|(collar, arms)| {
                let on = before * affine(transforms, *collar);
                if keep {
                    vec![(*collar, None, on)]
                } else {
                    let arm = |&arm: &Entity| (arm, Some(*collar), on * affine(transforms, arm));
                    arms.iter().map(arm).collect()
                }
            })
            .collect();
        let rotation = |entity: Entity| {
            transforms
                .read(entity)
                .map_or(Quat::IDENTITY, |t| t.rotation)
        };
        let mut world = (self.base.iter()).fold(Quat::IDENTITY, |turn, &e| turn * rotation(e));
        let mut rest = self.base_rest;
        for joint in &self.joints {
            let Some(own) = transforms.read(joint.node).map(|t| t.rotation) else {
                return Vec::new();
            };
            let parent_up = (world * rest.inverse()) * Vec3::Z;
            rest *= joint.rest;
            let up = (world * own * rest.inverse()) * Vec3::Z;
            let axis = up.cross(parent_up).normalize_or_zero();
            let turned = if axis == Vec3::ZERO {
                own
            } else {
                let back = Quat::from_axis_angle(axis, up.angle_between(parent_up) * share);
                (world.inverse() * back * world * own).normalize()
            };
            edit(transforms, joint.node, |t| t.rotation = turned);
            world *= turned;
        }
        let after = chain(transforms);
        let mut set = Vec::new();
        for (entity, collar, stood) in stood {
            let Some(&from) = transforms.read(entity) else {
                continue;
            };
            let written = match collar {
                None => Transform::from_matrix(Mat4::from(after.inverse() * stood)),
                Some(collar) => {
                    let on = turn(after * affine(transforms, collar));
                    from.with_rotation((on.inverse() * turn(stood)).normalize())
                }
            };
            edit(transforms, entity, |t| *t = written);
            set.push(Set {
                node: entity,
                from,
                written,
            });
        }
        set
    }
}

/// A node the spine's straightening set (`Spine::straighten`): as it stood
/// before, and as written. A node the body's pose leaves as it is (one its
/// standing clip does not key, `held_nodes`, such as a woman's lower neck)
/// is put back as it stood (`Head::turn`) before it is set again, or each
/// frame's setting would build on the last: the frames, not the time, ran
/// it up (issue 238, a shoulder drawn metres out at a high frame rate).
struct Set {
    node: Entity,
    from: Transform,
    written: Transform,
}

impl Set {
    /// Puts back, part by part, what still stands as it was written: a
    /// pose may write a node's turn afresh and leave its place (the
    /// retargeted pose turns the nodes that carry others, never moves them),
    /// so its place goes back though its turn is the pose's.
    fn undo(&self, t: &mut Transform) {
        if t.translation == self.written.translation {
            t.translation = self.from.translation;
        }
        if t.rotation == self.written.rotation {
            t.rotation = self.from.rotation;
        }
        if t.scale == self.written.scale {
            t.scale = self.from.scale;
        }
    }
}

/// A head model hung on its body: its model and nodes, the body node it
/// hangs at (`headhook`), and its root's entity and turn there.
pub(crate) struct Hung<'a> {
    pub(crate) ir: &'a ModelIr,
    pub(crate) nodes: &'a [Entity],
    pub(crate) hook: usize,
    pub(crate) root: (Entity, Quat),
}

/// `body`'s head bone (S7): `HEAD_TURN_BONE` in the head model hung on it
/// (`hung`, at body node `hook`), else in its own model; without one, its
/// head (`head_g`), else a creature model's `head` (HK-47's, T3-M4's
/// `Head`).
pub(crate) fn head_bone(body: (&ModelIr, &[Entity]), hung: Option<Hung>) -> Option<HeadBone> {
    let find = |ir: &ModelIr, name: &str| {
        (ir.nodes.iter()).position(|node| node.name.eq_ignore_ascii_case(name))
    };
    let turned = |chain: &[(Entity, Quat)]| {
        (chain.iter()).fold(Quat::IDENTITY, |above, (_, rotation)| above * *rotation)
    };
    [HEAD_TURN_BONE, hooks::HEAD, "head"]
        .iter()
        .find_map(|name| {
            // The chest: the hook, else the head's own parent; and the
            // body's node the head's way leaves it at.
            // The face: a child of the head's node named `head_g`.
            let face_at = |ir: &ModelIr, index: usize| {
                (ir.nodes.iter()).position(|n| {
                    n.parent == Some(index) && n.name.eq_ignore_ascii_case(hooks::HEAD)
                })
            };
            let face_of = |(ir, nodes): (&ModelIr, &[Entity]), index: usize| {
                face_at(ir, index).and_then(|at| at_rest_of((ir, nodes), at))
            };
            // The bottom of the face's jaw, for the cheek on a stock.
            let jaw_of = |ir: &ModelIr, index: usize| {
                face_at(ir, index).and_then(|at| crate::aim_pose::jaw_of(ir, at))
            };
            let (mut chain, node, chest, end, face, still, (jaw, neck)) = match &hung {
                Some(hung) if let Some(index) = find(hung.ir, name) => {
                    let mut chain = ancestors(body, hung.hook);
                    let chest = chain.len();
                    chain.push(at_rest_of(body, hung.hook)?);
                    chain.push(hung.root);
                    chain.extend(ancestors((hung.ir, hung.nodes), index));
                    let node = at_rest_of((hung.ir, hung.nodes), index)?;
                    let face = face_of((hung.ir, hung.nodes), index);
                    let still = (chain.last().copied().into_iter()).chain(face).collect();
                    let jaw = jaw_of(hung.ir, index);
                    let neck = (hung.ir.nodes.get(index))
                        .and_then(|n| n.parent)
                        .and_then(|parent| hung.ir.nodes.get(parent))
                        .filter(|parent| parent.name.eq_ignore_ascii_case(NECK))
                        .map(|_| chain.len() - 1);
                    (chain, node, chest, hung.hook, face, still, (jaw, neck))
                }
                _ => {
                    let index = find(body.0, name)?;
                    let chain = ancestors(body, index);
                    let chest = chain.len().checked_sub(1)?;
                    let face = face_of(body, index);
                    // A humanoid body with its head in its own model has a
                    // neck and a face too (`neck_g`, `head_g`), and JA's
                    // clips turn them. A raised gun holds them near rest
                    // as it holds a hung head's (`still`).
                    let necked = (body.0.nodes.get(index))
                        .and_then(|n| n.parent)
                        .and_then(|parent| body.0.nodes.get(parent))
                        .is_some_and(|parent| parent.name.eq_ignore_ascii_case(NECK));
                    let still = match (necked, chain.last().copied()) {
                        (true, Some(neck)) => std::iter::once(neck).chain(face).collect(),
                        _ => Vec::new(),
                    };
                    (
                        chain,
                        at_rest_of(body, index)?,
                        chest,
                        index,
                        face,
                        still,
                        (jaw_of(body.0, index), None),
                    )
                }
            };
            let chest_rest = turned(&chain[..=chest]);
            let rest = turned(&chain) * node.1;
            let face = face.map(|(entity, own)| (entity, rest * own));
            let above = chain.drain(..).map(|(entity, _)| entity).collect();
            Some(HeadBone {
                node: node.0,
                above,
                rest,
                chest: (chest, chest_rest),
                spine: spine_of(body, end),
                face,
                still,
                jaw,
                neck,
            })
        })
}

/// Node `node` of `ir` (its entity among `nodes`) and its turn at rest.
fn at_rest_of((ir, nodes): (&ModelIr, &[Entity]), node: usize) -> Option<(Entity, Quat)> {
    let [x, y, z, w] = ir.nodes.get(node)?.rotation;
    Some((*nodes.get(node)?, Quat::from_xyzw(x, y, z, w).normalize()))
}

/// The entities of `node`'s ancestors in `ir`, from its root down, each
/// with its turn at rest.
fn ancestors((ir, nodes): (&ModelIr, &[Entity]), node: usize) -> Vec<(Entity, Quat)> {
    let mut above = Vec::new();
    let mut parent = ir.nodes.get(node).and_then(|n| n.parent);
    while let Some(index) = parent {
        above.extend(at_rest_of((ir, nodes), index));
        parent = ir.nodes[index].parent;
    }
    above.reverse();
    above
}

/// How far (degrees) a body's chest may lean from upright and its head
/// still be held level: wholly up to the first, not at all from the
/// second (a roll, a flip, a knockdown: the head goes with the body).
const LEVEL_LEAN_DEG: (f32, f32) = (55.0, 85.0);

/// The part of `turn` about the model's up (its twist): `turn` less its
/// tilt. None where `turn` tips the up over (no heading to keep).
fn twist_about_up(turn: Quat) -> Option<Quat> {
    let twist = Quat::from_xyzw(0.0, 0.0, turn.z, turn.w);
    (twist.length_squared() > 1e-6).then(|| twist.normalize())
}

/// The heading of JA's head in `pose` (radians about the model's up from
/// its base pose): its `cranium`'s turn less its tilt, so the clip's twist
/// of the body, a spin, and the cgame's look toward the view. None for a
/// skeleton without one, or a head tipped over.
pub(crate) fn ja_head_heading(g2: &G2, pose: &[Local]) -> Option<f32> {
    let cranium = g2.bone("cranium")?;
    let twist = twist_about_up(g2.bone_final(pose, cranium).0)?;
    Some(2.0 * twist.z.atan2(twist.w))
}

impl HeadBone {
    /// Where the head's node stands in the model's space (metres) and which
    /// way the head faces there, its nodes posed as they stand. The body
    /// faces +Y at rest, so the face points where the head's turn from its
    /// rest (`rest`) takes +Y.
    pub(crate) fn facing(&self, transforms: &impl Transforms) -> Option<(Vec3, Vec3)> {
        let placed = (self.above.iter().chain([&self.node]))
            .map(|&e| transforms.read(e).copied())
            .try_fold(Transform::IDENTITY, |above, own| {
                Some(above.mul_transform(own?))
            })?;
        Some((
            placed.translation,
            placed.rotation * self.rest.inverse() * Vec3::Y,
        ))
    }

    /// Where the bottom of the face's jaw (`jaw`) stands in the model's
    /// space, its nodes posed as they stand. None for a head with no face
    /// node under its own.
    pub(crate) fn jaw(&self, transforms: &impl Transforms) -> Option<Vec3> {
        let ((face, _), jaw) = (self.face?, self.jaw?);
        let placed = (self.above.iter().chain([&self.node, &face]))
            .map(|&e| transforms.read(e).copied())
            .try_fold(Transform::IDENTITY, |above, own| {
                Some(above.mul_transform(own?))
            })?;
        Some(placed.transform_point(jaw))
    }

    /// Where the face's node stands in the model's space (metres), which way
    /// the face looks and which way its top points, its nodes posed as they
    /// stand: the face's own node (`face`) where it has one, else the
    /// head's.
    pub(crate) fn face(&self, transforms: &impl Transforms) -> Option<(Vec3, Vec3, Vec3)> {
        let (last, rest) = self.face.map_or((None, self.rest), |(e, r)| (Some(e), r));
        let placed = (self.above.iter().chain([&self.node]).chain(last.as_ref()))
            .map(|&e| transforms.read(e).copied())
            .try_fold(Transform::IDENTITY, |above, own| {
                Some(above.mul_transform(own?))
            })?;
        let turn = placed.rotation * rest.inverse();
        Some((placed.translation, turn * Vec3::Y, turn * Vec3::Z))
    }

    /// The head held level, heading where JA's own head heads
    /// (`hold.heading`, else where the pose turned it): its turn in the
    /// model's space set to its rest turned about the model's up by that
    /// much, so it stands up whatever the clip does with the chest and
    /// turns with a spin or a swing as JA's does. By `share` (the JA pose's
    /// share of the body left to hold), less as the chest leans far from
    /// upright unless the legs crouch (`crouch`, 0 to 1: how far into a
    /// crouch's hold).
    fn level<T: Transforms>(
        &self,
        hold: Hold,
        (share, crouch): (f32, f32),
        transforms: &mut T,
    ) -> Vec<Set> {
        let read = |transforms: &T| -> Vec<Quat> {
            (self.above.iter())
                .map(|&e| transforms.read(e).map_or(Quat::IDENTITY, |t| t.rotation))
                .collect()
        };
        let mut rotations = read(transforms);
        let product = |rotations: &[Quat]| {
            (rotations.iter()).fold(Quat::IDENTITY, |above, rotation| above * *rotation)
        };
        let (chest, chest_rest) = self.chest;
        let Some(chest_now) = rotations.get(..=chest).map(product) else {
            return Vec::new();
        };
        let lean = ((chest_now * chest_rest.inverse()) * Vec3::Z)
            .dot(Vec3::Z)
            .clamp(-1.0, 1.0)
            .acos()
            .to_degrees();
        let (whole, none) = LEVEL_LEAN_DEG;
        // A crouch bows the chest as far as a roll does, but its legs stand:
        // its head is held whatever the lean.
        let upright = ((none - lean) / (none - whole)).clamp(0.0, 1.0).max(crouch);
        let weight = share.clamp(0.0, 1.0) * upright;
        if weight <= 0.0 {
            return Vec::new();
        }
        // The spine straightened first, so the neck turns the less; a
        // weapon in hand keeps the arms where the pose holds it.
        let set = match &self.spine {
            Some(spine) => {
                let set = spine.straighten(SPINE_SHARE * weight, hold.armed, transforms);
                rotations = read(transforms);
                set
            }
            None => Vec::new(),
        };
        let above = product(&rotations);
        let Some(own) = transforms.read(self.node).map(|t| t.rotation) else {
            return set;
        };
        let heading = match hold.heading {
            Some(heading) => Quat::from_rotation_z(heading),
            None => match twist_about_up(above * own * self.rest.inverse()) {
                Some(heading) => heading,
                None => return set,
            },
        };
        let local = (above.inverse() * heading * self.rest).normalize();
        edit(transforms, self.node, |t| {
            t.rotation = t.rotation.slerp(local, weight).normalize();
        });
        set
    }
}

/// A head turned toward whom its body looks at in a conversation or glance
/// (S7): how far left and up from the body (degrees), at what speed, as of
/// when (sim ms), and its node's and neck's turns as last written and as
/// they stood before.
#[derive(Default)]
pub(crate) struct Head {
    pub(crate) yaw: f32,
    /// How far up (degrees) it looks, eased as `yaw` is.
    pub(crate) pitch: f32,
    /// How fast (degrees a second) it last turned toward what it looked
    /// at: it turns back at that pace.
    speed: f32,
    ms: Option<f64>,
    turned: Option<(Quat, Quat)>,
    /// The neck as the look last turned it (its share, `NECK_SHARE`), and
    /// as it stood before.
    necked: Option<(Quat, Quat)>,
    /// The nodes the spine's straightening set last (`Spine::straighten`).
    set: Vec<Set>,
    /// How much of the level hold (`HeadBone::level`) has let go since its
    /// body died (0 alive, 1 dead `LEVEL_FADE_S` and more).
    let_go: f32,
    /// How far its body is into a crouch (`Hold::crouched`): 0 out of one,
    /// 1 crouched `CROUCH_EASE_S` and more.
    crouch: f32,
    /// The neck as the cheek weld last wrote it, and as it stood before
    /// (`aim_pose::weld_turn`).
    welded: Option<(Transform, Transform)>,
    /// How far (metres, the model's space) the head has come down onto a
    /// rifle's stock past the cheek weld's turn (`aim_pose::cheek_drop`),
    /// eased over `CHEEK_DROP_EASE_S`.
    dropped: Vec3,
}

/// How long (seconds) a head takes to come about two thirds of the way
/// down onto a rifle's stock past the cheek weld (`Head::dropped`), and
/// back up. A shot's kick turns the rifle for a moment, and the head does
/// not jerk with it.
const CHEEK_DROP_EASE_S: f32 = 0.08;

/// How far (0 to 1) a rifle must be raised to the shoulder before the head
/// comes down onto its stock past the cheek weld (`Head::dropped`). On its
/// way up the stock still stands low, under the jaw.
pub(crate) const SEATED: f32 = 0.999;

/// What a head is held level by (`HeadBone::level`): JA's head's heading
/// (`ja_head_heading`), the JA pose's share of the body, whether the body
/// lives, whether its legs crouch, and whether it has a weapon out.
/// `down` says that the body is knocked down, thrown, or getting up. A body
/// that is down lets go of the hold as a dying body does, so its head moves
/// with its chest. Held level while the body got up, the head stayed upright
/// as the chest rose from the floor. It looked folded into the chest, and
/// it seemed to follow the body late.
#[derive(Clone, Copy)]
pub(crate) struct Hold {
    pub(crate) heading: Option<f32>,
    pub(crate) share: f32,
    pub(crate) alive: bool,
    pub(crate) down: bool,
    pub(crate) crouched: bool,
    pub(crate) armed: bool,
}

/// How long (seconds) a body that dies takes to let its head go from level
/// to its death's clip, and one revived to take it back: at once, the head
/// jumped as far as it was held.
const LEVEL_FADE_S: f32 = 0.3;

/// How long (seconds) a body's head takes to come into a crouch's hold, and
/// out of it (a roll from a crouch lets the head go with the body).
const CROUCH_EASE_S: f32 = 0.2;

/// Whether a body's legs crouch, standing or walking (not a roll's duck).
pub(crate) fn crouches(state: &MotionState) -> bool {
    matches!(
        state.legs.anim,
        Anim::BOTH_CROUCH1IDLE | Anim::BOTH_CROUCH1WALK | Anim::BOTH_CROUCH1WALKBACK
    )
}

impl Head {
    /// Lets the head go at once at `ms`, for a body that falls as a ragdoll
    /// or eases up out of one (`cast::Figure::limp_until`). It takes back
    /// what it wrote on the last frame and writes nothing: no look, no
    /// level hold, no lean and no look down a gun's sight. The head then
    /// moves only as the ragdoll moves the node it hangs from.
    ///
    /// The look and the hold are worked out under the body's own animation,
    /// before the ragdoll places the body. On a ragdoll they turned the head
    /// by angles that suited the animation's pose and not the fallen body.
    /// A rifle's cheek weld also moved the neck down and back toward a stock
    /// that was no longer at the shoulder. The head of a knocked-down enemy
    /// then sank into its chest, or trailed behind the body as the eased
    /// turns caught up. So all of them let go at once.
    ///
    /// The look starts again from straight ahead once the body is up, and
    /// the level hold comes back over `LEVEL_FADE_S`.
    pub(crate) fn go_limp<T: Transforms>(&mut self, bone: &HeadBone, ms: f64, transforms: &mut T) {
        self.ms = Some(ms);
        self.undo(bone, transforms);
        (self.yaw, self.pitch) = (0.0, 0.0);
        self.let_go = 1.0;
        self.dropped = Vec3::ZERO;
    }

    /// Restores the transforms this `Head` wrote on the previous frame when no
    /// pose has overwritten them since. Called before `cast::at_rest` and clip
    /// posing so `Animator::pose_over` blends from the posed node rather than
    /// from the head-look turn, and again inside `Head::turn` for standalone
    /// callers.
    pub(crate) fn undo<T: Transforms>(&mut self, bone: &HeadBone, transforms: &mut T) {
        if let Some((written, from)) = self.turned.take()
            && transforms
                .read(bone.node)
                .is_some_and(|t| t.rotation == written)
        {
            edit(transforms, bone.node, |t| t.rotation = from);
        }
        let neck = (bone.above.len().checked_sub(1)).map(|at| bone.above[at]);
        if let (Some((written, from)), Some(neck)) = (self.welded.take(), neck)
            && transforms.read(neck).is_some_and(|t| *t == written)
        {
            edit(transforms, neck, |t| *t = from);
        }
        if let (Some((written, from)), Some(at)) = (self.necked.take(), bone.neck)
            && transforms
                .read(bone.above[at])
                .is_some_and(|t| t.rotation == written)
        {
            edit(transforms, bone.above[at], |t| t.rotation = from);
        }
        for set in std::mem::take(&mut self.set) {
            edit(transforms, set.node, |t| set.undo(t));
        }
    }

    /// At `ms`, eases toward what `gaze` looks at (none: ahead along
    /// `ahead`, the way the body faces in the model's space) at the gaze's
    /// speed (`turned_toward`), about the model's up and up or down within
    /// its arcs (`gaze_angles`, measured from `ahead` toward `gaze`'s point
    /// from where the head stands as posed),
    /// and turns `bone` so far after the body's pose (`turn_under`): a hung
    /// head's neck its share (`NECK_SHARE`), the rest at the head's node.
    /// A raised gun takes the look away as far as it is raised. The head first held level
    /// (`HeadBone::level`) where `level` says, letting go over
    /// `LEVEL_FADE_S` once its body is dead. A body aiming a raised gun then
    /// looks down it at the point its gun aims at (`sight`: that point in
    /// the model's space, and how far the gun is raised, 0 to 1): its face
    /// turns that share of the way toward the point, so at full raise it
    /// looks straight at it and does not drift with the pose. Last it leans
    /// by `tilt`: a turn (radians) about an axis in the model's space. A
    /// node no pose moved since it was turned turns from where it stood
    /// before. While it looks down a gun, the lean turns about the way the
    /// face looks. Before it looks, a rifle's cheek weld (`sight`'s last
    /// part, `aim_pose::cheek_weld_deg`) turns the neck (the head node's
    /// parent), that share of the way, so the head comes down onto the
    /// stock, and moves it back with the stock as far as the last shot
    /// pushes the gun (metres, the weld's second part). A head whose jaw
    /// then stands too high over the rifle's seat in the shoulder, along the
    /// way the rifle's top faces (both in the model's space, the weld's
    /// last part), comes down that much further (`aim_pose::cheek_drop`).
    /// The neck, not the node the head model hangs from (`headhook`): a KOTOR head's mesh
    /// starts at the collar with a ring its lower neck alone moves, so a
    /// turn where the model hangs would pull that ring off the body's
    /// collar and open a seam, where the neck bends the mesh above it. The
    /// neck turns about the head model's hanging point, so the head comes
    /// down as far as before. A raised gun first holds the head model's own
    /// looking about (its standing clip's turns of its neck and face) near
    /// rest, that share of the way times `AIM_STILL`.
    #[allow(clippy::type_complexity)]
    pub(crate) fn turn<T: Transforms>(
        &mut self,
        (gaze, ahead, ms): (Option<Gaze>, Vec3, f64),
        (level, tilt, sight): (
            Option<Hold>,
            Option<(Vec3, f32)>,
            Option<(Vec3, f32, Option<([f32; 2], f32, Option<(Vec3, Vec3)>)>)>,
        ),
        bone: &HeadBone,
        transforms: &mut T,
    ) {
        let seconds = self
            .ms
            .map_or(0.0, |was| ((ms - was) / 1000.0).clamp(0.0, 0.25)) as f32;
        self.ms = Some(ms);
        self.undo(bone, transforms);
        // The cheek weld turns and moves the neck of a head model hung on
        // its body (`HeadBone::neck`). A body whose head is part of its own
        // model gets no weld: Sith armour, Mandalorian armour and every
        // other body with its helmet built in. Its neck, its trunk and its
        // helmet are one mesh, and a helmet cannot be laid on a stock. A
        // weld would turn that body's neck toward the stock, and the helmet
        // would lean over on a stretched neck. Such a head only turns to
        // look down the sight.
        let neck = bone.neck.map(|at| (at, bone.above[at]));
        let (yaw, pitch) = gaze
            .and_then(|gaze| {
                let (head, _) = bone.facing(transforms)?;
                self.speed = gaze.speed;
                Some(gaze_angles(head, ahead, &gaze))
            })
            .unwrap_or((0.0, 0.0));
        let speed = if self.speed > 0.0 {
            self.speed
        } else {
            TALK_TURN_DEG_S
        };
        (self.yaw, self.pitch) =
            turned_toward_2d((self.yaw, self.pitch), (yaw, pitch), speed, seconds);
        let ease = |at: &mut f32, to: bool, over: f32| {
            let step = seconds / over;
            *at += (f32::from(u8::from(to)) - *at).clamp(-step, step);
        };
        let level = level.filter(|_| !audit_off("head")).and_then(|hold| {
            ease(&mut self.let_go, !hold.alive || hold.down, LEVEL_FADE_S);
            ease(&mut self.crouch, hold.crouched, CROUCH_EASE_S);
            let share = hold.share * (1.0 - self.let_go);
            (share > 0.0).then_some((hold, (share, self.crouch)))
        });
        let tilt = tilt.filter(|&(_, angle)| angle.abs() > 1e-4);
        let sight = sight.filter(|&(_, share, _)| share > 1e-4);
        // A raised gun holds the head model's own looking about near rest,
        // as far as the gun is raised.
        if let Some((_, share, _)) = sight {
            for &(node, rest) in &bone.still {
                edit(transforms, node, |t| {
                    t.rotation = t.rotation.slerp(rest, share * AIM_STILL).normalize();
                });
            }
        }
        // A raised gun takes the look away as far as it is raised.
        let looking = 1.0 - sight.map_or(0.0, |(_, share, _)| share.clamp(0.0, 1.0));
        let (yaw, pitch) = (self.yaw * looking, self.pitch * looking);
        if yaw.abs() < 0.01
            && pitch.abs() < 0.01
            && self.turned.is_none()
            && level.is_none()
            && tilt.is_none()
            && sight.is_none()
        {
            return;
        }
        let entity = bone.node;
        let Some(from) = transforms.read(entity).map(|t| t.rotation) else {
            return;
        };
        if let Some((hold, shares)) = level {
            self.set = bone.level(hold, shares, transforms);
        }
        if yaw.abs() >= 0.01 || pitch.abs() >= 0.01 {
            let turned = Quat::from_rotation_z(yaw.to_radians());
            let side = (turned * ahead.with_z(0.0))
                .cross(Vec3::Z)
                .normalize_or(Vec3::X);
            let turn = Quat::from_axis_angle(side, pitch.to_radians()) * turned;
            let rest = match bone.neck {
                Some(at) => {
                    let node = bone.above[at];
                    let share = Quat::IDENTITY.slerp(turn, NECK_SHARE);
                    let from = transforms.read(node).map(|t| t.rotation);
                    turn_under(transforms, &bone.above[..at], node, share);
                    self.necked = from
                        .zip(transforms.read(node).map(|t| t.rotation))
                        .map(|(from, written)| (written, from));
                    turn * share.inverse()
                }
                None => turn,
            };
            turn_under(transforms, &bone.above, entity, rest);
        }
        if let Some((point, share, Some((weld, back, seat)))) = sight
            && let Some((index, neck)) = neck
            && let Some((at, _)) = bone.facing(transforms)
            && let Some(from) = transforms.read(neck).copied()
        {
            let above = &bone.above[..index];
            let turn = crate::aim_pose::weld_turn(point - at, weld, share);
            turn_under(transforms, above, neck, turn);
            // The neck turns about where the head model hangs (the base of
            // the neck), not about its own joint behind it, so the head
            // comes down onto the stock as far as a turn there takes it.
            let placed = |transforms: &T, chain: &[Entity]| {
                (chain.iter()).try_fold(Transform::IDENTITY, |above, &e| {
                    Some(above.mul_transform(*transforms.read(e)?))
                })
            };
            let base = placed(transforms, &bone.above[..=bone.chest.0]);
            let joint = placed(transforms, &bone.above[..=index]);
            if let (Some(parent), Some(joint), Some(base)) =
                (placed(transforms, above), joint, base)
            {
                let level = ((point - at) * Vec3::new(1.0, 1.0, 0.0)).normalize_or_zero();
                let from_base = joint.translation - base.translation;
                let pivot = turn * from_base - from_base;
                let moved = parent.rotation.inverse() * (pivot - level * back) / parent.scale;
                edit(transforms, neck, |t| t.translation += moved);
                // A head whose jaw still stands too high over the stock's
                // seat comes down onto it (`aim_pose::cheek_drop`).
                let wanted = match (seat, bone.jaw(transforms)) {
                    (Some((seat, up)), Some(jaw)) => {
                        up * -crate::aim_pose::cheek_drop((jaw - seat).dot(up))
                    }
                    _ => Vec3::ZERO,
                };
                let eased = 1.0 - (-seconds / CHEEK_DROP_EASE_S).exp();
                self.dropped += (wanted - self.dropped) * eased;
                if self.dropped != Vec3::ZERO {
                    let lowered = parent.rotation.inverse() * (self.dropped * share) / parent.scale;
                    edit(transforms, neck, |t| t.translation += lowered);
                }
            }
            self.welded = transforms.read(neck).map(|t| (*t, from));
        }
        let mut tilt = tilt;
        if let Some((point, share, _)) = sight
            && let Some((at, facing)) = bone.facing(transforms)
            && let Some(way) = (point - at).try_normalize()
        {
            let turn = Quat::IDENTITY.slerp(Quat::from_rotation_arc(facing, way), share);
            turn_under(transforms, &bone.above, entity, turn);
            // The lean then turns about the way the face looks, so it does
            // not swing the face off the point.
            let looks = (turn * facing).normalize_or_zero();
            tilt = tilt.map(|(axis, angle)| (axis.lerp(looks, share).normalize_or(axis), angle));
        }
        if let Some((axis, angle)) = tilt {
            let turn = Quat::from_axis_angle(axis, angle);
            turn_under(transforms, &bone.above, entity, turn);
        }
        self.turned = transforms
            .read(entity)
            .map(|t| (t.rotation, from))
            .filter(|(written, from)| written != from);
    }
}

/// A head held level over a leaning spine with a weapon out, on a skeleton
/// made here (`kjk::probes::straightened`, issue 238): the spine's two
/// joints, the head on its top, and beside the head a node no standing
/// clip keys (`held_nodes`, a woman's lower neck), which each frame's pose
/// turns afresh but never moves. Posed alike 2000 times at 2.5 ms a frame
/// (400 fps), the held node is set alike every frame, no further out than the
/// first frame set it, where each setting once built on the last until it
/// stood a metre out; and
/// with the weapon put away it stands where it stood before.
#[cfg(feature = "probes")]
pub fn straighten_probes() -> crate::probe_kit::Checks {
    use crate::probe_kit::check;
    use asset_odyssey::model::NodeIr;
    use bevy::ecs::system::SystemState;

    let mut ir = crate::course::model_of("body", Vec::new());
    let root = ir.nodes[0].clone();
    for (name, parent, z) in [
        (hooks::TORSO, 0, 1.0),
        (hooks::UPPER_TORSO, 1, 0.3),
        (hooks::HEAD, 2, 0.3),
        ("rcollar_g", 2, 0.25),
        ("rbicep_g", 4, -0.05),
        (hooks::RIGHT_HAND, 5, -0.5),
        ("breastbone", 2, 0.15),
        ("cape_root", 2, 0.2),
        ("cape_tip", 8, -0.3),
    ] {
        ir.nodes.push(NodeIr {
            name: name.into(),
            parent: Some(parent),
            translation: [0.0, 0.0, z],
            ..root.clone()
        });
    }
    let (held, arm, breast, cape) = (4, 5, 7, 8);
    let mut world = World::new();
    let nodes: Vec<Entity> = (ir.nodes.iter())
        .map(|node| {
            let at = Transform::from_translation(Vec3::from_array(node.translation));
            world.spawn(at).id()
        })
        .collect();
    let Some(bone) = head_bone((&ir, &nodes), None) else {
        return vec![("head bone", Err("none found".into()))];
    };
    let rest = Vec3::from_array(ir.nodes[held].translation);
    let breast_rest = Transform::from_translation(Vec3::from_array(ir.nodes[breast].translation));
    let cape_rest = Transform::from_translation(Vec3::from_array(ir.nodes[cape].translation));
    let mut state: SystemState<Query<&mut Transform>> = SystemState::new(&mut world);
    let mut head = Head::default();
    let lean = [
        Quat::from_rotation_x(15f32.to_radians()),
        Quat::from_rotation_x(10f32.to_radians()),
    ];
    let mut frame = |n: u32, armed: bool, world: &mut World| -> (Transform, Transform, Transform) {
        let Ok(mut transforms) = state.get_mut(world) else {
            return (
                Transform::IDENTITY,
                Transform::IDENTITY,
                Transform::IDENTITY,
            );
        };
        // The pose: the spine leant, the collar and arm turned, the collar's
        // place left as it is; breastbone and cape left at rest.
        for (node, turn) in [(1, lean[0]), (2, lean[1]), (held, Quat::IDENTITY)] {
            edit(&mut transforms, nodes[node], |t| t.rotation = turn);
        }
        edit(&mut transforms, nodes[arm], |t| t.rotation = Quat::IDENTITY);
        let hold = Hold {
            heading: None,
            share: 1.0,
            alive: true,
            down: false,
            crouched: false,
            armed,
        };
        head.turn(
            (None, Vec3::Y, f64::from(n) * 2.5),
            (Some(hold), None, None),
            &bone,
            &mut transforms,
        );
        (
            transforms
                .get(nodes[held])
                .copied()
                .unwrap_or(Transform::IDENTITY),
            transforms
                .get(nodes[breast])
                .copied()
                .unwrap_or(Transform::IDENTITY),
            transforms
                .get(nodes[cape])
                .copied()
                .unwrap_or(Transform::IDENTITY),
        )
    };
    let (first, first_breast, first_cape) = frame(0, true, &mut world);
    let (last, last_breast, last_cape) = (1..2000)
        .fold((first, first_breast, first_cape), |_, n| {
            frame(n, true, &mut world)
        });
    let (put_away, away_breast, away_cape) = frame(2000, false, &mut world);
    let out = |t: Transform| t.translation.distance(rest);
    let untouched = |a: Transform, b: Transform| {
        a.translation.abs_diff_eq(b.translation, 1e-5) && a.rotation.abs_diff_eq(b.rotation, 1e-5)
    };
    vec![
        (
            "a held node set alike every frame",
            check(
                first.translation.abs_diff_eq(last.translation, 1e-5)
                    && first.rotation.abs_diff_eq(last.rotation, 1e-5),
                format!("frame 1 {first:?}, frame 2000 {last:?}"),
            ),
        ),
        (
            "a held node stays on the chest",
            check(
                out(first) > 0.0 && out(last) <= out(first) + 1e-5,
                format!(
                    "{} m from its rest after 2000 frames, {} m after the first",
                    out(last),
                    out(first)
                ),
            ),
        ),
        (
            "a held node back as it stood once the weapon is away",
            check(
                put_away.translation.distance(rest) < 1e-5,
                format!("at {:?} (rest {rest:?})", put_away.translation),
            ),
        ),
        (
            "breastbone leaf is never counter-transformed as a collar",
            check(
                untouched(first_breast, breast_rest)
                    && untouched(last_breast, breast_rest)
                    && untouched(away_breast, breast_rest),
                format!("armed {last_breast:?}, unarmed {away_breast:?}, rest {breast_rest:?}"),
            ),
        ),
        (
            "garment root on torsoupr_g is never counter-transformed as a collar",
            check(
                untouched(first_cape, cape_rest)
                    && untouched(last_cape, cape_rest)
                    && untouched(away_cape, cape_rest),
                format!("armed {last_cape:?}, unarmed {away_cape:?}, rest {cape_rest:?}"),
            ),
        ),
    ]
}
