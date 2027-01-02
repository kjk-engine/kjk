//! A listener put into the level, and how each sound object comes to them:
//! how loud its distance leaves it, how much of it a wall hides, and the way it
//! takes round that wall, by the game's own rules (`kjk_game::sound::walls`
//! and `round`). The floor can show how far one sound carries. The game's mixer can hear in
//! their place (`HeldListener`), and then every sound object plays as it does
//! in play. The listener is part of the view, not of the level: they are not
//! saved and have no undo.

use std::sync::Arc;

use bevy::prelude::*;
use bevy_egui::egui;
use collision::{BoxWorld, CollisionWorld};
use kjk_game::ambience::ObjectSounds;
use kjk_game::scene::{FlyCamera, game_to_bevy};
use kjk_game::scene_camera::Eye;
use kjk_game::sound::round::Rounds;
use kjk_game::sound::walls::{self, EAR_M, Heard};
use kjk_game::sound::{
    Added, Channel, Cues, Falloff, Forget, Headphones, HeldListener, HushAll, Loops, MixClock,
    Stands, Way,
};
use studio_core::{Kind, Target};

use crate::state::EditorState;
use crate::theme;

/// How long the arrow of the way they face is (metres).
const ARROW_M: f32 = 1.2;
/// The straight pieces a ring is drawn in.
const RING_PIECES: usize = 64;

/// The listener, and what they hear.
#[derive(Default)]
pub(crate) struct Hearing {
    /// Where the listener's ear is (metres), when there is a listener.
    pub(crate) ear: Option<[f32; 3]>,
    /// The way they face (degrees, as an object's facing), which is the way
    /// the view looks unless it is held.
    facing: f32,
    facing_held: bool,
    /// Every sound object is played as they hear it.
    pub(crate) here: bool,
    /// Sounds are placed for headphones.
    headphones: bool,
    /// The doors are taken as open, and not as the level starts.
    pub(crate) doors_open: bool,
    /// The line to every sound in range is drawn, not the selected one's
    /// alone.
    pub(crate) all: bool,
    /// The area's sound objects, as read at a count of the editor's changes,
    /// and what each of them plays.
    sounds: Option<(u64, Vec<SoundAt>)>,
    emitters: Arc<Vec<asset_odyssey::sound::Emitter>>,
    /// What plays them (`here`), and the count of changes its files were read
    /// at.
    playing: Option<(Option<u64>, ObjectSounds)>,
    /// What the mixer's listener was last set for.
    stands_for: Option<StandsFor>,
    /// What each of them within earshot sounds like, by its place in the
    /// area's list, and what that was worked out for.
    heard: Vec<(usize, Heard)>,
    heard_for: Option<HeardFor>,
    /// Where each of the area's sound objects is open (`walls::open_side`), in
    /// the order of `sounds`, and the walls and changes that is for.
    sides: Option<(SidesFor, Vec<[f32; 3]>)>,
    /// How many squares of the floor each step of the last map has (`carries`).
    pub(crate) carried: [usize; CARRY_STEPS.len()],
}

type HeardFor = ([f32; 3], bool, u64, Option<u64>);

/// Whether the doors are open, the count of changes the walls were built at, and
/// the one the sound objects were read at.
type SidesFor = (bool, u64, u64);

/// Where the listener is, the way they face, and the walls round them: whether
/// the doors are open, and the count of changes the walls were built at.
type StandsFor = ([f32; 3], f32, Option<(bool, u64)>);

/// A sound object: its place in the area's list, where it stands and sounds
/// from (metres), and how far.
#[derive(Clone, Copy)]
struct SoundAt {
    index: usize,
    stands: [f32; 3],
    at: [f32; 3],
    near: f32,
    far: f32,
    falloff: Falloff,
}

impl SoundAt {
    /// Whether it is heard alike everywhere, so that no distance and no wall
    /// takes anything from it.
    fn everywhere(&self) -> bool {
        matches!(self.falloff, Falloff::Everywhere | Falloff::Unplaced)
    }
}

