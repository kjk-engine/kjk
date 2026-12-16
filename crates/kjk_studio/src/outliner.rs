//! Scene outliner panel: area objects, props, panels, boxes, lights, lamps,
//! effects, lower-mod read-only entries (D19), and built-in fixtures (D23).
//!
//! Uses flat-list virtualization via `ScrollArea::show_rows` so large levels
//! with thousands of objects stay smooth while idle or scrolling (finding 60).

#![allow(clippy::too_many_arguments)]
use std::collections::BTreeMap;

use bevy::prelude::*;
use bevy_egui::egui;
use console::CameraRequest;
use kjk_game::scene::FlyCamera;
use studio_core::{Edit, EntryKind, EntryRef, Kind, Target};

use crate::state::{self, EditorState};
use crate::ui::{UiState, kind_label};

/// A single visible row in the virtualized outliner list.
enum OutlinerRow {
    /// Section header with clickable expand/collapse state.
    Section {
        id: String,
        label: String,
        open: bool,
    },
    /// Selectable scene entry row.
    Item {
        target: Target,
        label: String,
        hover: Option<&'static str>,
        indent: f32,
    },
}

fn section_open(ui: &egui::Ui, key: &str, default_open: bool, searching: bool) -> bool {
    if searching {
        return true;
    }
    let id = ui.make_persistent_id(("outliner_section", key));
    ui.data(|data| data.get_temp::<bool>(id))
        .unwrap_or(default_open)
}

fn toggle_section(ui: &egui::Ui, key: &str, current: bool) {
    let id = ui.make_persistent_id(("outliner_section", key));
    ui.data_mut(|data| data.insert_temp(id, !current));
}

