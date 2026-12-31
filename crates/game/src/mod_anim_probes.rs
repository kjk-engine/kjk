//! Checks of the animations of mods (`mod_anims`) on a body that is made here, without the files
//! of a game.

use std::sync::Arc;

use asset_odyssey::anim::{AnimationIr, pose};
use asset_odyssey::model::{Matrix, ModelIr, NodeIr};
use bevy::math::{Quat, Vec3};
use kjk_anim::{AnimCatalog, AnimDef};
use sim::combat::idle::Acting;
use sim::probe::{Checks, check};

use crate::acting;
use crate::mod_anims::{clip_of, clips};
use crate::transition_probes::synthetic_bound;

/// The joints of a body that looks along the second axis, each with the one that it hangs on and
/// its place in metres. The arms point down and out to the sides, as in the models of KOTOR.
const JOINTS: [(&str, Option<usize>, [f32; 3]); 19] = [
    ("body", None, [0.0, 0.0, 0.0]),
    ("rootdummy", Some(0), [0.0, 0.0, 0.98]),
    ("pelvis_g", Some(1), [0.0, 0.0, 0.98]),
    ("torso_g", Some(2), [0.0, 0.0, 1.05]),
    ("torsoupr_g", Some(3), [0.0, 0.0, 1.25]),
    ("neck_g", Some(4), [0.0, 0.0, 1.5]),
    ("head_g", Some(5), [0.0, 0.0, 1.6]),
    ("rbicep_g", Some(4), [0.19, 0.0, 1.44]),
    ("rforearm_g", Some(7), [0.39, 0.0, 1.24]),
    ("rhand_g", Some(8), [0.57, 0.0, 1.06]),
    ("lbicep_g", Some(4), [-0.19, 0.0, 1.44]),
    ("lforearm_g", Some(10), [-0.39, 0.0, 1.24]),
    ("lhand_g", Some(11), [-0.57, 0.0, 1.06]),
    ("rthigh_g", Some(2), [0.1, 0.0, 0.93]),
    ("rshin_g", Some(13), [0.1, 0.0, 0.5]),
    ("rfoot_g", Some(14), [0.1, 0.0, 0.08]),
    ("lthigh_g", Some(2), [-0.1, 0.0, 0.93]),
    ("lshin_g", Some(16), [-0.1, 0.0, 0.5]),
    ("lfoot_g", Some(17), [-0.1, 0.0, 0.08]),
];
/// How far a joint may be from the place that a check expects, in metres.
const NEAR_M: f32 = 0.002;

/// The body. The axes of its joints point in different directions, as in a real model.
fn body(animation_scale: f32) -> ModelIr {
    let turns: Vec<Quat> = (0..JOINTS.len())
        .map(|nth| Quat::from_rotation_x(nth as f32) * Quat::from_rotation_z(2.0 * nth as f32))
        .collect();
    let mut nodes = Vec::new();
    for (nth, &(name, parent, at)) in JOINTS.iter().enumerate() {
        let (from, above) = parent.map_or((Vec3::ZERO, Quat::IDENTITY), |parent| {
            (Vec3::from_array(JOINTS[parent].2), turns[parent])
        });
        nodes.push(NodeIr {
            name: name.to_string(),
            parent,
            translation: (above.inverse() * (Vec3::from_array(at) - from)).to_array(),
            rotation: (above.inverse() * turns[nth]).to_array(),
            world: asset_odyssey::model::IDENTITY,
            animated: true,
        });
    }
    ModelIr {
        nodes,
        animation_scale,
        ..crate::course::model_of("body", Vec::new())
    }
}

/// The animations of a record file of the mod `my-mod`.
fn read(records: &str) -> Result<AnimCatalog, String> {
    let records = record::parse_record_toml(records, "anims.rec.toml")?;
    let own = record::ContentRecords::default().with(&[("my-mod".to_string(), records)])?;
    record::animations(&own).map_err(|problems| record::list_problems(&problems))
}

/// The one animation with these fields.
fn animation(fields: &str) -> Result<AnimDef, String> {
    let text = format!(
        "schema = 1\n[[records]]\nrecord = \"my-mod:anim/move\"\n[records.fields]\n{fields}"
    );
    let all = read(&text)?;
    all.iter().next().cloned().ok_or("no animation".to_string())
}

/// Where the joints of the body are at one moment.
struct Joints(Vec<Matrix>);

