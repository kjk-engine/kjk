//! What the checks in `vehicle_probes::getting_in` and in other crates begin with.

use crate::Drive;
use crate::TICK_MS;
use sim::Command;
use sim_world::craft::SeatState;

impl Drive {
    /// The seat `nth` of the vehicle.
    pub fn state_of(&mut self, nth: usize) -> Result<SeatState, String> {
        let seats = self.state()?.seats.ok_or("the vehicle has no seats")?;
        seats
            .0
            .get(nth)
            .copied()
            .ok_or("there is no such seat".into())
    }

    /// Lets the time go by that somebody still needs to get in or out. It is over after three
    /// seconds at most.
    pub fn finishes(&mut self) {
        for _ in 0..3_000 / TICK_MS {
            let seats = self.state().ok().and_then(|state| state.seats);
            if !seats.is_some_and(|seats| seats.0.iter().any(SeatState::is_busy)) {
                break;
            }
            self.step(Command::default(), None);
        }
    }
}
