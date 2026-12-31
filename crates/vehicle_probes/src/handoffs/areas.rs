//! Checks of ships that go to another universe with areas of the game inside. The areas are those of
//! [`crate::ship_areas`]. The ship is in a jump, as a ship that goes to another server always is.

use sim::fog::Explored;
use sim::inventory::Lying;
use sim::script::AREA;
use sim::{EntityState, LocalOwnerKey};

use super::*;
use crate::ship_areas::{CHEST, LATE, LEAVES};

/// The items on the floors of the two areas and in the chest.
const ON_DECK: u32 = 901;
const IN_CHEST: u32 = 902;
const IN_HOLD: u32 = 903;

/// The numbers of the two areas in a universe whose host has other ones for them.
const DECK_THERE: CellId = CellId(52);
const HOLD_THERE: CellId = CellId(53);

/// Which cells of the map of the deck the players have seen before the jump, and which in the
/// other universe.
const fn seen_before(column: usize, row: usize) -> bool {
    column == row
}

const fn seen_there(column: usize, _: usize) -> bool {
    column == 0
}

fn map(seen: impl Fn(usize, usize) -> bool) -> Explored {
    Explored::from_cells("deck", [8, 8], seen)
}

/// Adds `new` to the map of the deck in `universe`.
fn sees(universe: &mut Universe, new: &Explored) {
    universe.change_kept(|campaign| {
        let all = Arc::make_mut(&mut campaign.explored);
        match all.iter_mut().find(|own| own.module == new.module) {
            Some(own) => *own = new.clone(),
            None => all.push(new.clone()),
        }
        all.sort_by(|one, other| one.module.cmp(&other.module));
    });
}

/// A server with a ship in a jump. Two areas are inside of it, and the second player stands in the
/// first one. Something of every kind that belongs to an area is in them. A script waits to go on.
fn with_areas() -> Result<Server, String> {
    let mut trip = Trip::with_decks()?;
    trip.enters_jump()?;
    let universe = &mut trip.drive.universe;
    let deck = universe.cell_mut(DECK).ok_or("no deck")?.snapshot();
    let mut all = deck.entities.iter().map(|one| one.id);
    let chest = all.find(|id| universe.cell_instance_tag(DECK, *id).as_deref() == Some(CHEST));
    let chest = chest.ok_or("there is no chest")?;
    universe.change_kept(|campaign| {
        let scripts = &mut campaign.scripts;
        for (item, holder) in [(ON_DECK, AREA.0), (IN_CHEST, chest.0), (IN_HOLD, AREA.0)] {
            scripts.items.insert(item, saber(holder, None));
        }
        scripts.unescapable.insert("deck".to_string());
    });
    sees(universe, &map(seen_before));
    for (cell, module, item) in [(DECK, "deck", ON_DECK), (HOLD, "hold", IN_HOLD)] {
        let at = [90.0, 95.0, 0.0];
        let lying = (module.to_string(), Lying { at, yaw: 30.0 });
        let done = universe.with_cell_script_state_mut(cell, |state| {
            state.floor.insert(item, lying);
            let of_area = LocalOwnerKey::Area(module.to_string());
            state.locals.insert((of_area, 1, 3), 77);
            if cell == DECK {
                let of_chest = LocalOwnerKey::Entity(chest.0);
                state.locals.insert((of_chest, 0, 5), 1);
            }
        });
        done.ok_or("an area is gone")?;
    }
    trip.drive.calls(DECK, LATE, chest)?;
    let mut server = Server::with(trip, Box::new(Memory::default()))?;
    server.things.extend([ON_DECK, IN_CHEST, IN_HOLD]);
    server.has_areas = true;
    for universe in &mut server.all {
        universe.set_moves_players(true);
    }
    server.run(2, |_| Vec::new());
    for nth in 0..server.all.len() {
        server.save(nth)?;
    }
    Ok(server)
}

/// What is in the areas, and what the universe knows of them.
#[derive(Debug, PartialEq)]
struct Contents {
    entities: Vec<EntityState>,
    floors: Vec<(u32, (String, Lying))>,
    locals: Vec<((LocalOwnerKey, u8, i32), i32)>,
    /// How many commands of scripts wait.
    waiting: usize,
    items: Vec<Option<Item>>,
    /// Whether the first scripts of the deck have run, and whether nobody can leave it.
    knows: [bool; 2],
    map: Option<Explored>,
}

