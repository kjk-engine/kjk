//! The numbers of entities, items and effects in a universe of several cells.
//! No number is given out twice, and a cell that has none left makes nothing.

use approved_tests::proving_ground;
use sim::rng::SimRng;
use sim::{
    CampaignIdAllocator, CellId, CellIds, EntityIds, ID_BLOCK, IdKind, Level,
    RecordedCellLifecycle, Seat, SimId, Snapshot, StepReason, TickInput, Universe, UniverseHead,
    UniverseRecording, WorldConfig,
};
use sim_core::wire::{ByteReader, Writer};

use crate::{
    A, B, C, arenas, avatar, commoner, frame, load, portal, save, shot, snapshot, step, universe,
};

/// Starts `cell`, or brings it back, beside the cells that are there.
pub(crate) fn enter(universe: &mut Universe, cell: CellId, level: Level) -> Result<(), String> {
    universe.activate_cell(
        cell,
        frame(cell, cell.0 as usize),
        level,
        WorldConfig::one_seat(),
    )
}

fn ids(universe: &Universe, cell: CellId) -> CellIds {
    universe.cell(cell).expect("active cell").sources().ids
}

/// Cells A and B, of which B is stored, when the campaign has `left` numbers of
/// each kind left to lease, and one run of each length in `given_back`.
fn nearly_empty(left: u32, given_back: &[u32]) -> UniverseHead {
    let mut universe = universe(&arenas(&[A, B]), 1);
    step(&mut universe, 1);
    universe.demote_cell(B).expect("nobody is in it");
    let mut out = Writer::default();
    for kind in IdKind::ALL {
        let end = kind.limit() - left;
        out.u32(end);
        out.u32(given_back.len() as u32);
        for (length, after) in given_back.iter().zip((1..=given_back.len()).rev()) {
            let start = end - after as u32 * 2 * ID_BLOCK;
            out.u32(start);
            out.u32(start + length);
        }
    }
    out.u64(1 << 50);
    out.u64(1);
    let mut head = universe.to_head();
    head.id_allocator =
        CampaignIdAllocator::decode(&mut ByteReader::new("ids", &out.0)).expect("it is valid");
    head
}

fn assert_all_different(mut made: Vec<SimId>) {
    let count = made.len();
    made.sort_unstable();
    made.dedup();
    assert_eq!(made.len(), count, "{made:?}");
}

/// A character keeps its id in every cell. A cell with lower numbers than its
/// own can still be saved, sent to a player and loaded.
#[test]
fn a_character_from_another_cell_survives_a_save() {
    let ground = proving_ground();
    let mut universe = universe(&[A, B].map(|cell| (cell, ground.clone())), 1);
    step(&mut universe, 1);
    let stranger = commoner(&mut universe, B);
    let guest = avatar(&mut universe, Seat(0));
    assert!(universe.rehome_entity(stranger, B, A));
    assert!(universe.rehome_entity(guest, A, B));
    let mut after = load(&save(&mut universe), &ground);
    for (cell, who) in [(A, stranger), (B, guest)] {
        let sent = snapshot(&mut universe, cell);
        let received = Snapshot::decode(&sent.encode()).expect("a player can read it");
        assert_eq!(received.hash(), sent.hash());
        assert!(snapshot(&mut after, cell).get(who).is_some(), "{who:?}");
    }
    for tick in 2..20 {
        let [before, after] = [&mut universe, &mut after].map(|one| step(one, tick));
        assert_eq!(before.universe_hash(), after.universe_hash(), "tick {tick}");
    }
}

/// A loaded universe goes on counting where the saved one was, in every cell
/// and also in one that starts later. The hash of the universe sees which ids
/// are left.
#[test]
fn a_save_keeps_who_has_which_ids() {
    let ground = proving_ground();
    let mut before = universe(&[A, B, C].map(|cell| (cell, ground.clone())), 1);
    step(&mut before, 1);
    let old = commoner(&mut before, B);
    before.demote_cell(B).expect("nobody is in it");
    before.discard_stored_cell(B).expect("nothing needs it");
    let given_back = before.id_allocator().given_back(IdKind::Entity);
    assert_eq!(given_back.len(), 1, "cell C has the ids after them");
    let mut after = load(&save(&mut before), &ground);
    assert_eq!(after.id_allocator(), before.id_allocator());
    for cell in [A, C] {
        assert_eq!(ids(&after, cell), ids(&before, cell), "{cell:?}");
    }

    let mut hashes = Vec::new();
    for universe in [&mut before, &mut after] {
        enter(universe, B, ground.clone()).expect("room for it");
        let order = |cell| universe.cell_script_state(cell).expect("active cell").next;
        assert!(order(B).abs_diff(order(C)) > 1 << 32, "orders of their own");
        let mut made = vec![old];
        made.extend([A, B, C, A, B, C].map(|cell| commoner(universe, cell)));
        assert_all_different(made);
        hashes.push(step(universe, 2).universe_hash());
    }
    assert_eq!(hashes[0], hashes[1]);

    let mut head = after.to_head();
    // No cell can tell the difference until one more starts.
    assert!(head.id_allocator.open_orders().is_some());
    let mut other = load(&head, &ground);
    let [other, after] = [&mut other, &mut after].map(|one| step(one, 3).universe_hash());
    assert_ne!(other, after, "what is left to lease belongs to the hash");
}

