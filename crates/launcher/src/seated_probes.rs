//! `kjk sim probes "seated characters in the games"`: the creatures that a
//! module's own lists place, stepped with nobody giving a command.
//!
//! A creature that the level places at a chair has to stay where the level
//! put it. The executables set a creature's height from the walkmesh on every
//! update, and they push no body out of drawn geometry. TSLRCM's Iziz cantina
//! (`503ond`, issue 824) and Nar Shaddaa's pazaak den (`306nar`, issue 808)
//! each place four seated characters. Each module is stepped for 120 ticks.
//!
//! The probes also check the party's arrival at the spot of six creatures in
//! `301nar` and `101per`. Each of these spots has a floor drawn a little over
//! the walkmesh, and the party's arrival has to stand on the spot itself.
//!
//! A check that needs a game install passes and says it did not check when
//! the install is missing. The checks on TSLRCM's modules also need the Steam
//! Workshop item (`KJK_WORKSHOP=on`), and pass the same way without it.
//!
//! `KJK_SEATED_LIST` names `game:module` pairs, or `game:all` for every module
//! of a game. A census check then lists every creature of those modules that
//! stands off its place, with how far the first tick and the whole run moved
//! it. It also lists every creature whose soles stand more than `STAYS_M`
//! over the walkmesh under its place, as a body lifted onto a chair's seat
//! does.

use std::collections::BTreeSet;

use sim::module::ObjectKind;
use sim::probe::Checks;
use sim::{Kind, Snapshot, StepReason, TickInput, TickRate, step};

const TICKS: u64 = 120;
/// How far (metres) a creature may be from its place and still stand there.
const STAYS_M: f32 = 0.05;

/// One creature of a module: its tag, its place in the module's list (soles,
/// metres), and where its box origin (metres) stood at placement, after the
/// first tick and after the last.
struct Drift {
    tag: String,
    listed: [f32; 3],
    placed: [f32; 3],
    first: [f32; 3],
    last: [f32; 3],
}

fn flat(a: [f32; 3], b: [f32; 3]) -> f32 {
    ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2)).sqrt()
}

impl Drift {
    fn at(&self, x: f32, y: f32) -> bool {
        flat(self.listed, [x, y, 0.0]) <= STAYS_M
    }

    /// How far (metres, across the floor) the first tick moved it.
    fn first_m(&self) -> f32 {
        flat(self.placed, self.first)
    }

    /// How far (metres, across the floor) the whole run moved it.
    fn last_m(&self) -> f32 {
        flat(self.placed, self.last)
    }

    /// How far (metres, across the floor) its place is from the list's.
    fn placed_m(&self) -> f32 {
        flat(self.placed, self.listed)
    }

    /// How high (metres) its soles stood over the walkmesh under its place
    /// at placement; 0 where `level` has no walkmesh there.
    fn lifted_m(&self, level: &sim::Level) -> f32 {
        let [x, y, z] = self.placed;
        let soles = [x, y, z + sim::motion::SOLE_Z * collision::UNIT];
        level
            .nav()
            .and_then(|nav| nav.height(soles, f32::INFINITY, f32::INFINITY))
            .map_or(0.0, |floor| soles[2] - floor)
    }
}

type Rows = Vec<(u32, String, [f32; 3], [f32; 3])>;

/// The creatures of `snapshot` by id: tag, list place, box origin.
fn creatures(level: &sim::Level, snapshot: &Snapshot) -> Rows {
    let objects = sim::Instances::in_snapshot(level, snapshot);
    snapshot
        .entities
        .iter()
        .filter_map(|entity| {
            let Kind::Object(ObjectKind::Creature, index) = entity.kind else {
                return None;
            };
            let facts = objects.placements().find(|(at, _)| *at == index)?.1;
            Some((entity.id.0, facts.tag.clone(), facts.position, entity.position))
        })
        .collect()
}

/// `module` of `game` installed for one seat and stepped `TICKS` with no
/// input; `None` where this machine lacks the install.
fn drifts(game: &str, module: &str) -> Option<Result<(sim::Level, Vec<Drift>), String>> {
    crate::scenes::installer(&crate::discover(), game).ok()?;
    let mut world = match crate::scenes::installed(&crate::discover(), game, module, None, &[], &[])
    {
        Ok(world) => world,
        Err(error) => return Some(Err(format!("{module}: {error}"))),
    };
    let level = world.level().clone();
    let rate = TickRate::default();
    let start = world.snapshot();
    let placed = creatures(&level, &start);
    let (mut first, mut last) = (Vec::new(), start.clone());
    for k in 1..=TICKS {
        let tick = start.tick + k;
        last = step(&mut world, tick, &TickInput::default(), rate.msec(tick), StepReason::Authority);
        if k == 1 {
            first = creatures(&level, &last);
        }
    }
    let last = creatures(&level, &last);
    let origin = |rows: &Rows, id: u32| rows.iter().find(|row| row.0 == id).map(|row| row.3);
    let drifts = placed
        .iter()
        .filter_map(|(id, tag, listed, placed)| {
            Some(Drift {
                tag: tag.clone(),
                listed: *listed,
                placed: *placed,
                first: origin(&first, *id)?,
                last: origin(&last, *id)?,
            })
        })
        .collect();
    Some(Ok((level, drifts)))
}

