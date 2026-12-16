//! The fights' effects as data, which the fight's drawing (`combat_fx`)
//! draws: the effect files read from Jedi Academy's (`Setup`, `load`), what
//! the other views ask it to play (`Bursts`, `Added`, `Contacts`), the set
//! they order themselves against (`FightDrawn`), and where a blaster bolt
//! is drawn along its way and from which gun (`drawn_line`, `gun_muzzle`).

use std::collections::{BTreeMap, BTreeSet};

use asset_ja::fx::{self, Spawned};
use asset_odyssey::texture::TextureIr;
use bevy::prelude::*;
use sim::SimId;

use crate::cast::Guns;
use crate::scene::game_to_bevy;
use crate::viewer::EffectBlend;
use crate::viewer_ja::Files;

const UNIT: f32 = asset_ja::UNIT;
/// JA's client frames, as the effects are timed (QUIRKS.md Q-0005).
const FRAME_MS: f32 = 1000.0 / 60.0;

/// How far a bolt flies (units) before it is drawn on its own way rather
/// than from the gun (`Path::launch`), and how far along its way the gun is
/// aimed: about 6.5 m, the barrel then a few degrees off the view.
pub const CONVERGE: f32 = 256.0;

/// How deep runners' effects are read.
const RUNNER_DEPTH: usize = 3;

/// A lightsaber's hit on a body sounds one of these (`EV_SABER_HIT`).
pub const BLADE_HIT_SOUNDS: [&str; 3] = [
    "sound/weapons/saber/saberhit1.wav",
    "sound/weapons/saber/saberhit2.wav",
    "sound/weapons/saber/saberhit3.wav",
];

/// A joined player's own blade meeting a body as its client draws it (I22
/// C20): `by` cut `victim` at `point` (units).
pub struct Contact {
    pub by: SimId,
    pub victim: SimId,
    pub point: Vec3,
}

/// The contacts found since the last frame (`play_view` adds, `combat_fx`
/// draws).
#[derive(Resource, Default)]
pub struct Contacts(pub Vec<Contact>);

/// An effect another view asks for: by name (one `load` was given, under
/// `effects/`), where (units), facing, at which moment (the view's ms),
/// played how many times at once.
pub struct Burst {
    pub effect: &'static str,
    pub at: Vec3,
    pub normal: Vec3,
    pub ms: f32,
    pub times: u32,
    /// Its whole axis (forward, left, up) where its roll matters (a
    /// power's, along the caster's aim); else one made from `normal`.
    pub axis: Option<[Vec3; 3]>,
}

/// The effects asked for since the last frame.
#[derive(Resource, Default)]
pub struct Bursts(pub Vec<Burst>);

/// Primitives other views made themselves since the last frame (a beam),
/// drawn with the impacts.
#[derive(Resource, Default)]
pub struct Added(pub Vec<Spawned>);

/// The fight's drawing (`combat_fx`): views that ask for effects run
/// before it.
#[derive(SystemSet, Debug, Clone, PartialEq, Eq, Hash)]
pub struct FightDrawn;

/// Every sound the fight asks for itself (`sound::load`; the effects' own
/// are `Setup::sounds`).
pub fn sounds() -> impl Iterator<Item = String> {
    BLADE_HIT_SOUNDS.into_iter().map(String::from)
}

/// The fight's effects, read from JA's files, with their shaders' textures
/// and blends.
pub struct Setup {
    /// The effects other views ask for by name (`Bursts`).
    pub named: BTreeMap<&'static str, fx::Effect>,
    /// The effects runners play, by name.
    pub runners: BTreeMap<String, fx::Effect>,
    pub textures: BTreeMap<String, TextureIr>,
    pub blends: BTreeMap<String, EffectBlend>,
}

