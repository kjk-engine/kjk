//! The evidence for a cell's states (`rows`), part of `kjk net probes`: views
//! of a recorded run sent to several receivers and rebuilt, what the check
//! covers, and damaged bytes in the rebuild.

use std::collections::BTreeMap;
use std::panic::AssertUnwindSafe;
use std::sync::Arc;

use sim::components::ComponentSection;
use sim::hooks::ComponentSize;
use sim::{CellFrame, CellId, CellKind, EntityPart, Parts, SimId, SimRng, Snapshot, TickInput};

use super::probes::determinism_run;
use super::{
    CellRebuilt, CellState, CodecError, FrameHeader, Pick, RowCache, encode_state, pack,
    rebuild_state, unpack,
};
use crate::probes::{Probes, mutate, quietly};
use crate::session::msg::{Payload, put_cell_seats};

/// The cell that the recorded run stands for.
const CELL: CellId = CellId(3);
/// Damaged snapshots that a client tries to rebuild.
const DAMAGED: u64 = 10_000_000;

pub(crate) fn probes() -> Probes {
    let mut probes = Probes::default();
    let run = recorded();
    views(&mut probes, &run);
    check_covers(&mut probes, &run);
    refused(&mut probes, &run);
    damaged(&mut probes, &run);
    probes
}

/// The snapshots of a run with 4 seats, and the frame of their cell. A third
/// of the entities changes only in every eighth tick. The entities have
/// components of two mods, some of which change. The frame moves in every
/// fourth tick.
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
            let rows = |every: u32, slow: u64| -> Vec<(SimId, Vec<u8>)> {
                let with = ids.iter().filter(|id| id.0.is_multiple_of(every));
                with.map(|id| (*id, ((tick / slow) as u32 + id.0).to_le_bytes().to_vec()))
                    .collect()
            };
            for (name, every, slow) in [("heat", 2, 1), ("mood", 3, 9)] {
                snapshot.mod_components.push(ComponentSection {
                    mod_id: "probe".into(),
                    component_id: name.into(),
                    size: ComponentSize::Fixed(4),
                    rows: rows(every, slow),
                });
            }
            let frame = CellFrame::at_mm(CELL, [tick as i64 / 4 * 31, -5, 1 << 40])
                .of_kind(CellKind::Interior);
            (snapshot, sim::cell_frame_bytes(&frame).into())
        })
        .collect()
}

/// `now` for a receiver that has `base`, as the client reads it.
fn sent<'a>(now: &'a CellState, base: Option<&'a CellState>, cache: &mut RowCache<'a>) -> Vec<u8> {
    let mut bytes = Vec::new();
    encode_state(now, base, cache, &mut bytes);
    put_cell_seats(
        &mut bytes,
        &TickInput::default(),
        &TickInput::default(),
        None,
    );
    bytes
}

/// The header and the packed difference in `bytes`.
fn read(tick: u64, bytes: &[u8]) -> Option<(FrameHeader, &[u8])> {
    let payload = Payload::read_cell(1, tick, bytes).ok()?;
    payload.read_seats(&TickInput::default()).ok()?;
    Some((payload.header, payload.packed))
}

/// Which rows a receiver gets. Three of ten rows wait, one of twenty is
/// hidden, and one of five new rows waits.
fn picks(rng: &mut SimRng, now: &CellState, base: Option<&CellState>) -> Vec<Pick> {
    let known: &[EntityPart] = base.map_or(&[], |base| &base.parts.entities);
    let ids = now.parts.entities.iter().map(|row| row.id);
    (sim::places(known, ids).enumerate())
        .filter_map(|(at, before)| match (before, rng.below(20)) {
            (_, 0) => None,
            (Some(before), 1..7) => Some(Pick::Kept(before)),
            (None, 1..5) => None,
            _ => Some(Pick::Now(at)),
        })
        .collect()
}

