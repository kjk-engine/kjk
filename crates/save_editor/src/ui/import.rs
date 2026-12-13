//! The window "Import a KOTOR save": the saves of the original games found
//! on this computer on the left, and the picked save's information, the
//! import's report and the buttons on the right. The window only draws the
//! model (`model::importer`) and passes on the player's choices.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use egui::{Color32, RichText};
use egui_extras::{Column, TableBuilder};
use save_editor::model::importer::{self, Importer, Real, Stage, Stop};
use save_editor::model::locate;
use save_editor::model::vanilla::{self, Found, Summary};
use save_import::Group;

use crate::ui::App;
use crate::ui::shell::{AMBER, RED};

/// The green of a save written.
const GREEN: Color32 = Color32::from_rgb(110, 190, 110);

/// A list row's height, with its picture.
const ROW: f32 = 34.0;

/// The width of the list's date column, which fits "2026-11-10 17:23" in
/// small letters.
const DATE: f32 = 104.0;

/// The height of the list of folders looked in when it is closed, and when
/// it is open beside a list of saves.
const PLACES_CLOSED: f32 = 30.0;
const PLACES_OPEN: f32 = 200.0;

/// The picked save's picture, in pixels square.
const PICTURE: f32 = 128.0;

/// The import window, while it is open.
pub struct ImportWindow {
    pub model: Importer<Real>,
    /// Each save's screenshot as a texture, by the save's path; `None` for a
    /// save without one.
    pictures: HashMap<PathBuf, Option<egui::TextureHandle>>,
    /// Whether the player opened or closed the list of folders looked in.
    /// Until they do, it is open when no save was found.
    pub places_open: Option<bool>,
}

impl ImportWindow {
    pub fn new(discovery: &vfs::Discovery) -> ImportWindow {
        ImportWindow {
            model: Importer::new(Real::new(discovery)),
            pictures: HashMap::new(),
            places_open: None,
        }
    }
}

/// The screenshot of the save at `path`, made a texture the first time and
/// kept in `pictures`.
fn picture(
    pictures: &mut HashMap<PathBuf, Option<egui::TextureHandle>>,
    ctx: &egui::Context,
    path: &Path,
    summary: &Summary,
) -> Option<egui::TextureId> {
    pictures
        .entry(path.to_path_buf())
        .or_insert_with(|| {
            let screen = summary.screen.as_ref()?;
            let image = egui::ColorImage::from_rgba_unmultiplied(
                [screen.width, screen.height],
                &screen.rgba,
            );
            Some(ctx.load_texture(
                format!("vanilla save {}", path.display()),
                image,
                egui::TextureOptions::LINEAR,
            ))
        })
        .as_ref()
        .map(egui::TextureHandle::id)
}

/// A game's name for the player.
fn game_name(game: vfs::Game) -> &'static str {
    save_import::report::game_name(game.key())
}

impl App {
    /// The window, while it is open: what the steps finished is taken in,
    /// the window drawn, and a save the import wrote opened.
    pub fn import_window(&mut self, ctx: &egui::Context) {
        let Some(window) = self.importer.as_mut() else {
            return;
        };
        window.model.poll();
        let mut open = true;
        let mut choice = Choice::None;
        egui::Window::new("Import a KOTOR save")
            .collapsible(false)
            .resizable(true)
            .default_size([900.0, 560.0])
            .min_size([640.0, 360.0])
            .open(&mut open)
            .show(ctx, |ui| {
                choice = self.import_contents(ui);
            });
        let importing = self
            .importer
            .as_ref()
            .is_some_and(|window| window.model.stage == Stage::Importing);
        // The import goes on to the end: closing the window then would
        // leave a save written that the list does not show.
        if !open && !importing {
            self.importer = None;
            return;
        }
        self.choose(choice);
        let written = self
            .importer
            .as_mut()
            .and_then(|window| window.model.take_written());
        if let Some(written) = written {
            self.use_root(written.root.clone());
            if self
                .open
                .as_ref()
                .is_some_and(|open| !open.session.changes.is_empty())
            {
                self.note = Some(format!(
                    "\"{}\" was imported. Save or undo your changes to this save, then open it from the list.",
                    written.name
                ));
            } else {
                self.open_save(&written.id);
            }
        }
    }

