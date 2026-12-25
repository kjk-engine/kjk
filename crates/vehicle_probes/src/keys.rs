//! Checks of the keys that a mod has for a seat (`channel` under `[inputs.<id>]`). The test guest
//! `mechanic` keeps what its function `kjk_on_action` saw.

use std::path::PathBuf;
use std::sync::Arc;

use collision::BoxWorld;
use session::interop_probes::Scratch;
use sim::Command;
use sim::action::Action;
use sim_core::{InternId, SimId};

use crate::mods::{Modules, Profile, catalog, faults, read};
use crate::{BIKE, CELL, Drive, goes_on_in, level_on};

const MECHANIC: &str = "mechanic";

/// The keys: one of the passenger, one of the pilot, one of the passenger that also works while
/// the game is paused, and one that works everywhere.
const KEYS: &str = r#"tier = 1
[requires]
interfaces = ["kjk.vehicle@1", "kjk.space@1", "kjk.store@1"]
[capabilities]
wasm = true
records = true
components = true
inputs = true
[components.pressed]
size = 32
sync = "authority_only"
[inputs.scan]
name = "Scan"
default_key = "KeyB"
kind = "action"
tag = 1
channel = "sensors"
[inputs.dash]
name = "Dash"
default_key = "KeyN"
kind = "action"
tag = 2
channel = "flight"
[inputs.listen]
name = "Listen"
default_key = "KeyM"
kind = "action"
tag = 3
channel = "sensors"
during_pause = true
[inputs.call]
name = "Call"
default_key = "KeyO"
kind = "action"
tag = 4
[wasm]
module = "mechanic.wasm"
[wasm.hooks]
kjk_on_action = 0
"#;

const SCAN: u16 = 1;
const DASH: u16 = 2;
const LISTEN: u16 = 3;
const CALL: u16 = 4;

/// The second seat of the bike gets the channel of the mod.
const SENSORS: &str = r#"
schema = 1
record = "kjk.vehicles:vehicle/speeder_bike"
[fields.seats.passenger]
channels = ["mechanic:sensors"]
"#;

fn root(scratch: &Scratch, modules: &Modules, keys: &str, seat: &str) -> Result<PathBuf, String> {
    let bytes = read(&modules.mechanic)?;
    let files: [(&str, &[u8]); 2] = [
        ("mechanic.wasm", &bytes),
        ("records/bike.rec.toml", seat.as_bytes()),
    ];
    scratch.with(MECHANIC, keys, &files)
}

/// What the function saw in its last call about `about`: how often it was called, the action, the
/// place of the seat, the sum of the action's bytes, the points of the hull, whether the host took
/// its request, and the name of the seat.
type Seen = ([u32; 6], u64);

fn seen(drive: &mut Drive, about: SimId) -> Result<Seen, String> {
    let cell = drive.universe.cell_mut(CELL).ok_or("no cell")?;
    let row = cell.sim().mod_components().get(0, about);
    let row = row.map_or_else(|| vec![0; 32], <[u8]>::to_vec);
    let number = |nth: usize| u32::from_le_bytes(std::array::from_fn(|byte| row[4 * nth + byte]));
    let name = u64::from_le_bytes(std::array::from_fn(|byte| row[24 + byte]));
    Ok((std::array::from_fn(number), name))
}

fn hull(drive: &mut Drive) -> Result<i32, String> {
    let systems = drive.state()?.systems;
    Ok(systems.ok_or("the bike has no parts")?.hull)
}

fn press(drive: &mut Drive, tag: u16) {
    let action = Action::Mod {
        mod_index: 0,
        tag,
        payload: vec![7, 8, 9],
    };
    drive.step(Command::default(), Some(action));
}

