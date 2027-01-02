//! A long check of a server whose processes are killed again and again.
//!
//! Players on two universes pay each other all the time, and some of them fly from one universe to
//! the other and back in ships. Meanwhile the check kills processes at random moments, and often
//! just when a ship leaves or comes. After each round all processes are dead. Then the check reads
//! what is on the disk, as a server does when it starts, and counts: each ship and each character
//! has to exist exactly once, and nobody's credits may have come from nowhere or be gone.
//!
//! The processes are the program of the check itself ([`serve`]). Their world is [`Ports`] with a
//! small mod that lets players pay each other.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::str::FromStr;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use net::NetTime;
use sim::action::{Action, Goal, TableRow};
use sim::handoff::HandoffId;
use sim::hooks::{Hooks, ModHooks};
use sim::{
    Beginning, CellFrame, CellId, Kind, Level, Origin, SimId, Snapshot, Universe,
    UniverseLoadPolicy, WorldConfig,
};
use sim_core::campaign::{
    Belonging, Good, Leg, Owner, PurseId, Request, SessionRules, Trade, credits,
};
use sim_core::cold_cx::{ColdCx, DeferredModEvent};
use sim_core::events::{EventSubscription, fact, topics};
use sim_core::hooks::HookKey;
use sim_core::{IdShare, InternId, SimRng, UniverseId};
use universe_host::handoff::{Folder, Handoffs, Memory, Store};
use universe_host::host::Cells;
use universe_host::keeper;
use universe_host::storage::Files;

use super::{Player, Players, Processes, Role, settings};
use crate::run::Say;
use crate::{Ports, SavedLevels, Settings, World, run};

mod steady;

pub use steady::stays_level;

/// The mod with which the players pay each other.
const BANK: &str = "kjk.endurance";
const DESK: &str = "kjk.endurance:desk";
/// What the players press on the desk.
const BEGIN: &str = "begin";
const PAY: &str = "pay";
/// The credits with which each character begins.
const FIRST_CREDITS: i64 = 10_000;
/// A player pays at most so much at once.
const MOST_PAID: u32 = 99;

/// How long a member of a crew stays on foot in the ship, and then in the seat, in seconds.
const ON_FOOT_S: f32 = 7.0;

/// The universes of the server.
const UNIVERSES: [u16; 2] = [0, 1];
/// A player who got nothing new for so long does not play.
const FRESH_US: u64 = 1_000_000;
/// In a run that lasts at least so long, somebody has to come to the other universe.
const MOVES_WITHIN: Duration = Duration::from_secs(300);

/// What the check is to do.
#[derive(Debug, Clone)]
pub struct Plan {
    /// Everything that the server writes is in here.
    pub folder: PathBuf,
    /// The check ends with the first round that is over after this time.
    pub lasts: Duration,
    pub players: u8,
    pub seed: u64,
}

impl Plan {
    /// The number of the players, when the check can be done with them.
    fn crowd(&self) -> Result<usize, String> {
        let count = usize::from(self.players);
        match count >= 6 && count.is_multiple_of(2) {
            true => Ok(count),
            false => Err("the check needs an even number of players, and at least 6".to_string()),
        }
    }
}

/// [`Ports`] with the bank.
struct Bank {
    settings: Settings,
    ports: Ports,
}

impl Bank {
    fn new(settings: &Settings) -> Result<Self, String> {
        Ok(Self {
            settings: settings.clone(),
            ports: Ports::new(settings)?,
        })
    }
}

impl World for Bank {
    fn begin(&self, nth: u16, clock: (u64, u64)) -> Result<Universe, String> {
        let settings = self.settings.universe(nth)?;
        let port = CellId(0);
        let mut universe = Universe::of_server(Beginning {
            share: IdShare {
                nth,
                of: self.settings.universes.len() as u16,
            },
            clock,
            max_active_cells: self.settings.cells,
            seats: self.settings.seats,
            root: CellFrame::root(port),
            level: self.level_of(nth, port, None, "")?,
            config: WorldConfig::one_seat(),
            rules: Arc::new(rules::RuleBook::defaults()),
        })?;
        self.ports.add_ships(&mut universe)?;
        universe.set_space_lives(true);
        universe.set_home_in_space(Some(Origin::At(InternId::of(&settings.planet))));
        Ok(universe)
    }

