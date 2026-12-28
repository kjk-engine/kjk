//! `film JOB.json` of the agent link: a film of the previewed character on a
//! clock of its own. The job, its sound and the film are files of the link's
//! folder.
//! Every picture shows the moment it stands for, however long it takes to
//! draw, so a film made twice is the same. The commands of the job run at
//! their times, and `ffmpeg` makes the MP4 while the pictures come in.

use std::collections::VecDeque;
use std::io::Write as _;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::mpsc::{SyncSender, sync_channel};
use std::time::Duration;

use bevy::prelude::*;
use bevy::render::view::screenshot::{Screenshot, ScreenshotCaptured};
use bevy::time::TimeUpdateStrategy;
use serde::Deserialize;

use crate::character::CharacterState;
use crate::state::EditorState;

/// The most pictures that wait in memory for `ffmpeg`.
const WAITING: usize = 6;

/// What a film shows.
#[derive(Debug, Clone, Deserialize)]
pub(crate) struct Job {
    /// The MP4 it makes. It is there once the film is whole, and a text file
    /// with the extension `error.txt` is there when it could not be made.
    out: PathBuf,
    /// The pictures a second, and how often the view is drawn for each one.
    /// The view needs some frames to settle after a movement.
    #[serde(default = "Job::usual_fps")]
    fps: u32,
    #[serde(default = "Job::usual_draws")]
    draws: u32,
    /// How often the first moment is drawn before the film begins.
    #[serde(default = "Job::usual_lead")]
    lead: u32,
    /// How long (seconds) it is.
    seconds: f64,
    /// Commands of Character Preview, each with its time (seconds). The ones
    /// at 0 run before the lead.
    pub(crate) commands: Vec<(f64, String)>,
    /// A sound file for it, and when (seconds) the sound starts.
    #[serde(default)]
    sound: Option<PathBuf>,
    #[serde(default)]
    sound_at: f64,
    /// Whether the film comes with a text file that says what the face did in
    /// each picture, one line of JSON for each. Its extension is `face.jsonl`.
    #[serde(default)]
    face: bool,
}

impl Job {
    fn usual_fps() -> u32 {
        30
    }
    fn usual_draws() -> u32 {
        2
    }
    fn usual_lead() -> u32 {
        24
    }
}

/// The films to make, and the one that is made.
#[derive(Resource, Default)]
pub(crate) struct Films {
    queue: VecDeque<Job>,
    now: Option<Filming>,
}

struct Filming {
    job: Job,
    todo: VecDeque<(f64, String)>,
    /// How often the view was drawn since the film began. It is below 0
    /// during the lead.
    drawn: i64,
    pictures: SyncSender<Image>,
    /// What the face did in each picture.
    face: String,
}

impl Films {
    /// Whether a film is made, so that no panel is drawn over it.
    pub(crate) fn busy(&self) -> bool {
        self.now.is_some() || !self.queue.is_empty()
    }

    /// Makes `job` after the films that already wait.
    pub(crate) fn add(&mut self, job: Job) {
        self.queue.push_back(job);
    }
}

/// The file `name` of the link's folder. None for a name that leads out of it.
pub(crate) fn link_file(name: &str) -> Option<PathBuf> {
    let plain = std::path::Path::new(name).file_name()? == name;
    crate::agent::link_folder()
        .filter(|_| plain)
        .map(|folder| folder.join(name))
}

/// Reads the job `name`, a file of the link's folder.
pub(crate) fn read(name: &str) -> Result<Job, String> {
    let path = link_file(name).ok_or("a job is a file of the link's folder")?;
    let text = std::fs::read_to_string(path).map_err(|error| error.to_string())?;
    let mut job: Job = serde_json::from_str(&text).map_err(|error| error.to_string())?;
    if job.fps == 0 || job.draws == 0 || job.seconds.is_nan() || job.seconds <= 0.0 {
        return Err("fps, draws and seconds have to be above 0".into());
    }
    let inside = |path: &PathBuf| link_file(path.to_str()?);
    job.out = inside(&job.out).ok_or("the film goes to a file of the link's folder")?;
    if let Some(sound) = &mut job.sound {
        *sound = inside(sound).ok_or("the sound is a file of the link's folder")?;
    }
    Ok(job)
}

impl Filming {
    fn new(job: Job) -> Filming {
        let (pictures, incoming) = sync_channel::<Image>(WAITING);
        let of = job.clone();
        std::thread::spawn(move || {
            if let Err(why) = encode(&of, incoming) {
                error!(target: "studio", "film {}: {why}", of.out.display());
                let _ = std::fs::write(of.out.with_extension("error.txt"), why);
            }
        });
        let mut todo = job.commands.clone();
        todo.sort_by(|a, b| a.0.total_cmp(&b.0));
        Filming {
            drawn: -i64::from(job.lead),
            todo: todo.into(),
            job,
            pictures,
            face: String::new(),
        }
    }
}

