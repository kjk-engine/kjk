//! Checks of the events that mods hear about vehicles and about ships in space, and of what a
//! mod or a crate can change about a hit.

use std::sync::Arc;
use std::sync::atomic::{AtomicU8, Ordering};

use collision::BoxWorld;
use record::parse_record_toml;
use sim::hooks::{Hooks, ModHooks};
use sim::probe::{Checks, check};
use sim::{Command, TickInput, Universe, buttons};
use sim_core::SimId;
use sim_core::cold_cx::{ColdCx, DeferredModEvent};
use sim_core::craft::{CraftDamageHook, CraftHarm, ModHook};
use sim_core::events::{EventSubscription, fact, topics};
use sim_core::hooks::{ComponentDescriptor, ComponentSize, ComponentSync, HookKey};
use sim_world::craft::CraftSystems;
use vehicle_api::{DamageRules, Strike, VehicleCatalog};

use crate::docks::{Voyage, level_of};
use crate::guns::{Fight, WHOLE};
use crate::parts::change_of;
use crate::sensors::moved;
use crate::travel::Trip;
use crate::{BIKE, COURIER, Drive, checked, vehicles};

/// How far the other ship is from the player's ship, in metres.
const AWAY_M: f32 = 200.0;

/// How many points a shot of the courier takes from the hull of another one.
const SHOT: i64 = 25;

/// The courier as it breaks up soon after it is out of action.
const BREAKS_UP: &str = r#"
schema = 1

[[records]]
record = "kjk.vehicles:vehicle/courier"
[records.fields]
breaks_up_ms = 500
"#;

/// The events of a check, in the order in which the mods hear them.
pub(crate) struct Heard(pub Vec<DeferredModEvent>);

impl Heard {
    pub(crate) fn from(universe: &mut Universe) -> Self {
        Self(universe.take_mod_events())
    }

    pub(crate) fn of(&self, topic: &str) -> Vec<&DeferredModEvent> {
        let of = self.0.iter().filter(|event| event.topic == topic);
        of.collect()
    }

    /// The topics that begin with one of `starts`, with the facts `named` of each.
    pub(crate) fn list(&self, starts: &[&str], named: &[&str]) -> Vec<String> {
        let is_one =
            |event: &&DeferredModEvent| starts.iter().any(|start| event.topic.starts_with(start));
        (self.0.iter().filter(is_one))
            .map(|event| {
                let facts = named.iter().filter_map(|name| fact(&event.payload, name));
                let facts: Vec<&str> = facts.map(short).collect();
                format!("{} {}", event.topic, facts.join(" "))
                    .trim_end()
                    .to_string()
            })
            .collect()
    }

    /// The sum of the fact `name` of all events about `topic`.
    fn sum(&self, topic: &str, name: &str) -> i64 {
        let of = self.of(topic);
        of.iter().map(|event| number(event, name)).sum()
    }
}

/// The name of a record without the mod and the kind.
fn short(name: &str) -> &str {
    name.rsplit('/').next().unwrap_or(name)
}

fn number(event: &DeferredModEvent, name: &str) -> i64 {
    let value = fact(&event.payload, name).and_then(|value| value.parse().ok());
    value.unwrap_or(0)
}

/// The rider gets on, loses the connection, comes back and gets off.
fn crews() -> Result<String, String> {
    let mut drive = Drive::bike()?;
    drive.universe.keep_mod_events(true);
    let idle = Command::default();
    drive.enter(0);
    drive.seated(0)?;
    drive.run(idle, 0.1);
    for _ in 0..10 {
        drive.tick(&TickInput::default());
    }
    drive.run(idle, 0.1);
    let leave = Command {
        buttons: buttons::USE,
        ..idle
    };
    drive.step(leave, None);
    drive.run(idle, 1.0);
    let gone = drive.seat()?.is_none();
    let heard = Heard::from(&mut drive.universe);
    let list = heard.list(&["vehicle."], &["vehicle", "seat", "reason"]);
    let actors = [Some(drive.craft), Some(drive.player)];
    let of_crafts = (heard.0.iter()).filter(|event| event.topic.starts_with("vehicle."));
    let named: Vec<_> = of_crafts.map(|event| event.actors).collect();
    let bike = short(BIKE);
    let wanted = [
        format!("vehicle.entered {bike} pilot"),
        format!("vehicle.pilot_left {bike} disconnected"),
        format!("vehicle.left {bike} pilot"),
        format!("vehicle.pilot_left {bike} left"),
    ];
    check(
        gone && list == wanted && named.iter().all(|of| *of == actors),
        format!(
            "{}. The rider got off: {gone}. All of them name the bike and the rider: {}",
            list.join(", "),
            named.iter().all(|of| *of == actors),
        ),
    )
}

