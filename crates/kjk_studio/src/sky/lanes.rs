//! The lanes of the sky file (`kjk_game::sky_file::traffic`) in the Sky
//! window and over the view. While its Traffic tab is open every lane is drawn,
//! and the chosen one has a handle on each of its points.

use bevy::prelude::*;
use bevy_egui::egui;
use kjk_game::scene::game_to_bevy;
use kjk_game::sky_file::Sky;
use kjk_game::sky_file::traffic::{Lane, Path};
use toml_edit::{Array, ArrayOfTables, DocumentMut, Item, Table, Value};

use super::{Change, Slider, colour, grid, light_at, numbers, slider};
use crate::state::EditorState;

/// What is chosen among the lanes, and the drag of a handle.
#[derive(Default)]
pub(crate) struct Chosen {
    /// Whether the window shows the traffic and not the sky.
    pub(crate) shown: bool,
    pub(crate) lane: Option<usize>,
    pub(crate) point: Option<usize>,
    drag: Option<Drag>,
    /// Where the view's camera is, in game space. A new lane goes over it.
    eye: Vec3,
}

/// A handle held by the pointer.
struct Drag {
    handle: usize,
    /// The plane it moves in: a point of it and the way it faces.
    on: Vec3,
    faces: Vec3,
    /// From the pointer's place on the plane to the handle.
    offset: Vec3,
    up: bool,
}

/// A change of a lane. Lanes and points count from 0.
#[derive(Clone, Debug)]
pub(crate) enum LaneChange {
    /// A closed lane around a place.
    Add([f64; 3]),
    Move(usize, usize, [f64; 3]),
    /// A point halfway from this one to the next.
    Split(usize, usize),
    Drop(usize, usize),
}

fn list<'a>(table: &'a mut Table, key: &str) -> Option<&'a mut Array> {
    table.get_mut(key)?.as_array_mut()
}

fn row(value: Option<&Value>) -> Vec<f64> {
    let number =
        |value: &Value| (value.as_float()).or_else(|| value.as_integer().map(|value| value as f64));
    match value {
        Some(Value::Array(row)) => row.iter().filter_map(number).collect(),
        Some(value) => number(value).into_iter().collect(),
        None => Vec::new(),
    }
}

fn value(row: &[f64]) -> Value {
    match numbers(row) {
        Item::Value(value) => value,
        _ => Value::Array(Array::new()),
    }
}

pub(super) fn change(document: &mut DocumentMut, change: &LaneChange) -> Result<(), String> {
    let place = |lane: usize| format!("lane.{}", lane + 1);
    match change {
        LaneChange::Add(at) => {
            let known =
                (document.get("ship").and_then(Item::as_array_of_tables)).and_then(|ships| {
                    ships
                        .iter()
                        .next()?
                        .get("name")?
                        .as_str()
                        .map(str::to_string)
                });
            let ship = match known {
                Some(name) => name,
                None => {
                    let mut ship = Table::new();
                    ship["name"] = toml_edit::value("glow");
                    ship["streak_colour"] = numbers(&[1.0, 0.78, 0.45]);
                    pushed(document, "ship", ship)?;
                    "glow".into()
                }
            };
            let mut lane = Table::new();
            let count = document.get("lane").and_then(Item::as_array_of_tables);
            let count = count.map_or(0, ArrayOfTables::len);
            lane["name"] = toml_edit::value(format!("lane {}", count + 1));
            lane["ships"] = Item::Value(Value::Array([ship].into_iter().collect()));
            let corners = [
                (-150.0, -150.0),
                (150.0, -150.0),
                (150.0, 150.0),
                (-150.0, 150.0),
            ];
            lane["points"] = Item::Value(Value::Array(
                (corners.iter())
                    .map(|(x, y)| value(&[at[0] + x, at[1] + y, at[2]]))
                    .collect(),
            ));
            lane["closed"] = toml_edit::value(true);
            lane["count"] = toml_edit::value(6);
            lane["speed"] = numbers(&[40.0]);
            pushed(document, "lane", lane)?;
        }
        LaneChange::Move(lane, point, at) => {
            let table = light_at(document, &place(*lane))?;
            if table.contains_key("centre") {
                return move_ellipse(table, *point, *at);
            }
            let points = list(table, "points").ok_or("the lane has no points")?;
            if *point >= points.len() {
                return Err(format!("the lane has no point {}", point + 1));
            }
            points.replace(*point, value(at));
        }
        LaneChange::Split(lane, point) => {
            let table = light_at(document, &place(*lane))?;
            for key in ["points", "times", "turns"] {
                let Some(rows) = list(table, key) else {
                    continue;
                };
                let next = if point + 1 < rows.len() { point + 1 } else { 0 };
                let (a, b) = (row(rows.get(*point)), row(rows.get(next)));
                if a.is_empty() || a.len() != b.len() {
                    return Err(format!("the lane has no point {}", point + 1));
                }
                if next == 0 && key != "points" {
                    return Err("a point goes before the last one of a lane with times".into());
                }
                // The nearer of the two signs of a turn.
                let near =
                    if key == "turns" && a.iter().zip(&b).map(|(a, b)| a * b).sum::<f64>() < 0.0 {
                        -1.0
                    } else {
                        1.0
                    };
                let middle: Vec<f64> = (a.iter().zip(&b))
                    .map(|(a, b)| 0.5 * (a + near * b))
                    .collect();
                rows.insert(point + 1, value(&middle));
            }
        }
        LaneChange::Drop(lane, point) => {
            let table = light_at(document, &place(*lane))?;
            let last = list(table, "points").map_or(0, |points| points.len());
            if table.contains_key("times") && (*point == 0 || point + 1 == last) {
                return Err("the first and the last point of a lane with times stay".into());
            }
            for key in ["points", "times", "turns"] {
                if let Some(rows) = list(table, key).filter(|rows| *point < rows.len()) {
                    rows.remove(*point);
                }
            }
        }
    }
    Ok(())
}