impl Setup {
    /// Procedural stand-in setup used when Jedi Academy assets are not loaded:
    /// provides wall-drag sparks (`sparks/spark_nosnd`), wall scorch/glow marks,
    /// and body burn/ember textures alongside the caller's flare and grenade glow.
    pub fn stand_in(
        mut textures: BTreeMap<String, TextureIr>,
        mut blends: BTreeMap<String, EffectBlend>,
    ) -> Setup {
        use crate::weapons::{procedural_rgba8, smoothstep};
        use asset_odyssey::texture::Blending;

        const WALL_SPARKS_EFX: &[u8] = br#"
repeatDelay 105
Line
{
	count 2 4
	life 110
	cullrange 1000
	origin2 6 -10 -10 12 10 10
	alpha { start 0.35 1.0 end 0 flags linear }
	size { start 0.25 0.5 }
	shaders [ gfx/misc/spark ]
}
Tail
{
	count 1 2
	life 650 900
	cullrange 1000
	intensity 0.3 0.5
	velocity 120 -80 -80 250 80 80
	gravity -360 -450
	size { start 0.3 0.45 }
	length { start 4 10 end 0.1 1 flags linear }
	shaders [ gfx/misc/spark ]
}
"#;
        let mut named = BTreeMap::new();
        if let Ok(group) = fmt_ja::efx::parse(WALL_SPARKS_EFX) {
            named.insert("sparks/spark_nosnd", fx::effect(&group));
        }

        let mut add_tex = |name: &str, blend: EffectBlend, tex: TextureIr| {
            let key = name.to_ascii_lowercase();
            textures.entry(key.clone()).or_insert(tex);
            blends.entry(key).or_insert(blend);
        };

        let spark = procedural_rgba8(64, 64, Blending::Additive, |u, v| {
            let dx = 2.0 * u - 1.0;
            let dy = 2.0 * v - 1.0;
            let across = (-9.0 * dx * dx).exp();
            let along = (-3.0 * dy * dy).exp() * smoothstep(1.0, 0.8, dy.abs());
            let s = (across * along).min(1.0);
            [s, s * 0.82, s * 0.42, 1.0]
        });
        add_tex("gfx/misc/spark", EffectBlend::Add, spark);

        let scorch_dot = procedural_rgba8(64, 64, Blending::Default, |u, v| {
            let dx = 2.0 * u - 1.0;
            let dy = 2.0 * v - 1.0;
            let r = (dx * dx + dy * dy).sqrt();
            let a = (-4.5 * r * r).exp() * smoothstep(1.0, 0.72, r) * 0.85;
            [0.03, 0.025, 0.02, a]
        });
        let ember_dot = procedural_rgba8(64, 64, Blending::Additive, |u, v| {
            let dx = 2.0 * u - 1.0;
            let dy = 2.0 * v - 1.0;
            let r = (dx * dx + dy * dy).sqrt();
            let s = (-5.0 * r * r).exp() * smoothstep(1.0, 0.75, r);
            [s, s * 0.38, s * 0.06, 1.0]
        });
        let scorch_band = procedural_rgba8(64, 64, Blending::Default, |u, v| {
            let dx = (2.0 * u - 1.0).abs();
            let dy = (2.0 * v - 1.0).abs();
            let a = (-7.0 * dy * dy).exp()
                * smoothstep(1.0, 0.78, dy)
                * smoothstep(1.0, 0.82, dx)
                * 0.82;
            [0.03, 0.025, 0.02, a]
        });
        let ember_band = procedural_rgba8(64, 64, Blending::Additive, |u, v| {
            let dx = (2.0 * u - 1.0).abs();
            let dy = (2.0 * v - 1.0).abs();
            let s = (-8.5 * dy * dy).exp() * smoothstep(1.0, 0.78, dy) * smoothstep(1.0, 0.82, dx);
            [s, s * 0.36, s * 0.05, 1.0]
        });
        let flash = procedural_rgba8(64, 64, Blending::Additive, |u, v| {
            let dx = 2.0 * u - 1.0;
            let dy = 2.0 * v - 1.0;
            let r = (dx * dx + dy * dy).sqrt();
            let s = (-4.0 * r * r).exp() * smoothstep(1.0, 0.8, r);
            [s, s * 0.94, s * 0.84, 1.0]
        });

        add_tex(wall_marks::BURN, EffectBlend::Alpha, scorch_dot.clone());
        add_tex(wall_marks::GLOW, EffectBlend::Add, ember_dot.clone());
        add_tex(body_marks::BURN, EffectBlend::Alpha, scorch_band);
        add_tex(body_marks::GLOW, EffectBlend::Add, ember_band);
        add_tex(body_marks::BOLT_BURN, EffectBlend::Alpha, scorch_dot);
        add_tex(body_marks::BOLT_EMBERS, EffectBlend::Add, ember_dot);
        add_tex(body_marks::BOLT_FLASH, EffectBlend::Add, flash);

        Setup {
            named,
            runners: BTreeMap::new(),
            textures,
            blends,
        }
    }

