//! Large fights between ships in a session (experiment E1 of the design, with real ships). Two
//! players fly in the middle of the fight. Their computers get the few ships that can touch
//! their own one as they are, and of the others only rounded places. The checks look at how many
//! bytes a player is sent, at how far the ships on the screen are from the real ones, and at
//! what a player with a highest rate loses.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use collision::BoxWorld;
use net::probes::Probes;
use net::session::cells_msg::CellPlace;
use net::session::probes::conditions;
use net::session::server::CellAbout;
use sim::interest::{AddedInterest, Doors};
use sim::probe::{Checks, check};
use sim::{CraftPos, Seat, Snapshot, TickInput, Universe};
use sim_core::{CellId, InternId, SimId};
use sim_world::craft::{Course, CraftPilot, CraftState, CraftSystems, Helm, HelmSide, Tow, Wing};
use universe_host::host::{CellChange, Cells, Used};
use universe_host::probes::rig::{Begun, Rig};
use universe_host::view::{Asks, Viewer};

use crate::battle::line_up;
use crate::docks::level_of;
use crate::guns::{Fight, put_as};
use crate::squadron::board;
use crate::{CELL as SPACE, COURIER, Drive, TICKS_A_SECOND, vehicles};

const PLAYERS: u8 = 2;
/// The most cells that the host steps: the fight, the rooms of the players' ships, and parts of
/// the fight that go apart.
const MOST_CELLS: u16 = 6;
/// The two sides meet in this time.
const START_S: u32 = 12;
/// How long the bytes are counted.
const SECONDS: u32 = 8;
/// So often in a second the ships on the screens are compared with the real ones.
const LOOKS: u32 = 10;

/// The host's own cells. There is only open space, which the universe parts by itself.
pub(crate) struct OneSystem;

impl Cells for OneSystem {
    fn about(&mut self, cell: CellId) -> Option<CellAbout> {
        (cell == SPACE).then_some(CellAbout {
            place: CellPlace::Space { like: None },
            level: None,
        })
    }

    fn choose(
        &mut self,
        _: u64,
        _: &BTreeMap<CellId, Used>,
        _: &BTreeSet<CellId>,
    ) -> Vec<CellChange> {
        Vec::new()
    }

    fn failed(&mut self, _: CellId, _: &str) {}
}

/// What the players' screens showed.
#[derive(Debug, Default, Clone, Copy)]
struct Seen {
    /// How far the ships that a player only sees were from the real ones, in metres.
    most_m: f64,
    sum_m: f64,
    count: u32,
    /// All ships that were compared.
    ships: u32,
    /// Looks at which the player's own ship was not the host's own.
    own_differs: u32,
    /// The shots in the air, over all looks.
    shots: usize,
    looks: u32,
}

impl Seen {
    fn mean_m(&self) -> f64 {
        self.sum_m / f64::from(self.count.max(1))
    }
}

/// What a player got in a second.
#[derive(Debug, Clone, Copy)]
struct Rate {
    kb: f64,
    snapshots: f64,
}

struct Large {
    rig: Rig,
    /// The ships of the players.
    own: [SimId; PLAYERS as usize],
    /// The others, each with its systems before the fight.
    others: Vec<(SimId, CraftSystems)>,
}

impl Large {
    /// `ships` couriers, two of them with players.
    fn gather(ships: usize) -> Result<Self, String> {
        let catalog = Arc::new(vehicles()?);
        let space = level_of("void", BoxWorld::new(), &catalog);
        let mut drive = Drive::with_seats(space.clone(), true, PLAYERS)?;
        let mode = sim::UniverseMode::MultiCell {
            max_active_cells: MOST_CELLS,
        };
        (drive.universe.set_mode(mode)).map_err(|error| error.to_string())?;
        drive.universe.set_space_lives(true);
        // The recording has to begin with it.
        drive.universe.set_portals_wait(true);
        let own = [
            board(&mut drive, Seat(0), 0.0)?,
            board(&mut drive, Seat(1), 180.0)?,
        ];
        let mut fight = Fight { drive };
        let others = line_up(&mut fight, ships - own.len(), 0.0)?;
        let mut rig = Rig::begin(Begun {
            seats: PLAYERS,
            link: conditions(40, 5, 1, 1),
            universe: fight.drive.universe,
            levels: [(SPACE, space)].into(),
            cells: Box::new(OneSystem),
            added: AddedInterest::default(),
        });
        rig.gather(usize::from(PLAYERS));
        let mut large = Self { rig, own, others };
        for _ in 0..START_S {
            large.second(&mut [Seen::default(); PLAYERS as usize])?;
        }
        Ok(large)
    }