impl Contents {
    /// The first thing that is not the same in `other`.
    fn differs(&self, other: &Self) -> Option<String> {
        let pairs = self.entities.iter().zip(&other.entities);
        let one = pairs.into_iter().find(|(own, other)| own != other);
        match one {
            Some((own, other)) => Some(format!("{other:?} instead of {own:?}")),
            None if self != other => Some(format!("{other:?} instead of {self:?}")),
            None => None,
        }
    }
}

fn contents(server: &mut Server, nth: usize, cells: [CellId; 2]) -> Result<Contents, String> {
    let things = [ON_DECK, IN_CHEST, IN_HOLD];
    let universe = &mut server.all[nth];
    let campaign = universe.campaign();
    let scripts = &campaign.scripts;
    let mut all = Contents {
        entities: Vec::new(),
        floors: Vec::new(),
        locals: Vec::new(),
        waiting: 0,
        items: things.map(|item| scripts.items.get(&item).cloned()).into(),
        knows: [&scripts.spawned, &scripts.unescapable].map(|of| of.contains("deck")),
        map: (campaign.explored.iter())
            .find(|map| map.module == "deck")
            .cloned(),
    };
    for cell in cells {
        let snapshot = universe.cell_mut(cell).ok_or("an area is not there")?;
        all.entities.extend(snapshot.snapshot().entities.iter());
        let state = (universe.cell_script_state(cell)).ok_or("an area has no scripts")?;
        let floor = state.floor.iter().map(|(id, lying)| (*id, lying.clone()));
        all.floors.extend(floor);
        let locals = state
            .locals
            .iter()
            .map(|(key, value)| (key.clone(), *value));
        all.locals.extend(locals);
        all.waiting += state.delayed.len();
    }
    Ok(all)
}

/// Where the second player stands, and in which cell.
fn stands(server: &mut Server, nth: usize) -> Result<(CellId, [f32; 3]), String> {
    let universe = &mut server.all[nth];
    let cell = universe.seat_cell(GUEST).ok_or("the guest is gone")?;
    let snapshot = universe.cell_mut(cell).ok_or("no cell")?.snapshot();
    let body = snapshot.body(GUEST).and_then(|body| body.player);
    Ok((cell, soles(&body.ok_or("the guest has no place")?)))
}

/// What the script of the deck wrote down in the universe `nth`.
fn wrote(server: &Server, nth: usize) -> Option<String> {
    let state = server.all[nth].cell_script_state(SPACE)?;
    state.strings.get("late").cloned()
}

/// What a universe still has of the areas after the ship left.
fn remains(server: &Server, nth: usize) -> Vec<String> {
    let universe = &server.all[nth];
    let cells = universe.frames().keys();
    let cells = cells.filter(|cell| [DECK, HOLD, DECK_THERE, HOLD_THERE].contains(cell));
    let scripts = &universe.campaign().scripts;
    let known = [
        ("spawned", scripts.spawned.contains("deck")),
        ("unescapable", scripts.unescapable.contains("deck")),
    ];
    let known = known.into_iter().filter(|(_, is_known)| *is_known);
    (cells.map(|cell| format!("cell {}", cell.0)))
        .chain(known.map(|(what, _)| what.to_string()))
        .collect()
}

fn same(what: &str, was: &Contents, is: &Contents) -> Result<(), String> {
    match was.differs(is) {
        None => Ok(()),
        Some(how) => Err(format!("{what}: {how}")),
    }
}

