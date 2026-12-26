//! The hooks that think for AI pilots, AI gunners and missiles (`mod_abi::pilots`).

use mod_abi::pilots::{
    ChoiceRow, ChoicesCtx, GuideRow, GuideWay, GuidesCtx, GunnerRow, GunnersCtx,
    MOST_CHOICES_OF_CALL, MOST_GUNNERS_OF_CALL, MOST_MISSILES_OF_CALL, MOST_PLANS_OF_CALL,
    PLAN_FUEL, PURE_FUEL, Plan, PlanRow, PlansCtx, PreyRow, choice,
};
use mod_abi::wasm::{IO_BYTES, output_offset};
use sim_core::cold_cx::ColdCx;
use sim_core::craft::PlanHook;

use crate::adapters::GuestHandle;
use crate::flat::{Put, Take};
use crate::validate::hook;
use crate::vehicle::GuestPool;

// A full call of each function fits into the I/O buffer.
const _: () = {
    const fn bytes(head: usize, row: usize, answer: usize, most: usize) -> usize {
        output_offset(head + row * most) + answer * most
    }
    let of = size_of::<PlansCtx>();
    assert!(
        bytes(
            of,
            size_of::<PlanRow>(),
            size_of::<Plan>(),
            MOST_PLANS_OF_CALL
        ) <= IO_BYTES
    );
    let of = size_of::<ChoicesCtx>();
    assert!(bytes(of, size_of::<ChoiceRow>(), 4, MOST_CHOICES_OF_CALL) <= IO_BYTES);
    let (of, row, way) = (
        size_of::<GuidesCtx>(),
        size_of::<GuideRow>(),
        size_of::<GuideWay>(),
    );
    assert!(bytes(of, row, way, MOST_MISSILES_OF_CALL) <= IO_BYTES);
};

/// The answers in the output of a call.
pub(crate) fn answers<A: Take>(output: &[u8]) -> Vec<A> {
    // `as_chunks` cannot take the size of a type parameter.
    #[allow(clippy::chunks_exact_to_as_chunks)]
    let rows = output.chunks_exact(size_of::<A>());
    rows.map(A::take).collect()
}

impl GuestPool {
    /// Calls the function `hook` with `input`, `fuel` and room for `out_len` bytes of output,
    /// which `read` reads. `None` when the call fails or `read` refuses the output. The fault is
    /// reported then.
    pub(crate) fn call<R>(
        &self,
        (hook, fuel): (usize, u64),
        input: &impl Put,
        out_len: usize,
        read: impl FnOnce(&[u8]) -> Result<R, String>,
    ) -> Option<R> {
        self.with(|handle| {
            let result = handle.with(|guest| {
                guest.call_around(
                    hook,
                    (fuel, None),
                    input.size(),
                    out_len,
                    |into, _| input.put(into),
                    read,
                )
            });
            result.map_err(|fault| handle.report(fault)).ok()
        })
        .flatten()
    }

    /// Calls the function `hook`, which gives `count` answers for `input`. `wrong` says what is
    /// wrong about an answer. `None` when the call fails or an answer is wrong.
    pub(crate) fn ask<A: Take>(
        &self,
        hook: usize,
        input: &impl Put,
        count: usize,
        wrong: impl Fn(&A) -> Option<String>,
    ) -> Option<Vec<A>> {
        self.call((hook, PURE_FUEL), input, count * size_of::<A>(), |output| {
            let answers = answers(output);
            answers.iter().find_map(&wrong).map_or(Ok(answers), Err)
        })
    }

    /// Asks `kjk_pilot_decide` about all of `rows`, with several calls when they are many. An
    /// answer is one of `mod_abi::pilots::choice`. There is none for the rows of a call that
    /// failed.
    pub fn choices(&self, rows: &[ChoiceRow]) -> Vec<Option<u32>> {
        let mut out = Vec::with_capacity(rows.len());
        for rows in rows.chunks(MOST_CHOICES_OF_CALL) {
            let head = ChoicesCtx {
                rows: rows.len() as u32,
                reserved: 0,
            };
            let wrong = |answer: &u32| {
                (*answer > choice::BY_RECORD)
                    .then(|| format!("`kjk_pilot_decide` answered {answer}, which is no choice"))
            };
            let answers = self.ask(hook::PILOT_DECIDE, &(head, rows), rows.len(), wrong);
            out.extend(each(answers, rows.len()));
        }
        out
    }

