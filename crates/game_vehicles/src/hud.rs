//! What the screen says about vehicles: the key that enters a free seat nearby or repairs
//! a part, the speed, the shields and the hull for the character who steers, where the
//! guns point, where the other ships are, which of them the missiles are locked on and at which part,
//! which missiles follow the own ship, the key that docks, and the values that
//! layouts and mods read (`core.vehicle.*`). For a creature that can be ridden the
//! screen says the same things, with its stamina in place of a hull. The lines about
//! the parts of the own ship are in `hud_parts`.

use bevy::camera::visibility::RenderLayers;
use bevy::camera::{CameraOutputMode, RenderTarget};
use bevy::ecs::system::SystemParam;
use bevy::math::DVec3;
use bevy::prelude::*;
use bevy::render::render_resource::BlendState;
use kjk_game::hud_api::{
    Actions, ActiveModeCapabilities, ActiveRules, Busy, DrawnCrafts, EJECT_KEY, HELM_KEYS,
    KeyAction, OBJECT_KEY, Outgoing, OverlayCamera, OwnSeat, OwnView, PhotoMode, PresentedSnapshot,
    Prompts, Repair, SCREEN_KEY, SceneSwap, Seated, TRIP_KEYS, Targeted, Ui, VehicleUse, WING_KEYS,
    hostile_to_party, is_at_workshop, is_enemy_craft, is_jammed, known, leader_busy, lock_of,
    nearby, new_items, photo_mode_off, place_name, text_of,
};
use kjk_game::lifecycle_view::SceneCamera;
use kjk_game::scene::{RenderOrigin, game_to_bevy, to_bevy_exact};
use kjk_game::ship_inside::{AtPort, around, at_ports};
use kjk_game::vehicle_use::way_to_port;
use sim::action::{Action, HelmSide, TravelOrder, WingOrder};
use sim::contacts::ContactLevel;
use sim::craft::{
    AttachSlot, Attached, Contact, Course, CraftBody, CraftState, CraftSystems, Order,
    vehicle_buttons,
};
use sim::hooks::ModeCaps;
use sim::travel::{Goal, Travel};
use sim::{Instances, InternId, Level, SimId, Snapshot};
use ui::bus::VehicleValues;
use ui::vehicle_lines::{Part, Place, VehicleLines};
use vehicle_api::records::UsedBy;
use vehicle_api::{
    HardpointDef, MOST_SIDES, PartRules, Riding, SeatDef, VehicleCatalog, VehicleDef,
};
use vfs::resolver::Resolver;

use crate::hud_parts;

/// The whole picture. Everything of this file is on it.
#[derive(Component)]
pub struct Screen;

/// The camera that draws the [`Screen`]. It draws nothing else.
#[derive(Component)]
pub struct ScreenCamera;

/// The camera draws after the game's own display (13) and before a movie (20).
const ORDER: isize = 14;

/// The line at the free seat of a vehicle.
#[derive(Component)]
pub struct EnterLine;

/// The line with the speed.
#[derive(Component)]
pub struct SpeedLine;

/// The line that says that the ship can dock or leave its port, that it can use an object
/// nearby, and that it is time to leave the ship in an escape pod.
#[derive(Component)]
pub struct DockLine;

/// The lines that the player is told for some seconds, such as why a jump was refused.
#[derive(Component)]
pub struct MessageLine;

/// A place in the column of lines over the lower edge. The column has one of each, and they never
/// cover each other.
#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub enum Slot {
    /// The [`MessageLine`], above the others.
    Message,
    /// The [`DockLine`], above the speed.
    Dock,
    /// The [`SpeedLine`].
    Speed,
}

/// Where a line is.
enum Spot {
    /// This far over the lower edge.
    Over(Val),
    In(Slot),
}

/// A mark over the picture: where the guns point, or another vehicle.
#[derive(Component)]
pub struct Mark(usize);

/// The parts of the display as the mods have them.
#[derive(Resource, Default)]
pub struct HudLayout {
    /// Which version of the mods' layouts this is (`GuiAssets::layout_generation`).
    read: Option<u64>,
    lines: VehicleLines,
}

/// The box for the parts that a mod has moved. It has the shape of a layout and is in the middle of
/// the screen, where the layouts of mods are too.
#[derive(Component)]
pub struct MovedFrame;

/// The words of a part that a mod has moved.
#[derive(Component)]
pub struct MovedLine(Part);

/// Reads the layout of the display when the mods or their files have changed.
pub fn read_layout(
    ui: Option<Res<Ui>>,
    mut layout: ResMut<HudLayout>,
    screens: Query<Entity, With<Screen>>,
    mut commands: Commands,
) {
    let Some(assets) = ui.as_ref().and_then(|ui| ui.assets.as_ref()) else {
        return;
    };
    let now = Some(assets.layout_generation());
    if layout.read == now {
        return;
    }
    let lines = assets.vehicle_lines().unwrap_or_else(|why| {
        warn!("the display of vehicles stays as the game has it: {why}");
        VehicleLines::default()
    });
    // The lines are made again at their new places.
    if lines != layout.lines {
        (screens.iter()).for_each(|screen| commands.entity(screen).despawn());
    }
    *layout = HudLayout { read: now, lines };
}

/// Where the lines are over the lower edge, in percent of the height. The bars and the items of
/// the character are at the lower left, and they reach up to 10 percent.
const OVER_BARS: i32 = 11;
/// The least height of the lines that begin with the speed, in percent of the height. The line
/// about ports, objects and escape pods is above them, so it stays in its place while there are
/// few of them. In a picture that is 720 pixels high there is room for six lines. More lines push
/// it up.
const SPEED_LINES: f32 = 23.0;
/// The line at a free seat. The lines with the speed are only there for somebody in a seat.
const AT_SEAT: i32 = 24;

/// Kilometres in an hour for each metre in a second.
const KM_H: f32 = 3.6;

/// The pilot reads that the ship can dock when its port is this many times as far
/// from another port as the port can catch it.
const DOCK_HINT: f32 = 4.0;

/// Everybody in the ship reads about its escape pods when its hull has less than one part
/// in this many left.
const WEAK_HULL: i32 = 4;

/// How far ahead the mark of the guns is, in metres. A gun without any target is
/// aimed at this distance.
const AIM_M: f32 = 500.0;

/// The nearest and the farthest vehicle with a mark, in metres.
const MARKED_M: [f32; 2] = [40.0, 10_000.0];

/// How far over the middle of a ship its name is, as a share of how far the ship
/// reaches.
const LABEL_AT: f32 = 0.6;

/// The size of the letters of a line, in points.
const LINE_FONT: f32 = 20.0;

/// The size of the letters of a name, and about how much room one letter and one line
/// take, in points.
const LABEL_FONT: f32 = 16.0;
const LETTER: Vec2 = Vec2::new(8.5, 20.0);

/// What a ship has in place of its name when a nearer ship's name is there already. The font has
/// only the letters and signs of ASCII.
const NO_ROOM: &str = "o";

const PLAIN: Color = Color::srgb(0.85, 0.93, 1.0);
const HOSTILE: Color = Color::srgb(1.0, 0.42, 0.34);
/// The ground behind each line, so that it can be read over bright engines and planets.
const GROUND: Color = Color::srgba(0.0, 0.01, 0.03, 0.8);

/// Makes the [`Screen`] and its camera, which draws over the picture of the scene's
/// camera. The camera rests while there is nothing to show, and while the player hides the
/// interface.
pub fn screen(
    ui: Option<Res<Ui>>,
    scene: Query<Option<&RenderTarget>, SceneCamera>,
    mut cameras: Query<(Entity, &mut Camera), With<ScreenCamera>>,
    screens: Query<(Entity, &UiTargetCamera), With<Screen>>,
    shown: Query<&Visibility, Shown>,
    mut commands: Commands,
) {
    let shows = !ui.is_some_and(|ui| ui.hides_hud())
        && shown.iter().any(|shown| *shown != Visibility::Hidden);
    let camera = if let Some((camera, mut state)) = cameras.iter_mut().next() {
        if state.is_active != shows {
            state.is_active = shows;
        }
        camera
    } else {
        let Some(target) = scene.iter().next() else {
            return;
        };
        let mut camera = commands.spawn((
            Camera2d,
            Camera {
                order: ORDER,
                // The camera has a picture of its own. It is wiped in each frame, or old
                // lines would stay, and laid over the picture of the game.
                clear_color: ClearColorConfig::Custom(Color::NONE),
                output_mode: CameraOutputMode::Write {
                    blend_state: Some(BlendState::PREMULTIPLIED_ALPHA_BLENDING),
                    clear_color: ClearColorConfig::None,
                },
                is_active: false,
                ..default()
            },
            RenderLayers::none(),
            OverlayCamera,
            ScreenCamera,
        ));
        if let Some(target) = target {
            camera.insert(target.clone());
        }
        camera.id()
    };
    match screens.iter().next() {
        Some((_, on)) if on.0 == camera => {}
        Some((screen, _)) => {
            commands.entity(screen).insert(UiTargetCamera(camera));
        }
        None => {
            let screen = Node {
                position_type: PositionType::Absolute,
                width: percent(100),
                height: percent(100),
                ..default()
            };
            let column = Node {
                position_type: PositionType::Absolute,
                left: percent(0),
                right: percent(0),
                bottom: percent(OVER_BARS),
                flex_direction: FlexDirection::Column,
                ..default()
            };
            let slot = |slot: Slot| {
                let least = match slot {
                    Slot::Message | Slot::Dock => Val::Auto,
                    Slot::Speed => Val::Vh(SPEED_LINES),
                };
                let node = Node {
                    justify_content: JustifyContent::Center,
                    align_items: AlignItems::FlexEnd,
                    min_height: least,
                    ..default()
                };
                (slot, node)
            };
            let around = Node {
                justify_content: JustifyContent::Center,
                ..screen.clone()
            };
            let frame = Node {
                height: percent(100),
                aspect_ratio: Some(4.0 / 3.0),
                flex_shrink: 0.0,
                ..default()
            };
            commands
                .spawn((Screen, UiTargetCamera(camera), screen))
                .with_child((
                    column,
                    children![slot(Slot::Message), slot(Slot::Dock), slot(Slot::Speed)],
                ))
                .with_child((around, children![(MovedFrame, frame)]));
        }
    }
}

