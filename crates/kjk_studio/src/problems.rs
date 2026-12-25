//! The Problems panel. It lists the scripts that do not compile, what is wrong
//! with the project in Studio, what `kjk mod check` finds in the project's
//! files, and the issues that the profile of test play has with the project.
//!
//! kjk looks at the files and at the profile when a project opens, after each
//! save, and when the player chooses other mods for test play. It does so on a
//! thread of its own, and the window never waits for it.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::sync::{Arc, Mutex, PoisonError};

use bevy_egui::egui;
use mod_manager::untrusted;
use serde_json::Value;
use studio_core::places::Place;
use studio_core::{Project, mod_files};

use crate::state::{EditorState, LeftOut};
use crate::theme;
use crate::ui::{UiState, ViewTab};
use crate::workspace::WorkspaceId;

/// How much a problem matters.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Level {
    /// The mod or a script does not work.
    Error,
    Warning,
    /// Something that kjk could not look at.
    Note,
}

/// A problem in words.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Finding {
    /// Where the problem comes from, such as `Files` or the name of a profile.
    pub(crate) from: String,
    pub(crate) level: Level,
    pub(crate) title: String,
    /// What the game does about it.
    pub(crate) body: String,
    /// Whether it is an issue of a profile, which the launcher can change.
    pub(crate) in_profile: bool,
}

impl Finding {
    fn new(from: &str, level: Level, title: impl Into<String>) -> Finding {
        Finding {
            from: from.to_string(),
            level,
            title: title.into(),
            body: String::new(),
            in_profile: false,
        }
    }
}

/// A line of the panel.
#[derive(Clone, Debug)]
pub(crate) struct Row {
    pub(crate) finding: Finding,
    /// Where a click goes.
    pub(crate) place: Option<Place>,
}

/// The rows of the panel, and what they were made from: the change of the
/// project, the round of the scripts, the round of the look and the problems
/// of the area's sky.
pub(crate) type Rows = ((u64, u32, u64, Vec<String>), Arc<[Row]>);

/// The look at the project's files and at the profile of test play.
#[derive(Default)]
pub(crate) struct Look {
    /// Whether a look began after the last save.
    began: bool,
    running: Option<Mutex<Receiver<Vec<Finding>>>>,
    found: Vec<Finding>,
    round: u64,
}

impl Look {
    /// Asks for a new look. When one runs, the new one begins after it.
    pub(crate) fn again(&mut self) {
        self.began = false;
    }

    pub(crate) fn runs(&self) -> bool {
        self.running.is_some() || !self.began
    }
}

/// Takes the result of a look that ended, and begins the one that is asked for.
pub(crate) fn follow(state: &mut EditorState) {
    let ended = state.look.running.as_ref().and_then(|running| {
        match running
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .try_recv()
        {
            Ok(found) => Some(found),
            Err(TryRecvError::Empty) => None,
            Err(TryRecvError::Disconnected) => Some(vec![Finding::new(
                FILES,
                Level::Note,
                "The mod check stopped because of an error in kjk Studio.",
            )]),
        }
    });
    if let Some(found) = ended {
        state.look.running = None;
        state.look.found = found;
        state.look.round += 1;
    }
    if state.look.running.is_none() && !state.look.began {
        state.look.began = true;
        let (send, receive) = channel();
        let (program, project) = (state.setup.program.clone(), state.editor.project.clone());
        std::thread::spawn(move || send.send(look(&program, &project)));
        state.look.running = Some(Mutex::new(receive));
    }
}

/// The name of the problems of the project's files.
const FILES: &str = "Files";

fn look(program: &Path, project: &Project) -> Vec<Finding> {
    // A project that was never saved has no files yet.
    if !project.folder.join("mod.toml").is_file() {
        return Vec::new();
    }
    if !program.is_file() {
        let title = format!(
            "The program kjk is not in the folder of kjk Studio, so kjk Studio could not check the mod: {}",
            program.display()
        );
        return vec![Finding::new(FILES, Level::Note, title)];
    }
    let mut found = in_files(program, &project.folder);
    found.extend(in_profile(program, project));
    found
}

/// Runs `kjk mod` with `args`, and reads its JSON answer.
fn answer_of(command: Command) -> Result<Value, String> {
    let output = crate::child::output(command).map_err(|why| why.to_string())?;
    serde_json::from_slice(&output.stdout).map_err(|_| {
        let said = String::from_utf8_lossy(&output.stderr);
        let last = said.lines().last().unwrap_or("kjk wrote no answer.");
        last.to_string()
    })
}

