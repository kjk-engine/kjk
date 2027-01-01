//! How a gun is held in the first-person view.
//!
//! The first-person view looks through the eyes of the whole drawn body.
//! A lightsaber or a melee weapon is drawn there as the body's own
//! animations hold it, as Jedi Outcast's first-person lightsaber view does
//! (`cast`). A gun is different: the body's animations hold it at the hip,
//! out of the view, so the view places it (`cast::gun_aim`). This module
//! says where.
//!
//! - **The carry frame** (`carry_axes`): the view's forward, right and up,
//!   with the pitch limited. The gun is placed in it. A gun at ease stops
//!   following the look 55° down and 65° up (`CARRY_PITCH`), so it stays
//!   carried before the chest. A ready gun follows the look all the way down
//!   and 65° up (`READY_PITCH`), and its barrel runs to a point on the
//!   view's own line (`held_following`). So it points where the view looks
//!   however steeply, and keeps its place on the screen. A pistol before the
//!   eyes follows the look all the way down and up, at ease and ready
//!   (`follows_all_the_way`), so it and the hands keep their place on the
//!   screen on every look. The shoulders shrug toward the gun they hold
//!   (`asset_ja::rig::hold_collars`). The eye leans back over them as it
//!   looks up (`first_person::GUN_LEAN_UP_M`), and it leans further out as
//!   it looks down (`first_person::GUN_LEAN_DOWN_M`).
//! - **The holds** (`GunPose`, `Carry`): a ready hold after a modern
//!   shooter's, a hold at ease out of a fight, a run for each, a hold
//!   pulled in for a gun that is not raised to the eye, and the sights.
//! - **The sway** (`Carry::sway`): the gun moves a few millimetres with the
//!   steps, more the faster the character moves. It moves as a whole and
//!   does not turn.
//! - **The baton's hold** (`BATON`, `baton_held`): a stun baton or a plasma
//!   torch is held upright at the lower right, leaning forward and toward
//!   the middle of the screen.
//! - **The turn at the sights** (`Carry::turn`): a gun raised to the eye
//!   lags a little behind the view as the view turns, and the steps turn
//!   it by a fraction of a degree. It turns about a point near its rear
//!   sight, so the rear sight stays nearly still and the front of the gun
//!   moves. A gun at the hip does neither.
//! - **The raise to the eye** (`cant_deg`, `Carry::settle`): the gun rolls
//!   in as it starts up and rolls upright as it reaches the eye. As it
//!   arrives it rises a few millimetres past the line of sight and settles.
//!
//! Everything here is plain arithmetic on places and directions, so the
//! probes check it without a drawn body ("first person guns").

use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

use bevy::math::Vec3;

/// Whether [Aim] raises a gun to the eye in the first-person view (the
/// Combat options' "Aim down the sights"). The options set it as they are
/// applied (`settings`).
static SIGHTS: AtomicBool = AtomicBool::new(true);

/// Turns aiming down the sights on or off.
pub fn set_sights(on: bool) {
    SIGHTS.store(on, Ordering::Relaxed);
}

/// Whether [Aim] raises a gun to the eye in the first-person view. With it
/// off, a gun is pulled in toward the middle instead (`Poses::braced`), as
/// the Heavy Repeating Blaster always is, and the crosshair stays.
pub fn sights_on() -> bool {
    SIGHTS.load(Ordering::Relaxed)
}

/// Whether a single pistol is held in both hands in the first-person view
/// (the Combat option "Pistol grip"), at the hip, in the low ready and at
/// the sights alike. The options set it as they are applied (`settings`),
/// and the saber style key switches it (`grip_view`). It is off, one hand,
/// until the options say otherwise.
static BOTH_HANDS: AtomicBool = AtomicBool::new(false);

/// Says whether a single pistol is held in both hands.
pub fn set_pistol_grip(both: bool) {
    BOTH_HANDS.store(both, Ordering::Relaxed);
}

/// Whether a single pistol looked through the own eyes is held in both
/// hands. At the hip in both hands it takes the poses of `Hold::BothHands`,
/// and in one hand those of `Hold::Pistol`. At the sights it stands in the
/// same place either way, and the left hand holds it or not. Raising the
/// pistol to the eye keeps the grip. A pair of pistols is always held one
/// in each hand.
pub fn pistol_grip() -> bool {
    BOTH_HANDS.load(Ordering::Relaxed)
}

/// How long (ms) a player's own gun waits, out of a fight, before it goes
/// to the low ready by itself (the Combat option "Automatic low ready",
/// `cast::lowers_by_itself`). 0 means that the option is off. The options
/// set it as they are applied (`settings`). It is 4 seconds until they say
/// otherwise.
static LOW_READY_AFTER_MS: AtomicU32 = AtomicU32::new(4000);

/// Sets how long a player's own gun waits before it goes to the low ready
/// by itself. None turns the option off.
pub fn set_low_ready_after(ms: Option<u32>) {
    LOW_READY_AFTER_MS.store(ms.unwrap_or(0), Ordering::Relaxed);
}

/// How long (ms) a player's own gun waits, out of a fight, before it goes
/// to the low ready by itself. None while the option is off.
pub fn low_ready_after_ms() -> Option<f64> {
    match LOW_READY_AFTER_MS.load(Ordering::Relaxed) {
        0 => None,
        ms => Some(f64::from(ms)),
    }
}

/// The steps of a body, for what its hand carries to move with them: the
/// steps' phase and the pace they are taken at.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct Stride {
    ms: Option<f64>,
    phase: f32,
    pace: f32,
}

impl Stride {
    /// Follows a body moving at `speed` (metres a second) over the ground
    /// (`grounded`) to `ms` (sim ms).
    pub(crate) fn step(&mut self, speed: f32, grounded: bool, ms: f64) {
        let dt = self
            .ms
            .map(|was| ((ms - was) / 1000.0) as f32)
            .filter(|dt| (0.0..0.25).contains(dt));
        self.ms = Some(ms);
        let pace = speed / RUN_SPEED;
        let Some(dt) = dt else {
            self.pace = pace;
            return;
        };
        self.pace += (pace - self.pace) * (1.0 - (-dt / PACE_S).exp());
        if grounded {
            let stride = 0.70 + 0.11 * speed;
            self.phase = (self.phase + std::f32::consts::PI * speed * dt / stride)
                .rem_euclid(std::f32::consts::TAU);
        }
    }

    /// How far the steps move a hand now (metres: to the right, and down).
    /// Walking, the hand moves 8 mm from side to side and 6 mm up and
    /// down. At a full run it moves 16 mm and 12 mm. Standing, it is still.
    pub(crate) fn bob(&self) -> [f32; 2] {
        let pace = self.pace.clamp(0.0, 1.15);
        let moving = smoothstep(0.02, 0.2, pace);
        [
            self.phase.sin() * (0.004 + 0.012 * pace) * moving,
            (2.0 * self.phase).cos() * (0.003 + 0.009 * pace) * moving,
        ]
    }
}

/// `x` kept between `low` and `high` without a corner: inside the middle
/// of the range it is unchanged, and within `soft` of either end it eases
/// toward that end and never passes it.
pub(crate) fn soft(x: f32, low: f32, high: f32, soft: f32) -> f32 {
    let soft = soft.min((high - low) / 2.0).max(1e-4);
    if x > high - soft {
        high - soft * (-(x - (high - soft)) / soft).exp()
    } else if x < low + soft {
        low + soft * ((x - (low + soft)) / soft).exp()
    } else {
        x
    }
}

/// How far down and how far up (degrees) the carry frame follows the view
/// with a gun at ease, and with a gun raised to the eye. Past `CARRY_SOFT`
/// short of each it eases to a stop (`soft`).
pub(crate) const CARRY_PITCH: [f32; 2] = [55.0, 65.0];
pub(crate) const SIGHTS_PITCH: [f32; 2] = [75.0, 80.0];
const CARRY_SOFT: f32 = 12.0;
/// Whether a gun held as `hold`, one of a pair or not (`pair`), follows a
/// look all the way down and up while it is held before the eyes away from
/// the sights (`AT_EASE_PITCH`, `PISTOL_READY_PITCH`). Every pistol does: a
/// single pistol in one hand or in both, and each of a pair. A rifle, a
/// repeater, a bowcaster and a heavy repeater keep `CARRY_PITCH` at ease
/// and `READY_PITCH` ready.
pub(crate) fn follows_all_the_way(hold: Hold, pair: bool) -> bool {
    pair || matches!(hold, Hold::Pistol | Hold::BothHands)
}

/// How far down and how far up (degrees) the carry frame follows the view
/// with a ready gun (`Carry::follows_view`).
///
/// - Looking down it follows all the way. Its limit lies `CARRY_SOFT` past
///   straight down, so its ease never starts. The eye leans out past the
///   chest as it looks down (`first_person::LEAN_M`), so a ready gun has
///   room before the chest and keeps its place on the screen.
/// - Looking up it follows to 65°, as a gun at ease does. Its barrel still
///   points where the view looks (`held_following`).
///
/// A gun at ease keeps `CARRY_PITCH`. The arms cannot reach a ready gun
/// further up than 65°. The left gun of a pair would hang lower than the
/// right one and jerk after each shot, and the left hand would leave a
/// bowcaster.
pub(crate) const READY_PITCH: [f32; 2] = [90.0 + CARRY_SOFT, 65.0];

/// How far down and how far up (degrees) the carry frame follows the view
/// with a ready pistol (`follows_all_the_way`): all the way both ways.
///
/// A ready rifle's frame stops 65° up, but its barrel still runs to the
/// view's line, and it is long enough to stay in the view (`READY_PITCH`). A
/// pistol is short. With its frame stopped at 65°, it would sink under the
/// bottom of the screen as the look goes on up. A pistol's hold stands near
/// the chest, and the eye leans back over the shoulders on a look up
/// (`first_person::GUN_LEAN_UP_M`), so the arms reach it at every look.
pub(crate) const PISTOL_READY_PITCH: [f32; 2] = [90.0 + CARRY_SOFT, 90.0 + CARRY_SOFT];

/// How far down and how far up (degrees) the carry frame follows the view
/// with a pistol at ease before the eyes (`follows_all_the_way`): all the
/// way both ways, as a ready pistol's does (`PISTOL_READY_PITCH`). A pistol
/// at ease then keeps its place at the bottom of the screen on every look,
/// and so do the hands that hold it.
///
/// With `CARRY_PITCH`, which stops 55° down, a pistol at ease would stand a
/// third of the way up the screen while its holder looks straight down. The
/// hand and the forearm that hold it would then cover the middle of the
/// view. The other guns at ease, a stun baton before the eyes and a gun
/// carried by a body seen from outside still keep `CARRY_PITCH`.
pub(crate) const AT_EASE_PITCH: [f32; 2] = [90.0 + CARRY_SOFT, 90.0 + CARRY_SOFT];

/// The carry frame for the view angles `view` (degrees: pitch down, yaw
/// left, roll): the view's forward, right and up with the pitch kept
/// within `most` (degrees down, degrees up). The roll is left out.
pub(crate) fn carry_axes(view: [f32; 3], [down, up]: [f32; 2]) -> [Vec3; 3] {
    let pitch = soft(view[0], -up, down, CARRY_SOFT);
    let (forward, right, up) = collision::trig::angle_vectors([pitch, view[1], 0.0]);
    [forward, right, up].map(Vec3::from_array)
}

/// How a gun is held: by both hands with its stock toward the shoulder, as
/// a heavy repeater at the hip, in one hand, or a pistol in both hands (the
/// "Pistol grip" option, `pistol_grip`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Hold {
    Rifle,
    Heavy,
    Pistol,
    BothHands,
}

/// One way of holding a gun before the eyes, in the carry frame (metres:
/// ahead of the eyes, to the right, and down).
///
/// `anchor` is where the gun's seat stands, the point of a rifle that goes
/// toward the shoulder. A pistol has no seat, so its anchor is its muzzle.
/// `aim` is a point the barrel runs to. A gun held at the hip points at a
/// spot a metre or two ahead on the view's line rather than at the far
/// crosshair, so it runs from the screen's lower right toward the middle,
/// as a shooter's gun does.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct GunPose {
    pub anchor: [f32; 3],
    pub aim: [f32; 3],
}

impl GunPose {
    const fn new(anchor: [f32; 3], aim: [f32; 3]) -> GunPose {
        GunPose { anchor, aim }
    }

    /// This pose `share` of the way to `other`.
    pub(crate) fn toward(self, other: GunPose, share: f32) -> GunPose {
        let mix = |a: [f32; 3], b: [f32; 3]| std::array::from_fn(|i| a[i] + (b[i] - a[i]) * share);
        GunPose {
            anchor: mix(self.anchor, other.anchor),
            aim: mix(self.aim, other.aim),
        }
    }

    /// This pose with its anchor and its aim point both moved by `by`.
    pub(crate) fn moved(self, by: [f32; 3]) -> GunPose {
        GunPose {
            anchor: std::array::from_fn(|i| self.anchor[i] + by[i]),
            aim: std::array::from_fn(|i| self.aim[i] + by[i]),
        }
    }

