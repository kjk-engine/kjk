//! The evidence for a cell's states (`rows`), part of `kjk net probes`: views
//! of a recorded run sent to several receivers and rebuilt, what the check
//! covers, and damaged bytes in the rebuild.

use std::collections::{BTreeMap, BTreeSet};
use std::panic::AssertUnwindSafe;
use std::sync::Arc;

use sim::components::ComponentSection;
use sim::craft::Order;
use sim::hooks::ComponentSize;
use sim::{CellFrame, CellId, CellKind, Parts, SimId, SimRng, Snapshot};

use super::probes::determinism_run;
use super::{
    CELL_RING, CLIENT_RING, CellRebuilt, CellState, ClientRing, CodecError, FrameHeader, Pick,
    RowCache, encode_parts_frame, pack, rebuild_state, unpack, visitors_probes,
};
use crate::probes::{Probes, mutate, quietly};
use crate::session::cells_probes::viewer::{self, Lane, Past, bytes_of, send};
use crate::session::cells_rows::Wish;
use crate::session::drawn_probes;

/// The cell that the recorded run stands for.
pub(super) const CELL: CellId = CellId(3);
/// Damaged snapshots that a client tries to rebuild.
const DAMAGED: u64 = 10_000_000;

pub(crate) fn probes() -> Probes {
    let mut probes = Probes::default();
    let run = recorded();
    views(&mut probes, &run);
    hidden_entity(&mut probes, &run);
    adopted(&mut probes, &run);
    check_covers(&mut probes, &run);
    refused(&mut probes, &run);
    damaged(&mut probes, &run);
    visitors_probes::probes(&mut probes, &run);
    probes
}

/// The snapshots of a run with 4 seats, and the frame of their cell. A third
/// of the entities changes only in every eighth tick. The entities have
/// three components, one of which comes and goes. Six ships fight there. The
/// frame moves in every fourth tick.
fn recorded() -> Vec<(Snapshot, Arc<[u8]>)> {
    let run = determinism_run(4, 240);
    let shots = run.shots.iter().filter(|shot| shot.epoch == 0);
    let mut still = BTreeMap::new();
    shots
        .map(|shot| Snapshot::join(shot.stepped.parts()).expect("a recorded snapshot joins"))
        .map(|mut snapshot| {
            let tick = snapshot.tick;
            if tick.is_multiple_of(8) {
                still = (snapshot.entities.iter())
                    .filter(|entity| entity.id.0.is_multiple_of(3))
                    .map(|entity| (entity.id, *entity))
                    .collect();
            }
            for entity in &mut snapshot.entities {
                *entity = still.get(&entity.id).copied().unwrap_or(*entity);
            }
            let ids: Vec<SimId> = snapshot.entities.iter().map(|entity| entity.id).collect();
            let rows = |every: u32, slow: u64, size: u16| -> Vec<(SimId, Vec<u8>)> {
                let with = ids.iter().filter(|id| id.0.is_multiple_of(every));
                with.map(|id| {
                    let value = ((tick / slow) as u32 + id.0 * 1_000).to_le_bytes();
                    (*id, value[..usize::from(size)].to_vec())
                })
                .collect()
            };
            // The first one is there in every second stretch of 20 ticks. It
            // has 4 bytes, as the next one, and then 2.
            let sections = [
                (
                    "cold",
                    7,
                    1,
                    [None, Some(4), None, Some(2)][tick as usize / 20 % 4],
                ),
                ("heat", 2, 1, Some(4)),
                ("mood", 3, 9, Some(4)),
            ];
            for (name, every, slow, size) in sections {
                let Some(size) = size else { continue };
                snapshot.mod_components.push(ComponentSection {
                    mod_id: "probe".into(),
                    component_id: name.into(),
                    size: ComponentSize::Fixed(size),
                    rows: rows(every, slow, size),
                });
            }
            drawn_probes::fight(&mut snapshot, 6);
            let frame = CellFrame::at_mm(CELL, [tick as i64 / 4 * 31, -5, 1 << 40])
                .of_kind(CellKind::Interior);
            (snapshot, sim::cell_frame_bytes(&frame).into())
        })
        .collect()
}

/// The header and the packed difference in `bytes`.
pub(super) fn read(tick: u64, bytes: &[u8]) -> Option<(FrameHeader, &[u8])> {
    let (payload, _) = viewer::read(tick, bytes).ok()?;
    Some((payload.header, payload.packed))
}