/// The ship goes to another universe with all that is in its areas, and comes back. The host of
/// the other universe has other numbers for the areas.
fn everything_goes() -> Result<String, String> {
    let text = |why: Failed| why.to_string();
    let mut server = with_areas()?;
    let before = server.census()?;
    let was = contents(&mut server, 0, [DECK, HOLD])?;
    let (_, stood) = stands(&mut server, 0)?;
    let is_full = was.waiting == 1
        && was.items.iter().all(Option::is_some)
        && was.floors.len() == 2
        && was.knows == [true; 2]
        && was.entities.len() >= 3;
    if !is_full {
        return Err(format!("something is missing at the beginning: {was:?}"));
    }

    let ship = server.ship;
    let id = server.send(0, 1, ship).map_err(text)?;
    let left = remains(&server, 0);
    server.has_all(&before)?;
    server.run(3, |_| Vec::new());
    let handoff = server.post.read(id).map_err(text)?;
    let mut arrival = server.arrival_in(1, &handoff).map_err(text)?;
    for cell in &mut arrival.insides {
        *cell = if *cell == DECK {
            DECK_THERE
        } else {
            HOLD_THERE
        };
    }
    {
        let mut levels = levels(&server.space);
        let there = &mut server.all[1];
        (server.post.receive(there, id, &arrival, &mut levels)).map_err(text)?;
    }
    let there = [DECK_THERE, HOLD_THERE];
    same(
        "in the other universe",
        &was,
        &contents(&mut server, 1, there)?,
    )?;
    let (cell, stands_at) = stands(&mut server, 1)?;
    let moved = length(std::array::from_fn(|axis| stands_at[axis] - stood[axis]));
    let parent = (server.all[1].frames().get(&HOLD_THERE)).and_then(|frame| frame.parent);
    let has_carrier = server.all[1].entity_cell(ship) == Some(arrival.cell);
    server.has_all(&before)?;
    let early = wrote(&server, 1);

    // The player goes on, and so does the script.
    server.run(TICKS_A_SECOND, |nth| match nth {
        1 => vec![(GUEST, ahead(1.0))],
        _ => Vec::new(),
    });
    let (walks_in, walked_to) = stands(&mut server, 1)?;
    let walked = length(std::array::from_fn(|axis| {
        walked_to[axis] - stands_at[axis]
    }));
    server.run(5 * TICKS_A_SECOND, |_| Vec::new());
    let late = [wrote(&server, 0), wrote(&server, 1)];
    server.has_all(&before)?;
    for nth in [0, 1] {
        server.save(nth)?;
    }

    sees(&mut server.all[1], &map(seen_there));
    server.run(1, |_| Vec::new());
    let was = contents(&mut server, 1, there)?;
    let id = server.send(1, 0, ship).map_err(text)?;
    let left_there = remains(&server, 1);
    server.run(1, |_| Vec::new());
    server.receive(id).map_err(text)?;
    let mut is = contents(&mut server, 0, [DECK, HOLD])?;
    // The first universe had its part of the map all the time.
    let both = map(|column, row| seen_before(column, row) || seen_there(column, row));
    let has_map = is.map == Some(both);
    is.map = was.map.clone();
    same("after the return", &was, &is)?;
    server.run(TICKS_A_SECOND, |_| Vec::new());
    server.has_all(&before)?;
    for nth in [0, 1] {
        server.save(nth)?;
    }
    let files = server.post.store().names()?;
    check(
        left.is_empty()
            && left_there.is_empty()
            && (cell, parent) == (DECK_THERE, Some(DECK_THERE))
            && has_carrier
            && moved < 0.001
            && walks_in == DECK_THERE
            && walked > 1.0
            && early.is_none()
            && late == [None, Some("ran".to_string())]
            && was.waiting == 0
            && has_map
            && files.is_empty(),
        format!(
            "{} objects and characters, {} items on the floors and {} variables of scripts were the same in the other universe and after the return, in {} bytes. The first universe kept {left:?} and the second one {left_there:?}. The guest was moved by {moved:.4} m and then walked {walked:.1} m in cell {}. The script that waited wrote {late:?} in the two universes. The hold is beside {parent:?}. The map has the parts of both: {has_map}. {files:?} are left",
            was.entities.len(),
            was.floors.len(),
            was.locals.len(),
            handoff.encode().len(),
            walks_in.0,
        ),
    )
}

