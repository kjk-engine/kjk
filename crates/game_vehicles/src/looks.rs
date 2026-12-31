//! The models of vehicles and ships.
//!
//! The model of a record is read beside the frame when the first craft of that
//! record comes into view, and every craft gets a copy of it. KOTOR's creatures
//! look along their Y axis, and a craft looks along its X axis, so a model is
//! turned by a quarter. The record turns and moves it further when its front or
//! its origin is somewhere else.
//!
//! The parts of a craft have models too. Each is drawn at its hardpoint, or at the
//! node of the vehicle's model that the hardpoint names. Every player sees the
//! parts of every craft, because the snapshot names them. A part that is broken is
//! not drawn. A turret turns to where its gunner aims.
//!
//! In space a ship can be farther away than the camera sees. Its model then stands nearer and is as
//! much smaller, so it looks the same. A ship that is seen very small has no model here. It is in
//! the list [`FarCrafts`], from which the crate `game_space` draws it.
//!
//! While the camera is at the eyes of somebody in a seat ([`Cockpit`]), a vehicle whose record has
//! an inside shows its room, and its own model is hidden with its parts. A pod has no inside. It
//! shows a small cabin while the player looks through its port ([`Hatch`]).

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use asset_odyssey::model::ModelIr;
use asset_odyssey::texture::TextureIr;
use bevy::ecs::system::StaticSystemParam;
use bevy::prelude::*;
use bevy::tasks::{AsyncComputeTaskPool, Task, block_on, poll_once};
use kjk_game::doorways::Hulls;
use kjk_game::exterior_sun::{Rooms, SunlitRooms};
use kjk_game::fx_model::{self, Model, Spawned, Spawning};
use kjk_game::heat_haze::HeatHazeMaterial;
use kjk_game::hud_api::{
    Cockpit, CraftsWithModel, DrawnCrafts, Hatch, OwnView, PresentedSnapshot, SceneCamera,
    SceneSwap,
};
use kjk_game::left_scenes::join;
use kjk_game::lights::AreaLight;
use kjk_game::model_spawn::{Batch, ModelsParam, RenderHub};
use kjk_game::scene::{PrimaryScene, RenderOrigin, game_to_bevy, to_bevy_exact, to_mat4};
use kjk_game::ship_inside;
use kjk_game::space_bodies::{Far, FarCraft, FarCrafts, SpaceSky};
use sim::craft::CraftSystems;
use sim::{DetQuat, InternId, SimId, Snapshot};
use vehicle_api::{HardpointDef, Inside, PartDef, VehicleDef, model_place, turned};
use vfs::resolver::Resolver;

use crate::boxes;
use crate::moving::Parts;

/// How much closer or farther away the camera has to be until the parts of a craft get other
/// models, as a share of the distance.
const SAME_AWAY: f32 = 0.05;

/// The log names a model that was ready later than this. Its ship could not be seen until then.
const LATE: Duration = Duration::from_secs(1);

/// What is drawn of the crafts.
#[derive(Resource, Default)]
pub struct Looks {
    /// The scene that the models belong to.
    generation: u32,
    /// The model of each vehicle and of each part that was seen.
    classes: BTreeMap<InternId, Look>,
    crafts: BTreeMap<SimId, Shown>,
    roots: Option<Roots>,
    /// The seed of the next model's particles.
    seed: u32,
}

/// What the models hang from. Both have the axes of the game, and their middle is the render origin.
#[derive(Clone, Copy)]
pub struct Roots {
    /// The ships and their parts.
    pub hulls: Entity,
    /// The rooms around the camera, such as the walls of a pod. They end at the opening of a port,
    /// and the player sees them up to its edge. A hull is left out there ([`Hulls`]).
    pub rooms: Entity,
}

impl Roots {
    pub fn spawn(commands: &mut Commands) -> Self {
        let axes = Transform::from_rotation(game_to_bevy());
        let own = (axes, Visibility::default());
        Self {
            hulls: commands.spawn((Hulls, own)).id(),
            rooms: commands.spawn(own).id(),
        }
    }

    fn all(self) -> [Entity; 2] {
        [self.hulls, self.rooms]
    }
}

/// The model of a record. There is none for a part that has nothing to show.
enum Look {
    /// A thread beside the game reads the model since this moment.
    Loading(Task<Option<Ready>>, Instant),
    Ready(Option<Box<Ready>>),
}

