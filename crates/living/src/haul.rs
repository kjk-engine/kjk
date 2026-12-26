//! Boxes on the ground, and those who carry them from one place to another.

use sim_world::math;

use crate::area::{BOX, Haul, Place};
use crate::book::{LEAVES, TAKES};
use crate::plugin::Day;
use crate::state::{Doing, Lies, Load, Lying, NONE, NOTHING, Person};
use crate::tools;
use crate::view::{Order, flat};

/// How far (metres) before its feet a box is lifted and put down
/// (`crate_lift`, `crate_put`).
const AHEAD: f32 = 0.42;
/// A box this near (metres) to where a place's user would lift one is the
/// place's.
const PLACES_OWN: f32 = 0.5;
/// The most boxes and tools that lie about. What the views get of them has
/// room for no more (`MAX_ALL_PEERS_KV_BYTES_PER_MOD`).
pub const MOST: usize = 20;

/// Where a box lies before somebody at `at` who faces `yaw`.
fn before(at: math::Vec3, yaw: f32) -> math::Vec3 {
    let (sin, cos) = math::sin_cos_deg(yaw);
    [at[0] + cos * AHEAD, at[1] + sin * AHEAD, at[2]]
}

/// The box that `place` has to begin with, if it has one.
fn stock(area: &crate::Area, place: &Place) -> Option<Lying> {
    Some(Lying {
        thing: area.thing_number(place.stock.as_ref()?)?,
        at: before(place.at, place.yaw),
        yaw: place.yaw,
        lies: Lies::Put,
        since: 0,
    })
}

impl<'a> Day<'a> {
    /// The box that lies at place `at`.
    fn box_at(&self, at: usize) -> Option<usize> {
        let place = &self.area.places[at];
        self.box_near(before(place.at, place.yaw))
    }

    fn box_near(&self, [x, y, _]: math::Vec3) -> Option<usize> {
        self.boxes.iter().position(|lies| {
            if !self.area.is_box(lies.thing) {
                return false;
            }
            let [dx, dy] = [lies.at[0] - x, lies.at[1] - y];
            dx * dx + dy * dy < PLACES_OWN * PLACES_OWN
        })
    }

    /// The boxes and tools there are before anybody has carried one off.
    pub fn stocked(area: &crate::Area) -> Vec<Lying> {
        (area.places.iter())
            .filter_map(|place| stock(area, place))
            .chain(tools::stocked(area))
            .collect()
    }

    /// The box of a place that has one to begin with, and none now.
    pub fn empty_stock(&self) -> Option<Lying> {
        (self.area.places.iter().enumerate())
            .filter(|&(at, _)| self.box_at(at).is_none() && self.taken_by_nobody(at))
            .find_map(|(_, place)| stock(self.area, place))
    }

    /// Whether `haul` is for boxes like the `thing`.
    fn is_for(&self, haul: &Haul, thing: u8) -> bool {
        let of = haul.thing.as_deref().unwrap_or(BOX);
        self.area.thing_number(of) == Some(thing)
    }

    /// Where people unpack and fill boxes (`Place::makes`), that has happened
    /// to one that lay there for a while, once no player looks.
    pub fn unpacks(&mut self) {
        const EVERY: u64 = 128;
        const TAKES: u64 = 25_000;
        /// How near (metres) a player sees it wherever the player looks, and
        /// how near when it is no farther round (degrees) than this.
        const NEAR: [f32; 2] = [3.0, 25.0];
        const ROUND: f32 = 80.0;
        if !self.tick.is_multiple_of(EVERY) {
            return;
        }
        let seen = |point: math::Vec3| {
            (self.bodies.iter()).any(|body| {
                let (away, yaw) = body.way(point);
                body.leads
                    && (away < NEAR[0]
                        || away < NEAR[1]
                            && body.off(yaw).abs() < ROUND
                            && self.sees_point(body, point))
            })
        };
        let done = (self.area.places.iter().enumerate()).find_map(|(at, place)| {
            let makes = self.area.thing_number(place.makes.as_ref()?)?;
            let which = self.box_at(at)?;
            let lies = &self.boxes[which];
            let due = lies.thing != makes && self.now >= lies.since + TAKES;
            (due && !seen(lies.at)).then_some((which, makes))
        });
        if let Some((which, makes)) = done {
            (self.boxes[which].thing, self.boxes[which].since) = (makes, self.now);
        }
    }

    /// Whether there is something to do at place `at`: where one only
    /// carries things off, there has to be one that lay there long enough, and
    /// somewhere else to bring it.
    pub fn has_work(&self, at: usize) -> bool {
        let hauls: Option<Vec<&Haul>> = (self.area.places[at].does.iter())
            .map(|name| self.area.activities.get(name)?.haul.as_ref())
            .collect();
        let due = |lies: &Lying, haul: &Haul| {
            let lay = self.now.saturating_sub(lies.since);
            lies.since == 0 || lay as f32 >= haul.stays * 1_000.0
        };
        self.has_tool(at)
            && hauls.is_none_or(|hauls| {
                let lies = self.box_at(at).map(|lies| &self.boxes[lies]);
                hauls.is_empty()
                    || lies.is_some_and(|lies| {
                        (hauls.iter()).any(|haul| {
                            self.is_for(haul, lies.thing)
                                && due(lies, haul)
                                && self.bay(&haul.to, at).is_some()
                        })
                    })
            })
    }