/// A cell that cannot start for want of ids leaves the universe as it was. A
/// stored cell brings its own ids, so it can always come back.
#[test]
fn a_cell_that_cannot_start_changes_nothing() {
    // The ground has two objects. With one number in the first run, the second
    // object would be missing.
    let runs = [1, ID_BLOCK, ID_BLOCK, ID_BLOCK];
    for (left, given_back, level, starts) in [
        (0, &[][..], Level::arena(), false),
        (4, &[], proving_ground(), false),
        (0, &runs, proving_ground(), false),
        (4 * ID_BLOCK, &[], proving_ground(), true),
        (0, &runs[1..], proving_ground(), true),
    ] {
        let mut universe = load(&nearly_empty(left, given_back), &Level::arena());
        let before = universe.to_head().encode();
        let entered = enter(&mut universe, C, level);
        let case = format!("{left} left, {given_back:?} given back: {entered:?}");
        assert_eq!(entered.is_ok(), starts, "{case}");
        let same = universe.to_head().encode() == before;
        assert_eq!(same, !starts, "{case}");
        assert_eq!(enter(&mut universe, B, Level::arena()), Ok(()));
        step(&mut universe, 2);
    }
}

/// A cell that has used up its ids goes on without making anything more, in
/// whichever order the cells step. It never uses a number twice.
#[test]
fn a_cell_without_ids_makes_nothing_more() {
    let limit = IdKind::Entity.limit();
    let mut head = nearly_empty(0, &[]);
    let cell = head.active_cells.get_mut(&A).expect("cell A");
    cell.sources.ids.entity = EntityIds::alone(limit - 3);
    let hashes = [false, true].map(|reversed| {
        let mut universe = load(&head, &Level::arena());
        enter(&mut universe, B, Level::arena()).expect("it is stored");
        let owner = avatar(&mut universe, Seat(0));
        let bolt = shot(owner, [0.0, 0.0, 40.0], [100.0, 0.0, 0.0]);
        let made: Vec<_> = (0..10)
            .filter_map(|_| universe.spawn_bolt_in_cell(A, bolt))
            .collect();
        assert_eq!(made, [3, 2, 1].map(|before| SimId(limit - before)));
        let at = [8.0, 8.0, 40.0];
        let nobody = universe.spawn_npc_in_cell(A, "COMMONER", "n_common", at, 500, 1);
        assert_eq!(nobody, None);
        assert!(universe.spawn_bolt_in_cell(B, bolt).is_some());
        let input = TickInput::default();
        (universe.step_with_order(2, &input, 8, StepReason::Authority, reversed)).universe_hash()
    });
    assert_eq!(hashes[0], hashes[1]);
}

/// Two cells use up the last ids of the campaign (experiment E6c of the M4
/// follow-up plan). The universe goes on, and a save of it does too. Only a new
/// cell cannot start.
#[test]
fn a_universe_goes_on_without_ids() {
    let mut universe = load(&nearly_empty(20_000, &[]), &Level::arena());
    enter(&mut universe, B, Level::arena()).expect("it is stored");
    let mut made = Vec::new();
    let mut tick = 1;
    loop {
        tick += 1;
        let before = made.len();
        for cell in [A, B] {
            made.extend(volley(&mut universe, cell, 3_000));
        }
        step(&mut universe, tick);
        if made.len() == before {
            break;
        }
        assert!(made.len() < 100_000, "the ids do not run out");
    }
    assert!(made.len() > 20_000, "{}", made.len());
    assert_all_different(made);
    assert_eq!(
        [A, B].map(|cell| ids(&universe, cell).entity.left()),
        [0; 2]
    );

    let before = universe.to_head().encode();
    assert!(enter(&mut universe, C, Level::arena()).is_err());
    assert!(universe.to_head().encode() == before);
    let mut after = load(&save(&mut universe), &Level::arena());
    for tick in tick + 1..tick + 20 {
        let [before, after] = [&mut universe, &mut after].map(|one| step(one, tick));
        assert_eq!(before.universe_hash(), after.universe_hash(), "tick {tick}");
    }
}

