//! What a server writes into its database.
//!
//! The simulation never talks to a database. The host copies a universe between two ticks and
//! gives what is different from the last time to a [`Database`] as one [`Commit`]. The database
//! writes all of the commit or nothing, so what it has is always the state after one tick. A
//! project with an SQL server implements the trait for it. [`Files`] keeps the commits in a
//! folder and needs no other program.
//!
//! Only one process may write a universe. Each process that starts one asks for it with
//! [`Database::claim`] and gets a new term. From then on the database refuses the commits of
//! every earlier term ([`DatabaseError::Superseded`]). A process that hung for a while and goes
//! on can therefore never write over the work of the one that took its place.

use std::collections::BTreeMap;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

use net::session::SeatKey;
use sim::{RowChange, Rows, Seat, SimId};

mod bytes;

/// Something that has to be in the database soon.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reason {
    /// The tick after which it was so.
    pub tick: u64,
    /// What happened, for example `space.dock.granted` or `player.left`.
    pub what: String,
    /// The ships and characters that it is about.
    pub who: Vec<SimId>,
    /// The player, when it is about one.
    pub seat: Option<Seat>,
}

impl Reason {
    /// Something that the server did itself.
    pub fn of_server(what: impl Into<String>) -> Self {
        Self {
            tick: 0,
            what: what.into(),
            who: Vec::new(),
            seat: None,
        }
    }
}

/// A player who has a seat. The seat is kept for whoever has the token with this key
/// (`net::session::server::Server::reserve`). Nobody can find the token with the key.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Guest {
    pub seat: Seat,
    pub key: SeatKey,
}

/// A player who went to another universe of the server with a ship. When the server starts again,
/// it can still tell the player where their character is, and gives them no new one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Gone {
    /// The seat that the player had.
    pub seat: Seat,
    pub key: SeatKey,
    /// The other universe.
    pub to: u16,
}

/// The players that a save knows.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Players {
    pub guests: Vec<Guest>,
    pub gone: Vec<Gone>,
}

/// What a universe is after a tick. Usually it is the difference from the commit before.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Commit {
    /// Which universe of the server it is.
    pub universe: u16,
    /// The commits of a universe have the numbers 1, 2, 3 and so on.
    pub number: u64,
    /// The term of the process that writes it ([`Claim::term`]).
    pub term: u64,
    pub tick: u64,
    pub time_ms: u64,
    pub reasons: Vec<Reason>,
    /// The players who have a seat in the universe.
    pub guests: Vec<Guest>,
    /// The players who left it with a ship. A host that keeps the seats of its players lists up
    /// to 1,024 of them, and another host only those who left in the last minute.
    pub gone: Vec<Gone>,
    /// `changes` are all rows of the universe, and every other row is gone.
    pub is_whole: bool,
    /// The rows that are new or different, and those that are gone.
    pub changes: Vec<RowChange>,
}

/// A universe that belongs to this process now.
#[derive(Debug, Clone, Default)]
pub struct Claim {
    pub term: u64,
    /// The number of the last commit. It is 0 when there is none.
    pub number: u64,
    /// All rows after the last commit.
    pub rows: Rows,
    /// The players who had a seat then.
    pub guests: Vec<Guest>,
    /// The players who had left with a ship.
    pub gone: Vec<Gone>,
    /// What somebody who looks after the server should know.
    pub notes: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DatabaseError {
    /// Another process has the universe now. This one must stop it at once.
    Superseded,
    /// The commit is not in the database, or nobody knows whether it is.
    Failed(String),
}

impl std::fmt::Display for DatabaseError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Superseded => write!(f, "another process has the universe now"),
            Self::Failed(why) => write!(f, "{why}"),
        }
    }
}

impl std::error::Error for DatabaseError {}

/// Where a server keeps its universes.
pub trait Database: Send {
    /// Takes the universe over from whoever had it, and reads it.
    fn claim(&mut self, universe: u16) -> Result<Claim, DatabaseError>;

    /// Writes all of `commit` or nothing. It is there for good when this comes back, also after
    /// a power cut.
    ///
    /// After a failure the next commit has the same number and is whole. When the database has
    /// a commit with this number already, the new one takes its place.
    fn commit(&mut self, commit: &Commit) -> Result<(), DatabaseError>;
}

