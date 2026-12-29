//! The light behind engines and boosters, and the other effects of parts.
//!
//! A part names its effects in the field `vfx`, each for a moment. The effect [`TRAIL`] is a streak
//! of light of kjk with the colour of the part. Every other name is an effect model of the game or
//! of a mod, whose particles move as long as the moment lasts. The effects follow from the parts and
//! the controls of a craft, which every player has, so nothing about them is sent.

use std::collections::BTreeMap;

use asset_odyssey::texture::TextureIr;
use bevy::ecs::system::StaticSystemParam;
use bevy::prelude::*;
use bevy::tasks::{AsyncComputeTaskPool, Task, block_on, poll_once};
use kjk_game::fx_model::{self, Drawing, Model, Spawned, Spawning};
use kjk_game::heat_haze::HeatHazeMaterial;
use kjk_game::hud_api::{
    Cockpit, DrawnCraft, DrawnCrafts, OwnView, PresentedSnapshot, SceneCamera, SceneSwap,
};
use kjk_game::model_spawn::{Batch, LooksParam, ModelsParam, RenderHub};
use kjk_game::scene::{PrimaryScene, RenderOrigin, SceneEntity, game_to_bevy, to_bevy_exact};
use kjk_game::ship_sounds::{boosts, work};
use sim::craft::{CraftState, FittedPart};
use sim::{InternId, SimId};
use vehicle_api::{BOOST_TRAIL, ENGINE_TRAIL, Effect, PartDef, VehicleCatalog, VehicleDef};

use crate::shots::Look;

/// The name of kjk's own streak of light.
const TRAIL: &str = "trail";

/// The colour of a streak whose part has none.
const LIGHT: [f32; 3] = [0.45, 0.7, 1.0];

/// How long and how wide a streak is, in sizes of its part. The first number of the length is for
/// an engine that hardly works, and the second one comes on top at full work.
const LONG: [f32; 2] = [2.0, 8.0];
const WIDE: f32 = 0.7;

/// Half the size of a part whose hardpoint has no box, in metres for each size of the part.
const HALF_M: f32 = 0.15;

/// No effect of a part is drawn farther away than this, in metres.
const FAR_M: f32 = 1_500.0;

/// A copy of an effect model that nobody needed for so long is gone, in seconds. Its last particles
/// live no longer.
const LEFT_S: f32 = 4.0;

/// One effect of a part of a craft: the craft, the hardpoint, the moment and the name of the
/// effect. A part that is changed in flight can have another effect for the same moment.
type Key = (SimId, InternId, &'static str, InternId);

/// An effect model that is read beside the frame.
enum Source {
    Loading(Task<Option<Ready>>),
    Ready(Option<Box<Ready>>),
}

struct Ready {
    model: Model,
    textures: BTreeMap<String, TextureIr>,
}

/// A copy of an effect model.
struct Shown {
    spawned: Spawned,
    /// How long it has not been needed.
    left_s: f32,
}

/// What is drawn of the effects.
#[derive(Resource, Default)]
pub struct Trails {
    /// The scene that the models belong to.
    generation: u32,
    /// What the models hang from. It has the axes of the game, and its middle is the render
    /// origin.
    space: Option<Entity>,
    /// The streaks, by their colours.
    streaks: BTreeMap<[u8; 3], Look>,
    sources: BTreeMap<String, Source>,
    copies: BTreeMap<Key, Shown>,
    seed: u32,
}

/// An effect of this frame.
struct Wanted<'c> {
    key: Key,
    name: &'c str,
    colour: [f32; 3],
    /// Where the part is, how it is turned and how large it is, seen from its craft.
    place: Transform,
    /// How hard the engine works, from 0 to 1.
    work: f32,
}

