//! Ships and characters on their way from one universe of a server to another.
//!
//! A server can run several universes, for example one for each planet. What goes from one
//! to another is written to the disk first ([`Store`]), and it stays there until both
//! universes have saved a game in which it is done. So a server that stops at any moment
//! has every ship exactly once when it starts again:
//!
//! 1. The old universe gives the ship away, and [`Handoffs::send`] writes it to the disk.
//!    When that fails, the old universe has it back at once. A server with a database uses
//!    [`Handoffs::hold_ship`] instead. The other universe does not see the ship then until a
//!    save of the old universe knows that it left. Otherwise the old universe could start again
//!    from an older save. For example, somebody would have the credits again that they gave to
//!    a player aboard just before the ship left.
//! 2. The new universe takes the ship in ([`Handoffs::receive`]) or turns it down
//!    ([`Handoffs::decline`]). Its answer is on the disk before anything changes in it.
//! 3. A ship that was turned down goes back to the old universe ([`Handoffs::take_back`]).
//! 4. After each save of a universe the host calls [`Handoffs::saved`] with what the save
//!    remembers of its handoffs. A handoff that both saves know is removed from the disk.
//!
//! A universe that was loaded can be older than some of its handoffs. [`Handoffs::recover`]
//! carries them out again, each only when the save does not know it.
//!
//! The two universes can be in one process or in two that use the same folder. Each file is
//! written by only one of them.

use std::collections::{BTreeMap, BTreeSet};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::str::FromStr;
use std::sync::{Arc, Mutex, MutexGuard};

use net::session::SeatKey;
use sim::handoff::{Arrival, Handoff, HandoffId, HandoffMarks, HandoffRefused};
use sim::{CellId, Level, Seat, SimId, Universe};

use crate::storage::Guest;

/// Makes the level of a cell. The name is that of its module.
pub type Levels<'a> = &'a mut dyn FnMut(CellId, &str) -> Level;

/// Where a server keeps what is on the way. Nothing in it may be lost when the server or the
/// computer stops.
pub trait Store {
    /// Writes `bytes` under `name`. When it fails, the store has nothing under this name or
    /// still what it had there. Without the old bytes a handoff counts as not answered or not
    /// saved, and no other universe has relied on them.
    fn put(&mut self, name: &str, bytes: &[u8]) -> Result<(), String>;

    fn get(&self, name: &str) -> Result<Option<Vec<u8>>, String>;

    /// The names of everything in it, in order.
    fn names(&self) -> Result<Vec<String>, String>;

    /// Removes what has this name. There can be nothing.
    fn remove(&mut self, name: &str) -> Result<(), String>;
}

/// A store that several universes of one process share.
impl<S: Store> Store for Arc<Mutex<S>> {
    fn put(&mut self, name: &str, bytes: &[u8]) -> Result<(), String> {
        shared(self).put(name, bytes)
    }

    fn get(&self, name: &str) -> Result<Option<Vec<u8>>, String> {
        shared(self).get(name)
    }

    fn names(&self) -> Result<Vec<String>, String> {
        shared(self).names()
    }

    fn remove(&mut self, name: &str) -> Result<(), String> {
        shared(self).remove(name)
    }
}

fn shared<S>(store: &Mutex<S>) -> MutexGuard<'_, S> {
    store
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// A store in the memory, for a server that keeps nothing.
#[derive(Debug, Clone, Default)]
pub struct Memory(BTreeMap<String, Vec<u8>>);

impl Store for Memory {
    fn put(&mut self, name: &str, bytes: &[u8]) -> Result<(), String> {
        self.0.insert(name.to_string(), bytes.to_vec());
        Ok(())
    }

    fn get(&self, name: &str) -> Result<Option<Vec<u8>>, String> {
        Ok(self.0.get(name).cloned())
    }

    fn names(&self) -> Result<Vec<String>, String> {
        Ok(self.0.keys().cloned().collect())
    }

    fn remove(&mut self, name: &str) -> Result<(), String> {
        self.0.remove(name);
        Ok(())
    }
}

/// What a file is called until all of it is written.
const UNFINISHED: &str = "part";

/// A store in a folder of its own, with one file for each name.
#[derive(Debug, Clone)]
pub struct Folder(PathBuf);

impl Folder {
    /// Makes the folder when it is not there.
    pub fn open(at: impl Into<PathBuf>) -> Result<Self, String> {
        let at = at.into();
        std::fs::create_dir_all(&at).map_err(|why| failed(&at, &why))?;
        Ok(Self(at))
    }

    /// The new names in the folder are on the disk after this. Windows does it by itself.
    fn settle(&self) -> Result<(), String> {
        #[cfg(unix)]
        std::fs::File::open(&self.0)
            .and_then(|folder| folder.sync_all())
            .map_err(|why| failed(&self.0, &why))?;
        Ok(())
    }
}