struct Ready {
    model: Model,
    textures: BTreeMap<String, TextureIr>,
    /// Where the model is, seen from the craft or from the hardpoint.
    place: Transform,
    /// The model is a box, because there is no other one.
    is_plain: bool,
}

struct Shown {
    class: InternId,
    /// The colour that the craft is painted in.
    paint: Option<[f32; 3]>,
    /// How far the camera is, in metres.
    away_m: f32,
    spawned: Spawned,
    place: Transform,
    parts: Parts,
    is_plain: bool,
    /// The parts in the hardpoints, by the names of these.
    fitted: BTreeMap<InternId, Fitted>,
    /// The room around the camera, while that is inside of the craft.
    room: Option<Spawned>,
}

/// A part that is drawn.
struct Fitted {
    part: InternId,
    /// Which of the simpler models of the part this is ([`PartDef::lod_at`]).
    lod: Option<usize>,
    spawned: Spawned,
    /// Where the hardpoint is, seen from the craft.
    socket: Transform,
    /// Where the model is, seen from the hardpoint.
    own: Transform,
    /// The hardpoint and the seat of the gunner, when the part is a turret.
    turret: Option<(HardpointDef, usize)>,
}

impl Fitted {
    /// Where the part is, seen from the craft. `aims` has where the turrets of each
    /// seat point.
    fn place(&self, aims: &[Vec3]) -> Transform {
        let aim = (self.turret.as_ref()).and_then(|(turret, seat)| {
            let (along, _) = turret.turned_to(aims.get(*seat)?.to_array());
            Some(Vec3::from_array(along))
        });
        let Some(along) = aim else {
            return self.socket * self.own;
        };
        // A gun on a turret goes around the turret.
        let moved = self.turret.as_ref().map_or(Vec3::ZERO, |(turret, _)| {
            Vec3::from_array(turret.muzzle(along.to_array())) - Vec3::from_array(turret.record.at)
        });
        let socket = Transform {
            translation: self.socket.translation + moved,
            ..self.socket
        };
        // A turret turns around its own upright axis first, and then its barrel goes
        // up or down.
        let along = self.socket.rotation.inverse() * along;
        let left = along.y.atan2(along.x);
        let up = along.z.atan2(along.x.hypot(along.y));
        let turn = Quat::from_rotation_z(left) * Quat::from_rotation_y(-up);
        socket * Transform::from_rotation(turn) * self.own
    }
}

/// What a model is made of when none of its names leads to a model.
struct Plain {
    boxes: ModelIr,
    /// The textures of `boxes`.
    textures: BTreeMap<String, TextureIr>,
    /// Whether the player's log should say that the model is missing.
    warns: bool,
}

/// Where a model with these fields of its record is, seen from the craft or from
/// the hardpoint.
fn place_of(at: [f32; 3], turn_deg: [f32; 3]) -> Transform {
    let place = model_place(at, turn_deg);
    Transform::from_translation(Vec3::from_array(place.at)).with_rotation(turn_of(place.turn))
}

fn turn_of(turn: DetQuat) -> Quat {
    Quat::from_array(turn.unit().map(|part| part as f32))
}

/// Where `hardpoint` of `vehicle` is, seen from the craft: at the node that it names, or at the
/// place in its record. A place on a part is as far from the node of this part as the record
/// says. `model` is that of the vehicle, and `place` says where it is in the craft.
fn socket(
    vehicle: &VehicleDef,
    hardpoint: &HardpointDef,
    model: &ModelIr,
    place: Transform,
) -> Transform {
    let below = hardpoint.on.as_ref().and_then(|on| {
        let mut hardpoints = vehicle.hardpoints.iter();
        hardpoints.find(|below| below.id == on.hardpoint)
    });
    if let Some(below) = below {
        let off = Vec3::from_array(hardpoint.record.at) - Vec3::from_array(below.record.at);
        let at = socket(vehicle, below, model, place).translation + off;
        let turn = turn_of(turned(hardpoint.record.turn_deg));
        return Transform::from_translation(at).with_rotation(turn);
    }
    let record = &hardpoint.record;
    let turn = turn_of(turned(record.turn_deg));
    let node = record.socket.as_ref().and_then(|name| {
        let mut nodes = model.nodes.iter();
        nodes.find(|node| node.name.eq_ignore_ascii_case(name))
    });
    let at = node.map_or(Vec3::from_array(record.at), |node| {
        place * to_mat4(&node.world).w_axis.truncate()
    });
    Transform::from_translation(at).with_rotation(turn)
}

