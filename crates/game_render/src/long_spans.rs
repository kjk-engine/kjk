//! `KJK_PERF=long` writes the run's long spans, such as systems and schedules,
//! into `long.tsv`. Each has its thread's processor time beside the time on the
//! clock, which other programs on a busy machine make longer. The file stays
//! small, where the whole trace (`KJK_PERF=1`) grows by gigabytes a minute.

use std::cell::RefCell;
use std::fs::File;
use std::io::Write as _;
use std::path::Path;
use std::sync::Mutex;
use std::time::Instant;

use bevy::log::tracing::Subscriber;
use bevy::log::tracing::field::{Field, Visit};
use bevy::log::tracing::span::{Attributes, Id};
use bevy::log::tracing_subscriber::Layer;
use bevy::log::tracing_subscriber::layer::Context;
use bevy::log::tracing_subscriber::registry::LookupSpan;
use kjk_game::perf::thread_cpu_ms;

/// Shorter spans are left out.
const SHORTEST_MS: f64 = 0.1;

thread_local! {
    /// When each open span of this thread began, and the thread's processor time
    /// at that time.
    static OPEN: RefCell<Vec<(Instant, Option<f64>)>> = const { RefCell::new(Vec::new()) };
}

/// The span's own name and that of its system or schedule.
struct Name(String);

impl Visit for Name {
    fn record_debug(&mut self, field: &Field, value: &dyn std::fmt::Debug) {
        if field.name() == "name" {
            self.0.push_str(&format!(" {value:?}"));
        }
    }
}

pub struct LongSpans {
    started: Instant,
    file: Mutex<File>,
}

impl LongSpans {
    pub fn create(path: &Path) -> std::io::Result<LongSpans> {
        let mut file = File::create(path)?;
        file.write_all(b"start_us\tclock_us\tprocessor_us\tthread\tspan\n")?;
        Ok(LongSpans {
            started: Instant::now(),
            file: Mutex::new(file),
        })
    }
}

impl<S: Subscriber + for<'a> LookupSpan<'a>> Layer<S> for LongSpans {
    fn on_new_span(&self, attributes: &Attributes<'_>, id: &Id, context: Context<'_, S>) {
        let mut name = Name(attributes.metadata().name().to_string());
        attributes.record(&mut name);
        if let Some(span) = context.span(id) {
            span.extensions_mut().insert(name);
        }
    }

    fn on_enter(&self, _: &Id, _: Context<'_, S>) {
        OPEN.with_borrow_mut(|open| open.push((Instant::now(), thread_cpu_ms())));
    }

    fn on_exit(&self, id: &Id, context: Context<'_, S>) {
        let Some((began, cpu)) = OPEN.with_borrow_mut(Vec::pop) else {
            return;
        };
        let clock = began.elapsed().as_secs_f64() * 1e3;
        let Some(span) = context.span(id).filter(|_| clock >= SHORTEST_MS) else {
            return;
        };
        let cpu = cpu.zip(thread_cpu_ms()).map_or(0.0, |(was, now)| now - was);
        let extensions = span.extensions();
        let line = format!(
            "{}\t{:.0}\t{:.0}\t{}\t{}\n",
            began.duration_since(self.started).as_micros(),
            clock * 1e3,
            cpu * 1e3,
            std::thread::current().name().unwrap_or(""),
            extensions.get::<Name>().map_or("", |name| &name.0),
        );
        if let Ok(mut file) = self.file.lock() {
            // A line that is lost, as on a full disk, must not stop the game.
            let _ = file.write_all(line.as_bytes());
        }
    }
}