/// Whether the creatures of `module` standing at `seats` (tag and place
/// across the floor, metres) stay where the level put them.
fn sitters_stay(game: &str, module: &str, seats: &[(&str, f32, f32)]) -> Result<String, String> {
    let (_, rows) = match drifts(game, module) {
        None => return Ok(format!("no {game} install: not checked")),
        Some(rows) => rows?,
    };
    let seated = |(tag, x, y): &(&str, f32, f32)| {
        rows.iter()
            .find(|row| row.tag.eq_ignore_ascii_case(tag) && row.at(*x, *y))
    };
    if seats.iter().all(|seat| seated(seat).is_none()) {
        return Ok(format!("no seated characters in {module}: not checked"));
    }
    let mut told = Vec::new();
    let mut moved = Vec::new();
    for (tag, x, y) in seats {
        let Some(row) = seated(&(*tag, *x, *y)) else {
            return Err(format!("no {tag} at {x}, {y} in {module}"));
        };
        let line = format!(
            "{tag} {:.2} m at placement, {:.2} after the first tick, {:.2} after {TICKS}",
            row.placed_m(),
            row.first_m(),
            row.last_m()
        );
        if row.placed_m() > STAYS_M || row.first_m() > STAYS_M || row.last_m() > STAYS_M {
            moved.push(line.clone());
        }
        told.push(line);
    }
    if moved.is_empty() {
        Ok(told.join("; "))
    } else {
        Err(format!("moved: {}", moved.join("; ")))
    }
}

fn iziz_card_table() -> Result<String, String> {
    sitters_stay(
        "tsl",
        "503ond",
        &[
            ("sittingswoopganger", 111.28, 91.70),
            ("sittingswoopganger", 104.05, 100.39),
            ("sittingcommfemale", 111.10, 88.52),
            ("sittingcommmale", 129.46, 114.61),
        ],
    )
}

fn pazaak_den() -> Result<String, String> {
    sitters_stay(
        "tsl",
        "306nar",
        &[
            ("barpat1", 66.84, -30.46),
            ("barpat4", 67.62, -27.49),
            ("weequayp", 66.97, 22.82),
            ("quarrenp2", 55.78, 25.59),
        ],
    )
}

/// Whether the party's arrival at each of `spots` (tag and place across the
/// floor, metres) of `module` stands on the spot.
fn party_stands(game: &str, module: &str, spots: &[(&str, f32, f32)]) -> Result<String, String> {
    if crate::scenes::installer(&crate::discover(), game).is_err() {
        return Ok(format!("no {game} install: not checked"));
    }
    let world = crate::scenes::installed(&crate::discover(), game, module, None, &[], &[])?;
    let level = world.level().clone();
    let objects = sim::Instances::of(&level, &[]);
    let mut off = Vec::new();
    for (tag, x, y) in spots {
        let spot = objects
            .placements()
            .find(|(_, facts)| {
                facts.kind == ObjectKind::Creature
                    && facts.tag.eq_ignore_ascii_case(tag)
                    && flat(facts.position, [*x, *y, 0.0]) <= STAYS_M
            })
            .map(|(_, facts)| facts.position)
            .ok_or(format!("no {tag} at {x}, {y} in {module}"))?;
        if party_off(&level, spot) {
            off.push(format!("{tag} at {x}, {y}"));
        }
    }
    if off.is_empty() {
        Ok(format!("{} spots of {module}", spots.len()))
    } else {
        Err(format!("the party's arrival stands off: {off:?}"))
    }
}

/// The party's arrival at Unknown World's shore (`unk41_sw41ada`): a
/// companion stands within 3 m of the arrival, on ground a route leads back
/// from.
fn party_on_unknown_world_shore() -> Result<String, String> {
    if crate::scenes::installer(&crate::discover(), "k1").is_err() {
        return Ok("no k1 install: not checked".into());
    }
    let world = crate::scenes::installed(&crate::discover(), "k1", "unk_m41ad", None, &[], &[])?;
    let level = world.level().clone();
    let arrival = [163.67, 132.02, 35.45];
    let at = sim::probe_party_place(&level, arrival).ok_or("no place for a companion")?;
    let units = collision::UNIT;
    let origin = sim::origin_at(arrival);
    let apart = flat([at[0] * units, at[1] * units, 0.0], arrival);
    let routed = sim::walk::leads(&level, at, origin, &|_| sim::ObjectState::default());
    if apart <= 3.0 && routed {
        Ok(format!("a companion stands {apart:.2} m from the arrival, with a route back"))
    } else {
        Err(format!("a companion stands {apart:.2} m from the arrival, route back {routed}"))
    }
}

