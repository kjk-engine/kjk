//! Smoke, dust, steam and debris lit by the room they are in, under the
//! options' Enhanced lighting (`rules::lighting::particles`).
//!
//! Every particle is drawn unlit, and the shader gives particles no lamp
//! (`material.rs`, `FITTED_LIGHTS`). So once a frame, on the CPU, each
//! emitter that takes the room's light reads the light probes at its own
//! place (`light_probes::particle_light`). That colour eases toward a new
//! value (`eased`) and multiplies every vertex colour of the emitter's
//! particles, beside the colour a script gave them (`model_fx::Particles`).
//! The emitter's material then tells the shader to skip its tint by the
//! area's flat ambient (`OdysseyMaterial::room_lit`), so that light is not
//! applied twice.
//!
//! An emitter takes the room's light when its particles are blended or
//! punched through (`model_fx::Emitter::room_lit`). Added particles (fire,
//! sparks, energy, the Force's effects), heat hazes and lightning keep the
//! look they have. Only the area's own emitters (`own_fx`) and the scripts'
//! effects (`script_fx`) are lit. Blaster bolts and muzzle flashes
//! (`blaster_view`), weather and the minigames draw their particles as
//! before.
//!
//! The effect sprites of `scene_fx` and `combat_fx` (smoke puffs, dust and
//! scorch marks) are lit too, when they are alpha-blended and do not glow
//! (`sprite_takes_light`). All the sprites of one shader are one
//! mesh with one material, so each quad takes the light at its own middle
//! (`SpriteLight`). A sprite lives a short time, so its light is read where
//! it is now, with no easing. A quad with no probe near takes the shader's
//! old tint on the CPU (`old_tint`), since its batch's material skips that
//! tint. The Force's effects (`force_view`) keep their look.
//!
//! An emitter keeps the area's flat ambient, as before, under Classic
//! lighting, under `KJK_PROBES=off`, in an area with no probes, and where
//! no probe with light is near it. `KJK_PARTICLE_LIGHT=off` draws every
//! particle as before, to compare pictures.

use std::sync::OnceLock;

use bevy::ecs::system::SystemParam;
use bevy::prelude::*;

use crate::light_probes::{self, AreaProbes, Mode};
use crate::lights::{AreaLights, GpuLight};
use crate::model_fx::{ModelFx, RoomLightAt, Spray};
use crate::scene::{Culling, PrimaryScene, RenderOrigin, SceneLights, to_game_world};
use crate::sky_now::SkyNow;
use crate::viewer::{EffectBlend, LoadedScene};

/// `KJK_PARTICLE_LIGHT`, read once. Any value but `off` leaves the room's
/// light on.
pub fn enabled() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var("KJK_PARTICLE_LIGHT").map_or(true, |value| value != "off"))
}

/// Whether particles take the room's light in an area with `probes`, with
/// the options' Enhanced lighting on or off (`enhanced`).
fn lit(enhanced: bool, probes: &AreaProbes) -> bool {
    enabled() && enhanced && light_probes::mode() != Mode::Off && !probes.is_empty()
}

/// The light `now` moved `dt` seconds toward `target`. Each channel moves
/// at a steady rate, from black to full light in
/// `rules::lighting::particles::EASE_MS`, and stops at the target.
pub fn eased(now: Vec3, target: Vec3, dt: f32) -> Vec3 {
    let most = Vec3::splat(dt * 1000.0 / rules::lighting::particles::EASE_MS);
    now + (target - now).clamp(-most, most)
}

/// What the scene's emitters read the room's light from.
#[derive(SystemParam)]
pub struct ParticleLight<'w> {
    primary: PrimaryScene<'w>,
    origin: Option<Res<'w, RenderOrigin>>,
    culling: Option<Res<'w, Culling>>,
    area: Option<Res<'w, AreaLights>>,
    lamps: Option<Res<'w, SceneLights>>,
    sky: Option<Res<'w, SkyNow>>,
}

/// The room's light of a scene whose particles take it this frame.
struct Lookup<'a> {
    loaded: &'a LoadedScene,
    origin: Option<&'a RenderOrigin>,
    culling: &'a Culling,
    lamps: &'a [GpuLight],
    sky: &'a SkyNow,
}

