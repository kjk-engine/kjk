//! The time of one correction in a session with several active cells, with the
//! code of the client that plays (`kjk net pilot`).

use std::sync::Arc;

use sim::{CellId, EntityState, Level, Portal, RuleBook, Seat, SimId, TickInput, TickRate};

use super::doorways::{Doorways, Room};
use super::rebase::{Job, Live, run};
use super::spots::{Framed, FramesAhead, Joints, Spot};
use crate::codec::{CellRebuilt, ClientRing};
use crate::probes::worked_us;

/// What the client knows when a correction begins.
pub struct Correction<'a> {
    /// The cell with the player's body, and the one behind the doorway.
    pub cells: [(&'a CellRebuilt, &'a Level); 2],
    /// The doorway, if the client may go through it, and the first tick in which
    /// it may.
    pub gate: Option<(Portal, u64)>,
    pub seat: Seat,
    pub own: SimId,
    /// The input of each tick that is repeated.
    pub ticks: &'a [TickInput],
}

/// A correction that was made.
pub struct Corrected {
    /// How long the thread worked on it.
    pub us: f64,
    /// The cell in which the player's body is after the last tick.
    pub cell: Option<CellId>,
    /// How many entities the client stepped in that cell.
    pub entities: usize,
    /// The player's body after the last tick.
    pub own: Option<EntityState>,
}

/// Makes corrections one after the other. As in a client that plays, each uses
/// the worlds of the one before.
#[derive(Default)]
pub struct Corrections {
    last: Option<Live>,
}

impl Corrections {
    /// None when a world cannot be made from the snapshot.
    pub fn make(&mut self, plan: &Correction) -> Option<Corrected> {
        let rate = TickRate::default();
        let rings = plan.cells.map(|(made, _)| {
            let mut ring = ClientRing::new(1, 1);
            ring.keep(made.clone()).ok()?;
            Some((made.frame.id, ring))
        });
        let [Some(here), Some(there)] = rings else {
            return None;
        };
        let rings = [&here, &there].map(|(cell, ring)| (*cell, ring));
        let (mut gates, rests_until) = match &plan.gate {
            Some((gate, from)) => (vec![gate.clone()], *from),
            None => (Vec::new(), 0),
        };
        let rooms = plan.cells.map(|(made, level)| Room {
            spot: Spot::of(&made.frame),
            made: made.clone(),
            level: level.clone(),
            gates: std::mem::take(&mut gates),
            left: None,
        });
        let (base, level) = plan.cells[0];
        let tick = base.state.tick;
        let to = tick + plan.ticks.len() as u64;
        let rules = Arc::new(RuleBook::defaults());
        let own = (tick + 1..)
            .zip(plan.ticks)
            .filter_map(|(tick, input)| Some((tick, *input.get(plan.seat)?, 0)));
        let last = self.last.take();
        let job = Job {
            generation: 0,
            base: Framed {
                spot: Spot::of(&base.frame),
                snapshot: base.snapshot.clone(),
            },
            level: level.clone(),
            doorways: Some(Box::new(Doorways {
                own: Some(plan.own),
                ahead: FramesAhead::of(rate, &rings, &Joints::default()),
                rooms: rooms.into(),
                here: 0,
                rests_until,
                rules: rules.clone(),
                spares: Vec::new(),
            })),
            rules,
            worked: last.as_ref().map(|live| live.world.worked_out()),
            spares: last.map_or(Vec::new(), Live::into_worlds),
            seat: plan.seat,
            own_id: Some(plan.own),
            others: TickInput::default(),
            own: own.collect(),
            to,
            rate,
            predicted_motion_mods: Arc::from([]),
            full_from: to - 1,
            die: false,
        };
        let began = worked_us();
        let done = run(job)?;
        let us = worked_us() - began;
        let (cell, entities) = (done.live.spot().cell, done.snapshots.last()?);
        let own = entities.snapshot.get(plan.own).copied();
        let entities = entities.snapshot.entities.len();
        self.last = Some(done.live);
        Some(Corrected {
            us,
            cell,
            entities,
            own,
        })
    }
}
