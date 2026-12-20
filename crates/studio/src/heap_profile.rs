//! A sampling heap profiler for finding what holds Studio's memory, built
//! only with the feature `heap-profile` and started only when the
//! environment variable `KJK_HEAP_PROFILE` names a folder.
//!
//! Each thread counts the bytes it allocates. Every `SAMPLE` bytes, the
//! allocation that crosses the count is noted with its call stack, and it
//! stands for `SAMPLE` bytes. An allocation of `SAMPLE` bytes or more is
//! always noted, for its own size. A noted allocation is forgotten when it is
//! freed. The live notes, summed by call stack, are an estimate of what the
//! heap holds and who allocated it.
//!
//! A thread writes the notes to the folder, with the process's footprint and
//! the graphics card's resources by label (`KJK_GPU_TALLY`, set by `start`):
//! `peak.txt` each time the footprint passes its highest by 256 MB, `tN.txt`
//! every 10 seconds, and `snap-N.txt` when a file named `snap` appears in the
//! folder (the file is then removed). A file named `peak-reset` keeps the
//! peak so far as `peak-N.txt` and starts a new one. `tools/heap-profile.py`
//! names the stacks' functions and sums them.

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::collections::HashMap;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

/// The bytes a thread allocates between two notes.
const SAMPLE: i64 = 256 * 1024;
/// The deepest call stack noted.
const DEPTH: usize = 48;
const SHARDS: usize = 64;

static ON: AtomicBool = AtomicBool::new(false);

thread_local! {
    /// Set while the profiler itself allocates, so that its own maps are
    /// not noted.
    static INSIDE: Cell<bool> = const { Cell::new(false) };
    /// The bytes this thread may still allocate before its next note.
    static LEFT: Cell<i64> = const { Cell::new(SAMPLE) };
}

struct Note {
    bytes: u64,
    depth: u8,
    frames: [usize; DEPTH],
}

type Shard = Mutex<Option<HashMap<usize, Note>>>;

static NOTES: [Shard; SHARDS] = [const { Mutex::new(None) }; SHARDS];

fn shard(ptr: usize) -> &'static Shard {
    &NOTES[(ptr >> 4).wrapping_mul(0x9E37_79B9_7F4A_7C15) >> 58]
}

/// Runs `f` unless the profiler is already running on this thread, with
/// the profiler marked as running.
fn inside(f: impl FnOnce()) {
    let entered = INSIDE
        .try_with(|inside| !inside.replace(true))
        .unwrap_or(false);
    if entered {
        f();
        let _ = INSIDE.try_with(|inside| inside.set(false));
    }
}

fn noted(ptr: *mut u8, size: usize) {
    let size = size as i64;
    let Ok(sampled) = LEFT.try_with(|left| {
        let now = left.get() - size;
        if now > 0 {
            left.set(now);
            None
        } else {
            left.set(SAMPLE);
            Some(size.max(SAMPLE) as u64)
        }
    }) else {
        return;
    };
    let Some(bytes) = sampled else {
        return;
    };
    inside(|| {
        let mut frames = [0usize; DEPTH];
        // SAFETY: `frames` has room for `DEPTH` addresses.
        let depth = unsafe { libc::backtrace(frames.as_mut_ptr().cast(), DEPTH as i32) };
        let note = Note {
            bytes,
            depth: depth.clamp(0, DEPTH as i32) as u8,
            frames,
        };
        let mut shard = shard(ptr as usize)
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        shard.get_or_insert_with(HashMap::new).insert(ptr as usize, note);
    });
}

fn forgotten(ptr: *mut u8) {
    inside(|| {
        let mut shard = shard(ptr as usize)
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(shard) = shard.as_mut() {
            shard.remove(&(ptr as usize));
        }
    });
}

/// The system's allocator, with the notes above when `ON`.
pub struct Sampling;

// SAFETY: every call is the system allocator's; the notes only watch.
unsafe impl GlobalAlloc for Sampling {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        // SAFETY: the caller keeps `alloc`'s contract.
        let ptr = unsafe { System.alloc(layout) };
        if ON.load(Ordering::Relaxed) && !ptr.is_null() {
            noted(ptr, layout.size());
        }
        ptr
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        // SAFETY: the caller keeps `alloc_zeroed`'s contract.
        let ptr = unsafe { System.alloc_zeroed(layout) };
        if ON.load(Ordering::Relaxed) && !ptr.is_null() {
            noted(ptr, layout.size());
        }
        ptr
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        if ON.load(Ordering::Relaxed) {
            forgotten(ptr);
        }
        // SAFETY: the caller keeps `dealloc`'s contract.
        unsafe { System.dealloc(ptr, layout) }
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        if ON.load(Ordering::Relaxed) {
            forgotten(ptr);
        }
        // SAFETY: the caller keeps `realloc`'s contract.
        let moved = unsafe { System.realloc(ptr, layout, new_size) };
        if ON.load(Ordering::Relaxed) && !moved.is_null() {
            noted(moved, new_size);
        }
        moved
    }
}

