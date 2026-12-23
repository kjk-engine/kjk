//! What the screen says about vehicles: the key that enters a free seat nearby,
//! the speed and the hull for the character who steers, where the guns point,
//! where the other ships are, the key that docks, and the values that layouts and
//! mods read (`core.vehicle.*`).

use bevy::camera::RenderTarget;
use bevy::camera::visibility::RenderLayers;
use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use kjk_game::hud_api::{
    Actions, Busy, DrawnCrafts, KeyAction, Outgoing, OverlayCamera, OwnSeat, PhotoMode,
    PresentedSnapshot, Prompts, SceneSwap, Targeted, Ui, VehicleUse, leader_busy, photo_mode_off,
};
use kjk_game::lifecycle_view::SceneCamera;
use kjk_game::scene::{RenderOrigin, to_bevy_world};
use sim::action::Action;
use sim::combat::sheet::factions;
use sim::craft::{Contact, RigidState, vehicle_buttons};
use sim::{SimId, Snapshot};
use ui::bus::VehicleValues;
use vehicle_api::{DockPort, ShownText, VehicleCatalog, VehicleDef};
use vfs::resolver::Resolver;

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

/// The line that says that the ship can dock or leave its port.
#[derive(Component)]
pub struct DockLine;

/// A mark over the picture: where the guns point, or another vehicle.
#[derive(Component)]
pub struct Mark(usize);

/// Kilometres in an hour for each metre in a second.
const KM_H: f32 = 3.6;

/// The pilot reads that the ship can dock when its port is this many times as far
/// from another port as the port can catch it.
const DOCK_HINT: f64 = 4.0;

/// How far ahead the mark of the guns is, in metres. A gun without any target is
/// aimed at this distance.
const AIM_M: f32 = 500.0;

/// The nearest and the farthest vehicle with a mark, in metres.
const MARKED_M: [f32; 2] = [40.0, 10_000.0];

const PLAIN: Color = Color::srgb(0.85, 0.93, 1.0);
const HOSTILE: Color = Color::srgb(1.0, 0.42, 0.34);

/// Makes the [`Screen`] and its camera, which draws into the same picture as the
/// camera of the scene. The camera rests while there is nothing to show.
pub fn screen(
    scene: Query<Option<&RenderTarget>, SceneCamera>,
    mut cameras: Query<(Entity, &mut Camera), With<ScreenCamera>>,
    screens: Query<(Entity, &UiTargetCamera), With<Screen>>,
    shown: Query<&Visibility, Shown>,
    mut commands: Commands,
) {
    let shows = shown.iter().any(|shown| *shown != Visibility::Hidden);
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
                clear_color: ClearColorConfig::None,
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
            commands.spawn((
                Screen,
                UiTargetCamera(camera),
                Node {
                    position_type: PositionType::Absolute,
                    width: percent(100),
                    height: percent(100),
                    ..default()
                },
            ));
        }
    }
}

/// The line of the kind `T`.
#[derive(SystemParam)]
pub struct Line<'w, 's, T: Component> {
    texts: Query<'w, 's, (&'static mut Text, &'static mut Visibility), With<T>>,
    screens: Query<'w, 's, Entity, With<Screen>>,
    commands: Commands<'w, 's>,
}

impl<T: Component> Line<'_, '_, T> {
    /// Shows `words` on the line, or hides it. A new line gets `mark` and is
    /// `bottom` over the lower edge.
    fn say(&mut self, mark: T, bottom: Val, words: Option<String>) {
        if let Some((mut text, mut shown)) = self.texts.iter_mut().next() {
            let wanted = if words.is_some() {
                Visibility::Inherited
            } else {
                Visibility::Hidden
            };
            shown.set_if_neq(wanted);
            if let Some(words) = words.filter(|words| *words != text.0) {
                text.0 = words;
            }
            return;
        }
        let (Some(words), Some(screen)) = (words, self.screens.iter().next()) else {
            return;
        };
        let place = Node {
            position_type: PositionType::Absolute,
            left: percent(0),
            right: percent(0),
            bottom,
            justify_content: JustifyContent::Center,
            ..default()
        };
        self.commands.spawn((place, ChildOf(screen))).with_child((
            mark,
            Text::new(words),
            TextFont::from_font_size(20.0),
            TextColor(PLAIN),
            TextShadow::default(),
            Visibility::Inherited,
        ));
    }
}

