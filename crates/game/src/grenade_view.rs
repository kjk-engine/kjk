//! A grenade drawn from throw to burst (`docs/COMBAT.md`, "Grenades"):
//!
//! - **Its model**: the kind's `spells.2da` `projmodel` (`w_fraggren_001`,
//!   `w_thermdet_001`, …), read off the frame, spawned when it is thrown
//!   and gone when it bursts, where the sim has it at the moment drawn. It
//!   leaves the thrower's right hand as drawn and closes on its way over
//!   `LAUNCH_MS` (the arm comes over as the sim throws it, `acting::Throw`).
//!   In flight it tumbles about the level axis across its way, at most
//!   `SPIN` turns a second, rolling slower; at rest it lies as it fell, on
//!   the floor its box rests on.
//! - **Its fuse**: JA's thermal detonator's glow (`thermal_w_2`: its glow
//!   stage `rgbGen wave sin 0.6 0.4 0 3`, three pulses a second, yellow) as
//!   a sprite on it, pulsing three times as fast over the last half second,
//!   from JA's warning on (the quickening is ours).
//!
//! What it sounds is `power_fx`'s.

use std::collections::BTreeMap;
use std::sync::Arc;

use asset_ja::fx::sprite_particle;
use bevy::ecs::system::StaticSystemParam;
use bevy::prelude::*;
use bevy::tasks::AsyncComputeTaskPool;
use bevy::transform::helper::TransformHelper;
use sim::combat::{Location, Missile, grenades};
use sim::{SimId, Snapshot};

use crate::cast::Hitboxes;
use crate::fight_effects::Added;
use crate::fx_model::{Spawned, Spawning};
use crate::heat_haze::HeatHazeMaterial;
use crate::left_scenes::TakenAlong;
use crate::lifecycle::Installer;
use crate::lifecycle_view::SceneCamera;
use crate::model_spawn::{Batch, SpawnModels};
use crate::scene::{PrimaryScene, RenderOrigin, SceneRoot, game_to_bevy, to_game_world};
use crate::script_fx::{Loaded, Read, ask_for, read};
use crate::sim_host::{PresentedSnapshot, SceneSwap, view_ms};

const UNIT: f32 = collision::UNIT;
/// How long a grenade takes from the hand to its own way (ms).
const LAUNCH_MS: f32 = 120.0;
/// The most a grenade turns in flight (turns a second), and its rolling
/// radius (metres: the models' half width).
const SPIN: f32 = 2.0;
const RADIUS_M: f32 = 0.05;
/// JA's thermal glow: its pulses a second, and over the last half second
/// (`WARNING_MS` before the burst, as JA's `warning` sounds) three times
/// as many; its brightness `BASE ± SWING`.
const PULSES: f32 = 3.0;
const WARNING_PULSES: f32 = 9.0;
pub const WARNING_MS: u64 = 500;
const BASE: f32 = 0.6;
const SWING: f32 = 0.4;
/// The glow sprite: JA's yellow glow, this wide (units) and drawn at
/// these colours (yellow, as JA's thermal glow texture).
const GLOW: &str = "gfx/effects/sabers/yellow_glow";
const GLOW_SIZE: f32 = 10.0;
/// How wide the glow is on a grenade in the hand of the body looked
/// through (units). The grenade is held 0.4 m from the eye there, where a
/// glow of `GLOW_SIZE` covered a third of the screen in yellow.
const GLOW_IN_HAND: f32 = 3.0;
/// How long the glow takes to come on once a grenade is primed (ms).
const GLOW_ON_MS: f32 = 80.0;
/// How much brighter and wider the glow is at the moment a grenade is
/// primed, and how long that flash takes to fade (ms, the time constant).
/// The flash marks the switch going on.
const GLOW_FLASH: (f32, f32) = (1.6, 150.0);

/// The shaders this draws with that no effect file names.
pub const SHADERS: &[&str] = &[GLOW];

pub struct GrenadeViewPlugin<H>(std::marker::PhantomData<fn() -> H>);

impl<H> Default for GrenadeViewPlugin<H> {
    fn default() -> Self {
        GrenadeViewPlugin(std::marker::PhantomData)
    }
}

impl<H: crate::model_spawn::RenderHub> Plugin for GrenadeViewPlugin<H> {
    fn build(&self, app: &mut App) {
        app.add_systems(
            PostUpdate,
            draw::<H>
                .run_if(resource_exists::<GrenadeView>)
                .run_if(resource_exists::<PresentedSnapshot>)
                .after(crate::play_view::Drawn)
                .before(bevy::transform::TransformSystems::Propagate),
        );
    }
}

