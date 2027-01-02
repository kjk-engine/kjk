//! The part of a cell that a player's client moves ahead of the host
//! ([`near`]).
//!
//! After a correction the client restores a snapshot and repeats every tick
//! since. The time for this grows with the entities in the snapshot. Only a
//! few of them can touch the player's body in the third of a second that is
//! repeated, so the client restores only these. It draws all others from the
//! host's snapshots.

use sim_core::SimId;
use sim_core::math::{dot, sub};
use sim_world::Fighter;
use sim_world::motion::Ground;

use crate::snapshot::{EntityState, Kind, Snapshot};
use crate::universe_waits::locked_with;
use crate::world::BODY;

/// How near a thing is to the player's body, in metres, when it is restored. A
/// character that runs at 5 m/s comes 1.6 m far in the ticks that are repeated,
/// and a lightsaber reaches less than 3 m.
const REACH_M: f32 = 12.0;
/// The most things that are restored because they are near. One creature that
/// walks makes a correction of 39 ticks up to 0.2 ms longer.
const MOST_NEAR: usize = 6;
/// The most things that are restored because the body has to do with them.
const MOST_TIED: usize = 16;
/// How far a craft that the player steers comes in the ticks that are repeated,
/// in seconds of its speed. A thing that it can reach in that time is as near as
/// one within `REACH_M`.
const AHEAD_S: f32 = 0.35;

/// `snapshot` with only the body `own`, what the body has to do with, and what
/// is nearest to it. For a cell that the body is about to enter, `enters` is
/// the place in metres where it arrives. Without a body and without such a
/// place no entity is kept.
pub fn near(snapshot: &Snapshot, own: Option<SimId>, enters: Option<[f32; 3]>) -> Snapshot {
    let body = own.and_then(|own| snapshot.get(own));
    let body = body.filter(|_| enters.is_none());
    let at = enters.or(body.map(|body| body.position));
    let rides = body.map_or_else(Vec::new, |body| ridden(snapshot, body.id));
    let reach = REACH_M + AHEAD_S * speed(snapshot, rides.first());
    let (mut tied, mut others) = (Vec::new(), Vec::new());
    for (place, entity) in snapshot.entities.iter().enumerate() {
        if Some(entity.id) == own {
            continue;
        }
        // The craft that carries the body comes first, so it is never left out.
        if rides.contains(&entity.id) {
            tied.insert(0, place);
            continue;
        }
        if body.is_some_and(|body| is_tied(body, entity)) {
            tied.push(place);
            continue;
        }
        let apart = at
            .map(|at| sub(entity.position, at))
            .map(|way| dot(way, way));
        if let Some(apart) = apart.filter(|apart| *apart <= reach * reach) {
            others.push((apart, place));
        }
    }
    tied.truncate(MOST_TIED);
    others.sort_unstable_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
    let nearest = others.iter().take(MOST_NEAR).map(|(_, place)| *place);
    let mut few: Vec<EntityState> = (tied.into_iter().chain(nearest))
        .map(|place| snapshot.entities[place])
        .chain(body.copied())
        .collect();
    few.sort_unstable_by_key(|entity| entity.id);
    with_entities(snapshot, few)
}

/// The craft that `body` sits in, and the craft that this one is joined to, and so
/// on.
fn ridden(snapshot: &Snapshot, body: SimId) -> Vec<SimId> {
    let mut found: Vec<SimId> = Vec::new();
    let mut of = body;
    while found.len() < MOST_NEAR
        && let Ok(at) = snapshot.crafts.binary_search_by_key(&of, |(id, _)| *id)
        && let Some(on) = snapshot.crafts[at].1.attached
        && !found.contains(&on.parent)
    {
        found.push(on.parent);
        of = on.parent;
    }
    found
}

/// How fast the craft `id` is, in metres per second.
fn speed(snapshot: &Snapshot, id: Option<&SimId>) -> f32 {
    let body = id.and_then(|id| {
        let at = snapshot.crafts.binary_search_by_key(id, |(id, _)| *id);
        snapshot.crafts[at.ok()?].1.body
    });
    body.map_or(0.0, |craft| dot(craft.body.vel, craft.body.vel).sqrt())
}

/// Makes a function that copies a snapshot, but with other entities. The
/// entities are nearly all of a snapshot's bytes. A field that is missing here
/// does not compile.
macro_rules! copy_all_but_entities {
    ($($field:ident)+) => {
        fn with_entities(snapshot: &Snapshot, entities: Vec<EntityState>) -> Snapshot {
            Snapshot {
                entities,
                $($field: Clone::clone(&snapshot.$field)),+
            }
        }
    };
}

copy_all_but_entities! {
    tick time_ms place transition stash area_sound fade world_fade_in video_effect talk goods
    spawned visitors roster progress personas seats_held lost in_combat paused_by ready kept absent leading solo
    minigame pazaak explored visuals departing screens remotes standing puppets saber_rules
    targeted_blocks waiting damage_taken cheats combat_exchanges force_leaps mod_pause
    world_conversations ai_styles mod_nav_goals mod_facing_goals link_crossings shared authority
    ids next_cell active_sim_modes mode_epoch pending_mode_switch mod_components
    authority_components mod_kv authority_kv deferred_mod_events crafts shots contacts mod_data
}

/// Whether `body` cannot move as it does on the host without `other`: the two
/// are locked together, one holds the other with the Force, `body` attacks it
/// or stands on it, or it is a shot of `body`.
fn is_tied(body: &EntityState, other: &EntityState) -> bool {
    let has_to_do_with = |fighter: &Fighter| {
        let force = &fighter.force;
        let mut ids = locked_with(fighter)
            .chain(fighter.finisher)
            .chain(fighter.target)
            .chain(force.gripped_by)
            .chain(force.channel.and_then(|channel| channel.target));
        ids.any(|id| id == other.id)
    };
    let is_ground = |ground: u32| match other.kind {
        Kind::Object(_, number) if ground & BODY == 0 => ground == number,
        _ => ground == other.id.0 | BODY,
    };
    let ground = body.player.and_then(|player| player.ground);
    body.fighter.as_ref().is_some_and(has_to_do_with)
        || matches!(ground, Some(Ground::Entity(ground)) if is_ground(ground))
        || (other.missile).is_some_and(|missile| missile.owner == body.id)
}
