//! Checks of the orders that a player gives on the screen for a vehicle: to one ship of the squad,
//! to a companion who takes a seat, and to a workshop.

use collision::BoxWorld;
use sim::action::{Action, CraftOrder, WingOrder};
use sim::notice::Notice;
use sim::probe::{Checks, check};
use sim::{Command, TickInput};
use sim_core::{InternId, SimId};
use sim_world::craft::Order;

use crate::docks::{ABOARD, GAP_M, Voyage};
use crate::guns::{Fight, put_as};
use crate::scripts::{floor, level, walker};
use crate::squads::{ally, member, pilot};
use crate::{BIKE, CELL, Drive, PLAYER, TICKS_A_SECOND, goes_on_from_here, ground, vehicles};

/// One player and one companion, who is the creature `probe_walker` of the level.
const JOINS: &str = r#"
    object oWalker = GetObjectByTag("probe_walker");
    AddAvailableNPCByObject(0, oWalker);
    AddPartyMember(0, oWalker);
    Thing("walker", oWalker);
"#;

/// The party gets 10,000 credits. The companion is a member of it by then.
const RICH: &str = r#"    GiveGoldToCreature(GetObjectByTag("probe_walker"), 10000);"#;

/// A drive on the ground, with a companion `at` metres from the player. The vehicle `class`
/// stands at `place`.
fn with_companion(
    at: [f32; 3],
    (class, place): (&str, [f64; 3]),
) -> Result<(Drive, SimId), String> {
    let level = level(ground(), vehicles()?, &[("joins", JOINS)], vec![walker(at)])?;
    let drive = Drive::in_level(level.with_nav(floor()), false)?;
    let mut drive = drive.parked(class, place, false)?;
    drive.run(Command::default(), 0.5);
    drive.script("joins")?;
    drive.run(Command::default(), 0.2);
    let who = drive.thing("walker");
    Ok((drive, who))
}

impl Drive {
    /// What the player hears after the order.
    pub(crate) fn tells(&mut self, order: CraftOrder) -> Vec<Notice> {
        self.notices();
        self.step(Command::default(), Some(Action::OrderCraft(order)));
        self.notices()
    }

    /// Who sits in each seat of the vehicle.
    fn in_seats(&mut self) -> Result<Vec<Option<SimId>>, String> {
        let seats = self.state()?.seats.ok_or("no seats")?;
        Ok(seats.0.iter().map(|seat| seat.occupant).collect())
    }

    /// Runs until the companion sits in the seat `nth`, for 15 seconds at most. Returns how many
    /// seconds that took.
    fn waits_for(&mut self, who: SimId, nth: usize) -> Result<f32, String> {
        let start = self.tick;
        while self.in_seats()?[nth] != Some(who) {
            if self.tick > start + 15 * TICKS_A_SECOND {
                return Err("the companion does not come".into());
            }
            self.step(Command::default(), None);
        }
        Ok((self.tick - start) as f32 / TICKS_A_SECOND as f32)
    }
}

fn crew(who: SimId, seat: Option<&str>) -> CraftOrder {
    let seat = seat.map(InternId::of);
    CraftOrder::Crew { who, seat }
}