/// A grenade drawn: its model, who threw it and when, its turn, and the
/// frames it has stood (its entities stand from the second).
struct Live {
    spawned: Spawned,
    owner: SimId,
    thrown: u64,
    turn: Quat,
    drawn_ms: f32,
    frames: u32,
}

/// The view's state, put in with a session (`install`).
#[derive(Resource)]
pub struct GrenadeView {
    installer: Option<Arc<Installer>>,
    /// The scene swap its models belong to.
    generation: u32,
    /// `spells.2da` `projmodel` by grenade row.
    table: Option<Loaded<BTreeMap<u16, String>>>,
    models: BTreeMap<String, Loaded<Read>>,
    live: BTreeMap<SimId, Live>,
    /// Each readied grenade in its holder's right hand, by holder: its model
    /// and its row.
    held: BTreeMap<SimId, (Spawned, u16)>,
    /// The grenades drawn in this scene: by whom, when thrown (`dump`).
    drawn: Vec<(SimId, u64)>,
}

/// A session's grenades, their models read from `installer`.
pub fn install(world: &mut World, installer: Option<Arc<Installer>>) {
    world.insert_resource(GrenadeView {
        installer,
        generation: 0,
        table: None,
        models: BTreeMap::new(),
        live: BTreeMap::new(),
        held: BTreeMap::new(),
        drawn: Vec::new(),
    });
}

pub(crate) fn uninstall(world: &mut World) {
    world.remove_resource::<GrenadeView>();
}

/// The grenade rows' `projmodel`, read for `module`.
pub(crate) fn table(installer: &Installer, module: &str) -> BTreeMap<u16, String> {
    let Some(spells) = installer
        .resolver_of_place(module)
        .ok()
        .and_then(|resolver| resolver.two_da("spells"))
    else {
        return BTreeMap::new();
    };
    (0..spells.cells.len())
        .filter_map(|row| {
            let row16 = u16::try_from(row).ok()?;
            grenades::is_grenade(row16).then_some(())?;
            let model = spells.resref(row, "projmodel")?;
            Some((row16, model))
        })
        .collect()
}

/// The grenades in `snapshot`, by id.
fn lobs(snapshot: &Snapshot) -> BTreeMap<SimId, Missile> {
    snapshot
        .entities
        .iter()
        .filter_map(|e| Some((e.id, e.missile.filter(|m| m.lob.is_some())?)))
        .collect()
}

/// How bright the glow is `since` ms after the throw (0 to 1).
fn glow(since: u64) -> f32 {
    let warning = grenades::FUSE_MS - WARNING_MS;
    let seconds = |ms: u64| ms as f32 / 1000.0;
    let pulses = if since < warning {
        PULSES * seconds(since)
    } else {
        PULSES * seconds(warning) + WARNING_PULSES * seconds(since - warning)
    };
    BASE + SWING * (std::f32::consts::TAU * pulses).sin()
}

/// The fuse's glow (`GLOW`) at `centre` (game units), `bright` (0 to 1)
/// and `size` units wide, drawn a little toward the `eye`, so the floor a
/// grenade lies on and the hand that holds one do not cut it.
fn glow_sprite(
    centre: Vec3,
    eye: Option<Vec3>,
    (bright, size): (f32, f32),
    now: f32,
) -> asset_ja::fx::Spawned {
    let toward = eye.map_or(Vec3::ZERO, |eye| (eye - centre).normalize_or_zero());
    asset_ja::fx::Spawned {
        rgb_start: Vec3::splat(bright),
        rgb_end: Vec3::splat(bright),
        ..sprite_particle(
            centre + toward * size * 0.5,
            (size, size),
            (1.0, 1.0),
            now,
            0.0,
            GLOW,
            asset_ja::fx::Flags::NONE,
        )
    }
}

/// A grenade's model `read` spawned hidden under the scene's `root`, lit as
/// the `scene`'s area is; none while the model could not be read.
fn spawn_model(
    read: &Read,
    (models, hazes): (&mut dyn SpawnModels, &mut Assets<HeatHazeMaterial>),
    (scene, root, seed): (&crate::viewer::LoadedScene, Entity, u32),
    commands: &mut Commands,
) -> Option<Spawned> {
    let (model, textures) = read.as_ref()?;
    let mut spawning = Spawning {
        spawner: models.spawner(
            (textures, Some(&scene.images)),
            scene.area_light(),
            Batch::default(),
        ),
        hazes,
        textures,
        lit: scene.lit,
        root,
        seed,
        commands,
    };
    Some(spawning.spawn(model.copy(), true))
}