/// What a receiver gets of an entity in the snapshot of `tick`. One entity of
/// twenty is hidden. Which one that is changes in every snapshot, and so do
/// the distances.
fn wish(tick: u64, receiver: usize, id: SimId) -> Wish {
    let any = SimRng::new(tick * 4 + receiver as u64, u64::from(id.0)).next_u32();
    match any % 20 {
        0 => Wish::Hidden,
        _ => Wish::Near((any >> 8) as f32),
    }
}

/// Four receivers with views of their own, for every snapshot of the run.
/// Each has a baseline that is 1, 2 or 13 ticks old, or none. The host
/// chooses the rows as if the receivers were the four cells of one player, so
/// the first gets up to 900 bytes of changed rows and the others up to 300.
fn views(probes: &mut Probes, run: &[(Snapshot, Arc<[u8]>)]) {
    let mut rng = SimRng::new(71, 0x726f_7773);
    let mut wrong: BTreeMap<&str, u32> = BTreeMap::new();
    let (mut shared, mut same_bytes, mut copied, mut kept) = (0, 0, 0, 0);
    let mut last: Option<CellState> = None;
    let mut past = Past::default();
    let mut lanes = [(); 4].map(|()| Lane::new(CELL.0));
    for (snapshot, frame) in run {
        let tick = snapshot.tick;
        let now = CellState::stepped(snapshot, frame.clone(), last.as_ref());
        let alone = CellState::stepped(snapshot, frame.clone(), None);
        let mut fault = |what, is: bool| *wrong.entry(what).or_default() += u32::from(is);
        fault(
            "another state with an earlier one",
            now.check != alone.check || now.parts != alone.parts || *now.parts != snapshot.split(),
        );
        past.add(now.clone(), snapshot.clone());
        if let Some(last) = &last {
            let (same, in_place) = same_rows(&now, last);
            same_bytes += same;
            shared += in_place;
        }
        let cells = lanes.each_ref().map(|lane| {
            let back = [1, 2, 13, u64::MAX][rng.below(4) as usize];
            let base = (tick.checked_sub(back)).filter(|at| lane.client.get(*at).is_some());
            (&now, base)
        });
        let made = send(&mut lanes, &cells, |receiver, id| wish(tick, receiver, id));
        for (receiver, (bytes, _)) in made.iter().enumerate() {
            let lane = &mut lanes[receiver];
            let base = cells[receiver].1;
            let view = &lane.views[&tick];
            let had = base.map(|tick| &lane.views[&tick]);
            fault(
                "other bytes from the shared rows",
                *bytes != bytes_of(view, had, &mut RowCache::default()),
            );
            let hidden = |id| wish(tick, receiver, id) == Wish::Hidden;
            let Some(made) = lane.receive(tick, bytes, &past, hidden).cloned() else {
                continue;
            };
            fault(
                "another view",
                made.state.parts != lane.views[&tick].parts
                    || sim::cell_frame_bytes(&made.frame)[..] != frame[..],
            );
            if let Some(base) = base.and_then(|tick| lane.client.get(tick)) {
                let (same, in_place) = same_rows(&made.state, &base.state);
                kept += same;
                copied += in_place;
            }
        }
        last = Some(now);
    }
    let mut waited = 0;
    for lane in lanes {
        waited += lane.found.waited;
        for (what, count) in lane.found.faults {
            *wrong.entry(what).or_default() += count;
        }
    }
    wrong.retain(|_, count| *count > 0);
    probes.check(
        "rows: views of 4 receivers",
        "every view is rebuilt exactly, every entity and component in it has the host's own value although a component comes and goes, and rows encoded once for all have the same bytes as rows encoded for one",
        wrong.is_empty() && waited > 0,
        format!(
            "{} views of {} ticks, {waited} rows waited, wrong: {wrong:?}",
            4 * run.len(),
            run.len()
        ),
    );
    probes.check(
        "rows: a row that did not change",
        "it is the same memory as before on both sides, so nobody hashes or decodes it again",
        same_bytes > 0 && shared == same_bytes && kept > 0 && copied == kept,
        format!(
            "the host shares {shared} of {same_bytes} such rows, the clients {copied} of {kept}"
        ),
    );
}

