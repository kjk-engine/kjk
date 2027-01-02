//! A guest that uses every function of `kjk.faction@1`, for the checks of the session layer
//! (`session::faction_probes`).
//!
//! `kjk_on_event` hears `test.first` to `test.fourth`. Each reads what the changes of the one
//! before did, counts the answers that are right, keeps their number under the name of the test
//! and asks for the next changes. The two actors of the event are players. The guest also
//! counts the events about factions, and the reasons why a change was refused.

#![no_std]

// The guests' panic handler.
use kit as _;

use mod_abi::campaign::{Owner, name_number};
use mod_abi::faction::faction::{self, Ends};
use mod_abi::faction::{AgreementKind, AgreementRow, MemberRow, Regard};
use mod_abi::interop::{Event, SCOPE_HOST, Value, fact, store};

mod_abi::export_io_buffer!();

#[unsafe(no_mangle)]
pub extern "C" fn init_post_load() {}

const WATCH: u64 = name_number("city:faction/watch");
const SMUGGLERS: u64 = name_number("city:faction/smugglers");
/// The faction that the guest makes.
const GUILD: &str = "arbiter:faction/guild";
/// A number that no character has.
const NOBODY: u32 = 999_999;

/// Counts the answers that are right. The number of the first wrong one is kept as `wrong`.
#[derive(Default)]
struct Count {
    all: i64,
    good: i64,
}

impl Count {
    fn check(&mut self, is_good: bool) -> Result<(), i32> {
        self.all += 1;
        if is_good {
            self.good += 1;
            return Ok(());
        }
        store::set(SCOPE_HOST, "wrong", Value::Int(self.all))
    }
}

fn add(key: &str) -> Result<(), i32> {
    let mut buffer = store::EMPTY;
    let before = store::get(SCOPE_HOST, key, &mut buffer)?;
    let before = before.and_then(Value::int).unwrap_or(0);
    store::set(SCOPE_HOST, key, Value::Int(before + 1))
}

fn first(count: &mut Count, a: u32, b: u32) -> Result<(), i32> {
    let (one, other) = (Owner::Holder(a), Owner::Holder(b));
    count.check(faction::reputation(one, WATCH)? == (0, 0))?;
    count.check(faction::relation(WATCH, SMUGGLERS)? == Some(-800))?;
    count.check(faction::relation(WATCH, name_number("city:faction/none"))?.is_none())?;
    count.check(faction::rank(a, WATCH)?.is_none())?;
    count.check(faction::of_character(a, &mut [MemberRow::default(); 2])? == 0)?;
    count.check(faction::regard(a, b)? == Some(Regard::Friend))?;
    count.check(faction::regard(a, a)? == Some(Regard::Itself))?;
    let hurts = (faction::may_hurt(a, b)?, faction::may_hurt(a, NOBODY)?);
    count.check(hurts == (Some(false), None))?;
    count.check(faction::agreements(one, 0, &mut [AgreementRow::default(); 2])? == 0)?;
    count.check(faction::wanted(other, WATCH)?.is_none())?;
    count.check(faction::group(a)? == Some(0) && faction::group(NOBODY)?.is_none())?;

    faction::join(a, WATCH, 0)?;
    faction::add_reputation_of(one, WATCH, 100, 0)?;
    faction::add_fame(one, WATCH, 200)?;
    faction::add_infamy(one, WATCH, 20)?;
    faction::set_relation(WATCH, SMUGGLERS, 600)?;
    let ends = Ends {
        seconds: 3600,
        metres: 500.0,
        health_percent: 10,
    };
    faction::start(1, AgreementKind::Duel, (one, other), ends)?;
    faction::set_wanted(other, WATCH, 500)?;
    faction::set_group(b, 3)?;
    faction::create(GUILD, "Guild", SMUGGLERS)?;
    // These are refused: too little fame, a rank that does not exist, no member, an agreement
    // that does not exist, and a faction that the guest did not make.
    faction::join(b, WATCH, 2)?;
    faction::join(b, WATCH, 9)?;
    faction::set_rank(b, WATCH, 0)?;
    faction::end(9)?;
    faction::remove(WATCH)
}