/// The player presses the keys on foot, as the passenger, as the pilot and while the game is
/// paused.
pub(crate) fn reach(scratch: &Scratch, modules: &Modules) -> Result<(bool, String), String> {
    #[allow(clippy::type_complexity)]
    let ride = || -> Result<(bool, String, Vec<(u64, sim::SnapshotHash)>), String> {
        let profile = Profile::of(&[root(scratch, modules, KEYS, SENSORS)?])?;
        let level = level_on(BoxWorld::floor(1_000.0, 0.0, 1.0), profile.catalog)?;
        let mods: Arc<dyn sim::hooks::ModHooks> = profile.hooks;
        let drive = Drive::in_level(level.with_mods(Some(mods)), false)?;
        let mut drive = drive.parked(BIKE, [0.0, 2.0, 0.9], false)?;
        let (bike, player) = (drive.craft, drive.player());
        let mut wrong = Vec::new();
        let mut expect = |what: &str, is_right: bool, seen: Seen| {
            if !is_right {
                wrong.push(format!("{what}: {seen:?}"));
            }
        };
        let whole = hull(&mut drive)?;

        // On foot only the key works that belongs to no seat.
        for tag in [SCAN, DASH, LISTEN, CALL] {
            press(&mut drive, tag);
        }
        let own = seen(&mut drive, player)?;
        expect("on foot", own == ([1, 4, 0, 24, 0, 0], 0), own);
        let none = seen(&mut drive, bike)?;
        expect("the bike before the ride", none.0[0] == 0, none);

        drive.enter(1);
        drive.seated(1)?;
        press(&mut drive, SCAN);
        let name = InternId::of("passenger").0;
        let scan = seen(&mut drive, bike)?;
        let hurt = hull(&mut drive)?;
        let is_right = scan == ([1, 1, 1, 24, whole.cast_unsigned(), 1], name);
        expect("the passenger scans", is_right && hurt == whole - 10, scan);
        press(&mut drive, DASH);
        let same = seen(&mut drive, bike)?;
        expect("the passenger dashes", same == scan, same);

        // While the game is paused, one key works at once and cannot change anything. The other
        // one does nothing. In the game it is sent again after the pause.
        drive.step(Command::default(), Some(Action::Break));
        drive.run(Command::default(), 0.1);
        press(&mut drive, LISTEN);
        press(&mut drive, SCAN);
        let paused = seen(&mut drive, bike)?;
        let is_right = paused.0 == [2, 3, 1, 24, hurt.cast_unsigned(), 0];
        expect("a pause", is_right && hull(&mut drive)? == hurt, paused);
        drive.step(Command::default(), Some(Action::Resume));
        press(&mut drive, SCAN);
        let after = seen(&mut drive, bike)?;
        let is_right = after.0[..2] == [3, 1] && after.0[5] == 1;
        expect(
            "after the pause",
            is_right && hull(&mut drive)? == hurt - 10,
            after,
        );

        drive.enter(0);
        drive.run(Command::default(), 0.1);
        drive.seated(0)?;
        press(&mut drive, SCAN);
        press(&mut drive, DASH);
        let dash = seen(&mut drive, bike)?;
        let is_right = dash.0[..3] == [4, 2, 0] && dash.1 == InternId::of("pilot").0;
        expect("the pilot dashes", is_right, dash);
        let (faults, calls) = faults(&mut drive, MECHANIC)?;
        let goes_on = goes_on_in(&mut drive, Command::default())?;
        let says = format!(
            "{calls} calls and {faults} faults. The hull went from {whole} to {}. A loaded game is {goes_on}. {}",
            hull(&mut drive)?,
            wrong.join(", ")
        );
        Ok((wrong.is_empty() && faults == 0, says, drive.hashes))
    };
    let (first, second) = (ride()?, ride()?);
    let is_same = first.2 == second.2;
    Ok((
        first.0 && is_same,
        format!("{}. The same hashes again: {is_same}", first.1),
    ))
}

/// Keys and seats whose channels are wrong.
pub(crate) fn refused(scratch: &Scratch, modules: &Modules) -> Result<(bool, String), String> {
    let held = "[inputs.hold]\nname = \"Hold\"\nkind = \"held\"\nchannel = \"sensors\"\n[wasm]";
    let twice = "[inputs.more]\nname = \"More\"\nkind = \"action\"\ntag = 1\n[wasm]";
    let cases = [
        (
            KEYS.replace("[wasm]", held),
            SENSORS.to_string(),
            "`channel`",
        ),
        (
            KEYS.replace("[wasm]", twice),
            SENSORS.to_string(),
            "`tag` 1",
        ),
        (
            KEYS.replace("channel = \"flight\"", "channel = \"my radar\""),
            SENSORS.to_string(),
            "my radar",
        ),
        (
            KEYS.to_string(),
            SENSORS.replace("mechanic:sensors", "sensors"),
            "`my_mod:sensors`",
        ),
    ];
    let mut said = Vec::new();
    for (keys, seat, word) in cases {
        let why = match root(scratch, modules, &keys, &seat).and_then(|root| catalog(&[root])) {
            Ok(_) => return Err(format!("the case for {word:?} was not refused")),
            Err(why) => why,
        };
        if !why.contains(word) {
            return Err(format!("it is refused without {word:?}: {why}"));
        }
        said.push(why);
    }
    Ok((true, said.join(" | ")))
}
