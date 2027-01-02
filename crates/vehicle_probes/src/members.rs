//! Checks of the seats and the dock ports that only members of a faction can use.

use std::sync::Arc;

use collision::BoxWorld;
use record::{ContentRecords, parse_record_toml};
use sim::probe::Checks;
use sim::{Command, Level};
use sim_core::events::topics;
use sim_core::faction::Membership;
use sim_core::{InternId, SimId};
use sim_world::notice::Notice;

use crate::docks::{GAP_M, Voyage};
use crate::news::Heard;
use crate::orders::Notes;
use crate::{BIKE, CELL, Drive, checked, ground, level_on};

/// The watch of a city, with a bike and a station that belong to it.
const CITY: &str = r#"
schema = 1

[[records]]
record = "city:faction/watch"
[records.fields]
name = "City Watch"
[records.fields.ranks.recruit]
rank = 0
title = "Recruit"
[records.fields.ranks.guard]
rank = 1
title = "Guard"

[[records]]
record = "kjk.vehicles:vehicle/speeder_bike"
[records.fields.seats.pilot]
faction = "city:faction/watch"
rank = "guard"
[records.fields.seats.passenger]
faction = "city:faction/watch"

[[records]]
record = "kjk.vehicles:vehicle/waystation"
[records.fields.hardpoints.dock_front]
faction = "city:faction/watch"
rank = "guard"
"#;

/// The same station with a rank and a faction that do not exist.
const MISSPELT: &str = r#"
schema = 1

[[records]]
record = "kjk.vehicles:vehicle/waystation"
[records.fields.hardpoints.dock_front]
rank = "gaurd"
[records.fields.hardpoints.dock_rear]
faction = "city:faction/wacht"
"#;

/// A creature of the watch that two characters ride.
const DEWBACK: &str = r#"
schema = 1

[[records]]
record = "city:mount/dewback"
[records.fields]
name = "Dewback"
creatures = ["city_dewback"]
size_m = [4.0, 2.0, 2.6]
turn_deg_s = 60.0
accel_m_s2 = 3.0
brake_m_s2 = 6.0
rest_s = 10.0
[records.fields.gaits.walk]
speed_m_s = 2.0
[records.fields.seats.rider]
kind = "pilot"
at = [0.2, 0.0, 2.2]
channels = ["flight"]
faction = "city:faction/watch"
rank = "guard"
[records.fields.seats.passenger]
order = 1
kind = "passenger"
at = [-0.7, 0.0, 2.2]
faction = "city:faction/watch"
"#;

/// The same creature with a rank and a faction that do not exist.
const DEWBACK_MISSPELT: &str = r#"
schema = 1

[[records]]
record = "city:mount/dewback"
[records.fields.seats.rider]
rank = "gaurd"
[records.fields.seats.passenger]
faction = "city:faction/wacht"
"#;

const WATCH: InternId = InternId::of("city:faction/watch");
const DOCKS: InternId = InternId::of("faction-ledger:faction/dock_guild");
/// The files of the sample Faction Ledger with its guilds and its speeder.
const GUILDS: &str = include_str!("../../../samples/mods/faction-ledger/records/guilds.rec.toml");
const SPEEDER: &str = include_str!("../../../samples/mods/faction-ledger/records/speeder.rec.toml");
const SPEEDER_ID: &str = "faction-ledger:vehicle/dock_speeder";
const RECRUIT: i16 = 0;
const GUARD: i16 = 1;

/// `records` with the changes of the files `files` of the city.
fn with(records: ContentRecords, files: &[&str]) -> Result<ContentRecords, String> {
    with_mod(records, "city", files)
}

/// `records` with the files `files` of the mod `id`.
fn with_mod(records: ContentRecords, id: &str, files: &[&str]) -> Result<ContentRecords, String> {
    let patches = (files.iter())
        .map(|text| Ok((id.to_string(), parse_record_toml(text, id)?)))
        .collect::<Result<Vec<_>, String>>()?;
    records.with(&patches)
}

/// A level of `solids` with the vehicles and the factions of kjk and of the city.
fn city(solids: BoxWorld) -> Result<Level, String> {
    let factions = with(faction_builtin::records()?, &[CITY])?;
    let factions = faction_builtin::catalog(&factions);
    let factions = factions.map_err(|problems| record::list_problems(&problems))?;
    let vehicles = checked(&with(vehicle_builtin::records()?, &[CITY])?)?;
    Ok(level_on(solids, vehicles)?.with_faction_records(Arc::new(factions)))
}

/// Gives the character `who` a rank in the watch, or takes the membership away.
fn enlist(drive: &mut Drive, who: SimId, rank: Option<i16>) -> Result<(), String> {
    enlist_in(drive, who, WATCH, rank)
}

