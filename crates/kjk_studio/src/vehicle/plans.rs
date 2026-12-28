//! The three plans of a vehicle: from above, from the side and from the front. The
//! items of the vehicle can be moved in them with the mouse.

use std::sync::Arc;

use bevy_egui::egui;
use egui::{Color32, FontId, Pos2, Rect, Stroke, pos2, vec2};
use record_types::Value as Json;
use studio_core::records::at;
use vehicle_api::{model_place, turned};

use super::wires::Wire;
use crate::theme;

use crate::theme::vehicle::{AXIS, GRID, MODEL, PART};
pub(super) use crate::theme::vehicle::{DOCK, HARDPOINT, HULL, ROOM, SEAT, WHEEL, WINDOW};

/// How far the pointer can be from an item to grab it, in points.
const REACH: f32 = 9.0;
/// The least half size of a box, in metres.
const THIN: f32 = 0.01;

/// From where a plan shows the vehicle.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Plan {
    Top,
    Side,
    Front,
}

impl Plan {
    /// The axis that goes to the right and the one that goes up, each with its sign.
    const fn axes(self) -> [(usize, f32); 2] {
        match self {
            // The nose is at the top, and the left side is on the left.
            Self::Top => [(1, -1.0), (0, 1.0)],
            // The nose is on the right.
            Self::Side => [(0, 1.0), (2, 1.0)],
            // Seen from in front of the nose, the left side is on the right.
            Self::Front => [(1, 1.0), (2, 1.0)],
        }
    }

    const fn name(self) -> &'static str {
        match self {
            Self::Top => "From above",
            Self::Side => "From the right",
            Self::Front => "From the front",
        }
    }
}

/// What part of the vehicle the plans show.
#[derive(Clone, Copy, Debug)]
pub(super) struct Sight {
    pub middle: [f32; 3],
    /// Points for each metre.
    pub scale: f32,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) enum What {
    Hull,
    Seat,
    Exit,
    /// A place for a part, or a doorway: a dock port or a ramp.
    Hardpoint {
        is_way: bool,
    },
    Wheel {
        radius: f32,
        width: f32,
    },
    /// A box of the room inside.
    Room {
        is_window: bool,
    },
}

/// An item of the vehicle in the plans.
#[derive(Clone, Debug)]
pub(super) struct Item {
    /// Its path in the record, such as `seats.pilot`.
    pub path: String,
    pub name: String,
    pub what: What,
    pub at: [f32; 3],
    pub half: Option<[f32; 3]>,
    pub turn_deg: [f32; 3],
}

impl Item {
    /// The fields of the item when it is at `at` and its box has the half size `half`.
    fn fields_at(&self, at: [f32; 3], half: Option<[f32; 3]>) -> Vec<(String, [f32; 3])> {
        let path = &self.path;
        match (self.what, half) {
            (What::Exit, _) => vec![(path.clone(), at)],
            // The record has two corners of these boxes.
            (What::Room { .. }, Some(half)) => {
                let corner = |side: f32| std::array::from_fn(|axis| at[axis] + side * half[axis]);
                vec![
                    (format!("{path}.from"), corner(-1.0)),
                    (format!("{path}.to"), corner(1.0)),
                ]
            }
            (_, Some(half)) => vec![(format!("{path}.at"), at), (format!("{path}.half"), half)],
            (_, None) => vec![(format!("{path}.at"), at)],
        }
    }

    pub fn is_of_room(&self) -> bool {
        matches!(self.what, What::Room { .. })
    }

    pub fn color(&self) -> Color32 {
        match self.what {
            What::Hull => HULL,
            What::Seat | What::Exit => SEAT,
            What::Hardpoint { is_way: true } => DOCK,
            What::Hardpoint { is_way: false } => HARDPOINT,
            What::Wheel { .. } => WHEEL,
            What::Room { is_window: false } => ROOM,
            What::Room { is_window: true } => WINDOW,
        }
    }

    /// The point `of` the way from the middle to the ends of its box.
    fn corner(&self, half: [f32; 3], of: [f32; 3]) -> [f32; 3] {
        let along = std::array::from_fn(|axis| half[axis] * of[axis]);
        let turned = turned(self.turn_deg).turn_f32(along);
        std::array::from_fn(|axis| self.at[axis] + turned[axis])
    }
}