fn pushed(document: &mut DocumentMut, key: &str, table: Table) -> Result<(), String> {
    document
        .entry(key)
        .or_insert_with(|| Item::ArrayOfTables(ArrayOfTables::new()))
        .as_array_of_tables_mut()
        .ok_or_else(|| format!("`{key}` is not a list"))?
        .push(table);
    Ok(())
}

/// Handle 0 of an ellipse is its middle, 1 and 2 are the ends of its radii.
fn move_ellipse(table: &mut Table, handle: usize, at: [f64; 3]) -> Result<(), String> {
    let centre = row(table.get("centre").and_then(Item::as_value));
    if centre.len() != 3 {
        return Err("the lane's `centre` is not three numbers".into());
    }
    match handle {
        0 => table["centre"] = numbers(&at),
        1 => table["radius_x"] = numbers(&[(at[0] - centre[0]).abs().max(1.0)]),
        2 => table["radius_y"] = numbers(&[(at[1] - centre[1]).abs().max(1.0)]),
        _ => return Err("an ellipse has three handles".into()),
    }
    Ok(())
}

fn vec3(at: [f64; 3]) -> Vec3 {
    Vec3::from_array(at.map(|part| part as f32))
}

/// The places of a lane's handles in game space, without the lane's `height`.
/// The point that closes a path has no handle of its own.
fn handles(lane: &Lane, points: usize) -> Vec<Vec3> {
    match &lane.path {
        Path::Stops { stops, .. } => stops.iter().take(points).map(|s| vec3(s.at)).collect(),
        Path::Ellipse {
            centre,
            radius_x,
            radius_y,
        } => {
            let centre = vec3(*centre);
            vec![
                centre,
                centre + Vec3::X * *radius_x as f32,
                centre + Vec3::Y * *radius_y as f32,
            ]
        }
    }
}

/// How near the pointer takes a handle, in points of the screen.
const TAKES: f32 = 10.0;

