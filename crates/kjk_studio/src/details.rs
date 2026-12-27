//! Inspector / details panel for selected objects, props, panels, boxes,
//! templates, behaviour, area settings, and logic blocks.

#![allow(clippy::too_many_arguments)]
use bevy::prelude::*;
use bevy_egui::egui;
use console::CameraRequest;
use fmt_odyssey::ResType;
use kjk_game::scene::FlyCamera;
use studio_core::editor::EDITABLE;
use studio_core::{BoxRole, Change, Edit, Kind, Prop, Target};

use crate::state::{self, EditorState};
use crate::ui::{UiState, messages, role_label};

/// Where a dropped or placed asset goes: the level under `point` of the
/// window, else a few metres ahead of the camera.
pub(crate) fn place_at(
    state: &mut EditorState,
    cameras: &Query<(&Camera, &GlobalTransform), With<FlyCamera>>,
    point: Option<Vec2>,
) -> [f32; 3] {
    let ray = point.and_then(|point| state::ray_at(cameras, point));
    match ray.and_then(|ray| state::ground(state, ray)) {
        Some(at) => at,
        None => state::place_point(state, cameras),
    }
}

/// The rows of a prop's own fields in the details grid: whether it is
/// solid, and a panel's texture, size, tile and offset. Returns whether a
/// field is being dragged and whether one was let go.
/// The details of a prop: whether it is solid.
pub(crate) fn prop_fields(ui: &mut egui::Ui, edits: &mut Vec<Edit>, at: usize, prop: &Prop) {
    ui.label("Solid");
    let mut solid = prop.solid;
    if ui
        .checkbox(&mut solid, "")
        .on_hover_text("Characters and shots are stopped by this prop.")
        .changed()
    {
        edits.push(Edit::SetProp(
            at,
            Prop {
                solid,
                ..prop.clone()
            },
        ));
    }
    ui.end_row();
}

/// The details of a panel: solid, texture, size, tile size, and UV offset.
pub(crate) fn panel_fields(
    ui: &mut egui::Ui,
    state: &mut EditorState,
    ui_state: &mut UiState,
    edits: &mut Vec<Edit>,
    at: usize,
    panel: &studio_core::Panel,
) -> (bool, bool) {
    let (mut dragging, mut released) = (false, false);
    let mut changed = false;
    let mut solid = panel.solid;
    ui.label("Solid");
    if ui
        .checkbox(&mut solid, "")
        .on_hover_text("Characters and shots are stopped by this panel.")
        .changed()
    {
        changed = true;
    }
    ui.end_row();
    let (mut size, mut tile, mut offset) = (panel.size, panel.tile, panel.offset);
    ui.label("Texture");
    ui.horizontal(|ui| {
        let typed = ui_state
            .typed
            .entry(format!("panel texture {}", panel.name))
            .or_insert_with(|| panel.texture.clone());
        let field = ui
            .add(egui::TextEdit::singleline(typed).desired_width(120.0))
            .on_hover_text("Name of a game texture.");
        if field.lost_focus() {
            if *typed != panel.texture && !typed.trim().is_empty() {
                ui_state
                    .typed_texts
                    .push((state::TypedText::PanelTexture(at), typed.trim().to_string()));
            }
        } else if !field.has_focus() {
            *typed = panel.texture.clone();
        }
        if ui
            .button("Match surface")
            .on_hover_text(
                "Use the texture and tile size of the nearest wall, floor, or ceiling within 3 m.",
            )
            .clicked()
        {
            state.pending_commands.push("panel match".into());
        }
    });
    ui.end_row();
    ui.label("Size");
    ui.horizontal(|ui| {
        for (axis, label) in ["X", "Y", "Z"].iter().enumerate() {
            let response = ui.add(
                egui::DragValue::new(&mut size[axis])
                    .prefix(format!("{label} "))
                    .range(studio_core::area::SMALLEST_SIDE..=100.0)
                    .speed(0.01)
                    .suffix(" m"),
            );
            changed |= response.changed();
            dragging |= response.dragged();
            released |= response.drag_stopped() || response.lost_focus();
        }
    });
    ui.end_row();
    ui.label("Tile size");
    let response = ui
        .add(
            egui::DragValue::new(&mut tile)
                .range(studio_core::area::TILES.0..=studio_core::area::TILES.1)
                .speed(0.01)
                .suffix(" m"),
        )
        .on_hover_text("Distance after which the texture repeats.");
    changed |= response.changed();
    dragging |= response.dragged();
    released |= response.drag_stopped() || response.lost_focus();
    ui.end_row();
    ui.label("Offset");
    ui.horizontal(|ui| {
        for (axis, label) in ["U", "V"].iter().enumerate() {
            let response = ui
                .add(
                    egui::DragValue::new(&mut offset[axis])
                        .prefix(format!("{label} "))
                        .speed(0.01),
                )
                .on_hover_text("Shifts the texture, in tiles.");
            changed |= response.changed();
            dragging |= response.dragged();
            released |= response.drag_stopped() || response.lost_focus();
        }
    });
    ui.end_row();
    if changed {
        edits.push(Edit::SetPanel(
            at,
            studio_core::Panel {
                solid,
                size,
                tile,
                offset,
                ..panel.clone()
            },
        ));
    }
    (dragging, released)
}

