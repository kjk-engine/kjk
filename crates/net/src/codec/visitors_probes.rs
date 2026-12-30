//! The evidence for the facts of visitors (`visitors`), part of
//! `kjk net probes`: what they add to a state, what a client rebuilds, and
//! facts that it refuses.

use std::sync::Arc;

use sim::module::{ObjectData, ObjectKind};
use sim::{Kind, ObjectState, SimId, Snapshot, Visitor, Visitors};

use super::rows_probes::{CELL, read};
use super::visitors::RowVisitors;
use super::{
    CellRebuilt, CellState, MAX_SENT_VISITOR_BYTES, MAX_SENT_VISITORS, Pick, RowCache,
    rebuild_state, unpack,
};
use crate::probes::Probes;
use crate::session::cells_probes::viewer::bytes_of;
use crate::session::cells_rows::{CellRows, Estimates, Skips, Wish, choose_rows};

/// The number of the first visitor. The others have the next ones.
const NUMBER: u32 = 400;

pub(super) fn probes(probes: &mut Probes, run: &[(Snapshot, Arc<[u8]>)]) {
    let creatures = run[20].0.entities.iter().filter(|one| one.player.is_none());
    let guests: Vec<SimId> = creatures.map(|one| one.id).collect();
    let run = &run[20..24];
    sent(probes, run, &guests[..3]);
    refused(probes, &run[0], &guests);
}

fn facts(name: &str) -> ObjectData {
    ObjectData {
        kind: ObjectKind::Placeable,
        name: name.into(),
        ..ObjectData::unknown("g_guest", [1.0, 2.0, 3.0], 90.0)
    }
}

/// The visitors `who` with rising numbers, each with a name of its own.
fn visitors(who: &[SimId]) -> Visitors {
    let here = (NUMBER..).zip(who).map(|(number, id)| Visitor {
        number,
        who: Some(*id),
        facts: Some(Arc::new(facts(&name_of(*id)))),
    });
    Visitors {
        here: here.collect(),
        away: Vec::new(),
    }
}

fn name_of(id: SimId) -> String {
    format!("the guest {}", id.0)
}

/// `snapshot`, in which `visitors` came from another cell.
fn with(snapshot: &Snapshot, visitors: &Arc<Visitors>) -> Snapshot {
    let mut snapshot = snapshot.clone();
    for visitor in &visitors.here {
        let mut entities = snapshot.entities.iter_mut();
        if let Some(entity) = entities.find(|entity| Some(entity.id) == visitor.who) {
            entity.kind = Kind::Object(ObjectKind::Placeable, visitor.number);
            entity.object = Some(ObjectState::default());
        }
    }
    snapshot.visitors = visitors.clone();
    snapshot
}

/// `now` as it goes to a client that has `base`: the unpacked bytes, and what
/// the client rebuilds.
fn client(
    now: &CellState,
    base: Option<(&CellState, &CellRebuilt)>,
) -> Result<(Vec<u8>, CellRebuilt), &'static str> {
    let bytes = bytes_of(now, base.map(|base| base.0), &mut RowCache::default());
    let (header, packed) = read(now.tick, &bytes).ok_or("not read")?;
    let exact = unpack(packed).map_err(|error| error.kind())?.into_owned();
    let made = rebuild_state(CELL.0, &header, packed, base.map(|base| base.1), &[]);
    Ok((exact, made.map_err(|error| error.kind())?))
}

/// Three visitors in four snapshots. The first snapshot has none of them. In
/// the last one the second visitor is gone, and the third one has its number.
fn sent(probes: &mut Probes, run: &[(Snapshot, Arc<[u8]>)], who: &[SimId]) {
    let all = Arc::new(visitors(who));
    let fewer = Arc::new(visitors(&[who[0], who[2]]));
    let told = [&Arc::default(), &all, &all, &fewer];
    let state = |at: usize, told: &Arc<Visitors>| {
        // The rows are the same with and without the facts of the visitors.
        let mut snapshot = with(&run[at].0, told);
        let whole = CellState::stepped(&snapshot, run[at].1.clone(), None);
        snapshot.visitors = Arc::default();
        (
            whole,
            CellState::stepped(&snapshot, run[at].1.clone(), None),
        )
    };
    let states: Vec<(CellState, CellState)> = (told.iter().enumerate())
        .map(|(at, told)| state(at, told))
        .collect();
    let found = (|| {
        let mut added = Vec::new();
        let mut wrong = Vec::new();
        let mut before: Option<[(&CellState, CellRebuilt); 2]> = None;
        for (at, (state, bare)) in states.iter().enumerate() {
            let base = |which: usize| before.as_ref().map(|kept| (kept[which].0, &kept[which].1));
            let (bytes, made) = client(state, base(0))?;
            let (without, same) = client(bare, base(1))?;
            added.push(bytes.len() - without.len());
            let had = base(0).map(|(_, had)| had.snapshot.visitors.clone());
            // Whoever was there before keeps the same facts in memory.
            let facts = |all: &Visitors, who| {
                let mut here = all.here.iter();
                let one = here.find(|one| one.who == Some(who) && one.facts.is_some());
                one.map(|one| (one.number, one.facts.as_ref().map(Arc::as_ptr)))
            };
            let kept = who.iter().all(|who| {
                let had = had.as_ref().and_then(|had| facts(had, *who));
                let now = facts(&made.snapshot.visitors, *who);
                had.is_none_or(|had| now.is_none_or(|now| had.0 != now.0 || had == now))
            });
            if !kept || *made.snapshot != with(&run[at].0, told[at]) {
                wrong.push(at);
            }
            before = Some([(state, made), (bare, same)]);
        }
        Ok::<_, &str>((added, wrong))
    })();
    // The client may not know of the second one.
    let whole = &states[1].0;
    let picks: Vec<Pick> = (whole.parts.entities.iter().enumerate())
        .filter(|(_, row)| row.id != who[1])
        .map(|(at, _)| Pick::Now(at))
        .collect();
    let seen = client(&whole.view(None, &picks, None), None).map(|(bytes, made)| {
        let named = |id: &SimId| {
            let name = name_of(*id).into_bytes();
            bytes.windows(name.len()).any(|part| part == name)
        };
        let here = made.snapshot.visitors.here.iter();
        (
            [who[0], who[1], who[2]].map(|id| named(&id)),
            here.filter_map(|one| one.who).collect::<Vec<_>>() == [who[0], who[2]],
        )
    });
    probes.check(
        "visitors: their facts in a cell's snapshots",
        "a client rebuilds every visitor with its number and its facts; a snapshot with no visitors or with those of its base has no byte more; and nothing is told of a visitor that the client may not know of",
        matches!(&found, Ok((added, wrong)) if wrong.is_empty()
            && added[0] == 0 && added[1] > 0 && added[2] == 0 && added[3] > 0)
            && seen == Ok(([true, false, true], true)),
        format!("bytes for the visitors and wrong snapshots: {found:?}; names in the bytes, and only the others rebuilt: {seen:?}"),
    );
    numbers(probes, &states, who[2]);
}

