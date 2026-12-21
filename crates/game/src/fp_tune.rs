//! The first-person view's tuning. It says how far a blade held in a
//! stance, a block or a parry is brought into view. It says where the eye
//! stands while a blade is in hand, and how much wider the view is then. It
//! says how far over the top of a gun the eye looks along it while the
//! player aims the gun. It says where a readied grenade is held before the
//! eyes. It also says how closely the eye follows the drawn head, and how
//! near the eye the view starts.
//!
//! Each has a default. The environment variable `KJK_FIRST_PERSON` can
//! change any of them for a session, so they can be tuned on a machine
//! without a new build. On the Steam Deck it goes in the game's launch
//! options, before `%command%`:
//!
//! `KJK_FIRST_PERSON="window=0.30:0.72:0.60:0.60,back=0.05,up=0.03,wide=1.10,sights=0.01,grenade=0.40:0.20:0.16,follow=0.75:0.75,settle=0.04:0.08,near=0.08,stance=0.88:25,gun=0:0:0,sway=1,third=1,block=1,palm=0.01:0.005:0.02:0.55" %command%`
//!
//! - `window`: how far a blade is brought into view (`cast::into_view`).
//!   The first number is the least distance ahead of the eye that the hand
//!   holding the blade stands at (metres). The next three say how far from
//!   the crosshair the hand may stand: below it and above it as shares of
//!   the way to the bottom and the top of the screen, and to either side as
//!   a share of the way to the screen's side. A blade that the stance, the
//!   block or the parry holds within these bounds is not moved.
//! - `back` and `up`: how far the eye stands back along the view, and how
//!   far up, while a blade is in hand (metres, `first_person`).
//! - `wide`: how much wider the view is while a blade is in hand (a factor
//!   of the field of view).
//! - `sights`: how far over the highest point of a gun the eye looks along
//!   the gun while the player aims it (metres, `cast::sights_held`).
//! - `grenade`: where a readied grenade is held before the eyes, in metres
//!   ahead of the eye along the view, to its right, and down
//!   (`cast::grenade_aim`).
//! - `follow`: how much of the drawn head's sway the eye follows, across
//!   and then up and down, as shares from 0 to 1 (`first_person`). At 1
//!   the eye stays in the drawn head. At 0 it stays at the eye height over
//!   the character's origin, as Jedi Academy's own first-person eye does.
//! - `settle`: how long the eye takes to catch up with the drawn head,
//!   across and then up and down (seconds, the time constant). A longer
//!   time smooths the animations' jolts but makes the view feel floaty.
//! - `near`: how near the eye the view starts (metres). A part of the own
//!   body nearer than this, such as an arm swinging past the eye, is not
//!   drawn.
//! - `stance`: how a one-bladed weapon is held in the fast and the medium
//!   style's stances (`cast::into_view`, `cast::upright`). The first number
//!   is where the hand stands, as a share of the way from the crosshair to
//!   the bottom of the screen. The second is how far the blade may lean
//!   forward or back from straight up (degrees).
//! - `gun`: how far every gun's hold at the hip is moved from its default
//!   place, in metres ahead of the eye, to the right, and down
//!   (`fp_hands::Carry::pose`). `gun=0:0:-0.03` holds every gun 3 cm
//!   higher. The place of a gun raised to the eye does not change.
//! - `sway`: how much a gun moves with the steps, as a factor of the
//!   default sway (`fp_hands::Carry::sway`). 0 holds the gun still.
//! - `third`: how much of the gun's carry shows on a body seen from outside,
//!   from 0 to 1 (`cast::gun_aim`). At 0 a gun out of a fight keeps the
//!   body's own ready pose in third person.
//! - `block`: the one pose a held block shows through its holder's own eyes
//!   (`fp_block`). 1 is the pose of a holder that stands still. 2, 3, 4 and
//!   5 are JA's parries toward the top left, the top right, the bottom left
//!   and the bottom right. 0 turns the single pose off, and the held block
//!   then follows the way its holder moves.
//! - `palm`: how a readied grenade lies in the hand (`cast::GrenadeSeen`,
//!   `cast::GrenadeHeld::grip`), in four numbers. The first is how far the
//!   grenade's middle lies out of the palm from the point of the hand that
//!   holds a weapon's grip (metres). The second is how far it lies from that
//!   point along the hand (metres): toward the fingertips when it is
//!   positive, and toward the wrist when it is negative. The third is how
//!   far it lies from that point across the hand (metres): toward the thumb
//!   when it is positive, and toward the little finger when it is negative.
//!   The fourth is how far the fingers curl round it while the hand waits,
//!   from 0 for an open hand to 1 for a fist. With two numbers, they are the
//!   first and the fourth. With three, they are the first, the second and
//!   the fourth.
//!
//! The variable is read once, when the game starts. A name the game does
//! not know, or a value that does not read as numbers, is left out, and
//! that setting keeps its default.

