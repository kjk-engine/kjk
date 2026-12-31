//! A snapshot's tail for a player who may not know of some entities.
//!
//! The network sends each player only the rows of the entities that the player
//! may know of. The tail names entities too, and some of its lists have their
//! places: an entity that is gone but still drawn, the way of a Force leap, or
//! the goal that a mod gave a creature. `Snapshot::redacted` makes the tail and
//! the shared parts without them.
//!
//! - A list entry that is about a hidden entity is left out.
//! - An entry about something else that only names a hidden entity stays, and
//!   the name becomes "nobody". So a player still sees a conversation in which
//!   a hidden character takes part.
//!
//! Three things can still tell of a hidden entity, and the caller has to know
//! them. The row of an entity that is not hidden can name a hidden one, for
//! example as its target. The value of a mod's key (`Parts::mod_kv`) is the
//! mod's own, and the game cannot read it. `Snapshot::spawned` has the name of
//! the template of every object that was made in play, also of a hidden one. The
//! name stays, because an entity finds its template by its place in that list. A
//! snapshot does not know the place, which depends on how many objects the
//! module has.

use std::borrow::Cow;
use std::collections::BTreeSet;
use std::sync::Arc;

use script_ncs::vm::ObjectId;

use super::{Departing, EntityPart, Kind, Parts, Progress, Snapshot, Transition};
use crate::inventory::Goods;
use crate::minigame::Course;
use crate::pazaak::Match;
use crate::remote::Remote;
use crate::script::dialogue::Told;
use crate::visuals::OnObject;
use crate::walk::LinkCrossing;
use crate::wire::Writer;
use crate::world::ground_nav::{CombatExchange, FacingGoalEntry, ForceLeapArc, NavGoalEntry};
use sim_core::{CraftPos, SimId};
use sim_world::craft::{Contact, Course as HelmCourse, CraftShot, CraftState, Order};
use sim_world::party::ReadyCheck;

/// The entity that a name becomes when its own may not be known.
const NOBODY: SimId = SimId(ObjectId::INVALID.0);

/// The fields of a snapshot's tail that name entities. The tail is written
/// from here, so a new field of this kind belongs here too.
pub(super) struct Named<'a> {
    pub transition: Option<Cow<'a, Transition>>,
    pub talk: Cow<'a, Told>,
    pub ready: Option<Cow<'a, ReadyCheck>>,
    pub leading: Option<SimId>,
    pub minigame: Option<Cow<'a, Course>>,
    pub pazaak: Cow<'a, [Match]>,
    pub visuals: Cow<'a, [OnObject]>,
    pub departing: Cow<'a, [Departing]>,
    pub remotes: Cow<'a, [Remote]>,
    pub puppets: Cow<'a, [SimId]>,
    pub waiting: Cow<'a, [SimId]>,
    pub combat_exchanges: Cow<'a, [CombatExchange]>,
    pub force_leaps: Cow<'a, [ForceLeapArc]>,
    pub ai_styles: Cow<'a, [(SimId, u8)]>,
    pub mod_nav_goals: Cow<'a, [(SimId, NavGoalEntry)]>,
    pub mod_facing_goals: Cow<'a, [(SimId, FacingGoalEntry)]>,
    pub link_crossings: Cow<'a, [(SimId, LinkCrossing)]>,
    pub crafts: Cow<'a, [(SimId, CraftState)]>,
    pub shots: Cow<'a, [CraftShot]>,
}