type OnlyLine<T> = (With<T>, Without<MovedLine>);

/// The parts that a mod has moved, and which these are.
#[derive(SystemParam)]
pub struct Moved<'w, 's> {
    layout: Option<Res<'w, HudLayout>>,
    texts: Query<
        'w,
        's,
        (
            &'static MovedLine,
            &'static mut Text,
            &'static mut Visibility,
        ),
    >,
    frames: Query<'w, 's, Entity, With<MovedFrame>>,
    commands: Commands<'w, 's>,
}

impl Moved<'_, '_> {
    /// Shows those of `lines` that a mod has moved. Those that stay where the game has them are the
    /// answer, one below the other. `parts` are all parts that `lines` can have.
    fn rest(&mut self, parts: &[Part], lines: Vec<(Part, String)>) -> Option<String> {
        let words = |wanted: &dyn Fn(Part) -> bool| {
            let own = lines.iter().filter(|(part, _)| wanted(*part));
            let own: Vec<&str> = own.map(|(_, words)| words.as_str()).collect();
            (!own.is_empty()).then(|| own.join("\n"))
        };
        let Some(layout) = &self.layout else {
            return words(&|_| true);
        };
        for part in parts {
            let Place::At(spot) = layout.lines.place(*part) else {
                continue;
            };
            let words = words(&|own| own == *part);
            let mut made = self.texts.iter_mut();
            if let Some((_, mut text, mut shown)) = made.find(|(own, ..)| own.0 == *part) {
                shown.set_if_neq(match words.is_some() {
                    true => Visibility::Inherited,
                    false => Visibility::Hidden,
                });
                if let Some(words) = words.filter(|words| *words != text.0) {
                    text.0 = words;
                }
                continue;
            }
            if let (Some(words), Some(frame)) = (words, self.frames.iter().next()) {
                let color = spot
                    .color
                    .map(|[red, green, blue]| Color::srgb(red, green, blue));
                self.commands.spawn((
                    MovedLine(*part),
                    Node {
                        position_type: PositionType::Absolute,
                        left: percent(spot.at[0] * 100.0),
                        top: percent(spot.at[1] * 100.0),
                        ..default()
                    },
                    Text::new(words),
                    TextFont::from_font_size(LINE_FONT * spot.size),
                    TextLayout::new(Justify::Left, LineBreak::NoWrap),
                    TextColor(color.unwrap_or(PLAIN)),
                    TextBackgroundColor(GROUND),
                    Visibility::Inherited,
                    ChildOf(frame),
                ));
            }
        }
        words(&|part| layout.lines.place(part) == Place::Column)
    }
}

/// The line of the kind `T`.
#[derive(SystemParam)]
pub struct Line<'w, 's, T: Component> {
    texts: Query<'w, 's, (&'static mut Text, &'static mut Visibility), OnlyLine<T>>,
    screens: Query<'w, 's, Entity, With<Screen>>,
    slots: Query<'w, 's, (Entity, &'static Slot)>,
    commands: Commands<'w, 's>,
}

impl<T: Component> Line<'_, '_, T> {
    /// Shows `words` on the line, or hides it. A new line gets `mark` and is at `spot`.
    fn say(&mut self, mark: T, spot: Spot, words: Option<String>) {
        if let Some((mut text, mut shown)) = self.texts.iter_mut().next() {
            let wanted = if words.is_some() {
                Visibility::Inherited
            } else {
                Visibility::Hidden
            };
            shown.set_if_neq(wanted);
            // A hidden line has no words, so that it takes no room from the line above it.
            let words = words.unwrap_or_else(String::new);
            if words != text.0 {
                text.0 = words;
            }
            return;
        }
        let Some(words) = words else {
            return;
        };
        let place = match spot {
            Spot::Over(bottom) => self.screens.iter().next().map(|screen| {
                let node = Node {
                    position_type: PositionType::Absolute,
                    left: percent(0),
                    right: percent(0),
                    bottom,
                    justify_content: JustifyContent::Center,
                    ..default()
                };
                self.commands.spawn((node, ChildOf(screen))).id()
            }),
            Spot::In(wanted) => (self.slots.iter())
                .find(|(_, slot)| **slot == wanted)
                .map(|(slot, _)| slot),
        };
        let Some(place) = place else {
            return;
        };
        self.commands.spawn((
            mark,
            Text::new(words),
            TextFont::from_font_size(LINE_FONT),
            TextColor(PLAIN),
            TextBackgroundColor(GROUND),
            Visibility::Inherited,
            ChildOf(place),
        ));
    }
}

/// The name of `vehicle` that the player reads.
fn name_of(vehicle: &VehicleDef, resolver: Option<&Resolver>) -> String {
    text_of(&vehicle.record.name, resolver).unwrap_or_else(|| vehicle.name.clone())
}

/// Whether the creature `id` is an enemy of the character `who`. Nobody can ride an enemy.
fn is_enemy(snapshot: &Snapshot, level: &Level, id: SimId, who: SimId) -> bool {
    let objects = Instances::in_snapshot(level, snapshot);
    (snapshot.get(id))
        .is_some_and(|creature| hostile_to_party(snapshot, level, &objects, creature, Some(who)))
}

/// What is left of the stamina of a creature with this body, from 0 to 1. A
/// vehicle has none, and neither has a creature that never gets tired.
fn stamina_of(catalog: &VehicleCatalog, body: &CraftBody) -> Option<f32> {
    let mount = catalog.mount(body.class)?;
    let tires = mount.gaits.iter().any(|gait| gait.stamina_s.is_some());
    tires.then(|| Riding::read(&body.model).stamina)
}

/// The names of the shields that the player reads, in the order of
/// `CraftSystems::shields`.
const SIDES: [&str; MOST_SIDES] = ["front", "rear", "left", "right"];

/// How many points a whole shield of a craft has, and what is left of each. A
/// craft without a shield generator has none.
fn shields_of(
    catalog: &VehicleCatalog,
    vehicle: &VehicleDef,
    systems: &CraftSystems,
    rules: &PartRules,
) -> (i32, [Option<i32>; MOST_SIDES]) {
    let whole = catalog.shield(systems, rules).points;
    let left = std::array::from_fn(|side| {
        (whole > 0 && side < vehicle.sides()).then(|| systems.shields[side])
    });
    (whole, left)
}

/// The first free seat that the character `who` reaches, of the vehicle that is the nearest.
/// `around` is the ship that the character is inside of, and `ports` are the crafts without an
/// inside, such as a boarding pod, at its dock ports or at the ports that lead into the area with
/// the character. The character reaches the seats of such a
/// craft from the port. `reach` is how far the character reaches, in metres.
fn free_seat<'c>(
    snapshot: &Snapshot,
    (around, ports): (Option<&(SimId, CraftState)>, &[AtPort]),
    level: &'c Level,
    (who, reach): (SimId, f32),
) -> Option<(SimId, u8, &'c VehicleDef)> {
    let catalog = level.vehicles();
    let from = snapshot.get(who)?.player?.origin;
    let from = from.map(|units| units * collision::UNIT);
    let mut nearest: Option<(f32, SimId, u8, &VehicleDef)> = None;
    for (id, state) in nearby(snapshot, around) {
        let (Some(craft), Some(seats)) = (&state.body, &state.seats) else {
            continue;
        };
        if seats.of(who).is_some() {
            return None;
        }
        let Some(vehicle) = catalog.vehicle(craft.class) else {
            continue;
        };
        let reaches = |nth| match around.is_some_and(|(ship, _)| *ship == id) {
            true => vehicle.in_reach_inside(nth, &craft.body, from, reach),
            false => vehicle.in_reach(nth, &craft.body, from, reach),
        };
        let Some(seat) = vehicle.first_free(seats, reaches) else {
            continue;
        };
        let far = |at: [f64; 3]| {
            let at = Vec3::from_array(at.map(|metres| metres as f32));
            at.distance_squared(Vec3::from_array(from))
        };
        // Whoever is inside of a ship is at the seat, and not at the middle of the ship.
        let away = match around.is_some_and(|(ship, _)| *ship == id) {
            true => (vehicle.exits_inside(seat).into_iter())
                .map(|at| far(craft.body.point(at)))
                .fold(f32::INFINITY, f32::min),
            false => far(craft.body.pos.metres()),
        };
        let is_creature = catalog.mount(craft.class).is_some();
        if nearest.is_none_or(|(least, ..)| away < least)
            && !(is_creature && is_enemy(snapshot, level, id, who))
        {
            nearest = Some((away, id, seat as u8, vehicle));
        }
    }
    for at in ports {
        let away = at.port.distance_squared(Vec3::from_array(from));
        let Some((seat, vehicle)) = at.free.zip(catalog.vehicle(at.class)) else {
            continue;
        };
        if away <= reach * reach && nearest.is_none_or(|(least, ..)| away < least) {
            nearest = Some((away, at.id, seat, vehicle));
        }
    }
    nearest.map(|(_, id, seat, vehicle)| (id, seat, vehicle))
}