/// A companion walks to the bike and sits down behind the player. The companion gets off when
/// the player says so, and also when the player gets off. Nobody else can be told, and the seat
/// of the pilot is only for players.
fn companions_sit_down() -> Result<String, String> {
    let (mut drive, who) = with_companion([0.0, 28.0, 0.0], (BIKE, [0.0, 2.0, 0.9]))?;
    let on_foot = drive.tells(crew(who, Some("passenger")));
    drive.enter(0);
    drive.seated(0)?;
    let player = drive.player;
    let refused = [
        drive.tells(crew(who, Some("pilot"))),
        drive.tells(crew(who, Some("wheel"))),
        drive.tells(crew(player, Some("passenger"))),
        drive.tells(crew(SimId(9_999), Some("passenger"))),
    ];
    // The companion has followed the player while the player got on, and walks the rest of the way.
    let is_heard = drive.tells(crew(who, Some("passenger")));
    drive.run(Command::default(), 0.3);
    let is_early = drive.in_seats()?[1].is_some();
    let saved = goes_on_from_here(&mut drive, Command::default())?;
    let took = drive.waits_for(who, 1)? + 1.3;
    let rides = drive.in_seats()?;
    drive.finishes();
    let gets_off = drive.tells(crew(who, None));
    drive.run(Command::default(), 1.0);
    let alone = drive.in_seats()?;
    drive.run(Command::default(), 0.5);
    // This time the companion stands beside the bike.
    let again = drive.tells(crew(who, Some("passenger")));
    let near = drive.waits_for(who, 1)?;
    drive.step(using(), None);
    drive.run(Command::default(), 2.0);
    let after = drive.in_seats()?;
    let at = |drive: &mut Drive, who: SimId| -> Result<[f32; 3], String> {
        let snapshot = drive.snapshot()?;
        let entity = snapshot.get(who).ok_or("somebody is gone")?;
        Ok(entity
            .player
            .ok_or("no body")?
            .origin
            .map(|part| part * collision::UNIT))
    };
    // The companion follows the player on foot again.
    drive.run(crate::ahead(1.0), 3.0);
    drive.run(Command::default(), 3.0);
    let (own, other) = (at(&mut drive, player)?, at(&mut drive, who)?);
    let apart = (own[0] - other[0]).hypot(own[1] - other[1]);
    check(
        on_foot == [Notice::CannotUse]
            && refused
                == [
                    vec![Notice::CannotUse],
                    vec![Notice::CannotUse],
                    vec![Notice::NotYours { by: Some(PLAYER) }],
                    vec![Notice::CannotUse],
                ]
            && is_heard.is_empty()
            && !is_early
            && took > 1.5
            && rides == [Some(player), Some(who)]
            && gets_off.is_empty()
            && alone == [Some(player), None]
            && again.is_empty()
            && near < 1.0
            && after == [None, None]
            && apart < 6.0
            && drive.faults().is_empty(),
        format!(
            "without a seat the player heard {on_foot:?}, and for wrong orders {refused:?}. The companion sat down after {took:.1} s: {rides:?}. After the second order {alone:?}. From beside the bike it took {near:.1} s, and after the player got off {after:?}. The companion then followed and was {apart:.1} m away. A game that was saved on the way is {saved}. Faults: {:?}",
            drive.faults()
        ),
    )
}

/// A companion who is on the way does not get into a vehicle that the player has left. In a ship
/// the companion changes the seat at once, and stays in it when there is only space outside.
fn companions_change_seats() -> Result<String, String> {
    let (mut drive, who) = with_companion([0.0, 15.0, 0.0], (BIKE, [0.0, 2.0, 0.9]))?;
    drive.enter(0);
    drive.tells(crew(who, Some("passenger")));
    drive.run(Command::default(), 0.5);
    drive.step(using(), None);
    drive.run(Command::default(), 8.0);
    let empty = drive.in_seats()?;
    let level = level(
        BoxWorld::new(),
        vehicles()?,
        &[("joins", JOINS)],
        vec![walker([0.0, 1.0, 0.0])],
    )?;
    let mut drive = crate::turrets::aboard_of(Drive::in_level(level, true)?, 0, 0.0)?.drive;
    drive.script("joins")?;
    let who = drive.thing("walker");
    let mut seen = Vec::new();
    for seat in [Some("gunner_top"), Some("engineer"), Some("copilot"), None] {
        let heard = drive.tells(crew(who, seat));
        let seats = drive.in_seats()?;
        let own = seats.iter().position(|seat| *seat == Some(who));
        seen.push((own, heard.is_empty()));
    }
    let player = drive.player;
    let is_pilot = drive.in_seats()?[0] == Some(player);
    check(
        empty == [None, None]
            && seen
                == [
                    (Some(2), true),
                    (Some(4), true),
                    (Some(1), true),
                    (Some(1), false),
                ]
            && is_pilot,
        format!(
            "in the bike that the player left sit {empty:?}. In the freighter the companion had these seats, and the order was heard: {seen:?}"
        ),
    )
}