    /// This pose with its anchor scaled by `reach`, keeping its barrel
    /// direction unchanged. For a pistol (`length == 0`) the anchor is the
    /// muzzle; for a stocked gun it is the stock seat, so scaling the anchor
    /// fits the gun to the holder's arm length without shrinking or stretching
    /// the gun's rigid barrel length.
    pub(crate) fn scaled(self, reach: f32) -> GunPose {
        self.moved(self.anchor.map(|part| part * (reach - 1.0)))
    }
}

/// The poses of one kind of hold: ready, ready at a run, at ease, at ease
/// at a run, and pulled in (a gun held closer to the middle while [Aim] is
/// held but the gun is not raised to the eye).
#[derive(Debug, Clone, Copy)]
pub(crate) struct Poses {
    pub ready: GunPose,
    pub ready_run: GunPose,
    pub relaxed: GunPose,
    pub relaxed_run: GunPose,
    pub braced: GunPose,
}

/// A rifle's poses. Ready, a rifle 0.75 m long from seat to muzzle holds
/// its muzzle 0.71 m ahead, 0.08 m right and 0.10 m below the eye. That is
/// 55% of the way across the screen and 61% of the way down it, where
/// Battlefield 4 holds a rifle at the hip.
///
/// At ease, the rifle is held across the chest. It is level and points 42°
/// to the left of the view, with its seat 0.21 m right of the eye and
/// 0.21 m below it. It runs from the screen's lower right corner to its
/// muzzle, 29% of the way across the screen and 74% of the way down it. At
/// a run it is carried the same way, turned 50° to the left with its
/// muzzle 10° up. The ready rifle at a run drops a little and turns
/// across the body.
const RIFLE: Poses = Poses {
    ready: GunPose::new([-0.03, 0.135, 0.17], [1.75, 0.0, 0.0]),
    ready_run: GunPose::new([-0.03, 0.15, 0.21], [1.20, -0.12, 0.06]),
    relaxed: GunPose::new([0.12, 0.21, 0.21], [1.606, -1.128, 0.21]),
    relaxed_run: GunPose::new([0.10, 0.22, 0.23], [1.366, -1.288, -0.118]),
    braced: GunPose::new([-0.01, 0.105, 0.15], [2.50, 0.0, 0.0]),
};

/// A repeating blaster's poses. It is fired from the hip, so it is held
/// lower than a rifle. With [Aim] held, a Repeating Blaster is raised to the
/// eye as a rifle is (`cast::sights_held`). The Heavy Repeating Blaster is
/// never raised to the eye (`weapons::Wielded::heavy_repeater`). It is
/// gripped and pulled 0.045 m toward the middle and 0.045 m up instead
/// (`braced`). At ease it is held across the body as a rifle is, turned 30°
/// to the left, and 38° at a run.
const HEAVY: Poses = Poses {
    ready: GunPose::new([0.0, 0.16, 0.235], [2.50, 0.02, 0.05]),
    ready_run: GunPose::new([0.0, 0.17, 0.26], [1.20, -0.12, 0.10]),
    relaxed: GunPose::new([0.10, 0.22, 0.25], [1.832, -0.78, 0.25]),
    relaxed_run: GunPose::new([0.10, 0.22, 0.26], [1.676, -1.011, 0.24]),
    braced: GunPose::new([0.02, 0.115, 0.19], [3.00, 0.0, 0.0]),
};

/// A single pistol's poses in the right hand alone (the Combat option
/// "Pistol grip" set to one hand). Ready, at the hip, the pistol is held
/// near and low. The muzzle
/// stands 0.5765 m ahead, 0.05 m right and 0.066 m down, 54% of the way
/// across the screen and 59% of the way down it. The hand that grips the
/// pistol stands 62% of the way across.
///
/// The barrel runs to a point on the view's line 1.3 m ahead of the eyes.
/// Any point on that line shows in the middle of the screen, so the barrel
/// runs on screen from the gun to the crosshair, and a bolt leaves along
/// it. The pistol turns 4° to the left and tips 5° up.
///
/// The elbow hangs 20° out from straight down (`PISTOL_ELBOW_DEG`), so the
/// forearm comes up to the grip from below and a little to the right. Drawn
/// from KOTOR's own models, the hand then bends about 66° up and 42° to the
/// side from the line of the forearm.
///
/// At a run the muzzle stands 0.506 m ahead, 0.018 m right and 0.10 m down,
/// and the pistol tips 3° up and turns 5° to the left. Pulled in, the muzzle
/// stands 0.487 m ahead, 0.03 m right and 0.062 m down, and the barrel also
/// runs to the view's line, 0.90 m ahead. The pistol then tips 8.5° up and
/// turns 4° to the left.
///
/// At ease the pistol is held at the low ready (`LOW_READY`): low before
/// the belly, pointing 16° to the left and 17° down.
const PISTOL: Poses = Poses {
    ready: GunPose::new([0.5765, 0.0499, 0.0662], [1.30, 0.0, 0.0]),
    ready_run: GunPose::new([0.506, 0.0184, 0.0997], [1.6998, -0.0856, 0.0367]),
    relaxed: LOW_READY,
    relaxed_run: LOW_READY_RUN,
    braced: GunPose::new([0.487, 0.0295, 0.0622], [0.90, 0.0, 0.0]),
};

/// Which way the right elbow points while a single pistol is held in one
/// hand before the eyes (degrees from straight down toward the outside of
/// the body, `pistol_elbow_deg`).
const PISTOL_ELBOW_DEG: f32 = 20.0;
/// Which way the right elbow points while a single pistol is held in both
/// hands before the eyes: straight down, so both forearms come up to the
/// grip from below, as they do in Ready or Not.
const BOTH_HANDS_ELBOW_DEG: f32 = 0.0;

/// Each pistol of a pair, for the right hand (the left hand's are mirrored).
/// Ready, the muzzle stands 0.50 m ahead, 0.10 m right and 0.06 m down, 60%
/// of the way across the screen and 59% of the way down it. At ease each
/// pistol is 0.045 m lower than ready and points a little down, still in
/// view beside the other.
const PAIR: Poses = Poses {
    ready: GunPose::new([0.50, 0.10, 0.06], [3.00, 0.02, -0.025]),
    ready_run: GunPose::new([0.45, 0.11, 0.085], [1.20, 0.06, -0.075]),
    relaxed: GunPose::new([0.47, 0.115, 0.13], [2.00, 0.08, 0.22]),
    relaxed_run: GunPose::new([0.43, 0.105, 0.15], [1.20, 0.08, 0.06]),
    braced: GunPose::new([0.50, 0.065, 0.075], [3.00, 0.0, 0.0]),
};

/// A single pistol at the low ready, the way it is held at ease in one hand
/// or in both. The pistol points 16° to the left and 17° down. Its muzzle
/// stands 0.522 m ahead of the eye, 0.049 m left and 0.1875 m below it,
/// 45% of the way across the screen and 77% of the way down it. The hand
/// that grips it stands 59% of the way across, under the screen's bottom
/// edge.
const LOW_READY: GunPose = GunPose::new([0.522, -0.0487, 0.1875], [1.4412, -0.3123, 0.4798]);

/// How a stun baton or a plasma torch is held before the eyes at one
/// moment (`baton_held`). `fist` is where the fist stands, in the carry
/// frame (metres: ahead of the eyes, to the right, and down). The baton
/// runs up out of the thumb's side of the fist, as KOTOR's swords do. It
/// leans `forward_deg` degrees forward from upright and `left_deg` degrees
/// to the left, toward the middle of the screen.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct BatonPose {
    pub fist: [f32; 3],
    pub forward_deg: f32,
    pub left_deg: f32,
}

impl BatonPose {
    /// This pose `share` of the way to `other`.
    fn toward(self, other: BatonPose, share: f32) -> BatonPose {
        let mix = |a: f32, b: f32| a + (b - a) * share;
        BatonPose {
            fist: std::array::from_fn(|i| mix(self.fist[i], other.fist[i])),
            forward_deg: mix(self.forward_deg, other.forward_deg),
            left_deg: mix(self.left_deg, other.left_deg),
        }
    }
}

/// The holds of a stun baton or a plasma torch before the eyes: ready, ready
/// at a run, at ease, and at ease at a run.
///
/// Ready, the fist stands 0.42 m ahead of the eyes, 0.20 m to the right and
/// 0.22 m down, 73% of the way across the screen and 90% of the way down
/// it. The baton stands upright out of the fist, leaning 20° forward and
/// 15° to the left, toward the middle of the screen. The hand points ahead
/// and 10° in toward the middle, with the palm to the left, so the wrist is
/// straight. At a run the fist drops 2 cm and the baton leans 28° forward.
/// At ease the fist is 5 cm lower than ready and the baton leans 40°
/// forward and 10° to the left.
pub(crate) const BATON: [BatonPose; 4] = [
    BatonPose {
        fist: [0.42, 0.20, 0.22],
        forward_deg: 20.0,
        left_deg: 15.0,
    },
    BatonPose {
        fist: [0.42, 0.20, 0.24],
        forward_deg: 28.0,
        left_deg: 15.0,
    },
    BatonPose {
        fist: [0.42, 0.20, 0.27],
        forward_deg: 40.0,
        left_deg: 10.0,
    },
    BatonPose {
        fist: [0.42, 0.20, 0.28],
        forward_deg: 45.0,
        left_deg: 10.0,
    },
];

/// How far in toward the middle of the screen the hand that holds a baton
/// points (degrees, from straight ahead).
const BATON_INWARD_DEG: f32 = 10.0;

/// Where a baton held in `pose` stands (game space, relative to the eyes,
/// in the carry frame `axes`): the fist (metres), the way the hand points
/// from the wrist to the knuckles (unit), and the way the baton runs up out
/// of the fist (unit). The two ways are square to each other, so the hand
/// can be turned to both at once (`cast::gun_aim`).
pub(crate) fn baton_held(pose: BatonPose, [forward, right, up]: [Vec3; 3]) -> (Vec3, Vec3, Vec3) {
    let [ahead, aside, down] = pose.fist;
    let fist = forward * ahead + right * aside - up * down;
    let (lean, left) = (pose.forward_deg.to_radians(), pose.left_deg.to_radians());
    let stick = (up + forward * lean.tan() - right * left.tan()).normalize_or(up);
    let toward = (forward - right * BATON_INWARD_DEG.to_radians().tan()).normalize_or(forward);
    let way = (toward - stick * toward.dot(stick)).normalize_or(forward);
    (fist, way, stick)
}
/// The low ready at a run. The pistol is carried 0.03 m nearer the eye and
/// 0.03 m further right, pointing the same way. The muzzle stands 48% of the
/// way across the screen and 79% of the way down it.
const LOW_READY_RUN: GunPose = GunPose::new([0.492, -0.0187, 0.1875], [1.2733, -0.2428, 0.436]);

/// A single pistol's poses in both hands (`Hold::BothHands`, the Combat
/// option "Pistol grip" set to two hands).
///
/// Ready, at the hip, the pistol is held before the chest as Ready or Not
/// holds its pistol, a little further ahead than the low ready. The muzzle
/// stands 0.58 m ahead, 0.02 m right and 0.07 m down, 0.07 m further ahead
/// than the low ready's muzzle. The pistol tips 5° up and turns 3° to the
/// left. The top of K1's blaster pistol's rear end then stands 0.22 m ahead
/// of the eye, 58% of the way across the screen and 61% of the way down it,
/// about where Ready or Not shows the rear sight. The hands are at the
/// bottom of the screen under it, and both elbows hang straight down
/// (`BOTH_HANDS_ELBOW_DEG`). At a run the muzzle stands 0.54 m ahead and
/// 0.11 m down, and the pistol points down ahead. Pulled in, the muzzle
/// stands 0.52 m ahead, 0.03 m right and 0.08 m down.
///
/// At ease the pistol is held at the low ready, as it is in one hand
/// (`LOW_READY`).
const BOTH_HANDS_POSES: Poses = Poses {
    ready: GunPose::new([0.58, 0.02, 0.07], [3.564, -0.136, -0.191]),
    ready_run: GunPose::new([0.54, 0.04, 0.11], [1.60, -0.06, 0.27]),
    relaxed: LOW_READY,
    relaxed_run: LOW_READY_RUN,
    braced: GunPose::new([0.52, 0.03, 0.08], [3.515, -0.022, -0.077]),
};