pub(crate) fn outliner(
    root: &mut egui::Ui,
    state: &mut EditorState,
    ui_state: &mut UiState,
    _camera_request: &mut CameraRequest,
    _cameras: &Query<(&Camera, &GlobalTransform), With<FlyCamera>>,
) {
    egui::Panel::left("outliner")
        .resizable(true)
        .default_size(260.0)
        .show(root, |ui| {
            ui.heading("Outliner");
            ui.add(
                egui::TextEdit::singleline(&mut ui_state.outliner_search)
                    .hint_text("Search tags and templates"),
            );
            let search = ui_state.outliner_search.to_ascii_lowercase();
            let searching = !search.is_empty();
            let matches =
                |text: &str| search.is_empty() || text.to_ascii_lowercase().contains(&search);
            let changes = state.editor.changes();
            let object_rows = match &ui_state.outliner_rows {
                Some((at, had, rows)) if *at == changes && *had == search => rows.clone(),
                _ => {
                    let entries = state.editor.entries();
                    let rows: Vec<(Kind, Vec<(usize, String)>)> = Kind::ALL
                        .into_iter()
                        .map(|kind| {
                            let rows = entries
                                .iter()
                                .filter(|entry| entry.kind == kind)
                                .map(|entry| {
                                    let tag = state.tag_of(entry);
                                    (entry.index, format!("{tag}  ({})", entry.template))
                                })
                                .filter(|(_, text)| matches(text))
                                .collect();
                            (kind, rows)
                        })
                        .collect();
                    let rows = std::sync::Arc::new(rows);
                    ui_state.outliner_rows = Some((changes, search.clone(), rows.clone()));
                    rows
                }
            };
            // O(1) selection lookup via hashed discriminant key (finding 60).
            let selection = SelectedSet::of(state.editor.selection());
            let mut flat: Vec<OutlinerRow> = Vec::new();
            // The level's sun, the game's or the project's.
            if matches("Sun") {
                flat.push(OutlinerRow::Item {
                    target: Target::Sun,
                    label: "Sun".to_string(),
                    hover: Some("Directional sunlight for outdoor shadows."),
                    indent: 0.0,
                });
            }
            for (kind, rows) in object_rows.iter() {
                if rows.is_empty() {
                    continue;
                }
                let kind = *kind;
                let id = format!("kind:{kind:?}");
                let open = section_open(
                    ui,
                    &id,
                    matches!(kind, Kind::Creature | Kind::Placeable),
                    searching,
                );
                flat.push(OutlinerRow::Section {
                    id,
                    label: format!("{} ({})", kind_label(kind), rows.len()),
                    open,
                });
                if open {
                    for (index, text) in rows {
                        flat.push(OutlinerRow::Item {
                            target: Target::Object(kind, *index),
                            label: text.clone(),
                            hover: None,
                            indent: 14.0,
                        });
                    }
                }
            }
            let area = &state.editor.project.area_file;
            for (label, section_id, items) in [
                (
                    "Props",
                    "props",
                    area.props
                        .iter()
                        .enumerate()
                        .map(|(at, p)| (Target::Prop(at), format!("{}  ({})", p.name, p.model)))
                        .filter(|(_, text)| matches(text))
                        .collect::<Vec<_>>(),
                ),
                (
                    "Panels",
                    "panels",
                    area.panels
                        .iter()
                        .enumerate()
                        .map(|(at, p)| (Target::Panel(at), format!("{}  ({})", p.name, p.texture)))
                        .filter(|(_, text)| matches(text))
                        .collect::<Vec<_>>(),
                ),
                (
                    "Collision boxes",
                    "boxes",
                    area.boxes
                        .iter()
                        .enumerate()
                        .map(|(at, b)| (Target::Box(at), b.name.clone()))
                        .filter(|(_, text)| matches(text))
                        .collect::<Vec<_>>(),
                ),
                (
                    "Jedi Academy effects",
                    "effects",
                    area.effects
                        .iter()
                        .enumerate()
                        .map(|(at, e)| {
                            (
                                Target::Effect(at),
                                format!("{}  ({})", e.name, e.played_name()),
                            )
                        })
                        .filter(|(_, text)| matches(text))
                        .collect::<Vec<_>>(),
                ),
            ] {
                if items.is_empty() {
                    continue;
                }
                let open = section_open(ui, section_id, true, searching);
                flat.push(OutlinerRow::Section {
                    id: section_id.to_string(),
                    label: format!("{label} ({})", items.len()),
                    open,
                });
                if open {
                    for (target, text) in items {
                        flat.push(OutlinerRow::Item {
                            target,
                            label: text,
                            hover: None,
                            indent: 14.0,
                        });
                    }
                }
            }
            if let Some(map) = &state.editor.project.map {
                let module = &state.editor.project.module;
                let rows: Vec<(usize, String)> = map
                    .rooms
                    .iter()
                    .enumerate()
                    .map(|(at, room)| {
                        let name = map_build::kotor::room_name(module, at);
                        let model = map_build::kotor::source_model(&room.source);
                        (at, format!("{name}  ({model})"))
                    })
                    .filter(|(_, text)| matches(text))
                    .collect();
                let open = section_open(ui, "rooms", true, searching);
                flat.push(OutlinerRow::Section {
                    id: "rooms".to_string(),
                    label: format!("Rooms ({})", rows.len()),
                    open,
                });
                if open {
                    for (at, text) in rows {
                        flat.push(OutlinerRow::Item {
                            target: Target::Room(at),
                            label: text,
                            hover: None,
                            indent: 14.0,
                        });
                    }
                    if matches("Player start") {
                        flat.push(OutlinerRow::Item {
                            target: Target::Entry,
                            label: "Player start".to_string(),
                            hover: None,
                            indent: 14.0,
                        });
                    }
                }
            }
            // Placed lights and fitted lights grouped by source.
            let placed: Vec<(usize, String)> = (state.editor.project.area_file.lights)
                .iter()
                .enumerate()
                .map(|(at, light)| {
                    let named = if light.reason.is_empty() {
                        format!("light {at}")
                    } else {
                        light.reason.clone()
                    };
                    (at, named)
                })
                .filter(|(_, text)| matches(text))
                .collect();
            let mut sources: BTreeMap<&str, Vec<usize>> = BTreeMap::new();
            for (at, (_, source)) in state.editor.seen_lights.iter().enumerate() {
                if matches(source) {
                    sources.entry(source.as_str()).or_default().push(at);
                }
            }
            if !placed.is_empty() || !sources.is_empty() {
                let fitted: usize = sources.values().map(Vec::len).sum();
                let open = section_open(ui, "lights", false, searching);
                flat.push(OutlinerRow::Section {
                    id: "lights".to_string(),
                    label: format!("Lights ({})", placed.len() + fitted),
                    open,
                });
                if open {
                    for (at, text) in placed {
                        flat.push(OutlinerRow::Item {
                            target: Target::Light(at),
                            label: text,
                            hover: None,
                            indent: 14.0,
                        });
                    }
                    for (source, lights) in sources {
                        let sub_id = format!("fitted:{source}");
                        let sub_open = section_open(ui, &sub_id, false, searching);
                        flat.push(OutlinerRow::Section {
                            id: sub_id,
                            label: format!("  {source} ({})", lights.len()),
                            open: sub_open,
                        });
                        if sub_open {
                            for at in lights {
                                flat.push(OutlinerRow::Item {
                                    target: Target::Fitted(at),
                                    label: format!("{source} #{at}"),
                                    hover: None,
                                    indent: 28.0,
                                });
                            }
                        }
                    }
                }
            }
            // Placed lamps.
            let lamps: Vec<(usize, String)> = (state.editor.project.area_file.lamps)
                .iter()
                .enumerate()
                .map(|(at, lamp)| {
                    let label = if lamp.mesh.is_empty() {
                        lamp.model.clone()
                    } else {
                        format!("{}/{}", lamp.model, lamp.mesh)
                    };
                    (at, format!("{at}: {label}"))
                })
                .filter(|(_, text)| matches(text))
                .collect();
            if !lamps.is_empty() {
                let open = section_open(ui, "lamps", true, searching);
                flat.push(OutlinerRow::Section {
                    id: "lamps".to_string(),
                    label: format!("Lamps ({})", lamps.len()),
                    open,
                });
                if open {
                    for (at, text) in lamps {
                        flat.push(OutlinerRow::Item {
                            target: Target::Lamp(at),
                            label: text,
                            hover: None,
                            indent: 14.0,
                        });
                    }
                }
            }

            let mut clicked: Option<(Target, bool)> = None;
            let mut toggled: Option<(String, bool)> = None;
            let row_height = ui.text_style_height(&egui::TextStyle::Body) + 4.0;
            let has_lower_or_shipped =
                state.editor.project.lower_area.is_some() || !state::lights_own(state);
            let list_height = if has_lower_or_shipped {
                (ui.available_height() - 120.0).max(160.0)
            } else {
                ui.available_height().max(120.0)
            };
            egui::ScrollArea::vertical()
                .id_salt("outliner_main_rows")
                .max_height(list_height)
                .show_rows(ui, row_height, flat.len(), |ui, row_range| {
                    for row in &flat[row_range] {
                        match row {
                            OutlinerRow::Section { id, label, open } => {
                                let glyph = if *open { "▾" } else { "▸" };
                                if ui
                                    .selectable_label(
                                        false,
                                        egui::RichText::new(format!("{glyph} {label}")).strong(),
                                    )
                                    .clicked()
                                {
                                    toggled = Some((id.clone(), *open));
                                }
                            }
                            OutlinerRow::Item {
                                target,
                                label,
                                hover,
                                indent,
                            } => {
                                ui.horizontal(|ui| {
                                    if *indent > 0.0 {
                                        ui.add_space(*indent);
                                    }
                                    let mut resp = ui.selectable_label(
                                        selection.contains(target),
                                        label.as_str(),
                                    );
                                    if let Some(tip) = hover {
                                        resp = resp.on_hover_text(*tip);
                                    }
                                    if resp.clicked() {
                                        clicked = Some((*target, false));
                                    }
                                    if resp.double_clicked() {
                                        clicked = Some((*target, true));
                                    }
                                });
                            }
                        }
                    }
                });
            if let Some((id, open)) = toggled {
                toggle_section(ui, &id, open);
            }
            // Decision D19: Layered lower-mod entries shown read-only with
            // Override and Remove actions (borrowed without cloning).
            lower_mod_section(ui, state, &matches);
            // Decision D23: Built-in shipped fittings.toml lights and lamps
            // shown read-only with Override-in-this-mod action (borrowed without cloning).
            shipped_lighting_section(ui, state, &matches);
            if let Some((target, frame)) = clicked {
                let adds = ui.ctx().input(|input| input.modifiers.command);
                // Finding 54: defer selection until after details panel runs so
                // focused fields commit on lost_focus() before the target swaps.
                ui_state.pending_select = Some((target, adds, frame));
            }
        });
}

