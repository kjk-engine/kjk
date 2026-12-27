//! Checks of squads: that ships fly in formation, share the enemies, get a new leader
//! and do what the player orders.

use sim::Command;
use sim::action::{Action, Call, CheatOrder, WingOrder};
use sim::cheats::Rule;
use sim::notice::Notice;
use sim::probe::{Checks, check};
use sim_core::math::sub;
use sim_core::{InternId, SimId};
use sim_world::combat::sheet::factions;
use sim_world::craft::{CraftPilot, Order, RigidState, Wing};

use crate::guns::{Fight, WHOLE, put};
use crate::{COURIER, TICKS_A_SECOND, length};

const REGULAR: &str = "kjk.vehicles:pilot/regular";
const ARROWHEAD: &str = "kjk.vehicles:formation/arrowhead";

/// A courier of a squad with an AI pilot, `at` metres from the player's ship.
pub(crate) fn member(
    fight: &mut Fight,
    at: [f32; 3],
    yaw: f32,
    (leader, slot): (SimId, u8),
    pilot: CraftPilot,
) -> Result<SimId, String> {
    let middle = fight.middle()?;
    let at = std::array::from_fn(|axis| middle[axis] + at[axis]);
    let wing = (slot > 0).then(|| Wing {
        leader,
        slot,
        formation: InternId::of(ARROWHEAD),
    });
    let pilot = CraftPilot { wing, ..pilot };
    put(
        &mut fight.drive,
        COURIER,
        at,
        (yaw, [0.0; 3]),
        (WHOLE, Some(pilot)),
    )
}

pub(crate) fn ally() -> CraftPilot {
    CraftPilot {
        party: true,
        ..CraftPilot::new(InternId::of(REGULAR), factions::NEUTRAL)
    }
}

fn enemy() -> CraftPilot {
    CraftPilot::new(InternId::of(REGULAR), factions::HOSTILE_1)
}

pub(crate) fn pilot(fight: &mut Fight, craft: SimId) -> Result<CraftPilot, String> {
    let state = fight.drive.universe.craft(craft).ok_or("a ship is gone")?;
    state.pilot.ok_or("a ship has no pilot".into())
}

fn body(fight: &mut Fight, craft: SimId) -> Result<RigidState, String> {
    let state = fight.drive.universe.craft(craft);
    let body = state.and_then(|craft| craft.body);
    Ok(body.ok_or("a ship is gone")?.body)
}

/// How far each of `wings` is from its place behind the player's ship, in metres.
fn off_place(fight: &mut Fight, wings: &[SimId]) -> Result<Vec<f32>, String> {
    let leader = fight.drive.body()?.body;
    let mut off = Vec::new();
    for craft in wings {
        let slot = pilot(fight, *craft)?
            .wing
            .ok_or("no place in the squad")?
            .slot;
        let formation = fight.drive.catalog().formation(InternId::of(ARROWHEAD));
        let place = (formation.and_then(|formation| formation.place(slot, &leader)))
            .ok_or("the formation has no such place")?;
        off.push(length(body(fight, *craft)?.pos.minus(place.at)));
    }
    Ok(off)
}

