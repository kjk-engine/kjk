//! Short movements of air that robes, capes and hair meet on top of the
//! area's wind (`loose::Puff`). They are read off the presented snapshots,
//! as the Force powers' sounds are (`power_fx`):
//!
//! - A Force Push or Force Pull starting blows air out from the caster, or
//!   draws it in toward the caster for a pull. Force Push's air fills a
//!   narrow cone as far as its single target can be. Force Whirlwind's and
//!   Force Wave's air fill their own fronts (30 and 90 degrees of the aim,
//!   within the area throws' front arc) as far as the area throws reach.
//! - A grenade's burst blows air out every way.
//! - A character that Force Whirlwind holds stands in air swirling around
//!   it for as long as it is held.
//! - A lit lightsaber blade drags the air next to it along with it
//!   (`Blasts::see_blades`).

use std::collections::BTreeMap;

use bevy::prelude::*;
use loose::Puff;
use sim::combat::Missile;
use sim::combat::effects::state;
use sim::combat::fighter::Fighter;
use sim::combat::force::{self, ForceState, Power, ja};
use sim::{Rebase, SimId, Snapshot};

use crate::sim_host::{PresentedSnapshot, SceneSwap};

const UNIT: f32 = collision::UNIT;
/// A push's or a pull's air near the caster (metres a second). A push
/// throws its foe at up to about 15 m/s, and the air fades with distance
/// (`loose::Puff`), so at the 2 to 5 m where a foe usually stands it
/// still meets 14 to 19 m/s.
const THROW_AIR: f32 = 20.0;
/// The cone of Force Push's air, which hits one target in line of sight.
const AIMED_FRONT_DEG: f32 = 20.0;
/// A grenade's air at its burst (metres a second), and how far it reaches
/// (metres).
const BURST_AIR: f32 = 27.0;
const BURST_REACH: f32 = 6.0;
/// Force Whirlwind's air around the one it holds (metres a second), and
/// how far from it the swirl reaches (metres).
const SWIRL_AIR: f32 = 5.0;
const SWIRL_REACH: f32 = 1.2;
/// How far from a blade its air reaches (metres).
const BLADE_REACH: f32 = 0.4;
/// A blade's end moving faster than this (metres a second) has jumped, as
/// at a cut, and drags no air.
const BLADE_MOST: f32 = 80.0;
/// How long a blast's air lasts (seconds). Its front has passed its reach
/// and its air has died away by then.
const BLAST_LIFE: f32 = 2.0;
/// How far beyond a puff's reach a body may stand and still be given the
/// puff (metres). A body's cloth hangs about this far from its root.
const BODY_REACH: f32 = 2.0;

pub struct BlastsPlugin;

impl Plugin for BlastsPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<Blasts>().add_systems(
            PostUpdate,
            fill.run_if(resource_exists::<PresentedSnapshot>)
                .before(crate::loose_parts::solve),
        );
    }
}

/// A blast of air (`loose::Puff::Blast`) and the sim time it started at
/// (ms).
#[derive(Clone, Copy)]
struct Blast {
    centre: Vec3,
    way: Vec3,
    front: f32,
    speed: f32,
    reach: f32,
    from_ms: u64,
    /// The character that cast it, none for a grenade.
    caster: Option<SimId>,
}

/// The air near the characters this frame.
#[derive(Resource, Default)]
pub(crate) struct Blasts {
    blasts: Vec<Blast>,
    /// Each character Force Whirlwind holds, and where it stands.
    swirls: Vec<(SimId, Vec3)>,
    /// Each blade's air, from its last two drawn places.
    blades: Vec<Puff>,
    /// Each drawn blade's ends and the sim time they were drawn at.
    blades_seen: (Vec<Option<[Vec3; 2]>>, Option<f64>),
    /// The sim time of the frame `scene::DrawnBlades` was last drawn in.
    frame_ms: Option<f64>,
    seen: BTreeMap<SimId, ForceState>,
    /// Grenades in flight as last seen, and when.
    lobs: BTreeMap<SimId, Missile>,
    lobs_ms: u64,
    generation: u32,
}

impl Blasts {
    pub(crate) fn uninstall(world: &mut World) {
        if let Some(mut blasts) = world.get_resource_mut::<Blasts>() {
            *blasts = Blasts::default();
        }
    }

