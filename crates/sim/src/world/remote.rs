//! The seats' remote droids in the world (`crate::remote`). A resource, not
//! entities: no system that moves, hurts, perceives or runs scripts for
//! bodies ever sees one.

use bevy_ecs::prelude::*;
use collision::UNIT;

use super::{Avatar, Id, Inputs, LEADER_SEAT, Player, SeatsHeld, lent};
use crate::input::Seat;
use crate::math::scale;
use crate::motion::MotionState;
use crate::remote::Remote;
use crate::snapshot::SimId;

/// The droids flying, by seat.
#[derive(Resource, Default)]
pub(crate) struct Remotes(pub Vec<Remote>);

/// The places this step's released bodies stood, by seat (`drivers::assign`
/// fills it): a droid launches from where its seat's body was.
#[derive(Resource, Default, Clone)]
pub(crate) struct Launched(pub Vec<(Seat, [f32; 3])>);

/// Gives each held guest seat that spoke and drives no body a droid while
/// the party has fewer characters than players, and takes it from one that
/// drives a body again. Runs on the authority after
/// `drivers::assign` and `scene::hold`.
pub(super) fn launch(world: &mut World) {
    let launched = std::mem::take(&mut world.resource_mut::<Launched>().0);
    let playing = world.resource::<super::minigame::Minigame>().0.is_none();
    let holds = holds(
        world.resource::<super::scene::Held>(),
        world.resource::<super::Module>().fade.as_ref(),
    );
    let held = world.resource::<SeatsHeld>().0;
    let spoke: Vec<Seat> = {
        let inputs = &world.resource::<Inputs>().0;
        (1..held)
            .map(Seat)
            .filter(|seat| inputs.get(*seat).is_some())
            .collect()
    };
    let bodied: Vec<Seat> = world
        .query::<&Avatar>()
        .iter(world)
        .map(|avatar| avatar.0)
        .collect();
    // The party's size decides who flies, never a companion's state: with a
    // character for every player (the host's own and each companion in the
    // party, down or standing) no guest flies, though a companion leading
    // leaves one without a body for a while; with fewer, the guests left
    // over do. A phantom seat flies whatever the party.
    let phantoms = world.resource::<super::drivers::Phantoms>().0;
    let phantom = |seat: &Seat| phantoms & (1 << seat.0) != 0;
    let members: Vec<u32> = world
        .resource::<super::scripts::Scripts>()
        .state
        .party
        .creatures()
        .collect();
    let characters = 1 + world
        .query_filtered::<(&Id, &super::Fighting), With<super::Object>>()
        .iter(world)
        .filter(|(id, fighting)| {
            members.contains(&id.0.0) && fighting.0.mind.leader.is_some() && !fighting.0.dead()
        })
        .count();
    let players = 1 + spoke.iter().filter(|seat| !phantom(seat)).count();
    // Where the guests play characters of their own, a guest without one flies until it comes.
    let short = players > characters || super::drivers::own_only(world);
    let flies = |seat: &Seat| {
        playing && spoke.contains(seat) && !bodied.contains(seat) && (short || phantom(seat))
    };
    let leader = leader(world);
    let level = world.resource::<super::Static>().0.clone();
    let states = {
        let mut objects = world.query::<&super::Object>();
        level.states(
            objects
                .iter(world)
                .map(|object| (object.index, &object.state)),
        )
    };
    let states = states.as_deref();
    let book = std::sync::Arc::clone(&world.resource::<super::RuleBookRes>().0);
    let mut remotes = std::mem::take(&mut world.resource_mut::<Remotes>().0);
    remotes.retain(|remote| flies(&remote.seat));
    for seat in spoke.iter().filter(|seat| flies(seat) && !holds) {
        if remotes.iter().any(|remote| remote.seat == *seat) {
            continue;
        }
        let from = launched
            .iter()
            .find(|(of, _)| of == seat)
            .map(|(_, at)| *at);
        let Some((at, yaw)) = from
            .map(|at| {
                let up = flight::cleared_with_rules(
                    &level,
                    states,
                    at,
                    lifted_with_rules(at, &book),
                    &book,
                );
                (up, leader.map_or(0.0, |(_, yaw)| yaw))
            })
            .or_else(|| leader.map(|lead| flight::behind_with_rules(&level, states, lead, &book)))
        else {
            continue;
        };
        remotes.push(Remote::new(*seat, at, yaw));
    }
    remotes.sort_by_key(|remote| remote.seat);
    world.resource_mut::<Remotes>().0 = remotes;
}

