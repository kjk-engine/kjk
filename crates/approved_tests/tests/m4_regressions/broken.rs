//! Files of a universe that somebody changed or that got damaged. Each one is
//! an error, or it is a universe that can go on.

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::ops::Range;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;

use sim::rng::SimRng;
use sim::universe_stash::MAX_CELL_BYTES;
use sim::{
    CampaignIntent, CellParts, Level, PACK_FORMAT, PACK_OLDEST, PortalSpec, SAVE_FORMAT,
    SAVE_OLDEST, SNAPSHOT_FORMAT, SNAPSHOT_OLDEST, Seat, Snapshot, StashedCellEntry, Universe,
    UniverseHead, UniverseLoadPolicy, UniverseMode,
};

use crate::ids::enter;
use crate::{A, B, C, avatar, commoner, library, portal, save, snapshot, step, universe};

/// Notes the largest piece of memory that a thread asked for.
struct Noting;

thread_local! {
    static LARGEST: Cell<usize> = const { Cell::new(0) };
}

fn note(bytes: usize) {
    LARGEST.with(|largest| largest.set(largest.get().max(bytes)));
}

// SAFETY: all of the work is the system allocator's. A thread-local number
// without a destructor needs no memory of its own.
unsafe impl GlobalAlloc for Noting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        note(layout.size());
        unsafe { System.alloc(layout) }
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        note(layout.size());
        unsafe { System.alloc_zeroed(layout) }
    }

    unsafe fn dealloc(&self, at: *mut u8, layout: Layout) {
        unsafe { System.dealloc(at, layout) }
    }

    unsafe fn realloc(&self, at: *mut u8, layout: Layout, bytes: usize) -> *mut u8 {
        note(bytes);
        unsafe { System.realloc(at, layout, bytes) }
    }
}

#[global_allocator]
static NOTING: Noting = Noting;

/// What `work` returns, and the largest piece of memory that this thread asked
/// for meanwhile.
fn largest_piece<T>(work: impl FnOnce() -> T) -> (T, usize) {
    LARGEST.set(0);
    let result = work();
    (result, LARGEST.get())
}

fn ground() -> Level {
    approved_tests::proving_ground().with_scripts(library())
}

/// A universe with a bit of everything: a player in each of the cells A and B, a
/// character of A in B, a portal, a global, and the stored cell C with a
/// character in it.
fn saved() -> UniverseHead {
    let mut universe = universe(&[A, B, C].map(|cell| (cell, ground())), 2);
    universe
        .add_portal(portal())
        .expect("a portal within the limits");
    step(&mut universe, 1);
    let guest = avatar(&mut universe, Seat(1));
    let [walker, sleeper] = [A, A].map(|cell| commoner(&mut universe, cell));
    for (who, to) in [(guest, B), (walker, B), (sleeper, C)] {
        assert!(universe.rehome_entity(who, A, to));
    }
    assert!(universe.queue_cell_intent(A, CampaignIntent::GoldDelta(75)));
    for tick in 2..20 {
        step(&mut universe, tick);
    }
    universe.demote_cell(C).expect("nobody is in it");
    save(&mut universe)
}

/// The universe that `file` has in it, or why it has none.
fn read(file: &[u8]) -> Result<Universe, String> {
    let head = UniverseHead::decode(file).map_err(|error| error.to_string())?;
    let outcome = Universe::from_head(&head, |_| ground(), UniverseLoadPolicy::default());
    let mut universe = outcome.map_err(|error| error.to_string())?.universe;
    universe.set_threads(1);
    Ok(universe)
}

/// A stored cell with other content, whose checksum fits.
fn repacked(entry: &StashedCellEntry, change: impl FnOnce(&mut Vec<u8>)) -> StashedCellEntry {
    let packed = &entry.compressed_bytes;
    let mut raw = lz4_flex::decompress_size_prepended(packed).expect("it unpacks");
    change(&mut raw);
    StashedCellEntry {
        compressed_bytes: lz4_flex::compress_prepend_size(&raw).into(),
        digest: *blake3::hash(&raw).as_bytes(),
        ..entry.clone()
    }
}

