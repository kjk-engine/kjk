//! The checks of `hilt_stow`: the distance to a tapered capsule against a
//! brute-force search, and every lightsaber hilt's shape in the installs
//! this machine has.

use std::collections::BTreeMap;
use std::sync::Arc;

use asset_odyssey::model::ModelIr;
use bevy::prelude::*;

use super::{HiltKind, HiltStowShape, HipRig, Tapered, closest_between_tapered};
use crate::probe_kit::{Checks, check, not_installed};
use crate::viewer::{self, BladeSpec, Placed, SaberColor};
use crate::weapons::{JaHilt, JaSaber, Sabers, arm};

pub fn probes() -> Checks {
    vec![
        ("tapered capsule distances", tapered_distances()),
        ("made-up hilt shapes", made_up_hilts()),
        ("snap-turn resets hilt swing", snap_turn_marks_swing_stale()),
        ("hilt shapes in the games", game_hilts()),
        ("body rigs in the games", game_bodies()),
        (
            "resting pose on the games' bodies",
            super::rest_probes::rest_poses(),
        ),
        ("resting pose on the robes", super::rest_probes::robes()),
        (
            "resting pose survey across the games' bodies",
            super::rest_probes::survey(),
        ),
        (
            "resting pose under pause1 pelvis roll",
            super::rest_probes::reported_pose(),
        ),
    ]
    .into_iter()
    .chain(super::swing_probes::probes())
    .collect()
}

/// A single-frame dialogue or cutscene snap-turn marks the swing stale so the
/// hilt resets to rest instead of twitching, while normal per-frame turns and
/// antipodal quaternions do not.
fn snap_turn_marks_swing_stale() -> Result<String, String> {
    use super::hang::{Around, Pose};
    use super::skin::Surface;
    use super::swing::{Moment, Swing};

    let shape = HiltStowShape {
        kind: HiltKind::Single,
        axis: Vec2::ZERO,
        z_top: -0.14,
        z_bot: 0.14,
        length: 0.28,
        radius: 0.02,
        collar_radius: 0.02,
        d_above: 0.028,
        percussion: 0.168,
        roll: 0.0,
        fallback: false,
    };
    let capsule = Tapered {
        ends: [Vec3::ZERO, Vec3::NEG_Z * 0.4],
        radii: [0.05, 0.05],
    };
    let rig = HipRig {
        pelvis: 0,
        thighs: [1, 2],
        shins: [3, 4],
        turn: Quat::IDENTITY,
        out: [1.0, -1.0],
        belt: [Vec3::new(0.15, 0.0, 0.0), Vec3::new(-0.15, 0.0, 0.0)],
        hips: capsule,
        thigh: [capsule, capsule],
        shin: [capsule, capsule],
        rest_legs: [[capsule, capsule], [capsule, capsule]],
        cloth: Surface::default(),
        arms: Surface::default(),
    };
    let around = Around {
        fit: super::fit::of(&rig, &shape, 0),
        capsules: vec![capsule],
        down: Vec3::NEG_Z,
    };
    let rest = Pose {
        top: Vec3::new(0.15, 0.0, -0.02),
        along: Vec3::NEG_Z,
        out: Vec3::X,
    };
    let moment = |rot: Quat, ms: f64| Moment {
        shape: &shape,
        rig: &rig,
        side: 0,
        around: &around,
        rest,
        pelvis: (Vec3::ZERO, rot),
        pelvis_ms: ms,
        gravity: Vec3::NEG_Z,
        ms,
    };
    let swing = Swing::new(&moment(Quat::IDENTITY, 1000.0), false);
    let normal = swing.stale(&moment(
        Quat::from_rotation_z(10.0_f32.to_radians()),
        1016.0,
    ));
    let antipodal = swing.stale(&moment(-Quat::IDENTITY, 1016.0));
    let snapped = swing.stale(&moment(
        Quat::from_rotation_z(90.0_f32.to_radians()),
        1016.0,
    ));
    check(
        !normal && !antipodal && snapped,
        format!("10deg stale={normal}, antipodal stale={antipodal}, 90deg stale={snapped}"),
    )
}

/// The bodies the rigs are checked on: a slim one, heavy armour, K1's Jedi
/// robe and TSL's Jedi robe.
pub(super) const BODIES: [(vfs::Game, &str); 4] = [
    (vfs::Game::Kotor1, "pfbbm"),
    (vfs::Game::Kotor2, "pmbmm"),
    (vfs::Game::Kotor1, "pmbim"),
    (vfs::Game::Kotor2, "pmbjm"),
];

