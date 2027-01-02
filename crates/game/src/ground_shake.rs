//! The one place for everything that shakes the ground
//! (`docs/GROUND-SHAKES.md`).
//!
//! What shakes the ground hands a `Shake` to `GroundShakes`. What answers to
//! it, such as falling sand, reads them there. Neither knows the other. A
//! shake is only something to see, so each player's computer has its own.
//!
//! A mod's files say what shakes the ground: `shakes.toml` for visual effects
//! and traps, and `creatures/<model>.toml` for a creature's steps and for
//! moments in its animations. Without them nothing shakes.

use std::collections::{BTreeMap, VecDeque};

use bevy::prelude::*;
use record::ModSource;
use serde::Deserialize;

use crate::level_data::ModFileRef;
use crate::scene::{
    BodyClips, DormantCell, PrimaryScene, RenderOrigin, SceneModel, animation_seconds,
};

/// The most shakes that are remembered at once.
const MOST: usize = 128;
/// How long a shake is remembered after it ended, in seconds. Sand that it
/// brought down is still falling then.
const KEPT_S: f32 = 20.0;
const MOST_STRENGTH: f32 = 4.0;
const MOST_REACH_M: f32 = 500.0;
const MOST_LASTS_S: f32 = 30.0;
/// The seconds a shake lasts when nothing says so.
pub const JOLT_S: f32 = 0.3;
/// The weight whose step has a strength of 1, and how far that step reaches.
const FULL_WEIGHT_KG: f32 = 50_000.0;
const FULL_REACH_M: f32 = 35.0;
/// A lighter creature's steps do not shake the ground.
const LEAST_WEIGHT_KG: f32 = 1_000.0;

/// The ground shaking around one place.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shake {
    /// In game space, in metres.
    pub at: Vec3,
    /// How hard it shakes at the place itself. 1 is the step of an animal of
    /// 50 tonnes.
    pub strength: f32,
    /// Where it can no longer be felt, in metres.
    pub reach_m: f32,
    pub lasts_s: f32,
}

impl Shake {
    /// How strongly it is felt at `at` while it lasts.
    pub fn felt(&self, at: Vec3) -> f32 {
        let far = self.at.distance(at) / self.reach_m;
        let left = (1.0 - far * far).max(0.0);
        self.strength * left * left
    }
}

/// The shakes of the last seconds.
#[derive(Resource, Default)]
pub struct GroundShakes {
    recent: VecDeque<(f32, Shake)>,
}

impl GroundShakes {
    /// The ground starts to shake at `seconds`, on the clock of
    /// `scene::animation_seconds`. `KJK_SHAKE=off` keeps it still.
    pub fn shake(&mut self, shake: Shake, seconds: f32) {
        let fits = shake.at.is_finite() && shake.strength > 0.0 && shake.reach_m > 0.0;
        if !fits || crate::live_env::var("KJK_SHAKE").as_deref() == Some("off") {
            return;
        }
        self.recent
            .retain(|(from, old)| seconds - from < old.lasts_s + KEPT_S);
        if self.recent.len() >= MOST {
            self.recent.pop_front();
        }
        let shake = Shake {
            strength: shake.strength.min(MOST_STRENGTH),
            reach_m: shake.reach_m.min(MOST_REACH_M),
            lasts_s: shake.lasts_s.clamp(0.0, MOST_LASTS_S),
            ..shake
        };
        debug!(target: "ground_shake", "{shake:?} at {seconds}");
        self.recent.push_back((seconds, shake));
    }

    /// A foot of a creature of `weight_kg` lands at `at`. `own` is what the
    /// creature's file says of its steps. `harder` is 1 for a walk, and how
    /// many times the weight the foot lands with for a run or a jump.
    pub fn step(
        &mut self,
        at: Vec3,
        weight_kg: f32,
        own: Option<StepShake>,
        harder: f32,
        seconds: f32,
    ) {
        if let Some(shake) = step(at, weight_kg, own.unwrap_or(StepShake::PLAIN), harder) {
            self.shake(shake, seconds);
        }
    }

    /// Forgets them all, as when another area begins.
    pub fn clear(&mut self) {
        self.recent.clear();
    }

    /// The remembered shakes, each with the second it started at.
    pub fn recent(&self) -> impl Iterator<Item = (f32, &Shake)> {
        self.recent.iter().map(|(from, shake)| (*from, shake))
    }

