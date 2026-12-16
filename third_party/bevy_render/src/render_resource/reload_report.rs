//! kjk: one log line for every shader reload in a running program.
//!
//! When a shader that pipelines already use is replaced (`PipelineCache::
//! set_shader`), a reload starts. Until every pipeline it queued again is
//! ready or has failed, the shader cache adds the time of each WESL link
//! and of each module that naga makes, and each pipeline adds the time the
//! graphics driver takes to create it. On macOS that driver time is naga's
//! Metal output, Metal's library compile and Metal's pipeline state
//! together. The frame after the last pipeline is ready writes the line.
//!
//! A program that reloads its shaders from disk (kjk's `KJK_SHADER_DIR` or
//! its `disk-shaders` builds) tells `note_shader_file` when it noticed a
//! changed file, and how long after the file was written. Programs that
//! never replace a shader never write the line.

use std::sync::{
    Arc, Mutex, PoisonError,
    atomic::{AtomicU32, AtomicU64, Ordering},
};
use std::time::{Duration, Instant, SystemTime};

use bevy_platform::collections::{HashMap, HashSet};

use bevy_shader::CachedPipelineId;

/// What the reload's work has cost so far, summed over every module and
/// pipeline (on a system that creates pipelines on several threads, the
/// sum is more than the time that passed).
#[derive(Default)]
struct Costs {
    wesl_us: AtomicU64,
    wesl_links: AtomicU32,
    naga_us: AtomicU64,
    driver_us: AtomicU64,
    driver_pipelines: AtomicU32,
    /// The longest pipeline creation: its time and its label.
    longest: Mutex<(u64, String)>,
}

/// Where a reload is, as `Reload::follow` says each frame.
pub(crate) enum Step {
    /// Its pipelines are not all ready, or there is no reload.
    Waiting,
    /// They are all ready since this frame: these are its pipelines.
    Ready(Vec<CachedPipelineId>),
    /// The frame that first drew them is on the GPU: the line to write,
    /// and when they were ready.
    Done(String, Instant),
}

/// Where one pipeline of a reload is, as the pipeline cache says.
pub(crate) enum Progress {
    /// Queued or being created.
    Creating,
    /// Waiting for a shader or an import that is not loaded.
    WaitingForShader,
    /// Created.
    Ready,
    /// Failed, and a new try would fail the same way.
    Failed,
}

/// How long a reload waits for a pipeline whose shader or import is not
/// loaded. An import whose path has a typo never loads, and the reload
/// then counts that pipeline as failed, so that later edits still show.
const SHADER_WAIT: Duration = Duration::from_secs(5);

/// The reload under way, while there is one.
static COSTS: Mutex<Option<Arc<Costs>>> = Mutex::new(None);

/// The files noticed since the last reload started: each file's name, and
/// how long after it was written it was noticed.
static NOTICED: Mutex<Vec<(String, Option<Duration>)>> = Mutex::new(Vec::new());

/// Notes that the program noticed a change to the shader file `name`,
/// written at `written`. The next reload's line names it.
pub fn note_shader_file(name: &str, written: SystemTime) {
    let late = SystemTime::now().duration_since(written).ok();
    NOTICED
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .push((name.to_owned(), late));
}

/// Whether the file `name` that the program noticed is the shader at
/// `path`.
fn is_file_of(name: &str, path: &str) -> bool {
    path == name || path.strip_suffix(name).is_some_and(|rest| rest.ends_with('/'))
}

/// Takes the files noticed that are the shader at `path`.
fn take_noticed(path: &str) -> Vec<(String, Option<Duration>)> {
    let mut noticed = NOTICED.lock().unwrap_or_else(PoisonError::into_inner);
    let (taken, kept) = core::mem::take(&mut *noticed)
        .into_iter()
        .partition(|(name, _)| is_file_of(name, path));
    *noticed = kept;
    taken
}

/// Writes a line when a changed shader file replaced the shader at `path`
/// but no pipeline used a declaration that changed, so nothing is
/// compiled again.
pub(crate) fn nothing_queued(path: &str) {
    if take_noticed(path).is_empty() {
        return;
    }
    let name = path.rsplit('/').next().unwrap_or(path);
    bevy_log::info!(
        target: "shader_reload",
        "shader reload: {name} changed. No pipeline uses a declaration that changed, so none was queued."
    );
}

