//! Scripts workspace: script list, editor/viewer, NWScript completion,
//! compiler errors, and headless try-script / debugger runs.

#![allow(clippy::too_many_arguments)]
use std::collections::BTreeMap;

use bevy_egui::egui;
use studio_core::Target;

use crate::state::{self, EditorState};
use crate::ui::{UiState, ViewTab};

/// The Scripts menu: the project's own scripts, each opened in the
/// viewer, and a new one made.
pub(crate) fn scripts_menu(ui: &mut egui::Ui, state: &mut EditorState, ui_state: &mut UiState) {
    // It holds a text field, so a click inside does not close it; its
    // buttons close it.
    let config = egui::containers::menu::MenuConfig::new()
        .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside);
    egui::containers::menu::MenuButton::new("Scripts")
        .config(config)
        .ui(ui, |ui| {
            let mut names = state.own_scripts();
            names.extend(state.drafts.keys().cloned());
            if names.is_empty() {
                ui.label("No project scripts yet.");
            }
            for name in names {
                let changed = state
                    .drafts
                    .get(&name)
                    .is_some_and(crate::script_edit::Draft::changed);
                let label = if changed {
                    format!("{name} (unsaved)")
                } else {
                    name.clone()
                };
                if ui.button(label).clicked() {
                    state.pending_commands.push(format!("script edit {name}"));
                    ui_state.view_tab = ViewTab::Source;
                    ui.close();
                }
            }
            ui.separator();
            ui.label("New script name (1–16 chars: a–z, 0–9, _):");
            ui.add(
                egui::TextEdit::singleline(&mut ui_state.new_script)
                    .hint_text("kje_door_opens")
                    .desired_width(160.0),
            );
            let name = ui_state.new_script.trim().to_ascii_lowercase();
            let problem = crate::script_edit::name_problem(&name);
            ui.horizontal(|ui| {
                for (label, hint, conditional) in [
                    ("New", "Create an event script (void main()).", false),
                    (
                        "New condition",
                        "Create a dialogue condition script (int StartingConditional()).",
                        true,
                    ),
                ] {
                    if ui
                        .add_enabled(problem.is_none(), egui::Button::new(label))
                        .on_hover_text(hint)
                        .on_disabled_hover_text(problem.clone().unwrap_or_else(String::new))
                        .clicked()
                    {
                        state.pending_commands.push(if conditional {
                            format!("script new {name} conditional")
                        } else {
                            format!("script new {name}")
                        });
                        ui_state.view_tab = ViewTab::Source;
                        ui_state.new_script.clear();
                        ui.close();
                    }
                }
            });
        });
}