/// The rows of the last snapshot after the one before it, without any room for
/// changed rows. The third visitor has another number now.
fn numbers(probes: &mut Probes, states: &[(CellState, CellState)], third: SimId) {
    let (base, now) = (&states[2].0, &states[3].0);
    let rows = &now.parts.entities;
    let far = |id| if id == third { 1.0 } else { 0.0 };
    let cell = CellRows {
        own: true,
        now,
        base: Some(base),
        wishes: rows.iter().map(|row| Wish::Near(far(row.id))).collect(),
        skips: &mut Skips::default(),
    };
    let picks = choose_rows(&mut [cell], 0, &mut Estimates::default()).swap_remove(0);
    let is_sent = |id| {
        let at = rows.binary_search_by_key(&id, |row| row.id);
        at.is_ok_and(|at| picks.contains(&Pick::Now(at)))
    };
    let waiting = rows.iter().filter(|row| !is_sent(row.id)).count();
    probes.check(
        "visitors: a number that changed",
        "the row of an object that has another number than in the base never waits, although it is the farthest one and other rows wait",
        is_sent(third) && waiting > 0,
        format!("sent: {}, and {waiting} other rows wait", is_sent(third)),
    );
}

/// What a lying host says of the visitors of a cell, with a right check. The
/// entity `who[at]` of the snapshot has the number `NUMBER + at`.
fn refused(probes: &mut Probes, there: &(Snapshot, Arc<[u8]>), who: &[SimId]) {
    let (snapshot, frame) = there;
    let two = visitors(&who[..2]);
    let guests = with(snapshot, &Arc::new(two.clone()));
    let changed = |change: &dyn Fn(&mut Visitors)| {
        let mut told = two.clone();
        change(&mut told);
        told
    };
    let of_first = |change: &dyn Fn(&mut ObjectData)| {
        changed(&|told| {
            let mut facts = facts("");
            change(&mut facts);
            told.here[0].facts = Some(Arc::new(facts));
        })
    };
    let avatar = (snapshot.entities.iter()).find(|entity| entity.player.is_some());
    let cases: Vec<(&str, Visitors, &str)> = vec![
        ("the right ones", two.clone(), "rebuilt"),
        (
            "without facts",
            changed(&|told| told.here[0].facts = None),
            "rebuilt",
        ),
        (
            "another number",
            changed(&|told| told.here[1].number += 1),
            "invalid",
        ),
        (
            "nobody",
            changed(&|told| told.here[0].who = None),
            "invalid",
        ),
        (
            "somebody who is not there",
            changed(&|told| told.here[0].who = Some(SimId(u32::MAX))),
            "invalid",
        ),
        (
            "a player",
            changed(&|told| told.here[0].who = avatar.map(|avatar| avatar.id)),
            "invalid",
        ),
        (
            "the facts of a door",
            of_first(&|facts| facts.kind = ObjectKind::Door),
            "invalid",
        ),
        (
            "somebody who left",
            changed(&|told| told.away.push((who[5], 1))),
            "invalid",
        ),
        (
            "falling numbers",
            changed(&|told| told.here.reverse()),
            "snapshot",
        ),
        (
            "one too many",
            changed(&|told| {
                let one = told.here[0].clone();
                told.here = (0..=MAX_SENT_VISITORS as u32)
                    .map(|number| Visitor {
                        number,
                        ..one.clone()
                    })
                    .collect();
            }),
            "invalid",
        ),
        (
            "a very long name",
            of_first(&|facts| facts.name = "x".repeat(MAX_SENT_VISITOR_BYTES)),
            "invalid",
        ),
    ];
    let parts = guests.split();
    let mut wrong = Vec::new();
    for (name, told, expected) in &cases {
        let told = RowVisitors {
            bytes: told.encode().into(),
            who: Arc::new(told.clone()),
        };
        let state = CellState::made(guests.tick, parts.clone(), told, frame.clone(), None);
        let found = client(&state, None).map_or_else(|kind| kind, |_| "rebuilt");
        if found != *expected {
            wrong.push(format!("{name}: {found}"));
        }
    }
    probes.check(
        "visitors: facts that a client refuses",
        "each visitor has to be an object of the snapshot with this number and this kind; more than 256 of them or more than 1 MiB of facts are refused",
        wrong.is_empty(),
        format!("{} cases, wrong: {wrong:?}", cases.len()),
    );
}