/// The field `name` of an answer of kjk. A text that comes from a mod can be in
/// a block of its own.
fn field<'a>(answer: &'a Value, name: &str) -> &'a Value {
    match &answer[name] {
        Value::Null => &answer[untrusted::KEY][name],
        there => there,
    }
}

/// The lines of the text, or of the list of texts, in `value`.
fn lines(value: &Value) -> Vec<String> {
    let texts = match value {
        Value::Array(all) => all.iter().collect(),
        one => vec![one],
    };
    (texts.into_iter().filter_map(Value::as_str))
        .flat_map(str::lines)
        .map(str::to_string)
        .collect()
}

/// What `kjk mod check` finds in the mod in `folder`.
fn in_files(program: &Path, folder: &Path) -> Vec<Finding> {
    let mut check = Command::new(program);
    check.args(["mod", "check", "--json"]).arg(folder);
    let answer = match answer_of(check) {
        Ok(answer) => answer,
        Err(why) => {
            let title = format!("kjk could not check the files of the mod. {why}");
            return vec![Finding::new(FILES, Level::Note, title)];
        }
    };
    [
        ("error", Level::Error),
        ("warnings", Level::Warning),
        ("skipped_checks", Level::Note),
    ]
    .into_iter()
    .flat_map(|(name, level)| {
        let found = lines(field(&answer, name)).into_iter();
        found.map(move |line| Finding::new(FILES, level, line))
    })
    .collect()
}

/// The name of the problems of the mods of test play.
const TEST_PLAY: &str = "Test play";

/// The issues that the profile of test play has with the project.
fn in_profile(program: &Path, project: &Project) -> Vec<Finding> {
    let full = |slug: &str| {
        let mut issues = Command::new(program);
        issues.args(["mod", "issues", "--json", "--profile", slug]);
        answer_of(issues)
    };
    match crate::test_play::issues(project, full) {
        Ok(issues) => (issues.iter())
            .map(|issue| {
                let text = |name| field(issue, name).as_str().unwrap_or("").to_string();
                let level = match issue["severity"].as_str() {
                    Some("problem") => Level::Error,
                    _ => Level::Warning,
                };
                Finding {
                    body: text("body"),
                    in_profile: true,
                    ..Finding::new(TEST_PLAY, level, text("title"))
                }
            })
            .collect(),
        Err(why) => vec![Finding {
            in_profile: true,
            ..Finding::new(TEST_PLAY, Level::Error, why)
        }],
    }
}

/// What Studio shows the level without, and why.
fn left_out(left: &LeftOut) -> Finding {
    let without = match (left.files, left.mods) {
        (_, false) => "the scripts, records, textures and models of the project",
        (false, true) => "the mods of test play",
        (true, true) => "the files of the project and the mods of test play",
    };
    let from = if left.mods { TEST_PLAY } else { "Project" };
    Finding {
        body: format!("kjk Studio shows the level without {without} until this is fixed."),
        in_profile: left.mods,
        ..Finding::new(from, Level::Error, &left.why)
    }
}

/// The rows of the panel now.
pub(crate) fn rows(state: &EditorState, kept: &mut Option<Rows>) -> Arc<[Row]> {
    let now = (
        state.editor.changes(),
        state.script_round,
        state.look.round,
        crate::workspace::sky_problems(state).collect(),
    );
    if let Some((of, rows)) = kept
        && *of == now
    {
        return rows.clone();
    }
    let project = &state.editor.project;
    let scripts = state.script_errors.iter().map(|(name, why)| Row {
        place: Some(Place::of_script(project, name, why)),
        finding: Finding::new("Script", Level::Error, format!("{name}: {why}")),
    });
    let own = project.problems().into_iter().map(|problem| Row {
        place: match problem.object {
            Some((module, object)) if module == project.module => Some(Place::Thing(object)),
            _ => Place::of(project, &problem.message),
        },
        finding: Finding::new("Project", Level::Error, problem.message),
    });
    let left_out = state.setup.left_out.iter().map(|left| Row {
        place: Place::of(project, &left.why),
        finding: left_out(left),
    });
    // What Studio left out when it opened the project.
    let notes = project.notes.iter().map(|note| Row {
        place: Place::of(project, note),
        finding: Finding::new("Project", Level::Warning, note),
    });
    // The check of the files and of the profile finds the same mistake.
    let why = state.setup.left_out.as_ref().map(|left| &left.why);
    let again = |finding: &&Finding| why != Some(&finding.title);
    let looked = (state.look.found.iter().filter(again)).map(|finding| Row {
        place: Place::of(project, &finding.title),
        finding: finding.clone(),
    });
    let sky = now.3.iter().map(|why| Row {
        place: None,
        finding: Finding::new("Sky", Level::Error, why),
    });
    let own = own.chain(notes).chain(sky);
    let rows: Arc<[Row]> = (scripts.chain(left_out).chain(own)).chain(looked).collect();
    *kept = Some((now, rows.clone()));
    rows
}