/// The script viewer: what the script `UiState::viewing` names does, as its
/// source, a summary of its compiled form, or its listing
/// (`script_view`). A script of the project, or a copy of one of the
/// install's, is written here (`script_edit`), then saved, compiled, tried
/// in the module headless and given to the selected object's event, each
/// by an `edit script` command.
pub(crate) fn script_viewer(ui: &mut egui::Ui, state: &mut EditorState, ui_state: &mut UiState) {
    let Some(name) = ui_state.viewing.clone() else {
        return;
    };
    // Scripts compiled since they were read are read again.
    if ui_state.read_round != state.script_round {
        ui_state.read_scripts.clear();
        ui_state.read_round = state.script_round;
    }
    let view = ui_state
        .read_scripts
        .entry(name.clone())
        .or_insert_with(|| {
            crate::script_view::read(
                &state.setup.resolver,
                state.setup.catalog.as_ref(),
                &state.editor.project,
                &name,
            )
        });
    let changed = state
        .drafts
        .get(&name)
        .is_some_and(crate::script_edit::Draft::changed);
    // The name and Close on one row, the tabs on the next, so that the
    // header fits a narrow panel.
    ui.horizontal(|ui| {
        ui.label(egui::RichText::new(&name).strong().monospace());
        if changed {
            ui.label(egui::RichText::new("unsaved").small().weak());
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if ui.small_button("Close").clicked() {
                ui_state.viewing = None;
            }
            let (label, hint) = if ui_state.viewer_window {
                ("Dock", "Dock script panel below Details.")
            } else {
                ("Undock", "Open script editor in a floating window.")
            };
            if ui.small_button(label).on_hover_text(hint).clicked() {
                ui_state.viewer_window = !ui_state.viewer_window;
            }
        });
    });
    let drafted = state.drafts.contains_key(&name);
    let tried_here = state
        .tried
        .as_ref()
        .is_some_and(|tried| tried.script == name)
        || state
            .script_try
            .as_ref()
            .is_some_and(|run| run.script == name);
    let debugged_here = state
        .tried
        .as_ref()
        .is_some_and(|tried| tried.script == name && !tried.stops.is_empty());
    // A tab the script has nothing for shows the next that it has.
    let tab = match ui_state.view_tab {
        ViewTab::Source if view.source.is_none() && !drafted => ViewTab::Summary,
        ViewTab::Try if !tried_here => ViewTab::Source,
        ViewTab::Debug if !debugged_here => ViewTab::Source,
        tab => tab,
    };
    ui.horizontal(|ui| {
        for (each, label, there) in [
            (ViewTab::Source, "Source", view.source.is_some() || drafted),
            (ViewTab::Summary, "Summary", view.listing.is_some()),
            (ViewTab::Listing, "Listing", view.listing.is_some()),
            (ViewTab::Try, "Test", tried_here),
            (ViewTab::Debug, "Debug", debugged_here),
        ] {
            ui.add_enabled_ui(there, |ui| {
                if ui.selectable_label(tab == each, label).clicked() {
                    ui_state.view_tab = each;
                }
            });
        }
    });
    let from = match (&view.source, &view.compiled_from) {
        _ if drafted && tab == ViewTab::Source => "Project script (editable).".to_string(),
        (Some((_, layer)), _) if tab == ViewTab::Source => format!("Source ({layer})."),
        (_, Some(layer)) => format!(
            "Compiled ({layer}){}",
            if view.source.is_none() {
                " — no source in install."
            } else {
                "."
            }
        ),
        (_, None) => "Script not found in game install.".to_string(),
    };
    ui.label(egui::RichText::new(from).small().weak());
    if let Some(problem) = &view.problem {
        ui.label(format!("Failed to load: {problem}"));
    }
    let error = state.script_errors.get(&name).cloned();
    if let Some(why) = &error {
        ui.colored_label(ui.visuals().error_fg_color, format!("Compile error: {why}"));
    }
    match tab {
        ViewTab::Source if drafted => {
            script_tools(ui, state, &name);
            let error_line = error.as_deref().and_then(|why| {
                let rest = why.strip_prefix(&format!("{name}.nss line "))?;
                let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
                digits.parse::<usize>().ok()
            });
            let Some(draft) = state.drafts.get_mut(&name) else {
                return;
            };
            let help = (state.setup.catalog.as_ref(), &state.setup.notes);
            // The look-up stands under the text, which takes the rest.
            let mut writing = false;
            egui::Panel::bottom("script look-up")
                .resizable(false)
                .show(ui, |ui| look_up(ui, help.0, help.1));
            let stop_line = state
                .tried
                .as_ref()
                .filter(|tried| tried.script == name)
                .and_then(|tried| tried.stops.get(ui_state.debug_at))
                .filter(|stop| stop.file == name)
                .map(|stop| stop.line as usize);
            let go_to =
                (ui_state.go_to_line.take_if(|(script, _)| *script == name)).map(|(_, line)| line);
            let marks = ui_state.breakpoints.entry(name.clone()).or_default();
            writing |= script_text(
                ui,
                (&name, &mut draft.text),
                (error_line, stop_line, marks),
                go_to,
                help.0,
            );
            // Ctrl+S while writing saves the scripts (the editor's own keys
            // are off while a text field has them).
            if writing
                && ui.input(|input| input.modifiers.command && input.key_pressed(egui::Key::S))
            {
                state.pending_commands.push("script write".into());
            }
        }
        ViewTab::Source => {
            let own = view
                .source
                .as_ref()
                .is_some_and(|(_, layer)| layer == crate::script_view::PROJECT);
            let (label, hint) = if own {
                ("Edit", "Edit this project script.")
            } else {
                (
                    "Edit copy in project",
                    "Copy this script into the project to edit and override the base game script.",
                )
            };
            if ui.button(label).on_hover_text(hint).clicked() {
                state.pending_commands.push(format!("script edit {name}"));
            }
            egui::ScrollArea::both().auto_shrink(false).show(ui, |ui| {
                if let Some((source, _)) = &view.source {
                    let job = crate::script_view::highlighted(source, ui.visuals().dark_mode);
                    ui.add(egui::Label::new(job).extend());
                }
            });
        }
        ViewTab::Summary => {
            egui::ScrollArea::both().auto_shrink(false).show(ui, |ui| {
                ui.label(egui::RichText::new("Engine calls").strong());
                if view.calls.is_empty() {
                    ui.label("none");
                }
                for (call, count) in &view.calls {
                    let times = if *count > 1 {
                        format!("   ({count} times)")
                    } else {
                        String::new()
                    };
                    ui.label(egui::RichText::new(format!("{call}{times}")).monospace());
                }
                ui.add_space(6.0);
                ui.label(egui::RichText::new("String literals").strong());
                if view.strings.is_empty() {
                    ui.label("none");
                }
                for string in &view.strings {
                    ui.label(egui::RichText::new(format!("{string:?}")).monospace());
                }
            });
        }
        ViewTab::Listing => {
            egui::ScrollArea::both().auto_shrink(false).show(ui, |ui| {
                if let Some(listing) = &view.listing {
                    ui.add(
                        egui::Label::new(egui::RichText::new(listing).monospace().size(11.0))
                            .extend(),
                    );
                }
            });
        }
        ViewTab::Try => tried(ui, state, &name),
        ViewTab::Debug => debugged(ui, state, ui_state, &name),
    }
}