fn party_at_atton_and_the_guards() -> Result<String, String> {
    party_stands(
        "tsl",
        "101per",
        &[
            ("atton", 65.90, -15.02),
            ("g_assassindrd01", 76.35, -24.91),
            ("g_assassindrd01", 91.95, -9.92),
            ("g_assassindrd01", 96.59, -75.88),
        ],
    )
}

fn party_at_nar_shaddaa_spots() -> Result<String, String> {
    party_stands(
        "tsl",
        "301nar",
        &[("c9t9", -64.36, 46.92), ("guron", -59.60, 64.28)],
    )
}

/// The census of `game`'s modules (or the `pairs`'): per module the
/// creatures that moved at placement, after the first tick and after the
/// run, then the party's places at each creature's spot that are off it.
fn census(game: &str, modules: Option<Vec<String>>) -> Result<String, String> {
    let discovery = crate::discover();
    let modules = match modules {
        Some(modules) => modules,
        None => {
            let (_, index, _) = crate::script_verbs::open(&discovery, game)?;
            vfs::resolver::Resolver::modules(&index)
        }
    };
    let (mut total, mut placed, mut first, mut last, mut party, mut lifted) = (0, 0, 0, 0, 0, 0);
    let mut lines = Vec::new();
    let mut seen = BTreeSet::new();
    for module in &modules {
        if !seen.insert(module.clone()) {
            continue;
        }
        let (level, rows) = match drifts(game, module) {
            None => return Ok(format!("no {game} install: not checked")),
            Some(Err(_)) => continue,
            Some(Ok(found)) => found,
        };
        for row in &rows {
            total += 1;
            let (a, b, c) = (
                row.placed_m() > STAYS_M,
                row.first_m() > STAYS_M,
                row.last_m() > STAYS_M,
            );
            let sent = party_off(&level, row.listed);
            let rise = row.lifted_m(&level);
            let up = rise > STAYS_M;
            placed += usize::from(a);
            first += usize::from(b);
            last += usize::from(c);
            party += usize::from(sent);
            lifted += usize::from(up);
            if a || b || c || sent || up {
                lines.push(format!(
                    "{module} {} at {:.2},{:.2}: placement {:.2} m, tick 1 {:.2} m, tick {TICKS} {:.2} m, soles {rise:.2} m over the walkmesh{}",
                    row.tag,
                    row.listed[0],
                    row.listed[1],
                    row.placed_m(),
                    row.first_m(),
                    row.last_m(),
                    if sent { ", party off" } else { "" }
                ));
            }
        }
    }
    lines.push(format!(
        "{game}: {total} creatures; off their place at placement {placed}, after the first tick {first}, after {TICKS} ticks {last}; over the walkmesh at placement {lifted}; party arrival off their spot {party}"
    ));
    Ok(lines.join("\n"))
}

/// Whether the party's arrival at `spot` (soles, metres) stands off it.
fn party_off(level: &sim::Level, spot: [f32; 3]) -> bool {
    let Some(nav) = level.nav() else {
        return false;
    };
    if nav.height(spot, f32::INFINITY, f32::INFINITY).is_none() {
        return false;
    }
    sim::probe_party_place(level, spot).is_none_or(|at| {
        flat(
            [at[0] * collision::UNIT, at[1] * collision::UNIT, 0.0],
            spot,
        ) > STAYS_M
    })
}

pub fn probes() -> Checks {
    let mut checks: Checks = vec![
        (
            "the card table's gang in Iziz's cantina stays seated",
            iziz_card_table(),
        ),
        ("the pazaak den's players stay seated", pazaak_den()),
        (
            "the party's arrival stands at Atton's and the guards' spots in Peragus",
            party_at_atton_and_the_guards(),
        ),
        (
            "the party's arrival stands at two Nar Shaddaa spots",
            party_at_nar_shaddaa_spots(),
        ),
        (
            "the party's arrival on Unknown World's shore has a route back",
            party_on_unknown_world_shore(),
        ),
    ];
    if let Ok(list) = std::env::var("KJK_SEATED_LIST") {
        let told: Result<Vec<String>, String> = list
            .split(',')
            .map(|pair| {
                let (game, module) = pair.split_once(':').unwrap_or(("tsl", pair));
                let modules = (module != "all").then(|| vec![module.to_string()]);
                census(game, modules)
            })
            .collect();
        checks.push((
            "census of the modules in KJK_SEATED_LIST",
            told.map(|told| told.join("\n")),
        ));
    }
    checks
}