/// How many rows of `now` have the bytes that they have in `before`, and how
/// many of them are in the same memory.
fn same_rows(now: &CellState, before: &CellState) -> (usize, usize) {
    let known = &before.parts.entities;
    let rows = &now.parts.entities;
    let places = sim::places(known, rows.iter().map(|row| row.id));
    let same = (rows.iter().zip(places))
        .filter_map(|(row, at)| at.map(|at| (row, &known[at])))
        .filter(|(row, before)| row == before);
    same.fold((0, 0), |(same, in_place), (row, before)| {
        (same + 1, in_place + usize::from(row.is(before)))
    })
}

/// The number of an entity whose 4 bytes are nowhere else in a snapshot.
const RARE: SimId = SimId(0x02a7_c35b);

/// A second player's character that the receiver may not know of. The tail
/// names it in every place that can name an entity.
fn hidden_entity(probes: &mut Probes, run: &[(Snapshot, Arc<[u8]>)]) {
    let (snapshot, frame) = &run[20];
    let mut snapshot = snapshot.clone();
    sim::fixtures::name_everywhere(&mut snapshot, RARE);
    let state = CellState::stepped(&snapshot, frame.clone(), None);
    let picks: Vec<Pick> = (state.parts.entities.iter().enumerate())
        .filter(|(_, row)| row.id != RARE)
        .map(|(at, _)| Pick::Now(at))
        .collect();
    let redacted = snapshot.redacted(&[RARE].into(), &BTreeSet::new());
    // How often the number is in the bytes that leave the host, and the
    // snapshot that the client rebuilds.
    let told = |redacted: Option<&sim::Redacted>| {
        let view = state.view(None, &picks, redacted);
        let bytes = bytes_of(&view, None, &mut RowCache::default());
        let (header, packed) = read(state.tick, &bytes)?;
        let exact = unpack(packed).ok()?;
        let number = RARE.0.to_le_bytes();
        let count = exact.windows(4).filter(|at| **at == number).count();
        let made = rebuild_state(CELL.0, &header, packed, None, &[]).ok()?;
        Some((count, made.snapshot))
    };
    let (with, without) = (told(None), told(redacted.as_ref()));
    let counts = [&with, &without].map(|told| told.as_ref().map(|(count, _)| *count));
    // What is about others stays.
    let kept = without.as_ref().map(|(_, seen)| {
        [
            seen.entities.len(),
            seen.talk.conversations.len(),
            seen.pazaak.len(),
            seen.visuals.len(),
            seen.combat_exchanges.len(),
            seen.progress.kills.len(),
            // These are about the hidden character or where it is.
            seen.departing.len(),
            seen.remotes.len(),
            seen.force_leaps.len(),
            seen.mod_nav_goals.len(),
            seen.goods.items.len(),
        ]
    });
    let expected = [picks.len(), 1, 1, 1, 1, 1, 0, 0, 0, 0, 0];
    // The other ship, its order and the place where its target was. Then whom the
    // other character fights, and what the two were asked.
    let others = without.as_ref().map(|(_, seen)| {
        let pilot = seen.crafts.iter().find_map(|(_, craft)| craft.pilot);
        let all = seen.standing.allegiances.as_ref();
        (
            seen.crafts.len(),
            pilot.map(|pilot| (matches!(pilot.order, Order::Attack(_)), pilot.vel)),
            all.map(|all| [all.people.len(), all.rivals.len(), all.asked.len()]),
        )
    });
    let of_others = (1, Some((true, [0.0; 3])), Some([1, 0, 1]));
    let stranger = snapshot.redacted(&[SimId(RARE.0 - 1)].into(), &BTreeSet::new());
    let same = stranger.is_some_and(|told| {
        told.tail == state.parts.tail && told.tail_cold(&state.parts) == state.parts.tail_cold
    });
    let nobody = snapshot
        .redacted(&BTreeSet::new(), &BTreeSet::new())
        .is_none();
    probes.check(
        "rows: an entity that the receiver may not know of",
        "its number is nowhere in the bytes that leave the host, although the tail names it in every place that can name an entity; what is about other entities stays; and a tail that names no hidden entity is unchanged",
        counts[0].is_some_and(|count| count > 30)
            && counts[1] == Some(0)
            && kept == Some(expected)
            && others == Some(of_others)
            && same
            && nobody,
        format!("the number is there {:?} times without the filter and {:?} times with it, what stays: {kept:?} and {others:?}, a stranger changes nothing: {same}", counts[0], counts[1]),
    );
}