    /// Everything seen from another cell. `way` leads there.
    fn go_on(&mut self, way: sim::RigidXform) {
        let by = crate::doorways::affine(way);
        for blast in &mut self.blasts {
            blast.centre = by.transform_point3(blast.centre);
            blast.way = by.transform_vector3(blast.way);
        }
        for missile in self.lobs.values_mut() {
            missile.rebase(way);
        }
        self.forget_blades();
    }

    pub(crate) fn forget_blades(&mut self) {
        self.blades.clear();
        self.blades_seen = (Vec::new(), None);
        self.frame_ms = None;
    }

    /// The puffs whose air may reach the body of character `id` standing
    /// at `at`, into `out`. `ms` is the sim time the body is drawn at, and
    /// `shared_ms` the one the other characters are drawn at. A blast is
    /// timed by its caster's clock: the body's own for a blast it cast, the
    /// shared one otherwise. A swirl around that character itself turns
    /// around `at`, where its body is drawn, not where the newest snapshot
    /// has it.
    pub(crate) fn near(
        &self,
        (id, at): (SimId, Vec3),
        (ms, shared_ms): (f64, f64),
        out: &mut Vec<Puff>,
    ) {
        out.clear();
        for blast in &self.blasts {
            let clock = if blast.caster == Some(id) {
                ms
            } else {
                shared_ms
            };
            let age = ((clock - blast.from_ms as f64) / 1000.0) as f32;
            if (0.0..BLAST_LIFE).contains(&age)
                && blast.centre.distance(at) < blast.reach + BODY_REACH
            {
                out.push(Puff::Blast {
                    centre: blast.centre,
                    way: blast.way,
                    front: blast.front,
                    speed: blast.speed,
                    reach: blast.reach,
                    age,
                });
            }
        }
        out.extend(
            (self.swirls.iter())
                .map(|&(held, centre)| if held == id { at } else { centre })
                .filter(|centre| {
                    centre.truncate().distance(at.truncate()) < SWIRL_REACH + BODY_REACH
                })
                .map(|centre| Puff::Swirl {
                    centre,
                    speed: SWIRL_AIR,
                    reach: SWIRL_REACH,
                }),
        );
        out.extend(self.blades.iter().copied().filter(|puff| match *puff {
            Puff::Blade { ends, .. } => {
                ragdoll::closest_on_segment(at, ends[0], ends[1]).distance(at)
                    < BLADE_REACH + BODY_REACH
            }
            _ => false,
        }));
    }

    /// The blades as drawn in the frame before the one at sim time `ms`
    /// (`scene::DrawnBlades`, by blade): each blade's air from its move
    /// since the frame before that. The caller forgets the blades
    /// (`forget_blades`) after a frame it did not see them in, so that a
    /// move over several frames is not taken for one frame's.
    pub(crate) fn see_blades(&mut self, drawn: &[Option<[Vec3; 2]>], ms: f64) {
        let drawn_ms = self.frame_ms.replace(ms);
        let (was, was_ms) = &self.blades_seen;
        let (Some(now_ms), Some(was_ms)) = (drawn_ms, *was_ms) else {
            self.blades_seen = (drawn.to_vec(), drawn_ms);
            return;
        };
        if now_ms <= was_ms {
            self.blades.clear();
            return;
        }
        let seconds = ((now_ms - was_ms) / 1000.0) as f32;
        self.blades.clear();
        for (now, was) in drawn.iter().zip(was) {
            let (Some(now), Some(was)) = (now, was) else {
                continue;
            };
            let speeds = [0, 1].map(|end| (now[end] - was[end]) / seconds);
            if speeds.iter().all(|speed| speed.length() < BLADE_MOST) {
                self.blades.push(Puff::Blade {
                    ends: *now,
                    speeds,
                    reach: BLADE_REACH,
                });
            }
        }
        self.blades_seen = (drawn.to_vec(), drawn_ms);
    }
}