pub(crate) fn details(
    root: &mut egui::Ui,
    state: &mut EditorState,
    ui_state: &mut UiState,
    camera_request: &mut CameraRequest,
    cameras: &Query<(&Camera, &GlobalTransform), With<FlyCamera>>,
) {
    let ctx = root.ctx().clone();
    let ctx = &ctx;
    egui::Panel::right("details")
        .resizable(true)
        .default_size(320.0)
        .show(root, |ui| {
            if ui_state.viewing.is_some() && ui_state.viewer_window {
                // A window of its own over the view, for writing a script.
                let mut open = true;
                egui::Window::new("Script")
                    .default_size([760.0, 640.0])
                    .resizable(true)
                    .open(&mut open)
                    .show(ctx, |ui| {
                        crate::scripts_ws::script_viewer(ui, state, ui_state)
                    });
                if !open {
                    ui_state.viewing = None;
                }
            } else if ui_state.viewing.is_some() {
                egui::Panel::bottom("script viewer")
                    .resizable(true)
                    .default_size(320.0)
                    .show(ui, |ui| {
                        crate::scripts_ws::script_viewer(ui, state, ui_state)
                    });
            }
            // The details scroll above the viewer, which keeps its own part.
            egui::ScrollArea::vertical()
                .auto_shrink(false)
                .show(ui, |ui| {
                    ui.heading("Details");
                    if state.show_echo {
                        crate::viewport::echo_legend(ui, state);
                    }
                    if crate::hearing::carry_wanted(state).is_some() {
                        crate::viewport::carry_legend(ui, state);
                    }
                    crate::hearing::panel(ui, state);
                    let Some(target) = state.editor.selected else {
                        ui.label("Nothing selected. Click an object in the viewport or Outliner.");
                        area_settings(ui, state, ui_state);
                        ways_in(ui, state, ui_state);
                        crate::nav_links::nav_links(ui, state, ui_state);
                        messages(ui, state);
                        return;
                    };
                    let together = state.editor.selection().len();
                    if together > 1 {
                        ui.label(
                            egui::RichText::new(format!(
                                "{together} objects selected. Transform, Duplicate, Delete, Drop \
                                 to floor, and Copy apply to all. Showing details for the primary \
                                 selection."
                            ))
                            .small(),
                        );
                        // How far the selection reaches, and how far apart
                        // two things are.
                        let places: Vec<Vec3> = (state.editor.selection().into_iter())
                            .filter_map(|each| state.editor.placement(each))
                            .map(|(at, _)| Vec3::from_array(at))
                            .collect();
                        if let Some((low, high)) = kjk_game::scene::span(places.iter().copied()) {
                            let size = high - low;
                            ui.label(
                                egui::RichText::new(format!(
                                    "Selection bounds: {:.2} × {:.2} × {:.2} m (X × Y × Z)",
                                    size.x, size.y, size.z
                                ))
                                .small(),
                            );
                        }
                        if let [a, b] = places.as_slice() {
                            ui.label(
                                egui::RichText::new(format!(
                                    "Distance between selected: {:.2} m",
                                    a.distance(*b)
                                ))
                                .small(),
                            );
                        }
                    }
                    let facts = state::describe(state, target);
                    let text = |key: &str| facts[key].as_str().map(str::to_string);
                    // A prop is shown by what it is.
                    let kind = match facts["source"].as_str() {
                        Some("jedi-academy") => Some("Jedi Academy prop".to_string()),
                        Some("kotor") => Some("KOTOR prop".to_string()),
                        Some("panel") => Some("Panel".to_string()),
                        _ => text("kind"),
                    };
                    egui::Grid::new("facts").num_columns(2).show(ui, |ui| {
                        for (label, value) in [
                            ("Kind", kind),
                            ("Template", text("template")),
                            ("Tag", text("tag")),
                            ("Name", text("name")),
                            ("Model", text("model")),
                        ] {
                            if let Some(value) = value {
                                ui.label(label);
                                ui.label(value);
                                ui.end_row();
                            }
                        }
                    });
                    let editable = match target {
                        Target::Object(kind, _) => EDITABLE.contains(&kind),
                        _ => true,
                    };
                    if !editable {
                        ui.label("Read-only object.");
                    }
                    ui.separator();
                    if target == Target::Sun {
                        crate::lighting::sun_details(ui, state, ui_state);
                        messages(ui, state);
                        return;
                    }
                    let Some((mut position, mut facing)) = state.editor.placement(target) else {
                        return;
                    };
                    let mut edits: Vec<Edit> = Vec::new();
                    let mut dragging = false;
                    let mut released = false;
                    ui.add_enabled_ui(editable, |ui| {
                        egui::Grid::new("placement").num_columns(2).show(ui, |ui| {
                            ui.label("Position");
                            ui.horizontal(|ui| {
                                let mut moved = false;
                                for (axis, label) in ["X", "Y", "Z"].iter().enumerate() {
                                    let response = ui.add(
                                        egui::DragValue::new(&mut position[axis])
                                            .prefix(format!("{label} "))
                                            .speed(0.01)
                                            .max_decimals(3),
                                    );
                                    moved |= response.changed();
                                    dragging |= response.dragged();
                                    released |= response.drag_stopped() || response.lost_focus();
                                }
                                if moved {
                                    edits.push(Edit::Move(target, position));
                                }
                            });
                            ui.end_row();
                            // A trigger's or an encounter's outline does not
                            // turn.
                            if !matches!(target, Target::Object(Kind::Trigger | Kind::Encounter, _))
                            {
                                ui.label("Facing");
                                let response = ui.add(
                                    egui::DragValue::new(&mut facing)
                                        .speed(0.5)
                                        .suffix("°")
                                        .max_decimals(1),
                                );
                                if response.changed() {
                                    edits.push(Edit::Turn(target, facing));
                                }
                                dragging |= response.dragged();
                                released |= response.drag_stopped() || response.lost_focus();
                            }
                            ui.end_row();
                            match target {
                                Target::Prop(at) => {
                                    if let Some(prop) =
                                        state.editor.project.area_file.props.get(at).cloned()
                                    {
                                        let mut scale = prop.scale;
                                        ui.label("Scale");
                                        let response = ui.add(
                                            egui::DragValue::new(&mut scale)
                                                .range(
                                                    studio_core::area::SCALES.0
                                                        ..=studio_core::area::SCALES.1,
                                                )
                                                .speed(0.01),
                                        );
                                        if response.changed() {
                                            edits.push(Edit::Scale(at, scale));
                                        }
                                        dragging |= response.dragged();
                                        released |=
                                            response.drag_stopped() || response.lost_focus();
                                        ui.end_row();
                                        prop_fields(ui, &mut edits, at, &prop);
                                    }
                                }
                                Target::Panel(at) => {
                                    if let Some(panel) =
                                        state.editor.project.area_file.panels.get(at).cloned()
                                    {
                                        let (held, let_go) = panel_fields(
                                            ui, state, ui_state, &mut edits, at, &panel,
                                        );
                                        dragging |= held;
                                        released |= let_go;
                                    }
                                }
                                Target::Box(at) => {
                                    if let Some(shape) =
                                        state.editor.project.area_file.boxes.get(at).cloned()
                                    {
                                        let mut size = shape.size;
                                        ui.label("Size");
                                        ui.horizontal(|ui| {
                                            let mut sized = false;
                                            for (axis, label) in ["X", "Y", "Z"].iter().enumerate()
                                            {
                                                let response = ui.add(
                                                    egui::DragValue::new(&mut size[axis])
                                                        .prefix(format!("{label} "))
                                                        .range(
                                                            studio_core::area::SMALLEST_SIDE
                                                                ..=100.0,
                                                        )
                                                        .speed(0.01)
                                                        .suffix(" m"),
                                                );
                                                sized |= response.changed();
                                                dragging |= response.dragged();
                                                released |= response.drag_stopped()
                                                    || response.lost_focus();
                                            }
                                            if sized {
                                                edits.push(Edit::Resize(at, size));
                                            }
                                        });
                                        ui.end_row();
                                        ui.label("Role");
                                        let mut role = shape.role;
                                        egui::ComboBox::from_id_salt("box role")
                                            .selected_text(role_label(role))
                                            .show_ui(ui, |ui| {
                                                for each in BoxRole::ALL {
                                                    ui.selectable_value(
                                                        &mut role,
                                                        each,
                                                        role_label(each),
                                                    );
                                                }
                                            });
                                        if role != shape.role {
                                            state.apply(Edit::Role(at, role));
                                        }
                                        ui.end_row();
                                    }
                                }
                                Target::Light(at) => {
                                    if let Some(light) =
                                        state.editor.project.area_file.lights.get(at).cloned()
                                    {
                                        crate::lighting::light_rows(ui, &light, &mut |changed| {
                                            edits.push(Edit::SetLight(at, changed))
                                        });
                                    }
                                }
                                Target::Fitted(at) => {
                                    if let Some((light, source)) =
                                        state.editor.seen_lights.get(at).cloned()
                                    {
                                        ui.label("Source");
                                        ui.label(source);
                                        ui.end_row();
                                        ui.label("Color");
                                        ui.label(format!(
                                            "{:.2} {:.2} {:.2}",
                                            light.colour[0], light.colour[1], light.colour[2]
                                        ));
                                        ui.end_row();
                                        ui.label("Radius");
                                        ui.label(format!("{:.1} m", light.radius));
                                        ui.end_row();
                                        if light.cone > 0.0 {
                                            ui.label("Cone");
                                            ui.label(format!("{:.2}", light.cone));
                                            ui.end_row();
                                        }
                                        if light.half > 0.0 {
                                            ui.label("Half-length");
                                            ui.label(format!("{:.1} m", light.half));
                                            ui.end_row();
                                        }
                                    }
                                }
                                Target::Lamp(at) => {
                                    if let Some(lamp) =
                                        state.editor.project.area_file.lamps.get(at).cloned()
                                    {
                                        crate::lighting::lamp_rows(ui, &lamp, &mut |changed| {
                                            edits.push(Edit::SetLamp(at, changed))
                                        });
                                    }
                                }
                                Target::Effect(at) => {
                                    if let Some(effect) =
                                        state.editor.project.area_file.effects.get(at).cloned()
                                    {
                                        let response = crate::lighting::effect_rows(
                                            ui,
                                            &effect,
                                            &mut |changed| edits.push(Edit::SetEffect(at, changed)),
                                        );
                                        dragging |= response.0;
                                        released |= response.1;
                                    }
                                }
                                Target::Object(..)
                                | Target::Room(_)
                                | Target::Entry
                                | Target::Sun => {}
                            }
                        });
                    });
                    // A light's, a lamp's or an effect's field changed
                    // outside a drag, such as its reason typed a letter
                    // at a time, is a run of edits (`apply_run`). Each
                    // letter was an undo step.
                    let typed = !dragging && !ui_state.dragging && !ctx.egui_is_using_pointer();
                    for edit in edits {
                        let set = matches!(
                            edit,
                            Edit::SetLight(..)
                                | Edit::SetLamp(..)
                                | Edit::SetEffect(..)
                                | Edit::SetProp(..)
                        );
                        if typed && set {
                            state.apply_run(&format!("details {target:?}"), edit);
                        } else {
                            crate::gizmos::drag_edit(state, ui_state, edit);
                        }
                    }
                    if released
                        || (!dragging
                            && !ui_state.gizmo.is_focused()
                            && !ctx.egui_is_using_pointer())
                    {
                        ui_state.dragging = false;
                    }
                    if let Target::Object(kind, index) = target {
                        behaviour(ui, state, ui_state, (kind, index));
                    }
                    if let Target::Fitted(_) = target {
                        crate::lighting::kind_section(ui, state);
                    }
                    ui.separator();
                    ui.horizontal_wrapped(|ui| {
                        ui.add_enabled_ui(editable, |ui| {
                            let dup_key = state.keys.map.shown(crate::keys::Action::Duplicate);
                            if ui.button("Duplicate").on_hover_text(dup_key).clicked() {
                                state.pending_commands.push("duplicate".into());
                            }
                            let del_key = state.keys.map.shown(crate::keys::Action::Delete);
                            if ui.button("Delete").on_hover_text(del_key).clicked() {
                                state.pending_commands.push("delete".into());
                            }
                            let drop_key = state.keys.map.shown(crate::keys::Action::DropToFloor);
                            if ui
                                .button("Drop to floor")
                                .on_hover_text(format!(
                                    "Snap selection down onto the walkable floor ({drop_key})"
                                ))
                                .clicked()
                            {
                                state.pending_commands.push("drop".into());
                            }
                            if matches!(target, Target::Object(Kind::Door, _))
                                && ui
                                    .button("Snap to doorway")
                                    .on_hover_text(
                                        "Align door position and facing to the nearest layout \
                                         doorway.",
                                    )
                                    .clicked()
                            {
                                state.pending_commands.push("snap door".into());
                            }
                        });
                        if let Target::Room(_) = target
                            && ui
                                .button("Snap to seam")
                                .on_hover_text(
                                    "Snap this room's floor edge to the nearest adjacent room \
                                     edge.",
                                )
                                .clicked()
                        {
                            state.pending_commands.push("seam".into());
                        }
                        if let Target::Fitted(_) = target
                            && ui
                                .button("Duplicate as placed light")
                                .on_hover_text(
                                    "Create an editable placed light copy saved with \
                                                this level.",
                                )
                                .clicked()
                        {
                            state.pending_commands.push("light copy".into());
                        }
                        let frame_key = state.keys.map.say(crate::keys::Action::Frame);
                        if ui
                            .button("Frame")
                            .on_hover_text(if frame_key.is_empty() {
                                "Frame selection".to_string()
                            } else {
                                format!("Frame selection ({frame_key})")
                            })
                            .clicked()
                        {
                            crate::ui::frame_selection(state, camera_request, cameras);
                        }
                    });
                    messages(ui, state);
                });
        });
}

/// The field of the item to add, in `UiState::typed`.
const ITEM_FIELD: &str = "item to add";

/// The tag's field, in `UiState::typed`.
const TAG_FIELD: &str = "tag";