/// A rifle's poses on a body seen from outside (`Outside::Rifle`). They
/// are measured from the middle between the shoulders, level with the
/// floor: metres ahead, to the right, and down. The first three numbers
/// place the rifle's seat, where the stock meets the shoulder, and the
/// other three the point its barrel runs to.
///
/// - At the low ready the rifle is carried across the body, all of it
///   before the body. Its seat stands 0.14 m ahead of the shoulders, 0.17 m
///   right and 0.10 m under them, before the right shoulder. The barrel
///   points 45° to the left and 30° down, so the muzzle is before the left
///   hip. At a run the rifle is carried the same way, turned 52° to the
///   left and 20° down.
/// - Ready, the stock stays near the right shoulder and the barrel points
///   level and ahead. Its seat stands 0.13 m ahead, 0.15 m right and 0.03 m
///   under the shoulders. The rifle fires from this stance when [Aim] is
///   not held, so a shot does not move it. At a run the ready rifle points 25° to the left and 15° down.
/// - Aiming, the stock goes into the shoulder and the rifle comes up to the
///   eye (`asset_ja::rig::Aim::butt`). This stance lets go of the rifle as
///   far as it is raised, so the pose here only says where the raise
///   starts from.
///
/// The first-person poses stand high and near the eye, so that the gun shows
/// on the screen.
const OUTSIDE_RIFLE: Poses = Poses {
    ready: GunPose::new([0.13, 0.15, 0.03], [3.00, 0.11, 0.03]),
    ready_run: GunPose::new([0.13, 0.17, 0.07], [1.44, -0.44, 0.46]),
    relaxed: GunPose::new([0.14, 0.17, 0.10], [1.06, -0.75, 0.85]),
    relaxed_run: GunPose::new([0.13, 0.18, 0.10], [1.00, -0.93, 0.61]),
    braced: GunPose::new([0.12, 0.17, 0.03], [2.12, 0.17, 0.03]),
};

/// The poses of KOTOR's Heavy Repeating Blaster on a body seen from outside
/// (`Outside::Heavy`), measured as a rifle's are. It is heavy, so it is
/// carried and fired under the right forearm and never put to the shoulder.
///
/// - At the low ready it is carried across the body as a rifle is, 0.12 m
///   lower. It points 40° to the left and 28° down, and at a run 48° to
///   the left and 18° down.
/// - Ready, it is held level under the right forearm and points ahead. Its
///   rear end stands 0.06 m behind the shoulders, 0.20 m right and 0.20 m
///   under them, which is the height of the lower ribs. The right hand
///   holds the grip beside the ribs, and the left arm reaches across to
///   the fore-end.
/// - Aiming, the holder pulls it up under the right arm. Its rear end
///   stands 0.03 m behind the shoulders, 0.19 m right and 0.13 m under
///   them, and it still points level.
const OUTSIDE_HEAVY: Poses = Poses {
    ready: GunPose::new([-0.06, 0.20, 0.20], [2.00, 0.14, 0.20]),
    ready_run: GunPose::new([0.12, 0.19, 0.18], [1.50, -0.31, 0.49]),
    relaxed: GunPose::new([0.12, 0.20, 0.22], [1.13, -0.65, 0.92]),
    relaxed_run: GunPose::new([0.12, 0.21, 0.22], [1.07, -0.85, 0.68]),
    braced: GunPose::new([-0.03, 0.19, 0.13], [3.00, 0.12, 0.13]),
};

/// The poses of a repeating blaster lighter than the heavy one on a body
/// seen from outside (`Outside::Repeater`), measured as a rifle's are. The
/// light and medium repeaters are held between a rifle and the heavy
/// repeater.
///
/// - At the low ready it is carried across the body, between where a rifle
///   and the heavy repeater are carried.
/// - Ready, its stock rests against the chest under the right shoulder,
///   and it points level and ahead. Its rear end stands 0.03 m ahead of
///   the shoulders, 0.18 m right and 0.11 m under them. A rifle's stock
///   stands 0.03 m under the shoulders, and the heavy repeater's rear end
///   0.20 m.
/// - Aiming, it goes to the shoulder as a rifle does (`Outside::shouldered`).
const OUTSIDE_REPEATER: Poses = Poses {
    ready: GunPose::new([0.03, 0.18, 0.11], [3.00, 0.12, 0.11]),
    ready_run: GunPose::new([0.12, 0.18, 0.13], [1.47, -0.37, 0.48]),
    relaxed: GunPose::new([0.13, 0.19, 0.16], [1.10, -0.70, 0.89]),
    relaxed_run: GunPose::new([0.12, 0.20, 0.16], [1.03, -0.89, 0.65]),
    braced: GunPose::new([0.12, 0.17, 0.03], [2.12, 0.17, 0.03]),
};

/// A single pistol held in one hand on a body seen from outside
/// (`Outside::Pistol`), for the right hand. The numbers are the muzzle and
/// the point the barrel runs to, in metres from the middle between the
/// shoulders: ahead, to the right, and down. A pistol is held so while the
/// Combat option "Pistol grip" says One hand.
///
/// - At the low ready the arm hangs loosely at the side. The muzzle stands
///   0.40 m ahead, 0.24 m right and 0.68 m under the shoulders, beside the
///   thigh, and the pistol points 45° down. At a run the pistol points 30°
///   down.
/// - Ready, the elbow is bent and the forearm points ahead. The muzzle
///   stands 0.56 m ahead, 0.18 m right and 0.22 m under the shoulders, and
///   the pistol points level.
/// - Aiming, the arm is pushed out before the shoulder. The muzzle stands
///   0.86 m ahead and 0.14 m right, level with the shoulders.
const OUTSIDE_PISTOL: Poses = Poses {
    ready: GunPose::new([0.56, 0.18, 0.22], [3.00, 0.14, 0.22]),
    ready_run: GunPose::new([0.52, 0.22, 0.30], [2.60, 0.22, 0.60]),
    relaxed: GunPose::new([0.40, 0.24, 0.68], [1.46, 0.24, 1.74]),
    relaxed_run: GunPose::new([0.42, 0.25, 0.58], [1.60, 0.25, 1.26]),
    braced: GunPose::new([0.86, 0.14, 0.00], [3.00, 0.10, 0.00]),
};

/// A pair of pistols' poses on a body seen from outside (`Outside::Pair`).
/// The numbers are a gun's muzzle and the point
/// its barrel runs to, in metres from the middle between the shoulders:
/// ahead, out to the gun's own side, and down. The two guns take the same
/// poses, the left gun's mirrored (`cast::gun_aim`), so they always stand at
/// the same height.
///
/// - At the low ready both arms hang loosely at the sides with the elbows a
///   little bent. Each muzzle stands 0.40 m ahead, 0.24 m out and 0.68 m
///   under the shoulders, beside the thigh, and each gun points 45° down.
///   At a run each gun points 30° down.
/// - Ready, both elbows are bent and both forearms point ahead. Each muzzle
///   stands 0.60 m ahead, 0.21 m out and 0.22 m under the shoulders, and
///   both guns point level. At a run they are held 0.06 m lower and point
///   6° down.
/// - Aiming, with [Aim] held, both arms are pushed straight out before the
///   shoulders. Each muzzle stands 0.84 m ahead, 0.19 m out and 0.03 m under
///   the shoulders. The guns are 0.38 m apart, as wide as the shoulders,
///   and point level.
/// - A shot fired without [Aim] held leaves from the ready stance. Each
///   gun's muzzle flips up as its shot leaves (`recoil::PAIR_PUSH`). The
///   arms stay where they are, so the guns do not go up and down with
///   every shot.
///
/// Each elbow points down and a little out from the body
/// (`OUTSIDE_PAIR_ELBOWS`). The frame follows the look up and down, to 55°
/// down and 65° up (`carried_outside_looking`), so the arms rise and fall
/// with the aim.
const OUTSIDE_PAIR: Poses = Poses {
    ready: GunPose::new([0.60, 0.21, 0.22], [3.00, 0.21, 0.22]),
    ready_run: GunPose::new([0.58, 0.22, 0.28], [2.60, 0.22, 0.50]),
    relaxed: GunPose::new([0.40, 0.24, 0.68], [1.46, 0.24, 1.74]),
    relaxed_run: GunPose::new([0.42, 0.25, 0.58], [1.60, 0.25, 1.26]),
    braced: GunPose::new([0.84, 0.19, 0.03], [3.00, 0.19, 0.03]),
};

impl Hold {
    pub(crate) fn poses(self) -> Poses {
        match self {
            Hold::Rifle => RIFLE,
            Hold::Heavy => HEAVY,
            Hold::Pistol => PISTOL,
            Hold::BothHands => BOTH_HANDS_POSES,
        }
    }

    /// The poses of the gun in each hand of a pair of pistols (`pair`), or
    /// else this hold's own poses.
    pub(crate) fn poses_in(self, pair: bool) -> Poses {
        match self {
            Hold::Pistol if pair => PAIR,
            _ => self.poses(),
        }
    }
}

/// A single pistol's poses `both` of the way from one hand's
/// (`Hold::Pistol`) to both hands' (`Hold::BothHands`), for a grip being
/// switched (`Grip`). Each pose is mixed by its muzzle and its aim point.
pub(crate) fn pistol_poses(both: f32) -> Poses {
    let mix = |one: GunPose, two: GunPose| one.toward(two, both);
    Poses {
        ready: mix(PISTOL.ready, BOTH_HANDS_POSES.ready),
        ready_run: mix(PISTOL.ready_run, BOTH_HANDS_POSES.ready_run),
        relaxed: mix(PISTOL.relaxed, BOTH_HANDS_POSES.relaxed),
        relaxed_run: mix(PISTOL.relaxed_run, BOTH_HANDS_POSES.relaxed_run),
        braced: mix(PISTOL.braced, BOTH_HANDS_POSES.braced),
    }
}

/// Which way the right elbow points (degrees out from straight down toward
/// the outside of the body, `asset_ja::rig::Aim::elbow`) while a single
/// pistol is held at the hip before the eyes, `both` of the way from one
/// hand to both hands (`Grip`). A pistol in one hand has its elbow 20° out
/// (`PISTOL_ELBOW_DEG`), and a pistol in both hands has it straight down
/// (`BOTH_HANDS_ELBOW_DEG`). A rifle and a heavy repeater leave the elbow
/// where the pose has it.
pub(crate) fn pistol_elbow_deg(both: f32) -> f32 {
    PISTOL_ELBOW_DEG + (BOTH_HANDS_ELBOW_DEG - PISTOL_ELBOW_DEG) * both.clamp(0.0, 1.0)
}

/// How long a single pistol's grip takes to change between one hand and
/// two (seconds), as the player switches it (`Grip`).
pub(crate) const GRIP_SWITCH_S: f32 = 0.35;
/// How far a pistol at the hip dips (metres) halfway through a grip switch,
/// as the left hand takes it or lets it go. At the sights it dips
/// `GRIP_DIP_SIGHTS_M`.
pub(crate) const GRIP_DIP_M: f32 = 0.015;
pub(crate) const GRIP_DIP_SIGHTS_M: f32 = 0.005;
/// How far a pistol at the hip rolls its top toward the left hand
/// (degrees) halfway through a grip switch. At the sights it rolls half as
/// far.
pub(crate) const GRIP_ROLL_DEG: f32 = 7.0;

/// A single pistol's grip before the eyes as it changes between one hand
/// and two (`pistol_grip`). The player switches it with the saber style key
/// (`grip_view`), at the hip or at the sights. Raising the pistol to the eye
/// or lowering it keeps the grip.
///
/// The grip goes from one hand to two over `GRIP_SWITCH_S`, eased in and
/// out as the raise to the eye is (`smoothstep`). The hold moves from one
/// hand's poses to both hands' (`pistol_poses`), the elbow turns
/// (`pistol_elbow_deg`), and the left hand reaches onto the grip or lets it
/// go (`asset_ja::rig::Aim::support_free`). Halfway through, the pistol dips
/// `GRIP_DIP_M` and rolls its top `GRIP_ROLL_DEG` toward the left hand, and
/// both come back as the switch ends. A grip that was never stepped starts
/// where the options have it, without a switch.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct Grip {
    /// How far the grip has gone toward both hands (0 to 1), before the
    /// ease.
    share: Option<f32>,
}

impl Grip {
    /// Steps the grip by `dt_s` seconds toward what `both` says (true for
    /// both hands).
    pub(crate) fn step(&mut self, both: bool, dt_s: f32) {
        let wanted = f32::from(both);
        let share = self.share.get_or_insert(wanted);
        let most = dt_s.max(0.0) / GRIP_SWITCH_S;
        *share += (wanted - *share).clamp(-most, most);
    }

    /// The grip set at once to what `both` says, without a switch: for a
    /// gun that is not a single pistol before the eyes.
    pub(crate) fn snap(&mut self, both: bool) {
        self.share = Some(f32::from(both));
    }

    /// How far the grip is in both hands (0 to 1), eased.
    pub(crate) fn both(&self, wanted: bool) -> f32 {
        smoothstep(0.0, 1.0, self.share.unwrap_or(f32::from(wanted)))
    }

    /// How far into a switch the pistol is (0 to 1 halfway and back to 0).
    fn swing(&self) -> f32 {
        self.share.map_or(0.0, |share| {
            (std::f32::consts::PI * smoothstep(0.0, 1.0, share)).sin()
        })
    }

    /// How far the pistol dips now (metres) for a switch under way, raised
    /// `up` of the way to the eye.
    pub(crate) fn dip_m(&self, up: f32) -> f32 {
        let up = up.clamp(0.0, 1.0);
        self.swing() * (GRIP_DIP_M + (GRIP_DIP_SIGHTS_M - GRIP_DIP_M) * up)
    }

    /// How far the pistol rolls its top to the left now (degrees) for a
    /// switch under way, raised `up` of the way to the eye.
    pub(crate) fn roll_deg(&self, up: f32) -> f32 {
        self.swing() * GRIP_ROLL_DEG * (1.0 - 0.5 * up.clamp(0.0, 1.0))
    }
}

