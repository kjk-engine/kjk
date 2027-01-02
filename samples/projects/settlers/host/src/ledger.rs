//! The ledger: a file with one line for each trade that was approved. It stands for the database
//! that a real project has.
//!
//! The simulation never waits for the disk. [`Ledger::ask`] hands a trade to a thread and answers
//! "later". The thread writes the trade, and the answer goes into a later tick.
//!
//! Each universe of a server has a ledger of its own, because each one runs in its own process.
//! [`purses`] adds all of them up.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::fs::{File, OpenOptions};
use std::io::{Seek as _, SeekFrom, Write as _};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Mutex, PoisonError};

use sim_core::UniverseId;
use sim_core::campaign::{Approval, Good, Leg, Owner, Trade, TradeApprover};

/// The most credits that one trade can move. The project refuses a trade above it.
const MOST: u32 = 100_000;
/// The word for a trade above the limit, and the one for a ledger that cannot be written.
const LIMIT: &str = "limit";
const LEDGER: &str = "ledger";
/// What stands in the ledger for something new, and for something that is gone.
const NOBODY: &str = "nobody";

/// Approves the trades of one universe.
pub struct Ledger {
    asks: Sender<(u64, String)>,
    answers: Mutex<Receiver<(u64, Approval)>>,
}

impl Ledger {
    /// Opens the ledger of the universe `nth` in `folder`, or makes a new one.
    pub fn open(folder: &Path, nth: u16) -> Result<Self, String> {
        std::fs::create_dir_all(folder)
            .map_err(|why| format!("the folder {}: {why}", folder.display()))?;
        let path = folder.join(format!("ledger-{nth}.txt"));
        let named = |why: std::io::Error| format!("the ledger {}: {why}", path.display());
        let (lines, end) = lines(&path)?;
        let known: BTreeMap<u64, String> = lines.into_iter().collect();
        let file = (OpenOptions::new().create(true).truncate(false))
            .write(true)
            .open(&path);
        let book = Book {
            file: file.map_err(named)?,
            end,
        };
        let (asks, asked) = channel();
        let (says, answers) = channel();
        std::thread::Builder::new()
            .name("ledger".to_string())
            .spawn(move || writes(book, known, &asked, &says))
            .map_err(named)?;
        Ok(Self {
            asks,
            answers: Mutex::new(answers),
        })
    }
}

impl TradeApprover for Ledger {
    fn ask(&self, number: u64, trade: &Trade) -> Approval {
        let credits = trade.legs.iter().map(|leg| match leg.good {
            Good::Money { amount, .. } => u64::from(amount),
            Good::Items { .. } => 0,
        });
        if credits.sum::<u64>() > u64::from(MOST) {
            return Approval::No(LIMIT.to_string());
        }
        match self.asks.send((number, line_of(trade))) {
            Ok(()) => Approval::Later,
            Err(_) => Approval::No(LEDGER.to_string()),
        }
    }

    fn answers(&self) -> Vec<(u64, Approval)> {
        let answers = self.answers.lock();
        let answers = answers.unwrap_or_else(PoisonError::into_inner);
        answers.try_iter().collect()
    }
}

/// The file of a ledger.
struct Book {
    file: File,
    /// Where the last whole line ends, in bytes.
    end: u64,
}

impl Book {
    /// Writes a line to the disk. A crash or a full disk can leave a part of an earlier line behind
    /// the last whole one. That part goes away first, because the new line would else become the
    /// rest of it.
    fn write(&mut self, line: &str) -> std::io::Result<()> {
        self.file.set_len(self.end)?;
        self.file.seek(SeekFrom::Start(self.end))?;
        self.file.write_all(line.as_bytes())?;
        self.file.sync_data()?;
        self.end += line.len() as u64;
        Ok(())
    }
}

