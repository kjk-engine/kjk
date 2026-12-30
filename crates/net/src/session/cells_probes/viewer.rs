//! One cell on its way from the host to one client, for the probes: the rows
//! that the host chooses, the bytes, and the snapshots that the client
//! rebuilds. What the client is shown is compared with the host's own world
//! (`Past`) and not with the view that the host made, so a view that is wrong
//! itself is found too.

use std::collections::BTreeMap;
use std::sync::Arc;

use sim::components::ComponentSection;
use sim::{Seat, SimId, Snapshot, TickInput};

use crate::codec::{CELL_RING, CellRebuilt, CellState, ClientRing, Pick, RowCache, encode_state};
use crate::session::cells_rows::{CellRows, Estimates, OWN_BYTES, Skips, Wish, choose_rows};
use crate::session::msg::{Payload, put_cell_seats};
use crate::wire::WireError;

/// How many metres a craft that a player only sees can be from its real place on each axis, within
/// `NEAR_M` metres of the player and farther away. Far places are 192 ms apart, and 384 ms when one
/// is lost. A craft that starts its engines after a place is about 5 m farther by then.
const MOST_OFF_M: [f32; 2] = [5.0, 10.0];
const NEAR_M: f32 = 8_000.0;
/// A craft whose speed changes by more than this many m/s from one snapshot of the host to the next
/// has hit something. Engines change it by less than 2 m/s in that time.
const HIT_M_S: f32 = 10.0;
/// How many ticks before a snapshot the newest place in it can be from, when one place is lost.
const OLD_PLACE_TICKS: u64 = 48;

/// The epoch of every cell here.
pub const EPOCH: u16 = 1;

/// The host's world of one cell in the ticks that it sent.
#[derive(Default)]
pub struct Past(BTreeMap<u64, (CellState, Snapshot)>);

impl Past {
    pub fn add(&mut self, state: CellState, mut snapshot: Snapshot) {
        // A creature's mind notes this for the rest of its step only, so no
        // snapshot has it in its bytes.
        for entity in &mut snapshot.entities {
            if let Some(fighter) = &mut entity.fighter {
                fighter.mind.pace.swing_began = false;
            }
        }
        self.0.insert(state.tick, (state, snapshot));
    }

    /// Forgets what is older than `tick`, but not the world of `keep`.
    pub fn forget(&mut self, tick: u64, keep: u64) {
        self.0.retain(|at, _| *at >= tick || *at == keep);
    }

    /// The world at `tick`.
    pub fn at(&self, tick: u64) -> Option<&(CellState, Snapshot)> {
        self.0.get(&tick)
    }

    /// The states, by rising tick.
    pub fn states(&self) -> impl Iterator<Item = &CellState> {
        self.0.values().map(|(state, _)| state)
    }

    /// How many metres on each axis the hits of the craft `id` shortly before `tick` have moved it
    /// away from where it would be without them. A player who has only an older place of the craft
    /// cannot know of a hit yet.
    fn knocked_m(&self, id: SimId, tick: u64) -> [f32; 3] {
        let speeds = (self.0.range(tick.saturating_sub(OLD_PLACE_TICKS)..=tick))
            .filter_map(|(at, (_, world))| Some((*at, craft_body(world, id)?.vel)));
        let mut moved = [0.0; 3];
        let mut before: Option<[f32; 3]> = None;
        for (at, speed) in speeds {
            if let Some(before) = before {
                let change = [0, 1, 2].map(|axis| (speed[axis] - before[axis]).abs());
                if change.iter().map(|part| part * part).sum::<f32>() > HIT_M_S * HIT_M_S {
                    // The hit was at some time since the snapshot before this one.
                    let since_s = (tick - at + 2) as f32 / sim::TICK_HZ as f32;
                    moved = [0, 1, 2].map(|axis| moved[axis] + change[axis] * since_s);
                }
            }
            before = Some(speed);
        }
        moved
    }