impl Joints {
    fn of(body: &ModelIr, clip: &AnimationIr, at_s: f32) -> Self {
        Self(pose(body, clip, body.animation_scale, at_s))
    }

    fn at(&self, name: &str) -> Vec3 {
        let nth = JOINTS.iter().position(|(joint, ..)| *joint == name);
        nth.map_or(Vec3::NAN, |nth| {
            let world = &self.0[nth];
            Vec3::new(world[0][3], world[1][3], world[2][3])
        })
    }
}

fn is_at(joint: Vec3, expected: [f32; 3]) -> bool {
    joint.distance(Vec3::from_array(expected)) < NEAR_M
}

/// A bone turns away from its rest pose along the axes of the character, and everything that
/// hangs on it goes along.
fn turn() -> Result<(bool, String), String> {
    let def = animation(
        "length_s = 2.0\n[records.fields.bones]\ntorso_g = [{ at_s = 0.0, turn_deg = [0, 0, 0] }, { at_s = 1.0, turn_deg = [90, 0, 0] }]",
    )?;
    let body = body(1.0);
    let clip = clip_of(&def, &body).ok_or("no clip")?;
    let [start, middle, end] = [0.0, 0.5, 2.0].map(|at_s| Joints::of(&body, &clip, at_s));
    let head = [start.at("head_g"), middle.at("head_g"), end.at("head_g")];
    let slant = 0.55 * std::f32::consts::FRAC_1_SQRT_2;
    let is_right = is_at(head[0], [0.0, 0.0, 1.6])
        && is_at(head[1], [0.0, -slant, 1.05 + slant])
        && is_at(head[2], [0.0, -0.55, 1.05])
        && is_at(end.at("rhand_g"), [0.57, -0.01, 1.05])
        && is_at(end.at("lfoot_g"), [-0.1, 0.0, 0.08]);
    Ok((
        is_right,
        format!("the torso leans back by 90 degrees, and the head goes {head:.2?}"),
    ))
}

/// A bone points where its keys say, also while a bone above it turns at other moments.
fn points() -> Result<(bool, String), String> {
    let def = animation(
        "length_s = 2.0\n[records.fields.bones]\ntorso_g = [{ at_s = 0.0, turn_deg = [0, 0, 0] }, { at_s = 0.7, turn_deg = [0, 40, 80] }, { at_s = 1.3, turn_deg = [-60, 0, 0] }]\nrbicep_g = [{ at_s = 0.0, points = [0, 1, 0] }, { at_s = 2.0, points = [0, 1, 0] }]\nrforearm_g = [{ at_s = 0.0, points = [0, 0, 3] }, { at_s = 1.0, points = [0, 0, 1] }, { at_s = 2.0, points = [-1, 0, 0] }]",
    )?;
    let body = body(1.0);
    let clip = clip_of(&def, &body).ok_or("no clip")?;
    let arm = |at_s: f32| {
        let joints = Joints::of(&body, &clip, at_s);
        let [shoulder, elbow, wrist] =
            ["rbicep_g", "rforearm_g", "rhand_g"].map(|joint| joints.at(joint));
        [elbow - shoulder, wrist - elbow].map(Vec3::normalize)
    };
    let ways = [0.0, 0.7, 1.3, 2.0].map(arm);
    let half = std::f32::consts::FRAC_1_SQRT_2;
    let is_right = ways.iter().all(|[upper, _]| is_at(*upper, [0.0, 1.0, 0.0]))
        && is_at(ways[0][1], [0.0, 0.0, 1.0])
        && is_at(ways[1][1], [0.0, 0.0, 1.0])
        && is_at(ways[3][1], [-1.0, 0.0, 0.0])
        && arm(1.5)[1].distance(Vec3::new(-half, 0.0, half)) < 0.05;
    Ok((
        is_right,
        format!(
            "the torso turns, and the two parts of the arm point to {ways:.2?}, and in the middle of the last turn to {:.2?}",
            arm(1.5)
        ),
    ))
}

/// A bone moves along the axes of the character, on a model of any scale.
fn moved() -> Result<(bool, String), String> {
    let def = animation(
        "length_s = 1.0\n[records.fields.bones]\nrootdummy = [{ at_s = 0.0, move_m = [0, 0, 0] }, { at_s = 1.0, move_m = [0.1, 0.2, -0.3] }]",
    )?;
    let places = [1.0, 0.5].map(|scale| {
        let body = body(scale);
        let clip = clip_of(&def, &body);
        clip.map_or(Vec3::NAN, |clip| Joints::of(&body, &clip, 1.0).at("head_g"))
    });
    let is_right = places.iter().all(|head| is_at(*head, [0.1, 0.2, 1.3]));
    Ok((
        is_right,
        format!("the head of two bodies is at {places:.2?}"),
    ))
}