fn second(count: &mut Count, a: u32, b: u32) -> Result<(), i32> {
    let (one, other) = (Owner::Holder(a), Owner::Holder(b));
    count.check(faction::reputation(one, WATCH)? == (300, 20))?;
    count.check(faction::reputation(other, WATCH)? == (0, 0))?;
    count.check(faction::relation(WATCH, SMUGGLERS)? == Some(600))?;
    count.check(faction::rank(a, WATCH)? == Some(0))?;
    let mut members = [MemberRow::default(); 2];
    let is_watch = faction::of_character(a, &mut members)? == 1 && members[0].faction == WATCH;
    count.check(is_watch && members[0].rank == 0)?;
    count.check(faction::regard(a, b)? == Some(Regard::Enemy))?;
    count.check(faction::may_hurt(a, b)? == Some(true))?;
    let mut rows = [AgreementRow::default(); 2];
    let is_one = faction::agreements(one, 0, &mut rows)? == 1;
    let row = rows[0];
    count.check(is_one && row.owners() == Some([one, other]) && row.number == 1)?;
    let ends = (row.seconds, row.metres, row.health_percent);
    count.check(ends == (3600, 500.0, 10) && (row.kind, row.is_foreign) == (0, 0))?;
    count.check(faction::agreements(one, 1, &mut rows)? == 0)?;
    count.check(faction::wanted(other, WATCH)? == Some(500))?;
    count.check(faction::group(b)? == Some(3))?;
    count.check(faction::relation(name_number(GUILD), WATCH)? == Some(-800))?;

    faction::pardon(one, WATCH)?;
    faction::set_rank(a, WATCH, 1)?;
    faction::end(1)?;
    faction::clear_wanted(other, WATCH)?;
    faction::set_safe_zone(a, 5)?;
    faction::set_protected(b, true)?;
    faction::set_disguise(a, SMUGGLERS)?;
    faction::join(a, name_number(GUILD), 0)
}

fn third(count: &mut Count, a: u32, b: u32) -> Result<(), i32> {
    let (one, other) = (Owner::Holder(a), Owner::Holder(b));
    count.check(faction::reputation(one, WATCH)? == (300, 0))?;
    count.check(faction::rank(a, WATCH)? == Some(1))?;
    count.check(faction::agreements(one, 0, &mut [AgreementRow::default(); 2])? == 0)?;
    count.check(faction::wanted(other, WATCH)?.is_none())?;
    count.check(faction::regard(a, b)? == Some(Regard::Neutral))?;
    count.check(faction::may_hurt(a, b)? == Some(false))?;
    // Only as many rows as there is room for are written.
    count.check(faction::of_character(a, &mut [MemberRow::default(); 4])? == 2)?;
    count.check(faction::of_character(a, &mut [MemberRow::default(); 1])? == 1)?;

    faction::remove(name_number(GUILD))?;
    faction::leave(a, WATCH)?;
    faction::set_safe_zone(a, 0)?;
    faction::set_protected(b, false)?;
    faction::clear_disguise(a)?;
    faction::set_group(b, 0)
}

fn fourth(count: &mut Count, a: u32, b: u32) -> Result<(), i32> {
    count.check(faction::of_character(a, &mut [MemberRow::default(); 2])? == 0)?;
    count.check(faction::regard(a, b)? == Some(Regard::Friend))?;
    count.check(faction::relation(name_number(GUILD), WATCH)?.is_none())
}

fn heard(event: &Event<'_>) -> Result<(), i32> {
    let mut count = Count::default();
    let [a, b] = event.actors().map(|actor| actor.unwrap_or(NOBODY));
    match event.topic {
        "test.first" => first(&mut count, a, b)?,
        "test.second" => second(&mut count, a, b)?,
        "test.third" => third(&mut count, a, b)?,
        "test.fourth" => fourth(&mut count, a, b)?,
        "change.refused" => return add(fact(event.payload, "reason").unwrap_or("none")),
        topic => return add(topic),
    }
    store::set(SCOPE_HOST, event.topic, Value::Int(count.good))
}

/// # Safety
/// The host calls it with the event at `input`, which has `input_len` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn kjk_on_event(input: *const u8, input_len: u32, _: *mut u8, _: u32) -> i32 {
    // SAFETY: the host wrote `input_len` bytes at `input`.
    let input = unsafe { core::slice::from_raw_parts(input, input_len as usize) };
    match Event::read(input).map(|event| heard(&event)) {
        Some(Ok(())) => 0,
        Some(Err(error)) => error,
        None => -100,
    }
}
