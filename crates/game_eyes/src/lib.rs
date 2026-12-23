//! Eyes that adapt (`docs/WEATHER-AND-FOG.md`, "Eyes"). A step from a dark
//! street into the sun is blinding for a moment, and a step back into the
//! shade is dark for a moment.
//!
//! The `[eyes]` table of an area's look file switches it on, under Enhanced
//! lighting. `eyes.wesl` measures the finished picture and keeps what the eye
//! is used to on the graphics card. An area without the table runs no pass
//! and holds no memory.

use std::sync::Arc;

use bevy::prelude::*;
use bevy::render::extract_resource::{ExtractResource, ExtractResourcePlugin};
use kjk_game::hud_api::{OwnSeat, PresentedSnapshot};
use kjk_game::lifecycle_view::SceneCamera;
use kjk_game::look_file::{Look, number};
use kjk_game::rolloff::LightingMode;
use kjk_game::scene::{SceneContent, animation_seconds, game_to_bevy};
use kjk_game::temporal::TemporalCut;
use kjk_game::visual_settings::{self, VisualSettings};

mod glare;
mod pass;

pub const SHADERS: &[kjk_game::shader_checks::SystemShader] = &[
    kjk_game::system_shader!("eyes.wesl", clamped = ["counts["]),
    kjk_game::system_shader!("glare.wesl"),
];

pub const SYSTEM: kjk_game::systems::SystemCrate = kjk_game::systems::SystemCrate {
    name: "eyes",
    plugin: |app| {
        app.add_plugins(EyesPlugin);
    },
    shaders: SHADERS,
    area_builders: &[],
    vertex_attributes: &[],
    probes: &[],
};

/// The numbers of the `[eyes]` table.
#[derive(Clone, Copy, Debug, PartialEq)]
struct AreaEyes {
    /// The eye gets used to nothing darker than this, in linear light.
    darkest: f32,
    /// The eye gets used to nothing brighter. In a place this bright, the
    /// settled picture is the one without the eyes.
    brightest: f32,
    /// How strongly the picture follows the eye.
    adapt: f32,
    /// How strongly bright light scatters in the eye.
    glare: f32,
    /// How strongly the brightest places lose their colour.
    bleach: f32,
}

fn eyes_of(look: &Look) -> Option<AreaEyes> {
    let table = look.table.get("eyes")?.as_table()?;
    let set = |key: &str, usual: f32, least: f32, most: f32| {
        number(table, key).unwrap_or(usual).clamp(least, most)
    };
    let darkest = set("darkest", 0.02, 0.0005, 4.0);
    Some(AreaEyes {
        darkest,
        brightest: set("brightest", 0.23, 0.001, 16.0).max(darkest * 1.1),
        adapt: set("adapt", 1.0, 0.0, 3.0),
        glare: set("glare", 0.0, 0.0, 4.0),
        bleach: set("bleach", 0.0, 0.0, 2.0),
    })
}

/// The eyes now.
#[derive(Resource, ExtractResource, Clone, Default)]
#[extract_app(bevy::render::RenderApp)]
struct EyesNow {
    eyes: Option<AreaEyes>,
    /// Seconds of the animation clock since the last frame.
    step: f32,
    /// The eyes are used to the picture at once, as after a camera cut.
    settled: bool,
    /// How much of a quick turn of the head this frame is, from 0 to 1.
    turning: f32,
    /// The player asked for no flashes and no glare.
    calm: bool,
    /// Where the nearest people stand (Bevy's space), so that their faces and
    /// clothes keep their colours.
    people: Vec<Vec3>,
    debug: bool,
}

/// What the last frame showed.
#[derive(Default)]
struct Before {
    /// The shown area.
    area: String,
    /// Its look file, and the eyes read from it.
    read: Option<(Arc<Look>, Option<AreaEyes>)>,
    seconds: f32,
    camera: Transform,
    turning: f32,
    /// How far the eyes are in a conversation, from 0 to 1.
    talking: f32,
    /// Frames for which the eyes still settle at once.
    settling: u32,
}

/// A new area's picture is not whole in its first frames.
const FIRST_FRAMES: u32 = 20;
/// Nor is the picture after a cut, because what the last frames hid is still
/// left out.
const CUT_FRAMES: u32 = 8;
/// The camera cut to another place when it moved this far in one frame, or
/// turned this far.
const CUT_METRES: f32 = 3.0;
const CUT_DEGREES: f32 = 45.0;
/// Below the first speed a turn of the view is part of walking, and above the
/// second it is a quick look around, in degrees a second.
const TURNS: (f32, f32) = (40.0, 160.0);
/// The eye sees a change a little late, so a turn counts on for this long, in
/// seconds.
const TURN_LASTS: f32 = 0.3;
/// What a conversation leaves of the glare. Its cameras stand so close that a
/// face would get a halo. The change takes this many seconds, and none with a
/// cut.
const TALK_LEAVES: f32 = 0.25;
const TALK_EASES: f32 = 0.5;
/// How many people the shader knows of, and how far away they still count.
const MOST_PEOPLE: usize = 32;
const PEOPLE_METRES: f32 = 80.0;

struct EyesPlugin;

