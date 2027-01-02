//! What the checks in `vehicle_probes::locks` and in other crates begin with.

use crate::Drive;
use sim::Command;
use sim::action::Action;
use sim::notice::Notice;

impl Drive {
    /// Tries the seat `nth`. The answer is the seat in which the player sits right after that
    /// tick, and what the player heard.
    pub fn tries(&mut self, nth: u8) -> Result<(Option<u8>, Vec<Notice>), String> {
        self.notices();
        let (vehicle, seat) = (self.craft, nth);
        let enter = Action::EnterSeat { vehicle, seat };
        self.step(Command::default(), Some(enter));
        let sits = self.seat()?;
        let heard = self.notices();
        self.finishes();
        Ok((sits, heard))
    }
}