/// Why the character `who` gets into no seat of the vehicle next to it, when there is one. The
/// arguments are those of [`free_seat`], which has found nothing. The vehicle can be locked, its
/// seats can be taken, or it is a creature that is an enemy.
fn why_no_seat(
    snapshot: &Snapshot,
    around: Option<&(SimId, CraftState)>,
    level: &Level,
    (who, reach): (SimId, f32),
    resolver: Option<&Resolver>,
) -> Option<String> {
    let catalog = level.vehicles();
    let from = snapshot.get(who)?.player?.origin;
    let from = from.map(|units| units * collision::UNIT);
    let mut nearest: Option<(f64, String)> = None;
    for (id, state) in nearby(snapshot, around) {
        let (Some(craft), Some(seats)) = (&state.body, &state.seats) else {
            continue;
        };
        if seats.of(who).is_some() {
            return None;
        }
        let Some(vehicle) = catalog.vehicle(craft.class) else {
            continue;
        };
        let is_inside = around.is_some_and(|(ship, _)| *ship == id);
        let mut in_reach = (vehicle.seats.iter().zip(&seats.0).enumerate())
            .filter(|(nth, _)| match is_inside {
                true => vehicle.in_reach_inside(*nth, &craft.body, from, reach),
                false => vehicle.in_reach(*nth, &craft.body, from, reach),
            })
            .map(|(_, seat)| seat)
            .peekable();
        if in_reach.peek().is_none() {
            continue;
        }
        let name = name_of(vehicle, resolver);
        let is_locked =
            in_reach.any(|(seat, state)| state.occupant.is_none() && seat.is_locked(state));
        let is_creature = catalog.mount(craft.class).is_some();
        let words = if is_creature && is_enemy(snapshot, level, id, who) {
            format!("The {name} is an enemy. You cannot ride it.")
        } else if is_locked {
            format!("The {name} is locked.")
        } else {
            format!("Every seat of the {name} is taken.")
        };
        let at = DVec3::from_array(craft.body.pos.metres());
        let away = at.distance_squared(Vec3::from_array(from).as_dvec3());
        if nearest.as_ref().is_none_or(|(least, _)| away < *least) {
            nearest = Some((away, words));
        }
    }
    nearest.map(|(_, words)| words)
}

/// The name of the button that `action` is on.
pub fn key_name(prompts: &Prompts, action: KeyAction, other: &str) -> String {
    (prompts.bound_label(action))
        .map(|label| label.words.into_iter().map(char::from).collect())
        .filter(|key: &String| !key.is_empty())
        .map_or_else(|| other.to_string(), in_words)
}

/// The key `key` as a line of text names it. The comma and the full stop would look like the
/// punctuation of the line, so they get their names.
fn in_words(key: String) -> String {
    for (mark, name) in [(',', "Comma"), ('.', "Period")] {
        if let Some(held) = key.strip_suffix(mark) {
            return format!("{held}{name}");
        }
    }
    key
}

/// The name of the part that the player could repair, and how many percent of it are left.
fn damage_of<'a>(
    mut crafts: impl Iterator<Item = (SimId, &'a CraftState)>,
    catalog: &VehicleCatalog,
    repair: Repair,
    resolver: Option<&Resolver>,
) -> Option<(String, u16)> {
    let (_, craft) = crafts.find(|(id, _)| *id == repair.vehicle)?;
    let mut parts = craft.systems.as_ref()?.parts.iter();
    let own = parts.find(|part| part.hardpoint == repair.hardpoint)?;
    let part = catalog.part(own.part)?;
    let name = text_of(&part.record.name, resolver).unwrap_or_else(|| part.name.clone());
    Some((name, own.integrity / 10))
}

/// Says that a vehicle can be entered, and enters it when the use key is
/// pressed. When the crosshair is on something that can be used or talked to, that
/// goes first. KOTOR's controls have no crosshair. They select somebody far away by
/// themselves, so the target goes first there only while the character stands close enough to
/// use it with the key ([`Targeted::takes_use_key`]). A damaged part that the character is
/// close enough to for a repair goes before the seats. In the room inside of a ship these are
/// the seats and the parts of that ship, and the seats of a pod at one of its dock ports. In an
/// area they are also the seats of a pod at a port of a station that leads into this area.
#[allow(clippy::too_many_arguments)]
pub fn enter(
    (presented, seat, swap): (Res<PresentedSnapshot>, Option<Res<OwnSeat>>, Res<SceneSwap>),
    (joined, book): (Option<Res<OwnView>>, Option<Res<ActiveRules>>),
    (targeted, modes): (Option<Res<Targeted>>, Option<Res<ActiveModeCapabilities>>),
    (prompts, actions): (Prompts, Option<Res<Actions>>),
    (taken, photo, mut used): (Busy, Option<Res<PhotoMode>>, Option<ResMut<VehicleUse>>),
    mut outgoing: Option<ResMut<Outgoing>>,
    (mut line, mut moved): (Line<EnterLine>, Moved),
) {
    let snapshot = presented.0.current();
    let has_crosshair = modes.is_none_or(|modes| !modes.has(ModeCaps::KOTOR_CONTROLS));
    let busy = leader_busy(taken)
        || !photo_mode_off(photo)
        || targeted.is_some_and(|targeted| {
            let can_be_used = targeted.object.is_some() && !targeted.choices.is_empty();
            can_be_used && (has_crosshair || targeted.takes_use_key)
        });
    let resolver = swap.resolver.as_deref();
    let ports = (joined.as_deref()).map_or_else(Vec::new, |own| at_ports(own, &swap.level));
    let around = (joined.as_deref()).and_then(|own| around(own, &swap.level));
    let crafts = || nearby(snapshot, around.as_ref());
    let repair = used.as_ref().filter(|_| !busy);
    let damage = (repair.and_then(|used| used.repair))
        .and_then(|repair| damage_of(crafts(), swap.level.vehicles(), repair, resolver));
    if let Some((part, left)) = damage {
        let key = key_name(&prompts, KeyAction::Use, "Use");
        let words = format!("Hold {key}: Repair the {part} ({left}%)");
        let words = moved.rest(&[Part::Seat], vec![(Part::Seat, words)]);
        line.say(EnterLine, Spot::Over(percent(AT_SEAT)), words);
        if let Some(used) = &mut used {
            used.offers = true;
        }
        return;
    }
    let reach = book.map_or(rules::vehicles::seats::REACH_M, |book| {
        book.0.vehicles.seats.reach_m
    });
    let is_there = !ports.is_empty() || crafts().next().is_some();
    let me = (seat.filter(|_| !busy && is_there)).and_then(|seat| snapshot.standing(seat.0));
    let found = me.and_then(|me| {
        let ships = (around.as_ref(), &ports[..]);
        free_seat(snapshot, ships, &swap.level, (me.id, reach))
    });
    let is_pressed = actions.is_some_and(|actions| actions.pressed(KeyAction::Use));
    if let Some(used) = &mut used {
        used.offers = found.is_some();
        if is_pressed && found.is_some() {
            used.says.asks();
        }
        let why = (me.filter(|_| is_pressed && found.is_none())).and_then(|me| {
            let who = (me.id, reach);
            why_no_seat(snapshot, around.as_ref(), &swap.level, who, resolver)
        });
        if let Some(why) = why {
            used.says.say(why);
        }
    }
    if let (Some((vehicle, seat, _)), Some(outgoing), true) = (&found, &mut outgoing, is_pressed) {
        outgoing.0.push(Action::EnterSeat {
            vehicle: *vehicle,
            seat: *seat,
        });
    }
    let words = found.map(|(id, nth, vehicle)| {
        let name = name_of(vehicle, resolver);
        let key = key_name(&prompts, KeyAction::Use, "Use");
        let is_creature = swap.level.vehicles().mount(vehicle.id).is_some();
        let is_around = around.as_ref().is_some_and(|(ship, _)| *ship == id);
        // The character stays where it is and steers from there.
        let is_remote = (vehicle.seats.get(usize::from(nth))).is_some_and(SeatDef::is_remote);
        let does = match (is_creature, is_remote, is_around) {
            (true, ..) => "Ride",
            (false, true, _) => "Steer",
            (false, false, true) => "Sit down in",
            (false, false, false) => "Enter",
        };
        (Part::Seat, format!("{key}: {does} the {name}"))
    });
    let words = moved.rest(&[Part::Seat], words.into_iter().collect());
    line.say(EnterLine, Spot::Over(percent(AT_SEAT)), words);
}

