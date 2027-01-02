//! Checks of the record files as kjk Studio's vehicle editor changes them
//! (`studio_core::records`).

use std::path::PathBuf;

use serde_json::json;
use sim::Engine;
use sim::probe::{Checks, check};
use studio_core::records::{ContentMod, Entry, KINDS};

const MANIFEST: &str = r#"[mod]
id = "probe_ships"
name = "Ships of the check"
version = "0.1.0"
game = "k1"
tier = 1
engine_api = "0.1"
"#;

/// A ship with comments in all the places where somebody may write one.
const SHIP: &str = r#"# The first line is about the file.
schema = 1
record = "probe_ships:vehicle/tug"

[fields]
name = "Tug" # what the player reads
mass_kg = 9000
hull = [
    { at = [0.0, 0.0, 0.0], half = [4.0, 1.5, 1.0] }, # the body
    { at = [-1.0, 2.5, 0.0], half = [1.0, 1.0, 0.4] }, # the left wing
]
tuning = { vacuum = "kjk.vehicles:handling/courier_space" }

# Who flies it.
[fields.seats.pilot]
order = 0
kind = "pilot"
at = [2.0, 0.0, 0.2] # behind the window
channels = ["flight"]

[fields.hardpoints.gun_left]
order = 0
kinds = ["weapon"]
size = 1
at = [3.0, 1.0, -0.5]
turn_deg = [5.0, 0.0, 0.0]

[fields.loadout]
gun_left = "kjk.vehicles:part/light_laser_cannon" # the usual gun
"#;

/// A few changes of a ship that comes with kjk.
const COURIER: &str = r#"schema = 1
record = "kjk.vehicles:vehicle/courier"

[fields]
hull_points = 2500
"#;

const LOADOUT: &str = r#"schema = 1
record = "probe_ships:loadout/bare_tug"

[fields]
name = "Bare tug"
vehicle = "probe_ships:vehicle/tug"

[fields.parts]
gun_left = "kjk.vehicles:part/light_ion_cannon"
"#;

/// A mod in a folder of its own, which goes away with it.
struct Folder(PathBuf);

impl Folder {
    fn new(name: &str) -> Result<Self, String> {
        let folder = format!("kjk-vehicle-editor-{}-{name}", std::process::id());
        let made = Self(std::env::temp_dir().join(folder));
        std::fs::create_dir_all(made.0.join("records")).map_err(|error| error.to_string())?;
        for (file, text) in [
            ("mod.toml", MANIFEST),
            ("records/tug.rec.toml", SHIP),
            ("records/courier.rec.toml", COURIER),
            ("records/bare_tug.rec.toml", LOADOUT),
        ] {
            made.write(file, text)?;
        }
        Ok(made)
    }

    fn write(&self, file: &str, text: &str) -> Result<(), String> {
        std::fs::write(self.0.join(file), text).map_err(|error| error.to_string())
    }