/// Where an active cell is in a file.
struct ActiveCell {
    all: Range<usize>,
    digest: Range<usize>,
}

impl ActiveCell {
    /// How many bytes [`CellParts::encode`] writes before the cell: the magic, the
    /// format and the three numbers of the formats inside.
    const HEADER: usize = 20;

    /// The active cells of `file`, which is `head` as bytes.
    fn all(file: &[u8], head: &UniverseHead) -> Vec<Self> {
        let parts = head.active_cells.values();
        parts.map(|parts| Self::find(file, parts)).collect()
    }

    fn find(file: &[u8], parts: &CellParts) -> Self {
        let place = |file: &[u8], part: &[u8]| {
            let at = file.windows(part.len()).position(|bytes| bytes == part);
            let at = at.expect("the file has it");
            at..at + part.len()
        };
        let all = place(file, &parts.encode()[Self::HEADER..]);
        let digest = place(&file[all.clone()], &parts.digest);
        Self {
            digest: all.start + digest.start..all.start + digest.end,
            all,
        }
    }

    /// Writes the checksum of what is there now.
    fn repair(&self, file: &mut [u8]) {
        let mut hasher = blake3::Hasher::new();
        hasher.update(&file[self.all.start..self.digest.start]);
        hasher.update(&file[self.digest.end..self.all.end]);
        file[self.digest.clone()].copy_from_slice(hasher.finalize().as_bytes());
    }
}

/// Changes one to four bytes or numbers of `bytes`.
fn damage(rng: &mut SimRng, bytes: &mut [u8]) {
    const NUMBERS: [u32; 8] = [0, 1, 2, 255, 1 << 16, 1 << 30, i32::MAX as u32, u32::MAX];
    const FLOATS: [f32; 6] = [
        f32::NAN,
        f32::INFINITY,
        f32::NEG_INFINITY,
        1e30,
        -1e6,
        1e-40,
    ];
    for _ in 0..=rng.below(4) {
        let at = rng.below(bytes.len() as u32) as usize;
        let pick = rng.below(8) as usize;
        let new = match rng.below(5) {
            0 => vec![rng.below(256) as u8],
            1 => vec![bytes[at] ^ (1 << pick)],
            2 => NUMBERS[pick].to_le_bytes().to_vec(),
            3 => FLOATS[pick % FLOATS.len()].to_le_bytes().to_vec(),
            _ => (u64::MAX >> (pick * 8)).to_le_bytes().to_vec(),
        };
        for (old, new) in bytes[at..].iter_mut().zip(new) {
            *old = new;
        }
    }
}

#[test]
fn a_damaged_file_is_an_error_or_a_universe() {
    damaged_files(1_500);
}

#[test]
#[ignore = "takes minutes"]
fn many_damaged_files_are_errors_or_universes() {
    damaged_files(100_000);
}

/// So many damaged files whose checksums somebody repaired. None stops the
/// program, none asks for much memory, and what loads can take 10 steps.
fn damaged_files(files: u64) {
    let head = saved();
    let file = head.encode();
    let cells = ActiveCell::all(&file, &head);
    let stored = head.stashed.get(&C).expect("C is stored");
    // Each part gets as many changes as any other, however long it is.
    let mut parts = vec![
        0..cells[0].all.start,
        cells[cells.len() - 1].all.end..file.len(),
    ];
    for cell in &cells {
        parts.extend([
            cell.all.start..cell.digest.start,
            cell.digest.end..cell.all.end,
        ]);
    }
    let mut loaded = 0;
    let mut wrong = Vec::new();
    for seed in 0..files {
        let rng = &mut SimRng::new(seed, 11);
        let part = rng.below(parts.len() as u32 + 1) as usize;
        let damaged = if let Some(part) = parts.get(part) {
            let mut file = file.clone();
            damage(rng, &mut file[part.clone()]);
            for cell in &cells {
                cell.repair(&mut file);
            }
            file
        } else {
            let mut head = head.clone();
            head.stashed
                .insert(repacked(stored, |raw| damage(rng, raw)));
            head.encode()
        };
        let run = || {
            let Ok(mut universe) = read(&damaged) else {
                return false;
            };
            // C comes back, or it stays where it is.
            let _ = enter(&mut universe, C, ground());
            let now = universe.campaign().clock.tick;
            for tick in 1..=10 {
                step(&mut universe, now.wrapping_add(tick));
            }
            true
        };
        let (result, bytes) = largest_piece(|| catch_unwind(AssertUnwindSafe(run)));
        match result {
            Ok(went_on) => loaded += u64::from(went_on),
            Err(_) => wrong.push(format!("file {seed}, part {part}: a panic")),
        }
        if bytes > MAX_CELL_BYTES {
            wrong.push(format!("file {seed}, part {part}: {bytes} bytes at once"));
        }
    }
    println!("{loaded} of {files} damaged files loaded and went on");
    assert!(wrong.is_empty(), "{} files: {wrong:#?}", wrong.len());
    assert!((files / 20..files).contains(&loaded), "{loaded} loaded");
}