/// The name of `vehicle` that the player reads.
fn name_of(vehicle: &VehicleDef, resolver: Option<&Resolver>) -> String {
    let line = |number: u32| -> Option<String> {
        let talk = resolver?.talk.get()?;
        let text = talk.text(number)?;
        Some(text.iter().copied().map(char::from).collect::<String>())
    };
    let own = match &vehicle.record.name {
        ShownText::Text(text) => Some(text.clone()),
        ShownText::Line(number) => line(*number),
    };
    own.filter(|name| !name.is_empty())
        .unwrap_or_else(|| vehicle.name.clone())
}

/// The first free seat that the character `who` reaches, of the vehicle that is
/// the nearest.
fn free_seat<'c>(
    snapshot: &Snapshot,
    catalog: &'c VehicleCatalog,
    who: SimId,
) -> Option<(SimId, u8, &'c VehicleDef)> {
    let from = snapshot.get(who)?.player?.origin;
    let from = from.map(|units| units * collision::UNIT);
    let reach = rules::vehicles::seats::REACH_M;
    let mut nearest: Option<(f32, SimId, u8, &VehicleDef)> = None;
    for (id, state) in &snapshot.crafts {
        let (Some(craft), Some(seats)) = (&state.body, &state.seats) else {
            continue;
        };
        if seats.of(who).is_some() {
            return None;
        }
        let Some(vehicle) = catalog.vehicle(craft.class) else {
            continue;
        };
        let free = (vehicle.seats.iter().zip(&seats.0))
            .enumerate()
            .find(|(nth, (seat, taken))| {
                taken.occupant.is_none()
                    && !seat.is_shut()
                    && vehicle.in_reach(*nth, &craft.body, from, reach)
            });
        let Some((seat, _)) = free else { continue };
        let middle = Vec3::from_array(craft.body.pos.metres_f32());
        let away = middle.distance_squared(Vec3::from_array(from));
        if nearest.is_none_or(|(least, ..)| away < least) {
            nearest = Some((away, *id, seat as u8, vehicle));
        }
    }
    nearest.map(|(_, id, seat, vehicle)| (id, seat, vehicle))
}

/// The name of the button that `action` is on.
fn key_name(prompts: &Prompts, action: KeyAction, other: &str) -> String {
    (prompts.bound_label(action))
        .map(|label| label.words.into_iter().map(char::from).collect())
        .filter(|key: &String| !key.is_empty())
        .unwrap_or_else(|| other.to_string())
}

/// Says that a vehicle can be entered, and enters it when the use key is
/// pressed. Whatever the crosshair is on goes first.
#[allow(clippy::too_many_arguments)]
pub fn enter(
    (presented, seat, swap): (Res<PresentedSnapshot>, Option<Res<OwnSeat>>, Res<SceneSwap>),
    (targeted, prompts, actions): (Option<Res<Targeted>>, Prompts, Option<Res<Actions>>),
    (taken, photo): (Busy, Option<Res<PhotoMode>>),
    mut outgoing: Option<ResMut<Outgoing>>,
    mut line: Line<EnterLine>,
) {
    let snapshot = presented.0.current();
    let busy = leader_busy(taken)
        || !photo_mode_off(photo)
        || targeted.is_some_and(|targeted| targeted.object.is_some());
    let found = (seat.filter(|_| !busy && !snapshot.crafts.is_empty()))
        .and_then(|seat| snapshot.standing(seat.0))
        .and_then(|me| free_seat(snapshot, swap.level.vehicles(), me.id));
    if let (Some((vehicle, seat, _)), Some(outgoing)) = (&found, &mut outgoing)
        && actions.is_some_and(|actions| actions.pressed(KeyAction::Use))
    {
        outgoing.0.push(Action::EnterSeat {
            vehicle: *vehicle,
            seat: *seat,
        });
    }
    let words = found.map(|(.., vehicle)| {
        let name = name_of(vehicle, swap.resolver.as_deref());
        let key = key_name(&prompts, KeyAction::Use, "Use");
        format!("{key}: Enter the {name}")
    });
    line.say(EnterLine, percent(24), words);
}