/// Four ships follow the player, who flies straight on, turns and stops. No ship
/// touches another one.
fn keeps_formation() -> Result<String, String> {
    let mut fight = Fight::new()?;
    let own = fight.drive.craft;
    let mut wings = Vec::new();
    for slot in 1..=4_u8 {
        let aside = if slot % 2 == 1 { 60.0 } else { -60.0 } * f32::from(slot.div_ceil(2));
        let at = [-150.0, aside, 20.0];
        wings.push(member(&mut fight, at, 0.0, (own, slot), ally())?);
    }
    let mut closest = f32::MAX;
    let mut fly = |fight: &mut Fight, command: Command, seconds: f32| -> Result<(), String> {
        for _ in 0..(seconds * TICKS_A_SECOND as f32) as u64 {
            fight.drive.step(command, None);
            let mut at = vec![body(fight, own)?.pos];
            for craft in &wings {
                at.push(body(fight, *craft)?.pos);
            }
            for (nth, a) in at.iter().enumerate() {
                for b in &at[nth + 1..] {
                    closest = closest.min(length(a.minus(*b)));
                }
            }
        }
        Ok(())
    };
    let ahead = crate::ahead(0.7);
    fly(&mut fight, ahead, 20.0)?;
    let straight = off_place(&mut fight, &wings)?;
    let turns = crate::turning(ahead, [0.05, 0.15, 0.0]);
    fly(&mut fight, turns, 20.0)?;
    let turning = off_place(&mut fight, &wings)?;
    fly(&mut fight, Command::default(), 25.0)?;
    let still = off_place(&mut fight, &wings)?;
    let most = |off: &[f32]| off.iter().copied().fold(0.0, f32::max);
    check(
        most(&straight) < 20.0 && most(&turning) < 60.0 && most(&still) < 10.0 && closest > 20.0,
        format!(
            "at most {:.0} m from their places straight on, {:.0} m in a turn and {:.1} m at rest. The closest two were {closest:.0} m apart",
            most(&straight),
            most(&turning),
            most(&still)
        ),
    )
}

/// Four enemies attack two ships, and at most two of them attack the same one. When the
/// leader is out of action, the ship with the first place leads.
fn shares_and_leads() -> Result<String, String> {
    let mut fight = Fight::new()?;
    let own = fight.drive.craft;
    let none = (SimId(0), 0);
    let friend = member(&mut fight, [0.0, 400.0, 0.0], 0.0, none, ally())?;
    let first = member(&mut fight, [3_000.0, 0.0, 0.0], 180.0, none, enemy())?;
    let mut squad = vec![first];
    for slot in 1..=3_u8 {
        let at = [3_050.0, 60.0 * f32::from(slot), 0.0];
        squad.push(member(&mut fight, at, 180.0, (first, slot), enemy())?);
    }
    fight.wait(1.0);
    let mut targets = Vec::new();
    for craft in &squad {
        targets.push(pilot(&mut fight, *craft)?.target);
    }
    let on = |target: SimId| targets.iter().filter(|own| **own == Some(target)).count();
    let shares = [on(own), on(friend)];
    // The leader loses all of its hull.
    crate::parts::change_of(&mut fight, first, |systems| systems.hull = 0)?;
    fight.wait(0.5);
    let mut wings = Vec::new();
    for craft in &squad[1..] {
        wings.push(
            pilot(&mut fight, *craft)?
                .wing
                .map(|wing| (wing.leader, wing.slot)),
        );
    }
    check(
        shares == [2, 2] && wings == [None, Some((squad[1], 1)), Some((squad[1], 2))],
        format!("{shares:?} ships attacked the two. The squad has the places {wings:?} now"),
    )
}

