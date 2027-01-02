//! Lets the ships of a universe leave for the other universes of the server, and takes in
//! those that come.
//!
//! One ship after the other leaves or comes, in these steps:
//!
//! 1. The worker takes a ship on its way (`UniverseView::departing`) out of the universe, and
//!    the [`Ferry`] writes it to the disk with the keys of its players. These stay connected.
//! 2. The host of the other universe sees the ship. It keeps a seat for each player
//!    (`Server::reserve`), the worker puts the ship into the universe, and the ferry writes
//!    the answer.
//! 3. The first host sees the answer and sends the players to the other server
//!    (`Server::send_player_away`). If the other universe turned the ship down, it comes back
//!    to its players.
//!
//! The inside of a ship can be areas of the game, and the other server can lack them, for example
//! because it has other mods. So the first host asks for them as soon as the ship charges its
//! drive ([`UniverseHost::ask_for_areas`]). The other host loads them and says so. When it does not
//! have one of them, the journey ends before the ship leaves ([`Passage::NoArea`]).
//!
//! From the moment when a ship leaves or comes until this is on the disk, the universe is not
//! copied for the database, and no other ship leaves or comes. When the universe has a database,
//! the other host sees a ship only after the next save of the universe that it left
//! ([`crate::handoff::Handoffs::hold_ship`]). So this save is made soon.
//!
//! The database also remembers the players who left ([`Gone`]). A player whose old server ended
//! before it could tell them where to go connects to it again, and the next process tells them.

use std::collections::btree_map::Entry;
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::net::SocketAddr;
use std::sync::Arc;
use std::time::{Duration, Instant};

use net::NetTime;
use net::session::SeatKey;
use net::session::server::{FOR_GOOD, RECONNECT_US, SENT_AWAY_US, Server};
use sim::handoff::{Arrival, Handoff, HandoffId, HandoffMarks, HandoffRefused};
use sim::{BoundAreas, CellFrame, Seat, SimId};

use super::{HostEvent, InsideLevel, Landed, State, UniverseHost};
use crate::ferry::{Ferry, News, areas_in};
use crate::handoff::{Crew, HasArea, Modules, Said};
use crate::stepper::{ForInside, NoArea, Sail, Sailed};
use crate::storage::{Gone, Reason};

/// A ship that could not come is tried again for so long. Then it is turned down.
const PATIENCE_US: u64 = 10_000_000;
/// The time between two tries.
const TRIES_EVERY_US: u64 = 100_000;
/// A host remembers for so many players that they left for another universe. When there are more,
/// it forgets those whom it told first. The list is in every commit, so it cannot grow for ever.
const MOST_AWAY: usize = 1_024;
/// A ship that could not leave, or that came back, stays for so long at least.
const RESTS_US: u64 = 5_000_000;
/// A ship waits in its jump for so long until the other server has loaded the areas inside of it.
/// Then it leaves nevertheless, and the other server decides.
const AREAS_WITHIN_US: u64 = 10_000_000;
/// When the caller needs the universe, the host waits for the disk for so long.
const SETTLES_WITHIN: Duration = Duration::from_secs(5);

/// What happened to a ship on its way between two universes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Passage {
    /// It left for the universe `to` with these players.
    Left { to: u16, seats: Vec<Seat> },
    /// It came from the universe `from`, and its players have these seats now.
    Arrived { from: u16, seats: Vec<Seat> },
    /// The universe `to` took it, and its players were sent there.
    Taken { to: u16 },
    /// It came from the universe `from` and was turned down.
    TurnedDown { from: u16, why: HandoffRefused },
    /// It is back, because the other universe did not take it or because it could not be
    /// stored.
    Returned,
    /// It waits, because nobody knows the address of the universe `to`. This is said again each
    /// time when the ship tries to leave.
    NoAddress { to: u16 },
    /// It could not leave for the universe `to` for too long, so its journey ends here.
    GaveUp { to: u16 },
    /// It did not leave, because the other universe cannot take the area inside of it.
    NoArea(NoArea),
}

