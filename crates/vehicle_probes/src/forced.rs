//! Checks of ships that are joined by force. Boarders break into a ship with a pod, and a
//! frigate pulls a ship to its dock port with a tractor beam.

use std::sync::Arc;
pub(crate) use vehicle_fixtures::forced::{
    BOARDER, MATE, MATE_AT, OWNER, POD, RAIDER, Raid, inside_of,
};
pub use vehicle_fixtures::forced::{Boarded, boarded};

use sim::combat::Relation;
use sim::probe::{Checks, check};
use sim::{Command, TickInput, UniverseRecording};
use sim_core::math::Vec3;
use sim_core::{InternId, SimId};
use sim_world::combat::sheet::factions;
use sim_world::craft::{AttachSlot, Contact, CraftPilot, CraftState, vehicle_buttons};
use sim_world::notice::Notice;

use crate::docks::{shuts, with_a_lock};
use crate::guns::{Fight, put_as};
use crate::helm::{BRIDGE, FRIGATE, aboard, aboard_in};
use crate::{CELL as SPACE, COURIER, Drive, TICKS_A_SECOND, ahead, holding, length};

mod consent;
mod same_seat;

/// The way of a boarding party into a ship and back.
fn boards() -> Result<String, String> {
    let mut raid = Raid::new()?;
    let before = raid.stands(RAIDER, OWNER)?;
    let took = raid.breaks_in()?;
    let crews = raid.boarding();
    let during = raid.stands(RAIDER, OWNER)?;
    let places = raid.climb_in()?;
    let [foe, friend] = [raid.stands(BOARDER, MATE)?, raid.stands(BOARDER, RAIDER)?];
    let spared = raid.strikes(BOARDER, RAIDER, 3.0)?;
    let hurt = raid.strikes(BOARDER, MATE, 4.0)?;
    raid.back_to_pod()?;
    raid.docks();
    raid.run(TickInput::default(), 0.5);
    let (crews_after, after) = (raid.boarding(), raid.stands(RAIDER, OWNER)?);
    let free = raid.craft(raid.pod)?.body.map(|body| body.contact);
    check(
        [before, during, after] == [Relation::Party, Relation::Hostile, Relation::Party]
            && crews == Some([2, 2])
            && [foe, friend] == [Relation::Hostile, Relation::Party]
            && spared == 0
            && hurt > 0
            && crews_after.is_none()
            && free == Some(Contact::Free),
        format!(
            "the pod was at the hull after {took:.1} s, and the crews were {crews:?}. The boarders came out at {places:.2?}. The two crews were {before:?}, {during:?} and at the end {after:?}, and in the ship {foe:?}, but the boarders among themselves {friend:?}. Blows cost the other boarder {spared} points and a player of the ship {hurt}. The pod is {free:?} at the end"
        ),
    )
}

/// The same raid is the same after loads, with the cells in the other order, and in a
/// recording.
fn repeats() -> Result<String, String> {
    let mut plain = Raid::new()?;
    plain.recording = Some(UniverseRecording::start(&mut plain.drive.universe));
    let (hurt, stood) = plain.whole(|_| Ok(()))?;
    let mut saved = Raid::new()?;
    saved.whole(Raid::reload)?;
    let mut turned = Raid::new()?;
    turned.backwards = true;
    turned.whole(|_| Ok(()))?;
    let (is_same, says) = plain.is_like([&saved, &turned])?;
    check(
        is_same && hurt > 0 && stood == [Relation::Hostile, Relation::Party, Relation::Party],
        says,
    )
}

/// A player who commands a frigate, and another ship near its airlock.
struct Hunt {
    fight: Fight,
    prey: SimId,
}

impl Hunt {
    /// The other ship is at `at` seen from the airlock: ahead along the frigate, away from it
    /// and up. It has the speed `vel`.
    fn new(at: Vec3, vel: Vec3, change: impl FnOnce(&mut CraftState)) -> Result<Self, String> {
        Self::of(aboard(FRIGATE, BRIDGE)?, (at, vel), change)
    }

    /// The same for the frigate of `fight`.
    fn of(
        mut fight: Fight,
        (at, vel): (Vec3, Vec3),
        change: impl FnOnce(&mut CraftState),
    ) -> Result<Self, String> {
        let [x, y, z] = fight.middle()?;
        let there = [x + 40.0 + at[0], y + 12.5 + at[1], z + at[2]];
        let prey = put_as(&mut fight.drive, COURIER, there, (0.0, vel), change)?;
        Ok(Self { fight, prey })
    }

    fn drive(&mut self) -> &mut Drive {
        &mut self.fight.drive
    }

    fn prey(&mut self) -> Result<CraftState, String> {
        let state = self.fight.drive.universe.craft(self.prey);
        state.ok_or("the other ship is gone".into())
    }

    /// Switches the beam on.
    fn beams(&mut self) {
        let press = holding(Command::default(), vehicle_buttons::SPECIAL);
        self.drive().step(press, None);
        self.drive().step(Command::default(), None);
    }

