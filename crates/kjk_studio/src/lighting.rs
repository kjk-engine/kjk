//! Lighting menu, fitted light kinds, sun controls, placed lights/lamps,
//! ambient effects, room brightness targets, and viewport reach rings.

#![allow(clippy::too_many_arguments)]
use bevy::prelude::*;
use bevy_egui::egui;
use kjk_game::scene::game_to_bevy;
use studio_core::{Edit, Target};

use crate::state::{self, EditorState};
use crate::ui::UiState;

const REACH_PIECES: usize = 48;

/// The sun's details: where it stands seen from the level's middle (its
/// bearing and its height over the horizon), its colour, how strong it is
/// and how far it reaches; the game's sun given back, or one added to a
/// level that has none.
pub(crate) fn sun_details(ui: &mut egui::Ui, state: &mut EditorState, ui_state: &mut UiState) {
    let middle = state.editor.level_middle;
    let own = state.editor.project.area_file.sun.is_some();
    let Some(sun) = state.editor.sun() else {
        ui.label("This level has no sun light.");
        if ui.button("Add sun").clicked() {
            state.pending_commands.push("sun add".into());
        }
        return;
    };
    ui.label(
        egui::RichText::new(if own {
            "Using custom project sun (overrides default)."
        } else {
            "Using default sun. Editing saves a project override."
        })
        .small(),
    );
    let (bearing, height, distance) = studio_core::area::sun_seen_from(&sun, middle);
    let mut changed: Option<studio_core::Sun> = None;
    let mut dragging = false;
    egui::Grid::new("sun").num_columns(2).show(ui, |ui| {
        let (mut b, mut h) = (bearing, height);
        ui.label("Azimuth")
            .on_hover_text("Horizontal angle in degrees (counter-clockwise from east).");
        let response = ui.add(
            egui::DragValue::new(&mut b)
                .speed(0.5)
                .suffix("°")
                .max_decimals(1),
        );
        dragging |= response.dragged();
        ui.end_row();
        ui.label("Elevation")
            .on_hover_text("Angle above the horizon (90° = directly overhead).");
        let height_drag = ui.add(
            egui::DragValue::new(&mut h)
                .speed(0.25)
                .range(-89.0..=89.9)
                .suffix("°")
                .max_decimals(1),
        );
        dragging |= height_drag.dragged();
        ui.end_row();
        if response.changed() || height_drag.changed() {
            changed = Some(studio_core::area::sun_placed(
                &sun,
                middle,
                (b, h, distance),
                &collision::trig::sin_cos_deg,
            ));
        }
        let mut colour = sun.colour;
        ui.label("Color");
        if ui.color_edit_button_rgb(&mut colour).changed() {
            changed = Some(studio_core::Sun {
                colour,
                ..changed.take().unwrap_or_else(|| sun.clone())
            });
        }
        ui.end_row();
        let mut multiplier = sun.multiplier;
        ui.label("Brightness")
            .on_hover_text("Intensity multiplier applied to sun color.");
        let response = ui.add(
            egui::DragValue::new(&mut multiplier)
                .speed(0.01)
                .range(0.0..=8.0)
                .max_decimals(2),
        );
        dragging |= response.dragged();
        if response.changed() {
            changed = Some(studio_core::Sun {
                multiplier,
                ..changed.take().unwrap_or_else(|| sun.clone())
            });
        }
        ui.end_row();
        let mut radius = sun.radius;
        ui.label("Range")
            .on_hover_text("Maximum light range in meters (typically ≥ 100 m for a sun).");
        let response = ui.add(
            egui::DragValue::new(&mut radius)
                .speed(5.0)
                .range(studio_core::area::LEAST_SUN_RADIUS..=20000.0)
                .suffix(" m")
                .max_decimals(0),
        );
        dragging |= response.dragged();
        if response.changed() {
            changed = Some(studio_core::Sun {
                radius,
                ..changed.take().unwrap_or_else(|| sun.clone())
            });
        }
        ui.end_row();
    });
    ui.label(egui::RichText::new(format!("Distance from level center: {distance:.0} m")).small());
    if let Some(sun) = changed {
        if dragging {
            crate::gizmos::drag_edit(state, ui_state, Edit::SetSun(Some(sun)));
        } else {
            state.apply_run("sun", Edit::SetSun(Some(sun)));
        }
    }
    if own {
        let label = if state.editor.game_sun.is_some() {
            "Reset to default sun"
        } else {
            "Remove sun"
        };
        if ui.button(label).clicked() {
            state.apply(Edit::SetSun(None));
        }
    }
}

