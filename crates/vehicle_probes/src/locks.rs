//! Checks of the seats that are locked, and of those whose script decides who can sit down.

use collision::BoxWorld;
use record::parse_record_toml;
use sim::action::{Action, CraftOrder};
use sim::notice::Notice;
use sim::probe::Checks;
use sim::{Command, Level, TickInput, Universe, UniverseHead, UniverseLoadPolicy, buttons};
use sim_core::{InternId, SimId};
use vehicle_api::VehicleCatalog;

use crate::docks::{ABOARD, GAP_M, Voyage};
use crate::orders::Notes;
use crate::scripts::{floor, level, walker};
use crate::{BIKE, CELL, Drive, PLAYER, TICKS_A_SECOND, checked, ground};

/// The front seat of the bike and the seat of the copilot in the courier have a check. The other
/// seat of the bike is locked.
const GUARDED: &str = r#"
schema = 1

[[records]]
record = "kjk.vehicles:vehicle/speeder_bike"
[records.fields.seats.pilot]
check = "asks"
[records.fields.seats.passenger]
locked = true

[[records]]
record = "kjk.vehicles:vehicle/courier"
[records.fields.seats.copilot]
check = "asks"
"#;

/// The script of the front seat does not exist.
const LOST: &str = r#"
schema = 1

[[records]]
record = "kjk.vehicles:vehicle/speeder_bike"
[records.fields.seats.pilot]
check = "nowhere"
"#;

/// Lets in whom the text `guest` names, or everybody when it says `all`.
const ASKS: &str = r#"
int StartingConditional()
{
    object oWho = GetEnteringObject();
    Thing("who", oWho);
    Thing("vehicle", OBJECT_SELF);
    string sGuest = GetGlobalString("guest");
    return sGuest == "all" || sGuest == ObjectToString(oWho);
}
"#;

const OPENS: &str = r#"Text("guest", "all");"#;
const CLOSES: &str = r#"Text("guest", "nobody"); Text("who", "nobody");"#;
/// Only the creature is let in.
const INVITES: &str = r#"
    object oWalker = GetObjectByTag("probe_walker");
    Text("guest", ObjectToString(oWalker));
    Thing("walker", oWalker);
"#;
const UNLOCKS: &str = r#"
    object oBike = GetFirstVehicle();
    Number("before", GetIsVehicleSeatLocked(oBike, "passenger"));
    Number("front", GetIsVehicleSeatLocked(oBike, "pilot"));
    SetVehicleSeatLocked(oBike, "passenger", FALSE);
"#;
const LOCKS: &str = r#"SetVehicleSeatLocked(GetFirstVehicle(), "passenger", TRUE);"#;
const PUTS: &str = r#"
    object oBike = GetFirstVehicle();
    LeaveVehicle();
    EnterVehicleSeat(oBike, "passenger");
    EnterVehicleSeat(oBike);
"#;
const PUTS_IN_FRONT: &str = r#"EnterVehicleSeat(GetFirstVehicle(), "pilot");"#;
const SENDS: &str = r#"
    object oWalker = GetObjectByTag("probe_walker");
    AssignCommand(oWalker, ActionEnterSeat(GetFirstVehicle(), "pilot", TRUE));
"#;
const JOINS: &str = r#"
    object oWalker = GetObjectByTag("probe_walker");
    AddAvailableNPCByObject(0, oWalker);
    AddPartyMember(0, oWalker);
    Thing("walker", oWalker);
"#;

const SCRIPTS: [(&str, &str); 10] = [
    ("asks", ASKS),
    ("opens", OPENS),
    ("closes", CLOSES),
    ("invites", INVITES),
    ("unlocks", UNLOCKS),
    ("locks", LOCKS),
    ("puts", PUTS),
    ("puts in front", PUTS_IN_FRONT),
    ("sends", SENDS),
    ("joins", JOINS),
];

const NOBODY: Option<u8> = None;
const FRONT: u8 = 0;
const BEHIND: u8 = 1;

fn guarded(by: &str) -> Result<VehicleCatalog, String> {
    let patch = parse_record_toml(by, "city")?;
    let records = vehicle_builtin::records()?.with(&[("city".to_string(), patch)])?;
    checked(&records)
}

/// The player beside a parked bike, and a creature 15 m away.
fn beside_a_bike(by: &str) -> Result<Drive, String> {
    let people = vec![walker([0.0, 15.0, 0.0])];
    let level = level(ground(), guarded(by)?, &SCRIPTS, people)?.with_nav(floor());
    let drive = Drive::in_level(level, false)?.parked(BIKE, [0.0, 2.0, 0.9], false)?;
    Ok(drive)
}

