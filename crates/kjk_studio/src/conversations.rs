//! Conversation tree editor, skill-check rows, and conversation preview.

#![allow(clippy::too_many_arguments)]
use bevy_egui::egui;
use fmt_odyssey::ResType;
use studio_core::{Edit, Target};

use crate::state::{self, EditorState};
use crate::ui::UiState;

/// The Conversations menu: the project's conversations, each opened in
/// the conversation window, and a new one made or one of the game's
/// copied.
pub(crate) fn conversations_menu(
    ui: &mut egui::Ui,
    state: &mut EditorState,
    ui_state: &mut UiState,
) {
    let config = egui::containers::menu::MenuConfig::new()
        .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside);
    egui::containers::menu::MenuButton::new("Conversations")
        .config(config)
        .ui(ui, |ui| {
            let names: Vec<String> = state.editor.project.conversations.keys().cloned().collect();
            if names.is_empty() && state.setup.of_records(ResType::DLG).next().is_none() {
                ui.label("No project conversations yet.");
            }
            let of_records = (state.setup.of_records(ResType::DLG))
                .map(|thing| thing.name.clone())
                .filter(|name| !names.contains(name));
            let names: Vec<String> = names.iter().cloned().chain(of_records).collect();
            for name in names {
                if ui.button(&name).clicked() {
                    state.pending_ui.push(vec!["conversation".into(), name]);
                    ui.close();
                }
            }
            ui.separator();
            ui.label(
                "Enter a new name (1–16 chars: a–z, 0–9, _) or search base game conversations:",
            );
            crate::choose::field(
                ui,
                "new conversation",
                &mut ui_state.new_dialog,
                ("kje_talk", 160.0),
                || crate::choose::game_conversations(state),
            );
            let name = ui_state.new_dialog.trim().to_ascii_lowercase();
            let good = !name.is_empty()
                && name.len() <= 16
                && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_');
            let the_games = good && state.setup.resolver.find(&name, ResType::DLG).is_some();
            ui.horizontal(|ui| {
                if ui
                    .add_enabled(good, egui::Button::new("New"))
                    .on_hover_text("Create an empty conversation.")
                    .clicked()
                {
                    state
                        .pending_commands
                        .push(format!("conversation new {name}"));
                    ui_state.new_dialog.clear();
                    ui.close();
                }
                if ui
                    .add_enabled(the_games, egui::Button::new("View base"))
                    .on_hover_text("Open the base game conversation (read-only).")
                    .clicked()
                {
                    state
                        .pending_ui
                        .push(vec!["conversation".into(), name.clone()]);
                    ui_state.new_dialog.clear();
                    ui.close();
                }
                if ui
                    .add_enabled(the_games, egui::Button::new("Copy to project"))
                    .on_hover_text("Copy the base game conversation into this project to edit it.")
                    .clicked()
                {
                    state
                        .pending_commands
                        .push(format!("conversation copy {name}"));
                    ui_state.new_dialog.clear();
                    ui.close();
                }
            });
        });
}

/// One node of a conversation's tree: the node, the link that led to it,
/// whether it is shown already above (then not opened again), the link's
/// condition, and the nodes it leads to.
struct TalkNode {
    side: studio_core::dialog::Side,
    index: usize,
    via: Option<studio_core::dialog::LinkAt>,
    again: bool,
    condition: String,
    children: Vec<TalkNode>,
}

/// The tree of `dlg`: one branch for each opening (the starting list's
/// links, in the order the game tries them), each node opened the first
/// time it is reached; then the nodes no link reaches.
fn talk_tree(dlg: &fmt_odyssey::dlg::Dlg) -> (Vec<TalkNode>, Vec<TalkNode>) {
    use studio_core::dialog::{LinkAt, Side};
    fn visit(
        dlg: &fmt_odyssey::dlg::Dlg,
        (side, index, depth): (Side, usize, usize),
        via: Option<(LinkAt, &fmt_odyssey::dlg::Link)>,
        seen: &mut std::collections::BTreeSet<(Side, usize)>,
    ) -> TalkNode {
        let child = via.is_some_and(|(_, link)| link.is_child);
        let again = child || depth > 60 || !seen.insert((side, index));
        let mut made = TalkNode {
            side,
            index,
            via: via.map(|(at, _)| at),
            again,
            condition: via.map_or_else(String::new, |(_, link)| link.active.script.clone()),
            children: Vec::new(),
        };
        if again {
            return made;
        }
        let nodes = if side == Side::Entry {
            &dlg.entries
        } else {
            &dlg.replies
        };
        if let Some(node) = nodes.get(index) {
            for (n, link) in node.links.iter().enumerate() {
                made.children.push(visit(
                    dlg,
                    (side.other(), link.index as usize, depth + 1),
                    Some((LinkAt::From(side, index, n), link)),
                    seen,
                ));
            }
        }
        made
    }
    let mut seen = std::collections::BTreeSet::new();
    let openings = dlg
        .starts
        .iter()
        .enumerate()
        .map(|(n, link)| {
            visit(
                dlg,
                (Side::Entry, link.index as usize, 0),
                Some((LinkAt::Start(n), link)),
                &mut seen,
            )
        })
        .collect();
    let mut lost = Vec::new();
    for (side, count) in [
        (Side::Entry, dlg.entries.len()),
        (Side::Reply, dlg.replies.len()),
    ] {
        for index in 0..count {
            if !seen.contains(&(side, index)) {
                lost.push(visit(dlg, (side, index, 0), None, &mut seen));
            }
        }
    }
    (openings, lost)
}

