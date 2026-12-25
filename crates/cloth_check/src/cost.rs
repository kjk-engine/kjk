//! How long the cloth of one frame takes.
//!
//! Other programs often work on the same machine. The clock then also counts the pauses in which
//! one of them had the processor. So the time that this thread itself had the processor is
//! measured too.

#[cfg(windows)]
use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, LazyLock};
use std::time::{Duration, Instant};

/// The times of the frames of a clip, in milliseconds.
pub struct Costs {
    /// The least time by the clock that each frame took in all runs.
    pub clock: Vec<f32>,
    /// The time on the processor of each frame, one list for each run.
    pub runs: Vec<Vec<f32>>,
    /// The pose, the skin, the contacts, the passes and the drawing by the clock, each as the
    /// sum of all frames.
    pub parts: [f32; 5],
}

impl Costs {
    /// The middle of all runs of what `get` tells about the sorted frames of one run.
    pub fn middle(&self, get: impl Fn(&[f32]) -> f32) -> f32 {
        let mut all: Vec<f32> = (self.runs.iter().filter(|run| !run.is_empty()))
            .map(|run| {
                let mut run = run.clone();
                run.sort_by(f32::total_cmp);
                get(&run)
            })
            .collect();
        all.sort_by(f32::total_cmp);
        all.get(all.len() / 2).copied().unwrap_or(0.0)
    }
}

/// Measures one piece of work.
pub struct Watch {
    clock: Instant,
    cycles: Option<u64>,
}

impl Watch {
    pub fn start() -> Watch {
        LazyLock::force(&PER_MS);
        Watch {
            clock: Instant::now(),
            cycles: cycles(),
        }
    }

    /// The time by the clock and the time on the processor since the start, in milliseconds.
    /// Where the system does not tell the second one, it is the same as the first.
    pub fn stop(&self) -> [f32; 2] {
        let own = cycles();
        let clock = self.clock.elapsed().as_secs_f32() * 1e3;
        let own = (self.cycles.zip(own))
            .filter(|_| *PER_MS > 0.0)
            .map(|(from, to)| ((to - from) as f64 / *PER_MS) as f32);
        [clock, own.unwrap_or(clock)]
    }
}

/// How many cycles the thread counts in a millisecond in which nothing else runs. A thread that
/// is held up counts fewer of them, so the most in many short tries is right.
static PER_MS: LazyLock<f64> = LazyLock::new(|| {
    let one = || {
        let (clock, from) = (Instant::now(), cycles()?);
        while clock.elapsed() < Duration::from_millis(2) {
            std::hint::spin_loop();
        }
        let gone = cycles()? - from;
        Some(gone as f64 / (clock.elapsed().as_secs_f64() * 1e3))
    };
    (0..20).filter_map(|_| one()).fold(0.0, f64::max)
});

/// Keeps other programs away from the processor core of this thread while it lives.
///
/// Two threads share a core. When another program works on the second one, this thread gets only
/// about two thirds of the speed, and its time on the processor does not tell that. So a second
/// thread of this program takes that place and does nothing there.
pub struct Alone(Arc<AtomicBool>);

impl Alone {
    pub fn new() -> Alone {
        /// The two halves of one core.
        const CORE: [u32; 2] = [10, 11];
        let done = Arc::new(AtomicBool::new(false));
        let own = done.clone();
        std::thread::spawn(move || {
            take(CORE[1]);
            while !own.load(Ordering::Relaxed) {
                std::hint::spin_loop();
            }
        });
        take(CORE[0]);
        Alone(done)
    }
}

impl Drop for Alone {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Relaxed);
    }
}

#[cfg(windows)]
#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetCurrentThread() -> *mut c_void;
    fn QueryThreadCycleTime(thread: *mut c_void, cycles: *mut u64) -> i32;
    fn SetThreadAffinityMask(thread: *mut c_void, mask: usize) -> usize;
    fn SetThreadPriority(thread: *mut c_void, priority: i32) -> i32;
}

/// Puts this thread on one processor and before all threads of ordinary programs.
#[cfg(windows)]
fn take(processor: u32) {
    const TIME_CRITICAL: i32 = 15;
    // SAFETY: The handle of the own thread is always valid. When the machine has fewer
    // processors, the call changes nothing.
    unsafe {
        SetThreadAffinityMask(GetCurrentThread(), 1 << processor);
        SetThreadPriority(GetCurrentThread(), TIME_CRITICAL);
    }
}

#[cfg(not(windows))]
fn take(_: u32) {}

#[cfg(windows)]
fn cycles() -> Option<u64> {
    let mut out = 0;
    // SAFETY: The handle of the own thread is always valid, and `out` lives through the call.
    let done = unsafe { QueryThreadCycleTime(GetCurrentThread(), &mut out) };
    (done != 0).then_some(out)
}

#[cfg(not(windows))]
fn cycles() -> Option<u64> {
    None
}