/// How far away each missile is that follows the craft `own`, in metres. The
/// nearest one comes first.
fn followers(snapshot: &Snapshot, own: SimId) -> Vec<f32> {
    let place = |craft: &CraftState| Some(craft.body.as_ref()?.body.pos);
    let craft = snapshot.crafts.iter().find(|(id, _)| *id == own);
    let Some(own_at) = craft.and_then(|(_, craft)| place(craft)) else {
        return Vec::new();
    };
    let mut far: Vec<f32> = (snapshot.crafts.iter())
        .filter(|(_, craft)| {
            craft
                .missile
                .is_some_and(|missile| missile.target == Some(own))
        })
        .filter_map(|(_, craft)| Some(Vec3::from_array(place(craft)?.minus(own_at)).length()))
        .collect();
    far.sort_by(f32::total_cmp);
    far
}

/// `left` of `whole` points in percent. A record can have so many points that 100 times as many
/// do not fit into an `i32`.
fn in_percent(left: i32, whole: i32) -> i64 {
    i64::from(left.max(0)) * 100 / i64::from(whole.max(1))
}

/// The mark at the place to which the guns have to point to hit the target.
const AIM_HELP: &str = "( )";

/// What a pilot reads about a craft that the sensors have only just found.
const UNKNOWN: &str = "Unknown ship";

/// What the pilot reads about another craft over its distance. `level` is how well
/// the sensors know it.
fn known_as(craft: &CraftState, (name, whole): (String, i32), level: ContactLevel) -> String {
    match (level, &craft.systems) {
        (ContactLevel::Detected, _) => UNKNOWN.into(),
        (ContactLevel::Scanned, Some(systems)) if whole > 0 => {
            format!("{name}\nHull {}%", in_percent(systems.hull, whole))
        }
        (ContactLevel::Identified | ContactLevel::Scanned, _) => name,
    }
}

/// The craft that the seat `nth` of `craft` has as its target, with missiles or with guns.
fn target_of(craft: &CraftState, nth: u8) -> Option<SimId> {
    craft.seats.as_ref()?.0.get(usize::from(nth))?.lock
}

/// Where the seat of the player has to point its guns so that the shots meet its target, as a
/// place in the area. It is the part that the player chose, or the middle of the target. There is
/// none without a gun or a target, and none when the target is out of range.
fn aim_help(
    (snapshot, catalog, crafts): (&Snapshot, &VehicleCatalog, &DrawnCrafts),
    (seated, craft): (&Seated, &CraftState),
    rules: &PartRules,
) -> Option<DVec3> {
    let target = target_of(craft, seated.seat)?;
    let (own, there) = (
        crafts.0.get(&seated.vehicle)?,
        crafts
            .0
            .get(&target)
            .filter(|there| there.class != InternId::NONE)?,
    );
    let vehicle = catalog.vehicle(seated.class)?;
    let nth = usize::from(seated.seat);
    let systems = craft.systems.as_ref()?;
    let aim = craft.seats.as_ref()?.0.get(nth)?.aim;
    let supply = catalog.supply(systems, rules);
    let gun = catalog.seat_gun(vehicle, (systems, &supply), (nth, aim))?;
    let part = aimed_part((snapshot, catalog), craft, (seated.seat, target))
        .map_or(Vec3::ZERO, |(_, place)| Vec3::from_array(place.record.at));
    let from = own.exact + (own.rot * Vec3::from_array(gun.at)).as_dvec3();
    let to = (there.exact + (there.rot * part).as_dvec3() - from).as_vec3();
    let away = there.vel - own.vel;
    let way = vehicle_api::lead(to.to_array(), away.to_array(), gun.shot)?;
    Some(from + Vec3::from_array(way).as_dvec3())
}

/// The part of the craft `target` that the seat `nth` of `craft` aims at, and the record of the
/// craft.
fn aimed_part<'c>(
    (snapshot, catalog): (&Snapshot, &'c VehicleCatalog),
    craft: &CraftState,
    (nth, target): (u8, SimId),
) -> Option<(&'c VehicleDef, &'c HardpointDef)> {
    let part = craft.seats.as_ref()?.0.get(usize::from(nth))?.part?;
    let (_, craft) = snapshot.crafts.iter().find(|(id, _)| *id == target)?;
    let vehicle = catalog.vehicle(craft.body.as_ref()?.class)?;
    let place = vehicle.hardpoints.iter().find(|place| place.id == part)?;
    Some((vehicle, place))
}

/// How whole the part in a hardpoint of `craft` is, in percent.
fn left_of(craft: &CraftState, place: &HardpointDef) -> Option<u16> {
    let mut parts = craft.systems.as_ref()?.parts.iter();
    let part = parts.find(|part| part.hardpoint == place.id)?;
    Some(part.integrity.div_ceil(10))
}

/// What the steered ship has to do with dock ports now.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Port {
    /// Another ship holds it with a tractor beam, or held it with one until it was at the
    /// port.
    Captive,
    /// It holds another ship like that.
    Captor,
    Docked,
    /// It could dock soon.
    Near,
}

/// What the ship `own` has to do with dock ports, if anything. `book` has the rule about how
/// close two ports have to be.
fn port_near(
    snapshot: &Snapshot,
    catalog: &VehicleCatalog,
    own: SimId,
    book: Option<&ActiveRules>,
) -> Option<Port> {
    let (_, state) = (snapshot.crafts.iter()).find(|(id, _)| *id == own)?;
    let ship = state.body?;
    let is_forced = |on: &Attached| matches!(on.slot, AttachSlot::Held(_));
    if matches!(ship.contact, Contact::Docked(..)) {
        let is_captive = state.attached.as_ref().is_some_and(is_forced);
        return Some(if is_captive {
            Port::Captive
        } else {
            Port::Docked
        });
    }
    let holds = |on: &Attached| on.parent == own && is_forced(on);
    if (snapshot.crafts.iter()).any(|(_, other)| other.attached.as_ref().is_some_and(holds)) {
        return Some(Port::Captor);
    }
    let reach = book.map_or(rules::vehicles::dock::REACH_M, |book| {
        book.0.vehicles.dock.reach_m
    });
    let is_near =
        way_to_port(snapshot, catalog, own).is_some_and(|way| way.length() <= reach * DOCK_HINT);
    is_near.then_some(Port::Near)
}

/// What the ship `own` tows, and how far it is from the ship, in metres.
fn towed<'c>(
    snapshot: &Snapshot,
    catalog: &'c VehicleCatalog,
    own: SimId,
) -> Option<(&'c VehicleDef, f32)> {
    let craft = |id: SimId| {
        let (_, craft) = (snapshot.crafts.iter()).find(|(other, _)| *other == id)?;
        Some((craft.body?, craft.tow))
    };
    let (ship, tow) = craft(own)?;
    let (other, _) = craft(tow?.craft)?;
    let way = Vec3::from_array(other.body.pos.minus(ship.body.pos));
    Some((catalog.vehicle(other.class)?, way.length()))
}

/// Shows what the player is told for some seconds ([`kjk_game::vehicle_says`]).
pub fn messages(
    used: Option<Res<VehicleUse>>,
    (taken, photo): (Busy, Option<Res<PhotoMode>>),
    (mut line, mut moved): (Line<MessageLine>, Moved),
) {
    let hidden = leader_busy(taken) || !photo_mode_off(photo);
    let words = (used.filter(|_| !hidden)).and_then(|used| used.says.words());
    let words = words.map(|words| (Part::Message, words));
    let words = moved.rest(&[Part::Message], words.into_iter().collect());
    line.say(MessageLine, Spot::In(Slot::Message), words);
}

/// The object in space that the pilot of the ship `own` can use now with [`OBJECT_KEY`]. The
/// simulation chooses in the same way (`craft_objects` in `sim`).
fn object_near<'c>(
    snapshot: &Snapshot,
    catalog: &'c VehicleCatalog,
    own: SimId,
) -> Option<(SimId, &'c VehicleDef)> {
    let (_, state) = (snapshot.crafts.iter()).find(|(id, _)| *id == own)?;
    let ship = state.body?;
    let vehicle = catalog.vehicle(ship.class)?;
    let seats = state.seats.as_ref()?;
    let lock = (seats.0.get(vehicle.steering(seats)?)).and_then(|seat| seat.lock);
    (snapshot.crafts.iter())
        .filter_map(|(id, other)| {
            other.object?;
            let body = other.body?;
            let known = catalog.vehicle(body.class)?;
            let record = known.object.as_ref()?;
            let is_there = !known.is_disabled(other.systems.as_ref());
            let has_key = is_there && record.used_by == UsedBy::Key;
            let far = vehicle.can_use(&ship.body, record, &body.body)?;
            has_key.then_some((lock != Some(*id), far, *id, known))
        })
        .min_by(|a, b| a.0.cmp(&b.0).then(a.1.total_cmp(&b.1)))
        .map(|(.., id, known)| (id, known))
}

/// How long after the key for an object the player reads what was in it, in seconds. A mod gives
/// the things to the pilot a moment after the ship used the object.
const FOUND_S: f32 = 1.0;

/// An object that the player's ship uses, and what the pilot had before.
pub struct Search {
    object: SimId,
    name: String,
    /// Whether the object disappears and nobody can be in it, so that it was empty when the pilot
    /// got nothing.
    can_be_empty: bool,
    credits: i32,
    items: Vec<(String, u32)>,
    /// How many messages the host had sent before.
    heard: usize,
    left_s: f32,
}

