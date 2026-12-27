//! Thin curtains of sand that run over a lip of rock and fall
//! (`docs/WEATHER-AND-FOG.md`, "Falling sand").
//!
//! The `[sand_fall]` table of an area's look file switches them on, under
//! Enhanced lighting, and each `[[sand_fall.stream]]` is one curtain. An area
//! without a stream draws nothing and holds nothing.
//!
//! Each stream is one draw of small quads, which the vertex shader moves
//! (`sand_fall.wesl`). A stream has a slow rhythm of its own: it swells,
//! thins to a trickle and stops for some seconds. The streams of an area
//! never all stop and never all run full, except that a strong gust
//! (`kjk_game::sand_gust`) lets all of them swell.
//!
//! Where the ground shakes (`kjk_game::ground_shake`), sand breaks loose along
//! the lip, falls as a burst and thins out.

use std::any::Any;
use std::sync::Arc;

use bevy::camera::primitives::Aabb;
use bevy::light::{NotShadowCaster, NotShadowReceiver};
use bevy::mesh::MeshVertexBufferLayoutRef;
use bevy::pbr::{MaterialPipeline, MaterialPipelineKey};
use bevy::prelude::*;
use bevy::render::render_resource::{
    AsBindGroup, RenderPipelineDescriptor, ShaderType, SpecializedMeshPipelineError,
};
use bevy::shader::ShaderRef;
use kjk_game::area_wind::hash;
use kjk_game::ground_shake::{GroundShakes, Shake};
use kjk_game::lifecycle_view::SceneCamera;
use kjk_game::look_file::{number, vec3};
use kjk_game::rolloff::{LightingMode, linear_main_active};
use kjk_game::sand_gust::{SandGust, SandGustNow};
use kjk_game::scene::{PrimaryScene, SceneSpawn, animation_seconds, game_to_bevy};
use kjk_game::sky_now::{Reader, SkyNow, SkySet};
use kjk_game::viewer::LoadedScene;

use crate::edges::Tops;
use crate::{MOMENT_S, MOMENTS};

/// The kind of the warm-up's stand-in.
const WARMUP_KIND: &str = "sand_fall";
/// The most streams an area may have.
const MOST_STREAMS: usize = 16;
/// The strongest stream is never under this, and the weakest never over the
/// other, while no strong gust blows.
const LEAST_OF_ALL: f32 = 0.4;
const MOST_OF_ALL: f32 = 0.7;

/// How much loose sand leaves a lip is worked out at this many moments, this
/// far apart in seconds. Together they are longer than sand falls and its
/// dust hangs. A jolt is short, so they are closer than `MOMENTS`.
const JOLTS: usize = 48;
const JOLT_S: f32 = 0.125;
/// The seconds from a jolt until sand breaks loose, at least, and how much
/// later than that a stream may be.
const BREAKS_S: f32 = 0.10;
const BREAKS_LATER_S: f32 = 0.18;
/// The seconds until all of it runs.
const OPENS_S: f32 = 0.16;
/// The seconds in which it thins out after a weak and after a strong shake.
const THINS_S: [f32; 2] = [0.35, 0.95];
/// The most loose sand, where 1 is what the step of an animal of 50 tonnes
/// brings down right beside it.
const MOST_LOOSE: f32 = 3.0;
/// A weaker shake loosens nothing.
const LEAST_FELT: f32 = 0.02;

#[derive(Clone, Copy, Debug)]
struct Stream {
    from: Vec3,
    to: Vec3,
    /// The height of the ground it lands on.
    ground: f32,
    strength: f32,
    /// It runs only when the ground shakes.
    only_shaken: bool,
    /// The stream above that this one carries on, and the seconds that one
    /// needs to fall.
    after: Option<(usize, f32)>,
    /// The share of each sun that reaches it at the lip, half way and at the
    /// ground.
    lit: [Vec3; 2],
}

/// An area's streams and the look of their sand.
struct AreaFalls {
    streams: Vec<Stream>,
    /// Linear.
    colour: Vec3,
    strength: f32,
    /// The usual seconds from one swell of a stream to the next.
    rhythm_s: f32,
    /// How much a strong gust adds to every stream.
    gust: f32,
    /// How much sand a shake of the ground brings down.
    shake: f32,
    speed: f32,
    spread_m: f32,
    dust: f32,
}

