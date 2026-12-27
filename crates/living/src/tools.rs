//! Tools that stand at a place, such as a broom in its bucket: whoever works
//! there takes the tool, keeps it in the hand while somebody bumps into them
//! or speaks to them, and puts it back. Who runs drops it. Other things are
//! taken along: food from a counter to a seat, and the empty bowl back.

use sim_world::math;

use crate::area::{Activity, Place, Served, Takes, Thing, Tool};
use crate::book::{LEAVES, TAKES};
use crate::plugin::Day;
use crate::state::{Lies, Load, Lying, NONE, NOTHING, QUEUE};
use crate::view::{Order, Who, flat};

/// A tool this near (metres) to where a place's stands is the place's.
const OWN: f32 = 0.3;

/// Where the tool of `place` stands.
fn stands(area: &crate::Area, place: &Place, tool: &Tool) -> Option<Lying> {
    let (sin, cos) = math::sin_cos_deg(place.yaw);
    let [ahead, left, up] = tool.at;
    let [x, y, z] = place.at;
    Some(Lying {
        thing: area.thing_number(&tool.thing)?,
        at: [
            x + ahead * cos - left * sin,
            y + ahead * sin + left * cos,
            z + up,
        ],
        yaw: place.yaw + tool.yaw,
        lies: Lies::Stands,
        since: 0,
    })
}

fn tool_of<'a>(area: &'a crate::Area, place: &Place) -> Option<&'a Tool> {
    (place.does.iter()).find_map(|does| area.activities.get(does)?.tool.as_ref())
}

/// The tools of all of the area's places, each where it stands.
pub fn stocked(area: &crate::Area) -> impl Iterator<Item = Lying> + '_ {
    (area.places.iter()).filter_map(|place| stands(area, place, tool_of(area, place)?))
}