/// The items that the character `who` carries: the template of each and how many there are.
fn items_of(snapshot: &Snapshot, who: SimId) -> Vec<(String, u32)> {
    let pack = snapshot.goods.pack_of(who.0);
    let items = snapshot.goods.carried(pack);
    let each = items.map(|(_, item)| (item.template.clone(), u32::from(item.stack.max(1))));
    each.collect()
}

/// Tells the pilot what was in the object that the ship used: credits, items, or nothing. What is
/// in an object is up to mods, so this compares what the pilot has with what the pilot had. It
/// says nothing when the host has sent words of its own meanwhile.
pub fn found(
    (presented, swap): (Res<PresentedSnapshot>, Res<SceneSwap>),
    (seat, used, ui): (
        Option<Res<OwnSeat>>,
        Option<ResMut<VehicleUse>>,
        Option<ResMut<Ui>>,
    ),
    time: Res<Time>,
    mut search: Local<Option<Search>>,
) {
    let snapshot = presented.0.current();
    let (Some(seat), Some(mut used)) = (seat, used) else {
        return;
    };
    let Some(who) = snapshot.standing(seat.0).map(|me| me.id) else {
        *search = None;
        return;
    };
    let Some(own) = search.as_mut() else {
        let seated = used.seated.filter(|own| own.steers && used.uses_object());
        *search = seated.and_then(|seated| {
            let (object, vehicle) = object_near(snapshot, swap.level.vehicles(), seated.vehicle)?;
            let record = vehicle.object.as_ref()?;
            Some(Search {
                object,
                name: name_of(vehicle, swap.resolver.as_deref()),
                can_be_empty: record.used_up && vehicle.seats.is_empty(),
                credits: snapshot.goods.credits(seat.0),
                items: items_of(snapshot, who),
                heard: used.says.heard(),
                left_s: FOUND_S,
            })
        });
        return;
    };
    own.left_s -= time.delta_secs();
    if own.left_s > 0.0 {
        return;
    }
    let Some(own) = search.take().filter(|own| own.heard == used.says.heard()) else {
        return;
    };
    let mut things = Vec::new();
    let credits = snapshot.goods.credits(seat.0).saturating_sub(own.credits);
    match credits {
        ..=0 => {}
        1 => things.push("1 credit".to_string()),
        _ => things.push(format!("{credits} credits")),
    }
    if let Some(mut ui) = ui {
        let now = items_of(snapshot, who);
        things.extend(new_items(ui.bypass_change_detection(), &own.items, &now));
    }
    let is_gone = !snapshot.crafts.iter().any(|(id, _)| *id == own.object);
    let name = own.name;
    if !things.is_empty() {
        let things = things.join(", ");
        used.says
            .say(format!("You found this in the {name}: {things}"));
    } else if is_gone && own.can_be_empty {
        used.says.say(format!("The {name} was empty."));
    }
}

/// How many escape pods the ship `own` still has, when it is in space and its hull is weak
/// or it is out of action.
fn pods_needed(snapshot: &Snapshot, catalog: &VehicleCatalog, own: SimId) -> Option<usize> {
    let (_, state) = (snapshot.crafts.iter()).find(|(id, _)| *id == own)?;
    let (body, systems) = (state.body.as_ref()?, state.systems.as_ref()?);
    let vehicle = catalog.vehicle(body.class)?;
    let whole = vehicle.record.hull_points;
    let is_weak = whole > 0 && systems.hull.saturating_mul(WEAK_HULL) < whole;
    let is_in_need = is_weak || vehicle.is_disabled(Some(systems));
    let left = catalog.pods_left(vehicle, systems).count();
    // Somebody can leave a wreck without a pod and drifts in space then.
    let can = left > 0 && is_in_need || vehicle.is_disabled(Some(systems));
    (can && vehicle.is_in_space(body)).then_some(left)
}

/// Says which key docks the ship or lets it leave its port, which one opens the screen for the
/// ship at a port or at a workshop, which one uses an object nearby, and which one is for the
/// escape pods.
pub fn dock(
    (presented, swap, book): (
        Res<PresentedSnapshot>,
        Res<SceneSwap>,
        Option<Res<ActiveRules>>,
    ),
    (used, prompts): (Option<Res<VehicleUse>>, Prompts),
    (taken, photo): (Busy, Option<Res<PhotoMode>>),
    (mut line, mut moved): (Line<DockLine>, Moved),
) {
    let hidden = leader_busy(taken) || !photo_mode_off(photo);
    let words = (used.filter(|_| !hidden))
        .and_then(|used| used.seated)
        .and_then(|seated| {
            let (snapshot, catalog) = (presented.0.current(), swap.level.vehicles());
            let port = (seated.steers)
                .then(|| port_near(snapshot, catalog, seated.vehicle, book.as_deref()))
                .flatten();
            let stands = (book.as_ref()).map(|book| book.0.vehicles.workshop.stands_m_s);
            let stands = stands.unwrap_or(rules::vehicles::workshop::STANDS_M_S);
            let is_there = seated.steers
                && (matches!(port, Some(Port::Docked))
                    || is_at_workshop((snapshot, &swap.level), seated.vehicle, stands));
            let screen = is_there.then(|| {
                let key = key_name(&prompts, SCREEN_KEY, "?");
                format!("{key}: Show the crew and the parts")
            });
            let port = port.map(|port| {
                let key = key_name(&prompts, KeyAction::Holster, "Holster");
                let does = match port {
                    Port::Captive => return "Another ship holds this ship".to_string(),
                    Port::Captor => "Let the other ship go",
                    Port::Docked => "Leave the dock port",
                    Port::Near => "Dock",
                };
                format!("{key}: {does}")
            });
            let pods = pods_needed(snapshot, catalog, seated.vehicle).map(|left| {
                let key = key_name(&prompts, EJECT_KEY, "Security");
                let left = match left {
                    0 => return format!("Hold {key}: Leave the ship and drift in space"),
                    1 => "1 pod is".to_string(),
                    left => format!("{left} pods are"),
                };
                format!("Hold {key}: Leave the ship in an escape pod ({left} left)")
            });
            let object = (seated.steers)
                .then(|| object_near(snapshot, catalog, seated.vehicle))
                .flatten();
            let object = object.map(|(_, object)| {
                let key = key_name(&prompts, OBJECT_KEY, "The key for the other attack");
                let resolver = swap.resolver.as_deref();
                let text = object.object.as_ref().and_then(|own| own.use_text.as_ref());
                let does = text.and_then(|text| text_of(text, resolver));
                let does = does.unwrap_or_else(|| format!("Use {}", name_of(object, resolver)));
                format!("{key}: {does}")
            });
            let tow = (seated.steers)
                .then(|| towed(snapshot, catalog, seated.vehicle))
                .flatten();
            let tow = tow.map(|(other, far_m)| {
                let key = key_name(&prompts, KeyAction::Kick, "Kick");
                let name = name_of(other, swap.resolver.as_deref());
                format!("In tow: {name}, {far_m:.0} m\n{key}: Let it go")
            });
            let lines = [port, screen, tow, object, pods].into_iter().flatten();
            let lines: Vec<String> = lines.collect();
            (!lines.is_empty()).then(|| (Part::Dock, lines.join("\n")))
        });
    let words = moved.rest(&[Part::Dock], words.into_iter().collect());
    line.say(DockLine, Spot::In(Slot::Dock), words);
}

/// The words over a ship.
struct Label {
    /// Where the words end, and where the middle of the ship is, as shares of the
    /// screen.
    at: Vec2,
    middle: Vec2,
    words: String,
    color: Color,
    far: f32,
    is_locked: bool,
}

impl Label {
    /// The box around the words on a screen of the size `screen`.
    fn area(&self, screen: Vec2) -> Rect {
        let letters = self.words.lines().map(|line| line.chars().count()).max();
        let size = Vec2::new(
            letters.unwrap_or(0) as f32,
            self.words.lines().count() as f32,
        );
        let size = size * LETTER;
        let end = self.at * screen;
        Rect::from_corners(
            end - Vec2::new(size.x / 2.0, size.y),
            end + Vec2::X * size.x / 2.0,
        )
    }
}

/// The marks for `labels` without words over other words. The ship that the missiles are
/// locked on comes first, then the nearest one. A ship whose words have no room has only a
/// dot.
fn apart(mut labels: Vec<Label>, screen: Vec2) -> Vec<(Vec2, String, Color, bool)> {
    labels.sort_by(|a, b| (b.is_locked.cmp(&a.is_locked)).then(a.far.total_cmp(&b.far)));
    let mut taken: Vec<Rect> = Vec::new();
    let mut marks = Vec::new();
    for label in labels {
        let area = label.area(screen);
        if taken.iter().any(|other| !other.intersect(area).is_empty()) {
            marks.push((label.middle, NO_ROOM.into(), label.color, false));
        } else {
            taken.push(area);
            marks.push((label.at, label.words, label.color, true));
        }
    }
    marks
}