/// Writes each trade to the disk before it says yes. After a crash the game loads its last save
/// and asks about some trades a second time. They are in the ledger already, so they get the same
/// answer and no second line.
fn writes(
    mut book: Book,
    mut known: BTreeMap<u64, String>,
    asked: &Receiver<(u64, String)>,
    says: &Sender<(u64, Approval)>,
) {
    for (number, line) in asked {
        let answer = if known.get(&number) == Some(&line) {
            Approval::Yes
        } else {
            match book.write(&format!("{number}\t{line}\n")) {
                Ok(()) => {
                    known.insert(number, line);
                    Approval::Yes
                }
                Err(_) => Approval::No(LEDGER.to_string()),
            }
        };
        if says.send((number, answer)).is_err() {
            return;
        }
    }
}

fn owner(of: Option<Owner>) -> String {
    match of {
        None => NOBODY.to_string(),
        Some(Owner::World) => "world".to_string(),
        Some(Owner::Group(group)) => format!("group:{group}"),
        Some(Owner::Faction(name)) => format!("faction:{:x}", name.0),
        // The permanent number is the same in every universe of the server.
        Some(Owner::Holder(id)) => format!("character:{}", UniverseId::of(id).0),
        Some(Owner::Character(id)) => format!("character:{}", id.0),
    }
}

/// A trade as the text `from to amount what`, with a tab between two parts of it.
fn line_of(trade: &Trade) -> String {
    let mut line = String::new();
    for Leg { from, to, good } in &trade.legs {
        let (count, what) = match good {
            Good::Money { currency, amount } => (*amount, format!("money:{:x}", currency.0)),
            Good::Items { template, count } => (u32::from(*count), format!("item:{template}")),
        };
        if !line.is_empty() {
            line.push('\t');
        }
        // Writing into a text cannot fail.
        let _ = write!(line, "{} {} {count} {what}", owner(*from), owner(*to));
    }
    line
}

/// The lines of a ledger, each with the number of its trade, and where the last whole line ends. A
/// line that a crash cut off does not count, because nobody got an answer for it.
fn lines(path: &Path) -> Result<(Vec<(u64, String)>, u64), String> {
    let text = match std::fs::read(path) {
        Ok(text) => text,
        Err(why) if why.kind() == std::io::ErrorKind::NotFound => return Ok((Vec::new(), 0)),
        Err(why) => return Err(format!("the ledger {}: {why}", path.display())),
    };
    let end = text.iter().rposition(|byte| *byte == b'\n');
    let end = end.map_or(0, |last| last + 1);
    let whole = String::from_utf8_lossy(&text[..end]);
    let whole = whole.lines().filter_map(|line| {
        let (number, line) = line.split_once('\t')?;
        Some((number.parse().ok()?, line.to_string()))
    });
    Ok((whole.collect(), end as u64))
}

/// How much each owner has of each kind of money and item.
pub type Purses = BTreeMap<(String, String), i64>;

/// What each owner got and gave in all ledgers of `folder`, for each kind of money and item, and
/// how many trades there were.
pub fn purses(folder: &Path) -> Result<(usize, Purses), String> {
    let named = |why: std::io::Error| format!("the folder {}: {why}", folder.display());
    let mut files: Vec<PathBuf> = Vec::new();
    for entry in std::fs::read_dir(folder).map_err(named)? {
        files.push(entry.map_err(named)?.path());
    }
    let (mut trades, mut purses) = (0, BTreeMap::new());
    for file in files {
        for (_, line) in lines(&file)?.0 {
            trades += 1;
            for leg in line.split('\t') {
                let parts: Vec<&str> = leg.split(' ').collect();
                let [from, to, count, what] = parts[..] else {
                    return Err(format!("{}: a wrong line `{line}`", file.display()));
                };
                let count: i64 = (count.parse())
                    .map_err(|_| format!("{}: a wrong number in `{line}`", file.display()))?;
                for (owner, change) in [(from, -count), (to, count)] {
                    if owner != NOBODY {
                        let of = (owner.to_string(), what.to_string());
                        *purses.entry(of).or_insert(0) += change;
                    }
                }
            }
        }
    }
    Ok((trades, purses))
}
