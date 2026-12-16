//! Pictures of the view, asked by the console's `screenshot` and by kjk
//! Studio's agent link and `--shot`.
//!
//! A caller asks for a picture (`Pictures::ask`) and gets a ticket. The game
//! takes the pictures in the order they were asked, each once the view has
//! settled (`kjk_game::picture`), and writes each one on a worker thread.
//! The ticket then says when the picture was taken and whether its file was
//! written. A file is written under a temporary name and renamed, so a
//! program that waits for it never reads a picture that is not complete.

use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Instant;

use bevy::prelude::*;
use bevy::render::render_resource::TextureFormat;
use bevy::render::view::screenshot::ScreenshotCaptured;

/// When a picture is taken.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Settle {
    /// In the frame it is next in the queue. The console's `screenshot`
    /// waits for its own settle before it asks, so that it captures the frame
    /// it always captured, one rendered frame for each frame of a `clip`.
    Now,
    /// Once the view has settled (`kjk_game::picture`), for a picture after
    /// a camera move or a shader edit.
    View,
}

/// A picture asked of the view.
pub struct PictureRequest {
    /// The file it is written to. Its extension names the format.
    pub path: PathBuf,
    /// The image it is taken of. `None` takes the frame the run draws
    /// (`CaptureTarget`).
    pub of: Option<Handle<Image>>,
    /// The size the run's frame is brought to first, for a run without a
    /// window.
    pub size: Option<(u32, u32)>,
    /// When it is taken.
    pub settle: Settle,
}

/// What became of one picture: its file, why it was not written, and a
/// note when it was taken before the view had settled.
#[derive(Clone, Debug)]
pub struct Outcome {
    pub path: PathBuf,
    pub error: Option<String>,
    pub note: Option<String>,
}

/// How many pictures the tickets remember, the latest ones.
const KEPT: usize = 8;

/// What the writer threads share with the main world.
#[derive(Default)]
struct Shared {
    /// The pictures taken, by ticket, each with the game's time it shows
    /// (`GameClock`).
    taken: VecDeque<(u64, Option<f64>)>,
    /// The pictures written or refused, by ticket.
    outcomes: VecDeque<(u64, Outcome)>,
    /// How many outcomes were ever added.
    added: u64,
}

impl Shared {
    fn add_outcome(&mut self, ticket: u64, outcome: Outcome) {
        self.outcomes.push_back((ticket, outcome));
        self.added += 1;
        if self.outcomes.len() > KEPT {
            self.outcomes.pop_front();
        }
    }
}

/// The pictures asked and not yet taken, and what became of the latest
/// ones.
#[derive(Resource, Default)]
pub struct Pictures {
    queue: VecDeque<(u64, PictureRequest)>,
    next_ticket: u64,
    shared: Arc<Mutex<Shared>>,
    /// Pictures taken whose file is not yet written or refused.
    writing: Arc<AtomicUsize>,
}

impl Pictures {
    fn shared(&self) -> std::sync::MutexGuard<'_, Shared> {
        self.shared.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Asks for a picture, which is taken after every picture asked before
    /// it. Returns its ticket.
    pub fn ask(&mut self, request: PictureRequest) -> u64 {
        let ticket = self.next_ticket;
        self.next_ticket += 1;
        self.queue.push_back((ticket, request));
        ticket
    }

    /// The picture to take next, and its ticket.
    pub fn next(&self) -> Option<(u64, &PictureRequest)> {
        self.queue
            .front()
            .map(|(ticket, request)| (*ticket, request))
    }

    /// Gives up the next picture without taking it, for the reason `why`.
    pub fn refuse(&mut self, why: String) {
        if let Some((ticket, request)) = self.queue.pop_front() {
            error!(target: "console", "picture: {}: {why}", request.path.display());
            self.shared().add_outcome(
                ticket,
                Outcome {
                    path: request.path,
                    error: Some(why),
                    note: None,
                },
            );
        }
    }

    /// Takes the next picture: the frame the caller captures now. `clock`
    /// is the game's time it shows. `note` says why the view had not
    /// settled, when the wait for it ran out. Returns what writes the
    /// captured frame.
    pub fn take_next(
        &mut self,
        clock: Option<f64>,
        note: Option<String>,
    ) -> Option<impl FnMut(On<ScreenshotCaptured>) + use<>> {
        let (ticket, request) = self.queue.pop_front()?;
        // An older file of that name goes now, so the file is there again
        // only once this picture is written whole. Removed when the picture
        // was asked, it would come back when a picture asked before this
        // one to the same file was written.
        let _ = std::fs::remove_file(&request.path);
        if let Some(note) = &note {
            warn!(target: "console", "picture: {}: {note}", request.path.display());
        }
        let mut shared = self.shared();
        shared.taken.push_back((ticket, clock));
        if shared.taken.len() > KEPT {
            shared.taken.pop_front();
        }
        drop(shared);
        Some(self.writer(request.path, Some(ticket), note, request.settle))
    }