/// Marks where the guns of the player's seat point, where they have to point to hit the target
/// ([`aim_help`]), and every other vehicle with its name and its distance. The one that is the
/// target or that the missiles are locked on says so. Two names are never over each other
/// (`apart`).
///
/// A ship with sensors marks only what they have found (`session::view_vehicles::Known`).
/// The colour of an enemy shows only when the ship is identified.
#[allow(clippy::too_many_arguments)]
pub fn marks(
    (presented, swap, joined): (Res<PresentedSnapshot>, Res<SceneSwap>, Option<Res<OwnView>>),
    (used, crafts): (Option<Res<VehicleUse>>, Res<DrawnCrafts>),
    (taken, photo, layout): (Busy, Option<Res<PhotoMode>>, Option<Res<HudLayout>>),
    (origin, book): (Option<Res<RenderOrigin>>, Option<Res<ActiveRules>>),
    cameras: Query<(&GlobalTransform, &Camera), SceneCamera>,
    mut shown: Query<(&Mark, &mut Node, &mut Visibility, &Children)>,
    mut texts: Query<(&mut Text, &mut TextColor, &mut TextBackgroundColor)>,
    screens: Query<Entity, With<Screen>>,
    mut commands: Commands,
) {
    let hidden = leader_busy(taken)
        || !photo_mode_off(photo)
        || layout.is_some_and(|layout| layout.lines.place(Part::Marks) == Place::Hidden);
    let seated = (used.filter(|_| !hidden)).and_then(|used| used.seated);
    // The place on the screen, the words, their colour, and whether they are above
    // the place and not around it.
    let mut marks: Vec<(Vec2, String, Color, bool)> = Vec::new();
    if let (Some(seated), Some((place, camera))) = (seated, cameras.iter().next())
        && let Some(own) = crafts.0.get(&seated.vehicle)
    {
        let on_screen = |at: DVec3| {
            let at = to_bevy_exact(at, origin.as_deref());
            let share =
                camera.world_to_viewport(place, at).ok()? / camera.logical_viewport_size()?;
            let is_on = |part: f32| (0.0..=1.0).contains(&part);
            (is_on(share.x) && is_on(share.y)).then_some(share)
        };
        let catalog = swap.level.vehicles();
        let guns = (catalog.vehicle(seated.class))
            .and_then(|vehicle| vehicle.seats.get(usize::from(seated.seat)))
            .is_some_and(|seat| seat.guns().next().is_some());
        let snapshot = presented.0.current();
        let craft = (snapshot.crafts.iter()).find(|(id, _)| *id == seated.vehicle);
        let lock = craft.and_then(|(_, craft)| {
            lock_of((catalog, &rules_of(book.as_deref())), craft, seated.seat)
        });
        let known = known(snapshot, catalog, Some(seated.vehicle), joined.as_deref());
        let craft_state = craft.map(|(_, craft)| craft);
        let nth = usize::from(seated.seat);
        // The player's character, which sits in this seat.
        let who = craft.and_then(|(_, craft)| craft.seats.as_ref()?.0.get(nth)?.occupant);
        let turret = catalog
            .vehicle(seated.class)
            .and_then(|vehicle| vehicle.turret_of(nth))
            .zip(own.aims.get(nth));
        let ahead = match turret {
            Some((turret, aim)) => {
                let (along, _) = turret.turned_to(aim.to_array());
                Vec3::from_array(turret.record.at) + Vec3::from_array(along) * AIM_M
            }
            None => Vec3::X * AIM_M,
        };
        if let Some(share) = on_screen(own.exact + (own.rot * ahead).as_dvec3()).filter(|_| guns) {
            marks.push((share, "+".into(), PLAIN, false));
        }
        let target = craft_state.and_then(|own| target_of(own, seated.seat));
        let help = craft_state.and_then(|own| {
            let all = (snapshot, &**catalog, &*crafts);
            aim_help(all, (&seated, own), &rules_of(book.as_deref()))
        });
        if let Some(share) = help.and_then(on_screen) {
            marks.push((share, AIM_HELP.into(), PLAIN, false));
        }
        let mut labels = Vec::new();
        for (id, state) in &snapshot.crafts {
            let Some(craft) = (crafts.0.get(id))
                .filter(|craft| *id != seated.vehicle && catalog.mount(craft.class).is_none())
            else {
                continue;
            };
            let far = craft.exact.distance(own.exact) as f32;
            let [near, most] = MARKED_M;
            let Some(vehicle) = catalog.vehicle(craft.class) else {
                continue;
            };
            // The words are above the ship, so that they do not hide it.
            let up = game_to_bevy().inverse() * place.up().as_vec3();
            let Some(middle) = on_screen(craft.exact) else {
                continue;
            };
            let above = on_screen(craft.exact + (up * vehicle.reach * LABEL_AT).as_dvec3());
            let share = above.unwrap_or(middle);
            if (near..=most).contains(&far) {
                let Some(level) = known.level(*id, far) else {
                    continue;
                };
                let is_hostile = level != ContactLevel::Detected
                    && is_enemy_craft((snapshot, &swap.level), (*id, state), who);
                let color = if is_hostile { HOSTILE } else { PLAIN };
                let name = name_of(vehicle, swap.resolver.as_deref());
                let whole = vehicle.record.hull_points;
                let locked = lock
                    .filter(|(target, _)| target == id)
                    .map(|(_, done)| done);
                let name = known_as(state, (name, whole), level);
                let mut words = format!("{name}\n{far:.0} m");
                match locked {
                    Some(done) if done >= 1.0 => words += "\nMissile locked",
                    Some(done) => words += &format!("\nMissile lock {:.0}%", done * 100.0),
                    None if target == Some(*id) => words += "\nYour target",
                    None => {}
                }
                let aimed = (craft_state.filter(|_| target == Some(*id)))
                    .and_then(|own| aimed_part((snapshot, catalog), own, (seated.seat, *id)));
                if let Some((vehicle, place)) = aimed {
                    let part = place_name(vehicle, place, swap.resolver.as_deref());
                    words += &match left_of(state, place) {
                        Some(left) if level == ContactLevel::Scanned => {
                            format!("\nAim at: {part}, {left}%")
                        }
                        _ => format!("\nAim at: {part}"),
                    };
                    let at = craft.rot * Vec3::from_array(place.record.at);
                    if let Some(share) = on_screen(craft.exact + at.as_dvec3()) {
                        marks.push((share, "[ ]".into(), color, false));
                    }
                }
                labels.push(Label {
                    at: share,
                    middle,
                    words,
                    color,
                    far,
                    is_locked: target == Some(*id),
                });
            }
        }
        if let Some(size) = camera.logical_viewport_size() {
            marks.extend(apart(labels, size));
        }
    }
    let mut made = 0;
    for (Mark(nth), mut node, mut visibility, children) in &mut shown {
        made = made.max(nth + 1);
        let Some((share, words, color, is_above)) = marks.get(*nth) else {
            visibility.set_if_neq(Visibility::Hidden);
            continue;
        };
        (node.left, node.top) = (percent(share.x * 100.0), percent(share.y * 100.0));
        node.align_items = beside(*is_above);
        visibility.set_if_neq(Visibility::Inherited);
        for child in children {
            if let Ok((mut text, mut colour, mut ground)) = texts.get_mut(*child) {
                if text.0 != *words {
                    text.0.clone_from(words);
                }
                colour.set_if_neq(TextColor(*color));
                ground.set_if_neq(TextBackgroundColor(ground_of(*is_above)));
            }
        }
    }
    let Some(screen) = screens.iter().next() else {
        return;
    };
    for (nth, (share, words, color, is_above)) in marks.into_iter().enumerate().skip(made) {
        // The box has no size, so the text is around the point or ends at it.
        commands
            .spawn((
                Mark(nth),
                ChildOf(screen),
                Node {
                    position_type: PositionType::Absolute,
                    left: percent(share.x * 100.0),
                    top: percent(share.y * 100.0),
                    width: px(0),
                    height: px(0),
                    justify_content: JustifyContent::Center,
                    align_items: beside(is_above),
                    ..default()
                },
            ))
            .with_child((
                Text::new(words),
                TextFont::from_font_size(LABEL_FONT),
                TextLayout::new(Justify::Center, LineBreak::NoWrap),
                TextColor(color),
                TextShadow::default(),
                TextBackgroundColor(ground_of(is_above)),
            ));
    }
}

/// What is behind the words of a mark. A mark around its place, such as where the guns point, has
/// nothing behind it, because it would hide the target.
const fn ground_of(is_above: bool) -> Color {
    if is_above { GROUND } else { Color::NONE }
}

/// Where the words of a mark are: above its place, or around it.
const fn beside(is_above: bool) -> AlignItems {
    if is_above {
        AlignItems::FlexEnd
    } else {
        AlignItems::Center
    }
}

/// The numbers of the running rulebook about parts.
fn rules_of(book: Option<&ActiveRules>) -> PartRules {
    book.map_or_else(PartRules::default, |book| sim::part_rules(&book.0))
}