/// The rigs of `BODIES` (`HipRig::of`). Each body has one. Its belt loops
/// lie on opposite sides, and in the rest pose each loop lies outside the
/// hips' capsule and its thigh's capsule. The radius of the capsule the
/// humanoid ragdoll fits to the right thigh is shown beside the rig's.
fn game_bodies() -> Result<String, String> {
    let discovery = crate::discover();
    let (mut lines, mut wrong) = (Vec::new(), Vec::new());
    for (game, name) in BODIES {
        let Ok(resolver) =
            crate::installs::open(&discovery, game).and_then(|install| install.resolver(None))
        else {
            lines.push(format!("{name}: {}", not_installed(game)));
            continue;
        };
        let ir = viewer::model(&resolver, name)?.ok_or(format!("{name}: no model"))?;
        let Some(rig) = HipRig::of(&ir) else {
            wrong.push(format!("{name}: no rig"));
            continue;
        };
        let doll = crate::ragdolls::humanoid_radius(&ir, rig.thighs[0]);
        let cm = |v: f32| v * 100.0;
        let [right, left] = rig
            .belt
            .map(|belt| format!("{:.1?}", (belt * 100.0).to_array()));
        lines.push(format!(
            "{game:?} {name}: belt right {right} left {left} cm; hips {:.1} cm; thighs at the hip {:.1} and {:.1}, at the knee {:.1} and {:.1}; shins {:.1} to {:.1}; the ragdoll's thigh {}",
            cm(rig.hips.radii[0]),
            cm(rig.thigh[0].radii[0]),
            cm(rig.thigh[1].radii[0]),
            cm(rig.thigh[0].radii[1]),
            cm(rig.thigh[1].radii[1]),
            cm(rig.shin[0].radii[0]),
            cm(rig.shin[0].radii[1]),
            doll.map_or_else(|| "none".into(), |r| format!("{:.1}", cm(r))),
        ));
        if rig.belt[0].x * rig.belt[1].x >= 0.0 {
            wrong.push(format!("{name}: both loops on one side"));
        }
        let rest = crate::cast::rest_of(&ir);
        for side in 0..2 {
            let (_, translation, rotation) = rest[rig.thighs[side]];
            let thigh = Transform::from_translation(translation).with_rotation(rotation);
            let to_hip = rig.turn.inverse();
            let thigh = Tapered {
                ends: rig.thigh[side]
                    .ends
                    .map(|end| to_hip * thigh.transform_point(end)),
                radii: rig.thigh[side].radii,
            };
            let belt = rig.belt[side];
            if [rig.hips, thigh]
                .iter()
                .any(|capsule| capsule.distance(belt).0 <= 0.0)
            {
                wrong.push(format!(
                    "{name}: the loop on side {side} is inside the body"
                ));
            }
        }
    }
    check(
        wrong.is_empty(),
        format!("wrong: {wrong:?}; {}", lines.join("; ")),
    )
}

/// The nearest a segment comes to a tapered capsule, by brute force: the
/// segment and the capsule's axis each cut into `STEPS` pieces, and the
/// least distance to a sphere between the capsule's ends kept.
fn brute_force(from: Vec3, to: Vec3, capsule: &Tapered) -> f32 {
    const STEPS: usize = 400;
    let [a, b] = capsule.ends;
    let [ra, rb] = capsule.radii;
    (0..=STEPS)
        .flat_map(|i| {
            let p = from.lerp(to, i as f32 / STEPS as f32);
            (0..=STEPS).map(move |j| {
                let s = j as f32 / STEPS as f32;
                p.distance(a.lerp(b, s)) - (ra + (rb - ra) * s)
            })
        })
        .fold(f32::INFINITY, f32::min)
}