/// Changes `rows` as `commit` says.
pub fn apply(rows: &mut Rows, commit: &Commit) {
    if commit.is_whole {
        rows.clear();
    }
    for (key, value) in &commit.changes {
        match value {
            Some(value) => rows.insert(key.clone(), value.clone()),
            None => rows.remove(key),
        };
    }
}

/// A database in the memory, for checks and for servers that keep nothing.
#[derive(Debug, Clone, Default)]
pub struct InMemory(BTreeMap<u16, Claim>);

impl Database for InMemory {
    fn claim(&mut self, universe: u16) -> Result<Claim, DatabaseError> {
        let kept = self.0.entry(universe).or_default();
        kept.term += 1;
        Ok(kept.clone())
    }

    fn commit(&mut self, commit: &Commit) -> Result<(), DatabaseError> {
        let kept = self.0.entry(commit.universe).or_default();
        if commit.term < kept.term {
            return Err(DatabaseError::Superseded);
        }
        check_next(kept.number, commit)?;
        kept.number = commit.number;
        kept.guests.clone_from(&commit.guests);
        kept.gone.clone_from(&commit.gone);
        apply(&mut kept.rows, commit);
        Ok(())
    }
}

/// Several universes of one process can share a database.
impl<D: Database> Database for Arc<Mutex<D>> {
    fn claim(&mut self, universe: u16) -> Result<Claim, DatabaseError> {
        let mut own = self.lock().unwrap_or_else(PoisonError::into_inner);
        own.claim(universe)
    }

    fn commit(&mut self, commit: &Commit) -> Result<(), DatabaseError> {
        let mut own = self.lock().unwrap_or_else(PoisonError::into_inner);
        own.commit(commit)
    }
}

/// Whether `commit` can come after the commit `last`. A whole one can also take its place.
fn check_next(last: u64, commit: &Commit) -> Result<(), DatabaseError> {
    let is_again = commit.is_whole && commit.number == last;
    match commit.number == last + 1 || is_again {
        true => Ok(()),
        false => Err(DatabaseError::Failed(format!(
            "the commit {} of the universe {} comes after the commit {last}",
            commit.number, commit.universe
        ))),
    }
}

/// So many whole states of a universe stay in the folder, so that somebody can go back to one.
const KEPT_STATES: usize = 5;
/// A whole state is written when the commits since the last one have more bytes than it, and
/// more than this.
const LEAST_BYTES: u64 = 8 << 20;
/// A whole state is written after so many commits in any case ([`Files::with_states`]).
const MOST_COMMITS: u64 = 500;

/// The files of a universe. The first number in the name of a commit or a state is that of the
/// commit, and the second one is its term. A commit has a third one, the term of the commit
/// before it.
const COMMIT: &str = "commit";
const STATE: &str = "state";
const CLAIM: &str = "claim";
/// What a file is called until all of it is written.
const UNFINISHED: &str = "part";

/// A database in a folder. Each universe has a folder of its own in it.
///
/// - `<number>-<term>-<term of the one before>.commit` is one commit.
/// - `<number>-<term>.state` has all rows after this commit. The commits before it are removed.
/// - `<term>.claim` says that a process has the universe.
///
/// The last commit is the one with the highest term, and with the highest number among those.
/// Each commit names the one before it, so the commits form a chain. A commit that is not in
/// the chain comes from a process that had lost the universe already. It does not count.
#[derive(Debug)]
pub struct Files {
    at: PathBuf,
    /// A whole state is written after so many commits.
    most: u64,
    open: BTreeMap<u16, Open>,
}

/// A universe that this process has.
#[derive(Debug)]
struct Open {
    at: PathBuf,
    term: u64,
    number: u64,
    rows: Rows,
    /// The commits since the last whole state, and their bytes.
    since: (u64, u64),
    state_bytes: u64,
}

/// A commit or a state in the folder.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
struct Named {
    number: u64,
    term: u64,
    /// The term of the commit before it. A state has none.
    before: Option<u64>,
}