/// What somebody who can give orders reads about the squad that the own ship leads: how many ships
/// are in it, what they do, and the keys for the orders. `name` tells the name of a craft.
fn wing_line(
    snapshot: &Snapshot,
    own: SimId,
    prompts: &Prompts,
    name: impl Fn(SimId) -> Option<String>,
) -> Option<String> {
    let orders: Vec<Order> = (snapshot.crafts.iter())
        .filter_map(|(_, craft)| craft.pilot)
        .filter(|pilot| pilot.wing.is_some_and(|wing| wing.leader == own))
        .map(|pilot| pilot.order)
        .collect();
    let first = orders.first()?;
    let does = match first {
        Order::Free => "attack the enemies that they find".into(),
        Order::Follow => "follow you".into(),
        Order::Hold(_) => "stay where they are".into(),
        Order::Go(_) => "fly to their goal".into(),
        Order::Attack(target) => match name(*target) {
            Some(name) => format!("attack the {name}"),
            None => "attack your target".into(),
        },
    };
    let keys = WING_KEYS.map(|(key, order)| {
        let order = match order {
            WingOrder::Attack => "Attack my target",
            WingOrder::Free => "Attack",
            WingOrder::Follow => "Follow",
            WingOrder::Hold => "Stay",
        };
        format!("{}: {order}", key_name(prompts, key, "?"))
    });
    let count = match orders.len() {
        1 => "1 ship".into(),
        count => format!("{count} ships"),
    };
    let screen = key_name(prompts, SCREEN_KEY, "?");
    Some(format!(
        "Your squad of {count} will {does}\n{}   {screen}: Orders for one ship",
        keys.join("   ")
    ))
}

/// What somebody who can give orders to the own ship reads: the order that the ship
/// carries out by itself, and the keys. A pilot of a ship without a helmsman's seat reads
/// nothing while the ship has no order. `far` tells how far away a craft is, in metres.
fn helm_line(
    seated: &Seated,
    has_helm: bool,
    prompts: &Prompts,
    (name, far): (
        impl Fn(SimId) -> Option<String>,
        impl Fn(SimId) -> Option<f32>,
    ),
) -> Option<String> {
    if !seated.commands {
        return None;
    }
    let keys = |[first, second]: [&str; 2]| {
        let [end, side] = HELM_KEYS.map(|key| key_name(prompts, key, "?"));
        format!("{end}: {first}   {side}: {second}")
    };
    let Some(helm) = seated.helm else {
        let words = ["Keep this course", "Keep a side to the target"];
        return has_helm.then(|| keys(words));
    };
    let does = match helm.course {
        Course::Heading(_) => {
            let percent = u16::from(helm.speed) * 100 / 255;
            format!("keeps its course at {percent}% of its top speed")
        }
        Course::Keep { to, side, .. } => {
            let side = match side {
                HelmSide::Front => "bow",
                HelmSide::Left => "left side",
                HelmSide::Right => "right side",
                HelmSide::Rear => "stern",
            };
            let name = name(to).unwrap_or_else(|| "target".into());
            let far = far(to).map_or(String::new(), |far| format!(", {far:.0} m away"));
            format!("keeps its {side} to the {name}{far}")
        }
    };
    let words = keys(["End this order", "Show the next side"]);
    Some(format!("The ship {does}\n{words}"))
}

/// What the pilot reads about the orders for a journey: the one that is chosen, and the keys.
/// `name` gives the name of a place.
fn trip_line(
    used: &VehicleUse,
    prompts: &Prompts,
    name: impl Fn(InternId) -> String,
) -> Option<String> {
    if used.trips == 0 {
        return None;
    }
    let [back, on, go] = TRIP_KEYS.map(|key| key_name(prompts, key, "?"));
    let does = match used.trip {
        None => return Some(format!("{back} and {on}: Choose where the ship flies to")),
        Some(TravelOrder::Stop) => "Stop the flight".to_string(),
        Some(TravelOrder::Go(Goal::Launch)) => "Take off".to_string(),
        Some(TravelOrder::Go(Goal::Land(site))) => format!("Land at {}", name(site)),
        Some(TravelOrder::Go(Goal::Jump(to))) => format!("Jump to {}", name(to)),
        Some(TravelOrder::Go(Goal::Cruise(Some(to)))) => format!("Fly fast to {}", name(to)),
        Some(TravelOrder::Go(Goal::Cruise(None))) => "Fly fast straight ahead".to_string(),
    };
    let order = format!("{go}: {does}");
    // A ship on the ground can only take off, and one that prepares can only stop.
    Some(match used.trips {
        1 => order,
        _ => format!("{order}   {back} and {on}: Choose another"),
    })
}

/// What somebody in a ship reads that travels through the galaxy. `name` gives the name of
/// a place.
fn travel_line(travel: &Travel, now_ms: u64, name: impl Fn(InternId) -> String) -> String {
    let to = travel.target().map(name);
    match (travel, to) {
        (
            Travel::Charging {
                goal,
                since_ms,
                until_ms,
            },
            to,
        ) => {
            let whole = until_ms.saturating_sub(*since_ms).max(1);
            let percent = (now_ms.saturating_sub(*since_ms) * 100 / whole).min(100);
            let word = if matches!(goal, Goal::Land(_)) {
                "at"
            } else {
                "to"
            };
            let to = to.map_or(String::new(), |to| format!(" {word} {to}"));
            match goal {
                Goal::Cruise(_) => format!("Preparing a fast flight{to}, {percent}%"),
                Goal::Jump(_) => format!("Charging the hyperdrive for the jump{to}, {percent}%"),
                Goal::Land(_) => format!("Preparing to land{to}, {percent}%"),
                Goal::Launch => format!("Preparing to take off, {percent}%"),
            }
        }
        (Travel::Cruise(cruise), to) => {
            let speed = DVec3::from_array(cruise.vel_mm_s.map(|part| part as f64)).length();
            let km_s = speed / 1_000_000.0;
            let speed = match km_s < 100.0 {
                true => format!("{km_s:.1} km/s"),
                false => format!("{km_s:.0} km/s"),
            };
            match to {
                Some(to) => format!("Flying to {to} at {speed}"),
                None => format!("Flying through the star system at {speed}"),
            }
        }
        (Travel::Jump(jump), to) => {
            let to = to.unwrap_or_else(String::new);
            match jump.until_ms.saturating_sub(now_ms).div_ceil(1_000) {
                0 => format!("Waiting for a free place at {to}"),
                left => format!("Jumping to {to}, {left} s left"),
            }
        }
        (Travel::Descent(descent), site) => {
            let site = site.unwrap_or_else(String::new);
            match (descent.is_up, descent.waits(now_ms)) {
                (true, _) => format!("Taking off from {site}"),
                (false, false) => format!("Flying down to {site}"),
                (false, true) => format!("Waiting for a landing place at {site}"),
            }
        }
        (Travel::Moored(_), site) => {
            format!("Docked at {}", site.unwrap_or_else(String::new))
        }
    }
}

/// Whether the player's seat has a launcher that cannot lock its missiles, because an enemy jams
/// them.
fn is_blinded(
    (snapshot, level): (&Snapshot, &Level),
    craft: &CraftState,
    seated: &Seated,
    rules: &PartRules,
) -> bool {
    let catalog = level.vehicles();
    let nth = usize::from(seated.seat);
    let seat = craft.seats.as_ref().and_then(|seats| seats.0.get(nth));
    let has_launcher = || {
        let vehicle = catalog.vehicle(seated.class)?;
        let systems = craft.systems.as_ref()?;
        let supply = catalog.supply(systems, rules);
        catalog.launcher(vehicle, (systems, &supply), (nth, seat?.aim))
    };
    has_launcher().is_some()
        && is_jammed(
            (snapshot, level),
            seated.vehicle,
            seat.and_then(|seat| seat.occupant),
        )
}