impl Plugin for EyesPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<EyesNow>()
            .add_plugins(ExtractResourcePlugin::<EyesNow>::default())
            .add_systems(
                Last,
                // `temporal::cut` takes the asked cut after `Applied`.
                follow.before(kjk_game::temporal::Applied),
            );
        pass::add(app);
    }
}

/// Takes the shown area's eyes, the clock and the camera's cuts. `KJK_EYES`
/// is a multiple of the look file's `adapt`, or `off`, and
/// `KJK_EYES_DEBUG=1` draws what the eyes measure.
#[allow(clippy::too_many_arguments)]
fn follow(
    scene: Option<Res<SceneContent>>,
    (lighting, visual): (Option<Res<LightingMode>>, Option<Res<VisualSettings>>),
    cut: Option<Res<TemporalCut>>,
    (time, held): (Res<Time>, Res<console::AnimationTime>),
    cameras: Query<(&GlobalTransform, &Camera), SceneCamera>,
    (presented, seat): (Option<Res<PresentedSnapshot>>, Option<Res<OwnSeat>>),
    mut last: Local<Before>,
    mut now: ResMut<EyesNow>,
) {
    let more = match kjk_game::live_env::var("KJK_EYES").as_deref() {
        Some("off") => 0.0,
        Some(value) => value.parse().unwrap_or(1.0),
        None => 1.0,
    };
    let enhanced = lighting.is_some_and(|mode| mode.enhanced());
    // The look file as it is now, so kjk Studio changes the numbers in the
    // drawn scene.
    let shown = scene.filter(|_| enhanced && more > 0.0).and_then(|scene| {
        let look = scene.0.look.as_ref()?;
        if !(last.read.as_ref()).is_some_and(|(of, _)| Arc::ptr_eq(of, look)) {
            last.read = Some((look.clone(), eyes_of(look)));
        }
        let eyes = last.read.as_ref()?.1?;
        if last.area != scene.0.name {
            last.area.clone_from(&scene.0.name);
            last.settling = FIRST_FRAMES;
        }
        Some(eyes)
    });
    let Some(eyes) = shown else {
        if now.eyes.is_some() {
            *now = EyesNow::default();
            *last = Before::default();
        }
        return;
    };
    let calm = visual_settings::active(visual.as_deref()).reduce_glare;
    // A headless kjk Studio turns its camera off while it has nothing to do.
    let asleep = !cameras.iter().any(|(_, camera)| camera.is_active);
    let camera = (cameras.iter().next()).map_or(last.camera, |(at, _)| at.compute_transform());
    let turned = camera.rotation.angle_between(last.camera.rotation);
    let jumped = camera.translation.distance(last.camera.translation) > CUT_METRES
        || turned.to_degrees() > CUT_DEGREES;
    let seconds = animation_seconds(&time, &held);
    let step = (seconds - last.seconds).clamp(0.0, 0.25);
    let turning = if step > 0.0 {
        let speed = turned.to_degrees() / step;
        let now = ((speed - TURNS.0) / (TURNS.1 - TURNS.0)).clamp(0.0, 1.0);
        (now * now * (3.0 - 2.0 * now)).max(last.turning * (-step / TURN_LASTS).exp())
    } else {
        last.turning
    };
    if jumped || asleep || cut.is_some_and(|cut| cut.0) {
        last.settling = last.settling.max(CUT_FRAMES);
    }
    let settled = last.settling > 0;
    let in_talk = presented.as_deref().is_some_and(|presented| {
        let seat = seat.map_or(sim::Seat(0), |seat| seat.0);
        presented.0.current().talk_for(seat).is_some()
    });
    let wanted = f32::from(u8::from(in_talk));
    let eased = step / TALK_EASES;
    let talking = if settled {
        wanted
    } else {
        last.talking + (wanted - last.talking).clamp(-eased, eased)
    };
    let to_bevy = game_to_bevy();
    let mut people: Vec<Vec3> =
        presented
            .filter(|_| eyes.bleach > 0.0)
            .map_or_else(Vec::new, |presented| {
                (presented.0.entities())
                    .filter(|entity| {
                        matches!(
                            entity.kind,
                            sim::Kind::Avatar(_)
                                | sim::Kind::Wanderer
                                | sim::Kind::Object(sim::module::ObjectKind::Creature, _)
                        )
                    })
                    .map(|entity| to_bevy * Vec3::from(entity.position))
                    .filter(|at| at.distance(camera.translation) < PEOPLE_METRES)
                    .collect()
            });
    people.sort_by(|a, b| {
        (a.distance_squared(camera.translation)).total_cmp(&b.distance_squared(camera.translation))
    });
    people.truncate(MOST_PEOPLE);
    *now = EyesNow {
        eyes: Some(AreaEyes {
            adapt: eyes.adapt * more,
            glare: if calm { 0.0 } else { eyes.glare } * (1.0 + (TALK_LEAVES - 1.0) * talking),
            ..eyes
        }),
        step,
        turning,
        calm,
        people,
        settled,
        debug: kjk_game::live_env::var("KJK_EYES_DEBUG").is_some(),
    };
    last.seconds = seconds;
    last.camera = camera;
    last.turning = turning;
    last.talking = talking;
    last.settling = last.settling.saturating_sub(1);
}
