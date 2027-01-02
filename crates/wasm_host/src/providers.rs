//! The hooks that take part in decisions of the engine about space (`mod_abi::providers`).

use mod_abi::pilots::PURE_FUEL;
use mod_abi::providers::{
    Deal, DetailRow, GENERATE_FUEL, GoodRow, GroupRow, LookRow, MOST_CALLS_OF_SECTOR,
    MOST_DETAILS_OF_CALL, MOST_GOODS_OF_CALL, MOST_GROUPS, MOST_LOOKS_OF_CALL, MOST_TEXT_OF_CALL,
    PROVIDER_FUEL, PlaceRow, Reading, RowsCtx, SectorCtx, SectorPart, ShelfRow, TraderCtx,
    TravelRow, VisitCtx, Visited, Way, visited,
};
use mod_abi::wasm::{IO_BYTES, output_offset};

use crate::flat::{Put, Take};
use crate::pilots::{answers, each};
use crate::validate::hook;
use crate::vehicle::GuestPool;

/// How many places and shelves together fit into a call of `kjk_space_trade`.
pub const MOST_ROWS_OF_TRADER: usize =
    (IO_BYTES - size_of::<TraderCtx>() - size_of::<Deal>()) / size_of::<PlaceRow>();

// A full call of each function fits into the I/O buffer.
const _: () = {
    const fn fits(input: usize, output: usize) -> bool {
        output_offset(input) + output <= IO_BYTES
    }
    let head = size_of::<RowsCtx>();
    let of = MOST_LOOKS_OF_CALL;
    let (row, answer) = (size_of::<LookRow>(), size_of::<Reading>());
    assert!(fits(head + of * row, of * answer));
    let of = MOST_DETAILS_OF_CALL;
    assert!(fits(head + of * size_of::<DetailRow>(), of * 4));
    let of = MOST_GOODS_OF_CALL;
    assert!(fits(head + of * size_of::<GoodRow>(), of * 4));
    let groups = MOST_GROUPS * size_of::<GroupRow>();
    assert!(fits(
        size_of::<VisitCtx>() + groups,
        size_of::<Visited>() + groups
    ));
    assert!(fits(
        size_of::<SectorCtx>(),
        size_of::<SectorPart>() + MOST_TEXT_OF_CALL
    ));
    assert!(size_of::<PlaceRow>() == size_of::<ShelfRow>());
    assert!(PROVIDER_FUEL == PURE_FUEL);
};

impl GuestPool {
    /// Asks the function `hook` about all of `rows`, with at most `most` in a call. There is no
    /// answer for the rows of a call that failed.
    fn rows<R, A: Take>(
        &self,
        (hook, most): (usize, usize),
        rows: &[R],
        wrong: impl Fn(&A) -> Option<String>,
    ) -> Vec<Option<A>>
    where
        [R]: Put,
    {
        let mut out = Vec::with_capacity(rows.len());
        for rows in rows.chunks(most) {
            let head = RowsCtx {
                rows: rows.len() as u32,
                reserved: 0,
            };
            let answers = self.ask(hook, &(head, rows), rows.len(), &wrong);
            out.extend(each(answers, rows.len()));
        }
        out
    }

    /// Asks `kjk_space_sensors` about all of `rows`.
    pub fn sensors(&self, rows: &[LookRow]) -> Vec<Option<Reading>> {
        self.rows((hook::SPACE_SENSORS, MOST_LOOKS_OF_CALL), rows, |answer: &Reading| {
            (answer.level > mod_abi::vehicle::contact_level::SCANNED).then(|| {
                format!(
                    "`kjk_space_sensors` answered the level {}, and there are only the levels 0 to 3",
                    answer.level
                )
            })
        })
    }

    /// Asks `kjk_space_detail` for the ranks of all of `rows`.
    pub fn details(&self, rows: &[DetailRow]) -> Vec<Option<f32>> {
        self.rows(
            (hook::SPACE_DETAIL, MOST_DETAILS_OF_CALL),
            rows,
            |rank: &f32| {
                (rank.is_nan() || *rank == f32::NEG_INFINITY).then(|| {
                    format!("`kjk_space_detail` answered the rank {rank}, which is no rank")
                })
            },
        )
    }

