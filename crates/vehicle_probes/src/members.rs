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

const WATCH: InternId = InternId::of("city:faction/watch");
const RECRUIT: i16 = 0;
const GUARD: i16 = 1;

/// `records` with the changes of the files `files`.
fn with(records: ContentRecords, files: &[&str]) -> Result<ContentRecords, String> {
    let patches = (files.iter())
        .map(|text| Ok(("city".to_string(), parse_record_toml(text, "city")?)))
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
    let changed = drive.universe.with_cell_script_state_mut(CELL, |state| {
        let members = &mut Arc::make_mut(&mut state.mods.factions).members;
        members.remove(&who.0);
        if let Some(rank) = rank {
            let faction = WATCH;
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
    notes.same("right names", unknown(&[CITY])?, Vec::new());
    let found = unknown(&[CITY, MISSPELT])?;
    let says = [
        "there is no faction record `city:faction/wacht`",
        "the faction `city:faction/watch` has no rank `gaurd`",
    ];
    let all = found.len() == 2
        && says
            .iter()
            .all(|says| found.iter().any(|own| own.contains(says)));
    notes.same(&format!("the problems {found:?}"), all, true);
    notes.end("A wrong faction and a wrong rank are named")
}

/// A seat can name an animation of a mod. One that does not exist is a fault, and the name of an
/// animation of the game is none.
fn poses() -> Result<String, String> {
    const SEATS: &str = r#"
schema = 1
[[records]]
record = "kjk.vehicles:vehicle/speeder_bike"
[records.fields.seats.pilot]
pose = "city:anim/ride"
[records.fields.seats.passenger]
pose = "city:anim/rid"
"#;
    let vehicles = checked(&with(vehicle_builtin::records()?, &[SEATS])?)?;
    let errors = vehicles.unknown_poses(|name| name == "city:anim/ride");
    let mut notes = Notes::default();
    notes.same(
        "the problems",
        errors.iter().map(|error| error.field.to_string()).collect(),
        vec![
            "field `seats.passenger.pose`: there is no animation record `city:anim/rid`"
                .to_string(),
        ],
    );
    notes.end("The seat with a wrong animation is named")
}

pub fn probes() -> Checks {
    vec![
        ("seats for members", seats()),
        ("a dock port for members", ports()),
        ("names of factions and ranks", misspelt()),
        ("poses of mods in seats", poses()),
    ]
}