/// A ship that wants to come into the universe.
struct Coming {
    handoff: Arc<Handoff>,
    crew: Crew,
    /// It comes back to the universe that it had left. Then it is never turned down.
    is_back: bool,
    /// It is on the disk, so the answer has to be written there too.
    is_stored: bool,
    /// When the host heard of it, and when it tries next.
    since: NetTime,
    next: NetTime,
    /// The seats that have a character, as far as the host was told.
    seated: BTreeSet<Seat>,
}

/// What is not on the disk yet.
enum Unsettled {
    /// The worker lets this ship leave.
    Leaving,
    /// The worker brings this ship in, or turns it down for this reason.
    Coming(Box<Coming>, Option<HandoffRefused>),
    /// The ferry writes it.
    Writing,
}

/// A player who left with a ship.
struct Away {
    seat: Seat,
    to: u16,
    knows: Knows,
}

/// What such a player knows.
enum Knows {
    /// The other universe has not taken the ship yet, so the player waits here.
    Nothing,
    /// The player belongs to the other server, but nobody knows its address yet.
    NoAddress,
    /// The player was sent to the other server at this time, and is sent there again.
    Everything(NetTime),
}

/// How long a ship has tried to leave.
struct Tries {
    since: NetTime,
    /// The ship is on its way to the other universe, and can still come back.
    left: Option<HandoffId>,
}

/// The ships that leave a universe and come to it.
pub(super) struct Harbour {
    ferry: Ferry,
    /// Where the players of each other universe connect. A universe that does not run is not in
    /// it.
    addresses: BTreeMap<u16, SocketAddr>,
    /// Where they connect as soon as it runs.
    homes: BTreeMap<u16, SocketAddr>,
    away: BTreeMap<SeatKey, Away>,
    /// The players belong to their characters ([`UniverseHost::keeping_seats`]). So a player who
    /// joins here again is sent to their character also after a long time.
    keeps: bool,
    /// The seats that are kept for good for this reason ([`Harbour::keep_guests`]).
    guests: BTreeSet<Seat>,
    unsettled: Option<Unsettled>,
    coming: VecDeque<Coming>,
    /// The ships that may not leave before this time.
    rests: BTreeMap<SimId, NetTime>,
    tries: BTreeMap<SimId, Tries>,
    /// The ships with areas inside that are bound for other universes.
    bound: Vec<BoundAreas>,
    /// The areas that the other universes were asked about, and what they said.
    asks: BTreeMap<u16, Modules>,
    said: BTreeMap<u16, Said>,
    /// What the other universes ask, and the last answer to each.
    asked: BTreeMap<u16, Modules>,
    answers: BTreeMap<u16, Said>,
    /// The areas inside of ships that left and can still come back.
    out: BTreeMap<HandoffId, Modules>,
    /// The caller needs the universe, so nothing new begins.
    is_closed: bool,
}

impl Harbour {
    /// Whether the area `module` is inside of a ship that left and can still come back. The
    /// universe must not get the area a second time then.
    pub fn is_out(&self, module: &str) -> bool {
        let mut out = self.out.values().flatten();
        out.any(|own| own.eq_ignore_ascii_case(module))
    }

    /// The first of the areas inside of the ship that the other universe cannot take.
    fn refused_area(&self, ship: &BoundAreas) -> Option<NoArea> {
        let said = self.said.get(&ship.to)?;
        let (module, has) = (said.iter())
            .find(|(module, has)| **has != HasArea::Ready && ship.modules.contains(*module))?;
        Some(NoArea {
            to: ship.to,
            module: module.clone(),
            is_taken: *has == HasArea::Taken,
            crew: ship.crew.iter().copied().collect(),
        })
    }

    /// Whether the other universe has loaded all areas inside of the ships that go with `lead`.
    fn are_areas_ready(&self, lead: SimId) -> bool {
        let is_ready = |ship: &BoundAreas| {
            let said = self.said.get(&ship.to);
            let has = |module| said.and_then(|said| said.get(module));
            let mut modules = ship.modules.iter();
            modules.all(|module| has(module) == Some(&HasArea::Ready))
        };
        let mut with = self.bound.iter().filter(|ship| ship.lead == lead);
        with.all(is_ready)
    }