impl Hearing {
    /// How the sound object `index` comes to the listener; nothing without
    /// one, and nothing of a sound out of earshot.
    pub(crate) fn of(&self, index: usize) -> Option<&Heard> {
        self.ear?;
        (self.heard.iter())
            .find(|(at, _)| *at == index)
            .map(|(_, heard)| heard)
    }

    fn sound(&self, index: usize) -> Option<SoundAt> {
        let (_, sounds) = self.sounds.as_ref()?;
        sounds.iter().find(|sound| sound.index == index).copied()
    }

    /// The way they face, 1 long.
    fn ahead(&self) -> Vec3 {
        Quat::from_rotation_z(self.facing.to_radians()) * Vec3::X
    }
}

/// The selected sound object's place in the area's list.
fn selected(state: &EditorState) -> Option<usize> {
    match state.editor.selected {
        Some(Target::Object(Kind::Sound, index)) => Some(index),
        _ => None,
    }
}

/// Puts the listener on the floor at `at`.
pub(crate) fn stand(state: &mut EditorState, [x, y, z]: [f32; 3]) {
    state.hearing.ear = Some([x, y, z + EAR_M]);
}

/// Works out what the listener hears, when they, the level or its doors
/// have changed.
pub(crate) fn hear(mut state: ResMut<EditorState>) {
    let state = &mut *state;
    let changes = state.editor.changes();
    if state.hearing.ear.is_none() && selected(state).is_none() {
        return;
    }
    read_sounds(state);
    let Some(ear) = state.hearing.ear else {
        return;
    };
    let doors_open = state.hearing.doors_open;
    let last = state.hearing.heard_for;
    let sounds = match &state.hearing.sounds {
        Some((_, sounds)) => sounds.clone(),
        None => return,
    };
    let standing = state.standing(doors_open);
    let built = standing.as_ref().map(|(_, built)| *built);
    let wanted = (ear, doors_open, changes, built);
    if last == Some(wanted) {
        return;
    }
    let all = |world: &dyn CollisionWorld, sides: &[[f32; 3]], rounds: Option<Rounds>| {
        (sounds.iter().zip(sides))
            .map(|(sound, side)| {
                let place = (sound.at, *side, sound.falloff);
                let heard = walls::heard(world, ear, place, rounds.as_ref());
                (sound.index, heard)
            })
            .filter(|(_, heard)| heard.way.volume > 0.0)
            .collect::<Vec<(usize, Heard)>>()
    };
    let stand: Vec<[f32; 3]> = sounds.iter().map(|sound| sound.at).collect();
    state.hearing.heard = match &standing {
        Some((standing, built)) => {
            let world = standing.walls.with_states(&standing.doors).unremembered();
            let of = (doors_open, *built, changes);
            let known = state.hearing.sides.take().filter(|(known, _)| *known == of);
            let (_, sides) = state.hearing.sides.insert(known.unwrap_or_else(|| {
                let side = |sound: &SoundAt| {
                    standing.floor().map_or(sound.at, |floor| {
                        walls::open_side(&world, floor.mesh, (sound.at, sound.falloff))
                    })
                };
                (of, sounds.iter().map(side).collect())
            }));
            let rounds = standing.floor().map(|floor| Rounds::new(floor, ear));
            all(&world, sides, rounds)
        }
        // The walls are not built, or do not build. The game's mixer, too,
        // then goes by the distance alone.
        None => all(&BoxWorld::new(), &stand, None),
    };
    state.hearing.heard_for = Some(wanted);
}