/// The selected object, its tag and the events of its behaviour, for
/// trying a script for it and giving it one.
fn selected_events(state: &EditorState) -> Option<(String, Vec<String>)> {
    let Some(Target::Object(kind, index)) = state.editor.selected else {
        return None;
    };
    let entry = state.editor.entry(kind, index)?;
    let gff = state.behaviour_source(kind, &entry)?;
    let events = studio_core::template::scripts(&gff)
        .into_iter()
        .map(|(label, _)| label)
        .collect();
    Some((state.tag_of(&entry), events))
}

/// The row over a script being written: Save, Compile, Try and Give to.
pub(crate) fn script_tools(ui: &mut egui::Ui, state: &mut EditorState, name: &str) {
    let selected = selected_events(state);
    let tag = selected
        .as_ref()
        .map(|(tag, _)| tag.clone())
        .filter(|tag| !tag.is_empty());
    let mut ask = None;
    ui.horizontal_wrapped(|ui| {
        let save_key = state.keys.map.say(crate::keys::Action::Save);
        let save_hint = if save_key.is_empty() {
            "Save modified scripts to the project's override/ folder.".to_string()
        } else {
            format!("Save modified scripts to the project's override/ folder ({save_key}).")
        };
        if ui.button("Save").on_hover_text(save_hint).clicked() {
            ask = Some("script write".to_string());
        }
        if ui
            .button("Compile")
            .on_hover_text("Save and compile all project scripts.")
            .clicked()
        {
            ask = Some("script compile".to_string());
        }
        let trying = state.script_try.is_some();
        let whom = tag.as_deref().unwrap_or("the player");
        if ui
            .add_enabled(!trying, egui::Button::new(format!("Test on {whom}")))
            .on_hover_text(format!(
                "Save, compile, and run {name} headless for 3 s with {whom} as OBJECT_SELF. \
                 Select an object to change target."
            ))
            .clicked()
        {
            ask = Some(match &tag {
                Some(tag) => format!("script try {name} {tag}"),
                None => format!("script try {name}"),
            });
        }
        if ui
            .add_enabled(!trying, egui::Button::new(format!("Debug on {whom}")))
            .on_hover_text(
                "Run with line-by-line trace, breakpoints, and variable inspection in the Debug \
                 tab.",
            )
            .clicked()
        {
            ask = Some(match &tag {
                Some(tag) => format!("script debug {name} {tag}"),
                None => format!("script debug {name}"),
            });
        }
        match &selected {
            Some((_, events)) if !events.is_empty() => {
                ui.menu_button("Assign to", |ui| {
                    for event in events {
                        if ui
                            .button(event)
                            .on_hover_text(format!(
                                "Assign {name} to {event} on the selected \
                                                    object."
                            ))
                            .clicked()
                        {
                            ask = Some(format!("script {event} {name}"));
                            ui.close();
                        }
                    }
                });
            }
            _ => {
                ui.add_enabled(false, egui::Button::new("Assign to"))
                    .on_disabled_hover_text(
                        "Select a placeable, creature, door, or trigger to assign this script.",
                    );
            }
        }
    });
    if let Some(ask) = ask {
        state.pending_commands.push(ask);
    }
}