use std::sync::LazyLock;

/// The first-person tuning (see the module documentation).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Tune {
    pub window: [f32; 4],
    pub back: f32,
    pub up: f32,
    pub wide: f32,
    pub sights: f32,
    pub grenade: [f32; 3],
    pub follow: [f32; 2],
    pub settle: [f32; 2],
    pub near: f32,
    pub stance: [f32; 2],
    pub gun: [f32; 3],
    pub sway: f32,
    pub third: f32,
    pub block: u8,
    pub palm: [f32; 4],
}

/// The defaults. A blade at rest is held where the stance, the block or the
/// parry holds it. It is moved only as far as it takes for the hand to
/// stand at least 0.30 m ahead of the eye and to show just above the bottom
/// of the screen. The hand stands at most 72% of the way from the crosshair
/// to the bottom of the screen, 60% of the way to the top, and 60% of the
/// way to either side.
///
/// With a blade in hand the eye stands 0.05 m back, inside the drawn head.
/// An eye further back would stand in the body as the body leans into a
/// run, a swing or a jump. The eye follows 75% of the drawn head's sway
/// each way, and catches up with it over 0.04 s across and 0.08 s up and
/// down. The view starts 0.08 m from the eye. In the fast and the medium
/// style's stances a one-bladed hilt's hand stands 88% of the way down from
/// the crosshair, and its blade leans at most 25° from straight up.
pub const DEFAULT: Tune = Tune {
    window: [0.30, 0.72, 0.60, 0.60],
    back: 0.05,
    up: 0.03,
    wide: 1.10,
    sights: 0.01,
    grenade: [0.40, 0.20, 0.16],
    follow: [0.75, 0.75],
    settle: [0.04, 0.08],
    near: 0.08,
    stance: [0.88, 25.0],
    gun: [0.0, 0.0, 0.0],
    sway: 1.0,
    third: 1.0,
    block: 1,
    palm: [0.01, 0.005, 0.02, 0.55],
};

/// The tuning this session plays with. It is the defaults, changed by
/// `KJK_FIRST_PERSON` where the variable says so.
pub fn get() -> &'static Tune {
    static TUNE: LazyLock<Tune> =
        LazyLock::new(|| std::env::var("KJK_FIRST_PERSON").map_or(DEFAULT, |text| read(&text)));
    &TUNE
}