    /// What the player chose in the window, done.
    fn choose(&mut self, choice: Choice) {
        let root = self.root.clone();
        let Some(window) = self.importer.as_mut() else {
            return;
        };
        let model = &mut window.model;
        match choice {
            Choice::None => {}
            Choice::Pick(index) => model.pick(index),
            Choice::Folder => {
                if let Some(folder) = rfd::FileDialog::new()
                    .set_title("Choose a KOTOR or KOTOR 2 save folder")
                    .pick_folder()
                {
                    model.choose(folder);
                }
            }
            Choice::Zip => {
                if let Some(file) = rfd::FileDialog::new()
                    .set_title("Choose a .zip file that contains a KOTOR or KOTOR 2 save")
                    .add_filter("zip", &["zip", "ZIP"])
                    .pick_file()
                {
                    model.choose(file);
                }
            }
            Choice::Check => model.check(),
            Choice::Import => model.import(root.as_deref()),
            Choice::Close => self.importer = None,
        }
    }

    /// The window's two sides; what the player chose.
    fn import_contents(&mut self, ui: &mut egui::Ui) -> Choice {
        let mut choice = Choice::None;
        egui::Panel::left("vanilla saves")
            .resizable(true)
            .default_size(430.0)
            .min_size(280.0)
            .show(ui, |ui| {
                // The panel keeps its width while its contents are narrow,
                // as they are while the editor looks for saves.
                ui.set_min_width(ui.available_width());
                choice.or(self.found_list(ui))
            });
        egui::CentralPanel::default().show(ui, |ui| choice.or(self.picked_side(ui)));
        choice
    }