/// The text of the script `name`, written in place: coloured, with its
/// lines numbered, the line of a mistake in red. With `go_to`, the cursor goes
/// to the beginning of that line. Whether it has the keys.
pub(crate) fn script_text(
    ui: &mut egui::Ui,
    (name, text): (&str, &mut String),
    (error_line, stop_line, marks): (
        Option<usize>,
        Option<usize>,
        &mut std::collections::BTreeSet<u32>,
    ),
    go_to: Option<usize>,
    catalog: Option<&script_ncs::Catalog>,
) -> bool {
    // Finding 77: key completion state by script name, verify the script's own
    // TextEdit has keyboard focus before consuming Tab, and verify the range
    // still holds the expected prefix before replacing.
    let offered_id = egui::Id::new(("script completion", name));
    let text_edit_id = ui.make_persistent_id(("script text field", name));
    let offered: Option<(usize, usize, String, String)> = ui.data(|data| data.get_temp(offered_id));
    let editor_focused = ui.memory(|m| m.has_focus(text_edit_id));
    let take = editor_focused
        && offered.is_some()
        && ui.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Tab));
    let mut placed: Option<usize> = None;
    if take && let Some((from, to, expected_prefix, replacement)) = offered.clone() {
        let (from_byte, to_byte) = (char_byte(text, from), char_byte(text, to));
        if from_byte <= to_byte
            && to_byte <= text.len()
            && text.get(from_byte..to_byte) == Some(expected_prefix.as_str())
        {
            text.replace_range(from_byte..to_byte, &replacement);
            placed = Some(from + replacement.chars().count());
        }
    }
    if let Some(line) = go_to {
        let before = text.split_inclusive('\n').take(line.saturating_sub(1));
        placed = Some(before.map(|line| line.chars().count()).sum());
    }
    let font = egui::FontId::monospace(12.0);
    let dark = ui.visuals().dark_mode;
    let weak = ui.visuals().weak_text_color();
    let red = ui.visuals().error_fg_color;
    let mut area = egui::ScrollArea::both()
        .id_salt("script text")
        .auto_shrink(false);
    if let Some(line) = go_to {
        let height = ui.fonts_mut(|fonts| fonts.row_height(&font));
        area = area.vertical_scroll_offset(line.saturating_sub(6) as f32 * height);
    }
    area.show(ui, |ui| {
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            let lines = text.split('\n').count();
            let mut numbers = egui::text::LayoutJob::default();
            for line in 1..=lines {
                let last = line == lines;
                // A breakpoint's dot, the shown stop's arrow.
                let mark = if Some(line) == stop_line {
                    ">"
                } else if marks.contains(&(line as u32)) {
                    "o"
                } else {
                    " "
                };
                let colour = if Some(line) == stop_line {
                    crate::theme::WARN
                } else if Some(line) == error_line || marks.contains(&(line as u32)) {
                    red
                } else {
                    weak
                };
                numbers.append(
                    &format!("{mark}{line:>4}{}", if last { "" } else { "\n" }),
                    0.0,
                    egui::TextFormat {
                        font_id: font.clone(),
                        color: colour,
                        ..Default::default()
                    },
                );
            }
            // A click on a line's number sets or clears its breakpoint.
            let gutter = ui
                .add(
                    egui::Label::new(numbers)
                        .selectable(false)
                        .sense(egui::Sense::click()),
                )
                .on_hover_text("Click a line number to toggle a breakpoint.");
            if gutter.clicked()
                && let Some(at) = gutter.interact_pointer_pos()
            {
                let row = gutter.rect.height() / lines.max(1) as f32;
                let line = ((at.y - gutter.rect.top()) / row).floor() as u32 + 1;
                if !marks.remove(&line) {
                    marks.insert(line);
                }
            }
            let mut layouter = |ui: &egui::Ui, text: &dyn egui::TextBuffer, _: f32| {
                let job = crate::script_view::highlighted(text.as_str(), dark);
                ui.fonts_mut(|fonts| fonts.layout_job(job))
            };
            // The field is named by its script. The window keeps a
            // field's undo steps, each a whole text, under its name.
            // Every script's field had one name, so Ctrl+Z after
            // another script was opened put the last script's text
            // in this one.
            let output = egui::TextEdit::multiline(text)
                .id(text_edit_id)
                .code_editor()
                .frame(egui::Frame::NONE)
                .margin(egui::Margin::ZERO)
                .desired_width(f32::INFINITY)
                .desired_rows(24)
                .lock_focus(true)
                .layouter(&mut layouter)
                .show(ui);
            let id = output.response.id;
            // The cursor after a completion taken.
            if let Some(at) = placed
                && let Some(mut edit_state) = egui::TextEdit::load_state(ui.ctx(), id)
            {
                let cursor = egui::text::CCursor::new(at);
                edit_state
                    .cursor
                    .set_char_range(Some(egui::text::CCursorRange::one(cursor)));
                edit_state.store(ui.ctx(), id);
            }
            let cursor = placed.or_else(|| output.cursor_range.map(|range| range.primary.index.0));
            let focused = output.response.has_focus();
            ui.data_mut(|data| data.remove::<(usize, usize, String, String)>(offered_id));
            if focused && let (Some(cursor), Some(catalog)) = (cursor, catalog) {
                let offer = completion(text, cursor, catalog);
                if let Some(first) = offer.first() {
                    let prefix = word_before(text, cursor);
                    let from = cursor - prefix.chars().count();
                    ui.data_mut(|data| {
                        data.insert_temp(offered_id, (from, cursor, prefix, first.clone()))
                    });
                }
                ui.data_mut(|data| data.insert_temp(egui::Id::new("script offer"), offer));
                ui.data_mut(|data| {
                    data.insert_temp(egui::Id::new("script word"), word_at(text, cursor))
                });
            }
            focused
        })
        .inner
    })
    .inner
}