/// A single pistol held in both hands on a body seen from outside, as a
/// trained shooter holds one. The numbers are the muzzle and the point
/// the barrel runs to, in metres from the middle between the shoulders:
/// ahead, to the right, and down.
///
/// - At the low ready the pistol is held before the belt, in the middle of
///   the body, and points 50° down.
/// - Ready, it is held out before the upper chest and points level. Its
///   muzzle stands 0.74 m ahead of the shoulders and 0.06 m under them.
///   The pistol fires from this stance when [Aim] is not held, so a shot
///   does not push it out and pull it back.
/// - Aiming, both arms push it out before the chin.
const OUTSIDE_PISTOL_BOTH: Poses = Poses {
    ready: GunPose::new([0.74, 0.03, 0.06], [3.00, 0.03, 0.06]),
    ready_run: GunPose::new([0.48, 0.04, 0.26], [1.90, 0.04, 0.64]),
    relaxed: GunPose::new([0.42, 0.04, 0.62], [1.38, 0.04, 1.77]),
    relaxed_run: GunPose::new([0.42, 0.05, 0.52], [1.57, 0.05, 1.48]),
    braced: GunPose::new([0.84, 0.02, -0.10], [3.00, 0.02, -0.10]),
};

/// How a gun is held by a body seen from outside (`cast::gun_aim`): which
/// poses it takes, which way its elbow points, and how its holder stands.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum Outside {
    /// One gun of a pair of pistols, the left gun if true.
    Pair(bool),
    /// A single pistol, held in both hands as far as the share says (0 for
    /// one hand, 1 for both).
    Pistol(f32),
    /// A rifle, a carbine or a bowcaster, held in both hands.
    Rifle,
    /// A repeating blaster lighter than the heavy one. Its stock is tucked
    /// under the arm, and it goes to the shoulder to aim.
    Repeater,
    /// KOTOR's Heavy Repeating Blaster, carried under the forearm.
    Heavy,
}

impl Outside {
    /// The stance of a gun held as `hold`: one of a `pair`, the `left` one,
    /// or a single pistol `both` of the way into both hands. `heavy` says
    /// that a repeating blaster is KOTOR's Heavy Repeating Blaster
    /// (`weapons::Wielded::heavy_repeater`).
    pub(crate) fn of(hold: Hold, (pair, left): (bool, bool), both: f32, heavy: bool) -> Outside {
        match hold {
            Hold::Pistol | Hold::BothHands if pair => Outside::Pair(left),
            Hold::Pistol | Hold::BothHands => Outside::Pistol(both.clamp(0.0, 1.0)),
            Hold::Rifle => Outside::Rifle,
            Hold::Heavy if heavy => Outside::Heavy,
            Hold::Heavy => Outside::Repeater,
        }
    }

    /// The poses of the gun, measured from the middle between the
    /// shoulders (`carried_outside_looking`).
    pub(crate) fn poses(self) -> Poses {
        match self {
            Outside::Pair(_) => OUTSIDE_PAIR,
            Outside::Pistol(both) => {
                let one = OUTSIDE_PISTOL;
                let two = OUTSIDE_PISTOL_BOTH;
                Poses {
                    ready: one.ready.toward(two.ready, both),
                    ready_run: one.ready_run.toward(two.ready_run, both),
                    relaxed: one.relaxed.toward(two.relaxed, both),
                    relaxed_run: one.relaxed_run.toward(two.relaxed_run, both),
                    braced: one.braced.toward(two.braced, both),
                }
            }
            Outside::Rifle => OUTSIDE_RIFLE,
            Outside::Repeater => OUTSIDE_REPEATER,
            Outside::Heavy => OUTSIDE_HEAVY,
        }
    }

    /// Whether the gun is put to the shoulder as it is raised to aim
    /// (`asset_ja::rig::Aim::butt`). A rifle is, and so is a repeating
    /// blaster lighter than the heavy one. The heavy one stays under the
    /// arm.
    pub(crate) fn shouldered(self) -> bool {
        matches!(self, Outside::Rifle | Outside::Repeater)
    }

    /// How far ahead of the shoulders the grip stands at least (metres,
    /// `GRIP_AHEAD_M`), and how much of that counts (0 to 1). `ready` is how
    /// much the gun follows the look (`Carry::follows_view`). A pistol that
    /// hangs in one hand at the low ready stays beside the thigh.
    pub(crate) fn grip_ahead(self, ready: f32) -> (f32, f32) {
        let [one, two, stocked] = GRIP_AHEAD_M;
        match self {
            Outside::Pair(_) => (one, ready),
            Outside::Pistol(both) => (one + (two - one) * both, both + (1.0 - both) * ready),
            Outside::Rifle | Outside::Repeater | Outside::Heavy => (stocked, 1.0),
        }
    }

    /// Which way the gun arm's elbow points at the low ready, ready and
    /// aiming: degrees out from straight down, and how far back as a share
    /// of that way's length (`asset_ja::rig::Aim::elbow_back`). None for a
    /// rifle, whose elbows the stock at the shoulder and the carry place.
    fn elbows(self) -> Option<[[f32; 2]; 3]> {
        match self {
            Outside::Pair(_) => Some(OUTSIDE_PAIR_ELBOWS),
            Outside::Pistol(both) => {
                let one = OUTSIDE_PISTOL_ELBOWS;
                let two = OUTSIDE_PISTOL_BOTH_ELBOWS;
                Some(std::array::from_fn(|row| {
                    std::array::from_fn(|col| {
                        one[row][col] + (two[row][col] - one[row][col]) * both
                    })
                }))
            }
            Outside::Rifle => None,
            Outside::Repeater => Some(OUTSIDE_REPEATER_ELBOWS),
            Outside::Heavy => Some(OUTSIDE_HEAVY_ELBOWS),
        }
    }

    /// The gun arm's elbow now, as `carry` has the gun: the angle out from
    /// straight down (radians) and how far back.
    pub(crate) fn elbow(self, carry: &Carry) -> Option<(f32, f32)> {
        let [relaxed, ready, braced] = self.elbows()?;
        let part = |i: usize| carry.mix_outside([relaxed[i], ready[i], braced[i]]);
        Some((part(0).to_radians(), part(1)))
    }

    /// How the holder stands now, as `carry` has the gun: how far the
    /// trunk leans forward (radians) and how far the hips sink (metres).
    pub(crate) fn posture(self, carry: &Carry) -> (f32, f32) {
        let [relaxed, ready, braced] = match self {
            Outside::Pair(_) => OUTSIDE_PAIR_POSTURE,
            Outside::Pistol(_) => OUTSIDE_PISTOL_POSTURE,
            Outside::Rifle => OUTSIDE_RIFLE_POSTURE,
            Outside::Repeater => OUTSIDE_REPEATER_POSTURE,
            Outside::Heavy => OUTSIDE_HEAVY_POSTURE,
        };
        let part = |i: usize| carry.mix_outside([relaxed[i], ready[i], braced[i]]);
        (part(0).to_radians(), part(1))
    }
}

/// Which way each elbow of a pair of pistols points at the low ready,
/// ready and aiming (`Outside::elbows`). At the low ready the arms hang,
/// and the elbows point back. Aiming, the arms are out and the elbows
/// point down and a little out.
const OUTSIDE_PAIR_ELBOWS: [[f32; 2]; 3] = [[12.0, 1.0], [20.0, 0.3], [25.0, 0.0]];
/// The same for a single pistol in one hand, and in both hands.
const OUTSIDE_PISTOL_ELBOWS: [[f32; 2]; 3] = [[12.0, 1.0], [20.0, 0.3], [20.0, 0.0]];
const OUTSIDE_PISTOL_BOTH_ELBOWS: [[f32; 2]; 3] = [[35.0, 0.6], [40.0, 0.3], [30.0, 0.0]];
/// The same for the heavy repeating blaster carried under the forearm, and
/// for a lighter repeating blaster with its stock under the arm.
const OUTSIDE_HEAVY_ELBOWS: [[f32; 2]; 3] = [[37.0, 1.1], [37.0, 1.1], [37.0, 1.1]];
const OUTSIDE_REPEATER_ELBOWS: [[f32; 2]; 3] = [[37.0, 1.1], [37.0, 1.1], [37.0, 1.1]];

/// How a man stands with each kind of gun at the low ready, ready and
/// aiming (`Outside::posture`): how far his trunk leans forward (degrees)
/// and how far his hips sink as his knees bend (metres). At the low ready
/// he stands upright. With two pistols ready he leans 5° forward and his
/// hips sink 3 cm. Aiming them, he leans 10° and sinks 5 cm. A single
/// pistol and a rifle take a degree or two more. A man with a repeating
/// blaster stands lower in every stance, since the gun is heavy: his hips
/// sink 7 cm while he aims.
const OUTSIDE_PAIR_POSTURE: [[f32; 2]; 3] = [[0.0, 0.0], [5.0, 0.03], [10.0, 0.05]];
const OUTSIDE_PISTOL_POSTURE: [[f32; 2]; 3] = [[0.0, 0.0], [6.0, 0.03], [11.0, 0.05]];
const OUTSIDE_RIFLE_POSTURE: [[f32; 2]; 3] = [[0.0, 0.0], [7.0, 0.03], [12.0, 0.05]];
const OUTSIDE_REPEATER_POSTURE: [[f32; 2]; 3] = [[1.0, 0.01], [7.0, 0.04], [12.0, 0.05]];
const OUTSIDE_HEAVY_POSTURE: [[f32; 2]; 3] = [[2.0, 0.02], [7.0, 0.05], [10.0, 0.07]];

/// How fast a character goes at a full run, for the sway and the run pose
/// (metres a second). KOTOR's player runs 5.4 m/s.
/// The speed of a run (metres a second), shared with `fp_block`.
pub(crate) const RUN_SPEED: f32 = 5.2;
/// From what share of a full run the run pose starts to show, and from
/// which it shows in full. A pad's stick pushed part of the way jogs below
/// it, so a jog keeps the ready hold or the hold at ease and only sways
/// more.
const RUN_FROM: (f32, f32) = (0.78, 0.96);
/// How long the gun takes to go between its poses (seconds, the time
/// constants): to ready, to ease, the run, and pulled in.
const READY_S: f32 = 0.09;
const RELAX_S: f32 = 0.16;
const RUN_S: f32 = 0.16;
const BRACE_S: f32 = 0.07;
/// How long the raise to the eye trails the sim's raise (seconds, the time
/// constant). The sim raises a gun over 200 ms and lowers it over 150 ms.
/// Eased a second time, the gun would reach the eye within two frames.
/// Trailing the sim's raise by this, it arrives over about a quarter of a
/// second.
const SIGHT_S: f32 = 0.035;
/// How long the pace the sway goes by takes to follow the speed (seconds).
const PACE_S: f32 = 0.12;
/// How much of the sway is left with the gun raised to the eye (a share).
const SWAY_AT_SIGHTS: f32 = 0.15;

/// How far behind the muzzle a gun held in one hand turns (metres): about
/// where the hand grips it (`Carry::turn`). A gun held in both hands turns
/// about its seat while it is at the hip. At the sights it turns about a
/// point `REAR_SIGHT_SHARE` of the way from its seat to its muzzle, about
/// where its rear sight is, so the rear sight stays nearly still.
pub(crate) const PISTOL_PIVOT_M: f32 = 0.15;
pub(crate) const REAR_SIGHT_SHARE: f32 = 0.4;

/// How far a gun raised to the eye lags behind the view as the view turns:
/// as far as the view turns in `LAG_S` seconds, and `LAG_MOST_DEG` degrees
/// at most. The lag comes and goes over `LAG_EASE_S` (seconds, the time
/// constant). A view turning at 100 degrees a second leaves the gun 0.6
/// degrees behind. A gun at the hip does not lag.
const LAG_S: f32 = 0.006;
const LAG_MOST_DEG: f32 = 1.2;
const LAG_EASE_S: f32 = 0.05;

/// How far the steps turn a gun raised to the eye (degrees). Walking, its
/// muzzle swings 0.17 degrees from side to side and 0.10 degrees up and
/// down. At a full run it swings 0.33 and 0.20 degrees. The first-person
/// tuning's `sway` scales it too.
const SIGHTS_SWAY_DEG: [[f32; 2]; 2] = [[0.08, 0.25], [0.05, 0.15]];

/// How far a gun rolls on its way up to the eye at most (degrees, its top
/// to the left). Metro Exodus rolls its guns about this far as they come
/// up to the eye (`cant_deg`).
const CANT_DEG: f32 = 10.0;

/// The settle as the gun arrives at the eye (`Carry::settle`). It starts
/// once the gun is `SETTLE_FROM` of the way up. At most the rear of the gun
/// rises `SETTLE_M` (metres) past the line of sight, and the gun rolls
/// `SETTLE_ROLL_DEG` (degrees) past upright. One swing takes
/// `SETTLE_SWING_S` (seconds), and the settle dies away over
/// `SETTLE_DIE_S` (seconds, the time constant). In all it rises 2.4 mm,
/// dips 0.8 mm and is gone within a quarter of a second.
const SETTLE_FROM: f32 = 0.97;
pub(crate) const SETTLE_M: f32 = 0.004;
pub(crate) const SETTLE_ROLL_DEG: f32 = 1.5;
const SETTLE_SWING_S: f32 = 0.16;
const SETTLE_DIE_S: f32 = 0.07;

