//! Scene outliner panel: area objects, props, panels, boxes, lights, lamps,
//! effects, lower-mod read-only entries (D19), and built-in fixtures (D23).

#![allow(clippy::too_many_arguments)]
use std::collections::BTreeMap;

use bevy::prelude::*;
use bevy_egui::egui;
use console::CameraRequest;
use kjk_game::scene::FlyCamera;
use studio_core::{Edit, Kind, Target};

use crate::state::{self, EditorState};
use crate::ui::{UiState, kind_label};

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
            // Finding 60: O(1) selection lookup via hashed discriminant key.
            let selection = SelectedSet::of(state.editor.selection());
            let mut clicked: Option<(Target, bool)> = None;
            egui::ScrollArea::vertical().show(ui, |ui| {
                // The level's sun, the game's or the project's.
                let sun = ui
                    .selectable_label(selection.contains(&Target::Sun), "Sun")
                    .on_hover_text("Directional sunlight for outdoor shadows.");
                if sun.clicked() {
                    clicked = Some((Target::Sun, false));
                }
                for (kind, rows) in object_rows.iter() {
                    let kind = *kind;
                    if rows.is_empty() {
                        continue;
                    }
                    egui::CollapsingHeader::new(format!("{} ({})", kind_label(kind), rows.len()))
                        .default_open(matches!(kind, Kind::Creature | Kind::Placeable))
                        .show(ui, |ui| {
                            for (index, text) in rows {
                                let target = Target::Object(kind, *index);
                                let row =
                                    ui.selectable_label(selection.contains(&target), text.as_str());
                                if row.clicked() {
                                    clicked = Some((target, false));
                                }
                                if row.double_clicked() {
                                    clicked = Some((target, true));
                                }
                            }
                        });
                }
                let area = &state.editor.project.area_file;
                for (label, names) in [
                    (
                        "Props",
                        area.props
                            .iter()
                            .map(|p| format!("{}  ({})", p.name, p.model))
                            .collect::<Vec<_>>(),
                    ),
                    (
                        "Panels",
                        area.panels
                            .iter()
                            .map(|p| format!("{}  ({})", p.name, p.texture))
                            .collect::<Vec<_>>(),
                    ),
                    (
                        "Collision boxes",
                        area.boxes.iter().map(|b| b.name.clone()).collect(),
                    ),
                    (
                        "Jedi Academy effects",
                        area.effects
                            .iter()
                            .map(|e| format!("{}  ({})", e.name, e.played_name()))
                            .collect(),
                    ),
                ] {
                    let rows: Vec<(usize, String)> = names
                        .into_iter()
                        .enumerate()
                        .filter(|(_, text)| matches(text))
                        .collect();
                    if rows.is_empty() {
                        continue;
                    }
                    egui::CollapsingHeader::new(format!("{label} ({})", rows.len()))
                        .default_open(true)
                        .show(ui, |ui| {
                            for (at, text) in rows {
                                let target = match label {
                                    "Props" => Target::Prop(at),
                                    "Panels" => Target::Panel(at),
                                    "Jedi Academy effects" => Target::Effect(at),
                                    _ => Target::Box(at),
                                };
                                let row = ui.selectable_label(selection.contains(&target), text);
                                if row.clicked() {
                                    clicked = Some((target, false));
                                }
                                if row.double_clicked() {
                                    clicked = Some((target, true));
                                }
                            }
                        });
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
                    egui::CollapsingHeader::new(format!("Rooms ({})", rows.len()))
                        .default_open(true)
                        .show(ui, |ui| {
                            for (at, text) in rows {
                                let target = Target::Room(at);
                                let row = ui.selectable_label(selection.contains(&target), text);
                                if row.clicked() {
                                    clicked = Some((target, false));
                                }
                                if row.double_clicked() {
                                    clicked = Some((target, true));
                                }
                            }
                            let row = ui.selectable_label(
                                selection.contains(&Target::Entry),
                                "Player start",
                            );
                            if row.clicked() {
                                clicked = Some((Target::Entry, false));
                            }
                            if row.double_clicked() {
                                clicked = Some((Target::Entry, true));
                            }
                        });
                }
                // The lights: those placed by hand, then the game's own by
                // where they come from (shown while the lights are drawn).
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
                let mut sources: BTreeMap<String, Vec<usize>> = BTreeMap::new();
                for (at, (_, source)) in state.editor.seen_lights.iter().enumerate() {
                    if matches(source) {
                        sources.entry(source.clone()).or_default().push(at);
                    }
                }
                if !placed.is_empty() || !sources.is_empty() {
                    let fitted: usize = sources.values().map(Vec::len).sum();
                    egui::CollapsingHeader::new(format!("Lights ({})", placed.len() + fitted))
                        .default_open(false)
                        .show(ui, |ui| {
                            let mut row = |ui: &mut egui::Ui, target: Target, text: String| {
                                let row = ui.selectable_label(selection.contains(&target), text);
                                if row.clicked() {
                                    clicked = Some((target, false));
                                }
                                if row.double_clicked() {
                                    clicked = Some((target, true));
                                }
                            };
                            for (at, text) in placed {
                                row(ui, Target::Light(at), text);
                            }
                            for (source, lights) in sources {
                                egui::CollapsingHeader::new(format!("{source} ({})", lights.len()))
                                    .id_salt(("fitted", source.clone()))
                                    .show(ui, |ui| {
                                        for at in lights {
                                            row(ui, Target::Fitted(at), format!("{source} #{at}"));
                                        }
                                    });
                            }
                        });
                }
                // The lamps placed by hand.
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
                    egui::CollapsingHeader::new(format!("Lamps ({})", lamps.len()))
                        .default_open(true)
                        .show(ui, |ui| {
                            for (at, text) in lamps {
                                let target = Target::Lamp(at);
                                let row = ui.selectable_label(selection.contains(&target), text);
                                if row.clicked() {
                                    clicked = Some((target, false));
                                }
                                if row.double_clicked() {
                                    clicked = Some((target, true));
                                }
                            }
                        });
                }
                // Decision D19: Layered lower-mod entries shown read-only with
                // Edit-to-override and Delete-to-remove actions.
                lower_mod_section(ui, state, &matches);
                // Decision D23: Built-in shipped fittings.toml lights and lamps
                // shown read-only with Override-in-this-mod action.
                shipped_lighting_section(ui, state, &matches);
            });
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
/// via `remove = [...]`.
fn lower_mod_section(ui: &mut egui::Ui, state: &mut EditorState, matches: &dyn Fn(&str) -> bool) {
    let Some(lower) = state.editor.project.lower_area.clone() else {
        return;
    };
    let own = &state.editor.project.area_file;
    let is_removed = |kind: studio_core::EntryKind, name: &str| {
        own.remove.iter().any(|r| {
            matches!(r, studio_core::EntryRef::Entry(k, n) if *k == kind && n.eq_ignore_ascii_case(name))
        })
    };
    let mut edits: Vec<Edit> = Vec::new();
    let lower_props: Vec<_> = lower
        .props
        .iter()
        .filter(|p| {
            !is_removed(studio_core::EntryKind::Prop, &p.name)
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
            !is_removed(studio_core::EntryKind::Panel, &p.name)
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
            !is_removed(studio_core::EntryKind::Box, &b.name)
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
            !is_removed(studio_core::EntryKind::Light, &l.name)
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
            !is_removed(studio_core::EntryKind::Lamp, &l.name)
                && !own
                    .lamps
                    .iter()
                    .any(|o| o.name.eq_ignore_ascii_case(&l.name))
                && matches(&l.name)
        })
        .collect();
    let total = lower_props.len()
        + lower_panels.len()
        + lower_boxes.len()
        + lower_lights.len()
        + lower_lamps.len();
    if total == 0 {
        return;
    }
    egui::CollapsingHeader::new(format!("Lower mods ({total}, read-only)"))
        .id_salt("lower_mods_readonly")
        .default_open(false)
        .show(ui, |ui| {
            for prop in lower_props {
                ui.horizontal(|ui| {
                    ui.label(egui::RichText::new(format!("prop: {}", prop.name)).weak());
                    if ui.small_button("Override").clicked() {
                        edits.push(Edit::AddProp(prop.clone()));
                    }
                    if ui.small_button("Remove").clicked() {
                        edits.push(Edit::RemoveAreaEntry(
                            studio_core::EntryKind::Prop,
                            prop.name.clone(),
                        ));
                    }
                });
            }
            for panel in lower_panels {
                ui.horizontal(|ui| {
                    ui.label(egui::RichText::new(format!("panel: {}", panel.name)).weak());
                    if ui.small_button("Override").clicked() {
                        edits.push(Edit::AddPanel(panel.clone()));
                    }
                    if ui.small_button("Remove").clicked() {
                        edits.push(Edit::RemoveAreaEntry(
                            studio_core::EntryKind::Panel,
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
                            studio_core::EntryKind::Box,
                            bx.name.clone(),
                        ));
                    }
                });
            }
            for light in lower_lights {
                ui.horizontal(|ui| {
                    ui.label(egui::RichText::new(format!("light: {}", light.name)).weak());
                    if ui.small_button("Override").clicked() {
                        edits.push(Edit::AddLight(light.clone()));
                    }
                    if ui.small_button("Remove").clicked() {
                        edits.push(Edit::RemoveAreaEntry(
                            studio_core::EntryKind::Light,
                            light.name.clone(),
                        ));
                    }
                });
            }
            for lamp in lower_lamps {
                ui.horizontal(|ui| {
                    ui.label(egui::RichText::new(format!("lamp: {}", lamp.name)).weak());
                    if ui.small_button("Override").clicked() {
                        edits.push(Edit::AddLamp(lamp.clone()));
                    }
                    if ui.small_button("Remove").clicked() {
                        edits.push(Edit::RemoveAreaEntry(
                            studio_core::EntryKind::Lamp,
                            lamp.name.clone(),
                        ));
                    }
                });
            }
        });
    if !edits.is_empty() {
        state.apply_many(edits);
    }
}

/// Renders read-only built-in lights and lamps from shipped `fittings.toml`
/// (decision D23), offering a one-click copy into this mod's `area_file`.
fn shipped_lighting_section(
    ui: &mut egui::Ui,
    state: &mut EditorState,
    matches: &dyn Fn(&str) -> bool,
) {
    let (shipped_lights, shipped_lamps) = state.shipped_lights.clone();
    let total = shipped_lights.len() + shipped_lamps.len();
    if total == 0 || state::lights_own(state) {
        return;
    }
    let mut override_all = false;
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
    if override_all {
        let mut edits = Vec::with_capacity(shipped_lights.len() + shipped_lamps.len() + 1);
        edits.push(Edit::SetOwnLights(Some(true)));
        for light in shipped_lights {
            edits.push(Edit::AddLight(light));
        }
        for lamp in shipped_lamps {
            edits.push(Edit::AddLamp(lamp));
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