    fn level_of(
        &self,
        nth: u16,
        cell: CellId,
        place: Option<&CellFrame>,
        module: &str,
    ) -> Result<Level, String> {
        let level = self.ports.level_of(nth, cell, place, module)?;
        Ok(level.with_mods(Some(Arc::new(Teller))))
    }

    fn cells(&self, nth: u16) -> Box<dyn Cells> {
        self.ports.cells(nth)
    }

    fn settle(&self, nth: u16, universe: &mut Universe) {
        self.ports.settle(nth, universe);
    }
}

/// The mod. Each character has credits of its own. A character who begins gets the first ones,
/// and one who pays gives some of them to another character. That one can also be in the other
/// universe, and then the credits wait for it.
struct Teller;

impl ModHooks for Teller {
    fn hooks(&self) -> Hooks {
        let mut hooks = Hooks::default();
        hooks.mod_ids.insert(0, BANK.to_string());
        hooks.session = SessionRules {
            credits: Belonging::Character,
            ..SessionRules::default()
        };
        hooks.event_hooks.push(EventSubscription {
            key: HookKey {
                priority: 0,
                mod_index: 0,
                entry: 0,
            },
            mod_id: BANK.to_string(),
            topic_filter: topics::SCREEN_PRESSED.to_string(),
            hook: Box::new(|event: &DeferredModEvent, _: u16, cx: &mut ColdCx<'_>| {
                match event.actors[0] {
                    Some(who) => serve_customer(who, &event.payload, cx),
                    None => Ok(()),
                }
            }),
        });
        hooks
    }

    fn digest(&self) -> [u8; 32] {
        *blake3::hash(BANK.as_bytes()).as_bytes()
    }
}

fn serve_customer(who: SimId, facts: &[u8], cx: &mut ColdCx<'_>) -> Result<(), String> {
    let number = |name| fact(facts, name).and_then(|number| number.parse::<u32>().ok());
    let own = Owner::Holder(who);
    let (from, to, amount) = match fact(facts, "control") {
        Some(BEGIN) => {
            let has = cx.campaign()?.money(PurseId::credits_of(own));
            if has > 0 {
                return Ok(());
            }
            (None, own, FIRST_CREDITS as u32)
        }
        Some(PAY) => {
            let (Some(to), Some(amount)) = (number("key"), number("number")) else {
                return Ok(());
            };
            let to = Owner::Character(UniverseId::of(SimId(to)));
            (Some(own), to, amount)
        }
        _ => return Ok(()),
    };
    let leg = Leg {
        from,
        to: Some(to),
        good: Good::Money {
            currency: credits(),
            amount,
        },
    };
    cx.request(Request::Trade(Trade {
        number: 0,
        actor: who,
        legs: vec![leg],
    }))
}

/// Runs a process of the server when `words` ask for one, as `kjk-server` does. The words are
/// those of [`Processes::start`]. Otherwise there is no answer.
pub fn serve(words: &[String]) -> Option<Result<(), String>> {
    let words: Vec<&str> = words.iter().map(String::as_str).collect();
    let stops = Arc::new(AtomicBool::new(false));
    let sets = Arc::clone(&stops);
    let listens = || {
        ctrlc::set_handler(move || sets.store(true, Ordering::Relaxed))
            .map_err(|why| format!("nobody could stop the server: {why}"))
    };
    let say = |what: &str| println!("{what}");
    match words[..] {
        ["directory", file] => Some(listens().and_then(|()| {
            let settings = Settings::read(Path::new(file))?;
            run::directory(&settings, &stops, &say)
        })),
        ["universe", nth, file] => Some(listens().and_then(|()| {
            let settings = Settings::read(Path::new(file))?;
            let nth = nth.parse().map_err(|_| "no number of a universe")?;
            run::universe(&settings, &Bank::new(&settings)?, nth, &stops, &say)
        })),
        _ => None,
    }
}

/// What is on the disk while no process runs.
struct Count {
    /// Where each ship and each character is. All of them should have one place.
    places: BTreeMap<SimId, Vec<String>>,
    /// The credits of each character.
    purses: BTreeMap<SimId, i64>,
    /// The credits that belong to nobody of them.
    others: i64,
    /// How many ships are on their way from one universe to the other.
    under_way: usize,
    /// The players who are aboard a ship in a save and did not go with it.
    stranded: Vec<SimId>,
}