    /// What writes a captured frame to `path` on a worker thread, and records
    /// the result under `ticket`. A frame that is never captured counts as
    /// written once the screenshot is gone.
    pub fn writer(
        &self,
        path: PathBuf,
        ticket: Option<u64>,
        note: Option<String>,
        settle: Settle,
    ) -> impl FnMut(On<ScreenshotCaptured>) + use<> {
        let mut writing = Some(Writing::new(
            &self.writing,
            ticket.map(|ticket| (ticket, path.clone(), self.shared.clone())),
        ));
        let shared = self.shared.clone();
        let asked = Instant::now();
        move |mut captured: On<ScreenshotCaptured>| {
            let Some(writing) = writing.take() else {
                return;
            };
            // The image is handed to the writer, not copied: nothing reads
            // the captured event after its observers.
            let image = std::mem::take(&mut captured.image);
            let path = path.clone();
            let shared = shared.clone();
            let note = note.clone();
            let write = move || {
                let result = write_picture(image, &path);
                match &result {
                    Ok(()) if settle == Settle::View => info!(
                        target: "console",
                        "picture: {} written {:.2} s after it was taken",
                        path.display(),
                        asked.elapsed().as_secs_f64()
                    ),
                    Ok(()) => {}
                    Err(why) => error!(target: "console", "picture: {}: {why}", path.display()),
                }
                if let Some(ticket) = ticket {
                    shared
                        .lock()
                        .unwrap_or_else(PoisonError::into_inner)
                        .add_outcome(
                            ticket,
                            Outcome {
                                path,
                                error: result.err(),
                                note,
                            },
                        );
                }
                drop(writing);
            };
            // The console's screenshot (`Settle::Now`) is written on the
            // thread that receives it, as before the picture module, so its
            // script goes on in the next frame and a `clip` renders one
            // frame for each frame it captures. A picture of a settled view
            // is written on a worker thread.
            match settle {
                Settle::Now => write(),
                Settle::View => {
                    std::thread::spawn(write);
                }
            }
        }
    }

    /// Whether the picture of `ticket` was taken, and then the game's time
    /// it shows.
    pub fn taken(&self, ticket: u64) -> Option<Option<f64>> {
        let shared = self.shared();
        let taken = shared.taken.iter().find(|(taken, _)| *taken == ticket);
        taken.map(|(_, clock)| *clock)
    }

    /// What became of the picture of `ticket`, once its file is written or
    /// it was refused.
    pub fn outcome(&self, ticket: u64) -> Option<Outcome> {
        let shared = self.shared();
        let outcome = shared.outcomes.iter().find(|(done, _)| *done == ticket);
        outcome.map(|(_, outcome)| outcome.clone())
    }

    /// What became of the latest pictures, oldest first.
    pub fn latest(&self) -> Vec<Outcome> {
        let shared = self.shared();
        shared
            .outcomes
            .iter()
            .map(|(_, outcome)| outcome.clone())
            .collect()
    }

    /// How many pictures were written or refused so far, which tells a
    /// caller that keeps a copy of `latest` when it changed.
    pub fn finished(&self) -> u64 {
        self.shared().added
    }

    /// Whether a picture is waiting to be taken, or a file is being written.
    /// A program waits until it is not before it quits.
    pub fn busy(&self) -> bool {
        !self.queue.is_empty() || self.writing.load(Ordering::Acquire) > 0
    }

    /// Whether a file is being written.
    pub fn writing(&self) -> bool {
        self.writing.load(Ordering::Acquire) > 0
    }
}

/// One picture whose file is being written, counted in `Pictures::writing`
/// until it is dropped, with its ticket. A picture whose ticket has no
/// outcome when it is dropped gets an error: Bevy dropped its screenshot
/// without capturing it, or its writer thread panicked.
struct Writing {
    count: Arc<AtomicUsize>,
    ticket: Option<(u64, PathBuf, Arc<Mutex<Shared>>)>,
}

impl Writing {
    fn new(count: &Arc<AtomicUsize>, ticket: Option<(u64, PathBuf, Arc<Mutex<Shared>>)>) -> Self {
        count.fetch_add(1, Ordering::AcqRel);
        Self {
            count: count.clone(),
            ticket,
        }
    }
}