/// The grenade each character holds in its right hand in `snapshot` (either
/// readied on the action bar or currently charging a throw, including NPCs):
/// its `spells.2da` row and since when (sim ms) its throw is charged, if it is.
fn readied(snapshot: &Snapshot, level: &sim::Level) -> BTreeMap<SimId, (u16, Option<u64>)> {
    use sim::combat::items::{Readied, Shelf};
    snapshot
        .entities
        .iter()
        .filter_map(|entity| {
            let fighter = entity.fighter.as_ref()?;
            let holding =
                fighter.pack.readied == Readied::On || fighter.pack.charging_from.is_some();
            if !fighter.alive() || !holding {
                return None;
            }
            let row = fighter
                .pack
                .queued
                .filter(|&row| grenades::is_grenade(row))
                .or_else(|| {
                    let sheet = crate::cast::worn_sheet(snapshot, entity, level);
                    fighter
                        .pack
                        .keyed(&sheet, Shelf::Grenade, snapshot.time_ms)
                        .map(|(_, kind)| kind.row)
                })?;
            Some((entity.id, (row, fighter.pack.charging_from)))
        })
        .collect()
}

#[allow(clippy::too_many_arguments, clippy::type_complexity)]
fn draw<H: crate::model_spawn::RenderHub>(
    view: ResMut<GrenadeView>,
    presented: Res<PresentedSnapshot>,
    swap: Res<SceneSwap>,
    primary: PrimaryScene,
    hitboxes: Option<Res<Hitboxes>>,
    roots: Query<Entity, With<SceneRoot>>,
    mut models: StaticSystemParam<H::Models>,
    hazes: ResMut<Assets<HeatHazeMaterial>>,
    posing: ParamSet<(TransformHelper, Query<&mut Transform>)>,
    cameras_looked_shot: (
        Query<&GlobalTransform, SceneCamera>,
        Option<Res<crate::first_person::Eyes>>,
        Option<Res<crate::play_view::ShotTaken>>,
        Option<Res<RenderOrigin>>,
    ),
    visibility: Query<&mut Visibility>,
    added_facts_dump_due: (
        ResMut<Added>,
        ResMut<console::DumpFacts>,
        Res<console::DumpDue>,
    ),
    commands: Commands,
) {
    let models = <H::Models as crate::model_spawn::ModelsParam>::models(&mut models);
    draw_with(
        view,
        presented,
        swap,
        primary,
        hitboxes,
        roots,
        models,
        hazes,
        posing,
        cameras_looked_shot,
        visibility,
        added_facts_dump_due,
        commands,
    )
}