/// How hard the part `fitted` of a craft works at `moment`, from 0 to 1. There is nothing to draw
/// at 0.
fn works(moment: &str, state: &CraftState, (fitted, part): (&FittedPart, &PartDef)) -> f32 {
    let Some(body) = &state.body else {
        return 0.0;
    };
    let lasts = part.active.filter(|active| active.lasts(fitted));
    let is_on = match moment {
        ENGINE_TRAIL => body.control.translate[0] > 0 || body.control.throttle > 0,
        BOOST_TRAIL => {
            boosts(body) || lasts.is_some_and(|active| active.effect == Effect::AfterburnerBurst)
        }
        _ => lasts.is_some(),
    };
    match (is_on, moment) {
        (false, _) => 0.0,
        (true, ENGINE_TRAIL) => work(state, body).max(0.05),
        (true, _) => 1.0,
    }
}

/// The effects of the parts of a craft now.
fn effects<'c>(
    catalog: &'c VehicleCatalog,
    vehicle: &VehicleDef,
    (id, state): (SimId, &CraftState),
) -> Vec<Wanted<'c>> {
    let Some(systems) = state.systems.as_ref() else {
        return Vec::new();
    };
    let mut found = Vec::new();
    for fitted in &systems.parts {
        let part = catalog.part(fitted.part);
        let Some(part) = part.filter(|part| !part.record.vfx.is_empty()) else {
            continue;
        };
        if !fitted.on || fitted.hot || fitted.integrity == 0 {
            continue;
        }
        let mut places = vehicle.hardpoints.iter();
        let Some(place) = places.find(|place| place.id == fitted.hardpoint) else {
            continue;
        };
        let along = Vec3::from_array(place.along());
        let half = (place.record.half).map_or(HALF_M * f32::from(part.record.size), |half| {
            half[1].min(half[2])
        });
        for (moment, name) in &part.record.vfx {
            let moment = match moment.as_str() {
                ENGINE_TRAIL => ENGINE_TRAIL,
                BOOST_TRAIL => BOOST_TRAIL,
                _ => "active",
            };
            let work = works(moment, state, (fitted, part));
            if work > 0.0 {
                found.push(Wanted {
                    key: (id, place.id, moment, InternId::of(name)),
                    name,
                    colour: part.record.glow.unwrap_or(LIGHT),
                    place: Transform::from_translation(Vec3::from_array(place.record.at))
                        .with_rotation(Quat::from_rotation_arc(Vec3::X, along))
                        .with_scale(Vec3::splat(half)),
                    work,
                });
            }
        }
    }
    found
}

impl Wanted<'_> {
    /// Where the streak behind the part is, seen from the craft. The model of a streak is 1 m long
    /// and lies along its X axis.
    fn streak(&self) -> Transform {
        let half = self.place.scale.x;
        let long = half * (LONG[0] + LONG[1] * self.work);
        let back = self.place.rotation * Vec3::NEG_X;
        Transform::from_translation(self.place.translation + back * long / 2.0)
            .with_rotation(self.place.rotation)
            .with_scale(Vec3::new(long, half * WIDE, half * WIDE))
    }

    /// Where an effect model is, seen from the craft. The front of the games' models is their Y
    /// axis, and an effect looks to the rear.
    fn behind(&self) -> Transform {
        Transform::from_translation(self.place.translation)
            .with_rotation(self.place.rotation * Quat::from_rotation_z(std::f32::consts::FRAC_PI_2))
    }
}

/// Where a craft is, seen from the render origin.
fn place_of(craft: &DrawnCraft, origin: Option<&RenderOrigin>) -> Transform {
    let at = game_to_bevy().inverse() * to_bevy_exact(craft.exact, origin);
    Transform::from_translation(at).with_rotation(craft.rot)
}

