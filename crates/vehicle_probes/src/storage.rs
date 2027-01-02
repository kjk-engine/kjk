//! Checks of universes that are saved into a database while the game goes on.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::time::Instant;

use sim::probe::{Checks, check};
use sim::{
    Command, RowChange, RowKey, Rows, RuleBook, Save, SnapshotHash, TickRate, Universe,
    UniverseHead, Written,
};
use sim_core::tables::{KeyKind, RowSize, TableSpec, Tables};
use sim_core::{CellId, SimId};
use universe_host::keeper::{self, Kept, Writer};
use universe_host::storage::{
    self, Claim, Commit, Database, DatabaseError, Files, InMemory, Players, Reason,
};

use crate::docks::ABOARD;
use crate::handoffs::Dice;
use crate::ramps::{AT_DOOR, THROUGH_DOOR, field};
use crate::travel::Trip;

/// A copy is made after so many ticks.
const COPIED_EVERY: u64 = 40;
/// The time that the game may wait for a copy, in milliseconds. A tick is 8 ms.
const MOST_WAIT_MS: f64 = 1.0;

fn text(error: impl std::fmt::Display) -> String {
    error.to_string()
}

/// What the flight of a check left.
struct Flight {
    hashes: Vec<SnapshotHash>,
    end: UniverseHead,
}

/// Two players fly from one star system to another. `after` sees the universe after each tick.
fn flight(
    mut after: impl FnMut(&mut Universe, u64) -> Result<(), String> + 'static,
) -> Result<Flight, String> {
    let mut trip = Trip::new(true)?;
    let hashes = Rc::new(RefCell::new(Vec::new()));
    let kept = Rc::clone(&hashes);
    trip.after = Some(Box::new(move |universe, step| {
        kept.borrow_mut().push(step.universe_hash());
        after(universe, step.tick)
    }));
    trip.flies_to_tatooine()?;
    trip.after = None;
    let end = trip.drive.universe.to_head();
    Ok(Flight {
        hashes: hashes.take(),
        end,
    })
}

/// What the commits of a flight were.
#[derive(Default)]
struct Sums {
    commits: u32,
    bytes: usize,
    /// The bytes of all rows, each time when a commit was made.
    whole: usize,
    kinds: BTreeMap<&'static str, u32>,
    waits_ms: Vec<f64>,
}

/// How long the game waits for each copy of the same flight, in milliseconds.
fn waits_of_a_flight() -> Result<Vec<f64>, String> {
    let waits = Rc::new(RefCell::new(Vec::new()));
    let own = Rc::clone(&waits);
    flight(move |universe, tick| {
        if tick.is_multiple_of(COPIED_EVERY) {
            let began = Instant::now();
            let _copy = universe.checkpoint();
            own.borrow_mut()
                .push(began.elapsed().as_secs_f64() * 1_000.0);
        }
        Ok(())
    })?;
    Ok(waits.take())
}

/// The rows that a database gets during a flight are always the whole universe.
fn a_flight_in_a_database() -> Result<String, String> {
    let quiet = flight(|_, _| Ok(()))?;
    let database = Rc::new(RefCell::new((
        Rows::new(),
        Written::default(),
        Sums::default(),
    )));
    let own = Rc::clone(&database);
    let watched = flight(move |universe, tick| {
        if !tick.is_multiple_of(COPIED_EVERY) {
            return Ok(());
        }
        let (rows, written, sums) = &mut *own.borrow_mut();
        let began = Instant::now();
        let copy = universe.checkpoint();
        sums.waits_ms.push(began.elapsed().as_secs_f64() * 1_000.0);
        let head = copy.finish();
        let (changes, now) = head.changes(written);
        for (key, value) in &changes {
            *sums.kinds.entry(key.kind()).or_default() += 1;
            sums.bytes += value.as_ref().map_or(0, |value| value.len());
        }
        put(rows, &changes);
        *written = now;
        sums.commits += 1;
        sums.whole += rows.values().map(|value| value.len()).sum::<usize>();
        // What the rows give is written again as the same rows.
        let (loaded, known) = UniverseHead::from_rows(rows).map_err(text)?;
        let again = loaded.changes(&known).0.len();
        let same = loaded.encode() == universe.to_head().encode();
        match same && again == 0 {
            true => Ok(()),
            false => Err(format!(
                "after the tick {tick} the rows give the same universe {same}, and {again} rows change when it is written again"
            )),
        }
    })?;
    let (_, _, sums) = &mut *database.borrow_mut();
    // The fastest of three flights counts for each copy, because other programs can slow down
    // some of them.
    for again in [waits_of_a_flight()?, waits_of_a_flight()?] {
        for (wait, other) in sums.waits_ms.iter_mut().zip(again) {
            *wait = wait.min(other);
        }
    }
    let slowest = sums.waits_ms.iter().copied().fold(0.0, f64::max);
    let same = quiet.hashes == watched.hashes && quiet.end.encode() == watched.end.encode();
    check(
        same && sums.kinds.contains_key("stored_cell") && slowest < MOST_WAIT_MS,
        format!(
            "{} commits have {} KB instead of {} KB with {:?} rows, and each gives the same universe. The game goes on in the same way {same}, and waits for a copy {slowest:.3} ms at most",
            sums.commits,
            sums.bytes / 1_000,
            sums.whole / 1_000,
            sums.kinds,
        ),
    )
}