/// What the selected placeable or creature does: its template, its event
/// scripts, and a placeable's use and items. A change gives the object a
/// template of its own (`studio_core::template`).
pub(crate) fn behaviour(
    ui: &mut egui::Ui,
    state: &mut EditorState,
    ui_state: &mut UiState,
    (kind, index): (Kind, usize),
) {
    use studio_core::template;
    let target = Target::Object(kind, index);
    let Some(entry) = state.editor.entry(kind, index) else {
        return;
    };
    let restype = template::restype(kind);
    let Some(gff) = state.behaviour_source(kind, &entry) else {
        ui.label(format!("Failed to load template \"{}\".", entry.template));
        return;
    };
    if ui_state.typed_for != Some(target) {
        ui_state.typed.clear();
        ui_state.typed_for = Some(target);
    }
    // A change made elsewhere (an undo, a command) shows in the fields,
    // unless one is being typed in.
    let typing = ui.ctx().egui_wants_keyboard_input();
    if ui_state.typed_at != state.editor.changes() && !typing {
        ui_state.typed.retain(|label, _| label == ITEM_FIELD);
        ui_state.typed_at = state.editor.changes();
    }
    ui.separator();
    ui.label(egui::RichText::new("Behavior").strong());
    if kind == Kind::Sound {
        listen_object(ui, state, &entry.template);
    }
    let users = state.editor.users(&entry.template);
    let about = match state.editor.project.templates.get(&entry.template) {
        _ if restype.is_none() => format!(
            "Instance of {} (stored inline in area GIT; edits apply to this object only).",
            entry.template
        ),
        Some(made) if users > 1 => format!(
            "Project template {} (from {}, shared by {users} objects). Editing forks a unique \
             copy.",
            entry.template, made.from
        ),
        Some(made) => format!("Project template {} (from {}).", entry.template, made.from),
        None => format!(
            "Base game template {}. Editing creates a copy in this project.",
            entry.template
        ),
    };
    ui.label(egui::RichText::new(about).small());
    let mut changes: Vec<Change> = Vec::new();
    let placeable = restype == Some(fmt_odyssey::ResType::UTP);
    let holds_items = restype.is_some_and(template::holds_items);
    // The tag, which scripts find the object by.
    ui.horizontal(|ui| {
        ui.label("Tag");
        let shown = state.tag_of(&entry);
        let typed = ui_state
            .typed
            .entry(TAG_FIELD.into())
            .or_insert_with(|| shown.clone());
        let field = ui
            .add(egui::TextEdit::singleline(typed).desired_width(180.0))
            .on_hover_text("Identifier used by scripts and transitions to find this object.");
        if field.lost_focus() && *typed != shown {
            changes.push(Change::Tag(typed.clone()));
        }
    });
    // The conversation the object speaks, where its kind has one.
    if gff.root.get("Conversation").is_some()
        || matches!(kind, Kind::Creature | Kind::Placeable | Kind::Door)
    {
        let now = gff
            .root
            .resref("Conversation")
            .map(|name| name.to_ascii_lowercase())
            .unwrap_or_else(String::new);
        ui.horizontal(|ui| {
            ui.label("Conversation");
            let typed = ui_state
                .typed
                .entry("Conversation".into())
                .or_insert_with(|| now.clone());
            let field = crate::choose::field(ui, "conversation", typed, ("none", 130.0), || {
                crate::choose::conversations(state)
            });
            let done = field.done();
            field
                .response
                .on_hover_text("Dialogue played when the player interacts with this object.");
            if done && typed.to_ascii_lowercase() != now {
                changes.push(Change::Conversation(typed.trim().to_ascii_lowercase()));
            }
            let own = state.editor.project.conversations.contains_key(&now);
            let the_games =
                !now.is_empty() && state.setup.resolver.find(&now, ResType::DLG).is_some();
            // The game's conversation opens to be read, which changes
            // nothing, or is copied to be changed.
            let open_hint = if own {
                "Open this conversation in the editor."
            } else {
                "View base game conversation (read-only)."
            };
            if (own || the_games) && ui.small_button("Open").on_hover_text(open_hint).clicked() {
                state
                    .pending_ui
                    .push(vec!["conversation".into(), now.clone()]);
            }
            if !own
                && the_games
                && ui
                    .small_button("Edit copy")
                    .on_hover_text("Copy this conversation into the project to edit it.")
                    .clicked()
            {
                state
                    .pending_commands
                    .push(format!("conversation copy {now}"));
            } else if now.is_empty()
                && ui
                    .small_button("New")
                    .on_hover_text("Create a new conversation for this object.")
                    .clicked()
            {
                let base = state.tag_of(&entry).to_ascii_lowercase();
                let base: String = base
                    .chars()
                    .filter(|c| c.is_ascii_alphanumeric() || *c == '_')
                    .take(12)
                    .collect();
                let taken = |name: &str| {
                    state.editor.project.conversations.contains_key(name)
                        || state.setup.resolver.find(name, ResType::DLG).is_some()
                };
                let name = (1..)
                    .map(|n| {
                        format!("kjd{n}_{base}")
                            .chars()
                            .take(16)
                            .collect::<String>()
                    })
                    .find(|name| !taken(name))
                    .expect("some number is free");
                changes.push(Change::Conversation(name.clone()));
                state
                    .pending_commands
                    .push(format!("conversation new {name}"));
            }
        });
    }
    if placeable {
        ui.horizontal(|ui| {
            for (label, shown, hint) in [
                (
                    "Useable",
                    "Usable",
                    "Allow player interaction (opens container or runs OnUsed).",
                ),
                (
                    "HasInventory",
                    "Container",
                    "Give this object a lootable inventory.",
                ),
            ] {
                let mut on = template::flag(&gff, label).unwrap_or(false);
                if ui.checkbox(&mut on, shown).on_hover_text(hint).changed() {
                    changes.push(Change::Flag(label.to_string(), on));
                }
            }
        });
    }
    // Each event's script.
    let scripts = template::scripts(&gff);
    egui::Grid::new("scripts").num_columns(3).show(ui, |ui| {
        for (label, script) in &scripts {
            ui.label(label);
            let typed = ui_state
                .typed
                .entry(label.clone())
                .or_insert_with(|| script.clone());
            let known = typed.is_empty()
                || state.setup.scripts.binary_search(typed).is_ok()
                || state.has_own_script(typed)
                || state.drafts.contains_key(typed.as_str());
            if !known {
                ui.visuals_mut().override_text_color = Some(crate::theme::ERROR);
            }
            let field = crate::choose::field(ui, ("script", label), typed, ("none", 150.0), || {
                crate::choose::scripts(state)
            });
            ui.visuals_mut().override_text_color = None;
            let done = field.done();
            field.response.on_hover_text(if known {
                "Script run on this event. Type to search compiled scripts."
            } else {
                "Compiled script not found in game or project."
            });
            if done {
                let trimmed = typed.trim().to_ascii_lowercase();
                if trimmed != *script {
                    changes.push(Change::Script(label.clone(), trimmed));
                }
            }
            ui.horizontal(|ui| {
                if !script.is_empty() {
                    let viewed = ui_state.viewing.as_deref() == Some(script.as_str());
                    if ui
                        .selectable_label(viewed, "View")
                        .on_hover_text("Open script in the Script panel.")
                        .clicked()
                    {
                        ui_state.viewing = (!viewed).then(|| script.clone());
                    }
                }
                let shown = ui_state.blocks_event.as_ref() == Some(&(target, label.clone()));
                if ui
                    .selectable_label(shown, "Blocks")
                    .on_hover_text("Build event behavior visually with logic blocks.")
                    .clicked()
                {
                    ui_state.blocks_event = (!shown).then(|| (target, label.clone()));
                }
            });
            ui.end_row();
        }
    });
    if let Some((on, event)) = ui_state.blocks_event.clone()
        && on == target
    {
        blocks_panel(ui, state, target, &event);
    }
    crate::links::section(ui, state, (kind, index));
    if matches!(kind, Kind::Door | Kind::Trigger) {
        leads_to(ui, state, (kind, index));
    }
    if matches!(kind, Kind::Trigger | Kind::Encounter) {
        outline_details(ui, state, ui_state, (kind, index));
    }
    // A creature's, a store's or an encounter's numbers and lists.
    // A door's lock and toughness are its own entry's numbers.
    let fields_of = restype.or((kind == Kind::Door).then_some(ResType::UTD));
    if let Some(restype) = fields_of
        && !studio_core::fields::numbers(restype).is_empty()
    {
        template_fields(ui, state, ui_state, (target, restype), &gff, &mut changes);
    }
    // The items a placeable or a creature starts with, a store's stock.
    if holds_items {
        let items = template::items(&gff);
        let (heading, flag) = match restype {
            Some(fmt_odyssey::ResType::UTC) => (
                "Inventory",
                Some((
                    "Dropable",
                    "Droppable",
                    "Drop as loot when the creature dies.",
                )),
            ),
            Some(fmt_odyssey::ResType::UTM) => (
                "Store stock",
                Some(("Infinite", "Infinite", "Unlimited stock.")),
            ),
            _ => ("Container items", None),
        };
        ui.label(format!("{heading}: {}", items.len()));
        for (at, item) in items.iter().enumerate() {
            ui.horizontal(|ui| {
                ui.label(item);
                if let Some((label, shown, hint)) = flag {
                    let mut on = studio_core::fields::item_flag(&gff, at, label);
                    if ui.checkbox(&mut on, shown).on_hover_text(hint).changed() {
                        changes.push(Change::Field(studio_core::fields::FieldChange::ItemFlag(
                            at, label, on,
                        )));
                    }
                }
                if ui.small_button("Remove").clicked() {
                    changes.push(Change::RemoveItem(at));
                }
            });
        }
        ui.horizontal(|ui| {
            let typed = ui_state
                .typed
                .entry(ITEM_FIELD.into())
                .or_insert_with(String::new);
            // An item picked from the list is added at once.
            let field =
                crate::choose::field(ui, ITEM_FIELD, typed, ("Search items…", 180.0), || {
                    crate::choose::items(state)
                });
            field
                .response
                .on_hover_text("Search by item display name or template ResRef.");
            let ready = crate::choose::item_known(state, typed);
            let add = ui
                .add_enabled(ready, egui::Button::new("Add item"))
                .clicked();
            if let Some(picked) = field.picked.filter(|_| ready) {
                changes.push(Change::AddItem(picked));
                typed.clear();
            } else if add {
                changes.push(Change::AddItem(typed.trim().to_ascii_lowercase()));
                typed.clear();
            }
        });
    }
    for change in changes {
        state.change_template(target, change);
        // The script fields show the template as it now is.
        ui_state.typed.retain(|label, _| label == ITEM_FIELD);
    }
}

/// The rows of the 2DA `table` as a picker lists them: each row's number
/// and its name (its talk-table `name`, with its label where that says
/// something else), read once. Rows with neither are left out.
pub(crate) fn table_rows(
    state: &EditorState,
    ui_state: &mut UiState,
    table: &str,
) -> std::sync::Arc<Vec<(u16, String)>> {
    if let Some(rows) = ui_state.table_rows.get(table) {
        return rows.clone();
    }
    let rows = crate::state::table_names(state, table);
    let rows = std::sync::Arc::new(rows);
    ui_state.table_rows.insert(table.to_string(), rows.clone());
    rows
}

/// A row of a 2DA's name as `rows` has it, else its number.
pub(crate) fn row_name(rows: &[(u16, String)], row: u16) -> String {
    rows.iter()
        .find(|(at, _)| *at == row)
        .map_or_else(|| format!("row {row}"), |(_, name)| format!("{row} {name}"))
}

