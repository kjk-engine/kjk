//! What the checks in `vehicle_probes::crew_orders` and in other crates begin with.

use crate::Drive;
use crate::TICKS_A_SECOND;
use crate::docks::GAP_M;
use crate::docks::Voyage;
use crate::guns::Fight;
use crate::scripts::level;
use crate::scripts::walker;
use crate::squads::ally;
use crate::squads::member;
use crate::vehicles;
use collision::BoxWorld;
use sim::Command;
use sim::action::{Action, CraftOrder};
use sim::notice::Notice;
use sim_core::{InternId, SimId};

/// One player and one companion, who is the creature `probe_walker` of the level.
pub const JOINS: &str = r#"
    object oWalker = GetObjectByTag("probe_walker");
    AddAvailableNPCByObject(0, oWalker);
    AddPartyMember(0, oWalker);
    Thing("walker", oWalker);
"#;

/// The party gets 10,000 credits. The companion is a member of it by then.
pub const RICH: &str = r#"    GiveGoldToCreature(GetObjectByTag("probe_walker"), 10000);"#;

impl Drive {
    /// What the player hears after the order.
    pub fn tells(&mut self, order: CraftOrder) -> Vec<Notice> {
        self.notices();
        self.step(Command::default(), Some(Action::OrderCraft(order)));
        self.notices()
    }

    /// Who sits in each seat of the vehicle.
    pub fn in_seats(&mut self) -> Result<Vec<Option<SimId>>, String> {
        let seats = self.state()?.seats.ok_or("no seats")?;
        Ok(seats.0.iter().map(|seat| seat.occupant).collect())
    }

    /// Runs until the companion sits in the seat `nth`, for 15 seconds at most. Returns how many
    /// seconds that took.
    pub fn waits_for(&mut self, who: SimId, nth: usize) -> Result<f32, String> {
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

pub fn crew(who: SimId, seat: Option<&str>) -> CraftOrder {
    let seat = seat.map(InternId::of);
    CraftOrder::Crew { who, seat }
}

/// A player in a courier close to a station with a workshop, and the companion who sits beside
/// the player.
pub fn two_in_a_courier() -> Result<(Voyage, SimId), String> {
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