/// What a condition script checks, said shortly from its compiled form:
/// the globals and tags it reads, else the routines it calls.
fn condition_checks(state: &EditorState, script: &str) -> String {
    let view = crate::script_view::read(
        &state.setup.resolver,
        state.setup.catalog.as_ref(),
        &state.editor.project.override_dir(),
        script,
    );
    if view.listing.is_none() {
        return "not compiled".to_string();
    }
    let strings: Vec<&str> = view.strings.iter().map(String::as_str).take(4).collect();
    if !strings.is_empty() {
        return format!("reads {}", strings.join(", "));
    }
    let calls: Vec<String> = view
        .calls
        .iter()
        .filter_map(|(call, _)| {
            let name = call.split('(').next()?.split_whitespace().last()?;
            (!name.is_empty()).then(|| name.to_string())
        })
        .take(3)
        .collect();
    if calls.is_empty() {
        "no known checks".to_string()
    } else {
        format!("calls {}", calls.join(", "))
    }
}

/// What a row of the conversation's tree is read from: the conversation,
/// what a node says, and the tags of the level's objects a script names.
type TalkRead<'a> = (
    &'a fmt_odyssey::dlg::Dlg,
    &'a dyn Fn(&fmt_odyssey::dlg::Node) -> String,
    &'a dyn Fn(&str) -> std::sync::Arc<Vec<String>>,
);

/// One node of the tree drawn: its row, clicked to select it, and below
/// it, foldable, the nodes it leads to. `names` gives the tags of the
/// level's objects that a script names (`links::script_names`).
fn draw_talk_node(
    ui: &mut egui::Ui,
    (dlg, said, names): TalkRead,
    node: &TalkNode,
    (depth, selected): (
        usize,
        Option<(
            studio_core::dialog::Side,
            usize,
            Option<studio_core::dialog::LinkAt>,
        )>,
    ),
    select: &mut Option<(
        studio_core::dialog::Side,
        usize,
        Option<studio_core::dialog::LinkAt>,
    )>,
) {
    use studio_core::dialog::Side;
    let nodes = if node.side == Side::Entry {
        &dlg.entries
    } else {
        &dlg.replies
    };
    let Some(found) = nodes.get(node.index) else {
        return;
    };
    let who = match node.side {
        Side::Entry if found.speaker.is_empty() => "Owner".to_string(),
        Side::Entry => found.speaker.clone(),
        Side::Reply => "Player".to_string(),
    };
    let mut text: String = said(found).chars().take(80).collect();
    if text.is_empty() {
        text = match node.side {
            // An empty reply is shown as Continue by the games.
            Side::Reply => "(Continue)".to_string(),
            Side::Entry => "(Empty)".to_string(),
        };
    }
    let mut label = if node.again {
        format!(
            "{who}: → {} {}",
            if node.side == Side::Entry {
                "line"
            } else {
                "reply"
            },
            node.index
        )
    } else {
        format!("{who}: {text}")
    };
    if !node.condition.is_empty() && depth > 0 {
        label.push_str(&format!("  [if {}]", node.condition));
    }
    if !node.again && !found.script.script.is_empty() {
        // The objects of the level the script acts on, where it names any.
        let named = names(&found.script.script);
        if named.is_empty() {
            label.push_str(&format!("  [runs {}]", found.script.script));
        } else {
            label.push_str(&format!(
                "  [runs {} → {}]",
                found.script.script,
                named.join(", ")
            ));
        }
    }
    let colour = if node.side == Side::Entry {
        egui::Color32::from_rgb(235, 190, 140)
    } else {
        egui::Color32::from_rgb(150, 200, 255)
    };
    let chosen = selected.is_some_and(|(side, index, via)| {
        side == node.side && index == node.index && via == node.via
    });
    let row = |ui: &mut egui::Ui, select: &mut Option<_>| {
        let text = egui::RichText::new(&label)
            .color(colour)
            .monospace()
            .size(11.5);
        if ui.selectable_label(chosen, text).clicked() {
            *select = Some((node.side, node.index, node.via));
        }
    };
    if node.children.is_empty() || node.again {
        ui.horizontal(|ui| {
            // Lined up with the rows that have a fold button.
            ui.add_space(18.0);
            row(ui, select);
        });
        return;
    }
    let id = ui.make_persistent_id(("talk node", node.side, node.index, node.via));
    egui::collapsing_header::CollapsingState::load_with_default_open(ui.ctx(), id, depth < 4)
        .show_header(ui, |ui| row(ui, select))
        .body(|ui| {
            for child in &node.children {
                draw_talk_node(ui, (dlg, said, names), child, (depth + 1, selected), select);
            }
        });
}