/// A turn of more than half a circle goes the whole way.
fn whole_turn() -> Result<(bool, String), String> {
    let def = animation(
        "length_s = 1.0\nloops = true\n[records.fields.bones]\ntorso_g = [{ at_s = 0.0, turn_deg = [0, 0, 0] }, { at_s = 1.0, turn_deg = [0, 0, 360] }]",
    )?;
    let body = body(1.0);
    let clip = clip_of(&def, &body).ok_or("no clip")?;
    let hand = [0.25, 0.5, 1.0].map(|at_s| Joints::of(&body, &clip, at_s).at("rhand_g"));
    let is_right = is_at(hand[0], [0.0, 0.57, 1.06])
        && is_at(hand[1], [-0.57, 0.0, 1.06])
        && is_at(hand[2], [0.57, 0.0, 1.06]);
    Ok((is_right, format!("the right hand goes {hand:.2?}")))
}

/// A body gets the animations that it can play: those with one of its bones, and the clips of
/// models. Each has its own number and its own name.
fn found() -> Result<(bool, String), String> {
    let all = read(
        "schema = 1\n[[records]]\nrecord = \"my-mod:anim/bow\"\n[records.fields]\nmodel = \"n_dancer\"\nclip = \"bow\"\nfade_s = 0.5\nloops = true\n[[records]]\nrecord = \"my-mod:anim/nod\"\n[records.fields]\nlength_s = 1.0\nbones.head_g = [{ at_s = 0.5, turn_deg = [-30, 0, 0] }]\n[[records]]\nrecord = \"my-mod:anim/wag\"\n[records.fields]\nlength_s = 1.0\nbones.tail_g = [{ at_s = 0.5, turn_deg = [0, 0, 20] }]",
    )?;
    let own = AnimationIr {
        name: "bow".to_string(),
        length: 3.0,
        transition: 0.1,
        root: None,
        tracks: Vec::new(),
        settings: Vec::new(),
        events: Vec::new(),
    };
    let mut asked = Vec::new();
    let made = clips(&all, &body(1.0), |model, clip| {
        asked.push(format!("{model}/{clip}"));
        Ok(Some(Arc::new(own.clone())))
    })?;
    let list: Vec<String> = (made.iter())
        .map(|(number, clip)| format!("{number} {} {} {}", clip.name, clip.length, clip.transition))
        .collect();
    let numbers: Vec<u16> = all.iter().map(|def| def.number).collect();
    let is_right = asked == ["n_dancer/bow"]
        && list
            == [
                format!("{} my-mod:anim/bow 3 0.5", numbers[0]),
                format!("{} my-mod:anim/nod 1 0.25", numbers[1]),
            ]
        && !kjk_anim::plays_once(numbers[0])
        && kjk_anim::plays_once(numbers[1]);
    Ok((is_right, format!("{list:?}")))
}

/// A seat of a vehicle can name an animation of a mod as its pose. An animation that plays once
/// stays at its last pose until the character stops it.
fn shown() -> Result<(bool, String), String> {
    let def = animation("length_s = 1.0\nbones.head_g = [{ at_s = 0.0, turn_deg = [0, 0, 20] }]")?;
    let bound = synthetic_bound(&[
        (36, "sit", 1.0, 0.25, &[]),
        (def.number, &def.name, 1.0, 0.25, &[]),
    ]);
    let seats = ["my-mod:anim/move", "my-mod:anim/other"]
        .map(|pose| acting::riding(&bound, pose).animation);
    let held = Acting {
        animation: def.number,
        since: 0,
        ms: 3_000,
        origin: Default::default(),
    };
    let shows_ms = acting::shows_ms(&held, 1.0, 0.25);
    let is_right = seats == [def.number, 36] && shows_ms >= 3_000.0;
    Ok((
        is_right,
        format!("the seats show {seats:?}, and the animation of 1 s shows for {shows_ms} ms"),
    ))
}