/// One of 100,000 damaged files had a character under a slowing power of level
/// 255, for which the rules have no numbers.
#[test]
fn a_slowing_power_has_a_level_that_the_rules_know() {
    let mut universe = universe(&[(A, ground())], 1);
    let walker = commoner(&mut universe, A);
    for (level, known) in [(0, true), (3, true), (4, false), (255, false)] {
        let mut cell = snapshot(&mut universe, A);
        let walker = cell.entities.iter_mut().find(|one| one.id == walker);
        let fighter = walker.and_then(|one| one.fighter.as_mut());
        fighter.expect("it fights").effects.slowed = (level, 60_000);
        assert_eq!(Snapshot::decode(&cell.encode()).is_ok(), known, "{level}");
    }
}

/// What no universe can have is refused, and the error says what it is.
#[test]
fn a_file_that_does_not_fit_is_refused() {
    type Change = fn(&mut UniverseHead);
    fn portal_with(change: fn(&mut PortalSpec)) -> sim::Portal {
        let mut spec = portal();
        change(&mut spec);
        sim::Portal::new(spec)
    }
    fn cells(limit: u16) -> UniverseMode {
        UniverseMode::MultiCell {
            max_active_cells: limit,
        }
    }
    let good = saved();
    let cases: [(&str, Change); 15] = [
        ("cells", |head| head.mode = cells(0)),
        ("cells", |head| head.mode = cells(1)),
        ("cells", |head| head.mode = cells(300)),
        ("cells", |head| head.mode = UniverseMode::SingleCell),
        ("run of ids", |head| {
            let ids = head.active_cells[&A].sources;
            head.active_cells.get_mut(&B).expect("B").sources = ids;
        }),
        ("run of ids", |head| {
            let mut stored = head.stashed.remove(&C).expect("C");
            stored.sources = head.active_cells[&A].sources;
            head.stashed.insert(stored);
        }),
        ("run of ids", |head| {
            // The one of a universe that has started no other cell.
            head.id_allocator = universe(&[(A, ground())], 1).id_allocator().clone();
        }),
        ("frame", |head| {
            head.frames.insert(sim::CellId(9), head.frames[&A]);
        }),
        ("active cell", |head| {
            let again = head.active_cells[&A].clone();
            head.active_cells.insert(sim::CellId(9), again);
        }),
        ("active cell", |head| {
            let mut again = head.stashed.get(&C).expect("C").clone();
            again.cell_id = A;
            head.stashed.insert(again);
        }),
        ("origin", |head| {
            head.frames.get_mut(&B).expect("B").origin_mm[1] = 1 << 60
        }),
        ("origin", |head| {
            let mut stored = head.stashed.remove(&C).expect("C");
            stored.frame.origin_mm[2] = i64::MIN;
            head.stashed.insert(stored);
        }),
        ("portal", |head| {
            head.portals = vec![portal_with(|spec| spec.a_to_b_min_units[0] = f32::NAN)];
        }),
        ("portal", |head| {
            head.portals = vec![portal_with(|spec| spec.b_to_a_max_units[2] = f32::INFINITY)];
        }),
        ("portal", |head| {
            head.portals = vec![portal_with(|spec| spec.band_half_depth_units = 1e30)];
        }),
    ];
    assert!(read(&good.encode()).is_ok());
    for (number, (what, change)) in cases.into_iter().enumerate() {
        let mut head = good.clone();
        change(&mut head);
        let mut file = head.encode();
        for cell in ActiveCell::all(&file, &head) {
            cell.repair(&mut file);
        }
        let error = read(&file).err();
        let error = error.unwrap_or_else(|| panic!("case {number}, {what}: it loads"));
        println!("{number}: {error}");
        assert!(error.contains(what), "case {number}: {error}");
    }

    // The stored cells are the last thing in the file.
    let mut without = good.clone();
    without.stashed = Default::default();
    let (file, before) = (good.encode(), without.encode().len());
    let mut twice = [&file[..], &file[before..]].concat();
    twice[before - 4] = 2;
    let error = read(&twice).err().expect("a stored cell is there twice");
    assert!(error.contains("stored cell"), "{error}");
}