    /// The boxes that lie where boxes belong, by their numbers. One that
    /// somebody let fall there is none of them.
    pub fn piled(&self) -> Vec<usize> {
        (self.area.places.iter().enumerate())
            .filter(|(_, place)| place.stock.is_some() || !place.tags.is_empty())
            .filter_map(|(at, _)| self.box_at(at))
            .filter(|&at| self.boxes[at].lies != Lies::Fallen)
            .collect()
    }

    /// An empty place where boxes for `to` are put down, which is not of the
    /// same pile as the place `from`.
    fn bay(&self, to: &String, from: usize) -> Option<usize> {
        let pile = self
            .area
            .places
            .get(from)
            .and_then(|place| place.group.as_ref());
        (self.area.places.iter().enumerate())
            .filter(|(_, place)| place.tags.contains(to))
            .filter(|(_, place)| pile.is_none() || place.group.as_ref() != pile)
            .map(|(at, _)| at)
            .find(|&at| self.box_at(at).is_none() && self.taken_by_nobody(at))
    }

    fn taken_by_nobody(&self, at: usize) -> bool {
        (self.actors.iter()).all(|them| !them.person.keeps_free().map(usize::from).contains(&at))
    }

    /// Where `actor` brings a box from the place it takes, if it is to carry
    /// one from there. Nobody else puts one there until it has.
    pub fn brings_to(&self, actor: usize) -> u16 {
        let from = usize::from(self.actors[actor].person.place);
        (self.activity(actor).and_then(|does| does.haul.as_ref()))
            .and_then(|haul| self.bay(&haul.to, from))
            .map_or(NONE, |to| to as u16)
    }

    /// `actor` lifts the box before it.
    pub fn lift(&mut self, actor: usize, haul: &Haul) {
        let Person {
            place,
            brings,
            load,
            ..
        } = self.actors[actor].person;
        let place = usize::from(place);
        let goes = brings != NONE || self.bay(&haul.to, place).is_some();
        // A box that has nowhere to go stays where it is.
        if load == Load::None && !(goes && self.box_at(place).is_some()) {
            self.person(actor).leaves();
            return self.stand(actor, [0.3, 1.0]);
        }
        let over = self.play(actor, self.book.family(&haul.lift).start);
        let now = self.now;
        let person = self.person(actor);
        person.load = Load::Lifts;
        person.begin(Doing::Lift, now, over.saturating_sub(now));
    }

    /// Whether `actor`'s clip came to the first of the events `names` in
    /// this step.
    pub fn comes(&self, actor: usize, names: &[&str]) -> bool {
        let person = &self.actors[actor].person;
        let when = (self.book.played_by(person.clip)).and_then(|clip| clip.when(names));
        when.is_some_and(|ms| self.now >= person.began + u64::from(ms))
    }

    /// It lifts, and then brings what it has to where it goes.
    pub fn lifting(&mut self, actor: usize) {
        let person = self.actors[actor].person;
        if person.load == Load::Lifts && self.comes(actor, &TAKES) {
            let body = self.body(actor);
            let Some(lies) = self.box_near(before(body.at, body.yaw)) else {
                // Somebody else has it.
                let person = self.person(actor);
                person.load = Load::None;
                person.leaves();
                return self.stand(actor, [0.3, 1.0]);
            };
            let thing = self.boxes.remove(lies).thing;
            let person = self.person(actor);
            (person.load, person.boxed) = (Load::Carries, thing);
        }
        if self.now >= person.until {
            self.carry(actor);
        }
    }

    /// It walks off with its box.
    pub fn carry(&mut self, actor: usize) {
        let Some(haul) = self.hauled(actor).cloned() else {
            return self.put_down(actor);
        };
        // One who already brings it somewhere, and only had to stop, goes on.
        let Person { place, brings, .. } = self.actors[actor].person;
        if place == NONE || place != brings {
            let kept = (brings != NONE && self.box_at(usize::from(brings)).is_none())
                .then_some(usize::from(brings));
            let Some(to) = kept.or_else(|| self.bay(&haul.to, usize::from(place))) else {
                return self.put_down(actor);
            };
            let person = self.person(actor);
            person.last = [place, to as u16];
            person.place = to as u16;
            person.brings = to as u16;
        }
        self.set_out(actor);
    }

