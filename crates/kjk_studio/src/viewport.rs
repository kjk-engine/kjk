//! 3D viewport overlay: gizmo interaction, picking, marquee selection,
//! outline drawing, measure tool, nav-link placement, and screen labels.

#![allow(clippy::too_many_arguments)]
use bevy::prelude::*;
use bevy_egui::egui;
use kjk_game::scene::{FlyCamera, game_to_bevy};
use studio_core::{Edit, Kind, Target};
use transform_gizmo_egui::{Gizmo, GizmoConfig, GizmoExt, GizmoOrientation, GizmoResult};

use crate::assets::place;
use crate::details::place_at;
use crate::gizmos::gizmo_facing;
use crate::state::{self, EditorState};
use crate::ui::{Asset as StudioAsset, LABELS, Tool, UiState};

/// Viewer mode's view (`EditorState::viewer`): the whole window, with no
/// marker, label, gizmo or panel over it. For its first seconds a line
/// says how to leave it.
pub(crate) fn bare(root: &mut egui::Ui, state: &EditorState, ui_state: &mut UiState) {
    egui::CentralPanel::default()
        .frame(egui::Frame::NONE)
        .show(root, |ui| {
            let rect = ui.max_rect();
            ui_state.viewport = rect;
            ui.allocate_rect(rect, egui::Sense::click_and_drag());
            if let Some(since) = state.viewer_since
                && since.elapsed().as_secs_f32() < VIEWER_HINT_S
            {
                let keys = state.keys.map.shown(crate::keys::Action::Viewer);
                let hint = if keys.is_empty() {
                    "Viewer mode. Send `viewer off` to show the panels again.".to_string()
                } else {
                    format!("Viewer mode. Press {keys} to show the panels again.")
                };
                ui.painter().text(
                    rect.center_top() + egui::vec2(0.0, 24.0),
                    egui::Align2::CENTER_TOP,
                    hint,
                    egui::FontId::proportional(16.0),
                    egui::Color32::WHITE,
                );
                ui.ctx().request_repaint();
            }
        });
}

/// How long viewer mode's hint shows, seconds.
const VIEWER_HINT_S: f32 = 4.0;

