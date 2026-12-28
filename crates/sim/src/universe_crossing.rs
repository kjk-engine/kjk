//! What a character takes along when it crosses into another cell.
//!
//! The scripts of each cell keep their own state of the characters in it. A
//! character that crosses takes all of its own along (`Baggage`).
//!
//! Each cell measures from its own origin. Everything a character keeps that
//! names a place in the cell it leaves is moved into the frame of the cell it
//! enters ([`Rebase`]): its remembered points, its queued moves, and the
//! locations that its waiting script code refers to.
//!
//! The inside of a ship flies with the ship. A character that leaves it is as
//! fast as the ship was (`speed_up`), and one that comes in loses that speed.

use std::collections::{BTreeMap, BTreeSet};

use collision::UNIT;
use sim_core::{LocalOwnerKey, Rebase, RigidXform};
use sim_world::craft::CraftBody;
use sim_world::motion::motion_flags;
use sim_world::saber::Flight;

use crate::anchor::Moving;
use crate::math::{add, scale};
use crate::script::State;
use crate::script::effects::Applied;
use crate::snapshot::EntityState;
use crate::world::Motion;

/// Adds the velocity of `gained` to that of an entity, and to that of the saber
/// it threw. A craft also spins faster by the spin of `gained`. Nothing is
/// rounded when `gained` is zero.
///
/// A body that a push slides back along the floor keeps its velocity
/// (`motion_flags::PUSHED`). The slide measures its way over the floor it is
/// on by that velocity.
pub(crate) fn speed_up(
    (state, motion, craft): (
        &mut EntityState,
        Option<&mut Motion>,
        Option<&mut CraftBody>,
    ),
    gained: Moving,
    now_ms: u64,
) {
    let more = gained.velocity;
    if let Some(CraftBody { body, .. }) = craft {
        body.vel = add(body.vel, more);
        body.spin = add(body.spin, body.rot.inverse().turn_f32(gained.spin));
        return;
    }
    if more == [0.0; 3] {
        return;
    }
    let units = scale(more, 1.0 / UNIT);
    if let Some(motion) = motion {
        motion.velocity = add(motion.velocity, more);
    }
    if let Some(player) = &mut state.player
        && player.flags & motion_flags::PUSHED == 0
    {
        player.velocity = add(player.velocity, units);
    }
    if let Some(missile) = &mut state.missile {
        missile.speed_up(units, now_ms);
    }
    let fighter = state.fighter.as_mut();
    if let Some(saber) = fighter.and_then(|fighter| fighter.saber.thrown.as_mut())
        && saber.flight != Flight::Lying
    {
        saber.velocity = add(saber.velocity, units);
    }
}

/// What the scripts of a cell keep of one character, on its way to another
/// cell: a state with nothing else in it.
pub(crate) struct Baggage(State);

impl Baggage {
    /// Takes what `state` keeps of the character `id`, moved along `way`.
    pub fn take(state: &mut State, id: u32, way: RigidXform) -> Baggage {
        let mut bag = State::default();
        carry(state, &mut bag, id);
        // The items it wears count as told where it goes, if they were here.
        let worn: BTreeSet<u32> = state.items.held_ids(id).collect();
        if let Some(told) = &mut state.watch.held {
            let (worn, kept) = told.iter().partition(|item| worn.contains(item));
            *told = kept;
            bag.watch.held = Some(worn);
        }
        bag.rebase(way);
        Baggage(bag)
    }

    /// Unpacks into the state of the cell entered.
    pub fn put(self, state: &mut State, id: u32) {
        let Baggage(mut bag) = self;
        carry(&mut bag, state, id);
        if let (Some(told), Some(worn)) = (&mut state.watch.held, bag.watch.held) {
            told.extend(worn);
        }
    }
}