impl Named {
    fn parse(name: &str) -> Option<Self> {
        let (numbers, _) = name.split_once('.')?;
        let mut numbers = numbers.split('-').map(str::parse);
        let named = Self {
            number: numbers.next()?.ok()?,
            term: numbers.next()?.ok()?,
            before: numbers.next().transpose().ok()?,
        };
        (named.file() == name).then_some(named)
    }

    fn file(&self) -> String {
        let Self { number, term, .. } = self;
        match self.before {
            Some(before) => format!("{number:012}-{term}-{before}.{COMMIT}"),
            None => format!("{number:012}-{term}.{STATE}"),
        }
    }
}

/// What is in the folder of a universe.
#[derive(Debug, Default)]
struct Listed {
    /// The chain of commits, by rising number.
    commits: Vec<Named>,
    /// Whole states consistent with the winning chain, by rising number.
    states: Vec<Named>,
    /// Commits that do not count.
    others: Vec<Named>,
    /// States from superseded or forked terms that do not count.
    other_states: Vec<Named>,
    /// The highest term that any file names.
    term: u64,
}

/// Parses `<term>.claim` and returns its term.
fn parse_claim(name: &str) -> Option<u64> {
    let term = name.strip_suffix(&format!(".{CLAIM}"))?;
    let parsed: u64 = term.parse().ok()?;
    (parsed > 0 && format!("{parsed}.{CLAIM}") == name).then_some(parsed)
}

/// Splits `.state` files into those consistent with the winning commit `commits` chain (by rising
/// number and non-decreasing term) and stale/superseded states to ignore (and prune).
fn filter_states(commits: &[Named], raw_states: Vec<Named>) -> (Vec<Named>, Vec<Named>) {
    let mut kept = Vec::new();
    let mut others = Vec::new();
    let mut earlier = Vec::new();
    let mut min_number = match (commits.first(), commits.last()) {
        (Some(head), Some(tip)) => {
            let prev_number = head.number.saturating_sub(1);
            let prev_term = head.before.unwrap_or(0);
            for state in raw_states {
                if state.number == 0 || state.term == 0 {
                    others.push(state);
                } else if state.number >= head.number && state.number <= tip.number {
                    let on_chain = commits
                        .binary_search_by_key(&state.number, |commit| commit.number)
                        .is_ok_and(|at| commits[at].term == state.term);
                    if on_chain {
                        kept.push(state);
                    } else {
                        others.push(state);
                    }
                } else if state.number > tip.number {
                    others.push(state);
                } else if state.number == prev_number {
                    if state.term == prev_term {
                        kept.push(state);
                    } else {
                        others.push(state);
                    }
                } else if state.term <= prev_term {
                    earlier.push(state);
                } else {
                    others.push(state);
                }
            }
            prev_number
        }
        _ => {
            for state in raw_states {
                if state.number == 0 || state.term == 0 {
                    others.push(state);
                } else {
                    earlier.push(state);
                }
            }
            u64::MAX
        }
    };
    // Among older historical states whose following commits were already pruned (or when no
    // commits exist), higher terms take precedence and numbers must strictly decrease backward.
    earlier.sort_by_key(|state| std::cmp::Reverse((state.term, state.number)));
    for state in earlier {
        if state.number < min_number {
            min_number = state.number;
            kept.push(state);
        } else {
            others.push(state);
        }
    }
    kept.sort_by_key(|state| (state.number, state.term));
    (kept, others)
}

fn failed(at: &Path, why: impl std::fmt::Display) -> DatabaseError {
    DatabaseError::Failed(format!("{}: {why}", at.display()))
}

/// Writes the file so that it is there with all of its bytes or not at all.
fn write_whole(folder: &Path, name: &str, bytes: &[u8]) -> Result<(), DatabaseError> {
    let (at, unfinished) = (
        folder.join(name),
        folder.join(format!("{name}.{UNFINISHED}")),
    );
    let write = || {
        let mut file = std::fs::File::create(&unfinished)?;
        file.write_all(bytes)?;
        file.sync_all()?;
        std::fs::rename(&unfinished, &at)
    };
    write().map_err(|why| {
        // What is left of it is never read, so it does not matter if this fails too.
        let _ = std::fs::remove_file(&unfinished);
        failed(&at, why)
    })?;
    settle(folder)
}

