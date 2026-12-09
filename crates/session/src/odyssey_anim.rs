//! Odyssey-native animation driver, 0.15 s runtime cross-fade between
//! `JaHybrid` and `OdysseyNative`, clean-room KOTOR supermodel clip selection,
//! and paired combat choreography playback (PR 5.4).
//!
//! Designed to run both:
//! - Alongside Jedi Academy (`AnimationRigMode::JaHybrid <-> OdysseyNative`),
//!   cross-fading bone transforms smoothly over 0.15 s with zero entity respawn
//!   or asset reload when `ActiveSimModes::locomotion_mode()` switches live.
//! - Completely standalone when Jedi Academy is not installed or mounted
//!   (`ja_available == false`), driving humanoids (`s_male02`/`s_female02`) and
//!   creatures directly from KOTOR's own `.mdl`/`.mdx` animation clips.

use std::collections::BTreeMap;
use std::sync::Arc;

use asset_odyssey::anim::{AnimationIr, NodeTrack};
use sim::combat::effects::state as effect_state;
use sim::combat::sheet::Sheet;
use sim::ground_nav::EXCHANGE_FLAG_DEFLECTED;
use sim::hooks::SimModeSpec;
use sim::script::effects::Hold;
use sim::{
    ActiveSimModes, CombatExchange, CombatExchangeKind, EntityState, LocomotionMode, SimId,
    Snapshot, WeaponGripStyle,
};

/// Local bone transform `(translation [x, y, z], rotation quaternion [x, y, z, w])`.
pub type BonePose = ([f32; 3], [f32; 4]);

/// Identity quaternion `[x, y, z, w]`.
pub const QUAT_IDENTITY: [f32; 4] = [0.0, 0.0, 0.0, 1.0];

/// Cross-fade duration (seconds) when switching live between `JaHybrid` and
/// `OdysseyNative`.
pub const CROSS_FADE_DURATION_S: f32 = 0.15;

/// Cross-fade duration (milliseconds).
pub const CROSS_FADE_DURATION_MS: f64 = 150.0;

/// Speed threshold (m/s) above which an actor is considered walking rather
/// than standing idle.
const WALK_SPEED_THRESHOLD_MPS: f32 = 0.20;

/// Speed threshold (m/s) above which a moving actor switches from walk to run.
const RUN_SPEED_THRESHOLD_MPS: f32 = 2.40;

/// HP ratio threshold below which injured idle/walk/run clips (`pauseinj`,
/// `walkinj`, `runinj`) are selected.
const INJURED_HP_RATIO: f32 = 0.25;

/// Which animation rig drives humanoid characters at runtime (PR 5.4).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum AnimationRigMode {
    /// Retargeted Jedi Academy Ghoul2 skeleton with KOTOR gait and scripted
    /// overlays (stock KJK).
    #[default]
    JaHybrid,
    /// Native Odyssey supermodel (`s_male02`/`s_female02`/creature MDL) clips
    /// and paired combat choreography; requires zero Jedi Academy assets.
    OdysseyNative,
}

impl AnimationRigMode {
    /// Resolves the active rig mode from the simulation's [`LocomotionMode`],
    /// whether Jedi Academy assets are available, and whether an active mod
    /// explicitly requests `[presentation].anim_driver = "odyssey_native"`.
    ///
    /// When Jedi Academy assets are absent (`ja_available == false`), always
    /// selects [`AnimationRigMode::OdysseyNative`] so the game runs standalone.
    pub const fn resolve(
        locomotion: LocomotionMode,
        ja_available: bool,
        force_odyssey_driver: bool,
    ) -> Self {
        if !ja_available || force_odyssey_driver {
            return Self::OdysseyNative;
        }
        match locomotion {
            LocomotionMode::GroundNav => Self::OdysseyNative,
            LocomotionMode::JaDefault => Self::JaHybrid,
        }
    }

    /// Resolves the active rig mode directly from a replicated [`Snapshot`] and
    /// the profile's `[sim]` mode specifications.
    pub fn from_snapshot(
        snapshot: &Snapshot,
        specs: &[SimModeSpec],
        ja_available: bool,
        force_odyssey_driver: bool,
    ) -> Self {
        let modes = ActiveSimModes::new(snapshot.active_sim_modes.clone(), specs);
        Self::resolve(modes.locomotion_mode(), ja_available, force_odyssey_driver)
    }

    /// Resolves the active rig mode from a live [`ActiveSimModes`] resource.
    pub fn from_sim_modes(
        modes: &ActiveSimModes,
        ja_available: bool,
        force_odyssey_driver: bool,
    ) -> Self {
        Self::resolve(modes.locomotion_mode(), ja_available, force_odyssey_driver)
    }
}

/// Per-actor 0.15 s pose cross-fade state machine for seamless mid-gameplay
/// transitions between [`AnimationRigMode::JaHybrid`] and
/// [`AnimationRigMode::OdysseyNative`] with zero model or texture reloads.
#[derive(Debug, Clone)]
pub struct RigModeCrossFade {
    current: AnimationRigMode,
    previous: Option<AnimationRigMode>,
    transition_start_ms: Option<f64>,
    duration_ms: f64,
    from_pose: Vec<BonePose>,
}

impl Default for RigModeCrossFade {
    fn default() -> Self {
        Self::new(AnimationRigMode::JaHybrid)
    }
}

impl RigModeCrossFade {
    /// Creates a steady-state cross-fade controller starting in `initial`.
    pub fn new(initial: AnimationRigMode) -> Self {
        Self {
            current: initial,
            previous: None,
            transition_start_ms: None,
            duration_ms: CROSS_FADE_DURATION_MS,
            from_pose: Vec::new(),
        }
    }

    /// Active target rig mode.
    pub const fn mode(&self) -> AnimationRigMode {
        self.current
    }

    /// Outgoing rig mode while a transition is in flight.
    pub const fn previous(&self) -> Option<AnimationRigMode> {
        self.previous
    }

    /// Configured cross-fade duration (milliseconds; default `150.0`).
    pub const fn duration_ms(&self) -> f64 {
        self.duration_ms
    }

    /// Updates the target rig mode at `now_ms`. Returns `true` if a new
    /// cross-fade transition began on this call (caller should capture the
    /// outgoing bone pose via [`Self::capture_from_pose`]).
    pub fn set_target(&mut self, target: AnimationRigMode, now_ms: f64) -> bool {
        if target == self.current {
            if self.blend_weight(now_ms) >= 1.0 {
                self.previous = None;
                self.transition_start_ms = None;
                self.from_pose.clear();
            }
            return false;
        }
        // If reversing mid-fade back to the outgoing mode, start from the
        // complementary elapsed fraction so the pose never pops.
        let prev_weight = self.blend_weight(now_ms);
        let reverse = self.previous == Some(target) && prev_weight < 1.0;
        self.previous = Some(self.current);
        self.current = target;
        if reverse {
            let carried_ms = f64::from(1.0 - prev_weight) * self.duration_ms;
            self.transition_start_ms = Some(now_ms - carried_ms);
        } else {
            self.transition_start_ms = Some(now_ms);
        }
        true
    }