/// How many of `rows` are more than notes.
pub(crate) fn count(rows: &[Row]) -> usize {
    (rows.iter())
        .filter(|row| row.finding.level != Level::Note)
        .count()
}

/// Goes to the place of the problem with the number `n`, which counts from 1.
pub(crate) fn go_to(state: &mut EditorState, ui: &mut UiState, n: usize) -> Result<(), String> {
    let rows = rows(state, &mut ui.problems);
    let row = n
        .checked_sub(1)
        .and_then(|at| rows.get(at))
        .ok_or_else(|| format!("There is no problem with the number {n}."))?;
    let place = (row.place.clone())
        .ok_or("kjk Studio does not know where this problem is. Its text says more.")?;
    go(state, ui, place);
    Ok(())
}

fn go(state: &mut EditorState, ui: &mut UiState, place: Place) {
    match place {
        Place::Thing(target) => {
            ui.workspace = WorkspaceId::Scene;
            ui.pending_select = Some((target, false, true));
        }
        Place::Script(name, line) => {
            ui.workspace = WorkspaceId::Scripts;
            ui.view_tab = ViewTab::Source;
            ui.go_to_line = line.map(|line| (name.clone(), line));
            state.pending_commands.push(format!("script edit {name}"));
            ui.viewing = Some(name);
        }
        Place::File(path, line) => {
            ui.text_file = Some(TextFile::read(&state.editor.project.folder, path, line));
        }
    }
}

/// The bar of the panel and its rows.
pub(crate) fn panel(root: &mut egui::Ui, state: &mut EditorState, ui_state: &mut UiState) {
    if !ui_state.show_problems {
        return;
    }
    egui::Panel::bottom("studio_problems")
        .default_size(130.0)
        .resizable(true)
        .show(root, |ui| {
            ui.horizontal(|ui| {
                ui.strong("Problems");
                if state.look.runs() {
                    ui.spinner();
                    ui.weak("kjk is checking the mod.");
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.small_button("Close").clicked() {
                        ui_state.show_problems = false;
                    }
                    let again = ui
                        .add_enabled(!state.look.runs(), egui::Button::new("Check again").small());
                    if again
                        .on_hover_text("kjk also checks the mod after each save.")
                        .clicked()
                    {
                        state.look.again();
                    }
                });
            });
            ui.separator();
            let rows = rows(state, &mut ui_state.problems);
            if rows.is_empty() {
                ui.weak(match state.look.runs() {
                    true => "No problems found yet.",
                    false => "No problems found.",
                });
                return;
            }
            let mut clicked = None;
            egui::ScrollArea::vertical()
                .auto_shrink(false)
                .show(ui, |ui| {
                    for row in rows.iter() {
                        if row_shown(ui, state, row) {
                            clicked = row.place.clone();
                        }
                    }
                });
            if let Some(place) = clicked {
                go(state, ui_state, place);
            }
        });
}

/// Draws a row. Whether the player clicked on it, to go to its place.
fn row_shown(ui: &mut egui::Ui, state: &mut EditorState, row: &Row) -> bool {
    let Row { finding, place } = row;
    let colour = match finding.level {
        Level::Error => theme::ERROR,
        Level::Warning => theme::WARN,
        Level::Note => theme::INK_MUTED,
    };
    ui.horizontal_wrapped(|ui| {
        ui.colored_label(colour, egui::RichText::new(&finding.from).strong());
        let hint = match place {
            Some(Place::Thing(_)) => "Select it in the level.",
            Some(Place::Script(..)) => "Open the script.",
            Some(Place::File(..)) => "Open the file.",
            None => "",
        };
        let clicked = match place {
            Some(_) => ui.link(&finding.title).on_hover_text(hint).clicked(),
            None => {
                ui.label(&finding.title);
                false
            }
        };
        if !finding.body.is_empty() {
            ui.weak(&finding.body);
        }
        if finding.in_profile && ui.small_button("Manage mods").clicked() {
            state.pending_commands.push("ui mods".to_string());
        }
        clicked
    })
    .inner
}