/// A model without clips and particles that can be drawn.
pub fn plain_model(ir: ModelIr) -> Model {
    Model::still(ir)
}

/// The first model of `names` that the game has, or the boxes of `plain`.
fn read(
    resolver: Option<&Resolver>,
    names: &[String],
    place: Transform,
    plain: Option<Plain>,
) -> Option<Ready> {
    let found = resolver.and_then(|resolver| {
        let model = (names.iter()).find_map(|name| fx_model::load(resolver, name, true))?;
        let mut textures = fx_model::textures(resolver, std::iter::once(&model));
        // The pieces of a ship that breaks up are dark inside.
        textures.extend([boxes::paint(boxes::SOOT)]);
        Some(Ready {
            model,
            textures,
            place,
            is_plain: false,
        })
    });
    if let (None, false) = (&found, names.is_empty()) {
        let instead = match plain.as_ref().is_some_and(|plain| plain.warns) {
            true => "so its vehicle is drawn from boxes or shapes",
            false => "so its part is not drawn",
        };
        warn!("the game has no model {}, {instead}", names.join(" or "));
    }
    found.or_else(|| {
        let plain = plain?;
        Some(Ready {
            model: plain_model(plain.boxes),
            textures: plain.textures,
            place: Transform::IDENTITY,
            is_plain: true,
        })
    })
}

/// Takes a model out of the scene.
fn take_away(spawned: &Spawned, commands: &mut Commands) {
    let sprays = spawned.sprays.iter().map(|spray| spray.entity);
    for entity in std::iter::once(spawned.root).chain(sprays) {
        // A scene that went took its models with it.
        commands.entity(entity).try_despawn();
    }
}

/// Takes the models away when the game goes back to the main menu.
pub fn uninstall(world: &mut World) {
    let looks = std::mem::take(&mut *world.resource_mut::<Looks>());
    for root in looks.roots.into_iter().flat_map(Roots::all) {
        world.despawn(root);
    }
}

impl Looks {
    fn ready(&self, class: InternId) -> Option<&Ready> {
        match self.classes.get(&class)? {
            Look::Ready(ready) => ready.as_deref(),
            Look::Loading(..) => None,
        }
    }

    /// The model of a kind of vehicle, and where it is in the vehicle. There is none before one of
    /// them came into view.
    pub fn model(&self, class: InternId) -> Option<(&Model, Transform)> {
        let ready = self.ready(class)?;
        Some((&ready.model, ready.place))
    }

    /// The textures of that model.
    pub fn textures(&self, class: InternId) -> Option<&BTreeMap<String, TextureIr>> {
        self.ready(class).map(|ready| &ready.textures)
    }

    /// Where the node `name` of the model of `craft` is now, seen from the craft. There is none
    /// while the model is read, and none when the craft is drawn as boxes.
    pub fn node(
        &self,
        craft: SimId,
        name: &str,
        transforms: &Query<&mut Transform>,
    ) -> Option<Vec3> {
        let shown = self.crafts.get(&craft)?;
        let nodes = &shown.spawned.model.placed.ir.nodes;
        let mut next = nodes
            .iter()
            .position(|node| node.name.eq_ignore_ascii_case(name));
        next?;
        let mut at = Vec3::ZERO;
        // A model has no more nodes in one line than it has nodes.
        for _ in 0..nodes.len() {
            let Some(node) = next else { break };
            let own = transforms.get(*shown.spawned.nodes.get(node)?).ok()?;
            at = own.transform_point(at);
            next = nodes[node].parent;
        }
        Some(shown.place.transform_point(at))
    }
}

fn systems_of(snapshot: &Snapshot, id: SimId) -> Option<&CraftSystems> {
    let at = (snapshot.crafts).binary_search_by_key(&id, |(id, _)| *id);
    snapshot.crafts[at.ok()?].1.systems.as_ref()
}