/// The ship of the player and another one in front of it, in open space.
fn fight(catalog: VehicleCatalog) -> Result<(Fight, SimId), String> {
    let mut fight = Fight::among_vehicles(catalog)?;
    let other = fight.target(COURIER, [AWAY_M, 0.0, 0.0], 180.0, [0.0; 3])?;
    fight.drive.universe.keep_mod_events(true);
    Ok((fight, other))
}

/// A ship is shot at until it breaks up, and a part of it is repaired on the way.
fn wrecks() -> Result<String, String> {
    let own = parse_record_toml(BREAKS_UP, "breaks.rec.toml").map_err(|error| error.to_string())?;
    let records = vehicle_builtin::records()?.with(&[("probe.wreck".to_string(), own)])?;
    let (mut fight, other) = fight(checked(&records)?)?;
    let whole = i64::from(fight.hull(other)?);
    // One generator is broken before, and a crew repairs it. Nobody shot at it.
    let mut before = 0;
    change_of(&mut fight, other, |systems| {
        before = systems.parts[0].integrity;
        systems.parts[0].integrity = 0;
    })?;
    let shooter = fight.drive.craft;
    let mut hulls = vec![whole];
    for _ in 0..40 {
        fight.fire(125)?;
        match fight.hull(other) {
            Ok(hull) => hulls.push(i64::from(hull)),
            Err(_) => break,
        }
    }
    fight.wait(1.0);
    let heard = Heard::from(&mut fight.drive.universe);
    let is_gone = fight.hull(other).is_err();
    let damaged = heard.of(topics::VEHICLE_DAMAGED);
    let (hull, over) = (
        heard.sum(topics::VEHICLE_DAMAGED, "hull"),
        heard.sum(topics::VEHICLE_DAMAGED, "overkill"),
    );
    let by_shooter = [Some(other), Some(shooter)];
    let all_by = [
        topics::VEHICLE_DAMAGED,
        topics::VEHICLE_DISABLED,
        topics::VEHICLE_DESTROYED,
    ];
    let is_named = all_by.iter().all(|topic| {
        let of = heard.of(topic);
        !of.is_empty() && of.iter().all(|event| event.actors == by_shooter)
    });
    let ends = heard.list(
        &[topics::VEHICLE_DISABLED, topics::VEHICLE_DESTROYED],
        &["vehicle", "weapon", "type", "reason"],
    );
    let parts = heard.list(&[topics::VEHICLE_PART_CHANGED], &["part", "was", "now"]);
    let first = damaged.first().ok_or("nobody heard of a hit")?;
    let place = ["x", "y", "z"].map(|axis| number(first, axis));
    let gunner = number(first, "gunner");
    check(
        before > 0
            && is_gone
            && hull == whole
            && is_named
            && ends.len() == 2
            && gunner == i64::from(fight.drive.player.0)
            // The nose of the other ship is hit, 9 m in front of its middle.
            && place[0] > 500
            && !parts.is_empty()
            && parts.iter().all(|part| part.ends_with("worn") || part.ends_with("broken")),
        format!(
            "{} events of hits took {hull} of {whole} points and {over} more. The first hit was {place:?} cm from the middle. {}. {} changes of parts, such as `{}`",
            damaged.len(),
            ends.join(", "),
            parts.len(),
            parts.first().map_or("", String::as_str),
        ),
    )
}

