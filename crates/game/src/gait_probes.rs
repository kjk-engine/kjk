//! Probes of how the Classic mode blends a character's looping clips and its
//! combat exchange clips (PARITY-FIXES.md R9, R11 and R17). They need no
//! game install. Each clip is a synthetic one bound to a body of one node.
//!
//! - A ready stance fades into a run over the run's transition time, and the
//!   run starts at the point of its cycle where the stance was.
//! - An injured run takes over from the plain run over its transition time.
//! - An exchange clip fades in over its transition time, and fades out over
//!   half its transition time when it or its exchange ends.
//! - A body first seen while `anim` holds the clock shows its clip in full
//!   from its first frame.
//! - A character that is knocked down shows the clips of its own kind of body.

use crate::cast::one_shot_weight;
use crate::gait::{self, Gait, Motion, Wanted};
use crate::odyssey_anim::Fall;
use crate::probe_kit::{Checks, check};
use crate::scene::Animator;
use crate::transition_probes::synthetic_bound;

/// The milliseconds of one frame at 62.5 frames a second.
const FRAME_MS: f64 = 16.0;
/// The transition time of every synthetic clip (seconds), K1's default.
const TRANSITION_S: f32 = 0.25;
/// How fast the body runs (metres a second).
const RUN_MPS: f32 = 4.0;

pub fn probes() -> Checks {
    vec![
        (
            "ready stance fades into the weapon run over its transition time",
            stance_into_run(),
        ),
        (
            "injured run takes over from the run over its transition time",
            run_into_injured_run(),
        ),
        (
            "exchange clip fades in and fades out over half its transition",
            exchange_fades(),
        ),
        (
            "a body first seen under a held clock shows its clip in full",
            first_seen_held(),
        ),
    ]
}

/// A body is first seen while `anim` holds the clock at 20 s, so every
/// frame comes at the same time. Its stand shows in full from the first
/// frame, not JA's pose with its arms out.
fn first_seen_held() -> Result<String, String> {
    let mut body = plain_gait();
    let mut heard = Vec::new();
    let still = Motion {
        speed: 0.0,
        travel: 0.0,
        legs: 0.0,
    };
    let weights: Vec<f32> = (0..5)
        .map(|_| {
            body.follow_with(
                Some(Wanted::own(gait::PAUSE)),
                still,
                false,
                20_000.0,
                &mut heard,
            );
            weight_of(&body, "pause1")
        })
        .collect();
    check(
        weights.iter().all(|weight| *weight == 1.0),
        format!("pause1 weights {weights:?}"),
    )
}

/// Which clips lie over a body that is knocked down in the Classic mode and
/// is up again after 3 s: while a push moves it, while it drops, while it gets
/// up, and while it lies and has not begun to get up. A person and a creature
/// each show their own clips. A body that lacks one of them shows none.
pub fn fall_probes() -> Checks {
    use sim::combat::saber::{Getup, Hand, SaberState};
    let shown = |names: &[&str], getup, ms| {
        let clips: Vec<_> = (names.iter())
            .map(|name| (0, *name, 1.0, TRANSITION_S, &[][..]))
            .collect();
        let bound = synthetic_bound(&clips);
        let saber = SaberState {
            hand: Hand::Knockdown,
            hand_until: 3000,
            getup,
            ..SaberState::default()
        };
        let layers = Fall::of(&saber, ms)?.layers(&bound)?;
        let names = layers.iter().map(|(clip, _, _)| clip.name().to_string());
        Some(names.collect::<Vec<_>>())
    };
    let person = ["pause1", "g1x1", "g1y1", "g1z1"];
    let creature = ["cpause1", "ckdbcklp", "ckdbck", "cgustandb"];
    let whole = |name, body: [&str; 4]| {
        let [_, moved, drop, rise] = body;
        let got = [
            shown(&body, Getup::Plain, 500.0),
            shown(&body, Getup::Plain, 1500.0),
            shown(&body, Getup::Plain, 2500.0),
            shown(&body, Getup::Down, 500.0),
        ];
        let want = [vec![moved], vec![moved, drop], vec![rise], vec![drop]];
        let right =
            (got.iter().zip(&want)).all(|(got, want)| got.as_ref().is_some_and(|got| got == want));
        (name, check(right, format!("{got:?}, wanted {want:?}")))
    };
    let lacking = shown(&creature[..3], Getup::Plain, 1500.0);
    vec![
        whole("a person falls with a person's clips", person),
        whole("a creature falls with a creature's clips", creature),
        (
            "a body that lacks one of the clips shows none of them",
            check(lacking.is_none(), format!("{lacking:?}")),
        ),
    ]
}