/// Reads the models of the crafts that came into view and of their parts, and makes
/// and removes their copies.
#[allow(clippy::too_many_arguments)]
pub fn load<H: RenderHub>(
    mut looks: ResMut<Looks>,
    (crafts, presented): (Res<DrawnCrafts>, Res<PresentedSnapshot>),
    (swap, joined): (Res<SceneSwap>, Option<Res<OwnView>>),
    (cockpit, hatch): (Res<Cockpit>, Option<Res<Hatch>>),
    primary: PrimaryScene,
    mut models: StaticSystemParam<H::Models>,
    mut hazes: ResMut<Assets<HeatHazeMaterial>>,
    mut commands: Commands,
) {
    let looks = &mut *looks;
    if looks.crafts.is_empty() && crafts.0.is_empty() {
        return;
    }
    let mut gone = Vec::new();
    if swap.generation != looks.generation {
        // Somebody who steps through a doorway sees the same ships through the windows as before.
        let goes_on = swap.step_since(looks.generation).is_some();
        looks.generation = swap.generation;
        if !goes_on {
            looks.classes.clear();
            gone.extend(std::mem::take(&mut looks.crafts).into_values());
        } else if let (Some(roots), Some(cell)) = (looks.roots, primary.cell()) {
            for root in roots.all() {
                commands.queue(move |world: &mut World| join(world, root, cell));
            }
        }
    }
    let catalog = swap.level.vehicles();
    // A ship that is seen from the room inside of another one is in another cell.
    let systems_now = |id: SimId| {
        let others = joined.iter().flat_map(|joined| &joined.others);
        let mut all =
            std::iter::once(presented.0.current()).chain(others.map(|other| other.shown.current()));
        all.find_map(|snapshot| systems_of(snapshot, id))
    };
    // A craft with another paint gets another copy of its model.
    let stays = |id: &SimId, shown: &Shown| {
        let paint = || systems_now(*id).and_then(|systems| catalog.paint(systems));
        crafts
            .0
            .get(id)
            .is_some_and(|now| now.class == shown.class && paint() == shown.paint)
    };
    let left: Vec<SimId> = (looks.crafts.iter())
        .filter(|(id, shown)| !stays(id, shown))
        .map(|(id, _)| *id)
        .collect();
    gone.extend(left.iter().filter_map(|id| looks.crafts.remove(id)));
    for shown in gone {
        take_away(&shown.spawned, &mut commands);
        let parts = shown.fitted.values().map(|fitted| &fitted.spawned);
        for spawned in parts.chain(&shown.room) {
            take_away(spawned, &mut commands);
        }
    }
    let Some(scene) = primary.get() else {
        return;
    };
    let roots = *(looks.roots).get_or_insert_with(|| Roots::spawn(&mut commands));
    // The star shines into the rooms of a ship through the windows alone. A ship is in the light
    // of the star itself, also when somebody sees it from the room of another one.
    let mut spawn = |ready: &Ready, is_room: bool, paint: Option<[f32; 3]>| {
        looks.seed = looks.seed.wrapping_add(1);
        let models = <H::Models as ModelsParam>::models(&mut models);
        let mut spawning = Spawning {
            spawner: models.spawner(
                (&ready.textures, None),
                AreaLight {
                    windowed: is_room,
                    ..scene.area_light()
                },
                Batch::default(),
            ),
            hazes: &mut hazes,
            textures: &ready.textures,
            lit: scene.lit,
            root: match is_room {
                true => roots.rooms,
                false => roots.hulls,
            },
            seed: looks.seed,
            commands: &mut commands,
        };
        let mut model = ready.model.copy();
        if let Some(paint) = paint {
            coat(&mut model.placed.ir, paint);
        }
        spawning.spawn(model, false)
    };
    let mut old = Vec::new();
    let mut rooms = Vec::new();
    for (id, craft) in &crafts.0 {
        // The game draws a creature that somebody rides as every creature, and somebody who drifts
        // in space as every character. Here it only gets its saddle and its other parts.
        let is_drawn = |vehicle: &&VehicleDef| {
            let is_bare = (catalog.mount(vehicle.id)).is_some_and(|mount| !mount.has_places());
            !is_bare && !vehicle.is_only_people()
        };
        let Some(vehicle) = catalog.vehicle(craft.class).filter(is_drawn) else {
            continue;
        };
        if !looks.crafts.contains_key(id) {
            let Some(ready) = model_of(&mut looks.classes, vehicle, &swap) else {
                continue;
            };
            let paint = systems_now(*id).and_then(|systems| catalog.paint(systems));
            let spawned = spawn(ready, false, paint);
            let shown = Shown {
                class: craft.class,
                paint,
                away_m: 0.0,
                parts: Parts::of(vehicle, &spawned, ready.place.rotation),
                spawned,
                place: ready.place,
                is_plain: ready.is_plain,
                fitted: BTreeMap::new(),
                room: None,
            };
            looks.crafts.insert(*id, shown);
        }
        let Some(shown) = looks.crafts.get_mut(id) else {
            continue;
        };
        let looks_out = hatch.as_ref().is_some_and(|hatch| hatch.is_open_in(*id));
        let has_room = cockpit.0 == Some(*id) && (vehicle.inside.is_some() || looks_out);
        match (has_room, shown.room.is_some()) {
            (true, false) => {
                let own = vehicle.inside.clone();
                if let Some(inside) = own.or_else(|| vehicle.cabin().map(Arc::new)) {
                    let ready = rooms_of(&mut looks.classes, vehicle, &inside);
                    shown.room = ready.map(|ready| spawn(ready, true, None));
                }
            }
            (false, true) => rooms.extend(shown.room.take()),
            _ => {}
        }
        let systems = systems_now(*id);
        let whole = |hardpoint: &InternId| {
            let is_whole = |at: InternId| {
                let part = systems?.parts.iter().find(|part| part.hardpoint == at);
                part.filter(|part| part.integrity > 0).map(|part| part.part)
            };
            // What is on a destroyed part is gone too.
            if let Some(below) = catalog.below(*hardpoint) {
                is_whole(below)?;
            }
            is_whole(*hardpoint)
        };
        let changed: Vec<InternId> = (shown.fitted.iter())
            .filter(|(hardpoint, fitted)| {
                let is_other = |part: &PartDef| part.lod_at(shown.away_m) != fitted.lod;
                whole(hardpoint) != Some(fitted.part)
                    || catalog.part(fitted.part).is_some_and(is_other)
            })
            .map(|(hardpoint, _)| *hardpoint)
            .collect();
        old.extend(changed.iter().filter_map(|at| shown.fitted.remove(at)));
        for hardpoint in &vehicle.hardpoints {
            let part = whole(&hardpoint.id).and_then(|part| catalog.part(part));
            let Some(part) = part.filter(|_| !shown.fitted.contains_key(&hardpoint.id)) else {
                continue;
            };
            let half = hardpoint.record.half.filter(|_| shown.is_plain);
            let gunner = vehicle.gunner_of(hardpoint);
            let lod = part.lod_at(shown.away_m);
            let part_in = (part, lod, half, gunner.is_some());
            let Some(ready) = model_in(&mut looks.classes, part_in, &swap) else {
                continue;
            };
            let fitted = Fitted {
                part: part.id,
                lod,
                socket: socket(
                    vehicle,
                    hardpoint,
                    &shown.spawned.model.placed.ir,
                    shown.place,
                ),
                own: ready.place,
                turret: gunner.map(|seat| (hardpoint.clone(), seat)),
                spawned: spawn(ready, false, None),
            };
            shown.fitted.insert(hardpoint.id, fitted);
        }
    }
    for spawned in (old.iter().map(|fitted| &fitted.spawned)).chain(&rooms) {
        take_away(spawned, &mut commands);
    }
}