/// Gives the character `who` a rank in a faction and no other one, or takes it away.
fn enlist_in(
    drive: &mut Drive,
    who: SimId,
    faction: InternId,
    rank: Option<i16>,
) -> Result<(), String> {
    let changed = drive.universe.with_cell_script_state_mut(CELL, |state| {
        let members = &mut Arc::make_mut(&mut state.mods.factions).members;
        members.remove(&who.0);
        if let Some(rank) = rank {
            members.insert(who.0, vec![Membership { faction, rank }]);
        }
    });
    changed.ok_or("the area has no scripts")?;
    drive.step(Command::default(), None);
    drive.notices();
    Ok(())
}

/// Two seats, one for every member and one for guards.
fn seats() -> Result<String, String> {
    let drive = Drive::in_level(city(ground())?, false)?;
    let mut drive = drive.parked(BIKE, [0.0, 2.0, 0.9], false)?;
    let who = drive.player;
    let mut notes = Notes::default();
    let mut tries = |drive: &mut Drive, what: &str, seat: u8, wanted: Option<u8>| {
        drive.enter(seat);
        let refused = drive.notices().contains(&Notice::NotAMember);
        notes.same(what, drive.seat()?, wanted);
        notes.same(&format!("{what} hears that"), refused, wanted != Some(seat));
        Ok::<_, String>(())
    };
    tries(&mut drive, "a stranger in front", 0, None)?;
    tries(&mut drive, "a stranger behind", 1, None)?;
    enlist(&mut drive, who, Some(RECRUIT))?;
    tries(&mut drive, "a recruit in front", 0, None)?;
    tries(&mut drive, "a recruit behind", 1, Some(1))?;
    tries(&mut drive, "a recruit who changes seats", 0, Some(1))?;
    enlist(&mut drive, who, Some(GUARD))?;
    tries(&mut drive, "a guard who changes seats", 0, Some(0))?;
    enlist(&mut drive, who, None)?;
    let stays = drive.seat()?;
    notes.same("somebody whom the watch expelled", stays, Some(0));
    notes.end("The pilot's seat takes guards, and the other one takes recruits too")
}

/// The speeder of the sample Faction Ledger. Its passenger is any member of the Dock Guild, and its
/// pilot has the second rank. Both sit in animations that come with kjk.
fn speeder() -> Result<String, String> {
    const ID: &str = "faction-ledger";
    let factions = with_mod(faction_builtin::records()?, ID, &[GUILDS])?;
    let factions = faction_builtin::catalog(&factions);
    let factions = factions.map_err(|problems| record::list_problems(&problems))?;
    let records = with_mod(vehicle_builtin::records()?, ID, &[SPEEDER])?;
    let animations = record::animations(&records);
    let animations = animations.map_err(|problems| record::list_problems(&problems))?;
    let vehicles = checked(&records)?;
    let unknown = vehicles.unknown_factions(|faction, rank| factions.has(faction, rank));
    let speeder = vehicles.vehicle(InternId::of(SPEEDER_ID));
    let seats = &speeder.ok_or("there is no speeder")?.seats;
    let poses = seats.iter().map(|seat| seat.record.pose.as_deref());
    let without: Vec<_> = poses
        .filter(|pose| pose.is_none_or(|pose| animations.get(pose).is_none()))
        .map(|pose| pose.map(str::to_string))
        .collect();
    let level = level_on(ground(), vehicles)?.with_faction_records(Arc::new(factions));
    let drive = Drive::in_level(level, false)?;
    let mut drive = drive.parked(SPEEDER_ID, [0.0, 2.0, 0.9], false)?;
    let who = drive.player;
    let mut notes = Notes::default();
    notes.same("wrong names in the record", unknown.len(), 0);
    notes.same("poses that kjk does not have", without, Vec::new());
    for (what, rank, seat, wanted) in [
        ("a stranger behind", None, 1, None),
        ("a dock hand in front", Some(0), 0, None),
        ("a dock hand behind", Some(0), 1, Some(1)),
        ("a dock warden in front", Some(1), 0, Some(0)),
    ] {
        enlist_in(&mut drive, who, DOCKS, rank)?;
        drive.enter(seat);
        notes.same(what, drive.seat()?, wanted);
    }
    notes.end("The speeder takes members of the Dock Guild, and a warden drives it")
}

