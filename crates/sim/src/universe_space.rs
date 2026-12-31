//! When the cells of open space meet, part and end.
//!
//! A cell in open space is a bubble around a group of ships, and not a fixed box.
//! Two groups that meet come into one cell. A group that flies away from another
//! gets a cell of its own. A cell that no player needs is stored, and it comes
//! back when a ship comes close to where its ships are. It also comes back when a player is in an
//! area that one of its ships is docked at (`crate::universe_ports`). The host can keep the cell of a ship
//! active ([`crate::action::HostOrder::KeepActive`]). The numbers are in
//! `data/rules/space.toml`.
//!
//! All of it happens at the end of a tick, once a second, and it follows from the
//! crafts and from [`SpaceLife`] alone. A replay does the same without being told.
//! Every craft and every character keeps its number, its place in the universe and
//! its velocity, so nothing on a screen moves.
//!
//! In a session, the ships wait until the clients of their players have the other
//! cell, but not for long. The universe says early which cell a player will be in
//! ([`Universe::coming_cells`]), and the host sends it.
//!
//! Only a cell of the kind `Space` that has nothing built in it takes part
//! ([`Level::is_open_space`]).

use std::collections::{BTreeMap, BTreeSet};

use bevy_ecs::prelude::{Has, With, Without};
use bevy_ecs::query::Allow;
use sim_core::universe::{CellFrame, CrossingEntry, FRAME_STEP_MM, FrameMotion};
use sim_core::{CellId, CellKind, CraftPos, InternId, SimId};
use sim_world::craft::{
    Attached, CraftBody, CraftMissile, CraftPilot, CraftShots, Helm, Seats, Tow,
};
use sim_world::travel::Refusal;
use sim_world::{Avatar, Away, Id};

use crate::cell_world::CellWorld;
use crate::handoff::HandoffMarks;
use crate::input::Seat;
use crate::kept::KeepsQueries as _;
use crate::universe::Universe;
use crate::universe_encounters::Scenes;
use crate::universe_ports::AtGate;
use crate::universe_riders::Riders;
use crate::universe_story_ships::StoryShip;
use crate::universe_traffic::Skyways;
use crate::universe_travel::Journeys;
use crate::wire::{DecodeError, Reader, Writer};
use crate::world::{Level, RuleBookRes, WorldConfig};

/// The number that a crossing between two cells of open space has in the place of
/// a portal's.
pub const THROUGH_SPACE: u32 = u32::MAX - 1;

/// The numbers of the cells that a universe makes by itself begin here. A host
/// gives smaller numbers to the cells that it makes.
pub const FIRST_OWN_CELL: u32 = 1 << 30;

/// How often the universe looks at its cells in open space.
pub(crate) const LOOKS_MS: u64 = 1_000;

/// A place in the frame of a cell's parent, in millimetres.
pub(crate) type Place = [i64; 3];

/// What the universe remembers of its cells in open space.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SpaceLife {
    /// Off in every game that no host turned it on for.
    pub on: bool,
    /// How many cells the universe has made by itself. No number is given twice,
    /// because the random numbers of a cell follow from its number.
    made: u32,
    /// The cells that the universe made, each with the host's cell that it is
    /// like. Both have the same level.
    like: BTreeMap<CellId, CellId>,
    /// Since when the groups in a cell are apart, in milliseconds of the
    /// universe's clock.
    apart: BTreeMap<CellId, u64>,
    /// Since when no player needs a cell.
    pub(crate) unused: BTreeMap<CellId, u64>,
    /// The cells that the universe stored.
    asleep: BTreeMap<CellId, Asleep>,
    /// The ships whose cells the host keeps active.
    kept: BTreeSet<SimId>,
    /// The ships that will go from the first cell into the second.
    coming: BTreeMap<(CellId, CellId), Coming>,
    /// The ships that travel, and where in the galaxy the cells are.
    pub(crate) journeys: Journeys,
    /// The star systems and the sites that other universes of the server have, each with the
    /// number of that universe.
    pub(crate) elsewhere: BTreeMap<InternId, u16>,
    /// What went to other universes of the server, and what came from them.
    pub(crate) handoffs: HandoffMarks,
    /// The ships that fly on their own.
    pub(crate) skyways: Skyways,
    /// The ships at the points of interest.
    pub(crate) scenes: Scenes,
    /// The insides of ships that the universe made, each with the record of its ship
    /// (`crate::universe_insides`).
    pub(crate) rooms: BTreeMap<CellId, InternId>,
    /// The ships whose inside is an area of the game that does not run yet, each with the name
    /// of the module. Nobody can stand up from a seat of such a ship.
    pub(crate) awaited: BTreeMap<SimId, String>,
    /// The modules that ships need now, because they are the insides of the ships.
    pub(crate) areas: BTreeSet<String>,
    /// The modules inside of ships that the host could not load.
    pub(crate) missing: BTreeSet<String>,
    /// The ships at a port of a station that leads into an area. It follows from the crafts, so
    /// it is not saved.
    pub(crate) at_ports: BTreeMap<SimId, AtGate>,
    /// The players who were told that the port of their ship is shut, each with that ship. They
    /// are still in front of the port. After a save they are told again.
    pub(crate) before_shut: BTreeSet<(SimId, Seat)>,
    /// What the crew of each ship that waits above an area was told last about why it cannot
    /// land. After a save they are told again.
    pub(crate) waits_told: BTreeMap<SimId, Refusal>,
    /// The areas for ships that the host could not load, in small letters. The host is asked for
    /// them again after a load, so they are not saved. No order of a player and no journey follows
    /// from them, because a recording can begin with a saved universe.
    pub(crate) no_areas: BTreeSet<String>,
    /// The ships that the story of the game has, each under its record
    /// (`crate::universe_story_ships`).
    pub(crate) story_ships: BTreeMap<InternId, StoryShip>,
    /// The stored areas with a ship that the story has somewhere else now. The ship goes there
    /// when the area runs. The universe finds them out again each time, so they are not saved.
    pub(crate) sought: BTreeSet<String>,
}

/// Ships that will go into another cell soon.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Coming {
    /// Since when the players' clients are told of the other cell.
    since: u64,
    /// The first of the ships. The other cell is for its group.
    lead: SimId,
    /// The players who go along.
    seats: BTreeSet<Seat>,
    /// How many millimetres the ships still have to come closer to the others.
    left_mm: u64,
}

/// A stored cell in open space.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct Asleep {
    /// Where its ships are in its own frame, and whether each of them is a big one. A
    /// ship that comes close wakes the cell.
    ships: Vec<(CraftPos, bool)>,
    /// The cells whose origin followed one of its ships, such as the inside of a
    /// ship. They follow it again when the cell is back.
    followers: Vec<(CellId, SimId)>,
    /// The names of the areas behind the ports of its stations where a ship is. A player who
    /// comes into one of them wakes the cell.
    areas: BTreeSet<String>,
}

