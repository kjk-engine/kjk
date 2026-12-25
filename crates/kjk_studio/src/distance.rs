//! The far view's tools in the editor (`docs/DISTANCE.md`). The Distance menu
//! and the commands `distance inspect` and `distance check` save the project
//! and run `kjk distance` on it, so a person, an agent and a script get the
//! same reports and pictures. A window shows the pictures.

use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::time::Instant;

use bevy_egui::egui;

use crate::state::EditorState;

type Ended = Result<std::process::Output, String>;

struct Job {
    what: &'static str,
    started: Instant,
    ended: Mutex<Receiver<Ended>>,
}

/// The tools' last run, and what the window shows.
#[derive(Default)]
pub struct Distance {
    job: Option<Job>,
    /// The files the last run wrote.
    pub wrote: Vec<PathBuf>,
    /// Why the last run failed.
    pub failed: Option<String>,
    shown: Option<PathBuf>,
    drawn: Option<(PathBuf, Result<egui::TextureHandle, String>)>,
    zoom: f32,
}

impl Distance {
    pub fn running(&self) -> Option<(&'static str, u64)> {
        (self.job.as_ref()).map(|job| (job.what, job.started.elapsed().as_secs()))
    }

    pub fn json(&self) -> serde_json::Value {
        serde_json::json!({
            "running": self.job.as_ref().map(|job| job.what),
            "wrote": self.wrote,
            "failed": self.failed,
        })
    }
}

/// Where the tools write for the open level.
fn folder(state: &EditorState) -> Result<PathBuf, String> {
    let project = &state.editor.project;
    let kjk = store::kjk_folder(|name| std::env::var(name).ok())
        .ok_or("kjk's folder is not known (set KJK_HOME)")?;
    Ok(kjk
        .join("studio")
        .join("distance")
        .join(&project.id)
        .join(project.module.to_ascii_lowercase()))
}

/// Starts `kjk distance WHAT` for the saved project.
pub fn start(state: &mut EditorState, what: &'static str) -> Result<(), String> {
    if state.distance.job.is_some() {
        return Err("a distance tool is running".into());
    }
    let out = folder(state)?;
    let project = &state.editor.project;
    let profile = crate::test_play::write_work_profile(project)?;
    let mut kjk = std::process::Command::new(&state.setup.program);
    kjk.arg(crate::child::profile_arg(&profile));
    kjk.args(["distance", what, &project.module, "--game", &project.game]);
    kjk.arg("--out").arg(&out);
    let (send, ended) = channel();
    std::thread::spawn(move || {
        let output = crate::child::output(kjk)
            .map_err(|error| format!("kjk distance {what} did not start: {error}"));
        let _ = send.send(output);
    });
    state.distance.job = Some(Job {
        what,
        started: Instant::now(),
        ended: Mutex::new(ended),
    });
    state.distance.failed = None;
    state.say(format!("distance {what} started"));
    Ok(())
}

/// Takes the result of a tool that ended.
pub fn poll(state: &mut EditorState) {
    let ended = state.distance.job.as_ref().and_then(|job| {
        let ended = (job.ended.lock())
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .try_recv();
        match ended {
            Ok(ended) => Some(ended),
            Err(TryRecvError::Empty) => None,
            Err(TryRecvError::Disconnected) => Some(Err("the tool ended unexpectedly".into())),
        }
    });
    let Some(ended) = ended else { return };
    let Some(job) = state.distance.job.take() else {
        return;
    };
    let (what, seconds) = (job.what, job.started.elapsed().as_secs());
    let result = ended.and_then(|output| {
        if output.status.success() {
            Ok(String::from_utf8_lossy(&output.stdout).into_owned())
        } else {
            let text = String::from_utf8_lossy(&output.stderr).into_owned();
            let why = text
                .lines()
                .rev()
                .find(|line| line.starts_with("distance: "));
            Err(why.unwrap_or("distance: the tool failed").to_string())
        }
    });
    match result {
        Ok(text) => {
            let wrote: Vec<PathBuf> = (text.lines())
                .filter_map(|line| line.strip_prefix("distance: wrote "))
                .map(PathBuf::from)
                .collect();
            state.distance.shown = wrote.iter().rfind(|path| is_picture(path)).cloned();
            state.distance.drawn = None;
            state.say(format!("distance {what} is done after {seconds} s"));
            state.distance.wrote = wrote;
        }
        Err(why) => {
            state.say(why.clone());
            state.distance.failed = Some(why);
        }
    }
}

fn is_picture(path: &Path) -> bool {
    (path.extension()).is_some_and(|end| end == "png" || end == "jpg")
}

/// The toolbar's Distance menu.
pub fn menu(ui: &mut egui::Ui, state: &mut EditorState) {
    let label = match state.distance.running() {
        Some((what, seconds)) => format!("Distance ({what}, {seconds} s)"),
        None => "Distance".to_string(),
    };
    ui.menu_button(label, |ui| {
        let idle = state.distance.job.is_none();
        let inspect = ui
            .add_enabled(idle, egui::Button::new("Inspect"))
            .on_hover_text(
                "Save and report what the level draws beyond its playable ground, with a picture \
                 from above.",
            );
        if inspect.clicked() {
            state.pending_commands.push("distance inspect".into());
        }
        let check = ui
            .add_enabled(idle, egui::Button::new("Check"))
            .on_hover_text(
                "Save and take pictures all the way round from places a player can reach, with \
                 the original above this project. The game runs without a window for some minutes.",
            );
        if check.clicked() {
            state.pending_commands.push("distance check".into());
        }
        ui.checkbox(&mut state.show_far_haze, "Far haze")
            .on_hover_text("The haze on far rock, the drifting dust and the hot air.");
        ui.separator();
        for path in state
            .distance
            .wrote
            .clone()
            .iter()
            .filter(|path| is_picture(path))
        {
            let name = path
                .file_name()
                .map_or(String::new(), |name| name.to_string_lossy().into());
            if ui.button(name).clicked() {
                state.distance.shown = Some(path.clone());
            }
        }
        if let Ok(folder) = folder(state) {
            ui.label(egui::RichText::new(format!("Files: {}", folder.display())).small());
        }
    });
}

/// The window with the picture that the menu chose.
pub fn window(ctx: &egui::Context, state: &mut EditorState) {
    let distance = &mut state.distance;
    let Some(path) = distance.shown.clone() else {
        return;
    };
    if distance.drawn.as_ref().is_none_or(|(had, _)| *had != path) {
        let read = image::open(&path)
            .map(|picture| {
                let picture = picture.into_rgba8();
                let size = [picture.width() as usize, picture.height() as usize];
                let colours = egui::ColorImage::from_rgba_unmultiplied(size, picture.as_raw());
                ctx.load_texture("distance", colours, egui::TextureOptions::LINEAR)
            })
            .map_err(|error| format!("{}: {error}", path.display()));
        distance.drawn = Some((path.clone(), read));
        distance.zoom = 0.4;
    }
    let mut open = true;
    egui::Window::new("Distance")
        .open(&mut open)
        .default_size([1100.0, 700.0])
        .show(ctx, |ui| match &distance.drawn {
            Some((_, Ok(texture))) => {
                ui.add(egui::Slider::new(&mut distance.zoom, 0.1..=2.0).text("Zoom"));
                let size = texture.size_vec2() * distance.zoom;
                egui::ScrollArea::both().show(ui, |ui| ui.image((texture.id(), size)));
            }
            Some((_, Err(why))) => {
                ui.label(why);
            }
            None => {}
        });
    if !open {
        distance.shown = None;
        distance.drawn = None;
    }
}