    /// Restarts a fade in flight at weight `0.0` at `now_ms`, for a caller
    /// whose captured pose ([`Self::capture_from_pose`]) is the pose drawn on
    /// screen at that moment rather than the outgoing mode's own pose.
    ///
    /// [`Self::set_target`] reverses a fade with the complementary weight,
    /// which is right when both modes' poses are blended live. A captured
    /// on-screen pose already shows the part of the fade that has played,
    /// so starting it at the complementary weight would jump the pose
    /// partway toward the target in one frame.
    pub fn restart_from_capture(&mut self, now_ms: f64) {
        if self.previous.is_some() {
            self.transition_start_ms = Some(now_ms);
        }
    }

    /// Snapshots the outgoing bone local `(translation, rotation)` transforms
    /// at the exact instant a mode transition begins.
    pub fn capture_from_pose(&mut self, pose: Vec<BonePose>) {
        self.from_pose = pose
            .into_iter()
            .map(|(t, r)| (finite_vec3(t), safe_normalize(r)))
            .collect();
    }

    /// Linear blend weight `[0.0, 1.0]` of the incoming [`Self::mode`] at
    /// `now_ms`: `0.0` at the moment of switch, `0.5` at `75 ms`, `1.0` at
    /// `>= 150 ms` (or when no transition is active).
    pub fn blend_weight(&self, now_ms: f64) -> f32 {
        let Some(start) = self.transition_start_ms else {
            return 1.0;
        };
        if self.duration_ms <= 0.0 {
            return 1.0;
        }
        (((now_ms - start) / self.duration_ms).clamp(0.0, 1.0)) as f32
    }

    /// Whether a cross-fade transition is still active at `now_ms`.
    pub fn is_fading(&self, now_ms: f64) -> bool {
        self.transition_start_ms.is_some() && self.blend_weight(now_ms) < 1.0
    }

    /// Captured outgoing bone pose (if any).
    pub fn from_pose(&self) -> &[BonePose] {
        &self.from_pose
    }

    /// Clears transition state once `blend_weight(now_ms) >= 1.0`.
    pub fn finish_if_complete(&mut self, now_ms: f64) -> bool {
        if self.blend_weight(now_ms) >= 1.0 {
            self.previous = None;
            self.transition_start_ms = None;
            self.from_pose.clear();
            true
        } else {
            false
        }
    }
}

/// Blends two equal-length bone transform arrays smoothly using linear
/// translation interpolation and shortest-arc normalized quaternion slerp.
pub fn blend_bone_poses(from: &[BonePose], to: &[BonePose], weight: f32) -> Vec<BonePose> {
    let w = weight.clamp(0.0, 1.0);
    let len = from.len().min(to.len());
    let mut out = Vec::with_capacity(len);
    for i in 0..len {
        let (ft, fr) = from[i];
        let (tt, tr) = to[i];
        let ft = finite_vec3(ft);
        let tt = if tt.iter().all(|v| v.is_finite()) {
            tt
        } else {
            ft
        };
        out.push((vec3_lerp(ft, tt, w), quat_slerp(fr, tr, w)));
    }
    out
}

fn finite_vec3(v: [f32; 3]) -> [f32; 3] {
    if v.iter().all(|c| c.is_finite()) {
        v
    } else {
        [0.0; 3]
    }
}

/// Linear interpolation between two 3D vectors.
pub fn vec3_lerp(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    [
        a[0] + (b[0] - a[0]) * t,
        a[1] + (b[1] - a[1]) * t,
        a[2] + (b[2] - a[2]) * t,
    ]
}

/// Normalizes a quaternion `[x, y, z, w]`, falling back to [`QUAT_IDENTITY`].
pub fn safe_normalize(q: [f32; 4]) -> [f32; 4] {
    if !q.iter().all(|c| c.is_finite()) {
        return QUAT_IDENTITY;
    }
    let len_sq = q[0] * q[0] + q[1] * q[1] + q[2] * q[2] + q[3] * q[3];
    if len_sq > 1e-8 {
        let inv = 1.0 / len_sq.sqrt();
        [q[0] * inv, q[1] * inv, q[2] * inv, q[3] * inv]
    } else {
        QUAT_IDENTITY
    }
}

/// Shortest-arc spherical linear interpolation between two quaternions `[x, y, z, w]`.
pub fn quat_slerp(a: [f32; 4], b: [f32; 4], t: f32) -> [f32; 4] {
    let a = safe_normalize(a);
    let mut b = safe_normalize(b);
    let mut dot = a[0] * b[0] + a[1] * b[1] + a[2] * b[2] + a[3] * b[3];
    if dot < 0.0 {
        dot = -dot;
        b = [-b[0], -b[1], -b[2], -b[3]];
    }
    let t = t.clamp(0.0, 1.0);
    if dot > 0.9995 {
        return safe_normalize([
            a[0] + (b[0] - a[0]) * t,
            a[1] + (b[1] - a[1]) * t,
            a[2] + (b[2] - a[2]) * t,
            a[3] + (b[3] - a[3]) * t,
        ]);
    }
    // The angle between the two rotations comes from `atan2(sin, cos)`, because
    // the platform's own `acos` and `sin` differ in their last bits between C
    // libraries (see this crate's `clippy.toml`).
    let theta = collision::trig::atan2_deg((1.0 - dot * dot).max(0.0).sqrt(), dot).to_radians();
    let sin_theta = collision::trig::sin_cos(theta).0.max(1e-6);
    let w0 = collision::trig::sin_cos((1.0 - t) * theta).0 / sin_theta;
    let w1 = collision::trig::sin_cos(t * theta).0 / sin_theta;
    safe_normalize([
        a[0] * w0 + b[0] * w1,
        a[1] * w0 + b[1] * w1,
        a[2] * w0 + b[2] * w1,
        a[3] * w0 + b[3] * w1,
    ])
}

/// Unit quaternion representing a rotation of `angle_rad` around `+Z`.
pub fn quat_from_rotation_z(angle_rad: f32) -> [f32; 4] {
    let (sin_half, cos_half) = collision::trig::sin_cos(0.5 * angle_rad);
    [0.0, 0.0, sin_half, cos_half]
}

/// Status-effect animation loop active on an actor in `OdysseyNative` mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum OdysseyStatusLoop {
    #[default]
    None,
    Stun,
    DroidStun,
    Fear,
    Paralyzed,
    Sleep,
    Choke,
    Whirlwind,
    Knockdown,
}

/// Snapshot-derived actor presentation inputs for `OdysseyNative` clip
/// selection.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct OdysseyActorState {
    pub entity_id: SimId,
    pub grip: WeaponGripStyle,
    pub is_creature: bool,
    pub is_k1: bool,
    pub alive: bool,
    pub dying_just_started: bool,
    pub in_combat: bool,
    pub weapon_drawn: bool,
    pub stealth: bool,
    pub speed_mps: f32,
    pub running: bool,
    pub hp_ratio: f32,
    pub status: OdysseyStatusLoop,
    pub idle_variant: u8,
}