/// The longest file that the window shows, in bytes.
const LONGEST: u64 = 2 << 20;

/// A text file of the project in a window. Studio has no editor for it.
pub(crate) struct TextFile {
    path: PathBuf,
    lines: Result<Vec<String>, String>,
    /// The line of the problem, which counts from 1.
    line: Option<usize>,
    /// Whether the window has not shown that line yet.
    fresh: bool,
}

impl TextFile {
    /// The file `path` of the mod in `folder`.
    fn read(folder: &Path, path: PathBuf, line: Option<usize>) -> TextFile {
        let long = std::fs::metadata(&path).is_ok_and(|file| file.len() > LONGEST);
        let lines = match long {
            true => Err("The file is too long to show here.".to_string()),
            false => mod_files::read(folder, &path).map(|bytes| {
                let text = String::from_utf8_lossy(&bytes);
                text.lines()
                    .map(|line| line.replace('\t', "    "))
                    .collect()
            }),
        };
        TextFile {
            path,
            lines,
            line,
            fresh: true,
        }
    }
}

/// The window with the file that a problem is in.
pub(crate) fn file_window(ctx: &egui::Context, state: &mut EditorState, ui_state: &mut UiState) {
    let Some(file) = &mut ui_state.text_file else {
        return;
    };
    let mut open = true;
    let name = file.path.strip_prefix(&state.editor.project.folder);
    let title = name.unwrap_or(&file.path).display().to_string();
    egui::Window::new(title)
        .id(egui::Id::new("problem file"))
        .open(&mut open)
        .default_size([640.0, 420.0])
        .show(ctx, |ui| {
            ui.horizontal(|ui| {
                if ui.button("Show in folder").clicked()
                    && let Err(why) = show_in_folder(&file.path)
                {
                    state.say(why);
                }
                ui.weak("Edit this file in a text editor, then click Check again.");
            });
            ui.separator();
            let lines = match &file.lines {
                Ok(lines) => lines,
                Err(why) => {
                    ui.label(why);
                    return;
                }
            };
            let font = egui::TextStyle::Monospace;
            let height = ui.text_style_height(&font);
            let step = height + ui.spacing().item_spacing.y;
            let mut area = egui::ScrollArea::both().auto_shrink(false);
            if std::mem::take(&mut file.fresh)
                && let Some(line) = file.line
            {
                let above = line.saturating_sub(6) as f32;
                area = area.vertical_scroll_offset(above * step);
            }
            area.show_rows(ui, height, lines.len(), |ui, shown| {
                for at in shown {
                    let text = format!("{:>5}  {}", at + 1, lines[at]);
                    let text = egui::RichText::new(text).monospace();
                    let text = match file.line == Some(at + 1) {
                        true => text.color(theme::ERROR),
                        false => text,
                    };
                    ui.add(egui::Label::new(text).extend());
                }
            });
        });
    if !open {
        ui_state.text_file = None;
    }
}

/// Shows `file` in the system's file manager.
fn show_in_folder(file: &Path) -> Result<(), String> {
    let mut show = if cfg!(target_os = "macos") {
        let mut show = Command::new("open");
        show.arg("-R").arg(file);
        show
    } else if cfg!(windows) {
        let mut select = std::ffi::OsString::from("/select,");
        select.push(file);
        let mut show = Command::new("explorer");
        show.arg(select);
        show
    } else {
        let mut show = Command::new("xdg-open");
        show.arg(file.parent().unwrap_or(file));
        show
    };
    (mod_manager::studio::on_its_own(&mut show).spawn())
        .map(drop)
        .map_err(|why| format!("kjk Studio could not open the folder: {why}"))
}

/// The problems in words, for an AI.
pub(crate) fn texts(state: &EditorState) -> Vec<String> {
    (rows(state, &mut None).iter())
        .filter(|row| row.finding.level != Level::Note)
        .map(|row| {
            let Finding {
                from, title, body, ..
            } = &row.finding;
            let all = [&format!("{from}: {title}"), body];
            let some: Vec<&str> = (all.into_iter())
                .map(String::as_str)
                .filter(|text| !text.is_empty())
                .collect();
            some.join(" ")
        })
        .collect()
}