fn failed(at: &Path, why: &std::io::Error) -> String {
    format!("{}: {why}", at.display())
}

impl Store for Folder {
    fn put(&mut self, name: &str, bytes: &[u8]) -> Result<(), String> {
        let (at, unfinished) = (
            self.0.join(name),
            self.0.join(format!("{name}.{UNFINISHED}")),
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
            failed(&at, &why)
        })?;
        self.settle().inspect_err(|_| {
            // It could be gone after a power cut, so it must not count as written.
            let _ = std::fs::remove_file(&at);
        })
    }

    fn get(&self, name: &str) -> Result<Option<Vec<u8>>, String> {
        let at = self.0.join(name);
        match std::fs::read(&at) {
            Ok(bytes) => Ok(Some(bytes)),
            Err(why) if why.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(why) => Err(failed(&at, &why)),
        }
    }

    fn names(&self) -> Result<Vec<String>, String> {
        let all = std::fs::read_dir(&self.0).map_err(|why| failed(&self.0, &why))?;
        let mut names = Vec::new();
        for entry in all {
            let entry = entry.map_err(|why| failed(&self.0, &why))?;
            let name = entry.file_name().to_string_lossy().into_owned();
            if Path::new(&name)
                .extension()
                .is_none_or(|kind| kind != UNFINISHED)
            {
                names.push(name);
            }
        }
        names.sort();
        Ok(names)
    }

    fn remove(&mut self, name: &str) -> Result<(), String> {
        let at = self.0.join(name);
        match std::fs::remove_file(&at) {
            Err(why) if why.kind() != std::io::ErrorKind::NotFound => Err(failed(&at, &why)),
            _ => self.settle(),
        }
    }
}

/// The files of one handoff. The names are its number and the word here.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum File {
    /// The same bytes as those of the ship, while no save of the old universe knows that it
    /// left. Nobody but the old universe looks at it.
    Held,
    /// The ship itself, and the keys of its players ([`Crew`]). The old universe writes it.
    Ship,
    /// What the new universe says to it ([`Answer`]).
    Answer,
    /// Where the old universe took it back.
    Back,
    /// The newest save of the old universe knows how it ended. The bytes are the
    /// [`Answer`] that it knows.
    OldSaved,
    /// The newest save of the new universe knows it.
    NewSaved,
}

impl File {
    /// The files of a ship that the other universe can see. The ship is the first one that is
    /// removed, because the others mean nothing alone.
    const ALL: [Self; 5] = [
        Self::Ship,
        Self::Answer,
        Self::Back,
        Self::OldSaved,
        Self::NewSaved,
    ];

    fn of(self, id: HandoffId) -> String {
        let word = match self {
            Self::Held => "held",
            Self::Ship => "ship",
            Self::Answer => "answer",
            Self::Back => "back",
            Self::OldSaved => "old-saved",
            Self::NewSaved => "new-saved",
        };
        format!("{id}.{word}")
    }
}

/// The players who go along, by their seats in the old universe. With the key, the new
/// server knows a player who comes with the token of the old one.
pub type Crew = BTreeMap<Seat, SeatKey>;

const SHIP_MAGIC: &[u8; 4] = b"KJKS";
const SHIP_FORMAT: u8 = 1;

/// The bytes of the file of a ship. The handoff has its own checksum, and the players have
/// one in front of it.
fn ship_to_bytes(handoff: &Handoff, crew: &Crew) -> Vec<u8> {
    let mut bytes = SHIP_MAGIC.to_vec();
    bytes.push(SHIP_FORMAT);
    // A universe has fewer seats than this byte can count.
    bytes.push(crew.len() as u8);
    for (seat, key) in crew {
        bytes.push(seat.0);
        bytes.extend(key.0);
    }
    let digest = *blake3::hash(&bytes).as_bytes();
    bytes.extend(digest);
    bytes.extend(handoff.encode());
    bytes
}

fn ship_from_bytes(bytes: &[u8]) -> Result<(Handoff, Crew), String> {
    let damaged = || "the file of a ship is damaged".to_string();
    let (head, rest) = bytes.split_first_chunk::<6>().ok_or_else(damaged)?;
    let [magic @ .., format, count] = head;
    if magic != SHIP_MAGIC {
        return Err(damaged());
    }
    if *format != SHIP_FORMAT {
        return Err(format!(
            "the file of a ship has the unknown format {format}"
        ));
    }
    let one = 1 + size_of::<SeatKey>();
    let (players, rest) = (rest.split_at_checked(usize::from(*count) * one)).ok_or_else(damaged)?;
    let (digest, handoff) = rest.split_first_chunk::<32>().ok_or_else(damaged)?;
    if blake3::hash(&bytes[..head.len() + players.len()]).as_bytes() != digest {
        return Err(damaged());
    }
    let crew = players.chunks_exact(one).map(|player| {
        let mut key = [0; size_of::<SeatKey>()];
        key.copy_from_slice(&player[1..]);
        (Seat(player[0]), SeatKey(key))
    });
    let handoff = Handoff::decode(handoff).map_err(|broken| broken.to_string())?;
    Ok((handoff, crew.collect()))
}