/// Whether the port of the steered ship holds it now (`Some(true)`) or could soon
/// catch it (`Some(false)`).
fn port_near(snapshot: &Snapshot, catalog: &VehicleCatalog, own: SimId) -> Option<bool> {
    let (_, state) = (snapshot.crafts.iter()).find(|(id, _)| *id == own)?;
    let ship = state.body?;
    if matches!(ship.contact, Contact::Docked(..)) {
        return Some(true);
    }
    let vehicle = catalog.vehicle(ship.class)?;
    let most = f64::from(rules::vehicles::dock::REACH_M) * DOCK_HINT;
    let place = |body: &RigidState, port: &DockPort| body.point(port.at.pos.metres_f32());
    let is_near = vehicle.docks().any(|mine| {
        let here = place(&ship.body, &mine);
        let others = (snapshot.crafts.iter()).filter(|(id, _)| *id != own);
        others.filter_map(|(_, other)| other.body).any(|other| {
            let ports = catalog.vehicle(other.class).into_iter();
            let mut ports = ports.flat_map(VehicleDef::docks);
            ports.any(|theirs| {
                let there = place(&other.body, &theirs);
                let far: f64 = (0..3).map(|axis| (there[axis] - here[axis]).powi(2)).sum();
                mine.size <= theirs.size && far <= most * most
            })
        })
    });
    is_near.then_some(false)
}

/// Says which key docks the ship or lets it leave its port.
pub fn dock(
    (presented, swap): (Res<PresentedSnapshot>, Res<SceneSwap>),
    (used, prompts): (Option<Res<VehicleUse>>, Prompts),
    (taken, photo): (Busy, Option<Res<PhotoMode>>),
    mut line: Line<DockLine>,
) {
    let hidden = leader_busy(taken) || !photo_mode_off(photo);
    let words = (used.filter(|_| !hidden))
        .and_then(|used| used.seated)
        .filter(|seated| seated.steers)
        .and_then(|seated| {
            let (snapshot, catalog) = (presented.0.current(), swap.level.vehicles());
            port_near(snapshot, catalog, seated.vehicle)
        })
        .map(|is_held| {
            let key = key_name(&prompts, KeyAction::Holster, "Holster");
            let does = if is_held {
                "Leave the dock port"
            } else {
                "Dock"
            };
            format!("{key}: {does}")
        });
    line.say(DockLine, percent(24), words);
}

