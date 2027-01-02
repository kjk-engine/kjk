//! What the checks in `vehicle_probes::landing` and in other crates begin with.

use crate::COURIER;
use crate::TICKS_A_SECOND;
use crate::ahead;
use crate::docks::level_of;
use crate::ground;
use crate::travel::DANTOOINE;
use crate::travel::DANTOOINE_KM;
use crate::travel::FIELD;
use crate::travel::Trip;
use crate::travel::id;
use crate::travel::level_for;
use sim::action::Goal;
use sim::{Command, Level, LevelCraft, RecordedCellLifecycle, TravelStep, Universe, WorldConfig};
use sim_core::universe::CellFrame;
use sim_core::{CellId, InternId};
use sim_world::travel::Travel;
use std::sync::Arc;
use vehicle_api::apart;

/// The field, and an area where no ship can land.
pub const SITES: &str = r#"
schema = 1

[[records]]
record = "kjk.space:body/dantooine"
[records.fields]
sites = ["probe.lane:site/field", "probe.lane:site/cave"]

[[records]]
record = "probe.lane:site/field"
[records.fields]
module = "field"
least_ms = 1500
landings = [
    { at = [-60.0, -60.0, 0.0], facing_deg = 0.0 },
    { at = [-60.0, 60.0, 0.0], facing_deg = 90.0 },
]

[[records]]
record = "probe.lane:site/cave"
[records.fields]
module = "cave"
"#;

pub const SITE: &str = "probe.lane:site/field";

/// Where the origin of the field is in the universe, in millimetres.
pub const FIELD_ORIGIN: [i64; 3] = [3_000_000, 0, 0];

/// The level of the field, with the vehicles and the star systems of `space`.
pub fn field(space: &Level) -> Level {
    let parked = LevelCraft {
        vehicle: InternId::of(COURIER),
        at: [-60.0, -60.0, 3.0],
        yaw_deg: 0.0,
        pilot: None,
        is_wreck: false,
    };
    level_of("field", ground(), space.vehicles())
        .with_universe(Arc::clone(space.universe()))
        .with_crafts(vec![parked])
}

impl Trip {
    /// The host loads the field.
    pub fn open_field(&mut self) -> Result<(), String> {
        let mut frame = CellFrame::root(FIELD);
        frame.origin_mm = FIELD_ORIGIN;
        let level = level_for(FIELD, &self.drive.level);
        let digest = level.id().digest;
        let config = WorldConfig::one_seat();
        (self.drive.universe).activate_cell(FIELD, frame, level, config)?;
        let cell = FIELD;
        self.lifecycle.push(RecordedCellLifecycle::ActivateCell {
            cell,
            frame,
            digest,
        });
        Ok(())
    }

    /// Where the ship is in its cell, in metres, and how fast it is.
    pub fn place(&mut self) -> Result<([f64; 3], f32), String> {
        let craft = self.drive.universe.craft(self.ship).ok_or("no ship")?;
        let body = craft.body.ok_or("no ship")?.body;
        let speed = body.vel.iter().map(|part| part * part).sum::<f32>().sqrt();
        Ok((body.pos.metres(), speed))
    }

    pub fn cell(&mut self) -> Result<CellId, String> {
        self.drive
            .universe
            .entity_cell(self.ship)
            .ok_or("no ship".into())
    }

    /// The ship lands on the field from space. The host loads the field only when the ship
    /// has waited above it for a while.
    pub fn lands(
        &mut self,
        between: impl Fn(&mut Self) -> Result<(), String>,
    ) -> Result<Landing, String> {
        let site = id(SITE);
        self.goes(Goal::Land(site))?;
        let is_wanted = self.drive.universe.wanted_sites() == [site];
        self.fly(ahead(0.3), 1.0)?;
        between(self)?;
        self.until_told(10.0, TravelStep::Descending(site))?;
        self.fly(Command::default(), 3.0)?;
        between(self)?;
        let waits = matches!(self.travel()?, Some(Travel::Descent(_)))
            && self.drive.universe.wanted_sites() == [site];
        self.open_field()?;
        self.until_told(5.0, TravelStep::Landed(site))?;
        self.fly(Command::default(), 2.0)?;
        between(self)?;
        let (at, speed) = self.place()?;
        Ok(Landing {
            waits: is_wanted && waits,
            cell: self.cell()?,
            at,
            speed,
        })
    }

    /// The ship flies a little and then takes off into space. The answer is how far it flew
    /// in the area, in metres.
    pub fn takes_off(
        &mut self,
        between: impl Fn(&mut Self) -> Result<(), String>,
    ) -> Result<f64, String> {
        let (from, _) = self.place()?;
        self.fly(ahead(1.0), 2.0)?;
        let (to, _) = self.place()?;
        self.fly(ahead(-1.0), 1.0)?;
        self.goes(Goal::Launch)?;
        self.fly(Command::default(), 2.0)?;
        between(self)?;
        let site = id(SITE);
        self.until_told(10.0, TravelStep::Launched(site))?;
        self.fly(Command::default(), 0.8)?;
        between(self)?;
        self.until_told(10.0, TravelStep::Risen(id(DANTOOINE)))?;
        self.fly(Command::default(), 1.0)?;
        let way = [to[0] - from[0], to[1] - from[1]];
        Ok((way[0] * way[0] + way[1] * way[1]).sqrt())
    }

    /// How high the ship is above Dantooine, in kilometres, and how many degrees its nose is
    /// beside the way that leads away from the planet.
    pub fn above_planet(&mut self) -> Result<(f64, f32), String> {
        let high_km = self.above(DANTOOINE, DANTOOINE_KM)?;
        let away = self.seen_from(DANTOOINE)?.map(|part| part as f32);
        Ok((high_km, apart(self.nose()?, away)))
    }
}

/// A universe that began in the area `field`, after the ship of the player took off from there. The
/// answer also has the cell in space in which the ship is.
pub fn in_space() -> Result<(Universe, CellId), String> {
    let mut trip = Trip::in_area("field")?;
    trip.takes_off(|_| Ok(()))?;
    let home = trip.cell()?;
    Ok((trip.drive.universe, home))
}

/// The ship of the player lands on the field, takes off again and flies to another star system.
/// Pirates pull it out of its jump on the way. `look` sees the universe once in each second.
pub fn on_a_journey(mut look: impl FnMut(&mut Universe) + 'static) -> Result<(), String> {
    let mut trip = Trip::new(true)?;
    let mut ticks = 0;
    trip.after = Some(Box::new(move |universe, _| {
        ticks += 1;
        if ticks % TICKS_A_SECOND == 0 {
            look(universe);
        }
        Ok(())
    }));
    trip.lands(|_| Ok(()))?;
    trip.takes_off(|_| Ok(()))?;
    trip.flies_to_tatooine()
}

pub struct Landing {
    /// Whether the ship waited for the area, and the host knew about it.
    pub waits: bool,
    pub cell: CellId,
    pub at: [f64; 3],
    pub speed: f32,
}