/// A session goes from the classic form to the cell form. The client's last
/// classic snapshot was filtered for it. Both sides make their first state of
/// the cell from it, and the next difference is made against that state.
fn adopted(probes: &mut Probes, run: &[(Snapshot, Arc<[u8]>)]) {
    let states = [&run[30], &run[34]]
        .map(|(snapshot, frame)| CellState::stepped(snapshot, frame.clone(), None));
    let [last, next] = &states;
    let seen = |state: &CellState| {
        let rows = state.parts.entities.iter().enumerate();
        rows.filter(|(_, row)| row.id.0 % 5 != 1)
            .map(|(at, _)| at)
            .collect::<Vec<_>>()
    };
    // The host has the filtered snapshot only as `Parts`.
    let picks: Vec<Pick> = seen(last).into_iter().map(Pick::Now).collect();
    let filtered = (*last.view(None, &picks, None).parts).clone();
    let mut frame = Vec::new();
    encode_parts_frame(1, last.tick, &filtered, None, &mut frame);
    let mut classic = ClientRing::new(1, CLIENT_RING);
    let there = classic.receive(&frame).cloned();
    let here = CellState::of(last.tick, filtered, last.frame.clone(), None);
    let found = there.map_err(|error| error.kind()).and_then(|there| {
        let frame = sim::read_cell_frame(&last.frame).map_err(|_| "no frame")?;
        let there = CellRebuilt::adopted(&there, frame, None);
        let equal = there.state.check == here.check && there.state.parts == here.parts;
        // Every third row waits.
        let ids = next.parts.entities.iter().map(|row| row.id);
        let had: Vec<Option<usize>> = sim::places(&here.parts.entities, ids).collect();
        let picks: Vec<Pick> = (seen(next).into_iter())
            .map(|at| match had[at] {
                Some(had) if at % 3 == 0 => Pick::Kept(had),
                _ => Pick::Now(at),
            })
            .collect();
        let view = next.view(Some(&here), &picks, None);
        let bytes = bytes_of(&view, Some(&here), &mut RowCache::default());
        let (payload, waiting) = viewer::read(next.tick, &bytes).map_err(|_| "not read")?;
        let mut ring = ClientRing::new(viewer::EPOCH, CELL_RING);
        ring.begin_epoch(viewer::EPOCH, Some(there));
        let made = ring
            .receive_cell(CELL.0, payload.header, payload.packed, &waiting)
            .map_err(|error| error.kind())?;
        Ok((
            equal,
            payload.header.baseline == Some(last.tick),
            made.state.parts == view.parts,
            waiting.len(),
        ))
    });
    probes.check(
        "rows: from the classic form to the cell form",
        "the host and the client make the same state from the client's last classic snapshot, which was filtered, and the client rebuilds the next difference against it",
        matches!(found, Ok((true, true, true, waited)) if waited > 0),
        format!("equal states, against the old snapshot, equal views, rows that wait: {found:?}"),
    );
}