impl Default for OdysseyActorState {
    fn default() -> Self {
        Self {
            entity_id: SimId(0),
            grip: WeaponGripStyle::Unarmed,
            is_creature: false,
            is_k1: true,
            alive: true,
            dying_just_started: false,
            in_combat: false,
            weapon_drawn: false,
            stealth: false,
            speed_mps: 0.0,
            running: false,
            hp_ratio: 1.0,
            status: OdysseyStatusLoop::None,
            idle_variant: 0,
        }
    }
}

impl OdysseyActorState {
    /// Derives [`OdysseyActorState`] cleanly from a replicated [`EntityState`]
    /// and its effective [`Sheet`].
    pub fn from_snapshot_entity(
        entity: &EntityState,
        sheet: &Sheet,
        is_creature: bool,
        is_k1: bool,
        now_ms: u64,
    ) -> Self {
        let grip = WeaponGripStyle::from_sheet(sheet, is_creature);
        let vel = entity.velocity;
        let speed_mps = (vel[0] * vel[0] + vel[1] * vel[1]).sqrt();
        let running = speed_mps >= RUN_SPEED_THRESHOLD_MPS;
        let Some(f) = entity.fighter else {
            return Self {
                entity_id: entity.id,
                grip,
                is_creature,
                is_k1,
                speed_mps,
                running,
                ..Self::default()
            };
        };
        let alive = f.alive();
        let max_hp = (i32::from(sheet.max_hp) * 100).max(1);
        let hp_ratio = (f.hp.max(0) as f32 / max_hp as f32).clamp(0.0, 1.0);
        let in_combat = f.combat_until > now_ms || f.target.is_some();
        let weapon_drawn = !f.weapon_away(now_ms);
        let stealth = f.covert.stealth || f.effects.invisible(now_ms).0;
        let status = status_from_fighter(&f, now_ms);
        let idle_variant = ((now_ms / 4000).wrapping_add(u64::from(entity.id.0)) % 2) as u8;
        Self {
            entity_id: entity.id,
            grip,
            is_creature,
            is_k1,
            alive,
            dying_just_started: false,
            in_combat,
            weapon_drawn,
            stealth,
            speed_mps,
            running,
            hp_ratio,
            status,
            idle_variant,
        }
    }
}

fn status_from_fighter(f: &sim::combat::Fighter, now_ms: u64) -> OdysseyStatusLoop {
    if f.saber.floored() {
        return OdysseyStatusLoop::Knockdown;
    }
    if f.force.stunned(now_ms) {
        return match f.force.hold {
            Hold::Whirlwind => OdysseyStatusLoop::Whirlwind,
            Hold::Choke => OdysseyStatusLoop::Choke,
            Hold::Fear => OdysseyStatusLoop::Fear,
            Hold::Paralyze => OdysseyStatusLoop::Paralyzed,
            Hold::Sleep => OdysseyStatusLoop::Sleep,
            Hold::DroidStun => OdysseyStatusLoop::DroidStun,
            Hold::Stun | Hold::Ears => OdysseyStatusLoop::Stun,
        };
    }
    if f.force.state_until > now_ms {
        return match f.force.state {
            effect_state::WHIRLWIND => OdysseyStatusLoop::Whirlwind,
            effect_state::CHOKE => OdysseyStatusLoop::Choke,
            effect_state::HORRIFIED => OdysseyStatusLoop::Fear,
            effect_state::PARALYZED => OdysseyStatusLoop::Paralyzed,
            effect_state::SLEEP => OdysseyStatusLoop::Sleep,
            effect_state::DROID_STUN => OdysseyStatusLoop::DroidStun,
            effect_state::STUNNED | effect_state::DROID_SCRAMBLE => OdysseyStatusLoop::Stun,
            _ => OdysseyStatusLoop::None,
        };
    }
    OdysseyStatusLoop::None
}

/// Case-insensitive catalog of native Odyssey animation clips available on a
/// character's supermodel (`s_male02`/`s_female02`/creature MDL), usable
/// completely without Jedi Academy assets.
#[derive(Debug, Clone, Default)]
pub struct OdysseyClipCatalog {
    clips: BTreeMap<String, Option<Arc<AnimationIr>>>,
}

impl OdysseyClipCatalog {
    /// Builds a catalog from clip names (e.g. from supermodel metadata or tests).
    pub fn from_names<'a>(names: impl IntoIterator<Item = &'a str>) -> Self {
        let mut clips = BTreeMap::new();
        for name in names {
            clips.insert(name.to_ascii_lowercase(), None);
        }
        Self { clips }
    }

    /// Builds a catalog populated with full decoded [`AnimationIr`] clips.
    pub fn from_animations(anims: impl IntoIterator<Item = Arc<AnimationIr>>) -> Self {
        let mut clips = BTreeMap::new();
        for anim in anims {
            clips.insert(anim.name.to_ascii_lowercase(), Some(anim));
        }
        Self { clips }
    }

    /// Inserts or replaces one clip.
    pub fn insert(&mut self, anim: Arc<AnimationIr>) {
        self.clips
            .insert(anim.name.to_ascii_lowercase(), Some(anim));
    }

    /// Standard humanoid supermodel (`s_male02` / `s_female02`) clip set for
    /// K1 or TSL.
    pub fn humanoid_supermodel(is_k1: bool) -> Self {
        let mut names: Vec<String> = vec![
            "pause1",
            "pause2",
            "pauseinj",
            "pausestlh",
            "walk",
            "walkinj",
            "walkstlh",
            "walkrf",
            "run",
            "runinj",
            "runrf",
            "castout1",
            "castout2",
            "castout3",
            "castout",
            "throwgren",
            "inject",
            "pausepsn",
            "horror",
            "choke",
            "whirlwind",
            "kdbck",
            "kdbckloop",
            "paralyzed",
            "sleep",
            "disabled",
            "die",
            "dead",
            "dead1",
        ]
        .into_iter()
        .map(str::to_string)
        .collect();
        // Ready stances, draws, attacks, parries, dodges, guards, blaster fire, deflection.
        for w in 1..=9u8 {
            names.push(format!("g{w}r1"));
            names.push(format!("b{w}r1"));
            if !(is_k1 && (w == 3 || w == 4)) {
                names.push(format!("g{w}w1"));
            }
            names.push(format!("g{w}a1"));
            names.push(format!("g{w}a2"));
            names.push(format!("g{w}p1"));
            names.push(format!("g{w}d1"));
            names.push(format!("g{w}g1"));
            if matches!(w, 2..=4) {
                for v in 1..=5u8 {
                    names.push(format!("c{w}a{v}"));
                    names.push(format!("c{w}p{v}"));
                    names.push(format!("c{w}d{v}"));
                }
                for f in 1..=4u8 {
                    names.push(format!("f{w}a{f}"));
                }
                for v in 1..=2u8 {
                    names.push(format!("m{w}a{v}"));
                    names.push(format!("s{w}g{v}"));
                }
            }
            if matches!(w, 5 | 6 | 7 | 9) {
                names.push(format!("b{w}a1"));
                names.push(format!("b{w}a2"));
            }
        }
        let mut catalog = Self::default();
        for name in names {
            catalog.clips.insert(name, None);
        }
        catalog
    }

    /// Minimal creature MDL clip set (beasts/droids lacking humanoid `g#`/`f#`/`s#` clips).
    pub fn minimal_creature() -> Self {
        Self::from_names([
            "cpause1", "creadyr", "cwalk", "crun", "g0a1", "g0a2", "m0a1", "cdamages", "cdie",
            "cdead",
        ])
    }

    pub fn has(&self, name: &str) -> bool {
        self.clips.contains_key(&name.to_ascii_lowercase())
    }

    pub fn get(&self, name: &str) -> Option<&Arc<AnimationIr>> {
        self.clips.get(&name.to_ascii_lowercase())?.as_ref()
    }

    /// Resolves the first candidate present in this catalog; if the catalog is
    /// empty (unrestricted query), returns the first candidate verbatim.
    pub fn pick<'a>(&self, candidates: impl IntoIterator<Item = &'a str>) -> Option<String> {
        let list: Vec<&str> = candidates.into_iter().collect();
        if self.clips.is_empty() {
            return list.first().map(|s| (*s).to_string());
        }
        list.into_iter()
            .find(|name| self.has(name))
            .map(str::to_string)
    }

    pub fn pick_owned(&self, candidates: &[String]) -> Option<String> {
        if self.clips.is_empty() {
            return candidates.first().cloned();
        }
        candidates.iter().find(|name| self.has(name)).cloned()
    }
}