/// The defaults, changed by `text`. The text is a list of `name=value`
/// settings separated by commas. Each value is one, two, three or four
/// numbers joined by colons.
pub fn read(text: &str) -> Tune {
    let mut tune = DEFAULT;
    for part in text.split(',') {
        let Some((name, value)) = part.split_once('=') else {
            continue;
        };
        let numbers: Option<Vec<f32>> = (value.split(':'))
            .map(|number| number.trim().parse::<f32>().ok().filter(|n| n.is_finite()))
            .collect();
        match (name.trim(), numbers.as_deref()) {
            ("window", Some(&[near, below, above, aside])) => {
                tune.window = [
                    near.clamp(0.1, 1.0),
                    below.clamp(0.0, 1.0),
                    above.clamp(0.0, 1.0),
                    aside.clamp(0.0, 1.0),
                ];
            }
            ("back", Some(&[a])) => tune.back = a.clamp(-0.2, 0.6),
            ("up", Some(&[a])) => tune.up = a.clamp(-0.3, 0.3),
            ("wide", Some(&[a])) => tune.wide = a.clamp(0.5, 2.0),
            ("sights", Some(&[a])) => tune.sights = a.clamp(-0.1, 0.2),
            ("grenade", Some(&[a, b, c])) => {
                tune.grenade = [a.clamp(0.1, 1.0), b.clamp(-0.5, 0.5), c.clamp(-0.5, 0.5)];
            }
            ("follow", Some(&[a, b])) => tune.follow = [a.clamp(0.0, 1.0), b.clamp(0.0, 1.0)],
            ("settle", Some(&[a, b])) => tune.settle = [a.clamp(0.0, 1.0), b.clamp(0.0, 1.0)],
            ("near", Some(&[a])) => tune.near = a.clamp(0.02, 0.2),
            ("stance", Some(&[a, b])) => tune.stance = [a.clamp(0.0, 1.0), b.clamp(0.0, 90.0)],
            ("gun", Some(&[a, b, c])) => {
                tune.gun = [a.clamp(-0.3, 0.3), b.clamp(-0.3, 0.3), c.clamp(-0.3, 0.3)];
            }
            ("sway", Some(&[a])) => tune.sway = a.clamp(0.0, 4.0),
            ("third", Some(&[a])) => tune.third = a.clamp(0.0, 1.0),
            ("block", Some(&[a])) => tune.block = a.clamp(0.0, 5.0).round() as u8,
            ("palm", Some(&[a, b])) => {
                tune.palm = [
                    a.clamp(-0.1, 0.15),
                    tune.palm[1],
                    tune.palm[2],
                    b.clamp(0.0, 1.0),
                ];
            }
            ("palm", Some(&[a, b, c])) => {
                tune.palm = [
                    a.clamp(-0.1, 0.15),
                    b.clamp(-0.12, 0.12),
                    tune.palm[2],
                    c.clamp(0.0, 1.0),
                ];
            }
            ("palm", Some(&[a, b, c, d])) => {
                tune.palm = [
                    a.clamp(-0.1, 0.15),
                    b.clamp(-0.12, 0.12),
                    c.clamp(-0.12, 0.12),
                    d.clamp(0.0, 1.0),
                ];
            }
            _ => {}
        }
    }
    tune
}

/// The tuning's probes (`kjk sim probes --only "first person tuning"`).
/// They check that the variable's text is read as the module says. They
/// also check what the tuning drives: how far a blade is moved into view
/// (`cast::into_view`), and that a saber lock's blades are not
/// (`cast::blade_view`), how a held block follows the body's movement
/// (`fp_block::swayed`), that the camera takes the eye
/// the gun was held before (`first_person::FirstPerson::plan`), and which
/// special shots raise a player's gun (`aim_pose::lift`).
#[cfg(feature = "probes")]
pub fn probes() -> sim::probe::Checks {
    use sim::probe::check;
    let read_all = read(
        "window=0.5:0.8:0.5:0.7, back=0.3,up=0.05,wide=1.2,sights=0.04,grenade=0.5:0.1:0.2,follow=0.5:0.6,settle=0.1:0.2,near=0.1,stance=0.8:30,gun=0.02:-0.01:-0.03,sway=0.5,third=0,block=3,palm=0.02:-0.05:0.03:0.6",
    );
    let wanted = Tune {
        window: [0.5, 0.8, 0.5, 0.7],
        back: 0.3,
        up: 0.05,
        wide: 1.2,
        sights: 0.04,
        grenade: [0.5, 0.1, 0.2],
        follow: [0.5, 0.6],
        settle: [0.1, 0.2],
        near: 0.1,
        stance: [0.8, 30.0],
        gun: [0.02, -0.01, -0.03],
        sway: 0.5,
        third: 0.0,
        block: 3,
        palm: [0.02, -0.05, 0.03, 0.6],
    };
    let kept = read("window=1:2,back=x,unknown=3,wide=9");
    let kept_wanted = Tune {
        wide: 2.0,
        ..DEFAULT
    };
    // The palm's older forms of two and of three numbers leave the other
    // numbers at their defaults.
    let two = read("palm=0.03:0.7");
    let two_wanted = Tune {
        palm: [0.03, DEFAULT.palm[1], DEFAULT.palm[2], 0.7],
        ..DEFAULT
    };
    let three = read("palm=0.03:-0.02:0.7");
    let three_wanted = Tune {
        palm: [0.03, -0.02, DEFAULT.palm[2], 0.7],
        ..DEFAULT
    };
    vec![
        (
            "every setting read",
            check(read_all == wanted, format!("{read_all:?}")),
        ),
        (
            "bad settings keep their defaults",
            check(kept == kept_wanted, format!("{kept:?}")),
        ),
        (
            "a palm of three numbers keeps its place across the hand",
            check(three == three_wanted, format!("{three:?}")),
        ),
        (
            "a palm of two numbers keeps its place along the hand",
            check(two == two_wanted, format!("{two:?}")),
        ),
        (
            "an empty variable is the defaults",
            check(read("") == DEFAULT, format!("{:?}", read(""))),
        ),
        ("a blade is moved into view", into_view_moves()),
        (
            "a saber lock keeps the blades where they meet",
            crate::cast::lock_keeps_blades(),
        ),
        ("a stance's blade is held low and upright", stance_holds()),
        ("a held block sways with the body", crate::fp_block::sways()),
        (
            "the camera takes the eye the gun was held before",
            crate::first_person::eye_keeps_gun_place(),
        ),
        (
            "a blade steadies the eye and a gun leans it back",
            crate::first_person::eye_steadies_and_leans(),
        ),
        (
            "window clamp and gait hand handle edge cases",
            rig_edge_cases(),
        ),
        (
            "the eye goes down with a body drawn lower on a slope",
            crate::first_person::eye_follows_drop(),
        ),
        (
            "a blade blends from one gait's place to the next",
            crate::cast::blade_blends_between_gaits(),
        ),
        (
            "a swing's return is told from other sequences",
            crate::cast::returns_are_told(),
        ),
        (
            "a pistol at the sights is held out at arm's length",
            crate::cast::pistol_sights_out(),
        ),
        ("a special shot raises the gun", special_raises()),
    ]
}