/// A picker of a 2DA's rows: a button with `current`'s name that opens a
/// list with a filter. The row picked, if one was.
pub(crate) fn row_picker(
    ui: &mut egui::Ui,
    ui_state: &mut UiState,
    rows: &[(u16, String)],
    (id, shown): (&str, &str),
    current: Option<u16>,
) -> Option<u16> {
    let config = egui::containers::menu::MenuConfig::new()
        .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside);
    let mut picked = None;
    let filter = ui_state.row_filters.entry(id.to_string()).or_default();
    egui::containers::menu::MenuButton::new(shown)
        .config(config)
        .ui(ui, |ui| {
            ui.add(
                egui::TextEdit::singleline(filter)
                    .hint_text("filter")
                    .desired_width(220.0),
            );
            let needle = filter.to_ascii_lowercase();
            egui::ScrollArea::vertical()
                .max_height(280.0)
                .show(ui, |ui| {
                    let found = rows
                        .iter()
                        .filter(|(row, name)| {
                            needle.is_empty()
                                || name.to_ascii_lowercase().contains(&needle)
                                || row.to_string() == needle
                        })
                        .take(400);
                    for (row, name) in found {
                        if ui
                            .selectable_label(current == Some(*row), format!("{row}  {name}"))
                            .clicked()
                        {
                            picked = Some(*row);
                            ui.close();
                        }
                    }
                });
        });
    picked
}

/// A number of a template's, dragged or typed: the value to change it to
/// once the drag ends or the typing is done.
pub(crate) fn number_field(
    ui: &mut egui::Ui,
    ui_state: &mut UiState,
    key: &str,
    (now, min, max, whole): (f64, f64, f64, bool),
) -> Option<f64> {
    let owner = ui_state.typed_for;
    // Finding 56: clear stale drag state if the selection changed or pointer was released.
    if ui_state
        .number_drag
        .as_ref()
        .is_some_and(|(for_target, dragged, _)| {
            *for_target != owner || (dragged == key && !ui.input(|input| input.pointer.any_down()))
        })
    {
        // Keep the value only for the single drag_stopped frame below; clear
        // immediately if the owner target changed.
        if ui_state
            .number_drag
            .as_ref()
            .is_some_and(|(for_target, _, _)| *for_target != owner)
        {
            ui_state.number_drag = None;
        }
    }
    let mut value = match &ui_state.number_drag {
        Some((for_target, dragged, value)) if *for_target == owner && dragged == key => *value,
        _ => now,
    };
    // Finding 56: `.update_while_editing(false)` prevents partial typed digits
    // from firing premature undo/template edits before Enter or blur.
    let mut drag = egui::DragValue::new(&mut value)
        .range(min..=max)
        .speed(if whole { 0.2 } else { 0.05 })
        .update_while_editing(false);
    if whole {
        drag = drag.max_decimals(0);
    } else {
        drag = drag.max_decimals(2);
    }
    let response = ui.add(drag);
    if response.dragged() {
        ui_state.number_drag = Some((owner, key.to_string(), value));
        return None;
    }
    let ended = response.drag_stopped()
        && ui_state
            .number_drag
            .as_ref()
            .is_some_and(|(for_target, dragged, _)| *for_target == owner && dragged == key);
    if ended
        || (!ui.input(|input| input.pointer.any_down())
            && ui_state
                .number_drag
                .as_ref()
                .is_some_and(|(_, dragged, _)| dragged == key))
    {
        ui_state.number_drag = None;
    }
    let value = if whole { value.round() } else { value };
    ((ended || response.changed()) && (value - now).abs() > 1e-6).then_some(value)
}

/// A creature's, a store's or an encounter's fields in its behaviour: its
/// name, its numbers, and its lists (a creature's classes, powers, feats,
/// skills and equipment; an encounter's creatures and spawn points).
fn template_fields(
    ui: &mut egui::Ui,
    state: &mut EditorState,
    ui_state: &mut UiState,
    (target, restype): (Target, fmt_odyssey::ResType),
    gff: &fmt_odyssey::gff::Gff,
    changes: &mut Vec<Change>,
) {
    use studio_core::fields::{self, FieldChange};
    let field = |change: FieldChange| Change::Field(change);
    // The names.
    let talk = state.setup.talk.clone();
    let said = |strref: u32| {
        talk.as_deref()
            .and_then(|talk| talk.text(strref))
            .map(studio_core::game_text)
    };
    for (label, shown) in fields::names(restype) {
        let now = fields::name_of(gff, label, &said);
        ui.horizontal(|ui| {
            ui.label(*shown);
            let typed = ui_state
                .typed
                .entry(format!("name {label}"))
                .or_insert_with(|| now.clone());
            let edited = ui
                .add(egui::TextEdit::singleline(typed).desired_width(180.0))
                .on_hover_text("In-game display name (stored directly in the template).");
            if edited.lost_focus() && *typed != now {
                changes.push(field(FieldChange::Name(label.to_string(), typed.clone())));
            }
        });
    }
    // The numbers.
    let numbers = fields::numbers(restype);
    egui::CollapsingHeader::new(match restype {
        fmt_odyssey::ResType::UTC => "Statistics",
        fmt_odyssey::ResType::UTM => "Prices",
        fmt_odyssey::ResType::UTD => "Lock & durability",
        _ => "Spawning",
    })
    .id_salt("template numbers")
    .default_open(true)
    .show(ui, |ui| {
        egui::Grid::new("template numbers grid")
            .num_columns(2)
            .show(ui, |ui| {
                for number in numbers {
                    let now = fields::number_of(gff, number.label);
                    ui.label(number.shown).on_hover_text(number.hint);
                    if number.switch {
                        let mut on = now.unwrap_or(0.0) != 0.0;
                        if ui
                            .checkbox(&mut on, "")
                            .on_hover_text(number.hint)
                            .changed()
                        {
                            changes.push(field(FieldChange::Number(
                                number.label.to_string(),
                                f64::from(u8::from(on)),
                            )));
                        }
                    } else if let Some(table) = number.table {
                        let rows = table_rows(state, ui_state, table);
                        let current = now.map(|row| row as u16);
                        let shown =
                            current.map_or_else(|| "none".to_string(), |row| row_name(&rows, row));
                        if let Some(row) = row_picker(
                            ui,
                            ui_state,
                            &rows,
                            (&format!("{} picker", number.label), &shown),
                            current,
                        ) {
                            changes.push(field(FieldChange::Number(
                                number.label.to_string(),
                                f64::from(row),
                            )));
                        }
                    } else {
                        let whole = number.store != fields::Store::Float;
                        if let Some(value) = number_field(
                            ui,
                            ui_state,
                            number.label,
                            (
                                now.unwrap_or(number.min.max(0.0)),
                                number.min,
                                number.max,
                                whole,
                            ),
                        ) {
                            changes
                                .push(field(FieldChange::Number(number.label.to_string(), value)));
                        }
                    }
                    ui.end_row();
                }
            });
    });
    match restype {
        fmt_odyssey::ResType::UTC => creature_lists(ui, state, ui_state, gff, changes),
        fmt_odyssey::ResType::UTE => encounter_lists(ui, state, ui_state, target, gff, changes),
        _ => {}
    }
}

/// A creature's classes with their Force powers, its feats, its skills and
/// its equipment.
fn creature_lists(
    ui: &mut egui::Ui,
    state: &mut EditorState,
    ui_state: &mut UiState,
    gff: &fmt_odyssey::gff::Gff,
    changes: &mut Vec<Change>,
) {
    use studio_core::fields::{self, FieldChange};
    let field = |change: FieldChange| Change::Field(change);
    let classes = fields::classes(gff);
    let class_rows = table_rows(state, ui_state, "classes");
    let spell_rows = table_rows(state, ui_state, "spells");
    egui::CollapsingHeader::new(format!("Classes & Force powers ({})", classes.len()))
        .id_salt("template classes")
        .show(ui, |ui| {
            for (at, (class, levels, powers)) in classes.iter().enumerate() {
                ui.horizontal(|ui| {
                    if let Some(row) = row_picker(
                        ui,
                        ui_state,
                        &class_rows,
                        (&format!("class {at}"), &row_name(&class_rows, *class)),
                        Some(*class),
                    ) {
                        changes.push(field(FieldChange::Class(at, Some((row, *levels)))));
                    }
                    ui.label("levels");
                    if let Some(value) = number_field(
                        ui,
                        ui_state,
                        &format!("class {at} levels"),
                        (f64::from(*levels), 1.0, 50.0, true),
                    ) {
                        changes.push(field(FieldChange::Class(at, Some((*class, value as u16)))));
                    }
                    if ui.small_button("Remove").clicked() {
                        changes.push(field(FieldChange::Class(at, None)));
                    }
                });
                ui.horizontal_wrapped(|ui| {
                    ui.add_space(16.0);
                    for power in powers {
                        if ui
                            .small_button(format!("{} x", row_name(&spell_rows, *power)))
                            .on_hover_text("Remove power")
                            .clicked()
                        {
                            changes.push(field(FieldChange::Power(at, *power, false)));
                        }
                    }
                    if let Some(row) = row_picker(
                        ui,
                        ui_state,
                        &spell_rows,
                        (&format!("class {at} power"), "Add power"),
                        None,
                    ) {
                        changes.push(field(FieldChange::Power(at, row, true)));
                    }
                });
            }
            if classes.len() < 3 && ui.button("Add class").clicked() {
                changes.push(field(FieldChange::Class(classes.len(), Some((0, 1)))));
            }
        });
    let feats = fields::feats(gff);
    let feat_rows = table_rows(state, ui_state, "feat");
    egui::CollapsingHeader::new(format!("Feats ({})", feats.len()))
        .id_salt("template feats")
        .show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                for feat in &feats {
                    if ui
                        .small_button(format!("{} x", row_name(&feat_rows, *feat)))
                        .on_hover_text("Remove feat")
                        .clicked()
                    {
                        changes.push(field(FieldChange::Feat(*feat, false)));
                    }
                }
            });
            if let Some(row) =
                row_picker(ui, ui_state, &feat_rows, ("feat to add", "Add feat"), None)
            {
                changes.push(field(FieldChange::Feat(row, true)));
            }
        });
    let skills = fields::skills(gff);
    let skill_rows = table_rows(state, ui_state, "skills");
    egui::CollapsingHeader::new("Skills")
        .id_salt("template skills")
        .show(ui, |ui| {
            egui::Grid::new("template skills grid")
                .num_columns(2)
                .show(ui, |ui| {
                    for at in 0..8usize {
                        let name = skill_rows
                            .iter()
                            .find(|(row, _)| usize::from(*row) == at)
                            .map_or_else(|| format!("Skill {at}"), |(_, name)| name.clone());
                        ui.label(name);
                        let rank = skills.get(at).copied().unwrap_or(0);
                        if let Some(value) = number_field(
                            ui,
                            ui_state,
                            &format!("skill {at}"),
                            (f64::from(rank), 0.0, 100.0, true),
                        ) {
                            changes.push(field(FieldChange::Skill(at, value as u8)));
                        }
                        ui.end_row();
                    }
                });
        });
    let equipped = fields::equipped(gff);
    egui::CollapsingHeader::new(format!("Equipment ({})", equipped.len()))
        .id_salt("template equipment")
        .show(ui, |ui| {
            egui::Grid::new("template equipment grid")
                .num_columns(2)
                .show(ui, |ui| {
                    for (slot, shown) in fields::SLOTS {
                        let now = equipped
                            .iter()
                            .find(|(at, _)| *at == slot)
                            .map(|(_, item)| item.clone())
                            .unwrap_or_else(String::new);
                        ui.label(shown);
                        let key = format!("slot {slot}");
                        let typed = ui_state
                            .typed
                            .entry(key.clone())
                            .or_insert_with(|| now.clone());
                        let known = typed.is_empty() || crate::choose::item_known(state, typed);
                        if !known {
                            ui.visuals_mut().override_text_color = Some(crate::theme::ERROR);
                        }
                        let edited = crate::choose::field(ui, &key, typed, ("none", 150.0), || {
                            crate::choose::items(state)
                        });
                        ui.visuals_mut().override_text_color = None;
                        let done = edited.done();
                        edited.response.on_hover_text(
                            "Equipped item for this slot. Search by name/ResRef, or clear to \
                             unequip.",
                        );
                        let known = typed.is_empty() || crate::choose::item_known(state, typed);
                        if done && known && typed.to_ascii_lowercase() != now {
                            changes
                                .push(field(FieldChange::Equip(slot, typed.to_ascii_lowercase())));
                        }
                        ui.end_row();
                    }
                });
        });
}

