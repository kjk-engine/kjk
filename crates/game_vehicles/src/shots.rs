//! What the guns of vehicles fire.
//!
//! A shot is a streak of light along its way, and where it hits something there is
//! a short flash. The sim says only that a shot is gone. A shot that is gone
//! before its time has hit something, and the place comes from the hulls as they
//! are drawn. The colour, the size and the sounds are in the record of the shot. A
//! hit on a shield has the colour of the shield instead.
//!
//! A craft that breaks up is gone in the same way. When a craft that was out of action is
//! gone, there is a large flash at the place where it was drawn last.

use std::collections::BTreeMap;

use asset_odyssey::model::MeshIr;
use asset_odyssey::texture::{Blending, TextureFacts, TextureIr};
use bevy::ecs::system::StaticSystemParam;
use bevy::math::DVec3;
use bevy::prelude::*;
use kjk_game::ambience::HeardAt;
use kjk_game::fx_model::{Model, Spawned, Spawning};
use kjk_game::heat_haze::HeatHazeMaterial;
use kjk_game::hud_api::{
    DrawnCrafts, DrawnShot, DrawnShots, PresentedSnapshot, SceneSwap, ShotKey,
};
use kjk_game::lifecycle_view::SceneCamera;
use kjk_game::model_spawn::{Batch, ModelsParam, RenderHub};
use kjk_game::scene::{PrimaryScene, RenderOrigin, SceneEntity, game_to_bevy, to_bevy_exact};
use sim::craft::{CraftState, FittedPart};
use sim::{InternId, SimId, Snapshot};
use vehicle_api::VehicleCatalog;
use vehicle_api::records::{ShieldRecord, ShotRecord};

use crate::boxes;
use crate::looks::plain_model;

/// How long the flash of a hit is seen, in seconds.
const FLASH_S: f32 = 0.22;

/// How wide this flash is for each metre of the streak's length.
const FLASH_WIDE: f32 = 0.35;

/// The light of a shield where it is hit is as large as the flash of a shot with
/// a streak of this length, in metres.
const SHIELD_FLASH_M: f32 = 8.0;

/// How long the flash of a craft that breaks up is seen, in seconds.
const BREAK_UP_S: f32 = 0.9;

/// How large this flash is, in lengths of the way from the middle of the craft to the
/// corner of its hull.
const BREAK_UP_WIDE: f32 = 1.6;

/// The colour of this flash.
const FIRE: [f32; 3] = [1.0, 0.55, 0.2];

/// How wide the glow around the streak is, in widths of the shot. The texture
/// fades out long before its edge.
const GLOW_WIDE: f32 = 5.0;

/// A shot is drawn at least this wide for each metre between it and the camera.
/// Without this a pilot could not see where the own shots go, because each of them
/// flies straight away from the camera.
const LEAST_WIDE: f32 = 0.002;

/// A shot that is seen for the first time later than this makes no sound. It was
/// already in the air when the player came.
const LATE_MS: f32 = 250.0;

/// How far on a shot that is gone could have flown, in seconds. A hit is looked
/// for on this way.
const LAST_WAY_S: f32 = 0.1;

/// Copies of a model that are made before they are needed. A new copy is seen one
/// frame later.
const SPARE: usize = 4;

/// What is drawn of the shots.
#[derive(Resource, Default)]
pub struct Shots {
    /// The scene that the models belong to.
    generation: u32,
    /// What the models hang from. It has the axes of the game, and its middle is
    /// the render origin.
    space: Option<Entity>,
    /// The look of each record of a shot, and of each shield generator, that was
    /// seen.
    looks: BTreeMap<InternId, Look>,
    /// The shots of the last frame.
    flying: BTreeMap<ShotKey, FlyingShot>,
    flashes: Vec<Flash>,
    /// The crafts of the last frame that are out of action and can break up.
    wrecks: BTreeMap<SimId, Wreck>,
    seed: u32,
}

/// A shot of the last frame, with its exact place in the area.
struct FlyingShot {
    shot: DrawnShot,
    /// Where the shot left the gun, when known from a snapshot.
    from: Option<DVec3>,
    /// Where it was drawn last, in metres of the area.
    exact: DVec3,
}

/// A craft that can break up soon.
struct Wreck {
    class: InternId,
    exact: DVec3,
}

/// How the shots of one record look.
struct Look {
    textures: BTreeMap<String, TextureIr>,
    streak: Copies,
    flash: Copies,
}

/// A model and its copies in the scene. The first ones are used in every frame.
struct Copies {
    model: Model,
    made: Vec<Spawned>,
}