/// What the gun's hold follows over time: how ready, how far into a run,
/// how far pulled in and how far raised it is (each 0 to 1), the steps'
/// phase and the pace.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct Carry {
    ms: Option<f64>,
    pub(crate) ready: f32,
    pub(crate) run: f32,
    pub(crate) brace: f32,
    pub(crate) sight: f32,
    stride: f32,
    pace: f32,
    /// The view angles at the last step (degrees: pitch down, yaw left),
    /// and how far the gun lags behind the view's turn (degrees: muzzle up,
    /// muzzle to the left, `LAG_S`).
    view: Option<[f32; 2]>,
    lag: [f32; 2],
    /// When the raise to the eye last passed `SETTLE_FROM` on its way up
    /// (sim ms), for the settle (`settle`).
    arrived_ms: Option<f64>,
}

/// What the gun's holder does this frame, as `Carry::step` takes it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Doing {
    /// In a fight, or it fired or aimed a moment ago: the ready hold.
    pub ready: bool,
    /// It fired within the last moments, or it aims or charges a shot: no
    /// run pose, whatever its speed.
    pub shooting: bool,
    /// How far the sim has the gun raised by [Aim] or a special (0 to 1,
    /// eased), and whether this gun goes to the eye for it. A gun that
    /// does not is pulled in instead (`Poses::braced`).
    pub raised: f32,
    pub to_eye: bool,
    /// How fast it moves over the ground (metres a second), and whether it
    /// stands on the ground.
    pub speed: f32,
    pub grounded: bool,
    /// Its view angles (degrees: pitch down, yaw left), for the gun's lag
    /// behind the view's turn.
    pub view: [f32; 2],
}

impl Carry {
    /// Follows `doing` to `ms` (sim ms). The first step, and one after a
    /// gap of a quarter of a second, takes every value as it is.
    pub(crate) fn step(&mut self, doing: Doing, ms: f64) {
        let dt = self
            .ms
            .map(|was| ((ms - was) / 1000.0) as f32)
            .filter(|dt| (0.0..0.25).contains(dt));
        self.ms = Some(ms);
        let ready = if doing.ready { 1.0 } else { 0.0 };
        let pace = if doing.grounded {
            doing.speed / RUN_SPEED
        } else {
            0.0
        };
        let running = !doing.shooting && doing.grounded;
        let run = if running {
            smoothstep(RUN_FROM.0, RUN_FROM.1, pace)
        } else {
            0.0
        };
        let (brace, sight) = if doing.to_eye {
            (0.0, doing.raised)
        } else {
            (doing.raised, 0.0)
        };
        let view = self.view.replace(doing.view);
        let Some(dt) = dt else {
            (self.ready, self.run, self.brace, self.sight) = (ready, run, brace, sight);
            self.pace = pace;
            self.lag = [0.0; 2];
            self.arrived_ms = None;
            return;
        };
        let ease = |value: &mut f32, target: f32, seconds: f32| {
            *value += (target - *value) * (1.0 - (-dt / seconds).exp());
        };
        let ready_s = if ready > self.ready { READY_S } else { RELAX_S };
        let was_sight = self.sight;
        ease(&mut self.ready, ready, ready_s);
        ease(&mut self.run, run, RUN_S);
        ease(&mut self.brace, brace, BRACE_S);
        ease(&mut self.sight, sight, SIGHT_S);
        ease(&mut self.pace, pace, PACE_S);
        if was_sight < SETTLE_FROM && self.sight >= SETTLE_FROM {
            self.arrived_ms = Some(ms);
        } else if !doing.to_eye || (sight < was_sight && self.sight < SETTLE_FROM) {
            self.arrived_ms = None;
        }
        // The gun lags behind the view's turn: its muzzle stays up as the
        // view turns down, and to the right as the view turns left.
        // Integrating the angular delta directly and clamping after smoothing
        // makes lag invariant to frame rate vs input tick rate.
        let decay = (-dt / LAG_EASE_S).exp();
        let gain = if dt > 1e-4 {
            (1.0 - decay) / dt
        } else {
            1.0 / LAG_EASE_S
        };
        let impulse = match view {
            Some([pitch, yaw]) => {
                let down = doing.view[0] - pitch;
                let left = (doing.view[1] - yaw + 180.0).rem_euclid(360.0) - 180.0;
                [down, -left].map(|delta| delta * LAG_S * gain)
            }
            None => [0.0; 2],
        };
        for (lag, delta) in self.lag.iter_mut().zip(impulse) {
            *lag = (*lag * decay + delta).clamp(-LAG_MOST_DEG, LAG_MOST_DEG);
        }
        // A step for every `stride` metres: longer steps the faster it goes.
        let stride = 0.70 + 0.11 * doing.speed;
        if doing.grounded {
            self.stride = (self.stride + std::f32::consts::PI * doing.speed * dt / stride)
                .rem_euclid(std::f32::consts::TAU);
        }
    }

    /// The hold of a stun baton or a plasma torch now, before the sway
    /// (`BATON`), mixed as a gun's poses are: by how ready it is and how far
    /// into a run.
    pub(crate) fn baton(&self) -> BatonPose {
        let [ready, ready_run, relaxed, relaxed_run] = BATON;
        let ready = ready.toward(ready_run, self.run);
        let relaxed = relaxed.toward(relaxed_run, self.run);
        relaxed.toward(ready, smoothstep(0.0, 1.0, self.ready))
    }

    /// The pose held now for a first-person gun, before the steps' motion and
    /// the sights: `poses` mixed by how ready the gun is, how far into a run
    /// and how far pulled in, offset by `fp_tune::Tune::gun`.
    pub(crate) fn pose(&self, poses: &Poses) -> GunPose {
        self.pose_outside(poses).moved(crate::fp_tune::get().gun)
    }

    /// The pose held now for a third-person body seen from outside (no
    /// first-person `fp_tune::Tune::gun` offset).
    pub(crate) fn pose_outside(&self, poses: &Poses) -> GunPose {
        let ready = poses.ready.toward(poses.ready_run, self.run);
        let relaxed = poses.relaxed.toward(poses.relaxed_run, self.run);
        relaxed
            .toward(ready, smoothstep(0.0, 1.0, self.ready))
            .toward(poses.braced, smoothstep(0.0, 1.0, self.brace))
    }

    /// A number of a stance at the low ready, ready and aiming, mixed as
    /// `pose_outside` mixes the stance's poses.
    pub(crate) fn mix_outside(&self, [relaxed, ready, braced]: [f32; 3]) -> f32 {
        let held = relaxed + (ready - relaxed) * smoothstep(0.0, 1.0, self.ready);
        held + (braced - held) * smoothstep(0.0, 1.0, self.brace)
    }

    /// How far the steps move the gun now (metres: ahead, right, down, as
    /// `GunPose` has them). The whole gun moves by it and does not turn.
    ///
    /// Walking, the gun moves 3 mm from side to side and 2 mm up and down.
    /// At a full run it moves 8 mm and 6 mm, and up to 1.8 times that in
    /// the run pose. Standing, it is still. With the gun raised to the
    /// eye, 15% of it is left. The first-person tuning's `sway` scales all
    /// of it (`fp_tune::Tune::sway`).
    pub(crate) fn sway(&self) -> [f32; 3] {
        let pace = self.pace.clamp(0.0, 1.15);
        let moving = smoothstep(0.02, 0.2, pace);
        let wide = 1.0 + 0.8 * self.run;
        let steady = 1.0 - (1.0 - SWAY_AT_SIGHTS) * self.sight;
        let scale = moving * wide * steady * crate::fp_tune::get().sway;
        let (step, twice) = (self.stride.sin(), (2.0 * self.stride).cos());
        [
            0.0,
            step * (0.0015 + 0.006 * pace) * scale,
            twice * (0.001 + 0.0045 * pace) * scale,
        ]
    }

    /// How far a gun follows the view instead of the carry frame (0 to 1):
    /// all the way for a ready gun, which aims where the view looks, and not
    /// at all for a gun at ease, which is carried across the chest. It mixes
    /// the frame's limits (`READY_PITCH`) and turns the barrel toward the
    /// view's own line (`held_following`).
    pub(crate) fn follows_view(&self) -> f32 {
        smoothstep(0.0, 1.0, self.ready)
    }

    /// How far the raise to the eye has gone (0 to 1), as the view follows
    /// it.
    pub(crate) fn sighted(&self) -> f32 {
        self.sight.clamp(0.0, 1.0)
    }

    /// How far the gun is turned from its hold now (degrees: its muzzle up,
    /// and its muzzle to the left). It turns about a point near its rear
    /// (`PISTOL_PIVOT_M`, `REAR_SIGHT_SHARE`).
    ///
    /// A gun raised to the eye lags behind the view as the view turns
    /// (`LAG_S`). It no longer moves with the steps there (`sway`), so the
    /// steps turn it a little instead (`SIGHTS_SWAY_DEG`). Metro Exodus moves
    /// its sights so: the rear sight stays put and the front of the gun
    /// moves a little. Both grow as the gun comes up, and a gun at the hip
    /// is not turned.
    pub(crate) fn turn(&self) -> [f32; 2] {
        let sight = self.sighted();
        let lagged = sight;
        let pace = self.pace.clamp(0.0, 1.15);
        let moving = smoothstep(0.02, 0.2, pace);
        let swayed = sight * moving * crate::fp_tune::get().sway;
        let (step, twice) = (self.stride.sin(), (2.0 * self.stride).cos());
        let [[across, across_run], [rise, rise_run]] = SIGHTS_SWAY_DEG;
        [
            self.lag[0] * lagged - twice * (rise + rise_run * pace) * swayed,
            self.lag[1] * lagged - step * (across + across_run * pace) * swayed,
        ]
    }

    /// The settle as the gun arrives at the eye at `ms` (sim ms), between -1
    /// and 1. It is a swing that starts as the raise passes `SETTLE_FROM` on
    /// its way up and dies away (`SETTLE_SWING_S`, `SETTLE_DIE_S`). It is 0
    /// at any other time or once the gun leaves sights. The gun shifts up by
    /// `SETTLE_M` times it and rolls past upright by `SETTLE_ROLL_DEG` times
    /// it (`cast::gun_aim`).
    pub(crate) fn settle(&self, ms: f64) -> f32 {
        let Some(from) = self.arrived_ms else {
            return 0.0;
        };
        let t = ((ms - from) / 1000.0) as f32;
        if !(0.0..8.0 * SETTLE_DIE_S).contains(&t) {
            return 0.0;
        }
        (std::f32::consts::TAU * t / SETTLE_SWING_S).sin()
            * (-t / SETTLE_DIE_S).exp()
            * self.sighted()
    }
}

/// How far a gun `up` of the way raised to the eye is rolled (degrees, its
/// top to the left). It rolls in fast as the raise starts, is rolled
/// `CANT_DEG` a quarter of the way up, and rolls upright as it reaches the
/// eye, as Metro Exodus rolls its guns. A gun lowered from the eye rolls
/// the same way back.
pub(crate) fn cant_deg(up: f32) -> f32 {
    CANT_DEG * (std::f32::consts::PI * up.clamp(0.0, 1.0).sqrt()).sin()
}