    /// Asks `kjk_space_prices` what all of `rows` usually cost.
    pub fn goods(&self, rows: &[GoodRow]) -> Vec<Option<u32>> {
        let of = (hook::SPACE_PRICES, MOST_GOODS_OF_CALL);
        self.rows(of, rows, |_: &u32| None)
    }

    /// Asks `kjk_space_travel`. `read` says what is wrong about the answer.
    pub fn way<R>(
        &self,
        row: &TravelRow,
        read: impl FnOnce(Way) -> Result<R, String>,
    ) -> Option<R> {
        let of = (hook::SPACE_TRAVEL, PROVIDER_FUEL);
        self.call(of, row, size_of::<Way>(), |out| read(Way::take(out)))
    }

    /// Asks `kjk_space_trade` what a trader does next. `places` and `shelves` have at most
    /// [`MOST_ROWS_OF_TRADER`] rows together. `read` says what is wrong about the answer.
    pub fn deal<R>(
        &self,
        ctx: &TraderCtx,
        (places, shelves): (&[PlaceRow], &[ShelfRow]),
        read: impl FnOnce(Deal) -> Result<R, String>,
    ) -> Option<R> {
        let input = ((*ctx, places), shelves);
        let of = (hook::SPACE_TRADE, PROVIDER_FUEL);
        self.call(of, &input, size_of::<Deal>(), |out| read(Deal::take(out)))
    }

    /// Asks `kjk_space_encounter` which ships are at a point of interest. `groups` has at most
    /// `MOST_GROUPS` of them. `read` says what is wrong about the answer, and it gets the groups
    /// only when the answer has some.
    pub fn visit<R>(
        &self,
        ctx: &VisitCtx,
        groups: &[GroupRow],
        read: impl FnOnce(Visited, Vec<GroupRow>) -> Result<R, String>,
    ) -> Option<R> {
        let head = size_of::<Visited>();
        let out_len = head + MOST_GROUPS * size_of::<GroupRow>();
        let of = (hook::SPACE_ENCOUNTER, PROVIDER_FUEL);
        self.call(of, &(*ctx, groups), out_len, |out| {
            let answer = Visited::take(out);
            let count = match answer.how {
                visited::GROUPS => answer.groups as usize,
                visited::KEEP | visited::NOBODY | visited::RECORD => 0,
                other => return Err(format!("`kjk_space_encounter` answered with `how` {other}")),
            };
            if count > MOST_GROUPS {
                return Err(format!(
                    "`kjk_space_encounter` answered with {count} groups, and there can be at most {MOST_GROUPS}"
                ));
            }
            read(answer, answers(&out[head..][..count * size_of::<GroupRow>()]))
        })
    }

    /// Asks `kjk_space_generate` for all records of a sector. `read` reads the whole text and
    /// says what is wrong about it.
    pub fn sector<R>(
        &self,
        mut ctx: SectorCtx,
        read: impl Fn(&str) -> Result<R, String>,
    ) -> Option<R> {
        let mut text = String::new();
        for nth in 1..=MOST_CALLS_OF_SECTOR {
            let mut cursor = ctx.cursor;
            let head = size_of::<SectorPart>();
            let of = (hook::SPACE_GENERATE, GENERATE_FUEL);
            let done = self.call(of, &ctx, head + MOST_TEXT_OF_CALL, |out| {
                let part = SectorPart::take(out);
                let bytes = out.get(head..head + part.bytes as usize).ok_or_else(|| {
                    format!(
                        "`kjk_space_generate` answered with {} bytes of text, and there is room for {MOST_TEXT_OF_CALL}",
                        part.bytes
                    )
                })?;
                let new = std::str::from_utf8(bytes)
                    .map_err(|_| "`kjk_space_generate` wrote bytes that are no text".to_string())?;
                text.push_str(new);
                match part.more {
                    0 => read(&text).map(Some),
                    _ if nth == MOST_CALLS_OF_SECTOR => Err(format!(
                        "`kjk_space_generate` was not finished after {MOST_CALLS_OF_SECTOR} calls for the sector {:?}",
                        ctx.sector
                    )),
                    _ => {
                        cursor = part.cursor;
                        Ok(None)
                    }
                }
            })?;
            if done.is_some() {
                return done;
            }
            ctx.cursor = cursor;
        }
        None
    }
}
