//! Checks of who aboard of a ship agrees to a duel, and who can give it up.
//!
//! The owner sits at the controls of a courier, so that player is in the cell in which the ship
//! flies. The mate stands in the room of the ship, which is another cell. Both decide for the ship.
//! The two boarders in their pod decide for the pod.

use std::sync::Arc;

use sim::action::Action;
use sim::probe::{Checks, check};
use sim::{Seat, TickInput};

use super::{BOARDER, MATE, MATE_AT, OWNER, RAIDER, Raid};
use crate::landing::Asks;
use crate::news::Heard;

/// A player accepts the duel that waits for the player's answer.
const ACCEPTS: Action = Action::AnswerAgreement {
    number: None,
    accept: true,
};

/// The duel between the ship and the pod.
struct Quarrel {
    raid: Raid,
    asks: Asks,
}

impl Quarrel {
    fn new() -> Result<Self, String> {
        let asks = Asks::default();
        let mut raid = Raid::with_mods(MATE_AT, Some(Arc::new(asks.clone())))?;
        raid.drive.universe.keep_mod_events(true);
        Ok(Self { raid, asks })
    }

    /// What the mods hear about the duel after `actions`. It is empty when nothing changed.
    fn hears(&mut self, actions: &[(Seat, Action)]) -> Vec<String> {
        let mut input = TickInput::default();
        for (seat, action) in actions {
            input.act(*seat, action.clone());
        }
        self.raid.tick(&input);
        self.raid.run(TickInput::default(), 0.1);
        let heard = Heard::from(&mut self.raid.drive.universe);
        let names = ["reason", "loser"];
        let told = heard.list(&["relation.agreement."], &names).into_iter();
        told.map(|told| told.replace("relation.agreement.", ""))
            .collect()
    }

    /// The mod starts the duel with the number `number`, and `who` accept it.
    fn agree(&mut self, number: u32, who: &[Seat]) -> Vec<String> {
        self.asks.starts(number, [self.raid.ship, self.raid.pod]);
        let mut told = self.hears(&[]);
        let answers: Vec<_> = who.iter().map(|seat| (*seat, ACCEPTS)).collect();
        told.extend(self.hears(&answers));
        told
    }
}

/// The duel waits until the mate in the room of the ship has accepted it too.
fn asked_in_the_room() -> Result<String, String> {
    let mut quarrel = Quarrel::new()?;
    let without = quarrel.agree(1, &[RAIDER, BOARDER, OWNER]);
    let with = quarrel.hears(&[(MATE, ACCEPTS)]);
    let is_asked = without.len() == 1 && without[0].starts_with("asked");
    check(
        is_asked && with.len() == 1 && with[0].starts_with("started"),
        format!(
            "the mods heard {without:?} after three of the four players accepted, and {with:?} after the mate in the room did"
        ),
    )
}

/// The ship loses the duel when both players aboard gave up, in either order.
fn gives_up_in_the_room() -> Result<String, String> {
    let mut quarrel = Quarrel::new()?;
    let mut said = Vec::new();
    let mut is_right = true;
    for (number, order) in [(1, [MATE, OWNER]), (2, [OWNER, MATE])] {
        let begun = quarrel.agree(number, &[RAIDER, BOARDER, OWNER, MATE]);
        let [first, second] = order.map(|seat| quarrel.hears(&[(seat, Action::GiveUp)]));
        is_right &= begun.last().is_some_and(|told| told.starts_with("started"))
            && first.is_empty()
            && second.len() == 1
            && second[0].starts_with("ended")
            && second[0].contains("surrender")
            && second[0].contains("side_a");
        said.push(format!(
            "seat {} gave up first: {first:?}, then seat {}: {second:?}",
            order[0].0, order[1].0
        ));
    }
    check(is_right, said.join(". "))
}

pub(super) fn probes() -> Checks {
    vec![
        (
            "a player in the room of a ship is asked before a duel",
            asked_in_the_room(),
        ),
        (
            "a player in the room of a ship gives up a duel",
            gives_up_in_the_room(),
        ),
    ]
}