/// The other universe has the area already, and it is active or stored. The ship comes back with
/// all that is in it.
fn an_area_twice(is_stored: bool) -> Result<String, String> {
    let text = |why: Failed| why.to_string();
    let mut server = with_areas()?;
    let level = level_for(DECK, &server.space);
    let there = &mut server.all[1];
    there.activate_cell(DECK, CellFrame::root(DECK), level, WorldConfig::one_seat())?;
    if is_stored {
        there.demote_cell(DECK)?;
    }
    server.know();
    let before = server.census()?;
    let was = contents(&mut server, 0, [DECK, HOLD])?;
    let ship = server.ship;
    let id = server.send(0, 1, ship).map_err(text)?;
    server.run(1, |_| Vec::new());
    let there = server.all[1].to_head().encode();
    let refused = match server.receive(id) {
        Err(Failed::Refused(why)) => why,
        other => return Err(format!("the ship came: {other:?}")),
    };
    let is_same = server.all[1].to_head().encode() == there;
    server.decline(id).map_err(text)?;
    server.take_back(id).map_err(text)?;
    same(
        "after the return",
        &was,
        &contents(&mut server, 0, [DECK, HOLD])?,
    )?;
    server.run(1, |_| Vec::new());
    server.has_all(&before)?;
    check(
        refused == HandoffRefused::AreaTaken("deck".to_string()) && is_same,
        format!("the answer is {refused:?}. The other universe is the same after it: {is_same}"),
    )
}

/// The other universe has another area with the same name, for example from another set of mods.
fn another_level() -> Result<String, String> {
    let text = |why: Failed| why.to_string();
    let mut server = with_areas()?;
    let before = server.census()?;
    let was = contents(&mut server, 0, [DECK, HOLD])?;
    let ship = server.ship;
    let id = server.send(0, 1, ship).map_err(text)?;
    server.run(1, |_| Vec::new());
    let handoff = server.post.read(id).map_err(text)?;
    let arrival = server.arrival_in(1, &handoff).map_err(text)?;
    let space = server.space.clone();
    let mut module = crate::empty_module()?;
    module.name = "deck".to_string();
    let empty = level_for(DECK, &space).with_module(module);
    let there = server.all[1].to_head().encode();
    let refused = server.all[1].take_in(&handoff, &arrival, |cell| match cell {
        DECK => empty.clone(),
        _ => level_for(cell, &space),
    });
    let is_same = server.all[1].to_head().encode() == there;
    server.receive(id).map_err(text)?;
    same(
        "with the right area",
        &was,
        &contents(&mut server, 1, [DECK, HOLD])?,
    )?;
    server.has_all(&before)?;
    check(
        matches!(refused, Err(HandoffRefused::Damaged(_))) && is_same,
        format!(
            "the answer is {refused:?}. The universe is the same after it: {is_same}. The ship came when the host had the right area"
        ),
    )
}

/// Somebody aboard waits for another area. The ship leaves only when that is over.
fn somebody_waits() -> Result<String, String> {
    let text = |why: Failed| why.to_string();
    let mut server = with_areas()?;
    let guest = server.guest;
    let mut pending = sim::script::Pending::new(LEAVES, script_ncs::vm::ObjectId(guest.0));
    pending.origin_cell = DECK;
    let first = &mut server.all[0];
    let queue = |state: &mut sim::script::State| state.pending.push_back(pending);
    (first.with_cell_script_state_mut(DECK, queue)).ok_or("no deck")?;
    server.run(2, |_| Vec::new());
    let wanted = server.all[0].wanted_modules();
    let ship = server.ship;
    let there = server.all[0].to_head().encode();
    let refused = server.all[0].hand_off(ship, 1).err();
    let is_same = server.all[0].to_head().encode() == there;
    server.all[0].refuse_module("attic");
    server.run(2, |_| Vec::new());
    server.send(0, 1, ship).map_err(text)?;
    check(
        wanted.iter().any(|module| module == "attic")
            && refused == Some(HandoffRefused::Busy)
            && is_same,
        format!(
            "the host is asked for {wanted:?}, and the answer to the ship is {refused:?}. The universe is the same after it: {is_same}. The ship left when the host did not have the other area"
        ),
    )
}

pub(super) fn probes() -> Checks {
    vec![
        ("a ship and all that is in its areas", everything_goes()),
        ("an area that the other universe has", an_area_twice(false)),
        (
            "an area that the other universe has stored",
            an_area_twice(true),
        ),
        ("another area with the same name", another_level()),
        ("somebody aboard who waits for an area", somebody_waits()),
        (
            "a server that stops while a ship has areas inside",
            with_areas().and_then(|first| stops_anywhere(first, true)),
        ),
        (
            "handoffs of areas that are saved and replayed",
            repeats(with_areas),
        ),
    ]
}