/// A hit.
struct Flash {
    /// The record of the shot, or of the generator whose shield stopped it. A craft that
    /// breaks up has none.
    kind: InternId,
    /// The craft that was hit. The flash stays at this place of it.
    on: Option<SimId>,
    /// Local offset on `on` when `on` is `Some`, otherwise exact world metres.
    at: DVec3,
    age_s: f32,
    lasts_s: f32,
    /// How many times as large as the model it is.
    wide: f32,
}

/// The picture of a streak or of a spot. `from_middle` says how far a texel is
/// from the bright line or point, from 0 to 1 at the edge.
fn glow(size: [u32; 2], colour: [f32; 3], from_middle: impl Fn(f32, f32) -> f32) -> TextureIr {
    let [wide, high] = size;
    let mut texels = Vec::with_capacity((wide * high * 4) as usize);
    for y in 0..high {
        for x in 0..wide {
            let across = |nth: u32, count: u32| (nth as f32 + 0.5) / count as f32 * 2.0 - 1.0;
            let far = from_middle(across(x, wide), across(y, high)).clamp(0.0, 1.0);
            let light = (1.0 - far).powi(3);
            // The middle is white, and the colour is around it.
            let white = ((light - 0.55) / 0.45).clamp(0.0, 1.0);
            for part in colour {
                let lit = (part + (1.0 - part) * white) * (light * 1.6).min(1.0);
                texels.push((lit * 255.0).round() as u8);
            }
            texels.push(255);
        }
    }
    let facts = TextureFacts {
        blending: Blending::Additive,
        two_sided: true,
        clamp: true,
        ..TextureFacts::default()
    };
    boxes::texture_of(size, texels, facts)
}

/// Rectangles around the origin with half the sizes `along` and `up`.
fn sheets(sheets: &[(Vec3, Vec3)], texture: &str) -> MeshIr {
    let (mut places, mut normals, mut uv, mut corners) = (vec![], vec![], vec![], vec![]);
    for (along, up) in sheets {
        let first = places.len() as u32;
        for (a, b) in [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)] {
            places.push((*along * a + *up * b).to_array());
            normals.push(along.cross(*up).normalize_or(Vec3::Z).to_array());
            uv.push([(a + 1.0) / 2.0, (b + 1.0) / 2.0]);
        }
        corners.extend([0, 1, 2, 0, 2, 3].map(|corner| first + corner));
    }
    boxes::mesh_of((places, normals, uv), corners, texture.into())
}

impl Look {
    fn of(shot: &ShotRecord) -> Self {
        Self::new(shot.color, [shot.length_m, shot.width_m])
    }

    /// The light of a shield that is hit. Nothing of it flies.
    fn of_shield(shield: &ShieldRecord) -> Self {
        Self::new(shield.color, [SHIELD_FLASH_M, 0.1])
    }

    /// The light of a craft that breaks up, with a size of 1 m.
    fn of_break_up() -> Self {
        Self::new(FIRE, [1.0 / FLASH_WIDE, 0.1])
    }

    fn new(color: [f32; 3], [length_m, width_m]: [f32; 2]) -> Self {
        let bytes = color.map(|part| (part.clamp(0.0, 1.0) * 255.0) as u8);
        let paint = boxes::paint_name(bytes);
        let (line, spot) = (format!("{paint}_line"), format!("{paint}_spot"));
        let half = length_m / 2.0;
        let wide = width_m / 2.0 * GLOW_WIDE;
        let (x, y, z) = (Vec3::X * half, Vec3::Y * wide, Vec3::Z * wide);
        // Who looks along the way of the shot sees only the last sheet.
        let streak = vec![
            sheets(&[(x, y), (x, z)], &line),
            sheets(&[(Vec3::Y * wide, Vec3::Z * wide)], &spot),
        ];
        let size = length_m * FLASH_WIDE;
        let [x, y, z] = [Vec3::X, Vec3::Y, Vec3::Z].map(|axis| axis * size);
        let flash = vec![sheets(&[(x, y), (y, z), (z, x)], &spot)];
        let copies = |name: &str, meshes| Copies {
            model: plain_model(boxes::model_of(name, meshes)),
            made: Vec::new(),
        };
        Self {
            streak: copies("shot", streak),
            flash: copies("hit", flash),
            textures: BTreeMap::from([
                // The ends of the streak are thin.
                (line, glow([64, 32], color, |x, y| y.abs() + x.powi(4))),
                (spot, glow([32, 32], color, |x, y| (x * x + y * y).sqrt())),
            ]),
        }
    }
}