/// A dock port of a station for guards.
fn ports() -> Result<String, String> {
    let drive = Drive::in_level(city(BoxWorld::new())?, true)?;
    let mut voyage = Voyage::from_drive(drive, GAP_M, 0.0)?;
    let who = voyage.drive.player;
    enlist(&mut voyage.drive, who, Some(RECRUIT))?;
    voyage.approach(2.0)?;
    voyage.drive.universe.keep_mod_events(true);
    voyage.presses_dock();
    let mut notes = Notes::default();
    let told = voyage.drive.notices();
    let refused = told.contains(&Notice::NotAMember);
    notes.same("the pilot hears why", refused, true);
    let heard = Heard::from(&mut voyage.drive.universe);
    notes.same(
        "a recruit",
        heard.list(&["space.dock"], &["reason"]),
        vec![
            topics::SPACE_DOCK_REQUESTED.to_string(),
            format!("{} no_clearance", topics::SPACE_DOCK_REFUSED),
        ],
    );
    enlist(&mut voyage.drive, who, Some(GUARD))?;
    let seconds = voyage.dock()?;
    notes.end(&format!("A guard docks in {seconds:.1} s"))
}

/// A record that names a faction or a rank which does not exist.
fn misspelt() -> Result<String, String> {
    let factions = with(faction_builtin::records()?, &[CITY])?;
    let factions = faction_builtin::catalog(&factions);
    let factions = factions.map_err(|problems| record::list_problems(&problems))?;
    let unknown = |files: &[&str]| {
        let vehicles = checked(&with(vehicle_builtin::records()?, files)?)?;
        let errors = vehicles.unknown_factions(|faction, rank| factions.has(faction, rank));
        let fields = errors.iter().map(|error| error.field.to_string());
        Ok::<_, String>(fields.collect::<Vec<_>>())
    };
    let mut notes = Notes::default();
    notes.same("right names", unknown(&[CITY, DEWBACK])?, Vec::new());
    let says = [
        "there is no faction record `city:faction/wacht`",
        "the faction `city:faction/watch` has no rank `gaurd`",
    ];
    for (what, files) in [
        ("a station", [CITY, DEWBACK, MISSPELT]),
        ("a mount", [CITY, DEWBACK, DEWBACK_MISSPELT]),
    ] {
        let found = unknown(&files)?;
        let all = found.len() == 2
            && says
                .iter()
                .all(|says| found.iter().any(|own| own.contains(says)));
        notes.same(&format!("the problems {found:?} of {what}"), all, true);
    }
    notes.end("A wrong faction and a wrong rank are named, also in the seats of a mount")
}

/// A seat can name animations of a mod, as its pose and for getting in and out. One that does not
/// exist is a fault, and the name of an animation of the game is none.
fn animations() -> Result<String, String> {
    const SEATS: &str = r#"
schema = 1
[[records]]
record = "kjk.vehicles:vehicle/speeder_bike"
[records.fields.seats.pilot]
pose = "city:anim/ride"
enter = "city:anim/mont"
leave = "city:anim/ride"
[records.fields.seats.passenger]
pose = "city:anim/rid"
enter = "sit"
[[records]]
record = "city:mount/dewback"
[records.fields.seats.rider]
pose = "city:anim/ride"
leave = "city:anim/dismont"
leave_ms = 800
"#;
    let vehicles = checked(&with(vehicle_builtin::records()?, &[CITY, DEWBACK, SEATS])?)?;
    // The passenger of the bike still gets out with the animation of the bike's own record.
    let there = ["city:anim/ride", "kjk.vehicles:anim/dismount"];
    let errors = vehicles.unknown_animations(|name| there.contains(&name));
    let missing = |record: &str, field: &str, name: &str| {
        format!("{record}: field `{field}`: there is no animation record `{name}`")
    };
    let mut found: Vec<String> = (errors.iter())
        .map(|error| format!("{}: {}", error.record, error.field))
        .collect();
    found.sort();
    let mut notes = Notes::default();
    notes.same(
        "the problems",
        found,
        vec![
            missing(
                "city:mount/dewback",
                "seats.rider.leave",
                "city:anim/dismont",
            ),
            missing(BIKE, "seats.passenger.pose", "city:anim/rid"),
            missing(BIKE, "seats.pilot.enter", "city:anim/mont"),
        ],
    );
    notes.end("Each seat with a wrong animation is named, also that of a mount")
}

/// Every row of the table of factions of both games (`repute.2da`) has a record, so a mod can name
/// each faction. KOTOR has the rows 0 to 20, and TSL has the rows 21 to 23 too.
fn of_the_games() -> Result<String, String> {
    let factions = faction_builtin::catalog(&faction_builtin::records()?);
    let factions = factions.map_err(|problems| record::list_problems(&problems))?;
    let rows: Vec<u8> = factions.of_game().map(|(row, _)| row).collect();
    let mut notes = Notes::default();
    notes.same("the rows with a record", rows, (0..=23).collect());
    notes.end("Each of the 24 factions has a record")
}

pub fn probes() -> Checks {
    vec![
        ("the factions of the games", of_the_games()),
        ("seats for members", seats()),
        ("the speeder of the Dock Guild", speeder()),
        ("a dock port for members", ports()),
        ("names of factions and ranks", misspelt()),
        ("animations of mods in seats", animations()),
    ]
}