pub(crate) fn build(scene: &LoadedScene, _: vfs::Game) -> Option<Arc<dyn Any + Send + Sync>> {
    let table = (scene.look.as_deref()?.table.get("sand_fall")?).as_table()?;
    let set = |key: &str, usual: f32, least: f32, most: f32| {
        number(table, key).unwrap_or(usual).clamp(least, most)
    };
    let mut streams: Vec<Stream> = (table.get("stream").and_then(|s| s.as_array_of_tables()))
        .into_iter()
        .flat_map(|tables| tables.iter())
        .filter_map(|stream| {
            let from = Vec3::from_array(vec3(stream, "from")?);
            let to = Vec3::from_array(vec3(stream, "to")?);
            let ground = number(stream, "ground")?;
            (ground < from.z.min(to.z) - 0.5).then_some(Stream {
                from,
                to,
                ground,
                strength: number(stream, "strength").unwrap_or(1.0).clamp(0.0, 4.0),
                only_shaken: (stream.get("only_shaken"))
                    .and_then(|only| only.as_bool())
                    .unwrap_or(false),
                after: number(stream, "after").map(|above| (above as usize, 0.0)),
                lit: [Vec3::ONE; 2],
            })
        })
        .collect();
    if streams.len() > MOST_STREAMS {
        warn!("falling sand: only the first {MOST_STREAMS} streams are drawn");
        streams.truncate(MOST_STREAMS);
    }
    if streams.is_empty() {
        return None;
    }
    // A stream can carry on only one that stands before it in the file.
    let speed = set("speed", 5.0, 1.0, 20.0);
    for n in 0..streams.len() {
        streams[n].after = (streams[n].after)
            .filter(|(above, _)| (1..=n).contains(above))
            .map(|(above, _)| {
                let above = above - 1;
                let fall = streams[above].from.z.min(streams[above].to.z) - streams[above].ground;
                (above, fall / speed + 0.45)
            });
    }
    let rooms = distance::area::rooms(&scene.rooms, &scene.models, &scene.area_data, &|_| None);
    let tops = match &rooms {
        Ok(rooms) => Tops::of(rooms, &|_| false),
        Err(why) => {
            warn!("falling sand: {why}");
            None
        }
    };
    let suns = scene.sky.suns();
    let to_game = game_to_bevy().inverse();
    let ways = [suns.first, suns.second].map(|sun| sun.map(|sun| to_game * sun.way.normalize()));
    if let Some(tops) = tops {
        for stream in &mut streams {
            stream.lit = ways.map(|way| {
                way.map_or(Vec3::ZERO, |way| {
                    Vec3::from_array([0.0, 0.5, 0.95].map(|share: f32| {
                        let seen = [0.1, 0.3, 0.5, 0.7, 0.9].iter().filter(|across| {
                            let mut at = stream.from.lerp(stream.to, **across);
                            at.z += (stream.ground - at.z) * share + 0.15;
                            tops.lit(at, way)
                        });
                        seen.count() as f32 / 5.0
                    }))
                })
            });
        }
    }
    info!("falling sand: {} streams", streams.len());
    let colour = vec3(table, "colour").map_or(Vec3::splat(0.62), Vec3::from_array);
    Some(Arc::new(AreaFalls {
        streams,
        colour: colour.max(Vec3::ZERO).powf(kjk_game::stored_fill::GAMMA),
        strength: set("strength", 1.0, 0.0, 4.0),
        rhythm_s: set("rhythm_s", 17.0, 4.0, 300.0),
        gust: set("gust", 0.6, 0.0, 2.0),
        shake: set("shake", 1.0, 0.0, 4.0),
        speed,
        spread_m: set("spread_m", 0.35, 0.0, 3.0),
        dust: set("dust", 1.0, 0.0, 4.0),
    }))
}

/// A slow wave from 0 to 1 that does not repeat.
fn wave(at: f32, salt: i32) -> f32 {
    let step = at.floor();
    let into = at - step;
    let ease = into * into * (3.0 - 2.0 * into);
    let value = |n: i32| {
        hash(
            n.wrapping_mul(7919)
                .wrapping_add(salt.wrapping_mul(104_729)),
        )
    };
    let first = step as i32;
    value(first) + (value(first + 1) - value(first)) * ease
}