/// One ship of the squad stays where it is, and the other one goes on as before.
fn one_ship_is_told() -> Result<String, String> {
    let mut fight = Fight::new()?;
    let own = fight.drive.craft;
    let first = member(&mut fight, [-100.0, 60.0, 0.0], 0.0, (own, 1), ally())?;
    let second = member(&mut fight, [-100.0, -60.0, 0.0], 0.0, (own, 2), ally())?;
    let stranger = member(&mut fight, [-300.0, 0.0, 90.0], 0.0, (first, 0), ally())?;
    let tell = |fight: &mut Fight, ship| {
        let order = WingOrder::Hold;
        fight.drive.tells(CraftOrder::Ship { ship, order })
    };
    let heard = [tell(&mut fight, first), tell(&mut fight, stranger)];
    fight.wait(0.5);
    let orders = [first, second, stranger].map(|ship| pilot(&mut fight, ship).map(|own| own.order));
    let [Ok(first), Ok(second), Ok(other)] = orders else {
        return Err("a ship is gone".into());
    };
    check(
        heard == [vec![], vec![Notice::CannotUse]]
            && matches!(first, Order::Hold(_))
            && [second, other] == [Order::Free; 2],
        format!(
            "the ship that was told has {first:?}, the other one {second:?}, and a ship that is not in the squad {other:?}. The player heard {heard:?}"
        ),
    )
}

/// A gunner cannot order the squad of the ship, and the copilot can.
fn gunners_do_not_lead() -> Result<String, String> {
    const GUNNER: u8 = 2;
    const COPILOT: u8 = 1;
    let mut fight = crate::turrets::aboard(GUNNER, 0.0)?;
    let own = fight.drive.craft;
    let ship = member(&mut fight, [-100.0, 60.0, 0.0], 0.0, (own, 1), ally())?;
    let mut told = Vec::new();
    for seat in [GUNNER, COPILOT] {
        fight.drive.enter(seat);
        fight.drive.seated(seat)?;
        let order = WingOrder::Hold;
        let one = fight.drive.tells(CraftOrder::Ship { ship, order });
        fight.wait(0.1);
        let holds = matches!(pilot(&mut fight, ship)?.order, Order::Hold(_));
        let order = Action::OrderWing(WingOrder::Follow);
        fight.drive.step(Command::default(), Some(order));
        let all = fight.drive.notices();
        fight.wait(0.1);
        let follows = pilot(&mut fight, ship)?.order == Order::Follow;
        told.push(([one, all], [holds, follows]));
    }
    let refused = || vec![Notice::CannotUse];
    check(
        told == [
            ([refused(), refused()], [false; 2]),
            ([vec![], vec![]], [true; 2]),
        ],
        format!(
            "what the gunner and then the copilot heard about two orders, and whether the ship obeyed: {told:?}"
        ),
    )
}

const LASER: &str = "kjk.vehicles:part/light_laser_cannon";
pub(crate) const ION: &str = "kjk.vehicles:part/light_ion_cannon";
const HEAVY: &str = "kjk.vehicles:part/heavy_laser_turret";

pub(crate) fn part(place: &str, part: Option<&str>) -> CraftOrder {
    CraftOrder::Part {
        hardpoint: InternId::of(place),
        part: part.map(InternId::of),
    }
}

/// The credits of the party.
pub(crate) fn credits(drive: &mut Drive) -> Result<i32, String> {
    let state = drive.universe.cell_script_state(CELL).ok_or("no cell")?;
    Ok(state.gold_of(sim::inventory::PARTY))
}