/// The new names in the folder are on the disk after this. Windows does it by itself.
fn settle(folder: &Path) -> Result<(), DatabaseError> {
    #[cfg(unix)]
    std::fs::File::open(folder)
        .and_then(|folder| folder.sync_all())
        .map_err(|why| failed(folder, why))?;
    #[cfg(not(unix))]
    let _ = folder;
    Ok(())
}

/// Whether this process gets `term`. Only one process can make the file of a term. The process
/// with a later term removes the file, so somebody who comes too late could make it once more.
/// The term has passed then, and nobody gets it.
fn take(folder: &Path, term: u64) -> Result<bool, DatabaseError> {
    let name = folder.join(format!("{term}.{CLAIM}"));
    match std::fs::File::create_new(&name).and_then(|file| file.sync_all()) {
        Ok(()) => Ok(list(folder)?.term == term),
        Err(why) if why.kind() == std::io::ErrorKind::AlreadyExists => Ok(false),
        Err(why) => Err(failed(&name, why)),
    }
}

fn list(folder: &Path) -> Result<Listed, DatabaseError> {
    let mut listed = Listed::default();
    let mut raw_states = Vec::new();
    for entry in std::fs::read_dir(folder).map_err(|why| failed(folder, why))? {
        let name = entry.map_err(|why| failed(folder, why))?.file_name();
        let name = name.to_string_lossy();
        if let Some(named) = Named::parse(&name) {
            listed.term = listed.term.max(named.term);
            match named.before {
                Some(_) => listed.others.push(named),
                None => raw_states.push(named),
            }
        } else if let Some(term) = parse_claim(&name) {
            listed.term = listed.term.max(term);
        }
    }
    let all: BTreeMap<(u64, u64), Named> = (listed.others.drain(..))
        .map(|named| ((named.number, named.term), named))
        .collect();
    let mut next = (all.keys().copied()).max_by_key(|(number, term)| (*term, *number));
    while let Some(named) = next.and_then(|key| all.get(&key)) {
        listed.commits.push(named.clone());
        next = (named.number.checked_sub(1)).zip(named.before);
    }
    listed.commits.reverse();
    let is_in_chain = |named: &Named| listed.commits.binary_search(named).is_ok();
    listed.others = all.into_values().filter(|n| !is_in_chain(n)).collect();
    let (states, other_states) = filter_states(&listed.commits, raw_states);
    listed.states = states;
    listed.other_states = other_states;
    Ok(listed)
}

fn read(folder: &Path, named: &Named) -> Result<Commit, String> {
    let at = folder.join(named.file());
    let bytes = std::fs::read(&at).map_err(|why| format!("{}: {why}", at.display()))?;
    Commit::from_bytes(&bytes)
        .map_err(|why| why.to_string())
        .and_then(|commit| {
            if commit.number != named.number {
                Err("it has the number of another commit".to_string())
            } else if commit.term != named.term {
                Err("it has the term of another commit".to_string())
            } else {
                Ok(commit)
            }
        })
        .map_err(|why| format!("{}: {why}", at.display()))
}

impl Files {
    /// Makes the folder when it is not there.
    pub fn open(at: impl Into<PathBuf>) -> Result<Self, DatabaseError> {
        let at = at.into();
        std::fs::create_dir_all(&at).map_err(|why| failed(&at, why))?;
        Ok(Self {
            at,
            most: MOST_COMMITS,
            open: BTreeMap::new(),
        })
    }

    /// Writes a whole state after `commits` commits instead of 500. With fewer commits a
    /// server starts faster, and with more it writes less.
    #[must_use]
    pub fn with_states(mut self, commits: u64) -> Self {
        self.most = commits.max(1);
        self
    }

    fn folder(&self, universe: u16) -> PathBuf {
        self.at.join(format!("universe-{universe}"))
    }

    /// The numbers of the commits after which the folder has a whole state, by rising number.
    pub fn states(&self, universe: u16) -> Result<Vec<u64>, DatabaseError> {
        let folder = self.folder(universe);
        if !folder.is_dir() {
            return Ok(Vec::new());
        }
        let states = list(&folder)?.states.into_iter();
        Ok(states.map(|named| named.number).collect())
    }