/// The selected light's reach over the view, in its colour: three rings
/// round it (level, and upright along X and along Y) as wide as it
/// reaches, and a line the way it shines when it has a cone. Drawn each
/// frame over the scene, so selecting a light never draws the scene again,
/// and the rings follow a light while it is dragged.
pub(crate) fn reach_in_view(
    painter: &egui::Painter,
    state: &EditorState,
    camera: &Camera,
    eye: &GlobalTransform,
) {
    if !state.show_lights {
        return;
    }
    let light = match state.editor.selected {
        Some(Target::Light(at)) => state.editor.project.area_file.lights.get(at).cloned(),
        Some(Target::Fitted(at)) => state
            .editor
            .seen_lights
            .get(at)
            .map(|(light, _)| light.clone()),
        _ => None,
    };
    let Some(light) = light else {
        return;
    };
    let Some((at, _)) = state
        .editor
        .selected
        .and_then(|target| state.editor.placement(target))
    else {
        return;
    };
    let centre = Vec3::from_array(at);
    let to_screen = |point: Vec3| {
        let world = game_to_bevy() * point;
        let ahead = (world - eye.translation()).dot(*eye.forward()) > 0.0;
        (ahead)
            .then(|| camera.world_to_viewport(eye, world).ok())
            .flatten()
            .map(|at| egui::pos2(at.x, at.y))
    };
    let strongest = light.colour.iter().fold(0.0f32, |a, b| a.max(*b)).max(1e-6);
    let [r, g, b] = light
        .colour
        .map(|v| (v / strongest * 255.0).clamp(0.0, 255.0) as u8);
    let stroke = egui::Stroke::new(1.5, egui::Color32::from_rgba_unmultiplied(r, g, b, 200));
    let rings: [(Vec3, Vec3); 3] = [(Vec3::X, Vec3::Y), (Vec3::X, Vec3::Z), (Vec3::Y, Vec3::Z)];
    for (u, v) in rings {
        // A ring is cut where it passes behind the camera.
        let mut piece: Vec<egui::Pos2> = Vec::new();
        for step in 0..=REACH_PIECES {
            let angle = step as f32 / REACH_PIECES as f32 * std::f32::consts::TAU;
            let point = centre + (u * angle.cos() + v * angle.sin()) * light.radius;
            match to_screen(point) {
                Some(shown) => piece.push(shown),
                None => {
                    if piece.len() > 1 {
                        painter.add(egui::Shape::line(std::mem::take(&mut piece), stroke));
                    }
                    piece.clear();
                }
            }
        }
        if piece.len() > 1 {
            painter.add(egui::Shape::line(piece, stroke));
        }
    }
    let aim = Vec3::from_array(light.aim);
    if light.cone > 0.0 && aim.length_squared() > 0.0 {
        let tip = centre + aim.normalize() * light.radius;
        if let (Some(from), Some(to)) = (to_screen(centre), to_screen(tip)) {
            painter.line_segment([from, to], stroke);
        }
    }
}