/// The part in the hardpoint `place` of the ship, and how strong it is.
fn fitted(drive: &mut Drive, place: &str) -> Result<Option<(InternId, u16)>, String> {
    let systems = drive.state()?.systems.ok_or("no systems")?;
    let mut parts = systems.parts.iter();
    let own = parts.find(|part| part.hardpoint == InternId::of(place));
    Ok(own.map(|part| (part.part, part.integrity)))
}

/// A docked ship gets another gun for the price of the new one less half of the price of the old
/// one. An old part that is broken is worth nothing. Without a workshop, without enough credits,
/// and for a part that does not fit, nothing changes. The player always sees the credits that are
/// left. `is_open` is for open space in a game without scripts, as on a server without the files of
/// a game.
fn workshop_changes_parts(is_open: bool) -> Result<String, String> {
    let level = level(BoxWorld::new(), vehicles()?, &[], Vec::new())?;
    let level = if is_open {
        level.without_scripts().as_open_space()
    } else {
        level
    };
    if level.scripts().is_none() != is_open {
        return Err("the level has the wrong scripts".into());
    }
    let mut voyage = Voyage::from_drive(Drive::in_level(level, true)?, GAP_M, 0.0)?;
    let far = voyage.drive.tells(part("gun_left", Some(ION)));
    voyage.dock()?;
    let drive = &mut voyage.drive;
    let poor = drive.tells(part("gun_left", Some(ION)));
    let give = |state: &mut sim::script::State| state.gold = 10_000;
    (drive.universe.with_cell_script_state_mut(CELL, give)).ok_or("no cell")?;
    let wrong = [
        drive.tells(part("gun_left", Some(HEAVY))),
        drive.tells(part("gun_left", Some(LASER))),
        drive.tells(part("tail", Some(LASER))),
        drive.tells(part("gun_left", Some("probe:part/nothing"))),
        // The ship needs its reactor.
        drive.tells(part("reactor", None)),
    ];
    let before = (credits(drive)?, fitted(drive, "gun_left")?);
    let done = drive.tells(part("gun_left", Some(ION)));
    let bought = (credits(drive)?, fitted(drive, "gun_left")?);
    let mut shown = vec![drive.snapshot()?.goods.credits(PLAYER)];
    // Two changes at the same time count as one.
    let mut input = TickInput::default();
    input.insert(PLAYER, Command::default());
    for _ in 0..2 {
        input.act(PLAYER, Action::OrderCraft(part("gun_right", None)));
    }
    drive.notices();
    drive.tick(&input);
    let twice = drive.notices();
    let sold = (credits(drive)?, fitted(drive, "gun_right")?);
    shown.push(drive.snapshot()?.goods.credits(PLAYER));
    let cell = drive.universe.cell_mut(CELL).ok_or("no cell")?;
    cell.sim_mut().change_craft(drive.craft, |craft| {
        let parts = craft
            .systems
            .iter_mut()
            .flat_map(|systems| &mut systems.parts);
        for part in parts.filter(|part| part.hardpoint == InternId::of("gun_left")) {
            part.integrity = 0;
        }
    });
    drive.tells(part("gun_left", Some(LASER)));
    let broken = (credits(drive)?, fitted(drive, "gun_left")?);
    check(
        far == [Notice::NoWorkshop]
            && poor == [Notice::CannotAfford]
            && wrong.iter().all(|heard| *heard == [Notice::CannotUpgrade])
            && before == (10_000, Some((InternId::of(LASER), 1_000)))
            && done.is_empty()
            && bought == (8_500, Some((InternId::of(ION), 1_000)))
            && twice == [Notice::CannotUse]
            && sold == (9_500, None)
            && shown == [8_500, 9_500]
            && broken.0 >= 7_500
            && broken.0 < 7_600
            && broken
                .1
                .is_some_and(|(part, _)| part == InternId::of(LASER)),
        format!(
            "away from the station the player heard {far:?}, without credits {poor:?}, and for wrong parts {wrong:?}. An ion cannon in the place of a laser cannon left {} of 10,000 credits, a sold laser cannon made it {}, and a new one in the place of a broken gun {}. The player saw {shown:?} credits",
            bought.0, sold.0, broken.0
        ),
    )
}