/// Renders read-only entries inherited from lower mods in the active profile
/// (decision D19), letting the user override an entry in this mod or hide it
/// via `remove = [...]`. Borrows `lower_area` without cloning every frame.
fn lower_mod_section(ui: &mut egui::Ui, state: &mut EditorState, matches: &dyn Fn(&str) -> bool) {
    let mut edits: Vec<Edit> = Vec::new();
    {
        let Some(lower) = state.editor.project.lower_area.as_ref() else {
            return;
        };
        let own = &state.editor.project.area_file;
        let is_removed = |kind: EntryKind, name: &str| {
            own.remove.iter().any(|r| {
                matches!(r, EntryRef::Entry(k, n) if *k == kind && n.eq_ignore_ascii_case(name))
            })
        };
        let sun_removed = own.remove.contains(&EntryRef::Sun);
        let lower_props: Vec<_> = lower
            .props
            .iter()
            .filter(|p| {
                !is_removed(EntryKind::Prop, &p.name)
                    && !own
                        .props
                        .iter()
                        .any(|o| o.name.eq_ignore_ascii_case(&p.name))
                    && matches(&p.name)
            })
            .collect();
        let lower_panels: Vec<_> = lower
            .panels
            .iter()
            .filter(|p| {
                !is_removed(EntryKind::Panel, &p.name)
                    && !own
                        .panels
                        .iter()
                        .any(|o| o.name.eq_ignore_ascii_case(&p.name))
                    && matches(&p.name)
            })
            .collect();
        let lower_boxes: Vec<_> = lower
            .boxes
            .iter()
            .filter(|b| {
                !is_removed(EntryKind::Box, &b.name)
                    && !own
                        .boxes
                        .iter()
                        .any(|o| o.name.eq_ignore_ascii_case(&b.name))
                    && matches(&b.name)
            })
            .collect();
        let lower_lights: Vec<_> = lower
            .lights
            .iter()
            .filter(|l| {
                !is_removed(EntryKind::Light, &l.name)
                    && !own
                        .lights
                        .iter()
                        .any(|o| o.name.eq_ignore_ascii_case(&l.name))
                    && matches(&l.name)
            })
            .collect();
        let lower_lamps: Vec<_> = lower
            .lamps
            .iter()
            .filter(|l| {
                !is_removed(EntryKind::Lamp, &l.name)
                    && !own
                        .lamps
                        .iter()
                        .any(|o| o.name.eq_ignore_ascii_case(&l.name))
                    && matches(&l.name)
            })
            .collect();
        let lower_effects: Vec<_> = lower
            .effects
            .iter()
            .filter(|e| {
                !is_removed(EntryKind::Effect, &e.name)
                    && !own
                        .effects
                        .iter()
                        .any(|o| o.name.eq_ignore_ascii_case(&e.name))
                    && matches(&e.name)
            })
            .collect();
        let lower_links: Vec<_> = lower
            .links
            .iter()
            .filter(|l| {
                !is_removed(EntryKind::Link, &l.name)
                    && !own
                        .links
                        .iter()
                        .any(|o| o.name.eq_ignore_ascii_case(&l.name))
                    && matches(&l.name)
            })
            .collect();
        let lower_sun = lower
            .sun
            .as_ref()
            .filter(|_| !sun_removed && own.sun.is_none() && matches("sun"));
        let total = lower_props.len()
            + lower_panels.len()
            + lower_boxes.len()
            + lower_lights.len()
            + lower_lamps.len()
            + lower_effects.len()
            + lower_links.len()
            + usize::from(lower_sun.is_some());
        if total == 0 {
            return;
        }
        ui.separator();
        egui::CollapsingHeader::new(format!("Lower mods ({total}, read-only)"))
            .id_salt("lower_mods_readonly")
            .default_open(false)
            .show(ui, |ui| {
                egui::ScrollArea::vertical()
                    .id_salt("lower_mods_scroll")
                    .max_height(140.0)
                    .show(ui, |ui| {
                        for prop in lower_props {
                            ui.horizontal(|ui| {
                                ui.label(
                                    egui::RichText::new(format!("prop: {}", prop.name)).weak(),
                                );
                                if ui.small_button("Override").clicked() {
                                    edits.push(Edit::AddProp(prop.clone()));
                                }
                                if ui.small_button("Remove").clicked() {
                                    edits.push(Edit::RemoveAreaEntry(
                                        EntryKind::Prop,
                                        prop.name.clone(),
                                    ));
                                }
                            });
                        }
                        for panel in lower_panels {
                            ui.horizontal(|ui| {
                                ui.label(
                                    egui::RichText::new(format!("panel: {}", panel.name)).weak(),
                                );
                                if ui.small_button("Override").clicked() {
                                    edits.push(Edit::AddPanel(panel.clone()));
                                }
                                if ui.small_button("Remove").clicked() {
                                    edits.push(Edit::RemoveAreaEntry(
                                        EntryKind::Panel,
                                        panel.name.clone(),
                                    ));
                                }
                            });
                        }
                        for bx in lower_boxes {
                            ui.horizontal(|ui| {
                                ui.label(egui::RichText::new(format!("box: {}", bx.name)).weak());
                                if ui.small_button("Override").clicked() {
                                    edits.push(Edit::AddBox(bx.clone()));
                                }
                                if ui.small_button("Remove").clicked() {
                                    edits.push(Edit::RemoveAreaEntry(
                                        EntryKind::Box,
                                        bx.name.clone(),
                                    ));
                                }
                            });
                        }
                        for light in lower_lights {
                            ui.horizontal(|ui| {
                                ui.label(
                                    egui::RichText::new(format!("light: {}", light.name)).weak(),
                                );
                                if ui.small_button("Override").clicked() {
                                    edits.push(Edit::AddLight(light.clone()));
                                }
                                if ui.small_button("Remove").clicked() {
                                    edits.push(Edit::RemoveAreaEntry(
                                        EntryKind::Light,
                                        light.name.clone(),
                                    ));
                                }
                            });
                        }
                        for lamp in lower_lamps {
                            ui.horizontal(|ui| {
                                ui.label(
                                    egui::RichText::new(format!("lamp: {}", lamp.name)).weak(),
                                );
                                if ui.small_button("Override").clicked() {
                                    edits.push(Edit::AddLamp(lamp.clone()));
                                }
                                if ui.small_button("Remove").clicked() {
                                    edits.push(Edit::RemoveAreaEntry(
                                        EntryKind::Lamp,
                                        lamp.name.clone(),
                                    ));
                                }
                            });
                        }
                        for effect in lower_effects {
                            ui.horizontal(|ui| {
                                ui.label(
                                    egui::RichText::new(format!("effect: {}", effect.name)).weak(),
                                );
                                if ui.small_button("Override").clicked() {
                                    edits.push(Edit::AddEffect(effect.clone()));
                                }
                                if ui.small_button("Remove").clicked() {
                                    edits.push(Edit::RemoveAreaEntry(
                                        EntryKind::Effect,
                                        effect.name.clone(),
                                    ));
                                }
                            });
                        }
                        for link in lower_links {
                            ui.horizontal(|ui| {
                                ui.label(
                                    egui::RichText::new(format!("link: {}", link.name)).weak(),
                                );
                                if ui.small_button("Override").clicked() {
                                    edits.push(Edit::AddLink(link.clone()));
                                }
                                if ui.small_button("Remove").clicked() {
                                    edits.push(Edit::RemoveAreaEntry(
                                        EntryKind::Link,
                                        link.name.clone(),
                                    ));
                                }
                            });
                        }
                        if let Some(sun) = lower_sun {
                            ui.horizontal(|ui| {
                                ui.label(egui::RichText::new("sun: lower mod sun").weak());
                                if ui.small_button("Override").clicked() {
                                    edits.push(Edit::SetSun(Some(sun.clone())));
                                }
                                if ui.small_button("Remove").clicked() {
                                    edits.push(Edit::SetSun(None));
                                }
                            });
                        }
                    });
            });
    }
    if !edits.is_empty() {
        state.apply_many(edits);
    }
}