impl Count {
    /// Reads the saves of the universes and the ships on their way, as the processes do when they
    /// start. Nothing on the disk changes.
    fn of(settings: &Settings, world: &Bank) -> Result<Self, String> {
        let database = Files::open(settings.folder.join("database")).map_err(text)?;
        let mut handoffs = Handoffs::new(copy_of(&settings.folder.join("ships"))?);
        let mut count = Self {
            places: BTreeMap::new(),
            purses: BTreeMap::new(),
            others: 0,
            under_way: 0,
            stranded: Vec::new(),
        };
        let mut universes = Vec::new();
        for nth in UNIVERSES {
            let claim = database.look(nth, None).map_err(text)?;
            let saved = keeper::load(&claim).map_err(|why| format!("{why:?}"))?;
            let (head, _) = saved.ok_or_else(|| format!("the universe {nth} was never saved"))?;
            let levels = SavedLevels::new(world, nth, &head);
            let level = |cell| levels.of(cell, "");
            let loaded = Universe::from_head(&head, level, UniverseLoadPolicy::default());
            let mut universe = levels.end(loaded.map_err(text))?.universe;
            let mut level = |cell, module: &str| levels.of(cell, module);
            let stranded = handoffs.recover(&mut universe, &mut level);
            let stranded = levels.end(stranded.map_err(text))?;
            count.stranded.extend(stranded);
            universes.push(universe);
        }
        for (nth, universe) in UNIVERSES.into_iter().zip(&mut universes) {
            count.add_universe(nth, universe)?;
            let mut open = handoffs.waiting(universe).map_err(text)?;
            open.extend(handoffs.declined(universe).map_err(text)?);
            for id in open {
                let ship = handoffs.read(id).map_err(text)?;
                count.under_way += 1;
                for one in &ship.everybody {
                    count.place(*one, format!("on the way {id}"));
                }
                count.add_money(ship.money());
            }
        }
        Ok(count)
    }

    /// What is there after everybody has begun. It is an error when it is not what `plan` says.
    fn at_start(settings: &Settings, world: &Bank, plan: &Plan) -> Result<Self, String> {
        let first = Self::of(settings, world)?;
        let right = i64::from(plan.players) * FIRST_CREDITS;
        let crowd = usize::from(plan.players) + usize::from(settings.ships) * UNIVERSES.len();
        match first.credits() == right && first.places.len() == crowd {
            true => Ok(first),
            false => Err(format!(
                "at the start there are {} credits instead of {right}, and {} ships and characters instead of {crowd}",
                first.credits(),
                first.places.len()
            )),
        }
    }

    fn add_universe(&mut self, nth: u16, universe: &mut Universe) -> Result<(), String> {
        for cell in universe.active_cell_ids() {
            if let Some(one) = universe.cell_mut(cell) {
                self.add_cell(nth, cell, &one.snapshot());
            }
        }
        for (cell, entry) in universe.stashed_cells().iter() {
            let state = entry.decompress().map_err(text)?;
            self.add_cell(nth, *cell, &state.snapshot);
        }
        let scripts = &universe.campaign().scripts;
        self.others += i64::from(scripts.gold);
        self.add_money(&scripts.mods.money);
        Ok(())
    }

    fn add_cell(&mut self, nth: u16, cell: CellId, snapshot: &Snapshot) {
        for one in &snapshot.entities {
            if matches!(one.kind, Kind::Craft | Kind::Avatar(_)) {
                self.place(one.id, format!("cell {} of the universe {nth}", cell.0));
            }
        }
    }

    fn place(&mut self, who: SimId, place: String) {
        self.places.entry(who).or_insert_with(Vec::new).push(place);
    }

    fn add_money(&mut self, money: &BTreeMap<PurseId, i64>) {
        for (purse, amount) in money {
            let owner = match purse.owner {
                Owner::Holder(who) => Some(who),
                Owner::Character(who) => who.entity(),
                _ => None,
            };
            match owner {
                Some(who) => *self.purses.entry(who).or_insert(0) += amount,
                None => self.others += amount,
            }
        }
    }

    fn credits(&self) -> i64 {
        self.purses.values().sum::<i64>() + self.others
    }

