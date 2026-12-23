//! What a character takes along when it crosses into another cell.
//!
//! The scripts of each cell keep their own state of the characters in it. A
//! character that crosses takes all of its own along (`Baggage`).
//!
//! Each cell measures from its own origin. Everything a character keeps that
//! names a place in the cell it leaves is moved into the frame of the cell it
//! enters (`Crossing`): its remembered points, its queued moves, and the
//! locations that its waiting script code refers to.

use std::collections::{BTreeMap, BTreeSet};

use collision::UNIT;
use sim_core::LocalOwnerKey;
use sim_core::universe::RigidXform;
use sim_world::Fighter;
use sim_world::combat::fighter::Event;

use crate::remains::Corpse;
use crate::script::State;
use crate::script::actions::{Action, Queued, Target};
use crate::script::effects::Applied;

/// The way from the frame of the cell left to that of the cell entered.
#[derive(Clone, Copy)]
pub(crate) struct Crossing(pub RigidXform);

impl Crossing {
    /// A point in sim units.
    pub fn units(self, at: [f32; 3]) -> [f32; 3] {
        self.0.apply_units(at)
    }

    /// A point in metres.
    pub fn metres(self, at: [f32; 3]) -> [f32; 3] {
        self.0.apply_metres(at, f64::from(UNIT))
    }

    pub fn fighter(self, fighter: &mut Fighter) {
        let mind = &mut fighter.mind;
        // The path it walked belongs to the mesh of the cell it left. It
        // finds a new one to its goal here.
        mind.walker = None;
        mind.yield_step = None;
        let remembered = (mind.last_seen.iter_mut().map(|(at, _)| at))
            .chain(&mut mind.pace.hide_at)
            .chain(&mut mind.troop.spot)
            .chain((fighter.saber.thrown.iter_mut()).map(|thrown| &mut thrown.at))
            .chain((fighter.trails.iter_mut().flatten()).map(|trail| &mut trail.muzzle))
            .chain((fighter.grace.iter_mut().flatten()).map(|held| &mut held.point));
        for at in remembered {
            *at = self.units(*at);
        }
        for event in fighter.events.iter_mut().flatten() {
            event.at = event.point().map(|at| Event::units(self.units(at)));
        }
        if let Some(cast) = &mut fighter.force.pending_cast {
            cast.at_bits = self.metres(cast.at()).map(f32::to_bits);
        }
    }

    /// The places in a queue. Those that queued code refers to are the
    /// state's (`State::take_values`).
    pub fn queue(self, actions: &mut [Queued]) {
        for queued in actions {
            match &mut queued.action {
                Action::Move { to: target, .. }
                | Action::Jump { to: target }
                | Action::Cast { target, .. } => {
                    if let Target::Point(at, _) = target {
                        *at = self.metres(*at);
                    }
                }
                Action::RandomWalk { from, to } => {
                    for at in [from, to].into_iter().flatten() {
                        *at = self.metres(*at);
                    }
                }
                Action::Code { .. }
                | Action::Wait { .. }
                | Action::Animate { .. }
                | Action::Door { .. }
                | Action::Lock { .. }
                | Action::UseObject { .. }
                | Action::Bash { .. }
                | Action::Attack { .. }
                | Action::Talent { .. }
                | Action::Converse { .. }
                | Action::Hold { .. }
                | Action::Pause { .. }
                | Action::SwitchWeapons
                | Action::Instant { .. }
                | Action::Surrender
                | Action::Bark { .. }
                | Action::Sound { .. }
                | Action::FollowOwner { .. }
                | Action::Follow { .. }
                | Action::PickUp { .. }
                | Action::PutDown { .. } => {}
            }
        }
    }

    pub fn applied(self, applied: &mut [Applied]) {
        for at in applied.iter_mut().filter_map(|applied| applied.at.as_mut()) {
            *at = self.metres(*at);
        }
    }

    pub fn corpse(self, corpse: &mut Corpse) {
        if let Some(bag) = &mut corpse.bag {
            bag.at = self.metres(bag.at);
        }
    }
}

/// What the scripts of a cell keep of one character, on its way to another
/// cell: a state with nothing else in it.
pub(crate) struct Baggage(State);

impl Baggage {
    /// Takes what `state` keeps of the character `id`, moved along `way`.
    pub fn take(state: &mut State, id: u32, way: Crossing) -> Baggage {
        let mut bag = State::default();
        carry(state, &mut bag, id);
        // The items it wears count as told where it goes, if they were here.
        let worn: BTreeSet<u32> = state.items.held_ids(id).collect();
        if let Some(told) = &mut state.watch.held {
            let (worn, kept) = told.iter().partition(|item| worn.contains(item));
            *told = kept;
            bag.watch.held = Some(worn);
        }
        for goal in bag.goals.values_mut() {
            goal.point = way.units(goal.point);
        }
        for corpse in bag.corpses.values_mut() {
            way.corpse(corpse);
        }
        for queue in bag.actions.values_mut() {
            way.queue(queue);
        }
        for (at, _) in &mut bag.locations {
            *at = way.metres(*at);
        }
        way.applied(&mut bag.applied);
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

/// Takes the entries that are `mine` out of `list`, in their order.
fn drawn<T>(list: &mut Vec<T>, mine: impl Fn(&T) -> bool) -> Vec<T> {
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
