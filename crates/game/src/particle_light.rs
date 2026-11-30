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
//! An emitter keeps the area's flat ambient, as before, under Classic
//! lighting, under `KJK_PROBES=off`, in an area with no probes, and where
//! no probe with light is near it. `KJK_PARTICLE_LIGHT=off` draws every
//! particle as before, to compare pictures.

use std::sync::OnceLock;

use bevy::ecs::system::SystemParam;
use bevy::prelude::*;

use crate::light_probes::{self, AreaProbes, Mode};
use crate::material::{AreaLights, GpuLight};
use crate::model_fx::{ModelFx, RoomLightAt, Spray};
use crate::scene::{Culling, SceneContent, SceneLights};
use crate::viewer::LoadedScene;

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
pub(crate) struct ParticleLight<'w> {
    scene: Option<Res<'w, SceneContent>>,
    culling: Option<Res<'w, Culling>>,
    area: Option<Res<'w, AreaLights>>,
    lamps: Option<Res<'w, SceneLights>>,
}

/// The room's light of a scene whose particles take it this frame.
struct Lookup<'a> {
    loaded: &'a LoadedScene,
    culling: &'a Culling,
    lamps: &'a [GpuLight],
}

impl Lookup<'_> {
    /// The room's light on a particle at `at` (Bevy space), or `None` where
    /// no probe with light is near.
    fn at(&self, at: Vec3) -> Option<Vec3> {
        let at = light_probes::to_game(at);
        let room = self.culling.fight.room_of(&self.loaded.rooms, at);
        light_probes::particle_light(
            &self.loaded.probes,
            (&self.loaded.rooms, room),
            at,
            self.lamps,
            self.loaded.baked,
        )
    }
}

impl ParticleLight<'_> {
    /// The scene's room light, when its particles take it this frame.
    fn lookup(&self) -> Option<Lookup<'_>> {
        let loaded = &self.scene.as_ref()?.0;
        let enhanced = self.area.as_ref()?.0.enhanced != 0;
        lit(enhanced, &loaded.probes).then_some(Lookup {
            loaded,
            culling: self.culling.as_ref()?,
            lamps: self
                .lamps
                .as_deref()
                .map_or(&[][..], |lamps| lamps.all.as_slice()),
        })
    }

    /// Each of `sprays` of a model's effects `fx` lit by the room's light at
    /// its emitter, `dt` seconds on (`Spray::light_by`). Each spray's
    /// emitter is at the origin of its transform in `spaces`, which is in
    /// the space of the entity the spray hangs from (`Spray::parent`).
    /// `globals` says where that entity is.
    pub(crate) fn light_sprays(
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
}

/// `kjk sim probes`' particle light group: smoke in a room whose probes are
/// all at 0.1, an added emitter in the same room, Classic lighting, a
/// script's red in a room at 0.5, and an emitter carried from a dark room
/// into a bright one.
#[cfg(feature = "probes")]
pub fn probes() -> crate::probe_kit::Checks {
    use crate::light_probes::{Probe, RoomProbes};
    use crate::model_fx::{Blend, lit_colours};
    use crate::probe_kit::check;

    /// One room whose probes stand on a 3 by 3 grid round the origin, 1 m
    /// up, every side of each at `level`.
    fn room_at(level: f32) -> AreaProbes {
        let probes = (-1..=1)
            .flat_map(|x| (-1..=1).map(move |y| Vec3::new(x as f32, y as f32, 1.0)))
            .map(|at| Probe {
                at,
                light: [Vec3::splat(level); 6],
                lit: true,
                direct_scale: 1.0,
                sun: 0.0,
                sun2: 0.0,
            })
            .collect();
        AreaProbes {
            rooms: vec![RoomProbes::new(probes)],
            ..default()
        }
    }
    let light_in = |level: f32| {
        light_probes::particle_light(&room_at(level), (&[], Some(0)), Vec3::Z, &[], false)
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
    let none =
        light_probes::particle_light(&AreaProbes::default(), (&[], Some(0)), Vec3::Z, &[], false);
    checks.push((
        "no_probe_keeps_area_light",
        check(none.is_none(), format!("{none:?}")),
    ));
    checks
}