/// A byte changed in each part of a state must change its check.
fn check_covers(probes: &mut Probes, run: &[(Snapshot, Arc<[u8]>)]) {
    let (snapshot, frame) = &run[run.len() / 2];
    let state = CellState::stepped(snapshot, frame.clone(), None);
    let flip = |bytes: &mut Arc<[u8]>| {
        let mut changed = bytes.to_vec();
        match changed.last_mut() {
            Some(last) => *last ^= 1,
            None => changed.push(1),
        }
        *bytes = changed.into();
    };
    type Change<'c> = Box<dyn Fn(&mut Parts) + 'c>;
    let mut changes: Vec<(String, Change)> = vec![
        ("head".into(), Box::new(|parts| parts.head[9] ^= 1)),
        ("tail".into(), Box::new(|parts| parts.tail[9] ^= 1)),
        (
            "an entity's number".into(),
            Box::new(|parts| parts.entities[1].id.0 += 1),
        ),
        (
            "an entity missing".into(),
            Box::new(|parts| drop(parts.entities.pop())),
        ),
        (
            "a byte between two parts of a row".into(),
            Box::new(|parts| {
                let row = &mut parts.entities[0];
                let joined = [&row.hot[..], &row.cold[..]].concat();
                let (hot, cold) = joined.split_at(row.hot.len() - 1);
                (row.hot, row.cold) = (hot.into(), cold.into());
            }),
        ),
        (
            "a craft missing".into(),
            Box::new(|parts| drop(parts.crafts.pop())),
        ),
        (
            "a craft's body".into(),
            Box::new(|parts| flip(&mut parts.crafts[1].hot)),
        ),
        (
            "what else a craft has".into(),
            Box::new(|parts| flip(&mut parts.crafts[1].cold)),
        ),
        ("a shot".into(), Box::new(|parts| parts.shots[9] ^= 1)),
        (
            "the end of the tail".into(),
            Box::new(|parts| parts.tail_end.push(1)),
        ),
        (
            "the modules left".into(),
            Box::new(|parts| parts.stash = sim::Stash::digest_only([7; 32], 1)),
        ),
    ];
    for at in 0..3 {
        let name = ["hot", "cold", "mods"][at];
        changes.push((
            format!("a row's {name} part"),
            Box::new(move |parts| {
                let row = &mut parts.entities[2];
                flip([&mut row.hot, &mut row.cold, &mut row.mods][at]);
            }),
        ));
    }
    for at in 0..9 {
        changes.push((
            format!("shared part {at}"),
            Box::new(move |parts| match at {
                7 => flip(&mut parts.mod_components),
                8 => flip(&mut parts.mod_kv),
                at => flip(&mut parts.tail_cold[at]),
            }),
        ));
    }
    let mut missed = Vec::new();
    for (name, change) in &changes {
        let mut parts = (*state.parts).clone();
        change(&mut parts);
        // With the state itself as the earlier one, so that a hash which is
        // wrongly kept is found too.
        for before in [None, Some(&state)] {
            if CellState::of(state.tick, parts.clone(), frame.clone(), before).check == state.check
            {
                missed.push(name.clone());
            }
        }
    }
    let mut moved = frame.clone();
    flip(&mut moved);
    let parts = (*state.parts).clone();
    if CellState::of(state.tick, parts, moved, Some(&state)).check == state.check {
        missed.push("the cell's frame".into());
    }
    probes.check(
        "rows: what the check covers",
        "a change in any part of a state changes its check",
        missed.is_empty(),
        format!("{} changes, missed: {missed:?}", changes.len() + 1),
    );
}

/// A snapshot of one state against another, which a client must refuse.
fn refused(probes: &mut Probes, run: &[(Snapshot, Arc<[u8]>)]) {
    let state = |at: usize| CellState::stepped(&run[at].0, run[at].1.clone(), None);
    let states = [state(10), state(11), state(12)];
    let rebuilt = |state: &CellState| {
        let bytes = bytes_of(state, None, &mut RowCache::default());
        let (header, packed) = read(state.tick, &bytes)?;
        rebuild_state(CELL.0, &header, packed, None, &[]).ok()
    };
    let bases = [rebuilt(&states[0]), rebuilt(&states[1])];
    let bytes = bytes_of(&states[2], Some(&states[1]), &mut RowCache::default());
    let found = read(states[2].tick, &bytes).map(|(header, packed)| {
        let kept = |cell, header, base: Option<&CellRebuilt>, waiting: &[u32]| {
            rebuild_state(cell, &header, packed, base, waiting)
                .map_or_else(|error| error.kind(), |_| "rebuilt")
        };
        let kind = |cell, header, base| kept(cell, header, base, &[]);
        // The first row that did not change can wait, and none that changed.
        let known = &states[1].parts.entities;
        let rows = &states[2].parts.entities;
        let places = sim::places(known, rows.iter().map(|row| row.id));
        let same: Vec<bool> = (rows.iter().zip(places))
            .map(|(row, at)| at.is_some_and(|at| known[at] == *row))
            .collect();
        let first = |same_row| same.iter().position(|same| *same == same_row).unwrap_or(0) as u32;
        let (still, moved) = (first(true), first(false));
        let waits = [
            &[still][..],
            &[moved],
            &[still, still],
            &[rows.len() as u32],
        ]
        .map(|waiting| kept(CELL.0, header, bases[1].as_ref(), waiting));
        let mut other_check = header;
        other_check.check.0[3] ^= 1;
        let mut other_tick = header;
        other_tick.tick += 1;
        let kinds = [
            kind(CELL.0, header, bases[1].as_ref()),
            kind(CELL.0, header, None),
            kind(CELL.0, header, bases[0].as_ref()),
            kind(CELL.0, other_check, bases[1].as_ref()),
            kind(CELL.0, other_tick, bases[1].as_ref()),
            kind(CELL.0 + 1, header, bases[1].as_ref()),
        ];
        (kinds, waits)
    });
    probes.check(
        "rows: snapshots that a client refuses",
        "the right one is rebuilt; without its baseline, with another baseline, another check, another tick or another cell it is refused, and so is a list of waiting rows with one that changed, one that comes twice or one that is not there",
        found.is_some_and(|(found, waits)| {
            found[0] == "rebuilt"
                && found[1] == "no baseline"
                && ["check", "invalid", "truncated"].contains(&found[2])
                && found[3..] == ["check", "invalid", "invalid"]
                && waits == ["rebuilt", "invalid", "invalid", "invalid"]
        }),
        format!("{found:?}"),
    );
}