/// The byte of `text` its `at`th character starts at.
fn char_byte(text: &str, at: usize) -> usize {
    text.char_indices()
        .nth(at)
        .map_or(text.len(), |(byte, _)| byte)
}

/// The part of a name that stands before character `cursor`.
fn word_before(text: &str, cursor: usize) -> String {
    let before: Vec<char> = text.chars().take(cursor).collect();
    let start = before
        .iter()
        .rposition(|c| !(c.is_ascii_alphanumeric() || *c == '_'))
        .map_or(0, |at| at + 1);
    before[start..].iter().collect()
}

/// The whole name character `cursor` stands in or after.
fn word_at(text: &str, cursor: usize) -> String {
    let after: String = text
        .chars()
        .skip(cursor)
        .take_while(|c| c.is_ascii_alphanumeric() || *c == '_')
        .collect();
    format!("{}{after}", word_before(text, cursor))
}

/// The routines and constants of `catalog` that the name before `cursor`
/// begins, at most eight, when it is two characters or more and is not one
/// of them whole already. A script that includes `kjk_vehicles` is offered
/// the names of that include too.
fn completion(text: &str, cursor: usize, catalog: &script_ncs::Catalog) -> Vec<String> {
    let typed = word_before(text, cursor);
    if typed.len() < 2 || typed.starts_with(|c: char| c.is_ascii_digit()) {
        return Vec::new();
    }
    let lower = typed.to_ascii_lowercase();
    let own = (text.contains(script_ncs::kjk::INCLUDE)).then(script_ncs::kjk::catalog);
    let names = std::iter::once(catalog).chain(own).flat_map(|catalog| {
        let routines = catalog.routines.iter().map(|routine| &routine.name);
        routines.chain(catalog.constants.iter().map(|constant| &constant.name))
    });
    let mut found: Vec<String> = names
        .filter(|name| name.to_ascii_lowercase().starts_with(&lower) && **name != typed)
        .cloned()
        .collect();
    // Finding 88: sort alphabetically before dedup, then rank by length so
    // duplicate names across routines/constants are always deduplicated.
    found.sort();
    found.dedup();
    found.sort_by_key(|name| name.len());
    found.truncate(8);
    found
}

