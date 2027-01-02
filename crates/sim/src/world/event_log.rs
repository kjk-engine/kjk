//! A log of everything that happened in a recorded game, for people who run a server or make a
//! mod (docs/modding-sdk/event-log.md).
//!
//! A recording has the inputs of every tick. When it is replayed, every event happens again, and
//! no filter and no limit of the mods counts for the log. So the log has no gaps.

use std::fmt;
use std::ops::RangeInclusive;
use std::sync::Arc;

use sim_core::cold_cx::DeferredModEvent;
use sim_core::events::{ENGINE, topic_matches};
use sim_core::{CellId, SimId, UniverseId};
use sim_world::craft::CraftBody;
use sim_world::object::Object;
use sim_world::step::{Avatar, Id};

use super::{Clock, Module, SimWorld, Static};
use crate::hooks::Hooks;
use crate::install::Announcement;
use crate::replay::{Divergence, Recording};
use crate::snapshot::Snapshot;
use crate::universe::Universe;
use crate::universe_io::{UniverseRecording, begin_again};
use crate::world::Level;

/// The name of the engine in [`LogEntry::sender`] and in [`LogFilter::sender`].
pub const ENGINE_NAME: &str = "engine";

/// A character, a ship or another thing that an event is about.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LogActor {
    /// It is the same in every save and on every server.
    pub id: UniverseId,
    /// The tag of a character or an object, the record of a vehicle, or `player 1` for the
    /// character of the first player. It is empty when the thing is gone after the tick.
    pub name: String,
}

/// What an event says.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LogPayload {
    /// The facts of an event of the engine, each a name and a value.
    Facts(Vec<(String, String)>),
    /// The text of a mod.
    Text(String),
    /// The bytes of a mod that are no text.
    Bytes(Vec<u8>),
}

/// One event of a log.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LogEntry {
    pub tick: u64,
    /// The time of the game after the tick, in milliseconds.
    pub time_ms: u64,
    pub cell: CellId,
    pub topic: String,
    /// The id of the mod that sent the event, or [`ENGINE_NAME`].
    pub sender: String,
    pub actors: [Option<LogActor>; 2],
    pub payload: LogPayload,
}

/// Which events a log has.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LogFilter {
    /// A topic can end in `*`. Without any topic, the log has all of them.
    pub topics: Vec<String>,
    /// The number or the name of one of the two actors.
    pub actor: Option<String>,
    /// The id of a mod, or [`ENGINE_NAME`].
    pub sender: Option<String>,
    pub ticks: RangeInclusive<u64>,
}

impl Default for LogFilter {
    fn default() -> Self {
        Self {
            topics: Vec::new(),
            actor: None,
            sender: None,
            ticks: 0..=u64::MAX,
        }
    }
}

impl LogFilter {
    pub fn wants(&self, entry: &LogEntry) -> bool {
        let is_topic = self.topics.is_empty()
            || (self.topics.iter()).any(|filter| topic_matches(filter, &entry.topic));
        let is_actor = (self.actor.as_ref())
            .is_none_or(|wanted| entry.actors.iter().flatten().any(|actor| actor.is(wanted)));
        let is_sender = (self.sender.as_ref()).is_none_or(|wanted| *wanted == entry.sender);
        is_topic && is_actor && is_sender && self.ticks.contains(&entry.tick)
    }
}

impl LogActor {
    fn is(&self, wanted: &str) -> bool {
        self.name.eq_ignore_ascii_case(wanted) || wanted.parse() == Ok(self.id.0)
    }
}

impl LogPayload {
    fn of(event: &DeferredModEvent) -> Self {
        let Ok(text) = std::str::from_utf8(&event.payload) else {
            return Self::Bytes(event.payload.clone());
        };
        if event.emitter_mod_index != ENGINE {
            return Self::Text(text.to_owned());
        }
        let facts = text.lines().filter_map(|line| line.split_once('='));
        Self::Facts(
            facts
                .map(|(name, value)| (name.to_owned(), value.to_owned()))
                .collect(),
        )
    }
}

impl LogEntry {
    fn new(event: &DeferredModEvent, world: Option<&SimWorld>, time_ms: u64) -> Self {
        let sender = match event.emitter_mod_index {
            ENGINE => ENGINE_NAME.to_owned(),
            index => world
                .and_then(|world| world.world.resource::<Hooks>().mod_ids.get(&index))
                .map_or_else(|| format!("mod {index}"), Clone::clone),
        };
        let actors = event.actors.map(|actor| {
            actor.map(|id| LogActor {
                id: UniverseId::of(id),
                name: world
                    .and_then(|world| name_of_actor(world, id))
                    .unwrap_or_else(String::new),
            })
        });
        Self {
            tick: event.tick,
            time_ms,
            cell: event.cell,
            topic: event.topic.clone(),
            sender,
            actors,
            payload: LogPayload::of(event),
        }
    }

