//! The options of `kjk mod audit` and `kjk-server audit`, and the list that both of them write
//! (docs/modding-sdk/event-log.md). The events come from `sim::event_log`.

use std::collections::BTreeMap;
use std::fmt;
use std::fs::File;
use std::io::{BufWriter, Error, ErrorKind, Write};
use std::path::{Path, PathBuf};

use sim::event_log::{LogEntry, LogFilter, count_json, count_line};

/// Which part of a log somebody wants, and how.
#[derive(Debug, Clone, clap::Args)]
pub struct LogArgs {
    /// Only events with this topic, such as `character.died`. `faction.*` means every topic that
    /// begins with `faction.`. The option can stand more than once.
    #[arg(long = "topic")]
    topics: Vec<String>,
    /// Only events about this character, ship or object. It is a tag, the name of a vehicle
    /// record, `player 1` for the first player, or the number behind the `#` in the list.
    #[arg(long)]
    actor: Option<String>,
    /// Only events from this mod, by its ID. `engine` means the game itself.
    #[arg(long = "from")]
    sender: Option<String>,
    /// Only events from this tick on. The game has 125 ticks in a second.
    #[arg(long, default_value_t = 0)]
    from_tick: u64,
    /// Only events up to this tick.
    #[arg(long, default_value_t = u64::MAX, hide_default_value = true)]
    to_tick: u64,
    /// Print how many events of each topic there are, and not the events.
    #[arg(long)]
    count: bool,
    /// Write each event as one line of JSON.
    #[arg(long)]
    json: bool,
    /// Write the log into this file, and not to the screen.
    #[arg(long, value_name = "FILE")]
    out: Option<PathBuf>,
}

impl LogArgs {
    /// The events that somebody wants.
    pub fn filter(&self) -> LogFilter {
        LogFilter {
            topics: self.topics.clone(),
            actor: self.actor.clone(),
            sender: self.sender.clone(),
            ticks: self.from_tick..=self.to_tick,
        }
    }

    /// Whether somebody wants the log as JSON.
    pub fn json(&self) -> bool {
        self.json
    }

    /// The file for the log. Without one, the log goes to the screen.
    pub fn out(&self) -> Option<&Path> {
        self.out.as_deref()
    }

    /// Opens the place where the log goes.
    pub fn writer(&self) -> Result<LogWriter<'static>, String> {
        let out: Box<dyn Write> = match &self.out {
            Some(path) => {
                let file = File::create(path);
                let file = file.map_err(|why| format!("{}: {why}", path.display()))?;
                Box::new(BufWriter::new(file))
            }
            None => Box::new(BufWriter::new(std::io::stdout())),
        };
        Ok(self.writer_into(out))
    }

    /// Writes the log into `out`.
    pub fn writer_into<'o>(&self, out: Box<dyn Write + 'o>) -> LogWriter<'o> {
        LogWriter {
            out,
            count: self.count,
            json: self.json,
            topics: BTreeMap::new(),
            failed: None,
        }
    }
}

/// Writes a log, and counts its events.
pub struct LogWriter<'o> {
    out: Box<dyn Write + 'o>,
    count: bool,
    json: bool,
    /// How many events of each topic came.
    topics: BTreeMap<String, u64>,
    /// Why the log could not be written any more.
    failed: Option<Error>,
}

/// How many events and topics a log has. As text it is `12 events of 3 topics`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Counted {
    pub events: u64,
    pub topics: usize,
}

impl fmt::Display for Counted {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} events of {} topics", self.events, self.topics)
    }
}

impl LogWriter<'_> {
    /// Takes the next event of the log.
    pub fn take(&mut self, entry: &LogEntry) {
        *self.topics.entry(entry.topic.clone()).or_insert(0) += 1;
        if self.count || self.failed.is_some() {
            return;
        }
        let written = match self.json {
            true => writeln!(self.out, "{}", entry.json()),
            false => writeln!(self.out, "{entry}"),
        };
        self.failed = written.err();
    }

    /// Writes what is left. The answer says how many events and topics there were.
    pub fn end(mut self) -> Result<Counted, String> {
        if self.count {
            for (topic, count) in &self.topics {
                let written = match self.json {
                    true => writeln!(self.out, "{}", count_json(topic, *count)),
                    false => writeln!(self.out, "{}", count_line(topic, *count)),
                };
                self.failed = self.failed.or(written.err());
            }
        }
        if let Some(why) = self.failed.or(self.out.flush().err()) {
            // Somebody who reads only the first lines closes the pipe.
            if why.kind() != ErrorKind::BrokenPipe {
                return Err(format!("The log could not be written: {why}"));
            }
        }
        Ok(Counted {
            events: self.topics.values().sum(),
            topics: self.topics.len(),
        })
    }
}