/// Shows the speed of the vehicle to the character who steers it, how much of the
/// hull is left once it was hit, its parts, and the missiles that follow it. The
/// rider of a creature reads how much of its stamina is left. Somebody else in the
/// vehicle reads about the parts when the seat has something to do with them. The layout
/// `ui/vehicle_hud.toml` of a mod can stand in the place of these lines.
#[allow(clippy::too_many_arguments)]
pub fn speed(
    (used, crafts): (Option<Res<VehicleUse>>, Res<DrawnCrafts>),
    (presented, swap): (Res<PresentedSnapshot>, Res<SceneSwap>),
    (taken, photo): (Busy, Option<Res<PhotoMode>>),
    (prompts, book): (Prompts, Option<Res<ActiveRules>>),
    (mut line, mut moved): (Line<SpeedLine>, Moved),
) {
    // A mod can have a layout of its own for these lines.
    let replaced = (taken.0.as_ref()).is_some_and(|ui| ui.replaces_vehicle_hud());
    let hidden = leader_busy(taken) || !photo_mode_off(photo);
    let used = used.filter(|_| !hidden && !replaced);
    let words = (used.as_ref())
        .and_then(|used| Some((used, used.seated?)))
        .and_then(|(used, seated)| {
            let catalog = swap.level.vehicles();
            let vehicle = catalog.vehicle(seated.class)?;
            let seat = vehicle.seats.get(usize::from(seated.seat))?;
            let reads = ["power", "systems", "helm", "repair"];
            if !seated.steers && !reads.iter().any(|own| seat.controls(own)) {
                return None;
            }
            let (own, crafts_at) = (seated.vehicle, &crafts.0);
            let speed = crafts_at.get(&own)?.vel.length();
            let own_speed = match seated.on_ground() {
                true => format!("{:.0} km/h", speed * KM_H),
                false => format!("{speed:.0} m/s"),
            };
            let place_name = |place| {
                let universe = swap.level.universe();
                let site = universe.site(place);
                let shown = (site.and_then(|site| universe.site_name(site)))
                    .or_else(|| universe.shown_name(place));
                let shown = shown.and_then(|name| text_of(name, swap.resolver.as_deref()));
                let own = || match site {
                    Some(site) => Some(site.name.clone()),
                    None => universe.place(place).map(|place| place.name.clone()),
                };
                shown.or_else(own).unwrap_or_else(String::new)
            };
            let travels = (seated.travel)
                .map(|travel| travel_line(&travel, presented.0.current().time_ms, place_name));
            // A ship on its way rests in its cell, so its own speed says nothing.
            let mut lines = vec![(Part::Speed, own_speed)];
            if let Some(line) = travels {
                if seated.travel.is_some_and(|travel| travel.is_on_way()) {
                    lines.clear();
                }
                lines.push((Part::Journey, line));
            }
            if let Some(line) = trip_line(used, &prompts, place_name) {
                lines.push((Part::Trip, line));
            }
            let whole = vehicle.record.hull_points;
            let crafts = &presented.0.current().crafts;
            let craft = crafts.iter().find(|(id, _)| *id == seated.vehicle);
            let systems = craft.and_then(|(_, craft)| craft.systems.as_ref());
            let rules = rules_of(book.as_deref());
            if let Some((whole, left)) =
                systems.map(|now| shields_of(catalog, vehicle, now, &rules))
                && left.iter().flatten().any(|left| *left < whole)
            {
                let sides: Vec<String> = (left.iter().zip(SIDES))
                    .filter_map(|(left, side)| {
                        let percent = in_percent(*left.as_ref()?, whole);
                        Some(format!("{side} {percent}%"))
                    })
                    .collect();
                lines.push((Part::Shields, format!("Shields {}", sides.join(", "))));
            }
            let left = systems.map(|now| now.hull);
            if let Some(left) = left.filter(|left| *left < whole) {
                lines.push((Part::Hull, format!("Hull {left} of {whole}")));
            }
            if let Some(systems) = systems {
                let resolver = swap.resolver.as_deref();
                let own = (catalog.as_ref(), vehicle);
                lines.extend(hud_parts::lines(own, systems, &rules, &prompts, resolver));
            }
            let snapshot = presented.0.current();
            let name = |id| {
                let (_, craft) = snapshot.crafts.iter().find(|(own, _)| *own == id)?;
                let vehicle = catalog.vehicle(craft.body.as_ref()?.class)?;
                Some(name_of(vehicle, swap.resolver.as_deref()))
            };
            let wing = (seated.commands)
                .then(|| wing_line(snapshot, seated.vehicle, &prompts, name))
                .flatten();
            lines.extend(wing.map(|line| (Part::Squad, line)));
            let far =
                |id| Some((crafts_at.get(&id)?.exact).distance(crafts_at.get(&own)?.exact) as f32);
            let has_helm = vehicle.seats.iter().any(|seat| seat.controls("helm"));
            let helm = helm_line(&seated, has_helm, &prompts, (name, far));
            lines.extend(helm.map(|line| (Part::Helm, line)));
            let missiles = match *followers(snapshot, seated.vehicle) {
                [] => None,
                [far] => Some(format!("A missile follows you, {far:.0} m away")),
                [far, ..] => Some(format!("Missiles follow you, the nearest {far:.0} m away")),
            };
            lines.extend(missiles.map(|line| (Part::Missiles, line)));
            let state = craft.map(|(_, craft)| craft);
            if state
                .is_some_and(|craft| is_blinded((snapshot, &swap.level), craft, &seated, &rules))
            {
                let words = "An enemy jams your missile locks";
                lines.push((Part::Jammed, words.to_string()));
            }
            let body = craft.and_then(|(_, craft)| craft.body.as_ref());
            if let Some(left) = body.and_then(|body| stamina_of(catalog, body)) {
                lines.push((Part::Stamina, format!("Stamina {:.0}%", left * 100.0)));
            }
            Some(lines)
        });
    // The other lines and the marks have systems of their own.
    let others = [Part::Dock, Part::Message, Part::Seat, Part::Marks];
    let own: Vec<Part> = (Part::ALL.into_iter())
        .filter(|part| !others.contains(part))
        .collect();
    let words = moved.rest(&own, words.unwrap_or_else(Vec::new));
    line.say(SpeedLine, Spot::In(Slot::Speed), words);
}

/// Writes the values of the player's vehicle for layouts and mods.
pub fn values(
    (presented, swap): (Res<PresentedSnapshot>, Res<SceneSwap>),
    (used, crafts): (Option<Res<VehicleUse>>, Res<DrawnCrafts>),
    book: Option<Res<ActiveRules>>,
    ui: Option<ResMut<Ui>>,
) {
    let Some(mut ui) = ui else { return };
    let bus = &mut ui.bypass_change_detection().vm.bus;
    let snapshot = presented.0.current();
    let found = used.and_then(|used| used.seated).and_then(|seated| {
        let vehicle = swap.level.vehicles().vehicle(seated.class)?;
        let craft = (snapshot.crafts.iter()).find(|(id, _)| *id == seated.vehicle)?;
        Some((seated, vehicle, &craft.1))
    });
    let Some((seated, vehicle, craft)) = found else {
        bus.populate_vehicle(None);
        return;
    };
    let control = (craft.body.as_ref()).map_or_else(Default::default, |body| body.control);
    let pressed = |button: u16| control.buttons & button != 0;
    let drawn = crafts.0.get(&seated.vehicle);
    let whole = vehicle.record.hull_points;
    let catalog = swap.level.vehicles();
    let rules = rules_of(book.as_deref());
    let shields = (craft.systems.as_ref()).map(|now| shields_of(catalog, vehicle, now, &rules));
    let (shield_points, shields) = shields.unwrap_or_else(Default::default);
    let lock = lock_of((catalog, &rules), craft, seated.seat);
    let parts = (craft.systems.as_ref())
        .map(|systems| hud_parts::values(catalog, systems, &rules))
        .unwrap_or_else(Default::default);
    let resolver = swap.resolver.as_deref();
    let every_part = (craft.systems.as_ref())
        .map(|systems| hud_parts::list(catalog, systems, &rules, resolver))
        .unwrap_or_else(Vec::new);
    let aims_at = target_of(craft, seated.seat);
    let target = aims_at.and_then(|target| {
        let (_, craft) = (snapshot.crafts.iter()).find(|(id, _)| *id == target)?;
        let vehicle = catalog.vehicle(craft.body.as_ref()?.class)?;
        Some(name_of(vehicle, swap.resolver.as_deref()))
    });
    let target_part = aims_at.and_then(|target| {
        let own = (seated.seat, target);
        let (vehicle, place) = aimed_part((snapshot, catalog), craft, own)?;
        Some(place_name(vehicle, place, resolver))
    });
    let target_m = aims_at.and_then(|target| {
        Some((crafts.0.get(&target)?.exact).distance(crafts.0.get(&seated.vehicle)?.exact) as f32)
    });
    let followers = followers(snapshot, seated.vehicle);
    bus.populate_vehicle(Some(&VehicleValues {
        name: &name_of(vehicle, swap.resolver.as_deref()),
        seat: (vehicle.seats.get(usize::from(seated.seat))).map_or("", |seat| &seat.name),
        steering: seated.steers,
        speed_m_s: drawn.map_or(0.0, |craft| craft.vel.length()),
        top_speed_m_s: seated.top_speed,
        throttle: f32::from(control.translate[0]) / f32::from(i8::MAX),
        boost: pressed(vehicle_buttons::BOOST),
        brake: pressed(vehicle_buttons::BRAKE),
        assist: !pressed(vehicle_buttons::ASSIST_OFF),
        hull: (craft.systems.as_ref().filter(|_| whole > 0)).map(|systems| (systems.hull, whole)),
        shields,
        shield_points,
        stamina: (craft.body.as_ref()).and_then(|body| stamina_of(catalog, body)),
        lock: lock.map(|(_, done)| done),
        target: target.as_deref(),
        target_m,
        target_part: target_part.as_deref(),
        jammed: is_blinded((snapshot, &swap.level), craft, &seated, &rules),
        missiles: followers.len(),
        missile_m: followers.first().copied(),
        power: parts.pips,
        heat: parts.heat,
        special_ready: parts.ready[0],
        countermeasures_ready: parts.ready[1],
        parts: &every_part,
    }));
}

/// Everything of this file on the screen.
type Shown = Or<(
    With<EnterLine>,
    With<SpeedLine>,
    With<DockLine>,
    With<MessageLine>,
    With<MovedLine>,
    With<Mark>,
)>;

/// Takes the [`Screen`] and its camera away when the game goes back to the main
/// menu. The menu looks for a 2D camera, and it must not find this one.
pub fn uninstall(world: &mut World) {
    let all: Vec<Entity> = world
        .query_filtered::<Entity, Or<(With<Screen>, With<ScreenCamera>)>>()
        .iter(world)
        .collect();
    for entity in all {
        world.despawn(entity);
    }
}

/// Hides all of it when no game runs.
pub fn clear(mut lines: Query<&mut Visibility, Shown>) {
    for mut shown in &mut lines {
        shown.set_if_neq(Visibility::Hidden);
    }
}

/// The probe group `keys of vehicles nearby`.
#[cfg(feature = "probes")]
#[path = "hud_probes.rs"]
pub mod probes;