/// Under the script: the routine or constant the cursor stands in, its
/// prototype and what `nwscript.nss` says of it; and the names Tab would
/// complete.
fn look_up(
    ui: &mut egui::Ui,
    catalog: Option<&script_ncs::Catalog>,
    notes: &BTreeMap<String, String>,
) {
    let Some(catalog) = catalog else {
        return;
    };
    let offer: Vec<String> = ui
        .data(|data| data.get_temp(egui::Id::new("script offer")))
        .unwrap_or_else(Vec::new);
    let word: String = ui
        .data(|data| data.get_temp(egui::Id::new("script word")))
        .unwrap_or_else(String::new);
    if !offer.is_empty() {
        ui.label(
            egui::RichText::new(format!("Tab: {}", offer.join(", ")))
                .small()
                .monospace(),
        );
    }
    let own = script_ncs::kjk::catalog();
    let routine = catalog.routine_named(&word);
    let constant = catalog.constant_named(&word);
    if let Some(routine) = routine.or_else(|| own.routine_named(&word)) {
        ui.label(
            egui::RichText::new(routine.to_string())
                .monospace()
                .small()
                .strong(),
        );
        if let Some(note) = notes.get(&routine.name) {
            let short: Vec<&str> = note.lines().take(4).collect();
            ui.label(egui::RichText::new(short.join("\n")).small());
        }
    } else if let Some(constant) = constant.or_else(|| own.constant_named(&word)) {
        ui.label(
            egui::RichText::new(format!("{} = {:?}", constant.name, constant.value))
                .monospace()
                .small(),
        );
    }
}