/// Segments beside, through and beyond capsules of even and tapered
/// radius. Each distance `closest_between_tapered` finds is within 1 mm of
/// the brute-force search's, and its normal points from the capsule
/// toward the segment.
fn tapered_distances() -> Result<String, String> {
    let thigh = Tapered {
        ends: [Vec3::ZERO, Vec3::new(0.0, 0.0, -0.45)],
        radii: [0.09, 0.06],
    };
    let even = Tapered {
        ends: [Vec3::ZERO, Vec3::Z],
        radii: [0.1, 0.1],
    };
    let cases = [
        (
            "beside an even capsule",
            even,
            Vec3::new(0.5, 0.0, 0.2),
            Vec3::new(0.5, 0.0, 0.8),
        ),
        (
            "through an even capsule",
            even,
            Vec3::new(-1.0, 0.0, 0.5),
            Vec3::new(1.0, 0.0, 0.5),
        ),
        (
            "beyond an end",
            even,
            Vec3::new(0.0, 0.0, 2.0),
            Vec3::new(0.0, 0.0, 3.0),
        ),
        (
            "beside a thigh",
            thigh,
            Vec3::new(0.14, 0.02, 0.05),
            Vec3::new(0.12, -0.03, -0.25),
        ),
        (
            "across a thigh",
            thigh,
            Vec3::new(0.2, -0.2, -0.3),
            Vec3::new(0.2, 0.2, -0.1),
        ),
        (
            "into a thigh",
            thigh,
            Vec3::new(0.3, 0.0, -0.2),
            Vec3::new(0.05, 0.0, -0.2),
        ),
        (
            "by the knee",
            thigh,
            Vec3::new(0.0, 0.3, -0.6),
            Vec3::new(0.0, -0.3, -0.6),
        ),
    ];
    let mut lines = Vec::new();
    let mut wrong = Vec::new();
    for (name, capsule, from, to) in cases {
        let found = closest_between_tapered(from, to, &capsule);
        let want = brute_force(from, to, &capsule);
        // Outside the capsule, stepping a little along the normal moves the
        // point away from it.
        let (further, _) = capsule.distance(found.point + found.normal * 0.001);
        let outward = found.distance < 0.0 || further > found.distance;
        lines.push(format!(
            "{name}: {:.4} m at t {:.3} (brute force {want:.4} m)",
            found.distance, found.t
        ));
        if (found.distance - want).abs() > 0.001 || !outward {
            wrong.push(name);
        }
    }
    check(
        wrong.is_empty(),
        format!("wrong: {wrong:?}; {}", lines.join("; ")),
    )
}

/// A made-up hilt: a box from `lo` to `hi` (metres) in one mesh.
fn boxed(name: &str, lo: [f32; 3], hi: [f32; 3]) -> ModelIr {
    let mut mesh = crate::course::mesh("box");
    mesh.positions = (0..8)
        .map(|corner: u8| {
            let pick = |bit: u8, axis: usize| {
                if corner & bit == 0 {
                    lo[axis]
                } else {
                    hi[axis]
                }
            };
            [pick(1, 0), pick(2, 1), pick(4, 2)]
        })
        .collect();
    mesh.indices = vec![0, 1, 2];
    crate::course::model_of(name, vec![mesh])
}

/// A blade from `origin` along `dir`, the main blade `follows` names for a
/// side blade.
fn blade(origin: [f32; 3], dir: [f32; 3], follows: Option<usize>) -> BladeSpec {
    BladeSpec {
        follows,
        ..BladeSpec::new(origin, dir, 40.0, 3.0, SaberColor::Blue)
    }
}

