//! Heads with a face file (`game::face_rig`, docs/FACE.md): the file, the
//! arithmetic, speech, blinking and the eyes. Built with `--features rig`, as
//! they read the game's library.

use std::sync::Arc;

use asset_odyssey::face::{FaceFile, FaceIr, Life, PARTS};
use asset_odyssey::model::{IDENTITY, ModelIr, NodeIr};
use bevy_ecs::entity::{Entity, EntityHashMap};
use fmt_odyssey::lip::Lip;
use glam::{Quat, Vec3};
use kjk_game::face_rig::gaze::{Axes, Eyes, HeadPose, OUTWARDS_DEG};
use kjk_game::face_rig::{Emotion, FaceRig, Fade, file, life, seen, solve};
use kjk_game::speech::Visemes;
use kjk_game::transforms::{Transform, Transforms};

/// A face file of two face bones and five drivers. The first bone is the
/// skin of the left eyelid and the second the lower lip. The controls are, in
/// order: close the left eye, open it wide, open the jaw, press the lips.
fn face_json() -> serde_json::Value {
    let drivers = ["f_jaw_g", "eyela", "eyellid", "f_um_g", "f_lbrw_g"];
    let mut follow = vec![vec![0.0; drivers.len() * PARTS]; 2 * PARTS];
    // The lip follows the jaw's place and turn.
    for part in 0..PARTS {
        follow[PARTS + part][part] = 1.0;
    }
    // The lid follows its own bone fully and the eye a third of the way.
    for (part, lid) in follow.iter_mut().take(PARTS).enumerate() {
        lid[2 * PARTS + part] = 1.0;
    }
    follow[3][PARTS + 3] = 0.3;
    // The lip also moves up by half of what the brow moves to the side.
    follow[PARTS + 2][4 * PARTS] = 0.5;
    let controls = [
        "eyes_closed_l",
        "upper_lid_raiser_l",
        "jaw_open",
        "lip_pressor_l",
    ];
    let mut control = vec![vec![0.0; controls.len()]; 2 * PARTS];
    control[3][0] = -0.5;
    control[3][1] = 0.2;
    control[PARTS + 3][2] = -0.3;
    control[PARTS + 2][3] = 0.002;
    let mut visemes = vec![vec![0.0; controls.len()]; 16];
    visemes[3][2] = 0.8;
    visemes[11][3] = 1.0;
    serde_json::json!({
        "version": 1,
        "drivers": drivers,
        "bones": ["fx_00", "fx_01"],
        "follow": follow,
        "controls": controls,
        "control": control,
        "visemes": visemes,
        "blink": {"left": "eyes_closed_l", "right": null},
    })
}

fn face_file() -> Arc<FaceFile> {
    Arc::new(file::parse(face_json().to_string().as_bytes()).expect("reads"))
}

/// The transforms of a head that is not in any world.
#[derive(Default)]
struct Pose(EntityHashMap<Transform>);

impl Transforms for Pose {
    fn read(&self, entity: Entity) -> Option<&Transform> {
        self.0.get(&entity)
    }
    fn write(&mut self, entity: Entity) -> Option<&mut Transform> {
        self.0.get_mut(&entity)
    }
    fn set(&mut self, entity: Entity, to: impl FnOnce(&Transform) -> Transform) {
        if let Some(now) = self.0.get_mut(&entity) {
            *now = to(now);
        }
    }
}

const NODES: [&str; 8] = [
    "head_g", "f_jaw_g", "eyela", "eyellid", "f_um_g", "f_lbrw_g", "fx_00", "fx_01",
];
const JAW: usize = 1;
const EYE: usize = 2;
const LID: usize = 3;
const BROW: usize = 5;
const FX_LID: usize = 6;
const FX_LIP: usize = 7;

struct Head {
    nodes: Vec<Entity>,
    rests: Vec<(Vec3, Quat)>,
    pose: Pose,
    rig: FaceRig,
}

impl Head {
    fn new(life: Life) -> Head {
        Head::with(face_file(), life)
    }