/// The Debug tab: the last debugged run of `name`, a stop at a time: its
/// source around the line, the calls that led there, its locals and the
/// script's globals; stepped forward and back, or on to the next
/// breakpoint.
fn debugged(ui: &mut egui::Ui, state: &EditorState, ui_state: &mut UiState, name: &str) {
    let Some(tried) = state.tried.as_ref().filter(|tried| tried.script == name) else {
        return;
    };
    let stops = &tried.stops;
    if stops.is_empty() {
        ui.label("Script did not execute any lines.");
        return;
    }
    let last = stops.len() - 1;
    ui_state.debug_at = ui_state.debug_at.min(last);
    let breaking = |stop: &crate::script_edit::Stop| {
        ui_state
            .breakpoints
            .get(&stop.file)
            .is_some_and(|lines| lines.contains(&stop.line))
    };
    let at = ui_state.debug_at;
    let mut to = at;
    ui.horizontal_wrapped(|ui| {
        if ui.small_button("First").clicked() {
            to = 0;
        }
        if ui
            .add_enabled(at > 0, egui::Button::new("Step back").small())
            .clicked()
        {
            to = at - 1;
        }
        if ui
            .add_enabled(at < last, egui::Button::new("Step").small())
            .clicked()
        {
            to = at + 1;
        }
        if ui
            .add_enabled(at < last, egui::Button::new("Continue").small())
            .on_hover_text("Run to next breakpoint or end.")
            .clicked()
        {
            to = (at + 1..=last)
                .find(|n| breaking(&stops[*n]))
                .unwrap_or(last);
        }
        if ui
            .add_enabled(at > 0, egui::Button::new("Prev breakpoint").small())
            .clicked()
        {
            to = (0..at).rev().find(|n| breaking(&stops[*n])).unwrap_or(0);
        }
    });
    ui_state.debug_at = to;
    let stop = &stops[to];
    ui.label(
        egui::RichText::new(format!(
            "Step {} / {} — {}.nss:{} ({})",
            to + 1,
            stops.len(),
            stop.file,
            stop.line,
            stop.function
        ))
        .strong(),
    );
    ui.label(egui::RichText::new(format!("Called by: {}", stop.calls)).small());
    // The source around the line.
    if let Some(text) = state::script_text(state, &stop.file).or_else(|| {
        state
            .setup
            .resolver
            .read(&stop.file, fmt_odyssey::ResType::NSS)
            .map(|bytes| bytes.into_iter().map(char::from).collect())
    }) {
        let around: Vec<(usize, &str)> = text
            .lines()
            .enumerate()
            .map(|(n, line)| (n + 1, line))
            .filter(|(n, _)| n.abs_diff(stop.line as usize) <= 3)
            .collect();
        egui::Frame::group(ui.style()).show(ui, |ui| {
            for (n, line) in around {
                let shown = egui::RichText::new(format!("{n:>4}  {line}"))
                    .monospace()
                    .size(11.0);
                ui.label(if n == stop.line as usize {
                    shown.color(crate::theme::WARN)
                } else {
                    shown
                });
            }
        });
    }
    egui::ScrollArea::vertical()
        .id_salt("debug values")
        .auto_shrink(false)
        .show(ui, |ui| {
            ui.label(egui::RichText::new("Locals").strong());
            if stop.locals.is_empty() {
                ui.label("none");
            }
            egui::Grid::new("debug locals")
                .num_columns(3)
                .show(ui, |ui| {
                    for (name, ty, value) in &stop.locals {
                        ui.label(egui::RichText::new(name).monospace());
                        ui.label(egui::RichText::new(ty).small().weak());
                        ui.label(egui::RichText::new(value).monospace());
                        ui.end_row();
                    }
                });
            if !stop.globals.is_empty() {
                egui::CollapsingHeader::new(format!("Globals ({})", stop.globals.len()))
                    .id_salt("debug globals")
                    .show(ui, |ui| {
                        egui::Grid::new("debug globals grid")
                            .num_columns(3)
                            .show(ui, |ui| {
                                for (name, ty, value) in &stop.globals {
                                    ui.label(egui::RichText::new(name).monospace());
                                    ui.label(egui::RichText::new(ty).small().weak());
                                    ui.label(egui::RichText::new(value).monospace());
                                    ui.end_row();
                                }
                            });
                    });
            }
        });
}