/// Four receivers with views of their own, for every snapshot of the run.
/// Each has a baseline that is 1, 2 or 13 ticks old, or none.
fn views(probes: &mut Probes, run: &[(Snapshot, Arc<[u8]>)]) {
    let mut rng = SimRng::new(71, 0x726f_7773);
    let mut wrong = Vec::new();
    let (mut sends, mut shared, mut same_bytes, mut copied, mut kept) = (0, 0, 0, 0, 0);
    let mut last: Option<CellState> = None;
    // What each receiver was sent and rebuilt, by tick.
    let mut held: [BTreeMap<u64, (CellState, CellRebuilt)>; 4] = Default::default();
    for (snapshot, frame) in run {
        let tick = snapshot.tick;
        let now = CellState::stepped(snapshot, frame.clone(), last.as_ref());
        let alone = CellState::stepped(snapshot, frame.clone(), None);
        if now.check != alone.check || now.parts != alone.parts || *now.parts != snapshot.split() {
            wrong.push(format!("tick {tick}: another state with an earlier one"));
        }
        if let Some(last) = &last {
            let ids = now.parts.entities.iter().map(|row| row.id);
            for (row, at) in (now.parts.entities.iter()).zip(sim::places(&last.parts.entities, ids))
            {
                let before = at.map(|at| &last.parts.entities[at]);
                same_bytes += usize::from(before == Some(row));
                shared += usize::from(before.is_some_and(|before| before.is(row)));
            }
        }
        let targets: Vec<(Option<(CellState, CellRebuilt)>, CellState)> = (held.iter())
            .map(|held| {
                let back = [1, 2, 13, u64::MAX][rng.below(4) as usize];
                let base = tick.checked_sub(back).and_then(|at| held.get(&at)).cloned();
                let state = base.as_ref().map(|(state, _)| state);
                let view = now.view(state, &picks(&mut rng, &now, state));
                (base, view)
            })
            .collect();
        let mut cache = RowCache::default();
        for ((base, view), held) in targets.iter().zip(&mut held) {
            let (state, rebuilt) = match base {
                Some((state, rebuilt)) => (Some(state), Some(rebuilt)),
                None => (None, None),
            };
            let bytes = sent(view, state, &mut cache);
            if bytes != sent(view, state, &mut RowCache::default()) {
                wrong.push(format!("tick {tick}: other bytes from the shared rows"));
            }
            sends += 1;
            let made =
                read(tick, &bytes)
                    .ok_or("not read".to_string())
                    .and_then(|(header, packed)| {
                        rebuild_state(CELL.0, &header, packed, rebuilt)
                            .map_err(|error| error.to_string())
                    });
            let made = match made {
                Ok(made) => made,
                Err(error) => {
                    wrong.push(format!("tick {tick}: {error}"));
                    continue;
                }
            };
            let joined = Snapshot::join(&view.parts).ok();
            if made.state.parts != view.parts
                || joined.is_none_or(|joined| joined.encode() != made.snapshot.encode())
                || sim::cell_frame_bytes(&made.frame)[..] != frame[..]
            {
                wrong.push(format!("tick {tick}: another snapshot"));
            }
            if let Some(rebuilt) = rebuilt {
                let rows = &made.state.parts.entities;
                let ids = rows.iter().map(|row| row.id);
                let known = &rebuilt.state.parts.entities;
                for (row, at) in rows.iter().zip(sim::places(known, ids)) {
                    let before = at.map(|at| &known[at]);
                    kept += usize::from(before == Some(row));
                    copied += usize::from(before.is_some_and(|before| before.is(row)));
                }
            }
            held.insert(tick, (view.clone(), made));
            held.retain(|&at, _| at + 13 >= tick);
        }
        last = Some(now);
    }
    probes.check(
        "rows: views of 4 receivers",
        "every view is rebuilt exactly, and rows encoded once for all have the same bytes as rows encoded for one",
        wrong.is_empty() && sends == 4 * run.len(),
        match wrong.first() {
            None => format!("{sends} views of {} ticks", run.len()),
            Some(first) => format!("{} wrong, the first: {first}", wrong.len()),
        },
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
        let bytes = sent(state, None, &mut RowCache::default());
        let (header, packed) = read(state.tick, &bytes)?;
        rebuild_state(CELL.0, &header, packed, None).ok()
    };
    let bases = [rebuilt(&states[0]), rebuilt(&states[1])];
    let bytes = sent(&states[2], Some(&states[1]), &mut RowCache::default());
    let found = read(states[2].tick, &bytes).map(|(header, packed)| {
        let kind = |cell, header, base: Option<&CellRebuilt>| {
            rebuild_state(cell, &header, packed, base).map_or_else(|e| e.kind(), |_| "rebuilt")
        };
        let mut other_check = header;
        other_check.check.0[3] ^= 1;
        let mut other_tick = header;
        other_tick.tick += 1;
        [
            kind(CELL.0, header, bases[1].as_ref()),
            kind(CELL.0, header, None),
            kind(CELL.0, header, bases[0].as_ref()),
            kind(CELL.0, other_check, bases[1].as_ref()),
            kind(CELL.0, other_tick, bases[1].as_ref()),
            kind(CELL.0 + 1, header, bases[1].as_ref()),
        ]
    });
    probes.check(
        "rows: snapshots that a client refuses",
        "the right one is rebuilt; without its baseline, with another baseline, another check, another tick or another cell it is refused",
        found.is_some_and(|found| {
            found[0] == "rebuilt"
                && found[1] == "no baseline"
                && ["check", "invalid", "truncated"].contains(&found[2])
                && found[3..] == ["check", "invalid", "invalid"]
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
    let whole = sent(&states[0], None, &mut RowCache::default());
    let base = read(states[0].tick, &whole)
        .and_then(|(header, packed)| rebuild_state(CELL.0, &header, packed, None).ok());
    let mut corpus = Vec::new();
    let mut headers = Vec::new();
    for state in &states[1..] {
        let bytes = sent(state, Some(&states[0]), &mut RowCache::default());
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
                            rebuild_state(CELL.0, &headers[which], &packed, base.as_ref())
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