    fn with(file: Arc<FaceFile>, life: Life) -> Head {
        let mut model = ModelIr {
            id: 0,
            name: "test_head".into(),
            supermodel: None,
            nodes: Vec::new(),
            meshes: Vec::new(),
            lights: Vec::new(),
            emitters: Vec::new(),
            animations: Vec::new(),
            animation_scale: 1.0,
            affected_by_fog: true,
            refusals: Vec::new(),
            folded: Vec::new(),
            face: Some(FaceIr { file, life }),
        };
        for (at, name) in NODES.iter().enumerate() {
            let rotation = if at == FX_LIP {
                Quat::from_rotation_y(0.3)
            } else {
                Quat::IDENTITY
            };
            model.nodes.push(NodeIr {
                name: (*name).into(),
                parent: (at > 0).then_some(0),
                translation: [0.01 * at as f32, 0.02, 0.03],
                rotation: rotation.to_array(),
                world: IDENTITY,
                animated: true,
            });
        }
        let nodes: Vec<Entity> = (1..=NODES.len() as u32)
            .map(|at| Entity::from_raw_u32(at).expect("an entity"))
            .collect();
        let rests: Vec<(Vec3, Quat)> = (model.nodes.iter())
            .map(|node| {
                (
                    Vec3::from_array(node.translation),
                    Quat::from_array(node.rotation),
                )
            })
            .collect();
        let mut pose = Pose::default();
        for (&node, rest) in nodes.iter().zip(&rests) {
            let transform = Transform::from_translation(rest.0).with_rotation(rest.1);
            pose.0.insert(node, transform);
        }
        let rig = FaceRig::bind(&model, &nodes, 3).expect("a face");
        Head {
            nodes,
            rests,
            pose,
            rig,
        }
    }

    /// How node `node` moved from its rest.
    fn moved(&self, node: usize) -> [f32; PARTS] {
        let now = self.pose.0[&self.nodes[node]];
        solve::moved(self.rests[node], (now.translation, now.rotation))
    }

    /// Moves node `node` from its rest, as a clip does in every frame.
    fn clip(&mut self, node: usize, offset: Vec3, turn: Vec3) {
        let rest = self.rests[node];
        let to = self.pose.0.get_mut(&self.nodes[node]).expect("a node");
        to.translation = rest.0 + offset;
        to.rotation = rest.1 * Quat::from_scaled_axis(turn);
    }

    fn frame(&mut self, seconds: f64) {
        self.rig.advance(1.0 / 60.0);
        self.rig.pose(seconds, &mut self.pose);
    }
}

const STILL: Life = Life {
    blink: 0.0,
    saccades: 0.0,
    lid_follow: 1.0,
};

fn close(a: &[f32], b: &[f32]) -> bool {
    a.iter().zip(b).all(|(a, b)| (a - b).abs() < 1e-5)
}

#[test]
fn a_face_file_is_read_and_checked() {
    let face = face_file();
    assert_eq!(face.controls[2], "jaw_drop");
    assert_eq!(face.blink, [Some(0), None]);
    assert_eq!(face.follow_column(1, 3)[3], 0.3);
    assert_eq!(face.control_column(2)[PARTS + 3], -0.3);
    assert_eq!(face.viseme(11).expect("mouth shapes")[3], 1.0);

    let wrong = |change: &dyn Fn(&mut serde_json::Value)| {
        let mut json = face_json();
        change(&mut json);
        file::parse(json.to_string().as_bytes()).expect_err("must not read")
    };
    assert!(wrong(&|json| json["version"] = 2.into()).contains("version 2"));
    let rows = wrong(&|json| {
        json["follow"].as_array_mut().expect("rows").pop();
    });
    assert!(rows.contains("11 rows and needs 12"), "{rows}");
    let twice = wrong(&|json| json["bones"][1] = "fx_00".into());
    assert!(twice.contains("fx_00 twice"), "{twice}");
    let blink = wrong(&|json| json["blink"]["right"] = "eyes_closed_r".into());
    assert!(blink.contains("eyes_closed_r"), "{blink}");
    let shapes = wrong(&|json| {
        json["visemes"].as_array_mut().expect("shapes").pop();
    });
    assert!(shapes.contains("15 rows and needs 16"), "{shapes}");
    let few =
        wrong(&|json| json["limits"] = vec![with_limits(-0.1, 0.1)["limits"][0].take()].into());
    assert!(few.contains("1 entries and needs"), "{few}");
    let no_rest = wrong(&|json| {
        *json = with_limits(-0.1, 0.1);
        json["limits"][0][0][3] = 0.05.into();
    });
    assert!(no_rest.contains("`limits` of f_jaw_g"), "{no_rest}");
}