/// The rows of the details panel for a light placed by hand: its colour
/// and strength, reach, cone, strip and reason. A change hands the light
/// as changed to `changed`.
pub(crate) fn light_rows(
    ui: &mut egui::Ui,
    light: &studio_core::Light,
    changed: &mut dyn FnMut(studio_core::Light),
) {
    let mut light = light.clone();
    // Only what a widget says the user changed is an edit: a colour made
    // again every frame from its hue would round, and be an edit each frame.
    let mut touched = false;
    // The light stores one colour: the picker's colour times the strength.
    // The picker's colour and the strength the user set are remembered as
    // they were set, while they still make the light's colour. Otherwise
    // each frame would make the picker's colour full again and move its
    // darkness into the strength, so the picker could not be dragged down
    // and the strength would fall to 0 while it was dragged.
    let id = ui.make_persistent_id("light colour");
    let remembered: Option<([f32; 3], f32)> = ui.data(|data| data.get_temp(id));
    let (mut hue, mut power) = match remembered {
        Some((hue, power))
            if (hue.iter().zip(light.colour)).all(|(h, c)| (h * power - c).abs() <= 1e-4) =>
        {
            (hue, power)
        }
        _ => {
            let strength = light.colour.iter().fold(0.0f32, |a, b| a.max(*b));
            let hue = light.colour.map(|value| {
                if strength > 0.0 {
                    value / strength
                } else {
                    1.0
                }
            });
            (hue, strength)
        }
    };
    let before = hue;
    let mut recoloured = false;
    ui.label("Color");
    ui.horizontal(|ui| {
        recoloured |= ui.color_edit_button_rgb(&mut hue).changed();
        recoloured |= ui
            .add(
                egui::DragValue::new(&mut power)
                    .range(0.0..=4.0)
                    .speed(0.01)
                    .prefix("Intensity "),
            )
            .changed();
    });
    ui.end_row();
    // A black picker colour would lose the colour's hue for good: the
    // strength turns a light off instead.
    if hue.iter().all(|value| *value < 1.0 / 255.0) {
        hue = before;
    }
    if recoloured {
        light.colour = hue.map(|value| value * power);
        ui.data_mut(|data| data.insert_temp(id, (hue, power)));
        touched = true;
    }
    ui.label("Radius");
    touched |= ui
        .add(
            egui::DragValue::new(&mut light.radius)
                .range(0.1..=50.0)
                .speed(0.05)
                .suffix(" m"),
        )
        .changed();
    ui.end_row();
    ui.label("Cone");
    touched |= ui
        .add(egui::Slider::new(&mut light.cone, 0.0..=0.9))
        .on_hover_text("Beam focus: 0 = omnidirectional, 0.2 = hemisphere, 0.7 = spotlight.")
        .changed();
    if light.cone > 0.0 && light.aim == [0.0; 3] {
        light.aim = [0.0, 0.0, -1.0];
    }
    ui.end_row();
    ui.label("Half-length");
    touched |= ui
        .add(
            egui::DragValue::new(&mut light.half)
                .range(0.0..=20.0)
                .speed(0.05)
                .suffix(" m"),
        )
        .changed();
    if light.half > 0.0 && light.way == [0.0; 3] {
        light.way = [1.0, 0.0, 0.0];
    }
    ui.end_row();
    ui.label("Note");
    touched |= ui.text_edit_singleline(&mut light.reason).changed();
    ui.end_row();
    if touched {
        changed(light);
    }
}

/// The details of a lamp placed by hand: its model and mesh, which kind of
/// fitting its texture is read as, and the reason it is there.
/// The details of a Jedi Academy ambient effect: its file, the way it
/// points over the level, and how often it plays. Gives whether a value is
/// being dragged, and whether a drag ended.
pub(crate) fn effect_rows(
    ui: &mut egui::Ui,
    effect: &studio_core::Effect,
    changed: &mut dyn FnMut(studio_core::Effect),
) -> (bool, bool) {
    let (every_least, every_most) = studio_core::area::EVERY;
    let mut effect = effect.clone();
    let (mut dragging, mut released) = (false, false);
    ui.label("Effect");
    ui.label(effect.played_name())
        .on_hover_text("Effect file path from your Jedi Academy install.");
    ui.end_row();
    let mut touched = false;
    ui.label("Pitch")
        .on_hover_text("Vertical tilt in degrees (90° = up, 0° = horizontal, -90° = down).");
    let response = ui.add(
        egui::DragValue::new(&mut effect.pitch)
            .range(-90.0..=90.0)
            .speed(1.0)
            .suffix("°"),
    );
    touched |= response.changed();
    dragging |= response.dragged();
    released |= response.drag_stopped() || response.lost_focus();
    ui.end_row();
    ui.label("Interval")
        .on_hover_text("Repeat interval in seconds (Jedi Academy default: 0.2 s).");
    let response = ui.add(
        egui::DragValue::new(&mut effect.every)
            .range(every_least..=every_most)
            .speed(0.01)
            .suffix(" s"),
    );
    touched |= response.changed();
    dragging |= response.dragged();
    released |= response.drag_stopped() || response.lost_focus();
    ui.end_row();
    if touched {
        changed(effect);
    }
    (dragging, released)
}