/// One synthetic clip `length` seconds long that takes `TRANSITION_S` to
/// come in.
fn clip(name: &str, length: f32) -> Animator {
    clip_with(name, length, TRANSITION_S)
}

/// One synthetic clip `length` seconds long that takes `transition`
/// seconds to come in.
fn clip_with(name: &str, length: f32, transition: f32) -> Animator {
    let bound = synthetic_bound(&[(0, name, length, transition, &[])]);
    bound.into_iter().next().expect("one clip").1
}

/// A gait whose own clips are `pause1`, `walk` and `run`.
fn plain_gait() -> Gait {
    Gait::new(
        [
            Some(clip("pause1", 2.0)),
            Some(clip("walk", 1.2)),
            Some(clip("run", 0.8)),
        ],
        [1.5, 4.0],
    )
}

/// The weight the gait shows clip `name` with, 0 when it does not show it.
fn weight_of(gait: &Gait, name: &str) -> f32 {
    gait.weights()
        .find(|(shown, _)| *shown == name)
        .map_or(0.0, |(_, weight)| weight)
}

/// How far into clip `name` the gait is (seconds), if it shows it.
fn at_of(gait: &Gait, name: &str) -> Option<f32> {
    gait.shown()
        .into_iter()
        .find(|(clip, _, _)| clip.name() == name)
        .map(|(_, at, _)| at)
}

/// Follows `wanted` for frames `from..to` at `speed` metres a second.
fn follow(gait: &mut Gait, wanted: Wanted<'_>, speed: f32, frames: std::ops::Range<u32>) {
    let mut heard = Vec::new();
    for frame in frames {
        let motion = Motion {
            speed,
            travel: 0.0,
            legs: 0.0,
        };
        let ms = f64::from(frame) * FRAME_MS;
        gait.follow_with(Some(wanted), motion, false, ms, &mut heard);
    }
}

/// A character stands in the single-saber ready stance `g2r1`, then runs
/// with `runss`. One frame after the run starts, the stance still shows at
/// more than 90%. 0.25 s after, only the run shows. The run starts at the
/// same share of its cycle as the stance had reached.
fn stance_into_run() -> Result<String, String> {
    let (stance, run) = (clip("g2r1", 2.0), clip("runss", 0.8));
    let mut body = plain_gait();
    let standing = Wanted {
        role: gait::PAUSE,
        clip: Some(&stance),
    };
    let running = Wanted {
        role: gait::RUN,
        clip: Some(&run),
    };
    follow(&mut body, standing, 0.0, 0..40);
    let stance_at = at_of(&body, "g2r1").unwrap_or(f32::NAN);
    follow(&mut body, running, RUN_MPS, 40..41);
    let first_frame = (weight_of(&body, "g2r1"), weight_of(&body, "runss"));
    let run_at = at_of(&body, "runss").unwrap_or(f32::NAN);
    // The run's first frame advances it by the distance covered in 16 ms.
    let covered = gait::by_stride(RUN_MPS, 0.016, 4.0, 0.8);
    let in_phase = (run_at - (stance_at / 2.0 * 0.8 + covered)).abs() < 1e-3;
    follow(&mut body, running, RUN_MPS, 41..56);
    let after = (weight_of(&body, "g2r1"), weight_of(&body, "runss"));
    check(
        first_frame.0 > 0.9 && first_frame.1 < 0.1 && in_phase && after == (0.0, 1.0),
        format!(
            "after one frame g2r1 {:.3} runss {:.3}; after 0.256 s g2r1 {:.3} runss {:.3}; \
             g2r1 at {stance_at:.3} s, runss at {run_at:.3} s",
            first_frame.0, first_frame.1, after.0, after.1
        ),
    )
}