/// The test's face file with every number of every driver held between `low`
/// and `high`.
fn with_limits(low: f32, high: f32) -> serde_json::Value {
    let mut json = face_json();
    let drivers = json["drivers"].as_array().expect("drivers").len();
    let held = [vec![low; PARTS], vec![high; PARTS]];
    json["limits"] = vec![serde_json::json!(held); drivers].into();
    json
}

#[test]
fn drivers_are_held_within_the_files_limits() {
    let file = file::parse(with_limits(-0.05, 0.1).to_string().as_bytes()).expect("reads");
    let mut head = Head::with(Arc::new(file), STILL);
    // Within the limits nothing changes.
    head.clip(JAW, Vec3::new(0.01, 0.0, 0.0), Vec3::new(-0.04, 0.0, 0.0));
    head.frame(0.0);
    assert!(close(
        &head.moved(FX_LIP),
        &[0.01, 0.0, 0.0, -0.04, 0.0, 0.0]
    ));
    // A clip that throws the jaw out of place moves the lip to the limit.
    head.clip(JAW, Vec3::new(-0.4, 0.0, 0.0), Vec3::new(-0.6, 0.3, 0.0));
    head.frame(0.0);
    assert!(close(
        &head.moved(FX_LIP),
        &[-0.05, 0.0, 0.0, -0.05, 0.1, 0.0]
    ));
    // The eyeball itself turns all the way. What follows it has the limit.
    head.clip(EYE, Vec3::ZERO, Vec3::new(0.25, 0.0, 0.0));
    head.frame(0.0);
    assert!((head.moved(EYE)[3] - 0.25).abs() < 1e-5);
    assert!((head.moved(FX_LID)[3] - 0.3 * 0.1).abs() < 1e-5);
}

#[test]
fn a_face_at_rest_keeps_the_exact_rest() {
    let mut head = Head::new(STILL);
    let before = head.pose.0.clone();
    for frame in 0..5 {
        head.frame(f64::from(frame) * 0.1);
    }
    for (node, was) in &before {
        let now = head.pose.0[node];
        assert_eq!(
            now.translation.to_array().map(f32::to_bits),
            was.translation.to_array().map(f32::to_bits)
        );
        assert_eq!(
            now.rotation.to_array().map(f32::to_bits),
            was.rotation.to_array().map(f32::to_bits)
        );
    }
}

#[test]
fn face_bones_follow_their_drivers() {
    let mut head = Head::new(STILL);
    head.clip(
        JAW,
        Vec3::new(0.001, -0.002, 0.003),
        Vec3::new(-0.2, 0.1, 0.05),
    );
    head.clip(BROW, Vec3::new(0.004, 0.0, 0.0), Vec3::ZERO);
    head.frame(0.0);
    let expected = [0.001, -0.002, 0.003 + 0.5 * 0.004, -0.2, 0.1, 0.05];
    assert!(
        close(&head.moved(FX_LIP), &expected),
        "{:?}",
        head.moved(FX_LIP)
    );
    assert!(close(&head.moved(FX_LID), &[0.0; 6]));

    // A control adds to it.
    let at_once = Fade {
        rise: 0.0,
        ..Fade::default()
    };
    assert!(head.rig.set_control("jaw_open", 0.5, at_once));
    assert!(!head.rig.set_control("cheek_puff_l", 0.5, at_once));
    head.frame(0.0);
    assert!((head.moved(FX_LIP)[3] + 0.35).abs() < 1e-3);

    // A bone never leaves the face, whatever the drivers say.
    head.clip(JAW, Vec3::splat(5.0), Vec3::new(3.0, 0.0, 0.0));
    head.frame(0.0);
    let far = head.moved(FX_LIP);
    let (offset, turn) = (Vec3::from_slice(&far), Vec3::from_slice(&far[3..]));
    assert!((offset.length() - solve::MAX_OFFSET).abs() < 1e-4);
    assert!((turn.length() - solve::MAX_TURN).abs() < 1e-4);
    head.clip(JAW, Vec3::splat(f32::NAN), Vec3::ZERO);
    head.frame(0.0);
    assert!(head.moved(FX_LIP).iter().all(|number| number.is_finite()));
}