/// An encounter's creatures and its spawn points.
fn encounter_lists(
    ui: &mut egui::Ui,
    state: &mut EditorState,
    ui_state: &mut UiState,
    target: Target,
    gff: &fmt_odyssey::gff::Gff,
    changes: &mut Vec<Change>,
) {
    use studio_core::fields::{self, FieldChange, Spawn};
    let field = |change: FieldChange| Change::Field(change);
    let spawns = fields::spawns(gff);
    egui::CollapsingHeader::new(format!("Spawn list ({})", spawns.len()))
        .id_salt("template spawns")
        .default_open(true)
        .show(ui, |ui| {
            egui::Grid::new("template spawns grid")
                .num_columns(4)
                .show(ui, |ui| {
                    for (at, spawn) in spawns.iter().enumerate() {
                        ui.label(&spawn.template);
                        ui.label("CR");
                        if let Some(value) = number_field(
                            ui,
                            ui_state,
                            &format!("spawn {at} cr"),
                            (f64::from(spawn.cr), 0.0, 100.0, false),
                        ) {
                            changes.push(field(FieldChange::Spawn(
                                at,
                                Some(Spawn {
                                    cr: value as f32,
                                    ..spawn.clone()
                                }),
                            )));
                        }
                        ui.horizontal(|ui| {
                            let mut single = spawn.single;
                            if ui
                                .checkbox(&mut single, "Unique")
                                .on_hover_text("Spawn this creature at most once per encounter.")
                                .changed()
                            {
                                changes.push(field(FieldChange::Spawn(
                                    at,
                                    Some(Spawn {
                                        single,
                                        ..spawn.clone()
                                    }),
                                )));
                            }
                            if ui.small_button("Remove").clicked() {
                                changes.push(field(FieldChange::Spawn(at, None)));
                            }
                        });
                        ui.end_row();
                    }
                });
            ui.horizontal(|ui| {
                let key = "spawn to add".to_string();
                let typed = ui_state
                    .typed
                    .entry(key.clone())
                    .or_insert_with(String::new);
                // A creature picked from the list is added at once.
                let edited =
                    crate::choose::field(ui, &key, typed, ("Search creatures…", 180.0), || {
                        crate::choose::creatures(state)
                    });
                let name = typed.trim().to_ascii_lowercase();
                let ready = crate::choose::creature_known(state, &name);
                let add = ui
                    .add_enabled(ready, egui::Button::new("Add creature"))
                    .clicked();
                if ready && (add || edited.picked.is_some()) {
                    // It counts for the challenge its template says.
                    let cr = state
                        .template_gff(&name, ResType::UTC)
                        .and_then(|creature| creature.root.float("ChallengeRating"))
                        .unwrap_or(1.0);
                    changes.push(field(FieldChange::Spawn(
                        spawns.len(),
                        Some(Spawn {
                            template: name,
                            cr,
                            single: false,
                        }),
                    )));
                    ui_state.typed.remove(&key);
                }
            });
        });
    // The spawn points, in the area's object list.
    let Target::Object(_, index) = target else {
        return;
    };
    let points = studio_core::git::spawn_points(&state.editor.project.git, index);
    egui::CollapsingHeader::new(format!("Spawn points ({})", points.len()))
        .id_salt("template spawn points")
        .default_open(true)
        .show(ui, |ui| {
            ui.label(
                egui::RichText::new(
                    "Creatures spawn at these points, or where the party enters if there are none.",
                )
                .small(),
            );
            let mut moved = points.clone();
            let mut changed = false;
            let mut remove = None;
            egui::Grid::new("spawn points grid")
                .num_columns(3)
                .show(ui, |ui| {
                    for (at, (point, facing)) in moved.iter_mut().enumerate() {
                        ui.label(format!("{}", at + 1));
                        ui.horizontal(|ui| {
                            for value in point.iter_mut().take(2) {
                                changed |= ui
                                    .add(egui::DragValue::new(value).speed(0.05).max_decimals(2))
                                    .changed();
                            }
                            let mut degrees = facing.to_degrees();
                            if ui
                                .add(
                                    egui::DragValue::new(&mut degrees)
                                        .speed(1.0)
                                        .max_decimals(0)
                                        .suffix("°"),
                                )
                                .on_hover_text("Initial facing angle on spawn.")
                                .changed()
                            {
                                *facing = degrees.to_radians();
                                changed = true;
                            }
                        });
                        if ui.small_button("Remove").clicked() {
                            remove = Some(at);
                        }
                        ui.end_row();
                    }
                });
            if let Some(at) = remove {
                moved.remove(at);
                changed = true;
            }
            if changed {
                if ui.ctx().input(|input| input.pointer.any_down()) {
                    crate::gizmos::drag_edit(state, ui_state, Edit::SpawnPoints(target, moved));
                } else {
                    state.apply(Edit::SpawnPoints(target, moved));
                }
            }
            let placing = ui_state.spawning == Some(target);
            if ui
                .selectable_label(placing, "Place spawn points")
                .on_hover_text(
                    "Click on the floor to place spawn points. Press Enter or Esc to \
                                finish.",
                )
                .clicked()
            {
                ui_state.spawning = (!placing).then_some(target);
            }
        });
}

/// The rows of a 2DA as a list shows them: each row's number and its
/// `Resource` (the sound's file), or its label.
fn sound_rows(state: &EditorState, table: &str) -> Vec<(u32, String)> {
    let Some(table) = state.table(table) else {
        return Vec::new();
    };
    (0..table.row_labels.len())
        .map(|row| {
            let name = table
                .text(row, "Resource")
                .filter(|name| !name.is_empty() && name != "****")
                .or_else(|| table.text(row, "Label"))
                .unwrap_or_else(|| "none".to_string());
            (row as u32, name)
        })
        .collect()
}

/// The area's weather (`studio_core::settings`): its chances of rain, snow
/// and lightning, its wind, whether it is indoors, and the rooms that keep
/// the weather out.
fn weather_settings(
    ui: &mut egui::Ui,
    are: &fmt_odyssey::gff::Gff,
    rooms: Vec<(String, bool)>,
    asked: &mut Vec<studio_core::settings::AreaChange>,
) {
    use fmt_odyssey::gff::GffValue;
    use studio_core::settings::{AreaChange, INDOORS, WEATHER_CHANCES, WIND, WIND_MOST};
    let flags = are.root.uint("Flags").unwrap_or(0);
    let number = |label: &str| are.root.int(label).unwrap_or(0) as i32;
    egui::Grid::new("area weather")
        .num_columns(2)
        .show(ui, |ui| {
            ui.label("Indoors");
            let mut indoors = flags & INDOORS != 0;
            if ui
                .checkbox(&mut indoors, "Disable weather")
                .on_hover_text("Suppress rain, snow, and lightning in this area.")
                .changed()
            {
                let flags = if indoors {
                    flags | INDOORS
                } else {
                    flags & !INDOORS
                };
                asked.push(AreaChange::Are("Flags".into(), GffValue::Dword(flags)));
            }
            ui.end_row();
            if !indoors {
                for (label, name) in WEATHER_CHANCES {
                    let mut chance = number(label).clamp(0, 100);
                    ui.label(format!("Chance of {name}"));
                    if ui
                        .add(egui::Slider::new(&mut chance, 0..=100).suffix(" %"))
                        .on_hover_text(
                            "Probability rolled every 5 minutes of play (rain overrides snow).",
                        )
                        .changed()
                    {
                        asked.push(AreaChange::Are(label.into(), GffValue::Int(chance)));
                    }
                    ui.end_row();
                }
                let mut wind = number(WIND).clamp(0, WIND_MOST);
                ui.label("Wind");
                if ui
                    .add(egui::Slider::new(&mut wind, 0..=WIND_MOST))
                    .on_hover_text("0 = calm. Affects rain, snow, and grass movement.")
                    .changed()
                {
                    asked.push(AreaChange::Are(WIND.into(), GffValue::Int(wind)));
                }
                ui.end_row();
            }
        });
    if flags & INDOORS == 0 && !rooms.is_empty() {
        egui::CollapsingHeader::new(format!(
            "Sheltered rooms ({})",
            rooms.iter().filter(|(_, dry)| *dry).count()
        ))
        .id_salt("dry rooms")
        .show(ui, |ui| {
            for (name, dry) in rooms {
                let mut kept = dry;
                if ui.checkbox(&mut kept, &name).changed() {
                    asked.push(AreaChange::DryRoom(name, kept));
                }
            }
        });
    }
}