    /// The database has a save of the universe, which remembers `marks` of its handoffs.
    pub fn saved(&self, marks: HandoffMarks) {
        self.ferry.saved(marks);
    }

    /// The players who left with a ship, for the database.
    pub fn gone(&self) -> Vec<Gone> {
        let away = self.away.iter();
        away.map(|(key, away)| Gone {
            seat: away.seat,
            key: *key,
            to: away.to,
        })
        .collect()
    }

    /// Sends the players who belong to another server there, as soon as its address is known.
    /// Those whose ship can still come back keep their seats, also when they are not here and when
    /// they leave now. Otherwise somebody else could have the seat when the character comes back.
    fn tell_away(&mut self, now: NetTime, server: &mut Server) {
        if !self.keeps {
            let is_over = |told: NetTime| told.plus(SENT_AWAY_US) < now;
            (self.away)
                .retain(|_, away| !matches!(away.knows, Knows::Everything(told) if is_over(told)));
        }
        while self.away.len() > MOST_AWAY {
            let told = self.away.iter().filter_map(|(key, away)| match away.knows {
                Knows::Everything(told) => Some((told, *key)),
                Knows::Nothing | Knows::NoAddress => None,
            });
            let Some((_, first)) = told.min() else {
                break;
            };
            self.away.remove(&first);
        }
        for (key, away) in &mut self.away {
            match away.knows {
                Knows::Nothing => {
                    server.reserve(away.seat, *key, now.plus(RECONNECT_US));
                    continue;
                }
                Knows::NoAddress => {}
                Knows::Everything(_) => continue,
            }
            let to = self.addresses.get(&away.to);
            if let Some(to) = to.or_else(|| self.homes.get(&away.to)) {
                let until = match self.keeps {
                    true => FOR_GOOD,
                    false => now.plus(SENT_AWAY_US),
                };
                server.send_player_away_until(now, *key, *to, until);
                away.knows = Knows::Everything(now);
            }
        }
        self.keep_for_good(server);
    }

    /// From now on the seats of the `guests` are kept for good (`Server::keep_for_good`), and those
    /// of everybody whose ship can still come back.
    pub(super) fn keep_guests(&mut self, guests: BTreeSet<Seat>, server: &mut Server) {
        self.guests = guests;
        self.keep_for_good(server);
    }

    fn keep_for_good(&self, server: &mut Server) {
        let waiting = self.away.values();
        let waiting = waiting.filter(|away| matches!(away.knows, Knows::Nothing));
        let guests = self.guests.iter().copied();
        server.keep_for_good(guests.chain(waiting.map(|away| away.seat)).collect());
    }
}

impl UniverseHost {
    /// From now on ships leave for the other universes of the server and come from them. The
    /// players of the universe `nth` connect to `addresses[&nth]`. A ship to a universe
    /// without an address stays on its way until it gives up ([`Passage::GaveUp`]).
    ///
    /// The universe has to know which places the others have (`Universe::set_elsewhere`).
    /// This is for a server without a player of its own, because such a player cannot go to
    /// another server.
    pub fn sail_with(&mut self, ferry: Ferry, addresses: BTreeMap<u16, SocketAddr>) {
        self.harbour = Some(Harbour {
            bound: Vec::new(),
            asks: BTreeMap::new(),
            said: BTreeMap::new(),
            asked: BTreeMap::new(),
            answers: BTreeMap::new(),
            out: ferry.areas_out().clone(),
            ferry,
            addresses,
            homes: BTreeMap::new(),
            away: BTreeMap::new(),
            keeps: self.keeps_seats,
            guests: BTreeSet::new(),
            unsettled: None,
            coming: VecDeque::new(),
            rests: BTreeMap::new(),
            tries: BTreeMap::new(),
            is_closed: false,
        });
    }

    /// Where the players of the other universes connect now.
    pub fn set_addresses(&mut self, addresses: BTreeMap<u16, SocketAddr>) {
        if let Some(harbour) = &mut self.harbour {
            harbour.addresses = addresses;
        }
    }

    /// Where the players of the other universes connect as soon as these run. A player who went
    /// to one of them is sent to this address when it does not run now.
    pub fn set_homes(&mut self, homes: BTreeMap<u16, SocketAddr>) {
        if let Some(harbour) = &mut self.harbour {
            harbour.homes = homes;
        }
    }