/// Makes the MP4 of the pictures that come in.
fn encode(job: &Job, incoming: std::sync::mpsc::Receiver<Image>) -> Result<(), String> {
    let part = job.out.with_extension("part.mp4");
    let mut child = None;
    for image in incoming {
        let rgb = (image
            .try_into_dynamic()
            .map_err(|error| error.to_string())?)
        .to_rgb8();
        if child.is_none() {
            let mut ffmpeg = Command::new("ffmpeg");
            ffmpeg.args([
                "-y",
                "-loglevel",
                "error",
                "-f",
                "rawvideo",
                "-pix_fmt",
                "rgb24",
            ]);
            ffmpeg.args(["-s", &format!("{}x{}", rgb.width(), rgb.height())]);
            ffmpeg.args(["-framerate", &job.fps.to_string(), "-i", "-"]);
            if let Some(sound) = &job.sound {
                // Silence fills the time before and after the sound. A gap that only the time stamps know about
                // makes many players start the sound too early.
                let wait = (job.sound_at * 1000.0).round().max(0.0);
                ffmpeg.arg("-i").arg(sound);
                ffmpeg.args(["-af", &format!("adelay={wait}:all=1,apad")]);
                ffmpeg.args(["-c:a", "aac", "-b:a", "192k", "-map", "0:v", "-map", "1:a"]);
                ffmpeg.args(["-t", &job.seconds.to_string()]);
            }
            ffmpeg
                .args(["-c:v", "libx264", "-preset", "veryfast", "-crf", "14"])
                .args(["-pix_fmt", "yuv420p", "-movflags", "+faststart"])
                .arg(&part)
                .stdin(Stdio::piped())
                .stderr(Stdio::piped());
            child = Some(ffmpeg.spawn().map_err(|error| format!("ffmpeg: {error}"))?);
        }
        if let Some(pipe) = child.as_mut().and_then(|child| child.stdin.as_mut()) {
            pipe.write_all(rgb.as_raw())
                .map_err(|error| format!("ffmpeg: {error}"))?;
        }
    }
    let done = child
        .ok_or("no picture came in")?
        .wait_with_output()
        .map_err(|error| error.to_string())?;
    if !done.status.success() {
        return Err(String::from_utf8_lossy(&done.stderr).trim().to_string());
    }
    std::fs::rename(&part, &job.out).map_err(|error| error.to_string())
}

/// Runs the commands that are due and moves the film's clock on. It runs
/// before the queued commands do.
pub(crate) fn direct(
    mut films: ResMut<Films>,
    mut state: ResMut<EditorState>,
    mut cs: ResMut<CharacterState>,
    mut step: ResMut<TimeUpdateStrategy>,
) {
    let films = &mut *films;
    let waiting = std::mem::take(&mut state.pending_char_commands);
    for words in waiting {
        match words.as_slice() {
            [film, name] if film == "film" => match read(name) {
                Ok(job) => films.add(job),
                Err(why) => {
                    let why = format!("film {name}: {why}");
                    state.reload_error = Some(why.clone());
                    state.say(why);
                }
            },
            _ => state.pending_char_commands.push(words),
        }
    }
    if films.now.is_none() {
        let Some(job) = films.queue.pop_front() else {
            return;
        };
        let now = Filming::new(job);
        *step = TimeUpdateStrategy::ManualDuration(Duration::from_secs_f64(
            1.0 / f64::from(now.job.fps * now.job.draws),
        ));
        cs.face.step(None);
        films.now = Some(now);
    }
    let Some(now) = &mut films.now else { return };
    let tick = 1.0 / f64::from(now.job.fps * now.job.draws);
    let at = now.drawn.max(0) as f64 * tick;
    while let Some((time, line)) = now.todo.front()
        && *time <= at + 1e-6
    {
        // The clock of the face starts when the film does, not in the lead.
        if *time > 0.0 && now.drawn < 0 {
            break;
        }
        let words = line.split_whitespace().map(str::to_string).collect();
        state.pending_char_commands.push(words);
        now.todo.pop_front();
    }
    if now.drawn > 0 {
        cs.face.step(Some(tick as f32));
    }
}

/// Takes the picture of this frame if the film needs one, and ends the film
/// after its last.
pub(crate) fn shoot(
    mut commands: Commands,
    mut films: ResMut<Films>,
    cs: Res<CharacterState>,
    target: Option<Res<console::CaptureTarget>>,
    mut step: ResMut<TimeUpdateStrategy>,
) {
    let films = &mut *films;
    let Some(now) = &mut films.now else { return };
    let draws = i64::from(now.job.draws);
    let count = (now.job.seconds * f64::from(now.job.fps)).round() as i64;
    if now.drawn >= 0 && now.drawn % draws == 0 && now.drawn / draws < count {
        if now.job.face {
            now.face += &format!("{}\n", cs.face.report);
        }
        let pictures = now.pictures.clone();
        let shot = match target.as_deref() {
            Some(console::CaptureTarget::Image(image)) => Screenshot::image(image.clone()),
            _ => Screenshot::primary_window(),
        };
        commands
            .spawn(shot)
            .observe(move |mut captured: On<ScreenshotCaptured>| {
                let _ = pictures.send(std::mem::take(&mut captured.image));
            });
    }
    now.drawn += 1;
    if now.drawn / draws >= count {
        if now.job.face
            && let Err(why) = std::fs::write(now.job.out.with_extension("face.jsonl"), &now.face)
        {
            error!(target: "studio", "film {}: {why}", now.job.out.display());
        }
        // The writer ends when the last picture's sender is gone.
        films.now = None;
        *step = TimeUpdateStrategy::Automatic;
    }
}