    /// What is wrong in a snapshot that a client rebuilt. `hidden` are the
    /// entities that the client may not know of. Rows with a state from before
    /// `from` are not compared: in the classic form a session with more than 4
    /// seats does not say which rows are old. `seat` is the client's.
    pub fn faults(
        &self,
        made: &CellRebuilt,
        from: u64,
        seat: Option<Seat>,
        hidden: impl Fn(SimId) -> bool,
    ) -> Vec<&'static str> {
        let mut faults = Vec::new();
        let mut fault = |what, is: bool| {
            if is && !faults.contains(&what) {
                faults.push(what);
            }
        };
        let now = self.0.get(&made.state.tick).map(|(_, world)| world);
        let sections = now.map_or(&[][..], |world| &world.mod_components);
        fault("a tick that the host did not send", now.is_none());
        let state = self.0.get(&made.state.tick).map(|(state, _)| state);
        fault(
            "another place of the cell than the host's",
            state.is_some_and(|state| state.frame != made.state.frame),
        );
        fault(
            "a list of components that the host does not have",
            (made.snapshot.mod_components.iter())
                .any(|section| !sections.iter().any(|here| same_name(here, section))),
        );
        let host = self.0.get(&made.state.tick);
        let eye = (now.zip(seat)).and_then(|(world, seat)| Some(world.body(seat)?.position));
        for (at, row) in made.state.parts.entities.iter().enumerate() {
            fault("a hidden entity", hidden(row.id));
            if let Some((state, world)) = host
                && keeps_body(&made.state, state, row.id)
            {
                // A craft that the player only sees has a rounded place.
                let is_followed = !Arc::ptr_eq(&made.shown, &made.snapshot);
                let real = craft_at(world, row.id);
                let off = craft_at(&made.shown, row.id)
                    .zip(real)
                    .map(|(shown, real)| shown.minus(real).map(f32::abs));
                let is_near = real.zip(eye).is_some_and(|(real, eye)| {
                    let at = real.metres_f32();
                    let way = [0, 1, 2].map(|axis| (at[axis] - eye[axis]).powi(2));
                    way.iter().sum::<f32>() <= NEAR_M * NEAR_M
                });
                let most = MOST_OFF_M[usize::from(!is_near)];
                let is_far = |off: [f32; 3], knocked: [f32; 3]| {
                    !(off.iter().zip(knocked)).all(|(way, knocked)| *way < most + knocked)
                };
                fault(
                    "a craft far from the host's",
                    is_followed
                        && off.is_none_or(|off| {
                            is_far(off, [0.0; 3])
                                && is_far(off, self.knocked_m(row.id, made.state.tick))
                        }),
                );
                continue;
            }
            let since = made.state.since(at);
            if since < from {
                continue;
            }
            let then = self.0.get(&since);
            let host = then.and_then(|(state, world)| {
                let rows = &state.parts.entities;
                let at = rows.binary_search_by_key(&row.id, |row| row.id).ok()?;
                Some((&rows[at], world))
            });
            let Some((host, world)) = host else {
                fault("an entity that the host did not have", true);
                continue;
            };
            fault(
                "another state than the host's",
                host.hot != row.hot || host.cold != row.cold,
            );
            for section in sections {
                let shown = value(&made.snapshot, section, row.id);
                fault(
                    "another component than the host's",
                    shown != value(world, section, row.id),
                );
            }
            let drawn = made.newest(row.id);
            let truth = drawn.and_then(|(tick, _)| {
                let world = &self.0.get(&tick)?.1;
                world.entities.iter().find(|entity| entity.id == row.id)
            });
            fault(
                "drawn in another state than the host's",
                drawn.is_none() || truth != drawn.map(|(_, entity)| entity),
            );
        }
        faults
    }
}

/// Whether the client's state of the craft `id` has an older body than the host's `state`.
fn keeps_body(made: &CellState, state: &CellState, id: SimId) -> bool {
    let [made, state] = [made, state].map(|state| {
        let crafts = &state.parts.crafts;
        let at = crafts.binary_search_by_key(&id, |craft| craft.id).ok()?;
        Some(&crafts[at].hot)
    });
    made.zip(state).is_some_and(|(made, state)| made != state)
}

fn craft_at(snapshot: &Snapshot, id: SimId) -> Option<sim::CraftPos> {
    Some(craft_body(snapshot, id)?.pos)
}

fn craft_body(snapshot: &Snapshot, id: SimId) -> Option<&sim::craft::RigidState> {
    let at = (snapshot.crafts).binary_search_by_key(&id, |(id, _)| *id);
    Some(&snapshot.crafts[at.ok()?].1.body.as_ref()?.body)
}

fn same_name(a: &ComponentSection, b: &ComponentSection) -> bool {
    (&a.mod_id, &a.component_id) == (&b.mod_id, &b.component_id)
}

/// The value of an entity in the section of `snapshot` with the name of
/// `section`.
fn value<'a>(snapshot: &'a Snapshot, section: &ComponentSection, id: SimId) -> Option<&'a [u8]> {
    let mut sections = snapshot.mod_components.iter();
    let rows = &sections.find(|here| same_name(here, section))?.rows;
    let at = rows.binary_search_by_key(&id, |(id, _)| *id).ok()?;
    Some(&rows[at].1)
}