pub(crate) fn lamp_rows(
    ui: &mut egui::Ui,
    lamp: &studio_core::Lamp,
    changed: &mut dyn FnMut(studio_core::Lamp),
) {
    let mut lamp = lamp.clone();
    let mut touched = false;
    ui.label("Mesh");
    ui.label(if lamp.mesh.is_empty() {
        "(Whole model)"
    } else {
        lamp.mesh.as_str()
    });
    ui.end_row();
    ui.label("Fitting type")
        .on_hover_text("Whether this lamp uses room or placeable fitting rules.");
    ui.horizontal(|ui| {
        touched |= ui
            .radio_value(&mut lamp.on, studio_core::Fixture::Room, "Room")
            .changed();
        touched |= ui
            .radio_value(&mut lamp.on, studio_core::Fixture::Placeable, "Placeable")
            .changed();
    });
    ui.end_row();
    for (label, degrees, hint) in [
        (
            "Pitch",
            &mut lamp.pitch,
            "Local pitch in degrees (positive tilts forward/down).",
        ),
        (
            "Roll",
            &mut lamp.roll,
            "Local roll in degrees around the forward axis.",
        ),
    ] {
        ui.label(label).on_hover_text(hint);
        touched |= ui
            .add(
                egui::DragValue::new(degrees)
                    .speed(0.5)
                    .range(-180.0..=180.0)
                    .suffix("°")
                    .max_decimals(1),
            )
            .on_hover_text(hint)
            .changed();
        ui.end_row();
    }
    ui.label("Note");
    touched |= ui.text_edit_singleline(&mut lamp.reason).changed();
    ui.end_row();
    if touched {
        changed(lamp);
    }
}

/// The Lighting that Play starts kjk with (`play_lighting`), beside the Play
/// buttons. A choice is kept for the next time the editor opens.
pub(crate) fn play_lighting_menu(ui: &mut egui::Ui, state: &mut EditorState) {
    let shown = crate::play_lighting::choice(state.play_lighting);
    let mut chosen = None;
    egui::ComboBox::from_id_salt("play-lighting")
        .selected_text(shown.name)
        .width(130.0)
        .show_ui(ui, |ui| {
            for choice in &crate::play_lighting::CHOICES {
                if ui
                    .selectable_label(choice.value == state.play_lighting, choice.name)
                    .on_hover_text(choice.hint)
                    .clicked()
                {
                    chosen = Some(choice.value);
                }
            }
        })
        .response
        .on_hover_text(format!(
            "Lighting mode for Play / Play here. {} Does not change your game settings.",
            shown.hint
        ));
    if let Some(value) = chosen {
        state
            .pending_commands
            .push(format!("play lighting {}", value.unwrap_or("options")));
    }
}