    /// The players `gone` had left with a ship when the universe was saved the last time. Those
    /// who have a seat in the server now have come back since.
    pub fn remember_gone(&mut self, now: NetTime, server: &mut Server, gone: &[Gone]) {
        let Some(harbour) = &mut self.harbour else {
            return;
        };
        let here: BTreeSet<SeatKey> = (server.seat_keys().into_iter())
            .map(|(_, key)| key)
            .collect();
        for one in gone.iter().filter(|one| !here.contains(&one.key)) {
            let waits = harbour.ferry.under_way().contains(&one.key);
            let away = Away {
                seat: one.seat,
                to: one.to,
                knows: match waits {
                    true => Knows::Nothing,
                    false => Knows::NoAddress,
                },
            };
            harbour.away.insert(one.key, away);
        }
        harbour.tell_away(now, server);
    }

    /// Whether a ship left or came and this is not on the disk yet. The universe must not be
    /// saved then.
    pub(super) fn is_unsettled(&self) -> bool {
        (self.harbour.as_ref()).is_some_and(|harbour| harbour.unsettled.is_some())
    }

    /// Waits for the worker and until every ship that left or came is on the disk. The answer
    /// is false when the disk does not work.
    pub(super) fn settle(
        &mut self,
        now: NetTime,
        server: &mut Server,
        landed: &mut Vec<Landed>,
    ) -> bool {
        self.close_harbour(true);
        let begun = Instant::now();
        loop {
            landed.extend(self.wait(now, server));
            self.meet_ships(now, server);
            if !self.is_unsettled() || begun.elapsed() > SETTLES_WITHIN {
                break;
            }
            let ferry = self.harbour.as_ref().map(|harbour| &harbour.ferry);
            let news = ferry.and_then(|ferry| ferry.wait(Duration::from_millis(20)));
            if let Some(news) = news {
                self.hear_news(now, server, news);
            }
        }
        self.close_harbour(false);
        !self.is_unsettled()
    }

    fn close_harbour(&mut self, is_closed: bool) {
        if let Some(harbour) = &mut self.harbour {
            harbour.is_closed = is_closed;
        }
    }

    fn note_ship(&mut self, ship: SimId, what: Passage) {
        self.events.push_back(HostEvent::Ship { ship, what });
    }

    /// Asks the other universes about the areas inside of the ships `bound`, which will go there.
    pub(super) fn ask_for_areas(&mut self, bound: Vec<BoundAreas>) {
        let Some(harbour) = &mut self.harbour else {
            return;
        };
        let mut asks: BTreeMap<u16, Modules> = BTreeMap::new();
        for ship in &bound {
            let modules = ship.modules.iter().cloned();
            asks.entry(ship.to).or_default().extend(modules);
        }
        harbour.bound = bound;
        if asks == harbour.asks {
            return;
        }
        let known: BTreeSet<u16> = (harbour.asks.keys().chain(asks.keys())).copied().collect();
        for to in known {
            let new = asks.get(&to);
            if new != harbour.asks.get(&to) {
                harbour.said.remove(&to);
                let new = new.cloned().unwrap_or_else(Modules::new);
                harbour.ferry.ask_areas(to, new);
            }
        }
        harbour.asks = asks;
    }

    /// Answers to the other universes that ask about areas. The game loads these meanwhile. This is
    /// repeated as long as somebody asks, so that the game keeps them.
    fn answer_for_areas(&mut self) {
        let Some(harbour) = &mut self.harbour else {
            return;
        };
        let mut answers = BTreeMap::new();
        for (from, modules) in &harbour.asked {
            let mut said = Said::new();
            for module in modules {
                let has = match self.cells.level_of(module) {
                    InsideLevel::Loads => continue,
                    InsideLevel::Missing => HasArea::Missing,
                    InsideLevel::Ready(own) => {
                        let runs =
                            |cell| self.active.contains(&cell) || self.stored_areas.contains(&cell);
                        match own.cell.is_some_and(runs) {
                            true => HasArea::Taken,
                            false => HasArea::Ready,
                        }
                    }
                };
                said.insert(module.clone(), has);
            }
            answers.insert(*from, said);
        }
        let known = harbour.answers.keys().chain(answers.keys()).copied();
        for from in known.collect::<BTreeSet<u16>>() {
            let new = answers.get(&from);
            if new != harbour.answers.get(&from) {
                let new = new.cloned().unwrap_or_else(Said::new);
                harbour.ferry.say_areas(from, new);
            }
        }
        harbour.answers = answers;
    }

