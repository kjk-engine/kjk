//! The evidence for rows that wait (`cells_rows`, `codec::CellRebuilt::newest`)
//! in cells with many walking creatures, and with mod components that come and
//! go.

use sim::components::ComponentSection;
use sim::hooks::ComponentSize;
use sim::{CellId, SimId, SimRng, Snapshot, TickInput};

use super::sends::Running;
use super::viewer::{Lane, Past, send};
use crate::codec::CellState;
use crate::probes::Probes;
use crate::session::cells_msg::{CellChange, ROOM, UniversePart, datagrams};
use crate::session::cells_rows::{MAX_STATE_AGE, Wish};

/// Ticks between two sends.
const EVERY: u64 = 4;
/// The oldest state in ticks that a player may be shown when nothing is lost:
/// 1 second. `MAX_STATE_AGE`, 2 seconds, is the limit for every snapshot.
const SHOWN: u64 = 125;
/// The oldest base in sends.
const BACK: usize = 8;

pub(super) fn probes(probes: &mut Probes) {
    for creatures in [40, 100] {
        let past = walk(creatures, 400, |_, snapshot| snapshot);
        for lost in [0, 10] {
            walking(probes, creatures, &past, lost);
        }
    }
    for size in [2, 4] {
        sections(probes, size);
    }
}

/// The world of a cell with walking creatures in `sends` sends. `change`
/// changes the snapshot of each send.
fn walk(creatures: u32, sends: u64, change: impl Fn(u64, Snapshot) -> Snapshot) -> Past {
    let mut running = Running::new(1, creatures);
    let mut past = Past::default();
    let mut last: Option<CellState> = None;
    for at in 0..sends {
        for tick in 1..=EVERY {
            running.step(at * EVERY + tick, &TickInput::default());
        }
        let snapshot = change(at, running.world.snapshot());
        let state = CellState::stepped(&snapshot, running.frame.clone(), last.as_ref());
        last = Some(state.clone());
        past.add(state, snapshot);
    }
    past
}

/// A distance that has nothing to do with the order of the numbers.
fn near(id: SimId) -> Wish {
    Wish::Near((id.0 * 7_919 % 1_000) as f32)
}

/// Sends `past` with bases that are at least `back` sends old. `lost` percent
/// of the sends do not arrive. The cell is the one of the player's body or
/// another one. `sent` is called with the bytes of each send.
fn play(
    past: &Past,
    (back, own, lost): (usize, bool, u32),
    mut sent: impl FnMut(&CellState, &[u8]),
) -> Lane {
    let mut rng = SimRng::new(91, back as u64);
    // The first cell is the one of the body. It has no rows when the other
    // one is tested.
    let mut lanes = [Lane::new(1), Lane::new(1)];
    let tested = usize::from(!own);
    let mut arrived: Vec<u64> = Vec::new();
    for (at, now) in past.states().enumerate() {
        let sends = at.saturating_sub(back) as u64;
        let oldest = past
            .states()
            .next()
            .map_or(0, |first| first.tick + sends * EVERY);
        let base = (at >= back).then(|| arrived.iter().rev().find(|tick| **tick <= oldest));
        let base = base.flatten().copied();
        let empty = now.view(None, &[], None);
        let cells = [(&empty, None), (now, base)];
        let cells = if own { &cells[1..] } else { &cells[..] };
        let made = send(&mut lanes[..cells.len()], cells, |_, id| near(id));
        let bytes = &made[tested].0;
        sent(&lanes[tested].views[&now.tick], bytes);
        // The keyframes of the first sends come over the reliable channel.
        if base.is_none() || rng.below(100) >= lost {
            lanes[tested].receive(now.tick, bytes, past, |_| false);
            arrived.push(now.tick);
        }
    }
    let [first, second] = lanes;
    if own { first } else { second }
}