pub(crate) fn lighting_menu(ui: &mut egui::Ui, state: &mut EditorState) {
    use kjk_game::light_mode::Mode;
    ui.menu_button("Lighting", |ui| {
        // Whether this mod adds to or replaces the level's built-in lights (D23).
        if state.editor.project.map.is_none() {
            let own = state::lights_own(state);
            ui.label(
                egui::RichText::new(if own {
                    "Replacing built-in lights with this mod's lights (own_lights = true)."
                } else {
                    "Mod lights and lamps add to kjk's built-in lights."
                })
                .small(),
            );
            if own {
                if ui
                    .button("Reset to built-in lights")
                    .on_hover_text(
                        "Clear own_lights so this mod adds to kjk's built-in lights instead of \
                         replacing them.",
                    )
                    .clicked()
                {
                    state.pending_commands.push("lights own reset".into());
                    ui.close();
                }
            } else if ui
                .button("Replace built-in lights (own_lights)")
                .on_hover_text(
                    "Set own_lights = true to turn off kjk's built-in lights for this level.",
                )
                .clicked()
            {
                state.pending_commands.push("lights own on".into());
                ui.close();
            }
            ui.separator();
        }
        // The rules the project changed, and the step that gives all of its
        // lighting to kjk's light data.
        {
            let kinds = state::kinds_own(state).len();
            let levels = state::levels_own(state);
            if kinds > 0 || levels {
                let mut held = Vec::new();
                if kinds > 0 {
                    held.push(format!("{kinds} fitting types"));
                }
                if levels {
                    held.push("room brightness targets".to_string());
                }
                ui.label(
                    egui::RichText::new(format!(
                        "Project overrides: {} (this project only).",
                        held.join(" and ")
                    ))
                    .small(),
                );
            }
            // The bake the project keeps, which play with the project uses.
            let kept = state::bake_kept(state);
            ui.label(
                egui::RichText::new(match &kept {
                    Some(_) => "This project includes a baked lightmap for this level.",
                    None => "No saved bake in this project (uses original lightmaps in play).",
                })
                .small(),
            );
            let shown_is_kept = kept.is_some() && state.bake == kept;
            if ui
                .add_enabled(
                    state.bake.is_some() && !shown_is_kept,
                    egui::Button::new("Save active bake to project"),
                )
                .on_hover_text(
                    "Copy the currently previewed bake into this project, replacing any saved \
                     bake.",
                )
                .on_disabled_hover_text("Preview a different bake first to save it to the project.")
                .clicked()
            {
                state.pending_commands.push("bake keep".into());
                ui.close();
            }
            if kept.is_some() && ui.button("Remove project bake").clicked() {
                state.pending_commands.push("bake drop".into());
                ui.close();
            }
            ui.separator();
            if state::lights_own(state)
                || !state.editor.project.area_file.lights.is_empty()
                || !state.editor.project.area_file.lamps.is_empty()
                || !state::kinds_own(state).is_empty()
            {
                ui.label(
                    egui::RichText::new(
                        "Lighting overrides are saved in this mod folder. Developers can publish \
                         them with `cargo xtask publish-lights <mod folder>`.",
                    )
                    .small()
                    .weak(),
                );
            }
            ui.separator();
        }
        // The Lighting the view is drawn with, as a player's options set it.
        let lit = kjk_game::rolloff::forced();
        for (value, label, hint) in [
            (
                "classic",
                "Classic",
                "Draw the view with the original game's lighting, as a player under Classic sees it.",
            ),
            (
                "enhanced",
                "Enhanced",
                "Draw the view with kjk's Enhanced lighting.",
            ),
            (
                kjk_game::lighting_bakes::SETTING_VALUE,
                "Enhanced Lightmaps",
                "Draw the view with Enhanced lighting and the downloaded baked lightmaps.",
            ),
        ] {
            if ui
                .radio(lit == Some(value), label)
                .on_hover_text(hint)
                .clicked()
            {
                state.pending_commands.push(format!("lighting {value}"));
                ui.close();
            }
        }
        ui.separator();
        for (mode, label, hint) in [
            (Mode::Off, "Original", "Original game lightmaps."),
            (
                Mode::Live,
                "Live lights",
                "Real-time preview of fitted lights over dimmed base lightmaps.",
            ),
            (
                Mode::LampsOnly,
                "Lights only",
                "Fitted and placed lights only, without base lightmaps.",
            ),
            (
                Mode::Baked,
                "Baked",
                "Baked lightmaps generated from the level's lights.",
            ),
        ] {
            if ui
                .radio(state.light_view == mode, label)
                .on_hover_text(hint)
                .clicked()
            {
                state.light_view = mode;
                if mode == Mode::Baked && state.bake.is_none() {
                    state.bake = state.setup.bakes.first().cloned();
                }
            }
        }
        if !state.setup.bakes.is_empty() {
            ui.menu_button("Preview bake", |ui| {
                for bake in state.setup.bakes.clone() {
                    let label = bake
                        .ancestors()
                        .nth(2)
                        .and_then(|folder| folder.file_name())
                        .map_or_else(
                            || bake.display().to_string(),
                            |name| name.to_string_lossy().into_owned(),
                        );
                    if ui
                        .radio(state.bake.as_ref() == Some(&bake), label)
                        .clicked()
                    {
                        state.bake = Some(bake);
                        state.light_view = Mode::Baked;
                    }
                }
            });
        }
        ui.separator();
        let lights_key = state.keys.map.say(crate::keys::Action::ShowLights);
        let lights_label = if lights_key.is_empty() {
            "Show lights".to_string()
        } else {
            format!("Show lights   {lights_key}")
        };
        ui.checkbox(&mut state.show_lights, lights_label);
        ui.checkbox(&mut state.show_levels, "Room brightness");
        ui.checkbox(&mut state.show_heat, "Heat")
            .on_hover_text("The hot air over sunlit ground, and its mirages.");
        ui.checkbox(&mut state.show_eyes, "Eyes")
            .on_hover_text("How the picture adapts to bright and dark places, and the glare.");
        ui.checkbox(&mut state.show_sky, "Sky")
            .on_hover_text("The suns, the air and the colors of the area's sky.");
        ui.separator();
        let baking = state.bake_job.is_some();
        // A kept bake made before the lights were changed.
        if state::bake_stale(state) {
            ui.colored_label(
                egui::Color32::from_rgb(255, 190, 90),
                "Saved bake is out of date.",
            );
            if ui
                .add_enabled(
                    !baking && state.setup.tools,
                    egui::Button::new("Re-bake & save"),
                )
                .on_hover_text("Save, bake current lighting, and replace the project's saved bake.")
                .on_disabled_hover_text(if baking {
                    "A bake is running."
                } else {
                    crate::state::NO_TOOLS
                })
                .clicked()
            {
                state.pending_commands.push("bake renew".into());
                ui.close();
            }
            ui.separator();
        }
        if ui
            .add_enabled(
                !baking && state.setup.tools,
                egui::Button::new("Bake lighting"),
            )
            .on_hover_text(
                "Save and bake lightmaps for this level using current lights and bake.toml \
                 settings.",
            )
            .on_disabled_hover_text(if baking {
                "A bake is running."
            } else {
                crate::state::NO_TOOLS
            })
            .clicked()
        {
            state.pending_commands.push("bake".into());
            ui.close();
        }
        if state.setup.bakes.len() >= 2
            && ui
                .button("Toggle previous bake")
                .on_hover_text("Switch between the two most recent bakes.")
                .clicked()
        {
            state.pending_commands.push("bake compare".into());
        }
        let walk_key = state.keys.map.say(crate::keys::Action::Walk);
        let walk_label = if walk_key.is_empty() {
            "Walk".to_string()
        } else {
            format!("Walk   {walk_key}")
        };
        let walk_hint = if walk_key.is_empty() {
            "Save and launch walk mode with current viewport lighting.".to_string()
        } else {
            format!("Save and launch walk mode with current viewport lighting ({walk_key}).")
        };
        if ui.button(walk_label).on_hover_text(walk_hint).clicked() {
            state.pending_commands.push("walk".into());
            ui.close();
        }
    });
}