impl<'a> Named<'a> {
    pub fn of(snapshot: &'a Snapshot) -> Named<'a> {
        Named {
            transition: snapshot.transition.as_ref().map(Cow::Borrowed),
            talk: Cow::Borrowed(&snapshot.talk),
            ready: snapshot.ready.as_ref().map(Cow::Borrowed),
            leading: snapshot.leading,
            minigame: snapshot.minigame.as_ref().map(Cow::Borrowed),
            pazaak: Cow::Borrowed(&snapshot.pazaak),
            visuals: Cow::Borrowed(&snapshot.visuals),
            departing: Cow::Borrowed(&snapshot.departing),
            remotes: Cow::Borrowed(&snapshot.remotes),
            puppets: Cow::Borrowed(&snapshot.puppets),
            waiting: Cow::Borrowed(&snapshot.waiting),
            combat_exchanges: Cow::Borrowed(&snapshot.combat_exchanges),
            force_leaps: Cow::Borrowed(&snapshot.force_leaps),
            ai_styles: Cow::Borrowed(&snapshot.ai_styles),
            mod_nav_goals: Cow::Borrowed(&snapshot.mod_nav_goals),
            mod_facing_goals: Cow::Borrowed(&snapshot.mod_facing_goals),
            link_crossings: Cow::Borrowed(&snapshot.link_crossings),
            crafts: Cow::Borrowed(&snapshot.crafts),
            shots: Cow::Borrowed(&snapshot.shots),
        }
    }

    /// `of`, without the entities of `hidden`.
    fn without(snapshot: &'a Snapshot, hidden: &Hidden<'_>) -> Named<'a> {
        let mut named = Named::of(snapshot);
        if let Some(transition) = &mut named.transition {
            hidden.rename(&mut transition.to_mut().via);
        }
        if let Some(ready) = &mut named.ready {
            hidden.rename(&mut ready.to_mut().via);
        }
        hidden.rename_in_talk(named.talk.to_mut());
        named.leading = named.leading.filter(|id| !hidden.has(*id));
        if let Some(course) = &mut named.minigame {
            hidden.rename_in_course(course.to_mut());
        }
        hidden.leave_out(&mut named.pazaak, |table| [SimId(table.player)]);
        for table in named.pazaak.to_mut() {
            hidden.rename_number(&mut table.caller);
            table.watchers.retain(|id| !hidden.has(SimId(*id)));
        }
        hidden.leave_out(&mut named.visuals, |visual| [visual.on]);
        for visual in named.visuals.to_mut() {
            hidden.rename(&mut visual.by);
        }
        hidden.leave_out(&mut named.departing, |going| [going.entity.id]);
        // A remote droid has no entity of its own. It is where its player's
        // hidden character could be looked for.
        let players: Vec<_> = (snapshot.entities.iter())
            .filter(|entity| hidden.has(entity.id))
            .filter_map(|entity| match entity.kind {
                Kind::Avatar(seat) => Some(seat),
                _ => None,
            })
            .collect();
        if !players.is_empty() {
            (named.remotes.to_mut()).retain(|remote| !players.contains(&remote.seat));
        }
        hidden.leave_out(&mut named.puppets, |id| [*id]);
        hidden.leave_out(&mut named.waiting, |id| [*id]);
        hidden.leave_out(&mut named.combat_exchanges, |exchange| [exchange.attacker]);
        for exchange in named.combat_exchanges.to_mut() {
            exchange.defender = exchange.defender.filter(|id| !hidden.has(*id));
        }
        // The end of a leap is the place of its target, and so is the goal of
        // a creature that follows another.
        hidden.leave_out(&mut named.force_leaps, |arc| [arc.actor, arc.target]);
        hidden.leave_out(&mut named.mod_nav_goals, |(id, goal)| {
            [*id, goal.target.unwrap_or(*id)]
        });
        hidden.leave_out(&mut named.ai_styles, |(id, _)| [*id]);
        hidden.leave_out(&mut named.mod_facing_goals, |(id, _)| [*id]);
        hidden.leave_out(&mut named.link_crossings, |(id, _)| [*id]);
        hidden.leave_out(&mut named.crafts, |(id, _)| [*id]);
        if !named.crafts.is_empty() {
            named.crafts.to_mut().iter_mut().for_each(|(_, craft)| {
                hidden.rename_in_craft(craft);
            });
            named.crafts.to_mut().retain(|(_, craft)| !craft.is_none());
        }
        // A shot can be seen even when the one who fired it is hidden.
        let unseen = |shot: &CraftShot| {
            hidden.has(shot.shooter) || shot.gunner.is_some_and(|gunner| hidden.has(gunner))
        };
        if named.shots.iter().any(unseen) {
            for shot in named.shots.to_mut() {
                hidden.rename(&mut shot.shooter);
                shot.gunner = shot.gunner.filter(|gunner| !hidden.has(*gunner));
            }
        }
        named
    }
}

/// The entities that a player may not know of.
struct Hidden<'h>(&'h BTreeSet<SimId>);