    /// One second of the fight. A ship that is out of action then gets all its points back, so
    /// the fight stays as large as it is.
    fn second(&mut self, seen: &mut [Seen; PLAYERS as usize]) -> Result<(), String> {
        for _ in 0..LOOKS {
            self.rig.run(1.0 / f64::from(LOOKS));
            for (player, seen) in seen.iter_mut().enumerate() {
                self.look(player, seen);
            }
        }
        let catalog = vehicles()?;
        let courier = catalog.vehicle(InternId::of(COURIER));
        let courier = courier.ok_or("there is no courier")?;
        let others = &self.others;
        self.rig.change(|universe| {
            for (id, whole) in others {
                let craft = universe.craft(*id);
                let systems = craft.as_ref().and_then(|craft| craft.systems.as_ref());
                if systems.is_none_or(|systems| !courier.is_disabled(Some(systems))) {
                    continue;
                }
                let cell = universe.entity_cell(*id);
                if let Some(cell) = cell.and_then(|cell| universe.cell_mut(cell)) {
                    let mend = |craft: &mut CraftState| craft.systems = Some(whole.clone());
                    (cell.sim_mut()).change_craft(*id, mend);
                }
            }
        });
        Ok(())
    }

    /// Compares the newest snapshots on a player's computer with the host's world.
    fn look(&self, player: usize, seen: &mut Seen) {
        let place = |world: &Snapshot, at: usize| -> Option<CraftPos> {
            Some(world.crafts[at].1.body.as_ref()?.body.pos)
        };
        seen.looks += 1;
        let cells = &self.rig.guests[player].client.cells.cells;
        for (cell, had) in cells {
            let Some(made) = had.ring.newest() else {
                continue;
            };
            let Some(real) = self.rig.world_at(*cell, made.state.tick) else {
                continue;
            };
            seen.shots += real.shots.len();
            for (at, (id, shown)) in made.shown.crafts.iter().enumerate() {
                let Ok(there) = real.crafts.binary_search_by_key(id, |(id, _)| *id) else {
                    continue;
                };
                seen.ships += 1;
                if *id == self.own[player] {
                    seen.own_differs += u32::from(*shown != real.crafts[there].1);
                    continue;
                }
                let both = place(&made.shown, at).zip(place(real, there));
                let Some((a, b)) = both.filter(|(a, b)| a != b) else {
                    continue;
                };
                let way = a.minus(b).map(f64::from);
                let off = way.iter().map(|part| part * part).sum::<f64>().sqrt();
                seen.most_m = seen.most_m.max(off);
                seen.sum_m += off;
                seen.count += 1;
            }
        }
    }

    /// The fight goes on for `SECONDS`.
    fn measure(&mut self) -> Result<[(Rate, Seen); PLAYERS as usize], String> {
        let counts = |rig: &Rig| {
            [0, 1].map(|seat| {
                let view = rig.connection(seat);
                view.map_or([0, 0], |view| [view.link.bytes_sent, view.stats.snapshots])
            })
        };
        let mut seen = [Seen::default(); PLAYERS as usize];
        let before = counts(&self.rig);
        for _ in 0..SECONDS {
            self.second(&mut seen)?;
        }
        let after = counts(&self.rig);
        Ok([0, 1].map(|player| {
            let a_second = |what: usize| {
                (after[player][what] - before[player][what]) as f64 / f64::from(SECONDS)
            };
            let rate = Rate {
                kb: a_second(0) / 1_000.0,
                snapshots: a_second(1),
            };
            (rate, seen[player])
        }))
    }