impl SpaceLife {
    /// Everything, for a save.
    pub(crate) fn encode(&self, out: &mut Writer) {
        self.encode_cells(out);
        self.skyways.encode(out);
        self.scenes.encode(out);
    }

    /// What two universes that are equal have in common, for the hash of a tick.
    pub(crate) fn encode_facts(&self, out: &mut Writer) {
        self.encode_cells(out);
        self.skyways.encode_facts(out);
        self.scenes.encode(out);
    }

    fn encode_cells(&self, out: &mut Writer) {
        out.u8(u8::from(self.on));
        out.u32(self.made);
        out.u32(self.like.len() as u32);
        for (own, hosts) in &self.like {
            out.u32(own.0);
            out.u32(hosts.0);
        }
        for times in [&self.apart, &self.unused] {
            out.u32(times.len() as u32);
            for (cell, since) in times {
                out.u32(cell.0);
                out.u64(*since);
            }
        }
        out.u32(self.asleep.len() as u32);
        for (cell, asleep) in &self.asleep {
            out.u32(cell.0);
            out.u32(asleep.ships.len() as u32);
            for (ship, is_big) in &asleep.ships {
                ship.encode(out);
                out.u8(u8::from(*is_big));
            }
            out.u32(asleep.followers.len() as u32);
            for (follower, ship) in &asleep.followers {
                out.u32(follower.0);
                out.u32(ship.0);
            }
            out.u32(asleep.areas.len() as u32);
            for area in &asleep.areas {
                out.string(area);
            }
        }
        out.u32(self.kept.len() as u32);
        for ship in &self.kept {
            out.u32(ship.0);
        }
        out.u32(self.coming.len() as u32);
        for ((from, to), coming) in &self.coming {
            out.u32(from.0);
            out.u32(to.0);
            out.u64(coming.since);
            out.u32(coming.lead.0);
            out.u32(coming.seats.len() as u32);
            for seat in &coming.seats {
                out.u8(seat.0);
            }
            out.u64(coming.left_mm);
        }
        self.journeys.encode(out);
        out.u32(self.elsewhere.len() as u32);
        for (place, universe) in &self.elsewhere {
            place.encode(out);
            out.u16(*universe);
        }
        self.handoffs.encode(out);
        out.u32(self.rooms.len() as u32);
        for (cell, ship) in &self.rooms {
            out.u32(cell.0);
            ship.encode(out);
        }
        out.u32(self.awaited.len() as u32);
        for (ship, module) in &self.awaited {
            out.u32(ship.0);
            out.string(module);
        }
        for modules in [&self.areas, &self.missing] {
            out.u32(modules.len() as u32);
            for module in modules {
                out.string(module);
            }
        }
        out.u32(self.story_ships.len() as u32);
        for (class, own) in &self.story_ships {
            class.encode(out);
            out.u32(own.ship.0);
            own.site.encode(out);
        }
    }

    /// Reads what [`Self::encode`] wrote.
    pub(crate) fn decode(input: &mut Reader<'_>) -> Result<Self, DecodeError> {
        let (on, made) = (input.u8()? != 0, input.u32()?);
        let like = (0..input.u32()?)
            .map(|_| Ok((CellId(input.u32()?), CellId(input.u32()?))))
            .collect::<Result<_, DecodeError>>()?;
        let mut times = || -> Result<BTreeMap<CellId, u64>, DecodeError> {
            (0..input.u32()?)
                .map(|_| Ok((CellId(input.u32()?), input.u64()?)))
                .collect()
        };
        let (apart, unused) = (times()?, times()?);
        let mut asleep = BTreeMap::new();
        for _ in 0..input.u32()? {
            let cell = CellId(input.u32()?);
            let mut one = Asleep::default();
            for _ in 0..input.u32()? {
                (one.ships).push((CraftPos::decode(input)?, input.u8()? != 0));
            }
            for _ in 0..input.u32()? {
                (one.followers).push((CellId(input.u32()?), SimId(input.u32()?)));
            }
            for _ in 0..input.u32()? {
                one.areas.insert(input.string()?);
            }
            asleep.insert(cell, one);
        }
        let kept = (0..input.u32()?)
            .map(|_| Ok(SimId(input.u32()?)))
            .collect::<Result<_, DecodeError>>()?;
        let mut coming = BTreeMap::new();
        for _ in 0..input.u32()? {
            let way = (CellId(input.u32()?), CellId(input.u32()?));
            let (since, lead) = (input.u64()?, SimId(input.u32()?));
            let seats = (0..input.u32()?).map(|_| Ok(Seat(input.u8()?)));
            let seats = seats.collect::<Result<_, DecodeError>>()?;
            let coming_there = Coming {
                since,
                lead,
                seats,
                left_mm: input.u64()?,
            };
            coming.insert(way, coming_there);
        }
        Ok(Self {
            on,
            made,
            like,
            apart,
            unused,
            asleep,
            kept,
            coming,
            journeys: Journeys::decode(input)?,
            elsewhere: (0..input.u32()?)
                .map(|_| Ok((InternId::decode(input)?, input.u16()?)))
                .collect::<Result<_, DecodeError>>()?,
            handoffs: HandoffMarks::decode(input)?,
            rooms: (0..input.u32()?)
                .map(|_| Ok((CellId(input.u32()?), InternId::decode(input)?)))
                .collect::<Result<_, DecodeError>>()?,
            awaited: (0..input.u32()?)
                .map(|_| Ok((SimId(input.u32()?), input.string()?)))
                .collect::<Result<_, DecodeError>>()?,
            areas: (0..input.u32()?)
                .map(|_| input.string())
                .collect::<Result<_, DecodeError>>()?,
            missing: (0..input.u32()?)
                .map(|_| input.string())
                .collect::<Result<_, DecodeError>>()?,
            story_ships: (0..input.u32()?)
                .map(|_| {
                    let class = InternId::decode(input)?;
                    let ship = SimId(input.u32()?);
                    let site = InternId::decode(input)?;
                    Ok((class, StoryShip { ship, site }))
                })
                .collect::<Result<_, DecodeError>>()?,
            skyways: Skyways::decode(input)?,
            scenes: Scenes::decode(input)?,
            // The next tick finds out what is at the ports.
            at_ports: BTreeMap::new(),
            before_shut: BTreeSet::new(),
            waits_told: BTreeMap::new(),
            no_areas: BTreeSet::new(),
            sought: BTreeSet::new(),
        })
    }