/// Three numbers at `path`.
pub(super) fn vector(fields: &Json, path: &str) -> Option<[f32; 3]> {
    let list = at(fields, path)?.as_array()?;
    let mut numbers = list.iter().map(|number| number.as_f64().map(|n| n as f32));
    Some([numbers.next()??, numbers.next()??, numbers.next()??])
}

fn number(fields: &Json, path: &str, or: f32) -> f32 {
    at(fields, path)
        .and_then(Json::as_f64)
        .map_or(or, |n| n as f32)
}

/// Every item of a vehicle's record that has a place.
pub(super) fn items(fields: &Json) -> Vec<Item> {
    let mut found = Vec::new();
    let names = |list: &str| -> Vec<String> {
        let table = at(fields, list).and_then(Json::as_object);
        table.map_or_else(Vec::new, |table| table.keys().cloned().collect())
    };
    let boxes = at(fields, "hull")
        .and_then(Json::as_array)
        .map_or(0, Vec::len);
    for nth in 0..boxes {
        let path = format!("hull[{nth}]");
        found.push(Item {
            name: format!("box {}", nth + 1),
            what: What::Hull,
            at: vector(fields, &format!("{path}.at")).unwrap_or([0.0; 3]),
            half: vector(fields, &format!("{path}.half")),
            turn_deg: vector(fields, &format!("{path}.turn_deg")).unwrap_or([0.0; 3]),
            path,
        });
    }
    for (list, one, is_window) in [
        ("inside.walls", "box", false),
        ("inside.windows", "window", true),
    ] {
        let count = at(fields, list)
            .and_then(Json::as_array)
            .map_or(0, Vec::len);
        for nth in 0..count {
            let path = format!("{list}[{nth}]");
            let corner = |name: &str| vector(fields, &format!("{path}.{name}"));
            let (from, to) = (corner("from"), corner("to"));
            let (from, to) = (from.unwrap_or([0.0; 3]), to.unwrap_or([0.0; 3]));
            found.push(Item {
                name: format!("{one} {}", nth + 1),
                what: What::Room { is_window },
                at: std::array::from_fn(|axis| (from[axis] + to[axis]) / 2.0),
                half: Some(std::array::from_fn(|axis| (to[axis] - from[axis]) / 2.0)),
                turn_deg: [0.0; 3],
                path,
            });
        }
    }
    for name in names("wheels") {
        let path = format!("wheels.{name}");
        found.push(Item {
            what: What::Wheel {
                radius: number(fields, &format!("{path}.radius_m"), 0.1),
                width: number(fields, &format!("{path}.width_m"), 0.3),
            },
            at: vector(fields, &format!("{path}.at")).unwrap_or([0.0; 3]),
            half: None,
            turn_deg: [0.0; 3],
            name,
            path,
        });
    }
    for name in names("hardpoints") {
        let path = format!("hardpoints.{name}");
        let kinds = at(fields, &format!("{path}.kinds")).and_then(Json::as_array);
        let is_way =
            kinds.is_some_and(|kinds| kinds.iter().any(|kind| kind == "dock" || kind == "ramp"));
        found.push(Item {
            what: What::Hardpoint { is_way },
            at: vector(fields, &format!("{path}.at")).unwrap_or([0.0; 3]),
            half: vector(fields, &format!("{path}.half")),
            turn_deg: vector(fields, &format!("{path}.turn_deg")).unwrap_or([0.0; 3]),
            name,
            path,
        });
    }
    for name in names("seats") {
        let path = format!("seats.{name}");
        found.push(Item {
            what: What::Seat,
            at: vector(fields, &format!("{path}.at")).unwrap_or([0.0; 3]),
            half: None,
            turn_deg: [number(fields, &format!("{path}.facing_deg"), 0.0), 0.0, 0.0],
            name: name.clone(),
            path: path.clone(),
        });
        let exits = at(fields, &format!("{path}.exits"))
            .and_then(Json::as_array)
            .map_or(0, Vec::len);
        for nth in 0..exits {
            let exit = format!("{path}.exits[{nth}]");
            found.push(Item {
                name: format!("{name}, exit {}", nth + 1),
                what: What::Exit,
                at: vector(fields, &exit).unwrap_or([0.0; 3]),
                half: None,
                turn_deg: [0.0; 3],
                path: exit,
            });
        }
    }
    found
}

/// A model at its place in the vehicle.
pub(super) struct Placed {
    pub wire: Arc<Wire>,
    pub at: [f32; 3],
    pub turn_deg: [f32; 3],
    pub scale: f32,
    /// Where the hardpoint is, when it is the model of a part.
    pub hardpoint: Option<([f32; 3], [f32; 3])>,
}