/// Ordered candidate ready-stance clips for `grip` (`g1r1`..`g9r1` /
/// `b1r1`..`b9r1` or creature `creadyr`).
pub fn ready_stance_candidates(
    grip: WeaponGripStyle,
    is_creature: bool,
) -> &'static [&'static str] {
    if is_creature || grip.is_creature() {
        return &["creadyr", "cpause1", "pause1"];
    }
    match grip {
        WeaponGripStyle::Creature => &["creadyr", "cpause1", "pause1"],
        WeaponGripStyle::StunBaton => &["g1r1", "b1r1", "pause1"],
        WeaponGripStyle::SingleMelee | WeaponGripStyle::SingleSaber => &["g2r1", "b2r1", "pause1"],
        WeaponGripStyle::DoubleBladed | WeaponGripStyle::DoubleSaber => &["g3r1", "b3r1", "pause1"],
        WeaponGripStyle::DualMelee | WeaponGripStyle::DualSaber => &["g4r1", "b4r1", "pause1"],
        WeaponGripStyle::SinglePistol => &["g5r1", "b5r1", "pause1"],
        WeaponGripStyle::DualPistol => &["g6r1", "b6r1", "pause1"],
        WeaponGripStyle::Rifle => &["g7r1", "b7r1", "pause1"],
        WeaponGripStyle::Unarmed => &["g8r1", "b8r1", "pause1"],
        WeaponGripStyle::HeavyWeapon => &["g9r1", "b9r1", "pause1"],
    }
}

/// Ordered candidate weapon-draw clips for `grip`, gracefully handling K1's
/// missing `g3w1`/`g4w1` clips without warnings.
pub fn weapon_draw_candidates(grip: WeaponGripStyle, is_k1: bool) -> &'static [&'static str] {
    match grip {
        WeaponGripStyle::Creature | WeaponGripStyle::Unarmed => &[],
        WeaponGripStyle::StunBaton => &["g1w1", "g1r1"],
        WeaponGripStyle::SingleMelee | WeaponGripStyle::SingleSaber => &["g2w1", "g2r1"],
        WeaponGripStyle::DoubleBladed | WeaponGripStyle::DoubleSaber => {
            if is_k1 {
                &["g2w1", "g3r1"]
            } else {
                &["g3w1", "g2w1", "g3r1"]
            }
        }
        WeaponGripStyle::DualMelee | WeaponGripStyle::DualSaber => {
            if is_k1 {
                &["g2w1", "g4r1"]
            } else {
                &["g4w1", "g2w1", "g4r1"]
            }
        }
        WeaponGripStyle::SinglePistol => &["g5w1", "g5r1"],
        WeaponGripStyle::DualPistol => &["g6w1", "g6r1"],
        WeaponGripStyle::Rifle => &["g7w1", "g7r1"],
        WeaponGripStyle::HeavyWeapon => &["g9w1", "g9r1"],
    }
}

/// Ordered candidate status-effect loop clips.
pub fn status_loop_candidates(
    status: OdysseyStatusLoop,
    is_creature: bool,
) -> &'static [&'static str] {
    match status {
        OdysseyStatusLoop::None => &[],
        OdysseyStatusLoop::Whirlwind => {
            if is_creature {
                &["whirlwind", "cpause1", "pause1"]
            } else {
                &["whirlwind", "horror", "pausepsn", "pause1"]
            }
        }
        OdysseyStatusLoop::Choke => {
            if is_creature {
                &["choke", "cpause1", "pause1"]
            } else {
                &["choke", "pausepsn", "pause1"]
            }
        }
        OdysseyStatusLoop::Knockdown => {
            if is_creature {
                &["kdbck", "cdamages", "cpause1", "pause1"]
            } else {
                &["kdbck", "kdbckloop", "sleep", "dead1", "pause1"]
            }
        }
        OdysseyStatusLoop::Fear => {
            if is_creature {
                &["horror", "cpause1", "pause1"]
            } else {
                &["horror", "pausepsn", "pause1"]
            }
        }
        OdysseyStatusLoop::Paralyzed => {
            if is_creature {
                &["paralyzed", "cpause1", "pause1"]
            } else {
                &["paralyzed", "pausepsn", "pause1"]
            }
        }
        OdysseyStatusLoop::Sleep => {
            if is_creature {
                &["sleep", "cpause1", "pause1"]
            } else {
                &["sleep", "pausepsn", "pause1"]
            }
        }
        OdysseyStatusLoop::DroidStun => &["disabled", "pausepsn", "cpause1", "pause1"],
        OdysseyStatusLoop::Stun => {
            if is_creature {
                &["pausepsn", "cpause1", "pause1"]
            } else {
                &["pausepsn", "horror", "pause1"]
            }
        }
    }
}

/// Selected Odyssey clip with playback parameters.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SelectedOdysseyClip {
    pub clip: String,
    pub looping: bool,
    pub start_tick: Option<u64>,
    pub start_ms: Option<u64>,
    pub duration_ms: Option<u16>,
    pub exchange_id: Option<u32>,
}