/// How the level's rooms echo: the kind of room the whole level is, and each
/// room's own, or the level's. `area` and `rooms` are their numbers, which may
/// be ones no kind has. Those are heard as the level, or as no special kind.
fn echo_settings(
    ui: &mut egui::Ui,
    area: Option<u32>,
    rooms: Vec<(String, Option<u32>)>,
    asked: &mut Vec<studio_core::settings::AreaChange>,
) {
    use asset_odyssey::module::{ROOM_KINDS, room_acoustics};
    use kjk_game::sound::room;
    use studio_core::settings::{ACOUSTICS, AreaChange};
    let level = format!("As the level ({})", room::name(room_acoustics(None, area)));
    let kinds = || (0..ROOM_KINDS as u8).map(|kind| (kind, room::name(kind)));
    let combo = |ui: &mut egui::Ui, id: &str, now: Option<u32>, first: Option<&str>| {
        let shown = match (now, first) {
            (Some(kind), first) if kind >= ROOM_KINDS => {
                let heard = first.unwrap_or(room::name(0));
                format!("{kind}, no kind: {heard}")
            }
            (Some(kind), _) => room::name(kind as u8).to_string(),
            (None, first) => first.unwrap_or(room::name(0)).to_string(),
        };
        let mut picked = None;
        egui::ComboBox::from_id_salt(("echo", id))
            .selected_text(shown)
            .height(320.0)
            .show_ui(ui, |ui| {
                if let Some(first) = first
                    && ui.selectable_label(now.is_none(), first).clicked()
                {
                    picked = Some(None);
                }
                for (kind, name) in kinds() {
                    let on = now == Some(u32::from(kind));
                    if ui.selectable_label(on, name).clicked() {
                        picked = Some(Some(kind));
                    }
                }
            });
        picked.filter(|kind| kind.map(u32::from) != now)
    };
    egui::CollapsingHeader::new("Room echo")
        .id_salt("room echo")
        .show(ui, |ui| {
            egui::Grid::new("room echo rows")
                .num_columns(2)
                .show(ui, |ui| {
                    ui.label("Whole level");
                    if let Some(Some(kind)) = combo(ui, "", area, None) {
                        asked.push(AreaChange::Property(ACOUSTICS.into(), u32::from(kind)));
                    }
                    ui.end_row();
                    for (name, now) in rooms {
                        ui.label(&name);
                        if let Some(kind) = combo(ui, &name, now, Some(&level)) {
                            asked.push(AreaChange::RoomAcoustics(name, kind));
                        }
                        ui.end_row();
                    }
                });
        });
}

/// This level's own settings: music and ambient sound, fog and ambient
/// light, its weather, its scripts, and a new map's module scripts.
fn area_settings(ui: &mut egui::Ui, state: &mut EditorState, ui_state: &mut UiState) {
    use fmt_odyssey::gff::GffValue;
    use studio_core::settings::{
        AREA_SCRIPTS, AreaChange, MODULE_SCRIPTS, colour_of, colour_value,
    };
    ui.separator();
    ui.label(egui::RichText::new("Level settings").strong());
    let mut asked: Vec<AreaChange> = Vec::new();
    let git = state.editor.project.git.clone();
    let music = sound_rows(state, "ambientmusic");
    let ambience = sound_rows(state, "ambientsound");
    let playing = state.listening.what().map(String::from);
    // The music or ambient sound to play (its field), or `None` to stop.
    let mut listen: Option<Option<String>> = None;
    egui::Grid::new("area sound").num_columns(3).show(ui, |ui| {
        let mut row_combo =
            |ui: &mut egui::Ui, label: &str, shown: &str, rows: &[(u32, String)]| {
                let now = studio_core::settings::property(&git, label);
                ui.label(shown);
                let name = rows
                    .iter()
                    .find(|(row, _)| *row == now)
                    .map_or_else(|| format!("{now}"), |(row, name)| format!("{row} {name}"));
                egui::ComboBox::from_id_salt(label)
                    .selected_text(name)
                    .height(320.0)
                    .show_ui(ui, |ui| {
                        for (row, name) in rows {
                            if ui
                                .selectable_label(*row == now, format!("{row} {name}"))
                                .clicked()
                            {
                                asked.push(AreaChange::Property(label.to_string(), *row));
                            }
                        }
                    });
                listen_button(
                    ui,
                    playing.as_deref() == Some(label),
                    now != 0,
                    label,
                    &mut listen,
                );
                ui.end_row();
            };
        row_combo(ui, "MusicDay", "Day music", &music);
        row_combo(ui, "MusicNight", "Night music", &music);
        row_combo(ui, "MusicBattle", "Battle music", &music);
        row_combo(ui, "AmbientSndDay", "Day ambience", &ambience);
        row_combo(ui, "AmbientSndNight", "Night ambience", &ambience);
        for (label, shown) in [
            ("AmbientSndDayVol", "Day volume"),
            ("AmbientSndNitVol", "Night volume"),
        ] {
            let mut volume = studio_core::settings::property(&git, label).min(127);
            ui.label(shown);
            if ui.add(egui::Slider::new(&mut volume, 0..=127)).changed() {
                asked.push(AreaChange::Property(label.to_string(), volume));
            }
            ui.label("");
            ui.end_row();
        }
    });
    if let Some(are) = state::area_are(state) {
        let dword = |label: &str| are.root.uint(label).unwrap_or(0);
        let float = |label: &str| are.root.float(label).unwrap_or(0.0);
        egui::Grid::new("area look").num_columns(2).show(ui, |ui| {
            ui.label("Fog");
            let mut on = dword("SunFogOn") != 0;
            if ui.checkbox(&mut on, "Enabled").changed() {
                asked.push(AreaChange::Are(
                    "SunFogOn".into(),
                    GffValue::Byte(u8::from(on)),
                ));
            }
            ui.end_row();
            if on {
                for (label, shown) in [("SunFogNear", "Fog start"), ("SunFogFar", "Fog end")] {
                    let mut metres = float(label);
                    ui.label(shown);
                    if ui
                        .add(
                            egui::DragValue::new(&mut metres)
                                .speed(0.5)
                                .range(0.0..=2000.0)
                                .suffix(" m"),
                        )
                        .changed()
                    {
                        asked.push(AreaChange::Are(
                            label.into(),
                            GffValue::Float(metres.to_bits()),
                        ));
                    }
                    ui.end_row();
                }
            }
            for (label, shown) in [
                ("SunFogColor", "Fog color"),
                ("DynAmbientColor", "Ambient light"),
            ] {
                let mut rgb = colour_of(dword(label));
                ui.label(shown);
                if ui.color_edit_button_rgb(&mut rgb).changed() {
                    asked.push(AreaChange::Are(
                        label.into(),
                        GffValue::Dword(colour_value(rgb)),
                    ));
                }
                ui.end_row();
            }
        });
        // A new map's rooms are its own, each with its own mark. An
        // installed level's are its ARE's.
        let rooms = match &state.editor.project.map {
            Some(map) => (0..map.rooms.len())
                .map(|i| {
                    let name = map_build::kotor::room_name(&state.editor.project.module, i);
                    let dry = map.rooms[i].dry;
                    (name, dry)
                })
                .collect(),
            None => studio_core::settings::dry_rooms(&are),
        };
        weather_settings(ui, &are, rooms, &mut asked);
        // A new map's rooms have an entry in its ARE once one is set.
        let listed = studio_core::settings::room_acoustics(&are);
        let rooms = match &state.editor.project.map {
            Some(map) => (0..map.rooms.len())
                .map(|i| {
                    let name = map_build::kotor::room_name(&state.editor.project.module, i);
                    let kind = (listed.iter())
                        .find(|(room, _)| room.eq_ignore_ascii_case(&name))
                        .and_then(|(_, kind)| *kind);
                    (name, kind)
                })
                .collect(),
            None => listed,
        };
        let area = match git.root.get("AreaProperties") {
            Some(GffValue::Struct(own)) => own.uint(studio_core::settings::ACOUSTICS),
            _ => None,
        };
        echo_settings(ui, area, rooms, &mut asked);
        ui.label(egui::RichText::new("Area scripts").small());
        egui::Grid::new("area scripts")
            .num_columns(2)
            .show(ui, |ui| {
                for label in AREA_SCRIPTS {
                    let now = are
                        .root
                        .resref(label)
                        .map(|name| name.to_ascii_lowercase())
                        .unwrap_or_else(String::new);
                    ui.label(label);
                    let typed = ui_state
                        .area_typed
                        .entry(label.to_string())
                        .or_insert_with(|| now.clone());
                    let field = ui.add(
                        egui::TextEdit::singleline(typed)
                            .desired_width(150.0)
                            .hint_text("none"),
                    );
                    let typed = typed.clone();
                    if !field.has_focus() {
                        // Shown as the area has it while not being typed in.
                        ui_state.area_typed.remove(label);
                    }
                    if field.lost_focus() && typed.to_ascii_lowercase() != now {
                        asked.push(AreaChange::Are(
                            label.into(),
                            GffValue::ResRef(typed.trim().to_ascii_lowercase().into_bytes()),
                        ));
                    }
                    ui.end_row();
                }
            });
    }
    // A new map's sky: one of Jedi Academy's sky boxes, or none.
    if let Some(map) = &state.editor.project.map
        && !state.setup.ja_skies.is_empty()
    {
        let now = map.ja_sky.clone();
        let shown = |sky: &str| sky.trim_start_matches("textures/").to_string();
        egui::Grid::new("map sky").num_columns(2).show(ui, |ui| {
            ui.label("Sky");
            egui::ComboBox::from_id_salt("ja sky")
                .selected_text(now.as_deref().map_or_else(|| "none".to_string(), shown))
                .height(320.0)
                .show_ui(ui, |ui| {
                    if ui.selectable_label(now.is_none(), "none").clicked() && now.is_some() {
                        asked.push(AreaChange::JaSky(None));
                    }
                    for sky in &state.setup.ja_skies {
                        let chosen = now.as_deref() == Some(sky.as_str());
                        if ui.selectable_label(chosen, shown(sky)).clicked() && !chosen {
                            asked.push(AreaChange::JaSky(Some(sky.clone())));
                        }
                    }
                })
                .response
                .on_hover_text("Jedi Academy skybox loaded from the player's install.");
            ui.end_row();
        });
    }
    if let Some(map) = &state.editor.project.map {
        let scripts = map.module_scripts.clone();
        ui.label(egui::RichText::new("Module scripts").small());
        egui::Grid::new("module scripts")
            .num_columns(2)
            .show(ui, |ui| {
                for label in MODULE_SCRIPTS {
                    let now = scripts.get(label).cloned().unwrap_or_else(String::new);
                    ui.label(label.trim_start_matches("Mod_"));
                    let typed = ui_state
                        .area_typed
                        .entry(label.to_string())
                        .or_insert_with(|| now.clone());
                    let field = ui.add(
                        egui::TextEdit::singleline(typed)
                            .desired_width(150.0)
                            .hint_text("none"),
                    );
                    let typed = typed.clone();
                    if !field.has_focus() {
                        // Shown as the area has it while not being typed in.
                        ui_state.area_typed.remove(label);
                    }
                    if field.lost_focus() && typed.to_ascii_lowercase() != now {
                        asked.push(AreaChange::ModuleScript(
                            label.into(),
                            typed.trim().to_ascii_lowercase(),
                        ));
                    }
                    ui.end_row();
                }
            });
    } else {
        ui.label(
            egui::RichText::new(
                "Module scripts can only be edited on custom maps (game modules share module.ifo).",
            )
            .small(),
        );
    }
    // A change to the music or ambient sound playing plays the new one, at
    // its new volume.
    let replay = playing.as_deref().filter(|label| {
        asked.iter().any(|change| {
            matches!(change, AreaChange::Property(field, _)
                if field == label || (state::HEARD_SLOTS.iter())
                    .any(|(slot, volume, _)| slot == label && *volume == Some(field.as_str())))
        })
    });
    let replay = replay.map(String::from);
    for change in asked {
        state::change_area_run(state, change);
    }
    if let Some(label) = replay {
        listen = Some(Some(label));
    }
    match listen {
        Some(Some(label)) => {
            if let Err(why) = state::listen_area(state, &label) {
                state.say(why);
            }
        }
        Some(None) => state.listening.stop(),
        None => {}
    }
}