/// What the new universe said to a handoff.
#[derive(Debug, Clone, PartialEq)]
enum Answer {
    Taken(Arrival),
    Declined,
}

impl Answer {
    /// The first byte of the file.
    const fn word(&self) -> u8 {
        match self {
            Self::Taken(_) => 1,
            Self::Declined => 0,
        }
    }

    fn to_bytes(&self) -> Vec<u8> {
        let mut bytes = vec![self.word()];
        if let Self::Taken(arrival) = self {
            bytes.extend(arrival.to_bytes());
        }
        bytes
    }

    fn from_bytes(bytes: &[u8]) -> Result<Self, String> {
        match bytes {
            [0] => Ok(Self::Declined),
            [1, arrival @ ..] => Arrival::from_bytes(arrival)
                .map(Self::Taken)
                .map_err(|broken| broken.to_string()),
            _ => Err("the answer to a handoff is damaged".to_string()),
        }
    }
}

/// What the server of a universe says about an area that is inside of a ship. The ship wants to
/// come to this universe.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HasArea {
    /// The area is loaded, so the ship can come at once.
    Ready,
    /// The server does not have the area.
    Missing,
    /// The universe has the area already, and it has each area only once.
    Taken,
}

impl HasArea {
    const ALL: [Self; 3] = [Self::Ready, Self::Missing, Self::Taken];

    const fn word(self) -> &'static str {
        match self {
            Self::Ready => "ready",
            Self::Missing => "missing",
            Self::Taken => "taken",
        }
    }
}

/// The names of modules in small letters.
pub type Modules = BTreeSet<String>;

/// What a server said about some areas.
pub type Said = BTreeMap<String, HasArea>;

/// The file in which the universe `from` asks the universe `to` about areas. It is there as long
/// as a ship with these areas is bound for the universe `to`.
const ASKS: &str = "asks";
/// The file in which the universe `to` answers.
const SAYS: &str = "says";

fn areas_file((from, to): (u16, u16), word: &str) -> String {
    format!("{from}-{to}.{word}")
}

/// The two universes of a file with this `word`.
fn of_areas_file(name: &str, word: &str) -> Option<(u16, u16)> {
    let (ways, ending) = name.split_once('.')?;
    let (from, to) = ways.split_once('-').filter(|_| ending == word)?;
    let ways = (from.parse().ok()?, to.parse().ok()?);
    (areas_file(ways, word) == name).then_some(ways)
}

/// Why a step of a handoff was not done. Nothing has changed then.
#[derive(Debug)]
pub enum Failed {
    /// The universe refuses it. It can be tried again later or in another way.
    Refused(HandoffRefused),
    /// The disk does not work.
    Store(String),
    /// Nothing with this number is on the way.
    Unknown(HandoffId),
    /// The new universe gave another answer already.
    Answered(HandoffId),
    /// The ship could be neither stored nor brought back. Nobody but the caller has it.
    Adrift(Box<Handoff>, String),
}

impl From<HandoffRefused> for Failed {
    fn from(why: HandoffRefused) -> Self {
        Self::Refused(why)
    }
}

impl std::fmt::Display for Failed {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Refused(why) => write!(f, "{why}"),
            Self::Store(why) => write!(f, "{why}"),
            Self::Unknown(id) => write!(f, "nothing with the number {id} is on the way"),
            Self::Answered(id) => write!(f, "the handoff {id} has another answer already"),
            Self::Adrift(_, why) => write!(f, "a ship could not be stored: {why}"),
        }
    }
}

impl std::error::Error for Failed {}

/// A handoff that a loaded universe has to carry out again and cannot, because the disk does
/// not work or something on it is damaged. The universe must not go on without it. A ship that
/// only has no room is not stuck ([`Handoffs::recover`]).
#[derive(Debug)]
pub struct Stuck {
    pub id: Option<HandoffId>,
    pub why: Failed,
}

impl std::fmt::Display for Stuck {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self.id {
            Some(id) => write!(f, "the handoff {id}: {}", self.why),
            None => write!(f, "{}", self.why),
        }
    }
}

impl std::error::Error for Stuck {}

/// What is on the way between the universes of a server.
#[derive(Debug, Clone, Default)]
pub struct Handoffs<S> {
    store: S,
}

impl<S: Store> Handoffs<S> {
    pub const fn new(store: S) -> Self {
        Self { store }
    }

    pub const fn store(&self) -> &S {
        &self.store
    }