fn line() -> Lip {
    Lip {
        length: 1.0,
        // An open vowel, a B, and the vowel again.
        keys: vec![(0.0, 3), (0.4, 3), (0.5, 11), (0.6, 3), (1.0, 3)],
    }
}

#[test]
fn speech_opens_the_jaw_and_seals_the_lips() {
    let shapes = Visemes::new(&face_file()).expect("mouth shapes");
    let mut out = [0.0; 4];
    // At the usual loudness a held vowel is the file's own shape.
    let seal = shapes.controls(&line(), 0.2, None, &mut out);
    assert!(close(&out, &[0.0, 0.0, 0.8, 0.0]), "{out:?}");
    assert!(seal < 1e-6);
    // The lips are fully closed on the B, whatever the loudness.
    for loud in [0.0, 0.3, 1.0] {
        let tone = audio::Clip::from_stereo(44100, vec![[loud, loud]; 44100]);
        let voice = kjk_game::speech::Envelope::new(&tone);
        let seal = shapes.controls(&line(), 0.5 - 0.018, Some(&voice), &mut out);
        assert!(
            seal > 0.999 && out[3] > 0.999 && out[2].abs() < 1e-3,
            "{out:?}"
        );
    }
    // The jaw takes longer than the lips to get there.
    let before = |seconds: f32| {
        let mut out = [0.0; 4];
        shapes.controls(&line(), seconds, None, &mut out);
        (out[2] / 0.8, out[3])
    };
    let (jaw, lips) = before(0.405);
    assert!(jaw < 1.0 && lips > 0.0 && 1.0 - jaw > lips, "{jaw} {lips}");
}

#[test]
fn a_clip_does_not_move_a_mouth_that_speaks() {
    let mut head = Head::new(STILL);
    let turn = Vec3::new(-0.2, 0.0, 0.0);
    head.clip(JAW, Vec3::ZERO, turn);
    head.frame(0.0);
    assert!((head.moved(FX_LIP)[3] + 0.2).abs() < 1e-5);
    // The clip opens the jaw during the whole line.
    for _ in 0..10 {
        head.clip(JAW, Vec3::ZERO, turn);
        head.rig.say(&line(), 0.2, None);
        head.frame(0.0);
    }
    assert!((head.moved(FX_LIP)[3] + 0.8 * 0.3).abs() < 1e-5);
    head.rig.say(&line(), 0.5 - 0.018, None);
    head.frame(0.0);
    assert!(close(
        &head.moved(FX_LIP),
        &[0.0, 0.0, 0.002, 0.0, 0.0, 0.0]
    ));
    // The jaw's own bone stays the clip's, and it gets the mouth back.
    assert!((head.moved(JAW)[3] + 0.2).abs() < 1e-5);
    for _ in 0..30 {
        head.frame(0.0);
    }
    assert!((head.moved(FX_LIP)[3] + 0.2).abs() < 1e-5);
}

#[test]
fn eyes_blink_now_and_then_and_open_slower_than_they_close() {
    let step = 0.005;
    let closed = |seed: u64, at: u32| {
        life::blink(seed, f64::from(at) * step, 1.0).map_or(0.0, |blink| blink.closed)
    };
    for seed in [1, 77, life::seed("p_bastilah", 4)] {
        let minutes = 10u32;
        let steps = minutes * 60 * 200;
        let samples: Vec<f32> = (0..steps).map(|at| closed(seed, at)).collect();
        let again: Vec<f32> = (0..steps).map(|at| closed(seed, at)).collect();
        assert_eq!(samples, again);
        let starts: Vec<usize> = (1..samples.len())
            .filter(|&at| samples[at] > 0.0 && samples[at - 1] == 0.0)
            .collect();
        let each_minute = starts.len() as f32 / minutes as f32;
        assert!((11.0..20.0).contains(&each_minute), "{each_minute}");
        let gaps: Vec<f64> = (starts.windows(2))
            .map(|two| (two[1] - two[0]) as f64 * step)
            .collect();
        assert!(gaps.iter().any(|gap| *gap < 0.45), "no double blink");
        assert!(gaps.iter().any(|gap| *gap > 7.0), "no long pause");
        for &start in &starts {
            let rest = &samples[start..samples.len().min(start + 80)];
            let shut = rest.iter().position(|closed| *closed == 1.0);
            let Some(shut) = shut else { continue };
            let end = rest.iter().position(|closed| *closed == 0.0).unwrap_or(80);
            assert!(
                end - shut > 2 * shut,
                "closes in {shut}, opens in {}",
                end - shut
            );
        }
    }
    assert_ne!(
        (0..4000).map(|at| closed(1, at)).collect::<Vec<_>>(),
        (0..4000).map(|at| closed(2, at)).collect::<Vec<_>>()
    );
    assert_eq!(life::blink(1, 3.0, 0.0), None);
}

