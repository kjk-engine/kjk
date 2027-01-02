//! Checks of the most that a record can have. A record with more is refused while it is read,
//! and the message names the field. A record with a few lines could otherwise fill the memory of
//! a server, or it could make a vehicle that no shot hits.

use std::fmt::Write;

use sim::probe::{Checks, check};
use sim_core::InternId;

use crate::with_a_mod;

const MOD: &str = "probe.limits";

/// The start of a record of the mod.
fn record(id: &str) -> String {
    format!("[[records]]\nrecord = \"{MOD}:{id}\"\n[records.fields]\n")
}

/// A vehicle with these lines in its record.
fn vehicle(name: &str, lines: &str) -> String {
    let start = record(&format!("vehicle/{name}"));
    format!("{start}name = \"Toy\"\nmass_kg = 5.0\n{lines}\n")
}

/// `count` items of a list, from the number of each.
fn list(count: usize, item: impl Fn(usize) -> String) -> String {
    let items: Vec<String> = (0..count).map(item).collect();
    format!("[{}]", items.join(", "))
}

/// A hall with narrow slits in its left wall. `across` of them stand and as many lie, so they
/// cut the wall into a grid. The hall is 100 m long and 100 m high.
fn grid(across: usize) -> String {
    let slits = list(2 * across, |nth| {
        let at = (nth / 2) as f32 * 0.5 + 1.0;
        let end = at + 0.1;
        match nth % 2 {
            0 => format!("{{ from = [{at:.2}, 49.0, 0.5], to = [{end:.2}, 51.0, 99.0] }}"),
            _ => format!("{{ from = [0.5, 49.0, {at:.2}], to = [99.0, 51.0, {end:.2}] }}"),
        }
    });
    let room = "{ from = [0.0, 0.0, 0.0], to = [100.0, 50.0, 100.0] }";
    vehicle(
        "hall",
        &format!("inside = {{ rooms = {{ hall = {room} }}, doorways = {slits} }}"),
    )
}

/// A floor with `count` stairs. Each has 400 steps.
fn stairs(count: usize) -> String {
    let stairs = list(count, |_| {
        "{ from = [0.0, 0.0, 0.0], to = [50.0, 2.0, 100.0], up_deg = 0.0 }".into()
    });
    let floor = "{ from = [-1.0, -1.0, -1.0], to = [51.0, 3.0, 0.0] }";
    vehicle(
        "tower",
        &format!("inside = {{ walls = [{floor}], stairs = {stairs} }}"),
    )
}

/// A piece of furniture with so many shapes and boxes, and a ship in which it stands `times`
/// times.
fn furniture([shapes, solids]: [usize; 2], times: usize) -> String {
    let small = |_| "{ from = [0.0, 0.0, 0.0], to = [0.1, 0.1, 0.1] }".to_string();
    let (shapes, solids) = (list(shapes, small), list(solids, small));
    let piece = record("furniture/shelf");
    let placed = list(times, |_| {
        format!("{{ kind = \"{MOD}:furniture/shelf\", at = [0.0, 0.0, 0.0] }}")
    });
    let floor = "{ from = [-1.0, -1.0, -1.0], to = [5.0, 5.0, 0.0] }";
    let ship = vehicle(
        "store",
        &format!("inside = {{ walls = [{floor}], furniture = {placed} }}"),
    );
    format!(
        "{piece}size = [1.0, 1.0, 1.0]\ncolor = [0.5, 0.5, 0.5]\nshapes = {shapes}\nsolids = {solids}\n{ship}"
    )
}

/// A truck with `places` places for turrets, and `parts` turrets that fit all of them. Each
/// turret has 16 places for guns.
fn turrets(places: usize, parts: usize) -> String {
    let mut lines = "hardpoints = {".to_string();
    for nth in 0..places {
        let comma = if nth == 0 { "" } else { "," };
        let _ = write!(lines, "{comma} at_{nth} = {{ kinds = [\"weapon\"] }}");
    }
    let mut text = vehicle("truck", &format!("{lines} }}"));
    let own: Vec<String> = (0..16)
        .map(|nth| format!("gun_{nth} = {{ kinds = [\"weapon\"] }}"))
        .collect();
    for nth in 0..parts {
        let start = record(&format!("part/turret_{nth}"));
        let own = own.join(", ");
        let _ = writeln!(
            text,
            "{start}name = \"Turret\"\nkind = \"weapon\"\nhardpoints = {{ {own} }}"
        );
    }
    text
}

/// Two groups of ships, the first one with `first` ships.
fn fight(groups: usize) -> String {
    let mut text = record("encounter/swarm");
    let ship = "ship = \"kjk.vehicles:vehicle/courier\"\npilot = \"kjk.vehicles:pilot/regular\"";
    for nth in 0..groups {
        let _ = writeln!(text, "[records.fields.groups.g{nth}]\n{ship}\ncount = 32");
    }
    text
}