/// `cast::into_view` with the eye at the origin looking along x (right
/// along −y, up along z), a blade rising straight up with its hand 0.1 m
/// back down it, and a view whose half height is as wide as it is far
/// (tangent 1) and whose half width is 1.6 times that. A hand within the
/// window does not move. A hand low at the waist rises to the window's
/// bottom edge. A hand behind the eye comes forward to the least distance.
#[cfg(feature = "probes")]
fn into_view_moves() -> Result<String, String> {
    use bevy::math::Vec3;
    let axes = [Vec3::X, Vec3::NEG_Y, Vec3::Z];
    let [near, below, ..] = DEFAULT.window;
    let view = [1.0, 1.6];
    let moved =
        |hilt: Vec3| crate::cast::into_view(Vec3::ZERO, axes, (hilt, Vec3::Z, 0.1), view, None);
    let shown = moved(Vec3::new(0.6, -0.1, -0.1));
    let low = Vec3::new(0.4, -0.2, -0.5);
    let low_hand = low + moved(low) - Vec3::Z * 0.1;
    let low_share = -low_hand.z / low_hand.x;
    let behind = Vec3::new(-0.1, -0.2, -0.1);
    let behind_hand = behind + moved(behind) - Vec3::Z * 0.1;
    let detail = format!(
        "shown moved {shown:?}; the low hand {low_share:.3} of the way down; the hand behind {:.3} m ahead",
        behind_hand.x
    );
    let ok = shown.length() < 1e-5
        && (low_share - below).abs() < 1e-3
        && (behind_hand.x - near).abs() < 1e-4;
    sim::probe::check(ok, detail)
}

/// A stance's hold, with the same eye and view as `into_view_moves`. A hand
/// given the stance's line stands that share of the way down, whether the
/// stance held it higher or lower. A blade pointing straight ahead is
/// stood up to lean the tuning's most forward, one pointing ahead and down
/// leans that much forward too, and one already upright enough is kept.
#[cfg(feature = "probes")]
fn stance_holds() -> Result<String, String> {
    use bevy::math::Vec3;
    let axes = [Vec3::X, Vec3::NEG_Y, Vec3::Z];
    let view = [1.0, 1.6];
    let [line, lean] = DEFAULT.stance;
    let share = |hilt: Vec3| {
        let hand = hilt
            + crate::cast::into_view(Vec3::ZERO, axes, (hilt, Vec3::Z, 0.1), view, Some(line))
            - Vec3::Z * 0.1;
        -hand.z / hand.x
    };
    let (high, low) = (
        share(Vec3::new(0.5, -0.1, 0.0)),
        share(Vec3::new(0.4, -0.2, -0.6)),
    );
    let most = lean.to_radians();
    let lean_of = |rise: Vec3| {
        let stood = crate::cast::upright(rise, axes, most);
        stood.dot(Vec3::X).atan2(stood.dot(Vec3::Z)).to_degrees()
    };
    let ahead = lean_of(Vec3::X);
    let down = lean_of(Vec3::new(1.0, 0.0, -1.0).normalize());
    let kept = crate::cast::upright(Vec3::new(0.1, -0.2, 1.0).normalize(), axes, most);
    let kept_same = (kept - Vec3::new(0.1, -0.2, 1.0).normalize()).length() < 1e-5;
    sim::probe::check(
        (high - line).abs() < 1e-3
            && (low - line).abs() < 1e-3
            && (ahead - lean).abs() < 1e-2
            && (down - lean).abs() < 1e-2
            && kept_same,
        format!(
            "hands {high:.3} and {low:.3} of the way down; ahead leans {ahead:.1}°, ahead and down {down:.1}°; upright kept {kept_same}"
        ),
    )
}

