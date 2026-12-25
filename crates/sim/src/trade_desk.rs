//! Trades of mods that a project approves itself, for example with a database.
//!
//! The simulation keeps such a trade and what belongs to it until the answer comes
//! (`SessionRules::approval_ms`). It never asks anybody, because a recording has to give the same
//! game without the database. The host asks between two ticks, and brings each answer into the
//! next tick as `Action::AnswerTrade`, which recordings keep.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, OnceLock};

use sim_core::campaign::{Approval, TradeApprover};

use crate::action::Action;
use crate::script::mods::HeldTrade;

static APPROVER: OnceLock<Arc<dyn TradeApprover>> = OnceLock::new();

/// Sets who approves the trades of mods in this program. A project calls it at the start. Calls
/// after the first have no effect.
pub fn set_trade_approver(approver: Arc<dyn TradeApprover>) {
    let _ = APPROVER.set(approver);
}

/// Asks the project's approver about the trades of one game.
pub struct TradeDesk {
    approver: Arc<dyn TradeApprover>,
    /// The trades that the approver knows and that still wait.
    asked: BTreeSet<u64>,
}

impl TradeDesk {
    /// The desk of the program's approver (`set_trade_approver`), if there is one. Without one
    /// a trade that needs an approval is refused when its time is over.
    pub fn of_project() -> Option<Self> {
        APPROVER.get().cloned().map(Self::new)
    }

    pub fn new(approver: Arc<dyn TradeApprover>) -> Self {
        Self {
            approver,
            asked: BTreeSet::new(),
        }
    }

    /// Asks about the trades that came since the last call, and gives back the answers for the
    /// next tick. `held` are the trades that wait after this tick.
    pub fn look(&mut self, held: &BTreeMap<u64, HeldTrade>) -> Vec<Action> {
        let mut answers = Vec::new();
        for (number, held) in held {
            if self.asked.insert(*number) {
                answers.push((*number, self.approver.ask(*number, &held.trade)));
            }
        }
        // A trade whose time was over needs no answer any more.
        self.asked.retain(|number| held.contains_key(number));
        answers.extend(self.approver.answers());
        answers
            .into_iter()
            .filter(|(number, _)| self.asked.contains(number))
            .filter_map(|(number, approval)| {
                let refusal = match approval {
                    Approval::Later => return None,
                    Approval::Yes => None,
                    Approval::No(why) => Some(why),
                };
                Some(Action::AnswerTrade { number, refusal })
            })
            .collect()
    }
}