    /// The first of the ships `departing` that can leave does so. A ship whose area the other
    /// universe cannot take ends its journey.
    pub(super) fn let_leave(&mut self, now: NetTime, departing: &[(SimId, u16)]) {
        let Some(harbour) = &mut self.harbour else {
            return;
        };
        harbour.rests.retain(|_, until| *until > now);
        let waits = |lead: &SimId| departing.iter().any(|(own, _)| own == lead);
        (harbour.tries).retain(|lead, tries| tries.left.is_some() || waits(lead));
        if harbour.unsettled.is_some() || harbour.is_closed || self.state != State::Running {
            return;
        }
        let refused = harbour.bound.iter().find_map(|ship| {
            let is_new = !harbour.rests.contains_key(&ship.lead);
            let why = harbour.refused_area(ship).filter(|_| is_new)?;
            Some((ship.lead, Box::new(why)))
        });
        if let Some((lead, why)) = refused {
            if self.stepper.queue_sail(Sail::Stop { lead, why }) {
                harbour.unsettled = Some(Unsettled::Leaving);
            }
            return;
        }
        for (lead, to) in departing.iter().copied() {
            if harbour.rests.contains_key(&lead) {
                continue;
            }
            let is_ready = harbour.are_areas_ready(lead);
            let tries = harbour.tries.entry(lead).or_insert(Tries {
                since: now,
                left: None,
            });
            let waited_ms = now.since(tries.since) / 1_000;
            let is_there = harbour.addresses.contains_key(&to);
            if is_there && !is_ready && now.since(tries.since) < AREAS_WITHIN_US {
                continue;
            }
            // The time counts also when the other server does not run. Otherwise the ship would
            // wait for ever.
            let sail = match is_there {
                true => Sail::Leave {
                    lead,
                    to,
                    waited_ms,
                },
                false => Sail::Wait {
                    lead,
                    to,
                    waited_ms,
                },
            };
            if self.stepper.queue_sail(sail) {
                harbour.unsettled = Some(Unsettled::Leaving);
            }
            if !is_there {
                harbour.rests.insert(lead, now.plus(RESTS_US));
                self.note_ship(lead, Passage::NoAddress { to });
            }
            return;
        }
    }

    /// Takes what the worker and the ferry did, and lets the next ship come.
    pub(super) fn meet_ships(&mut self, now: NetTime, server: &mut Server) {
        // The seat of somebody who left since the last turn is not kept for longer than those of
        // the others, also when the ship is back now.
        if let Some(harbour) = &mut self.harbour {
            harbour.tell_away(now, server);
        }
        for sailed in self.stepper.take_sailed() {
            self.hear_worker(now, server, sailed);
        }
        while let Some(news) = (self.harbour.as_ref()).and_then(|harbour| harbour.ferry.poll()) {
            self.hear_news(now, server, news);
        }
        if let Some(harbour) = &mut self.harbour {
            harbour.tell_away(now, server);
        }
        self.answer_for_areas();
        self.let_come(now, server);
    }