    /// Reads a universe without taking it over. `number` is one of [`Self::states`]. Without it
    /// the answer is the newest state with all commits after it.
    pub fn look(&self, universe: u16, number: Option<u64>) -> Result<Claim, DatabaseError> {
        let folder = self.folder(universe);
        if !folder.is_dir() {
            return Ok(Claim::default());
        }
        let mut listed = list(&folder)?;
        if let Some(number) = number {
            listed.commits.clear();
            listed.states.retain(|named| named.number == number);
            if listed.states.is_empty() {
                return Err(failed(&folder, format!("there is no state {number}")));
            }
        }
        read_all(&folder, &listed).map(|found| found.claim)
    }

    /// Makes the state after the commit `number` the newest one again. What happened later is
    /// lost. No process may have the universe.
    pub fn go_back(&mut self, universe: u16, number: u64) -> Result<(), DatabaseError> {
        let old = self.look(universe, Some(number))?;
        let now = self.claim(universe)?;
        self.commit(&Commit {
            universe,
            number: now.number + 1,
            term: now.term,
            tick: 0,
            time_ms: 0,
            reasons: vec![Reason::of_server(format!("server.went_back_to.{number}"))],
            guests: old.guests,
            gone: old.gone,
            is_whole: true,
            changes: all_of(&old.rows),
        })
    }
}

fn all_of(rows: &Rows) -> Vec<RowChange> {
    let rows = rows.iter();
    rows.map(|(key, value)| (key.clone(), Some(value.clone())))
        .collect()
}

/// A universe as the folder has it.
struct Found {
    claim: Claim,
    /// The term of the last commit.
    last_term: u64,
    since: (u64, u64),
    state_bytes: u64,
}

fn read_all(folder: &Path, listed: &Listed) -> Result<Found, DatabaseError> {
    let mut found = Found {
        claim: Claim::default(),
        last_term: 0,
        since: (0, 0),
        state_bytes: 0,
    };
    let claim = &mut found.claim;
    // The newest state that can be read. A damaged one is as good as none, because the one
    // before it is there and the commits after that one too, unless they were removed.
    for named in listed.states.iter().rev() {
        match read(folder, named) {
            Ok(state) => {
                claim.number = state.number;
                claim.guests.clone_from(&state.guests);
                claim.gone.clone_from(&state.gone);
                apply(&mut claim.rows, &state);
                found.state_bytes = size(folder, named);
                found.last_term = named.term;
                break;
            }
            Err(why) => claim.notes.push(why),
        }
    }
    let first = listed
        .commits
        .partition_point(|named| named.number <= claim.number);
    for named in &listed.commits[first..] {
        // The commits of the chain have no gap among them, so this is the first one.
        if named.number != claim.number + 1 {
            let missing = format!("the commit {} is missing", claim.number + 1);
            return Err(failed(folder, missing));
        }
        match read(folder, named) {
            Ok(commit) => {
                claim.number = commit.number;
                claim.guests.clone_from(&commit.guests);
                claim.gone.clone_from(&commit.gone);
                apply(&mut claim.rows, &commit);
                found.last_term = named.term;
                found.since.0 += 1;
                found.since.1 += size(folder, named);
            }
            // The computer lost its power before the last file was whole.
            Err(why) if listed.commits.last() == Some(named) => claim.notes.push(why),
            Err(why) => return Err(DatabaseError::Failed(why)),
        }
    }
    // Files that nobody can read are no new universe.
    if claim.number == 0 && !claim.notes.is_empty() {
        return Err(DatabaseError::Failed(claim.notes.join(", ")));
    }
    Ok(found)
}

fn size(folder: &Path, named: &Named) -> u64 {
    std::fs::metadata(folder.join(named.file())).map_or(0, |file| file.len())
}