/// Reads the area's sound objects, if the level has changed since.
fn read_sounds(state: &mut EditorState) {
    let changes = state.editor.changes();
    if (state.hearing.sounds.as_ref()).is_none_or(|(at, _)| *at != changes) {
        let (sounds, emitters) = (state.editor.entries().into_iter())
            .filter(|entry| entry.kind == Kind::Sound)
            .filter_map(|entry| {
                let gff = state.behaviour_source(Kind::Sound, &entry)?;
                let emitter = asset_odyssey::sound::Emitter::read(&gff.root);
                let at = Vec3::from_array(entry.position);
                let sound = SoundAt {
                    index: entry.index,
                    stands: entry.position,
                    at: kjk_game::ambience::stands(at, &emitter).to_array(),
                    near: emitter.near,
                    far: emitter.far.max(emitter.near),
                    falloff: kjk_game::ambience::reach(&emitter),
                };
                Some((sound, emitter))
            })
            .unzip();
        state.hearing.sounds = Some((changes, sounds));
        state.hearing.emitters = Arc::new(emitters);
        state.hearing.heard_for = None;
    }
}

/// How loud a sound is at the least in each step of the sound map, 1 as made.
pub(crate) const CARRY_STEPS: [f32; 5] = [0.7, 0.4, 0.2, 0.1, 0.02];
/// The squares that `carries` cuts the floor into: this share of how far the
/// sound carries, within these sizes (metres).
const CARRY_SQUARE: f32 = 1.0 / 30.0;
const CARRY_SQUARES: [f32; 2] = [0.5, 1.0];
/// A sound that carries very far has bigger ones: no more than this many from
/// itself to where it falls silent.
const CARRY_MOST: f32 = 100.0;

/// Where a sound of `loud` is on the sound map's colours: each of
/// `CARRY_STEPS` is one long, from 0 at the full volume on. Within a step it
/// goes by how many times quieter the sound gets, as one hears it. Past the
/// last step it goes on for one more, where nothing is drawn.
pub(crate) fn carry_place(loud: f32) -> f32 {
    let mut above = 1.0;
    for (step, least) in CARRY_STEPS.into_iter().enumerate() {
        if loud >= least {
            return step as f32 + (above / loud.min(above)).ln() / (above / least).ln();
        }
        above = least;
    }
    // Silent a twentieth of the last step on.
    let gone = (above / loud.max(f32::EPSILON)).ln() / 20.0f32.ln();
    CARRY_STEPS.len() as f32 + gone.min(1.0)
}

/// The sound object that the floor is to show the loudness of, and whether
/// the doors are open for it.
pub(crate) fn carry_wanted(state: &EditorState) -> Option<(usize, bool)> {
    (selected(state).filter(|_| state.show_carry)).map(|index| (index, state.hearing.doors_open))
}

/// `piece` of the floor cut into squares of `side` along x and y, those near
/// `middle` alone (within `reach` of it along both).
fn squares(piece: [Vec3; 3], side: f32, middle: Vec3, reach: f32) -> Vec<Vec<Vec3>> {
    let mut parts = vec![piece.to_vec()];
    for axis in 0..2 {
        let line = |at: f32| (at / side).floor() as i32;
        let cut = |part: Vec<Vec3>| -> Vec<Vec<Vec3>> {
            let (least, most) = (part.iter())
                .fold((f32::MAX, f32::MIN), |(least, most), corner| {
                    (least.min(corner[axis]), most.max(corner[axis]))
                });
            let from = line(least.max(middle[axis] - reach));
            let to = line(most.min(middle[axis] + reach));
            (from..=to)
                .map(|n| {
                    let past = above(&part, axis, n as f32 * side, 1.0);
                    above(&past, axis, (n + 1) as f32 * side, -1.0)
                })
                .filter(|part| part.len() > 2)
                .collect()
        };
        parts = parts.into_iter().flat_map(cut).collect();
    }
    parts
}

/// What of `part` lies past `line` on `axis`, towards `way` (1 or -1).
fn above(part: &[Vec3], axis: usize, line: f32, way: f32) -> Vec<Vec3> {
    let mut kept = Vec::with_capacity(part.len() + 1);
    for (at, corner) in part.iter().enumerate() {
        let next = part[(at + 1) % part.len()];
        let (here, there) = ((corner[axis] - line) * way, (next[axis] - line) * way);
        if here >= 0.0 {
            kept.push(*corner);
        }
        if here * there < 0.0 {
            kept.push(corner.lerp(next, here / (here - there)));
        }
    }
    kept
}

