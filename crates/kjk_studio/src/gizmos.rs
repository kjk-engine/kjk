//! 3D transform gizmo math, free-move depth drag, and edit translation.

#![allow(clippy::too_many_arguments)]
use bevy::prelude::*;
use bevy_egui::egui;
use kjk_game::scene::game_to_bevy;
use studio_core::editor::EDITABLE;
use studio_core::{Edit, Kind, Target};
use transform_gizmo_egui::math::Transform as GizmoTransform;
use transform_gizmo_egui::{EnumSet, GizmoMode, GizmoResult, mint};

use crate::state::EditorState;
use crate::ui::{Tool, UiState};

/// A Bevy matrix as the gizmo takes one: rows, in `f64`.
pub(crate) fn rows(matrix: Mat4) -> mint::RowMatrix4<f64> {
    let c = matrix.to_cols_array_2d();
    let row = |r: usize| mint::Vector4 {
        x: f64::from(c[0][r]),
        y: f64::from(c[1][r]),
        z: f64::from(c[2][r]),
        w: f64::from(c[3][r]),
    };
    mint::RowMatrix4 {
        x: row(0),
        y: row(1),
        z: row(2),
        w: row(3),
    }
}

/// How near the middle of the move gizmo (points) a press starts a free
/// move: the gizmo's inner circle, 15 points across its radius, and the
/// margin it picks within.
const FREE_MOVE_REACH: f32 = 22.0;

/// How much farther each step of the mouse wheel takes a free move: 15%.
const FREE_MOVE_STEP: f64 = 1.15;

/// The touchpad's movement (points) that makes one step of the wheel.
const WHEEL_STEP: f32 = 40.0;

pub(crate) fn to_mint(v: bevy::math::DVec3) -> mint::Vector3<f64> {
    mint::Vector3 {
        x: v.x,
        y: v.y,
        z: v.z,
    }
}

pub(crate) fn from_mint(v: mint::Vector3<f64>) -> bevy::math::DVec3 {
    bevy::math::DVec3::new(v.x, v.y, v.z)
}

/// A free move of the move tool: a drag of the gizmo's middle, which moves
/// the selection across the view. While it lasts, the mouse wheel takes
/// the selection farther from the camera (forward) or nearer (back), along
/// the line from the camera, so it stays under the pointer. A press near
/// the gizmo's middle starts it. The share of the distance from the camera
/// before this frame's wheel and after it, during a free move.
pub(crate) fn free_move(
    ctx: &egui::Context,
    ui_state: &mut UiState,
    (camera, eye): (&Camera, &GlobalTransform),
    transform: &GizmoTransform,
    eye_at: bevy::math::DVec3,
    view: egui::Rect,
) -> Option<(f64, f64)> {
    let middle = from_mint(transform.translation);
    if ui_state.tool != Tool::Move {
        ui_state.free_move = None;
        return None;
    }
    if !ui_state.dragging && ctx.input(|input| input.pointer.primary_pressed()) {
        let pointer = ctx.input(|input| input.pointer.interact_pos());
        let on_screen = camera
            .world_to_viewport(eye, game_to_bevy() * middle.as_vec3())
            .ok()
            .map(|at| egui::pos2(at.x, at.y));
        // Only a press in the view starts it. A press on a panel that
        // covers the gizmo's middle started it too.
        let on_middle = (on_screen.zip(pointer)).is_some_and(|(at, pointer)| {
            view.contains(pointer) && at.distance(pointer) <= FREE_MOVE_REACH
        });
        ui_state.free_move = on_middle.then_some(1.0);
    }
    let before = ui_state.free_move?;
    // The wheel's steps this frame: a mouse's notches, or a touchpad's
    // movement in points.
    let steps = ctx.input_mut(|input| {
        let steps: f32 = (input.events.iter())
            .map(|event| match event {
                egui::Event::MouseWheel { unit, delta, .. } => match unit {
                    egui::MouseWheelUnit::Line => delta.y,
                    egui::MouseWheelUnit::Point => delta.y / WHEEL_STEP,
                    egui::MouseWheelUnit::Page => delta.y * 3.0,
                },
                _ => 0.0,
            })
            .sum();
        // The wheel moves the selection; nothing scrolls under it.
        input.smooth_scroll_delta = egui::Vec2::ZERO;
        steps
    });
    let mut after = before * FREE_MOVE_STEP.powf(f64::from(steps));
    // The selection stays at least half a metre from the camera.
    let started = (middle - eye_at).length() / before;
    if started > 1e-6 {
        after = after.max(0.5 / started);
    }
    let after = after.min(100.0);
    ui_state.free_move = Some(after);
    Some((before, after))
}