/// A time at which the head's own blink has the eyes shut.
fn blink_time(name: &str, index: usize) -> f64 {
    let seed = life::seed(name, index);
    (0..100_000)
        .map(|at| f64::from(at) * 0.004)
        .find(|&at| life::blink(seed, at, 1.0).is_some_and(|blink| blink.closed == 1.0))
        .expect("a blink")
}

#[test]
fn a_blink_shuts_the_eye_and_yields_to_the_clip() {
    let life = Life {
        saccades: 0.0,
        ..Life::default()
    };
    let shut = blink_time("test_head", 3);
    let mut head = Head::new(life);
    head.frame(shut);
    assert!(close(&head.moved(FX_LID), &[0.0, 0.0, 0.0, -0.5, 0.0, 0.0]));

    // A clip that has the lid half shut leaves the other half to the blink,
    // so the lid never passes the point where it meets the other one.
    let mut head = Head::new(life);
    head.clip(LID, Vec3::ZERO, Vec3::new(-0.02, 0.0, 0.0));
    head.frame(shut);
    assert!((head.moved(FX_LID)[3] + 0.5).abs() < 1e-4);

    // A clip that shuts the eye itself is not added to.
    let mut head = Head::new(life);
    head.clip(LID, Vec3::ZERO, Vec3::new(-0.5, 0.0, 0.0));
    head.frame(shut);
    assert!((head.moved(FX_LID)[3] + 0.5).abs() < 1e-4);

    // Right after a clip's own blink the face does not blink again.
    let mut head = Head::new(life);
    head.clip(LID, Vec3::ZERO, Vec3::new(-0.5, 0.0, 0.0));
    head.frame(shut - 0.4);
    head.clip(LID, Vec3::ZERO, Vec3::ZERO);
    head.frame(shut);
    assert!(head.moved(FX_LID)[3].abs() < 1e-6);

    // Wide eyes blink too.
    let mut head = Head::new(life);
    let at_once = Fade {
        rise: 0.0,
        ..Fade::default()
    };
    head.rig.set_control("upper_lid_raiser_l", 1.0, at_once);
    head.frame(shut);
    assert!((head.moved(FX_LID)[3] + 0.5).abs() < 1e-4);
}

#[test]
fn eyes_dart_a_little_and_lids_follow_them() {
    let life = Life {
        blink: 0.0,
        ..Life::default()
    };
    let mut head = Head::new(life);
    let mut turned = Vec::new();
    for frame in 0..1200 {
        head.frame(f64::from(frame) / 60.0);
        let eye = head.moved(EYE);
        turned.push(Vec3::from_slice(&eye[3..]).length().to_degrees());
        // The lid takes 0.3 of the eye's turn up and down.
        assert!((head.moved(FX_LID)[3] - 0.3 * eye[3]).abs() < 1e-4);
    }
    assert!(turned.iter().any(|turn| *turn > 0.8));
    assert!(turned.iter().all(|turn| *turn < 10.0));
    // The eyes rest most of the time.
    let still = turned
        .windows(2)
        .filter(|two| (two[0] - two[1]).abs() < 1e-3);
    assert!(still.count() > 1000);

    // An eye that no clip poses does not drift away.
    assert!(Vec3::from_slice(&head.moved(EYE)).length() < 1e-6);

    // A clip that aims the eyes has them for itself.
    let aim = Vec3::new(0.0, 0.0, 0.3);
    for frame in 0..60 {
        head.clip(EYE, Vec3::ZERO, aim);
        head.frame(f64::from(frame) / 60.0);
        assert!((head.moved(EYE)[5] - 0.3).abs() < 1e-5);
    }

    // So has one that keeps the lids a third closed, as on a dead body.
    for frame in 0..1200 {
        head.clip(EYE, Vec3::ZERO, Vec3::ZERO);
        head.clip(LID, Vec3::ZERO, Vec3::new(-0.18, 0.0, 0.0));
        head.frame(f64::from(frame) / 60.0);
        assert!(Vec3::from_slice(&head.moved(EYE)[3..]).length() < 1e-5);
        assert!((head.moved(FX_LID)[3] + 0.18).abs() < 1e-4);
    }
}