/// The selected fitted light's kind of fitting, changed for every lamp of
/// it in every level of the game: whether it is a lamp, its strength,
/// reach, colour and cone, and why it was changed.
pub(crate) fn kind_section(ui: &mut egui::Ui, state: &mut EditorState) {
    let kind = match state::selected_kind(state) {
        Ok(kind) => kind,
        Err(why) => {
            ui.label(egui::RichText::new(why).small().weak());
            return;
        }
    };
    ui.separator();
    ui.label(
        egui::RichText::new(format!(
            "Fitting type: {} ({})",
            kind.texture,
            kind.on.word()
        ))
        .strong(),
    );
    ui.label(
        egui::RichText::new("Changes affect every fitting using this texture across all levels.")
            .small()
            .weak(),
    );
    let mut changed = kind.clone();
    let mut is_lamp = changed.shine.is_some();
    let mut touched = false;
    egui::Grid::new("kind").num_columns(2).show(ui, |ui| {
        ui.label("Lamp");
        if ui.checkbox(&mut is_lamp, "Emits light").changed() {
            touched = true;
            if is_lamp && changed.shine.is_none() {
                changed.shine = Some(studio_core::Shine {
                    form: "point".to_string(),
                    colour: [1.0, 0.95, 0.85],
                    reach: 6.0,
                    strength: 1.0,
                    cone: 0.0,
                    line: false,
                    gather: false,
                    off: None,
                    bright: false,
                    longest: None,
                    tint: false,
                    always: false,
                    grow: false,
                    dark: false,
                    lift: None,
                    door: false,
                });
            } else if !is_lamp {
                changed.shine = None;
            }
        }
        ui.end_row();
        if let Some(shine) = &mut changed.shine {
            ui.label("Form");
            ui.label(shine.form.as_str());
            ui.end_row();
            ui.label("Strength");
            touched |= ui
                .add(
                    egui::DragValue::new(&mut shine.strength)
                        .range(0.0..=4.0)
                        .speed(0.01),
                )
                .changed();
            ui.end_row();
            ui.label("Radius");
            touched |= ui
                .add(
                    egui::DragValue::new(&mut shine.reach)
                        .range(0.1..=20.0)
                        .speed(0.05)
                        .suffix(" m"),
                )
                .changed();
            ui.end_row();
            ui.label("Color");
            touched |= ui.color_edit_button_rgb(&mut shine.colour).changed();
            ui.end_row();
            ui.label("Cone");
            touched |= ui
                .add(egui::Slider::new(&mut shine.cone, 0.0..=0.9))
                .changed();
            ui.end_row();
        }
        ui.label("Note");
        touched |= ui.text_edit_singleline(&mut changed.reason).changed();
        ui.end_row();
    });
    if touched {
        state::set_kind_run(state, changed);
    }
}

