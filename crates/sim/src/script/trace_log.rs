//! The trace of the scripts: which ones ran and what they called
//! (`super::Report`). A busy area makes thousands of calls a second, and in a
//! played game nobody reads its trace, so a line must take little time to
//! keep. Each line is written as plain bytes into a block of lines, and
//! becomes text only when the trace is read. A block whose lines are too old
//! is written over by the next lines, so a full trace asks for no new memory.

use super::{TRACE_LINES, TRACE_TAIL, name};
use script_ncs::vm::{Handle, ObjectId, Value};
use std::collections::VecDeque;
use std::fmt::Write as _;

/// The lines of one block of the tail.
const TRACE_BLOCK: usize = 1000;

/// The first `TRACE_LINES` lines and the last `TRACE_TAIL`, those between
/// dropped.
#[derive(Debug, Clone, Default)]
pub(super) struct TraceLog {
    first: Block,
    /// The lines after the first, the oldest block in front. Every block but
    /// the last has `TRACE_BLOCK` lines.
    tail: VecDeque<Block>,
    /// The lines written after the first, the dropped ones too.
    after_first: usize,
}

/// Lines written one after the other: a letter for the kind of line, then
/// its parts.
#[derive(Debug, Clone, Default)]
struct Block {
    bytes: Vec<u8>,
    lines: usize,
}

impl TraceLog {
    /// Adds a line that is text already.
    pub fn text(&mut self, text: &str) {
        self.room().put(b't').put_text(text);
    }

    /// Adds the start of `script` for `caller` at `ms` (sim time), as
    /// `deferred` code or not.
    pub fn run(&mut self, ms: u64, script: &str, caller: ObjectId, deferred: bool) {
        self.room()
            .put(if deferred { b'd' } else { b'r' })
            .put_bytes(ms.to_le_bytes())
            .put_bytes(caller.0.to_le_bytes())
            .put_text(script);
    }

    /// Adds the call of `routine` with `args` at `ms` (sim time), whether it
    /// is a `gap`, and the `value` it returned (none for a routine that
    /// returns nothing).
    pub fn call(
        &mut self,
        ms: u64,
        routine: &str,
        args: &[Value],
        gap: bool,
        value: Option<&Value>,
    ) {
        let line = self
            .room()
            .put(if gap { b'g' } else { b'c' })
            .put_bytes(ms.to_le_bytes())
            .put_text(routine)
            .put_bytes((args.len() as u32).to_le_bytes());
        for arg in args {
            line.put_value(Some(arg));
        }
        line.put_value(value);
    }

    /// The first lines, as many as `most`.
    pub fn first_lines(&self, most: usize) -> Vec<String> {
        self.first.texts().take(most).collect()
    }

    /// The last lines (`TRACE_TAIL`).
    pub fn last_lines(&self) -> Vec<String> {
        let kept: usize = self.tail.iter().map(|block| block.lines).sum();
        self.tail
            .iter()
            .flat_map(Block::texts)
            .skip(kept.saturating_sub(TRACE_TAIL))
            .collect()
    }

    /// How many lines between the first and the last are dropped.
    pub fn dropped(&self) -> usize {
        self.after_first.saturating_sub(TRACE_TAIL)
    }

    /// The block for the next line, which counts as written.
    fn room(&mut self) -> &mut Block {
        let block = if self.first.lines < TRACE_LINES {
            &mut self.first
        } else {
            self.after_first += 1;
            if self
                .tail
                .back()
                .is_none_or(|last| last.lines == TRACE_BLOCK)
            {
                // Every block is full here. When enough newer ones have the
                // last `TRACE_TAIL` lines, the oldest is used again.
                let oldest = (self.tail.len() > TRACE_TAIL.div_ceil(TRACE_BLOCK))
                    .then(|| self.tail.pop_front())
                    .flatten();
                let mut block = oldest.unwrap_or_else(Block::default);
                block.bytes.clear();
                block.lines = 0;
                self.tail.push_back(block);
            }
            let last = self.tail.len() - 1;
            &mut self.tail[last]
        };
        block.lines += 1;
        block
    }
}

impl Block {
    fn put(&mut self, byte: u8) -> &mut Self {
        self.bytes.push(byte);
        self
    }

    fn put_bytes<const N: usize>(&mut self, bytes: [u8; N]) -> &mut Self {
        self.bytes.extend_from_slice(&bytes);
        self
    }

    fn put_text(&mut self, text: &str) -> &mut Self {
        self.put_bytes((text.len() as u32).to_le_bytes());
        self.bytes.extend_from_slice(text.as_bytes());
        self
    }