impl Drive {
    /// Tries the seat `nth`. The answer is the seat in which the player sits right after that
    /// tick, and what the player heard.
    fn tries(&mut self, nth: u8) -> Result<(Option<u8>, Vec<Notice>), String> {
        self.notices();
        let (vehicle, seat) = (self.craft, nth);
        let enter = Action::EnterSeat { vehicle, seat };
        self.step(Command::default(), Some(enter));
        let sits = self.seat()?;
        let heard = self.notices();
        self.finishes();
        Ok((sits, heard))
    }
}

/// A script unlocks the seat of a bike and locks it again. A saved game keeps that.
fn locks() -> Result<String, String> {
    let mut drive = beside_a_bike(GUARDED)?;
    let mut notes = Notes::default();
    let no = || (NOBODY, vec![Notice::CannotUse]);
    notes.same("the locked seat", drive.tries(BEHIND)?, no());
    drive.script("unlocks")?;
    let read = [drive.said("before"), drive.said("front")];
    notes.same("what the script read", read, ["1".into(), "0".into()]);
    let (head, saved_at) = (drive.universe.to_head().encode(), drive.tick);
    let sits = drive.tries(BEHIND)?;
    notes.same("the unlocked seat", sits, (Some(BEHIND), vec![]));
    drive.script("locks")?;
    notes.same("who sits there stays", drive.seat()?, Some(BEHIND));
    let using = Command {
        buttons: buttons::USE,
        ..Command::default()
    };
    drive.step(using, None);
    drive.run(Command::default(), 2.0);
    notes.same("and can leave", drive.seat()?, NOBODY);
    notes.same("the seat after that", drive.tries(BEHIND)?, no());
    let faults = drive.faults();
    // The game that was saved while the seat was open.
    let head = UniverseHead::decode(&head).map_err(|error| error.to_string())?;
    let own = drive.level.clone();
    let loaded = Universe::from_head(&head, |_| own.clone(), UniverseLoadPolicy::default());
    drive.universe = loaded.map_err(|error| error.to_string())?.universe;
    drive.tick = saved_at;
    let sits = drive.tries(BEHIND)?;
    notes.same("after loading", sits, (Some(BEHIND), vec![]));
    notes.same("faults", faults, Vec::new());
    notes.end("The seat was locked, open and locked again")
}

/// The script of a seat lets the player in or not, on foot and from another seat. A script can
/// put somebody there without asking.
fn checks() -> Result<String, String> {
    let mut drive = beside_a_bike(GUARDED)?;
    let (player, bike) = (drive.player, drive.craft);
    let mut notes = Notes::default();
    drive.script("closes")?;
    let no = |sits| (sits, vec![Notice::CannotUse]);
    notes.same("the script says no", drive.tries(FRONT)?, no(NOBODY));
    let asked = [drive.thing("who"), drive.thing("vehicle")];
    notes.same("whom the script saw", asked, [player, bike]);
    drive.script("unlocks")?;
    drive.tries(BEHIND)?;
    notes.same("from the other seat", drive.tries(FRONT)?, no(Some(BEHIND)));
    drive.script("opens")?;
    let sits = drive.tries(FRONT)?;
    notes.same("the script says yes", sits, (Some(FRONT), vec![]));
    drive.script("closes")?;
    notes.same("who sits there stays", drive.seat()?, Some(FRONT));
    drive.script("locks")?;
    drive.script("puts")?;
    drive.run(Command::default(), 0.1);
    let sits = drive.seat()?;
    notes.same("no seat is free without its name", sits, NOBODY);
    drive.script("puts in front")?;
    drive.run(Command::default(), 0.1);
    let sits = drive.seat()?;
    notes.same("a script puts the player there", sits, Some(FRONT));
    notes.same("nobody was asked", drive.said("who"), "nobody".to_string());
    notes.same("faults", drive.faults(), Vec::new());

    let mut drive = beside_a_bike(LOST)?;
    let sits = drive.tries(FRONT)?;
    notes.same("without the script", sits, no(NOBODY));
    notes.end("The script saw the player and the bike")
}

/// A creature that walks to a seat with a check is asked when it is there.
fn walks() -> Result<String, String> {
    let mut drive = beside_a_bike(GUARDED)?;
    let mut notes = Notes::default();
    let waits = |drive: &mut Drive| -> Result<Option<SimId>, String> {
        drive.script("sends")?;
        for _ in 0..12 * TICKS_A_SECOND {
            drive.step(Command::default(), None);
            let seats = drive.state()?.seats.ok_or("no seats")?;
            if let Some(who) = seats.0[usize::from(FRONT)].occupant {
                return Ok(Some(who));
            }
        }
        Ok(None)
    };
    drive.script("closes")?;
    notes.same("the script says no", waits(&mut drive)?, None);
    let refused = drive.log("does not let it in").len();
    notes.same("the log says so", refused, 1);
    drive.script("invites")?;
    let walker = drive.thing("walker");
    notes.same("whom the script saw", drive.thing("who"), walker);
    let player = drive.tries(FRONT)?.0;
    notes.same("the player is not invited", player, NOBODY);
    notes.same("the creature is", waits(&mut drive)?, Some(walker));
    notes.same("faults", drive.faults(), Vec::new());
    notes.end("The creature sat down when the script let it")
}