    /// What is wrong in comparison with `first`, when everything was right.
    fn compare(&self, first: &Self) -> Vec<String> {
        let mut wrong = Vec::new();
        for who in first.places.keys() {
            match self.places.get(who).map_or(&[][..], Vec::as_slice) {
                [_] => {}
                [] => wrong.push(format!("{} is gone", who.0)),
                many => wrong.push(format!("{} exists {} times: {many:?}", who.0, many.len())),
            }
        }
        for (who, places) in &self.places {
            if !first.places.contains_key(who) {
                wrong.push(format!("{} is new: {places:?}", who.0));
            }
        }
        if self.credits() != first.credits() {
            wrong.push(format!(
                "there are {} credits, and there were {}",
                self.credits(),
                first.credits()
            ));
        }
        if !self.stranded.is_empty() {
            wrong.push(format!(
                "{:?} did not go with their ship, but should have",
                self.stranded
            ));
        }
        wrong
    }
}

/// A copy of the files in `folder`, so that a check can change them.
fn copy_of(folder: &Path) -> Result<Memory, String> {
    let from = Folder::open(folder)?;
    let mut copy = Memory::default();
    for name in from.names()? {
        if let Some(bytes) = from.get(&name)? {
            copy.put(&name, &bytes)?;
        }
    }
    Ok(copy)
}

/// Two players who fly to and fro in one ship. Their numbers are `first` and the next one.
struct Crew {
    first: usize,
    ship: Option<SimId>,
    /// The universe that they fly to.
    to: u16,
}

/// What the players do.
struct Cast {
    settings: Settings,
    crews: Vec<Crew>,
    /// The characters, as they were at the start of the check.
    characters: Vec<SimId>,
    /// When each player pays the next time.
    pays_at: Vec<NetTime>,
    begun: Instant,
    paid: u64,
    /// Who of the crews walks about in the ship.
    on_foot: BTreeSet<usize>,
    /// How often somebody stood up in a ship.
    stood_up: u32,
    /// When each player played the own character the last time.
    played_at: Vec<NetTime>,
}

impl Cast {
    fn new(settings: &Settings, players: usize) -> Self {
        // Of those who begin in a universe, two thirds are in crews. The others stay there.
        let half = players / 2;
        let crews = UNIVERSES.into_iter().flat_map(|nth| {
            let first = usize::from(nth) * half;
            let to = 1 - nth;
            (0..half / 3).map(move |crew| Crew {
                first: first + 2 * crew,
                ship: None,
                to,
            })
        });
        Self {
            settings: settings.clone(),
            crews: crews.collect(),
            characters: Vec::new(),
            pays_at: vec![NetTime(0); players],
            begun: Instant::now(),
            paid: 0,
            on_foot: BTreeSet::new(),
            stood_up: 0,
            played_at: vec![NetTime(0); players],
        }
    }

    fn universe_of(&self, player: &Player) -> u16 {
        let all = self.settings.universes.iter();
        let nth = { all }.position(|one| one.address == player.server);
        nth.unwrap_or(0) as u16
    }

    /// The crews go to their ships, and the others walk in circles. The second player of each
    /// crew stands up again and again while the ship flies, and stays on foot for a few seconds.
    fn walk(&mut self, players: &mut [Player], now: NetTime) {
        let seconds = self.begun.elapsed().as_secs_f32();
        let turned = seconds * 90.0;
        for (nth, player) in players.iter_mut().enumerate() {
            player.walks = Some((turned + nth as f32 * 37.0) % 360.0 - 180.0);
        }
        let mut taken: BTreeSet<SimId> = self.crews.iter().filter_map(|crew| crew.ship).collect();
        for (nth, crew) in self.crews.iter_mut().enumerate() {
            let stands = (seconds / ON_FOOT_S) as usize % 2 == nth % 2;
            let pair = &mut players[crew.first..crew.first + 2];
            if crew.ship.is_none() {
                crew.ship = pair[0].closest_ship_but(&taken);
                taken.extend(crew.ship);
            }
            for (seat, player) in (0..).zip(pair) {
                player.walks = None;
                let was_on_foot = self.on_foot.contains(&(crew.first + 1));
                if seat == 1 && player.is_in_room() {
                    self.stood_up += u32::from(!was_on_foot);
                    self.on_foot.insert(crew.first + 1);
                    if stands {
                        // The circle is small, so the seat stays close.
                        player.walks = Some((turned * 4.0) % 360.0 - 180.0);
                        continue;
                    }
                } else if seat == 1 && player.ship().is_some() {
                    self.on_foot.remove(&(crew.first + 1));
                    if stands && !player.is_in_port() {
                        player.stands_up(now);
                        continue;
                    }
                }
                if let (Some(ship), None) = (crew.ship, player.ship()) {
                    player.walks = player.way_to(ship);
                    player.ask(
                        now,
                        Action::EnterSeat {
                            vehicle: ship,
                            seat,
                        },
                    );
                }
            }
        }
    }