    /// The ship or the character `lead` leaves `old` for the universe `to`, with everybody
    /// and everything aboard. It is on the disk when this comes back.
    pub fn send(
        &mut self,
        old: &mut Universe,
        lead: SimId,
        to: u16,
        levels: Levels<'_>,
    ) -> Result<HandoffId, Failed> {
        let handoff = old.hand_off(lead, to)?;
        let id = handoff.id;
        let Err(why) = self.store_ship(&handoff, &Crew::new()) else {
            return Ok(id);
        };
        let back = handoff.left.clone();
        match old.take_in(&handoff, &back, level_of(&handoff, &back, levels)) {
            Ok(_) => Err(why),
            Err(refused) => Err(Failed::Adrift(
                Box::new(handoff),
                format!("{why}, and it did not come back: {refused}"),
            )),
        }
    }

    /// Everything on the way that `universe` has not answered yet.
    pub fn waiting(&self, universe: &Universe) -> Result<Vec<HandoffId>, Failed> {
        self.pick(|id| {
            let is_open = id.to == universe.share().nth && !universe.is_done(id);
            Ok(is_open && self.answer(id)? != Some(Answer::Declined))
        })
    }

    /// Everything that `universe` sent and that has to come back to it, because the other
    /// universe turned it down.
    pub fn declined(&self, universe: &Universe) -> Result<Vec<HandoffId>, Failed> {
        self.pick(|id| {
            let is_open = id.from == universe.share().nth && !universe.is_done(id);
            Ok(is_open && self.answer(id)? == Some(Answer::Declined))
        })
    }

    /// The ship with the number `id`, to see who and what comes.
    pub fn read(&self, id: HandoffId) -> Result<Handoff, Failed> {
        self.read_with_crew(id).map(|(handoff, _)| handoff)
    }

    /// The same with the keys of the players.
    pub fn read_with_crew(&self, id: HandoffId) -> Result<(Handoff, Crew), Failed> {
        let bytes = self.get(id, File::Ship)?.ok_or(Failed::Unknown(id))?;
        ship_from_bytes(&bytes).map_err(Failed::Store)
    }

    /// The numbers of everything on the way, or of what both universes have not saved yet.
    pub fn all(&self) -> Result<Vec<HandoffId>, Failed> {
        self.pick(|_| Ok(true))
    }

    /// The seats that the server keeps for its players after a new start, by rising number.
    /// `guests` are the players of the last save, and `saved` are the characters of the seats in
    /// it ([`Universe::characters`]). `universe` is the one after [`Self::recover`].
    ///
    /// The last save can be older than the arrival of a ship, and a player of the ship can have
    /// got the seat of somebody who was gone. So a player of the save only keeps a seat that still
    /// has the same character. The other seats are for the players of the ships that brought
    /// their characters. A player whose ship was turned down and came back is one of them. When a
    /// player came with several ships, the last one counts.
    pub fn kept_seats(
        &self,
        universe: &Universe,
        saved: &BTreeMap<Seat, SimId>,
        guests: &[Guest],
    ) -> Result<BTreeMap<Seat, SeatKey>, Failed> {
        let characters = universe.characters();
        let stays = |guest: &&Guest| {
            let own = |all: &BTreeMap<Seat, SimId>| all.get(&guest.seat).copied();
            universe.seat_cell(guest.seat).is_some() && own(&characters) == own(saved)
        };
        let mut kept: BTreeMap<Seat, SeatKey> = (guests.iter().filter(stays))
            .map(|guest| (guest.seat, guest.key))
            .collect();
        let own = universe.share().nth;
        let mut came = Vec::new();
        for id in self.pick(|id| Ok(id.to == own || id.from == own))? {
            let arrival = match self.answer(id)? {
                Some(Answer::Taken(arrival)) if id.to == own => Some(arrival),
                Some(Answer::Declined) if id.from == own => self.back(id)?,
                _ => None,
            };
            if let Some(arrival) = arrival {
                came.push((self.read_with_crew(id)?, arrival));
            }
        }
        came.sort_by_key(|((handoff, _), _)| std::cmp::Reverse((handoff.tick, handoff.id)));
        for ((handoff, crew), arrival) in &came {
            for (old, key) in crew {
                // Somebody can have gone on to another universe since, and somebody else can have
                // got the seat after that.
                let seat = arrival.seats.get(old).filter(|seat| {
                    let who = characters.get(seat);
                    who.is_some_and(|who| handoff.everybody.contains(who))
                });
                if let Some(seat) = seat
                    && !kept.values().any(|kept| kept == key)
                {
                    kept.entry(*seat).or_insert(*key);
                }
            }
        }
        Ok(kept)
    }

    /// Whether the new universe took the handoff `id`. None: it has not answered yet.
    pub fn is_taken(&self, id: HandoffId) -> Result<Option<bool>, Failed> {
        let answer = self.answer(id)?;
        Ok(answer.map(|answer| matches!(answer, Answer::Taken(_))))
    }