impl Copies {
    /// Shows a copy at each of `places` and hides the others. Returns how many
    /// more copies are needed.
    fn show(
        &self,
        places: &[Transform],
        transforms: &mut Query<(&mut Transform, &mut Visibility)>,
    ) -> usize {
        for (nth, copy) in self.made.iter().enumerate() {
            let Ok((mut transform, mut visibility)) = transforms.get_mut(copy.root) else {
                continue;
            };
            let wanted = match places.get(nth) {
                Some(place) => {
                    *transform = *place;
                    Visibility::Inherited
                }
                None => Visibility::Hidden,
            };
            visibility.set_if_neq(wanted);
        }
        (places.len() + SPARE).saturating_sub(self.made.len())
    }
}

/// The generator of the shield that stopped a shot at the place `at` of `craft`,
/// if one did.
fn shield_at(craft: &CraftState, at: Vec3, catalog: &VehicleCatalog) -> Option<InternId> {
    let (body, systems) = (craft.body.as_ref()?, craft.systems.as_ref()?);
    let side = catalog.vehicle(body.class)?.side_of(at.to_array());
    let makes = |part: &&FittedPart| {
        let record = catalog.part(part.part).map(|part| &part.record);
        part.on && !part.hot && record.is_some_and(|record| record.shield.is_some())
    };
    let generator = systems.parts.iter().find(makes)?;
    (systems.shields[side] > 0).then_some(generator.part)
}

/// Where the shot `key` left the gun, if `snapshot` still has it.
fn shot_from(snapshot: &Snapshot, key: ShotKey) -> Option<DVec3> {
    let live = snapshot
        .shots
        .iter()
        .find(|shot| (shot.shooter, shot.gun, shot.start_ms) == key)?;
    Some(DVec3::from_array(live.from.metres()))
}

/// Where `shot` is in the area in `f64` metres, preserving sub-millimetre
/// alignment with hulls far from the origin when its starting point is known.
fn shot_exact(shot: &DrawnShot, from: Option<DVec3>) -> DVec3 {
    from.map_or_else(
        || shot.at.as_dvec3(),
        |from| from + shot.vel.as_dvec3() * (f64::from(shot.age_ms) / 1_000.0),
    )
}

/// Where a shot that is gone hit something. That is a craft, or the place where
/// the shot was drawn last.
fn hit(
    (key, flying): (ShotKey, &FlyingShot),
    crafts: &DrawnCrafts,
    snapshot: &Snapshot,
    catalog: &VehicleCatalog,
) -> Flash {
    let shot = &flying.shot;
    let radius = (catalog.shot(shot.kind)).map_or(0.0, |shot| shot.record.radius_m);
    // The craft can be drawn at a slightly different time than the shot.
    let ends = [-LAST_WAY_S, LAST_WAY_S]
        .map(|seconds| flying.exact + shot.vel.as_dvec3() * f64::from(seconds));
    let struck = (crafts.0.iter())
        .filter(|(id, _)| **id != key.0)
        .filter_map(|(id, craft)| {
            let into = craft.rot.inverse();
            let [from, to] = ends.map(|end| into * (end - craft.exact).as_vec3());
            let vehicle = catalog.vehicle(craft.class)?;
            let struck = vehicle.struck(from.to_array(), to.to_array(), radius, 0.0)?;
            Some((struck.fraction, *id, from.lerp(to, struck.fraction)))
        })
        .reduce(|a, b| if b.0 < a.0 { b } else { a });
    let shield = struck.and_then(|(_, id, at)| {
        let (_, craft) = snapshot.crafts.iter().find(|(other, _)| *other == id)?;
        shield_at(craft, at, catalog)
    });
    Flash {
        kind: shield.unwrap_or(shot.kind),
        on: struck.map(|(_, id, _)| id),
        at: struck.map_or(flying.exact, |(.., at)| at.as_dvec3()),
        age_s: 0.0,
        lasts_s: FLASH_S,
        wide: 1.0,
    }
}

/// The crafts that are drawn, out of action and can break up. `old` are those of the last
/// frame. A craft that has just gone from the newest snapshot is still drawn for a moment.
fn wrecks(
    old: &BTreeMap<SimId, Wreck>,
    crafts: &DrawnCrafts,
    snapshot: &Snapshot,
    catalog: &VehicleCatalog,
) -> BTreeMap<SimId, Wreck> {
    (crafts.0.iter())
        .filter_map(|(id, craft)| {
            let vehicle = catalog.vehicle(craft.class)?;
            vehicle.record.breaks_up_ms?;
            let found = snapshot.crafts.binary_search_by_key(id, |(id, _)| *id);
            let is_out = match found {
                Ok(nth) => vehicle.is_disabled(snapshot.crafts[nth].1.systems.as_ref()),
                Err(_) => old.contains_key(id),
            };
            let (class, exact) = (craft.class, craft.exact);
            is_out.then_some((*id, Wreck { class, exact }))
        })
        .collect()
}