    /// Each crew flies on. What it does follows only from where it is, because after a crash it
    /// can be somewhere else than before.
    fn fly(&mut self, players: &mut [Player], now: NetTime) {
        for at in 0..self.crews.len() {
            let pilot = &players[self.crews[at].first];
            if pilot.ship().is_none() {
                continue;
            }
            let here = self.universe_of(pilot);
            if pilot.is_in_port() {
                self.crews[at].to = 1 - here;
            }
            let to = self.crews[at].to;
            let there = &self.settings.universes[usize::from(to)];
            let goal = match () {
                () if pilot.is_in_port() => Goal::Launch,
                () if to == here => Goal::Land(server_port::site(&there.planet)),
                () => Goal::Jump(InternId::of(&there.systems[0])),
            };
            players[self.crews[at].first].travels(now, goal);
        }
    }

    /// The players whom one in the universe `here` can pay, and who get it some day. Credits for
    /// a character in the other universe wait until that character comes. The players who are in
    /// no crew stay in their universe, so nobody in the other one pays them. Otherwise all
    /// credits would wait for them after a while.
    fn can_be_paid(&self, here: u16) -> Vec<usize> {
        let half = self.characters.len() / 2;
        let all = 0..self.characters.len();
        let travels =
            |nth| (self.crews.iter()).any(|crew| (crew.first..crew.first + 2).contains(&nth));
        all.filter(|nth| travels(*nth) || nth / half == usize::from(here))
            .collect()
    }

    fn note_who_plays(&mut self, players: &[Player], now: NetTime) {
        let characters = players.iter().zip(&self.characters);
        for ((one, own), at) in characters.zip(&mut self.played_at) {
            // Everybody has the whole time at the beginning.
            if *at == NetTime(0) || one.plays(now) && one.character() == Some(*own) {
                *at = now;
            }
        }
    }

    /// Now and then each player pays another one, who can also be in the other universe.
    fn pay(&mut self, players: &mut [Player], now: NetTime, random: &mut SimRng) {
        for (nth, player) in players.iter_mut().enumerate() {
            if now < self.pays_at[nth] || !player.plays(now) {
                continue;
            }
            self.pays_at[nth] = now.plus(200_000 + u64::from(random.below(600_000)));
            let mut others = self.can_be_paid(self.universe_of(player));
            others.retain(|other| *other != nth);
            let other = others[random.below(others.len() as u32) as usize];
            let row = TableRow {
                table: "characters".to_string(),
                key: i64::from(self.characters[other].0),
            };
            player.presses_at_desk(PAY, Some(row), 1 + random.below(MOST_PAID) as i32);
            self.paid += 1;
        }
    }
}

impl Player {
    /// Whether the player has a character and still gets something new.
    fn plays(&self, now: NetTime) -> bool {
        self.character().is_some() && now.since(self.newest.1) < FRESH_US
    }

    fn presses_at_desk(&mut self, control: &str, row: Option<TableRow>, number: i32) {
        self.opens(DESK);
        self.presses(control, row, number);
    }

    fn closest_ship_but(&self, taken: &BTreeSet<SimId>) -> Option<SimId> {
        let (_, world) = self.world()?;
        let ships = world.entities.iter();
        let ships = ships.filter(|one| one.kind == Kind::Craft && !taken.contains(&one.id));
        let far = |id| self.vector_to(id).map_or(f32::MAX, |[x, y]| x.hypot(y));
        ships
            .map(|one| one.id)
            .min_by(|a, b| far(*a).total_cmp(&far(*b)))
    }

    fn vector_to(&self, other: SimId) -> Option<[f32; 2]> {
        let (_, world) = self.world()?;
        let own = world.body(self.client.seat?)?.position;
        let other = world.entities.iter().find(|one| one.id == other)?.position;
        Some([other[0] - own[0], other[1] - own[1]])
    }

    /// The direction in degrees in which `other` is.
    fn way_to(&self, other: SimId) -> Option<f32> {
        let [x, y] = self.vector_to(other)?;
        Some(y.atan2(x).to_degrees())
    }
}