/// A shot with one more line.
fn shot(line: &str) -> String {
    let start = record("shot/beam");
    format!("{start}speed_m_s = 100.0\nlife_ms = 1000\ndamage = 5\n{line}\n")
}

/// `count` paths from one end of a valley to the other and back, `rounds` times.
fn paths(count: usize, rounds: usize) -> String {
    let points = list(rounds, |nth| {
        let side = if nth % 2 == 0 { -500 } else { 500 };
        format!("[{side}.0, {nth}.0, 0.0]")
    });
    (0..count)
        .map(|nth| format!("{}points = {points}\n", record(&format!("path/way_{nth}"))))
        .collect()
}

/// Every record is refused with the name of the field in the message.
fn refuses(cases: &[(&str, String)]) -> Result<String, String> {
    let mut said = Vec::new();
    for (field, records) in cases {
        let text = format!("schema = 1\n{records}");
        match with_a_mod(MOD, &text) {
            Err(why) if why.contains(field) => said.push(*field),
            Err(why) => {
                let why: String = why.chars().take(600).collect();
                return Err(format!("the message does not name `{field}`: {why}"));
            }
            Ok(_) => return Err(format!("the record with a wrong `{field}` is allowed")),
        }
    }
    Ok(format!("refused in {}", said.join(", ")))
}

/// Records that have almost as much as they can have are still allowed.
fn allows() -> Result<String, String> {
    let text = format!(
        "schema = 1\n{}{}{}{}{}{}",
        grid(20),
        stairs(5),
        furniture([200, 100], 15),
        turrets(16, 16),
        fight(16),
        shot("radius_m = 0.0\nwidth_m = 0.0\nlength_m = 0.0")
    );
    let catalog = with_a_mod(MOD, &text)?;
    let boxes = |name: &str| -> Result<usize, String> {
        let id = InternId::of(&format!("{MOD}:vehicle/{name}"));
        let inside = catalog.vehicle(id).and_then(|ship| ship.inside.as_ref());
        Ok(inside.ok_or("the ship has no room")?.solids().count())
    };
    let [hall, tower, store] = [boxes("hall")?, boxes("tower")?, boxes("store")?];
    check(
        hall > 400 && tower == 2_001 && store == 1_501,
        format!("the hall has {hall} boxes, the tower has {tower} and the store has {store}"),
    )
}

fn insides() -> Result<String, String> {
    let many = |count| {
        let more = list(count, |nth| format!("\"area_{nth}\""));
        let area = format!(
            "{{ module = \"ebo_m12aa\", at = [0.0, 0.0, 0.0], facing_deg = 0.0, more = {more} }}"
        );
        vehicle("large", &format!("inside = {{ area = {area} }}"))
    };
    refuses(&[
        ("inside.rooms.hall", grid(60)),
        ("inside.stairs[5]", stairs(100)),
        ("it has 3000 stairs", stairs(3_000)),
        ("inside.furniture[20]", furniture([1, 100], 40)),
        ("inside.furniture[40]", furniture([200, 0], 100)),
        ("shapes", furniture([300, 0], 1)),
        ("solids", furniture([1, 300], 1)),
        ("inside.area.more", many(70)),
    ])
}

fn vehicles() -> Result<String, String> {
    let cube = |_| "{ at = [0.0, 0.0, 0.0], half = [1.0, 1.0, 1.0] }".to_string();
    let exits = list(40, |_| "[0.0, 0.0, 0.0]".into());
    let seat = format!(
        "seats = {{ own = {{ kind = \"pilot\", at = [0.0, 0.0, 0.0], exits = {exits} }} }}"
    );
    let files = list(70, |_| "\"probe.limits:collision/one\"".into());
    let turned = "hardpoints = { nose = { kinds = [\"weapon\"], half = [0.5, -0.5, 0.5] } }";
    refuses(&[
        (
            "hull",
            vehicle("toy", &format!("hull = {}", list(300, cube))),
        ),
        ("seats.own.exits", vehicle("toy", &seat)),
        (
            "it has 70 files",
            vehicle("toy", &format!("collision = {files}")),
        ),
        ("hardpoints.nose.half", vehicle("toy", turned)),
        ("5120 places for other parts", turrets(16, 20)),
        ("it has 640 ships", fight(20)),
    ])
}

fn shots() -> Result<String, String> {
    refuses(&[
        ("radius_m", shot("radius_m = -0.5")),
        ("width_m", shot("width_m = -0.1")),
        ("length_m", shot("length_m = -1.0")),
    ])
}

fn long_paths() -> Result<String, String> {
    refuses(&[
        ("65536 places", paths(1, 400)),
        ("1048576 together", paths(30, 200)),
    ])
}

/// The probe group `limits of records`.
pub fn probes() -> Checks {
    vec![
        ("large records below the limits are allowed", allows()),
        ("an inside with too many boxes is refused", insides()),
        (
            "a vehicle with too much of something is refused",
            vehicles(),
        ),
        ("a shot that is thinner than nothing is refused", shots()),
        ("paths that are too long are refused", long_paths()),
    ]
}