impl Lookup<'_> {
    /// The room's light on a particle at `at` (Bevy space), or `None` where
    /// no probe with light is near.
    fn at(&self, at: Vec3) -> Option<Vec3> {
        let at = match self.origin {
            Some(origin) => to_game_world(at, Some(origin)),
            None => light_probes::to_game(at),
        };
        let room = self.culling.fight.room_of(&self.loaded.rooms, at);
        light_probes::particle_light(
            &self.loaded.probes,
            (&self.loaded.rooms, room),
            at,
            (self.sky, self.lamps),
            self.loaded.baked,
        )
    }
}

impl ParticleLight<'_> {
    /// The scene's room light, when its particles take it this frame.
    fn lookup(&self) -> Option<Lookup<'_>> {
        let loaded = self.primary.get()?;
        let enhanced = self.area.as_ref()?.0.enhanced != 0;
        lit(enhanced, &loaded.probes).then_some(Lookup {
            loaded,
            origin: self.origin.as_deref(),
            culling: self.culling.as_ref()?,
            lamps: self
                .lamps
                .as_deref()
                .map_or(&[][..], |lamps| lamps.all.as_slice()),
            sky: self.sky.as_deref()?,
        })
    }

    /// Each of `sprays` of a model's effects `fx` lit by the room's light at
    /// its emitter, `dt` seconds on (`Spray::light_by`). Each spray's
    /// emitter is at the origin of its transform in `spaces`, which is in
    /// the space of the entity the spray hangs from (`Spray::parent`).
    /// `globals` says where that entity is.
    pub fn light_sprays(
        &self,
        (fx, sprays, spaces): (&ModelFx, &mut [Spray], &[Mat4]),
        globals: &Query<&GlobalTransform>,
        dt: f32,
    ) {
        let lookup = self.lookup();
        let light = |at: Vec3| lookup.as_ref().and_then(|lookup| lookup.at(at));
        for (spray, space) in sprays.iter_mut().zip(spaces) {
            let at = globals
                .get(spray.parent)
                .ok()
                .filter(|_| lookup.is_some())
                .map(|parent| parent.transform_point(space.w_axis.truncate()));
            spray.light_by(fx, at.map(|at| (at, &light as RoomLightAt)), dt);
        }
    }

    /// What lights the effect sprites drawn this frame (`SpriteLight`).
    pub fn sprites(&self) -> SpriteLight<impl Fn(Vec3) -> Option<Vec3> + '_> {
        let lookup = self.lookup();
        let bits = self.area.as_ref().map_or(0, |area| area.0.enhanced);
        SpriteLight::new(
            lookup
                .is_some()
                .then_some(move |at: Vec3| lookup.as_ref()?.at(at)),
            bits,
        )
    }
}

/// How wide a cell of the sprites' light is (metres). The sprites in one
/// cell take one lookup of the room's light each frame, so a burst of a
/// hundred sprites at one place reads the probes once.
const SPRITE_CELL: f32 = 0.5;

/// The numbers of `odyssey.wesl`'s tint of an unlit particle by the area's
/// flat ambient (near `SOFT_PARTICLES_BIT`'s particle fade): the ambient is
/// scaled by `OLD_TINT_SCALE`, raised by `OLD_TINT_LIFT`, held between
/// `OLD_TINT_LEAST` and 1, and mixed in at `OLD_TINT_MIX`. They must match
/// the shader's.
const OLD_TINT_SCALE: f32 = 1.45;
const OLD_TINT_LIFT: f32 = 0.22;
const OLD_TINT_LEAST: f32 = 0.24;
const OLD_TINT_MIX: f32 = 0.45;

/// What the shader's tint by the area's flat ambient `ambient` multiplies
/// a particle's colour by, as a factor of its vertex colour. `bits` are the
/// shader's `lights.enhanced`. The tint is only drawn with soft particles
/// on. With linear output the shader tints the linear colour by a factor
/// made from the decoded ambient. A vertex colour is decoded by the power
/// 2.2, so the factor goes into the vertex colour encoded by 1 / 2.2.
pub(crate) fn old_tint(ambient: Vec3, bits: u32) -> Vec3 {
    use crate::render_options::{LINEAR_MAIN_BIT, SOFT_PARTICLES_BIT};
    if bits & SOFT_PARTICLES_BIT == 0 {
        return Vec3::ONE;
    }
    let gamma = crate::stored_fill::GAMMA;
    let linear = bits & LINEAR_MAIN_BIT != 0;
    let ambient = if linear {
        ambient.max(Vec3::ZERO).powf(gamma)
    } else {
        ambient
    };
    let tint = (ambient * OLD_TINT_SCALE + Vec3::splat(OLD_TINT_LIFT))
        .clamp(Vec3::splat(OLD_TINT_LEAST), Vec3::ONE);
    let factor = Vec3::ONE.lerp(tint, OLD_TINT_MIX);
    if linear {
        factor.powf(1.0 / gamma)
    } else {
        factor
    }
}