/// The floor that the selected sound object is heard on, by an ear at `EAR_M`:
/// triangles, each corner with where it is on the sound map's colours
/// (`carry_place`). The sound is heard at each corner and blended between
/// them.
pub(crate) fn carries(state: &mut EditorState) -> Vec<[(Vec3, f32); 3]> {
    state.hearing.carried = Default::default();
    let Some((index, doors_open)) = carry_wanted(state) else {
        return Vec::new();
    };
    read_sounds(state);
    let Some(sound) = state.hearing.sound(index) else {
        return Vec::new();
    };
    let Some((standing, _)) = state.standing(doors_open) else {
        return Vec::new();
    };
    let Some(floor) = standing.floor() else {
        return Vec::new();
    };
    let faces = (floor.mesh.faces.iter()).map(|face| face.corners.map(Vec3::from_array));
    if sound.everywhere() {
        state.hearing.carried[0] = floor.mesh.faces.len();
        return faces.map(|face| face.map(|corner| (corner, 0.0))).collect();
    }
    let at = Vec3::from_array(sound.at);
    let side = (sound.far * CARRY_SQUARE)
        .clamp(CARRY_SQUARES[0], CARRY_SQUARES[1])
        .max(sound.far / CARRY_MOST);
    let world = standing.walls.with_states(&standing.doors).unremembered();
    let open = walls::open_side(&world, floor.mesh, (sound.at, sound.falloff));
    // Squares side by side share their corners.
    let mut heard = std::collections::HashMap::new();
    let mut hears = |corner: Vec3| {
        let place = (corner * 1000.0).round().as_ivec3();
        *heard.entry(place).or_insert_with(|| {
            let ear = (corner + Vec3::Z * EAR_M).to_array();
            let rounds = Rounds::new(floor, ear);
            let heard = walls::heard(&world, ear, (sound.at, open, sound.falloff), Some(&rounds));
            carry_place(heard.way.loud())
        })
    };
    let last = CARRY_STEPS.len() as f32;
    let mut pieces = Vec::new();
    for square in faces.flat_map(|face| squares(face, side, at, sound.far)) {
        if (square.iter()).all(|corner| corner.distance(at) > sound.far + EAR_M) {
            continue;
        }
        let square: Vec<(Vec3, f32)> = (square.into_iter())
            .map(|corner| (corner, hears(corner)))
            .collect();
        let middle = square.iter().map(|(_, place)| place).sum::<f32>() / square.len() as f32;
        if let Some(step) = state.hearing.carried.get_mut(middle as usize) {
            *step += 1;
        }
        if square.iter().all(|(_, place)| *place > last + 0.5) {
            continue;
        }
        let fan = (1..square.len() - 1).map(|n| [square[0], square[n], square[n + 1]]);
        pieces.extend(fan);
    }
    pieces
}

/// The length of a sound's route to the listener and how far it turns, in
/// words, if it takes one.
fn said_route(heard: &Heard) -> Option<String> {
    let (route, _) = heard.round.as_ref()?;
    let (_, length) = route.heard_from(Vec3::from_array(heard.ear));
    Some(format!("Route: {length:.1} m, turns {:.0}°", route.turns))
}

/// What the game's mixer is asked to play, to read, to forget and to stop. There
/// is none of it where no mixer runs.
type Asked<'w> = (
    Option<ResMut<'w, Loops>>,
    Option<ResMut<'w, Cues>>,
    Option<ResMut<'w, Added>>,
    Option<ResMut<'w, Forget>>,
    Option<ResMut<'w, HushAll>>,
);