/// A character with the pose of a seat is in a fight. Its blows, its answers to the blows of others
/// and its Force powers do not take it out of the seat. An animation of a script does as long as it
/// plays, if the body has a clip for it.
fn plays_in_a_seat() -> Result<(bool, String), String> {
    use sim::combat::idle::ActingOrigin;
    use sim::script::effects::blows::SWING;
    /// A looped animation of scripts.
    const TALKS: u16 = 5;
    /// Another one, for which the body has no clip.
    const KNEELS: u16 = 31;
    let swing = acting::stance_of(SWING, 0)[0].ok_or("a blow has no clip")?;
    let bound = synthetic_bound(&[
        (36, "sit", 1.0, 0.25, &[]),
        (TALKS, "tlknorm", 1.0, 0.25, &[]),
        (swing, "g0a1", 1.0, 0.25, &[]),
    ]);
    let seat = acting::riding(&bound, "");
    let plays = |animation, origin| {
        Some(Acting {
            animation,
            since: 0,
            ms: 1_500,
            origin,
        })
    };
    let shown = [
        (None, 1_000.0),
        (plays(SWING, ActingOrigin::Combat), 1_000.0),
        (plays(TALKS, ActingOrigin::Script), 1_000.0),
        (plays(TALKS, ActingOrigin::Script), 1_600.0),
        (plays(KNEELS, ActingOrigin::Script), 1_000.0),
    ]
    .map(|(playing, ms)| acting::in_seat(playing, seat, &bound, (0, ms)).animation);
    Ok((
        shown == [36, 36, TALKS, 36, 36],
        format!(
            "in a seat these characters play {shown:?}: one at rest, one who strikes, one who \
             talks, one who has talked, and one whose body has no clip for its animation"
        ),
    ))
}

/// The two animations of the sample `stealth-takedown`: the arm of the attacker lies around the
/// neck of the target, and the hands of the target reach for it.
fn takedown() -> Result<(bool, String), String> {
    const SAMPLE: &str = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../samples/mods/stealth-takedown/records/moves.rec.toml"
    );
    /// How far the attacker stands behind the target (`DISTANCE_M` in the sample).
    const BEHIND_M: f32 = 0.6;
    let records = std::fs::read_to_string(SAMPLE).map_err(|why| format!("{SAMPLE}: {why}"))?;
    let records = record::parse_record_toml(&records, "moves.rec.toml")?;
    let own =
        record::ContentRecords::default().with(&[("stealth-takedown".to_string(), records)])?;
    let all = record::animations(&own).map_err(|problems| record::list_problems(&problems))?;
    let body = body(1.0);
    let joints = |name: &str| {
        let def = all.get(name).ok_or(format!("no animation {name}"))?;
        let clip = clip_of(def, &body).ok_or(format!("no clip {name}"))?;
        Ok::<_, String>(Joints::of(&body, &clip, 0.9))
    };
    let attacker = joints("stealth-takedown:anim/neck_hold")?;
    let target = joints("stealth-takedown:anim/held_by_neck")?;
    let neck = target.at("neck_g") + Vec3::Y * BEHIND_M;
    let [elbow, wrist] = ["rforearm_g", "rhand_g"].map(|joint| attacker.at(joint));
    let along = (wrist - elbow).normalize();
    let nearest = elbow + along * (neck - elbow).dot(along).clamp(0.0, elbow.distance(wrist));
    let to_arm = neck.distance(nearest);
    let is_in_front = nearest.y > neck.y;
    let hands = ["rhand_g", "lhand_g"].map(|hand| target.at(hand).distance(target.at("neck_g")));
    let is_right = to_arm < 0.16 && is_in_front && hands.iter().all(|far| *far < 0.3);
    Ok((
        is_right,
        format!(
            "the arm is {to_arm:.2} m from the neck, and the hands of the target are {hands:.2?} m from it"
        ),
    ))
}

/// A check, which says whether everything is right and what it saw.
type Seen = fn() -> Result<(bool, String), String>;

pub fn probes() -> Checks {
    let all: [(&'static str, Seen); 8] = [
        ("a bone turns", turn),
        ("a bone points somewhere", points),
        ("a bone moves", moved),
        ("a whole turn", whole_turn),
        ("the animations of a body", found),
        ("how long an animation shows", shown),
        ("a character stays in the seat", plays_in_a_seat),
        ("the takedown of the sample", takedown),
    ];
    (all.into_iter())
        .map(|(name, run)| {
            (
                name,
                run().and_then(|(is_right, says)| check(is_right, says)),
            )
        })
        .collect()
}