/// The player and a companion in the rooms of a ship want the seat of the copilot, which has a
/// check. The script runs in there and knows both.
fn from_the_room() -> Result<String, String> {
    let people = vec![walker([0.0, 1.0, 0.0])];
    let level: Level = level(BoxWorld::new(), guarded(GUARDED)?, &SCRIPTS, people)?;
    let mut voyage = Voyage::from_drive(Drive::in_level(level, true)?, GAP_M, 0.0)?;
    let mut notes = Notes::default();
    let copilot = usize::from(BEHIND);
    let sits = |voyage: &mut Voyage| -> Result<Option<SimId>, String> {
        let seats = voyage.drive.state()?.seats.ok_or("no seats")?;
        Ok(seats.0[copilot].occupant)
    };
    let sends = |voyage: &mut Voyage, who: SimId, seat: Option<&str>| {
        let seat = seat.map(InternId::of);
        let order = CraftOrder::Crew { who, seat };
        voyage.drive.notices();
        (voyage.drive).step(Command::default(), Some(Action::OrderCraft(order)));
        voyage.drive.notices()
    };
    let no = || vec![Notice::CannotUse];
    voyage.drive.script("joins")?;
    let who = voyage.drive.thing("walker");
    voyage.drive.script("closes")?;
    let heard = sends(&mut voyage, who, Some("copilot"));
    notes.same("the player hears that", heard, no());
    notes.same("beside the ship, no", sits(&mut voyage)?, None);
    voyage.drive.script("opens")?;
    sends(&mut voyage, who, Some("copilot"));
    notes.same("beside the ship, yes", sits(&mut voyage)?, Some(who));

    // Now the ship has rooms.
    let mut voyage = voyage.with_insides()?;
    voyage.drive.finishes();
    sends(&mut voyage, who, None);
    voyage.drive.run(Command::default(), 1.0);
    let home = voyage.drive.universe.entity_cell(who);
    notes.same("the companion stands in the room", home, Some(ABOARD));
    voyage.drive.script("closes")?;
    let heard = sends(&mut voyage, who, Some("copilot"));
    notes.same("the player hears that too", heard, no());
    notes.same("from the room, no", sits(&mut voyage)?, None);
    notes.same("whom the script saw", voyage.drive.thing("who"), who);
    let ship = voyage.drive.craft;
    let vehicle = voyage.drive.thing("vehicle");
    notes.same("and which ship", vehicle, ship);
    voyage.drive.script("opens")?;
    sends(&mut voyage, who, Some("copilot"));
    notes.same("from the room, yes", sits(&mut voyage)?, Some(who));
    voyage.drive.finishes();
    sends(&mut voyage, who, None);
    voyage.drive.run(Command::default(), 1.0);

    // The player gets up too, and wants the seat from there.
    let using = Command {
        buttons: buttons::USE,
        ..Command::default()
    };
    voyage.drive.script("closes")?;
    voyage.drive.step(using, None);
    voyage.stands_in(ABOARD)?;
    let player = voyage.drive.player;
    let tries = |voyage: &mut Voyage| {
        let mut input = TickInput::default();
        input.insert(PLAYER, Command::default());
        let (vehicle, seat) = (ship, BEHIND);
        input.act(PLAYER, Action::EnterSeat { vehicle, seat });
        voyage.drive.tick(&input);
        let told = voyage.drive.universe.cell_mut(ABOARD);
        let told = told.map(|cell| cell.take_notices()).into_iter().flatten();
        told.map(|(_, notice)| notice).collect::<Vec<_>>()
    };
    let heard = tries(&mut voyage);
    notes.same("the player hears no", heard, no());
    notes.same("the player, no", sits(&mut voyage)?, None);
    notes.same("whom it saw then", voyage.drive.thing("who"), player);
    (voyage.drive.universe)
        .with_cell_script_state_mut(ABOARD, |state| {
            state.strings.insert("guest".to_string(), "all".to_string());
        })
        .ok_or("no inside")?;
    voyage.drive.step(Command::default(), None);
    tries(&mut voyage);
    notes.same("the player, yes", sits(&mut voyage)?, Some(player));
    let home = voyage.drive.universe.entity_cell(player);
    notes.same("the player is with the ship", home, Some(CELL));
    notes.same("faults", voyage.drive.faults(), Vec::new());
    notes.end("The script inside of the ship let both in")
}

/// The probe group `locked seats`.
pub fn probes() -> Checks {
    vec![
        ("a script unlocks a seat", locks()),
        ("a script decides who sits down", checks()),
        ("a creature walks to a seat with a check", walks()),
        ("a check for people in the room of a ship", from_the_room()),
    ]
}