/// Turns the listener as the view turns, gives the game's mixer their place,
/// and plays every sound object while that is wanted (`Hearing::here`).
pub(crate) fn listen_there(
    mut state: ResMut<EditorState>,
    cameras: Query<&GlobalTransform, With<FlyCamera>>,
    (time, clock): (Res<Time<Real>>, Option<Res<MixClock>>),
    (loops, cues, added, forget, hush): Asked<'_>,
    (stands, headphones): (Option<ResMut<HeldListener>>, Option<ResMut<Headphones>>),
) {
    let (Some(mut loops), Some(mut cues), Some(mut added), Some(mut forget)) =
        (loops, cues, added, forget)
    else {
        return;
    };
    let (Some(mut stands), Some(mut headphones)) = (stands, headphones) else {
        return;
    };
    let state = &mut *state;
    headphones.set_if_neq(match state.hearing.headphones {
        true => Headphones::On,
        false => Headphones::Off,
    });
    let here = state.hearing.here && state.hearing.ear.is_some();
    if !here && let Some((_, playing)) = state.hearing.playing.take() {
        playing.forget(&mut forget);
        // Those that play once end with it. Nothing else of Studio's is cued.
        if let Some(mut hush) = hush {
            hush.0.push(Channel::Auto);
        }
    }
    let Some(ear) = state.hearing.ear else {
        state.hearing.here = false;
        state.hearing.stands_for = None;
        if stands.0.is_some() {
            stands.0 = None;
        }
        return;
    };
    if !state.hearing.facing_held
        && let Some(camera) = cameras.iter().next()
    {
        let right = game_to_bevy().inverse() * camera.right().as_vec3();
        // The view's right is level, also when it looks straight down.
        let ahead = Vec3::Z.cross(right);
        state.hearing.facing = ahead.y.atan2(ahead.x).to_degrees();
    }

    let doors_open = state.hearing.doors_open;
    let standing = here.then(|| state.standing(doors_open)).flatten();
    let built = (standing.as_ref()).map(|(_, built)| (doors_open, *built));
    let wanted = (ear, state.hearing.facing, built);
    if state.hearing.stands_for != Some(wanted) {
        state.hearing.stands_for = Some(wanted);
        let ahead = state.hearing.ahead();
        stands.0 = Some(Stands {
            eye: Eye {
                eye: Vec3::from_array(ear) / collision::UNIT,
                left: Vec3::Z.cross(ahead),
                up: Vec3::Z,
            },
            standing: standing.map(|(standing, _)| standing),
        });
    }

    let emitters = state.hearing.emitters.clone();
    let Some((changes, sounds)) = state.hearing.sounds.clone().filter(|_| here) else {
        return;
    };
    let resolver = &state.setup.resolver;
    let (read_at, playing) =
        (state.hearing.playing).get_or_insert_with(|| (None, ObjectSounds::new(resolver)));
    let not_read = match *read_at == Some(changes) {
        true => Vec::new(),
        false => playing.read(resolver, emitters.iter(), &mut added),
    };
    *read_at = Some(changes);
    let now = (clock.and_then(|clock| clock.0)).unwrap_or(time.elapsed_secs_f64() * 1000.0);
    let objects = (sounds.iter().zip(emitters.iter()))
        .map(|(sound, emitter)| (sound.index, Vec3::from_array(sound.stands), emitter));
    playing.step(objects, now, &mut loops, &mut cues);
    if !not_read.is_empty() {
        state.say(format!("Unreadable audio files: {}", not_read.join(", ")));
    }
}

/// How a sound comes to the listener, in words. Without `walls` nothing is said
/// of them.
fn said(heard: &Heard, sound: Option<SoundAt>, walls: bool) -> String {
    if sound.is_some_and(|sound| sound.everywhere()) {
        return "Plays equally loud everywhere. Walls and distance do not change it.".to_string();
    }
    let blocked = heard.lines.iter().filter(|line| !line.open).count();
    let percent = |part: f32| (part * 100.0).round();
    let blocked = match walls {
        true => format!("{blocked} of 5 lines blocked, "),
        false => String::new(),
    };
    format!(
        "{:.1} m, volume {}%, {blocked}treble {}%",
        heard.distance,
        percent(heard.way.loud()),
        percent(heard.way.high()),
    ) + said_route(heard)
        .map_or(String::new(), |route| format!("\n{route}"))
        .as_str()
}