    /// How strongly the ground shakes at `at` at `seconds`.
    pub fn strength(&self, at: Vec3, seconds: f32) -> f32 {
        self.recent()
            .filter(|(from, shake)| (0.0..=shake.lasts_s).contains(&(seconds - from)))
            .map(|(_, shake)| shake.felt(at))
            .sum()
    }
}

/// The shake of one landing foot, if it makes one.
fn step(at: Vec3, weight_kg: f32, own: StepShake, harder: f32) -> Option<Shake> {
    let heavy = weight_kg >= LEAST_WEIGHT_KG;
    if !heavy && own.strength.is_none() {
        return None;
    }
    let size = (weight_kg.max(0.0) / FULL_WEIGHT_KG).sqrt();
    let harder = harder.max(0.0).sqrt();
    Some(Shake {
        at,
        strength: own.strength.unwrap_or(size) * harder,
        reach_m: own.reach_m.unwrap_or(FULL_REACH_M * size) * harder,
        lasts_s: JOLT_S,
    })
}

/// `[step_shake]` in a creature's file: its steps where its weight alone does
/// not say it well.
#[derive(Clone, Copy, Debug, Default, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StepShake {
    pub strength: Option<f32>,
    pub reach_m: Option<f32>,
}

impl StepShake {
    /// The weight says everything.
    pub const PLAIN: StepShake = StepShake {
        strength: None,
        reach_m: None,
    };
}

/// `[[shake]]` in a creature's file: a moment in one of its animations that
/// shakes the ground.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AnimationShake {
    /// The animation's name in the model.
    pub animation: String,
    /// The seconds from the animation's start.
    pub at_s: f32,
    /// The part of the model that shakes the ground. Without it, the place is
    /// where the creature stands.
    pub bone: Option<String>,
    pub strength: f32,
    pub reach_m: f32,
    #[serde(default = "jolt_s")]
    pub lasts_s: f32,
}

fn jolt_s() -> f32 {
    JOLT_S
}

/// The numbers of a shake whose place is known only when it comes.
#[derive(Clone, Copy, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Numbers {
    pub strength: f32,
    pub reach_m: f32,
    #[serde(default = "jolt_s")]
    pub lasts_s: f32,
}

impl Numbers {
    pub fn at(self, at: Vec3) -> Shake {
        Shake {
            at,
            strength: self.strength,
            reach_m: self.reach_m,
            lasts_s: self.lasts_s,
        }
    }
}

/// The mods' `shakes.toml`: the visual effects and the traps that shake the
/// ground.
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ShakeFile {
    /// By the number or the name of a row of `visualeffects.2da`.
    #[serde(default)]
    effect: BTreeMap<String, Numbers>,
    /// By the number or the name of a row of `traps.2da`.
    #[serde(default)]
    trap: BTreeMap<String, Numbers>,
}

impl ShakeFile {
    /// The files of all `mods`. Of two that name the same row, the later one
    /// counts.
    pub fn read(mods: &[ModSource]) -> ShakeFile {
        let mut all = ShakeFile::default();
        for (label, text) in (mods.iter()).filter_map(|source| text(source, "shakes.toml")) {
            match toml::from_str::<ShakeFile>(&text) {
                Ok(file) => {
                    all.effect.extend(upper(file.effect));
                    all.trap.extend(upper(file.trap));
                }
                Err(why) => warn!("ground shake: {label}: {why}"),
            }
        }
        all
    }

    pub fn effect(&self, number: u16, name: &str) -> Option<Numbers> {
        named(&self.effect, number, name)
    }

    pub fn trap(&self, number: u16, name: &str) -> Option<Numbers> {
        named(&self.trap, number, name)
    }
}

fn upper(rows: BTreeMap<String, Numbers>) -> impl Iterator<Item = (String, Numbers)> {
    (rows.into_iter()).map(|(name, numbers)| (name.to_ascii_uppercase(), numbers))
}

fn named(rows: &BTreeMap<String, Numbers>, number: u16, name: &str) -> Option<Numbers> {
    rows.get(&name.to_ascii_uppercase())
        .or_else(|| rows.get(&number.to_string()))
        .copied()
}

/// The text of `source`'s file `path`, and where it is.
fn text(source: &ModSource, path: &str) -> Option<(String, String)> {
    if let ModSource::Dir(root) = source
        && !root.join(path).is_file()
    {
        return None;
    }
    let file = ModFileRef {
        source: source.clone(),
        path: path.into(),
    };
    let text = String::from_utf8(file.read().ok()?).ok()?;
    Some((file.label(), text))
}