    /// Merges another loaded effect set (such as mod ambient effects) into this one.
    pub fn extend(&mut self, other: Setup) {
        self.named.extend(other.named);
        self.runners.extend(other.runners);
        self.textures.extend(other.textures);
        self.blends.extend(other.blends);
    }
}

/// Reads `named` for the other views' `Bursts`, with `shaders` no effect
/// names; what is missing or not
/// supported goes to the notes.
pub fn load(
    files: &Files,
    named: &[&'static str],
    shaders: &[&str],
    notes: &mut Vec<String>,
) -> Setup {
    let named: BTreeMap<&'static str, fx::Effect> = named
        .iter()
        .map(|&name| {
            let effect =
                crate::viewer_ja::effect_file(files, &format!("effects/{name}.efx"), notes);
            (name, effect)
        })
        .collect();
    // The effects runners play, read as deep as `RUNNER_DEPTH`.
    let mut runners: BTreeMap<String, fx::Effect> = BTreeMap::new();
    let mut wanted: BTreeSet<String> = named.values().flat_map(runs_of).collect();
    for _ in 0..RUNNER_DEPTH {
        for name in std::mem::take(&mut wanted) {
            if runners.contains_key(&name) {
                continue;
            }
            let effect =
                crate::viewer_ja::effect_file(files, &format!("effects/{name}.efx"), notes);
            wanted.extend(runs_of(&effect));
            runners.insert(name, effect);
        }
    }
    let mut shaders: Vec<String> = named
        .values()
        .chain(runners.values())
        .flat_map(|effect| &effect.templates)
        .flat_map(|template| &template.shaders)
        .map(String::as_str)
        .chain(shaders.iter().copied())
        .map(str::to_ascii_lowercase)
        .collect();
    shaders.sort();
    shaders.dedup();
    let (textures, missing) = crate::viewer_ja::textures(files, &shaders);
    if !missing.is_empty() {
        notes.push(format!(
            "combat effects: no texture for {}",
            missing.join(", ")
        ));
    }
    let blends = crate::viewer_ja::effect_blends(files, shaders, notes);
    Setup {
        named,
        runners,
        textures,
        blends,
    }
}

/// The effects `effect`'s runners play.
fn runs_of(effect: &fx::Effect) -> Vec<String> {
    effect
        .templates
        .iter()
        .filter(|t| t.kind == fx::Kind::Runner)
        .flat_map(|t| t.play.iter().cloned())
        .collect()
}

impl Setup {
    /// Every sound its effects may play.
    pub fn sounds(&self) -> impl Iterator<Item = &str> {
        self.named
            .values()
            .chain(self.runners.values())
            .flat_map(|effect| &effect.templates)
            .flat_map(|template| &template.sounds)
            .map(String::as_str)
    }
}

/// A session's effects, put into `app`: their meshes are made on the next
/// frame by the fight's drawing (`combat_fx`).
pub fn install(app: &mut World, setup: Setup) {
    app.insert_resource(Pending(Some(setup)));
}

#[derive(Resource)]
pub struct Pending(pub Option<Setup>);

/// Where a bolt from `base` (units) at `velocity` (units per second),
/// leaving the gun `launch` off its way, is drawn `t` ms after it was
/// fired, and its way as drawn there (a unit vector, toward where it will be
/// a frame on). It is drawn off its way by all of `launch` at first and by
/// none once `converge` units out, in step with the way flown.
pub fn drawn_line_over(
    (base, velocity, launch): (Vec3, Vec3, Vec3),
    converge: f32,
    t: f32,
) -> (Vec3, Vec3) {
    let at = |t: f32| {
        let off =
            launch * (1.0 - velocity.length() * t / 1000.0 / converge.max(1.0)).clamp(0.0, 1.0);
        base + velocity * (t / 1000.0) + off
    };
    let (here, next) = (at(t), at(t + FRAME_MS));
    (
        here,
        (next - here).normalize_or(velocity.normalize_or(Vec3::Y)),
    )
}

/// [`drawn_line_over`] closing over the default `CONVERGE` units.
pub(crate) fn drawn_line((base, velocity, launch): (Vec3, Vec3, Vec3), t: f32) -> (Vec3, Vec3) {
    drawn_line_over((base, velocity, launch), CONVERGE, t)
}

/// Where `who`'s gun in `hand` (`Guns`) as drawn lets its shots out
/// (units), if it holds one with a muzzle.
pub fn gun_muzzle(
    guns: &Guns,
    places: &Query<&GlobalTransform>,
    (who, hand): (SimId, u8),
) -> Option<Vec3> {
    let guns = guns.0.get(&who)?;
    let (root, muzzle) = guns[usize::from(hand.min(1))].or(guns[0])?;
    let place = places.get(root).ok()?;
    Some(game_to_bevy().inverse() * place.transform_point(muzzle) / UNIT)
}

/// What the saber marks on the walls (`saber_marks`) are drawn from: the
/// cuts the blades make, and the shaders the fights' effects load for them.
pub mod wall_marks {
    use bevy::prelude::*;

    pub const BURN: &str = "gfx/damage/rivetmark";
    pub const GLOW: &str = "gfx/effects/saberDamageGlow";
    /// The shaders the marks are drawn with.
    pub const SHADERS: &[&str] = &[BURN, GLOW];

    /// Where a blade dragged along a wall since the last strip: from, to (units),
    /// the wall's normal there, when (the view's ms), and how many client frames
    /// it took.
    #[derive(Clone, Copy, Debug)]
    pub struct Cut {
        pub from: Vec3,
        pub to: Vec3,
        pub normal: Vec3,
        pub ms: f32,
        pub frames: u32,
        /// Seeds the strip's random numbers.
        pub seed: (u32, u32),
    }

    /// The cuts made since the marks were last drawn.
    #[derive(Resource, Default)]
    pub struct Cuts(pub Vec<Cut>);
}

/// The textures the marks on bodies (`body_marks`) draw, which the fights'
/// effects load.
pub mod body_marks {
    /// The textures the mark's stages draw (files, not shaders: a shader name
    /// gives its first stage only): the burn band, then the glow streak.
    pub const BURN: &str = "gfx/damage/saberburnmark2.tga";
    pub const GLOW: &str = "gfx/damage/saberglowmark.jpg";
    /// The textures of a bolt burn's three layers: the burn, its embers and the
    /// flash of the hit.
    pub const BOLT_BURN: &str = "gfx/damage/bodyburnmark2.tga";
    pub const BOLT_EMBERS: &str = "gfx/damage/bodyburnmark_glow.jpg";
    pub const BOLT_FLASH: &str = "gfx/effects/whiteglow.jpg";
    /// The textures the combat effects load for the marks.
    pub const TEXTURES: &[&str] = &[BURN, GLOW, BOLT_BURN, BOLT_EMBERS, BOLT_FLASH];
}