#[test]
fn controls_and_expressions_fade_in_and_out() {
    let mut head = Head::new(STILL);
    assert!(head.rig.set_control("jaw_drop", 1.0, Fade::held(0.5)));
    let mut opened = Vec::new();
    for _ in 0..90 {
        head.frame(0.0);
        opened.push(-head.moved(FX_LIP)[3] / 0.3);
    }
    assert!(opened[0] < 0.1);
    assert!((opened[30] - 1.0).abs() < 1e-4);
    assert_eq!(opened[89], 0.0);
    assert!(opened.windows(2).all(|two| (two[0] - two[1]).abs() < 0.12));

    // Another expression goes on from the strength the last one had.
    let opens = |emotion: Emotion| emotion.strength("jaw_drop");
    assert!(opens(Emotion::Surprised) > opens(Emotion::Afraid) + 0.1);
    assert!(opens(Emotion::Afraid) > 0.1);
    let mut last = 0.0;
    head.rig.show(Emotion::Surprised, 1.0, Fade::default());
    for frame in 0..80 {
        if frame == 20 {
            head.rig.show(Emotion::Afraid, 1.0, Fade::default());
        }
        if frame == 50 {
            head.rig.clear(0.3);
        }
        head.frame(0.0);
        let now = -head.moved(FX_LIP)[3] / 0.3;
        assert!((now - last).abs() < 0.08, "jumps from {last} to {now}");
        last = now;
        if frame == 19 {
            assert!((now - opens(Emotion::Surprised)).abs() < 1e-4);
        }
        if frame == 49 {
            assert!((now - opens(Emotion::Afraid)).abs() < 1e-4);
        }
    }
    assert_eq!(last, 0.0);
}

#[test]
fn every_expression_is_made_of_known_controls() {
    for emotion in Emotion::ALL {
        assert_eq!(Emotion::named(emotion.name()), Some(emotion));
        for (name, strength) in emotion.controls() {
            let known = |name: &str| file::CONTROLS.contains(&name);
            assert!(known(name) || known(&format!("{name}_l")), "{name}");
            assert!((0.0..=1.0).contains(strength));
        }
    }
    // A name without its side counts for both sides, and one with a side only
    // for its own.
    let smile = (Emotion::Smile.controls().iter())
        .find(|(name, _)| *name == "lip_corner_puller")
        .expect("a smile lifts the corners of the mouth");
    for side in ["lip_corner_puller_l", "lip_corner_puller_r"] {
        assert_eq!(Emotion::Smile.strength(side), smile.1);
    }
    assert!(Emotion::Contempt.strength("lip_corner_puller_l") > 0.0);
    assert_eq!(Emotion::Contempt.strength("lip_corner_puller_r"), 0.0);
    let names: std::collections::BTreeSet<_> = file::CONTROLS.iter().collect();
    assert_eq!(names.len(), 68);
}

#[test]
fn look_controls_turn_the_eyes_of_every_head() {
    // The test's face file does not name the look controls.
    assert!(!face_json()["controls"].to_string().contains("eyes_look"));
    let at_once = Fade {
        rise: 0.0,
        ..Fade::default()
    };
    let turned = |control: &str| {
        let mut head = Head::new(STILL);
        assert!(head.rig.set_control(control, 1.0, at_once));
        head.frame(0.5);
        assert_eq!(head.rig.facts()["controls"][control], 1.0);
        let eye = head.moved(EYE);
        assert!((head.moved(FX_LID)[3] - 0.3 * eye[3]).abs() < 1e-5);
        [eye[3], eye[4], eye[5]].map(|turn| turn.to_degrees().round())
    };
    // The face looks along +Y with Z up and its own left at -X.
    assert_eq!(turned("eyes_look_up_l"), [15.0, 0.0, 0.0]);
    assert_eq!(turned("eyes_look_down_l"), [-30.0, 0.0, 0.0]);
    assert_eq!(turned("eyes_look_left_l"), [0.0, 0.0, 35.0]);
    assert_eq!(turned("eyes_look_right_l"), [0.0, 0.0, -30.0]);
    // The other eye's control leaves this one alone.
    assert_eq!(turned("eyes_look_up_r"), [0.0, 0.0, 0.0]);
}