/// Finding 17 of the real-time regression review. A gait change keeps one
/// fade speed from its start to its end.
///
/// A body stands with `pause1`, which has faded in from JA's pose to a
/// weight of 0.512. It then walks with a clip whose transition time is 0.5
/// seconds. The stand fades out and is dropped after 0.256 seconds, while
/// the walk shows at a weight of 0.512. The walk keeps fading in by 0.032 a
/// frame, the speed of its own transition time, until it shows in full.
pub fn fade_speed_probes() -> Checks {
    let slow_walk = clip_with("walkslow", 1.2, 0.5);
    let mut body = plain_gait();
    let still = Motion {
        speed: 0.0,
        travel: 0.0,
        legs: 0.0,
    };
    body.follow_with(None, still, false, 0.0, &mut Vec::new());
    follow(&mut body, Wanted::own(gait::PAUSE), 0.0, 1..9);
    let stand = weight_of(&body, "pause1");
    let walking = Wanted {
        role: gait::WALK,
        clip: Some(&slow_walk),
    };
    let weights: Vec<f32> = (9..33)
        .map(|frame| {
            follow(&mut body, walking, 1.0, frame..frame + 1);
            weight_of(&body, "walkslow")
        })
        .collect();
    let steps: Vec<f32> = weights.windows(2).map(|pair| pair[1] - pair[0]).collect();
    let even = steps.iter().all(|step| (step - 0.032).abs() < 1e-3);
    let dropped = weight_of(&body, "pause1") == 0.0;
    vec![(
        "a gait change keeps one fade speed after the old clip is dropped",
        check(
            (0.5..0.52).contains(&stand) && dropped && even,
            format!(
                "pause1 {stand:.3} before the walk, dropped {dropped}; walk weights {weights:.3?}"
            ),
        ),
    )]
}

/// Which bodies walk on KOTOR's own clips with a weapon in hand and no blade
/// lit (`weapons::unlit_hilt`). A living body that holds a lightsaber hilt
/// unlit does, whether it is one hilt or a double-bladed one. A body does
/// not when its blade is lit, when it holds a sword or a vibroblade, when it
/// holds a blaster in its other hand as well, when it holds only a blaster,
/// or when it is dead.
pub fn unlit_hilt_probes() -> Checks {
    use sim::combat::fighter::Life;
    use sim::combat::saber::Blade;
    use sim::combat::{Fighter, Sheet};
    let blade = |saber: bool, double: bool| {
        Some(Blade {
            saber,
            double,
            short: false,
            proficient: true,
        })
    };
    let mut unlit = Fighter::of(&Sheet::dev_jedi());
    unlit.saber.on = false;
    let mut lit = unlit;
    lit.saber.on = true;
    let mut dead = unlit;
    dead.life = Life::Dead;
    let cases = [
        ("an unlit hilt", unlit, blade(true, false), false, true),
        (
            "an unlit double-bladed hilt",
            unlit,
            blade(true, true),
            false,
            true,
        ),
        ("a lit blade", lit, blade(true, false), false, false),
        ("a vibroblade", unlit, blade(false, false), false, false),
        (
            "a hilt with a blaster",
            unlit,
            blade(true, false),
            true,
            false,
        ),
        ("a blaster alone", unlit, None, false, false),
        ("a dead body's hilt", dead, blade(true, false), false, false),
    ];
    let wrong: Vec<&str> = cases
        .iter()
        .filter(|(_, fighter, blade, hybrid, wanted)| {
            crate::weapons::unlit_hilt(fighter, *blade, *hybrid) != *wanted
        })
        .map(|(name, ..)| *name)
        .collect();
    vec![(
        "an unlit lightsaber hilt in hand walks on KOTOR's clips",
        check(wrong.is_empty(), format!("wrong: {wrong:?}")),
    )]
}