/// Draws the lanes over the view and moves the handle that the pointer
/// drags. True while the pointer is on a handle, so nothing else takes it.
pub(crate) fn in_view(
    ui: &egui::Ui,
    response: &egui::Response,
    painter: &egui::Painter,
    state: &mut EditorState,
    (camera, eye): (&Camera, &GlobalTransform),
) -> bool {
    let to_game = game_to_bevy().inverse();
    state.sky_lanes.eye = to_game * eye.translation();
    if !(state.show_sky && state.sky_lanes.shown) {
        state.sky_lanes.drag = None;
        return false;
    }
    let Ok(draft) = super::draft(state) else {
        return false;
    };
    let sky = std::sync::Arc::clone(&draft.sky);
    let points: Vec<usize> = (draft.document.get("lane"))
        .and_then(Item::as_array_of_tables)
        .map(|lanes| {
            (lanes.iter())
                .map(|lane| {
                    lane.get("points")
                        .and_then(Item::as_array)
                        .map_or(0, Array::len)
                })
                .collect()
        })
        .unwrap_or_else(Vec::new);
    let on_screen = |at: Vec3| {
        let world = game_to_bevy() * at;
        ((world - eye.translation()).dot(*eye.forward()) > 0.0)
            .then(|| camera.world_to_viewport(eye, world).ok())
            .flatten()
            .map(|at| egui::pos2(at.x, at.y))
    };
    for (index, lane) in sky.traffic.lanes.iter().enumerate() {
        let chosen = state.sky_lanes.lane == Some(index);
        let stroke = if chosen {
            egui::Stroke::new(2.0, egui::Color32::from_rgb(255, 210, 90))
        } else {
            egui::Stroke::new(
                1.0,
                egui::Color32::from_rgba_unmultiplied(140, 200, 255, 130),
            )
        };
        let up = Vec3::Z * lane.height as f32;
        let along: Vec<Vec3> = match &lane.path {
            _ if lane.flight.is_some() => (0..=240)
                .map(|step| {
                    let flown = f64::from(step) / 240.0 * lane.flight_s() / lane.round_s();
                    lane.place(flown.min(0.999_999)).at
                })
                .collect(),
            Path::Stops { stops, .. } => stops.iter().map(|stop| vec3(stop.at) + up).collect(),
            Path::Ellipse { .. } => (0..=96)
                .map(|step| lane.place(f64::from(step) / 96.0).at)
                .collect(),
        };
        for pair in along.windows(2) {
            if let (Some(a), Some(b)) = (on_screen(pair[0]), on_screen(pair[1])) {
                painter.line_segment([a, b], stroke);
            }
        }
    }
    let Some((index, lane)) =
        (state.sky_lanes.lane).and_then(|index| Some((index, sky.traffic.lanes.get(index)?)))
    else {
        return false;
    };
    let up = Vec3::Z * lane.height as f32;
    let places = handles(lane, points.get(index).copied().unwrap_or(0));
    let pointer = response
        .interact_pointer_pos()
        .or_else(|| response.hover_pos());
    let near = pointer.and_then(|pointer| {
        (places.iter().enumerate())
            .filter_map(|(n, at)| Some((n, on_screen(*at + up)?.distance(pointer))))
            .filter(|(_, far)| *far <= TAKES)
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(n, _)| n)
    });
    for (n, at) in places.iter().enumerate() {
        let Some(at) = on_screen(*at + up) else {
            continue;
        };
        let held = state.sky_lanes.drag.as_ref().map(|drag| drag.handle);
        let bright = held.or(near) == Some(n) || state.sky_lanes.point == Some(n);
        let (radius, fill) = if bright {
            (6.0, egui::Color32::WHITE)
        } else {
            (4.0, egui::Color32::from_rgb(255, 210, 90))
        };
        painter.circle(
            at,
            radius,
            fill,
            egui::Stroke::new(1.0, egui::Color32::BLACK),
        );
    }
    let ray = |at: egui::Pos2| {
        let ray = camera.viewport_to_world(eye, Vec2::new(at.x, at.y)).ok()?;
        Some((to_game * ray.origin, to_game * *ray.direction))
    };
    let meets = |at: egui::Pos2, on: Vec3, faces: Vec3| {
        let (from, way) = ray(at)?;
        let toward = way.dot(faces);
        let far = (on - from).dot(faces) / toward;
        (toward.abs() > 1e-4 && far > 0.0 && far < 20_000.0).then(|| from + way * far)
    };
    let down = ui.input(|input| input.pointer.primary_down());
    if !down {
        state.sky_lanes.drag = None;
    }
    let pressed = ui.input(|input| input.pointer.primary_pressed()) && response.contains_pointer();
    if let (true, Some(handle), Some(pointer)) = (pressed, near, pointer) {
        state.sky_lanes.point = Some(handle);
        let on = places[handle] + up;
        let lifts = ui.input(|input| input.modifiers.shift);
        let ahead = to_game * *eye.forward();
        let steep = ray(pointer).is_some_and(|(_, way)| way.z.abs() > 0.12);
        // Level, unless the view is so flat that the pointer would throw the
        // point far away.
        let faces = if steep && !lifts {
            Vec3::Z
        } else {
            Vec3::new(ahead.x, ahead.y, 0.0).normalize_or(Vec3::X)
        };
        state.sky_lanes.drag = meets(pointer, on, faces).map(|met| Drag {
            handle,
            on,
            faces,
            offset: on - met,
            up: lifts,
        });
    }
    let moved = state.sky_lanes.drag.as_ref().and_then(|drag| {
        let met = meets(pointer?, drag.on, drag.faces)? + drag.offset;
        let at = if drag.up {
            Vec3::new(drag.on.x, drag.on.y, met.z)
        } else {
            Vec3::new(met.x, met.y, drag.on.z)
        };
        Some((drag.handle, at - up))
    });
    if let Some((handle, at)) = moved
        && places
            .get(handle)
            .is_some_and(|was| was.distance(at) > 0.01)
    {
        let to = at.to_array().map(f64::from);
        if let Err(why) = super::apply(state, &Change::Lane(LaneChange::Move(index, handle, to))) {
            state.say(why);
        }
    }
    near.is_some() || state.sky_lanes.drag.is_some()
}