impl Placed {
    /// A place of the model, seen from the vehicle.
    pub fn of(&self, corner: [f32; 3]) -> [f32; 3] {
        let place = model_place(self.at, self.turn_deg);
        let here = place.of(corner.map(|part| part * self.scale));
        let Some((at, turn_deg)) = self.hardpoint else {
            return here;
        };
        let turned = turned(turn_deg).turn_f32(here);
        std::array::from_fn(|axis| at[axis] + turned[axis])
    }
}

/// What the mouse holds.
#[derive(Clone, Debug)]
pub(super) struct Drag {
    pub item: Item,
    grab: Grab,
    /// How far the pointer went, in metres.
    moved: [f32; 3],
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Grab {
    Whole,
    /// The side of a box across this axis, in this direction.
    End(usize, f32),
}

/// What happened in the plans.
#[derive(Default)]
pub(super) struct Done {
    pub picked: Option<Option<String>>,
    /// The new place and the new size of the item that is moved.
    pub changed: Vec<(String, [f32; 3])>,
}

pub(super) struct Shown<'a> {
    pub items: &'a [Item],
    pub models: &'a [Placed],
    pub picked: Option<&'a str>,
    /// The paths of the items with a problem.
    pub wrong: &'a [String],
    /// Places are whole multiples of this, in metres.
    pub snap: f32,
}

/// The part of the vehicle that fits into plans of this size.
pub(super) fn fit(items: &[Item], models: &[Placed], room: egui::Vec2) -> Sight {
    let (mut least, mut most) = ([f32::INFINITY; 3], [f32::NEG_INFINITY; 3]);
    let mut hold = |corner: [f32; 3]| {
        for axis in 0..3 {
            least[axis] = least[axis].min(corner[axis]);
            most[axis] = most[axis].max(corner[axis]);
        }
    };
    for item in items {
        let half = match item.what {
            What::Wheel { radius, width } => [radius, width / 2.0, radius],
            _ => item.half.unwrap_or([0.0; 3]),
        };
        for of in CORNERS {
            hold(item.corner(half, of));
        }
    }
    for model in models {
        for line in &model.wire.lines {
            line.iter().for_each(|corner| hold(model.of(*corner)));
        }
    }
    if least[0] > most[0] {
        (least, most) = ([-2.0; 3], [2.0; 3]);
    }
    let size: [f32; 3] = std::array::from_fn(|axis| (most[axis] - least[axis]).max(0.5) * 1.15);
    let scales = [
        room.x * 0.5 / size[1],
        room.y / size[0],
        room.x * 0.5 / size[0],
        room.y * 0.5 / size[2],
    ];
    Sight {
        middle: std::array::from_fn(|axis| (least[axis] + most[axis]) / 2.0),
        scale: scales.into_iter().fold(400.0, f32::min).max(1.0),
    }
}

const CORNERS: [[f32; 3]; 8] = [
    [-1.0, -1.0, -1.0],
    [1.0, -1.0, -1.0],
    [1.0, 1.0, -1.0],
    [-1.0, 1.0, -1.0],
    [-1.0, -1.0, 1.0],
    [1.0, -1.0, 1.0],
    [1.0, 1.0, 1.0],
    [-1.0, 1.0, 1.0],
];
const EDGES: [[usize; 2]; 12] = [
    [0, 1],
    [1, 2],
    [2, 3],
    [3, 0],
    [4, 5],
    [5, 6],
    [6, 7],
    [7, 4],
    [0, 4],
    [1, 5],
    [2, 6],
    [3, 7],
];

/// One plan on the screen.
struct Canvas<'a> {
    plan: Plan,
    rect: Rect,
    sight: Sight,
    painter: &'a egui::Painter,
}