/// How strongly each of `count` streams runs at `seconds` while no strong
/// gust blows, from 0 to 1.
fn rhythm(count: usize, seconds: f32, rhythm_s: f32) -> Vec<f32> {
    let mut runs: Vec<f32> = (0..count as i32)
        .map(|n| {
            // Each stream has a pace of its own.
            let pace = rhythm_s * (0.75 + 0.6 * hash(n * 31 + 5));
            let slow = wave(2.0 * seconds / pace, 2 * n + 1);
            let quick = wave(7.0 * seconds / pace, 2 * n + 2);
            let t = ((0.8 * slow + 0.2 * quick - 0.25) / 0.5).clamp(0.0, 1.0);
            t * t * (3.0 - 2.0 * t)
        })
        .collect();
    let most = runs.iter().copied().fold(0.0, f32::max);
    let least = runs.iter().copied().fold(1.0, f32::min);
    let lift = (LEAST_OF_ALL - most).max(0.0);
    let lower = if count > 1 {
        (least - MOST_OF_ALL).max(0.0)
    } else {
        0.0
    };
    for run in &mut runs {
        *run = (*run + lift - lower).clamp(0.0, 1.0);
    }
    runs
}

/// `rhythm` for an area's streams. Those that run only when the ground shakes
/// stand still, and the others keep the rhythm they have without them.
fn calm(streams: &[Stream], seconds: f32, rhythm_s: f32) -> Vec<f32> {
    let count = streams.iter().filter(|stream| !stream.only_shaken).count();
    let mut runs = rhythm(count, seconds, rhythm_s).into_iter();
    (streams.iter())
        .map(|stream| {
            if stream.only_shaken {
                0.0
            } else {
                runs.next().unwrap_or(0.0)
            }
        })
        .collect()
}

/// How much sand leaves the lip of `stream` `since` seconds after `shake`
/// began. `own` is a number from 0 to 1 that differs from stream to stream.
fn loosened(stream: &Stream, own: f32, shake: &Shake, since: f32) -> f32 {
    let since = since - BREAKS_S - BREAKS_LATER_S * own;
    if since <= 0.0 {
        return 0.0;
    }
    let edge = stream.to - stream.from;
    let along = (shake.at - stream.from).dot(edge) / edge.length_squared().max(1e-6);
    let felt = shake.felt(stream.from + edge * along.clamp(0.0, 1.0));
    if felt < LEAST_FELT {
        return 0.0;
    }
    let opens = (since / OPENS_S).min(1.0);
    let [weak, strong] = THINS_S;
    let thins_s = weak + (strong - weak) * felt.min(1.0);
    felt * opens * opens * (3.0 - 2.0 * opens) * (-(since - shake.lasts_s).max(0.0) / thins_s).exp()
}

/// How much loose sand leaves each stream's lip at each of `JOLTS`, from the
/// second `newest` back.
fn loose(falls: &AreaFalls, newest: f32, shakes: &GroundShakes) -> Vec<[f32; JOLTS]> {
    let mut out = vec![[0.0; JOLTS]; falls.streams.len()];
    if falls.shake <= 0.0 || shakes.recent().next().is_none() {
        return out;
    }
    for (n, out) in out.iter_mut().enumerate() {
        // A stream that carries on another gets that one's sand later.
        let (from, later) = falls.streams[n].after.unwrap_or((n, 0.0));
        let own = hash(from as i32 * 53 + 11);
        for (back, out) in out.iter_mut().enumerate() {
            let at = newest - back as f32 * JOLT_S - later;
            let all: f32 = (shakes.recent())
                .map(|(began, shake)| loosened(&falls.streams[from], own, shake, at - began))
                .sum();
            *out = (falls.shake * all).min(MOST_LOOSE);
        }
    }
    out
}