/// The room's light on the effect sprites of a frame (`scene_fx`'s and
/// `combat_fx`'s batches, `ShaderMeshes::fill`). `light` reads the room's
/// light at a point (Bevy space). It is `None` where sprites keep the
/// area's flat ambient, as they did before. Lookups are kept for the frame
/// by cell (`SPRITE_CELL`).
pub struct SpriteLight<F> {
    light: Option<F>,
    bits: u32,
    cells: std::collections::HashMap<IVec3, Option<Vec3>>,
}

impl SpriteLight<fn(Vec3) -> Option<Vec3>> {
    /// Sprites that keep the area's flat ambient, as they did before.
    pub fn unlit() -> SpriteLight<fn(Vec3) -> Option<Vec3>> {
        SpriteLight::new(None, 0)
    }
}

impl<F: Fn(Vec3) -> Option<Vec3>> SpriteLight<F> {
    pub(crate) fn new(light: Option<F>, bits: u32) -> SpriteLight<F> {
        SpriteLight {
            light,
            bits,
            cells: std::collections::HashMap::new(),
        }
    }

    /// The quads of one alpha-blended batch lit by the room's light, each
    /// quad by the light at its middle. `positions` and `colours` hold four
    /// vertices a quad. A quad with no probe near takes the shader's old
    /// tint by the batch's flat `ambient` instead (`old_tint`), since the
    /// batch's one material then skips that tint for all its quads. Whether
    /// the batch was lit, which is what its material must say
    /// (`OdysseyMaterial::room_lit`). An unlit batch is left as it was.
    pub fn light_quads(
        &mut self,
        positions: &[[f32; 3]],
        colours: &mut [[f32; 4]],
        ambient: Vec3,
    ) -> bool {
        let Some(light) = &self.light else {
            return false;
        };
        let unlit = old_tint(ambient, self.bits);
        for (corners, colours) in positions.chunks(4).zip(colours.chunks_mut(4)) {
            let middle =
                corners.iter().copied().map(Vec3::from).sum::<Vec3>() / corners.len() as f32;
            let cell = (middle / SPRITE_CELL).floor().as_ivec3();
            let lit = *self.cells.entry(cell).or_insert_with(|| light(middle));
            let by = lit.unwrap_or(unlit);
            for colour in colours {
                let [r, g, b, a] = *colour;
                *colour = (Vec3::new(r, g, b) * by).extend(a).to_array();
            }
        }
        true
    }
}

/// An area of one room for each of `rooms`: its probes stand on a 3 by 3
/// grid round the point (x, 0, 1) of game space, 1 m apart, every side of
/// each at its level. Its rooms are given as (x, level).
#[cfg(feature = "probes")]
fn probed_area(rooms: &[(f32, f32)]) -> AreaProbes {
    use crate::light_probes::{Probe, RoomProbes};
    let room = |&(middle, level): &(f32, f32)| {
        let probes = (-1..=1)
            .flat_map(|x| (-1..=1).map(move |y| Vec3::new(middle + x as f32, y as f32, 1.0)))
            .map(|at| Probe {
                at,
                light: [Vec3::splat(level); 6],
                lit: true,
                direct_scale: 1.0,
                sun: 0.0,
                sun2: 0.0,
            })
            .collect();
        RoomProbes::new(probes)
    };
    AreaProbes {
        rooms: rooms.iter().map(room).collect(),
        ..default()
    }
}