    /// Checks the session as every session of cells, and ends it.
    fn end(mut self, is_right: bool, said: &str) -> Result<String, String> {
        // The host sends differences to a keyframe before the player's computer has it.
        for guest in &mut self.rig.guests {
            guest.client.cells.errors.remove("no baseline");
        }
        let said = format!("{said}. {}", self.rig.times());
        let mut probes = Probes::default();
        (self.rig).end(&mut probes, "a large fight", "", is_right, &said);
        let probe = probes.list.pop().ok_or("the session was not checked")?;
        check(probe.pass, probe.detail)
    }
}

fn say(rate: &Rate, seen: &Seen) -> String {
    format!(
        "{:.1} KB/s in {:.1} snapshots, {} of {} ships only seen and {:.2} m off on average, {:.2} m at most, with {} shots in the air",
        rate.kb,
        rate.snapshots,
        seen.count / seen.looks.max(1),
        seen.ships / seen.looks.max(1),
        seen.mean_m(),
        seen.most_m,
        seen.shots / seen.looks.max(1) as usize,
    )
}

/// `ships` ships fight, and no player is sent more than `most` KB/s.
fn fight_of(ships: usize, most: f64) -> Result<String, String> {
    let mut large = Large::gather(ships)?;
    let found = large.measure()?;
    let is_right = found.iter().all(|(rate, seen)| {
        rate.kb < most
            && rate.snapshots > 55.0
            && seen.count * 2 > seen.ships
            && seen.own_differs == 0
            && seen.most_m < 5.0
    });
    let said = found.each_ref().map(|(rate, seen)| say(rate, seen));
    large.end(is_right, &format!("Each second: {}", said.join(". Then: ")))
}

/// A player has a highest rate that is lower than what the fight needs.
fn highest_rate() -> Result<String, String> {
    let mut large = Large::gather(64)?;
    let free = large.measure()?;
    // Less than everything, but enough for what is exact.
    let most = free[0].0.kb * 0.85;
    (large.rig.server).set_highest_rate(Seat(0), Some((most * 1_000.0) as u64));
    large.second(&mut [Seen::default(); PLAYERS as usize])?;
    let limited = large.measure()?;
    // A ship can wait about a second for its next place now. A ship that turns is then farther
    // away from the host's than what the rig allows.
    let faults = &mut large.rig.guests[0].seen.faults;
    faults.remove("a craft far from the host's");
    let [(rate, seen), (other, _)] = &limited;
    let is_right = rate.kb <= most * 1.02
        && rate.snapshots > free[0].0.snapshots * 0.9
        && seen.own_differs == 0
        && seen.mean_m() > free[0].1.mean_m()
        && seen.mean_m() < 5.0
        && seen.most_m < 150.0
        && other.kb > free[1].0.kb * 0.7;
    let said = format!(
        "Without a limit: {}. With {most:.1} KB/s: {}. The other player got {:.1} KB/s before and {:.1} KB/s then",
        say(&free[0].0, &free[0].1),
        say(rate, seen),
        free[1].0.kb,
        other.kb
    );
    large.end(is_right, &said)
}

pub(crate) fn snapshots(universe: &mut Universe) -> BTreeMap<CellId, Arc<Snapshot>> {
    let cells = universe.active_cell_ids().into_iter();
    cells
        .filter_map(|id| Some((id, Arc::new(universe.cell_mut(id)?.snapshot()))))
        .collect()
}

/// The ships near `own` of which the first player gets only rounded places.
fn only_seen(universe: &mut Universe, own: SimId) -> Result<Vec<SimId>, String> {
    let home = universe.entity_cell(own).ok_or("the ship is nowhere")?;
    let snapshots = snapshots(universe);
    let doors = Doors::of(universe);
    let seen = doors.interest(Seat(0), &snapshots, &AddedInterest::default());
    let space = seen.cells.iter().find(|cell| cell.cell == home);
    let space = space.ok_or("the player does not see the fight")?;
    Ok(space.drawn.iter().map(|craft| craft.id).collect())
}