/// The colour of a line to a sound: `wall` of it is hidden.
fn tint(wall: f32) -> egui::Color32 {
    match wall {
        wall if wall <= 0.0 => theme::OK,
        wall if wall < 1.0 => theme::WARN,
        _ => theme::ERROR,
    }
}

/// Draws the selected sound object's range, the listener, and the lines
/// between them over the view.
pub(crate) fn in_view(
    painter: &egui::Painter,
    state: &EditorState,
    camera: &Camera,
    eye: &GlobalTransform,
) {
    let to_screen = |point: Vec3| {
        let world = game_to_bevy() * point;
        let ahead = (world - eye.translation()).dot(*eye.forward()) > 0.0;
        (ahead)
            .then(|| camera.world_to_viewport(eye, world).ok())
            .flatten()
            .map(|at| egui::pos2(at.x, at.y))
    };
    let hearing = &state.hearing;
    let walls = !state.walls_missing();
    let chosen = selected(state).and_then(|index| hearing.sound(index));
    if let Some(sound) = chosen
        && matches!(sound.falloff, Falloff::Range { .. })
    {
        for (radius, colour) in [(sound.near, theme::INK), (sound.far, theme::INK_MUTED)] {
            let stroke = egui::Stroke::new(1.5, colour);
            sphere(
                painter,
                &to_screen,
                (Vec3::from_array(sound.at), radius),
                stroke,
            );
        }
    }
    let Some(ear) = hearing.ear.map(Vec3::from_array) else {
        return;
    };
    if hearing.all {
        for (index, heard) in &hearing.heard {
            let chosen = chosen.is_some_and(|sound| sound.index == *index);
            // Nothing leads to a sound that is heard alike everywhere.
            if chosen
                || hearing
                    .sound(*index)
                    .is_some_and(|sound| sound.everywhere())
            {
                continue;
            }
            if let Some(ends) = (to_screen(ear)).zip(to_screen(Vec3::from_array(heard.lines[0].to)))
            {
                let stroke = egui::Stroke::new(1.0, tint(heard.way.wall));
                painter.line_segment([ends.0, ends.1], stroke);
            }
        }
    }
    if let Some(sound) = chosen.filter(SoundAt::everywhere) {
        if let (Some(at), Some(heard)) = (
            to_screen(Vec3::from_array(sound.at)),
            hearing.of(sound.index),
        ) {
            label(
                painter,
                at + egui::vec2(0.0, 34.0),
                &said(heard, chosen, walls),
            );
        }
    } else if let Some(heard) = chosen.and_then(|sound| hearing.of(sound.index)) {
        for line in &heard.lines {
            if let Some((from, to)) = to_screen(ear).zip(to_screen(Vec3::from_array(line.to))) {
                let colour = if line.open { theme::OK } else { theme::ERROR };
                painter.line_segment([from, to], egui::Stroke::new(2.0, colour));
                painter.circle_filled(to, 3.0, colour);
            }
        }
        // The way round, over the lines.
        if let Some((round, _)) = &heard.round {
            let mut from = ear;
            for point in &round.points {
                if let Some(ends) = to_screen(from).zip(to_screen(*point)) {
                    painter.line_segment([ends.0, ends.1], egui::Stroke::new(3.0, theme::WARN));
                    painter.circle_filled(ends.1, 4.0, theme::WARN);
                }
                from = *point;
            }
        }
        let sound = Vec3::from_array(heard.lines[0].to);
        if let Some(middle) = to_screen((ear + sound) * 0.5) {
            label(painter, middle, &said(heard, chosen, walls));
        }
    }
    let (ahead, tip) = (hearing.ahead(), ear + hearing.ahead() * ARROW_M);
    let aside = Vec3::Z.cross(ahead) * 0.25;
    for (from, to) in [
        (ear, tip),
        (tip - ahead * 0.35 + aside, tip),
        (tip - ahead * 0.35 - aside, tip),
    ] {
        if let Some(ends) = to_screen(from).zip(to_screen(to)) {
            painter.line_segment([ends.0, ends.1], egui::Stroke::new(3.0, theme::INK_BRIGHT));
        }
    }
    if let Some(at) = to_screen(ear) {
        painter.circle_filled(at, 9.0, theme::SURFACE);
        painter.circle_stroke(at, 9.0, egui::Stroke::new(2.0, theme::INK_BRIGHT));
        painter.circle_filled(at, 4.0, theme::INK_BRIGHT);
        label(painter, at + egui::vec2(0.0, 22.0), "Listener");
    }
}