    /// Asks `kjk_turret_choose` for the targets of all of `gunners`, each with the enemies that
    /// it can hit. As many as fit share a call. An answer is the number of a vehicle or
    /// `mod_abi::NO_ID`. There is none for the gunners of a call that failed. The places of the
    /// enemies in the rows are filled in here.
    pub fn gunners(&self, gunners: &[(GunnerRow, Vec<PreyRow>)]) -> Vec<Option<u32>> {
        let fits = |rows: usize, prey: usize| {
            let input = size_of::<GunnersCtx>()
                + rows * size_of::<GunnerRow>()
                + prey * size_of::<PreyRow>();
            rows <= MOST_GUNNERS_OF_CALL && output_offset(input) + rows * 4 <= IO_BYTES
        };
        let mut out = Vec::with_capacity(gunners.len());
        while out.len() < gunners.len() {
            let (mut rows, mut prey) = (Vec::new(), Vec::new());
            for (row, own) in &gunners[out.len()..] {
                // One gunner always fits.
                if !rows.is_empty() && !fits(rows.len() + 1, prey.len() + own.len()) {
                    break;
                }
                rows.push(GunnerRow {
                    first: prey.len() as u32,
                    count: own.len() as u32,
                    ..*row
                });
                prey.extend_from_slice(own);
            }
            let head = GunnersCtx {
                rows: rows.len() as u32,
                prey: prey.len() as u32,
            };
            let input = ((head, &rows[..]), &prey[..]);
            let answers = self.ask(hook::TURRET_CHOOSE, &input, rows.len(), |_: &u32| None);
            out.extend(each(answers, rows.len()));
        }
        out
    }

    /// Asks `kjk_missile_guide` about all of `rows`, with several calls when they are many. There
    /// is no answer for the missiles of a call that failed.
    pub fn guides(&self, (now_ms, msec): (u64, u32), rows: &[GuideRow]) -> Vec<Option<GuideWay>> {
        let mut out = Vec::with_capacity(rows.len());
        for rows in rows.chunks(MOST_MISSILES_OF_CALL) {
            let head = GuidesCtx {
                now_ms,
                msec,
                rows: rows.len() as u32,
            };
            let wrong = |answer: &GuideWay| {
                let is_good = answer.way.iter().all(|part| part.is_finite());
                (!is_good).then(|| {
                    let way = answer.way;
                    format!("`kjk_missile_guide` answered the way {way:?}, which is no direction")
                })
            };
            let answers = self.ask(hook::MISSILE_GUIDE, &(head, rows), rows.len(), wrong);
            out.extend(each(answers, rows.len()));
        }
        out
    }
}

/// The answers of a call for each of its `count` rows.
pub(crate) fn each<A>(answers: Option<Vec<A>>, count: usize) -> impl Iterator<Item = Option<A>> {
    let mut answers = answers.into_iter().flatten();
    (0..count).map(move |_| answers.next())
}

/// `kjk_pilot_plan`.
pub struct WasmPlans {
    handle: GuestHandle,
    mod_index: u32,
}

impl WasmPlans {
    pub fn new(handle: GuestHandle, mod_index: u32) -> Self {
        Self { handle, mod_index }
    }
}

impl PlanHook for WasmPlans {
    fn on_plans(
        &self,
        pilots: &[PlanRow],
        plans: &mut [Plan],
        cx: &mut ColdCx<'_>,
    ) -> Result<(), String> {
        let moment = cx.moment();
        let head = PlansCtx {
            now_ms: moment.now_ms,
            tick: moment.tick,
            rows: pilots.len() as u32,
            reserved: 0,
        };
        let input = (head, pilots);
        let sizes = (input.size(), size_of_val(plans));
        let result = self.handle.with(|guest| {
            guest.call_cold_with(
                hook::PILOT_PLAN,
                (self.mod_index, &mut *cx),
                PLAN_FUEL,
                sizes,
                |into| input.put(into),
                |status, output| (status == 0).then(|| answers::<Plan>(output)),
            )
        });
        match result {
            Ok(answers) => {
                for (plan, answer) in plans.iter_mut().zip(answers) {
                    *plan = answer;
                }
                Ok(())
            }
            Err(fault) => {
                let why = fault.to_string();
                self.handle.report(fault);
                Err(why)
            }
        }
    }
}