/// What the check did to the processes.
#[derive(Debug, Default)]
struct Harm {
    killed_active: u32,
    killed_waiting: u32,
    killed_both: u32,
    killed_directory: u32,
    killed_all: u32,
    stopped: u32,
    /// Those of the kills that came just after a ship left or arrived.
    aimed: u32,
}

/// Kills processes and starts them again.
struct Fate {
    processes: Processes,
    ships: PathBuf,
    /// The files that were in the folder of the ships.
    seen: BTreeSet<String>,
    /// When something bad happens next. A universe is in it when it is aimed at that one.
    strikes_at: (Instant, Option<u16>),
    /// What starts again, and when.
    starts: Vec<(Instant, Role)>,
    harm: Harm,
    /// How often a process ended by itself, by what it said last.
    ended: BTreeMap<String, u32>,
}

impl Fate {
    fn in_ms(milliseconds: u32) -> Instant {
        Instant::now() + Duration::from_millis(milliseconds.into())
    }

    /// Two processes for each universe and the directory run after this.
    fn start_all(&mut self) -> Result<(), String> {
        self.starts.clear();
        for role in Self::roles() {
            if self.processes.of(role).is_empty() {
                self.processes.start(role)?;
            }
        }
        for nth in UNIVERSES {
            if self.processes.of(Role::Universe(nth)).len() < 2 {
                self.processes.start(Role::Universe(nth))?;
            }
        }
        Ok(())
    }

    fn roles() -> impl Iterator<Item = Role> {
        [Role::Directory]
            .into_iter()
            .chain(UNIVERSES.map(Role::Universe))
    }

    /// The process that has the universe `nth`, and the one that waits.
    fn processes_of(&self, nth: u16) -> (Option<u32>, Option<u32>) {
        let all = self.processes.of(Role::Universe(nth));
        let runs = |number: &u32| self.processes.log(*number).contains(" runs from tick ");
        let active = all.iter().rev().copied().find(runs);
        (active, all.into_iter().find(|one| Some(*one) != active))
    }

    /// One turn. It kills nothing while `is_kind`.
    fn turn(&mut self, random: &mut SimRng, is_kind: bool) -> Result<(), String> {
        for (role, status, said) in self.processes.ended() {
            // The process that lost its universe to another one ends, for example.
            let what = format!("{role}: {status}: {said}");
            *self.ended.entry(what).or_insert(0) += 1;
            self.starts.push((Self::in_ms(500), role));
        }
        let now = Instant::now();
        let due: Vec<_> = self.starts.extract_if(.., |(at, _)| *at <= now).collect();
        for (_, role) in due {
            self.processes.start(role)?;
        }
        self.watch_ships(random)?;
        if !is_kind && now >= self.strikes_at.0 {
            let aim = self.strikes_at.1;
            self.strike(random, aim)?;
            self.strikes_at = (Self::in_ms(1_000 + random.below(9_000)), None);
        }
        Ok(())
    }

    /// Many of the ships that leave or arrive are a reason to kill one of their universes in the
    /// next moment.
    fn watch_ships(&mut self, random: &mut SimRng) -> Result<(), String> {
        let names: BTreeSet<String> = Folder::open(&self.ships)?.names()?.into_iter().collect();
        for name in names.difference(&self.seen) {
            let Some((id, _)) = name.split_once('.') else {
                continue;
            };
            let id = HandoffId::from_str(id)?;
            if self.strikes_at.1.is_none() && random.below(4) == 0 {
                let nth = [id.from, id.to][random.below(2) as usize];
                let soon = [60, 300][random.below(2) as usize];
                self.strikes_at = (Self::in_ms(random.below(soon)), Some(nth));
            }
        }
        self.seen = names;
        Ok(())
    }