/// Walk-to-combat-stance stop (`walkss` -> `g2r1`): uses smoothstep easing
/// over the full combat-stance stop blend (`>= 0.28 s`) instead of snapping in
/// one frame.
pub fn combat_stop_probes() -> Checks {
    let (stance, walk) = (clip("g2r1", 1.467), clip("walkss", 1.067));
    let mut body = plain_gait();
    let walking = Wanted {
        role: gait::WALK,
        clip: Some(&walk),
    };
    let standing = Wanted {
        role: gait::PAUSE,
        clip: Some(&stance),
    };
    follow(&mut body, walking, 1.8, 0..30);
    let mut first_visual = 0.0f32;
    let mut mid_visual = 0.0f32;
    for step in 0..22u32 {
        follow(&mut body, standing, 0.0, (30 + step)..(31 + step));
        let visual = body
            .shown()
            .into_iter()
            .find(|(clip, _, _)| clip.name() == "g2r1")
            .map_or(0.0, |(_, _, weight)| weight);
        if step == 0 {
            first_visual = visual;
        }
        if step == 8 {
            mid_visual = visual;
        }
    }
    let end_visual = body
        .shown()
        .into_iter()
        .find(|(clip, _, _)| clip.name() == "g2r1")
        .map_or(0.0, |(_, _, weight)| weight);
    vec![(
        "walking into combat ready stance eases smoothly without snapping",
        check(
            first_visual > 0.0
                && first_visual < 0.02
                && (0.35..=0.65).contains(&mid_visual)
                && (end_visual - 1.0).abs() < 1e-4,
            format!("first={first_visual:.4} mid={mid_visual:.4} end={end_visual:.4}"),
        ),
    )]
}

/// A character runs with `run`, then becomes injured and runs with
/// `runinj`. 0.25 s later only `runinj` shows.
fn run_into_injured_run() -> Result<String, String> {
    let injured = clip("runinj", 0.8);
    let mut body = plain_gait();
    follow(&mut body, Wanted::own(gait::RUN), RUN_MPS, 0..40);
    let before = weight_of(&body, "run");
    let hurt = Wanted {
        role: gait::RUN,
        clip: Some(&injured),
    };
    follow(&mut body, hurt, RUN_MPS, 40..41);
    let first_frame = weight_of(&body, "runinj");
    follow(&mut body, hurt, RUN_MPS, 41..56);
    let after = (weight_of(&body, "run"), weight_of(&body, "runinj"));
    check(
        before == 1.0 && first_frame > 0.0 && first_frame < 0.1 && after == (0.0, 1.0),
        format!(
            "run before {before:.3}; runinj after one frame {first_frame:.3}; \
             after 0.256 s run {:.3} runinj {:.3}",
            after.0, after.1
        ),
    )
}

/// An exchange clip 1.0 s long in an exchange of 0.9 s. It shows at 6.4%
/// after 16 ms and in full from 0.25 s. It fades out over 0.125 s, from
/// 0.775 s to the exchange's end at 0.9 s. A clip 0.6 s long in an exchange
/// of 10 s holds its last frame from 0.6 s. It shows in full until 0.6 s and
/// is gone 0.125 s later.
fn exchange_fades() -> Result<String, String> {
    let near = |got: f32, want: f32| (got - want).abs() < 1e-3;
    let in_exchange = |seconds| one_shot_weight(1.0, TRANSITION_S, seconds, Some(0.9));
    let held = |seconds| one_shot_weight(0.6, TRANSITION_S, seconds, Some(10.0));
    let seen = [
        in_exchange(0.016),
        in_exchange(0.25),
        in_exchange(0.775),
        in_exchange(0.8375),
        in_exchange(0.9),
        held(0.6),
        held(0.6625),
        held(0.725),
    ];
    let wanted = [0.064, 1.0, 1.0, 0.5, 0.0, 1.0, 0.5, 0.0];
    check(
        seen.iter().zip(wanted).all(|(&got, want)| near(got, want)),
        format!("weights {seen:?}, wanted {wanted:?}"),
    )
}