/// The look with this number, which `read` makes when it is needed for the first
/// time. There is none while it is read.
fn look(
    classes: &mut BTreeMap<InternId, Look>,
    id: InternId,
    read: impl FnOnce() -> Task<Option<Ready>>,
) -> Option<&Ready> {
    let look = classes
        .entry(id)
        .or_insert_with(|| Look::Loading(read(), Instant::now()));
    if let Look::Loading(task, since) = look {
        let done = block_on(poll_once(task))?;
        let waited = since.elapsed();
        if waited > LATE {
            info!(target: "vehicles", ms = waited.as_millis() as u64, "a model was ready late");
        }
        *look = Look::Ready(done.map(Box::new));
    }
    match look {
        Look::Ready(ready) => ready.as_deref(),
        Look::Loading(..) => None,
    }
}

/// The rooms of `vehicle`. There are none while the light of their lamps is worked out.
fn rooms_of<'l>(
    classes: &'l mut BTreeMap<InternId, Look>,
    vehicle: &VehicleDef,
    inside: &Arc<Inside>,
) -> Option<&'l Ready> {
    look(
        classes,
        InternId::of(&format!("{}#inside", vehicle.name)),
        || {
            let (id, inside) = (vehicle.id, Arc::clone(inside));
            AsyncComputeTaskPool::get().spawn(async move {
                let (rooms, textures) = ship_inside::cockpit(id, &inside);
                Some(Ready {
                    model: plain_model(rooms),
                    textures,
                    place: Transform::IDENTITY,
                    is_plain: false,
                })
            })
        },
    )
}