/// Fires up to `shots` shots in `cell`, until it has no ids left. They end in
/// the next tick.
fn volley(universe: &mut Universe, cell: CellId, shots: usize) -> Vec<SimId> {
    let owner = avatar(universe, Seat(0));
    let mut bolt = shot(owner, [0.0, 0.0, 40.0], [100.0, 0.0, 0.0]);
    bolt.until_ms = 0;
    (0..shots)
        .map_while(|_| universe.spawn_bolt_in_cell(cell, bolt))
        .collect()
}

/// Fires volleys of 5,000 shots, by turns in two cells, one in each tick. Every
/// shot gets an id that no other shot had.
fn fire(volleys: u64) {
    let mut universe = universe(&arenas(&[A, B]), 1);
    step(&mut universe, 1);
    let mut seen = Seen::default();
    for at in 0..volleys {
        let cell = [A, B][at as usize % 2];
        let made = volley(&mut universe, cell, 5_000);
        assert_eq!(made.len(), 5_000, "volley {at}: a shot got no id");
        for id in made {
            seen.add(id.0);
        }
        step(&mut universe, at + 2);
    }
}

#[test]
fn every_shot_of_a_volley_has_an_id() {
    fire(20);
}

/// Experiment E6b of the M4 follow-up plan: one billion shots.
#[test]
#[ignore = "runs for up to an hour; run by hand in a release build"]
fn a_billion_shots_have_different_ids() {
    let started = std::time::Instant::now();
    fire(200_000);
    println!("done in {:.1} s", started.elapsed().as_secs_f64());
}

/// A checkpoint takes a cell back to an earlier time, but not its counters.
/// What the cell made since may be in another cell.
#[test]
fn a_checkpoint_does_not_take_back_ids() {
    for thrown_away in [false, true] {
        let mut universe = universe(&arenas(&[A, B]), 1);
        step(&mut universe, 1);
        let checkpoint = universe.checkpoint_cell(B).expect("cell B");
        let mut made = vec![commoner(&mut universe, B)];
        assert!(universe.rehome_entity(made[0], B, A));
        universe.demote_cell(B).expect("nobody is in it");
        if thrown_away {
            universe.discard_stored_cell(B).expect("nothing needs it");
            // Cell C starts with the ids that cell B gave back.
            enter(&mut universe, C, Level::arena()).expect("room for it");
        }
        (universe.restore_cell_checkpoint(&checkpoint, Level::arena())).expect("it returns");
        for cell in universe.active_cell_ids() {
            made.extend((0..5).map(|_| commoner(&mut universe, cell)));
        }
        assert_all_different(made);
    }
}

/// A cell can only be thrown away when it is stored and no other cell's frame
/// depends on it. The next cells that start get its ids, and a recording
/// repeats it.
#[test]
fn a_cell_is_thrown_away_with_its_frame_and_ids() {
    let mut live = universe(&arenas(&[A, B]), 1);
    live.add_portal(portal())
        .expect("a portal within the limits");
    step(&mut live, 1);
    let mut recording = UniverseRecording::start(&mut live);
    assert!(live.discard_stored_cell(B).is_err(), "it is active");
    let mut child = frame(C, 2);
    child.parent = Some(B);
    (live.activate_cell(C, child, Level::arena(), WorldConfig::one_seat())).expect("room for it");
    let leased = live.id_allocator().leased_end(IdKind::Entity);
    live.demote_cell(B).expect("nobody is in it");
    assert!(live.discard_stored_cell(B).is_err(), "cell C depends on it");
    live.demote_cell(C).expect("nobody is in it");
    for cell in [C, B] {
        assert_eq!(live.discard_stored_cell(cell), Ok(()));
    }
    assert_eq!(live.frames().keys().collect::<Vec<_>>(), [&A]);
    assert!(live.portals().is_empty());

    let digest = [0; 32];
    let lifecycle = vec![
        RecordedCellLifecycle::ActivateCell {
            cell: C,
            frame: child,
            digest,
        },
        RecordedCellLifecycle::DemoteCell { cell: B, digest },
        RecordedCellLifecycle::DemoteCell { cell: C, digest },
        RecordedCellLifecycle::DiscardCell { cell: C },
        RecordedCellLifecycle::DiscardCell { cell: B },
    ];
    let stepped = step(&mut live, 2);
    recording.push_tick(2, 8, TickInput::default(), lifecycle, &stepped);
    let recording = UniverseRecording::decode(&recording.encode()).expect("it reads back");
    let replayed = recording.replay(|_| Level::arena()).map(|_| ());
    assert_eq!(replayed, Ok(()));

    for cell in [B, C] {
        enter(&mut live, cell, Level::arena()).expect("room for it");
    }
    let end = live.id_allocator().leased_end(IdKind::Entity);
    assert!(end <= leased, "{end} is past {leased}");
}