    fn read(&self, file: &str) -> Result<String, String> {
        std::fs::read_to_string(self.0.join(file)).map_err(|error| error.to_string())
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        // A folder that stays costs a few hundred bytes of the temporary files.
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

pub fn probes() -> Checks {
    vec![
        ("a change of a record keeps the rest of its file", keeps()),
        ("items are added, renamed and taken away", items()),
        ("a mod changes a vehicle of kjk", patches()),
        ("the check says at once what is wrong", problems()),
        ("a ship gets a room inside", room()),
        ("the editor saves what it changed and nothing else", saves()),
        (
            "the editor knows the ships of the mod's game",
            ships_of_a_game(),
        ),
        ("every kind of record is in the list", kinds()),
    ]
}

fn open(folder: &Folder, id: &str) -> Result<(ContentMod, Entry), String> {
    let own = (vehicle_builtin::records()?, vehicle_builtin::models());
    let held = ContentMod::open(&folder.0, &[], own)?;
    let entry = (held.entries().into_iter())
        .find(|entry| entry.id == id)
        .ok_or_else(|| format!("{id} is not in the list"))?;
    Ok((held, entry))
}

/// A mod for each game changes a ship that only this game has.
fn ships_of_a_game() -> Result<String, String> {
    let parts = [
        vehicle_builtin::register,
        space_builtin::register,
        space_kotor::register,
    ];
    let engine = Engine::of(parts).map_err(|why| why.to_string())?;
    let mut found = Vec::new();
    for (game, ship) in [("k1", "leviathan"), ("tsl", "ravager")] {
        let folder = Folder::new(game)?;
        folder.write(
            "mod.toml",
            &MANIFEST.replace("\"k1\"", &format!("\"{game}\"")),
        )?;
        let id = format!("kjk.space:vehicle/{ship}");
        let change = COURIER.replace("kjk.vehicles:vehicle/courier", &id);
        folder.write("records/ship.rec.toml", &change)?;
        let held = ContentMod::open_in(&engine, &folder.0, &[], vehicle_builtin::models())?;
        let entry = (held.entries().into_iter())
            .find(|entry| entry.id == id)
            .ok_or_else(|| format!("{id} is not in the list"))?;
        let problems = held.checked.problems.len();
        let points = held.get(&entry, "hull_points").and_then(|own| own.as_f64());
        if problems > 0 || points != Some(2500.0) || held.get(&entry, "name").is_none() {
            return Err(format!(
                "{id} has {points:?} hull points in the editor, and there are {problems} problems"
            ));
        }
        found.push(ship);
    }
    Ok(format!("the mods change {found:?}"))
}

fn kinds() -> Result<String, String> {
    let kinds = vehicle_api::records::schemas().map(|(kind, _)| kind);
    let missing: Vec<&str> = (kinds.into_iter())
        .filter(|kind| KINDS.iter().all(|(listed, _)| listed != kind))
        .collect();
    check(
        missing.is_empty() && KINDS.len() == kinds.len(),
        format!("{} kinds are in the list, without {missing:?}", KINDS.len()),
    )
}

const TUG: &str = "probe_ships:vehicle/tug";

fn keeps() -> Result<String, String> {
    let folder = Folder::new("keeps")?;
    let (mut held, entry) = open(&folder, TUG)?;
    if held.text_of(&entry) != SHIP {
        return Err("the text changed when it was opened".into());
    }
    held.set(&entry, "seats.pilot.at", &json!([2.5, 0.0, 0.2]))?;
    held.set(&entry, "hull[1].half[0]", &json!(1.25))?;
    held.set(&entry, "mass_kg", &json!(9500.0))?;
    let wanted = SHIP
        .replace("at = [2.0, 0.0, 0.2]", "at = [2.5, 0.0, 0.2]")
        .replace("half = [1.0, 1.0, 0.4]", "half = [1.25, 1.0, 0.4]")
        .replace("mass_kg = 9000", "mass_kg = 9500");
    let text = held.text_of(&entry);
    let is_right = text == wanted;
    held.undo();
    let after = held.text_of(&entry);
    held.redo();
    check(
        is_right && after == SHIP && held.text_of(&entry) == wanted,
        format!(
            "three numbers changed, and one step of undo gives the old text again. The text is now:\n{text}"
        ),
    )
}

fn items() -> Result<String, String> {
    let folder = Folder::new("items")?;
    let (mut held, entry) = open(&folder, TUG)?;
    let wing = json!({ "at": [-1.0, -2.5, 0.0], "half": [1.0, 1.0, 0.4] });
    held.set(&entry, "hull[2]", &wing)?;
    let seat = json!({ "order": 1, "kind": "passenger", "at": [1.0, 0.0, 0.2] });
    held.set(&entry, "seats.guest", &seat)?;
    held.end_step();
    let with_both = held.text_of(&entry);
    let left = "half = [1.0, 1.0, 0.4] }, # the left wing\n";
    let new_wing = "    { at = [-1.0, -2.5, 0.0], half = [1.0, 1.0, 0.4] },\n";
    let new_seat = r#"channels = ["flight"]

[fields.seats.guest]
order = 1
kind = "passenger"
at = [1.0, 0.0, 0.2]
"#;
    let wanted_both = SHIP
        .replace(left, &format!("{left}{new_wing}"))
        .replace("channels = [\"flight\"]\n", new_seat);
    held.rename(&entry, "hardpoints.gun_left", "nose_gun")?;
    held.end_step();
    let part = |held: &ContentMod, entry: &Entry, path: &str| {
        (held.get(entry, path).and_then(|part| part.as_str())).map(str::to_string)
    };
    let own = part(&held, &entry, "loadout.nose_gun");
    let entries = held.entries();
    let bare = entries.iter().find(|entry| entry.kind == "loadout");
    let bare = bare.and_then(|bare| part(&held, bare, "parts.nose_gun"));
    let problems = held.checked.problems.len();
    held.remove(&entry, "hull[0]")?;
    held.remove(&entry, "seats.guest")?;
    let boxes = held.get(&entry, "hull").and_then(|hull| hull.as_array());
    let boxes = boxes.map_or(0, Vec::len);
    let is_gone = held.get(&entry, "seats.guest").is_none();
    let numbers = held.numbers(&entry);
    let after = held.text_of(&entry);
    let body = "    { at = [0.0, 0.0, 0.0], half = [4.0, 1.5, 1.0] }, # the body\n";
    let hull = |text: &str| {
        let hull = text.split_once("hull = ").map(|(_, hull)| hull);
        let hull = hull.and_then(|hull| hull.split_once("\n]"));
        hull.map(|(hull, _)| hull.to_string())
    };
    let is_hull_right = hull(&after) == hull(&wanted_both.replace(body, ""));
    check(
        with_both == wanted_both
            && is_hull_right
            && own.as_deref() == Some("kjk.vehicles:part/light_laser_cannon")
            && bare.as_deref() == Some("kjk.vehicles:part/light_ion_cannon")
            && problems == 0
            && boxes == 2
            && is_gone
            && !numbers.is_empty(),
        format!(
            "the parts went along with the hardpoint ({own:?}, {bare:?}), {problems} problems, {boxes} boxes, and the numbers are {numbers:?}. With the new items the text was:\n{with_both}\nWithout them it is:\n{after}"
        ),
    )
}

fn patches() -> Result<String, String> {
    let folder = Folder::new("patches")?;
    let (mut held, entry) = open(&folder, "kjk.vehicles:vehicle/courier")?;
    let boxes = |held: &ContentMod| {
        let hull = held.get(&entry, "hull").and_then(|hull| hull.as_array());
        hull.cloned().unwrap_or_else(Vec::new)
    };
    let before = boxes(&held);
    held.set(&entry, "hull[1].at[2]", &json!(0.5))?;
    let after = boxes(&held);
    held.remove(&entry, "seats.copilot")?;
    let text = held.text_of(&entry);
    let is_gone = held.get(&entry, "seats.copilot").is_none();
    check(
        before.len() == 3
            && after.len() == 3
            && after[0] == before[0]
            && after[1]["at"][2] == json!(0.5)
            && is_gone
            && held.checked.problems.is_empty(),
        format!(
            "the whole hull is in the file of the mod now, and the copilot's seat is gone:\n{text}"
        ),
    )
}

/// The boxes of a room, and the warnings about places where nobody can stand.
fn room() -> Result<String, String> {
    let folder = Folder::new("room")?;
    let (mut held, courier) = open(&folder, "kjk.vehicles:vehicle/courier")?;
    let of_rooms = |held: &ContentMod| -> Vec<String> {
        let warnings = held.checked.warnings.iter();
        warnings
            .filter(|says| says.contains("nobody can stand"))
            .cloned()
            .collect()
    };
    let of_courier = of_rooms(&held);
    // The shield generator of the courier stands here.
    let into = json!([-5.0, 0.0, -1.0]);
    held.set(&courier, "hardpoints.shield.repair_at", &into)?;
    let in_the_way = of_rooms(&held);
    held.undo();

    let entry = (held.entries().into_iter())
        .find(|entry| entry.id == TUG)
        .ok_or("the tug is gone")?;
    let floor = json!({ "from": [-4.0, -1.5, -1.0], "to": [4.0, 1.5, -0.9] });
    held.set(&entry, "inside.walls", &json!([floor]))?;
    let without_exit = of_rooms(&held);
    held.set(&entry, "seats.pilot.exits", &json!([[1.0, 0.0, -0.9]]))?;
    held.end_step();
    let with_exit = held.text_of(&entry);
    let good = of_rooms(&held);
    let wall = json!({ "from": [0.5, -1.5, -0.9], "to": [1.5, 1.5, 1.0] });
    held.set(&entry, "inside.walls[1]", &wall)?;
    let behind_wall = of_rooms(&held);
    held.remove(&entry, "inside.walls[1]")?;
    let boxes = held
        .get(&entry, "inside.walls")
        .and_then(|all| all.as_array());
    let boxes = boxes.map_or(0, Vec::len);
    let problems = held.checked.problems.len();
    held.remove(&entry, "inside")?;
    let is_gone = held.get(&entry, "inside").is_none();
    let about = |says: &[String], what: &str| says.len() == 1 && says[0].contains(what);
    check(
        of_courier.is_empty()
            && about(&in_the_way, "`hardpoints.shield.repair_at`")
            && about(&without_exit, "`pilot`")
            && good.is_empty()
            && about(&behind_wall, "`pilot`")
            && with_exit.contains("[fields.inside]")
            && boxes == 1
            && problems == 0
            && is_gone,
        format!(
            "The courier has the warnings {of_courier:?}, and with a wrong place for repairs {in_the_way:?}. The tug without an exit has {without_exit:?}, with one {good:?}, and with a wall in the way {behind_wall:?}. {boxes} boxes and {problems} problems were left. The record was:\n{with_exit}"
        ),
    )
}

fn problems() -> Result<String, String> {
    let folder = Folder::new("problems")?;
    let (mut held, entry) = open(&folder, TUG)?;
    let before = held.checked.problems.len();
    held.set(&entry, "hull[1].half", &json!([1.0, -1.0, 0.4]))?;
    held.end_step();
    let first = held.checked.problems.first().map(ToString::to_string);
    let line = held
        .checked
        .problems
        .first()
        .and_then(|problem| problem.line);
    held.set(
        &entry,
        "loadout.gun_left",
        &json!("kjk.vehicles:part/light_shield"),
    )?;
    held.end_step();
    let both = held.checked.problems.len();
    let fits = held.choices(&entry, "loadout.gun_left");
    held.undo();
    held.undo();
    let after = held.checked.problems.len();
    // A mistake in the manifest has a line too.
    folder.write("mod.toml", &MANIFEST.replace("tier = 1", "tear = 1"))?;
    let manifest = open(&folder, TUG).err().unwrap_or_else(String::new);
    check(
        before == 0
            && line == Some(8)
            && both > 0
            && after == 0
            && fits.iter().any(|part| part.ends_with("light_ion_cannon"))
            && !fits.iter().any(|part| part.ends_with("light_shield"))
            && manifest.contains("`tear` in `[mod]`")
            && manifest.contains("line 6 of mod.toml"),
        format!(
            "the first problem is {first:?}, {both} after a second wrong field, and none after undo. These parts fit: {fits:?}. A wrong key in the manifest gives {manifest:?}"
        ),
    )
}

fn saves() -> Result<String, String> {
    let folder = Folder::new("saves")?;
    let (mut held, entry) = open(&folder, TUG)?;
    held.set(&entry, "name", &json!("Harbour tug"))?;
    let new = held.create(
        "vehicle",
        "racer",
        Some("kjk.vehicles:vehicle/speeder_bike"),
    )?;
    held.set(&new, "mass_kg", &json!(180.0))?;
    let written = held.save()?;
    let tug = folder.read("records/tug.rec.toml")?;
    let racer = folder.read("records/racer_vehicle.rec.toml")?;
    let courier = folder.read("records/courier.rec.toml")?;
    let (again, _) = open(&folder, "probe_ships:vehicle/racer")?;
    let problems = again.checked.problems.len();
    // Somebody else changes the file, and the editor does not write over it.
    folder.write("records/tug.rec.toml", SHIP)?;
    held.set(&entry, "name", &json!("Tugboat"))?;
    let refused = held.save();
    check(
        written == 2
            && tug == SHIP.replace("\"Tug\"", "\"Harbour tug\"")
            && courier == COURIER
            && problems == 0
            && refused.is_err()
            && folder.read("records/tug.rec.toml")? == SHIP,
        format!(
            "{written} files were written, and a file that changed on the disk is refused: {refused:?}. The copy of the bike is:\n{racer}"
        ),
    )
}