/// The blasts the presented snapshots start, and who Force Whirlwind holds
/// now.
fn fill(presented: Res<PresentedSnapshot>, swap: Res<SceneSwap>, mut blasts: ResMut<Blasts>) {
    let blasts = &mut *blasts;
    if swap.generation != blasts.generation {
        match swap.step_since(blasts.generation) {
            Some(step) => blasts.go_on(step.way),
            None => *blasts = Blasts::default(),
        }
        blasts.generation = swap.generation;
    }
    for snapshot in &presented.1 {
        throws(blasts, snapshot);
        bursts(blasts, snapshot);
    }
    let current = presented.0.current();
    let now = current.time_ms;
    blasts
        .seen
        .retain(|id, _| current.entities.iter().any(|e| e.id == *id));
    blasts
        .blasts
        .retain(|blast| (now.saturating_sub(blast.from_ms) as f32) < BLAST_LIFE * 1000.0);
    blasts.swirls.clear();
    blasts.swirls.extend(
        (current.entities.iter())
            .filter(|e| e.fighter.as_ref().is_some_and(|f| whirled(f, now)))
            .map(|e| (e.id, Vec3::from_array(e.position))),
    );
}

/// Whether Force Whirlwind holds `fighter` at `now`, as its hold or as the
/// highest of its running state effects.
fn whirled(fighter: &Fighter, now: u64) -> bool {
    let force = &fighter.force;
    let held = now < force.stunned_until && force.hold.state() == state::WHIRLWIND;
    held || (fighter.effects.top_state(now)).is_some_and(|lasting| lasting.of == state::WHIRLWIND)
}

/// The pushes and pulls `snapshot` starts.
fn throws(blasts: &mut Blasts, snapshot: &Snapshot) {
    for entity in &snapshot.entities {
        let Some(f) = entity.fighter.as_ref() else {
            continue;
        };
        let was = blasts.seen.insert(entity.id, f.force);
        let Some(pull) = was.and_then(|was| crate::power_fx::thrown(&was, &f.force)) else {
            continue;
        };
        let ordered = snapshot.seat_of(entity).is_some() && !f.mind.steered;
        let level = (entity.sheet.as_ref())
            .and_then(|sheet| force::selected(&sheet.powers, f.last_command.force, ordered, None))
            .filter(|&(power, ..)| matches!(power, Power::Push | Power::Pull))
            .map_or(1, |(_, level, _)| level);
        let view = entity.player.map_or_else(
            || {
                let [pitch, yaw, _] = f.last_command.angles;
                [
                    sim::math::short_to_degrees(pitch),
                    sim::math::short_to_degrees(yaw),
                    0.0,
                ]
            },
            |motion| motion.view,
        );
        let way = Vec3::from_array(sim::math::angle_vectors(view).0);
        let (front, reach) = match level {
            0 | 1 => (AIMED_FRONT_DEG.to_radians().cos(), ja::PUSH_PULL_AIMED),
            _ => {
                let field = ja::PUSH_PULL_FIELD[usize::from(level >= 3)];
                (
                    field.to_radians().cos().max(ja::PUSH_PULL_FRONT),
                    ja::PUSH_PULL_RANGE[usize::from(level >= 3)],
                )
            }
        };
        blasts.blasts.push(Blast {
            centre: Vec3::from_array(entity.position),
            way,
            front,
            speed: if pull { -THROW_AIR } else { THROW_AIR },
            reach: reach * UNIT,
            from_ms: snapshot.time_ms,
            caster: Some(entity.id),
        });
    }
}

/// The grenades gone from `snapshot`, which burst where they were last
/// seen, as `power_fx` sounds them.
fn bursts(blasts: &mut Blasts, snapshot: &Snapshot) {
    let flying: BTreeMap<SimId, Missile> = (snapshot.entities.iter())
        .filter_map(|e| Some((e.id, e.missile.filter(|m| m.lob.is_some())?)))
        .collect();
    for (id, missile) in &blasts.lobs {
        if flying.contains_key(id) {
            continue;
        }
        blasts.blasts.push(Blast {
            centre: Vec3::from_array(missile.at(blasts.lobs_ms)) * UNIT,
            way: Vec3::Z,
            front: -1.0,
            speed: BURST_AIR,
            reach: BURST_REACH,
            from_ms: snapshot.time_ms,
            caster: None,
        });
    }
    blasts.lobs = flying;
    blasts.lobs_ms = snapshot.time_ms;
}