fn label(painter: &egui::Painter, middle: egui::Pos2, text: &str) {
    let font = egui::FontId::proportional(13.0);
    let galley = painter.layout_no_wrap(text.to_string(), font, theme::INK_BRIGHT);
    let back = egui::Rect::from_center_size(middle, galley.size()).expand(4.0);
    painter.rect_filled(back, 3.0, theme::SURFACE);
    painter.galley(back.min + egui::vec2(4.0, 4.0), galley, theme::INK_BRIGHT);
}

/// A sphere as three rings, each cut where it passes behind the camera.
fn sphere(
    painter: &egui::Painter,
    to_screen: &dyn Fn(Vec3) -> Option<egui::Pos2>,
    (centre, radius): (Vec3, f32),
    stroke: egui::Stroke,
) {
    for (u, v) in [(Vec3::X, Vec3::Y), (Vec3::X, Vec3::Z), (Vec3::Y, Vec3::Z)] {
        let ring = (0..=RING_PIECES).map(|step| {
            let angle = step as f32 / RING_PIECES as f32 * std::f32::consts::TAU;
            to_screen(centre + (u * angle.cos() + v * angle.sin()) * radius)
        });
        let ring: Vec<Option<egui::Pos2>> = ring.collect();
        for piece in ring.split(|at| at.is_none()) {
            if piece.len() > 1 {
                let piece = piece.iter().flatten().copied().collect();
                painter.add(egui::Shape::line(piece, stroke));
            }
        }
    }
}

/// Whether the doors are open for the listener and the sound map.
pub(crate) fn doors_box(ui: &mut egui::Ui, state: &mut EditorState) {
    ui.checkbox(&mut state.hearing.doors_open, "Doors open")
        .on_hover_text("Open every door that can open. Off: as the level starts.");
}

/// The listener's part of the details panel.
pub(crate) fn panel(ui: &mut egui::Ui, state: &mut EditorState) {
    if state.hearing.ear.is_none() {
        return;
    }
    ui.label(egui::RichText::new("Listener").strong());
    let shown = match selected(state) {
        None => "Select a sound to see how it is heard here.".to_string(),
        Some(index) => match state.hearing.of(index) {
            Some(heard) => said(heard, state.hearing.sound(index), !state.walls_missing()),
            None => "The selected sound is out of earshot.".to_string(),
        },
    };
    ui.label(shown);
    if state.walls_missing() {
        ui.label(
            "Studio could not build this level's collision, so it ignores walls and doors here.",
        );
    }
    ui.horizontal(|ui| {
        doors_box(ui, state);
        ui.checkbox(&mut state.hearing.all, "All sounds")
            .on_hover_text("Show a line to every sound in earshot.");
    });
    ui.horizontal(|ui| {
        ui.label("Facing");
        let turned = ui.add(
            egui::DragValue::new(&mut state.hearing.facing)
                .speed(1.0)
                .suffix("°"),
        );
        if turned.changed() {
            state.hearing.facing_held = true;
        }
        let mut follows = !state.hearing.facing_held;
        ui.checkbox(&mut follows, "Turn with the view")
            .on_hover_text("The listener faces the way the view looks.");
        state.hearing.facing_held = !follows;
    });
    ui.horizontal(|ui| {
        let mut here = state.hearing.here;
        ui.checkbox(&mut here, "Listen from here")
            .on_hover_text("Play every sound in the level as the listener hears it.");
        set_here(state, here);
        ui.checkbox(&mut state.hearing.headphones, "Headphones")
            .on_hover_text(
                "Place sounds for headphones: in front, behind, above and below. Off: for speakers.",
            );
    });
    if ui.button("Remove listener").clicked() {
        state.hearing.ear = None;
    }
    ui.separator();
}