impl<'a> Day<'a> {
    /// What `actor` goes about with: a box before the belly, or a thing in
    /// one hand.
    pub fn carried(&self, actor: usize) -> Option<&'a Thing> {
        let person = &self.actors[actor].person;
        let thing = match person.load {
            Load::Carries => person.boxed,
            _ => person.keeps,
        };
        self.area.thing(thing).map(|(_, thing)| thing)
    }

    /// What `actor` plays over its walk, and when it stands, for what it has
    /// with it.
    pub fn carries_as(&self, actor: usize) -> Option<&'a crate::book::Entry> {
        let family = match self.actors[actor].person.load {
            Load::Carries => &self.hauled(actor)?.carry,
            _ => self.carried(actor)?.walk.as_ref()?,
        };
        self.book.family(family).goes_on
    }

    /// Whether `actor` has something in the hand that it goes about with and
    /// that is spilt when somebody runs into it.
    pub fn has_food(&self, actor: usize) -> bool {
        self.actors[actor].person.load == Load::None && self.carries_as(actor).is_some()
    }

    /// Where the tool of the place `at` belongs, if the place has one.
    fn home(&self, at: usize) -> Option<Lying> {
        let place = self.area.places.get(at)?;
        stands(self.area, place, tool_of(self.area, place)?)
    }

    fn standing(&self, home: &Lying) -> Option<usize> {
        self.boxes.iter().position(|lies| {
            let apart = |axis: usize| (lies.at[axis] - home.at[axis]).abs();
            let stands = lies.lies == Lies::Stands && lies.thing == home.thing;
            stands && apart(0).max(apart(1)) < OWN
        })
    }

    /// Whether what the place `at` is for can be done: its tool is there.
    pub fn has_tool(&self, at: usize) -> bool {
        (self.home(at)).is_none_or(|home| self.standing(&home).is_some())
    }

    /// `actor` has the tool of its place in the hand from now on.
    pub fn takes_tool(&mut self, actor: usize) {
        let home = self.home(self.actors[actor].person.place.into());
        if let Some(home) = home
            && let Some(at) = self.standing(&home)
        {
            self.boxes.remove(at);
            self.person(actor).keeps = home.thing;
        }
    }

    /// While `actor` works with a tool: its clips say when the hand closes
    /// round it, and when it lets go.
    pub fn handles(&mut self, actor: usize) {
        let person = self.actors[actor].person;
        let Some(home) = self.home(person.place.into()) else {
            return self.hands_out(actor);
        };
        // Something may have broken the first clip off before the hand
        // closed: in the loop it has the tool.
        let on = (self.book.played_by(person.clip)).is_some_and(|clip| {
            clip.loops
                && clip
                    .holds
                    .iter()
                    .any(|hold| self.is_a(home.thing, &hold.thing))
        });
        if person.keeps == NOTHING && (on || self.comes(actor, &TAKES)) {
            self.takes_tool(actor);
        } else if person.keeps == home.thing && self.comes(actor, &LEAVES) {
            self.boxes.push(home);
            self.person(actor).keeps = NOTHING;
        }
    }

    /// Whether the thing of number `thing` is called `name`.
    fn is_a(&self, thing: u8, name: &str) -> bool {
        self.area.thing_number(name) == Some(thing)
    }

    /// The place that the tool in `actor`'s hand belongs to: the nearest one
    /// that has none and that nobody else goes to.
    pub fn brings_back(&self, actor: usize) -> Option<usize> {
        let keeps = self.actors[actor].person.keeps;
        let body = self.body(actor);
        (0..self.area.places.len())
            .filter(|_| keeps != NOTHING)
            .filter_map(|at| Some((at, self.home(at)?)))
            .filter(|(_, home)| home.thing == keeps && self.standing(home).is_none())
            .filter(|&(at, _)| self.is_left_to(actor, at))
            .min_by(|(_, a), (_, b)| body.way(a.at).0.total_cmp(&body.way(b.at).0))
            .map(|(at, _)| at)
    }

    /// Whether `actor` can do `does` at `place` as far as things go: it has
    /// with it what one brings there, and has somewhere to go with what one
    /// takes away from there.
    pub fn is_ready_for(&self, actor: usize, place: &Place, does: &Activity) -> bool {
        let keeps = self.actors[actor].person.keeps;
        let has = |thing: &String| self.area.thing_number(thing) == Some(keeps);
        let goes = |takes: &Takes| {
            matches!(self.body(actor).who, Who::Resident(_))
                && !self.places_for(actor, place.at, &takes.to).is_empty()
        };
        does.brought.as_ref().is_none_or(has) && does.takes.as_ref().is_none_or(goes)
    }

    /// The free places near `from` where one does one of `to`, and which of
    /// the place's activities that is, the nearest one first.
    fn places_for(&self, actor: usize, from: math::Vec3, to: &[String]) -> Vec<(usize, usize)> {
        /// How far (metres) one goes with it.
        const FAR: f32 = 16.0;
        let away = |at: usize| {
            let place = &self.area.places[at];
            flat(place.at[0] - from[0], place.at[1] - from[1])
        };
        let mut places: Vec<(usize, usize)> = (self.area.places.iter().enumerate())
            .filter_map(|(at, place)| {
                let does = place.does.iter().position(|does| to.contains(does))?;
                (away(at) < FAR && self.is_empty(actor, at) && !self.worries(actor, place.at))
                    .then_some((at, does))
            })
            .collect();
        places.sort_by(|a, b| away(a.0).total_cmp(&away(b.0)));
        places
    }

    /// `actor` goes away with what it came for.
    pub fn takes_away(&mut self, actor: usize, takes: &Takes) {
        let person = self.actors[actor].person;
        if person.keeps == NOTHING {
            self.person(actor).leaves();
            return self.stand(actor, [0.5, 1.5]);
        }
        let seat = (self
            .places_for(actor, self.body(actor).at, &takes.to)
            .into_iter())
        .find(|&(at, _)| self.way_open(actor, self.area.places[at].begins()));
        let Some((at, does)) = seat else {
            return self.gives_back(actor, takes);
        };
        let person = self.person(actor);
        person.leaves();
        (person.place, person.does) = (at as u16, does as u8);
        self.set_out(actor);
    }

    /// `actor`, who is at the place it has its thing from, puts it back.
    pub fn gives_back(&mut self, actor: usize, takes: &Takes) {
        self.leaves_with(actor, self.book.family(&takes.back).start);
    }

    /// Whether `actor` has something in the hand that belongs elsewhere, and
    /// goes there.
    pub fn goes_to_give_back(&mut self, actor: usize) -> bool {
        let Some(home) = self.brings_back(actor) else {
            return false;
        };
        let takes = |does: &String| {
            (self.area.activities.get(does)).is_some_and(|does| does.takes.is_some())
        };
        let does = self.area.places[home].does.iter().position(takes);
        let person = self.person(actor);
        (person.place, person.does) = (home as u16, does.unwrap_or(0) as u8);
        self.set_out(actor);
        true
    }

    /// Where on the counter beside `actor` what it has in the hand stands and
    /// stays (`Tool::stays`).
    pub fn stays_here(&self, actor: usize) -> Option<Lying> {
        /// How far (metres) one reaches.
        const REACHES: f32 = 0.5;
        let home = (self.brings_back(actor)).filter(|&at| {
            let place = &self.area.places[at];
            let tool = tool_of(self.area, place);
            tool.is_some_and(|tool| tool.stays) && self.body(actor).way(place.at).0 < REACHES
        });
        self.home(home?)
    }

    /// `actor` lets go of something that stands on a counter and stays there,
    /// when it is at the counter.
    pub fn leaves_there(&mut self, actor: usize) {
        if let Some(home) = self.stays_here(actor) {
            self.boxes.push(home);
            self.person(actor).keeps = NOTHING;
        }
    }

    /// The hand opens, and what it kept falls.
    pub fn lets_go(&mut self, actor: usize) {
        self.leaves_there(actor);
        let thing = std::mem::replace(&mut self.person(actor).keeps, NOTHING);
        if thing == NOTHING {
            return;
        }
        // Without its food it has nothing to do on the seat.
        if self
            .activity(actor)
            .is_some_and(|does| does.brought.is_some())
        {
            self.person(actor).leaves();
        }
        let body = self.body(actor);
        let (sin, cos) = math::sin_cos_deg(body.yaw);
        let [x, y, z] = body.at_floor();
        let falls = (self.area.thing(thing)).is_some_and(|(_, thing)| thing.falls.is_some());
        // A bowl falls before the feet, and a broom topples beside the right
        // one.
        let [ahead, left] = if falls { [0.35, 0.08] } else { [0.25, -0.4] };
        let at = [
            x + ahead * cos - left * sin,
            y + ahead * sin + left * cos,
            z,
        ];
        let yaw = body.yaw + 70.0 * self.roll(actor, 151) - 35.0;
        self.boxes.push(Lying {
            thing,
            at,
            yaw,
            lies: Lies::Fallen,
            since: self.now,
        });
        let sounds = (self.area.sounds.get("drop")).filter(|_| !falls);
        if let Some(sound) = sounds.and_then(|sounds| sounds.first()) {
            self.order(actor, Order::sound(sound));
        }
    }

    /// Where something stood that `actor`'s guests had from it, and is not
    /// there any more, and how it serves them.
    fn guests_lack(&self, actor: usize) -> Option<(Lying, &Served)> {
        let person = &self.actors[actor].person;
        let own = self.area.places.get(usize::from(person.place))?;
        let works = own.does.get(usize::from(person.does))?;
        let guests = (self.area.places.iter().enumerate())
            .filter(|(_, place)| own.group.is_some() && place.group == own.group);
        guests
            .flat_map(|(at, place)| place.does.iter().map(move |does| (at, does)))
            .find_map(|(at, does)| {
                let served = self.area.activities.get(does)?.served.as_ref()?;
                let lacks = |home: &Lying| served.by == *works && self.standing(home).is_none();
                Some((self.home(at).filter(lacks)?, served))
            })
    }

    /// `actor` puts another bowl before its guests when somebody has dropped
    /// theirs. Whether it begins to.
    pub fn sets_anew(&mut self, actor: usize) -> bool {
        let Some((home, served)) = self.guests_lack(actor) else {
            return false;
        };
        let dropped = |lies: &Lying| lies.lies == Lies::Fallen && lies.thing == home.thing;
        let has = |keeps: u8| keeps == home.thing;
        if !self.has_room_for_more()
            || !self.boxes.iter().any(dropped)
            || (self.actors.iter()).any(|them| has(them.person.keeps))
        {
            return false;
        }
        let anew = served.anew.as_ref().map(|name| self.book.family(name));
        let Some(clip) = anew.and_then(|family| family.parts().next()) else {
            return false;
        };
        let over = self.play(actor, Some(clip));
        self.person(actor).turn = over;
        true
    }

    /// Whether there can be one thing more, on the ground or in hands
    /// (`haul::MOST`).
    fn has_room_for_more(&self) -> bool {
        let in_hands = (self.actors.iter())
            .flat_map(|them| [them.person.keeps, them.person.boxed])
            .filter(|thing| *thing != NOTHING);
        self.boxes.len() + in_hands.count() < crate::haul::MOST
    }

    /// While `actor` does that: its clip says when it has the bowl in the
    /// hand, and when the bowl stands on the counter.
    fn hands_out(&mut self, actor: usize) {
        let Some((home, served)) = self.guests_lack(actor) else {
            return;
        };
        let person = self.actors[actor].person;
        let anew = served.anew.as_ref().map(|name| self.book.family(name));
        let sets = |clip: &crate::book::Entry| clip.animation == person.clip;
        if !anew.is_some_and(|family| family.parts().any(sets)) {
            return;
        }
        let there = self.comes(actor, &LEAVES);
        if person.keeps == home.thing && there {
            self.boxes.push(home);
            self.person(actor).keeps = NOTHING;
        } else if person.keeps == NOTHING
            && !there
            && self.comes(actor, &TAKES)
            && self.has_room_for_more()
        {
            self.person(actor).keeps = home.thing;
        }
    }

    /// Whoever would serve a guest at the place `at` for what one does there,
    /// as `Served` names them.
    fn server(&self, at: usize, does: &str) -> Option<(usize, &Served)> {
        let served = self.area.activities.get(does)?.served.as_ref()?;
        let group = self.area.places[at].group.as_deref()?;
        let who = self.members(group).find(|&who| {
            let person = &self.actors[who].person;
            let place = self.area.places.get(usize::from(person.place));
            (place.and_then(|place| place.does.get(usize::from(person.does))))
                .is_some_and(|does| *does == served.by)
        })?;
        Some((who, served))
    }

    /// Whether somebody is there who serves the guests of the place `at`, if
    /// it is one where guests are served.
    pub fn has_server(&self, at: usize) -> bool {
        let place = &self.area.places[at];
        let served = |does: &&String| {
            (self.area.activities.get(*does)).is_some_and(|does| does.served.is_some())
        };
        place
            .does
            .iter()
            .filter(served)
            .all(|does| self.server(at, does).is_some())
    }

    /// `actor` has come to a counter: it asks for what it wants, and is
    /// served while it begins with the first of its clips. Whether it does.
    pub fn asks(&mut self, actor: usize, begins: Option<u16>) -> bool {
        /// How long (s) it asks, and how long (ms) before the end of that the
        /// other turns to it.
        const ASKS_S: [f32; 2] = [2.6, 3.8];
        const HEARS: u64 = 500;
        let person = self.actors[actor].person;
        let at = usize::from(person.place);
        let does =
            (self.area.places.get(at)).and_then(|place| place.does.get(usize::from(person.does)));
        let Some((server, served)) = does.and_then(|does| self.server(at, does)) else {
            return false;
        };
        let clip = |name: &str| {
            let family = self.book.family(name);
            family.goes_on.or(family.start)
        };
        let (Some(asks), Some(with), Some(begins)) =
            (clip(&served.asks), clip(&served.with), begins)
        else {
            return false;
        };
        let answered = self.now + self.some_ms(actor, 33, ASKS_S);
        self.play(actor, Some(asks));
        self.voice(actor, "talk");
        let person = self.person(actor);
        (person.turn, person.queue) = (answered, [NONE; QUEUE]);
        person.queue[0] = begins;
        let busy =
            !(self.book.played_by(self.actors[server].person.clip)).is_some_and(|clip| clip.loops);
        let person = self.person(server);
        let hears = answered - HEARS;
        person.turn = if busy { person.turn.max(hears) } else { hears };
        person.queue = [NONE; QUEUE];
        person.queue[0] = with.animation;
        true
    }

    /// `actor` has just begun something at its place: whoever works there and
    /// has a greeting (`Activity::greets`) looks up from the work once the
    /// round of its loop is over.
    pub fn is_greeted(&mut self, actor: usize) {
        /// How long (s) it takes to notice them.
        const NOTICES_S: [f32; 2] = [0.4, 1.8];
        let greets = self.group(actor).and_then(|group| {
            self.members(group)
                .filter(|who| *who != actor)
                .find_map(|who| {
                    let clip = self.book.get(self.activity(who)?.greets.as_ref()?)?;
                    Some((who, clip.animation))
                })
        });
        let notices = self.now + self.some_ms(actor, 45, NOTICES_S);
        let Some((who, greets)) = greets else {
            return;
        };
        let person = self.actors[who].person;
        let Some(work) = self.book.played_by(person.clip).filter(|clip| clip.loops) else {
            return;
        };
        if person.queue[0] == NONE {
            let round = u64::from(work.ms.max(1));
            let turn = person.began + (notices - person.began).div_ceil(round) * round;
            let person = self.person(who);
            (person.turn, person.queue[0]) = (turn, greets);
        }
    }

    /// A place where a tool like `thing` stood and none does, when there are
    /// more of those than people who bring one back.
    fn empty_home(&self, thing: u8) -> Option<Lying> {
        let keepers: Vec<usize> = (0..self.actors.len())
            .filter(|&actor| self.actors[actor].person.keeps == thing)
            .collect();
        let brought: Vec<usize> = (keepers.iter())
            .filter_map(|&actor| self.brings_back(actor))
            .collect();
        let empty: Vec<(usize, Lying)> = (0..self.area.places.len())
            .filter_map(|at| Some((at, self.home(at)?)))
            .filter(|(_, home)| home.thing == thing && self.standing(home).is_none())
            .collect();
        (empty.iter())
            .find(|(at, _)| empty.len() > keepers.len() && !brought.contains(at))
            .map(|(_, home)| *home)
    }

    /// Boxes and tools that were dropped are where they belong again after a
    /// while, once no player is near enough to see how. One that has been
    /// replaced is cleared away.
    pub fn tidies(&mut self) {
        const EVERY: u64 = 256;
        /// How near (metres) a player sees it, and how long (ms) whoever
        /// dropped it has to come back for it.
        const NEAR: f32 = 18.0;
        const WAITS: u64 = 60_000;
        if !self.tick.is_multiple_of(EVERY) {
            return;
        }
        let seen =
            |at: [f32; 3]| (self.bodies.iter()).any(|body| body.party && body.way(at).0 < NEAR);
        let piled = self.piled();
        let tidied = (self.boxes.iter().enumerate())
            .filter(|(at, lies)| {
                lies.lies != Lies::Stands
                    && !piled.contains(at)
                    && self.now >= lies.since + WAITS
                    && !seen(lies.at)
            })
            .find_map(|(at, lies)| {
                let is_box = self.area.is_box(lies.thing);
                let home = match is_box {
                    true => self.empty_stock(),
                    false => self.empty_home(lies.thing),
                };
                let kept = home.as_ref().map_or(is_box, |home| seen(home.at));
                (!kept).then_some((at, home))
            });
        match tidied {
            Some((at, Some(home))) => self.boxes[at] = home,
            Some((at, None)) => drop(self.boxes.remove(at)),
            None => (),
        }
    }
}