/// Whether the world holds the droids: a conversation holds it (every
/// seat's body in one, or a party one: `scene::Held`), or a fade covers
/// the screen (waiting, running or done). Hidden, their kit off; a guest
/// who first speaks then gets none till it ends. A movie or a break holds
/// the session itself: no step runs, and the movie shows on every held
/// seat, a droid's too (`scripts::apply`).
pub(super) fn holds(held: &super::scene::Held, fade: Option<&crate::snapshot::Fade>) -> bool {
    held.world || fade.is_some_and(|fade| fade.out)
}

/// Where the party's leader is (m) and which way it looks (degrees).
fn leader(world: &mut World) -> Option<([f32; 3], f32)> {
    led(world).map(|(_, at, yaw)| (at, yaw))
}

/// Whom what a droid does is credited to: the party's leader (`lead`),
/// downed or not. No script object is a droid, so a hit needs one for
/// `GetLastAttacker`, `OnDamaged` and kill XP: the PC's, as KOTOR's
/// scripts expect.
pub(super) fn credit(world: &mut World) -> Option<SimId> {
    led(world).map(|(id, ..)| id)
}

fn led(world: &mut World) -> Option<(SimId, [f32; 3], f32)> {
    let lent = lent(&world.resource::<super::scripts::Scripts>().state.party);
    let mut bodies = world.query::<(&Id, &Player, Option<&Avatar>)>();
    lead(
        lent,
        bodies
            .iter(world)
            .map(|(id, player, avatar)| (id.0, &player.0, avatar.map(|a| a.0))),
    )
}

/// The leader among `bodies` (id, movement, avatar's seat): seat 0's acting
/// body, the companion leading when one does (`lent`); its id, where it is
/// (m) and which way it looks (degrees).
pub(super) fn lead<'a>(
    lent: Option<SimId>,
    mut bodies: impl Iterator<Item = (SimId, &'a MotionState, Option<Seat>)>,
) -> Option<(SimId, [f32; 3], f32)> {
    bodies
        .find(|(id, _, seat)| match lent {
            Some(lent) => *id == lent,
            None => *seat == Some(LEADER_SEAT),
        })
        .map(|(id, motion, _)| (id, scale(motion.origin, UNIT), motion.view[1]))
}

impl super::SimWorld {
    /// Whom a droid's hits are credited to now (`credit`).
    pub fn remote_credit(&mut self) -> Option<SimId> {
        credit(&mut self.world)
    }
}

/// [`placed_behind`] reading a live [`rules::RuleBook`].
pub(super) fn placed_behind_with_rules(
    (at, yaw): ([f32; 3], f32),
    book: &rules::RuleBook,
) -> ([f32; 3], f32) {
    let (sin, cos) = crate::math::sin_cos_deg(yaw);
    let behind = book.remote.launch.behind_m;
    (
        lifted_with_rules([at[0] - behind * cos, at[1] - behind * sin, at[2]], book),
        yaw,
    )
}

fn lifted_with_rules(at: [f32; 3], book: &rules::RuleBook) -> [f32; 3] {
    [at[0], at[1], at[2] + book.remote.launch.lift_m]
}

pub(crate) mod flight;
pub(crate) mod gate;
pub(crate) mod kit;
#[cfg(feature = "probes")]
mod probes;
#[cfg(feature = "probes")]
pub use probes::probes;