    /// The saves found, the buttons to choose one by hand, and where the
    /// editor looked.
    fn found_list(&mut self, ui: &mut egui::Ui) -> Choice {
        let mut choice = Choice::None;
        let Some(window) = self.importer.as_mut() else {
            return choice;
        };
        let can_pick = window.model.can_pick();
        ui.horizontal(|ui| {
            ui.label(RichText::new("Saves on this computer").strong());
            if ui
                .add_enabled(can_pick, egui::Button::new("Choose folder…").small())
                .on_hover_text("Choose a save's own folder, or a folder that contains saves.")
                .clicked()
            {
                choice = Choice::Folder;
            }
            if ui
                .add_enabled(can_pick, egui::Button::new("Choose .zip…").small())
                .clicked()
            {
                choice = Choice::Zip;
            }
        });
        if window.model.looking() {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(RichText::new("Looking for KOTOR and KOTOR 2 saves…").weak());
            });
        } else if window.model.saves.is_empty() {
            ui.label(
                RichText::new(
                    "No saves of KOTOR or KOTOR 2 were found. Choose a save's folder or a .zip file with the buttons above.",
                )
                .weak(),
            );
        }
        // The folders looked in stay at the bottom, and the saves fill the
        // space above them. The folders are open at first when no save was
        // found, because then the player needs them most. The panel's
        // height is set here, because a list that scrolls takes only the
        // height its panel already has.
        let model = &window.model;
        let (places, none) = (model.places.len(), model.saves.is_empty());
        let open = window.places_open.unwrap_or(none);
        if places > 0 {
            let height = match (open, none) {
                (false, _) => PLACES_CLOSED,
                (true, true) => ui.available_height() - PLACES_CLOSED,
                (true, false) => PLACES_OPEN,
            };
            let mut toggled = false;
            egui::Panel::bottom("vanilla places")
                .resizable(false)
                .exact_size(height.max(PLACES_CLOSED))
                .show(ui, |ui| {
                    let shown = egui::CollapsingHeader::new(format!(
                        "Folders the editor looked in ({places})"
                    ))
                    .id_salt("vanilla places")
                    .open(Some(open))
                    .show(ui, |ui| {
                        egui::ScrollArea::vertical()
                            .auto_shrink([false, false])
                            .show(ui, |ui| {
                                for place in &model.places {
                                    place_line(ui, place);
                                }
                            });
                    });
                    toggled = shown.header_response.clicked();
                });
            if toggled {
                window.places_open = Some(!open);
            }
        }
        if !none && let Some(index) = self.save_rows(ui) {
            choice = Choice::Pick(index);
        }
        choice
    }

    /// The saves as a table: picture, name and game, and when each was
    /// saved. The row picked is selected; a click picks another.
    fn save_rows(&mut self, ui: &mut egui::Ui) -> Option<usize> {
        let ImportWindow {
            model, pictures, ..
        } = self.importer.as_mut()?;
        let ctx = ui.ctx().clone();
        let mut clicked = None;
        let (picked, can_pick, saves) = (model.picked, model.can_pick(), &model.saves);
        TableBuilder::new(ui)
            .id_salt("vanilla save rows")
            .striped(true)
            .sense(egui::Sense::click())
            .auto_shrink([false, false])
            .cell_layout(egui::Layout::left_to_right(egui::Align::Center))
            .column(Column::exact(ROW + 6.0))
            .column(Column::remainder().at_least(120.0).clip(true))
            .column(Column::exact(DATE))
            .header(crate::ui::style::ROW + 2.0, |mut header| {
                for title in ["", "save", "saved (UTC)"] {
                    header.col(|ui| {
                        ui.label(RichText::new(title).small().strong());
                    });
                }
            })
            .body(|body| {
                body.rows(ROW, saves.len(), |mut row| {
                    let index = row.index();
                    let found = &saves[index];
                    row.set_selected(picked == Some(index));
                    row.col(|ui| match &found.summary {
                        Ok(summary) => match picture(pictures, &ctx, &found.path, summary) {
                            Some(texture) => {
                                ui.add(egui::Image::from_texture((
                                    texture,
                                    egui::vec2(ROW - 2.0, ROW - 2.0),
                                )));
                            }
                            None => {
                                ui.allocate_exact_size(
                                    egui::vec2(ROW - 2.0, ROW - 2.0),
                                    egui::Sense::hover(),
                                );
                            }
                        },
                        Err(_) => {
                            ui.label(RichText::new("!").strong().color(AMBER));
                        }
                    });
                    row.col(|ui| {
                        ui.vertical(|ui| {
                            ui.spacing_mut().item_spacing.y = 0.0;
                            match &found.summary {
                                Ok(summary) => {
                                    ui.label(&summary.name);
                                    ui.label(RichText::new(row_line(summary)).small().weak());
                                }
                                Err(why) => {
                                    ui.label(RichText::new(&found.folder).weak());
                                    ui.label(
                                        RichText::new("Cannot be imported").small().color(AMBER),
                                    )
                                    .on_hover_text(why);
                                }
                            }
                        });
                    });
                    row.col(|ui| {
                        ui.label(RichText::new(locate::when(found.modified)).small().weak());
                    });
                    let response = row
                        .response()
                        .on_hover_text(found.path.display().to_string());
                    if response.clicked() && can_pick {
                        clicked = Some(index);
                    }
                });
            });
        clicked
    }

    /// The picked save's information, the check and its report, and the
    /// import.
    fn picked_side(&mut self, ui: &mut egui::Ui) -> Choice {
        let mut choice = Choice::None;
        let root = self.root.clone();
        let catalogs: Vec<_> = [vfs::Game::Kotor1, vfs::Game::Kotor2]
            .into_iter()
            .map(|game| (game, super::ready(&self.catalogs, Some(game))))
            .collect();
        let Some(ImportWindow {
            model, pictures, ..
        }) = self.importer.as_mut()
        else {
            return choice;
        };
        let stage = &model.stage;
        if *stage == Stage::Choosing {
            ui.centered_and_justified(|ui| {
                ui.label(
                    RichText::new(
                        "Pick a save on the left, or choose a save's folder or a .zip file.",
                    )
                    .weak(),
                );
            });
            return choice;
        }
        if *stage == Stage::Reading {
            working(ui, model.busy().unwrap_or(""));
            return choice;
        }
        let Some(found) = model.picked() else {
            return choice;
        };
        match &found.summary {
            Ok(summary) => {
                let catalog = catalogs
                    .iter()
                    .find(|(game, _)| *game == summary.game)
                    .and_then(|(_, catalog)| *catalog);
                ui.horizontal(|ui| {
                    match picture(pictures, ui.ctx(), &found.path, summary) {
                        Some(texture) => {
                            ui.add(egui::Image::from_texture((
                                texture,
                                egui::vec2(PICTURE, PICTURE),
                            )));
                        }
                        None => {
                            self.icons
                                .show(ui, catalog, summary.loading_screen.as_deref(), PICTURE)
                        }
                    }
                    ui.vertical(|ui| facts(ui, found, summary));
                });
                if let Some(note) = &summary.note {
                    ui.label(RichText::new(note).color(AMBER));
                }
            }
            Err(why) => {
                ui.label(RichText::new(&found.folder).heading());
                path_line(ui, &found.path);
                ui.label(RichText::new(why).color(RED));
            }
        }
        ui.separator();
        ui.horizontal(|ui| {
            if ui
                .add_enabled(model.can_check(), egui::Button::new("Check"))
                .clicked()
            {
                choice = Choice::Check;
            }
            ui.label(
                RichText::new("Check reads the whole save and shows what the import brings over. It changes nothing.")
                    .small()
                    .weak(),
            );
        });
        match stage {
            Stage::Checking => working(ui, model.busy().unwrap_or("")),
            Stage::Stopped(stop) => stopped(ui, stop),
            _ => {}
        }
        if let Some(shown) = &model.report {
            if let Some(refusal) = &shown.report.refusal {
                ui.label(RichText::new(format!("The import is refused. {refusal}")).color(RED));
                if let Some(advice) = importer::advice(refusal) {
                    ui.label(advice);
                }
            }
            // The buttons stay at the bottom, and the report scrolls above
            // them.
            egui::Panel::bottom("import footer")
                .resizable(false)
                .show(ui, |ui| {
                    ui.add_space(4.0);
                    choice = footer(ui, stage, shown, root.as_deref(), model.busy());
                });
            egui::ScrollArea::vertical()
                .id_salt("import report")
                .auto_shrink([false, false])
                .show(ui, |ui| report(ui, &shown.report));
        } else if let Stage::Failed(stop) = stage {
            stopped(ui, stop);
        }
        choice
    }
}