    fn hear_worker(&mut self, now: NetTime, server: &mut Server, sailed: Sailed) {
        let Some(harbour) = &mut self.harbour else {
            return;
        };
        let before = harbour.unsettled.take();
        match (sailed, before) {
            (Sailed::Left(handoff), _) => {
                let seats: Vec<Seat> = handoff.seats().collect();
                let keys: BTreeMap<Seat, SeatKey> = server.seat_keys().into_iter().collect();
                let key = |seat: Seat| {
                    let nobody = || key_of_nobody(handoff.id, seat);
                    keys.get(&seat).copied().unwrap_or_else(nobody)
                };
                let crew: Crew = seats.iter().map(|seat| (*seat, key(*seat))).collect();
                let (ship, to) = (handoff.lead, handoff.id.to);
                for inside in &handoff.left.insides {
                    self.cells.ship_left(*inside);
                }
                for (seat, key) in &crew {
                    let away = Away {
                        seat: *seat,
                        to,
                        knows: Knows::Nothing,
                    };
                    harbour.away.insert(*key, away);
                }
                if let Some(tries) = harbour.tries.get_mut(&ship) {
                    tries.left = Some(handoff.id);
                }
                harbour.unsettled = Some(Unsettled::Writing);
                harbour.out.insert(handoff.id, areas_in(&handoff));
                harbour.ferry.send(handoff, crew, self.keeper.is_some());
                self.note_ship(ship, Passage::Left { to, seats });
                // The ship goes on when the universe is saved.
                self.save_soon(Reason {
                    tick: self.tick,
                    who: vec![ship],
                    ..Reason::of_server("ship.left")
                });
            }
            // It rests already.
            (Sailed::Waits, _) => {}
            // Somebody aboard talks, or the ship has come out of its jump meanwhile.
            (Sailed::Stayed { lead, .. }, _) => {
                harbour.rests.insert(lead, now.plus(TRIES_EVERY_US));
            }
            (Sailed::GaveUp { lead, to }, _) => {
                harbour.tries.remove(&lead);
                harbour.rests.insert(lead, now.plus(TRIES_EVERY_US));
                self.note_ship(lead, Passage::GaveUp { to });
            }
            // The universe needs a moment until the journey is over.
            (Sailed::Stopped { lead, why }, _) => {
                harbour.rests.insert(lead, now.plus(TRIES_EVERY_US));
                if let Some(why) = why {
                    harbour.tries.remove(&lead);
                    self.note_ship(lead, Passage::NoArea(*why));
                }
            }
            (
                Sailed::Came {
                    arrival, insides, ..
                },
                Some(Unsettled::Coming(coming, _)),
            ) => self.has_come(now, *coming, arrival, &insides),
            (Sailed::NotCome { why, seated, .. }, Some(Unsettled::Coming(coming, _))) => {
                self.has_not_come(now, server, *coming, why, seated);
            }
            (Sailed::TurnedDown(id), Some(Unsettled::Coming(coming, why))) => {
                harbour.unsettled = Some(Unsettled::Writing);
                harbour.ferry.declined(id);
                let why = why.unwrap_or(HandoffRefused::NoRoom);
                let from = id.from;
                self.note_ship(coming.handoff.lead, Passage::TurnedDown { from, why });
            }
            // The worker answers only to what this host asked for.
            (_, _) => {}
        }
    }

    fn has_come(
        &mut self,
        now: NetTime,
        coming: Coming,
        arrival: Box<Arrival>,
        insides: &[CellFrame],
    ) {
        let handoff = &coming.handoff;
        for (frame, module) in insides.iter().zip(handoff.insides()) {
            if !sim::is_inside(module) {
                self.cells.ship_came(*frame, module);
            }
        }
        let Some(harbour) = &mut self.harbour else {
            return;
        };
        for key in coming.crew.values() {
            harbour.away.remove(key);
        }
        let seats = arrival.seats.values().copied().collect();
        if coming.is_back {
            harbour.out.remove(&handoff.id);
            harbour.rests.insert(handoff.lead, now.plus(RESTS_US));
            if let Some(tries) = harbour.tries.get_mut(&handoff.lead) {
                tries.left = None;
            }
        }
        if coming.is_stored {
            harbour.unsettled = Some(Unsettled::Writing);
            match coming.is_back {
                true => harbour.ferry.took_back(handoff.id, arrival),
                false => harbour.ferry.took(handoff.id, arrival),
            }
            // The players of the ship are sent here when the universe is saved.
            self.save_soon(Reason {
                tick: self.tick,
                who: vec![handoff.lead],
                ..Reason::of_server("ship.arrived")
            });
        }
        let from = handoff.id.from;
        let what = match coming.is_back {
            true => Passage::Returned,
            false => Passage::Arrived { from, seats },
        };
        self.note_ship(handoff.lead, what);
        self.asks_now = true;
    }

