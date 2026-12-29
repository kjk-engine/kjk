//! How the impact of a power or of an item reaches the guests' own
//! characters in a multi-PC session.
//!
//! The games' powers and items that work on the whole party, such as Heal,
//! Battle Meditation, Energy Resistance and the squad recovery stim, visit
//! its members in a loop: `GetPartyMemberByIndex` with a counter that goes
//! from 0 to 2, because a KOTOR party has three characters. The guests'
//! characters are not in that party (`View::co_pcs`), and the loop ends
//! before a fourth character could be asked for.
//!
//! So the loop goes round more often. Its members are the party first and
//! the guests' characters after them. When the loop asks for its third
//! member and more are left, its counter is set back by one. The script then
//! counts to the third member again and is given the next character. The
//! script's own code runs once for each character, with its own checks of
//! the distance, the race and the effects already there. Everything outside
//! the loop runs once. Code that the loop defers keeps the character it was
//! deferred for.
//!
//! This is only for a loop. `GetPartyMemberByIndex` with a fixed number
//! gives the party as KOTOR has it, and so does every script that is no
//! impact: the story's scripts and the characters' AI expect exactly that
//! party. In any other session the machine does not report its counters
//! (`Host::counts`), and nothing here runs.

use script_ncs::vm::{Counter, ObjectId};

use super::engine::Engine;

/// The index of the last party member the games' loops ask for.
const LAST_INDEX: i32 = 2;

/// A loop over the party that a run is in.
pub(super) struct Walk {
    counter: Counter,
    /// What the loop's counter is when it asks for its next member.
    index: i32,
    /// Which of the members it was given last.
    at: usize,
    /// The member its `GetPartyMemberByIndex` is about to give.
    pub(super) answer: Option<ObjectId>,
}

impl Engine<'_> {
    /// The guests' characters that this run's loops over the party reach: in
    /// the impact of a power or an item in a multi-PC session those in the
    /// area, and none in any other run.
    pub(super) fn guests_reached(&self) -> Vec<ObjectId> {
        if self.spell.is_none() || !self.view.multi_pc {
            return Vec::new();
        }
        self.view.co_pcs.iter().map(|pc| pc.id).collect()
    }

    /// `GetPartyMemberByIndex` is about to run with the value of a variable.
    /// `counter` names the variable and the call, and `value` is what the
    /// variable holds. The same call with the same variable one higher than
    /// the time before is a loop's next round.
    pub(super) fn walk_party(&mut self, counter: Counter, value: &mut i32) {
        let before = self
            .walk
            .take()
            .filter(|walk| walk.counter == counter && walk.index == *value);
        let first = usize::try_from(*value).ok();
        let Some(at) = before.as_ref().map(|walk| walk.at + 1).or(first) else {
            return;
        };
        let mut members = self.party();
        for guest in self.guests_reached() {
            if !members.contains(&guest) {
                members.push(guest);
            }
        }
        if before.is_some() && *value == LAST_INDEX && at + 1 < members.len() {
            *value -= 1;
        }
        self.walk = Some(Walk {
            counter,
            index: value.wrapping_add(1),
            at,
            answer: Some(members.get(at).copied().unwrap_or(ObjectId::INVALID)),
        });
    }
}