/// Starts the profiler when `KJK_HEAP_PROFILE` names a folder.
pub fn start() {
    let Some(folder) = std::env::var_os("KJK_HEAP_PROFILE").map(PathBuf::from) else {
        return;
    };
    if let Err(error) = std::fs::create_dir_all(&folder) {
        eprintln!("heap profile: {}: {error}", folder.display());
        return;
    }
    // SAFETY: set before any other thread of the program runs.
    unsafe { std::env::set_var("KJK_GPU_TALLY", "1") };
    ON.store(true, Ordering::Relaxed);
    let spawned = std::thread::Builder::new()
        .name("heap profile".into())
        .spawn(move || write_notes(&folder));
    if let Err(error) = spawned {
        eprintln!("heap profile: {error}");
    }
}

fn write_notes(folder: &Path) {
    const STEP: u64 = 256 * 1024 * 1024;
    let started = Instant::now();
    let mut highest = 0u64;
    let mut next_timed = Duration::ZERO;
    let mut snaps = 0u32;
    loop {
        std::thread::sleep(Duration::from_millis(100));
        let footprint = footprint();
        let write = |name: String| {
            let mut text = String::new();
            inside(|| text = snapshot(footprint, started.elapsed()));
            let _ = std::fs::write(folder.join(name), text);
        };
        if footprint >= highest + STEP {
            highest = footprint;
            write("peak.txt".into());
        }
        if started.elapsed() >= next_timed {
            write(format!("t{}.txt", next_timed.as_secs()));
            next_timed += Duration::from_secs(10);
        }
        let reset = folder.join("peak-reset");
        if reset.exists() {
            let _ = std::fs::remove_file(&reset);
            snaps += 1;
            let _ = std::fs::rename(folder.join("peak.txt"), folder.join(format!("peak-{snaps}.txt")));
            highest = 0;
        }
        let trigger = folder.join("snap");
        if trigger.exists() {
            let _ = std::fs::remove_file(&trigger);
            snaps += 1;
            write(format!("snap-{snaps}.txt"));
        }
    }
}

// libc marks its own declaration deprecated in favour of the mach2 crate.
unsafe extern "C" {
    fn _dyld_get_image_vmaddr_slide(image_index: u32) -> isize;
}

fn footprint() -> u64 {
    let mut info = std::mem::MaybeUninit::<libc::rusage_info_v2>::zeroed();
    // SAFETY: `info` is a rusage_info_v2, the flavour asked for.
    let ok = unsafe {
        libc::proc_pid_rusage(
            std::process::id() as i32,
            libc::RUSAGE_INFO_V2,
            info.as_mut_ptr().cast(),
        )
    } == 0;
    if ok {
        // SAFETY: the call filled it.
        unsafe { info.assume_init() }.ri_phys_footprint
    } else {
        0
    }
}

/// The notes alive now summed by call stack, the graphics card's resources
/// by label, and the footprint, as text.
fn snapshot(footprint: u64, at: Duration) -> String {
    let mut stacks: HashMap<Vec<usize>, (u64, u32)> = HashMap::new();
    for shard in &NOTES {
        let shard = shard.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        for note in shard.iter().flat_map(HashMap::values) {
            let frames = note.frames[..note.depth as usize].to_vec();
            let sum = stacks.entry(frames).or_default();
            sum.0 += note.bytes;
            sum.1 += 1;
        }
    }
    let mut text = String::new();
    let _ = writeln!(text, "seconds {:.1}", at.as_secs_f64());
    let _ = writeln!(text, "footprint {footprint}");
    // SAFETY: image 0 is the program itself.
    let slide = unsafe { _dyld_get_image_vmaddr_slide(0) };
    let _ = writeln!(text, "slide {slide:#x}");
    #[cfg(target_os = "macos")]
    for line in wgpu::hal::tally::report() {
        let _ = writeln!(
            text,
            "gpu\t{}\t{}\t{}\t{}",
            line.kind.name(),
            line.label.replace(['\t', '\n'], " "),
            line.count,
            line.bytes
        );
    }
    let mut stacks: Vec<_> = stacks.into_iter().collect();
    stacks.sort_by_key(|s| std::cmp::Reverse(s.1.0));
    for (frames, (bytes, count)) in stacks {
        let _ = write!(text, "heap\t{bytes}\t{count}\t");
        for (at, frame) in frames.iter().enumerate() {
            let _ = write!(text, "{}{frame:x}", if at == 0 { "" } else { "," });
        }
        text.push('\n');
    }
    text
}