/// Damaged differences. Half of them are damaged before they are packed, so
/// that the damage always reaches the difference itself.
fn damaged(probes: &mut Probes, run: &[(Snapshot, Arc<[u8]>)]) {
    let states: Vec<CellState> = (run.iter().take(40))
        .map(|(snapshot, frame)| CellState::stepped(snapshot, frame.clone(), None))
        .collect();
    let whole = bytes_of(&states[0], None, &mut RowCache::default());
    let base = read(states[0].tick, &whole)
        .and_then(|(header, packed)| rebuild_state(CELL.0, &header, packed, None, &[]).ok());
    let mut corpus = Vec::new();
    let mut headers = Vec::new();
    for state in &states[1..] {
        let bytes = bytes_of(state, Some(&states[0]), &mut RowCache::default());
        if let Some((header, packed)) = read(state.tick, &bytes)
            && let Ok(exact) = unpack(packed)
        {
            headers.push(header);
            corpus.push(exact.into_owned());
        }
    }
    let workers = 8;
    let found: Vec<(u64, u64, u64)> = std::thread::scope(|scope| {
        let threads: Vec<_> = (0..workers)
            .map(|worker| {
                let (base, corpus, headers, states) = (&base, &corpus, &headers, &states);
                scope.spawn(move || {
                    let mut rng = SimRng::new(72, worker);
                    let mut bytes = Vec::new();
                    let (mut accepted, mut panics, mut wrong) = (0, 0, 0);
                    for at in 0..DAMAGED / workers {
                        let which = rng.below(corpus.len() as u32) as usize;
                        let one = std::slice::from_ref(&corpus[which]);
                        let packed = if at % 2 == 0 {
                            mutate(&mut rng, one, &mut bytes);
                            pack(&bytes)
                        } else {
                            mutate(&mut rng, &[pack(&corpus[which])], &mut bytes);
                            bytes.clone()
                        };
                        let rebuild = AssertUnwindSafe(|| {
                            rebuild_state(CELL.0, &headers[which], &packed, base.as_ref(), &[])
                        });
                        match quietly(rebuild) {
                            Ok(Ok(made)) => {
                                accepted += 1;
                                wrong += u64::from(made.state.parts != states[which + 1].parts);
                            }
                            Ok(Err(CodecError::NoBaseline { .. })) => wrong += 1,
                            Ok(Err(_)) => {}
                            Err(_) => panics += 1,
                        }
                    }
                    (accepted, panics, wrong)
                })
            })
            .collect();
        (threads.into_iter())
            .map(|thread| thread.join().unwrap_or((0, 1, 0)))
            .collect()
    });
    let sum = |which: fn(&(u64, u64, u64)) -> u64| found.iter().map(which).sum::<u64>();
    let (accepted, panics, wrong) = (sum(|f| f.0), sum(|f| f.1), sum(|f| f.2));
    probes.check(
        "rows: damaged snapshots",
        "a client never panics, and rebuilds only what the host sent",
        base.is_some() && panics == 0 && wrong == 0 && accepted > 0,
        format!("{DAMAGED} inputs, {accepted} rebuilt because the damage changed nothing, {panics} panics, {wrong} wrong"),
    );
}