    /// The host's cell that has the level of `cell`. It is `cell` itself when the
    /// universe did not make it.
    pub fn like(&self, cell: CellId) -> CellId {
        self.like.get(&cell).copied().unwrap_or(cell)
    }

    /// The ship in `cell` leaves, and the cell takes part in nothing until it arrives.
    pub(crate) fn leave_alone(&mut self, cell: CellId) {
        self.forget(cell);
    }

    /// The cell is gone for good.
    pub(crate) fn end(&mut self, cell: CellId) {
        self.forget(cell);
        self.like.remove(&cell);
        self.rooms.remove(&cell);
    }

    /// The number of a new cell that the universe makes by itself. There is none when all
    /// of them are used up.
    pub(crate) fn new_number(&mut self) -> Option<CellId> {
        let id = FIRST_OWN_CELL.checked_add(self.made)?;
        self.made += 1;
        Some(CellId(id))
    }

    /// The number that [`Self::new_number`] gives next.
    pub(crate) const fn next_number(&self) -> u32 {
        FIRST_OWN_CELL.saturating_add(self.made)
    }

    /// The cells from the number `next` on never came to be, so their numbers are given again.
    pub(crate) fn begin_again_at(&mut self, next: u32) {
        self.made = next.saturating_sub(FIRST_OWN_CELL);
    }

    /// The universe has the cell `cell` now, so it does not give out its number again.
    pub(crate) fn note_number(&mut self, cell: CellId) {
        if let Some(nth) = cell.0.checked_sub(FIRST_OWN_CELL) {
            self.made = self.made.max(nth + 1);
        }
    }

    /// The cell `cell` is like the host's cell `like` from now on.
    pub(crate) fn note_like(&mut self, cell: CellId, like: CellId) {
        self.like.insert(cell, self.like(like));
    }

    fn forget(&mut self, cell: CellId) {
        self.apart.remove(&cell);
        self.unused.remove(&cell);
        self.asleep.remove(&cell);
        self.coming
            .retain(|(from, to), _| ![from, to].contains(&&cell));
    }
}

/// The ships of an active cell in open space, by rising number. A ship that is
/// docked or carried counts with the one that holds it.
pub(crate) struct Bubble {
    pub cell: CellId,
    pub parent: Option<CellId>,
    pub ships: Vec<(SimId, Place)>,
    /// The big ones among them, such as stations. They are seen from far away.
    big: BTreeSet<SimId>,
}

/// The ships in `cell` that are not docked or carried, by rising number, and whether each of
/// them is big.
pub(crate) fn ships_in(cell: &mut CellWorld) -> Vec<(SimId, CraftPos, bool)> {
    let level = cell.sim().level().clone();
    let world = cell.peek();
    let from_m = world.resource::<RuleBookRes>().0.space.cells.big_m;
    let is_big = |class| {
        let vehicle = level.vehicles().vehicle(class);
        vehicle.is_some_and(|vehicle| vehicle.reach >= from_m)
    };
    let mut all = world.kept_filtered::<(&Id, &CraftBody, Has<Attached>), Without<CraftMissile>>();
    let mut ships: Vec<(SimId, CraftPos, bool)> = (all.iter(world))
        .filter(|(_, _, is_attached)| !is_attached)
        .map(|(id, craft, _)| (id.0, craft.body.pos, is_big(craft.class)))
        .collect();
    ships.sort_unstable_by_key(|(id, ..)| *id);
    ships
}

/// How far apart two ships can be, for most ships and when one of them is big, in metres.
#[derive(Debug, Clone, Copy)]
struct Reach {
    usual: f32,
    big: f32,
}

impl Reach {
    fn of(self, is_big: bool) -> f32 {
        match is_big {
            true => self.big,
            false => self.usual,
        }
    }
}

impl Bubble {
    /// Whether a ship of one is within `reach` of a ship of the other.
    fn is_near(&self, other: &Self, reach: Reach) -> bool {
        self.ships.iter().any(|(a, from)| {
            let is_big = self.big.contains(a);
            (other.ships.iter())
                .any(|(b, to)| within(*from, *to, reach.of(is_big || other.big.contains(b))))
        })
    }

    /// How many millimetres a ship of one still has to come closer until it is within `reach` of
    /// a ship of the other. It is 0 when [`Self::is_near`] says yes.
    fn left_to(&self, other: &Self, reach: Reach) -> u64 {
        let pairs = (self.ships.iter()).flat_map(|one| other.ships.iter().map(move |to| (one, to)));
        let left = pairs.map(|((a, from), (b, to))| {
            let reach = reach.of(self.big.contains(a) || other.big.contains(b));
            match within(*from, *to, reach) {
                true => 0,
                false => apart(*from, *to).saturating_sub(millimetres(reach)).max(1),
            }
        });
        left.min().unwrap_or(u64::MAX)
    }
}

/// Where `at` in `frame` is for the frame's parent.
pub(crate) fn place(frame: &CellFrame, at: CraftPos) -> Place {
    let away = frame.rot.turn(at.metres());
    std::array::from_fn(|axis| frame.origin_mm[axis] + (away[axis] * 1_000.0).round() as i64)
}

/// Whether two places are at most `metres` apart.
pub(crate) fn within(one: Place, other: Place, metres: f32) -> bool {
    let most = i128::from(millimetres(metres));
    square(one, other) <= most * most
}

/// How far two places are apart, in millimetres.
fn apart(one: Place, other: Place) -> u64 {
    u64::try_from(square(one, other).isqrt()).unwrap_or(u64::MAX)
}

fn square(one: Place, other: Place) -> i128 {
    let far = (one.iter().zip(other)).map(|(a, b)| i128::from(*a) - i128::from(b));
    far.map(|way| way * way).sum()
}

fn millimetres(metres: f32) -> u64 {
    (f64::from(metres) * 1_000.0) as u64
}

/// The lowest and the highest number of the places on `axis`.
fn span(places: impl Iterator<Item = Place>, axis: usize) -> Option<(i64, i64)> {
    places.map(|place| place[axis]).fold(None, |span, at| {
        Some(span.map_or((at, at), |(low, high): (i64, i64)| {
            (low.min(at), high.max(at))
        }))
    })
}

/// The middle of the box around the places.
fn middle(places: impl Iterator<Item = Place> + Clone) -> Option<Place> {
    let mut at = [0; 3];
    for (axis, at) in at.iter_mut().enumerate() {
        let (low, high) = span(places.clone(), axis)?;
        *at = low + (high - low) / 2;
    }
    Some(at)
}