/// A text field's change made as one edit while it is typed in: the first
/// keystroke an edit of its own, the rest added to it, so one undo takes
/// the whole of it back.
fn typed_edit(
    state: &mut EditorState,
    ui_state: &mut UiState,
    key: &str,
    response: &egui::Response,
    edit: Option<Edit>,
) {
    //
    // The field is remembered with the count of the project's changes
    // after its edit, and the next edit joins only while that count
    // stands: nothing else was edited since. It is forgotten when the
    // field is left or its drag ends.
    //
    // Only the field's name was remembered, until the field lost the
    // keys. A number changed by a drag never has the keys, so it stayed
    // remembered, and its next drag joined whatever edit was the last by
    // then, such as an object moved in between.
    if response.changed()
        && let Some(edit) = edit
    {
        let before = state.editor.changes();
        let joins = (ui_state.dialog_typing.as_ref())
            .is_some_and(|(had, count)| had == key && *count == before);
        if joins {
            state.apply_continuing(edit);
        } else {
            state.apply(edit);
        }
        // A refused edit changed nothing, and nothing joins it.
        let now = state.editor.changes();
        ui_state.dialog_typing = (now != before).then(|| (key.to_string(), now));
    }
    if response.lost_focus() || response.drag_stopped() {
        ui_state.dialog_typing = None;
    }
}

/// The row of the conversation window's grid that sets the skill check of
/// the link `at` (`studio_core::checks`): the skill, the score it asks for,
/// and the items it costs, each picked, not written. A check is written as
/// the link's condition, so a condition written by hand is replaced.
fn skill_check_row(
    ui: &mut egui::Ui,
    state: &mut EditorState,
    name: &str,
    at: studio_core::dialog::LinkAt,
) {
    use studio_core::checks::{self, Check};
    let now = state::link_check(state, name, at);
    ui.label("Skill check");
    let mut chosen = now.clone();
    ui.horizontal(|ui| {
        let shown = (chosen.as_ref())
            .and_then(|check| checks::skill(&check.skill))
            .map_or("None", |skill| skill.title);
        egui::ComboBox::from_id_salt("talk check skill")
            .selected_text(shown)
            .show_ui(ui, |ui| {
                if ui.selectable_label(chosen.is_none(), "None").clicked() {
                    chosen = None;
                }
                for skill in checks::SKILLS {
                    let on = chosen
                        .as_ref()
                        .is_some_and(|check| check.skill == skill.key);
                    if ui.selectable_label(on, skill.title).clicked() && !on {
                        let (score, cost) = chosen
                            .as_ref()
                            .map_or((5, 1), |check| (check.score, check.cost.max(1)));
                        chosen = Some(Check {
                            skill: skill.key.to_string(),
                            score,
                            cost: if skill.item.is_some() { cost } else { 0 },
                        });
                    }
                }
            })
            .response
            .on_hover_text(
                "Only shown if the speaker meets the minimum skill rank. Computer Use, Repair, \
                 and Security can also consume items.",
            );
        if let Some(check) = chosen.as_mut() {
            ui.label("Min rank");
            ui.add(egui::DragValue::new(&mut check.score).range(0..=checks::MOST_SCORE))
                .on_hover_text("Total effective skill (ranks + ability + feats + gear + effects).");
            match checks::skill(&check.skill).and_then(|skill| skill.item) {
                Some((_, _, many)) => {
                    ui.label("Item cost");
                    ui.add(
                        egui::DragValue::new(&mut check.cost)
                            .range(0..=checks::MOST_COST)
                            .suffix(format!(" {many}")),
                    )
                    .on_hover_text(
                        "Items consumed from party inventory when selected (0 = \
                                        free).",
                    );
                }
                None => check.cost = 0,
            }
        }
    });
    ui.end_row();
    if let Some(check) = &chosen {
        ui.label("");
        ui.label(egui::RichText::new(check.described()).small());
        ui.end_row();
    }
    if chosen != now
        && let Err(why) = state::set_check(state, name, at, chosen)
    {
        state.say(why);
    }
}