/// Selects the base Odyssey locomotion / stance / status / death clip for
/// `state` against `catalog`.
pub fn select_base_clip(
    state: &OdysseyActorState,
    catalog: &OdysseyClipCatalog,
) -> Option<SelectedOdysseyClip> {
    if !state.alive {
        let candidates: &[&str] = if state.dying_just_started {
            if state.is_creature {
                &["cdie", "die", "cdead", "dead", "dead1"]
            } else {
                &["die", "dead", "dead1", "cdie", "cdead"]
            }
        } else if state.is_creature {
            &["cdead", "dead", "dead1", "cdie", "die"]
        } else {
            &["dead", "dead1", "cdead", "die", "cdie"]
        };
        let clip = catalog.pick(candidates.iter().copied())?;
        return Some(SelectedOdysseyClip {
            looping: clip == "dead" || clip == "dead1" || clip == "cdead",
            clip,
            start_tick: None,
            start_ms: None,
            duration_ms: None,
            exchange_id: None,
        });
    }

    if state.status != OdysseyStatusLoop::None {
        let candidates = status_loop_candidates(state.status, state.is_creature);
        if let Some(clip) = catalog.pick(candidates.iter().copied()) {
            return Some(SelectedOdysseyClip {
                clip,
                looping: true,
                start_tick: None,
                start_ms: None,
                duration_ms: None,
                exchange_id: None,
            });
        }
    }

    let moving = state.speed_mps >= WALK_SPEED_THRESHOLD_MPS;
    let injured = state.hp_ratio < INJURED_HP_RATIO;

    if moving {
        let candidates: &[&str] = if state.stealth {
            if state.is_creature {
                &["cwalk", "walk", "pause1"]
            } else {
                &["walkstlh", "walk", "cwalk", "pause1"]
            }
        } else if state.running {
            if state.is_creature {
                &["crun", "run", "cwalk", "walk"]
            } else if state.grip == WeaponGripStyle::Rifle
                && (state.in_combat || state.weapon_drawn)
            {
                &["runrf", "run", "crun", "walk"]
            } else if injured {
                &["runinj", "run", "walkinj", "walk"]
            } else {
                &["run", "crun", "walk"]
            }
        } else if state.is_creature {
            &["cwalk", "walk", "cpause1"]
        } else if state.grip == WeaponGripStyle::Rifle && (state.in_combat || state.weapon_drawn) {
            &["walkrf", "walk", "cwalk"]
        } else if injured {
            &["walkinj", "walk", "cwalk"]
        } else {
            &["walk", "cwalk"]
        };
        let clip = catalog.pick(candidates.iter().copied())?;
        return Some(SelectedOdysseyClip {
            clip,
            looping: true,
            start_tick: None,
            start_ms: None,
            duration_ms: None,
            exchange_id: None,
        });
    }

    // Standing idle / stealth idle / weapon-ready stance.
    if state.stealth {
        let candidates: &[&str] = if state.is_creature {
            &["cpause1", "pause1"]
        } else {
            &["pausestlh", "pause1", "cpause1"]
        };
        let clip = catalog.pick(candidates.iter().copied())?;
        return Some(SelectedOdysseyClip {
            clip,
            looping: true,
            start_tick: None,
            start_ms: None,
            duration_ms: None,
            exchange_id: None,
        });
    }

    if state.in_combat || state.weapon_drawn {
        let candidates = ready_stance_candidates(state.grip, state.is_creature);
        let clip = catalog.pick(candidates.iter().copied())?;
        return Some(SelectedOdysseyClip {
            clip,
            looping: true,
            start_tick: None,
            start_ms: None,
            duration_ms: None,
            exchange_id: None,
        });
    }

    let idle_candidates: &[&str] = if state.is_creature {
        &["cpause1", "pause1"]
    } else if injured {
        &["pauseinj", "pause1", "cpause1"]
    } else if state.idle_variant % 2 == 1 {
        &["pause2", "pause1", "cpause1"]
    } else {
        &["pause1", "pause2", "cpause1"]
    };
    let clip = catalog.pick(idle_candidates.iter().copied())?;
    Some(SelectedOdysseyClip {
        clip,
        looping: true,
        start_tick: None,
        start_ms: None,
        duration_ms: None,
        exchange_id: None,
    })
}

/// Synchronized attacker + defender clip pairing resolved for one replicated
/// [`CombatExchange`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PairedExchangeClips {
    pub exchange_id: u32,
    pub start_tick: u64,
    pub start_ms: u64,
    pub hit_ms: u16,
    pub duration_ms: u16,
    pub attacker_clip: Option<SelectedOdysseyClip>,
    pub defender_clip: Option<SelectedOdysseyClip>,
}