/// What the mod of the check does with a hit on a craft with its component.
const HALVES: u8 = 0;
const CANCELS: u8 = 1;
const FAILS: u8 = 2;
/// The mod gives no craft its component.
const RESTS: u8 = 3;

/// The mod of the check. It gives its component to each craft that is hit.
struct Armour {
    does: Arc<AtomicU8>,
    components: Vec<ComponentDescriptor>,
}

const MOD: &str = "probe.armour";

struct Plates;

impl CraftDamageHook for Plates {
    fn on_damage(&self, harm: &mut CraftHarm, cx: &mut ColdCx<'_>) -> Result<(), String> {
        let does = cx.comp_get(0, harm.craft).and_then(|bytes| bytes.first());
        match does.copied() {
            Some(HALVES) => harm.hull /= 2,
            Some(CANCELS) => (harm.shield, harm.hull, harm.integrity) = (0, 0, 0),
            // What it did before it failed is undone.
            Some(FAILS) => {
                harm.hull = 0;
                return Err("the plates are gone".into());
            }
            _ => return Err("the craft has no plates".into()),
        }
        Ok(())
    }
}

impl ModHooks for Armour {
    fn hooks(&self) -> Hooks {
        let mut hooks = Hooks::default();
        hooks.mod_ids.insert(0, MOD.to_string());
        hooks.components.clone_from(&self.components);
        hooks.craft_damage.push(ModHook {
            mod_index: 0,
            mod_id: MOD.to_string(),
            hook: Arc::new(Plates),
        });
        let does = Arc::clone(&self.does);
        hooks.event_hooks.push(EventSubscription {
            key: HookKey {
                priority: 0,
                mod_index: 0,
                entry: 0,
            },
            mod_id: MOD.to_string(),
            topic_filter: topics::VEHICLE_DAMAGED.to_string(),
            hook: Box::new(
                move |event: &DeferredModEvent, _: u16, cx: &mut ColdCx<'_>| {
                    let does = does.load(Ordering::Relaxed);
                    match event.actors[0].filter(|_| does != RESTS) {
                        Some(craft) => cx.comp_set(0, craft, vec![does]),
                        None => Ok(()),
                    }
                },
            ),
        });
        hooks
    }

    fn digest(&self) -> [u8; 32] {
        [0xA7; 32]
    }

    fn components(&self) -> &[ComponentDescriptor] {
        &self.components
    }
}

/// A mod halves the hits on ships with its component, cancels them, and fails.
fn plated() -> Result<String, String> {
    let does = Arc::new(AtomicU8::new(RESTS));
    let mods = Armour {
        does: Arc::clone(&does),
        components: vec![ComponentDescriptor {
            mod_id: MOD.to_string(),
            component_id: "plates".to_string(),
            size: ComponentSize::Fixed(1),
            sync: ComponentSync::AuthorityOnly,
            mod_index: 0,
            local_index: 0,
        }],
    };
    let level = level_of("void", BoxWorld::new(), &Arc::new(vehicles()?));
    let level = level.with_mods(Some(Arc::new(mods)));
    let mut fight = Fight::with(Drive::in_level(level, true)?, WHOLE)?;
    let other = fight.target(COURIER, [AWAY_M, 0.0, 0.0], 180.0, [0.0; 3])?;
    fight.drive.universe.keep_mod_events(true);
    let mut seen = Vec::new();
    for what in [RESTS, HALVES, CANCELS, FAILS] {
        does.store(what, Ordering::Relaxed);
        // The mod changes its component when it hears of a hit that did something, and a
        // cancelled hit does nothing. So the ship is new each time.
        let before = fight.hull(other)?;
        fight.fire(150)?;
        fight.wait(0.6);
        let lost = i64::from(before - fight.hull(other)?);
        let heard = Heard::from(&mut fight.drive.universe);
        let of = heard.of(topics::VEHICLE_DAMAGED);
        let points: Vec<i64> = of.iter().map(|event| number(event, "hull")).collect();
        if points.iter().sum::<i64>() != lost {
            return Err(format!(
                "the ship lost {lost} points, and the events say {points:?}"
            ));
        }
        seen.push(points);
        if what == CANCELS {
            break;
        }
    }
    let [rests, halves, cancels] = &seen[..] else {
        return Err("a part of the check is missing".into());
    };
    let is_right = rests.len() > 4
        && rests.iter().all(|points| points % SHOT == 0)
        && halves[1..].iter().all(|points| points % (SHOT / 2) == 0 && points % SHOT != 0)
        && halves.len() > 4
        // The hit in the tick after which the mod heard of it still counts.
        && cancels.len() <= 2;
    check(
        is_right,
        format!(
            "without the component the hits took {rests:?}, halved ones {halves:?}, and cancelled ones {cancels:?}"
        ),
    )
}