fn costs() -> Option<Arc<Costs>> {
    COSTS.lock().unwrap_or_else(PoisonError::into_inner).clone()
}

fn micros(since: Instant) -> u64 {
    u64::try_from(since.elapsed().as_micros()).unwrap_or(u64::MAX)
}

/// Adds the time of one WESL link that started at `started`, when a reload
/// is under way.
pub(crate) fn wesl_linked(started: Instant) {
    if let Some(costs) = costs() {
        costs.wesl_us.fetch_add(micros(started), Ordering::Relaxed);
        costs.wesl_links.fetch_add(1, Ordering::Relaxed);
    }
}

/// Adds the time naga took for one module that started at `started`, when a
/// reload is under way.
pub(crate) fn naga_made(started: Instant) {
    if let Some(costs) = costs() {
        costs.naga_us.fetch_add(micros(started), Ordering::Relaxed);
    }
}

/// Runs `create`, the driver's creation of the pipeline `label`, and adds
/// its time when a reload is under way.
pub(crate) fn driver<T>(label: Option<&str>, create: impl FnOnce() -> T) -> T {
    let Some(costs) = costs() else {
        return create();
    };
    let started = Instant::now();
    let made = create();
    let took = micros(started);
    costs.driver_us.fetch_add(took, Ordering::Relaxed);
    costs.driver_pipelines.fetch_add(1, Ordering::Relaxed);
    let mut longest = costs.longest.lock().unwrap_or_else(PoisonError::into_inner);
    if longest.0 < took {
        *longest = (took, label.unwrap_or("a pipeline without a label").to_owned());
    }
    made
}

/// A reload under way, held by the pipeline cache.
pub(crate) struct Reload {
    started: Instant,
    shaders: Vec<String>,
    files: Vec<(String, Option<Duration>)>,
    pipelines: HashSet<CachedPipelineId>,
    costs: Arc<Costs>,
    ready: Option<(Instant, usize)>,
    /// When the last frame followed the reload, and the longest time
    /// between two frames since it started.
    last_frame: Instant,
    longest_frame: Duration,
    /// Since when each pipeline has waited for a shader that is not loaded.
    waiting_for_shader: HashMap<CachedPipelineId, Instant>,
}

impl Reload {
    /// A reload of the shader at `path`, which queued `pipelines` again.
    /// When one is under way already, it takes these pipelines too.
    pub(crate) fn begin(
        under_way: &mut Option<Reload>,
        path: &str,
        pipelines: impl IntoIterator<Item = CachedPipelineId>,
    ) {
        let reload = under_way.get_or_insert_with(|| {
            let costs = Arc::new(Costs::default());
            *COSTS.lock().unwrap_or_else(PoisonError::into_inner) = Some(costs.clone());
            Reload {
                started: Instant::now(),
                shaders: Vec::new(),
                files: Vec::new(),
                pipelines: HashSet::default(),
                costs,
                ready: None,
                last_frame: Instant::now(),
                longest_frame: Duration::ZERO,
                waiting_for_shader: HashMap::default(),
            }
        });
        let name = path.rsplit('/').next().unwrap_or(path).to_owned();
        if !reload.shaders.contains(&name) {
            reload.shaders.push(name);
        }
        reload.files.extend(take_noticed(path));
        for id in pipelines {
            reload.pipelines.insert(id);
            reload.waiting_for_shader.remove(&id);
        }
        reload.ready = None;
    }

    /// Whether `id` is one of the reload's pipelines.
    pub(crate) fn holds(&self, id: CachedPipelineId) -> bool {
        self.pipelines.contains(&id)
    }