fn put(rows: &mut Rows, changes: &[RowChange]) {
    for (key, value) in changes {
        match value {
            Some(value) => rows.insert(key.clone(), Arc::clone(value)),
            None => rows.remove(key),
        };
    }
}

fn spec(mod_id: &str, name: &str, max_rows: u32) -> TableSpec {
    TableSpec {
        mod_id: mod_id.to_string(),
        name: name.to_string(),
        key: KeyKind::U64,
        value: RowSize::Most(1_024),
        max_rows,
    }
}

/// All rows of all tables.
fn all_of(tables: &Tables) -> Vec<(String, Vec<u8>, Vec<u8>)> {
    let tables = tables.filled();
    tables
        .flat_map(|table| {
            let name = format!("{}/{}", table.mod_id(), table.name());
            (table.from(&[])).map(move |(key, value)| (name.clone(), key.into(), value.into()))
        })
        .collect()
}

/// The campaign tables of mods are written row by row.
fn tables() -> Result<String, String> {
    let trip = Trip::new(false)?;
    let mut universe = trip.drive.universe;
    let specs = [
        spec("probe.a", "prices", 400),
        spec("probe.a", "stock", 50),
        spec("probe.b", "prices", 20_000),
    ];
    let mut now = Tables::declared(&Tables::default(), &specs);
    let mut dice = Dice(0x7AB1_E500);
    let mut head = universe.to_head();
    let (mut rows, mut written) = (Rows::new(), Written::default());
    let (mut changed, mut most) = (0, 0);
    for round in 0..120 {
        // Now and then a table loses all its rows.
        if round % 30 == 29 {
            let nth = dice.below(3);
            let table = now.table(nth).ok_or("no table")?;
            let keys: Vec<Vec<u8>> = (table.from(&[])).map(|(key, _)| key.to_vec()).collect();
            for key in keys {
                now.remove(nth, &key).map_err(|why| format!("{why:?}"))?;
            }
        }
        for _ in 0..dice.below(60) {
            let nth = dice.below(3);
            let key = (dice.below([400, 50, 20_000][nth]) as u64).to_be_bytes();
            let done = match dice.below(4) {
                0 => now.remove(nth, &key).map(drop),
                _ => now.set(nth, &key, &vec![round as u8; 1 + dice.below(1_000)]),
            };
            done.map_err(|why| format!("{why:?}"))?;
        }
        head.mod_tables = now.clone();
        let (changes, after) = head.changes(&written);
        written = after;
        put(&mut rows, &changes);
        changed += changes.len();
        most = most.max(changes.len());
        let (loaded, _) = UniverseHead::from_rows(&rows).map_err(text)?;
        if all_of(&loaded.mod_tables) != all_of(&now) {
            return Err(format!("other rows after the round {round}"));
        }
    }
    let whole = all_of(&now).len();
    // The largest tables that mods can have.
    let large = [
        spec("probe.c", "large", 16_000),
        spec("probe.d", "large", 16_000),
    ];
    let mut full = Tables::declared(&Tables::default(), &large);
    for nth in 0..32_000u64 {
        let key = (nth / 2).to_be_bytes();
        let done = full.set((nth % 2) as usize, &key, &[nth as u8; 1_000]);
        done.map_err(|why| format!("{why:?}"))?;
    }
    head.mod_tables = full.clone();
    let mut saved = Vec::new();
    for (nth, key) in [(0, 5u64), (1, 9_000), (1, 15_999)] {
        let (_, before) = head.changes(&Written::default());
        full.set(nth, &key.to_be_bytes(), b"new")
            .map_err(|why| format!("{why:?}"))?;
        head.mod_tables = full.clone();
        let began = Instant::now();
        let changes = head.changes(&before).0;
        saved.push((changes.len(), began.elapsed().as_secs_f64() * 1_000.0));
    }
    let one_each = saved.iter().all(|(rows, _)| *rows == 1);
    // The levels and the tables of the running universe are not touched.
    universe.checkpoint();
    check(
        one_each && most < 80 + whole,
        format!(
            "120 rounds changed {changed} rows, {whole} rows are left, and the rows were right after each. With 32 MB of tables the rows and milliseconds for one change are {saved:.1?}"
        ),
    )
}