/// The conversation window: the tree of the conversation open, the
/// selected line's text, speaker, scripts and links, and its tries.
pub(crate) fn conversation_window(
    ctx: &egui::Context,
    state: &mut EditorState,
    ui_state: &mut UiState,
) {
    use studio_core::dialog::{Edit as Talk, LinkAt, Side, from_talk_table, read, text_of};
    let Some(name) = ui_state.dialog_open.clone() else {
        return;
    };
    // The project's own conversation is changed here. A conversation only
    // the game has is shown as it is, to be read, and the project does not
    // change until Edit a copy copies it.
    let own = state.editor.project.conversations.contains_key(&name);
    let record = (state.setup.record_file(ResType::DLG, &name))
        .map(|file| state::by_record("conversation", file));
    // The conversation is read again only after a change of the project.
    let changes = state.editor.changes();
    let dlg = match &ui_state.dialog_read {
        Some((at, had, dlg)) if *at == changes && *had == name => dlg.clone(),
        _ => {
            let read_now = match state.editor.project.conversations.get(&name) {
                Some(gff) => Some(read(gff)),
                None => (state.setup.resolver.read(&name, ResType::DLG))
                    .and_then(|bytes| fmt_odyssey::gff::Gff::parse(&bytes).ok())
                    .map(|gff| read(&gff)),
            };
            let Some(read_now) = read_now else {
                state.say(format!("there is no conversation {name}"));
                ui_state.dialog_open = None;
                return;
            };
            let dlg = std::sync::Arc::new(read_now);
            ui_state.dialog_read = Some((changes, name.clone(), dlg.clone()));
            dlg
        }
    };
    let talk = state.setup.talk.clone();
    let line_text = |node: &fmt_odyssey::dlg::Node| {
        text_of(node, &|strref| {
            talk.as_ref()?.text(strref).map(studio_core::game_text)
        })
    };
    let (openings, lost) = talk_tree(&dlg);
    // Finding 55: invalidate cached condition checks whenever scripts recompile.
    if ui_state.talk_checks_round != state.script_round {
        ui_state.talk_checks.clear();
        ui_state.talk_checks_round = state.script_round;
    }
    // What each opening's condition checks, read once per script_round.
    for link in &dlg.starts {
        let script = &link.active.script;
        if !script.is_empty() && !ui_state.talk_checks.contains_key(script) {
            let checks = condition_checks(state, script);
            ui_state.talk_checks.insert(script.clone(), checks);
        }
    }
    let mut open = true;
    let mut asked: Vec<Edit> = Vec::new();
    let mut command: Vec<String> = Vec::new();
    let mut select: Option<(Side, usize, Option<LinkAt>)> = None;
    let title = if own {
        format!("Conversation: {name}")
    } else {
        format!("Conversation: {name} (Read-only)")
    };
    egui::Window::new(title)
        .id(egui::Id::new("conversation window"))
        // It opens over the outliner's side, so the level's view stays
        // clear. It can be moved and resized from there.
        .default_pos([8.0, 44.0])
        .default_size([520.0, 560.0])
        .resizable(true)
        .open(&mut open)
        .show(ctx, |ui| {
            if let (false, Some(record)) = (own, &record) {
                ui.label(record);
                ui.separator();
            } else if !own {
                ui.horizontal_wrapped(|ui| {
                    ui.label(
                        "Read-only base game conversation.",
                    );
                    if ui
                        .button("Edit copy")
                        .on_hover_text(
                            "Copy this conversation into this project to edit it.",
                        )
                        .clicked()
                    {
                        command.push(format!("conversation copy {name}"));
                    }
                });
                ui.separator();
            }
            // The conversation's own: its end scripts, and a try.
            ui.horizontal_wrapped(|ui| {
                for (label, now, ending) in [("On \
                                               end", &dlg.on_end, true), ("On abort", &dlg.on_abort, false)] {
                    ui.label(label);
                    let key = format!("talk-meta:{name}:{label}");
                    let mut typed = ui_state.texts.remove(&key).unwrap_or_else(|| now.clone());
                    let response = ui.add_enabled(
                        own,
                        egui::TextEdit::singleline(&mut typed)
                            .desired_width(110.0)
                            .hint_text("no script"),
                    );
                    let enter = response.has_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                    if response.lost_focus() || enter {
                        let trimmed = typed.trim().to_string();
                        if trimmed != *now {
                            let change = if ending { Talk::End(trimmed) } else { Talk::Abort(trimmed) };
                            state.apply(Edit::Conversation(name.clone(), change));
                        }
                    } else if response.has_focus() {
                        ui_state.texts.insert(key, typed);
                    }
                }
            });
            ui.horizontal_wrapped(|ui| {
                if ui.add_enabled(own, egui::Button::new("Add opening \
                                                          line")).on_hover_text("Add a top-level NPC entry. The first opening whose condition passes is spoken.").clicked() {
                    select = Some((Side::Entry, dlg.entries.len(), Some(LinkAt::Start(dlg.starts.len()))));
                    asked.push(Edit::Conversation(name.clone(), Talk::Add { under: None }));
                    ui_state.dialog_focus = true;
                }
                ui.separator();
                if ui_state.dialog_try.0.is_empty()
                    && let Some(Target::Object(kind, index)) = state.editor.selected
                    && let Some(entry) = state.editor.entry(kind, index)
                {
                    ui_state.dialog_try.0 = state.tag_of(&entry);
                }
                ui.label("Test on");
                crate::choose::field(ui, "talk try", &mut ui_state.dialog_try.0, ("Object tag", 110.0), || crate::choose::tags(state));
                ui.label("Replies");
                ui.add(egui::TextEdit::singleline(&mut ui_state.dialog_try.1).desired_width(60.0).hint_text("1,2"));
                let trying = state.script_try.is_some();
                let tag = ui_state.dialog_try.0.trim().to_string();
                if ui
                    .add_enabled(!trying && !tag.is_empty() && !tag.contains(' '), egui::Button::new("Test"))
                    .on_hover_text(
                        "Save and run this conversation headless on the target object. Replies are picked by \
                         number (1 = first); the first reply is used when the list runs out.",
                    )
                    .clicked()
                {
                    let picks: Vec<&str> = ui_state.dialog_try.1.split([',', ' ']).filter(|p| !p.is_empty()).collect();
                    command.push(format!("conversation try {name} {tag} {}", picks.join(" ")));
                }
                if trying {
                    ui.spinner();
                }
            });
            // The last try of this conversation.
            if let Some(tried) = state.tried.as_ref().filter(|tried| tried.script == name) {
                ui.separator();
                egui::CollapsingHeader::new(format!("Last test \
                                                     ({})", tried.on.as_deref().unwrap_or("?")))
                    .default_open(true)
                    .show(ui, |ui| {
                        egui::ScrollArea::vertical().id_salt("conversation try").max_height(160.0).show(ui, |ui| {
                            for line in &tried.lines {
                                ui.label(egui::RichText::new(line).monospace().size(11.0));
                            }
                        });
                    });
            }
            ui.separator();
            // The tree on the left, in a panel whose edge can be dragged,
            // and the selected line on the right. Each scrolls on its own,
            // so a long row of the tree never runs under the line's fields.
            let wide = ui.available_width();
            egui::Panel::left("conversation tree panel")
                .resizable(true)
                .default_size(wide * 0.55)
                .size_range(160.0..=(wide - 240.0).max(160.0))
                .show(ui, |ui| {
                // The tree: an opening at a time, in the order the game
                // tries them.
                egui::ScrollArea::both().id_salt("conversation tree").auto_shrink(false).show(ui, |ui| {
                    if openings.is_empty() && lost.is_empty() {
                        ui.label("No lines yet. Click Add opening line to start.");
                    }
                    if openings.len() > 1 {
                        ui.label(
                            egui::RichText::new(
                                "Evaluated top to bottom; the first passing opening starts the \
                                 conversation. Reorder with Up/Down.",
                            )
                            .small(),
                        );
                    }
                    let selected = ui_state.dialog_selected;
                    for (n, opening) in openings.iter().enumerate() {
                        let first: String = dlg
                            .entries
                            .get(opening.index)
                            .map(|node| line_text(node).chars().take(48).collect())
                            .unwrap_or_else(String::new);
                        let when = if opening.condition.is_empty() {
                            "always".to_string()
                        } else {
                            let checks = ui_state.talk_checks.get(&opening.condition).cloned().unwrap_or_else(String::new);
                            format!("if {} ({checks})", opening.condition)
                        };
                        let holds_selection = selected.is_some_and(|(_, _, via)| match (via, opening.via) {
                            (Some(studio_core::dialog::LinkAt::Start(a)), Some(studio_core::dialog::LinkAt::Start(b))) => a == b,
                            _ => false,
                        });
                        let id = ui.make_persistent_id(("talk opening", n));
                        egui::collapsing_header::CollapsingState::load_with_default_open(ui.ctx(), id, openings.len() <= 2 || holds_selection)
                            .show_header(ui, |ui| {
                                ui.label(egui::RichText::new(format!("Opening {}, {when}", n + 1)).strong());
                                let quoted: String = first.chars().take(40).collect();
                                ui.label(egui::RichText::new(format!("\"{quoted}\"")).weak());
                            })
                            .body(|ui| {
                                ui.label(egui::RichText::new(format!("\"{first}\"")).small().weak());
                                draw_talk_node(ui, (&dlg, &line_text, &|script| crate::links::script_names(state, script)), opening, (0, selected), &mut select);
                            });
                    }
                    if !lost.is_empty() {
                        egui::CollapsingHeader::new(format!("Unreachable nodes ({})", lost.len()))
                            .id_salt("talk lost")
                            .show(ui, |ui| {
                                for node in &lost {
                                    draw_talk_node(ui, (&dlg, &line_text, &|script| crate::links::script_names(state, script)), node, (1, selected), &mut select);
                                }
                            });
                    }
                });
            });
            egui::CentralPanel::default().show(ui, |ui| {
                // The selected node.
                egui::ScrollArea::vertical().id_salt("conversation line").auto_shrink(false).show(ui, |ui| {
                let Some((side, index, via)) = ui_state.dialog_selected else {
                    ui.label("Select a node in the tree to edit it.");
                    return;
                };
                let nodes = if side == Side::Entry { &dlg.entries } else { &dlg.replies };
                let Some(node) = nodes.get(index) else {
                    return;
                };
                // The links the selected line's link is among. The link is
                // known by its place there. Once the link of that place
                // leads to another line (an undo took a move back), the
                // line is selected with no link, and is clicked in the
                // tree again for its link's fields.
                let among = |at: LinkAt| -> &[fmt_odyssey::dlg::Link] {
                    match at {
                        LinkAt::Start(_) => &dlg.starts[..],
                        LinkAt::From(from, parent, _) => (if from == Side::Entry { &dlg.entries } else { &dlg.replies })
                            .get(parent)
                            .map_or(&[][..], |parent| &parent.links[..]),
                    }
                };
                // Finding 55: use `is_none_or` so an out-of-bounds link index is
                // also caught and cleared instead of treated as valid.
                let astray = via.is_some_and(|at| {
                    among(at)
                        .get(at.place())
                        .is_none_or(|link| link.index as usize != index)
                });
                let via = via.filter(|_| !astray);
                if astray {
                    select = Some((side, index, None));
                }
                let what = if side == Side::Entry { "Line" } else { "Reply" };
                ui.label(egui::RichText::new(format!("{what} {index}")).strong());
                ui.label(
                    egui::RichText::new(if side == Side::Entry {
                        "Spoken by the object (or Speaker tag)."
                    } else {
                        "Player dialogue choice."
                    })
                    .small(),
                );
                if from_talk_table(node) {
                    ui.label(egui::RichText::new(format!("Talk table string \
                                                          #{}:", node.text.strref)).small());
                    ui.label(line_text(node));
                    if ui.add_enabled(own, egui::Button::new("Override \
                                                              text")).on_hover_text("Detach from the talk table and edit custom text directly in this conversation.").clicked() {
                        asked.push(Edit::Conversation(name.clone(), Talk::Text(side, index, line_text(node))));
                    }
                } else {
                    // While the line is typed, a key adds the next line under
                    // it, or another beside it, and moves the typing there.
                    // Named by its conversation too, so its undo steps
                    // are not those of the line at the same place in the
                    // conversation shown before (`script_text`).
                    let text_id = egui::Id::new(("talk line text", &name, side, index));
                    let mut go_on = None;
                    if ui.memory(|memory| memory.has_focus(text_id)) {
                        for (action, beside) in [(crate::keys::Action::TalkBeside, true), (crate::keys::Action::TalkNext, false)] {
                            if go_on.is_none() && state.keys.map.of(action).iter().any(|chord| chord.take_from(ui.ctx())) {
                                go_on = Some(beside);
                            }
                        }
                    }
                    let mut text = line_text(node);
                    let response = ui.add(egui::TextEdit::multiline(&mut text).interactive(own).id(text_id).desired_rows(3).desired_width(f32::INFINITY).hint_text("Dialogue text…"));
                    if std::mem::take(&mut ui_state.dialog_focus) {
                        response.request_focus();
                    }
                    typed_edit(state, ui_state, &format!("{name} text {side:?} {index}"), &response, Some(Edit::Conversation(name.clone(), Talk::Text(side, index, text))));
                    let (next, beside) = (state.keys.map.shown(crate::keys::Action::TalkNext), state.keys.map.shown(crate::keys::Action::TalkBeside));
                    if !next.is_empty() || !beside.is_empty() {
                        let next_says = if next.is_empty() { String::new() } else { format!("{next}: add child   ") };
                        let beside_says = if beside.is_empty() || via.is_none() { String::new() } else { format!("{beside}: add sibling") };
                        ui.label(egui::RichText::new(format!("{next_says}{beside_says}").trim_end()).small().weak());
                    }
                    match go_on {
                        // The next line, under this one.
                        Some(false) => {
                            let others = if side == Side::Entry { dlg.replies.len() } else { dlg.entries.len() };
                            select = Some((side.other(), others, Some(LinkAt::From(side, index, node.links.len()))));
                            asked.push(Edit::Conversation(name.clone(), Talk::Add { under: Some((side, index)) }));
                            ui_state.dialog_focus = true;
                        }
                        // Another line beside this one: another opening, or
                        // another line under the same one.
                        Some(true) => match via {
                            Some(LinkAt::Start(_)) => {
                                select = Some((Side::Entry, dlg.entries.len(), Some(LinkAt::Start(dlg.starts.len()))));
                                asked.push(Edit::Conversation(name.clone(), Talk::Add { under: None }));
                                ui_state.dialog_focus = true;
                            }
                            Some(LinkAt::From(from, parent, _)) => {
                                let siblings = (if from == Side::Entry { &dlg.entries } else { &dlg.replies }).get(parent).map_or(0, |parent| parent.links.len());
                                let count = if side == Side::Entry { dlg.entries.len() } else { dlg.replies.len() };
                                select = Some((side, count, Some(LinkAt::From(from, parent, siblings))));
                                asked.push(Edit::Conversation(name.clone(), Talk::Add { under: Some((from, parent)) }));
                                ui_state.dialog_focus = true;
                            }
                            None => {}
                        },
                        None => {}
                    }
                }
                // A conversation of the game is read, not changed: its
                // fields below are shown but cannot be changed.
                if !own {
                    ui.disable();
                }
                egui::Grid::new("talk node").num_columns(2).show(ui, |ui| {
                    if side == Side::Entry {
                        for (label, now, hint) in [("Speaker", &node.speaker, "Owner"), ("Listener", &node.listener, "Player")] {
                            ui.label(label);
                            let key = format!("talk-node:{name}:{label}:{index}");
                            let mut typed = ui_state.texts.remove(&key).unwrap_or_else(|| now.clone());
                            let field = crate::choose::field(ui, ("talk", label), &mut typed, (hint, 150.0), || crate::choose::tags(state));
                            let enter = field.response.has_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                            if field.picked.is_some() || field.response.lost_focus() || enter {
                                let trimmed = typed.trim().to_string();
                                if trimmed != *now {
                                    let change = if label == "Speaker" { Talk::Speaker(side, index, trimmed) } else { Talk::Listener(side, index, trimmed) };
                                    state.apply(Edit::Conversation(name.clone(), change));
                                }
                            } else if field.response.has_focus() {
                                ui_state.texts.insert(key, typed);
                            }
                            ui.end_row();
                        }
                    }
                    ui.label("Action script");
                    // A line that spends a skill check's cost runs a script
                    // that spends it, then runs the line's own script: the
                    // field shows and changes the line's own script.
                    let paid = state::payment_of(state, &node.script.script);
                    ui.horizontal(|ui| {
                        let own_script = paid.as_ref().map_or_else(|| node.script.script.clone(), |(_, _, then)| then.clone());
                        let key = format!("talk-script:{name}:{side:?}:{index}");
                        let mut typed = ui_state.texts.remove(&key).unwrap_or_else(|| own_script.clone());
                        let field = crate::choose::field(ui, "talk script", &mut typed, ("no script", 120.0), || crate::choose::scripts(state));
                        let enter = field.response.has_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                        if field.picked.is_some() || field.response.lost_focus() || enter {
                            let trimmed = typed.trim().to_string();
                            if trimmed != own_script {
                                if paid.is_some() {
                                    if let Err(why) = state::set_payment_then(state, &node.script.script, &trimmed) {
                                        state.say(why);
                                    }
                                } else {
                                    state.apply(Edit::Conversation(name.clone(), Talk::Script(side, index, trimmed)));
                                }
                            }
                        } else if field.response.has_focus() {
                            ui_state.texts.insert(key, typed);
                        }
                        if !own_script.is_empty() && ui.small_button("Edit").on_hover_text("Open script in editor (copies base script or creates a new one if needed).").clicked() {
                            command.push(format!("script edit {own_script}"));
                        }
                    });
                    ui.end_row();
                    if let Some((skill, cost, _)) = &paid {
                        let items = studio_core::checks::skill(skill).and_then(|skill| skill.item).map_or("items", |(_, one, many)| if *cost == 1 { one } else { many });
                        ui.label("");
                        ui.label(egui::RichText::new(format!("Consumes {cost} {items} before \
                                                              running.")).small());
                        ui.end_row();
                    }
                    if let Some(at) = via
                        && let Some(link) = among(at).get(at.place())
                    {
                        ui.label("Condition");
                        ui.horizontal(|ui| {
                            let key = format!("talk-cond:{name}:{at:?}");
                            let mut typed = ui_state.texts.remove(&key).unwrap_or_else(|| link.active.script.clone());
                            let field = crate::choose::field(ui, "talk condition", &mut typed, ("always", 120.0), || crate::choose::scripts(state));
                            let enter = field.response.has_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                            if field.picked.is_some() || field.response.lost_focus() || enter {
                                let trimmed = typed.trim().to_string();
                                if trimmed != link.active.script {
                                    state.apply(Edit::Conversation(name.clone(), Talk::Condition(at, trimmed)));
                                }
                            } else if field.response.has_focus() {
                                ui_state.texts.insert(key, typed);
                            }
                            let script = link.active.script.clone();
                            if !script.is_empty() && ui.small_button("Edit").on_hover_text("Open condition script (creates a new StartingConditional if needed).").clicked() {
                                let known = state.project_scripts.contains(&script) || state.drafts.contains_key(&script) || state.setup.resolver.find(&script, ResType::NSS).is_some() || state.setup.resolver.find(&script, ResType::NCS).is_some();
                                command.push(if known { format!("script edit {script}") } else { format!("script new {script} conditional") });
                            }
                        });
                        ui.end_row();
                        skill_check_row(ui, state, &name, at);
                    }
                    ui.label("Journal");
                    ui.horizontal(|ui| {
                        let key = format!("talk-quest:{name}:{side:?}:{index}");
                        let mut quest = ui_state.texts.remove(&key).unwrap_or_else(|| node.quest.clone());
                        let mut entry = node.quest_entry;
                        let a = crate::choose::field(ui, "talk quest", &mut quest, ("quest tag", 100.0), || crate::choose::quests(state));
                        let b = ui.add(egui::DragValue::new(&mut entry).range(0..=1000));
                        let enter = a.response.has_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                        if a.picked.is_some() || a.response.lost_focus() || enter {
                            let trimmed = quest.trim().to_string();
                            if trimmed != node.quest {
                                state.apply(Edit::Conversation(name.clone(), Talk::Quest(side, index, trimmed, entry)));
                            }
                        } else if a.response.has_focus() {
                            ui_state.texts.insert(key, quest.clone());
                        }
                        let entry_change = Some(Edit::Conversation(name.clone(), Talk::Quest(side, index, node.quest.clone(), entry)));
                        typed_edit(state, ui_state, &format!("{name} quest entry {side:?} {index}"), &b, entry_change);
                    });
                    ui.end_row();
                });
                ui.separator();
                ui.horizontal_wrapped(|ui| {
                    let under = if side == Side::Entry { "Add reply" } else { "Add line" };
                    if ui.button(under).clicked() {
                        let others = if side == Side::Entry { dlg.replies.len() } else { dlg.entries.len() };
                        select = Some((side.other(), others, Some(LinkAt::From(side, index, node.links.len()))));
                        asked.push(Edit::Conversation(name.clone(), Talk::Add { under: Some((side, index)) }));
                        ui_state.dialog_focus = true;
                    }
                    let others = if side == Side::Entry { &dlg.replies } else { &dlg.entries };
                    egui::ComboBox::from_id_salt("talk link to")
                        .selected_text("Link to…")
                        .height(300.0)
                        .show_ui(ui, |ui| {
                            for (to, other) in others.iter().enumerate() {
                                let said: String = line_text(other).chars().take(50).collect();
                                if ui.selectable_label(false, format!("{to}: {said}")).clicked() {
                                    asked.push(Edit::Conversation(name.clone(), Talk::LinkTo { from: Some((side, index)), to }));
                                }
                            }
                        });
                    if let Some(at) = via {
                        // The line stays selected by its link's new place.
                        // Left at the old place, the selection named the
                        // neighbour's link: a second Up moved the
                        // neighbour back, and a condition typed next was
                        // the neighbour's. The first link has no Up and
                        // the last no Down.
                        let count = among(at).len();
                        for (label, by) in [("Up", -1), ("Down", 1)] {
                            let to = at.shifted(by, count);
                            let button = ui.add_enabled(to.is_some(), egui::Button::new(label).small());
                            let button = if by < 0 { button.on_hover_text("Move earlier in evaluation/display order.") } else { button };
                            if button.clicked() {
                                asked.push(Edit::Conversation(name.clone(), Talk::Shift(at, by)));
                                select = Some((side, index, to));
                            }
                        }
                        if ui.small_button("Unlink").on_hover_text("Remove this branch link \
                                                                    without deleting the target \
                                                                    node.").clicked() {
                            asked.push(Edit::Conversation(name.clone(), Talk::Unlink(at)));
                            select = Some((side, index, None));
                        }
                    }
                    if ui.small_button("Delete").on_hover_text("Delete this node and all links to \
                                                                it.").clicked() {
                        asked.push(Edit::Conversation(name.clone(), Talk::Delete(side, index)));
                        select = None;
                        ui_state.dialog_selected = None;
                    }
                });
                });
            });
        });
    if !open {
        ui_state.dialog_open = None;
    }
    if let Some(selected) = select {
        ui_state.dialog_selected = Some(selected);
    }
    // Nothing changes a conversation of the game: Edit a copy comes first.
    if !own {
        asked.clear();
    }
    for edit in asked {
        state.apply(edit);
    }
    state.pending_commands.extend(command);
}