    /// Called once a frame, after the queue is processed (in the frame's
    /// `Render` step, before its render graph). `progress` says where each
    /// pipeline is. A pipeline that has waited `SHADER_WAIT` for a shader
    /// that is not loaded counts as failed. In the frame its last pipeline
    /// is ready, it gives its
    /// pipelines back, so that they all draw from that frame on. In the next
    /// frame, whose work holds that first frame, it ends and gives its line
    /// back. The caller writes the line once the GPU has finished that work.
    pub(crate) fn follow(
        under_way: &mut Option<Reload>,
        progress: impl Fn(CachedPipelineId) -> Progress,
    ) -> Step {
        let Some(reload) = under_way.as_mut() else {
            return Step::Waiting;
        };
        let now = Instant::now();
        reload.longest_frame = reload.longest_frame.max(now - reload.last_frame);
        reload.last_frame = now;
        if let Some((ready, failures)) = reload.ready {
            let line = reload.line(ready, failures);
            *under_way = None;
            *COSTS.lock().unwrap_or_else(PoisonError::into_inner) = None;
            return Step::Done(line, ready);
        }
        let mut pending = false;
        let mut failures = 0;
        for &id in &reload.pipelines {
            // A pipeline that waits for a shader is queued again every other
            // frame, so its clock runs until it is created or fails.
            let progress = progress(id);
            if let Progress::WaitingForShader = progress {
                reload.waiting_for_shader.entry(id).or_insert(now);
            }
            let given_up = reload
                .waiting_for_shader
                .get(&id)
                .is_some_and(|since| now - *since >= SHADER_WAIT);
            match progress {
                Progress::Creating | Progress::WaitingForShader if given_up => failures += 1,
                Progress::Creating | Progress::WaitingForShader => pending = true,
                Progress::Ready => {
                    reload.waiting_for_shader.remove(&id);
                }
                Progress::Failed => {
                    reload.waiting_for_shader.remove(&id);
                    failures += 1;
                }
            }
        }
        if pending {
            return Step::Waiting;
        }
        reload.ready = Some((Instant::now(), failures));
        Step::Ready(reload.pipelines.iter().copied().collect())
    }

    /// Writes `line` with the time from `ready` to now, when the GPU has
    /// finished the first frame that drew the new pipelines.
    pub(crate) fn write(line: &str, ready: Instant) {
        bevy_log::info!(
            target: "shader_reload",
            "{line} The GPU finished the first frame with them {:.2} s after they were ready.",
            ready.elapsed().as_secs_f64()
        );
    }

    fn line(&self, ready: Instant, failures: usize) -> String {
        let seconds = |us: u64| us as f64 / 1_000_000.0;
        let costs = &self.costs;
        let mut line = format!(
            "shader reload: {} changed. {} pipelines were ready after {:.2} s",
            self.shaders.join(", "),
            self.pipelines.len(),
            ready.duration_since(self.started).as_secs_f64()
        );
        if failures > 0 {
            line += &format!(", and {failures} of them failed");
        }
        line += ".";
        let late: Vec<f64> = self
            .files
            .iter()
            .filter_map(|(_, late)| late.map(|late| late.as_secs_f64()))
            .collect();
        if let Some(most) = late.iter().copied().reduce(f64::max) {
            line += &format!(" The change was noticed {most:.2} s after the file was written.");
        }
        line += &format!(
            " WESL linked {} modules in {:.2} s, and naga made them in {:.2} s.",
            costs.wesl_links.load(Ordering::Relaxed),
            seconds(costs.wesl_us.load(Ordering::Relaxed)),
            seconds(costs.naga_us.load(Ordering::Relaxed)),
        );
        let driver_pipelines = costs.driver_pipelines.load(Ordering::Relaxed);
        if driver_pipelines > 0 {
            let longest = costs.longest.lock().unwrap_or_else(PoisonError::into_inner);
            line += &format!(
                " The driver created {driver_pipelines} pipelines in {:.2} s, and the longest, {}, took {:.2} s.",
                seconds(costs.driver_us.load(Ordering::Relaxed)),
                longest.1,
                seconds(longest.0),
            );
        }
        line += &format!(
            " The longest frame meanwhile took {:.2} s.",
            self.longest_frame.as_secs_f64()
        );
        line
    }
}

#[cfg(test)]
mod tests {
    use super::is_file_of;

    #[test]
    fn a_noticed_file_is_matched_to_its_shader_path() {
        assert!(is_file_of("odyssey.wesl", "embedded://kjk/odyssey.wesl"));
        assert!(is_file_of("lights/fitted.wesl", "embedded://kjk/lights/fitted.wesl"));
        assert!(!is_file_of("fitted.wesl", "embedded://kjk/unfitted.wesl"));
        assert!(!is_file_of("glow.wesl", "embedded://kjk/odyssey.wesl"));
    }
}