/// Two crafts with a tow line between them pull at each other, so the player's computer needs
/// both as they are.
fn on_a_line() -> Result<String, String> {
    let mut large = Large::gather(64)?;
    let own = large.own[0];
    let found = large.rig.change(|universe| -> Result<_, String> {
        let before = only_seen(universe, own)?;
        let [one, two] = *before.first_chunk().ok_or("every ship is close")?;
        let mut holds = |from: SimId, to: SimId| -> Result<(), String> {
            let cell = universe.entity_cell(from).ok_or("a ship is nowhere")?;
            let cell = universe.cell_mut(cell).ok_or("its cell does not run")?;
            (cell.sim_mut()).change_craft(from, |craft| craft.tow = Some(Tow { craft: to }));
            Ok(())
        };
        holds(own, one)?;
        holds(two, own)?;
        let after = only_seen(universe, own)?;
        Ok((
            before.len(),
            [one, two].map(|craft| !after.contains(&craft)),
        ))
    });
    let (count, exact) = found?;
    let said = format!(
        "{count} ships were only seen at first. The one that the player's ship tows is sent as it is: {}. So is the one that tows the player's ship: {}",
        exact[0], exact[1]
    );
    large.end(exact == [true, true], &said)
}

/// The ships that the player `seat` may not know of, and those whose goods the player may not know
/// of, by rising number.
pub(crate) fn secrets(
    universe: &Universe,
    now: &BTreeMap<CellId, Arc<Snapshot>>,
    (seat, by_sensors): (Seat, bool),
) -> [Vec<SimId>; 2] {
    let added = AddedInterest {
        by_sensors,
        ..AddedInterest::default()
    };
    let of = Doors::of(universe).interest(seat, now, &added);
    [of.hidden, of.sealed].map(|set| set.iter().copied().collect())
}

/// The goods of a ship stay unknown until the scan, also when a gunner aims a missile at the ship
/// or a tow line holds it.
fn goods_of_a_target() -> Result<String, String> {
    let catalog = Arc::new(vehicles()?);
    let space = level_of("void", BoxWorld::new(), &catalog);
    let mut drive = Drive::with_seats(space, true, PLAYERS)?;
    let own = board(&mut drive, Seat(0), 0.0)?;
    let body = drive.universe.craft(own).and_then(|craft| craft.body);
    let middle = body.ok_or("the ship is gone")?.body.pos.metres_f32();
    let at = [middle[0], middle[1] + 3_000.0, middle[2]];
    let trader = put_as(&mut drive, COURIER, at, (0.0, [0.0; 3]), |craft| {
        if let Some(stats) = &mut craft.stats {
            stats.load.cargo_kg = 900.0;
        }
    })?;
    for _ in 0..TICKS_A_SECOND {
        drive.tick(&TickInput::default());
    }
    let mut change = |change: fn(&mut CraftState, SimId)| -> Result<_, String> {
        let cell = drive.universe.cell_mut(SPACE).ok_or("no cell")?;
        (cell.sim_mut()).change_craft(own, |craft| change(craft, trader));
        let now = snapshots(&mut drive.universe);
        Ok(secrets(&drive.universe, &now, (Seat(0), true)))
    };
    let seen = [
        change(|_, _| {})?,
        change(|own, trader| {
            let seats = own.seats.iter_mut().flat_map(|seats| &mut seats.0);
            seats.for_each(|seat| seat.lock = Some(trader));
        })?,
        change(|own, trader| {
            let seats = own.seats.iter_mut().flat_map(|seats| &mut seats.0);
            seats.for_each(|seat| seat.lock = None);
            own.tow = Some(Tow { craft: trader });
        })?,
    ];
    let is_right = seen.iter().all(|seen| *seen == [vec![], vec![trader]]);
    check(
        is_right,
        format!(
            "the hidden ships and those with unknown goods, for a ship that was found, that a gunner aims at and that is towed: {seen:?}"
        ),
    )
}