/// Every age of the base, in the cell of the body and in another one.
fn walking(probes: &mut Probes, creatures: u32, past: &Past, lost: u32) {
    let mut lines = Vec::new();
    let mut right = true;
    for own in [true, false] {
        let mut worst = [0u64; 5];
        let mut waited = 0;
        let mut faults = Vec::new();
        for back in 1..=BACK {
            // The longest datagram, the most of them for one send, and the
            // most bytes for the list of waiting rows beyond one for each.
            let (mut longest, mut most, mut more) = (0, 0, 0);
            let lane = play(past, (back, own, lost), |view, bytes| {
                let changes = [CellChange {
                    cell: CellId(1),
                    epoch: 1,
                    bytes,
                }];
                if view.waiting().len() == 0 {
                    return;
                }
                let universe = UniversePart {
                    tick: view.tick,
                    ..UniversePart::default()
                };
                let payloads = datagrams(&universe, CellId(1), &changes).payloads;
                longest = payloads
                    .iter()
                    .map(Vec::len)
                    .max()
                    .unwrap_or(0)
                    .max(longest);
                most = most.max(payloads.len());
                let list = list_bytes(view);
                more = more.max(list.saturating_sub(view.waiting().len()));
            });
            let found = lane.found;
            waited += found.waited;
            faults.extend(found.faults.into_iter().map(|fault| (back, fault)));
            let these = [
                found.oldest_shown,
                found.oldest_row,
                longest as u64,
                most as u64,
                more as u64,
            ];
            worst = std::array::from_fn(|at| worst[at].max(these[at]));
        }
        let [shown, row, longest, most, more] = worst;
        let limit = if lost == 0 { SHOWN } else { MAX_STATE_AGE };
        right &= faults.is_empty() && shown <= limit && row < MAX_STATE_AGE;
        // One byte says how many rows wait. A gap of more than 127 rows needs
        // a second byte.
        right &= longest as usize <= ROOM && most <= 2 && more <= 2;
        right &= own && creatures == 40 || waited > 0;
        lines.push(format!(
            "{}: {waited} rows waited, the oldest state shown is {} ms old and the oldest in a snapshot {} ms, the longest datagram has {longest} bytes, at most {most} for one send, the list has at most {more} bytes more than rows, wrong: {faults:?}",
            if own { "the body's cell" } else { "another cell" },
            shown * 8,
            row * 8,
        ));
    }
    probes.check(
        &format!("cells: {creatures} walking creatures, {lost}% of the sends lost"),
        "with bases of 1 to 8 sends every state is the host's, no entity goes back to an older state, no state in a snapshot is 2 s old, and none that is shown is older than 1 s when nothing is lost; the list needs about one byte for each row that waits",
        right,
        lines.join("; "),
    );
}

/// The bytes of the list of waiting rows of `view`.
fn list_bytes(view: &CellState) -> usize {
    use crate::session::msg::put_cell_seats;
    let nobody = TickInput::default();
    let mut bytes = [Vec::new(), Vec::new()];
    put_cell_seats(&mut bytes[0], &nobody, &nobody, None, view.waiting(), &[]);
    put_cell_seats(
        &mut bytes[1],
        &nobody,
        &nobody,
        None,
        std::iter::empty(),
        &[],
    );
    bytes[0].len() - bytes[1].len()
}

/// Every creature has the component `mood` of 4 bytes, which changes. One of
/// them gets the component `heat` of `size` bytes and loses it again, while
/// the rows of others wait. The list has `heat` before `mood`, so the number
/// of `mood` changes each time.
fn sections(probes: &mut Probes, size: u16) {
    let past = walk(60, 200, |at, mut snapshot| {
        let ids: Vec<SimId> = snapshot.entities.iter().map(|entity| entity.id).collect();
        let section = |name: &str, size: u16, ids: &[SimId]| ComponentSection {
            mod_id: "probe".into(),
            component_id: name.into(),
            size: ComponentSize::Fixed(size),
            rows: (ids.iter())
                .map(|id| {
                    let value = ((at / 5) as u32 * 1_000 + id.0).to_le_bytes();
                    (*id, value[..usize::from(size)].to_vec())
                })
                .collect(),
        };
        snapshot.mod_components.clear();
        if at / 25 % 2 == 1 {
            let one = &ids[ids.len() / 2..][..1];
            snapshot.mod_components.push(section("heat", size, one));
        }
        snapshot.mod_components.push(section("mood", 4, &ids));
        snapshot
    });
    let mut faults = Vec::new();
    let (mut waited, mut rebuilt) = (0, 0);
    let bases = [1, 3, 8];
    for back in bases {
        let lane = play(&past, (back, false, 0), |_, _| {});
        waited += lane.found.waited;
        rebuilt += lane.client.len();
        faults.extend(lane.found.faults.into_iter().map(|fault| (back, fault)));
    }
    probes.check(
        &format!("cells: a component of {size} bytes that comes and goes"),
        "with bases of 1, 3 and 8 sends the client rebuilds every snapshot, and every creature has the host's own values, although rows wait",
        faults.is_empty() && waited > 0 && rebuilt > 0,
        format!("{waited} rows waited, wrong: {faults:?}"),
    );
}