    /// The same, but the new universe has only taken the ship when a save of it knows that. An
    /// answer without such a save can be from a process that has lost the universe. The process
    /// that has it now can still turn the ship down.
    pub fn is_taken_for_good(&self, id: HandoffId) -> Result<Option<bool>, Failed> {
        let Some(answer) = self.answer(id)? else {
            return Ok(None);
        };
        if answer == Answer::Declined {
            return Ok(Some(false));
        }
        let saved = self.get(id, File::NewSaved)?;
        Ok((saved.as_deref() == Some(&[answer.word()])).then_some(true))
    }

    // The functions `send`, `receive`, `decline` and `take_back` change the universe and use
    // the disk at once. A host with a thread for each of the two uses the four functions below
    // (`crate::ferry`). It changes the universe first, and nobody may save the universe and
    // nothing else may leave it until the change is on the disk. So a server that stops in
    // between starts again as if the change had never been.

    /// Writes a ship that has left its universe.
    pub fn store_ship(&mut self, handoff: &Handoff, crew: &Crew) -> Result<(), Failed> {
        self.put(handoff.id, File::Ship, &ship_to_bytes(handoff, crew))
    }

    /// Writes a ship that has left its universe, but the other universe does not see it before a
    /// save of the old one knows that it left ([`Self::saved`]). When the old universe starts
    /// again from a save that does not know it, the ship has never left ([`Self::recover`]).
    pub fn hold_ship(&mut self, handoff: &Handoff, crew: &Crew) -> Result<(), Failed> {
        self.put(handoff.id, File::Held, &ship_to_bytes(handoff, crew))
    }

    /// The ships of the universe `own` that the other universes do not see yet.
    pub fn held(&self, own: u16) -> Result<Vec<HandoffId>, Failed> {
        // One that was let go can have both files when the disk stopped working in between.
        self.pick_files(File::Held, |id| {
            Ok(id.from == own && self.get(id, File::Ship)?.is_none())
        })
    }

    /// The handoffs of `own` with a file for a held ship.
    fn holds(&self, own: u16) -> Result<Vec<HandoffId>, Failed> {
        self.pick_files(File::Held, |id| Ok(id.from == own))
    }

    /// A ship that the other universe does not see yet.
    pub fn read_held(&self, id: HandoffId) -> Result<Handoff, Failed> {
        let bytes = self.get(id, File::Held)?.ok_or(Failed::Unknown(id))?;
        let (handoff, _) = ship_from_bytes(&bytes).map_err(Failed::Store)?;
        Ok(handoff)
    }

    /// The other universe can see the ship from now on.
    fn let_go(&mut self, id: HandoffId) -> Result<(), Failed> {
        // The ship is there already when the server stopped before it removed the other file.
        if self.get(id, File::Ship)?.is_none()
            && let Some(bytes) = self.get(id, File::Held)?
        {
            self.put(id, File::Ship, &bytes)?;
        }
        self.remove(id, File::Held)
    }

    /// Writes that the new universe has taken the ship in at `arrival`.
    pub fn store_taken(&mut self, id: HandoffId, arrival: &Arrival) -> Result<(), Failed> {
        let answer = Answer::Taken(arrival.clone());
        self.put(id, File::Answer, &answer.to_bytes())
    }

    /// Writes that the new universe has turned the ship down.
    pub fn store_declined(&mut self, id: HandoffId) -> Result<(), Failed> {
        self.put(id, File::Answer, &Answer::Declined.to_bytes())
    }

    /// Writes that the old universe has the ship again at `arrival`.
    pub fn store_back(&mut self, id: HandoffId, arrival: &Arrival) -> Result<(), Failed> {
        self.put(id, File::Back, &arrival.to_bytes())
    }

    // A ship can have areas of the game inside, and another server can have other mods. So the
    // universe that the ship leaves asks about these areas before the ship leaves. Nothing is
    // lost when such a file is lost.

    /// The universe `from` asks the universe `to` about `modules`. Without modules it asks no
    /// more.
    pub fn ask_areas(&mut self, ways: (u16, u16), modules: &Modules) -> Result<(), Failed> {
        let text: String = modules.iter().map(|module| format!("{module}\n")).collect();
        self.put_text(&areas_file(ways, ASKS), &text)
    }

    /// What the other universes ask the universe `to`, each by its number.
    pub fn asked_areas(&self, to: u16) -> Result<BTreeMap<u16, Modules>, Failed> {
        let mut asked = BTreeMap::new();
        for name in self.store.names().map_err(Failed::Store)? {
            if let Some((from, _)) = of_areas_file(&name, ASKS).filter(|ways| ways.1 == to) {
                let text = self.text(&name)?;
                asked.insert(from, text.lines().map(str::to_string).collect());
            }
        }
        Ok(asked)
    }