/// The table of the hidden ships is read again in the tick in which a new ship comes, and only
/// when the players are sent no more than their sensors know.
fn new_ships() -> Result<String, String> {
    let catalog = Arc::new(vehicles()?);
    let space = level_of("void", BoxWorld::new(), &catalog);
    let mut drive = Drive::with_seats(space, true, PLAYERS)?;
    let own = board(&mut drive, Seat(0), 0.0)?;
    let body = drive.universe.craft(own).and_then(|craft| craft.body);
    let middle = body.ok_or("the ship is gone")?.body.pos.metres_f32();
    let mut viewers = [true, false].map(|by_sensors| {
        let added = AddedInterest {
            by_sensors,
            ..AddedInterest::default()
        };
        let asks = Asks {
            seats: vec![Seat(0)],
            added: Arc::new(added),
            ..Asks::default()
        };
        (Viewer::default(), asks)
    });
    let mut seen = Vec::new();
    let mut new = None;
    for nth in 0..4 {
        if nth == 2 {
            let at = [middle[0], middle[1] + 12_000.0, middle[2]];
            new = Some(put_as(&mut drive, COURIER, at, (0.0, [0.0; 3]), |_| {})?);
        }
        drive.tick(&TickInput::default());
        let now = snapshots(&mut drive.universe);
        seen.push(viewers.each_mut().map(|(viewer, asks)| {
            let view = viewer.look(&mut drive.universe, &now, false, asks);
            view.interest
                .map(|of| of[0].hidden.iter().copied().collect::<Vec<_>>())
        }));
    }
    let new = new.ok_or("no ship came")?;
    check(
        seen == [
            [Some(vec![]), None],
            [None, None],
            [Some(vec![new]), None],
            [None, None],
        ],
        format!(
            "the hidden ships that were read in four ticks, with the switch and without it, when {new:?} came in the third one: {seen:?}"
        ),
    )
}