/// Resolves synchronized attacker and defender Odyssey clips for a replicated
/// [`CombatExchange`], honoring weapon grip styles, blade-vs-blade clashes,
/// blaster-bolt deflection (`s#g#`/`g#g#`), Force casts (`castout1..3`),
/// grenades, medpacs, Force leap, knockdowns, deaths, and safe creature
/// fallbacks.
pub fn select_paired_exchange_clips(
    exchange: &CombatExchange,
    attacker_catalog: &OdysseyClipCatalog,
    defender_catalog: Option<&OdysseyClipCatalog>,
) -> PairedExchangeClips {
    let w_a = exchange.attacker_grip.wield_number();
    let w_d = exchange.defender_grip.wield_number();
    let v_plain = ((exchange.exchange_id % 2) + 1) as u8;
    let v_choreo = ((exchange.exchange_id % 5) + 1) as u8;
    let v_cast = ((exchange.exchange_id % 3) + 1) as u8;
    let answer_guard = exchange.flags & sim::hooks::exchange_flags::ANSWER_GUARD != 0;
    let answer_hurt = exchange.flags & sim::hooks::exchange_flags::ANSWER_HURT != 0;
    let deflected = exchange.flags & EXCHANGE_FLAG_DEFLECTED != 0;
    let blade_duel = !exchange.attacker_grip.is_creature()
        && !exchange.defender_grip.is_creature()
        && matches!(w_a, 2..=4)
        && matches!(w_d, 2..=4);

    let (att_cands, def_cands): (Vec<String>, Vec<String>) = match exchange.kind {
        CombatExchangeKind::MeleeStrike => {
            let att = if exchange.attacker_grip.is_creature() {
                vec![
                    format!("g0a{v_plain}"),
                    "g0a1".into(),
                    "m0a1".into(),
                    "creadyr".into(),
                    "cpause1".into(),
                ]
            } else if exchange.defender_grip.is_creature() && matches!(w_a, 2..=4) {
                vec![
                    format!("m{w_a}a{v_plain}"),
                    format!("g{w_a}a{v_plain}"),
                    format!("g{w_a}a1"),
                    "g0a1".into(),
                ]
            } else if blade_duel {
                vec![
                    format!("c{w_a}a{v_choreo}"),
                    format!("c{w_a}a1"),
                    format!("g{w_a}a{v_plain}"),
                    format!("g{w_a}a1"),
                    "g0a1".into(),
                ]
            } else {
                vec![
                    format!("g{w_a}a{v_plain}"),
                    format!("g{w_a}a1"),
                    "g0a1".into(),
                    "m0a1".into(),
                ]
            };
            let def = defender_melee_response(
                w_d,
                exchange.defender_grip.is_creature(),
                blade_duel,
                v_choreo,
                answer_guard,
                answer_hurt,
            );
            (att, def)
        }
        CombatExchangeKind::SaberClash => {
            let att = vec![
                format!("c{w_a}a{v_choreo}"),
                format!("c{w_a}a1"),
                format!("g{w_a}a{v_plain}"),
                format!("g{w_a}a1"),
                "g2a1".into(),
                "g0a1".into(),
                "creadyr".into(),
            ];
            let def = vec![
                format!("c{w_d}p{v_choreo}"),
                format!("c{w_d}p1"),
                format!("g{w_d}p1"),
                format!("g{w_d}g1"),
                "g2p1".into(),
                "creadyr".into(),
            ];
            (att, def)
        }
        CombatExchangeKind::Flurry => {
            let att = if matches!(w_a, 2..=4) {
                vec![
                    format!("f{w_a}a2"),
                    format!("g{w_a}a2"),
                    format!("g{w_a}a1"),
                    "g0a1".into(),
                ]
            } else {
                vec![format!("g{w_a}a2"), format!("g{w_a}a1"), "g0a1".into()]
            };
            let def = defender_melee_response(
                w_d,
                exchange.defender_grip.is_creature(),
                false,
                1,
                answer_guard,
                answer_hurt,
            );
            (att, def)
        }
        CombatExchangeKind::PowerAttack => {
            let att = if matches!(w_a, 2..=4) {
                vec![format!("f{w_a}a3"), format!("g{w_a}a1"), "g0a1".into()]
            } else {
                vec![format!("g{w_a}a1"), "g0a1".into()]
            };
            let def = defender_melee_response(
                w_d,
                exchange.defender_grip.is_creature(),
                false,
                1,
                answer_guard,
                answer_hurt,
            );
            (att, def)
        }
        CombatExchangeKind::CriticalStrike => {
            let att = if matches!(w_a, 2..=4) {
                vec![format!("f{w_a}a1"), format!("g{w_a}a1"), "g0a1".into()]
            } else {
                vec![format!("g{w_a}a1"), "g0a1".into()]
            };
            let def = defender_melee_response(
                w_d,
                exchange.defender_grip.is_creature(),
                false,
                1,
                answer_guard,
                answer_hurt,
            );
            (att, def)
        }
        CombatExchangeKind::Parry => {
            let att = vec![
                format!("g{w_a}a{v_plain}"),
                format!("c{w_a}a{v_choreo}"),
                format!("g{w_a}a1"),
                "g0a1".into(),
            ];
            let def = if exchange.defender_grip.is_creature() {
                vec!["creadyr".into(), "cdamages".into(), "cpause1".into()]
            } else {
                vec![
                    format!("g{w_d}p1"),
                    format!("c{w_d}p{v_choreo}"),
                    format!("g{w_d}g1"),
                    "creadyr".into(),
                    "pause1".into(),
                ]
            };
            (att, def)
        }
        CombatExchangeKind::Dodge => {
            let att = vec![
                format!("g{w_a}a{v_plain}"),
                format!("c{w_a}a{v_choreo}"),
                format!("g{w_a}a1"),
                "g0a1".into(),
            ];
            let def = if exchange.defender_grip.is_creature() {
                vec!["creadyr".into(), "cpause1".into()]
            } else {
                vec![
                    format!("g{w_d}d1"),
                    format!("c{w_d}d{v_choreo}"),
                    "creadyr".into(),
                    "pause1".into(),
                ]
            };
            (att, def)
        }
        CombatExchangeKind::BlasterFire => {
            let att = if exchange.attacker_grip.is_creature() {
                vec!["b0a1".into(), "g0a1".into(), "creadyr".into()]
            } else {
                vec![
                    format!("b{w_a}a{v_plain}"),
                    format!("b{w_a}a1"),
                    "b5a1".into(),
                    "b0a1".into(),
                    "g0a1".into(),
                ]
            };
            let def = if deflected || (answer_guard && exchange.defender_grip.is_saber()) {
                deflect_candidates(w_d, v_plain)
            } else if exchange.defender_grip.is_creature() {
                vec!["cdamages".into(), "creadyr".into(), "cpause1".into()]
            } else if answer_guard {
                vec![format!("g{w_d}g1"), format!("g{w_d}d1"), "pause1".into()]
            } else {
                vec![
                    format!("g{w_d}d1"),
                    "cdamages".into(),
                    "pauseinj".into(),
                    "pause1".into(),
                ]
            };
            (att, def)
        }
        CombatExchangeKind::BlasterDeflect => {
            let att = if exchange.attacker_grip.is_creature() {
                vec!["b0a1".into(), "g0a1".into()]
            } else {
                vec![
                    format!("b{w_a}a{v_plain}"),
                    format!("b{w_a}a1"),
                    "b5a1".into(),
                    "b0a1".into(),
                ]
            };
            let def = deflect_candidates(w_d, v_plain);
            (att, def)
        }
        CombatExchangeKind::ForceCast => {
            let att = vec![
                format!("castout{v_cast}"),
                "castout1".into(),
                "castout2".into(),
                "castout3".into(),
                "castout".into(),
                "g0a1".into(),
                "cpause1".into(),
                "pause1".into(),
            ];
            let def = if answer_hurt && exchange.defender.is_some() {
                if exchange.defender_grip.is_creature() {
                    vec!["cdamages".into(), "cpause1".into()]
                } else {
                    vec![format!("g{w_d}d1"), "cdamages".into(), "pause1".into()]
                }
            } else {
                Vec::new()
            };
            (att, def)
        }
        CombatExchangeKind::GrenadeThrow => {
            let att = vec![
                "throwgren".into(),
                "g8a1".into(),
                "g0a1".into(),
                "cpause1".into(),
                "pause1".into(),
            ];
            let def = if answer_hurt && exchange.defender.is_some() {
                vec![format!("g{w_d}d1"), "cdamages".into(), "pause1".into()]
            } else {
                Vec::new()
            };
            (att, def)
        }
        CombatExchangeKind::ItemUse => (
            vec!["inject".into(), "pause1".into(), "cpause1".into()],
            Vec::new(),
        ),
        CombatExchangeKind::ForceLeap => {
            let att = if matches!(w_a, 2..=4) {
                vec![
                    format!("f{w_a}a4"),
                    "f2a4".into(),
                    format!("c{w_a}a1"),
                    format!("g{w_a}a1"),
                    "g0a1".into(),
                ]
            } else {
                vec![format!("g{w_a}a1"), "g0a1".into()]
            };
            let def = if exchange.defender.is_some() {
                if exchange.defender_grip.is_creature() {
                    vec!["cdamages".into(), "cpause1".into()]
                } else {
                    vec![
                        format!("g{w_d}g1"),
                        format!("g{w_d}d1"),
                        "cdamages".into(),
                        "pause1".into(),
                    ]
                }
            } else {
                Vec::new()
            };
            (att, def)
        }
        CombatExchangeKind::KnockdownStun => {
            let att = vec![
                format!("f{w_a}a3"),
                format!("g{w_a}a1"),
                "castout1".into(),
                "g0a1".into(),
            ];
            let def = if exchange.defender_grip.is_creature() {
                vec!["cdamages".into(), "cpause1".into()]
            } else {
                vec![
                    "kdbck".into(),
                    "pausepsn".into(),
                    "cdamages".into(),
                    "pause1".into(),
                ]
            };
            (att, def)
        }
        CombatExchangeKind::HitReact => {
            let def = if exchange.defender_grip.is_creature() {
                vec!["cdamages".into(), "cpause1".into(), "pause1".into()]
            } else {
                vec![
                    format!("g{w_d}d1"),
                    format!("g{w_d}g1"),
                    "cdamages".into(),
                    "pauseinj".into(),
                    "pause1".into(),
                ]
            };
            (Vec::new(), def)
        }
        CombatExchangeKind::Death => {
            let def = if exchange.defender_grip.is_creature() {
                vec!["cdie".into(), "cdead".into(), "die".into(), "dead".into()]
            } else {
                vec![
                    "die".into(),
                    "dead".into(),
                    "dead1".into(),
                    "cdie".into(),
                    "cdead".into(),
                ]
            };
            (Vec::new(), def)
        }
    };

    let wrap = |clip: String| SelectedOdysseyClip {
        clip,
        looping: false,
        start_tick: Some(exchange.start_tick),
        start_ms: Some(exchange.start_ms),
        duration_ms: Some(exchange.duration_ms),
        exchange_id: Some(exchange.exchange_id),
    };

    let attacker_clip = if att_cands.is_empty() {
        None
    } else {
        attacker_catalog.pick_owned(&att_cands).map(wrap)
    };
    let defender_clip = if def_cands.is_empty() || exchange.defender.is_none() {
        None
    } else {
        let cat = defender_catalog.unwrap_or(attacker_catalog);
        cat.pick_owned(&def_cands).map(wrap)
    };

    PairedExchangeClips {
        exchange_id: exchange.exchange_id,
        start_tick: exchange.start_tick,
        start_ms: exchange.start_ms,
        hit_ms: exchange.hit_ms,
        duration_ms: exchange.duration_ms,
        attacker_clip,
        defender_clip,
    }
}