/// Puts `ships` into groups. Two ships are in one group when they are at most
/// `reach` apart, when one of `links` connects them, or when a third one
/// connects them. The groups and the ships in them go by rising number.
fn groups(
    ships: &[(SimId, Place)],
    big: &BTreeSet<SimId>,
    links: &[(SimId, SimId)],
    reach: Reach,
) -> Vec<Vec<usize>> {
    let mut open: BTreeSet<usize> = (0..ships.len()).collect();
    let is_linked = |one: SimId, other: SimId| {
        (links.iter()).any(|&(a, b)| (a, b) == (one, other) || (b, a) == (one, other))
    };
    let mut found = Vec::new();
    while let Some(first) = open.pop_first() {
        let mut group = vec![first];
        let mut next = 0;
        while let Some(&from) = group.get(next) {
            let (id, at) = ships[from];
            let near: Vec<usize> = (open.iter().copied())
                .filter(|&other| {
                    let (to, there) = ships[other];
                    let is_big = big.contains(&id) || big.contains(&to);
                    within(at, there, reach.of(is_big)) || is_linked(id, to)
                })
                .collect();
            for other in near {
                open.remove(&other);
                group.push(other);
            }
            next += 1;
        }
        group.sort_unstable();
        found.push(group);
    }
    found
}

/// Parts `group` at its widest gap when it is wider than `widest` metres.
fn parted(ships: &[(SimId, Place)], group: Vec<usize>, widest: f32) -> Vec<Vec<usize>> {
    let most = (f64::from(widest) * 1_000.0) as i64;
    let places = || group.iter().map(|&nth| ships[nth].1);
    let wide = (0..3).find(|&axis| span(places(), axis).is_some_and(|(a, b)| b - a > most));
    let Some(axis) = wide else {
        return vec![group];
    };
    let mut line = group;
    line.sort_unstable_by_key(|&nth| (ships[nth].1[axis], ships[nth].0));
    let gap = |at: &usize| ships[line[*at]].1[axis] - ships[line[at - 1]].1[axis];
    let at = (1..line.len()).max_by_key(|at| (gap(at), std::cmp::Reverse(*at)));
    let mut rest = line.split_off(at.unwrap_or(line.len()));
    line.sort_unstable();
    rest.sort_unstable();
    vec![line, rest]
}

impl Universe {
    /// Whether the cells of open space meet, part and end by themselves. A save
    /// keeps it.
    pub fn space_lives(&self) -> bool {
        self.space.on
    }

    /// The host sets this before the first tick. It is off in every other game.
    pub fn set_space_lives(&mut self, on: bool) {
        self.space.on = on;
    }

    /// The active cells that meet and part by themselves, those of travelling ships and
    /// the insides that the universe made, each with the host's cell that it is like. The
    /// host does not store them.
    pub fn living_cells(&self) -> BTreeMap<CellId, CellId> {
        if !self.space.on {
            return BTreeMap::new();
        }
        (self.frames().values())
            .filter(|frame| self.is_open(frame))
            .map(|frame| frame.id)
            .chain(self.rooms().into_keys())
            .map(|cell| (cell, self.space.like(cell)))
            .collect()
    }

    /// The cells that the character of `seat` will be in soon, or the ship that
    /// carries it. A client gets only a few cells, so those that the player needs first come
    /// first. Those are the cell that the ship travels to, the area that the player goes to and
    /// the cell of a craft that the player wants to sit down in. The cells of ships that come
    /// closer follow, and the one that is closest is the first of them.
    pub fn coming_cells(&self, seat: Seat) -> impl Iterator<Item = CellId> {
        let mut closer: Vec<(u64, CellId)> = (self.space.coming.iter())
            .filter(|(_, coming)| coming.seats.contains(&seat))
            .map(|((_, to), coming)| (coming.left_mm, *to))
            .collect();
        closer.sort_unstable();
        (self.space.journeys.berths())
            .filter(move |(_, seats)| seats.contains(&seat))
            .map(|(to, _)| to)
            .chain(self.goes_to(seat))
            .chain(self.cell_of_wish(seat))
            .chain(closer.into_iter().map(|(_, to)| to))
    }

    /// Whether the cell takes part when cells meet and part.
    fn is_living(&self, frame: &CellFrame) -> bool {
        self.is_open(frame) && !self.space.journeys.is_on_way(frame.id)
    }

    /// The active cells of open space, with those of the ships that are on their way.
    pub(crate) fn open_cells(&self) -> Vec<CellId> {
        (self.frames().values())
            .filter(|frame| self.is_open(frame))
            .map(|frame| frame.id)
            .collect()
    }

    /// Where the ships in open space are, in the coordinates of the universe. The ships of
    /// stored cells count too.
    pub(crate) fn ships_in_space(&mut self) -> Vec<Place> {
        let active = self.bubbles().into_iter();
        let mut ships: Vec<Place> = active
            .filter(|bubble| bubble.parent.is_none())
            .flat_map(|bubble| bubble.ships.into_iter().map(|(_, at)| at))
            .collect();
        for (cell, asleep) in &self.space.asleep {
            let frame = self.frames().get(cell);
            if let Some(frame) = frame.filter(|frame| frame.parent.is_none()) {
                ships.extend(asleep.ships.iter().map(|(at, _)| place(frame, *at)));
            }
        }
        ships
    }

    /// Whether `frame` is of an active cell in open space with nothing built in it.
    pub(crate) fn is_open(&self, frame: &CellFrame) -> bool {
        frame.kind == CellKind::Space
            && frame.motion == FrameMotion::Fixed
            && (self.cell(frame.id)).is_some_and(|cell| cell.sim().level().is_open_space())
    }

    /// The last step of a tick for the cells of open space. The answer is who
    /// came into another cell.
    pub(crate) fn live_of_space(&mut self) -> Vec<CrossingEntry> {
        let clock = self.campaign().clock;
        let before = clock.time_ms.saturating_sub(u64::from(clock.msec));
        if !self.space.on || before / LOOKS_MS == clock.time_ms / LOOKS_MS {
            return Vec::new();
        }
        let now = clock.time_ms;
        let known: Vec<CellId> = self.bubbles().iter().map(|bubble| bubble.cell).collect();
        if known.is_empty() {
            // Only a player in an area can wake a cell now.
            self.wake_cells();
            self.live_in_ships(now);
            return Vec::new();
        }
        let mut went = Vec::new();
        self.wake_cells();
        // Who waited until now and does not have to any longer is not in the new
        // list.
        let waited = std::mem::take(&mut self.space.coming);
        self.meet(now, &waited, &mut went);
        self.part(now, &waited, &mut went);
        self.store_unused(now);
        for cell in known {
            self.centre(cell);
        }
        self.live_in_ships(now);
        went
    }