const WORKSHOP: &str = "kjk.vehicles:vehicle/workshop";
const AFTERBURNER: &str = "kjk.vehicles:part/afterburner";

/// A workshop on the ground repairs a bike that stands beside it and sells the bike a part. It
/// does neither while the bike moves or is too far away, and it does nothing in open space.
fn workshop_on_the_ground() -> Result<String, String> {
    let level = level(ground(), vehicles()?, &[], Vec::new())?;
    let mut drive = Drive::in_level(level.clone(), false)?.parked(BIKE, [0.0, 2.0, 0.9], false)?;
    drive.enter(0);
    drive.seated(0)?;
    let give = |state: &mut sim::script::State| state.gold = 10_000;
    (drive.universe.with_cell_script_state_mut(CELL, give)).ok_or("no cell")?;
    let order = || part("booster", Some(AFTERBURNER));
    let without = drive.tells(order());
    let [x, y, z] = drive.body()?.body.pos.metres_f32();
    let beside = [x, y + 6.0, z - 0.9 + 1.82];
    put_as(&mut drive, WORKSHOP, beside, (0.0, [0.0; 3]), |_| {})?;
    let mut fight = Fight { drive };
    let own = fight.drive.craft;
    crate::parts::change_of(&mut fight, own, |systems| systems.hull = 100)?;
    fight.wait(4.0);
    let repaired = fight.hull(own)?;
    let drive = &mut fight.drive;
    let heard = drive.tells(order());
    let bought = (credits(drive)?, fitted(drive, "booster")?);
    // A passenger can neither sell nor buy.
    drive.enter(1);
    drive.seated(1)?;
    let passenger = [None, Some(AFTERBURNER)].map(|own| drive.tells(part("booster", own)));
    let kept = (credits(drive)?, fitted(drive, "booster")?) == bought;
    drive.enter(0);
    drive.seated(0)?;
    drive.run(crate::ahead(1.0), 1.0);
    let fast = drive.tells(part("booster", None));
    drive.run(crate::ahead(1.0), 3.0);
    drive.run(Command::default(), 6.0);
    let far = drive.tells(part("booster", None));

    let mut space = Drive::in_level(level.as_open_space(), true)?;
    space = space.parked(crate::COURIER, [-6.5, -0.6, 1.0], true)?;
    space.enter(0);
    space.seated(0)?;
    let [x, y, z] = space.body()?.body.pos.metres_f32();
    let beside = [x, y + 12.0, z];
    put_as(&mut space, WORKSHOP, beside, (0.0, [0.0; 3]), |_| {})?;
    let in_space = space.tells(part("gun_left", Some(ION)));

    let wrong =
        "schema = 1\nrecord = \"kjk.vehicles:vehicle/workshop\"\n[fields]\nworkshop_m = 0.0\n";
    let wrong = record::parse_record_toml(wrong, "wrong.rec.toml")?;
    let records = vehicle_builtin::records()?.with(&[("probe.workshop".to_string(), wrong)])?;
    let refused = (crate::checked(&records).err()).is_some_and(|why| why.contains("workshop_m"));
    let nobody = [Notice::NoWorkshop];
    check(
        without == nobody
            && (135..=145).contains(&repaired)
            && heard.is_empty()
            && bought == (8_500, Some((InternId::of(AFTERBURNER), 1_000)))
            && passenger == [[Notice::CannotUse], [Notice::CannotUse]]
            && kept
            && [&fast, &far, &in_space]
                .iter()
                .all(|heard| **heard == nobody)
            && refused,
        format!(
            "in 4 s the hull of the bike went from 100 to {repaired} points. An afterburner left {} of 10,000 credits, and the player heard {heard:?}. A passenger heard {passenger:?}, and the part stayed: {kept}. Without a workshop the player heard {without:?}, on a bike that moves {fast:?}, far away {far:?} and in space {in_space:?}. A workshop that reaches 0 m is refused: {refused}",
            bought.0
        ),
    )
}