    fn lets_go(&mut self) {
        let press = holding(Command::default(), vehicle_buttons::DOCK);
        self.drive().step(press, None);
        self.drive().step(Command::default(), None);
    }

    fn is_held(&mut self) -> Result<bool, String> {
        let slot = self.prey()?.attached.map(|on| on.slot);
        Ok(matches!(slot, Some(AttachSlot::Held(_))))
    }

    /// How far the airlocks are apart, in metres.
    fn gap(&mut self) -> Result<f64, String> {
        let catalog = Arc::clone(self.fight.drive.level.vehicles());
        let ship = self.fight.drive.body()?;
        let prey = self.prey()?.body.ok_or("the other ship has no body")?;
        let (a, _) = crate::docks::port_of(&catalog, &ship, 0)?;
        let (b, _) = crate::docks::port_of(&catalog, &prey, 0)?;
        let way: Vec3 = std::array::from_fn(|axis| (b[axis] - a[axis]) as f32);
        Ok(f64::from(length(way)))
    }

    /// Whether an active beam holds the other ship in the next tick.
    fn takes(&mut self) -> Result<bool, String> {
        self.beams();
        self.is_held()
    }
}

/// Somebody else's ship that nobody flies.
fn of_enemy(craft: &mut CraftState) {
    let mut pilot = CraftPilot::new(InternId::of("nobody"), factions::HOSTILE_1);
    pilot.party = false;
    craft.pilot = Some(pilot);
}

/// A frigate pulls a ship of the enemy to its airlock and lets it go again.
fn pulls() -> Result<String, String> {
    let mut hunt = Hunt::new([60.0, 250.0, 20.0], [15.0, 0.0, 0.0], of_enemy)?;
    if !hunt.takes()? {
        return Err(format!("the beam takes nothing at {:.0} m", hunt.gap()?));
    }
    let far = hunt.gap()?;
    let mut fastest = 0.0f64;
    let mut took = None;
    for tick in 0..20 * TICKS_A_SECOND {
        let before = hunt.gap()?;
        // The frigate can turn and fly while it pulls.
        let command = Command {
            forward: 40,
            ..Command::default()
        };
        hunt.drive().step(command, None);
        let now = hunt.gap()?;
        fastest = fastest.max((before - now) * TICKS_A_SECOND as f64);
        if now < 0.000_1 {
            took = Some(tick as f32 / TICKS_A_SECOND as f32);
            break;
        }
    }
    let took = took.ok_or("the ship never arrived")?;
    // The beam ends, and the port holds the ship all the same.
    hunt.fight.wait(22.0);
    let (held, gap) = (hunt.is_held()?, hunt.gap()?);
    hunt.lets_go();
    let free = !hunt.is_held()?;
    hunt.fight.wait(2.0);
    let pushed = hunt.gap()?;
    let stays_free = !hunt.is_held()?;
    check(
        held && gap < 0.000_1
            // The airlock also swings towards the port while the ship turns around.
            && (24.0..28.0).contains(&fastest)
            && took < 20.0
            && free
            && stays_free
            // The wing of the ship was 1.1 m inside of the hull of the frigate. The hull pushes it
            // out, and then the flight assist of the ship stops it.
            && (1.0..8.0).contains(&pushed),
        format!(
            "the beam took the ship {far:.0} m away and pulled it with up to {fastest:.1} m/s. It was at the port after {took:.1} s and stayed there after the beam had ended: {held}. When the captain let it go it was free: {free}, and {pushed:.1} m away after 2 s"
        ),
    )
}