    /// A value, or none for a value that is not there. Deferred code is kept
    /// as code only, not which.
    fn put_value(&mut self, value: Option<&Value>) {
        match value {
            None => self.put(b'-'),
            Some(Value::Action(_)) => self.put(b'a'),
            Some(Value::Int(v)) => self.put(b'i').put_bytes(v.to_le_bytes()),
            Some(Value::Float(v)) => self.put(b'f').put_bytes(v.to_le_bytes()),
            Some(Value::Object(id)) => self.put(b'o').put_bytes(id.0.to_le_bytes()),
            Some(Value::String(text)) => self.put(b's').put_text(text),
            Some(Value::Effect(handle)) => self.put(b'e').put_bytes(handle.0.to_le_bytes()),
            Some(Value::Event(handle)) => self.put(b'v').put_bytes(handle.0.to_le_bytes()),
            Some(Value::Location(handle)) => self.put(b'l').put_bytes(handle.0.to_le_bytes()),
            Some(Value::Talent(handle)) => self.put(b'n').put_bytes(handle.0.to_le_bytes()),
            Some(Value::Vector([x, y, z])) => self
                .put(b'x')
                .put_bytes(x.to_le_bytes())
                .put_bytes(y.to_le_bytes())
                .put_bytes(z.to_le_bytes()),
        };
    }

    /// The lines as the trace shows them.
    fn texts(&self) -> impl Iterator<Item = String> + '_ {
        let mut bytes = Reader(&self.bytes);
        std::iter::from_fn(move || bytes.line())
    }
}

/// The sim time `ms` as the trace shows it, in seconds.
pub(super) fn time(ms: u64) -> String {
    format!("{:>8.2}s", ms as f64 / 1000.0)
}

/// What is left to read of a block. Every reading is `None` at its end.
pub struct Reader<'a>(&'a [u8]);

impl<'a> Reader<'a> {
    fn bytes<const N: usize>(&mut self) -> Option<[u8; N]> {
        let (bytes, rest) = self.0.split_first_chunk()?;
        self.0 = rest;
        Some(*bytes)
    }

    fn text(&mut self) -> Option<&'a str> {
        let len = u32::from_le_bytes(self.bytes()?) as usize;
        let (text, rest) = self.0.split_at_checked(len)?;
        self.0 = rest;
        std::str::from_utf8(text).ok()
    }

    fn time(&mut self) -> Option<String> {
        self.bytes().map(u64::from_le_bytes).map(time)
    }

    fn line(&mut self) -> Option<String> {
        let [kind] = self.bytes()?;
        match kind {
            b't' => self.text().map(str::to_string),
            b'r' | b'd' => {
                let time = self.time()?;
                let caller = name(ObjectId(u32::from_le_bytes(self.bytes()?)));
                let what = if kind == b'd' { "deferred" } else { "run" };
                Some(format!("{time} {what} {} for {caller}", self.text()?))
            }
            _ => self.call(kind == b'g'),
        }
    }

    /// A call: when, the routine and its arguments, and what it returned.
    fn call(&mut self, gap: bool) -> Option<String> {
        let mut line = format!("{}   {}(", self.time()?, self.text()?);
        for n in 0..u32::from_le_bytes(self.bytes()?) {
            let comma = if n > 0 { ", " } else { "" };
            let _ = write!(line, "{comma}{}", self.value()??);
        }
        line.push(')');
        if gap {
            line.push_str("  (gap)");
        }
        // An empty string is no answer worth showing.
        if let Some(value) = self.value()?.filter(|value| value != "\"\"") {
            let _ = write!(line, " = {value}");
        }
        Some(line)
    }

    /// A value as the trace shows it, or the none that was kept.
    fn value(&mut self) -> Option<Option<String>> {
        let [kind] = self.bytes()?;
        Some(Some(match kind {
            b'-' => return Some(None),
            b'a' => "<code>".to_string(),
            b'i' => i32::from_le_bytes(self.bytes()?).to_string(),
            b'f' => f32::from_le_bytes(self.bytes()?).to_string(),
            b'o' => name(ObjectId(u32::from_le_bytes(self.bytes()?))),
            b's' => format!("{:?}", self.text()?),
            b'x' => {
                let mut axis = || self.bytes().map(f32::from_le_bytes);
                format!("{:?}", Value::Vector([axis()?, axis()?, axis()?]))
            }
            _ => {
                let handle = Handle(u32::from_le_bytes(self.bytes()?));
                let value = match kind {
                    b'e' => Value::Effect(handle),
                    b'v' => Value::Event(handle),
                    b'l' => Value::Location(handle),
                    _ => Value::Talent(handle),
                };
                format!("{value:?}")
            }
        }))
    }
}