impl Canvas<'_> {
    fn on_screen(&self, place: [f32; 3]) -> Pos2 {
        let [(right, sign_x), (up, sign_y)] = self.plan.axes();
        let x = (place[right] - self.sight.middle[right]) * sign_x * self.sight.scale;
        let y = (place[up] - self.sight.middle[up]) * sign_y * self.sight.scale;
        self.rect.center() + vec2(x, -y)
    }

    /// How far a move of the pointer goes in the vehicle.
    fn metres(&self, moved: egui::Vec2) -> [f32; 3] {
        let [(right, sign_x), (up, sign_y)] = self.plan.axes();
        let mut found = [0.0; 3];
        found[right] = moved.x * sign_x / self.sight.scale;
        found[up] = -moved.y * sign_y / self.sight.scale;
        found
    }

    fn line(&self, [a, b]: [[f32; 3]; 2], stroke: Stroke) {
        let ends = [self.on_screen(a), self.on_screen(b)];
        // A line outside of the plan costs time and shows nothing.
        if Rect::from_two_pos(ends[0], ends[1]).intersects(self.rect.expand(1.0)) {
            self.painter.line_segment(ends, stroke);
        }
    }

    fn grid(&self) {
        let steps = [0.1, 0.5, 1.0, 5.0, 10.0, 50.0, 100.0, 500.0];
        let wide = |step: &&f32| **step * self.sight.scale >= 14.0;
        let step = steps.iter().find(wide).copied().unwrap_or(1_000.0);
        for ((axis, sign), is_across) in self.plan.axes().into_iter().zip([true, false]) {
            let room = if is_across {
                self.rect.width()
            } else {
                self.rect.height()
            };
            let reach = room / 2.0 / self.sight.scale;
            let first = ((self.sight.middle[axis] - reach) / step).ceil() as i64;
            let last = ((self.sight.middle[axis] + reach) / step).floor() as i64;
            for nth in first..=last {
                let off = (nth as f32 * step - self.sight.middle[axis]) * sign * self.sight.scale;
                let stroke = Stroke::new(1.0, if nth == 0 { AXIS } else { GRID });
                if is_across {
                    let x = self.rect.center().x + off;
                    self.painter.vline(x, self.rect.y_range(), stroke);
                } else {
                    let y = self.rect.center().y - off;
                    self.painter.hline(self.rect.x_range(), y, stroke);
                }
            }
        }
        self.painter.text(
            self.rect.left_top() + vec2(8.0, 6.0),
            egui::Align2::LEFT_TOP,
            format!("{}, a square is {step} m", self.plan.name()),
            FontId::proportional(12.0),
            theme::INK_MUTED,
        );
    }

    fn cuboid(&self, item: &Item, half: [f32; 3], stroke: Stroke) {
        let corners = CORNERS.map(|of| item.corner(half, of));
        for [a, b] in EDGES {
            self.line([corners[a], corners[b]], stroke);
        }
    }

    /// The middles of the sides of a box that can be dragged in this plan.
    fn ends(&self, item: &Item) -> Vec<(Grab, Pos2)> {
        let Some(half) = item.half.filter(|_| item.turn_deg == [0.0; 3]) else {
            return Vec::new();
        };
        let axes = self.plan.axes().map(|(axis, _)| axis);
        let mut found = Vec::new();
        for axis in axes {
            for side in [-1.0, 1.0] {
                let mut of = [0.0; 3];
                of[axis] = side;
                let end = self.on_screen(item.corner(half, of));
                found.push((Grab::End(axis, side), end));
            }
        }
        found
    }

    fn item(&self, item: &Item, is_picked: bool, is_wrong: bool) {
        let color = match (is_wrong, is_picked) {
            (true, _) => theme::ERROR,
            (_, true) => theme::INK_BRIGHT,
            _ => item.color(),
        };
        let stroke = Stroke::new(if is_picked { 2.0 } else { 1.0 }, color);
        let middle = self.on_screen(item.at);
        match item.what {
            What::Hull => {
                if let Some(half) = item.half {
                    self.cuboid(item, half, stroke);
                }
                self.painter.circle_filled(middle, 2.0, color);
            }
            What::Room { .. } => {
                if let Some(half) = item.half {
                    self.cuboid(item, half, stroke);
                }
            }
            What::Wheel { radius, width } => {
                if self.plan == Plan::Side {
                    self.painter
                        .circle_stroke(middle, radius * self.sight.scale, stroke);
                } else {
                    self.cuboid(item, [radius, width / 2.0, radius], stroke);
                }
                self.painter.circle_filled(middle, 2.0, color);
            }
            What::Hardpoint { .. } => {
                if let Some(half) = item.half {
                    self.cuboid(
                        item,
                        half,
                        Stroke::new(stroke.width, color.gamma_multiply(0.7)),
                    );
                }
                self.painter.rect_filled(
                    Rect::from_center_size(middle, vec2(7.0, 7.0)),
                    1.0,
                    color,
                );
                self.arrow(item, 0.9, stroke);
            }
            What::Seat => {
                self.painter.circle_filled(middle, 5.0, color);
                self.arrow(item, 0.6, stroke);
            }
            What::Exit => {
                self.painter.circle_stroke(middle, 3.5, stroke);
            }
        }
        if is_picked {
            for (_, end) in self.ends(item) {
                let handle = Rect::from_center_size(end, vec2(8.0, 8.0));
                self.painter.rect_filled(handle, 1.0, theme::GROUND);
                self.painter
                    .rect_stroke(handle, 1.0, stroke, egui::StrokeKind::Inside);
            }
        }
        let is_box = matches!(item.what, What::Hull | What::Room { .. });
        let is_named = is_picked || !(is_box || item.what == What::Exit);
        if is_named {
            self.painter.text(
                middle + vec2(8.0, -7.0),
                egui::Align2::LEFT_BOTTOM,
                &item.name,
                FontId::proportional(12.0),
                color,
            );
        }
    }

    /// A line to where the item looks.
    fn arrow(&self, item: &Item, long: f32, stroke: Stroke) {
        let tip = item.corner([long, 0.0, 0.0], [1.0, 0.0, 0.0]);
        self.line([item.at, tip], stroke);
    }

    /// What the pointer would grab at `pointer`.
    fn under<'a>(&self, shown: &Shown<'a>, pointer: Pos2) -> Option<(&'a Item, Grab)> {
        let is_picked = |item: &&Item| shown.picked == Some(item.path.as_str());
        let near = |place: Pos2| place.distance(pointer) <= REACH;
        if let Some(item) = shown.items.iter().find(is_picked) {
            let mut ends = self.ends(item).into_iter();
            if let Some((grab, _)) = ends.find(|(_, end)| near(*end)) {
                return Some((item, grab));
            }
            if near(self.on_screen(item.at)) {
                return Some((item, Grab::Whole));
            }
        }
        let distance = |item: &&Item| self.on_screen(item.at).distance(pointer);
        let nearest = shown
            .items
            .iter()
            // The middle of a wall or of the floor is not drawn.
            .filter(|item| !item.is_of_room() && near(self.on_screen(item.at)))
            .min_by(|a, b| distance(a).total_cmp(&distance(b)));
        if let Some(item) = nearest {
            return Some((item, Grab::Whole));
        }
        // Inside of several boxes, the smallest one is meant.
        let area = |item: &Item| {
            let half = item.half?;
            let corners = CORNERS.map(|of| self.on_screen(item.corner(half, of)));
            let outline = Rect::from_points(&corners);
            outline.contains(pointer).then(|| outline.area())
        };
        (shown.items.iter())
            .filter_map(|item| Some((item, area(item)?)))
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(item, _)| (item, Grab::Whole))
    }
}