    /// The active cells in open space, by rising number.
    pub(crate) fn bubbles(&mut self) -> Vec<Bubble> {
        let open: Vec<CellFrame> = (self.frames().values())
            .filter(|frame| self.is_living(frame))
            .copied()
            .collect();
        open.into_iter()
            .filter_map(|frame| {
                let ships = ships_in(self.cell_mut(frame.id)?);
                Some(Bubble {
                    cell: frame.id,
                    parent: frame.parent,
                    big: (ships.iter())
                        .filter_map(|(id, _, is_big)| is_big.then_some(*id))
                        .collect(),
                    ships: (ships.into_iter())
                        .map(|(id, at, _)| (id, place(&frame, at)))
                        .collect(),
                })
            })
            .collect()
    }

    /// Whether the ships of `lead` can go from one cell into another now. They
    /// wait while the client of a player in `seats` does not have the other cell.
    /// The clients are told of it until the ships have gone. The ships still have to come
    /// `left_mm` closer.
    fn may_go(
        &mut self,
        way: (CellId, CellId),
        (lead, seats, left_mm): (SimId, BTreeSet<Seat>, u64),
        now: u64,
        waited: &BTreeMap<(CellId, CellId), Coming>,
    ) -> bool {
        if !self.waits.on {
            return true;
        }
        let all_have = (seats.iter()).all(|seat| self.waits.ready.contains(&(*seat, way.1)));
        let since = waited.get(&way).map_or(now, |coming| coming.since);
        let coming = Coming {
            since,
            lead,
            seats,
            left_mm,
        };
        self.space.coming.insert(way, coming);
        all_have || now.saturating_sub(since) >= self.rules().space.cells.client_wait_ms
    }

    /// Brings the cells together whose ships are close to each other.
    fn meet(
        &mut self,
        now: u64,
        waited: &BTreeMap<(CellId, CellId), Coming>,
        went: &mut Vec<CrossingEntry>,
    ) {
        let rules = self.rules();
        let rules = &rules.space.cells;
        let close = Reach {
            usual: rules.merge_m,
            big: rules.big_merge_m,
        };
        // Clients are told before the ships are close enough.
        let early = match self.waits.on {
            true => crate::math::fmax(rules.tell_m - rules.merge_m, 0.0),
            false => 0.0,
        };
        let near = Reach {
            usual: close.usual + early,
            big: close.big + early,
        };
        let mut refused: BTreeSet<(CellId, CellId)> = BTreeSet::new();
        loop {
            let all = self.bubbles();
            let met = all.iter().enumerate().find_map(|(nth, keep)| {
                let gone = all[nth + 1..].iter().find(|other| {
                    other.parent == keep.parent
                        && !refused.contains(&(keep.cell, other.cell))
                        && keep.is_near(other, near)
                })?;
                Some((keep, gone))
            });
            let Some((keep, gone)) = met else { return };
            let ships = keep.ships.iter().chain(&gone.ships).map(|(_, at)| *at);
            let (pair, middle) = ((keep.cell, gone.cell), middle(ships));
            let left_mm = keep.left_to(gone, close);
            let mut seats: BTreeSet<Seat> = (self.seat_cells().into_iter())
                .filter(|(_, home)| *home == gone.cell)
                .map(|(seat, _)| seat)
                .collect();
            seats.extend(self.crews(gone.cell, &gone.ships).into_iter().flatten());
            let group = (gone.ships[0].0, seats, left_mm);
            let may_go = self.may_go((gone.cell, keep.cell), group, now, waited);
            let joined = match may_go && left_mm == 0 {
                true => self.join(pair, middle),
                false => None,
            };
            match joined {
                Some(more) => went.extend(more),
                None => {
                    refused.insert(pair);
                }
            }
        }
    }

    /// Moves everything from the cell `gone` into `keep`, and ends `gone`. A cell
    /// that a player's client still has stays for a moment with nothing in it.
    /// There is no answer when something has no place in `keep`. Nothing has moved
    /// then.
    fn join(
        &mut self,
        (keep, gone): (CellId, CellId),
        middle: Option<Place>,
    ) -> Option<Vec<CrossingEntry>> {
        let all = self.loose(gone);
        let fits = |universe: &mut Self| {
            all.iter()
                .all(|id| universe.can_go_with_riders(*id, gone, keep))
        };
        if !fits(self) {
            self.move_middle(keep, middle?);
            fits(self).then_some(())?;
        }
        let went = self.send(&all, gone, keep);
        self.inherit(gone, keep);
        if self.primary_cell() == gone {
            self.set_primary_cell(keep);
        }
        self.space.forget(gone);
        if !self.has_client(gone) {
            self.end_cell(gone);
        }
        Some(went)
    }

    /// Whether a player's client has `cell`.
    pub(crate) fn has_client(&self, cell: CellId) -> bool {
        self.waits.ready.iter().any(|(_, has)| *has == cell)
    }

    /// Ends a cell with nothing in it for good.
    pub(crate) fn end_cell(&mut self, cell: CellId) {
        let ended = (self.demote_cell(cell)).and_then(|()| self.discard_stored_cell(cell));
        if ended.is_ok() {
            self.space.end(cell);
        }
    }

    /// Everything in `cell` that goes nowhere together with something else, by
    /// rising number.
    pub(crate) fn loose(&mut self, cell: CellId) -> Vec<SimId> {
        let Some(cell) = self.cell_mut(cell) else {
            return Vec::new();
        };
        let world = cell.peek();
        let mut all = world.kept_filtered::<(&Id, Has<Attached>), Allow<Away>>();
        let mut ids: Vec<SimId> = (all.iter(world))
            .filter(|(_, is_attached)| !is_attached)
            .map(|(id, _)| id.0)
            .collect();
        ids.sort_unstable();
        ids
    }

    /// Moves `all` and who is attached to them into another cell, and the shots of
    /// their guns too.
    pub(crate) fn send(&mut self, all: &[SimId], from: CellId, to: CellId) -> Vec<CrossingEntry> {
        let mut went = Vec::new();
        for id in all {
            let ids = self.rehome_with_riders(*id, from, to);
            went.extend(ids.into_iter().map(|sim_id| CrossingEntry {
                target_cell: to,
                source_cell: from,
                sim_id,
                portal_id: THROUGH_SPACE,
            }));
        }
        let gone: BTreeSet<SimId> = went.iter().map(|entry| entry.sim_id).collect();
        let way = sim_core::universe::frame_xform(self.frames(), from, to);
        let shots = self.cell_mut(from).map(|cell| {
            let shots = &mut cell.sim_mut().world.resource_mut::<CraftShots>().0;
            let (moved, stay): (Vec<_>, Vec<_>) =
                (shots.drain(..)).partition(|shot| gone.contains(&shot.shooter));
            *shots = stay;
            moved
        });
        if let (Some(mut shots), Some(way), Some(cell)) = (shots, way, self.cell_mut(to))
            && !shots.is_empty()
        {
            // A shot that has no place there has left the fight.
            shots.retain(|shot| shot.reaches(way));
            for shot in &mut shots {
                sim_core::universe::Rebase::rebase(shot, way);
            }
            let list = &mut cell.sim_mut().world.resource_mut::<CraftShots>().0;
            list.extend(shots);
            list.sort_by_key(|shot| (shot.start_ms, shot.shooter, shot.gun));
        }
        went
    }

