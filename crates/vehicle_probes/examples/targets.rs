//! Measures what the design of vehicles and space promises about time and memory:
//! `cargo run --release -p vehicle_probes --example targets -- 10`
//!
//! The number is for how many seconds each battle goes on. Each line has the limit of the design
//! for a computer of the class M4 Pro. Without the word `rule` the program only prints the
//! numbers. With it the program fails when one of them is over its limit.

use std::alloc::{GlobalAlloc, Layout, System};
use std::process::ExitCode;
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};

use vehicle_probes::{battle, targets};

/// Counts the bytes that are in use.
struct Counting;

static NOW: AtomicUsize = AtomicUsize::new(0);

// SAFETY: every call goes to `System` with the values it came with.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        NOW.fetch_add(layout.size(), Relaxed);
        unsafe { System.alloc(layout) }
    }

    unsafe fn dealloc(&self, at: *mut u8, layout: Layout) {
        NOW.fetch_sub(layout.size(), Relaxed);
        unsafe { System.dealloc(at, layout) }
    }
}

#[global_allocator]
static COUNTING: Counting = Counting;

/// The lines of the report, and whether each number is within its limit.
#[derive(Default)]
struct Report {
    over: usize,
}

impl Report {
    fn line(&mut self, what: &str, (value, most): (f64, f64), unit: &str) {
        let is_over = value > most;
        self.over += usize::from(is_over);
        let word = if is_over { "over the limit" } else { "" };
        println!("{what:<52} {value:>8.3} {unit:<5} limit {most:>6} {word}");
    }
}

/// How many systems the galaxy has that is measured.
const SYSTEMS: usize = 1_000;

fn measure(seconds: u32, report: &mut Report) -> Result<(), String> {
    let frames = sim_probes::airlock_probes::frame_costs(63, 2_000)?;
    report.line(
        "64 frames with their airlocks, per tick",
        (frames, 0.05),
        "ms",
    );

    let handling = targets::handling_us(20_000)?;
    let slowest = handling.iter().max_by(|a, b| a.1.total_cmp(&b.1));
    let (name, slowest) = slowest.ok_or("no vehicle can move")?;
    let what = format!("the slowest handling step ({name})");
    report.line(&what, (*slowest, 2.0), "us");

    let memory = targets::memory()?;
    report.line(
        "a courier without its parts",
        (memory.ship as f64, 1_024.0),
        "bytes",
    );
    report.line("each fitted part", (memory.part as f64, 32.0), "bytes");

    let small = targets::galaxy_of(0)?;
    let before = NOW.load(Relaxed);
    let large = targets::galaxy_of(SYSTEMS)?;
    let megabytes = NOW.load(Relaxed).saturating_sub(before) as f64 / f64::from(1 << 20);
    println!(
        "{} systems, {} more than kjk has",
        large.systems().count(),
        large.systems().count() - small.systems().count()
    );
    report.line(
        "the memory of the catalogue of these systems",
        (megabytes, 8.0),
        "MB",
    );

    // The player's own ship is in the battle too, so all ships of the second one have full detail.
    // In the first and in the last one the rule says how many do.
    for (ships, detailed, most) in [
        (64, None, 0.3),
        (300, Some(301), 1.5),
        (300, Some(64), 1.5),
        (500, None, 2.4),
    ] {
        let fought = battle::run(battle::Setup {
            ships,
            seconds,
            detailed,
            ..battle::Setup::default()
        })?;
        let mean = |times: &[f64]| battle::spread(times)[0];
        // A tick also makes a snapshot and its hash, which are no stages of vehicles.
        let stages = mean(&fought.ticks) - mean(&fought.snapshots) - mean(&fought.hashes);
        let detail = detailed.map_or(String::new(), |most: i32| {
            format!(" with {} at full detail", most.min(ships as i32))
        });
        let what = format!("a tick of a battle of {ships} ships{detail}");
        report.line(&what, (stages, most), "ms");
    }
    Ok(())
}

fn main() -> ExitCode {
    vehicle_probes::begin();
    sim::set_default_stage_plugins(Vec::new());
    let mut words = std::env::args().skip(1);
    let Ok(seconds) = words.next().map_or(Ok(10), |word| word.parse()) else {
        eprintln!("usage: targets [SECONDS] [rule]");
        return ExitCode::FAILURE;
    };
    let is_judged = words.next().is_some_and(|word| word == "rule");
    let mut report = Report::default();
    if let Err(error) = measure(seconds, &mut report) {
        eprintln!("{error}");
        return ExitCode::FAILURE;
    }
    if is_judged && report.over > 0 {
        println!(
            "The check failed: {} numbers are over their limits.",
            report.over
        );
        return ExitCode::FAILURE;
    }
    ExitCode::SUCCESS
}