pub(crate) fn viewport(
    root: &mut egui::Ui,
    state: &mut EditorState,
    ui_state: &mut UiState,
    cameras: &Query<(&Camera, &GlobalTransform), With<FlyCamera>>,
    looking: bool,
) {
    let ctx = root.ctx().clone();
    let ctx = &ctx;
    egui::CentralPanel::default()
        .frame(egui::Frame::NONE)
        .show(root, |ui| {
            let rect = ui.max_rect();
            ui_state.viewport = rect;
            let response = ui.allocate_rect(rect, egui::Sense::click_and_drag());
            let Some((camera, eye)) = cameras.iter().next() else {
                return;
            };
            let painter = ctx
                .layer_painter(egui::LayerId::new(
                    egui::Order::Background,
                    egui::Id::new("editor labels"),
                ))
                .with_clip_rect(rect);
            let icons = ui_state
                .icons
                .get_or_insert_with(|| crate::markers::Icons::new(ctx));
            let shown = crate::markers::layout(state, camera, eye);
            // Under the markers, so each line ends at a marker's edge.
            crate::links::in_view(&painter, state, camera, eye);
            crate::markers::draw(&painter, icons, &shown, state.editor.selected);
            labels(&painter, state, ui_state, camera, eye);
            crate::lighting::reach_in_view(&painter, state, camera, eye);
            crate::hearing::in_view(&painter, state, camera, eye);
            // An edit that was refused says why over the view for a few
            // seconds, where the eye is.
            if let Some((when, why)) = &state.refusal
                && when.elapsed().as_secs_f32() < 5.0
            {
                let galley = painter.layout(
                    why.clone(),
                    egui::FontId::proportional(14.0),
                    egui::Color32::WHITE,
                    (rect.width() - 80.0).max(120.0),
                );
                let at = egui::pos2(rect.center().x - galley.size().x * 0.5, rect.top() + 16.0);
                let back = egui::Rect::from_min_size(at, galley.size()).expand(8.0);
                painter.rect_filled(back, 4.0, egui::Color32::from_rgb(150, 40, 40));
                painter.galley(at, galley, egui::Color32::WHITE);
            }
            let on_outline = outline_in_view(
                ui,
                &response,
                &painter,
                state,
                ui_state,
                (camera, eye),
                cameras,
            );

            let on_lane = !looking
                && crate::sky::lanes::in_view(ui, &response, &painter, state, (camera, eye));
            let on_outline = on_outline || on_lane;

            // The gizmo on the selection.
            let mut on_gizmo = on_outline;
            let several = state.editor.selection().len() > 1;
            if let Some(target) = state.editor.selected
                && let Some(modes) = if several {
                    crate::gizmos::modes_of_several(ui_state.tool, &state.editor)
                } else {
                    crate::gizmos::modes(ui_state.tool, target)
                }
                && let Some(transform) = crate::gizmos::gizmo_transform(state, target)
                && !looking
                && !on_outline
            {
                // The gizmo keeps handles of the modes it had before
                // (transform-gizmo 0.11): a change of modes makes a new one.
                if ui_state.gizmo_modes != Some(modes) {
                    ui_state.gizmo = Gizmo::default();
                    ui_state.gizmo_modes = Some(modes);
                }
                let to_bevy = Mat4::from_quat(game_to_bevy());
                let view = eye.to_matrix().inverse() * to_bevy;
                let projection = camera.clip_from_view();
                // The camera draws the whole window, under the panels, so
                // the gizmo is placed on the camera's viewport, not on the
                // view's part of the window: placed on that part, it stood
                // off its object toward the part's middle.
                let drawn_on = camera
                    .logical_viewport_rect()
                    .map(|area| {
                        egui::Rect::from_min_max(
                            egui::pos2(area.min.x, area.min.y),
                            egui::pos2(area.max.x, area.max.y),
                        )
                    })
                    .unwrap_or(rect);
                ui_state.gizmo.update_config(GizmoConfig {
                    view_matrix: crate::gizmos::rows(view),
                    projection_matrix: crate::gizmos::rows(projection),
                    viewport: drawn_on,
                    modes,
                    // A lamp turns about its own axes, to lay it along a
                    // wall.
                    orientation: if ui_state.tool == Tool::Scale
                        || (ui_state.tool == Tool::Rotate && matches!(target, Target::Lamp(_)))
                    {
                        GizmoOrientation::Local
                    } else {
                        GizmoOrientation::Global
                    },
                    snapping: ui_state.snapping,
                    snap_distance: ui_state.snap_distance,
                    snap_angle: ui_state.snap_angle.to_radians(),
                    snap_scale: 0.1,
                    pixels_per_point: ctx.pixels_per_point(),
                    ..GizmoConfig::default()
                });
                // A free move (the gizmo's middle dragged): the mouse wheel
                // takes the selection nearer or farther.
                let eye_at = (game_to_bevy().inverse() * eye.translation()).as_dvec3();
                let shares = crate::gizmos::free_move(
                    ctx,
                    ui_state,
                    (camera, eye),
                    &transform,
                    eye_at,
                    rect,
                );
                let given = match shares {
                    Some((before, _)) => {
                        let mut given = transform;
                        given.translation = crate::gizmos::to_mint(state::along_view(
                            eye_at,
                            crate::gizmos::from_mint(transform.translation),
                            1.0 / before,
                        ));
                        given
                    }
                    None => transform,
                };
                // The gizmo is drawn in the view's part of the window alone:
                // a selection behind a panel does not put its handles over
                // the outliner or the details.
                let interacted = ui
                    .scope(|ui| {
                        ui.set_clip_rect(ui.clip_rect().intersect(rect));
                        ui_state.gizmo.interact(ui, &[given])
                    })
                    .inner;
                // The gizmo moves the selection on its plane; the free move
                // takes it along the line from the camera from there.
                let interacted = interacted.map(|(result, mut moved)| {
                    if let (Some((_, after)), GizmoResult::Translation { .. }) = (shares, result) {
                        for moved in &mut moved {
                            moved.translation = crate::gizmos::to_mint(state::along_view(
                                eye_at,
                                crate::gizmos::from_mint(moved.translation),
                                after,
                            ));
                        }
                    }
                    (result, moved)
                });
                if let Some((result, moved)) = interacted {
                    on_gizmo = true;
                    if several && let Some(moved) = moved.first() {
                        // Everything selected moves, or turns round the
                        // middle of it, by what the gizmo did.
                        let was = (transform.translation, gizmo_facing(&transform));
                        let edits = match result {
                            GizmoResult::Translation { .. } => {
                                let by = [
                                    moved.translation.x - was.0.x,
                                    moved.translation.y - was.0.y,
                                    moved.translation.z - was.0.z,
                                ]
                                .map(|v| v as f32);
                                state.editor.moves_by(by)
                            }
                            GizmoResult::Rotation { .. } | GizmoResult::Arcball { .. } => {
                                let turned =
                                    (gizmo_facing(moved) - was.1 + 540.0).rem_euclid(360.0) - 180.0;
                                let centre = [was.0.x, was.0.y, was.0.z].map(|v| v as f32);
                                state.editor.turns_round(
                                    centre,
                                    turned,
                                    collision::trig::sin_cos_deg(turned),
                                )
                            }
                            GizmoResult::Scale { .. } => Vec::new(),
                        };
                        if !edits.is_empty() {
                            if ui_state.dragging {
                                state.apply_many_continuing(edits);
                            } else {
                                state.apply_many(edits);
                                ui_state.dragging = true;
                            }
                        }
                    } else if let Some(moved) = moved.first() {
                        let lamp = match target {
                            Target::Lamp(at) => {
                                state.editor.project.area_file.lamps.get(at).cloned()
                            }
                            _ => None,
                        };
                        for edit in
                            crate::gizmos::gizmo_edits(target, lamp.as_ref(), &result, moved)
                        {
                            crate::gizmos::drag_edit(state, ui_state, edit);
                        }
                    }
                }
                on_gizmo |= ui_state.gizmo.is_focused();
            }
            state.dragging = ui_state.dragging;
            if !ctx.input(|input| input.pointer.primary_down()) && !ctx.egui_is_using_pointer() {
                // A room let go with snapping on meets the nearest seam. A
                // door let go near a doorway stands in it. Anything else
                // lines up with what stands near it.
                //
                // A room or a door is put so only after a move of it alone.
                // It was after a turn too, which put a turned door back to
                // its doorway's facing, and after a move of several
                // things, where it moved the one and not the others.
                if ui_state.dragging && ui_state.snapping {
                    let moved_alone =
                        ui_state.tool == Tool::Move && state.editor.selection().len() == 1;
                    match state.editor.selected {
                        Some(Target::Room(at)) => {
                            if moved_alone {
                                state::snap_to_seam(state, at, true);
                            }
                        }
                        Some(target @ Target::Object(Kind::Door, _)) => {
                            if moved_alone {
                                let _ = state::snap_door(state, target, state::DOOR_REACH, true);
                            }
                        }
                        Some(_) if ui_state.tool == Tool::Move => {
                            let _ = state::align_selected(state, state::ALIGN_REACH, true);
                        }
                        _ => {}
                    }
                }
                ui_state.dragging = false;
                ui_state.free_move = None;
            }

            // The listening tool puts the listener where the pointer is.
            let listens = ui_state.tool == Tool::Listen;
            if listens
                && !looking
                && (response.clicked() || response.dragged_by(egui::PointerButton::Primary))
                && let Some(at) = response.interact_pointer_pos()
            {
                let place = place_at(state, cameras, Some(Vec2::new(at.x, at.y)));
                crate::hearing::stand(state, place);
            }
            // A click picks what is under the pointer. With the measuring
            // tool it marks the place under the pointer instead.
            if response.clicked()
                && !listens
                && !on_gizmo
                && let Some(at) = response.interact_pointer_pos()
            {
                if ui_state.tool == Tool::Measure {
                    let place = place_at(state, cameras, Some(Vec2::new(at.x, at.y)));
                    if ui_state.measure.len() >= 2 {
                        ui_state.measure.clear();
                    }
                    ui_state.measure.push(place);
                } else {
                    state.pending_pick = Some(Vec2::new(at.x, at.y));
                    state.pending_pick_adds = ctx.input(|input| input.modifiers.command);
                }
            }
            if ui_state.tool == Tool::Measure && !ui_state.measure.is_empty() {
                let to_screen = |point: [f32; 3]| {
                    let world = game_to_bevy() * Vec3::from_array(point);
                    (camera.world_to_viewport(eye, world).ok()).map(|at| egui::pos2(at.x, at.y))
                };
                let painter = ui.painter_at(rect);
                let colour = egui::Color32::from_rgb(120, 220, 255);
                let marks: Vec<Option<egui::Pos2>> = ui_state
                    .measure
                    .iter()
                    .map(|place| to_screen(*place))
                    .collect();
                for mark in marks.iter().flatten() {
                    painter.circle_filled(*mark, 4.0, colour);
                }
                if let [a, b] = ui_state.measure.as_slice() {
                    let flat = ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2)).sqrt();
                    let all = (flat.powi(2) + (a[2] - b[2]).powi(2)).sqrt();
                    if let [Some(from), Some(to)] = marks.as_slice() {
                        painter.line_segment([*from, *to], egui::Stroke::new(2.0, colour));
                        let middle =
                            egui::pos2((from.x + to.x) * 0.5, (from.y + to.y) * 0.5 - 14.0);
                        let text =
                            format!("{all:.2} m (horiz {flat:.2} m, vert {:.2} m)", b[2] - a[2]);
                        let galley = painter.layout_no_wrap(
                            text,
                            egui::FontId::proportional(14.0),
                            egui::Color32::WHITE,
                        );
                        let back = egui::Rect::from_center_size(middle, galley.size()).expand(5.0);
                        painter.rect_filled(back, 3.0, egui::Color32::from_black_alpha(190));
                        painter.galley(
                            back.min + egui::vec2(5.0, 5.0),
                            galley,
                            egui::Color32::WHITE,
                        );
                    }
                }
            }
            // A drag from an empty part of the view selects everything whose
            // marker lies in its box (with Ctrl, joins the selection).
            if response.drag_started_by(egui::PointerButton::Primary)
                && !listens
                && !on_gizmo
                && !looking
                && let Some(at) = response.interact_pointer_pos()
            {
                ui_state.boxing = Some(at);
            }
            if let Some(from) = ui_state.boxing {
                let to = ctx.pointer_latest_pos().unwrap_or(from);
                let area = egui::Rect::from_two_pos(from, to);
                let painter = ctx.layer_painter(egui::LayerId::new(
                    egui::Order::Foreground,
                    egui::Id::new("selection box"),
                ));
                painter.rect_filled(
                    area,
                    0.0,
                    egui::Color32::from_rgba_unmultiplied(120, 180, 255, 30),
                );
                painter.rect_stroke(
                    area,
                    0.0,
                    egui::Stroke::new(1.5, egui::Color32::from_rgb(120, 180, 255)),
                    egui::StrokeKind::Inside,
                );
                if !ctx.input(|input| input.pointer.primary_down()) {
                    ui_state.boxing = None;
                    if area.width() > 4.0 && area.height() > 4.0 {
                        let shown = crate::markers::layout(state, camera, eye);
                        // The sun and the lights the game places at
                        // fittings are left out: they are not moved,
                        // copied or deleted with the rest. Each is
                        // still selected by a click.
                        let inside: Vec<Target> = (shown.iter())
                            .filter(|marker| area.contains(marker.at))
                            .map(|marker| marker.target)
                            .filter(|target| !matches!(target, Target::Sun | Target::Fitted(_)))
                            .collect();
                        let mut all = if ctx.input(|input| input.modifiers.command) {
                            state.editor.selection()
                        } else {
                            Vec::new()
                        };
                        for target in inside {
                            if !all.contains(&target) {
                                all.push(target);
                            }
                        }
                        state.say(format!("{} selected", all.len()));
                        state.editor.select_all(all);
                    }
                }
            }
            // An asset dropped from the picker is placed where the pointer
            // meets the level.
            if let Some(asset) = response.dnd_release_payload::<StudioAsset>() {
                let point = ctx.pointer_interact_pos().map(|at| Vec2::new(at.x, at.y));
                let at = place_at(state, cameras, point);
                place(state, &asset, at, ui_state.snapping);
            }
        });
}

