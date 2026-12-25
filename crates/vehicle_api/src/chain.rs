//! How several mods take part in one decision of the engine.
//!
//! The engine decides some things for all crafts and all star systems, such as what sensors
//! find or how fast ships cruise. The crate that plugs into the engine decides first. After it
//! comes the one mod that replaces the decision, then the mods that decide only about what they
//! claim, and at last the mods that modify the result. Mods of the same way come in the order in
//! which they were loaded. Each of them gets the result of those before it. When a mod gives no
//! answer, that result stays.

use std::collections::BTreeSet;
use std::fmt;
use std::sync::Arc;

use sim_core::InternId;
use sim_world::engine::EngineError;

/// How a mod takes part in a decision.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Way {
    /// It decides in the place of the engine. Only one mod can do this.
    Replace,
    /// It decides only about the records that it lists.
    Claim(BTreeSet<InternId>),
    /// It changes what was decided before it.
    Modify,
}

impl Way {
    fn rank(&self) -> u8 {
        match self {
            Self::Replace => 0,
            Self::Claim(_) => 1,
            Self::Modify => 2,
        }
    }
}

/// What a mod or a crate has for a decision.
pub struct Provided<T: ?Sized> {
    /// The id of the mod or the crate.
    pub by: String,
    /// The number of the mod in the profile. A crate that is built into the engine has none.
    pub mod_index: Option<u32>,
    pub way: Way,
    pub does: Arc<T>,
}

impl<T: ?Sized> Clone for Provided<T> {
    fn clone(&self) -> Self {
        Self {
            by: self.by.clone(),
            mod_index: self.mod_index,
            way: self.way.clone(),
            does: Arc::clone(&self.does),
        }
    }
}

/// The mods that take part in one decision, in the order in which they are asked.
pub struct Chain<T: ?Sized>(Vec<Provided<T>>);

impl<T: ?Sized> Default for Chain<T> {
    fn default() -> Self {
        Self(Vec::new())
    }
}

impl<T: ?Sized> Clone for Chain<T> {
    fn clone(&self) -> Self {
        Self(self.0.clone())
    }
}

impl<T: ?Sized> fmt::Debug for Chain<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_list()
            .entries(self.0.iter().map(|one| &one.by))
            .finish()
    }
}

impl<T: ?Sized> Chain<T> {
    /// Adds a mod. `what` names the decision in errors, such as `the sensors`. Two mods cannot
    /// replace the same decision, and they cannot claim the same record.
    pub fn add(&mut self, what: &str, next: Provided<T>) -> Result<(), EngineError> {
        for other in &self.0 {
            let both = match (&other.way, &next.way) {
                (Way::Replace, Way::Replace) => format!("replace {what}"),
                (Way::Claim(a), Way::Claim(b)) if !a.is_disjoint(b) => {
                    format!("claim the same records for {what}")
                }
                _ => continue,
            };
            return Err(EngineError::Both {
                mods: [other.by.clone(), next.by],
                what: both,
            });
        }
        let at = (self.0).partition_point(|other| other.way.rank() <= next.way.rank());
        self.0.insert(at, next);
        Ok(())
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// How many of `most` rows each of the mods can be asked about, so that all of them together
    /// are not asked about more.
    pub fn share_of(&self, most: usize) -> usize {
        most / self.0.len().max(1)
    }

    pub fn iter(&self) -> impl Iterator<Item = &Provided<T>> {
        self.0.iter()
    }

    /// Asks one mod after the other. `answers` has the result so far for each of `rows`.
    /// `concerns` says whether a row is about one of the records that a mod claims. `ask`
    /// changes the answers of the rows that it gets.
    pub fn each<R: Copy, A: Clone>(
        &self,
        (rows, answers): (&[R], &mut [A]),
        concerns: impl Fn(&R, &BTreeSet<InternId>) -> bool,
        mut ask: impl FnMut(&Provided<T>, &[R], &mut [A]),
    ) {
        for one in &self.0 {
            let Way::Claim(claimed) = &one.way else {
                ask(one, rows, answers);
                continue;
            };
            let places: Vec<usize> = (rows.iter().zip(0..))
                .filter(|(row, _)| concerns(row, claimed))
                .map(|(_, at)| at)
                .collect();
            if places.is_empty() {
                continue;
            }
            let asked: Vec<R> = places.iter().map(|at| rows[*at]).collect();
            let mut own: Vec<A> = places.iter().map(|at| answers[*at].clone()).collect();
            ask(one, &asked, &mut own);
            for (at, answer) in places.into_iter().zip(own) {
                answers[at] = answer;
            }
        }
    }
}