/// A view and what follows it, as a client reads it.
pub fn bytes_of<'a>(
    view: &'a CellState,
    base: Option<&'a CellState>,
    cache: &mut RowCache<'a>,
) -> Vec<u8> {
    let mut bytes = Vec::new();
    encode_state(view, base, cache, &mut bytes);
    let nobody = TickInput::default();
    put_cell_seats(&mut bytes, &nobody, &nobody, None, view.waiting(), &[]);
    bytes
}

/// Reads what `bytes_of` wrote: the snapshot and the rows that wait.
pub fn read(tick: u64, bytes: &[u8]) -> Result<(Payload<'_>, Vec<u32>), WireError> {
    let payload = Payload::read_cell(EPOCH, tick, bytes)?;
    let (_, waiting) = payload.read_behind(&TickInput::default())?;
    Ok((payload, waiting))
}

/// What a client saw of one cell.
#[derive(Debug, Default)]
pub struct Found {
    /// What was wrong, and in how many snapshots.
    pub faults: BTreeMap<&'static str, u32>,
    /// Rows that waited, in all snapshots together.
    pub waited: usize,
    /// The oldest state that a player was shown, and the oldest one that a
    /// snapshot had, in ticks.
    pub oldest_shown: u64,
    pub oldest_row: u64,
}

/// What the host keeps of one cell for one client, and that client.
pub struct Lane {
    cell: u32,
    skips: Skips,
    /// What was sent, by tick.
    pub views: BTreeMap<u64, CellState>,
    pub client: ClientRing<CellRebuilt>,
    /// The tick of the state in which each entity was shown last.
    shown: BTreeMap<SimId, u64>,
    pub found: Found,
}

impl Lane {
    pub fn new(cell: u32) -> Lane {
        Lane {
            cell,
            skips: Skips::default(),
            views: BTreeMap::new(),
            client: ClientRing::new(EPOCH, CELL_RING),
            shown: BTreeMap::new(),
            found: Found::default(),
        }
    }

    fn fault(&mut self, what: &'static str) {
        *self.found.faults.entry(what).or_default() += 1;
    }

    /// The client gets what was sent of `tick`. `past` is the cell's world on
    /// the host.
    pub fn receive(
        &mut self,
        tick: u64,
        bytes: &[u8],
        past: &Past,
        hidden: impl Fn(SimId) -> bool,
    ) -> Option<&CellRebuilt> {
        let Ok((payload, waiting)) = read(tick, bytes) else {
            self.fault("not read");
            return None;
        };
        let made = (self.client).receive_cell(self.cell, payload.header, payload.packed, &waiting);
        let made = match made {
            Ok(made) => made.clone(),
            Err(error) => {
                self.fault(error.kind());
                return None;
            }
        };
        self.found.waited += waiting.len();
        let mut back = false;
        for (at, row) in made.state.parts.entities.iter().enumerate() {
            let old = tick - made.state.since(at);
            self.found.oldest_row = self.found.oldest_row.max(old);
            if let Some((state, _)) = made.newest(row.id) {
                self.found.oldest_shown = self.found.oldest_shown.max(tick - state);
                back |= (self.shown.insert(row.id, state)).is_some_and(|before| before > state);
            }
        }
        if back {
            self.fault("an entity went back to an older state");
        }
        for what in past.faults(&made, 0, None, hidden) {
            self.fault(what);
        }
        self.client.get(tick)
    }
}

/// One send. `cells` are the player's cells, the one of the body first. Each
/// has its newest state and the tick of the view that the client confirmed.
/// Returns the bytes for each client and the rows that were chosen.
pub fn send(
    lanes: &mut [Lane],
    cells: &[(&CellState, Option<u64>)],
    wish: impl Fn(usize, SimId) -> Wish,
) -> Vec<(Vec<u8>, Vec<Pick>)> {
    let mut rows: Vec<CellRows> = (lanes.iter_mut().zip(cells).enumerate())
        .map(|(cell, (lane, (now, base)))| CellRows {
            own: cell == 0,
            now,
            base: base.and_then(|tick| lane.views.get(&tick)),
            wishes: (now.parts.entities.iter())
                .map(|row| wish(cell, row.id))
                .collect(),
            skips: &mut lane.skips,
        })
        .collect();
    let chosen = choose_rows(&mut rows, OWN_BYTES[0], &mut Estimates::default());
    let views: Vec<CellState> = (rows.iter().zip(&chosen))
        .map(|(cell, picks)| cell.now.view(cell.base, picks, None))
        .collect();
    let mut cache = RowCache::default();
    let bytes: Vec<Vec<u8>> = (rows.iter().zip(&views))
        .map(|(cell, view)| bytes_of(view, cell.base, &mut cache))
        .collect();
    drop(cache);
    drop(rows);
    for (lane, view) in lanes.iter_mut().zip(views) {
        lane.views.insert(view.tick, view);
    }
    bytes.into_iter().zip(chosen).collect()
}