/// The host sends only what the sensors know. One ship is too far away for them. Two others have
/// goods, and only the closer one of them has been scanned. The player knows everything about the
/// own squad, and knows the ship of an order to the helm.
fn by_sensors() -> Result<String, String> {
    const GOODS_KG: f32 = 900.0;
    let catalog = Arc::new(vehicles()?);
    let space = level_of("void", BoxWorld::new(), &catalog);
    let mut drive = Drive::with_seats(space.clone(), true, PLAYERS)?;
    drive.universe.set_portals_wait(true);
    let own = board(&mut drive, Seat(0), 0.0)?;
    board(&mut drive, Seat(1), 180.0)?;
    let body = drive.universe.craft(own).and_then(|craft| craft.body);
    let middle = body.ok_or("the ship is gone")?.body.pos.metres_f32();
    let mut trader = |beside_m: f32| {
        let at = [middle[0], middle[1] + beside_m, middle[2]];
        put_as(&mut drive, COURIER, at, (0.0, [0.0; 3]), |craft| {
            if let Some(stats) = &mut craft.stats {
                stats.load.cargo_kg = GOODS_KG;
            }
        })
    };
    let [close, near, far] = [trader(-900.0)?, trader(3_000.0)?, trader(12_000.0)?];
    // The sensors need 5 seconds for a scan.
    for _ in 0..7 * TICKS_A_SECOND {
        drive.tick(&TickInput::default());
    }

    // What the table of the first player says.
    let added = |by_sensors| AddedInterest {
        by_sensors,
        ..AddedInterest::default()
    };
    let mut now = snapshots(&mut drive.universe);
    let doors = Doors::of(&drive.universe);
    let table = |now: &BTreeMap<CellId, Arc<Snapshot>>, by_sensors| {
        let of = doors.interest(Seat(0), now, &added(by_sensors));
        [of.hidden, of.sealed].map(|set| set.iter().copied().collect::<Vec<_>>())
    };
    let found = [table(&now, false), table(&now, true)];
    let after = |ship: SimId, change: &dyn Fn(&mut CraftState)| {
        let mut now = now.clone();
        let there = Arc::make_mut(now.get_mut(&SPACE)?);
        let at = there.crafts.binary_search_by_key(&ship, |(id, _)| *id);
        change(&mut there.crafts[at.ok()?].1);
        Some(table(&now, true))
    };
    let follows = |craft: &mut CraftState| {
        craft.pilot = Some(CraftPilot {
            wing: Some(Wing {
                leader: own,
                slot: 1,
                formation: InternId::NONE,
            }),
            ..CraftPilot::default()
        });
    };
    let steers = |to: SimId| {
        move |craft: &mut CraftState| {
            craft.helm = Some(Helm {
                course: Course::Keep {
                    to,
                    side: HelmSide::Front,
                    far_m: 1_000,
                },
                speed: 0,
                is_let_go: true,
            });
        }
    };
    let of_crew = [
        after(far, &follows),
        after(near, &follows),
        after(own, &steers(far)),
        after(own, &steers(near)),
    ];
    let is_known = of_crew
        == [
            Some([vec![], vec![near]]),
            Some([vec![far], vec![]]),
            Some([vec![], vec![near, far]]),
            Some([vec![far], vec![near]]),
        ];
    let there = now.get_mut(&SPACE).ok_or("the cell is not active")?;
    Arc::make_mut(there).contacts.clear();
    let [blind, _] = table(&now, true);
    let is_table = found == [[vec![], vec![]], [vec![far], vec![near]]]
        && [near, far].iter().all(|ship| blind.contains(ship))
        && !blind.contains(&close);

    // What gets to the computers of the players.
    let mut rig = Rig::begin(Begun {
        seats: PLAYERS,
        link: conditions(40, 5, 1, 1),
        universe: drive.universe,
        levels: [(SPACE, space)].into(),
        cells: Box::new(OneSystem),
        added: added(true),
    });
    // The rig looks for the number of the hidden ship in everything that a player has.
    for _ in 0..PLAYERS {
        let guest = rig.join();
        rig.guests[guest].seen.hidden = [far].into();
    }
    rig.gather(0);
    rig.run(3.0);
    let goods = |world: &Snapshot| {
        [close, near, far].map(|ship| {
            let at = world
                .crafts
                .binary_search_by_key(&ship, |(id, _)| *id)
                .ok()?;
            Some(world.crafts[at].1.stats?.load.cargo_kg)
        })
    };
    let newest = (rig.guests[0].client.cells.cells.get(&SPACE)).and_then(|had| had.ring.newest());
    let newest = newest.ok_or("the player has no snapshot")?;
    let (shown, tick) = (goods(&newest.shown), newest.state.tick);
    let real = rig.world_at(SPACE, tick).map(goods);
    let all = Some(GOODS_KG);
    let is_right =
        is_table && is_known && shown == [all, Some(0.0), None] && real == Some([all; 3]);
    let said = format!(
        "Without the switch the hidden ships and those with unknown goods were {:?}, and with it {:?}. With the far or the near ship in the squad, and with an order to the helm about the far or the near ship, they were {of_crew:?}. Without a contact {blind:?} were hidden. The goods of the scanned, the found and the unknown ship on the player's computer: {shown:?}, and on the host: {real:?}",
        found[0], found[1]
    );
    let mut probes = Probes::default();
    rig.end(&mut probes, "what the sensors know", "", is_right, &said);
    let probe = probes.list.pop().ok_or("the session was not checked")?;
    check(probe.pass, probe.detail)
}

/// The probe group `far ships`.
pub fn probes() -> Checks {
    vec![
        ("64 ships need less than 100 KB/s", fight_of(64, 100.0)),
        ("300 ships need less than 150 KB/s", fight_of(300, 150.0)),
        (
            "a player with a highest rate loses the far ships first",
            highest_rate(),
        ),
        ("both ends of a tow line", on_a_line()),
        ("ships and goods that the sensors do not know", by_sensors()),
        ("goods of a ship that a gunner aims at", goods_of_a_target()),
        ("new ships that the sensors do not know", new_ships()),
    ]
}