/// The selected trigger's or encounter's outline over the view, its points
/// dragged along the floor; and an outline being drawn, each click on the
/// floor its next point. Whether the pointer is busy with it.
pub(crate) fn outline_in_view(
    ui: &egui::Ui,
    response: &egui::Response,
    painter: &egui::Painter,
    state: &mut EditorState,
    ui_state: &mut UiState,
    (camera, eye): (&Camera, &GlobalTransform),
    cameras: &Query<(&Camera, &GlobalTransform), With<FlyCamera>>,
) -> bool {
    let to_screen = |point: [f32; 3]| {
        let world = game_to_bevy() * Vec3::from_array(point);
        camera
            .world_to_viewport(eye, world)
            .ok()
            .map(|at| egui::pos2(at.x, at.y))
    };
    let floor_under = |state: &mut EditorState, at: egui::Pos2| {
        state::ray_at(cameras, Vec2::new(at.x, at.y)).and_then(|ray| state::ground(state, ray))
    };
    let colour = egui::Color32::from_rgb(255, 200, 60);
    // The links between floors: an arc from where characters leave to
    // where they land, green where they cross it, red where not.
    let checks = state.nav_facts.as_ref().map(|nav| nav.links.clone());
    for (at, link) in state.editor.project.area_file.links.iter().enumerate() {
        let tint = match checks.as_ref().and_then(|checks| checks.get(at)) {
            Some(Ok(info)) if info.speed_warning.is_some() => crate::theme::WARN,
            Some(Ok(_)) => egui::Color32::from_rgb(120, 220, 120),
            Some(Err(_)) => egui::Color32::from_rgb(235, 110, 90),
            None => egui::Color32::from_rgb(230, 210, 120),
        };
        let top = link.from[2].max(link.to[2]) + 0.8;
        let points: Vec<egui::Pos2> = (0..=12)
            .filter_map(|step| {
                let t = step as f32 / 12.0;
                let along: [f32; 3] = std::array::from_fn(|axis| {
                    link.from[axis] + (link.to[axis] - link.from[axis]) * t
                });
                let lift = 4.0 * t * (1.0 - t) * (top - along[2].max(link.from[2].min(link.to[2])));
                to_screen([along[0], along[1], along[2] + lift.max(0.0)])
            })
            .collect();
        painter.add(egui::Shape::line(points, egui::Stroke::new(2.5, tint)));
        if let (Some(leave), Some(land)) = (to_screen(link.from), to_screen(link.to)) {
            painter.circle_stroke(leave, 5.0, egui::Stroke::new(2.0, tint));
            painter.circle_filled(land, 5.0, tint);
        }
    }
    // A link is placed while its section of the details is shown, which
    // says how to stop: with the navigation mesh shown and nothing
    // selected (`nav_links`). The mode went on without it, taking the
    // view's clicks with nothing on screen that said so.
    if !state.show_nav || state.editor.selected.is_some() {
        ui_state.placing_link = None;
    }
    if let Some((kind, leave)) = ui_state.placing_link {
        if let Some(from) = leave
            && let Some(at) = to_screen(from)
        {
            painter.circle_stroke(at, 6.0, egui::Stroke::new(2.0, colour));
        }
        if response.clicked()
            && let Some(at) = response.interact_pointer_pos()
            && let Some(point) = floor_under(state, at)
        {
            match leave {
                None => ui_state.placing_link = Some((kind, Some(point))),
                Some(from) => {
                    state.apply(Edit::AddLink(studio_core::area::NavLink {
                        name: String::new(),
                        kind,
                        from,
                        to: point,
                    }));
                    ui_state.placing_link = None;
                }
            }
        }
        if ui.input(|input| input.key_pressed(egui::Key::Escape)) {
            ui_state.placing_link = None;
        }
        return true;
    }
    // The selected encounter's spawn points, each a ring with a tick the
    // way it faces.
    if let Some(Target::Object(Kind::Encounter, index)) = state.editor.selected {
        let spawn_colour = egui::Color32::from_rgb(255, 120, 200);
        for (at, facing) in studio_core::git::spawn_points(&state.editor.project.git, index) {
            let ahead = [
                at[0] + facing.cos() * 0.6,
                at[1] + facing.sin() * 0.6,
                at[2],
            ];
            if let (Some(centre), Some(tip)) = (to_screen(at), to_screen(ahead)) {
                painter.circle_stroke(centre, 6.0, egui::Stroke::new(2.0, spawn_colour));
                painter.line_segment([centre, tip], egui::Stroke::new(2.0, spawn_colour));
            }
        }
    }
    // Spawn points placed: each click on the floor adds one.
    if let Some(target @ Target::Object(Kind::Encounter, index)) = ui_state.spawning {
        if state.editor.selected != Some(target) {
            ui_state.spawning = None;
        } else {
            if response.clicked()
                && let Some(at) = response.interact_pointer_pos()
                && let Some(point) = floor_under(state, at)
            {
                let mut points = studio_core::git::spawn_points(&state.editor.project.git, index);
                points.push((point, 0.0));
                state.apply(Edit::SpawnPoints(target, points));
            }
            if ui.input(|input| {
                input.key_pressed(egui::Key::Enter) || input.key_pressed(egui::Key::Escape)
            }) {
                ui_state.spawning = None;
            }
            return true;
        }
    }
    // Drawing: each click adds a point, Enter ends, Escape drops it. It
    // ends too when its trigger or encounter is no longer the one
    // selected, as placing spawn points does. It went on, with its Done
    // and Cancel buttons gone from the details, and Enter gave the outline
    // to whatever stood at the remembered place in the list by then.
    if let Some((target, _)) = &ui_state.drawing
        && state.editor.selected != Some(*target)
    {
        ui_state.drawing = None;
    }
    if let Some((_, points)) = ui_state.drawing.as_mut() {
        if response.clicked()
            && let Some(at) = response.interact_pointer_pos()
            && let Some(point) = floor_under(state, at)
        {
            points.push(point);
        }
        let shown: Vec<egui::Pos2> = points.iter().filter_map(|p| to_screen(*p)).collect();
        painter.add(egui::Shape::line(
            shown.clone(),
            egui::Stroke::new(2.0, colour),
        ));
        for at in &shown {
            painter.circle_filled(*at, 5.0, colour);
        }
        let (enter, escape) = ui.input(|input| {
            (
                input.key_pressed(egui::Key::Enter),
                input.key_pressed(egui::Key::Escape),
            )
        });
        if escape {
            ui_state.drawing = None;
        } else if enter {
            crate::details::finish_drawing(state, ui_state);
        }
        return true;
    }
    // The selected outline's points, dragged along the floor.
    let Some(Target::Object(kind @ (Kind::Trigger | Kind::Encounter), index)) =
        state.editor.selected
    else {
        ui_state.dragging_point = None;
        return false;
    };
    let Some(entry) = state.editor.entry(kind, index) else {
        return false;
    };
    let at = entry.position;
    let points: Vec<[f32; 3]> = studio_core::git::outline(&state.editor.project.git, kind, index)
        .iter()
        .map(|p| [p[0] + at[0], p[1] + at[1], p[2] + at[2]])
        .collect();
    let shown: Vec<Option<egui::Pos2>> = points.iter().map(|p| to_screen(*p)).collect();
    let mut ring: Vec<egui::Pos2> = shown.iter().flatten().copied().collect();
    if let Some(first) = ring.first().copied() {
        ring.push(first);
    }
    painter.add(egui::Shape::line(ring, egui::Stroke::new(1.5, colour)));
    for at in shown.iter().flatten() {
        painter.circle_stroke(*at, 5.0, egui::Stroke::new(2.0, colour));
    }
    let pointer = ui.ctx().pointer_hover_pos();
    if response.drag_started()
        && let Some(pointer) = pointer
    {
        ui_state.dragging_point = shown
            .iter()
            .enumerate()
            .filter_map(|(at, point)| Some((at, point.as_ref()?.distance(pointer))))
            .filter(|(_, distance)| *distance <= 9.0)
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(at, _)| at);
    }
    let Some(dragged) = ui_state.dragging_point else {
        return false;
    };
    if response.dragged()
        && let Some(pointer) = pointer
        && let Some(point) = floor_under(state, pointer)
    {
        let mut moved = points;
        if let Some(slot) = moved.get_mut(dragged) {
            *slot = point;
        }
        crate::gizmos::drag_edit(
            state,
            ui_state,
            Edit::Outline(Target::Object(kind, index), moved),
        );
    }
    if !response.dragged() {
        ui_state.dragging_point = None;
    }
    true
}