/// Moves what `from` keeps of the character `id` over to `to`.
fn carry(from: &mut State, to: &mut State, id: u32) {
    macro_rules! by_id {
        (maps: $($map:ident).+ $(, $($maps:ident).+)*; sets: $($set:ident),+) => {
            by_id!(@map $($map).+);
            $(by_id!(@map $($maps).+);)*
            $(if from.$set.remove(&id) {
                to.$set.insert(id);
            })+
        };
        (@map $($map:ident).+) => {
            if let Some(kept) = from.$($map).+.remove(&id) {
                to.$($map).+.insert(id, kept);
            }
        };
    }
    let mut queue = from.actions.remove(&id).unwrap_or(Vec::new());
    let mut delayed = drawn(&mut from.delayed, |delayed| delayed.caller.0 == id);
    let values = from.take_values(&mut queue, &mut delayed);
    to.put_values(values, &mut queue, &mut delayed);
    if !queue.is_empty() {
        to.actions.insert(id, queue);
    }
    to.delayed.extend(delayed);
    (to.pending).extend(drawn(&mut from.pending, |pending| pending.caller.0 == id));
    by_id! {
        maps: orient_on_click, perceived, rounds, purses, factions, perception, stealth_loss,
            beats, goals, intents, corpses, swung, trades, patterns, watch.seen;
        sets: uncommandable, lock_turn, lock_head, always_update, heartless, kept, listening
    }
    carry_keys(&mut from.locals, &mut to.locals, |(owner, ..)| {
        *owner == LocalOwnerKey::Entity(id)
    });
    carry_keys(&mut from.last, &mut to.last, |(who, _)| *who == id);
    // By the victim. The attacker's own times stay where its victims are.
    let (from_watch, to_watch) = (&mut from.watch, &mut to.watch);
    carry_keys(
        &mut from_watch.attacked,
        &mut to_watch.attacked,
        |(victim, _)| *victim == id,
    );
    carry_keys(
        &mut from_watch.spelled,
        &mut to_watch.spelled,
        |(victim, _)| *victim == id,
    );
    carry_effects(from, to, id);
}

/// Forgets the dead whose bodies are gone from the cell, with what they still held. `here` has the
/// numbers of everybody in the cell. Somebody whose remains are still to come, or whose scripts
/// still have something to do, is forgotten later.
pub(crate) fn forget_the_dead(state: &mut State, here: &BTreeSet<u32>) {
    let is_over = |id: &u32| {
        !here.contains(id)
            && !state.corpses.contains_key(id)
            && !state.delayed.iter().any(|run| run.caller.0 == *id)
            && !state.pending.iter().any(|run| run.caller.0 == *id)
    };
    let dead = state.watch.seen.iter().filter(|(_, last)| last.dead);
    let gone: Vec<u32> = dead.map(|(id, _)| *id).filter(is_over).collect();
    for id in gone {
        carry(state, &mut State::default(), id);
        for item in state.items.ids_held_by(id) {
            state.items.remove(&item);
        }
    }
}

/// Takes the entries that are `mine` out of `list`, in their order.
fn drawn<T, L>(list: &mut L, mine: impl Fn(&T) -> bool) -> L
where
    L: Default + Extend<T> + IntoIterator<Item = T>,
{
    let (taken, kept) = std::mem::take(list).into_iter().partition(mine);
    *list = kept;
    taken
}

fn carry_keys<K: Ord + Clone, V>(
    from: &mut BTreeMap<K, V>,
    to: &mut BTreeMap<K, V>,
    mine: impl Fn(&K) -> bool,
) {
    let keys: Vec<K> = from.keys().filter(|key| mine(key)).cloned().collect();
    for key in keys {
        to.extend(from.remove_entry(&key));
    }
}

/// The effects scripts applied to the character and took off it this step. A
/// removal names how many applied effects came before it (`State::removed`), so
/// it is counted anew in both states.
fn carry_effects(from: &mut State, to: &mut State, id: u32) {
    type Numbered = Vec<(usize, Applied)>;
    let (mine, kept): (Numbered, Numbered) = std::mem::take(&mut from.applied)
        .into_iter()
        .enumerate()
        .partition(|(_, applied)| applied.target.0 == id);
    let before = |list: &Numbered, after: u32| {
        let count = list
            .iter()
            .take_while(|(at, _)| (*at as u64) < u64::from(after));
        count.count() as u32
    };
    let first = to.applied.len() as u32;
    for (who, effect, after) in std::mem::take(&mut from.removed) {
        if who == id {
            to.removed.push((who, effect, first + before(&mine, after)));
        } else {
            from.removed.push((who, effect, before(&kept, after)));
        }
    }
    let applied = |list: Numbered| list.into_iter().map(|(_, applied)| applied);
    to.applied.extend(applied(mine));
    from.applied = applied(kept).collect();
}