/// How strongly each stream runs at each of `MOMENTS`, from now back.
fn runs(falls: &AreaFalls, seconds: f32, gust: Option<(SandGust, f32)>) -> Vec<[f32; MOMENTS]> {
    let mut out = vec![[0.0; MOMENTS]; falls.streams.len()];
    for moment in 0..MOMENTS {
        let ago = moment as f32 * MOMENT_S;
        let now_calm = calm(&falls.streams, seconds - ago, falls.rhythm_s);
        for (n, (out, stream)) in out.iter_mut().zip(&falls.streams).enumerate() {
            // A stream that carries on another runs as that one did when its
            // sand left the lip.
            let (from, later) = stream.after.unwrap_or((n, 0.0));
            let calm = match stream.after {
                Some(_) => calm(&falls.streams, seconds - ago - later, falls.rhythm_s)[from],
                None => now_calm[n],
            };
            if falls.streams[from].only_shaken || stream.only_shaken {
                continue;
            }
            let at = stream.from.midpoint(stream.to).truncate();
            let blows = gust.map_or(0.0, |(gust, now)| gust.strength(at, now - ago - later));
            out[moment] = (calm + falls.gust * blows).min(1.3);
        }
    }
    out
}

/// The numbers of a stream's shader (`Fall` in `sand_fall.wesl`), in Bevy's
/// space.
#[derive(Clone, Copy, Debug, Default, PartialEq, ShaderType)]
struct FallParams {
    /// w the height of the ground.
    from: Vec4,
    /// w a number that makes this stream differ from the others.
    to: Vec4,
    /// The speed it falls at in the end, how far it spreads on its way, how
    /// much dust it raises, and the clock in seconds.
    look: Vec4,
    /// Linear. w its thickness.
    colour: Vec4,
    way1: Vec4,
    sun1: Vec4,
    way2: Vec4,
    sun2: Vec4,
    /// rgb the soft light, w 1 when the main pass is linear.
    soft: Vec4,
    /// w how many seconds from now the newest of `loose` is.
    lit1: Vec4,
    lit2: Vec4,
    ran: [Vec4; MOMENTS / 4],
    loose: [Vec4; JOLTS / 4],
}

#[derive(Asset, TypePath, AsBindGroup, Clone, Debug)]
struct FallMaterial {
    #[uniform(0)]
    params: FallParams,
}

impl Material for FallMaterial {
    fn vertex_shader() -> ShaderRef {
        ShaderRef::Handle(crate::SHADERS[3].handle())
    }

    fn fragment_shader() -> ShaderRef {
        ShaderRef::Handle(crate::SHADERS[3].handle())
    }

    fn alpha_mode(&self) -> AlphaMode {
        AlphaMode::Premultiplied
    }

    fn enable_prepass() -> bool {
        false
    }

    fn enable_shadows() -> bool {
        false
    }

    fn specialize(
        _: &MaterialPipeline,
        descriptor: &mut RenderPipelineDescriptor,
        layout: &MeshVertexBufferLayoutRef,
        _: MaterialPipelineKey<Self>,
    ) -> Result<(), SpecializedMeshPipelineError> {
        descriptor.vertex.buffers = vec![
            layout
                .0
                .get_layout(&[Mesh::ATTRIBUTE_POSITION.at_shader_location(0)])?,
        ];
        descriptor.primitive.cull_mode = None;
        Ok(())
    }
}

/// A stream's entity, by its number in `AreaFalls::streams`.
#[derive(Component)]
struct FallOf(usize);

fn stand_in(_words: &[&str], entity: Entity, world: &mut World) {
    let material = world
        .resource_mut::<Assets<FallMaterial>>()
        .add(FallMaterial {
            params: FallParams::default(),
        });
    world.entity_mut(entity).insert(MeshMaterial3d(material));
}

pub(crate) struct SandFallPlugin;

impl Plugin for SandFallPlugin {
    fn build(&self, app: &mut App) {
        game_render::extract_gates::gate_material::<FallMaterial>(app);
        game_render::warmup::register_stand_ins(app, WARMUP_KIND, 0, stand_in);
        app.add_plugins(MaterialPlugin::<FallMaterial>::default())
            .init_resource::<GroundShakes>()
            .add_systems(
                Update,
                (
                    spawn
                        .after(SceneSpawn)
                        .before(kjk_game::pipelines::WarmupStart),
                    run.after(spawn).after(SkySet),
                ),
            );
    }
}