    /// The cells that were measured from `gone` are measured from `keep` now, and
    /// stay where they are. Those that follow a ship have gone along with it.
    fn inherit(&mut self, gone: CellId, keep: CellId) {
        let orphans: Vec<CellFrame> = (self.frames().values())
            .filter(|frame| frame.parent == Some(gone))
            .copied()
            .collect();
        let homes = self.frames().get(&gone).zip(self.frames().get(&keep));
        let Some((old, new)) = homes.map(|(old, new)| (*old, *new)) else {
            return;
        };
        for frame in orphans {
            let way = (frame.way_to_parent().then(old.way_to_parent()))
                .and_then(|way| way.then(new.way_to_parent().inverse()));
            if let Some(there) = way.and_then(|way| frame.child_of(keep, way)) {
                self.set_frame(there);
            }
        }
        self.hand_over_portals(gone, keep);
    }

    /// Gives every group of ships that is far from the others a cell of its own.
    fn part(
        &mut self,
        now: u64,
        waited: &BTreeMap<(CellId, CellId), Coming>,
        went: &mut Vec<CrossingEntry>,
    ) {
        let rules = self.rules();
        let rules = &rules.space.cells;
        let reach = Reach {
            usual: rules.split_m,
            big: rules.big_split_m,
        };
        for bubble in self.bubbles() {
            let Bubble {
                cell, ships, big, ..
            } = bubble;
            let links = self.links(cell, &ships);
            let near = groups(&ships, &big, &links, reach);
            let are_apart = near.len() > 1;
            let all: Vec<Vec<usize>> = (near.into_iter())
                .flat_map(|group| parted(&ships, group, rules.widest_m))
                .collect();
            if all.len() < 2 {
                self.space.apart.remove(&cell);
                continue;
            }
            let since = *self.space.apart.entry(cell).or_insert(now);
            let is_wide = (0..3).any(|axis| {
                let span = span(ships.iter().map(|(_, at)| *at), axis);
                span.is_some_and(|(low, high)| {
                    (high - low) as f64 > f64::from(rules.widest_m) * 1_000.0
                })
            });
            if are_apart && !is_wide && now.saturating_sub(since) < rules.split_after_ms {
                continue;
            }
            went.extend(self.part_cell((cell, &ships), &all, now, waited));
        }
    }

    /// Moves every group but the one with the most players into a new cell. A
    /// group stays when no cell is left for it, or when the clients of its players
    /// do not have the new cell yet. It is tried again the next time.
    fn part_cell(
        &mut self,
        (cell, ships): (CellId, &[(SimId, Place)]),
        groups: &[Vec<usize>],
        now: u64,
        waited: &BTreeMap<(CellId, CellId), Coming>,
    ) -> Vec<CrossingEntry> {
        let crews = self.crews(cell, ships);
        let weight = |group: &Vec<usize>| {
            let people: usize = group.iter().map(|&nth| crews[nth].len()).sum();
            (people, group.len(), std::cmp::Reverse(ships[group[0]].0))
        };
        let Some(stays) = (0..groups.len()).max_by_key(|&nth| weight(&groups[nth])) else {
            return Vec::new();
        };
        let mut nearest = self.nearest_ship(cell, ships);
        let mut went = Vec::new();
        let mut are_left = false;
        for (nth, group) in groups.iter().enumerate() {
            if nth == stays {
                continue;
            }
            let places = group.iter().map(|&nth| ships[nth].1);
            let has_ship = |id| group.iter().any(|&nth| ships[nth].0 == id);
            let made = (waited.iter()).find(|((from, to), coming)| {
                *from == cell && has_ship(coming.lead) && self.cell(*to).is_some()
            });
            let new = made
                .map(|((_, to), _)| *to)
                .or_else(|| self.new_cell_at(cell, middle(places)?));
            let Some(new) = new else {
                are_left = true;
                continue;
            };
            let seats = group.iter().flat_map(|&nth| &crews[nth]).copied().collect();
            // They are apart already.
            let who = (ships[group[0]].0, seats, 0);
            if !self.may_go((cell, new), who, now, waited) {
                are_left = true;
                continue;
            }
            let mut all: Vec<SimId> = group.iter().map(|&nth| ships[nth].0).collect();
            nearest.retain(|(id, ship)| {
                let goes = group.contains(ship);
                all.extend(goes.then_some(*id));
                !goes
            });
            all.sort_unstable();
            went.extend(self.send(&all, cell, new));
            self.space.coming.remove(&(cell, new));
        }
        if !are_left {
            self.space.apart.remove(&cell);
        }
        went
    }

    /// The pairs of ships that belong together however far apart they are: who
    /// fired a shot and the ship that the shot is close to, an AI pilot and its
    /// target, a ship and what it keeps a side to, a ship and what it tows, a seat and what its
    /// missiles are locked on, and a missile's target with who fired it and with the ship that the
    /// missile is close to.
    fn links(&mut self, cell: CellId, ships: &[(SimId, Place)]) -> Vec<(SimId, SimId)> {
        let now = self.campaign().clock.time_ms;
        let Some(frame) = self.frames().get(&cell).copied() else {
            return Vec::new();
        };
        let Some(cell) = self.cell_mut(cell) else {
            return Vec::new();
        };
        let world = cell.peek();
        let mut pilots = world.kept::<(&Id, &CraftPilot)>();
        let mut links: Vec<(SimId, SimId)> = (pilots.iter(world))
            .filter_map(|(id, pilot)| Some((id.0, pilot.target?)))
            .collect();
        let mut helms = world.kept::<(&Id, &Helm)>();
        links.extend((helms.iter(world)).filter_map(|(id, helm)| Some((id.0, helm.target()?))));
        let mut lines = world.kept::<(&Id, &Tow)>();
        links.extend((lines.iter(world)).map(|(id, tow)| (id.0, tow.craft)));
        for shot in &world.resource::<CraftShots>().0 {
            let near = shot
                .at(now)
                .and_then(|at| closest(ships, place(&frame, at)));
            links.extend(near.map(|nth| (shot.shooter, ships[nth].0)));
        }
        let mut seats = world.kept::<(&Id, &Seats)>();
        for (id, seats) in seats.iter(world) {
            links.extend((seats.0.iter()).filter_map(|seat| Some((id.0, seat.lock?))));
        }
        let mut missiles = world.kept::<(&CraftBody, &CraftMissile)>();
        for (craft, missile) in missiles.iter(world) {
            let Some(target) = missile.target else {
                continue;
            };
            let near = closest(ships, place(&frame, craft.body.pos));
            links.extend(near.map(|nth| (ships[nth].0, target)));
            links.push((missile.shooter, target));
        }
        links.sort_unstable();
        links.dedup();
        links
    }