/// The facing (degrees about Z) of a gizmo's transform.
pub(crate) fn gizmo_facing(transform: &GizmoTransform) -> f32 {
    let q = transform.rotation;
    let rotation = bevy::math::DQuat::from_xyzw(q.v.x, q.v.y, q.v.z, q.s);
    let ahead = rotation * bevy::math::DVec3::X;
    ahead.y.atan2(ahead.x).to_degrees() as f32
}

/// The selection as the gizmo moves it: where it stands, its turn about Z,
/// and its scale (a prop's, uniform) or size (a box's). Several selected,
/// it stands in their middle, turned as the one whose details show.
pub(crate) fn gizmo_transform(state: &EditorState, target: Target) -> Option<GizmoTransform> {
    let (mut position, facing) = state.editor.placement(target)?;
    let several = state.editor.selection().len() > 1;
    if several {
        position = state.editor.selection_centre()?;
    }
    let scale = match target {
        Target::Prop(at) => Vec3::splat(state.editor.project.area_file.props.get(at)?.scale),
        Target::Panel(at) => Vec3::from_array(state.editor.project.area_file.panels.get(at)?.size),
        Target::Effect(_) => Vec3::ONE,
        Target::Box(at) => Vec3::from_array(state.editor.project.area_file.boxes.get(at)?.size),
        Target::Object(..)
        | Target::Room(_)
        | Target::Entry
        | Target::Sun
        | Target::Light(_)
        | Target::Lamp(_)
        | Target::Fitted(_) => Vec3::ONE,
    };
    let p = Vec3::from_array(position).as_dvec3();
    let mut r = bevy::math::DQuat::from_rotation_z(f64::from(facing).to_radians());
    // A lamp turns on every axis: its yaw, then its pitch, then its roll.
    if let Target::Lamp(at) = target
        && !several
        && let Some(lamp) = state.editor.project.area_file.lamps.get(at)
    {
        r = lamp_turn(lamp);
    }
    let s = scale.as_dvec3();
    Some(GizmoTransform::from_scale_rotation_translation(
        mint::Vector3 {
            x: s.x,
            y: s.y,
            z: s.z,
        },
        mint::Quaternion {
            v: mint::Vector3 {
                x: r.x,
                y: r.y,
                z: r.z,
            },
            s: r.w,
        },
        mint::Vector3 {
            x: p.x,
            y: p.y,
            z: p.z,
        },
    ))
}

/// A lamp's whole turn: its yaw about Z, after its pitch about Y, after
/// its roll about X (`studio_core::lamps`).
pub(crate) fn lamp_turn(lamp: &studio_core::Lamp) -> bevy::math::DQuat {
    bevy::math::DQuat::from_euler(
        bevy::math::EulerRot::ZYX,
        f64::from(lamp.yaw).to_radians(),
        f64::from(lamp.pitch).to_radians(),
        f64::from(lamp.roll).to_radians(),
    )
}

/// `lamp` turned to `rotation`, as its yaw, pitch and roll in degrees.
pub(crate) fn lamp_turned(
    lamp: &studio_core::Lamp,
    rotation: bevy::math::DQuat,
) -> studio_core::Lamp {
    let (yaw, pitch, roll) = rotation.to_euler(bevy::math::EulerRot::ZYX);
    // Whole tenths of a degree, so a lamp let go reads back as shown.
    // Adding 0 turns a -0 into 0, which the details show as "0.0°".
    let degrees = |radians: f64| ((radians.to_degrees() * 10.0).round() / 10.0 + 0.0) as f32;
    studio_core::Lamp {
        yaw: degrees(yaw).rem_euclid(360.0),
        pitch: degrees(pitch),
        roll: degrees(roll),
        ..lamp.clone()
    }
}