/// Draws the effects of this frame.
#[allow(clippy::too_many_arguments)]
pub fn draw<H: RenderHub>(
    mut trails: ResMut<Trails>,
    (presented, joined, crafts, swap): (
        Res<PresentedSnapshot>,
        Option<Res<OwnView>>,
        Res<DrawnCrafts>,
        Res<SceneSwap>,
    ),
    (cockpit, time): (Res<Cockpit>, Res<Time>),
    primary: PrimaryScene,
    (cameras, origin): (
        Query<&GlobalTransform, SceneCamera>,
        Option<Res<RenderOrigin>>,
    ),
    mut transforms: Query<(&mut Transform, &mut Visibility)>,
    mut models: StaticSystemParam<H::Models>,
    mut hazes: ResMut<Assets<HeatHazeMaterial>>,
    mut commands: Commands,
) {
    let trails = &mut *trails;
    if swap.generation != trails.generation
        || (trails.space).is_some_and(|space| !transforms.contains(space))
    {
        let last = std::mem::take(trails);
        trails.generation = swap.generation;
        let streaks = last.streaks.values().flat_map(Look::roots);
        let copies = (last.copies.values())
            .flat_map(|copy| {
                let sprays = copy.spawned.sprays.iter().map(|spray| spray.entity);
                std::iter::once(copy.spawned.root).chain(sprays)
            })
            .collect::<Vec<_>>();
        for entity in streaks.chain(copies).chain(last.space) {
            // A scene that went took its models with it.
            commands.entity(entity).try_despawn();
        }
    }
    let catalog = swap.level.vehicles();
    let camera = cameras.iter().next();
    let eye = camera.map(|camera| game_to_bevy().inverse() * camera.translation());
    let others = joined.iter().flat_map(|joined| &joined.others);
    let snapshots =
        std::iter::once(presented.0.current()).chain(others.map(|other| other.shown.current()));
    let mut wanted: Vec<(Transform, Wanted<'_>)> = Vec::new();
    for (id, state) in snapshots.flat_map(|snapshot| &snapshot.crafts) {
        let Some(craft) = crafts.0.get(id).filter(|_| cockpit.0 != Some(*id)) else {
            continue;
        };
        let Some(vehicle) = catalog.vehicle(craft.class) else {
            continue;
        };
        let place = place_of(craft, origin.as_deref());
        if eye.is_some_and(|eye| eye.distance(place.translation) > FAR_M) {
            continue;
        }
        let own = effects(catalog, vehicle, (*id, state));
        wanted.extend(own.into_iter().map(|effect| (place, effect)));
    }
    if wanted.is_empty() && trails.streaks.is_empty() && trails.copies.is_empty() {
        return;
    }
    let Some(scene) = primary.get() else {
        return;
    };
    let root = *trails.space.get_or_insert_with(|| {
        let axes = Transform::from_rotation(game_to_bevy());
        commands
            .spawn((axes, Visibility::default(), SceneEntity))
            .id()
    });

    let mut streaks: BTreeMap<[u8; 3], Vec<Transform>> = BTreeMap::new();
    for colour in trails.streaks.keys() {
        streaks.insert(*colour, Vec::new());
    }
    for (craft, effect) in wanted.iter().filter(|(_, effect)| effect.name == TRAIL) {
        let colour = effect.colour.map(|part| (part * 255.0) as u8);
        let places = streaks.entry(colour).or_default();
        places.push(*craft * effect.streak());
        trails
            .streaks
            .entry(colour)
            .or_insert_with(|| Look::new(effect.colour, [1.0, 1.0]));
    }
    for (colour, places) in &streaks {
        let Some(look) = trails.streaks.get_mut(colour) else {
            continue;
        };
        for _ in 0..look.streak.show(places, &mut transforms) {
            trails.seed = trails.seed.wrapping_add(1);
            let models = <H::Models as ModelsParam>::models(&mut models);
            let mut spawning = Spawning {
                spawner: models.spawner(
                    (&look.textures, None),
                    scene.area_light(),
                    Batch::default(),
                ),
                hazes: &mut hazes,
                textures: &look.textures,
                lit: scene.lit,
                root,
                seed: trails.seed,
                commands: &mut commands,
            };
            let copy = spawning.spawn(look.streak.model.copy(), true);
            look.streak.made.push(copy);
        }
    }

    for copy in trails.copies.values_mut() {
        copy.left_s += time.delta_secs();
    }
    for (craft, effect) in wanted.iter().filter(|(_, effect)| effect.name != TRAIL) {
        let source = (trails.sources)
            .entry(effect.name.to_string())
            .or_insert_with(|| {
                let (resolver, name) = (swap.resolver.clone(), effect.name.to_string());
                Source::Loading(AsyncComputeTaskPool::get().spawn(async move {
                    let resolver = resolver?;
                    let Some(model) = fx_model::load(&resolver, &name, true) else {
                        warn!("the game has no effect model {name}, so its part does not show it");
                        return None;
                    };
                    let textures = fx_model::textures(&resolver, std::iter::once(&model));
                    Some(Ready { model, textures })
                }))
            });
        if let Source::Loading(task) = source {
            let Some(done) = block_on(poll_once(task)) else {
                continue;
            };
            *source = Source::Ready(done.map(Box::new));
        }
        let Source::Ready(Some(ready)) = source else {
            continue;
        };
        let place = *craft * effect.behind();
        if let Some(copy) = trails.copies.get_mut(&effect.key) {
            copy.left_s = 0.0;
            if let Ok((mut transform, _)) = transforms.get_mut(copy.spawned.root) {
                *transform = place;
            }
            continue;
        }
        trails.seed = trails.seed.wrapping_add(1);
        let models = <H::Models as ModelsParam>::models(&mut models);
        let mut spawning = Spawning {
            spawner: models.spawner(
                (&ready.textures, None),
                scene.area_light(),
                Batch::default(),
            ),
            hazes: &mut hazes,
            textures: &ready.textures,
            lit: scene.lit,
            root,
            seed: trails.seed,
            commands: &mut commands,
        };
        let spawned = spawning.spawn(ready.model.copy(), true);
        let copy = Shown {
            spawned,
            left_s: 0.0,
        };
        trails.copies.insert(effect.key, copy);
    }
    let left: Vec<Key> = (trails.copies.iter())
        .filter(|(_, copy)| copy.left_s > LEFT_S)
        .map(|(key, _)| *key)
        .collect();
    for copy in left.iter().filter_map(|key| trails.copies.remove(key)) {
        for spray in &copy.spawned.sprays {
            commands.entity(spray.entity).try_despawn();
        }
        commands.entity(copy.spawned.root).try_despawn();
    }
}

/// Moves the particles and the glow of the effects that [`draw`] made. It is a system of its own,
/// because making a model and changing one need the same stores of meshes and materials.
pub fn animate<H: RenderHub>(
    mut trails: ResMut<Trails>,
    time: Res<Time>,
    cameras: Query<&GlobalTransform, SceneCamera>,
    mut drawing: Drawing,
    mut looks: StaticSystemParam<H::Looks>,
) {
    if trails.copies.is_empty() {
        return;
    }
    // The particles of an effect that has just ended live on, and no new ones come.
    let camera = cameras.iter().next();
    let turn = camera.map_or(Quat::IDENTITY, GlobalTransform::rotation);
    let facing = fx_model::facing(turn);
    let clock = (time.elapsed_secs_f64() * 1_000.0, time.delta_secs());
    let looks = <H::Looks as LooksParam>::looks(&mut looks);
    for copy in trails.copies.values_mut() {
        if let Ok(mut visible) = drawing.visibility.get_mut(copy.spawned.root) {
            let wanted = match copy.left_s > 0.0 {
                true => Visibility::Hidden,
                false => Visibility::Inherited,
            };
            visible.set_if_neq(wanted);
        }
        drawing.effects(looks, &mut copy.spawned, None, clock, facing);
    }
}

/// The probe group `effects of parts`.
#[cfg(feature = "probes")]
#[path = "trails_probes.rs"]
pub mod probes;