impl Hidden<'_> {
    fn has(&self, id: SimId) -> bool {
        self.0.contains(&id)
    }

    /// A seat with a hidden character looks empty. A craft that touches or tows a
    /// hidden one looks as if it touched or towed nothing. A missile, a gunner or a
    /// pilot who attacks a hidden craft looks as if there was no target. A craft
    /// whose squad has a hidden leader looks as if it was in no squad. An order
    /// stays, and its target becomes "nobody".
    fn rename_in_craft(&self, craft: &mut CraftState) {
        // Every component is named here, so that nobody forgets a new one.
        let CraftState {
            body,
            seats,
            systems,
            stats: _,
            attached,
            pilot,
            missile,
            helm,
            route: _,
            travel: _,
            object,
            charts: _,
            tow,
        } = craft;
        let forget = |id: &mut Option<SimId>| *id = id.filter(|id| !self.has(*id));
        if let Some(body) = body
            && body.contact.craft().is_some_and(|id| self.has(id))
        {
            body.contact = Contact::Free;
        }
        for seat in seats.iter_mut().flat_map(|seats| &mut seats.0) {
            forget(&mut seat.occupant);
            forget(&mut seat.lock);
            forget(&mut seat.prey);
        }
        if let Some(systems) = systems {
            forget(&mut systems.felled_by);
        }
        *attached = attached.filter(|to| !self.has(to.parent));
        if let Some(pilot) = pilot {
            pilot.wing = pilot.wing.filter(|wing| !self.has(wing.leader));
            for order in [Some(&mut pilot.order), pilot.planned.as_mut()] {
                if let Some(Order::Attack(target)) = order {
                    self.rename(target);
                }
            }
            if pilot.target.is_some_and(|id| self.has(id)) {
                // The pilot also remembers where the target was and how it flew.
                pilot.target = None;
                pilot.place = CraftPos::ORIGIN;
                (pilot.vel, pilot.accel) = ([0.0; 3], [0.0; 3]);
            }
        }
        if let Some(missile) = missile {
            self.rename(&mut missile.shooter);
            forget(&mut missile.gunner);
            forget(&mut missile.target);
        }
        if let Some(helm) = helm
            && let HelmCourse::Keep { to, .. } = &mut helm.course
        {
            self.rename(to);
        }
        if let Some(object) = object {
            forget(&mut object.near);
        }
        *tow = tow.filter(|tow| !self.has(tow.craft));
    }

    /// Takes the entries out of `list` that are about a hidden entity.
    fn leave_out<T: Clone, const N: usize>(
        &self,
        list: &mut Cow<'_, [T]>,
        about: impl Fn(&T) -> [SimId; N],
    ) {
        let hidden = |entry: &T| about(entry).iter().any(|id| self.has(*id));
        if list.iter().any(hidden) {
            list.to_mut().retain(|entry| !hidden(entry));
        }
    }

    fn rename(&self, id: &mut SimId) {
        if self.has(*id) {
            *id = NOBODY;
        }
    }

    fn rename_number(&self, id: &mut u32) {
        if self.has(SimId(*id)) {
            *id = NOBODY.0;
        }
    }

    fn rename_in_talk(&self, talk: &mut Told) {
        talk.barks.retain(|bark| !self.has(SimId(bark.who.0)));
        for told in &mut talk.conversations {
            let one = [
                &mut told.owner,
                &mut told.pc,
                &mut told.asker,
                &mut told.partner,
                &mut told.speaker,
                &mut told.listener,
                &mut told.asking,
                &mut told.waits_for,
                &mut told.dealt,
                &mut told.listener_now,
                &mut told.pair.0,
                &mut told.pair.1,
            ];
            for who in one
                .into_iter()
                .chain(told.chosen.as_mut().map(|it| &mut it.by))
            {
                self.rename_number(&mut who.0);
            }
            for list in [&mut told.joined, &mut told.lock_turn, &mut told.lock_head] {
                list.retain(|who| !self.has(SimId(who.0)));
            }
        }
        if let Some(picked) = &mut talk.picked {
            self.rename_number(&mut picked.by.0);
        }
    }

    fn rename_in_course(&self, course: &mut Course) {
        course.voices.retain(|voice| !self.has(SimId(voice.object)));
        if let Some(leaving) = &mut course.leaving {
            self.rename_number(&mut leaving.by);
        }
        for run in &mut course.runs {
            self.rename_in_course(run);
        }
    }

    /// The goods without what hidden entities carry, trade and sell.
    fn goods(&self, goods: &Goods) -> Option<Goods> {
        let has = |id: u32| self.has(SimId(id));
        let of_hidden = goods.items.iter().any(|(_, item)| has(item.holder))
            || (goods.trades.iter()).any(|(player, trade)| has(*player) || has(trade.store))
            || goods.empty.iter().any(|id| has(*id));
        of_hidden.then(|| {
            let mut goods = goods.clone();
            goods.items.retain(|(_, item)| !has(item.holder));
            (goods.trades).retain(|(player, trade)| !has(*player) && !has(trade.store));
            goods.empty.retain(|id| !has(*id));
            goods
        })
    }

    /// The progress without the hidden entities' levels and without the texts
    /// that float over them. The XP of a hidden entity's death stays.
    fn progress(&self, progress: &Progress) -> Option<Progress> {
        let has = |id: u32| self.has(SimId(id));
        let of_hidden = progress.careers.keys().any(|id| has(*id))
            || progress.unspent.keys().any(|id| has(*id))
            || progress.companions.keys().any(|id| has(*id))
            || progress.kills.iter().any(|kill| has(kill.dead))
            || progress.feedback.iter().any(|text| has(text.over));
        of_hidden.then(|| {
            let mut progress = progress.clone();
            progress.careers.retain(|id, _| !has(*id));
            progress.unspent.retain(|id, _| !has(*id));
            progress.companions.retain(|id, _| !has(*id));
            for kill in &mut progress.kills {
                self.rename_number(&mut kill.dead);
            }
            progress.feedback.retain(|text| !has(text.over));
            progress
        })
    }
}