#[test]
fn faces_out_of_sight_are_told_from_those_in_sight() {
    let camera = (Vec3::ZERO, Vec3::Y);
    // A picture 1080 pixels high that spans 60 degrees from top to bottom.
    let lens = (0.86, 540.0 / 30.0_f32.to_radians().tan());
    let sees = |x: f32, y: f32| seen(camera, lens, Vec3::new(x, y, 0.0), 0.2);
    assert!(sees(0.0, 5.0));
    assert!(sees(5.0, 5.0));
    assert!(!sees(0.0, -5.0));
    assert!(!sees(9.0, 1.0));
    assert!(!sees(0.0, 60.0));
    // A camera inside or beside the head always sees it.
    assert!(sees(0.0, -0.3));
}

#[test]
fn a_heads_settings_turn_its_life_down() {
    let read = |text: &str| kjk_game::model_file::parse(text).expect("reads").life;
    assert_eq!(read(""), Life::default());
    let life = read("[face]\nblink = false\nsaccades = 0.5\nlid_follow = 2\n");
    assert_eq!(
        (life.blink, life.saccades, life.lid_follow),
        (0.0, 0.5, 2.0)
    );
    // Numbers outside 0 to 4 are not used.
    assert_eq!(read("[face]\nblink = -1\n").blink, 1.0);
}

/// A face as large as they come: every driver, 60 face bones, all 68 controls
/// and mouth shapes, with no number left at zero.
fn large_face() -> (ModelIr, Vec<Entity>, Pose) {
    const BONES: usize = 60;
    let drivers = odyssey_mdl::mesh_ops::FACE_DRIVER_BONES;
    let bones: Vec<String> = (0..BONES).map(|at| format!("fx_{at:02}")).collect();
    let number = |row: usize, column: usize| ((row * 31 + column * 17) % 13 + 1) as f32 * 1e-4;
    let table = |rows: usize, columns: usize| -> Vec<Vec<f32>> {
        (0..rows)
            .map(|row| (0..columns).map(|column| number(row, column)).collect())
            .collect()
    };
    let json = serde_json::json!({
        "version": 1,
        "drivers": drivers,
        "bones": bones,
        "follow": table(BONES * PARTS, drivers.len() * PARTS),
        "controls": file::CONTROLS.as_slice(),
        "control": table(BONES * PARTS, file::CONTROLS.len()),
        "visemes": table(16, file::CONTROLS.len()),
        "blink": {"left": "eyes_closed_l", "right": "eyes_closed_r"},
    });
    let face = file::parse(json.to_string().as_bytes()).expect("reads");
    let names = (std::iter::once("head_g").chain(drivers.iter().copied())).map(String::from);
    let nodes: Vec<NodeIr> = (names.chain(bones).enumerate())
        .map(|(at, name)| NodeIr {
            name,
            parent: (at > 0).then_some(0),
            translation: [0.001 * at as f32, 0.02, 0.03],
            rotation: Quat::IDENTITY.to_array(),
            world: IDENTITY,
            animated: true,
        })
        .collect();
    let entities: Vec<Entity> = (1..=nodes.len() as u32)
        .map(|at| Entity::from_raw_u32(at).expect("an entity"))
        .collect();
    let mut pose = Pose::default();
    for (&entity, node) in entities.iter().zip(&nodes) {
        let at = Vec3::from_array(node.translation);
        pose.0.insert(entity, Transform::from_translation(at));
    }
    let model = ModelIr {
        id: 0,
        name: "large_head".into(),
        supermodel: None,
        nodes,
        meshes: Vec::new(),
        lights: Vec::new(),
        emitters: Vec::new(),
        animations: Vec::new(),
        animation_scale: 1.0,
        affected_by_fog: true,
        refusals: Vec::new(),
        folded: Vec::new(),
        face: Some(FaceIr {
            file: Arc::new(face),
            life: Life::default(),
        }),
    };
    (model, entities, pose)
}