/// Plays every sound object as the listener hears it, or stops. Nothing else
/// plays meanwhile.
fn set_here(state: &mut EditorState, here: bool) {
    if here && !state.hearing.here {
        state.listening.stop();
    }
    state.hearing.here = here;
}

/// `edit listener ...`.
pub(crate) fn command(
    state: &mut EditorState,
    words: &[&str],
    eye: Option<Vec3>,
) -> Result<(), String> {
    match words {
        ["off"] => state.hearing.ear = None,
        ["here"] => {
            state.hearing.ear = Some(eye.ok_or("the view has no camera")?.to_array());
        }
        ["doors", doors @ ("open" | "closed")] => state.hearing.doors_open = *doors == "open",
        ["all", on @ ("on" | "off")] => state.hearing.all = *on == "on",
        ["facing", "view"] => state.hearing.facing_held = false,
        ["facing", degrees] => {
            state.hearing.facing =
                (degrees.parse()).map_err(|_| format!("{degrees:?} is not a number"))?;
            state.hearing.facing_held = true;
        }
        ["play", on @ ("on" | "off")] => {
            if *on == "on" && state.hearing.ear.is_none() {
                return Err("there is no listener in the level".into());
            }
            set_here(state, *on == "on");
        }
        ["headphones", on @ ("on" | "off")] => state.hearing.headphones = *on == "on",
        [_, _, _] => state.hearing.ear = Some(crate::state::point(words)?),
        _ => {
            return Err(
                "listener takes a place (X Y Z), here, off, facing DEGREES|view, play on|off, headphones on|off, doors open|closed or all on|off".into(),
            );
        }
    }
    Ok(())
}

/// What a dump says of the listener.
pub(crate) fn facts(state: &EditorState) -> serde_json::Value {
    let hearing = &state.hearing;
    let sounds: Vec<_> = (hearing.heard.iter())
        .filter(|_| hearing.ear.is_some())
        .map(|(index, heard)| {
            serde_json::json!({
                "sound": index,
                "at": hearing.sound(*index).map(|sound| sound.at),
                "open_at": heard.lines[0].to,
                "distance": heard.distance,
                "volume": heard.way.volume,
                "wall": heard.way.wall,
                "loud": heard.way.loud(),
                "everywhere": hearing.sound(*index).is_some_and(|sound| sound.everywhere()),
                "high": heard.way.high(),
                "lines": heard.lines.map(|line| line.open),
                "round": heard.round.as_ref().map(|(round, at)| serde_json::json!({
                    "points": round.points.iter().map(|at| at.to_array()).collect::<Vec<_>>(),
                    "turns": round.turns,
                    "heard_at": at.to_array(),
                })),
            })
        })
        .collect();
    serde_json::json!({
        "at": hearing.ear,
        "facing": hearing.facing,
        "plays": hearing.here,
        "headphones": hearing.headphones,
        "doors_open": hearing.doors_open,
        "walls_missing": state.walls_missing(),
        "sounds": sounds,
    })
}

/// How the sound object `index` comes to the listener, for its preview, and
/// from where (units): as it is close by without one, and nothing out of
/// earshot.
pub(crate) fn way_from(state: &EditorState, index: Option<usize>) -> (Way, Option<Vec3>) {
    let Some(index) = index.filter(|_| state.hearing.ear.is_some()) else {
        return (Way::OPEN, None);
    };
    let Some(heard) = state.hearing.of(index) else {
        let silent = Way {
            volume: 0.0,
            wall: 0.0,
        };
        return (silent, None);
    };
    let placed = (state.hearing.sound(index))
        .filter(|sound| matches!(sound.falloff, Falloff::Range { placed: true, .. }))
        .map(|sound| {
            let round = heard.round.as_ref().map(|(_, at)| *at);
            round.unwrap_or(Vec3::from_array(sound.at)) / collision::UNIT
        });
    (heard.way, placed)
}