impl Database for Files {
    fn claim(&mut self, universe: u16) -> Result<Claim, DatabaseError> {
        let at = self.folder(universe);
        std::fs::create_dir_all(&at).map_err(|why| failed(&at, why))?;
        let term = loop {
            let term = list(&at)?.term + 1;
            if take(&at, term)? {
                break term;
            }
        };
        settle(&at)?;
        let listed = list(&at)?;
        let found = read_all(&at, &listed)?;
        let mut claim = found.claim;
        claim.term = term;
        // A commit of the process before that comes from now on has the same number and a lower
        // term, so it does not count.
        claim.number += 1;
        let mark = Commit {
            universe,
            number: claim.number,
            term,
            tick: 0,
            time_ms: 0,
            reasons: vec![Reason::of_server("server.claimed")],
            guests: claim.guests.clone(),
            gone: claim.gone.clone(),
            is_whole: false,
            changes: Vec::new(),
        };
        let named = Named {
            number: claim.number,
            term,
            before: Some(found.last_term),
        };
        write_whole(&at, &named.file(), &mark.to_bytes())?;
        if let Ok(entries) = std::fs::read_dir(&at) {
            for entry in entries.flatten() {
                let name = entry.file_name();
                if parse_claim(&name.to_string_lossy()).is_some_and(|older| older < term) {
                    let _ = std::fs::remove_file(entry.path());
                }
            }
        }
        self.open.insert(
            universe,
            Open {
                at,
                term,
                number: claim.number,
                rows: claim.rows.clone(),
                since: found.since,
                state_bytes: found.state_bytes,
            },
        );
        Ok(claim)
    }

    fn commit(&mut self, commit: &Commit) -> Result<(), DatabaseError> {
        let unknown = || {
            let why = format!("nobody has claimed the universe {}", commit.universe);
            DatabaseError::Failed(why)
        };
        let open = (self.open.get_mut(&commit.universe)).ok_or_else(unknown)?;
        if commit.term != open.term {
            return Err(DatabaseError::Superseded);
        }
        check_next(open.number, commit)?;
        open.check()?;
        let named = Named {
            number: commit.number,
            term: commit.term,
            // The first commit of a term is the mark that its process made.
            before: Some(commit.term),
        };
        let bytes = commit.to_bytes();
        write_whole(&open.at, &named.file(), &bytes)?;
        // Whoever claimed the universe before this moment has perhaps not seen the commit.
        open.check()?;
        open.number = commit.number;
        open.since.0 += 1;
        open.since.1 += bytes.len() as u64;
        apply(&mut open.rows, commit);
        let is_long = open.since.1 > open.state_bytes.max(LEAST_BYTES);
        if is_long || open.since.0 >= self.most {
            // The commit is there, so a disk failure during compaction does not undo it,
            // but losing ownership still supersedes this writer immediately.
            if let Err(DatabaseError::Superseded) = open.write_state(commit) {
                return Err(DatabaseError::Superseded);
            }
        }
        Ok(())
    }
}

impl Open {
    /// Whether this process still has the universe.
    fn check(&self) -> Result<(), DatabaseError> {
        for entry in std::fs::read_dir(&self.at).map_err(|why| failed(&self.at, why))? {
            let name = entry.map_err(|why| failed(&self.at, why))?.file_name();
            let name = name.to_string_lossy();
            if parse_claim(&name).is_some_and(|claim_term| claim_term > self.term)
                || Named::parse(&name).is_some_and(|named| named.term > self.term)
            {
                return Err(DatabaseError::Superseded);
            }
        }
        Ok(())
    }

    /// Writes all rows into one file and removes the files that nobody needs after it.
    fn write_state(&mut self, last: &Commit) -> Result<(), DatabaseError> {
        self.check()?;
        let named = Named {
            number: self.number,
            term: self.term,
            before: None,
        };
        let state = Commit {
            reasons: Vec::new(),
            guests: last.guests.clone(),
            gone: last.gone.clone(),
            is_whole: true,
            changes: all_of(&self.rows),
            ..*last
        };
        let bytes = state.to_bytes();
        write_whole(&self.at, &named.file(), &bytes)?;
        self.since = (0, 0);
        self.state_bytes = bytes.len() as u64;
        self.check()?;
        let listed = list(&self.at)?;
        if listed.term > self.term {
            return Err(DatabaseError::Superseded);
        }
        let spare = listed.states.len().saturating_sub(KEPT_STATES);
        let spare = listed.states[..spare].iter();
        // The commits after the last state but one stay, so a damaged state costs nothing.
        let needed = listed.states.iter().nth_back(1);
        let needed = needed.map_or(0, |state| state.number);
        let commits = listed.commits.iter().chain(&listed.others);
        let stale_states = listed.other_states.iter();
        self.check()?;
        for file in spare
            .chain(stale_states)
            .chain(commits.filter(|file| file.number <= needed))
            .filter(|file| file.term <= self.term)
        {
            let _ = std::fs::remove_file(self.at.join(file.file()));
        }
        Ok(())
    }
}