/// The nearest objects' kinds and tags, over the view.
/// Caches the sorted label list keyed on edit generation, selection, hidden
/// kinds, and quantized camera position so idle frames skip rebuilding and
/// sorting `entries()` (finding 60).
pub(crate) fn labels(
    painter: &egui::Painter,
    state: &EditorState,
    ui_state: &mut UiState,
    camera: &Camera,
    eye: &GlobalTransform,
) {
    let eye_game = game_to_bevy().inverse() * eye.translation();
    let quantized_eye = [
        (eye_game.x * 4.0).round() as i32,
        (eye_game.y * 4.0).round() as i32,
        (eye_game.z * 4.0).round() as i32,
    ];
    let cache_key = (
        state.editor.changes(),
        state.editor.selected,
        state.hidden.clone(),
        quantized_eye,
    );
    let needs_rebuild = ui_state
        .labels_cache
        .as_ref()
        .is_none_or(|(key, _)| *key != cache_key);
    if needs_rebuild {
        let mut near: Vec<(f32, String, Vec3, bool)> = Vec::new();
        for entry in state.editor.entries() {
            if state.hidden.contains(&entry.kind)
                && state.editor.selected != Some(Target::Object(entry.kind, entry.index))
            {
                continue;
            }
            let at = Vec3::from_array(entry.position);
            let tag = if entry.tag.is_empty() {
                entry.template.clone()
            } else {
                entry.tag.clone()
            };
            let selected = state.editor.selected == Some(Target::Object(entry.kind, entry.index));
            near.push((at.distance(eye_game), tag, at, selected));
        }
        for (at, prop) in state.editor.project.area_file.props.iter().enumerate() {
            let selected = state.editor.selected == Some(Target::Prop(at));
            let position = Vec3::from_array(prop.position);
            near.push((
                position.distance(eye_game),
                prop.name.clone(),
                position,
                selected,
            ));
        }
        for (at, shape) in state.editor.project.area_file.boxes.iter().enumerate() {
            let selected = state.editor.selected == Some(Target::Box(at));
            let position = Vec3::from_array(shape.centre);
            near.push((
                position.distance(eye_game),
                shape.name.clone(),
                position,
                selected,
            ));
        }
        near.sort_by(|a, b| a.0.total_cmp(&b.0));
        let cached: Vec<(String, Vec3, bool)> = near
            .into_iter()
            .map(|(_, text, at, selected)| (text, at, selected))
            .collect();
        ui_state.labels_cache = Some((cache_key, cached));
    }
    let cached = &ui_state
        .labels_cache
        .as_ref()
        .expect("labels cache populated")
        .1;
    let mut shown = 0;
    for (text, at, selected) in cached {
        if shown >= LABELS && !*selected {
            continue;
        }
        let world = game_to_bevy() * (*at + Vec3::Z * 0.8);
        let Ok(point) = camera.world_to_viewport(eye, world) else {
            continue;
        };
        let point = egui::pos2(point.x, point.y);
        if !painter.clip_rect().contains(point) {
            continue;
        }
        shown += 1;
        let colour = if *selected {
            egui::Color32::YELLOW
        } else {
            egui::Color32::from_gray(230)
        };
        let galley = painter.layout_no_wrap(text.clone(), egui::FontId::proportional(12.0), colour);
        let rect = egui::Rect::from_center_size(point, galley.size()).expand(2.0);
        painter.rect_filled(rect, 3.0, egui::Color32::from_black_alpha(140));
        painter.galley(rect.min + egui::vec2(2.0, 2.0), galley, colour);
    }
}