    fn strike(&mut self, random: &mut SimRng, aim: Option<u16>) -> Result<(), String> {
        let nth = aim.unwrap_or(random.below(2) as u16);
        let role = Role::Universe(nth);
        let (active, waiting) = self.processes_of(nth);
        self.harm.aimed += u32::from(aim.is_some());
        let what = match aim {
            Some(_) => [0, 0, 2, 3][random.below(4) as usize],
            None => random.below(6),
        };
        let mut dead = Vec::new();
        match what {
            0 => {
                self.harm.killed_active += 1;
                dead.extend(active.map(|one| (role, one)));
            }
            1 => {
                self.harm.killed_waiting += 1;
                dead.extend(waiting.map(|one| (role, one)));
            }
            2 => {
                self.harm.killed_both += 1;
                dead.extend(self.processes.of(role).into_iter().map(|one| (role, one)));
            }
            3 => {
                self.harm.killed_all += 1;
                for role in Self::roles() {
                    dead.extend(self.processes.of(role).into_iter().map(|one| (role, one)));
                }
                self.processes.kill_all()?;
            }
            4 => {
                self.harm.killed_directory += 1;
                let role = Role::Directory;
                dead.extend(self.processes.of(role).into_iter().map(|one| (role, one)));
            }
            _ => {
                if let Some(active) = active {
                    self.harm.stopped += 1;
                    self.processes.stop(active)?;
                    self.starts.push((Self::in_ms(random.below(3_000)), role));
                }
            }
        }
        for (role, number) in dead {
            if self.processes.of(role).contains(&number) {
                self.processes.kill(number)?;
            }
            self.starts.push((Self::in_ms(random.below(4_000)), role));
        }
        Ok(())
    }
}

/// The check. The answer says what happened in it.
pub fn endures(plan: &Plan, say: Say<'_>) -> Result<String, String> {
    let begun = Instant::now();
    let count = plan.crowd()?;
    let settings = settings(&plan.folder, plan.players)?;
    let world = Bank::new(&settings)?;
    let mut random = SimRng::new(plan.seed, 0);
    let program = std::env::current_exe().map_err(text)?;
    let processes = Processes::new(program, plan.folder.join("server.toml"));
    let ships = settings.folder.join("ships");
    let mut fate = Fate {
        processes: processes.with_logs(plan.folder.join("logs"))?,
        ships,
        seen: BTreeSet::new(),
        strikes_at: (begun, None),
        starts: Vec::new(),
        harm: Harm::default(),
        ended: BTreeMap::new(),
    };
    let mut players = Players::default();
    let mut cast = Cast::new(&settings, count);

    fate.start_all()?;
    for universe in &settings.universes {
        players.join(universe.address, count / 2)?;
    }
    begin(&mut players, &mut cast)?;
    if !fate.processes.stop_all()? {
        fate.processes.kill_all()?;
    }
    let first = Count::at_start(&settings, &world, plan)?;
    say(&format!(
        "{count} players in {} crews, {} ships and {} credits are there",
        cast.crews.len(),
        settings.ships * 2,
        first.credits()
    ));

    let mut rounds = 0;
    let mut under_way = 0;
    let mut purses = first.purses.clone();
    let mut said_at = Instant::now();
    while begun.elapsed() < plan.lasts {
        rounds += 1;
        let failed = |why: String| format!("round {rounds}: {why}");
        round(&mut players, &mut cast, &mut fate, &mut random).map_err(failed)?;
        let count = Count::of(&settings, &world).map_err(failed)?;
        under_way += count.under_way;
        let wrong = count.compare(&first);
        if !wrong.is_empty() {
            return Err(failed(wrong.join("\n")));
        }
        if count.purses == purses {
            return Err(failed("nobody paid anybody".to_string()));
        }
        purses = count.purses;
        if rounds == 1 || said_at.elapsed() > Duration::from_secs(60) {
            said_at = Instant::now();
            say(&format!(
                "after {} s and {rounds} rounds everything is there once",
                begun.elapsed().as_secs()
            ));
        }
    }
    let errors: Vec<_> = players.all.iter().flat_map(Player::errors).collect();
    if !errors.is_empty() {
        return Err(format!("wrong packets: {errors:?}"));
    }
    let moves = moves(&players, begun.elapsed())?;
    let on_foot: u32 = players.all.iter().map(|one| one.moves_on_foot).sum();
    Ok(format!(
        "{rounds} rounds in {} s. Players asked {} times to pay another one and moved to the other universe {moves} times, {on_foot} times of them on foot in the room of a ship. They stood up in flight {} times. {under_way} ships were on their way when everything stood still. {:?}. Processes that ended by themselves: {:?}",
        begun.elapsed().as_secs(),
        cast.paid,
        cast.stood_up,
        fate.harm,
        fate.ended
    ))
}