/// The window's Traffic tab.
pub(super) fn section(
    ui: &mut egui::Ui,
    changes: &mut Vec<Change>,
    sky: &Sky,
    chosen: &mut Chosen,
) {
    let traffic = &sky.traffic;
    ui.label(
        egui::RichText::new(
            "Choose a lane, then drag its points in the view. Hold Shift to move a point up or down.",
        )
        .small()
        .weak(),
    );
    egui::ScrollArea::vertical()
        .id_salt("sky lanes")
        .max_height(130.0)
        .show(ui, |ui| {
            for (index, lane) in traffic.lanes.iter().enumerate() {
                let ships = if lane.count == 1 { "ship" } else { "ships" };
                let text = format!("{} ({} {ships})", lane.name, lane.count);
                if ui
                    .selectable_label(chosen.lane == Some(index), text)
                    .clicked()
                {
                    chosen.lane = (chosen.lane != Some(index)).then_some(index);
                    chosen.point = None;
                }
            }
        });
    if ui
        .button("Add lane")
        .on_hover_text("A closed lane over the camera, 100 meters up.")
        .clicked()
    {
        let at = chosen.eye + Vec3::Z * 100.0;
        changes.push(Change::Lane(LaneChange::Add(at.to_array().map(f64::from))));
        chosen.lane = Some(traffic.lanes.len());
        chosen.point = None;
    }
    if let Some((index, lane)) =
        (chosen.lane).and_then(|index| Some((index, traffic.lanes.get(index)?)))
    {
        ui.separator();
        one_lane(ui, changes, sky, (index, lane), chosen);
    }
    for (index, kind) in traffic.kinds.iter().enumerate() {
        let used = (chosen.lane.and_then(|lane| traffic.lanes.get(lane)))
            .is_some_and(|lane| lane.kinds.contains(&index));
        if used {
            one_kind(ui, changes, index, kind);
        }
    }
}