/// Which numbers of one kind were given out.
#[derive(Default)]
struct Seen {
    bits: Vec<u64>,
    count: u64,
}

impl Seen {
    fn add(&mut self, id: u32) {
        let (word, bit) = (id as usize / 64, 1u64 << (id % 64));
        if self.bits.len() <= word {
            self.bits.resize(word + 1, 0);
        }
        assert_eq!(self.bits[word] & bit, 0, "id {id} was given out before");
        self.bits[word] |= bit;
        self.count += 1;
    }
}

/// Gives out a random number of ids of each kind, fewer than `most` of it.
fn make_things(rng: &mut SimRng, ids: &mut CellIds, most: [u32; 3], seen: &mut [Seen; 3]) {
    for ((kind, most), seen) in IdKind::ALL.into_iter().zip(most).zip(seen) {
        for _ in 0..rng.below(most) {
            let id = match kind {
                IdKind::Entity => ids.entity.take(),
                IdKind::Item => ids.item.take(),
                IdKind::Effect => ids.effect.take(),
            };
            seen.add(id.expect("a cell has its reserve"));
        }
    }
}

/// How many cells were started, brought back and thrown away.
#[derive(Debug, Default)]
struct Churned {
    started: u64,
    returned: u64,
    thrown_away: u64,
}

/// Brings one of 64 cells back `returns` times. A cell that is not there starts
/// anew. Each makes a random number of things in up to two ticks and leaves,
/// and one in ten is thrown away. No number is given out twice.
fn churn(seed: u64, returns: u64) -> Churned {
    const CELLS: u32 = 64;
    let rng = &mut SimRng::new(seed, 11);
    let mut allocator = CampaignIdAllocator::default();
    let mut first = CellIds::default();
    allocator.begin_sharing(&mut first, 0).expect("all is left");
    let mut cells = vec![None; CELLS as usize];
    cells[0] = Some(first);
    let mut seen: [Seen; 3] = Default::default();
    let mut churned = Churned::default();
    while churned.returned < returns {
        let at = rng.below(CELLS) as usize;
        let mut ids = if let Some(ids) = cells[at] {
            churned.returned += 1;
            ids
        } else {
            churned.started += 1;
            let mut ids = allocator.open();
            // Now and then a module needs more than a block.
            let entities = if rng.below(16) == 0 { 6_000 } else { 200 };
            make_things(rng, &mut ids, [entities, 8, 8], &mut seen);
            allocator.settle(&mut ids).expect("some are left");
            ids
        };
        for _tick in 0..rng.below(3) {
            allocator.refill(&mut ids).expect("some are left");
            make_things(rng, &mut ids, [60, 2, 8], &mut seen);
        }
        cells[at] = if rng.below(10) == 0 {
            churned.thrown_away += 1;
            allocator.give_back(&ids);
            None
        } else {
            Some(ids)
        };
        if rng.below(1_024) == 0 {
            assert_none_lost(&allocator, &cells, &seen);
        }
    }
    churned
}

/// Every leased number was given out, is in a cell or can be leased again. A
/// save keeps all of it.
fn assert_none_lost(allocator: &CampaignIdAllocator, cells: &[Option<CellIds>], seen: &[Seen; 3]) {
    for (kind, seen) in IdKind::ALL.into_iter().zip(seen) {
        let left = |ids: &CellIds| match kind {
            IdKind::Entity => ids.entity.left(),
            IdKind::Item => ids.item.left(),
            IdKind::Effect => ids.effect.left(),
        };
        let in_cells: u64 = cells.iter().flatten().map(|ids| u64::from(left(ids))).sum();
        let runs = allocator.given_back(kind).iter();
        let given_back: u64 = runs.map(|run| u64::from(run.left())).sum();
        let leased = u64::from(allocator.leased_end(kind));
        assert_eq!(seen.count + in_cells + given_back, leased, "{kind:?}");
    }
    let mut out = Writer::default();
    allocator.encode(&mut out);
    let read = CampaignIdAllocator::decode(&mut ByteReader::new("ids", &out.0));
    assert_eq!(read.as_ref(), Ok(allocator));
}

#[test]
fn no_id_is_given_out_twice() {
    for seed in 0..8 {
        let churned = churn(seed, 20_000);
        assert!(churned.thrown_away > 1_000, "{churned:?}");
    }
}

/// Experiment E6a of the M4 follow-up plan.
#[test]
#[ignore = "runs for minutes; run by hand in a release build"]
fn no_id_is_given_out_twice_in_ten_million_returns() {
    let started = std::time::Instant::now();
    let churned = churn(1, 10_000_000);
    println!("{churned:?} in {:.1} s", started.elapsed().as_secs_f64());
}