impl Wreck {
    /// The flash where it breaks up.
    fn flash(&self, catalog: &VehicleCatalog) -> Flash {
        let hull = catalog.vehicle(self.class).map(|vehicle| vehicle.bounds);
        let (low, high) = hull.unwrap_or_else(Default::default);
        let half = (Vec3::from_array(high) - Vec3::from_array(low)) / 2.0;
        Flash {
            kind: InternId::NONE,
            on: None,
            at: self.exact,
            age_s: 0.0,
            lasts_s: BREAK_UP_S,
            wide: half.length().max(1.0) * BREAK_UP_WIDE,
        }
    }
}

impl Flash {
    /// Where it is in the area, in metres.
    fn exact(&self, crafts: &DrawnCrafts) -> DVec3 {
        let craft = self.on.and_then(|id| crafts.0.get(&id));
        craft.map_or(self.at, |craft| {
            craft.exact + (craft.rot * self.at.as_vec3()).as_dvec3()
        })
    }

    /// Whether the craft it is on is still there.
    fn stays(&self, crafts: &DrawnCrafts) -> bool {
        self.age_s < self.lasts_s && self.on.is_none_or(|id| crafts.0.contains_key(&id))
    }

    /// It grows quickly and then gets smaller.
    fn size(&self) -> f32 {
        let share = self.age_s / self.lasts_s;
        let size = if share < 0.25 {
            0.5 + share * 2.0
        } else {
            (1.0 - share) / 0.75
        };
        size.max(0.01) * self.wide
    }
}