fn one_lane(
    ui: &mut egui::Ui,
    changes: &mut Vec<Change>,
    sky: &Sky,
    (index, lane): (usize, &Lane),
    chosen: &mut Chosen,
) {
    let place = |key: &str| format!("lane.{}.{key}", index + 1);
    let vary = &lane.variation;
    let (speed, speeds, hint) = if lane.timed {
        (
            "Speed factor",
            -4.0..=4.0,
            "Against the times of its points. Below 0 the ships fly the other way.",
        )
    } else {
        (
            "Speed",
            -200.0..=200.0,
            "In meters a second. Below 0 the ships fly the other way.",
        )
    };
    let mut rows = vec![
        (
            "count",
            "Ships",
            lane.count as f64,
            1.0..=128.0,
            "How many ships fly on it, evenly spaced.",
        ),
        ("speed", speed, lane.speed, speeds, hint),
        (
            "height",
            "Height",
            lane.height,
            -300.0..=300.0,
            "Added to the height of its points, in meters.",
        ),
        (
            "vary_spacing",
            "Uneven spacing",
            vary.spacing,
            0.0..=1.0,
            "How far a ship may be from its even place, as a share of the gap.",
        ),
        (
            "vary_speed",
            "Uneven speed",
            vary.speed,
            0.0..=1.0,
            "How much faster the fastest ship is than the slowest.",
        ),
        (
            "vary_height",
            "Uneven height",
            vary.height,
            0.0..=100.0,
            "From the lowest ship to the highest, in meters.",
        ),
        (
            "vary_size",
            "Uneven size",
            vary.size,
            0.0..=1.0,
            "How much larger the largest ship is than the smallest.",
        ),
    ];
    if let Some(flight) = &lane.flight {
        rows.extend([
            (
                "end_speed",
                "End speed",
                f64::from(flight.end_speed()),
                1.0..=600.0,
                "What the ship slows down or speeds up to, in meters a second.",
            ),
            (
                "bank_deg",
                "Largest bank",
                lane.bank_deg,
                5.0..=70.0,
                "How far a ship may lean into a turn, in degrees. More makes tighter turns.",
            ),
            (
                "rest_s",
                "Rest",
                lane.rest_s,
                0.0..=600.0,
                "How long no ship is in the air after each flight, in seconds.",
            ),
            (
                "delay_s",
                "Delay",
                lane.delay_s,
                0.0..=600.0,
                "How much later the lane starts, in seconds.",
            ),
            (
                "wing",
                "Group",
                lane.wing as f64,
                1.0..=9.0,
                "How many ships fly together.",
            ),
            (
                "wing_gap_m",
                "Group spacing",
                lane.wing_gap_m,
                5.0..=300.0,
                "How far apart the ships of a group are, in meters.",
            ),
            (
                "fade_m",
                "Fade in",
                lane.fade_m,
                0.0..=8000.0,
                "Over how many meters a ship comes out of the haze at the start.",
            ),
            (
                "fade_end_m",
                "Fade out",
                lane.fade_end_m,
                0.0..=8000.0,
                "Over how many meters a ship goes into the haze at the end.",
            ),
        ]);
    }
    if let Path::Ellipse {
        radius_x, radius_y, ..
    } = &lane.path
    {
        rows.push((
            "vary_radius",
            "Uneven radius",
            vary.radius,
            0.0..=1.0,
            "How much wider the widest round is than the tightest.",
        ));
        rows.push((
            "radius_x",
            "Radius east",
            *radius_x,
            10.0..=3000.0,
            "In meters.",
        ));
        rows.push((
            "radius_y",
            "Radius north",
            *radius_y,
            10.0..=3000.0,
            "In meters.",
        ));
    }
    grid(ui, "sky lane", |ui| {
        for (key, label, value, range, hint) in rows {
            let mut own = Vec::new();
            slider(
                ui,
                &mut own,
                value,
                Slider {
                    place: &place(key),
                    label,
                    hint,
                    range,
                    log: false,
                },
            );
            if key == "count" || key == "wing" {
                // A slider gives parts of a ship too.
                for change in &mut own {
                    if let Change::Set(_, item) = change
                        && let Some(count) = item.as_float()
                    {
                        *item = toml_edit::value(count.round().max(1.0) as i64);
                    }
                }
            }
            changes.append(&mut own);
        }
    });
    for tight in lane.flight.iter().flat_map(|flight| &flight.tight) {
        ui.colored_label(
            egui::Color32::from_rgb(255, 190, 90),
            format!(
                "The turn at point {} has a radius of {:.0} m. The speed asks for {:.0} m.",
                tight.point + 1,
                tight.got_m,
                tight.wanted_m
            ),
        );
    }
    let mut on = lane.on;
    let hint = "Off, the lane stays in the file and no ship flies on it.";
    if ui.checkbox(&mut on, "On").on_hover_text(hint).changed() {
        changes.push(Change::Set(place("on"), toml_edit::value(on)));
    }
    ui.horizontal_wrapped(|ui| {
        ui.label("Kinds")
            .on_hover_text("The ships that take turns on the lane.");
        for (at, kind) in sky.traffic.kinds.iter().enumerate().take(24) {
            let mut on = lane.kinds.contains(&at);
            if ui.checkbox(&mut on, &kind.name).changed() {
                let names: Array = (sky.traffic.kinds.iter().enumerate())
                    .filter(|(n, _)| if *n == at { on } else { lane.kinds.contains(n) })
                    .map(|(_, kind)| kind.name.as_str())
                    .collect();
                if !names.is_empty() {
                    changes.push(Change::Set(
                        place("ships"),
                        Item::Value(Value::Array(names)),
                    ));
                }
            }
        }
    });
    if let (Path::Stops { stops, .. }, Some(point)) = (&lane.path, chosen.point)
        && let Some(stop) = stops.get(point)
    {
        ui.horizontal(|ui| {
            ui.label(format!("Point {}", point + 1));
            let mut at = stop.at;
            let mut changed = false;
            for part in &mut at {
                changed |= ui
                    .add(egui::DragValue::new(part).speed(0.5).max_decimals(2))
                    .changed();
            }
            if changed {
                changes.push(Change::Lane(LaneChange::Move(index, point, at)));
            }
            if ui.small_button("Add after").clicked() {
                changes.push(Change::Lane(LaneChange::Split(index, point)));
                chosen.point = Some(point + 1);
            }
            if ui.small_button("Remove point").clicked() {
                changes.push(Change::Lane(LaneChange::Drop(index, point)));
                chosen.point = None;
            }
        });
    }
    if ui.small_button("Remove lane").clicked() {
        changes.push(Change::Remove(format!("lane.{}", index + 1)));
        chosen.lane = None;
        chosen.point = None;
    }
}