/// Hermite's ease from 0 at `from` to 1 at `to`.
pub(crate) fn smoothstep(from: f32, to: f32, x: f32) -> f32 {
    let t = ((x - from) / (to - from)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Where a gun held in `pose` stands (game space, metres, relative to the
/// eyes): its muzzle, and the point its barrel runs to. `length` is how far
/// its muzzle stands from its seat along the barrel (0 for a pistol, whose
/// anchor is its muzzle). `side` is 1 for a gun in the right hand and -1
/// for one in the left, which is held mirrored. `sway` is `Carry::sway`'s.
pub(crate) fn held(
    pose: GunPose,
    shape: (f32, f32),
    sway: [f32; 3],
    axes: [Vec3; 3],
) -> (Vec3, Vec3) {
    held_following(pose, shape, sway, (axes, axes), 0.0)
}

/// Where a gun held in `pose` stands, as `held` gives it, with its barrel
/// turned toward the view.
///
/// - Its anchor stands in the carry frame `carry` (`carry_axes`), which
///   follows a steep look only so far. So the gun stays before the chest.
/// - Its aim point stands `follow` (0 to 1) of the way from where the carry
///   frame has it to where the view itself has it (`view`: the view's
///   forward, right and up, with no limit on the pitch). A ready gun
///   follows the view all the way (`Carry::follows_view`), so it points
///   where the view looks however steeply.
///
/// With its aim point in the carry frame too, a gun at the hip would point
/// no further than 55° down and 65° up while the view looks straight down
/// or straight up.
pub(crate) fn held_following(
    pose: GunPose,
    (length, side): (f32, f32),
    sway: [f32; 3],
    (carry, view): ([Vec3; 3], [Vec3; 3]),
    follow: f32,
) -> (Vec3, Vec3) {
    let place = |[forward, right, up]: [Vec3; 3], [ahead, aside, down]: [f32; 3]| {
        forward * (ahead + sway[0]) + right * ((aside + sway[1]) * side) - up * (down + sway[2])
    };
    let anchor = place(carry, pose.anchor);
    let aim = place(carry, pose.aim).lerp(place(view, pose.aim), follow.clamp(0.0, 1.0));
    let barrel = (aim - anchor).normalize_or(carry[0]);
    (anchor + barrel * length, aim)
}

/// The way a gun held before the eyes takes as its up: the view's up `up`
/// (turned with the camera), rolled `roll_deg` about the barrel `barrel`. A
/// positive roll takes the gun's top to the left. The rig stands the gun's
/// top as near this way as the barrel allows (`asset_ja::rig::Aim::upright`).
///
/// The world's up does not serve here. A gun that points steeply up or down
/// has the world's up nearly along its barrel, and it would turn over round
/// the barrel as the view moves from side to side or passes level. The
/// view's up keeps its place against the gun however the view looks.
pub(crate) fn gun_up(barrel: Vec3, up: Vec3, roll_deg: f32) -> Vec3 {
    bevy::math::Quat::from_axis_angle(barrel, -roll_deg.to_radians()) * up
}

/// Where a gun carried in `pose` by a body seen from outside stands (game
/// space, metres, from the middle between its shoulders): its muzzle, and
/// the point its barrel runs to. `shape` is `held`'s length and side. The
/// frame is level and turned `yaw` degrees to the left, the way the body
/// looks. It does not follow the look up or down: a body carries its gun
/// before its chest wherever its head looks.
#[cfg(feature = "probes")]
pub(crate) fn carried_outside(pose: GunPose, shape: (f32, f32), yaw: f32) -> (Vec3, Vec3) {
    carried_outside_looking(pose, shape, [0.0, yaw])
}

/// Where a gun carried by a body seen from outside stands, as
/// `carried_outside` gives it, in a frame turned to the look's `pitch` as
/// well as its `yaw` (degrees, as the view's angles), its pitch limited as
/// a gun at ease's is (`CARRY_PITCH`). Every gun seen from outside is held
/// so (`Outside`).
pub(crate) fn carried_outside_looking(
    pose: GunPose,
    shape: (f32, f32),
    [pitch, yaw]: [f32; 2],
) -> (Vec3, Vec3) {
    let axes = carry_axes([pitch, yaw, 0.0], CARRY_PITCH);
    held(pose, shape, [0.0; 3], axes)
}

/// How far ahead of the middle between its shoulders a body seen from outside
/// holds the grip of its gun at least (metres, `before_belly`): of a ready
/// pistol in one hand, of any pistol in both hands, and of a gun with a
/// stock.
const GRIP_AHEAD_M: [f32; 3] = [0.12, 0.27, 0.16];

/// How far a gun carried by a body seen from outside moves straight ahead so
/// that its holder's hands stay before the belly (metres, in the frame of
/// `carried_outside_looking`). The holds place a pistol by its muzzle, and a
/// gun with a stock by its rear end, in a frame that tips with the look. A
/// pistol that points down has its grip far behind its muzzle, and the longer
/// the pistol is, the nearer the grip comes to the body. A gun with a stock
/// that is held under the arm swings back past the hip as the look goes down.
///
/// `muzzle` and `aim` are where it is held, and `grip` is how far its grip
/// lies from its muzzle, along the barrel and toward its top. `least` is how
/// far ahead the grip stands at least, and how much of that counts
/// (`Outside::grip_ahead`). `reach` is the length of the holder's arms as a
/// share of the player's (`BodyRig::reach`).
pub(crate) fn before_belly(
    (muzzle, aim): (Vec3, Vec3),
    grip: [f32; 2],
    yaw: f32,
    (least, counts): (f32, f32),
    reach: f32,
) -> Vec3 {
    let [ahead, ..] = carry_axes([0.0, yaw, 0.0], CARRY_PITCH);
    let barrel = (aim - muzzle).normalize_or(ahead);
    let top = (Vec3::Z - barrel * barrel.z).normalize_or(ahead);
    let grip = (muzzle + barrel * grip[0] + top * grip[1]).dot(ahead);
    ahead * ((least * reach - grip).max(0.0) * counts)
}

/// The probes of this module (`kjk sim probes --only "first person guns"`).
#[cfg(feature = "probes")]
pub fn probes() -> sim::probe::Checks {
    vec![
        (
            "a body seen from outside carries its gun before its chest",
            checks::carried_before_chest(),
        ),
        (
            "scaling reach keeps a stocked gun's length and clears the chest",
            checks::reach_keeps_barrel_length(),
        ),
        (
            "a steep look leaves a gun at ease behind",
            checks::carry_stops_short(),
        ),
        (
            "a ready gun points where a steep look does",
            checks::ready_follows_view(),
        ),
        (
            "a gun's up keeps its place in the view",
            checks::gun_up_steady(),
        ),
        ("every hold shows on the screen", checks::holds_in_view()),
        (
            "the gun's hold follows what its holder does",
            checks::carry_follows(),
        ),
        ("the gun sways with the pace", checks::sway_by_pace()),
        (
            "a baton is held upright at the lower right",
            checks::baton_upright(),
        ),
        (
            "the left palm is held lower under a repeating blaster",
            checks::repeater_palm_lower(),
        ),
        ("the gun lags behind the view's turn", checks::lags_turn()),
        (
            "the gun rolls on its way to the eye and settles there",
            checks::rolls_and_settles(),
        ),
        (
            "a pistol's grip eases between one hand and two",
            checks::grip_switches(),
        ),
        (
            "a large pistol is shrunk before the eyes",
            checks::large_pistol(),
        ),
        (
            "a bolt fired at the sights is drawn along them",
            crate::cast::bolt_along_sights(),
        ),
        (
            "the own eyes' commands say the player looks through them",
            crate::play_view::own_eyes_held(),
        ),
        (
            "a player's quiet gun goes to the low ready by itself",
            crate::cast::lowers_by_itself_checks(),
        ),
    ]
}

#[cfg(feature = "probes")]
mod checks {
    use super::*;

    /// The tangents of half the height and half the width of the view with
    /// a gun in hand, on a 16:10 screen.
    const VIEW: [f32; 2] = [0.654, 1.046];

    fn check(ok: bool, what: String) -> Result<String, String> {
        if ok { Ok(what) } else { Err(what) }
    }

    /// The carry frame `CARRY_PITCH` follows the view up to a steep look and
    /// then stops: looking level it is the view's own, and looking straight
    /// down it points at most `CARRY_PITCH` down. A stun baton before the
    /// eyes and a gun carried by a body seen from outside keep it. A gun at
    /// ease before the eyes follows the look down all the way
    /// (`AT_EASE_PITCH`).
    pub(crate) fn carry_stops_short() -> Result<String, String> {
        let level = carry_axes([10.0, 30.0, 0.0], CARRY_PITCH);
        let (forward, ..) = collision::trig::angle_vectors([10.0, 30.0, 0.0]);
        let down = carry_axes([89.0, 30.0, 0.0], CARRY_PITCH);
        let pitch = (-down[0].z).asin().to_degrees();
        check(
            level[0].distance(Vec3::from_array(forward)) < 1e-4
                && pitch <= CARRY_PITCH[0]
                && pitch > CARRY_PITCH[0] - 3.0,
            format!("looking 89° down, a gun is carried {pitch:.1}° down"),
        )
    }

    /// The parts of `v` along the view's forward, right and up (`axes`).
    fn in_view(v: Vec3, [forward, right, up]: [Vec3; 3]) -> Vec3 {
        Vec3::new(v.dot(forward), v.dot(right), v.dot(up))
    }

    /// The view's forward, right and up for the view angles `view`.
    fn view_of(view: [f32; 3]) -> [Vec3; 3] {
        let (forward, right, up) = collision::trig::angle_vectors(view);
        [forward, right, up].map(Vec3::from_array)
    }

    /// A ready gun held as `held_following` holds it, for every kind of
    /// gun, on every look from 89° up to 89° down.
    ///
    /// - Its barrel runs to its pose's aim point in the view itself, so it
    ///   lines up with the crosshair as it does looking level.
    /// - Looking down it keeps its place on the screen: its muzzle and its
    ///   barrel stand in the view as they do looking level.
    /// - Looking up, its frame stops at 65° (`READY_PITCH`), and its barrel
    ///   still runs to the aim point.
    /// - A pistol at ease looking down keeps its place on the screen too
    ///   (`AT_EASE_PITCH`). Looking 89° down, it points more than 60° down,
    ///   and its muzzle stands in the view where it does looking level.
    pub(crate) fn ready_follows_view() -> Result<String, String> {
        let kinds = [
            ("rifle", RIFLE, 0.75),
            ("heavy repeater", HEAVY, 0.8),
            ("pistol", PISTOL, 0.0),
            ("pair", PAIR, 0.0),
            ("pistol in both hands", BOTH_HANDS_POSES, 0.0),
        ];
        let level_view = view_of([0.0, 30.0, 0.0]);
        let ready_hold = |pose: GunPose, length: f32, view: [f32; 3]| {
            let axes = view_of(view);
            let (muzzle, aim) = held_following(
                pose,
                (length, 1.0),
                [0.0; 3],
                (carry_axes(view, READY_PITCH), axes),
                1.0,
            );
            (muzzle, aim, axes)
        };
        let (mut off_aim, mut moved, mut turned) = (0.0_f32, 0.0_f32, 0.0_f32);
        for (_, poses, length) in kinds {
            let pose = poses.ready;
            let (level_muzzle, level_aim, _) = ready_hold(pose, length, [0.0, 30.0, 0.0]);
            let level_barrel = in_view((level_aim - level_muzzle).normalize(), level_view);
            let level_muzzle = in_view(level_muzzle, level_view);
            for step in -89..=89 {
                let view = [step as f32, 30.0, 0.0];
                let (muzzle, aim, axes) = ready_hold(pose, length, view);
                let [ahead, aside, down] = pose.aim;
                let at = in_view(aim, axes);
                off_aim = off_aim.max(at.distance(Vec3::new(ahead, aside, -down)));
                if step >= 0 {
                    moved = moved.max(in_view(muzzle, axes).distance(level_muzzle));
                    let barrel = in_view((aim - muzzle).normalize(), axes);
                    turned = turned.max(barrel.angle_between(level_barrel).to_degrees());
                }
            }
        }
        // A pistol at ease looking 89° down, and how far its muzzle stands
        // from where it stands in the view looking level.
        let at_ease_hold = |view: [f32; 3]| {
            held_following(
                PISTOL.relaxed,
                (0.0, 1.0),
                [0.0; 3],
                (carry_axes(view, AT_EASE_PITCH), view_of(view)),
                0.0,
            )
        };
        let at_ease = {
            let view = [89.0, 30.0, 0.0];
            let (muzzle, aim) = at_ease_hold(view);
            let level = in_view(at_ease_hold([0.0, 30.0, 0.0]).0, level_view);
            let moved = in_view(muzzle, view_of(view)).distance(level);
            ((-(aim - muzzle).normalize().z).asin().to_degrees(), moved)
        };
        check(
            off_aim < 1e-4 && moved < 1e-4 && turned < 0.05 && at_ease.1 < 1e-4 && at_ease.0 > 60.0,
            format!(
                "a ready gun's aim point stands {off_aim:.5} m off its place in the view; looking \
                 down its muzzle moves {moved:.5} m in the view and its barrel turns {turned:.3}°; \
                 a pistol at ease looking 89° down points {:.1}° down, its muzzle {:.5} m from \
                 its place in the view looking level",
                at_ease.0, at_ease.1
            ),
        )
    }

    /// A gun's up (`gun_up`), stood across its barrel as the rig stands it,
    /// for a ready gun and for one rolled 40° to the left, on every look
    /// from 89° up to 89° down in steps of a degree. It keeps its place in
    /// the view: from one step to the next it turns less than half a degree
    /// there.
    pub(crate) fn gun_up_steady() -> Result<String, String> {
        let ways = [
            ("ready", [1.0, 0.0, 0.0], 0.0),
            ("rolled", [1.0, 0.0, 0.0], 40.0),
        ];
        let stood = |barrel: Vec3, up: Vec3| (up - barrel * up.dot(barrel)).normalize_or_zero();
        let mut lines = Vec::new();
        let mut ok = true;
        for (name, [ahead, aside, down], roll) in ways {
            let (mut most, mut old_most) = (0.0_f32, 0.0_f32);
            let (mut was, mut old_was): (Option<Vec3>, Option<Vec3>) = (None, None);
            for step in -89..=89 {
                let axes @ [forward, right, up] = view_of([step as f32, 30.0, 0.0]);
                let barrel = (forward * ahead + right * aside - up * down).normalize();
                let now = in_view(stood(barrel, gun_up(barrel, up, roll)), axes);
                let old = in_view(stood(barrel, gun_up(barrel, Vec3::Z, roll)), axes);
                if let (Some(was), Some(old_was)) = (was, old_was) {
                    most = most.max(now.angle_between(was).to_degrees());
                    old_most = old_most.max(old.angle_between(old_was).to_degrees());
                }
                (was, old_was) = (Some(now), Some(old));
            }
            ok &= most < 0.5;
            lines.push(format!(
                "{name}: turns {most:.2}° a step at most (the world's up: {old_most:.1}°)"
            ));
        }
        check(ok, lines.join("; "))
    }

    /// Where a muzzle shows on the screen, as shares of the way across and
    /// down it, for a gun `length` long held in `pose`.
    fn on_screen(pose: GunPose, length: f32) -> [f32; 2] {
        let axes = [Vec3::X, -Vec3::Y, Vec3::Z];
        let (muzzle, _) = held(pose, (length, 1.0), [0.0; 3], axes);
        [
            0.5 + 0.5 * muzzle.dot(axes[1]) / muzzle.x / VIEW[1],
            0.5 - 0.5 * muzzle.z / muzzle.x / VIEW[0],
        ]
    }

    /// Every hold of every kind of gun shows its muzzle on the screen,
    /// between 20% and 62% of the way across and at most 85% of the way
    /// down. A gun held across the chest at ease points to the left. The
    /// ready rifle's muzzle stands where Battlefield 4 holds it. A hold at
    /// ease is lower than the ready one, and a pulled-in heavy repeater is
    /// nearer the middle than a ready one. A single pistol at ease is held
    /// at the low ready, in one hand or in both, and each pistol of a pair
    /// stays right of the middle.
    pub(crate) fn holds_in_view() -> Result<String, String> {
        let kinds = [
            (RIFLE, 0.75),
            (HEAVY, 0.8),
            (PISTOL, 0.0),
            (PAIR, 0.0),
            (BOTH_HANDS_POSES, 0.0),
        ];
        let mut shown = Vec::new();
        for (poses, length) in kinds {
            for pose in [
                poses.ready,
                poses.ready_run,
                poses.relaxed,
                poses.relaxed_run,
                poses.braced,
            ] {
                let [across, down] = on_screen(pose, length);
                if !(0.20..=0.62).contains(&across) || !(0.50..=0.85).contains(&down) {
                    return Err(format!(
                        "a muzzle shows {:.0}% across and {:.0}% down",
                        across * 100.0,
                        down * 100.0
                    ));
                }
                shown.push(down);
            }
        }
        let [across, down] = on_screen(RIFLE.ready, 0.75);
        let eased = on_screen(RIFLE.relaxed, 0.75)[1];
        let pistol = on_screen(PISTOL.relaxed, 0.0)[1];
        // A single pistol at ease is held at the low ready: well below the
        // ready pistol, pointing 12° to 20° to the left. Each of a pair stays
        // beside the other.
        let relaxed = PISTOL.relaxed;
        let left = (relaxed.anchor[1] - relaxed.aim[1])
            .atan2(relaxed.aim[0] - relaxed.anchor[0])
            .to_degrees();
        let low_ready = pistol > on_screen(PISTOL.ready, 0.0)[1] + 0.1
            && (12.0..20.0).contains(&left)
            && BOTH_HANDS_POSES.relaxed == PISTOL.relaxed
            && on_screen(PAIR.relaxed, 0.0)[0] > 0.55;
        // A pistol in both hands is held nearer the middle than one in the
        // right hand alone, by more than 2% of the screen's width. Both are
        // held near at the hip. The muzzle of one in the right hand stands at
        // most 0.58 m ahead and at least 55% of the way down the screen. That
        // pistol turns 3° to 5° to the left and tips 5° to 10° up, and its
        // barrel runs to a point on the view's line, ready and pulled in, so
        // it lines up with the crosshair. The muzzle of one in both hands
        // stands at most 0.60 m ahead and more than 0.05 m further ahead than
        // the low ready's.
        let [one, both] = [PISTOL, BOTH_HANDS_POSES].map(|poses| on_screen(poses.ready, 0.0)[0]);
        let tipped = |pose: GunPose| {
            (pose.anchor[2] - pose.aim[2])
                .atan2(pose.aim[0] - pose.anchor[0])
                .to_degrees()
        };
        let turned = |pose: GunPose| {
            (pose.anchor[1] - pose.aim[1])
                .atan2(pose.aim[0] - pose.anchor[0])
                .to_degrees()
        };
        let further = PISTOL.ready.anchor[0] <= 0.58
            && on_screen(PISTOL.ready, 0.0)[1] >= 0.55
            && (3.0..5.0).contains(&turned(PISTOL.ready))
            && (5.0..10.0).contains(&tipped(PISTOL.ready))
            && [PISTOL.ready, PISTOL.braced]
                .iter()
                .all(|pose| pose.aim[1] == 0.0 && pose.aim[2] == 0.0)
            && BOTH_HANDS_POSES.ready.anchor[0] <= 0.60
            && BOTH_HANDS_POSES.ready.anchor[0] > LOW_READY.anchor[0] + 0.05;
        check(
            (0.52..0.58).contains(&across)
                && (0.56..0.65).contains(&down)
                && eased > down + 0.05
                && on_screen(HEAVY.braced, 0.8)[0] < on_screen(HEAVY.ready, 0.8)[0]
                && both < one - 0.02
                && further
                && low_ready,
            format!(
                "the ready rifle's muzzle is {:.0}% across and {:.0}% down the screen; at ease \
                 {:.0}% down; a pistol at ease {:.0}% down, at the low ready {low_ready}; a ready \
                 pistol {:.0}% across in one hand and {:.0}% in both, held near {further}",
                across * 100.0,
                down * 100.0,
                eased * 100.0,
                pistol * 100.0,
                one * 100.0,
                both * 100.0
            ),
        )
    }

    /// Seen from outside, a rifle or a heavy repeater at ease or at a run
    /// keeps its grip at least 0.22 m ahead of the shoulders and its seat
    /// at least 0.10 m ahead of them, before the right shoulder, so that
    /// no part of it stands in the body. Its muzzle is lower than its seat
    /// and to the left. A pistol's muzzle stands at least 0.40 m ahead, to the
    /// right. A body turned a quarter left carries the gun the same way,
    /// turned with it.
    pub(crate) fn carried_before_chest() -> Result<String, String> {
        // How far along the barrel from the seat the right hand grips.
        const GRIP: f32 = 0.22;
        let ahead = |at: Vec3| at.x;
        let right = |at: Vec3| -at.y;
        let mut least = f32::MAX;
        for (poses, length) in [(OUTSIDE_RIFLE, 0.75), (OUTSIDE_HEAVY, 0.8)] {
            for pose in [poses.relaxed, poses.relaxed_run, poses.ready_run] {
                let (muzzle, aim) = carried_outside(pose, (length, 1.0), 0.0);
                let barrel = (aim - muzzle).normalize_or_zero();
                let seat = muzzle - barrel * length;
                let grip = seat + barrel * GRIP;
                least = least.min(ahead(grip));
                let ok = ahead(grip) >= 0.22
                    && ahead(seat) >= 0.10
                    && right(seat) > 0.1
                    && muzzle.z < seat.z
                    && right(muzzle) < 0.0;
                if !ok {
                    return Err(format!(
                        "a gun's seat {seat:.2}, grip {grip:.2} and muzzle {muzzle:.2}"
                    ));
                }
            }
        }
        for pose in [OUTSIDE_PISTOL.relaxed, OUTSIDE_PISTOL.relaxed_run] {
            let (muzzle, _) = carried_outside(pose, (0.0, 1.0), 0.0);
            if ahead(muzzle) < 0.40 || right(muzzle) < 0.1 || muzzle.z > -0.2 {
                return Err(format!("a pistol's muzzle {muzzle:.2}"));
            }
        }
        // The grip of a pistol in both hands and of a gun with a stock stands
        // before the belly, for a short and a long gun and however far down it
        // points.
        let both = Outside::Pistol(1.0);
        let looks = [0.0, 25.0, 55.0];
        for (stance, poses, length, long) in [
            (both, OUTSIDE_PISTOL_BOTH, 0.0, 0.18),
            (both, OUTSIDE_PISTOL_BOTH, 0.0, 0.36),
            (Outside::Rifle, OUTSIDE_RIFLE, 0.75, 0.75 - GRIP),
            (Outside::Heavy, OUTSIDE_HEAVY, 0.8, 0.8 - GRIP),
            (Outside::Heavy, OUTSIDE_HEAVY, 1.2, 1.2 - GRIP),
        ] {
            let Poses {
                ready,
                ready_run,
                relaxed,
                relaxed_run,
                ..
            } = poses;
            for pose in [ready, ready_run, relaxed, relaxed_run] {
                for pitch in looks {
                    let held = carried_outside_looking(pose, (length, 1.0), [pitch, 0.0]);
                    let least = stance.grip_ahead(0.0);
                    let out = before_belly(held, [-long, -0.076], 0.0, least, 1.0);
                    let (muzzle, aim) = held;
                    let barrel = (aim - muzzle).normalize_or_zero();
                    let top = (Vec3::Z - barrel * barrel.z).normalize_or_zero();
                    let grip = muzzle + out - barrel * long - top * 0.076;
                    if ahead(grip) < least.0 - 1e-4 {
                        return Err(format!("a gun's grip {grip:.2}, {pitch} degrees down"));
                    }
                }
            }
        }
        // Turned a quarter left, ahead is the game's +Y.
        let (level, _) = carried_outside(OUTSIDE_RIFLE.relaxed, (0.75, 1.0), 0.0);
        let (turned, _) = carried_outside(OUTSIDE_RIFLE.relaxed, (0.75, 1.0), 90.0);
        let same = (turned.y - level.x).abs() < 1e-4
            && (turned.x + level.y).abs() < 1e-4
            && (turned.z - level.z).abs() < 1e-4;
        check(
            same,
            format!(
                "the grip is at least {least:.2} m ahead of the shoulders; a rifle's muzzle at \
                 ease stands {level:.2}, and {turned:.2} on a body turned a quarter left"
            ),
        )
    }

    /// Scaling an outside pose for a shorter arm (`GunPose::scaled`) scales
    /// the anchor (the stock seat for a stocked gun, or the muzzle for a
    /// pistol) without changing the barrel's direction or shrinking its rigid
    /// length, so a rifle or heavy repeater's stock stays ahead of a female
    /// body's chest instead of sinking into it.
    pub(crate) fn reach_keeps_barrel_length() -> Result<String, String> {
        let reach = 0.87;
        for (poses, length, ahead_of_shoulders) in [
            (OUTSIDE_RIFLE, 0.75, true),
            (OUTSIDE_REPEATER, 0.80, true),
            (OUTSIDE_HEAVY, 0.90, false),
        ] {
            for pose in [poses.ready, poses.relaxed, poses.braced] {
                let (m0, a0) = carried_outside(pose, (length, 1.0), 0.0);
                let (m1, a1) = carried_outside(pose.scaled(reach), (length, 1.0), 0.0);
                let b0 = (a0 - m0).normalize_or_zero();
                let b1 = (a1 - m1).normalize_or_zero();
                let seat0 = m0 - b0 * length;
                let seat1 = m1 - b1 * length;
                if b0.dot(b1) < 0.9999 {
                    return Err(format!("barrel direction turned: {b0:.3} vs {b1:.3}"));
                }
                if (seat1 - seat0 * reach).length() > 1e-4 {
                    return Err(format!(
                        "seat did not scale with reach: {seat1:.3} vs {:.3}",
                        seat0 * reach
                    ));
                }
                if ((m1 - seat1).length() - length).abs() > 1e-4 {
                    return Err(format!(
                        "barrel length changed: {:.3} vs {length:.3}",
                        (m1 - seat1).length()
                    ));
                }
                if ahead_of_shoulders && seat1.x < 0.0 {
                    return Err(format!("scaled stock seat behind shoulders: {seat1:.3}"));
                }
            }
        }
        let (pm0, _) = carried_outside(OUTSIDE_PISTOL.ready, (0.0, 1.0), 0.0);
        let (pm1, _) = carried_outside(OUTSIDE_PISTOL.ready.scaled(reach), (0.0, 1.0), 0.0);
        check(
            (pm1 - pm0 * reach).length() <= 1e-4,
            format!("pistol muzzle {pm1:.3} vs {:.3}", pm0 * reach),
        )
    }

    /// The gun goes ready at once in a fight and eases after it. It takes
    /// the run pose at a full run, not at a jog and not while shooting. It
    /// reaches the eye a little after the sim's raise, never in one step.
    pub(crate) fn carry_follows() -> Result<String, String> {
        let doing = Doing {
            ready: false,
            shooting: false,
            raised: 0.0,
            to_eye: true,
            speed: 0.0,
            grounded: true,
            view: [0.0; 2],
        };
        let mut carry = Carry::default();
        let run = |carry: &mut Carry, doing: Doing, from: f64, ms: u32| {
            for step in 0..=ms / 8 {
                carry.step(doing, from + f64::from(step * 8));
            }
        };
        run(&mut carry, doing, 0.0, 1000);
        let relaxed = carry.ready;
        let fight = Doing {
            ready: true,
            ..doing
        };
        run(&mut carry, fight, 1000.0, 600);
        let ready = carry.ready;
        let jog = Doing {
            speed: 3.2,
            ..fight
        };
        run(&mut carry, jog, 1600.0, 1000);
        let jogging = carry.run;
        let sprint = Doing {
            speed: 5.4,
            ..fight
        };
        run(&mut carry, sprint, 2600.0, 1000);
        let running = carry.run;
        let shooting = Doing {
            shooting: true,
            ..sprint
        };
        run(&mut carry, shooting, 3600.0, 800);
        let shot = carry.run;
        // The raise: one sim step of it, then the whole of it.
        let aiming = Doing {
            raised: 1.0,
            speed: 0.0,
            ..fight
        };
        carry.step(aiming, 4408.0);
        let first = carry.sight;
        run(&mut carry, aiming, 4408.0, 300);
        let up = carry.sight;
        check(
            relaxed < 0.01
                && ready > 0.95
                && jogging < 0.01
                && running > 0.95
                && shot < 0.05
                && first < 0.25
                && up > 0.99,
            format!(
                "ready {relaxed:.2} then {ready:.2}; run pose at a jog {jogging:.2}, at a run \
                 {running:.2}, shooting {shot:.2}; raised {first:.2} after one step, {up:.2} \
                 after 0.3 s"
            ),
        )
    }

    /// The sway grows with the pace, a standing gun is still, and little
    /// of the sway is left at the sights.
    pub(crate) fn sway_by_pace() -> Result<String, String> {
        let widest = |speed: f32, raised: f32| {
            let doing = Doing {
                ready: true,
                shooting: raised > 0.0,
                raised,
                to_eye: true,
                speed,
                grounded: true,
                view: [0.0; 2],
            };
            let mut carry = Carry::default();
            let mut widest: f32 = 0.0;
            for step in 0..500 {
                carry.step(doing, f64::from(step * 8));
                if step > 250 {
                    widest = widest.max(carry.sway()[1].abs());
                }
            }
            widest * 1000.0
        };
        let (still, walk, jog, run, aimed) = (
            widest(0.0, 0.0),
            widest(1.6, 0.0),
            widest(3.2, 0.0),
            widest(5.4, 0.0),
            widest(1.6, 1.0),
        );
        check(
            still == 0.0 && walk > 1.5 && jog > walk * 1.2 && run > jog * 1.5 && aimed < walk * 0.3,
            format!(
                "the gun sways {still:.1} mm standing, {walk:.1} mm walking, {jog:.1} mm jogging, \
                 {run:.1} mm running and {aimed:.1} mm walking with the gun at the eye"
            ),
        )
    }

    /// A stun baton or a plasma torch held ready, looking level: the fist
    /// stands 73% of the way across the screen and 90% of the way down it.
    /// The baton leans 20° forward and 15° to the left. The hand points
    /// ahead, square to the baton (`baton_held`).
    pub(crate) fn baton_upright() -> Result<String, String> {
        let axes = carry_axes([0.0, 30.0, 0.0], CARRY_PITCH);
        let [forward, right, up] = axes;
        let (fist, way, stick) = baton_held(BATON[0], axes);
        let across = 0.5 + 0.5 * fist.dot(right) / fist.dot(forward) / VIEW[1];
        let down = 0.5 - 0.5 * fist.dot(up) / fist.dot(forward) / VIEW[0];
        let ahead = stick.dot(forward).atan2(stick.dot(up)).to_degrees();
        let left = (-stick.dot(right)).atan2(stick.dot(up)).to_degrees();
        let square = way.dot(stick).abs();
        check(
            (across - 0.73).abs() < 0.01
                && (down - 0.90).abs() < 0.01
                && (ahead - 20.0).abs() < 0.1
                && (left - 15.0).abs() < 0.1
                && square < 1e-4
                && way.dot(forward) > 0.9,
            format!(
                "the fist {:.0}% across and {:.0}% down; the baton leans {ahead:.1}° forward and \
                 {left:.1}° left; the hand points {:.2} ahead, {square:.5} along the baton",
                across * 100.0,
                down * 100.0,
                way.dot(forward)
            ),
        )
    }

    /// The other hand's palm is held 3.5 cm under a repeating blaster's
    /// underside, and against every other gun's (`weapons::support_drop`).
    pub(crate) fn repeater_palm_lower() -> Result<String, String> {
        use sim::combat::sheet::Blaster;
        let drops = [
            Some(Blaster::Repeater),
            Some(Blaster::Rifle),
            Some(Blaster::Bowcaster),
            None,
        ]
        .map(crate::weapons::support_drop);
        check(
            drops == [0.035, 0.0, 0.0, 0.0],
            format!("the palm drops {drops:?} m for a repeater, a rifle, a bowcaster and none"),
        )
    }

    /// A view turning left at 100 degrees a second, stepped at 125 steps a
    /// second for half a second, leaves a gun at the sights 0.6 degrees to
    /// the right, and a gun at the hip where it was. A view turning down at
    /// 100 degrees a second leaves the muzzle at the sights as far up. A
    /// flick of 1000 degrees a second leaves it `LAG_MOST_DEG` behind at
    /// most. Within 0.3 s of the turn's end the lag is gone.
    pub(crate) fn lags_turn() -> Result<String, String> {
        let behind = |raised: f32, rate: [f32; 2]| {
            let mut carry = Carry::default();
            let doing = |view: [f32; 2]| Doing {
                ready: true,
                shooting: false,
                raised,
                to_eye: true,
                speed: 0.0,
                grounded: true,
                view,
            };
            let mut view = [0.0_f32; 2];
            for step in 0..=62 {
                carry.step(doing(view), f64::from(step * 8));
                view = [view[0] + rate[0] * 0.008, view[1] + rate[1] * 0.008];
            }
            let turning = carry.turn();
            for step in 63..=100 {
                carry.step(doing(view), f64::from(step * 8));
            }
            (turning, carry.turn())
        };
        let (hip, _) = behind(0.0, [0.0, 100.0]);
        let (sights, after) = behind(1.0, [0.0, 100.0]);
        let (down, _) = behind(1.0, [100.0, 0.0]);
        let (flick, _) = behind(1.0, [0.0, 1000.0]);
        check(
            hip == [0.0; 2]
                && (sights[1] + 0.6).abs() < 0.03
                && (down[0] - 0.6).abs() < 0.03
                && (flick[1] + LAG_MOST_DEG).abs() < 0.03
                && after[1].abs() < 0.01,
            format!(
                "turning left the muzzle lags {:.2}° at the hip and {:.2}° at the sights; \
                 turning down it stays {:.2}° up; a flick leaves it {:.2}°; 0.3 s after the \
                 turn {:.3}°",
                hip[1], sights[1], down[0], flick[1], after[1]
            ),
        )
    }

    /// The cant is none at the hip and at the eye, and `CANT_DEG` a quarter
    /// of the way up. Raised as the sim raises it, over 200 ms, the gun's
    /// settle starts as it arrives, first lifts the rear, stays within -1
    /// to 1, and is gone 0.6 s after. A gun that is only lowered never
    /// settles.
    pub(crate) fn rolls_and_settles() -> Result<String, String> {
        let ends = [cant_deg(0.0), cant_deg(0.25), cant_deg(1.0)];
        let doing = |raised: f32| Doing {
            ready: true,
            shooting: false,
            raised,
            to_eye: true,
            speed: 0.0,
            grounded: true,
            view: [0.0; 2],
        };
        let mut carry = Carry::default();
        carry.step(doing(0.0), 0.0);
        let (mut first, mut most, mut started) = (None, 0.0_f32, None);
        for step in 1..=125 {
            let ms = f64::from(step * 8);
            let raised = crate::aim_pose::eased((ms / 200.0) as f32);
            carry.step(doing(raised), ms);
            let settle = carry.settle(ms);
            if settle != 0.0 {
                started.get_or_insert(ms);
                first.get_or_insert(settle);
                most = most.max(settle.abs());
            }
        }
        let gone = carry.settle(1600.0);
        let mut lowered = Carry::default();
        lowered.step(doing(1.0), 0.0);
        let never = (1..=60).all(|step| {
            let ms = f64::from(step * 8);
            lowered.step(doing(0.0), ms);
            lowered.settle(ms) == 0.0
        });
        check(
            ends[0] == 0.0
                && (ends[1] - CANT_DEG).abs() < 1e-3
                && ends[2].abs() < 1e-3
                && started.is_some_and(|ms| (150.0..400.0).contains(&ms))
                && first.is_some_and(|settle| settle > 0.0)
                && most <= 1.0
                && gone == 0.0
                && never,
            format!(
                "cant {ends:?}°; the settle starts at {started:?} ms, first {first:?}, at most \
                 {most:.2}, 0.6 s later {gone}; lowered alone it never settles {never}"
            ),
        )
    }

    /// A pistol's grip never stepped starts where the options have it. A
    /// switch from one hand to two is halfway after half of
    /// `GRIP_SWITCH_S` and done after all of it. Halfway, the pistol dips
    /// `GRIP_DIP_M` and rolls `GRIP_ROLL_DEG` at the hip, and both are gone
    /// once the switch is done. The mixed poses and elbow are one hand's at
    /// the start and both hands' at the end.
    pub(crate) fn grip_switches() -> Result<String, String> {
        let fresh = Grip::default().both(true);
        let mut grip = Grip::default();
        grip.step(false, 0.1);
        grip.step(true, GRIP_SWITCH_S / 2.0);
        let half = grip.both(true);
        let (dip, roll) = (grip.dip_m(0.0), grip.roll_deg(0.0));
        grip.step(true, GRIP_SWITCH_S / 2.0);
        let done = grip.both(true);
        let (dip_done, roll_done) = (grip.dip_m(0.0), grip.roll_deg(0.0));
        let near = |a: f32, b: f32| (a - b).abs() < 1e-4;
        let same = |a: GunPose, b: GunPose| {
            (0..3).all(|i| near(a.anchor[i], b.anchor[i]) && near(a.aim[i], b.aim[i]))
        };
        let ends = same(pistol_poses(0.0).ready, PISTOL.ready)
            && same(pistol_poses(1.0).ready, BOTH_HANDS_POSES.ready)
            && near(pistol_elbow_deg(0.0), PISTOL_ELBOW_DEG)
            && near(pistol_elbow_deg(1.0), BOTH_HANDS_ELBOW_DEG);
        check(
            fresh == 1.0
                && near(half, 0.5)
                && near(dip, GRIP_DIP_M)
                && near(roll, GRIP_ROLL_DEG)
                && done == 1.0
                && dip_done.abs() < 1e-4
                && roll_done.abs() < 1e-3
                && ends,
            format!(
                "unstepped {fresh}; halfway {half}, dipped {dip:.4} m and rolled {roll:.1}°; done \
                 {done}, dipped {dip_done:.5} m and rolled {roll_done:.4}°; mixed poses and elbow \
                 at the ends {ends}"
            ),
        )
    }

    /// A single pistol longer than 1.2 times KOTOR's blaster pistol is
    /// drawn before the eyes at 1.2 times the blaster pistol's length at the
    /// hip, and at 1.6 times its length at the sights. A pistol of a pair
    /// is drawn at the blaster pistol's length. The shrunk shape is that
    /// long. A shorter pistol keeps its size.
    pub(crate) fn large_pistol() -> Result<String, String> {
        use crate::weapons::{
            GunShape, KOTOR_PISTOL_LENGTH, SIGHTS_PISTOL_CAP, SINGLE_PISTOL_CAP, eye_scale,
        };
        let large = GunShape::probe_pistol(0.6);
        let small = GunShape::probe_pistol(0.15);
        let [single, pair] = [false, true].map(|pair| eye_scale(&large, pair, 0.0));
        let sighted = eye_scale(&large, false, 1.0);
        let shrunk = large.scaled(single);
        let paired = large.scaled(pair);
        let raised = large.scaled(sighted);
        let near = |a: f32, b: f32| (a - b).abs() < 1e-4;
        check(
            near(shrunk.length(), KOTOR_PISTOL_LENGTH * SINGLE_PISTOL_CAP)
                && near(raised.length(), KOTOR_PISTOL_LENGTH * SIGHTS_PISTOL_CAP)
                && near(paired.length(), KOTOR_PISTOL_LENGTH)
                && eye_scale(&large, true, 1.0) == pair
                && near(shrunk.muzzle.y, large.muzzle.y * single)
                && near(shrunk.top, large.top * single)
                && eye_scale(&small, false, 0.0) == 1.0
                && eye_scale(&small, false, 1.0) == 1.0
                && eye_scale(&small, true, 0.0) == 1.0,
            format!(
                "a pistol {:.2} m long is drawn {single:.2} times as large alone at the hip, {:.3} m \
                 long, {sighted:.2} times at the sights, {:.3} m long, and {pair:.2} times in a \
                 pair, {:.3} m long; one {:.2} m long {:.2} times",
                large.length(),
                shrunk.length(),
                raised.length(),
                paired.length(),
                small.length(),
                eye_scale(&small, false, 0.0)
            ),
        )
    }
}