/// Renders read-only built-in lights and lamps from shipped `fittings.toml`
/// (decision D23), borrowing `shipped_lights` without cloning every frame.
fn shipped_lighting_section(
    ui: &mut egui::Ui,
    state: &mut EditorState,
    matches: &dyn Fn(&str) -> bool,
) {
    let mut override_all = false;
    {
        let (shipped_lights, shipped_lamps) = &state.shipped_lights;
        let total = shipped_lights.len() + shipped_lamps.len();
        if total == 0 || state::lights_own(state) {
            return;
        }
        ui.separator();
        egui::CollapsingHeader::new(format!("Built-in lights ({total}, read-only)"))
            .id_salt("builtin_lights_readonly")
            .default_open(false)
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(
                        egui::RichText::new("From shipped fittings.toml")
                            .small()
                            .weak(),
                    );
                    if ui.small_button("Override in this mod").clicked() {
                        override_all = true;
                    }
                });
                egui::ScrollArea::vertical()
                    .id_salt("builtin_lights_scroll")
                    .max_height(120.0)
                    .show(ui, |ui| {
                        for (i, light) in shipped_lights.iter().enumerate() {
                            let label = format!("light #{i}: {}", light.name);
                            if matches(&label) {
                                ui.label(egui::RichText::new(label).weak());
                            }
                        }
                        for (i, lamp) in shipped_lamps.iter().enumerate() {
                            let label = format!("lamp #{i}: {}", lamp.model);
                            if matches(&label) {
                                ui.label(egui::RichText::new(label).weak());
                            }
                        }
                    });
            });
    }
    if override_all {
        let mut edits =
            Vec::with_capacity(state.shipped_lights.0.len() + state.shipped_lights.1.len() + 1);
        edits.push(Edit::SetOwnLights(Some(true)));
        for light in &state.shipped_lights.0 {
            edits.push(Edit::AddLight(light.clone()));
        }
        for lamp in &state.shipped_lights.1 {
            edits.push(Edit::AddLamp(lamp.clone()));
        }
        state.apply_many(edits);
        state.say("Copied built-in lighting into this mod and enabled own_lights.");
    }
}

/// O(1) membership set for [`Target`] in the outliner (finding 60).
struct SelectedSet(std::collections::HashSet<(u8, usize)>);

impl SelectedSet {
    fn key(target: Target) -> (u8, usize) {
        match target {
            Target::Object(kind, index) => (kind as u8, index),
            Target::Prop(at) => (100, at),
            Target::Panel(at) => (101, at),
            Target::Box(at) => (102, at),
            Target::Room(at) => (103, at),
            Target::Entry => (104, 0),
            Target::Light(at) => (105, at),
            Target::Fitted(at) => (106, at),
            Target::Lamp(at) => (107, at),
            Target::Effect(at) => (108, at),
            Target::Sun => (109, 0),
        }
    }

    fn of(targets: Vec<Target>) -> SelectedSet {
        SelectedSet(targets.into_iter().map(Self::key).collect())
    }

    fn contains(&self, target: &Target) -> bool {
        self.0.contains(&Self::key(*target))
    }
}