/// Draws every shot and every hit, and asks for their sounds.
#[allow(clippy::too_many_arguments)]
pub fn draw<H: RenderHub>(
    mut shots: ResMut<Shots>,
    (drawn, crafts): (Res<DrawnShots>, Res<DrawnCrafts>),
    (presented, swap, time): (Res<PresentedSnapshot>, Res<SceneSwap>, Res<Time>),
    primary: PrimaryScene,
    (cameras, origin): (
        Query<&GlobalTransform, SceneCamera>,
        Option<Res<RenderOrigin>>,
    ),
    mut heard: Option<ResMut<HeardAt>>,
    mut transforms: Query<(&mut Transform, &mut Visibility)>,
    mut models: StaticSystemParam<H::Models>,
    mut hazes: ResMut<Assets<HeatHazeMaterial>>,
    mut commands: Commands,
) {
    let shots = &mut *shots;
    if shots.space.is_some_and(|space| !transforms.contains(space)) {
        *shots = Shots::default();
    }
    let catalog = swap.level.vehicles();
    let mut gone = std::mem::take(&mut shots.wrecks);
    if swap.generation != shots.generation {
        gone.clear();
    }
    let wrecks = wrecks(&gone, &crafts, presented.0.current(), catalog);
    gone.retain(|id, _| !crafts.0.contains_key(id));
    if shots.looks.is_empty()
        && shots.space.is_none()
        && drawn.0.is_empty()
        && gone.is_empty()
        && wrecks.is_empty()
    {
        return;
    }
    if swap.generation != shots.generation {
        let last = std::mem::take(shots);
        shots.generation = swap.generation;
        if let Some(space) = last.space {
            commands.entity(space).try_despawn();
        }
        for look in last.looks.into_values() {
            for copy in look.streak.made.iter().chain(&look.flash.made) {
                // A scene that went took its models with it.
                commands.entity(copy.root).try_despawn();
            }
        }
    }
    let mut hear = |sound: Option<&String>, at: Vec3| {
        if let (Some(heard), Some(sound)) = (heard.as_mut(), sound) {
            heard.0.push((sound.clone(), at.to_array()));
        }
    };

    shots.wrecks = wrecks;
    let old = std::mem::take(&mut shots.flying);
    for flash in &mut shots.flashes {
        flash.age_s += time.delta_secs();
    }
    shots.flashes.retain(|flash| flash.stays(&crafts));
    let snapshot = presented.0.current();
    for (key, flying) in &old {
        let shot = &flying.shot;
        let Some(record) = catalog.shot(shot.kind).map(|shot| &shot.record) else {
            continue;
        };
        let left_ms = record.life_ms as f32 - shot.age_ms;
        if drawn.0.contains_key(key) || left_ms <= LAST_WAY_S * 1_000.0 {
            continue;
        }
        let flash = hit((*key, flying), &crafts, snapshot, catalog);
        hear(record.hit_sound.as_ref(), flash.exact(&crafts).as_vec3());
        let generator = catalog.part(flash.kind);
        if let Some(shield) = generator.and_then(|part| part.record.shield.as_ref()) {
            (shots.looks.entry(flash.kind)).or_insert_with(|| Look::of_shield(shield));
        }
        shots.flashes.push(flash);
    }
    for wreck in gone.values() {
        let vehicle = catalog.vehicle(wreck.class).map(|vehicle| &vehicle.record);
        hear(
            vehicle.and_then(|vehicle| vehicle.breaks_up_sound.as_ref()),
            wreck.exact.as_vec3(),
        );
        (shots.looks.entry(InternId::NONE)).or_insert_with(Look::of_break_up);
        shots.flashes.push(wreck.flash(catalog));
    }
    let mut last = None;
    for (key, shot) in &drawn.0 {
        let from = old
            .get(key)
            .and_then(|was| was.from)
            .or_else(|| shot_from(snapshot, *key));
        let exact = shot_exact(shot, from);
        shots.flying.insert(
            *key,
            FlyingShot {
                shot: *shot,
                from,
                exact,
            },
        );
        // The guns of a craft that fire together make one sound.
        let salvo = (key.0, key.2, shot.kind);
        if old.contains_key(key) || shot.age_ms > LATE_MS || last == Some(salvo) {
            continue;
        }
        last = Some(salvo);
        let record = catalog.shot(shot.kind).map(|shot| &shot.record);
        hear(
            record.and_then(|record| record.sound.as_ref()),
            exact.as_vec3(),
        );
    }

    let eye = cameras.iter().next().map(GlobalTransform::translation);
    let to_space = game_to_bevy().inverse();
    let mut streaks: BTreeMap<InternId, Vec<Transform>> = BTreeMap::new();
    for flying in shots.flying.values() {
        let shot = &flying.shot;
        let way = shot.vel.normalize_or(Vec3::X);
        let Some(record) = catalog.shot(shot.kind).map(|shot| &shot.record) else {
            continue;
        };
        // The front of the streak is where the shot is. A new one is not yet
        // drawn as long as it will be, so that nothing is seen behind the gun.
        let flown = shot.vel.length() * shot.age_ms / 1_000.0;
        let length = (flown / record.length_m.max(0.01)).clamp(0.05, 1.0);
        let front = to_bevy_exact(flying.exact, origin.as_deref());
        let far = eye.map_or(0.0, |eye| front.distance(eye));
        let wide = (far * LEAST_WIDE / record.width_m.max(0.01)).max(1.0);
        let at = to_space * front;
        let place = Transform::from_translation(at - way * (record.length_m * length / 2.0))
            .with_rotation(Quat::from_rotation_arc(Vec3::X, way))
            .with_scale(Vec3::new(length, wide, wide));
        streaks.entry(shot.kind).or_default().push(place);
        (shots.looks.entry(shot.kind)).or_insert_with(|| Look::of(record));
    }
    let mut flashes: BTreeMap<InternId, Vec<Transform>> = BTreeMap::new();
    for flash in &shots.flashes {
        let at = to_space * to_bevy_exact(flash.exact(&crafts), origin.as_deref());
        let place = Transform::from_translation(at).with_scale(Vec3::splat(flash.size()));
        flashes.entry(flash.kind).or_default().push(place);
    }

    if shots.looks.is_empty() {
        return;
    }
    let Some(scene) = primary.get() else {
        return;
    };
    let root = *shots.space.get_or_insert_with(|| {
        let axes = Transform::from_rotation(game_to_bevy());
        commands
            .spawn((axes, Visibility::default(), SceneEntity))
            .id()
    });
    for (kind, look) in &mut shots.looks {
        let Look {
            textures,
            streak,
            flash,
        } = look;
        for (copies, places) in [(streak, streaks.get(kind)), (flash, flashes.get(kind))] {
            let places = places.map_or(&[][..], Vec::as_slice);
            for _ in 0..copies.show(places, &mut transforms) {
                shots.seed = shots.seed.wrapping_add(1);
                let models = <H::Models as ModelsParam>::models(&mut models);
                let mut spawning = Spawning {
                    spawner: models.spawner(
                        (&*textures, None),
                        scene.area_light(),
                        Batch::default(),
                    ),
                    hazes: &mut hazes,
                    textures,
                    lit: scene.lit,
                    root,
                    seed: shots.seed,
                    commands: &mut commands,
                };
                let copy = spawning.spawn(copies.model.copy(), true);
                copies.made.push(copy);
            }
        }
    }
}