/// A button that plays the area's music or ambient sound of the field
/// `label`, or stops it while it plays. A field set to row 0 (none) has
/// nothing to play.
fn listen_button(
    ui: &mut egui::Ui,
    playing: bool,
    has_sound: bool,
    label: &str,
    listen: &mut Option<Option<String>>,
) {
    if playing {
        if ui
            .button("Stop")
            .on_hover_text("Stop audio preview.")
            .clicked()
        {
            *listen = Some(None);
        }
    } else if ui
        .add_enabled(has_sound, egui::Button::new("Play"))
        .on_hover_text("Preview audio at in-game volume.")
        .clicked()
    {
        *listen = Some(Some(label.to_string()));
    }
}

/// The selected sound object's Play button: it plays the object's sounds
/// as they sound next to the player, or stops them.
fn listen_object(ui: &mut egui::Ui, state: &mut EditorState, template: &str) {
    let key = state::listen_key(template);
    ui.horizontal(|ui| {
        if state.listening.is(&key) {
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_millis(250));
            let file = match (state.listening.file(), state.listening.waits()) {
                (Some(file), _) => file.to_string(),
                (None, Some(seconds)) => format!("Next clip in {seconds} s"),
                (None, None) => String::new(),
            };
            if ui.button("Stop").clicked() {
                state.listening.stop();
            }
            ui.label(egui::RichText::new(file).small());
        } else if ui
            .button("Preview sound")
            .on_hover_text("Preview this sound emitter's clips and intervals.")
            .clicked()
            && let Err(why) = state::listen_template(state, template)
        {
            state.say(why);
        }
        let mut echoes = !state.listening.dry;
        if ui
            .checkbox(&mut echoes, "Room echo")
            .on_hover_text("Hear it with the echo of the room it stands in.")
            .changed()
        {
            state.listening.dry = !echoes;
        }
    });
    ui.horizontal(|ui| {
        ui.checkbox(&mut state.show_carry, "Sound map")
            .on_hover_text("Color the floor by how loud this sound is there.");
        // The listener's part of the panel has this box, too.
        if state.show_carry && state.hearing.ear.is_none() {
            crate::hearing::doors_box(ui, state);
        }
    });
}

/// The logic blocks an object runs on `event`: each block's values, moved
/// up or down or removed, and a block added from the list.
fn blocks_panel(ui: &mut egui::Ui, state: &mut EditorState, target: Target, event: &str) {
    use studio_core::blocks::{self, Block, Param};
    ui.separator();
    ui.label(egui::RichText::new(format!("Logic blocks: {event}")).strong());
    let (script, held) = match state::event_blocks(state, target, event) {
        Ok(found) => found,
        Err(why) => {
            ui.label(why);
            return;
        }
    };
    let Some(mut list) = held else {
        ui.label(format!(
            "{event} runs \"{script}\" (custom or base-game script, not logic blocks)."
        ));
        if ui
            .button("Replace with blocks")
            .on_hover_text(
                "Assign a new logic-block script to this event (keeps the old script file).",
            )
            .clicked()
            && let Err(why) = state::set_blocks(state, target, event, Vec::new())
        {
            state.say(why);
        }
        return;
    };
    ui.label(
        egui::RichText::new(if script.is_empty() {
            "No blocks yet. Blocks run top to bottom when this event fires.".to_string()
        } else {
            format!("Generates \"{script}\" (compiled on save). Runs top to bottom.")
        })
        .small(),
    );
    let globals = state.setup.globals.clone();
    let mut changed = false;
    let mut moved: Option<(usize, i32)> = None;
    let mut removed: Option<usize> = None;
    let count = list.len();
    for (at, block) in list.iter_mut().enumerate() {
        let Some(kind) = blocks::kind(&block.key) else {
            ui.label(format!("{}: not a kind of block", block.key));
            continue;
        };
        egui::Frame::group(ui.style()).show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(egui::RichText::new(format!("{}. {}", at + 1, kind.title)).strong());
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.small_button("Remove").clicked() {
                        removed = Some(at);
                    }
                    if at + 1 < count && ui.small_button("Down").clicked() {
                        moved = Some((at, 1));
                    }
                    if at > 0 && ui.small_button("Up").clicked() {
                        moved = Some((at, -1));
                    }
                });
            });
            egui::Grid::new(("block", at))
                .num_columns(2)
                .show(ui, |ui| {
                    for (n, (label, param)) in kind.params.iter().enumerate() {
                        if block.values.len() <= n {
                            block.values.push(String::new());
                        }
                        let value = &mut block.values[n];
                        ui.label(*label);
                        match param {
                            Param::GlobalNumber | Param::GlobalBoolean => {
                                let wanted = if *param == Param::GlobalNumber {
                                    "number"
                                } else {
                                    "boolean"
                                };
                                egui::ComboBox::from_id_salt(("global", at, n))
                                    .selected_text(if value.is_empty() {
                                        "Select…"
                                    } else {
                                        value.as_str()
                                    })
                                    .height(320.0)
                                    .show_ui(ui, |ui| {
                                        for (name, kind) in
                                            globals.iter().filter(|(_, kind)| kind == wanted)
                                        {
                                            let _ = kind;
                                            if ui.selectable_label(*value == *name, name).clicked()
                                            {
                                                *value = name.clone();
                                                changed = true;
                                            }
                                        }
                                    });
                            }
                            Param::Truth => {
                                let mut on = matches!(value.as_str(), "1" | "true" | "TRUE");
                                if ui.checkbox(&mut on, "true").changed() {
                                    *value = if on { "1" } else { "0" }.to_string();
                                    changed = true;
                                }
                            }
                            _ => {
                                let width = if *param == Param::Text { 220.0 } else { 150.0 };
                                changed |= ui
                                    .add(egui::TextEdit::singleline(value).desired_width(width))
                                    .changed();
                            }
                        }
                        ui.end_row();
                    }
                });
        });
    }
    if let Some(at) = removed {
        list.remove(at);
        changed = true;
    }
    if let Some((at, by)) = moved {
        let to = (at as i32 + by) as usize;
        list.swap(at, to);
        changed = true;
    }
    let mut added = None;
    egui::ComboBox::from_id_salt("add a block")
        .selected_text("Add block…")
        .height(360.0)
        .show_ui(ui, |ui| {
            for kind in blocks::KINDS {
                if ui.selectable_label(false, kind.title).clicked() {
                    added = Some(Block::new(kind));
                }
            }
        });
    if let Some(block) = added {
        list.push(block);
        changed = true;
    }
    for problem in blocks::problems(&list) {
        ui.colored_label(ui.visuals().warn_fg_color, problem);
    }
    if let Some(why) = state.script_errors.get(&script) {
        ui.colored_label(ui.visuals().error_fg_color, format!("Compile error: {why}"));
    }
    if changed && let Err(why) = state::set_blocks(state, target, event, list) {
        state.say(why);
    }
}

/// How a module is named in a list of where a link leads.
fn module_shown(own: &str, module: &str) -> String {
    match module {
        "" => "None".to_string(),
        _ if module == own => format!("{module} (this level)"),
        _ => module.to_string(),
    }
}

/// How an arrival is named: its tag, and whether it is a door or a
/// waypoint; the module's entry for none.
fn arrival_shown(tag: &str, door: Option<bool>) -> String {
    match (tag, door) {
        ("", _) => "Module entry".to_string(),
        (tag, Some(true)) => format!("{tag} (door)"),
        (tag, Some(false)) => format!("{tag} (waypoint)"),
        (tag, None) => tag.to_string(),
    }
}

