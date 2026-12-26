//! Mixes the skin on a thread of its own, so that the window never waits.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::time::Instant;

use asset_odyssey::texture::{TextureFacts, TextureIr};

use super::look::{Rgba, texture};
use super::skin::{EngineMaps, Folders, LAYERS, Layer, Mixer, Recipe};

/// The three pictures of a face's skin.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Which {
    Color,
    Normal,
    Rm,
}

pub(crate) const WHICH: [Which; 3] = [Which::Color, Which::Normal, Which::Rm];

/// What the worker makes next.
#[derive(Debug, Clone)]
pub(crate) struct Job {
    pub(crate) folders: Folders,
    pub(crate) recipe: Recipe,
    /// Texels along each side. None is the size of the base picture.
    pub(crate) size: Option<usize>,
    /// The pictures that are needed, in the order of `WHICH`.
    pub(crate) wanted: [bool; 3],
}

#[derive(Debug)]
pub(crate) struct Done {
    /// The pictures without their material keys, or the reason why there are
    /// none.
    pub(crate) pictures: Result<Vec<(Which, TextureIr)>, String>,
    /// The mix was stopped before it was finished, so there are no pictures.
    pub(crate) stopped: bool,
    pub(crate) full: bool,
    pub(crate) ms: f32,
    /// The memory that the base pictures and masks take, in bytes.
    pub(crate) bytes: usize,
}

type Next = Arc<(Mutex<Option<Job>>, Condvar)>;

pub(crate) struct Worker {
    next: Next,
    done: Mutex<Receiver<Done>>,
    stop: Arc<AtomicBool>,
}

impl Worker {
    pub(crate) fn start() -> Self {
        let next = Next::default();
        let (send, done) = channel();
        let queue = Arc::clone(&next);
        let stop = Arc::new(AtomicBool::new(false));
        let stopped = Arc::clone(&stop);
        std::thread::Builder::new()
            .name("skin mixer".into())
            .spawn(move || run(&queue, &send, &stopped))
            .ok();
        Self {
            next,
            done: Mutex::new(done),
            stop,
        }
    }

    /// Asks for a job. The caller waits for its answer before it asks for the
    /// next one.
    pub(crate) fn ask(&self, job: Job) {
        self.stop.store(false, Ordering::Relaxed);
        let (next, bell) = &*self.next;
        *next.lock().unwrap_or_else(PoisonError::into_inner) = Some(job);
        bell.notify_one();
    }

    /// Stops the present job as soon as possible. Its answer still comes.
    pub(crate) fn stop(&self) {
        self.stop.store(true, Ordering::Relaxed);
    }

    pub(crate) fn finished(&self) -> Option<Done> {
        let done = self.done.lock().unwrap_or_else(PoisonError::into_inner);
        done.try_recv().ok()
    }
}

fn run(queue: &Next, send: &Sender<Done>, stop: &AtomicBool) {
    let mut mixer: Option<Mixer> = None;
    loop {
        let job = {
            let (next, bell) = &**queue;
            let mut next = next.lock().unwrap_or_else(PoisonError::into_inner);
            loop {
                match next.take() {
                    Some(job) => break job,
                    None => next = bell.wait(next).unwrap_or_else(PoisonError::into_inner),
                }
            }
        };
        let start = Instant::now();
        let pictures = pictures(&mut mixer, &job, stop);
        let done = Done {
            stopped: stop.load(Ordering::Relaxed),
            pictures,
            full: job.size.is_none(),
            ms: start.elapsed().as_secs_f32() * 1000.0,
            bytes: mixer.as_ref().map_or(0, Mixer::bytes),
        };
        if send.send(done).is_err() {
            return;
        }
    }
}

/// Gives the mixer the pictures of `folders`, and reads them when they are
/// not in memory.
pub(crate) fn open<'a>(
    mixer: &'a mut Option<Mixer>,
    folders: &Folders,
) -> Result<&'a mut Mixer, String> {
    let same = mixer.as_ref().is_some_and(|mixer| {
        let old = mixer.folders();
        old.face == folders.face && old.layers == folders.layers
    });
    if !same {
        *mixer = None;
        *mixer = Some(Mixer::open(folders.clone())?);
    }
    let mixer = mixer.as_mut().ok_or("the skin pictures are not loaded")?;
    mixer.set_styles(folders);
    Ok(mixer)
}

fn pictures(
    mixer: &mut Option<Mixer>,
    job: &Job,
    stop: &AtomicBool,
) -> Result<Vec<(Which, TextureIr)>, String> {
    let mixer = open(mixer, &job.folders)?;
    let size = job.size.unwrap_or_else(|| mixer.full_size());
    let maps = mixer.engine(&job.recipe, size, job.wanted, stop)?;
    Ok(textures(maps, stop))
}

fn textures(maps: EngineMaps, stop: &AtomicBool) -> Vec<(Which, TextureIr)> {
    let size = maps.size;
    [maps.color, maps.normal, maps.rm]
        .into_iter()
        .zip(WHICH)
        .take_while(|_| !stop.load(Ordering::Relaxed))
        .filter_map(|(data, which)| Some((data?, which)))
        .map(|(data, which)| {
            let picture = Rgba {
                width: size,
                height: size,
                data,
            };
            let facts = TextureFacts {
                sort_key: Some(1.0),
                ..TextureFacts::default()
            };
            (which, texture(&picture, which == Which::Normal, facts))
        })
        .collect()
}

/// Which pictures of the skin differ between two recipes.
pub(crate) fn differs(a: &Recipe, b: &Recipe) -> [bool; 3] {
    if a.base != b.base {
        return [true; 3];
    }
    let mut out = [a.tone != b.tone, a.pores != b.pores, false];
    for def in &LAYERS {
        let (a, b) = (a.layers.get(def.id), b.layers.get(def.id));
        if a == b {
            continue;
        }
        let has = |layer: Option<&Layer>, height: bool| match layer {
            Some(Layer::Values {
                rough, height: h, ..
            }) => {
                if height {
                    h.is_some()
                } else {
                    rough.is_some_and(|r| r != 0.0)
                }
            }
            _ => false,
        };
        if def.height.is_some() || has(a, true) || has(b, true) {
            out[1] = true;
        } else {
            out[0] = true;
        }
        if def.rough != 0.0 || has(a, false) || has(b, false) {
            out[2] = true;
        }
    }
    out
}
