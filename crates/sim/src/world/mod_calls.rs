//! The calls of functions of mods at the end of a tick, for crafts and for characters. The calls
//! share the fuel of the tick, and the changes of a call that failed are undone.

use std::collections::BTreeMap;

use sim_core::campaign::Campaign;
use sim_core::cold_cx::{ColdCx, Moment};
use sim_core::craft::{CraftTally, ModHook};

use super::mod_campaign::{CampaignBackend, Stores};
use crate::hooks::ModNoticeSink;
use crate::input::Seat;
use crate::kv::WorldColdBackend;

/// What the calls of a tick share.
pub(super) struct Calls<'a> {
    pub campaign: &'a dyn Campaign,
    pub stores: &'a mut Stores,
    pub tallies: &'a mut BTreeMap<u32, CraftTally>,
    pub sink: &'a mut ModNoticeSink,
    pub moment: Moment,
    pub seats: u8,
    /// The fuel that the calls used, and the most that all calls of the tick can use.
    pub fuel: u64,
    pub most_fuel: u64,
}

impl Calls<'_> {
    /// Gives `rows` to the function `of`, at most `most` of them in a call. `work` calls it.
    /// Returns the rows of each call with the answer, which is none when the call failed. Rows
    /// for which the fuel of the tick does not last wait for their next turn.
    pub fn each<'r, T: ?Sized, R, A>(
        &mut self,
        of: &ModHook<T>,
        (rows, most): (&'r [R], usize),
        work: impl Fn(&T, &[R], &mut ColdCx<'_>) -> Result<A, String>,
    ) -> Vec<(&'r [R], Option<A>)> {
        let tally = self.tallies.entry(of.mod_index).or_default();
        let mut answers = Vec::new();
        for rows in rows.chunks(most) {
            if self.fuel >= self.most_fuel {
                tally.missed += rows.len() as u64;
                continue;
            }
            let mut sent = Vec::new();
            let mut backend = CampaignBackend {
                inner: WorldColdBackend {
                    kv: &mut self.stores.kv,
                    components: &mut self.stores.components,
                    events: &mut self.stores.events,
                    notices: &mut sent,
                },
                campaign: Some(self.campaign),
                requests: &mut self.stores.requests,
                is_paused: false,
                elsewhere: None,
            };
            let mut cx =
                ColdCx::new(&of.mod_id, of.mod_index, 0, false, &mut backend).at(self.moment);
            let done = work(&of.hook, rows, &mut cx);
            self.fuel += cx.fuel_used();
            match done {
                Ok(answer) => {
                    cx.commit();
                    answers.push((rows, Some(answer)));
                }
                Err(why) => {
                    cx.rollback();
                    tally.fault(why);
                    answers.push((rows, None));
                    continue;
                }
            }
            let index = u16::try_from(of.mod_index).unwrap_or(u16::MAX);
            for sent in sent {
                let seat = sent.seat.map(Seat);
                (self.sink).push(seat, index, sent.tag, sent.payload, self.seats);
            }
        }
        answers
    }

    /// Notes that something went wrong with an answer of the mod `of`.
    pub fn fault<T: ?Sized>(&mut self, of: &ModHook<T>, why: String) {
        self.tallies.entry(of.mod_index).or_default().fault(why);
    }
}