/// A stored cell that says that it is huge is not unpacked.
#[test]
fn a_stored_cell_has_a_limit_for_its_size() {
    let mut head = saved();
    let mut stored = head.stashed.remove(&C).expect("C is stored");
    for size in [MAX_CELL_BYTES + 1, u32::MAX as usize] {
        let mut packed = stored.compressed_bytes.to_vec();
        packed[..4].copy_from_slice(&(size as u32).to_le_bytes());
        stored.compressed_bytes = Arc::from(packed);
        head.stashed.insert(stored.clone());
        let mut universe = read(&head.encode()).expect("nobody unpacks it yet");
        let (entered, bytes) = largest_piece(|| enter(&mut universe, C, ground()));
        let error = entered.expect_err("it is too large");
        assert!(error.contains(&MAX_CELL_BYTES.to_string()), "{error}");
        assert!(bytes < 1 << 20, "{bytes} bytes for an error");
        // The others go on without it.
        step(&mut universe, 20);
    }
}

/// Every file says in which formats its cells and scripts are. A number that
/// this build does not know is an error, and an older one is read as such.
#[test]
fn every_file_names_its_formats() {
    let head = saved();
    let file = head.encode();
    let parts = head.active_cells[&A].encode();
    let stored = head.stashed.get(&C).expect("C is stored");
    let packed = &stored.compressed_bytes;
    let raw = lz4_flex::decompress_size_prepended(packed).expect("it unpacks");
    let formats = [
        (SAVE_OLDEST, SAVE_FORMAT),
        (SNAPSHOT_OLDEST, SNAPSHOT_FORMAT),
        (PACK_OLDEST, PACK_FORMAT),
    ];
    type Reads<'a> = &'a dyn Fn(&[u8]) -> bool;
    let files: [(&str, &[u8], usize, Reads); 3] = [
        ("a universe", &file, 8, &|file| read(file).is_ok()),
        ("a checkpoint", &parts, 8, &|file| {
            CellParts::decode(file).is_ok_and(|parts| parts.decode_state().is_ok())
        }),
        ("a stored cell", &raw, 0, &|file| {
            repacked(stored, |raw| *raw = file.to_vec())
                .decompress()
                .is_ok()
        }),
    ];
    for (name, file, start, reads) in files {
        assert!(reads(file), "{name}");
        for (index, (oldest, newest)) in formats.into_iter().enumerate() {
            let place = start + index * 4..start + index * 4 + 4;
            assert_eq!(file[place.clone()], newest.to_le_bytes(), "{name}, {index}");
            let with = |number: u32| {
                let mut file = file.to_vec();
                file[place.clone()].copy_from_slice(&number.to_le_bytes());
                reads(&file)
            };
            assert!(
                ![0, oldest - 1, newest + 1, u32::MAX].into_iter().any(with),
                "{name}, {index}"
            );
            // The bytes of today do not fit an old format of saves and snapshots.
            assert!(
                index == 2 || !with(oldest),
                "{name}, {index}: the number is not used"
            );
        }
    }
}