/// The model of `vehicle`. There is none while it is read.
fn model_of<'l>(
    classes: &'l mut BTreeMap<InternId, Look>,
    vehicle: &VehicleDef,
    swap: &SceneSwap,
) -> Option<&'l Ready> {
    look(classes, vehicle.id, || {
        let plain = Plain {
            boxes: boxes::of_hull(vehicle),
            textures: (boxes::paints().into_iter())
                .chain(crate::outside::textures(vehicle))
                .collect(),
            warns: true,
        };
        let names: Vec<String> = vehicle.record.model.iter().cloned().collect();
        let place = place_of(vehicle.record.model_at, vehicle.record.model_turn_deg);
        let resolver = swap.resolver.clone();
        AsyncComputeTaskPool::get()
            .spawn(async move { read(resolver.as_deref(), &names, place, Some(plain)) })
    })
}

/// Paints a model. Its colours are multiplied by those of `paint`.
pub(crate) fn coat(ir: &mut ModelIr, paint: [f32; 3]) {
    for mesh in &mut ir.meshes {
        for colour in [&mut mesh.ambient, &mut mesh.diffuse] {
            *colour = std::array::from_fn(|part| colour[part] * paint[part]);
        }
    }
}

/// The model of `part` in a hardpoint. `lod` is the number of a simpler one. `half` is half the size of the box that is
/// drawn when the part has no model. The box of a turret has a barrel. There is no
/// model while it is read.
fn model_in<'l>(
    classes: &'l mut BTreeMap<InternId, Look>,
    (part, lod, half, is_turret): (&PartDef, Option<usize>, Option<[f32; 3]>, bool),
    swap: &SceneSwap,
) -> Option<&'l Ready> {
    let record = &part.record;
    let simpler = lod
        .and_then(|lod| record.lods.get(lod))
        .map(|lod| &lod.model);
    let names: Vec<String> = (simpler.into_iter())
        .chain(&record.model)
        .chain(&record.fallback_model)
        .cloned()
        .collect();
    // The same part can be in boxes of other sizes, so each size is a look of its
    // own.
    let id = match half.filter(|_| names.is_empty()) {
        Some([x, y, z]) => InternId::of(&format!("{}#{x},{y},{z},{is_turret}", part.name)),
        None => match lod {
            Some(lod) => InternId::of(&format!("{}#lod{lod}", part.name)),
            None => part.id,
        },
    };
    look(classes, id, || {
        let plain = half.map(|half| Plain {
            boxes: boxes::of_part(half, is_turret),
            textures: boxes::paints(),
            warns: false,
        });
        let place = place_of(record.model_at, record.model_turn_deg)
            .with_scale(Vec3::splat(record.model_scale));
        let resolver = swap.resolver.clone();
        AsyncComputeTaskPool::get()
            .spawn(async move { read(resolver.as_deref(), &names, place, plain) })
    })
}

/// Half of the size of `vehicle` along its own axes, in metres. The box with this size around the
/// middle of the vehicle has the whole hull in it.
fn half_of(vehicle: &VehicleDef) -> Vec3 {
    let (least, most) = vehicle.bounds;
    let far = Vec3::from_array(least).abs();
    far.max(Vec3::from_array(most).abs()).max(Vec3::splat(0.1))
}