fn spawn(
    mut commands: Commands,
    primary: PrimaryScene,
    lighting: Option<Res<LightingMode>>,
    old: Query<Entity, With<FallOf>>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<FallMaterial>>,
    mut spawned: Local<Option<bool>>,
) {
    let Some(scene) = primary.get() else { return };
    let enhanced = lighting.is_some_and(|lighting| lighting.enhanced());
    if !primary.is_changed() && *spawned == Some(enhanced) {
        return;
    }
    *spawned = Some(enhanced);
    for entity in &old {
        commands.entity(entity).try_despawn();
    }
    let (Some(falls), Some(root), true) =
        (scene.builds.get::<AreaFalls>(), primary.root(), enhanced)
    else {
        return;
    };
    let mesh = meshes.add(crate::quads());
    let to_bevy = game_to_bevy();
    for (n, stream) in falls.streams.iter().enumerate() {
        let material = materials.add(FallMaterial {
            params: FallParams {
                from: (to_bevy * stream.from).extend(stream.ground),
                to: (to_bevy * stream.to).extend((hash(n as i32 * 77 + 3) * 997.0).floor()),
                look: Vec4::new(falls.speed, falls.spread_m, falls.dust, 0.0),
                colour: falls.colour.extend(falls.strength * stream.strength),
                lit1: stream.lit[0].extend(0.0),
                lit2: stream.lit[1].extend(0.0),
                ..FallParams::default()
            },
        });
        let room = 1.5 + 2.0 * falls.spread_m;
        let low = stream.from.min(stream.to).with_z(stream.ground) - room;
        let high = stream.from.max(stream.to) + room;
        let middle = low.midpoint(high);
        let part = commands
            .spawn((
                FallOf(n),
                game_render::warmup::WarmupMesh(&[WARMUP_KIND]),
                Mesh3d(mesh.clone()),
                MeshMaterial3d(material),
                Transform::from_translation(middle),
                Aabb::from_min_max(low - middle, high - middle),
                Visibility::Hidden,
                NotShadowCaster,
                NotShadowReceiver,
                Name::new("falling sand"),
            ))
            .id();
        commands.entity(root).add_child(part);
    }
}