/// Which special shots raise a gun (`aim_pose::lift`). For a player's own
/// body, a Power Blast's charge, a Sniper Shot's steadying and a steady
/// Sniper Shot that waits for the gun raise the gun. A Rapid Shot's burst
/// leaves it down, and so does nothing under way. For another body, a Power
/// Blast's charge raises the gun too.
#[cfg(feature = "probes")]
fn special_raises() -> Result<String, String> {
    use crate::aim_pose::{Lift, lift};
    use sim::combat::specials::Shooting;
    let burst = Shooting {
        burst: 2,
        ..Default::default()
    };
    let charge = Shooting {
        charging_from: Some(0),
        ..Default::default()
    };
    let steady = Shooting {
        charging_from: Some(0),
        steadying: true,
        ..Default::default()
    };
    let waiting = Shooting {
        sniper_queued: true,
        ..Default::default()
    };
    let idle = Shooting::default();
    let own =
        [&burst, &charge, &steady, &waiting, &idle].map(|shooting| lift(true, shooting, None, 0.0));
    let other = lift(false, &charge, None, 0.0);
    sim::probe::check(
        own == [
            Lift::Down,
            Lift::Timed,
            Lift::Timed,
            Lift::Timed,
            Lift::Down,
        ] && other == Lift::Timed,
        format!(
            "a player's burst, charge, steadying, steady shot waiting, nothing: {own:?}; another's charge: {other:?}"
        ),
    )
}

/// `asset_ja::rig::Window::within` never panics on negative/inverted/NaN bounds,
/// and `GaitHand::shown` resets on non-blending rewinds and slerps 180° flips
/// without passing through zero.
#[cfg(feature = "probes")]
fn rig_edge_cases() -> Result<String, String> {
    use asset_ja::rig::{GaitHand, GaitView, Window};
    use bevy::math::Vec3;
    let bad = Window {
        eye: Vec3::ZERO,
        axes: [Vec3::Y, Vec3::X, Vec3::Z],
        view: [-1.0, -1.0],
        near: -0.5,
        bounds: [-1.0, -2.0, -1.0],
    };
    let p = Vec3::new(0.2, 0.3, -0.1);
    let clamped = bad.within(p);
    let nan_out = Window {
        near: f32::NAN,
        ..bad
    }
    .within(p);
    let mut gait = GaitHand::default();
    let view = |ms: f64, changed: Option<f64>| GaitView {
        eyes: Vec3::ZERO,
        axes: [Vec3::Y, Vec3::X, Vec3::Z],
        ms,
        changed,
        blend_ms: 200.0,
        steady: true,
    };
    let _ = gait.shown((Vec3::X, Vec3::Z), &view(1000.0, None));
    // 180° opposite direction blend midpoint must remain unit length (no zero singularity).
    let _ = gait.shown((Vec3::X, Vec3::NEG_Z), &view(1010.0, Some(1010.0)));
    let (_, mid_dir) = gait.shown((Vec3::X, Vec3::NEG_Z), &view(1110.0, Some(1010.0)));
    // Non-blending rewind resets answered/shown cleanly.
    let _ = gait.shown((Vec3::X, Vec3::Z), &view(2000.0, Some(1010.0)));
    let (rewound_pos, _) = gait.shown((Vec3::Y, Vec3::Z), &view(100.0, None));
    let ok = clamped.is_finite()
        && nan_out == p
        && (mid_dir.length() - 1.0).abs() < 1e-4
        && rewound_pos == Vec3::Y;
    sim::probe::check(
        ok,
        format!(
            "clamped {clamped:?}, nan {nan_out:?}, mid_dir_len {:.4}, rewound {rewound_pos:?}",
            mid_dir.length()
        ),
    )
}