#[allow(clippy::too_many_arguments, clippy::type_complexity)]
fn draw_with(
    mut view: ResMut<GrenadeView>,
    presented: Res<PresentedSnapshot>,
    swap: Res<SceneSwap>,
    primary: PrimaryScene,
    hitboxes: Option<Res<Hitboxes>>,
    roots: Query<Entity, With<SceneRoot>>,
    models: &mut dyn crate::model_spawn::SpawnModels,
    mut hazes: ResMut<Assets<HeatHazeMaterial>>,
    mut posing: ParamSet<(TransformHelper, Query<&mut Transform>)>,
    (cameras, looked, shot, origin): (
        Query<&GlobalTransform, SceneCamera>,
        Option<Res<crate::first_person::Eyes>>,
        Option<Res<crate::play_view::ShotTaken>>,
        Option<Res<RenderOrigin>>,
    ),
    mut visibility: Query<&mut Visibility>,
    (mut added, mut facts, dump_due): (
        ResMut<Added>,
        ResMut<console::DumpFacts>,
        Res<console::DumpDue>,
    ),
    mut commands: Commands,
) {
    let view = &mut *view;
    if let Some(step) = swap.step_since(view.generation)
        && let Some((root, cell)) = roots.iter().next().zip(primary.cell())
    {
        view.generation = swap.generation;
        let along = TakenAlong::new(step, (root, cell), None);
        let (_, turn, _) = along.by.to_scale_rotation_translation();
        for live in view.live.values_mut() {
            live.spawned.go_on(&along, &mut commands);
            live.turn = turn * live.turn;
        }
        for (spawned, _) in view.held.values_mut() {
            spawned.go_on(&along, &mut commands);
        }
    }
    if swap.generation != view.generation {
        view.generation = swap.generation;
        view.table = None;
        crate::stream_loader::drop_off_thread(std::mem::take(&mut view.models));
        // Their entities went with the old scene.
        view.live.clear();
        view.held.clear();
        view.drawn.clear();
    }
    let Some(installer) = view.installer.clone() else {
        return;
    };
    let (previous, current) = (presented.0.previous(), presented.0.current());
    let flying = lobs(current);
    let gone: Vec<SimId> = view
        .live
        .keys()
        .filter(|id| !flying.contains_key(id))
        .copied()
        .collect();
    for id in gone {
        if let Some(live) = view.live.remove(&id) {
            live.spawned.despawn(&mut commands);
        }
    }
    let module = swap.level.resources().to_string();
    let table = view.table.get_or_insert_with(|| {
        let (installer, module) = (installer.clone(), module.clone());
        Loaded::Loading(
            AsyncComputeTaskPool::get().spawn(async move { table(&installer, &module) }),
        )
    });
    let Some(table) = table.poll() else {
        return;
    };
    let model_of = |missile: &Missile| table.get(&missile.lob?.row);
    // Every kind's model read with the scene, ready for the first throw.
    if view.models.len() < table.len() {
        let names = table.values().cloned().collect();
        ask_for(&mut view.models, names, (&installer, &module), read);
    }
    for model in view.models.values_mut() {
        model.poll();
    }
    let Some(root) = roots.iter().next() else {
        return;
    };
    let Some(scene) = primary.get() else {
        return;
    };
    for (&id, missile) in &flying {
        if view.live.contains_key(&id) {
            continue;
        }
        let Some(Loaded::Ready(read)) = model_of(missile).and_then(|name| view.models.get(name))
        else {
            continue;
        };
        let place = (scene, root, id.0 | 1);
        let Some(spawned) = spawn_model(read, (&mut *models, &mut hazes), place, &mut commands)
        else {
            continue;
        };
        // A held scene's lob bursts as it lands, short of the fuse.
        let thrown = if missile.scripted {
            missile.from_ms
        } else {
            missile.until_ms.saturating_sub(grenades::FUSE_MS)
        };
        view.drawn.push((missile.owner, thrown));
        view.live.insert(
            id,
            Live {
                spawned,
                owner: missile.owner,
                thrown,
                turn: Quat::IDENTITY,
                drawn_ms: thrown as f32,
                frames: 0,
            },
        );
    }
    // Each readied grenade in its holder's right hand, as the kind its
    // grenade slot uses now; another kind picked takes its place.
    let readied = readied(current, &swap.level);
    let dropped: Vec<SimId> = (view.held.iter())
        .filter(|(id, (_, row))| readied.get(id).is_none_or(|(now, _)| now != row))
        .map(|(id, _)| *id)
        .collect();
    for id in dropped {
        if let Some((spawned, _)) = view.held.remove(&id) {
            spawned.despawn(&mut commands);
        }
    }
    for (&id, &(row, _)) in &readied {
        if view.held.contains_key(&id) {
            continue;
        }
        let Some(Loaded::Ready(read)) = table.get(&row).and_then(|name| view.models.get(name))
        else {
            continue;
        };
        let place = (scene, root, id.0 | 1);
        if let Some(spawned) = spawn_model(read, (&mut *models, &mut hazes), place, &mut commands) {
            view.held.insert(id, (spawned, row));
        }
    }
    let now = view_ms(&presented.0) as f32;
    let origin_ref = origin.as_deref();
    // Where each holder's right hand is drawn and how it turns (game
    // metres), for the grenades readied.
    let holding: BTreeMap<SimId, (Vec3, Quat)> = {
        let helper = posing.p0();
        view.held
            .keys()
            .filter_map(|owner| {
                let spots = hitboxes.as_ref()?.0.get(owner)?;
                let hand = spots[Location::HandRight as usize]?;
                let global = helper.compute_global_transform(hand).ok()?;
                let to_game = game_to_bevy().inverse();
                Some((
                    *owner,
                    (
                        to_game_world(global.translation(), origin_ref),
                        to_game * global.rotation(),
                    ),
                ))
            })
            .collect()
    };
    // Where each thrower's right hand is drawn (game metres).
    let hands: BTreeMap<SimId, Vec3> = {
        let helper = posing.p0();
        view.live
            .values()
            .filter(|live| now - (live.thrown as f32) < LAUNCH_MS)
            .filter_map(|live| {
                let spots = hitboxes.as_ref()?.0.get(&live.owner)?;
                let hand = spots[Location::HandRight as usize]?;
                let global = helper.compute_global_transform(hand).ok()?;
                Some((live.owner, to_game_world(global.translation(), origin_ref)))
            })
            .collect()
    };
    // The grenade hand of the body looked through (`ShotTaken::grenade_shown`,
    // keyed by owner `SimId` so stale state never leaks across party switches
    // or non-retargeted bodies), and where its grip node is drawn.
    let looked = looked.and_then(|eyes| eyes.0);
    let seen = looked.and_then(|me| {
        let (owner, seen) = shot.as_ref()?.grenade_shown?;
        (owner == me).then_some(seen)
    });
    let gripped: Option<(Vec3, Quat)> = seen.and_then(|seen| {
        let global = posing.p0().compute_global_transform(seen.hook?).ok()?;
        let to_game = game_to_bevy().inverse();
        Some((
            to_game_world(global.translation(), origin_ref),
            to_game * global.rotation(),
        ))
    });
    let earlier = lobs(previous);
    // Where the camera is (game units).
    let eye = cameras
        .iter()
        .next()
        .map(|camera| to_game_world(camera.translation(), origin_ref) / UNIT);
    let mut transforms = posing.p1();
    // A readied grenade is unlit in the hand. It glows yellow from the
    // moment it is primed (`grenades::primed`), as it glows in flight. The
    // player looked through holds the readied grenade up before the eyes,
    // as Jedi Academy's first person holds its thermal detonator
    // (`cast::grenade_aim`). The grenade is drawn on the node of that hand
    // that holds a weapon's grip (`cast::GrenadeSeen::on_hand`), so the two
    // move as one. While the hand is empty after a throw, no grenade is
    // drawn. Along the body's own view, not the free look's: the hand holds
    // it there as the head turns away.
    let held_view = shot.as_ref().and_then(|shot| shot.held_view);
    let before_eyes = shot
        .as_ref()
        .and_then(|shot| shot.shot)
        .map(|(place, angles, _)| {
            let angles = held_view.unwrap_or(angles);
            let (forward, right, up) = sim::math::angle_vectors(angles);
            (
                Vec3::from_array(place),
                Vec3::from_array(forward),
                Vec3::from_array(right),
                Vec3::from_array(up),
                angles,
            )
        });
    for (owner, (spawned, _)) in &view.held {
        let in_hand = holding.get(owner).copied();
        let own = seen.filter(|_| looked == Some(*owner));
        if own.is_some_and(|own| !own.in_hand) {
            if let Ok(mut shown) = visibility.get_mut(spawned.root) {
                *shown = Visibility::Hidden;
            }
            continue;
        }
        // On the hand's grip node, or where the hand was asked to hold if
        // the node is not known.
        let before = own.and_then(|own| {
            gripped.map(|grip| own.on_hand(grip)).or_else(|| {
                let (eyes, forward, right, up, angles) = before_eyes?;
                Some(own.before_eyes(eyes, [forward, right, up], angles))
            })
        });
        let Some((at, turn)) = before.or(in_hand) else {
            continue;
        };
        if let Ok(mut transform) = transforms.get_mut(spawned.root) {
            *transform = Transform::from_translation(at).with_rotation(turn);
        }
        if let Ok(mut seen) = visibility.get_mut(spawned.root) {
            *seen = Visibility::Inherited;
        }
        if let Some(Some(from)) = readied.get(owner).map(|(_, charging)| *charging) {
            let held = (now.max(0.0) as u64).saturating_sub(from);
            if grenades::primed(held) {
                let since = held - grenades::PRIME_MS;
                let on = (since as f32 / GLOW_ON_MS).min(1.0);
                // The glow flashes as the switch goes on, and settles.
                let (more, fades) = GLOW_FLASH;
                let flash = 1.0 + (more - 1.0) * (-(since as f32) / fades).exp();
                // In the hand of the body looked through the glow is
                // small, so it does not cover the view.
                let size = if own.is_some() {
                    GLOW_IN_HAND
                } else {
                    GLOW_SIZE
                };
                let bright = (glow(since) * on * flash).min(1.0);
                added
                    .0
                    .push(glow_sprite(at / UNIT, eye, (bright, size * flash), now));
            }
        }
    }
    let mut shown = Vec::new();
    for (id, live) in &mut view.live {
        let Some(missile) = flying.get(id) else {
            continue;
        };
        // Drawn before its last bounce: the way it had.
        let missile = match earlier.get(id) {
            Some(before) if now < missile.from_ms as f32 => before,
            _ => missile,
        };
        let ms = now.max(0.0) as u64;
        let resting = missile.lob.is_some_and(|lob| lob.resting);
        let mut at = Vec3::from_array(missile.at(ms)) * UNIT;
        if resting {
            at.z -= grenades::HALF_SIZE * UNIT + live.spawned.model.floor;
        }
        let since = now - live.thrown as f32;
        // The body looked through carries its grenade forward in its hand
        // for the whip of the throw (`cast::GRENADE_WHIP_MS`), and the
        // grenade leaves the hand from there.
        let carried = gripped
            .zip(seen)
            .filter(|_| looked == Some(live.owner))
            .map(|(grip, seen)| seen.on_hand(grip));
        // The glow grows from the hand's small one to its own size as the
        // grenade leaves the hand of the body looked through.
        let mut glow_size = GLOW_SIZE;
        let mut in_whip = false;
        if let Some((hand, hand_turn)) = carried {
            let whip = crate::cast::GRENADE_WHIP_MS as f32;
            let f = ((since - whip) / LAUNCH_MS).clamp(0.0, 1.0);
            at = hand.lerp(at, f * f * (3.0 - 2.0 * f));
            glow_size = GLOW_IN_HAND + (GLOW_SIZE - GLOW_IN_HAND) * f;
            if f <= 0.0 {
                live.turn = hand_turn;
                in_whip = true;
            }
        } else if let Some(hand) = hands.get(&live.owner) {
            let f = (since / LAUNCH_MS).clamp(0.0, 1.0);
            at = hand.lerp(at, f * f * (3.0 - 2.0 * f));
        }
        // A wrist launcher's shot (`grenades::homing`) flies nose first (a
        // KOTOR model's +Y) and has no fuse to glow; a thrown grenade
        // tumbles once it leaves the hand, rolled along its way at most `SPIN`.
        let homing = missile.lob.is_some_and(|lob| grenades::homing(lob.row));
        let dt = ((now - live.drawn_ms) / 1000.0).clamp(0.0, 0.1);
        live.drawn_ms = now;
        let velocity = Vec3::from_array(missile.velocity_at(ms));
        let way = Vec3::new(velocity.x, velocity.y, 0.0) * UNIT;
        if homing && let Some(nose) = velocity.try_normalize() {
            live.turn = Quat::from_rotation_arc(Vec3::Y, nose);
        } else if !in_whip
            && !resting
            && let Some(axis) = Vec3::Z.cross(way).try_normalize()
        {
            let rate = (way.length() / RADIUS_M).min(SPIN * std::f32::consts::TAU);
            live.turn = (Quat::from_axis_angle(axis, rate * dt) * live.turn).normalize();
        }
        if let Ok(mut transform) = transforms.get_mut(live.spawned.root) {
            *transform = Transform::from_translation(at).with_rotation(live.turn);
        }
        live.frames += 1;
        if let Ok(mut seen) = visibility.get_mut(live.spawned.root) {
            *seen = if live.frames > 1 {
                Visibility::Inherited
            } else {
                Visibility::Hidden
            };
        }
        let bright = glow(since.max(0.0) as u64);
        if !homing {
            added
                .0
                .push(glow_sprite(at / UNIT, eye, (bright, glow_size), now));
        }
        if !dump_due.0 {
            continue;
        }
        shown.push(serde_json::json!({
            "id": id.0,
            "model": live.spawned.model.placed.ir.name,
            "at_m": at.to_array(),
            "resting": resting,
            "glow": bright,
            "from_hand": hands.contains_key(&live.owner),
        }));
    }
    if dump_due.0 {
        facts.0.insert(
            "grenades".into(),
            serde_json::json!({
                "models": view.models.keys().collect::<Vec<_>>(),
                "live": shown,
                "drawn": view.drawn.iter().map(|(by, at)| (by.0, at)).collect::<Vec<_>>(),
                "readied": readied.iter().map(|(by, (row, charging))| (by.0, row, charging)).collect::<Vec<_>>(),
                "held": view.held.iter().map(|(by, (_, row))| (by.0, row, holding.get(by).map(|(at, _)| at.to_array()))).collect::<Vec<_>>(),
            }),
        );
    }
}