/// Every hit takes one point from the hull and nothing else.
struct OnePoint;

impl DamageRules for OnePoint {
    fn strike(&self, _: &Strike<'_>, systems: &mut CraftSystems) -> i32 {
        systems.hull -= 1;
        0
    }
}

/// A crate puts other rules of damage in the place of kjk's.
fn other_rules() -> Result<String, String> {
    let mut models = vehicle_builtin::models();
    models.damage = Some(Arc::new(OnePoint));
    let catalog = vehicle_builtin::catalog(&vehicle_builtin::records()?, &models)
        .map_err(|problems| record::list_problems(&problems))?;
    let (mut fight, other) = fight(catalog)?;
    let before = fight.systems(other)?;
    fight.fire(250)?;
    fight.wait(0.6);
    let after = fight.systems(other)?;
    let heard = Heard::from(&mut fight.drive.universe);
    let events = heard.of(topics::VEHICLE_DAMAGED).len();
    let lost = before.hull - after.hull;
    let same_parts = (before.parts.iter().zip(&after.parts))
        .all(|(before, after)| before.integrity == after.integrity);
    check(
        lost > 10 && same_parts && i64::from(lost) == heard.sum(topics::VEHICLE_DAMAGED, "hull"),
        format!("{lost} hits took {lost} points in {events} events, and no part was hurt"),
    )
}

/// A ship asks for a port too early, docks and leaves again.
fn ports() -> Result<String, String> {
    let drive = Drive::on_foot(BoxWorld::new(), vehicles()?, true)?;
    let mut voyage = Voyage::from_drive(drive, crate::docks::GAP_M, 0.0)?;
    voyage.drive.universe.keep_mod_events(true);
    voyage.presses_dock();
    voyage.dock()?;
    voyage.presses_dock();
    voyage.drive.run(Command::default(), 0.5);
    let heard = Heard::from(&mut voyage.drive.universe);
    let list = heard.list(
        &["space.dock", "space.undocked"],
        &["to", "port", "by", "reason"],
    );
    let wanted = [
        "space.dock.requested",
        "space.dock.refused out_of_reach",
        "space.dock.requested",
        "space.dock.granted waystation dock_front port",
        "space.undocked waystation dock_front port",
    ];
    let both = [Some(voyage.drive.craft), Some(voyage.station)];
    let granted = heard.of(topics::SPACE_DOCK_GRANTED);
    let found = heard.list(&["space.contact"], &["level", "contact"]);
    check(
        list == wanted
            && granted.iter().all(|event| event.actors == both)
            && found
                .first()
                .is_some_and(|first| first.starts_with("space.contact.detected")),
        format!("{}. The sensors told {}", list.join(", "), found.join(", ")),
    )
}