#[cfg(feature = "probes")]
pub mod probes {
    use std::sync::atomic::{AtomicU64, Ordering};

    use sim::RowKey;

    use super::*;

    struct TempDir(PathBuf);

    impl TempDir {
        fn new(label: &str) -> Self {
            static COUNTER: AtomicU64 = AtomicU64::new(0);
            let n = COUNTER.fetch_add(1, Ordering::Relaxed);
            let path = std::env::temp_dir().join(format!(
                "kjk-storage-test-{label}-{}-{n}",
                std::process::id()
            ));
            let _ = std::fs::remove_dir_all(&path);
            std::fs::create_dir_all(&path).expect("create temp dir");
            Self(path)
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn head_commit(universe: u16, number: u64, term: u64, value: &[u8]) -> Commit {
        Commit {
            universe,
            number,
            term,
            tick: number * 10,
            time_ms: number * 80,
            reasons: Vec::new(),
            guests: Vec::new(),
            gone: Vec::new(),
            is_whole: false,
            changes: vec![(RowKey::Head, Some(Arc::from(value)))],
        }
    }

    pub fn fencing_holds_after_two_or_more_term_changes() {
        let dir = TempDir::new("fencing");
        let mut t1 = Files::open(&dir.0).expect("open t1");
        let claim1 = t1.claim(1).expect("claim 1");
        assert_eq!(claim1.term, 1);
        t1.commit(&head_commit(1, claim1.number + 1, claim1.term, b"t1"))
            .expect("t1 commit");

        // Two more processes take over: term 2, then term 3 (removing 1.claim and 2.claim).
        let mut t2 = Files::open(&dir.0).expect("open t2");
        let claim2 = t2.claim(1).expect("claim 2");
        assert_eq!(claim2.term, 2);

        let mut t3 = Files::open(&dir.0).expect("open t3");
        let claim3 = t3.claim(1).expect("claim 3");
        assert_eq!(claim3.term, 3);

        let folder = t3.folder(1);
        assert!(!folder.join("1.claim").exists());
        assert!(!folder.join("2.claim").exists());
        assert!(folder.join("3.claim").exists());
        // A process that looked at the folder before the two came asks for the term 2 only now.
        assert_eq!(take(&folder, 2), Ok(false));

        // Stalled term-1 writer must still be fenced even though 2.claim was removed.
        let late_t1 = head_commit(1, claim1.number + 2, claim1.term, b"late-t1");
        assert_eq!(t1.commit(&late_t1), Err(DatabaseError::Superseded));

        // Stalled term-2 writer is also fenced.
        let late_t2 = head_commit(1, claim2.number + 1, claim2.term, b"late-t2");
        assert_eq!(t2.commit(&late_t2), Err(DatabaseError::Superseded));

        // Term 3 remains the owner and its commits recover cleanly.
        t3.commit(&head_commit(1, claim3.number + 1, claim3.term, b"t3"))
            .expect("t3 commit");
        let recovered = Files::open(&dir.0)
            .expect("reopen")
            .look(1, None)
            .expect("look");
        assert_eq!(
            recovered.rows.get(&RowKey::Head),
            Some(&Arc::from(&b"t3"[..]))
        );
    }

    pub fn stale_older_term_state_with_higher_number_does_not_hijack_recovery() {
        // Case 1: term 2 has commits only (no term-2 `.state` yet), while a stale term-1 `.state`
        // exists with a higher commit number than term 2's tip.
        let dir_commits = TempDir::new("stale-state-over-commits");
        let mut t1 = Files::open(&dir_commits.0).expect("open t1");
        let claim1 = t1.claim(1).expect("claim 1");
        t1.commit(&head_commit(1, claim1.number + 1, claim1.term, b"t1"))
            .expect("t1 commit");

        let mut t2 = Files::open(&dir_commits.0).expect("open t2");
        let claim2 = t2.claim(1).expect("claim 2");
        let c2 = head_commit(1, claim2.number + 1, claim2.term, b"t2-commits-only");
        t2.commit(&c2).expect("t2 commit");

        let stale = Commit {
            is_whole: true,
            ..head_commit(1, c2.number + 5, 1, b"stale-t1")
        };
        let stale_named = Named {
            number: c2.number + 5,
            term: 1,
            before: None,
        };
        write_whole(&t2.folder(1), &stale_named.file(), &stale.to_bytes())
            .expect("write stale state");

        let reader = Files::open(&dir_commits.0).expect("open reader");
        assert!(reader.states(1).expect("states").is_empty());
        let looked = reader.look(1, None).expect("look");
        assert_eq!(looked.number, c2.number);
        assert_eq!(
            looked.rows.get(&RowKey::Head),
            Some(&Arc::from(&b"t2-commits-only"[..]))
        );

        // Case 2: term 2 also has a `.state` checkpoint; stale term-1 `.state` files at the same
        // or higher number must still be ignored.
        let dir = TempDir::new("stale-state");
        let mut t1 = Files::open(&dir.0).expect("open t1");
        let claim1 = t1.claim(1).expect("claim 1");
        t1.commit(&head_commit(1, claim1.number + 1, claim1.term, b"t1"))
            .expect("t1 commit");

        let mut t2 = Files::open(&dir.0).expect("open t2").with_states(1);
        let claim2 = t2.claim(1).expect("claim 2");
        assert_eq!(claim2.term, 2);
        let c2 = head_commit(1, claim2.number + 1, claim2.term, b"t2-wins");
        t2.commit(&c2).expect("t2 commit");

        let folder = t2.folder(1);
        for stale_num in [c2.number, c2.number + 5] {
            let stale = Commit {
                is_whole: true,
                ..head_commit(1, stale_num, 1, b"stale-t1")
            };
            let named = Named {
                number: stale_num,
                term: 1,
                before: None,
            };
            write_whole(&folder, &named.file(), &stale.to_bytes()).expect("write stale state");
        }

        let reader = Files::open(&dir.0).expect("open reader");
        assert_eq!(reader.states(1).expect("states"), vec![c2.number]);
        let looked = reader.look(1, None).expect("look");
        assert_eq!(looked.number, c2.number);
        assert_eq!(
            looked.rows.get(&RowKey::Head),
            Some(&Arc::from(&b"t2-wins"[..]))
        );

        let mut t3 = Files::open(&dir.0).expect("open t3");
        let claim3 = t3.claim(1).expect("claim 3");
        assert_eq!(claim3.term, 3);
        assert_eq!(claim3.number, c2.number + 1);
        assert_eq!(
            claim3.rows.get(&RowKey::Head),
            Some(&Arc::from(&b"t2-wins"[..]))
        );
    }

    pub fn write_state_refuses_when_superseded_without_clobbering_newer_term() {
        let dir = TempDir::new("write-state-fence");
        let mut t1 = Files::open(&dir.0).expect("open t1");
        let claim1 = t1.claim(1).expect("claim 1");
        let c1 = head_commit(1, claim1.number + 1, claim1.term, b"t1");
        t1.commit(&c1).expect("t1 commit");

        let mut t2 = Files::open(&dir.0).expect("open t2");
        let claim2 = t2.claim(1).expect("claim 2");
        let c2 = head_commit(1, claim2.number + 1, claim2.term, b"t2");
        t2.commit(&c2).expect("t2 commit");

        let open1 = t1.open.get_mut(&1).expect("t1 open");
        assert_eq!(open1.write_state(&c1), Err(DatabaseError::Superseded));

        // No term-1 `.state` file was written, and term 2's commits remain intact.
        let stale_state = Named {
            number: c1.number,
            term: 1,
            before: None,
        };
        assert!(!t2.folder(1).join(stale_state.file()).exists());
        let recovered = Files::open(&dir.0)
            .expect("reopen")
            .look(1, None)
            .expect("look");
        assert_eq!(
            recovered.rows.get(&RowKey::Head),
            Some(&Arc::from(&b"t2"[..]))
        );
    }
}