/// A player in a courier close to a station with a workshop, and the companion who sits beside
/// the player.
fn two_in_a_courier() -> Result<(Voyage, SimId), String> {
    let people = vec![walker([0.0, 1.0, 0.0])];
    let level = level(
        BoxWorld::new(),
        vehicles()?,
        &[("joins", JOINS), ("rich", RICH)],
        people,
    )?;
    let mut voyage = Voyage::from_drive(Drive::in_level(level, true)?, GAP_M, 0.0)?;
    let drive = &mut voyage.drive;
    drive.script("joins")?;
    let who = drive.thing("walker");
    let heard = drive.tells(crew(who, Some("copilot")));
    match heard.is_empty() {
        true => Ok((voyage, who)),
        false => Err(format!("the companion stays outside: {heard:?}")),
    }
}

/// In a ship with rooms inside, a companion gets up from the seat into the room, and comes back
/// to the seat from there. The seat of the pilot is still refused.
fn companions_move_inside() -> Result<String, String> {
    let (voyage, who) = two_in_a_courier()?;
    let drive = &mut voyage.with_insides()?.drive;
    let mut seen = Vec::new();
    for seat in [None, None, Some("pilot"), Some("copilot"), Some("copilot")] {
        let heard = drive.tells(crew(who, seat));
        drive.run(Command::default(), 0.5);
        let is_seated = drive.in_seats()?.get(1).copied().flatten() == Some(who);
        seen.push((drive.universe.entity_cell(who), is_seated, heard));
    }
    let refused = || vec![Notice::CannotUse];
    check(
        seen == [
            (Some(ABOARD), false, vec![]),
            (Some(ABOARD), false, vec![]),
            (Some(ABOARD), false, refused()),
            (Some(CELL), true, vec![]),
            (Some(CELL), true, refused()),
        ] && drive.faults().is_empty(),
        format!(
            "the cell of the companion, whether the companion sits, and what the player heard: {seen:?}. Faults: {:?}",
            drive.faults()
        ),
    )
}

/// A player in a courier that is docked at a station with a workshop. A companion sits beside
/// the player, and one ship of the player's squad waits outside. The party has 10,000 credits.
pub fn at_the_station() -> Result<Drive, String> {
    let (mut voyage, _) = two_in_a_courier()?;
    voyage.dock()?;
    let mut drive = voyage.drive;
    drive.script("rich")?;
    let mut fight = Fight { drive };
    let own = fight.drive.craft;
    member(&mut fight, [-100.0, 60.0, 0.0], 0.0, (own, 1), ally())?;
    fight.wait(0.1);
    Ok(fight.drive)
}

/// The key that leaves a seat.
fn using() -> Command {
    Command {
        buttons: sim::buttons::USE,
        ..Command::default()
    }
}

/// The probe group `vehicle orders`.
pub fn probes() -> Checks {
    vec![
        ("companions take a seat when told", companions_sit_down()),
        ("companions change their seats", companions_change_seats()),
        ("companions move inside of a ship", companions_move_inside()),
        ("one ship of a squad gets an order", one_ship_is_told()),
        ("a gunner does not order the squad", gunners_do_not_lead()),
        ("a workshop changes parts", workshop_changes_parts(false)),
        (
            "a workshop in open space changes parts",
            workshop_changes_parts(true),
        ),
        ("a workshop on the ground", workshop_on_the_ground()),
    ]
}