/// The sensors of the player's ship find a ship, identify it, scan it and lose it again.
fn sightings() -> Result<String, String> {
    let numbers = crate::sensors::numbers()?;
    let mut fight = Fight::new()?;
    fight.drive.universe.keep_mod_events(true);
    let far = [0.0, numbers.range_m * 3.0, 0.0];
    let other = fight.target(COURIER, [0.0, numbers.range_m - 60.0, 0.0], 0.0, [0.0; 3])?;
    fight.wait(0.2);
    let close = numbers.range_m * numbers.rules.scan_share - 60.0;
    moved(&mut fight, other, [0.0, close, 0.0])?;
    fight.wait(numbers.rules.scan_ms as f32 / 1_000.0 + 0.5);
    moved(&mut fight, other, far)?;
    fight.wait(numbers.forget_ms as f32 / 1_000.0 + 0.5);
    let (own, heard) = (fight.drive.craft, Heard::from(&mut fight.drive.universe));
    let of_own = Heard(
        (heard.0.into_iter())
            .filter(|event| event.actors == [Some(own), Some(other)])
            .collect(),
    );
    let list = of_own.list(&["space.contact"], &["level", "contact", "cargo"]);
    let wanted = [
        "space.contact.detected detected",
        "space.contact.scanned scanned courier none",
        "space.contact.lost",
    ];
    check(list == wanted, list.join(", "))
}

/// A ship flies from Dantooine to Tatooine, and pirates pull it out of its jump.
fn journeys() -> Result<String, String> {
    let mut trip = Trip::new(true)?;
    trip.drive.universe.keep_mod_events(true);
    let from = trip.drive.universe.galaxy_ms();
    let ship = trip.ship;
    trip.flies_to_tatooine()?;
    let seconds = (trip.drive.universe.galaxy_ms() - from) / 1_000;
    let heard = Heard::from(&mut trip.drive.universe);
    let list = heard.list(&["space.travel", "space.jump"], &["kind", "to", "lane"]);
    let wanted = [
        "space.travel.started cruise",
        "space.travel.ended cruise dantooine",
        "space.jump.charging tatooine",
        "space.jump.entered tatooine",
        "space.jump.interdicted dantooine_tatooine",
        "space.jump.charging tatooine",
        "space.jump.entered tatooine",
        "space.jump.exited tatooine",
    ];
    let own = |event: &&DeferredModEvent| event.actors[0] == Some(ship);
    let steps = heard.0.iter().filter(|event| {
        let topic = event.topic.as_str();
        topic.starts_with("space.travel") || topic.starts_with("space.jump")
    });
    let is_own = steps.clone().all(|event| own(&event));
    let entered: Vec<_> = (heard.of(topics::SPACE_CELL_ENTERED).into_iter())
        .filter(own)
        .collect();
    // The event waits in the cell that the ship is in now, and not in the old one.
    let is_there = entered.iter().all(|event| {
        let from = number(event, "from");
        from != i64::from(event.cell.0)
    });
    // The old cell hears about the same journeys.
    let left: Vec<_> = (heard.of(topics::SPACE_CELL_LEFT).into_iter())
        .filter(own)
        .collect();
    let is_same_way = entered.len() == left.len()
        && (entered.iter().zip(&left)).all(|(entered, left)| {
            number(entered, "from") == i64::from(left.cell.0)
                && number(left, "to") == i64::from(entered.cell.0)
        });
    let ticks = heard.of(topics::SPACE_ABSTRACT_TICK);
    let clocks: Vec<i64> = ticks.iter().map(|event| number(event, "seconds")).collect();
    let is_steady = clocks.windows(2).all(|pair| pair[1] == pair[0] + 1);
    let found = heard.of(topics::SPACE_CONTACT_DETECTED);
    let pirates = found.iter().filter(|event| event.actors[0] == Some(ship));
    let pirates = pirates.count();
    check(
        list == wanted
            && is_own
            && is_there
            && is_same_way
            && entered.len() == 2
            && is_steady
            && (ticks.len() as i64 - seconds as i64).abs() <= 1
            && pirates >= 3,
        format!(
            "{}. The ship came into {} new cells, left {} and found {pirates} other ships. {} seconds were told, and {seconds} went by",
            list.join(", "),
            entered.len(),
            left.len(),
            ticks.len(),
        ),
    )
}

pub fn probes() -> Checks {
    vec![
        ("mods hear who takes a seat", crews()),
        ("mods hear how a ship is lost", wrecks()),
        ("a mod changes what hits do", plated()),
        ("a crate has other rules of damage", other_rules()),
        ("mods hear how ships dock", ports()),
        ("mods hear what sensors find", sightings()),
        ("mods hear of journeys", journeys()),
    ]
}