/// `kjk sim probes`' particle light group: smoke in a room whose probes are
/// all at 0.1, an added emitter in the same room, Classic lighting, a
/// script's red in a room at 0.5, and an emitter carried from a dark room
/// into a bright one; then the effect sprites (`sprite_probes`).
#[cfg(feature = "probes")]
pub fn probes() -> crate::probe_kit::Checks {
    use crate::model_fx::{Blend, lit_colours};
    use crate::probe_kit::check;

    let room_at = |level: f32| probed_area(&[(0.0, level)]);
    let light_in = |level: f32| {
        light_probes::particle_light(
            &room_at(level),
            (&[], Some(0)),
            Vec3::Z,
            (&SkyNow::default(), &[]),
            false,
        )
    };
    let near = |a: Vec3, b: Vec3, within: f32| (a - b).abs().max_element() <= within;
    let first = |colours: &[[f32; 3]]| colours.first().copied().map_or(Vec3::NAN, Vec3::from);
    let white = Vec3::ONE;
    let dark = light_in(0.1);
    let mut checks = Vec::new();
    // Smoke in a room at 0.1 is 0.1 of its own colour. An added emitter in
    // the same room is not changed.
    for (name, blend, want) in [
        ("smoke_takes_room_light", Blend::Normal, Vec3::splat(0.1)),
        (
            "debris_takes_room_light",
            Blend::PunchThrough,
            Vec3::splat(0.1),
        ),
        ("added_keeps_own_light", Blend::Lighten, white),
    ] {
        let got = first(&lit_colours(blend, white, &[dark], 0.0));
        checks.push((
            name,
            check(
                near(got, want, 0.01),
                format!("{got} for {want}, room light {dark:?}"),
            ),
        ));
    }
    // Under Classic lighting no particle takes the room's light, and its
    // colour is the one it had before.
    let classic = lit(false, &room_at(0.1));
    let unlit = first(&lit_colours(Blend::Normal, white, &[None], 0.0));
    checks.push((
        "classic_unchanged",
        check(
            !classic && unlit == white,
            format!("lit under Classic {classic}, colour {unlit}"),
        ),
    ));
    // A script's red is kept, at the room's half light.
    let half = light_in(0.5);
    let red = Vec3::X;
    let got = first(&lit_colours(Blend::Normal, red, &[half], 0.0));
    checks.push((
        "script_red_at_half_light",
        check(
            near(got, red * 0.5, 0.01),
            format!("{got}, room light {half:?}"),
        ),
    ));
    // Carried from a dark room into a bright one at 60 frames a second, the
    // light reaches the bright room's in 0.3 s, and no frame changes it by
    // more than 15% of full light.
    let (frame, frames) = (1.0 / 60.0, 18);
    let bright = light_in(1.0);
    let lights: Vec<Option<Vec3>> = std::iter::once(dark)
        .chain(std::iter::repeat_n(bright, frames))
        .collect();
    let shown = lit_colours(Blend::Normal, white, &lights, frame);
    let steepest = (shown.windows(2))
        .map(|pair| {
            (Vec3::from(pair[1]) - Vec3::from(pair[0]))
                .abs()
                .max_element()
        })
        .fold(0.0, f32::max);
    let last = shown.last().copied().map_or(Vec3::NAN, Vec3::from);
    let reached = bright.is_some_and(|bright| near(last, bright, 1e-4));
    checks.push((
        "dark_to_bright_eases",
        check(
            reached && steepest <= 0.15,
            format!("{last} after {frames} frames for {bright:?}, steepest frame {steepest}"),
        ),
    ));
    // No probe in the area: the particle keeps the area's flat ambient.
    let none = light_probes::particle_light(
        &AreaProbes::default(),
        (&[], Some(0)),
        Vec3::Z,
        (&SkyNow::default(), &[]),
        false,
    );
    checks.push((
        "no_probe_keeps_area_light",
        check(none.is_none(), format!("{none:?}")),
    ));
    // Smoke 4 m above the floor takes the light of the probes under it.
    // Smoke 3 m across the floor from the nearest probe takes none.
    let hall = room_at(0.5);
    let read = |at: Vec3| {
        light_probes::particle_light(&hall, (&[], Some(0)), at, (&SkyNow::default(), &[]), false)
    };
    let (high, aside) = (
        read(Vec3::new(0.0, 0.0, 4.0)),
        read(Vec3::new(4.0, 0.0, 1.0)),
    );
    checks.push((
        "high_smoke_takes_light_below",
        check(
            high.is_some_and(|high| near(high, Vec3::splat(0.5), 0.01)) && aside.is_none(),
            format!("4 m up {high:?}, 3 m aside {aside:?}"),
        ),
    ));
    checks.extend(sprite_probes());
    checks
}