    /// The entry as one line of JSON.
    pub fn json(&self) -> String {
        let actor = |actor: &Option<LogActor>| match actor {
            Some(LogActor { id, name }) => {
                format!(r#"{{"id":"{}","name":{}}}"#, id.0, quoted(name))
            }
            None => "null".to_owned(),
        };
        let payload = match &self.payload {
            LogPayload::Facts(facts) => {
                let facts = (facts.iter())
                    .map(|(name, value)| format!("{}:{}", quoted(name), quoted(value)));
                format!(r#""facts":{{{}}}"#, facts.collect::<Vec<_>>().join(","))
            }
            LogPayload::Text(text) => format!(r#""text":{}"#, quoted(text)),
            LogPayload::Bytes(bytes) => format!(r#""bytes":"{}""#, hex(bytes)),
        };
        let [first, second] = &self.actors;
        format!(
            r#"{{"tick":{},"time_ms":{},"cell":{},"topic":{},"sender":{},"actors":[{},{}],{payload}}}"#,
            self.tick,
            self.time_ms,
            self.cell.0,
            quoted(&self.topic),
            quoted(&self.sender),
            actor(first),
            actor(second),
        )
    }
}

/// How many events of a topic a log has, as one line of JSON.
pub fn count_json(topic: &str, count: u64) -> String {
    format!(r#"{{"topic":{},"count":{count}}}"#, quoted(topic))
}

/// The same as a line of a list that people read.
pub fn count_line(topic: &str, count: u64) -> String {
    format!("{count:>8}  {}", one_line(topic))
}

/// The entry as a line of a list that people read.
impl fmt::Display for LogEntry {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let (seconds, ms) = (self.time_ms / 1_000, self.time_ms % 1_000);
        write!(f, "{seconds}.{ms:03} s  tick {}  ", self.tick)?;
        write!(f, "cell {}  {}", self.cell.0, one_line(&self.topic))?;
        if self.sender != ENGINE_NAME {
            write!(f, "  from {}", self.sender)?;
        }
        for (role, actor) in ["actor", "other"].iter().zip(&self.actors) {
            match actor {
                Some(LogActor { id, name }) if name.is_empty() => {
                    write!(f, "  {role} #{}", id.0)?;
                }
                Some(LogActor { id, name }) => {
                    write!(f, "  {role} {} #{}", one_line(name), id.0)?;
                }
                None => {}
            }
        }
        match &self.payload {
            LogPayload::Facts(facts) => {
                for (name, value) in facts {
                    write!(f, "  {}={}", one_line(name), one_line(value))?;
                }
                Ok(())
            }
            LogPayload::Text(text) if text.is_empty() => Ok(()),
            LogPayload::Text(text) => write!(f, "  {}", quoted(text)),
            LogPayload::Bytes(bytes) => write!(f, "  bytes {}", hex(bytes)),
        }
    }
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// The text as a string of JSON.
fn quoted(text: &str) -> String {
    let mut out = String::from('"');
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            c => push_visible(&mut out, c),
        }
    }
    out.push('"');
    out
}

/// The text without line breaks and codes for the terminal. A mod chooses its topics, so one with
/// a line break could look like another entry of the list.
fn one_line(text: &str) -> String {
    let mut out = String::new();
    text.chars().for_each(|c| push_visible(&mut out, c));
    out
}

/// Writes a character. A control character becomes the code that JSON has for it.
fn push_visible(out: &mut String, c: char) {
    match c {
        '\n' => out.push_str("\\n"),
        c if c.is_control() => out.push_str(&format!("\\u{:04x}", c as u32)),
        c => out.push(c),
    }
}

/// What a log calls the thing with this id ([`LogActor::name`]). `None` when it is not there.
fn name_of_actor(world: &SimWorld, id: SimId) -> Option<String> {
    let world = &world.world;
    let mut things =
        world.try_query::<(&Id, Option<&Avatar>, Option<&Object>, Option<&CraftBody>)>()?;
    let mut found = things.iter(world).filter(|(at, ..)| at.0 == id);
    let (_, avatar, object, craft) = found.next()?;
    if let Some(object) = object {
        let instances = &world.resource::<Module>().instances;
        return instances.tag(object.index).map(str::to_owned);
    }
    if let Some(craft) = craft {
        let level = &world.resource::<Static>().0;
        return Some(level.vehicles().vehicle(craft.class)?.name.clone());
    }
    avatar.map(|avatar| format!("player {}", u16::from(avatar.0.0) + 1))
}

impl Recording {
    /// Replays the recording in `level`, as [`Recording::play_checked`] does, and gives every
    /// event that `filter` wants to `each`. The events come in the order in which they happened.
    ///
    /// It is an error when the game is not the same again. The recording is compared every few
    /// ticks, so the events since the last comparison before that one can be wrong.
    pub fn log_events(
        &self,
        level: &Level,
        levels: &mut dyn FnMut(&Announcement) -> Result<Level, String>,
        rules: &Arc<rules::RuleBook>,
        filter: &LogFilter,
        each: &mut dyn FnMut(LogEntry),
    ) -> Result<Snapshot, Divergence> {
        self.play_hearing(level, levels, rules, &mut |world| {
            let time_ms = world.world.resource::<Clock>().time_ms;
            for event in world.take_mod_events() {
                let entry = LogEntry::new(&event, Some(world), time_ms);
                if filter.wants(&entry) {
                    each(entry);
                }
            }
        })
    }
}

impl UniverseRecording {
    /// Replays the recording, as [`UniverseRecording::replay`] does, and gives every event of
    /// every cell that `filter` wants to `each`. The events of one tick are in the order of the
    /// cells.
    ///
    /// It is an error when the universe is not the same again. The events before that tick are
    /// right.
    pub fn log_events(
        &self,
        mut level_for_cell: impl FnMut(CellId) -> Level,
        filter: &LogFilter,
        each: &mut dyn FnMut(LogEntry),
    ) -> Result<Universe, String> {
        let mut universe = begin_again(&self.initial_head, &self.rules, &mut level_for_cell)?;
        universe.keep_mod_events(true);
        for tick in &self.ticks {
            tick.repeat(&mut universe, &mut level_for_cell)?;
            let time_ms = universe.campaign().clock.time_ms;
            for event in universe.take_mod_events() {
                let world = universe.cell(event.cell).map(|cell| cell.sim());
                let entry = LogEntry::new(&event, world, time_ms);
                if filter.wants(&entry) {
                    each(entry);
                }
            }
        }
        Ok(universe)
    }
}