/// The player's choice in a frame of the window.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Choice {
    None,
    Pick(usize),
    Folder,
    Zip,
    Check,
    Import,
    Close,
}

impl Choice {
    /// This choice, or `other` when there is none yet.
    fn or(&mut self, other: Choice) {
        if *self == Choice::None {
            *self = other;
        }
    }
}

/// A folder the editor looked in, grey when it is not on this computer.
fn place_line(ui: &mut egui::Ui, place: &vanilla::Place) {
    let text = RichText::new(format!(
        "{}: {}",
        game_name(place.game),
        place.folder.display()
    ))
    .small();
    let (text, hover) = if place.exists {
        (text, "This folder is there.")
    } else {
        (text.weak(), "This folder is not on this computer.")
    };
    ui.label(text).on_hover_text(hover);
}

/// The small line under a save's name: its game, area and time played.
fn row_line(summary: &Summary) -> String {
    let mut parts = vec![game_name(summary.game).to_string()];
    if !summary.area.is_empty() {
        parts.push(summary.area.clone());
    }
    parts.push(vanilla::played(summary.played));
    parts.join(" · ")
}

/// The picked save's facts beside its picture.
fn facts(ui: &mut egui::Ui, found: &Found, summary: &Summary) {
    ui.label(RichText::new(&summary.name).heading());
    let kind = if summary.autosave { " (autosave)" } else { "" };
    ui.label(format!("{}{kind}", game_name(summary.game)));
    let lines = [
        ("Area", summary.area.clone()),
        (
            "Character",
            summary.character.clone().unwrap_or(String::new()),
        ),
        ("Time played", vanilla::played(summary.played)),
        ("Saved", format!("{} (UTC)", locate::when(found.modified))),
    ];
    for (what, value) in lines.into_iter().filter(|(_, value)| !value.is_empty()) {
        ui.label(format!("{what}: {value}"));
    }
    path_line(ui, &found.path);
}