/// `value` as a whole multiple of `step`, without the small errors of the division.
pub(super) fn snapped(value: f32, step: f32) -> f64 {
    let value = f64::from(value);
    let step = f64::from(step);
    let near = if step > 0.0 {
        (value / step).round() * step
    } else {
        value
    };
    (near * 1_000.0).round() / 1_000.0
}

/// Shows one plan in `rect`.
pub(super) fn show(
    ui: &mut egui::Ui,
    rect: Rect,
    plan: Plan,
    shown: &Shown<'_>,
    sight: &mut Sight,
    drag: &mut Option<Drag>,
) -> Done {
    let mut done = Done::default();
    let response = ui.interact(
        rect,
        ui.id().with(plan.name()),
        egui::Sense::click_and_drag(),
    );
    let pointer = response.interact_pointer_pos().or(response.hover_pos());
    // The wheel makes everything larger around the pointer.
    if let Some(pointer) = response.hover_pos() {
        let wheel = ui.input(|input| input.smooth_scroll_delta.y);
        if wheel != 0.0 {
            let before = sight.scale;
            sight.scale = (before * (wheel / 300.0).exp()).clamp(0.5, 2_000.0);
            let off = pointer - rect.center();
            let [(right, sign_x), (up, sign_y)] = plan.axes();
            let share = 1.0 / before - 1.0 / sight.scale;
            sight.middle[right] += off.x * sign_x * share;
            sight.middle[up] -= off.y * sign_y * share;
        }
    }
    let painter = ui.painter_at(rect);
    let mut canvas = Canvas {
        plan,
        rect,
        sight: *sight,
        painter: &painter,
    };
    let is_moving = |button| response.dragged_by(button);
    if is_moving(egui::PointerButton::Secondary) || is_moving(egui::PointerButton::Middle) {
        let moved = canvas.metres(response.drag_delta());
        for (middle, moved) in sight.middle.iter_mut().zip(moved) {
            *middle -= moved;
        }
        canvas.sight = *sight;
    }
    let over = pointer.and_then(|pointer| canvas.under(shown, pointer));
    if response.clicked() {
        done.picked = Some(over.map(|(item, _)| item.path.clone()));
    }
    if response.drag_started_by(egui::PointerButton::Primary) {
        let origin = ui.input(|input| input.pointer.press_origin());
        let grabbed = origin.and_then(|origin| canvas.under(shown, origin));
        *drag = grabbed.map(|(item, grab)| Drag {
            item: item.clone(),
            grab,
            moved: [0.0; 3],
        });
        if let Some((item, _)) = grabbed {
            done.picked = Some(Some(item.path.clone()));
        }
    }
    if response.dragged_by(egui::PointerButton::Primary)
        && let Some(held) = drag
    {
        let moved = canvas.metres(response.drag_delta());
        for (held, moved) in held.moved.iter_mut().zip(moved) {
            *held += moved;
        }
        done.changed = held.changes(plan, shown.snap);
    }
    if response.drag_stopped() {
        *drag = None;
    }
    match over {
        Some((_, Grab::End(axis, _))) => {
            let is_across = plan.axes()[0].0 == axis;
            ui.ctx().set_cursor_icon(if is_across {
                egui::CursorIcon::ResizeHorizontal
            } else {
                egui::CursorIcon::ResizeVertical
            });
        }
        Some(_) => ui.ctx().set_cursor_icon(egui::CursorIcon::Grab),
        None => {}
    }

    painter.rect_filled(rect, 4.0, theme::GROUND);
    canvas.grid();
    for model in shown.models {
        let color = if model.hardpoint.is_some() {
            PART
        } else {
            MODEL
        };
        for line in &model.wire.lines {
            let line = line.map(|corner| model.of(corner));
            canvas.line(line, Stroke::new(1.0, color));
        }
    }
    let is_picked = |item: &Item| shown.picked == Some(item.path.as_str());
    for item in shown.items.iter().filter(|item| !is_picked(item)) {
        canvas.item(item, false, shown.wrong.contains(&item.path));
    }
    for item in shown.items.iter().filter(|item| is_picked(item)) {
        canvas.item(item, true, false);
    }
    painter.rect_stroke(
        rect,
        4.0,
        Stroke::new(1.0, theme::LINE),
        egui::StrokeKind::Inside,
    );
    if let Some(pointer) = pointer {
        let [(right, sign_x), (up, sign_y)] = plan.axes();
        let off = (pointer - rect.center()) / sight.scale;
        let x = sight.middle[right] + off.x * sign_x;
        let y = sight.middle[up] - off.y * sign_y;
        let names = ["forward", "left", "up"];
        painter.text(
            pos2(rect.right() - 8.0, rect.bottom() - 6.0),
            egui::Align2::RIGHT_BOTTOM,
            format!("{} {x:.2} m, {} {y:.2} m", names[right], names[up]),
            FontId::proportional(12.0),
            theme::INK_MUTED,
        );
    }
    done
}

impl Drag {
    /// The fields of the item after the pointer went this far.
    fn changes(&self, plan: Plan, snap: f32) -> Vec<(String, [f32; 3])> {
        let item = &self.item;
        let mut place = item.at;
        match (self.grab, item.half) {
            (Grab::End(axis, side), Some(mut half)) => {
                let other = item.at[axis] - side * half[axis];
                let end =
                    snapped(item.at[axis] + side * half[axis] + self.moved[axis], snap) as f32;
                let size = ((end - other) * side).max(2.0 * THIN);
                half[axis] = size / 2.0;
                place[axis] = other + side * size / 2.0;
                item.fields_at(place, Some(half))
            }
            _ => {
                // The size stays as it is. A box of the room snaps with its corner.
                let half = item.half.filter(|_| item.is_of_room());
                for (axis, _) in plan.axes() {
                    let off = half.map_or(0.0, |half| half[axis]);
                    let end = snapped(item.at[axis] - off + self.moved[axis], snap) as f32;
                    place[axis] = end + off;
                }
                item.fields_at(place, half)
            }
        }
    }
}