/// A folder for one check, which is gone afterwards.
struct Scratch(PathBuf);

impl Scratch {
    fn new(name: &str) -> Result<Self, String> {
        let own = format!("kjk-storage-{name}-{}", std::process::id());
        let at = std::env::temp_dir().join(own);
        let _ = std::fs::remove_dir_all(&at);
        std::fs::create_dir_all(&at).map_err(text)?;
        Ok(Self(at))
    }

    /// The files of the universe 1, by their names.
    fn files(&self) -> Result<Vec<String>, String> {
        let mut names = Vec::new();
        for entry in std::fs::read_dir(self.0.join("universe-1")).map_err(text)? {
            let name = entry.map_err(text)?.file_name();
            names.push(name.to_string_lossy().into_owned());
        }
        names.sort();
        Ok(names)
    }

    fn file(&self, name: &str) -> PathBuf {
        self.0.join("universe-1").join(name)
    }

    /// The first half of a file is still there.
    fn damage(&self, name: &str) -> Result<(), String> {
        let at = self.file(name);
        let bytes = std::fs::read(&at).map_err(text)?;
        std::fs::write(&at, &bytes[..bytes.len() / 2]).map_err(text)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn copy_folder(from: &Path, to: &Path) -> Result<(), String> {
    std::fs::create_dir_all(to).map_err(text)?;
    for entry in std::fs::read_dir(from).map_err(text)? {
        let entry = entry.map_err(text)?;
        let to = to.join(entry.file_name());
        match entry.file_type().map_err(text)?.is_dir() {
            true => copy_folder(&entry.path(), &to)?,
            false => drop(std::fs::copy(entry.path(), to).map_err(text)?),
        }
    }
    Ok(())
}

/// Commits with rows that are made up, and what the rows are after each.
struct Made {
    claim: Claim,
    dice: Dice,
    rows: Rows,
    /// The rows after each commit.
    past: BTreeMap<u64, Rows>,
}

impl Made {
    fn new(claim: Claim, seed: u64) -> Self {
        let rows = claim.rows.clone();
        Self {
            past: [(claim.number, rows.clone())].into(),
            claim,
            dice: Dice(seed),
            rows,
        }
    }

    fn next(&mut self) -> Commit {
        let mut changes = Vec::new();
        for _ in 0..=self.dice.below(6) {
            let key = match self.dice.below(12) {
                0 => RowKey::Head,
                nth => RowKey::Cell(CellId(nth as u32)),
            };
            if changes.iter().any(|(other, _)| *other == key) {
                continue;
            }
            let is_gone = self.rows.contains_key(&key) && self.dice.below(4) == 0;
            let value = vec![self.dice.below(256) as u8; self.dice.below(3_000)];
            changes.push((key, (!is_gone).then(|| value.into())));
        }
        put(&mut self.rows, &changes);
        self.claim.number += 1;
        self.past.insert(self.claim.number, self.rows.clone());
        Commit {
            universe: 1,
            number: self.claim.number,
            term: self.claim.term,
            tick: self.claim.number * 30,
            time_ms: self.claim.number * 240,
            reasons: vec![Reason::of_server("probe")],
            guests: Vec::new(),
            gone: Vec::new(),
            is_whole: false,
            changes,
        }
    }
}

/// A server that starts again finds what it had, also when the last file is damaged.
fn a_folder() -> Result<String, String> {
    let scratch = Scratch::new("folder")?;
    let mut files = Files::open(&scratch.0).map_err(text)?.with_states(10);
    let mut made = Made::new(files.claim(1).map_err(text)?, 0xF01D);
    let (mut starts, mut damaged) = (0, 0);
    let elsewhere = Scratch::new("folder-copy")?;
    for nth in 0..140 {
        let commit = made.next();
        files.commit(&commit).map_err(text)?;
        if nth % 9 == 4 {
            // The process stops here, and another one starts.
            let mut other = Files::open(&scratch.0).map_err(text)?.with_states(10);
            let claim = other.claim(1).map_err(text)?;
            if claim.rows != made.rows || !claim.notes.is_empty() {
                return Err(format!("another state after the commit {}", commit.number));
            }
            files = other;
            made.past.insert(claim.number, made.rows.clone());
            made.claim = claim;
            starts += 1;
        }
        if nth % 7 == 3 {
            // The computer lost its power while it wrote the last file.
            let _ = std::fs::remove_dir_all(&elsewhere.0);
            copy_folder(&scratch.0, &elsewhere.0)?;
            let all = elsewhere.files()?;
            let is_commit = |name: &&String| name.ends_with(".commit");
            let last = all.iter().rfind(is_commit);
            let has_state = all.iter().any(|name| {
                name.starts_with(&format!("{:012}-", made.claim.number)) && name.ends_with("state")
            });
            elsewhere.damage(last.ok_or("no commit")?)?;
            let mut other = Files::open(&elsewhere.0).map_err(text)?;
            let claim = other.claim(1).map_err(text)?;
            // The state after this commit has the same rows.
            let number = made.claim.number - u64::from(!has_state);
            let is_noted = claim.notes.len() == usize::from(!has_state);
            if made.past.get(&number) != Some(&claim.rows) || !is_noted {
                return Err(format!(
                    "a damaged commit {} gives something else: {:?}",
                    made.claim.number, claim.notes
                ));
            }
            damaged += 1;
        }
    }
    let states = files.states(1).map_err(text)?;
    let kept = scratch.files()?.len();
    // The newest whole state is damaged. The one before it is as good.
    let _ = std::fs::remove_dir_all(&elsewhere.0);
    copy_folder(&scratch.0, &elsewhere.0)?;
    let newest = (elsewhere.files()?.into_iter()).rfind(|name| name.ends_with(".state"));
    elsewhere.damage(&newest.ok_or("no state")?)?;
    let older = Files::open(&elsewhere.0).map_err(text)?;
    let older = older.look(1, None).map_err(text)?;
    let older = (older.rows == made.rows, older.notes.len());
    // A commit in the middle is missing. That must not go by unnoticed.
    let _ = std::fs::remove_dir_all(&elsewhere.0);
    copy_folder(&scratch.0, &elsewhere.0)?;
    let newest = states.last().copied().unwrap_or(0);
    let mut files_after: Vec<String> = (elsewhere.files()?.into_iter())
        .filter(|name| name.ends_with(".commit"))
        .filter(|name| {
            let number = name
                .split('-')
                .next()
                .and_then(|number| number.parse().ok());
            number.is_some_and(|number: u64| number > newest)
        })
        .collect();
    files_after.pop();
    let missing = files_after.pop().ok_or("too few commits after the state")?;
    std::fs::remove_file(elsewhere.file(&missing)).map_err(text)?;
    let gap = Files::open(&elsewhere.0).map_err(text)?;
    let gap = gap.look(1, None).map(|claim| claim.number);
    // Somebody goes back to an older state.
    let back = states[0];
    files.go_back(1, back).map_err(text)?;
    let again = files.claim(1).map_err(text)?;
    let went_back = Some(&again.rows) == made.past.get(&back);
    check(
        states.len() == 5 && kept < 60 && older == (true, 1) && gap.is_err() && went_back,
        format!(
            "{starts} new starts and {damaged} damaged files. {kept} files are left after 140 commits, with the states {states:?}. Without the newest state {older:?}, with a commit missing {gap:?}, and it goes back to {back} {went_back}"
        ),
    )
}

/// A process that hung cannot write over the work of the one that took its place.
fn two_processes() -> Result<String, String> {
    let scratch = Scratch::new("two")?;
    let open = || Files::open(&scratch.0).map_err(text);
    let (mut first, mut second) = (open()?, open()?);
    let mut old = Made::new(first.claim(1).map_err(text)?, 1);
    for _ in 0..4 {
        first.commit(&old.next()).map_err(text)?;
    }
    let taken = second.claim(1).map_err(text)?;
    let same = taken.rows == old.rows;
    let mut new = Made::new(taken, 2);
    let late = old.next();
    let refused = first.commit(&late);
    second.commit(&new.next()).map_err(text)?;
    // It had looked before the other one came, and writes only now. Its file has the same
    // number as that of the other one.
    let name = format!("{:012}-{1}-{1}.commit", late.number, late.term);
    std::fs::write(scratch.file(&name), late.to_bytes()).map_err(text)?;
    let further = Commit {
        number: late.number + 1,
        ..old.next()
    };
    let name = format!("{:012}-{1}-{1}.commit", further.number, further.term);
    std::fs::write(scratch.file(&name), further.to_bytes()).map_err(text)?;
    second.commit(&new.next()).map_err(text)?;
    let found = open()?.claim(1).map_err(text)?;
    let ignored = found.rows == new.rows;
    // Many ask at the same time, and each gets a term of its own.
    let mut terms: Vec<u64> = Vec::new();
    for _ in 0..25 {
        let some: Vec<u64> = std::thread::scope(|scope| {
            let ask = || Files::open(&scratch.0)?.claim(1).map(|claim| claim.term);
            let threads: Vec<_> = (0..8).map(|_| scope.spawn(ask)).collect();
            let terms = threads.into_iter().filter_map(|thread| thread.join().ok());
            terms.filter_map(Result::ok).collect()
        });
        terms.extend(some);
        let next = open()?.claim(1).map_err(text)?;
        if next.rows != new.rows {
            return Err("the rows changed when many asked at the same time".to_string());
        }
    }
    terms.sort_unstable();
    let asked = terms.len();
    terms.dedup();
    let last = open()?.claim(1).map_err(text)?;
    check(
        same && refused == Err(DatabaseError::Superseded)
            && ignored
            && terms.len() == asked
            && last.rows == new.rows,
        format!(
            "the second process has the same rows {same}, the first one gets {refused:?}, and its late files do not count {ignored}. {asked} of 200 that asked, always 8 at the same time, got {} terms, and the rows are the same afterwards {}",
            terms.len(),
            last.rows == new.rows
        ),
    )
}

/// A database that fails for a while, and that sometimes has a commit without saying so.
struct Unsure {
    database: Arc<std::sync::Mutex<InMemory>>,
    nth: u32,
}

impl Database for Unsure {
    fn claim(&mut self, universe: u16) -> Result<Claim, DatabaseError> {
        self.database.claim(universe)
    }

    fn commit(&mut self, commit: &Commit) -> Result<(), DatabaseError> {
        self.nth += 1;
        let failed = Err(DatabaseError::Failed("no answer".to_string()));
        match self.nth % 5 {
            2 => failed,
            4 => self.database.commit(commit).and(failed),
            _ => self.database.commit(commit),
        }
    }
}

/// Nothing is lost when a commit fails, or when only the answer to it is lost.
fn commits_that_fail() -> Result<String, String> {
    let database: Arc<std::sync::Mutex<InMemory>> = Arc::default();
    let mut own = Unsure {
        database: Arc::clone(&database),
        nth: 0,
    };
    let claim = own.claim(0).map_err(text)?;
    let writer = Rc::new(RefCell::new((
        Writer::new(Box::new(own), 0, &claim, None),
        [0u32; 2],
    )));
    let (used, look) = (Rc::clone(&writer), Arc::clone(&database));
    flight(move |universe, tick| {
        if !tick.is_multiple_of(COPIED_EVERY) {
            return Ok(());
        }
        let (writer, counts) = &mut *used.borrow_mut();
        match writer.write(universe.checkpoint(), Players::default(), Vec::new()) {
            Kept::Written(_) => counts[0] += 1,
            Kept::Failed { .. } => {
                counts[1] += 1;
                return Ok(());
            }
            Kept::Superseded => return Err("nobody else has the universe".to_string()),
        }
        // A copy of the database, so that the claim of this look does not count.
        let mut look = look.lock().map_err(text)?.clone();
        let claim = look.claim(0).map_err(text)?;
        let (head, _) = (keeper::load(&claim).map_err(text)?).ok_or("no universe")?;
        match head.encode() == universe.to_head().encode() {
            true => Ok(()),
            false => Err(format!("another universe after the tick {tick}")),
        }
    })?;
    let [written, failed] = writer.borrow().1;
    // A commit that is damaged on its way is not taken.
    let mut bytes = Made::new(Claim::default(), 3).next().to_bytes();
    let whole = Commit::from_bytes(&bytes).is_ok();
    bytes[30] ^= 1;
    let damaged = Commit::from_bytes(&bytes).is_err();
    let mut rows = Rows::new();
    let commit = Made::new(Claim::default(), 4).next();
    storage::apply(&mut rows, &commit);
    check(
        written > 20 && failed > 10 && whole && damaged && !rows.is_empty(),
        format!(
            "{written} commits were written and {failed} failed, and after each one that was written the database had the whole universe. A damaged commit is refused {damaged}"
        ),
    )
}

/// One player stands in an area and the other one flies the ship there. The game is saved. Then a
/// lobby changes the world of the save: a third player can join, and the party has more credits.
/// The universe goes on with this world, and the ship still has its inside and its pilot.
fn a_new_party() -> Result<String, String> {
    let mut trip = Trip::landed(field()?)?;
    trip.walks(AT_DOOR)?;
    let (area, _) = trip.walks(THROUGH_DOOR)?;
    trip.reload()?;
    let universe = &mut trip.drive.universe;
    let rules = Arc::new(RuleBook::defaults());
    let numbers = |universe: &mut Universe| -> Vec<SimId> {
        let mut all = Vec::new();
        for id in universe.active_cell_ids() {
            let cell = universe.cell_mut(id).map(|cell| cell.snapshot().entities);
            all.extend(cell.into_iter().flatten().map(|entity| entity.id));
        }
        all
    };
    let before = numbers(universe);
    let cell = universe.cell_mut(area).ok_or("the area does not run")?;
    let world = cell.sim_mut();
    let (tick, level) = (world.tick(), world.level().clone());
    let mut save = Save {
        hz: TickRate::default().hz(),
        level: level.id(),
        script: world.script_state().clone(),
        snapshot: world.snapshot(),
        stances: world.stance_ids(),
        power_labels: world.power_labels(),
        feat_labels: world.feat_labels(),
        mods: world.saved_mods(),
    };
    save.script.gold += 77;
    let gold = save.script.gold;
    let world = save.world_with_rules(&level, 3, Some(tick), rules)?;
    universe.put_world(area, world)?;
    trip.fly(Command::default(), 1.0)?;
    trip.is_steered()?;
    let universe = &mut trip.drive.universe;
    let after = numbers(universe);
    let once: BTreeSet<SimId> = after.iter().copied().collect();
    let golds: Vec<i32> = (universe.active_cell_ids().into_iter())
        .filter_map(|id| Some(universe.cell(id)?.sim().script_state().gold))
        .collect();
    let seats = (universe.cell_mut(area)).map(|cell| cell.snapshot().seats());
    let all_there = before.iter().all(|id| once.contains(id));
    // The second player gets back into the ship.
    trip.walks([23.0, 9.0])?;
    let (home, _) = trip.walks([23.0, 3.5])?;
    check(
        all_there
            && once.len() == after.len()
            && golds.iter().all(|own| *own == gold)
            && golds.len() == 2
            && seats == Some(3)
            && home == ABOARD,
        format!(
            "{} characters and ships before and {} after it, each with a number of its own: {}. The areas have {golds:?} credits and room for {seats:?} players. The second player got back into the ship: {}",
            before.len(),
            after.len(),
            once.len() == after.len(),
            home == ABOARD
        ),
    )
}

pub fn probes() -> Checks {
    vec![
        ("a new party in a saved universe", a_new_party()),
        ("a flight in a database", a_flight_in_a_database()),
        ("the tables of mods in a database", tables()),
        ("a database in a folder", a_folder()),
        ("two processes with one universe", two_processes()),
        ("commits that fail", commits_that_fail()),
    ]
}