/// The edits a gizmo's new transform makes of the selection. `lamp` is
/// the selected lamp, which the gizmo turns on every axis.
pub(crate) fn gizmo_edits(
    target: Target,
    lamp: Option<&studio_core::Lamp>,
    result: &GizmoResult,
    moved: &GizmoTransform,
) -> Vec<Edit> {
    let position = [
        moved.translation.x,
        moved.translation.y,
        moved.translation.z,
    ]
    .map(|v| v as f32);
    match result {
        GizmoResult::Translation { .. } => vec![Edit::Move(target, position)],
        GizmoResult::Rotation { .. } | GizmoResult::Arcball { .. } => {
            let q = moved.rotation;
            let rotation = bevy::math::DQuat::from_xyzw(q.v.x, q.v.y, q.v.z, q.s);
            if let (Target::Lamp(at), Some(lamp)) = (target, lamp) {
                return vec![Edit::SetLamp(at, lamp_turned(lamp, rotation))];
            }
            let ahead = rotation * bevy::math::DVec3::X;
            let facing = ahead.y.atan2(ahead.x).to_degrees() as f32;
            vec![Edit::Turn(target, facing)]
        }
        GizmoResult::Scale { .. } => {
            let s = [moved.scale.x, moved.scale.y, moved.scale.z].map(|v| v as f32);
            match target {
                Target::Prop(at) => vec![Edit::Scale(at, s[0])],
                Target::Panel(at) => vec![Edit::ScalePanel(at, s[0])],
                Target::Box(at) => vec![Edit::Resize(
                    at,
                    s.map(|side| side.max(studio_core::area::SMALLEST_SIDE)),
                )],
                Target::Object(..)
                | Target::Room(_)
                | Target::Entry
                | Target::Sun
                | Target::Light(_)
                | Target::Lamp(_)
                | Target::Effect(_)
                | Target::Fitted(_) => Vec::new(),
            }
        }
    }
}

/// The gizmo's modes for the tool and the selection: none for a tool that
/// does not apply (scaling a creature).
pub(crate) fn modes(tool: Tool, target: Target) -> Option<EnumSet<GizmoMode>> {
    use transform_gizmo_egui::config::GizmoModeKind;
    let editable = match target {
        Target::Object(kind, _) => EDITABLE.contains(&kind),
        _ => true,
    };
    if !editable {
        return None;
    }
    match (tool, target) {
        (Tool::Select | Tool::Measure | Tool::Listen, _) => None,
        // A light the game places at a fitting is not changed here. This
        // stood last, after the Move and Rotate tools had taken every
        // target, so the light had a gizmo that moved nothing.
        (_, Target::Fitted(_)) => None,
        // The sun only turns round the level.
        (Tool::Move | Tool::Scale, Target::Sun) => None,
        (Tool::Move, _) => Some(GizmoMode::all_from_kind(GizmoModeKind::Translate)),
        // Everything turns about Z alone but a lamp, which is kjk's own and
        // turns on every axis.
        (Tool::Rotate, Target::Object(Kind::Trigger | Kind::Encounter, _)) => None,
        (Tool::Rotate, Target::Lamp(_)) => {
            Some(GizmoMode::RotateX | GizmoMode::RotateY | GizmoMode::RotateZ)
        }
        (Tool::Rotate, _) => Some(EnumSet::only(GizmoMode::RotateZ)),
        (Tool::Scale, Target::Prop(_) | Target::Panel(_)) => {
            Some(EnumSet::only(GizmoMode::ScaleUniform))
        }
        (Tool::Scale, Target::Effect(_)) => None,
        (Tool::Scale, Target::Box(_)) => {
            Some(GizmoMode::ScaleX | GizmoMode::ScaleY | GizmoMode::ScaleZ)
        }
        (
            Tool::Scale,
            Target::Object(..)
            | Target::Room(_)
            | Target::Entry
            | Target::Light(_)
            | Target::Lamp(_),
        ) => None,
    }
}

/// The gizmo's modes for several things selected: to move them when a
/// move moves any of them, and to turn them about Z when a turn turns any
/// of them. Nothing scales several things.
///
/// The modes were those of the one whose details show (`modes`). With the
/// sun first, as a box drawn round its marker left it, the Move tool had
/// no gizmo for the things selected with it.
pub(crate) fn modes_of_several(
    tool: Tool,
    editor: &studio_core::Editor,
) -> Option<EnumSet<GizmoMode>> {
    use transform_gizmo_egui::config::GizmoModeKind;
    match tool {
        Tool::Move if !editor.moves_by([0.0; 3]).is_empty() => {
            Some(GizmoMode::all_from_kind(GizmoModeKind::Translate))
        }
        Tool::Rotate if !editor.turns_round([0.0; 3], 0.0, (0.0, 1.0)).is_empty() => {
            Some(EnumSet::only(GizmoMode::RotateZ))
        }
        _ => None,
    }
}

/// Applies an edit made by a drag: the first of a drag is an edit of its
/// own, the later ones join it.
pub(crate) fn drag_edit(state: &mut EditorState, ui: &mut UiState, edit: Edit) {
    if ui.dragging {
        state.apply_continuing(edit);
    } else {
        state.apply(edit);
        ui.dragging = true;
    }
}