/// Hands the clock, the rhythm and the suns now to each stream, and hides the
/// streams that stand still. `KJK_SAND_FALL=off` hides them all, and
/// `KJK_SAND_FALL=on` lets every stream run full.
#[allow(clippy::too_many_arguments)]
fn run(
    now: Res<SkyNow>,
    primary: PrimaryScene,
    lighting: Option<Res<LightingMode>>,
    (gust, shakes): (Option<Res<SandGustNow>>, Res<GroundShakes>),
    cameras: Query<&Msaa, SceneCamera>,
    (time, held): (Res<Time>, Res<console::AnimationTime>),
    mut streams: Query<(&FallOf, &MeshMaterial3d<FallMaterial>, &mut Visibility)>,
    mut materials: ResMut<Assets<FallMaterial>>,
) {
    let Some(scene) = primary.get().filter(|_| !streams.is_empty()) else {
        return;
    };
    let Some(falls) = scene.builds.get::<AreaFalls>() else {
        return;
    };
    let switch = kjk_game::live_env::var("KJK_SAND_FALL");
    let seconds = animation_seconds(&time, &held);
    let mut runs = runs(falls, seconds, gust.and_then(|gust| gust.0));
    // The moments stand still on the clock while it runs on, so that a short
    // jolt keeps its shape on the way down.
    let newest = (seconds / JOLT_S).floor() * JOLT_S + JOLT_S;
    let mut loose = loose(falls, newest, &shakes);
    match switch.as_deref() {
        Some("off") => {
            runs.fill([0.0; MOMENTS]);
            loose.fill([0.0; JOLTS]);
        }
        Some("on") => runs.fill([1.0; MOMENTS]),
        _ => {}
    }
    let [(way1, sun1), (way2, sun2)] = now.suns(Reader::BlownSand).packed();
    let soft = (now.file().and_then(|sky| sky.soft_light))
        .map_or(Vec3::from_array(scene.ambient), |soft| {
            Vec3::from_array(soft.map(|v| v as f32))
        })
        .powf(kjk_game::stored_fill::GAMMA);
    let linear = linear_main_active(lighting.as_deref(), &cameras);
    for (FallOf(n), material, mut visibility) in &mut streams {
        let (Some(ran), Some(loose)) = (runs.get(*n), loose.get(*n)) else {
            continue;
        };
        let shows = ran.iter().chain(loose).any(|ran| *ran > 0.0);
        visibility.set_if_neq(if shows {
            Visibility::Inherited
        } else {
            Visibility::Hidden
        });
        if !shows {
            continue;
        }
        if let Some(mut material) = materials.get_mut(&material.0) {
            let params = &mut material.params;
            params.look.w = seconds;
            (params.way1, params.sun1, params.way2, params.sun2) = (way1, sun1, way2, sun2);
            params.soft = soft.extend(if linear { 1.0 } else { 0.0 });
            params.ran = std::array::from_fn(|row| Vec4::from_slice(&ran[row * 4..]));
            params.loose = std::array::from_fn(|row| Vec4::from_slice(&loose[row * 4..]));
            params.lit1.w = newest - seconds;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_streams_never_all_stop_and_never_all_run_full() {
        for count in 2..=6 {
            let mut stopped = vec![false; count];
            for tenth in 0..20_000 {
                let runs = rhythm(count, tenth as f32 * 0.1, 17.0);
                let most = runs.iter().copied().fold(0.0, f32::max);
                let least = runs.iter().copied().fold(1.0, f32::min);
                assert!(most >= LEAST_OF_ALL - 0.001, "all stopped at {tenth}");
                assert!(least <= MOST_OF_ALL + 0.001, "all full at {tenth}");
                for (stopped, run) in stopped.iter_mut().zip(&runs) {
                    *stopped |= *run <= 0.0;
                }
            }
            assert!(
                stopped.iter().all(|stopped| *stopped),
                "{count}: one never stops"
            );
        }
    }

    fn stream(only_shaken: bool) -> Stream {
        Stream {
            from: Vec3::new(0.0, 0.0, 10.0),
            to: Vec3::new(1.0, 0.0, 10.0),
            ground: 0.0,
            strength: 1.0,
            only_shaken,
            after: None,
            lit: [Vec3::ONE; 2],
        }
    }

    fn falls(streams: Vec<Stream>) -> AreaFalls {
        AreaFalls {
            streams,
            colour: Vec3::ONE,
            strength: 1.0,
            rhythm_s: 17.0,
            gust: 0.6,
            shake: 1.0,
            speed: 5.0,
            spread_m: 0.35,
            dust: 1.0,
        }
    }

    #[test]
    fn a_dry_crack_stands_still_and_leaves_the_others_their_rhythm() {
        let without = falls(vec![stream(false); 3]);
        let with = falls(vec![
            stream(true),
            stream(false),
            stream(false),
            stream(false),
        ]);
        for second in 0..200 {
            let without = runs(&without, second as f32, None);
            let with = runs(&with, second as f32, None);
            assert_eq!(with[0], [0.0; MOMENTS]);
            assert_eq!(with[1..], without[..]);
        }
    }

    #[test]
    fn a_shake_brings_down_a_burst_that_thins_out() {
        let falls = falls(vec![stream(true)]);
        let most = |strength: f32, away: f32| {
            let mut shakes = GroundShakes::default();
            let at = Vec3::new(away, 0.0, 10.0);
            shakes.shake(
                Shake {
                    at,
                    strength,
                    reach_m: 35.0,
                    lasts_s: 0.3,
                },
                10.0,
            );
            // Nothing is loose before the jolt or right with it.
            assert_eq!(loose(&falls, 10.05, &shakes)[0], [0.0; JOLTS]);
            let run = loose(&falls, 14.0, &shakes)[0];
            assert!(run[0] < 0.05, "still runs after 4 s: {}", run[0]);
            run.into_iter().fold(0.0, f32::max)
        };
        assert_eq!(
            loose(&falls, 10.0, &GroundShakes::default())[0],
            [0.0; JOLTS]
        );
        let [near, far, weak, gone] = [
            most(1.0, 2.0),
            most(1.0, 20.0),
            most(0.3, 2.0),
            most(1.0, 40.0),
        ];
        assert!(near > 0.7 && near > 1.8 * far && near > 2.5 * weak);
        assert!(far > 0.1 && weak > 0.1 && gone == 0.0);
    }

    #[test]
    fn a_stream_swells_and_thins_without_a_jump() {
        let mut before = rhythm(4, 0.0, 17.0);
        for step in 1..60_000 {
            let now = rhythm(4, step as f32 / 60.0, 17.0);
            for (a, b) in before.iter().zip(&now) {
                assert!((a - b).abs() < 0.05, "a jump at {step}");
            }
            before = now;
        }
    }
}