/// Below the report: the import's button and where the save goes, the
/// import working, the import done, or why it failed. The player's choice.
fn footer(
    ui: &mut egui::Ui,
    stage: &Stage,
    shown: &importer::Shown,
    root: Option<&Path>,
    busy: Option<&str>,
) -> Choice {
    let mut choice = Choice::None;
    match stage {
        Stage::Ready => {
            let name = shown.name.as_deref().unwrap_or("");
            ui.label(format!(
                "The new save will be called \"{name}\". The editor writes it into kjk's saves folder and only reads your original save."
            ));
            if let Some(root) = root {
                path_line(ui, root);
            }
            ui.horizontal(|ui| {
                if ui.button(RichText::new("Import").strong()).clicked() {
                    choice = Choice::Import;
                }
                copy_button(ui, &shown.text);
            });
        }
        Stage::Importing => working(ui, busy.unwrap_or("")),
        Stage::Imported(written) => {
            ui.label(
                RichText::new(format!(
                    "The save was imported as \"{}\". kjk lists it with its other saves, and you can load it in kjk now.",
                    written.name
                ))
                .color(GREEN)
                .strong(),
            );
            if !written.notes.is_empty() {
                ui.label(RichText::new(save_import::build::NOTES_HEADING).small());
            }
            egui::ScrollArea::vertical()
                .id_salt("import notes")
                .max_height(120.0)
                .show(ui, |ui| {
                    for note in &written.notes {
                        ui.label(RichText::new(format!("• {note}")).small());
                    }
                });
            if ui.button("Close").clicked() {
                choice = Choice::Close;
            }
        }
        Stage::Failed(stop) => {
            stopped(ui, stop);
            copy_button(ui, &shown.text);
        }
        _ => copy_button(ui, &shown.text),
    }
    choice
}

/// A path on one line, in small grey letters, cut short when it is too
/// long. The whole path shows when the pointer is over it.
fn path_line(ui: &mut egui::Ui, path: &Path) {
    let text = path.display().to_string();
    ui.add(egui::Label::new(RichText::new(&text).small().weak()).truncate())
        .on_hover_text(text);
}

/// The report in its groups. Warnings are marked in amber.
fn report(ui: &mut egui::Ui, report: &save_import::Report) {
    for group in Group::ALL {
        let facts: Vec<_> = report.of(group).collect();
        if facts.is_empty() {
            continue;
        }
        egui::CollapsingHeader::new(
            RichText::new(format!("{} ({})", group.title(), facts.len())).strong(),
        )
        .id_salt(group.title())
        .default_open(true)
        .show(ui, |ui| {
            for fact in facts {
                let text = report.line(fact).to_string();
                if fact.warning() {
                    ui.label(RichText::new(format!("! {text}")).color(AMBER));
                } else {
                    ui.label(format!("• {text}"));
                }
            }
        });
    }
}

/// A spinner and what is being done.
fn working(ui: &mut egui::Ui, busy: &str) {
    ui.horizontal(|ui| {
        ui.spinner();
        ui.label(RichText::new(busy).weak());
    });
}

/// Why the window cannot go on, in red, and what the player can do.
fn stopped(ui: &mut egui::Ui, stop: &Stop) {
    ui.label(RichText::new(&stop.why).color(RED));
    ui.label(&stop.advice);
}

/// A button that copies the report as text.
fn copy_button(ui: &mut egui::Ui, text: &str) {
    if ui
        .small_button("Copy the report")
        .on_hover_text("Copies the whole report as text, to paste into a message.")
        .clicked()
    {
        ui.ctx().copy_text(text.to_string());
    }
}