/// Puts every model where its craft is, and moves its wheels or its legs. The
/// places count from the render origin, which is near the camera, so that a ship
/// far from the middle of its area does not tremble. The sunlight in the rooms around the
/// camera moves with them. A ship in space that is far away comes nearer and is smaller.
#[allow(clippy::too_many_arguments)]
pub fn place(
    mut looks: ResMut<Looks>,
    (crafts, swap, mut with_model): (Res<DrawnCrafts>, Res<SceneSwap>, ResMut<CraftsWithModel>),
    mut sunlit: ResMut<SunlitRooms>,
    (space, mut far): (Res<SpaceSky>, ResMut<FarCrafts>),
    origin: Option<Res<RenderOrigin>>,
    time: Res<Time>,
    mut moved: ParamSet<(Query<&mut Transform>, Query<&Transform, SceneCamera>)>,
    mut seen: Query<&mut Visibility>,
) {
    let clock = (time.elapsed_secs_f64(), time.delta_secs());
    let camera = (moved.p1().iter().next()).map(|eye| game_to_bevy().inverse() * eye.translation);
    let eye = camera.filter(|_| space.is_space);
    let mut transforms = moved.p0();
    let catalog = swap.level.vehicles();
    let mut tiny: Vec<(f32, FarCraft)> = Vec::new();
    with_model.0.clear();
    for (id, shown) in &mut looks.bypass_change_detection().crafts {
        let Some(craft) = crafts.0.get(id) else {
            continue;
        };
        let at = game_to_bevy().inverse() * to_bevy_exact(craft.exact, origin.as_deref());
        let mut place = Transform::from_translation(at).with_rotation(craft.rot);
        let mut is_hidden = shown.room.is_some();
        // A camera that stays at about the same distance does not change the models.
        let away_m = camera.map_or(0.0, |camera| camera.distance(at));
        if (away_m - shown.away_m).abs() > shown.away_m * SAME_AWAY {
            shown.away_m = away_m;
        }
        if let (Some(eye), Some(vehicle)) = (eye, catalog.vehicle(shown.class)) {
            let (half, way) = (half_of(vehicle), at - eye);
            let (radius, distance) = (half.length(), way.length());
            match Far::of(radius, distance) {
                Far::Model(share) if share < 1.0 => {
                    place.translation = eye + way * share;
                    place.scale = Vec3::splat(share);
                }
                Far::Model(_) => {}
                Far::Tiny => {
                    is_hidden = true;
                    let craft = FarCraft {
                        id: *id,
                        class: shown.class,
                        way: way / distance,
                        away: distance / radius,
                        rot: craft.rot,
                        half: half / radius,
                    };
                    tiny.push((distance, craft));
                }
            }
        }
        if seen.contains(shown.spawned.root) {
            with_model.0.insert(*id);
        }
        let parts = (shown.fitted.values()).map(|part| (&part.spawned, part.place(&craft.aims)));
        let visibility = |is_hidden: bool| match is_hidden {
            true => Visibility::Hidden,
            false => Visibility::Inherited,
        };
        let hull = visibility(is_hidden);
        // The particles stand in the scene and not in the model, so they are not smaller with it.
        let spray = visibility(is_hidden || place.scale.x < 1.0);
        for (spawned, own) in std::iter::once((&shown.spawned, shown.place)).chain(parts) {
            if let Ok(mut transform) = transforms.get_mut(spawned.root) {
                *transform = place * own;
            }
            let sprays = spawned.sprays.iter().map(|one| (one.entity, spray));
            for (entity, is_seen) in std::iter::once((spawned.root, hull)).chain(sprays) {
                if let Ok(mut seen) = seen.get_mut(entity) {
                    seen.set_if_neq(is_seen);
                }
            }
        }
        if let Some(room) = &shown.room
            && let Ok(mut transform) = transforms.get_mut(room.root)
        {
            *transform = place;
            let inside = (catalog.vehicle(shown.class)).and_then(|vehicle| vehicle.inside.clone());
            let axes = Transform::from_rotation(game_to_bevy());
            sunlit.0 = inside.map(|inside| Rooms {
                ship: shown.class,
                inside,
                from_world: (axes * place).compute_affine().inverse(),
            });
        }
        (shown.parts).animate(&mut shown.spawned, craft, clock, &mut transforms);
    }
    if !(tiny.is_empty() && far.0.is_empty()) {
        tiny.sort_by(|(one, _), (other, _)| one.total_cmp(other));
        far.0 = tiny.into_iter().map(|(_, craft)| craft).collect();
    }
}

#[cfg(feature = "probes")]
#[path = "looks_probes.rs"]
pub mod probes;