/// The Room levels window: each room's level as its stored lightmaps show
/// it, and the level the bake aims it at, changed here and saved to the
/// module's levels file.
pub(crate) fn room_levels(ctx: &egui::Context, state: &mut EditorState) {
    if !state.show_levels {
        return;
    }
    let mut open = true;
    let mut edits: Vec<(String, Option<f32>)> = Vec::new();
    egui::Window::new("Room brightness")
        .open(&mut open)
        .default_width(420.0)
        .show(ctx, |ui| {
            let entry = &state.bake_entry;
            let source = match (&entry.levels, entry.share) {
                (Some(file), _) => format!("targets from {file}"),
                (None, Some(share)) => format!(
                    "{share}× baseline{}",
                    entry
                        .ceiling
                        .map_or_else(String::new, |most| format!(", cap {most}"))
                ),
                (None, None) => "default settings".into(),
            };
            ui.label(format!(
                "Bake config for {}: {source} ({} baseline{}{}).",
                state.editor.project.module,
                entry.of,
                if entry.even { "" } else { ", uneven" },
                if entry.sun { ", sun enabled" } else { "" },
            ));
            ui.label(
                egui::RichText::new(
                    "Stored and Lit measure average room brightness from original lightmaps. \
                     Setting a Target overrides brightness during baking.",
                )
                .small()
                .weak(),
            );
            let Some(measures) = state.room_measures.clone() else {
                ui.label("Measuring room brightness (switch out of Baked view to measure)…");
                return;
            };
            egui::ScrollArea::vertical()
                .max_height(360.0)
                .show(ui, |ui| {
                    egui::Grid::new("levels")
                        .num_columns(4)
                        .striped(true)
                        .show(ui, |ui| {
                            for title in ["Room", "Stored", "Lit", "Target"] {
                                ui.label(egui::RichText::new(title).strong());
                            }
                            ui.end_row();
                            for measure in measures {
                                ui.label(&measure.room);
                                ui.label(format!("{:.3}", measure.original));
                                ui.label(format!("{:.3}", measure.lit));
                                match state.editor.project.levels.get(&measure.room).copied() {
                                    Some(mut level) => {
                                        ui.horizontal(|ui| {
                                            if ui
                                                .add(
                                                    egui::DragValue::new(&mut level)
                                                        .range(0.0..=4.0)
                                                        .speed(0.002)
                                                        .max_decimals(4),
                                                )
                                                .changed()
                                            {
                                                edits.push((measure.room.clone(), Some(level)));
                                            }
                                            if ui
                                                .small_button("x")
                                                .on_hover_text("Clear target")
                                                .clicked()
                                            {
                                                edits.push((measure.room.clone(), None));
                                            }
                                        });
                                    }
                                    None => {
                                        if ui
                                            .small_button("Set")
                                            .on_hover_text("Use current Lit value as target")
                                            .clicked()
                                        {
                                            edits.push((measure.room.clone(), Some(measure.lit)));
                                        }
                                    }
                                }
                                ui.end_row();
                            }
                        });
                });
        });
    state.show_levels = open;
    for (room, level) in edits {
        let key = format!("level {room}");
        state.apply_run(&key, Edit::SetLevel(room, level));
    }
}