/// The orders of the console: allies come, follow, attack, stay and fight on their own.
fn takes_orders() -> Result<String, String> {
    let mut fight = Fight::new()?;
    let foe = member(
        &mut fight,
        [3_000.0, 0.0, 0.0],
        90.0,
        (SimId(0), 0),
        enemy(),
    )?;
    let other = member(
        &mut fight,
        [1_500.0, 2_500.0, 0.0],
        90.0,
        (SimId(0), 0),
        enemy(),
    )?;
    let act = |fight: &mut Fight, action: Action| {
        fight.drive.step(Command::default(), Some(action));
    };
    act(&mut fight, Action::OrderWing(WingOrder::Follow));
    let alone: Vec<Notice> = fight.drive.notices();
    act(&mut fight, Action::Cheat(CheatOrder::Policy(Rule::Host)));
    let call = Call {
        vehicle: InternId::of(COURIER),
        pilot: Some(InternId::of(REGULAR)),
        count: 2,
        is_ally: true,
    };
    act(&mut fight, Action::Cheat(CheatOrder::Vehicle(call)));
    let own = fight.drive.craft;
    let wings: Vec<SimId> = (fight.drive.snapshot()?.crafts.iter())
        .filter(|(_, craft)| {
            let wing = craft.pilot.and_then(|pilot| pilot.wing);
            wing.is_some_and(|wing| wing.leader == own)
        })
        .map(|(id, _)| *id)
        .collect();
    let states = |fight: &mut Fight| -> Result<Vec<(Order, Option<SimId>)>, String> {
        (wings.iter())
            .map(|craft| pilot(fight, *craft).map(|pilot| (pilot.order, pilot.target)))
            .collect()
    };
    fight.wait(0.5);
    let free = states(&mut fight)?;
    act(&mut fight, Action::OrderWing(WingOrder::Follow));
    fight.wait(0.5);
    let follow = states(&mut fight)?;
    act(&mut fight, Action::OrderWing(WingOrder::Attack));
    fight.wait(0.5);
    let attack = states(&mut fight)?;
    act(&mut fight, Action::OrderWing(WingOrder::Hold));
    fight.wait(8.0);
    let mut drift = 0.0_f32;
    for craft in &wings {
        let Order::Hold(place) = pilot(&mut fight, *craft)?.order else {
            return Err("a ship did not stay".into());
        };
        drift = drift.max(length(body(&mut fight, *craft)?.pos.minus(place)));
    }
    let is_free = (free.iter()).all(|(order, target)| {
        *order == Order::Free && target.is_some_and(|target| [foe, other].contains(&target))
    });
    check(
        wings.len() == 2
            && alone == [Notice::CannotUse]
            && is_free
            && follow == [(Order::Follow, None); 2]
            && attack == [(Order::Attack(foe), Some(foe)); 2]
            && drift < 5.0,
        format!(
            "two allies came and attacked. They followed, attacked the enemy in front of the player, and stayed within {drift:.1} m of their places"
        ),
    )
}

/// A squad of enemies from the console has a leader and its places.
fn comes_as_squad() -> Result<String, String> {
    let mut fight = Fight::new()?;
    let policy = Action::Cheat(CheatOrder::Policy(Rule::Host));
    fight.drive.step(Command::default(), Some(policy));
    let call = Call {
        vehicle: InternId::of("kjk.vehicles:loadout/courier_scout"),
        pilot: Some(InternId::of(REGULAR)),
        count: 5,
        is_ally: false,
    };
    let order = Action::Cheat(CheatOrder::Vehicle(call));
    fight.drive.step(Command::default(), Some(order));
    let mut slots = Vec::new();
    let mut leaders = Vec::new();
    let crafts = fight.drive.snapshot()?.crafts;
    for (id, craft) in &crafts {
        let Some(pilot) = craft.pilot else { continue };
        slots.push(pilot.wing.map_or(0, |wing| wing.slot));
        leaders.push(pilot.wing.map_or(*id, |wing| wing.leader));
    }
    let middle = |id: SimId| {
        let craft = crafts.iter().find(|(own, _)| *own == id)?;
        Some(craft.1.body?.body.pos.metres_f32())
    };
    let first = leaders.first().and_then(|leader| middle(*leader));
    let second = crafts.last().and_then(|(id, _)| middle(*id));
    let apart = first.zip(second).map_or(0.0, |(a, b)| length(sub(a, b)));
    leaders.dedup();
    check(
        slots == [0, 1, 2, 3, 4] && leaders.len() == 1 && apart > 90.0,
        format!("the ships have the places {slots:?}, and the last one is {apart:.0} m behind"),
    )
}

pub fn probes() -> Checks {
    vec![
        ("a squad keeps its formation", keeps_formation()),
        (
            "a squad shares enemies and gets a leader",
            shares_and_leads(),
        ),
        ("a squad takes the player's orders", takes_orders()),
        ("enemies come as a squad", comes_as_squad()),
    ]
}