    /// The players who go where each ship goes: who sits in it, who is in a cell
    /// inside of it, and who floats nearer to it than to any other.
    pub(crate) fn crews(&mut self, cell: CellId, ships: &[(SimId, Place)]) -> Vec<BTreeSet<Seat>> {
        let floating = self.nearest_ship(cell, ships);
        self.aboard(cell, ships, &floating)
    }

    /// The players on board of the ship `id`: who sits in it, and who is in a cell inside
    /// of it.
    pub(crate) fn crew_of(&mut self, cell: CellId, id: SimId) -> BTreeSet<Seat> {
        let crews = self.aboard(cell, &[(id, [0; 3])], &[]);
        crews.into_iter().next().unwrap_or_else(BTreeSet::new)
    }

    /// The players on board of each ship, and those in `floating` beside the ship that
    /// stands there.
    fn aboard(
        &mut self,
        cell: CellId,
        ships: &[(SimId, Place)],
        floating: &[(SimId, usize)],
    ) -> Vec<BTreeSet<Seat>> {
        let homes = self.seat_cells();
        let decks = self.decks();
        let Some(here) = self.cell_mut(cell) else {
            return vec![BTreeSet::new(); ships.len()];
        };
        let riders = Riders::of(here);
        let world = here.peek();
        let mut all = world.kept_filtered::<(&Id, &Avatar), Allow<Away>>();
        let people: BTreeMap<SimId, Seat> = (all.iter(world))
            .map(|(id, avatar)| (id.0, avatar.0))
            .collect();
        (ships.iter().enumerate())
            .map(|(nth, (ship, _))| {
                let with: Vec<SimId> = std::iter::once(*ship)
                    .chain(riders.with(*ship).into_iter().map(|(id, _)| id))
                    .collect();
                let is_aboard =
                    |home: &CellId| decks.get(home).is_some_and(|ship| with.contains(ship));
                let beside = floating.iter().filter(|(_, near)| *near == nth);
                (with.iter().chain(beside.map(|(id, _)| id)))
                    .filter_map(|id| people.get(id).copied())
                    .chain(
                        (homes.iter())
                            .filter(|(_, home)| is_aboard(home))
                            .map(|(seat, _)| *seat),
                    )
                    .collect()
            })
            .collect()
    }

    /// Everything in `cell` that is no ship and rides in none, each with the
    /// place of the nearest ship in `ships`.
    fn nearest_ship(&mut self, cell: CellId, ships: &[(SimId, Place)]) -> Vec<(SimId, usize)> {
        let Some(frame) = self.frames().get(&cell).copied() else {
            return Vec::new();
        };
        let ids = self.loose(cell);
        let Some(cell) = self.cell_mut(cell) else {
            return Vec::new();
        };
        (ids.into_iter())
            .filter(|id| ships.binary_search_by_key(id, |(ship, _)| *ship).is_err())
            .filter_map(|id| {
                let at = cell.entity(id)?.position.map(f64::from);
                let at = place(&frame, CraftPos::from_metres(at)?);
                Some((id, closest(ships, at)?))
            })
            .collect()
    }

    /// Makes a cell of open space like `like` with its origin near `at`. There is
    /// none when no more cells can be active.
    pub(crate) fn new_cell_at(&mut self, like: CellId, at: Place) -> Option<CellId> {
        let frame = *self.frames().get(&like)?;
        self.new_open_cell(frame, like, at)
    }

    /// Makes a cell of open space with its origin near `at`, for a ship that leaves the
    /// area of the cell `from`. When the host has no cell of open space, the level is
    /// that of the area with nothing in it.
    pub(crate) fn new_cell_over(&mut self, from: CellId, at: Place) -> Option<CellId> {
        let home = *self.frames().get(&from)?;
        let frame = CellFrame {
            parent: home.parent,
            origin_mm: home.origin_mm,
            origin_um: home.origin_um,
            rot: home.rot,
            ..CellFrame::root(from).of_kind(CellKind::Space)
        };
        let like = self.open_cells().first().copied().unwrap_or(from);
        self.new_open_cell(frame, like, at)
    }

    /// Makes a cell with the frame `frame`, except that its origin is near `at`. Its level
    /// is open space like that of `like`.
    fn new_open_cell(&mut self, mut frame: CellFrame, like: CellId, at: Place) -> Option<CellId> {
        frame.move_origin(steps_to(&frame, at))?;
        let id = CellId(FIRST_OWN_CELL.checked_add(self.space.made)?);
        let frame = CellFrame {
            id,
            rebase_count: 0,
            moved_steps: [0; 3],
            ..frame
        };
        let level = self.open_level(like)?;
        (self.activate_cell(id, frame, level, WorldConfig::one_seat())).ok()?;
        self.space.made += 1;
        self.space.like.insert(id, self.space.like(like));
        Some(id)
    }

    pub(crate) fn open_level(&self, cell: CellId) -> Option<Level> {
        Some(self.cell(cell)?.sim().level().as_open_space())
    }

    /// The cell of open space with the ship `craft` stays active without players from now on, or
    /// not any longer. A stored one comes back at once, unless no more cells can be active.
    pub(crate) fn keep_active(&mut self, craft: SimId, keeps: bool) {
        if !keeps {
            self.space.kept.remove(&craft);
        } else if self.space.kept.insert(craft) {
            self.find_ship(craft);
        }
    }