fn defender_melee_response(
    w_d: u8,
    is_creature: bool,
    blade_duel: bool,
    v_choreo: u8,
    answer_guard: bool,
    answer_hurt: bool,
) -> Vec<String> {
    if is_creature {
        return if answer_hurt {
            vec!["cdamages".into(), "cpause1".into(), "pause1".into()]
        } else {
            vec!["creadyr".into(), "cdamages".into(), "cpause1".into()]
        };
    }
    if answer_guard {
        if blade_duel {
            vec![
                format!("c{w_d}p{v_choreo}"),
                format!("g{w_d}p1"),
                format!("g{w_d}g1"),
                "creadyr".into(),
                "pause1".into(),
            ]
        } else {
            vec![
                format!("g{w_d}p1"),
                format!("g{w_d}g1"),
                "creadyr".into(),
                "pause1".into(),
            ]
        }
    } else if answer_hurt {
        vec![
            format!("g{w_d}g1"),
            format!("g{w_d}d1"),
            "cdamages".into(),
            "pauseinj".into(),
            "pause1".into(),
        ]
    } else if blade_duel {
        vec![
            format!("c{w_d}d{v_choreo}"),
            format!("g{w_d}d1"),
            "creadyr".into(),
            "pause1".into(),
        ]
    } else {
        vec![format!("g{w_d}d1"), "creadyr".into(), "pause1".into()]
    }
}

fn deflect_candidates(w_d: u8, v_plain: u8) -> Vec<String> {
    let w = if matches!(w_d, 2..=4) { w_d } else { 2 };
    vec![
        format!("s{w}g{v_plain}"),
        format!("s{w}g1"),
        format!("g{w}g{v_plain}"),
        format!("g{w}g1"),
        format!("g{w}p1"),
        "creadyr".into(),
        "pause1".into(),
    ]
}

/// Samples an Odyssey [`AnimationIr`] clip directly onto a skeleton's rest pose
/// without any Jedi Academy `.gla`/`.glm` assets.
pub fn sample_odyssey_clip(
    clip: &AnimationIr,
    node_names: &[String],
    rest: &[BonePose],
    anim_scale: f32,
    time_s: f32,
    looping: bool,
) -> Vec<BonePose> {
    let len = clip.length.max(1e-4);
    let t = if looping {
        time_s.rem_euclid(len)
    } else {
        time_s.clamp(0.0, len)
    };
    let mut pose = rest.to_vec();
    for track in &clip.tracks {
        let Some(idx) = node_names
            .iter()
            .position(|n| n.eq_ignore_ascii_case(&track.node))
        else {
            continue;
        };
        if idx >= pose.len() {
            continue;
        }
        let (rest_t, rest_r) = rest[idx];
        let pos = sample_vec3_track(&track.positions, t).map_or(rest_t, |delta| {
            [
                rest_t[0] + delta[0] * anim_scale,
                rest_t[1] + delta[1] * anim_scale,
                rest_t[2] + delta[2] * anim_scale,
            ]
        });
        let rot = sample_quat_track(&track.orientations, t).unwrap_or(rest_r);
        pose[idx] = (pos, safe_normalize(rot));
    }
    pose
}

fn sample_vec3_track(keys: &[(f32, [f32; 3])], t: f32) -> Option<[f32; 3]> {
    let first = keys.first()?;
    if keys.len() == 1 || t <= first.0 {
        return Some(first.1);
    }
    let last = keys.last()?;
    if t >= last.0 {
        return Some(last.1);
    }
    let idx = keys
        .partition_point(|(kt, _)| *kt < t)
        .clamp(1, keys.len() - 1);
    let (t0, v0) = keys[idx - 1];
    let (t1, v1) = keys[idx];
    let alpha = ((t - t0) / (t1 - t0).max(1e-6)).clamp(0.0, 1.0);
    Some([
        v0[0] + (v1[0] - v0[0]) * alpha,
        v0[1] + (v1[1] - v0[1]) * alpha,
        v0[2] + (v1[2] - v0[2]) * alpha,
    ])
}

fn sample_quat_track(keys: &[(f32, [f32; 4])], t: f32) -> Option<[f32; 4]> {
    let first = keys.first()?;
    if keys.len() == 1 || t <= first.0 {
        return Some(safe_normalize(first.1));
    }
    let last = keys.last()?;
    if t >= last.0 {
        return Some(safe_normalize(last.1));
    }
    let idx = keys
        .partition_point(|(kt, _)| *kt < t)
        .clamp(1, keys.len() - 1);
    let (t0, q0) = keys[idx - 1];
    let (t1, q1) = keys[idx];
    let alpha = ((t - t0) / (t1 - t0).max(1e-6)).clamp(0.0, 1.0);
    Some(quat_slerp(q0, q1, alpha))
}