/// What a beam does not take, and what ends it.
fn refuses() -> Result<String, String> {
    let mut wrong = Vec::new();
    let mut is_taken = |what: &str, wanted: bool, hunt: Result<Hunt, String>| {
        let taken = hunt?.takes()?;
        if taken != wanted {
            wrong.push(format!("{what} is taken: {taken}"));
        }
        Ok::<(), String>(())
    };
    let still = [0.0; 3];
    let near = [0.0, 100.0, 0.0];
    is_taken("an enemy", true, Hunt::new(near, still, of_enemy))?;
    is_taken(
        "a ship without a crew",
        false,
        Hunt::new(near, still, |_| {}),
    )?;
    is_taken(
        "a fast enemy",
        false,
        Hunt::new(near, [80.0, 0.0, 0.0], of_enemy),
    )?;
    is_taken(
        "an enemy behind the port",
        false,
        Hunt::new([0.0, -60.0, 0.0], still, of_enemy),
    )?;
    is_taken(
        "an enemy far away",
        false,
        Hunt::new([0.0, 420.0, 0.0], still, of_enemy),
    )?;
    let wreck = |craft: &mut CraftState| {
        if let Some(systems) = &mut craft.systems {
            systems.hull = 0;
        }
    };
    is_taken("a wreck", true, Hunt::new(near, still, wreck))?;
    // The mod shuts the airlock of the frigate, so that it takes no ship.
    for (state, what) in [
        (1, "an enemy at a locked airlock"),
        (2, "an enemy at a shut airlock"),
    ] {
        let drive = Drive::in_level(with_a_lock(FRIGATE)?, true)?;
        let fight = aboard_in(drive, FRIGATE, BRIDGE)?;
        let mut hunt = Hunt::of(fight, (near, still), of_enemy)?;
        shuts(hunt.drive(), state)?;
        is_taken(what, state < 2, Ok(hunt))?;
    }
    // The projector is destroyed while the ship is on its way.
    let mut broken = Hunt::new([0.0, 200.0, 0.0], still, of_enemy)?;
    broken.beams();
    broken.fight.wait(2.0);
    let on_the_way = broken.is_held()?;
    let ship = broken.fight.drive.craft;
    let catalog = Arc::clone(broken.fight.drive.level.vehicles());
    let cell = (broken.fight.drive.universe.cell_mut(SPACE)).ok_or("no cell")?;
    cell.sim_mut().change_craft(ship, |craft| {
        for part in craft
            .systems
            .iter_mut()
            .flat_map(|systems| &mut systems.parts)
        {
            let own = catalog.part(part.part).and_then(|part| part.active);
            if own.is_some_and(|active| active.beam.is_some()) {
                part.integrity = 0;
            }
        }
    });
    broken.fight.wait(0.1);
    let after = broken.is_held()?;
    check(
        wrong.is_empty() && on_the_way && !after,
        format!(
            "{}. A ship on its way was held: {on_the_way}, and after the projector was destroyed: {after}",
            match wrong.is_empty() {
                true => "the beam takes an enemy and a wreck, but no ship without a crew, no fast one, none behind the port and none too far away. It takes none to a port that a mod shut with the value 2".into(),
                false => wrong.join(", "),
            }
        ),
    )
}

/// The player flies the ship that is pulled to an enemy frigate.
fn captive() -> Result<String, String> {
    let mut fight = Fight {
        drive: Drive::flying()?,
    };
    let [x, y, z] = fight.middle()?;
    let own = fight.drive.craft;
    // The airlock of the frigate looks at the player, who is 150 m away from it.
    let there = [x - 40.0, y - 12.5 - 150.0, z];
    let catalog = Arc::clone(fight.drive.level.vehicles());
    let captor = put_as(&mut fight.drive, FRIGATE, there, (0.0, [0.0; 3]), |craft| {
        of_enemy(craft);
        for part in craft
            .systems
            .iter_mut()
            .flat_map(|systems| &mut systems.parts)
        {
            let active = catalog.part(part.part).and_then(|part| part.active);
            if let Some(active) = active.filter(|active| active.beam.is_some()) {
                part.wait_ms = active.duration_ms + active.cooldown_ms;
            }
        }
    })?;
    // It sees the player as an enemy, but its guns keep quiet for a ship that it holds.
    let whole = fight.hull(own)?;
    let mut slot = None;
    let mut told = Vec::new();
    for tick in 0..12 * TICKS_A_SECOND {
        // The player tries to fly away, and to leave the port.
        let mut command = ahead(1.0);
        if tick % TICKS_A_SECOND == 0 {
            command = holding(command, vehicle_buttons::DOCK);
        }
        fight.drive.step(command, None);
        slot = slot.or(fight.drive.state()?.attached.map(|on| on.slot));
        told.extend(fight.drive.notices());
    }
    let contact = fight.drive.body()?.contact;
    let kept = fight.hull(own)?;
    // The captor goes out of action, and the port lets go.
    let cell = fight.drive.universe.cell_mut(SPACE).ok_or("no cell")?;
    cell.sim_mut().change_craft(captor, |craft| {
        for part in craft
            .systems
            .iter_mut()
            .flat_map(|systems| &mut systems.parts)
        {
            part.integrity = 0;
        }
    });
    fight.wait(0.1);
    let free = fight.drive.body()?.contact;
    check(
        matches!(slot, Some(AttachSlot::Held(_)))
            && matches!(contact, Contact::Docked(by, _) if by == captor)
            && told.contains(&Notice::CannotUse)
            && kept == whole
            && free == Contact::Free,
        format!(
            "the ship of the player was held by {slot:?} and is {contact:?}. The key that docks was refused: {}. It lost {} hull points. When the frigate went out of action it was {free:?}",
            told.contains(&Notice::CannotUse),
            whole - kept
        ),
    )
}

pub fn probes() -> Checks {
    let mut all: Checks = vec![
        ("boarders break into a ship and leave again", boards()),
        ("a frigate pulls a ship to its port", pulls()),
        ("what a tractor beam does not take", refuses()),
        ("a player in a ship that is held", captive()),
        ("a raid that is saved, turned round and replayed", repeats()),
    ];
    all.extend(same_seat::probes());
    all.extend(consent::probes());
    all
}