    /// Stores every cell in open space that nobody needs. A player needs the
    /// cell that the player is in, and the one that carries the ship around it. A player in an
    /// area needs the cells of the ships that are docked there. The host needs
    /// the cells of the ships that it keeps active. A cell with nothing in it ends for good.
    fn store_unused(&mut self, now: u64) {
        let after = self.rules().space.cells.empty_after_ms;
        let mut needed: BTreeSet<CellId> = BTreeSet::new();
        let docked = self
            .ships_before_players()
            .into_iter()
            .map(|(ship, _)| ship);
        let kept: Vec<CellId> = (self.space.kept.iter().copied())
            .chain(docked)
            .filter_map(|ship| self.entity_cell(ship))
            .collect();
        for home in self.seat_cells().values().chain(&kept) {
            let above = sim_core::universe::frame_and_parents(self.frames(), *home);
            needed.extend(above.map(|frame| frame.id));
        }
        needed.extend(self.space.coming.keys().map(|(_, to)| *to));
        needed.extend(self.space.journeys.berths().map(|(cell, _)| cell));
        for Bubble { cell, ships, .. } in self.bubbles() {
            if needed.contains(&cell) {
                self.space.unused.remove(&cell);
                continue;
            }
            let since = *self.space.unused.entry(cell).or_insert(now);
            let is_left = ships.is_empty() && self.loose(cell).is_empty();
            // The host can make a cell before it puts something into it.
            let is_over = is_left && cell.0 >= FIRST_OWN_CELL && !self.has_client(cell);
            if !is_over && now.saturating_sub(since) < after {
                continue;
            }
            if is_left {
                self.end_cell(cell);
                continue;
            }
            let followers = (self.frames().values())
                .filter_map(|frame| match frame.motion {
                    FrameMotion::Anchored { cell: home, entity } if home == cell => {
                        Some((frame.id, entity))
                    }
                    _ => None,
                })
                .collect();
            let ships = self.cell_mut(cell).map(ships_in).unwrap_or_else(Vec::new);
            let areas = self.areas_at_ports(cell);
            if self.demote_cell(cell).is_err() {
                continue;
            }
            self.space.forget(cell);
            let ships = (ships.into_iter())
                .map(|(_, at, is_big)| (at, is_big))
                .collect();
            let asleep = Asleep {
                ships,
                followers,
                areas,
            };
            self.space.asleep.insert(cell, asleep);
        }
    }

    /// Brings back every stored cell whose ships are close to a ship of an active
    /// one. The two cells meet right after that. A cell with a ship that is docked at an area
    /// comes back when a player is in this area.
    fn wake_cells(&mut self) {
        if self.space.asleep.is_empty() {
            return;
        }
        let rules = self.rules();
        let near = Reach {
            usual: rules.space.cells.merge_m,
            big: rules.space.cells.big_merge_m,
        };
        let active = self.bubbles();
        let homes: BTreeSet<CellId> = self.seat_cells().into_values().collect();
        let asleep: Vec<CellId> = self.space.asleep.keys().copied().collect();
        for cell in asleep {
            let Some(frame) = self.frames().get(&cell).copied() else {
                self.space.forget(cell);
                continue;
            };
            let ships: Vec<(Place, bool)> = (self.space.asleep[&cell].ships.iter())
                .map(|(at, is_big)| (place(&frame, *at), *is_big))
                .collect();
            let waker = active.iter().find(|bubble| {
                bubble.parent == frame.parent
                    && (bubble.ships.iter()).any(|(id, a)| {
                        let is_big = bubble.big.contains(id);
                        let is_near =
                            |(b, big): &(Place, bool)| within(*a, *b, near.of(is_big || *big));
                        ships.iter().any(is_near)
                    })
            });
            let area = || {
                let mut areas = self.space.asleep[&cell].areas.iter();
                let area = |name: &String| self.area_of(name).filter(|area| homes.contains(area));
                areas.find_map(area)
            };
            let like = self.space.like(cell);
            let waker = waker.map(|bubble| bubble.cell).or_else(area);
            let level =
                waker.and_then(|near| (self.open_level(like)).or_else(|| self.open_level(near)));
            let Some(level) = level else { continue };
            self.wake_cell(cell, frame, level);
        }
    }

    /// Brings back the stored cell `cell` of open space, and what followed its ships. It stays
    /// stored when no more cells can be active.
    pub(crate) fn wake_cell(&mut self, cell: CellId, frame: CellFrame, level: Level) -> bool {
        if (self.activate_cell(cell, frame, level, WorldConfig::one_seat())).is_err() {
            return false;
        }
        let woken = self
            .space
            .asleep
            .remove(&cell)
            .unwrap_or_else(Asleep::default);
        for (follower, entity) in woken.followers {
            if let Some(frame) = self.frames().get(&follower).copied() {
                self.set_frame(CellFrame {
                    parent: Some(cell),
                    motion: FrameMotion::Anchored { cell, entity },
                    ..frame
                });
            }
        }
        self.follow_anchors();
        true
    }

    /// Moves the origin of `cell` to the middle of its ships when one of them is
    /// far away from it.
    fn centre(&mut self, cell: CellId) {
        let far = f64::from(self.rules().space.cells.origin_m) * 1_000.0;
        let Some(origin) = self.frames().get(&cell).map(|frame| frame.origin_mm) else {
            return;
        };
        let all = self.bubbles();
        let Some(bubble) = all.iter().find(|bubble| bubble.cell == cell) else {
            return;
        };
        let places = bubble.ships.iter().map(|(_, at)| *at);
        let is_far = |at: Place| (0..3).any(|axis| (at[axis] - origin[axis]).abs() as f64 > far);
        if places.clone().any(is_far)
            && let Some(middle) = middle(places)
        {
            self.move_middle(cell, middle);
        }
    }

    /// Moves the origin of `cell` as close to `at` as whole steps allow.
    pub(crate) fn move_middle(&mut self, cell: CellId, at: Place) {
        let steps = self.frames().get(&cell).map(|frame| steps_to(frame, at));
        if let Some(steps) = steps.filter(|steps| *steps != [0; 3]) {
            // The cell stays as it is when its origin cannot move.
            let _ = self.rebase_frame(cell, steps);
        }
    }

    /// The cell of each player's character.
    pub(crate) fn seat_cells(&mut self) -> BTreeMap<Seat, CellId> {
        let mut homes = BTreeMap::new();
        for id in self.active_cell_ids() {
            let Some(cell) = self.cell_mut(id) else {
                continue;
            };
            let world = cell.peek();
            let mut all = world.kept_filtered::<&Avatar, (With<Id>, Allow<Away>)>();
            homes.extend(all.iter(world).map(|avatar| (avatar.0, id)));
        }
        homes
    }
}

/// The steps that bring the origin of `frame` closest to `at`.
fn steps_to(frame: &CellFrame, at: Place) -> [i32; 3] {
    let way = std::array::from_fn(|axis| (at[axis] - frame.origin_mm[axis]) as f64);
    let own = frame.rot.inverse().turn(way);
    own.map(|mm| (mm / FRAME_STEP_MM as f64).round() as i32)
}

/// Which of `ships` is closest to `at`.
fn closest(ships: &[(SimId, Place)], at: Place) -> Option<usize> {
    let far = |place: Place| -> i128 {
        (place.iter().zip(at))
            .map(|(a, b)| (i128::from(*a) - i128::from(b)).pow(2))
            .sum()
    };
    (0..ships.len()).min_by_key(|&nth| (far(ships[nth].1), nth))
}