/// Made-up hilts measured. A single hilt 25 cm long, 4 cm wide across X
/// and 3 cm deep along Y, is turned a quarter turn so that its thinner side
/// faces the body. It is tied 2.5 cm below its upper end, and its centre of
/// percussion is two thirds of the remaining 22.5 cm below the loop. A
/// crossguard hilt whose side blades run along ±X is turned a quarter turn
/// so that they run fore and aft. A staff 60 cm long is tied 12 cm below its
/// upper end. A model with no mesh takes the fallback shape.
fn made_up_hilts() -> Result<String, String> {
    let up = [0.0, 0.0, 1.0];
    let single = super::shape(
        &boxed("single", [-0.02, -0.015, -0.1], [0.02, 0.015, 0.15]),
        &[blade([0.0, 0.0, 0.15], up, None)],
        false,
    );
    let cross = crossguard_shape();
    let staff = super::shape(
        &boxed("staff", [-0.015, -0.015, -0.3], [0.015, 0.015, 0.3]),
        &[
            blade([0.0, 0.0, 0.3], up, None),
            blade([0.0, 0.0, -0.3], [0.0, 0.0, -1.0], None),
        ],
        false,
    );
    let empty = super::shape(&crate::course::model_of("empty", Vec::new()), &[], false);
    let near = |a: f32, b: f32| (a - b).abs() < 1e-4;
    let quarter = std::f32::consts::FRAC_PI_2;
    let wrong: Vec<&str> = [
        (
            "single",
            single.kind == HiltKind::Single
                && near(single.length, 0.25)
                && near(single.roll, quarter)
                && near(single.d_above, 0.025)
                && near(single.percussion, 0.15),
        ),
        (
            "crossguard",
            cross.kind == HiltKind::Crossguard
                && near(cross.roll.rem_euclid(std::f32::consts::PI), quarter),
        ),
        (
            "staff",
            staff.kind == HiltKind::Double && near(staff.length, 0.6) && near(staff.d_above, 0.12),
        ),
        ("fallback", empty.fallback && near(empty.length, 0.28)),
    ]
    .into_iter()
    .filter(|(_, right)| !right)
    .map(|(name, _)| name)
    .collect();
    check(
        wrong.is_empty(),
        format!(
            "wrong: {wrong:?}; single {}; crossguard {}; staff {}; fallback {}",
            line(&single),
            line(&cross),
            line(&staff),
            line(&empty)
        ),
    )
}

/// A shape as one line of its numbers, in centimetres and degrees.
fn line(shape: &HiltStowShape) -> String {
    format!(
        "{:?} length {:.1} (z {:.1} to {:.1}), radius {:.2}, collar {:.2}, loop {:.1} below the top, percussion {:.1}, roll {:.0}°{}",
        shape.kind,
        shape.length * 100.0,
        shape.z_top * 100.0,
        shape.z_bot * 100.0,
        shape.radius * 100.0,
        shape.collar_radius * 100.0,
        shape.d_above * 100.0,
        shape.percussion * 100.0,
        shape.roll.to_degrees(),
        if shape.fallback { ", fallback" } else { "" }
    )
}

/// The sabers `arm` draws with: a JA blade 40 units long, `hilts` the JA
/// hilts in KOTOR's place.
fn sabers(hilts: BTreeMap<String, Arc<JaHilt>>) -> Sabers {
    let saber = |blades: usize| JaSaber {
        lengths: vec![40.0; blades],
        radius: 3.0,
        ends: vec![([0.0; 3], [0.0, 0.0, 1.0]); blades],
    };
    Sabers {
        single: saber(1),
        staff: saber(2),
        hilts,
    }
}

/// The sabers `arm` draws with, with no JA hilt in KOTOR's place.
pub(crate) fn plain_sabers() -> Sabers {
    sabers(BTreeMap::new())
}

/// The shape `arm` measures for hilt model `ir` drawn with `sabers`.
fn armed_shape(ir: ModelIr, sabers: &Sabers) -> Option<HiltStowShape> {
    let mut models = vec![Placed::at(ir, [0.0; 3])];
    let [held, _] = arm(
        &mut models,
        &mut Vec::new(),
        [Some(0), None],
        [Some(true), None],
        sabers,
        &mut Vec::new(),
    );
    held?.stow
}

/// The model names of K1's and TSL's lightsaber hilts start so.
const HILT_MODELS: [&str; 3] = ["w_lghtsbr_", "w_shortsbr_", "w_dblsbr_"];

/// The JA hilts the settings offer for single-bladed lightsabers, then for
/// double-bladed ones (`ui::screens::options`).
const JA_SINGLES: [&str; 7] = [
    "single_1",
    "luke_ep6",
    "obiwan_ep4",
    "vader",
    "ahsoka",
    "dooku",
    "darksaber_reb",
];
const JA_STAFFS: [&str; 5] = [
    "dual_1",
    "bastila_staff",
    "dual_maul",
    "inquisitor",
    "cal_staff",
];