    /// How `actor` carries things: as one does at the place it is at, or else
    /// at any where its kind takes them from.
    pub fn hauled(&self, actor: usize) -> Option<&'a Haul> {
        let Person {
            place: here, boxed, ..
        } = self.actors[actor].person;
        let area = self.area;
        (area.places.get(usize::from(here)).into_iter())
            .chain(&area.places)
            .filter(|place| self.suits(actor, place))
            .flat_map(|place| &place.does)
            .filter_map(|name| area.activities.get(name)?.haul.as_ref())
            .find(|haul| boxed == NOTHING || self.is_for(haul, boxed))
    }

    /// It puts its box down where it stands.
    pub fn put_down(&mut self, actor: usize) {
        let put = (self.hauled(actor)).and_then(|haul| self.book.family(&haul.put).start);
        let over = self.play(actor, put);
        let now = self.now;
        let person = self.person(actor);
        person.load = Load::Puts;
        person.begin(Doing::Leave, now, over.saturating_sub(now));
    }

    /// The box it puts down stands on the ground from the moment its hands
    /// let go.
    pub fn putting(&mut self, actor: usize) {
        if self.actors[actor].person.load == Load::Puts && self.comes(actor, &LEAVES) {
            let there = usize::from(self.actors[actor].person.place);
            self.lay(actor, Lies::Put);
            // One that stands in people's way is lifted again.
            let there = there < self.area.places.len() && self.box_at(there).is_some();
            self.person(actor).load = match there {
                true => Load::None,
                false => Load::Dropped,
            };
        }
    }

    /// What it carries lies before it now.
    fn lay(&mut self, actor: usize, lies: Lies) {
        let thing = std::mem::replace(&mut self.person(actor).boxed, NOTHING);
        let body = self.body(actor);
        self.boxes.push(Lying {
            thing,
            at: before(body.at_floor(), body.yaw),
            yaw: body.yaw,
            lies,
            since: self.now,
        });
    }

    /// Its hands let go of what they had, wherever it is.
    pub fn drops(&mut self, actor: usize) {
        let load = self.actors[actor].person.load;
        if matches!(load, Load::Carries | Load::Puts) {
            self.lay(actor, Lies::Fallen);
            self.person(actor).load = Load::Dropped;
        } else if load == Load::Lifts {
            self.person(actor).load = Load::None;
        }
    }

    /// What was dropped is heard when it meets the ground.
    pub fn lands(&mut self) {
        let step = (self.dt * 1000.0) as u64;
        let sound = (self.area.sounds.get("drop")).and_then(|sounds| sounds.first());
        let landed = (self.boxes.iter()).find(|lies| {
            let falls = (self.area.thing(lies.thing)).and_then(|(_, thing)| thing.falls_for());
            let lands = falls.map(|falls| lies.since + (falls * 1000.0) as u64);
            lies.lies == Lies::Fallen
                && lands.is_some_and(|lands| (lands..lands + step).contains(&self.now))
        });
        let Some((sound, lies)) = sound.zip(landed) else {
            return;
        };
        let away = |actor: &usize| self.body(*actor).way(lies.at).0;
        let nearest = (0..self.actors.len()).min_by(|a, b| away(a).total_cmp(&away(b)));
        if let Some(actor) = nearest {
            self.order(actor, Order::sound(sound));
        }
    }

    /// Whether `actor` goes back for the box it dropped: it steps up to it
    /// and lifts it again. It leaves it there while somebody it keeps away
    /// from is near it.
    pub fn fetches(&mut self, actor: usize) -> bool {
        const NEARBY: f32 = 12.0;
        const TRIES: u8 = 3;
        let body = self.body(actor).clone();
        // Those of the piles are not what it dropped.
        let piles = self.piled();
        let nearest = (self.boxes.iter().enumerate())
            .filter(|(at, lies)| self.area.is_box(lies.thing) && !piles.contains(at))
            .map(|(_, lies)| (lies, body.way(lies.at)))
            .filter(|(_, (away, _))| *away < NEARBY && self.actors[actor].person.tries < TRIES)
            .min_by(|a, b| a.1.0.total_cmp(&b.1.0));
        if nearest.is_some_and(|(lies, _)| self.worries(actor, lies.at)) {
            return false;
        }
        let Some((lies, (away, yaw))) = nearest else {
            let person = self.person(actor);
            person.load = Load::None;
            person.brings = NONE;
            person.tries = 0;
            return false;
        };
        let (sin, cos) = math::sin_cos_deg(yaw);
        let to = [
            lies.at[0] - cos * AHEAD,
            lies.at[1] - sin * AHEAD,
            lies.at[2],
        ];
        let now = self.now;
        let person = self.person(actor);
        person.yaw = yaw;
        person.begin(Doing::Walk, now, 6_000 + (away * 1_500.0) as u64);
        self.heads_for(actor, to);
        true
    }

    /// Whether `actor` is on the way to a box it dropped.
    pub fn goes_to_box(&self, actor: usize) -> bool {
        let Person { load, to, .. } = self.actors[actor].person;
        load == Load::Dropped
            && (self.boxes.iter())
                .any(|lies| flat(lies.at[0] - to[0], lies.at[1] - to[1]) < 2.0 * AHEAD)
    }

    /// Whether a box lies before `actor`, where it lifts one.
    pub fn box_ahead(&self, actor: usize) -> bool {
        let body = self.body(actor);
        self.box_near(before(body.at_floor(), body.yaw)).is_some()
    }

    /// It has come to the box it dropped.
    pub fn lifts_again(&mut self, actor: usize) {
        match self.hauled(actor).cloned() {
            Some(haul) => self.lift(actor, &haul),
            None => self.stand(actor, [0.3, 1.0]),
        }
    }
}