    /// The universe refused the ship. It is tried again, or turned down.
    fn has_not_come(
        &mut self,
        now: NetTime,
        server: &mut Server,
        mut coming: Coming,
        why: HandoffRefused,
        seated: Vec<Seat>,
    ) {
        if !coming.is_back {
            for key in coming.crew.values() {
                server.end_reserve(*key);
            }
        }
        coming.seated = seated.into_iter().collect();
        coming.next = now.plus(TRIES_EVERY_US);
        let is_hopeless = matches!(
            why,
            HandoffRefused::Damaged(_) | HandoffRefused::NoArea(_) | HandoffRefused::AreaTaken(_)
        );
        let is_over = is_hopeless || now.since(coming.since) > PATIENCE_US;
        let Some(harbour) = &mut self.harbour else {
            return;
        };
        if !is_over || coming.is_back {
            // The others are not held up by it. The one that could not be stored is only in
            // this process, so nothing is saved before it is back.
            if !coming.is_stored {
                harbour.unsettled = Some(Unsettled::Writing);
                harbour.coming.push_front(coming);
            } else {
                harbour.coming.push_back(coming);
            }
        } else if self.stepper.queue_sail(Sail::TurnDown(coming.handoff.id)) {
            harbour.unsettled = Some(Unsettled::Coming(Box::new(coming), Some(why)));
        }
    }

    fn hear_news(&mut self, now: NetTime, server: &mut Server, news: News) {
        let Some(harbour) = &mut self.harbour else {
            return;
        };
        let coming = |handoff: Box<Handoff>, crew, is_back, is_stored| Coming {
            handoff: Arc::new(*handoff),
            crew,
            is_back,
            is_stored,
            since: now,
            next: now,
            seated: BTreeSet::new(),
        };
        match news {
            News::Settled(_) => harbour.unsettled = None,
            // It stays unsettled until the ship is back.
            News::NotStored(handoff, crew, error) => {
                (harbour.coming).push_front(coming(handoff, crew, true, false));
                self.events.push_back(HostEvent::NoStore { error });
            }
            News::Comes(handoff, crew) => {
                (harbour.coming).push_back(coming(handoff, crew, false, true));
            }
            News::Declined(handoff, crew) => {
                (harbour.coming).push_back(coming(handoff, crew, true, true));
            }
            News::Taken(id, crew) => self.send_players(now, server, id, &crew),
            News::Trouble(error) => self.events.push_back(HostEvent::NoStore { error }),
            News::AreasAsked(asked) => harbour.asked = asked,
            // The answer can be older than what is asked now.
            News::AreasSaid(to, said) => {
                if harbour.asks.contains_key(&to) {
                    harbour.said.insert(to, said);
                }
            }
        }
    }

    /// The other universe took the ship, so its players belong to the other server.
    fn send_players(&mut self, now: NetTime, server: &mut Server, id: HandoffId, crew: &Crew) {
        if let Some(harbour) = &mut self.harbour {
            harbour.tries.retain(|_, tries| tries.left != Some(id));
            harbour.out.remove(&id);
            for (seat, key) in crew {
                let away = Away {
                    seat: *seat,
                    to: id.to,
                    knows: Knows::NoAddress,
                };
                harbour.away.insert(*key, away);
            }
            harbour.tell_away(now, server);
        }
        self.events.push_back(HostEvent::Handed {
            to: id.to,
            players: crew.keys().copied().collect(),
        });
    }

