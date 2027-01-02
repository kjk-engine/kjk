//! Checks of the file that a save of a campaign with flights has beside its world, and of the
//! numbers that the modules of such a campaign get.

use sim::InternId;
use sim::probe::{Checks, check};

use super::*;

fn request(module: &str) -> InstallRequest {
    InstallRequest {
        game: "k1".into(),
        module: module.into(),
        arrival: "wp_door".into(),
        seats: 3,
        players: 2,
    }
}

/// A campaign that was saved in its second module.
fn saved() -> Result<Saved, String> {
    let level = sim::determinism::proving_ground();
    let home = CellId(1);
    let world = SimWorld::new_with_rules(
        WorldConfig::one_seat(),
        level,
        Arc::new(rules::RuleBook::defaults()),
    );
    let mut world = world.map_err(|why| why.to_string())?;
    let hash = *blake3::hash(&world.snapshot().encode()).as_bytes();
    let mut universe = Universe::from_single_cell(CellWorld::from_sim(home, world), 7);
    Ok(Saved {
        world: hash,
        home,
        known: [
            (FIRST, request("danm13")),
            (home, request("danm14aa")),
            (CellId(5), request("tat_m17ab")),
        ]
        .into(),
        keys: Vec::from_iter(SeatKey::of(7).map(|key| (Seat(2), key))),
        head: universe.to_head().encode(),
    })
}

/// The file is the same after it was read, and a damaged one is refused.
fn is_read_again() -> Result<String, String> {
    let saved = saved()?;
    let bytes = saved.encode();
    let read = Saved::decode(&bytes).map_err(|why| why.to_string())?;
    let begins = read.begins()?;
    let mut other = bytes.clone();
    other[0] ^= 1;
    let mut newer = bytes.clone();
    newer[4] += 1;
    let longer = [&bytes[..], &[0]].concat();
    let wrong = [&other[..], &newer, &longer, &bytes[..bytes.len() - 1], &[]];
    let refused = wrong.iter().filter(|wrong| Saved::decode(wrong).is_err());
    let refused = refused.count();
    check(
        read == saved && begins == request("danm14aa") && refused == wrong.len(),
        format!(
            "the file has {} bytes and is the same after it was read: {}. The players begin in {}. {refused} of {} damaged files are refused",
            bytes.len(),
            read == saved,
            begins.module,
            wrong.len()
        ),
    )
}

/// A save that was made in space needs the mod with the flights, and says so. A save that was made
/// in an area does not.
fn needs_flights() -> Result<String, String> {
    let (mut universe, home) = vehicle_fixtures::landing::in_space()?;
    let in_space = Saved {
        world: [0; 32],
        home,
        known: [(FIRST, request("field"))].into(),
        keys: Vec::new(),
        head: universe.to_head().encode(),
    };
    let without = in_space.needs_flights(false);
    let with = in_space.needs_flights(true);
    let on_ground = saved()?.needs_flights(false);
    check(
        home != FIRST
            && without == Err(MADE_IN_SPACE.to_string())
            && with.is_ok()
            && on_ground.is_ok(),
        format!(
            "without the mod a save in space says {without:?}, and with it {with:?}. A save in an area says {on_ground:?}"
        ),
    )
}

/// A campaign can be saved while the ship of the player is in space. The save has the name of the
/// planet there, and it belongs to the area in which the players begin who load it.
fn saves_in_space() -> Result<String, String> {
    let (mut universe, home) = vehicle_fixtures::landing::in_space()?;
    let mut at = universe.in_galaxy(home).ok_or("the ship is nowhere")?;
    let copy = copy(&mut universe, Seat(0))?;
    // The names of the planets of KOTOR are in the files of the game. This one has its own.
    let planet = InternId::of("kjk.space:body/halvane_prime");
    let place = copy.level.universe().place_mm(planet, at.galaxy_ms);
    at.spot = place.map(|at_mm| Spot::In {
        system: InternId::of("kjk.space:system/halvane"),
        at_mm,
    });
    let title = title_in_space(&copy.level, Some(&at), None);
    let nowhere = title_in_space(&copy.level, None, None);
    let on_ground = title_in_space(&sim::determinism::proving_ground(), None, None);
    let known = Known::new([(FIRST, request("field"))].into());
    let area = copy.rest.area();
    let mut meta = saves::Meta::default();
    belongs(&mut meta, known.all().get(&area));
    check(
        copy.save.level != sim::determinism::proving_ground().id()
            && title.as_deref() == Some("Halvane Prime - Space")
            && nowhere.as_deref() == Some("Space")
            && on_ground.is_none()
            && area == FIRST
            && (meta.game.as_deref(), meta.module.as_str()) == (Some("k1"), "field"),
        format!(
            "the save is called {title:?}, and {nowhere:?} far away from everything. An area has the answer {on_ground:?}. The save belongs to the module {:?} of {:?}",
            meta.module, meta.game
        ),
    )
}

/// The area that loads first for a save from space has the look of the save for everybody.
fn looks_as_in_space() -> Result<String, String> {
    const LOOK: [i16; 3] = [-3_000, 9_000, 0];
    let (mut universe, home) = vehicle_fixtures::landing::in_space()?;
    let mut input = sim::TickInput::default();
    let command = sim::Command {
        angles: LOOK,
        ..sim::Command::default()
    };
    input.insert(Seat(0), command);
    let ship = universe.cell_mut(home).ok_or("the ship is nowhere")?;
    let tick = ship.snapshot().tick + 1;
    universe.step(tick, &input, 8, sim::StepReason::Authority);
    let area = sim::determinism::proving_ground();
    let area = SimWorld::new(WorldConfig::one_seat(), area).map_err(|why| why.to_string())?;
    let mut area = { area }.snapshot();
    let looks = |area: &Snapshot| {
        let body = area.body(Seat(0)).and_then(|body| body.player.as_ref());
        body.map(|player| player.command_angles)
    };
    let before = looks(&area);
    look_as_in(&mut universe, &mut area);
    let after = looks(&area);
    check(
        before != Some(LOOK) && after == Some(LOOK),
        format!(
            "the pilot looks at {LOOK:?}, and in the area first at {before:?} and then at {after:?}"
        ),
    )
}

/// A module keeps its cell, and a new one gets a number that nobody had.
fn keeps_numbers() -> Result<String, String> {
    let known = Known::new(saved()?.known);
    let old = known.cell_of("DANM13");
    let unknown = known.cell_of("sta_m45aa");
    let new = known.add(request("sta_m45aa"));
    let again = known.cell_of("sta_m45aa");
    let first = Known::default().add(request("end_m01aa"));
    check(
        old == Some(FIRST)
            && unknown.is_none()
            && new == CellId(6)
            && again == Some(new)
            && first == FIRST,
        format!(
            "a module of the save has the cell {old:?}. A new module gets {new:?} and keeps it: {}. The first module of a campaign gets {first:?}",
            again == Some(new)
        ),
    )
}

pub fn probes() -> Checks {
    vec![
        ("the universe of a save is read again", is_read_again()),
        ("modules keep their cells", keeps_numbers()),
        ("a save made in space needs flights", needs_flights()),
        ("a campaign is saved in space", saves_in_space()),
        (
            "the area of a save from space has its look",
            looks_as_in_space(),
        ),
    ]
}