/// The tail and the shared parts of a snapshot without some entities
/// (`Snapshot::redacted`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Redacted {
    /// `Parts::tail`, `Parts::crafts` and `Parts::shots`.
    pub tail: Vec<u8>,
    pub crafts: Vec<EntityPart>,
    pub shots: Vec<u8>,
    /// The goods and the progress (`Parts::tail_cold`), where they named one
    /// of the entities. None when they are the snapshot's own.
    goods: Option<Arc<[u8]>>,
    progress: Option<Arc<[u8]>>,
}

impl Redacted {
    /// The same, where each craft that `whole` has with the same bytes is in the memory of
    /// `whole`.
    pub fn sharing(mut self, whole: &Parts) -> Redacted {
        super::share_rows(&mut self.crafts, &whole.crafts);
        self
    }

    /// `Parts::tail_cold` for the player, with the parts of `whole` that named
    /// none of the entities.
    pub fn tail_cold(&self, whole: &Parts) -> [Arc<[u8]>; 7] {
        let mut parts = whole.tail_cold.clone();
        for (at, part) in [(1, &self.goods), (2, &self.progress)] {
            if let Some(part) = part {
                parts[at] = part.clone();
            }
        }
        parts
    }
}

impl Snapshot {
    /// The tail and the shared parts for a player who may not know of the
    /// entities in `hidden` and of the goods of the crafts in `sealed`, or None when there are
    /// none.
    pub fn redacted(&self, hidden: &BTreeSet<SimId>, sealed: &BTreeSet<SimId>) -> Option<Redacted> {
        if hidden.is_empty() && sealed.is_empty() {
            return None;
        }
        let hidden = Hidden(hidden);
        let bytes = |write: &dyn Fn(&mut Writer)| {
            let mut out = Writer::default();
            write(&mut out);
            out.0
        };
        let mut named = Named::without(self, &hidden);
        if !sealed.is_empty() {
            let crafts = named.crafts.to_mut().iter_mut();
            for (_, craft) in crafts.filter(|(id, _)| sealed.contains(id)) {
                craft.hide_goods();
            }
        }
        let digest = self.stash.digest();
        let goods = hidden.goods(&self.goods);
        let progress = hidden.progress(&self.progress);
        Some(Redacted {
            tail: bytes(&|out| self.encode_tail_start(&named, &digest, false, out)),
            crafts: super::craft_rows(&named.crafts),
            shots: bytes(&|out| CraftShot::encode_list(&named.shots, out)),
            goods: goods.map(|goods| bytes(&|out| goods.encode(out)).into()),
            progress: progress.map(|progress| bytes(&|out| progress.encode(out)).into()),
        })
    }
}