/// How often the players came to the other universe. It is an error when nobody did in a run that
/// `lasted` long enough. Without those flights the check would say nothing about ships that are
/// lost on the way.
fn moves(players: &Players, lasted: Duration) -> Result<u32, String> {
    let moves = players.all.iter().map(|one| one.moves).sum();
    match moves == 0 && lasted >= MOVES_WITHIN {
        true => Err(format!(
            "nobody came to the other universe in {} s",
            lasted.as_secs()
        )),
        false => Ok(moves),
    }
}

/// Everybody gets a character and credits, and the crews board their ships.
fn begin(players: &mut Players, cast: &mut Cast) -> Result<(), String> {
    let have_characters = |all: &[Player]| all.iter().all(|one| one.character().is_some());
    players.until("everybody has a character", 60, |_, _| {}, have_characters)?;
    cast.characters = (players.all.iter()).filter_map(Player::character).collect();
    let sits: Vec<usize> = (cast.crews.iter())
        .flat_map(|crew| [crew.first, crew.first + 1])
        .collect();
    let begun = Instant::now();
    let mut asks_at = NetTime(0);
    let acts = |all: &mut [Player], now: NetTime| {
        cast.walk(all, now);
        if now >= asks_at {
            asks_at = now.plus(500_000);
            for player in all {
                player.presses_at_desk(BEGIN, None, 0);
            }
        }
    };
    players.until("the crews are in their ships", 40, acts, |all| {
        let are_in = sits.iter().all(|nth| all[*nth].ship().is_some());
        are_in && begun.elapsed() > Duration::from_secs(3)
    })?;
    Ok(())
}

/// The players play while processes are killed. Then the check waits until everybody plays again,
/// and kills everything.
fn round(
    players: &mut Players,
    cast: &mut Cast,
    fate: &mut Fate,
    random: &mut SimRng,
) -> Result<(), String> {
    fate.start_all()?;
    fate.strikes_at = (Fate::in_ms(4_000 + random.below(6_000)), None);
    let length = Duration::from_millis(15_000 + u64::from(random.below(30_000)));
    let rest = Duration::from_millis(random.below(3_000).into());
    let stops_well = random.below(4) == 0;
    let (characters, clock) = (cast.characters.clone(), Arc::clone(&players.clock));
    let trouble = RefCell::new(None);
    let is_stuck = || trouble.borrow().is_some();
    let mut turn = |all: &mut [Player], now: NetTime, is_kind: bool| {
        cast.walk(all, now);
        cast.fly(all, now);
        cast.pay(all, now, random);
        if let Err(why) = fate.turn(random, is_kind) {
            trouble.replace(Some(why));
        }
    };
    let begun = Instant::now();
    players.until(
        "the bad time is over",
        90,
        |all, now| turn(all, now, false),
        |_| is_stuck() || begun.elapsed() > length,
    )?;
    let all_play = |all: &[Player]| {
        let now = clock();
        let mut all = all.iter().zip(&characters);
        all.all(|(one, own)| one.plays(now) && one.character() == Some(*own))
    };
    players
        .until(
            "everybody plays their own character again",
            90,
            |all, now| turn(all, now, true),
            |all| is_stuck() || all_play(all),
        )
        .map_err(|why| format!("{}\n{}", missing(&players.all, &characters, clock()), why))?;
    let begun = Instant::now();
    players.until(
        "the round is over",
        10,
        |all, now| turn(all, now, true),
        |_| is_stuck() || begun.elapsed() > rest,
    )?;
    if let Some(why) = trouble.into_inner() {
        return Err(why);
    }
    if !(stops_well && fate.processes.stop_all()?) {
        fate.processes.kill_all()?;
    }
    Ok(())
}

/// Which players do not play their own character, and what they know.
fn missing(players: &[Player], characters: &[SimId], now: NetTime) -> String {
    let all = players.iter().zip(characters).enumerate();
    let missing = all.filter(|(_, (one, own))| !one.plays(now) || one.character() != Some(**own));
    let lines = missing.map(|(nth, (one, own))| {
        format!(
            "the player {nth} with the character {} knows {:?} at {}, got nothing new for {} ms and nothing at all for {} ms, connected again {} times, has the seat {:?}, was told {:?}, and the connection is {:?}",
            own.0,
            one.character(),
            one.server,
            now.since(one.newest.1) / 1_000,
            now.since(one.heard) / 1_000,
            one.returns,
            one.client.seat,
            one.told,
            one.client.ended,
        )
    });
    lines.collect::<Vec<_>>().join("\n")
}

fn text(why: impl ToString) -> String {
    why.to_string()
}