/// The effect sprites (`SpriteLight`, `sprite_takes_light`): an
/// alpha-blended sprite in a room at 0.1, added, modulating and glowing
/// sprites, Classic lighting, a sprite with no probe near, and two sprites
/// of one batch in two rooms.
#[cfg(feature = "probes")]
fn sprite_probes() -> crate::probe_kit::Checks {
    use crate::probe_kit::check;
    use crate::render_options::{ENHANCED_BIT, LINEAR_MAIN_BIT, SOFT_PARTICLES_BIT};

    // A dark room round x = 0 and a bright one round x = 10 (game space).
    let area = probed_area(&[(0.0, 0.1), (10.0, 0.8)]);
    let light = |at: Vec3| {
        let at = light_probes::to_game(at);
        let room = usize::from(at.x > 5.0);
        light_probes::particle_light(
            &area,
            (&[], Some(room)),
            at,
            (&SkyNow::default(), &[]),
            false,
        )
    };
    let nowhere = |_: Vec3| None;
    let bits = ENHANCED_BIT | LINEAR_MAIN_BIT | SOFT_PARTICLES_BIT;
    // A white quad 1 m up at each game x of `places`, lit by `source`.
    let draw = |source: Option<&dyn Fn(Vec3) -> Option<Vec3>>, places: &[f32], ambient: Vec3| {
        let positions: Vec<[f32; 3]> = places.iter().flat_map(|&x| [[x, 1.0, 0.0]; 4]).collect();
        let mut colours = vec![[1.0; 4]; positions.len()];
        let mut sprites = SpriteLight::new(source, bits);
        let took = sprites.light_quads(&positions, &mut colours, ambient);
        let shown: Vec<Vec3> = colours
            .chunks(4)
            .map(|quad| Vec3::new(quad[0][0], quad[0][1], quad[0][2]))
            .collect();
        (took, shown)
    };
    let near = |a: Vec3, b: f32| (a - Vec3::splat(b)).abs().max_element() <= 0.01;
    let grey = Vec3::splat(0.3);
    let mut checks = Vec::new();
    let (took, shown) = draw(Some(&light), &[0.0], grey);
    checks.push((
        "alpha_sprite_takes_room_light",
        check(
            took && near(shown[0], 0.1),
            format!("lit {took}, {shown:?}"),
        ),
    ));
    let kept: Vec<(EffectBlend, f32)> = vec![
        (EffectBlend::Add, 1.0),
        (EffectBlend::Modulate, 1.0),
        (EffectBlend::Alpha, 2.0),
    ];
    let taken: Vec<bool> = kept
        .iter()
        .map(|&(blend, glow)| sprite_takes_light(blend, glow))
        .collect();
    checks.push((
        "added_modulating_and_glowing_sprites_unchanged",
        check(
            taken.iter().all(|took| !took) && sprite_takes_light(EffectBlend::Alpha, 1.0),
            format!("{kept:?} take the room's light: {taken:?}"),
        ),
    ));
    let classic = lit(false, &area).then_some(&light as &dyn Fn(Vec3) -> Option<Vec3>);
    let (took, shown) = draw(classic, &[0.0], grey);
    checks.push((
        "classic_sprite_unchanged",
        check(
            !took && shown[0] == Vec3::ONE,
            format!("lit {took}, {shown:?}"),
        ),
    ));
    // With no probe near, a sprite takes what the shader's tint gave it
    // before: with linear output, a linear factor of
    // mix(1, clamp(decode(ambient) * 1.45 + 0.22, 0.24, 1), 0.45).
    let (took, shown) = draw(Some(&nowhere), &[0.0], grey);
    let decoded = grey.powf(2.2);
    let before = Vec3::ONE.lerp(
        (decoded * 1.45 + Vec3::splat(0.22)).clamp(Vec3::splat(0.24), Vec3::ONE),
        0.45,
    );
    let now = shown[0].powf(2.2);
    checks.push((
        "no_probe_sprite_matches_old_tint",
        check(
            took && (now - before).abs().max_element() < 1e-4,
            format!("{now} for {before}"),
        ),
    ));
    let (took, shown) = draw(Some(&light), &[0.0, 10.0], grey);
    checks.push((
        "one_batch_two_rooms",
        check(
            took && near(shown[0], 0.1) && near(shown[1], 0.8),
            format!("{shown:?}"),
        ),
    ));
    checks
}

/// Whether an effect shader's sprites take the room's light under Enhanced
/// lighting (`particle_light`): alpha-blended ones that do not glow
/// (`glow`, the material's `glow.x`, at most 1). Smoke puffs, dust and
/// scorch marks on walls are alpha-blended. Added sprites (sparks, energy)
/// shine by their own light. A modulating sprite (a saber's burn mark)
/// multiplies the lit wall behind it already.
pub fn sprite_takes_light(blend: EffectBlend, glow: f32) -> bool {
    blend == EffectBlend::Alpha && glow <= 1.0
}
