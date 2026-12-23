//! The character that a joining player brings along (`kjk join --made`).
//!
//! The host makes the character (`Action::MakeCharacter`), by the rules of a
//! new game. It does not answer. The guest sees in the host's snapshots whether
//! its seat has become that character, and asks again until then.

use std::time::{Duration, Instant};

use sim::action::Action;
use sim::creation::Creation;
use sim::{Seat, Snapshot, persona};

/// How long the guest waits before it asks again. The host makes no character
/// during a fight, so the first request can come to nothing.
const AGAIN: Duration = Duration::from_secs(3);
/// How often the guest asks at most: for one minute.
const TRIES: u8 = 20;

/// What the player reads when the host does not make the character.
pub const REFUSED: &str = "The host's game did not take your character. You keep the character that the host gave you. This happens when guests play companions in the host's game, or when you already made a character there.";

/// A character that the host has not made yet.
pub struct Brought {
    creation: Creation,
    asked: Option<Instant>,
    tries: u8,
}

/// What the guest does about its character now.
#[derive(Debug, PartialEq, Eq)]
pub enum Turn {
    Ask(Action),
    Wait,
    /// The guest's seat has become the character.
    Made,
    Refused,
}

impl Brought {
    pub fn new(creation: Creation) -> Brought {
        Brought {
            creation,
            asked: None,
            tries: 0,
        }
    }

    /// The next step, by the newest snapshot of the host's world.
    pub fn turn(&mut self, world: &Snapshot, seat: Seat, now: Instant) -> Turn {
        let is_made = persona::of(&world.personas, seat) == Some(&self.creation.guest(seat));
        match self.asked {
            Some(_) if is_made => Turn::Made,
            Some(at) if now.duration_since(at) < AGAIN => Turn::Wait,
            _ if self.tries == TRIES => Turn::Refused,
            _ => {
                self.asked = Some(now);
                self.tries += 1;
                Turn::Ask(Action::MakeCharacter(Box::new(self.creation.clone())))
            }
        }
    }
}