#[test]
#[ignore = "a measurement; run by hand with --release --ignored --nocapture"]
fn what_twenty_large_faces_cost() {
    const FRAMES: usize = 2000;
    let mut heads: Vec<(FaceRig, Vec<Entity>, Pose)> = (0..20)
        .map(|index| {
            let (model, entities, pose) = large_face();
            let mut rig = FaceRig::bind(&model, &entities, index).expect("a face");
            for name in file::CONTROLS {
                assert!(rig.set_control(name, 0.1, Fade::held(0.1)));
            }
            (rig, entities, pose)
        })
        .collect();
    let line = line();
    let drivers = odyssey_mdl::mesh_ops::FACE_DRIVER_BONES.len();
    let mut spent = std::time::Duration::ZERO;
    let mut worst = std::time::Duration::ZERO;
    for frame in 0..FRAMES {
        let seconds = frame as f64 / 60.0;
        for (_, entities, pose) in &mut heads {
            for (at, entity) in entities[1..=drivers].iter().enumerate() {
                let turn = 0.05 * (seconds as f32 * 3.0 + at as f32).sin();
                let to = pose.0.get_mut(entity).expect("a driver");
                to.rotation = Quat::from_scaled_axis(Vec3::new(turn, turn * 0.5, 0.01));
            }
        }
        let started = std::time::Instant::now();
        for (rig, _, pose) in &mut heads {
            rig.say(&line, (seconds % 1.0) as f32, None);
            rig.advance(1.0 / 60.0);
            rig.pose(seconds, pose);
        }
        let took = started.elapsed();
        spent += took;
        worst = worst.max(took);
    }
    println!(
        "20 faces of 60 bones: {:.1} microseconds a frame on average, {:.1} at worst",
        spent.as_secs_f64() * 1e6 / FRAMES as f64,
        worst.as_secs_f64() * 1e6,
    );
}

const AXES: Axes = Axes {
    up: Vec3::Z,
    right: Vec3::X,
};

#[test]
fn a_turn_brings_the_front_to_the_point() {
    let to = Vec3::new(-0.3, 1.0, 0.2);
    let [side, up] = AXES.angles(to);
    assert!(side > 0.0 && up > 0.0);
    let turned = AXES.turn([side, up, 0.0]) * AXES.front();
    assert!(turned.distance(to.normalize()) < 1e-5);
}

#[test]
fn eyes_on_a_near_point_turn_towards_each_other() {
    let mut eyes = Eyes::default();
    let to = Vec3::new(0.0, 0.5, 0.0);
    let each = [-0.032, 0.032].map(|x| AXES.angles(to - Vec3::new(x, 0.0, 0.0)));
    eyes.change();
    eyes.advance(1.0);
    eyes.aim(
        Some(each),
        [[35.0, 30.0, 15.0, 30.0], [30.0, 35.0, 15.0, 30.0]],
    );
    let apart = eyes.now[0][0] - eyes.now[1][0];
    let whole = 2.0 * (0.032f32 / 0.5).atan().to_degrees();
    assert!((apart - (2.0 * OUTWARDS_DEG - whole)).abs() < 1e-3);
}

#[test]
fn eyes_give_up_a_point_behind_the_head() {
    let mut eyes = Eyes::default();
    eyes.change();
    eyes.advance(1.0);
    eyes.aim(Some([[120.0, 0.0]; 2]), [[35.0; 4]; 2]);
    assert_eq!(eyes.now, [[0.0; 2]; 2]);
}

#[test]
fn the_head_arrives_and_the_steps_do_not_matter() {
    let (mut one, mut many) = (HeadPose::default(), HeadPose::default());
    let to = [10.0, -4.0, 2.0];
    one.advance(to, 0.5);
    for _ in 0..50 {
        many.advance(to, 0.01);
    }
    for (a, b) in one.now.iter().zip(many.now) {
        assert!((a - b).abs() < 1e-2, "{one:?} {many:?}");
    }
    one.advance(to, 5.0);
    assert!((one.now[0] - 10.0).abs() < 1e-3);
}