    /// The universe `to` answers to what the universe `from` asked. With nothing in `said` it
    /// takes its answer away.
    pub fn say_areas(&mut self, ways: (u16, u16), said: &Said) -> Result<(), Failed> {
        let lines = said.iter();
        let text: String = lines
            .map(|(module, has)| format!("{} {module}\n", has.word()))
            .collect();
        self.put_text(&areas_file(ways, SAYS), &text)
    }

    /// What the universe `to` said to the universe `from`.
    pub fn said_areas(&self, ways: (u16, u16)) -> Result<Said, Failed> {
        let text = self.text(&areas_file(ways, SAYS))?;
        let line = |line: &str| {
            let (word, module) = line.split_once(' ')?;
            let has = HasArea::ALL.into_iter().find(|has| has.word() == word)?;
            Some((module.to_string(), has))
        };
        Ok(text.lines().filter_map(line).collect())
    }

    /// Removes what an earlier process of the universe `own` asked and said.
    pub fn end_areas(&mut self, own: u16) -> Result<(), Failed> {
        for name in self.store.names().map_err(Failed::Store)? {
            let asks = of_areas_file(&name, ASKS).is_some_and(|(from, _)| from == own);
            let says = of_areas_file(&name, SAYS).is_some_and(|(_, to)| to == own);
            if asks || says {
                self.store.remove(&name).map_err(Failed::Store)?;
            }
        }
        Ok(())
    }

    fn text(&self, name: &str) -> Result<String, Failed> {
        let bytes = self.store.get(name).map_err(Failed::Store)?;
        let bytes = bytes.unwrap_or_else(Vec::new);
        Ok(String::from_utf8_lossy(&bytes).into_owned())
    }

    fn put_text(&mut self, name: &str, text: &str) -> Result<(), Failed> {
        let done = match text.is_empty() {
            true => self.store.remove(name),
            false => self.store.put(name, text.as_bytes()),
        };
        done.map_err(Failed::Store)
    }

    /// The ship comes into `new`. The answer is false when it did so before.
    pub fn receive(
        &mut self,
        new: &mut Universe,
        id: HandoffId,
        arrival: &Arrival,
        levels: Levels<'_>,
    ) -> Result<bool, Failed> {
        if id.to != new.share().nth {
            return Err(HandoffRefused::OtherUniverse.into());
        }
        if new.is_done(id) {
            return Ok(false);
        }
        if self.answer(id)? == Some(Answer::Declined) {
            return Err(Failed::Answered(id));
        }
        let answer = Answer::Taken(arrival.clone()).to_bytes();
        self.come_in(new, id, (File::Answer, &answer), arrival, levels)
    }

    /// The universe `new` does not take the ship. It goes back to where it came from.
    pub fn decline(&mut self, new: &mut Universe, id: HandoffId) -> Result<(), Failed> {
        if id.to != new.share().nth {
            return Err(HandoffRefused::OtherUniverse.into());
        }
        let handoff = self.read(id)?;
        if self.answer(id)? != Some(Answer::Declined) {
            // The universe can have had the ship before it was loaded from an older save.
            if new.is_done(id) || self.went_on(&handoff, id.to)? {
                return Err(Failed::Answered(id));
            }
            self.store_declined(id)?;
        }
        new.turn_down(id);
        Ok(())
    }

    /// The ship that another universe turned down comes back into `old`. Without an
    /// `arrival` it comes back to the place where it was, or goes on with its journey. The
    /// answer is false when it did so before.
    pub fn take_back(
        &mut self,
        old: &mut Universe,
        id: HandoffId,
        arrival: Option<&Arrival>,
        levels: Levels<'_>,
    ) -> Result<bool, Failed> {
        if id.from != old.share().nth {
            return Err(HandoffRefused::OtherUniverse.into());
        }
        if old.is_done(id) {
            return Ok(false);
        }
        if self.answer(id)? != Some(Answer::Declined) {
            return Err(Failed::Answered(id));
        }
        let handoff = self.read(id)?;
        if old.campaign().clock.tick <= handoff.tick {
            return Err(HandoffRefused::Early.into());
        }
        let left = &handoff.left;
        let mut own = left.insides.iter().chain([&left.cell]);
        // Since the ship left, the universe can have started again from an older save, and
        // then it gives out the numbers of these cells once more.
        let is_gone = handoff.travels && own.any(|cell| old.frames().contains_key(cell));
        let arrival = match arrival {
            Some(arrival) => arrival.clone(),
            None if is_gone => old.arrival_of(&handoff)?,
            None => left.clone(),
        };
        self.come_in(old, id, (File::Back, &arrival.to_bytes()), &arrival, levels)
    }

    /// Writes `answer` and then brings the ship into `universe`. When the universe refuses
    /// it, the answer is again what it was before.
    fn come_in(
        &mut self,
        universe: &mut Universe,
        id: HandoffId,
        (file, answer): (File, &[u8]),
        arrival: &Arrival,
        levels: Levels<'_>,
    ) -> Result<bool, Failed> {
        let handoff = self.read(id)?;
        let before = self.get(id, file)?;
        self.put(id, file, answer)?;
        let came = universe.take_in(&handoff, arrival, level_of(&handoff, arrival, levels));
        if came.is_err() {
            match before {
                Some(before) => self.put(id, file, &before)?,
                None => self.remove(id, file)?,
            }
        }
        Ok(came?)
    }