/// The Try tab: a try running, or what the last one of the script said.
fn tried(ui: &mut egui::Ui, state: &EditorState, name: &str) {
    if let Some(run) = state.script_try.as_ref().filter(|run| run.script == name) {
        ui.horizontal(|ui| {
            ui.spinner();
            ui.label(format!(
                "Running {name} on {} ({} s)…",
                run.on.as_deref().unwrap_or("the player"),
                run.started.elapsed().as_secs()
            ));
        });
        return;
    }
    let Some(outcome) = state.tried.as_ref().filter(|tried| tried.script == name) else {
        return;
    };
    let whom = outcome.on.as_deref().unwrap_or("the player");
    if outcome.ok {
        ui.label(format!("{name} finished cleanly on {whom}."));
    } else {
        ui.colored_label(
            ui.visuals().error_fg_color,
            format!("{name} finished with errors on {whom}."),
        );
    }
    let ours = format!("run {name} ");
    egui::ScrollArea::both().auto_shrink(false).show(ui, |ui| {
        // The script's own run stands out from the module's scripts that
        // ran beside it.
        let mut own = false;
        for line in &outcome.lines {
            let trimmed = line.trim_start();
            let at_run = trimmed
                .split_once("s ")
                .is_some_and(|(_, rest)| rest.starts_with("run "));
            if at_run {
                own = trimmed.contains(&ours);
            }
            let text = egui::RichText::new(line).monospace().size(11.0);
            let text = if own || !at_run && !line.starts_with("    ") {
                text.strong()
            } else {
                text.weak()
            };
            ui.add(egui::Label::new(text).extend());
        }
    });
}

/// Full-pane **Scripts** workspace: project script list on the left, source
/// editor/viewer and headless try-script/debugger panel in the center.
pub(crate) fn show_workspace(root: &mut egui::Ui, state: &mut EditorState, ui_state: &mut UiState) {
    egui::Panel::left("scripts_ws_list")
        .default_size(240.0)
        .resizable(true)
        .show(root, |ui| {
            ui.heading("Project Scripts");
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.add(
                    egui::TextEdit::singleline(&mut ui_state.new_script)
                        .desired_width(120.0)
                        .hint_text("script_name"),
                );
                let name = ui_state.new_script.trim().to_string();
                if ui
                    .add_enabled(!name.is_empty(), egui::Button::new("New"))
                    .on_hover_text("Create a new NWScript main() in override/.")
                    .clicked()
                {
                    state.pending_commands.push(format!("script new {name}"));
                    ui_state.new_script.clear();
                }
                if ui
                    .add_enabled(!name.is_empty(), egui::Button::new("Cond"))
                    .on_hover_text("Create a new StartingConditional() script.")
                    .clicked()
                {
                    state
                        .pending_commands
                        .push(format!("script new {name} conditional"));
                    ui_state.new_script.clear();
                }
            });
            ui.separator();
            let mut names = state.own_scripts();
            names.extend(state.drafts.keys().cloned());
            if names.is_empty() {
                ui.label(
                    egui::RichText::new(
                        "No project scripts yet. Enter a name above to create one.",
                    )
                    .weak(),
                );
            } else {
                egui::ScrollArea::vertical().show(ui, |ui| {
                    for name in names {
                        let dirty = state.drafts.get(&name).is_some_and(|d| d.text != d.saved);
                        let has_err = state.script_errors.contains_key(&name);
                        let mut label = if dirty {
                            format!("{name} *")
                        } else {
                            name.clone()
                        };
                        if has_err {
                            label.push_str(" [error]");
                        }
                        let selected = ui_state.viewing.as_deref() == Some(name.as_str());
                        let text = if has_err {
                            egui::RichText::new(label).color(crate::theme::ERROR)
                        } else {
                            egui::RichText::new(label)
                        };
                        if ui.selectable_label(selected, text).clicked() {
                            ui_state.viewing = Some(name);
                        }
                    }
                });
            }
        });
    egui::CentralPanel::default().show(root, |ui| {
        if ui_state.viewing.is_some() {
            script_viewer(ui, state, ui_state);
        } else {
            ui.centered_and_justified(|ui| {
                ui.label(
                    egui::RichText::new(
                        "Select a script on the left, or enter a name to create a new NWScript.",
                    )
                    .weak(),
                );
            });
        }
    });
}