impl Drop for Writing {
    fn drop(&mut self) {
        if let Some((ticket, path, shared)) = self.ticket.take() {
            let mut shared = shared.lock().unwrap_or_else(PoisonError::into_inner);
            if !shared.outcomes.iter().any(|(done, _)| *done == ticket) {
                error!(target: "console", "picture: {}: the frame was never captured", path.display());
                shared.add_outcome(
                    ticket,
                    Outcome {
                        path,
                        error: Some("the frame was never captured".to_string()),
                        note: None,
                    },
                );
            }
        }
        self.count.fetch_sub(1, Ordering::AcqRel);
    }
}

/// Saves a screenshot to `path` on the thread that receives it
/// (`write_picture`).
pub fn save_picture(path: PathBuf) -> impl FnMut(On<ScreenshotCaptured>) {
    move |mut captured: On<ScreenshotCaptured>| {
        if let Err(why) = write_picture(std::mem::take(&mut captured.image), &path) {
            error!(target: "console", "{}: {why}", path.display());
        }
    }
}

/// Writes `image` to `path`. The file is written under a temporary name
/// beside it, which holds the process and a count of the writes, and then
/// renamed. So a program that waits for `path` never reads a picture that is
/// not complete, two writes of one file never share a temporary file, and an
/// older picture stays whole until the new one replaces it. A PNG is
/// compressed with the fast setting, which writes a 3840x2160 picture in a
/// fraction of the default's time. An image in plain 8-bit RGBA, such as the
/// UI catalogue's virtual screen, is written with its bytes as they are,
/// which Bevy cannot save.
pub fn write_picture(image: Image, path: &Path) -> Result<(), String> {
    static WRITES: AtomicU64 = AtomicU64::new(0);
    let name = path
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .ok_or("the picture's path has no file name")?;
    let write = WRITES.fetch_add(1, Ordering::Relaxed);
    let partial = path.with_file_name(format!(".{name}.{}-{write}.part", std::process::id()));
    let written = encode_picture(image, path, &partial)
        .and_then(|()| std::fs::rename(&partial, path).map_err(|error| error.to_string()));
    if written.is_err() {
        let _ = std::fs::remove_file(&partial);
    }
    written
}

/// Writes `image` to `partial` in the format `path`'s extension names.
fn encode_picture(image: Image, path: &Path, partial: &Path) -> Result<(), String> {
    use ::image::codecs::png::{CompressionType, FilterType, PngEncoder};
    use ::image::{DynamicImage, ExtendedColorType, ImageEncoder, ImageFormat};
    let size = image.size();
    let (pixels, color) = if image.texture_descriptor.format == TextureFormat::Rgba8Unorm {
        let pixels = image.data.unwrap_or_else(Vec::new);
        if pixels.len() != size.x as usize * size.y as usize * 4 {
            return Err("the image's bytes are not its size".to_string());
        }
        (pixels, ExtendedColorType::Rgba8)
    } else {
        let picture = image
            .try_into_dynamic()
            .map_err(|error| error.to_string())?;
        let rgb = match picture {
            // A floating point image is brought to 8-bit sRGB as Bevy's
            // `save_to_disk` does. Values above 1.0 are clipped.
            DynamicImage::ImageRgb32F(_) | DynamicImage::ImageRgba32F(_) => {
                let linear = picture.into_rgb32f();
                ::image::RgbImage::from_fn(linear.width(), linear.height(), |x, y| {
                    let [r, g, b] = linear.get_pixel(x, y).0;
                    ::image::Rgb(Srgba::from(LinearRgba::rgb(r, g, b)).to_u8_array_no_alpha())
                })
            }
            // The alpha channel holds brightness when HDR is on, so it is
            // left out, as Bevy's `save_to_disk` does.
            picture => picture.into_rgb8(),
        };
        (rgb.into_raw(), ExtendedColorType::Rgb8)
    };
    let format = ImageFormat::from_path(path).map_err(|error| error.to_string())?;
    let file = std::fs::File::create(partial).map_err(|error| error.to_string())?;
    let mut writer = std::io::BufWriter::new(file);
    if format == ImageFormat::Png {
        PngEncoder::new_with_quality(&mut writer, CompressionType::Fast, FilterType::NoFilter)
            .write_image(&pixels, size.x, size.y, color)
    } else {
        ::image::write_buffer_with_format(&mut writer, &pixels, size.x, size.y, color, format)
    }
    .map_err(|error| error.to_string())?;
    std::io::Write::flush(&mut writer).map_err(|error| error.to_string())
}