    /// The first ship that can be tried comes in.
    fn let_come(&mut self, now: NetTime, server: &mut Server) {
        let until = match self.keeps_seats {
            true => FOR_GOOD,
            false => now.plus(RECONNECT_US),
        };
        let Some(harbour) = &mut self.harbour else {
            return;
        };
        if self.state == State::Over {
            return;
        }
        // Only a ship that could not be stored comes while something is unsettled, and also
        // when the caller waits for the universe.
        let is_first = |coming: &Coming| !coming.is_stored;
        let is_urgent = harbour.coming.front().is_some_and(is_first);
        let is_held = harbour.unsettled.is_some() || harbour.is_closed;
        if is_held && !is_urgent {
            return;
        }
        // A worker that has a ship already is waited for.
        if matches!(
            harbour.unsettled,
            Some(Unsettled::Leaving | Unsettled::Coming(..))
        ) {
            return;
        }
        let can_try = |coming: &Coming| coming.next <= now || harbour.is_closed;
        let Some(at) = harbour.coming.iter().position(can_try) else {
            return;
        };
        let Some(coming) = harbour.coming.remove(at) else {
            return;
        };
        let insides = coming.handoff.insides();
        // The universe makes the rooms of its ships by itself.
        let levels: Result<Vec<Option<ForInside>>, HandoffRefused> = insides
            .map(|module| match sim::is_inside(module) {
                true => Ok(None),
                false => match self.cells.level_of(module) {
                    InsideLevel::Ready(own) => Ok(Some(*own)),
                    InsideLevel::Loads => Err(HandoffRefused::NoRoom),
                    InsideLevel::Missing => Err(HandoffRefused::NoArea(module.to_string())),
                },
            })
            .collect();
        let seats = match coming.is_back {
            true => Some(BTreeMap::new()),
            false => {
                if self.keeps_seats && server.has_no_host() {
                    let wanted = coming.handoff.seats().count();
                    let opened = server.open_longest_kept(now, wanted).into_iter();
                    self.events
                        .extend(opened.map(|seat| HostEvent::SeatOpened { seat }));
                }
                keep_seats(until, server, &coming)
            }
        };
        let left = coming.seated.clone();
        let both = levels.and_then(|levels| Ok((levels, seats.ok_or(HandoffRefused::NoRoom)?)));
        let (levels, seats) = match both {
            Ok(both) => both,
            Err(why) => {
                let seated = left.into_iter().collect();
                return self.has_not_come(now, server, coming, why, seated);
            }
        };
        let handoff = Arc::clone(&coming.handoff);
        let sail = match coming.is_back {
            true => Sail::Return { handoff, levels },
            false => Sail::Come {
                handoff,
                seats,
                left,
                levels,
            },
        };
        if self.stepper.queue_sail(sail) {
            harbour.unsettled = Some(Unsettled::Coming(Box::new(coming), None));
        }
    }
}

/// A key for the seat `seat` of the ship `id`, whose player is gone. No token has this key. The
/// seat is kept with it as those of the other players are, so the character has a seat when the
/// ship comes back.
fn key_of_nobody(id: HandoffId, seat: Seat) -> SeatKey {
    let text = format!("{id} {}", seat.0);
    let hash = blake3::derive_key("kjk seat without a player", text.as_bytes());
    let mut key = [0; size_of::<SeatKey>()];
    key.copy_from_slice(&hash[..size_of::<SeatKey>()]);
    SeatKey(key)
}

/// Chooses a seat for each player of the ship, and keeps it for those with a key. They keep
/// the numbers of their seats when they can. When too few seats are free, they also get seats
/// with the characters of players who are gone. A new player gets the free seat with the lowest
/// number and the character in it, so these seats are taken from the other end. There is no
/// answer when the players here have too many of the seats.
///
/// The seats are kept until `until`.
fn keep_seats(
    until: NetTime,
    server: &mut Server,
    coming: &Coming,
) -> Option<BTreeMap<Seat, Seat>> {
    let has_character = |seat: &Seat| coming.seated.contains(seat);
    let (mut left, mut open): (BTreeSet<Seat>, BTreeSet<Seat>) =
        server.open_seats().into_iter().partition(has_character);
    let mut seats = BTreeMap::new();
    let olds: Vec<Seat> = coming.handoff.seats().collect();
    let kept = olds.iter().filter(|old| open.contains(old));
    seats.extend(kept.map(|old| (*old, *old)));
    open.retain(|seat| !seats.contains_key(seat));
    for old in olds {
        if let Entry::Vacant(seat) = seats.entry(old) {
            seat.insert(open.pop_first().or_else(|| left.pop_last())?);
        }
    }
    for (old, key) in &coming.crew {
        if let Some(new) = seats.get(old) {
            server.reserve(*new, *key, until);
        }
    }
    Some(seats)
}