/// Standalone, JA-optional Odyssey-native animation runtime managing rig-mode
/// resolution, per-actor 0.15 s pose cross-fades, and paired combat exchange
/// playback directly from [`Snapshot`]s.
#[derive(Debug, Clone)]
pub struct OdysseyAnimRuntime {
    ja_available: bool,
    force_odyssey_driver: bool,
    mode: AnimationRigMode,
    cross_fades: BTreeMap<SimId, RigModeCrossFade>,
    selected: BTreeMap<SimId, SelectedOdysseyClip>,
}

impl OdysseyAnimRuntime {
    /// Creates a new runtime. Pass `ja_available = false` when Jedi Academy is
    /// not installed so `OdysseyNative` runs standalone without JA assets.
    pub fn new(ja_available: bool, force_odyssey_driver: bool) -> Self {
        let mode = AnimationRigMode::resolve(
            LocomotionMode::JaDefault,
            ja_available,
            force_odyssey_driver,
        );
        Self {
            ja_available,
            force_odyssey_driver,
            mode,
            cross_fades: BTreeMap::new(),
            selected: BTreeMap::new(),
        }
    }

    pub const fn ja_available(&self) -> bool {
        self.ja_available
    }

    pub fn set_ja_available(&mut self, available: bool) {
        self.ja_available = available;
        if !available {
            self.mode = AnimationRigMode::OdysseyNative;
        }
    }

    pub fn set_force_odyssey_driver(&mut self, force: bool) {
        self.force_odyssey_driver = force;
        if force {
            self.mode = AnimationRigMode::OdysseyNative;
        }
    }

    pub const fn mode(&self) -> AnimationRigMode {
        self.mode
    }

    /// Captures an actor's pose as drawn on screen (`from_pose`) and starts a
    /// 0.15 s cross-fade from it to `next_mode` at `now_ms`.
    ///
    /// The fade starts at weight `0.0` even when it reverses a fade still in
    /// flight, because the captured pose already shows the part of that fade
    /// that played. The pose on screen therefore never jumps.
    pub fn begin_actor_pose_transition(
        &mut self,
        id: SimId,
        prev_mode: AnimationRigMode,
        next_mode: AnimationRigMode,
        now_ms: f64,
        from_pose: Vec<BonePose>,
    ) {
        let cf = self
            .cross_fades
            .entry(id)
            .or_insert_with(|| RigModeCrossFade::new(prev_mode));
        cf.capture_from_pose(from_pose);
        cf.set_target(next_mode, now_ms);
        cf.restart_from_capture(now_ms);
    }

    /// Forgets the cross-fades and selected clips of characters no longer in
    /// `present`, so a long session does not keep state for every character
    /// it ever drew.
    pub fn retain_actors(&mut self, present: impl Fn(SimId) -> bool) {
        self.cross_fades.retain(|id, _| present(*id));
        self.selected.retain(|id, _| present(*id));
    }

    /// Synchronizes rig mode from `snapshot` + `specs` and updates per-actor
    /// 0.15 s cross-fade controllers at `now_ms`.
    pub fn sync_mode_from_snapshot(
        &mut self,
        snapshot: &Snapshot,
        specs: &[SimModeSpec],
        now_ms: f64,
    ) -> AnimationRigMode {
        let target = AnimationRigMode::from_snapshot(
            snapshot,
            specs,
            self.ja_available,
            self.force_odyssey_driver,
        );
        self.set_mode(target, now_ms);
        target
    }

    /// Explicitly updates the runtime rig mode at `now_ms`.
    pub fn set_mode(&mut self, target: AnimationRigMode, now_ms: f64) {
        let effective = if !self.ja_available {
            AnimationRigMode::OdysseyNative
        } else {
            target
        };
        self.mode = effective;
        for cf in self.cross_fades.values_mut() {
            cf.set_target(effective, now_ms);
        }
    }

    /// Returns or initializes the per-actor 0.15 s cross-fade controller.
    pub fn cross_fade_mut(&mut self, id: SimId) -> &mut RigModeCrossFade {
        let mode = self.mode;
        self.cross_fades
            .entry(id)
            .or_insert_with(|| RigModeCrossFade::new(mode))
    }

    pub fn cross_fade(&self, id: SimId) -> Option<&RigModeCrossFade> {
        self.cross_fades.get(&id)
    }

    pub fn cross_fade_existing_mut(&mut self, id: SimId) -> Option<&mut RigModeCrossFade> {
        self.cross_fades.get_mut(&id)
    }

    /// Resolves the active Odyssey clip for `state` at `now_ms`, prioritizing
    /// any active synchronized [`CombatExchange`] in `exchanges` over base
    /// locomotion/stance clips.
    pub fn resolve_actor_clip(
        &mut self,
        state: &OdysseyActorState,
        exchanges: &[CombatExchange],
        catalog: &OdysseyClipCatalog,
        peer_catalogs: &BTreeMap<SimId, OdysseyClipCatalog>,
        now_ms: u64,
    ) -> Option<SelectedOdysseyClip> {
        // Check active paired combat exchanges (newest first) involving this actor.
        let paired = exchanges
            .iter()
            .rev()
            .filter(|ex| ex.is_active_at(now_ms))
            .find_map(|ex| {
                if ex.attacker == state.entity_id {
                    let def_cat = ex.defender.and_then(|d| peer_catalogs.get(&d));
                    select_paired_exchange_clips(ex, catalog, def_cat).attacker_clip
                } else if ex.defender == Some(state.entity_id) {
                    let att_cat = peer_catalogs.get(&ex.attacker).unwrap_or(catalog);
                    select_paired_exchange_clips(ex, att_cat, Some(catalog)).defender_clip
                } else {
                    None
                }
            });

        let chosen = if state.alive {
            paired.or_else(|| select_base_clip(state, catalog))
        } else {
            // Dead actors play death/corpse clips (or Death exchange).
            paired
                .filter(|c| c.clip.contains("die") || c.clip.contains("dead"))
                .or_else(|| select_base_clip(state, catalog))
        };

        if let Some(ref clip) = chosen {
            self.selected.insert(state.entity_id, clip.clone());
        }
        chosen
    }

    /// Last selected Odyssey clip for `id`.
    pub fn selected_clip(&self, id: SimId) -> Option<&SelectedOdysseyClip> {
        self.selected.get(&id)
    }

    /// Helper to synthesize a minimal valid single-track [`AnimationIr`] (used
    /// for standalone JA-free testing and fallback clips).
    pub fn synthetic_clip(name: &str, length: f32, node: &str, rot_z_rad: f32) -> Arc<AnimationIr> {
        let q0 = QUAT_IDENTITY;
        let q1 = quat_from_rotation_z(rot_z_rad);
        Arc::new(AnimationIr {
            name: name.to_string(),
            length: length.max(0.1),
            transition: CROSS_FADE_DURATION_S,
            root: None,
            tracks: vec![NodeTrack {
                node: node.to_string(),
                positions: vec![(0.0, [0.0, 0.0, 0.0]), (length.max(0.1), [0.0, 0.0, 0.0])],
                orientations: vec![(0.0, q0), (length.max(0.1), q1)],
            }],
            settings: Vec::new(),
            events: Vec::new(),
        })
    }
}