/// Marks where the guns of the player's seat point, and every other vehicle with
/// its name and its distance.
#[allow(clippy::too_many_arguments)]
pub fn marks(
    (presented, swap): (Res<PresentedSnapshot>, Res<SceneSwap>),
    (used, crafts): (Option<Res<VehicleUse>>, Res<DrawnCrafts>),
    (taken, photo): (Busy, Option<Res<PhotoMode>>),
    origin: Option<Res<RenderOrigin>>,
    cameras: Query<(&GlobalTransform, &Camera), SceneCamera>,
    mut shown: Query<(&Mark, &mut Node, &mut Visibility, &Children)>,
    mut texts: Query<(&mut Text, &mut TextColor)>,
    screens: Query<Entity, With<Screen>>,
    mut commands: Commands,
) {
    let hidden = leader_busy(taken) || !photo_mode_off(photo);
    let seated = (used.filter(|_| !hidden)).and_then(|used| used.seated);
    let mut marks: Vec<(Vec2, String, Color)> = Vec::new();
    if let (Some(seated), Some((place, camera))) = (seated, cameras.iter().next())
        && let Some(own) = crafts.0.get(&seated.vehicle)
    {
        let on_screen = |at: Vec3| {
            let at = to_bevy_world(at, origin.as_deref());
            let share =
                camera.world_to_viewport(place, at).ok()? / camera.logical_viewport_size()?;
            let is_on = |part: f32| (0.0..=1.0).contains(&part);
            (is_on(share.x) && is_on(share.y)).then_some(share)
        };
        let catalog = swap.level.vehicles();
        let guns = (catalog.vehicle(seated.class))
            .and_then(|vehicle| vehicle.seats.get(usize::from(seated.seat)))
            .is_some_and(|seat| seat.guns().next().is_some());
        let ahead = own.at + own.rot * (Vec3::X * AIM_M);
        if let Some(share) = on_screen(ahead).filter(|_| guns) {
            marks.push((share, "+".into(), PLAIN));
        }
        for (id, state) in &presented.0.current().crafts {
            let Some(craft) = crafts.0.get(id).filter(|_| *id != seated.vehicle) else {
                continue;
            };
            let far = craft.at.distance(own.at);
            let [near, most] = MARKED_M;
            let (Some(vehicle), Some(share)) = (catalog.vehicle(craft.class), on_screen(craft.at))
            else {
                continue;
            };
            if (near..=most).contains(&far) {
                let is_hostile = (state.pilot).is_some_and(|pilot| {
                    [factions::HOSTILE_1, factions::HOSTILE_2].contains(&pilot.faction)
                });
                let color = if is_hostile { HOSTILE } else { PLAIN };
                let name = name_of(vehicle, swap.resolver.as_deref());
                marks.push((share, format!("{name}\n{far:.0} m"), color));
            }
        }
    }
    let mut made = 0;
    for (Mark(nth), mut node, mut visibility, children) in &mut shown {
        made = made.max(nth + 1);
        let Some((share, words, color)) = marks.get(*nth) else {
            visibility.set_if_neq(Visibility::Hidden);
            continue;
        };
        (node.left, node.top) = (percent(share.x * 100.0), percent(share.y * 100.0));
        visibility.set_if_neq(Visibility::Inherited);
        for child in children {
            if let Ok((mut text, mut colour)) = texts.get_mut(*child) {
                if text.0 != *words {
                    text.0.clone_from(words);
                }
                colour.set_if_neq(TextColor(*color));
            }
        }
    }
    let Some(screen) = screens.iter().next() else {
        return;
    };
    for (nth, (share, words, color)) in marks.into_iter().enumerate().skip(made) {
        // The box has no size, so the text is around the point.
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
                    align_items: AlignItems::Center,
                    ..default()
                },
            ))
            .with_child((
                Text::new(words),
                TextFont::from_font_size(16.0),
                TextLayout::new(Justify::Center, LineBreak::NoWrap),
                TextColor(color),
                TextShadow::default(),
            ));
    }
}

/// Shows the speed of the vehicle to the character who steers it, and how much of
/// the hull is left once it was hit.
pub fn speed(
    (used, crafts): (Option<Res<VehicleUse>>, Res<DrawnCrafts>),
    (presented, swap): (Res<PresentedSnapshot>, Res<SceneSwap>),
    (taken, photo): (Busy, Option<Res<PhotoMode>>),
    mut line: Line<SpeedLine>,
) {
    let hidden = leader_busy(taken) || !photo_mode_off(photo);
    let words = (used.filter(|_| !hidden))
        .and_then(|used| used.seated)
        .filter(|seated| seated.steers)
        .and_then(|seated| {
            let speed = crafts.0.get(&seated.vehicle)?.vel.length();
            let mut words = if seated.on_ground() {
                format!("{:.0} km/h", speed * KM_H)
            } else {
                format!("{speed:.0} m/s")
            };
            let whole = swap
                .level
                .vehicles()
                .vehicle(seated.class)?
                .record
                .hull_points;
            let crafts = &presented.0.current().crafts;
            let craft = crafts.iter().find(|(id, _)| *id == seated.vehicle);
            let left = (craft.and_then(|(_, craft)| craft.systems.as_ref())).map(|now| now.hull);
            if let Some(left) = left.filter(|left| *left < whole) {
                words += &format!("\nHull {left} of {whole}");
            }
            Some(words)
        });
    line.say(SpeedLine, percent(6), words);
}

/// Writes the values of the player's vehicle for layouts and mods.
pub fn values(
    (presented, swap): (Res<PresentedSnapshot>, Res<SceneSwap>),
    (used, crafts): (Option<Res<VehicleUse>>, Res<DrawnCrafts>),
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
    }));
}

/// Everything of this file on the screen.
type Shown = Or<(With<EnterLine>, With<SpeedLine>, With<DockLine>, With<Mark>)>;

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