/// The moments in the animations of `model` that shake the ground, from its
/// creature's file. The last mod that has the file counts.
pub fn animation_shakes(mods: &[ModSource], model: &str) -> Vec<AnimationShake> {
    let path = format!("creatures/{}.toml", model.to_ascii_lowercase());
    let Some((label, text)) = mods.iter().rev().find_map(|source| text(source, &path)) else {
        return Vec::new();
    };
    match moments(&text) {
        Ok(moments) => moments,
        Err(why) => {
            warn!("ground shake: {label}: {why}");
            Vec::new()
        }
    }
}

fn moments(text: &str) -> Result<Vec<AnimationShake>, String> {
    #[derive(Deserialize)]
    struct Creature {
        #[serde(default)]
        shake: Vec<AnimationShake>,
    }
    toml::from_str::<Creature>(text)
        .map(|creature| creature.shake)
        .map_err(|why| why.to_string())
}

pub struct GroundShakePlugin;

impl Plugin for GroundShakePlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<GroundShakes>().add_systems(
            PostUpdate,
            animations
                .run_if(resource_exists::<BodyClips>)
                .after(crate::play_view::Drawn),
        );
    }
}

/// A clip that was not seen for this long has started anew when it is seen
/// again, in seconds.
const FORGOTTEN_S: f32 = 1.0;
/// How far into a clip its first sight may be for a moment before it to
/// still count, in seconds.
const LATE_S: f32 = 0.25;
/// A clip that goes back to its start from this near its end has looped, in
/// seconds.
const LOOP_S: f32 = 0.5;

/// Whether a clip of `length` seconds that stood at `was` passed `at` on its
/// way to `now`. `was` is none for a clip that just began.
fn passed(at: f32, was: Option<f32>, now: f32, length: f32) -> bool {
    match was {
        None => at <= now && now - at < LATE_S,
        Some(was) if now >= was => was < at && at <= now,
        Some(was) => at <= now || (at > was && was > length - LOOP_S),
    }
}

/// What the bodies' clips showed last.
#[derive(Default)]
struct Seen {
    area: String,
    /// The moments of each model's animations, by the model's index.
    moments: BTreeMap<usize, Vec<AnimationShake>>,
    /// How far each clip was, and when.
    clips: BTreeMap<(usize, String), (f32, f32)>,
}