fn one_kind(
    ui: &mut egui::Ui,
    changes: &mut Vec<Change>,
    index: usize,
    kind: &kjk_game::sky_file::traffic::Kind,
) {
    let place = |key: &str| format!("ship.{}.{key}", index + 1);
    ui.separator();
    ui.label(format!("Ship {}", kind.name));
    grid(ui, &place("grid"), |ui| {
        let mut row = |key: &str, label: &str, value: f64, range, hint: &str| {
            slider(
                ui,
                changes,
                value,
                Slider {
                    place: &place(key),
                    label,
                    hint,
                    range,
                    log: true,
                },
            );
        };
        if kind.model.is_some() {
            row(
                "size",
                "Size",
                kind.size,
                0.1..=20.0,
                "1 is the model's own size.",
            );
        }
        if kind.model.is_some() {
            row(
                "glint",
                "Glint",
                kind.glint,
                0.0..=5.0,
                "How strongly its metal reflects the sky and flashes in the suns. 0 is a dull ship.",
            );
        }
        let length = kind.trail.as_ref().map_or(0.0, |trail| trail.length);
        row(
            "trail_length",
            "Trail length",
            length,
            0.0..=3000.0,
            "In meters behind the ship. 0 leaves no trail.",
        );
        if let Some(trail) = &kind.trail {
            row(
                "trail_width",
                "Trail width",
                trail.width,
                0.05..=20.0,
                "At the ship, in meters.",
            );
            row(
                "trail_end_width",
                "End width",
                trail.end_width,
                0.05..=100.0,
                "At the trail's end, in meters.",
            );
            row(
                "trail_gap",
                "Trail gap",
                trail.gap,
                0.0..=100.0,
                "How far behind the hull the trail starts, in meters.",
            );
            row(
                "trail_spread",
                "Trail spread",
                trail.spread,
                0.1..=4.0,
                "Less widens the trail right behind the ship, more only at its end.",
            );
            row(
                "trail_fade",
                "Trail fade",
                trail.fade,
                0.1..=8.0,
                "More makes the trail fade sooner.",
            );
            row(
                "trail_waver",
                "Trail waver",
                trail.waver,
                0.0..=20.0,
                "How far the wind bends the trail's end, in meters for each meter a second of wind.",
            );
            row(
                "trail_density",
                "Trail density",
                trail.density,
                0.0..=10.0,
                "How thick the trail is right behind the ship.",
            );
        }
        if let Some(streak) = &kind.streak {
            row(
                "streak_length",
                "Glow length",
                streak.length,
                0.5..=100.0,
                "In meters.",
            );
            row(
                "streak_width",
                "Glow width",
                streak.width,
                0.05..=10.0,
                "In meters.",
            );
            row(
                "streak_alpha",
                "Glow strength",
                streak.alpha,
                0.01..=4.0,
                "How bright the glow is.",
            );
            if kind.model.is_some() {
                row(
                    "streak_from_m",
                    "Glow from",
                    kind.streak_from_m,
                    1.0..=5000.0,
                    "How far away the ship has become a glow, in meters.",
                );
            }
            colour(
                ui,
                changes,
                (
                    &place("streak_colour"),
                    "Glow color",
                    "The color of the glow.",
                ),
                streak.colour,
            );
        }
        if let Some(trail) = &kind.trail {
            colour(
                ui,
                changes,
                (
                    &place("trail_colour"),
                    "Trail color",
                    "The share of each color the trail scatters, up to 1.",
                ),
                trail.colour,
            );
        }
    });
}