/// Where the selected door or trigger leads: a module, and the door or
/// waypoint there to arrive at.
fn leads_to(ui: &mut egui::Ui, state: &mut EditorState, (kind, index): (Kind, usize)) {
    let Some(item) = studio_core::git::item(&state.editor.project.git, kind, index) else {
        return;
    };
    let link = studio_core::template::link_of(item);
    let own = state.editor.project.module.clone();
    ui.separator();
    ui.label(egui::RichText::new("Leads to").strong());
    ui.label(
        egui::RichText::new(if kind == Kind::Door {
            "When used, transitions the party to the target level or waypoint."
        } else {
            "When entered, transitions the party to the target level or waypoint."
        })
        .small(),
    );
    let mut asked: Option<(String, String)> = None;
    egui::Grid::new("leads to").num_columns(2).show(ui, |ui| {
        ui.label("Level");
        egui::ComboBox::from_id_salt("leads to module")
            .selected_text(module_shown(&own, &link.module))
            .height(360.0)
            .show_ui(ui, |ui| {
                if ui.selectable_label(!link.leads(), "None").clicked() {
                    asked = Some((String::new(), String::new()));
                }
                let modules = std::iter::once(own.clone())
                    .chain(state.setup.modules.iter().filter(|m| **m != own).cloned());
                for module in modules {
                    if ui
                        .selectable_label(link.module == module, module_shown(&own, &module))
                        .clicked()
                    {
                        asked = Some((module, String::new()));
                    }
                }
            });
        ui.end_row();
        if link.leads() {
            ui.label("Arrive at");
            match state::arrivals(state, &link.module) {
                Ok(arrivals) => {
                    let door = arrivals
                        .iter()
                        .find(|(tag, _)| tag.eq_ignore_ascii_case(&link.to))
                        .map(|(_, door)| *door);
                    egui::ComboBox::from_id_salt("leads to arrival")
                        .selected_text(arrival_shown(&link.to, door))
                        .height(360.0)
                        .show_ui(ui, |ui| {
                            if ui
                                .selectable_label(link.to.is_empty(), arrival_shown("", None))
                                .clicked()
                            {
                                asked = Some((link.module.clone(), String::new()));
                            }
                            for (tag, door) in &arrivals {
                                if ui
                                    .selectable_label(
                                        link.to.eq_ignore_ascii_case(tag),
                                        arrival_shown(tag, Some(*door)),
                                    )
                                    .clicked()
                                {
                                    asked = Some((link.module.clone(), tag.clone()));
                                }
                            }
                        });
                }
                Err(why) => {
                    ui.label(egui::RichText::new(why).small());
                }
            }
            ui.end_row();
        }
    });
    if let Some((module, tag)) = asked
        && let Err(why) = state::link(state, &module, &tag)
    {
        state.say(why);
    }
}

/// An area of another level the project changes: its resref, its module,
/// and its doors and triggers that lead into this level.
type HeldWay = (
    String,
    String,
    Vec<(Kind, String, studio_core::template::Link)>,
);

/// Ways in from other levels: doors and triggers of other modules' entry
/// areas that this project leads into its level (`Project::others`).
fn ways_in(ui: &mut egui::Ui, state: &mut EditorState, ui_state: &mut UiState) {
    let own = state.editor.project.module.clone();
    ui.separator();
    ui.label(egui::RichText::new("Entrances from other levels").strong());
    ui.label(
        egui::RichText::new(
            "Link a door or trigger in another level to enter this level. Saved as a level \
             override in this project.",
        )
        .small(),
    );
    let mut asked: Option<String> = None;
    let held: Vec<HeldWay> = state
        .editor
        .project
        .others
        .iter()
        .map(|(area, other)| {
            let leading = studio_core::git::exits(&other.git)
                .into_iter()
                .filter(|(_, _, _, link)| link.module == own)
                .map(|(kind, _, tag, link)| (kind, tag, link))
                .collect();
            (area.clone(), other.module.clone(), leading)
        })
        .collect();
    for (area, module, leading) in &held {
        ui.horizontal_wrapped(|ui| {
            ui.label(format!("{module} ({area}):"));
            for (kind, tag, link) in leading {
                ui.label(format!(
                    "{} {tag} to {}",
                    if *kind == Kind::Door {
                        "door"
                    } else {
                        "trigger"
                    },
                    arrival_shown(&link.to, None)
                ));
            }
            if ui
                .small_button("Revert")
                .on_hover_text("Remove transition overrides for this level and restore defaults.")
                .clicked()
            {
                asked = Some(format!("entrance drop {area}"));
            }
        });
    }
    // A new way in: a module, then one of its doors or triggers.
    ui.horizontal(|ui| {
        ui.label("From");
        let shown = ui_state
            .way_in_module
            .clone()
            .unwrap_or_else(|| "Select level…".to_string());
        egui::ComboBox::from_id_salt("way in module")
            .selected_text(shown)
            .height(360.0)
            .show_ui(ui, |ui| {
                // The project's other levels are left out: a way in
                // from one of them is set in that level itself, and
                // the edit refuses it (`Editor::not_a_level`). The list
                // offered them, and each of their doors was refused
                // when it was clicked.
                let parked = &state.editor.project.parked;
                for module in
                    (state.setup.modules.iter()).filter(|m| **m != own && !parked.contains_key(*m))
                {
                    if ui
                        .selectable_label(ui_state.way_in_module.as_ref() == Some(module), module)
                        .clicked()
                    {
                        ui_state.way_in_module = Some(module.clone());
                    }
                }
            });
    });
    let here = studio_core::git::arrivals(&state.editor.project.git);
    ui.horizontal(|ui| {
        ui.label("Arriving at");
        let door = here
            .iter()
            .find(|(tag, _)| *tag == ui_state.way_in_arrival)
            .map(|(_, door)| *door);
        egui::ComboBox::from_id_salt("way in arrival")
            .selected_text(arrival_shown(&ui_state.way_in_arrival, door))
            .show_ui(ui, |ui| {
                ui.selectable_value(
                    &mut ui_state.way_in_arrival,
                    String::new(),
                    arrival_shown("", None),
                );
                for (tag, door) in &here {
                    ui.selectable_value(
                        &mut ui_state.way_in_arrival,
                        tag.clone(),
                        arrival_shown(tag, Some(*door)),
                    );
                }
            });
    });
    if here.is_empty() {
        ui.label(
            egui::RichText::new("Place a waypoint in this level to add a custom arrival point.")
                .small(),
        );
    }
    if let Some(module) = ui_state.way_in_module.clone() {
        match state::module_area(state, &module) {
            Ok((area, git)) => {
                let git = state
                    .editor
                    .project
                    .others
                    .get(&area)
                    .map_or(git, |other| other.git.clone());
                let exits = studio_core::git::exits(&git);
                if exits.is_empty() {
                    ui.label(format!("No doors or triggers in {module} ({area})."));
                }
                egui::ScrollArea::vertical()
                    .id_salt("way in exits")
                    .max_height(220.0)
                    .show(ui, |ui| {
                        for (kind, index, tag, link) in exits {
                            ui.horizontal(|ui| {
                                let word = if kind == Kind::Door {
                                    "door"
                                } else {
                                    "trigger"
                                };
                                let now = if link.leads() {
                                    format!("to {}", module_shown(&own, &link.module))
                                } else {
                                    "unlinked".to_string()
                                };
                                ui.label(format!("{word} {tag}, {now}"));
                                if ui.small_button("Link here").clicked() {
                                    let tag = &ui_state.way_in_arrival;
                                    if let Err(why) = state::entrance(
                                        state,
                                        &module,
                                        (word, &index.to_string()),
                                        tag,
                                    ) {
                                        state.say(why);
                                    }
                                }
                            });
                        }
                    });
            }
            Err(why) => {
                ui.label(egui::RichText::new(why).small());
            }
        }
    }
    if let Some(asked) = asked {
        state.pending_commands.push(asked);
    }
}

/// Ends the outline being drawn: three points or more become the object's
/// outline.
pub(crate) fn finish_drawing(state: &mut EditorState, ui_state: &mut UiState) {
    if let Some((target, points)) = ui_state.drawing.take() {
        if points.len() < 3 {
            state.say("Outline needs at least 3 points; changes discarded.");
        } else {
            state.apply(Edit::Outline(target, points));
        }
    }
}

/// A trigger's or an encounter's outline in the details: its points, each
/// moved by its numbers or removed, a point added, or a new outline drawn
/// in the view.
pub(crate) fn outline_details(
    ui: &mut egui::Ui,
    state: &mut EditorState,
    ui_state: &mut UiState,
    (kind, index): (Kind, usize),
) {
    let target = Target::Object(kind, index);
    let Some(entry) = state.editor.entry(kind, index) else {
        return;
    };
    let at = entry.position;
    let mut points: Vec<[f32; 3]> =
        studio_core::git::outline(&state.editor.project.git, kind, index)
            .iter()
            .map(|p| [p[0] + at[0], p[1] + at[1], p[2] + at[2]])
            .collect();
    ui.separator();
    ui.label(egui::RichText::new("Outline").strong());
    if let Some((drawing, so_far)) = &ui_state.drawing
        && *drawing == target
    {
        ui.label(format!(
            "Click the floor to place vertices in order ({} placed). Press Enter or Done to \
             finish, Esc to cancel.",
            so_far.len()
        ));
        ui.horizontal(|ui| {
            if ui.button("Done").clicked() {
                finish_drawing(state, ui_state);
            }
            if ui.button("Cancel").clicked() {
                ui_state.drawing = None;
            }
        });
        return;
    }
    ui.label(
        egui::RichText::new("Drag vertices in the viewport or edit coordinates below.").small(),
    );
    let mut changed = false;
    let mut remove = None;
    // Three corners are the fewest.
    let removable = points.len() > 3;
    egui::Grid::new("outline points")
        .num_columns(3)
        .show(ui, |ui| {
            for (at, point) in points.iter_mut().enumerate() {
                ui.label(format!("{}", at + 1));
                ui.horizontal(|ui| {
                    for value in point.iter_mut().take(2) {
                        changed |= ui
                            .add(egui::DragValue::new(value).speed(0.05).max_decimals(2))
                            .changed();
                    }
                });
                if ui
                    .add_enabled(removable, egui::Button::new("Remove").small())
                    .clicked()
                {
                    remove = Some(at);
                }
                ui.end_row();
            }
        });
    if let Some(at) = remove {
        points.remove(at);
        changed = true;
    }
    ui.horizontal(|ui| {
        if ui
            .button("Add vertex")
            .on_hover_text("Insert a vertex at the midpoint of the longest edge.")
            .clicked()
            && points.len() >= 2
        {
            let longest = (0..points.len())
                .max_by(|a, b| {
                    let side = |at: &usize| {
                        let (p, q) = (points[*at], points[(*at + 1) % points.len()]);
                        (p[0] - q[0]).hypot(p[1] - q[1])
                    };
                    side(a).total_cmp(&side(b))
                })
                .unwrap_or(0);
            let (p, q) = (points[longest], points[(longest + 1) % points.len()]);
            points.insert(
                longest + 1,
                [
                    (p[0] + q[0]) / 2.0,
                    (p[1] + q[1]) / 2.0,
                    (p[2] + q[2]) / 2.0,
                ],
            );
            changed = true;
        }
        if ui
            .button("Redraw outline")
            .on_hover_text("Click on the floor to draw a new polygon.")
            .clicked()
        {
            ui_state.drawing = Some((target, Vec::new()));
        }
    });
    if changed {
        if ui.ctx().input(|input| input.pointer.any_down()) {
            crate::gizmos::drag_edit(state, ui_state, Edit::Outline(target, points));
        } else {
            state.apply(Edit::Outline(target, points));
        }
    }
}
