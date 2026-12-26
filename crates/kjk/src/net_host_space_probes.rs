//! Checks of the universe that `kjk net host-space` hosts. The level is the stage's own one
//! without the parts that come from a game.

use std::sync::Arc;

use kjk_game::{installs, space_arena};
use sim::action::{Action, Goal, TravelOrder};
use sim::combat::Sheet;
use sim::motion::AnimTable;
use sim::notice::Notice;
use sim::probe::{Checks, check};
use sim::{
    CellId, CellKind, InternId, Level, Origin, RuleBook, Seat, SimId, StepReason, TickInput,
    TravelStep, Universe,
};
use universe_host::host::Cells as _;

use crate::net_host_space_verb::{PAD, PadCells, begin};

const PILOT: Seat = Seat(0);
const COURIER: &str = "kjk.vehicles:vehicle/courier";

struct Stage {
    universe: Universe,
    ship: SimId,
    tick: u64,
    told: Vec<TravelStep>,
}

impl Stage {
    fn new() -> Result<Self, String> {
        let (vehicles, stars) =
            installs::content_with(crate::engine(), space_arena::OWNER, &space_arena::site())?;
        let (solids, anims) = (space_arena::collision(), AnimTable::stand_in());
        let level = Level::new(space_arena::NAME, Arc::new(solids), Arc::new(anims))
            .with_stage_plugins(Vec::new())
            .with_nav(Arc::new(space_arena::nav()))
            .with_vehicles(vehicles)
            .with_universe(stars)
            .with_kind(CellKind::Space)
            .with_crafts(space_arena::crafts());
        let sheet = Sheet::dev_jedi();
        let rules = Arc::new(RuleBook::defaults());
        let mut universe = begin((level, sheet), rules, 2, false)?;
        let mut cells = PadCells { sheet };
        for seat in [PILOT, Seat(1)] {
            let new = cells.new_character(seat, &[PAD].into());
            let new = new.ok_or("the pad does not run")?;
            universe.add_character(seat, &new)?;
        }
        let courier = InternId::of(COURIER);
        let pad = universe.cell_mut(PAD).ok_or("there is no pad")?;
        let crafts = &pad.snapshot().crafts;
        let ship = crafts
            .iter()
            .find(|(_, craft)| craft.body.is_some_and(|body| body.class == courier));
        let ship = ship.ok_or("there is no courier")?.0;
        Ok(Self {
            universe,
            ship,
            tick: 0,
            told: Vec::new(),
        })
    }

    /// A tick with what the pilot does. The answer is what the pilot is told.
    fn step(&mut self, action: Option<Action>) -> Vec<Notice> {
        self.tick += 1;
        let mut input = TickInput::default();
        if let Some(action) = action {
            input.act(PILOT, action);
        }
        let _ = (self.universe).step(self.tick, &input, 8, StepReason::Authority);
        let travels = self.universe.last_travels().iter();
        self.told.extend(
            travels
                .filter(|event| event.ship == self.ship)
                .map(|event| event.what),
        );
        let cells = self.universe.active_cell_ids();
        let mut told = Vec::new();
        for cell in cells {
            let notices = self.universe.cell_mut(cell).map(|cell| cell.take_notices());
            told.extend(notices.into_iter().flatten().map(|(_, notice)| notice));
        }
        told
    }

    fn goes(&mut self, goal: Goal) -> Result<(), String> {
        let cell = self.universe.seat_cell(PILOT).ok_or("no pilot")?;
        let action = Box::new(Action::OrderTravel(TravelOrder::Go(goal)));
        let told = self.step(Some(Action::InCell { cell, action }));
        let refusal = (told.iter()).find(|told| matches!(told, Notice::CannotTravel(_)));
        refusal.map_or(Ok(()), |why| Err(format!("{goal:?}: {why:?}")))
    }

    fn until(&mut self, wanted: TravelStep, seconds: u32) -> Result<(), String> {
        for _ in 0..seconds * 125 {
            if self.told.contains(&wanted) {
                return Ok(());
            }
            self.step(None);
        }
        Err(format!("no {wanted:?} in {seconds} s: {:?}", self.told))
    }

    fn place(&mut self) -> Result<(CellId, [f64; 3]), String> {
        let cell = self.universe.entity_cell(self.ship).ok_or("no ship")?;
        let craft = self.universe.craft(self.ship).ok_or("no ship")?;
        Ok((cell, craft.body.ok_or("no ship")?.body.pos.metres()))
    }
}

/// A player gets into the courier beside the pad, takes off, and lands on the field. The
/// other player stays on the pad.
fn there_and_back() -> Result<String, String> {
    let mut stage = Stage::new()?;
    for _ in 0..125 {
        stage.step(None);
    }
    let vehicle = stage.ship;
    stage.step(Some(Action::EnterSeat { vehicle, seat: 0 }));
    let craft = stage.universe.craft(vehicle).ok_or("no ship")?;
    if craft
        .seats
        .is_none_or(|seats| seats.0[0].occupant.is_none())
    {
        return Err("nobody sits at the helm".to_string());
    }
    let (_, parked) = stage.place()?;
    stage.goes(Goal::Launch)?;
    let site = InternId::of(space_arena::SITE);
    let of = space_arena::beside();
    stage.until(TravelStep::Launched(site), 20)?;
    stage.until(TravelStep::Risen(of), 20)?;
    let (home, _) = stage.place()?;
    let space = stage
        .universe
        .place_in_space(home)
        .map(|(origin, _)| origin);
    stage.goes(Goal::Land(site))?;
    stage.until(TravelStep::Landed(site), 30)?;
    for _ in 0..125 {
        stage.step(None);
    }
    let (back, at) = stage.place()?;
    let [x, y] = space_arena::LANDINGS[0].map(f64::from);
    let off_m = (at[0] - x).hypot(at[1] - y);
    let stayed = stage.universe.seat_cell(Seat(1)) == Some(PAD);
    let came = stage.universe.seat_cell(PILOT) == Some(PAD);
    check(
        parked[0].abs() < 0.1
            && home != PAD
            && space == Some(Origin::At(of))
            && back == PAD
            && off_m < 0.5
            && (0.5..6.0).contains(&at[2])
            && stayed
            && came,
        format!(
            "the courier stood at {parked:.2?}, came out in {home:?} at {space:?}, and stands at {at:.2?} in {back:?}, {off_m:.2} m beside its place. The pilot is back {came}, and the other player stayed {stayed}"
        ),
    )
}

/// Every landing place is on the field, and a character can walk there from the pad.
fn places() -> Result<String, String> {
    let nav = space_arena::nav();
    let mut wrong = Vec::new();
    for [x, y] in space_arena::LANDINGS {
        if nav
            .route(space_arena::SPAWN, [x, y, 0.0], false, &|_| true)
            .is_none()
        {
            wrong.push([x, y]);
        }
    }
    check(
        wrong.is_empty(),
        format!("landing places without a way from the pad: {wrong:?}"),
    )
}

pub fn probes() -> Checks {
    vec![
        (
            "a ship leaves the space stage and lands on it",
            there_and_back(),
        ),
        ("the landing places of the space stage", places()),
    ]
}