/// Shakes the ground at the moments in the creatures' animations.
#[allow(clippy::too_many_arguments)]
fn animations(
    (time, held): (Res<Time>, Res<console::AnimationTime>),
    primary: PrimaryScene,
    bodies: Res<BodyClips>,
    models: Query<(Entity, &SceneModel), Without<DormantCell>>,
    places: Query<&GlobalTransform>,
    origin: Option<Res<RenderOrigin>>,
    mut shakes: ResMut<GroundShakes>,
    mut seen: Local<Seen>,
) {
    let Some(scene) = primary.get() else { return };
    let seconds = animation_seconds(&time, &held);
    if seen.area != scene.area_data.area() {
        seen.area = scene.area_data.area().into();
        seen.clips.clear();
        shakes.clear();
    }
    let Seen { moments, clips, .. } = &mut *seen;
    if primary.is_changed() {
        moments.clear();
    }
    clips.retain(|_, (_, when)| (seconds - *when).abs() < FORGOTTEN_S);
    for (&index, playing) in &bodies.0 {
        let Some(placed) = scene.models.get(index) else {
            continue;
        };
        let moments = (moments.entry(index))
            .or_insert_with(|| animation_shakes(scene.area_data.mods(), &placed.ir.name));
        if moments.is_empty() {
            continue;
        }
        for (clip, now, _) in playing {
            let was = clips
                .insert((index, clip.name.clone()), (*now, seconds))
                .map(|(was, _)| was);
            for moment in moments.iter().filter(|moment| {
                moment.animation.eq_ignore_ascii_case(&clip.name)
                    && passed(moment.at_s, was, *now, clip.length)
            }) {
                let Some((root, model)) = models.iter().find(|(_, model)| model.index == index)
                else {
                    continue;
                };
                let bone = moment.bone.as_deref().and_then(|bone| {
                    let node = (placed.ir.node_index(bone))
                        .and_then(|node| model.nodes.get(node).copied());
                    if node.is_none() {
                        warn!("ground shake: {} has no bone {bone}", placed.ir.name);
                    }
                    node
                });
                let Ok(place) = places.get(bone.unwrap_or(root)) else {
                    continue;
                };
                let at = crate::scene::to_game_world(place.translation(), origin.as_deref());
                info!(
                    "ground shake: {} at {:.2} s of {}",
                    placed.ir.name, moment.at_s, clip.name
                );
                shakes.shake(
                    Shake {
                        at,
                        strength: moment.strength,
                        reach_m: moment.reach_m,
                        lasts_s: moment.lasts_s,
                    },
                    seconds,
                );
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HERE: Vec3 = Vec3::ZERO;

    fn shake(strength: f32, reach_m: f32) -> Shake {
        Shake {
            at: HERE,
            strength,
            reach_m,
            lasts_s: 1.0,
        }
    }

    #[test]
    fn a_shake_fades_with_the_distance_and_ends_at_its_reach() {
        let shake = shake(2.0, 40.0);
        assert_eq!(shake.felt(HERE), 2.0);
        assert!((shake.felt(Vec3::X * 20.0) - 1.125).abs() < 1e-4);
        assert_eq!(shake.felt(Vec3::X * 40.0), 0.0);
        assert_eq!(shake.felt(Vec3::X * 90.0), 0.0);
    }

    #[test]
    fn two_shakes_add_up_while_both_last() {
        let mut shakes = GroundShakes::default();
        shakes.shake(shake(1.0, 10.0), 5.0);
        shakes.shake(shake(0.5, 10.0), 5.5);
        assert_eq!(shakes.strength(HERE, 4.9), 0.0);
        assert_eq!(shakes.strength(HERE, 5.2), 1.0);
        assert_eq!(shakes.strength(HERE, 5.8), 1.5);
        assert_eq!(shakes.strength(HERE, 6.2), 0.5);
        assert_eq!(shakes.strength(HERE, 7.0), 0.0);
    }

    #[test]
    fn a_step_follows_from_the_weight() {
        let of = |weight, own, harder| step(HERE, weight, own, harder);
        let plain = StepShake::default();
        assert_eq!(of(80.0, plain, 1.0), None);
        // No run makes a light creature a heavy one.
        assert_eq!(of(900.0, plain, 2.5), None);
        let dragon = of(50_000.0, plain, 1.0).expect("a step");
        assert_eq!((dragon.strength, dragon.reach_m), (1.0, 35.0));
        let small = of(1_000.0, plain, 1.0).expect("a step");
        assert!((small.strength - 0.141).abs() < 0.01 && (small.reach_m - 4.95).abs() < 0.1);
        let runs = of(50_000.0, plain, 1.5).expect("a step");
        assert!(runs.strength > 1.2 && runs.reach_m > 42.0);
        let own = StepShake {
            strength: Some(0.0),
            reach_m: None,
        };
        let mut shakes = GroundShakes::default();
        shakes.step(HERE, 50_000.0, Some(own), 1.0, 0.0);
        assert_eq!(shakes.recent().count(), 0);
    }

    #[test]
    fn a_moment_is_passed_once_in_each_round_of_a_clip() {
        for (rate, at) in [(60.0, 1.2), (7.0, 1.2), (60.0, 0.0), (60.0, 1.9)] {
            let mut was = None;
            let mut count = 0;
            for frame in 0..(6.0 * rate) as i32 {
                let now = (frame as f32 / rate) % 2.0;
                count += i32::from(passed(at, was, now, 2.0));
                was = Some(now);
            }
            assert_eq!(count, 3, "{at} at {rate}");
        }
        // Begun again half way, it did not pass its end.
        assert!(!passed(1.8, Some(0.9), 0.1, 2.0));
        // First seen long after the moment, as when a save is loaded.
        assert!(!passed(0.2, None, 1.5, 2.0));
    }

    #[test]
    fn the_files_say_what_shakes() {
        let creature = r#"
            weight_kg = 50000
            [[foot]]
            bone = "paw"
            [[shake]]
            animation = "roar"
            at_s = 1.2
            bone = "head"
            strength = 1.5
            reach_m = 70
        "#;
        let moments = moments(creature).expect("a creature's file");
        assert_eq!(moments.len(), 1);
        assert_eq!(moments[0].bone.as_deref(), Some("head"));
        assert_eq!(moments[0].lasts_s, JOLT_S);
        let file: ShakeFile = toml::from_str(
            "[effect.3003]\nstrength = 0.6\nreach_m = 20\n[trap.TRAP_FLASH]\nstrength = 1\nreach_m = 5",
        )
        .expect("a file");
        assert!(file.effect(3003, "VFX_ANY").is_some());
        assert!(file.effect(3004, "VFX_ANY").is_none());
        assert!(file.trap(0, "trap_flash").is_some());
        assert!(toml::from_str::<ShakeFile>("[effect.3003]\nstrenght = 1").is_err());
    }
}