    /// Whether somebody of `handoff` left the universe `own` after it. This universe had it
    /// then, also when its save does not know it.
    fn went_on(&self, handoff: &Handoff, own: u16) -> Result<bool, Failed> {
        let who: BTreeSet<SimId> = handoff.everybody.iter().copied().collect();
        for id in self.pick(|id| Ok(id.from == own))? {
            let later = self.read(id)?;
            if later.tick > handoff.tick && later.everybody.iter().any(|one| who.contains(one)) {
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// The newest save of a universe is on the disk, and `save` is what it remembers of its
    /// handoffs (`UniverseHead::handoffs`). The other universes see the ships that left before
    /// it. Handoffs that both universes have saved are removed.
    pub fn saved(&mut self, save: &HandoffMarks) -> Result<(), Failed> {
        self.sweep()?;
        let own = save.share().nth;
        for id in self.holds(own)? {
            if save.wrote(id) {
                self.let_go(id)?;
            }
        }
        for id in self.pick(|id| Ok(id.from == own || id.to == own))? {
            let Some(answer) = self.answer(id)? else {
                continue;
            };
            let knows = match answer {
                _ if id.to == own => save.is_done(id),
                Answer::Taken(_) => save.wrote(id),
                Answer::Declined => save.is_done(id),
            };
            // The old universe can know an answer that is not the last one, when the new one
            // lost its own save of it.
            let known = [answer.word()];
            let (file, other) = match id.to == own {
                true => (File::NewSaved, File::OldSaved),
                false => (File::OldSaved, File::NewSaved),
            };
            if !knows {
                continue;
            }
            if self.get(id, other)?.as_deref() == Some(&known) {
                for file in File::ALL {
                    self.remove(id, file)?;
                }
            } else if self.get(id, file)?.as_deref() != Some(&known) {
                self.put(id, file, &known)?;
            }
        }
        Ok(())
    }

    /// Carries out again what `universe` does not know, because it was loaded from a save
    /// that is older. It has to be its newest save, and the clock goes on from the last
    /// handoff at least. The answer is the players who are aboard a ship in the save and did
    /// not go with it. The host has to find a place for them.
    ///
    /// The save can have less room than the universe had when a ship came. For example, a port
    /// has closed since, or another ship has left. Such a ship is on its way again, and the
    /// host lets it come when there is room ([`Self::waiting`], [`Self::declined`]).
    pub fn recover(
        &mut self,
        universe: &mut Universe,
        levels: Levels<'_>,
    ) -> Result<Vec<SimId>, Stuck> {
        let alone = |why| Stuck { id: None, why };
        self.sweep().map_err(alone)?;
        let own = universe.share().nth;
        for id in self.holds(own).map_err(alone)? {
            let done = match universe.wrote(id) {
                true => self.let_go(id),
                // The save still has the ship, and nobody else has seen it.
                false => self.remove(id, File::Held),
            };
            done.map_err(|why| Stuck { id: Some(id), why })?;
        }
        let ids = self.pick(|id| Ok(id.from == own || id.to == own));
        let mut all = Vec::new();
        for id in ids.map_err(alone)? {
            let handoff = self.read(id).map_err(|why| Stuck { id: Some(id), why })?;
            all.push(handoff);
        }
        all.sort_by_key(|handoff| (handoff.tick, handoff.id));
        if let Some(last) = all.last() {
            let clock = universe.campaign().clock;
            let behind = last.time_ms.saturating_sub(clock.time_ms);
            universe.catch_up(last.tick + 1, clock.time_ms + behind + 1);
        }
        let mut stranded = Vec::new();
        for handoff in &all {
            let left = (self.redo(universe, handoff, levels)).map_err(|why| Stuck {
                id: Some(handoff.id),
                why,
            })?;
            stranded.extend(left);
        }
        // Who came back with a later handoff has a place again.
        stranded.retain(|id| universe.entity_cell(*id).is_some());
        Ok(stranded)
    }

    fn redo(
        &mut self,
        universe: &mut Universe,
        handoff: &Handoff,
        levels: Levels<'_>,
    ) -> Result<Vec<SimId>, Failed> {
        let id = handoff.id;
        let answer = self.answer(id)?;
        if id.to == universe.share().nth {
            match answer {
                Some(Answer::Taken(arrival)) => {
                    let came = self.receive(universe, id, &arrival, levels);
                    self.came_or_waits(handoff, id.to, came)?;
                }
                Some(Answer::Declined) => universe.turn_down(id),
                None => {}
            }
            return Ok(Vec::new());
        }
        let names: BTreeMap<CellId, String> = (universe.stashed_cells().iter())
            .map(|(cell, entry)| (*cell, entry.module_name.to_string()))
            .collect();
        let name = |cell| names.get(&cell).map_or("", String::as_str);
        let stranded = universe.forget_handed_off(handoff, |cell| levels(cell, name(cell)));
        let stranded = stranded.map_err(|why| Failed::Refused(HandoffRefused::Damaged(why)))?;
        if let Some(back) = self.back(id)? {
            let came = self.take_back(universe, id, Some(&back), levels);
            self.came_or_waits(handoff, id.from, came)?;
        }
        Ok(stranded)
    }

    /// `came` says whether the ship of `handoff` came into the loaded universe `own` again. When
    /// there is no room for it, it can wait. No save knows that it came, so the other universe
    /// has not relied on that ([`Self::is_taken_for_good`]). It cannot wait when somebody aboard
    /// has gone on from here, because they would be there twice.
    fn came_or_waits(
        &self,
        handoff: &Handoff,
        own: u16,
        came: Result<bool, Failed>,
    ) -> Result<(), Failed> {
        use HandoffRefused::{AreaTaken, NoRoom, NotActive, Seat};
        match came {
            Err(Failed::Refused(NoRoom | NotActive(_) | Seat(_) | AreaTaken(_)))
                if self.is_taken_for_good(handoff.id)? != Some(true)
                    && !self.went_on(handoff, own)? =>
            {
                Ok(())
            }
            came => came.map(|_| ()),
        }
    }

    /// Removes what is left of handoffs that are gone. The ship is the first file of a
    /// handoff that is written and the first one that is removed.
    fn sweep(&mut self) -> Result<(), Failed> {
        let names = self.store.names().map_err(Failed::Store)?;
        let ids = (names.iter()).map(|name| (name, name.split_once('.')));
        for (name, parts) in ids {
            if let Some((id, _)) = parts
                && let Ok(id) = HandoffId::from_str(id)
                && *name != File::Held.of(id)
                && names.binary_search(&File::Ship.of(id)).is_err()
                && self.get(id, File::Ship)?.is_none()
            {
                self.store.remove(name).map_err(Failed::Store)?;
            }
        }
        Ok(())
    }

    /// The numbers of the ships on the way that `is_wanted` chooses.
    fn pick(
        &self,
        is_wanted: impl Fn(HandoffId) -> Result<bool, Failed>,
    ) -> Result<Vec<HandoffId>, Failed> {
        self.pick_files(File::Ship, is_wanted)
    }

    /// The numbers of the handoffs with the file `file` that `is_wanted` chooses.
    fn pick_files(
        &self,
        file: File,
        is_wanted: impl Fn(HandoffId) -> Result<bool, Failed>,
    ) -> Result<Vec<HandoffId>, Failed> {
        let mut found = Vec::new();
        for name in self.store.names().map_err(Failed::Store)? {
            let id = name.split_once('.').map(|(id, _)| HandoffId::from_str(id));
            if let Some(Ok(id)) = id
                && file.of(id) == name
                && is_wanted(id)?
            {
                found.push(id);
            }
        }
        found.sort();
        Ok(found)
    }

    fn answer(&self, id: HandoffId) -> Result<Option<Answer>, Failed> {
        let bytes = self.get(id, File::Answer)?;
        bytes
            .map(|bytes| Answer::from_bytes(&bytes).map_err(Failed::Store))
            .transpose()
    }

    /// Where the ship came back to the universe that it had left.
    fn back(&self, id: HandoffId) -> Result<Option<Arrival>, Failed> {
        let bytes = self.get(id, File::Back)?;
        bytes
            .map(|bytes| Arrival::from_bytes(&bytes).map_err(|why| Failed::Store(why.to_string())))
            .transpose()
    }

    fn get(&self, id: HandoffId, file: File) -> Result<Option<Vec<u8>>, Failed> {
        self.store.get(&file.of(id)).map_err(Failed::Store)
    }

    fn put(&mut self, id: HandoffId, file: File, bytes: &[u8]) -> Result<(), Failed> {
        self.store.put(&file.of(id), bytes).map_err(Failed::Store)
    }

    fn remove(&mut self, id: HandoffId, file: File) -> Result<(), Failed> {
        self.store.remove(&file.of(id)).map_err(Failed::Store)
    }
}

/// The levels of the insides that `handoff` brings, by the numbers that `arrival` gives them.
fn level_of(
    handoff: &Handoff,
    arrival: &Arrival,
    levels: Levels<'_>,
) -> impl FnMut(CellId) -> Level {
    let names: BTreeMap<CellId, String> = (arrival.insides.iter().copied())
        .zip(handoff.insides().map(str::to_string))
        .collect();
    move |cell| levels(cell, names.get(&cell).map_or("", String::as_str))
}