/// What each colour of the room echo overlay means, for the kinds of room this
/// level has.
pub(crate) fn echo_legend(ui: &mut egui::Ui, state: &EditorState) {
    ui.label(egui::RichText::new("Room echo").strong());
    let mut rooms = std::collections::BTreeMap::<u8, usize>::new();
    for (_, kind) in &state.room_echoes {
        *rooms.entry(*kind).or_default() += 1;
    }
    for (kind, count) in rooms {
        let Some((_, [r, g, b, _])) = state::ECHO_FILLS.get(usize::from(kind)) else {
            continue;
        };
        ui.horizontal(|ui| {
            let (square, _) = ui.allocate_exact_size(egui::vec2(12.0, 12.0), egui::Sense::hover());
            (ui.painter()).rect_filled(square, 2.0, egui::Color32::from_rgb(*r, *g, *b));
            let name = kjk_game::sound::room::name(kind);
            ui.label(match count {
                1 => format!("{name} (1 room)"),
                _ => format!("{name} ({count} rooms)"),
            });
        });
    }
    ui.separator();
}

/// What each colour of the sound map means.
pub(crate) fn carry_legend(ui: &mut egui::Ui, state: &EditorState) {
    ui.label(egui::RichText::new("Sound map").strong());
    if state.walls_missing() {
        ui.label("Studio could not build this level's collision, so it cannot draw the map.");
        ui.separator();
        return;
    }
    for (least, [r, g, b]) in (crate::hearing::CARRY_STEPS.iter()).zip(state::CARRY_COLOURS) {
        ui.horizontal(|ui| {
            let (square, _) = ui.allocate_exact_size(egui::vec2(12.0, 12.0), egui::Sense::hover());
            (ui.painter()).rect_filled(square, 2.0, egui::Color32::from_rgb(r, g, b));
            ui.label(format!("{:.0}% volume or more", least * 100.0));
        });
    }
    ui.separator();
}