/// Every lightsaber hilt of K1 and TSL, and every JA hilt the settings
/// offer drawn in K1's `w_lghtsbr_001` or `w_dblsbr_001`, measured as
/// `arm` measures them. Each line gives a hilt's numbers. No hilt of the
/// games takes the fallback shape, and the staffs are the double-bladed
/// ones.
fn game_hilts() -> Result<String, String> {
    let tsl = crate::installs::open(&crate::discover(), vfs::Game::Kotor2)
        .and_then(|install| install.resolver(None))
        .ok();
    let k1 = crate::k1_resolver();
    let games = [("K1", k1.as_ref()), ("TSL", tsl.as_ref())];
    if games.iter().all(|(_, resolver)| resolver.is_none()) {
        return Ok(not_installed(vfs::Game::Kotor1));
    }
    let mut tally = Tally::default();
    let plain = plain_sabers();
    for (game, resolver) in games {
        let Some(resolver) = resolver else {
            tally.notes.push(format!("{game}: not installed"));
            continue;
        };
        let mut names: Vec<String> = resolver
            .names(fmt_odyssey::ResType::MDL)
            .into_iter()
            .filter(|name| HILT_MODELS.iter().any(|start| name.starts_with(start)))
            .collect();
        names.sort();
        for name in names {
            let ir = viewer::model(resolver, &name)?.ok_or(format!("{game} {name}: not read"))?;
            let double = name.starts_with("w_dblsbr_");
            tally.judge(format!("{game} {name}"), armed_shape(ir, &plain), double);
        }
    }
    let Some(k1) = &k1 else {
        tally
            .notes
            .push("JA hilts: no K1 hilt to draw them in".into());
        return tally.checked();
    };
    match crate::viewer_ja::stack(&crate::discover()) {
        Err(error) => tally.notes.push(format!("JA hilts: {error}")),
        Ok(stack) => {
            let files = crate::viewer_ja::Files::new(&stack);
            let offered = (JA_SINGLES.iter().map(|sab| (sab, false)))
                .chain(JA_STAFFS.iter().map(|sab| (sab, true)));
            for (sab, double) in offered {
                let hilt = match JaHilt::load(&files, sab) {
                    Ok(hilt) => Arc::new(hilt),
                    Err(error) => {
                        tally.notes.push(format!("JA {sab}: {error}"));
                        continue;
                    }
                };
                let (kind, kotor) = if double {
                    ("double", "w_dblsbr_001")
                } else {
                    ("single", "w_lghtsbr_001")
                };
                let ir = viewer::model(k1, kotor)?.ok_or(format!("K1 {kotor}: not read"))?;
                let with = sabers(BTreeMap::from([(kind.to_string(), hilt)]));
                tally.judge(format!("JA {sab}"), armed_shape(ir, &with), double);
            }
        }
    }
    tally.checked()
}

/// The hilts measured so far: the hilts of each shape, in order, those
/// measured wrong, and what could not be measured.
#[derive(Default)]
struct Tally {
    shapes: Vec<(String, Vec<String>)>,
    wrong: Vec<String>,
    notes: Vec<String>,
}

impl Tally {
    /// Hilt `name`'s shape noted; it is wrong when it is the fallback's or
    /// its kind is not what `double` says.
    fn judge(&mut self, name: String, shape: Option<HiltStowShape>, double: bool) {
        let Some(shape) = shape else {
            self.wrong.push(format!("{name}: not armed"));
            return;
        };
        if shape.fallback || (shape.kind == HiltKind::Double) != double {
            self.wrong.push(name.clone());
        }
        let line = line(&shape);
        match self.shapes.iter_mut().find(|(seen, _)| *seen == line) {
            Some((_, names)) => names.push(name),
            None => self.shapes.push((line, vec![name])),
        }
    }

    fn checked(self) -> Result<String, String> {
        let shapes = self
            .shapes
            .iter()
            .map(|(line, names)| format!("{}: {line}", names.join(", ")));
        let lines: Vec<String> = shapes.chain(self.notes).collect();
        check(
            self.wrong.is_empty(),
            format!("wrong: {:?}; {}", self.wrong, lines.join("; ")),
        )
    }
}

/// A made-up crossguard hilt: a box 22 cm long and 3 cm wide, its main
/// blade up +Z and its two side blades along +X and −X.
pub(super) fn crossguard_shape() -> HiltStowShape {
    let up = [0.0, 0.0, 1.0];
    super::shape(
        &boxed("cross", [-0.015, -0.015, -0.12], [0.015, 0.015, 0.1]),
        &[
            blade([0.0, 0.0, 0.1], up, None),
            blade([0.02, 0.0, 0.08], [1.0, 0.0, 0.0], Some(0)),
            blade([-0.02, 0.0, 0.08], [-1.0, 0.0, 0.0], Some(0)),
        ],
        false,
    )
}
